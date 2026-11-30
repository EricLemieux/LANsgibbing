//! Authoritative simulation. Knows nothing about the network.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::map::{add, dot, len, ray_aabb, scale, sub, Aabb, Map, Spawn, Vec3};
use crate::protocol::{
    EntityState, Input, BODY_HALF_DEPTH, BODY_HALF_WIDTH, BODY_HEIGHT, BTN_FIRE, BTN_JUMP, EYE_HEIGHT,
    FIRE_INTERVAL_TICKS, GRAVITY, HEADSHOT_DAMAGE, HEAD_RADIUS, JUMP_SPEED, MAX_HEALTH, MAX_PITCH, MAX_PLAYERS,
    MAX_REWIND_TICKS, MOVE_SPEED, PLAYER_HEIGHT, RESPAWN_TICKS, TICK_RATE, WEAPON_DAMAGE, WEAPON_RANGE,
};

const MAX_QUEUED_INPUTS: usize = 4;
/// Between two recorded ticks, a move this long is a respawn, so lag
/// compensation snaps to the nearer tick instead of interpolating. Matches
/// TELEPORT_DISTANCE in the client's interpolation.
const TELEPORT_DISTANCE: f32 = 3.0;
const DT: f32 = 1.0 / TICK_RATE as f32;

pub struct Player {
    pub name: String,
    pub pos: Vec3,
    pub vel_y: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub health: u8,
    pub alive: bool,
    respawn_tick: u32,
    /// Ticks until the weapon can fire again. Counts down once per tick.
    fire_cooldown: u8,
    queue: VecDeque<Input>,
    last_queued_seq: u32,
    /// Newest input seq that has been simulated; 0 before the first.
    pub last_input_seq: u32,
}

impl Player {
    fn new(name: String, spawn: Spawn) -> Self {
        Self {
            name,
            pos: spawn.pos,
            vel_y: 0.0,
            yaw: spawn.yaw,
            pitch: 0.0,
            health: MAX_HEALTH,
            alive: true,
            respawn_tick: 0,
            fire_cooldown: 0,
            queue: VecDeque::new(),
            last_queued_seq: 0,
            last_input_seq: 0,
        }
    }

    fn eye(&self) -> Vec3 {
        add(self.pos, [0.0, EYE_HEIGHT, 0.0])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum GameEvent {
    /// `headshot` is true when `hit` is set and the ray met the head first.
    Shot { shooter: u8, origin: Vec3, end: Vec3, hit: Option<u8>, headshot: bool },
    Killed { killer: u8, victim: u8 },
    /// A player appeared at a spawn point, on joining or respawning.
    Spawned { player: u8, pos: Vec3, yaw: f32 },
}

/// Where a player was at the end of a tick, for lag compensation.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    pos: Vec3,
    yaw: f32,
    alive: bool,
}

/// Everyone's pose at the end of one tick.
struct Frame {
    tick: u32,
    poses: [Option<Pose>; MAX_PLAYERS],
}

pub struct World {
    pub tick: u32,
    pub map: Arc<Map>,
    /// Off during intermission: shots still fire but do no damage.
    pub damage_enabled: bool,
    players: [Option<Player>; MAX_PLAYERS],
    events: Vec<GameEvent>,
    /// The last MAX_REWIND_TICKS frames, oldest first.
    history: VecDeque<Frame>,
}

impl World {
    pub fn new(map: Arc<Map>) -> Self {
        Self {
            tick: 0,
            map,
            damage_enabled: true,
            players: Default::default(),
            events: Vec::new(),
            history: VecDeque::new(),
        }
    }

    pub fn player(&self, id: u8) -> Option<&Player> {
        self.players.get(id as usize)?.as_ref()
    }

    pub fn players(&self) -> impl Iterator<Item = (u8, &Player)> {
        self.players.iter().enumerate().filter_map(|(i, p)| Some((i as u8, p.as_ref()?)))
    }

    pub fn add_player(&mut self, id: u8, name: String) {
        let spawn = self.pick_spawn(id);
        self.players[id as usize] = Some(Player::new(name, spawn));
        self.events.push(GameEvent::Spawned { player: id, pos: spawn.pos, yaw: spawn.yaw });
    }

    /// Respawns everyone at full health, as at the start of a round.
    pub fn respawn_all(&mut self) {
        for id in 0..MAX_PLAYERS as u8 {
            if self.player(id).is_some() {
                self.respawn(id);
            }
        }
    }

    pub fn remove_player(&mut self, id: u8) -> Option<Player> {
        self.players.get_mut(id as usize)?.take()
    }

    /// Queues an input. Stale or duplicate seqs are dropped, and the queue
    /// keeps only the newest MAX_QUEUED_INPUTS.
    pub fn push_input(&mut self, id: u8, input: Input) {
        let Some(Some(p)) = self.players.get_mut(id as usize) else { return };
        if input.seq <= p.last_queued_seq {
            return;
        }
        p.last_queued_seq = input.seq;
        p.queue.push_back(input);
        while p.queue.len() > MAX_QUEUED_INPUTS {
            p.queue.pop_front();
        }
    }

    pub fn drain_events(&mut self) -> Vec<GameEvent> {
        std::mem::take(&mut self.events)
    }

    /// One tick: respawns, then every player's movement, then every shot.
    /// Each shot is traced against other players as they were at the input's
    /// view time (see `pose_at`), and against the map as it is.
    ///
    /// A player with no queued input isn't simulated at all that tick, not
    /// even gravity. Their state then depends only on the inputs received,
    /// so client prediction can match it exactly.
    pub fn step(&mut self) {
        self.tick = self.tick.wrapping_add(1);

        for id in 0..MAX_PLAYERS as u8 {
            if self.player(id).is_some_and(|p| !p.alive && self.tick >= p.respawn_tick) {
                self.respawn(id);
            }
        }

        let mut shooters = Vec::new();
        for (id, slot) in self.players.iter_mut().enumerate() {
            let Some(p) = slot else { continue };
            let Some(input) = p.queue.pop_front() else { continue };
            p.last_input_seq = input.seq;
            if step_player(p, &input, &self.map) {
                shooters.push((id as u8, input.view_time()));
            }
        }

        // Trace every shot before applying damage, so two players who fire
        // on the same tick can trade kills.
        let shots: Vec<_> = shooters.iter().map(|&(id, view)| (id, self.trace_shot(id, view))).collect();
        for (shooter, (origin, end, hit, headshot)) in shots {
            self.events.push(GameEvent::Shot { shooter, origin, end, hit, headshot });
            if let Some(victim) = hit.filter(|_| self.damage_enabled) {
                self.damage(shooter, victim, if headshot { HEADSHOT_DAMAGE } else { WEAPON_DAMAGE });
            }
        }

        self.record_frame();
    }

    fn record_frame(&mut self) {
        let mut poses = [None; MAX_PLAYERS];
        for (id, p) in self.players() {
            poses[id as usize] = Some(Pose { pos: p.pos, yaw: p.yaw, alive: p.alive });
        }
        self.history.push_back(Frame { tick: self.tick, poses });
        while self.history.len() > MAX_REWIND_TICKS as usize {
            self.history.pop_front();
        }
    }

    /// A player's pose at fractional tick `t`, clamped to the last
    /// MAX_REWIND_TICKS. Between two recorded ticks it interpolates like the
    /// client does, snapping to the nearer tick across a respawn or death.
    /// None if the player didn't exist then.
    fn pose_at(&self, id: u8, t: f64) -> Option<Pose> {
        let p = self.player(id)?;
        let now = Pose { pos: p.pos, yaw: p.yaw, alive: p.alive };
        let t = t.clamp(self.tick.saturating_sub(MAX_REWIND_TICKS) as f64, self.tick as f64);
        let lo_tick = t.floor() as u32;
        if lo_tick >= self.tick {
            return Some(now);
        }
        let recorded = |tick: u32| -> Option<Pose> {
            if tick == self.tick {
                return Some(now);
            }
            let newest = self.history.back()?.tick;
            let back = newest.checked_sub(tick)? as usize;
            let frame = self.history.get(self.history.len().checked_sub(back + 1)?)?;
            frame.poses[id as usize]
        };
        let frac = (t - lo_tick as f64) as f32;
        let (lo, hi) = match (recorded(lo_tick), recorded(lo_tick + 1)) {
            (Some(lo), Some(hi)) => (lo, hi),
            (lo, hi) => return lo.or(hi),
        };
        if lo.alive != hi.alive || len(sub(hi.pos, lo.pos)) > TELEPORT_DISTANCE {
            return Some(if frac < 0.5 { lo } else { hi });
        }
        // Turn the short way round, as the client's lerp_angle does.
        let turn = (hi.yaw - lo.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        Some(Pose {
            pos: add(lo.pos, scale(sub(hi.pos, lo.pos), frac)),
            yaw: lo.yaw + turn * frac,
            alive: lo.alive,
        })
    }

    pub fn snapshot(&self) -> Vec<EntityState> {
        self.players()
            .map(|(id, p)| EntityState {
                player_id: id,
                pos: p.pos,
                vel_y: p.vel_y,
                yaw: p.yaw,
                pitch: p.pitch,
                health: p.health,
                alive: p.alive,
            })
            .collect()
    }

    /// Returns (origin, end, victim, headshot). The ray starts at the
    /// shooter's eye now and stops at the first hitbox, map box, the floor,
    /// or WEAPON_RANGE. Hitboxes are where players were at `view` (None means
    /// now); a target must be alive both then and now.
    fn trace_shot(&self, shooter: u8, view: Option<f64>) -> (Vec3, Vec3, Option<u8>, bool) {
        let s = self.player(shooter).unwrap();
        let origin = s.eye();
        let dir = aim_dir(s.yaw, s.pitch);
        let mut max_t = self.map.raycast(origin, dir, WEAPON_RANGE);
        let mut hit = None;
        let mut headshot = false;
        for (id, _) in self.players().filter(|&(id, p)| id != shooter && p.alive) {
            let Some(pose) = self.pose_at(id, view.unwrap_or(self.tick as f64)).filter(|p| p.alive) else {
                continue;
            };
            if let Some((t, head)) = ray_hitboxes(origin, dir, pose.pos, pose.yaw).filter(|&(t, _)| t < max_t) {
                max_t = t;
                hit = Some(id);
                headshot = head;
            }
        }
        (origin, add(origin, scale(dir, max_t)), hit, headshot)
    }

    fn damage(&mut self, attacker: u8, victim: u8, amount: u8) {
        let tick = self.tick;
        let Some(Some(v)) = self.players.get_mut(victim as usize) else { return };
        if !v.alive {
            return;
        }
        v.health = v.health.saturating_sub(amount);
        if v.health == 0 {
            v.alive = false;
            v.vel_y = 0.0;
            v.respawn_tick = tick + RESPAWN_TICKS;
            self.events.push(GameEvent::Killed { killer: attacker, victim });
        }
    }

    fn respawn(&mut self, id: u8) {
        let spawn = self.pick_spawn(id);
        let p = self.players[id as usize].as_mut().unwrap();
        p.pos = spawn.pos;
        p.yaw = spawn.yaw;
        p.vel_y = 0.0;
        p.health = MAX_HEALTH;
        p.alive = true;
        p.fire_cooldown = 0;
        self.events.push(GameEvent::Spawned { player: id, pos: spawn.pos, yaw: spawn.yaw });
    }

    /// The map spawn farthest from every other living player. Ties go to
    /// the first in order starting at index `id`, so players joining an empty
    /// server spread across the list.
    fn pick_spawn(&self, id: u8) -> Spawn {
        let spawns = &self.map.spawns;
        let others: Vec<Vec3> = self.players().filter(|&(o, p)| o != id && p.alive).map(|(_, p)| p.pos).collect();
        let mut best = (f32::MIN, spawns[0]);
        for i in 0..spawns.len() {
            let spawn = spawns[(i + id as usize) % spawns.len()];
            let clearance = others.iter().map(|&o| len(sub(spawn.pos, o))).fold(f32::MAX, f32::min);
            if clearance > best.0 {
                best = (clearance, spawn);
            }
        }
        best.1
    }
}

/// Movement and weapon rules from PROTOCOL.md; the client mirrors this in
/// net/movement.gd for prediction. Returns true if the player fires.
fn step_player(p: &mut Player, input: &Input, map: &Map) -> bool {
    p.yaw = input.yaw.rem_euclid(std::f32::consts::TAU);
    p.pitch = input.pitch.clamp(-MAX_PITCH, MAX_PITCH);
    p.fire_cooldown = p.fire_cooldown.saturating_sub(1);
    if !p.alive {
        return false;
    }

    // Standing on something, or just bumped a ceiling, after the last input.
    let resting = p.vel_y == 0.0;
    let (mut mx, mut my) = (input.move_x, input.move_y);
    let l = (mx * mx + my * my).sqrt();
    if l > 1.0 {
        mx /= l;
        my /= l;
    }
    let (sin, cos) = p.yaw.sin_cos();
    let step = MOVE_SPEED * DT;
    // right = (cos, 0, -sin), forward = (-sin, 0, -cos)
    let dx = (cos * mx - sin * my) * step;
    let dz = (-sin * mx - cos * my) * step;
    p.pos = map.walk_axis(p.pos, 0, dx, resting);
    p.pos = map.walk_axis(p.pos, 2, dz, resting);
    p.pos = map.clamp_to_bounds(p.pos);

    let jumped = input.buttons & BTN_JUMP != 0 && map.on_ground(p.pos);
    if jumped {
        p.vel_y = JUMP_SPEED;
    }
    p.vel_y -= GRAVITY * DT;
    let (pos, blocked) = map.sweep_axis(p.pos, 1, p.vel_y * DT);
    p.pos = pos;
    // Landing on a box, or bumping your head on one.
    if blocked {
        p.vel_y = 0.0;
    }
    if p.pos[1] <= 0.0 {
        p.pos[1] = 0.0;
        p.vel_y = 0.0;
    } else if resting && !jumped && !blocked {
        // Walked down a slope or off a step: stay on the ground.
        if let Some(pos) = map.snap_down(p.pos) {
            p.pos = pos;
            p.vel_y = 0.0;
        }
    }

    if input.buttons & BTN_FIRE != 0 && p.fire_cooldown == 0 {
        p.fire_cooldown = FIRE_INTERVAL_TICKS;
        return true;
    }
    false
}

/// Unit view vector. yaw 0 / pitch 0 looks down -Z; positive pitch looks up.
pub fn aim_dir(yaw: f32, pitch: f32) -> Vec3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    [-sy * cp, sp, -cy * cp]
}

/// Distance along a unit ray to a player's hitboxes standing at `pos`
/// facing `yaw`, and whether the nearer one hit is the head. None on a miss.
fn ray_hitboxes(origin: Vec3, dir: Vec3, pos: Vec3, yaw: f32) -> Option<(f32, bool)> {
    let head = ray_sphere(origin, dir, add(pos, [0.0, PLAYER_HEIGHT - HEAD_RADIUS, 0.0]), HEAD_RADIUS);
    let body = ray_body(origin, dir, pos, yaw);
    match (head, body) {
        (Some(h), Some(b)) => Some(if h <= b { (h, true) } else { (b, false) }),
        (Some(h), None) => Some((h, true)),
        (None, Some(b)) => Some((b, false)),
        (None, None) => None,
    }
}

/// The body box, turned with the player: the ray is moved into the box's
/// frame (x along the player's right, z along their forward) and slab-tested.
fn ray_body(origin: Vec3, dir: Vec3, pos: Vec3, yaw: f32) -> Option<f32> {
    let (sin, cos) = yaw.sin_cos();
    let right = [cos, 0.0, -sin];
    let forward = [-sin, 0.0, -cos];
    let to_local = |v: Vec3| [dot(v, right), v[1], dot(v, forward)];
    let body = Aabb {
        min: [-BODY_HALF_WIDTH, 0.0, -BODY_HALF_DEPTH],
        max: [BODY_HALF_WIDTH, BODY_HEIGHT, BODY_HALF_DEPTH],
    };
    ray_aabb(to_local(sub(origin, pos)), to_local(dir), &body)
}

/// Entry distance along a unit ray to a sphere, or None on a miss. 0 if the
/// ray starts inside.
fn ray_sphere(origin: Vec3, dir: Vec3, centre: Vec3, r: f32) -> Option<f32> {
    let m = sub(origin, centre);
    let b = dot(m, dir);
    let c = dot(m, m) - r * r;
    if c > 0.0 && b > 0.0 {
        return None;
    }
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    Some((-b - disc.sqrt()).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::PLAYER_HALF_WIDTH;

    /// No boxes, spawns on a 12 m cross facing the centre.
    const OPEN_MAP: &str = "\
lan-fps-map 1
name open
bounds -20 -20 20 20
spawn 12 0 0 1.5708
spawn -12 0 0 -1.5708
spawn 0 0 12 0
spawn 0 0 -12 3.1416
";

    fn open_world() -> World {
        World::new(Arc::new(Map::parse(OPEN_MAP).unwrap()))
    }

    fn map_world(src: &str) -> World {
        World::new(Arc::new(Map::parse(src).unwrap()))
    }

    fn input(seq: u32, move_x: f32, move_y: f32, yaw: f32) -> Input {
        Input { seq, move_x, move_y, yaw, ..Default::default() }
    }

    fn pos(w: &World) -> Vec3 {
        w.player(0).unwrap().pos
    }

    fn place(w: &mut World, id: u8, at: Vec3) {
        w.players[id as usize].as_mut().unwrap().pos = at;
    }

    /// Player 0 at the origin facing -Z; player 1 `dist` metres in front,
    /// facing back at them.
    fn duel(dist: f32) -> World {
        let mut w = open_world();
        w.add_player(0, "a".into());
        w.add_player(1, "b".into());
        place(&mut w, 0, [0.0; 3]);
        place(&mut w, 1, [0.0, 0.0, -dist]);
        w.players[0].as_mut().unwrap().yaw = 0.0;
        w.players[1].as_mut().unwrap().yaw = std::f32::consts::PI;
        w.drain_events();
        w
    }

    fn fire(w: &mut World, seq: u32) {
        w.push_input(0, Input { seq, buttons: BTN_FIRE, ..Default::default() });
        w.step();
    }

    #[test]
    fn forward_at_zero_yaw_is_minus_z() {
        let mut w = open_world();
        w.add_player(0, "a".into());
        let start = pos(&w);
        for seq in 1..=30 {
            w.push_input(0, input(seq, 0.0, 1.0, 0.0));
            w.step();
        }
        let end = pos(&w);
        assert!((end[0] - start[0]).abs() < 1e-4);
        assert!((end[2] - start[2] + MOVE_SPEED).abs() < 1e-3, "moved {} m", start[2] - end[2]);
        assert_eq!(w.player(0).unwrap().last_input_seq, 30);
    }

    #[test]
    fn right_at_quarter_turn_is_minus_z() {
        // Turning left 90 degrees makes "right" point at -Z.
        let mut w = open_world();
        w.add_player(0, "a".into());
        let start = pos(&w);
        w.push_input(0, input(1, 1.0, 0.0, std::f32::consts::FRAC_PI_2));
        w.step();
        let end = pos(&w);
        assert!((end[2] - start[2] + MOVE_SPEED * DT).abs() < 1e-4);
    }

    #[test]
    fn diagonal_is_normalized() {
        let mut w = open_world();
        w.add_player(0, "a".into());
        let start = pos(&w);
        w.push_input(0, input(1, 1.0, 1.0, 0.0));
        w.step();
        let end = pos(&w);
        let d = ((end[0] - start[0]).powi(2) + (end[2] - start[2]).powi(2)).sqrt();
        assert!((d - MOVE_SPEED * DT).abs() < 1e-4);
    }

    #[test]
    fn queue_applies_one_per_tick_and_drops_stale() {
        let mut w = open_world();
        w.add_player(0, "a".into());
        w.push_input(0, input(2, 0.0, 1.0, 0.0));
        w.push_input(0, input(1, 0.0, 1.0, 0.0)); // stale
        w.push_input(0, input(3, 0.0, 1.0, 0.0));
        w.step();
        assert_eq!(w.player(0).unwrap().last_input_seq, 2);
        w.step();
        assert_eq!(w.player(0).unwrap().last_input_seq, 3);
        // An empty queue leaves the player where they are.
        let before = pos(&w);
        w.step();
        assert_eq!(w.player(0).unwrap().last_input_seq, 3);
        assert_eq!(pos(&w), before);
    }

    #[test]
    fn queue_overflow_keeps_newest() {
        let mut w = open_world();
        w.add_player(0, "a".into());
        for seq in 1..=10 {
            w.push_input(0, input(seq, 0.0, 0.0, 0.0));
        }
        w.step();
        assert_eq!(w.player(0).unwrap().last_input_seq, 7);
    }

    #[test]
    fn clamps_to_arena() {
        let mut w = open_world();
        w.add_player(0, "a".into());
        for seq in 1..=1000 {
            w.push_input(0, input(seq, 0.0, 1.0, 0.0));
            w.step();
        }
        assert_eq!(pos(&w)[2], -20.0 + PLAYER_HALF_WIDTH);
    }

    #[test]
    fn jump_arc_lands() {
        let mut w = open_world();
        w.add_player(0, "a".into());
        w.push_input(0, Input { seq: 1, buttons: BTN_JUMP, ..Default::default() });
        w.step();
        let mut peak = 0.0f32;
        for seq in 2..=60 {
            w.push_input(0, Input { seq, ..Default::default() });
            w.step();
            peak = peak.max(pos(&w)[1]);
        }
        // v^2 / 2g = 1.225 m, less a little for the discrete step.
        assert!((1.0..1.3).contains(&peak), "peak {peak}");
        assert_eq!(pos(&w)[1], 0.0);
        assert_eq!(w.player(0).unwrap().vel_y, 0.0);
    }

    #[test]
    fn no_double_jump() {
        let mut w = open_world();
        w.add_player(0, "a".into());
        for seq in 1..=5 {
            w.push_input(0, Input { seq, buttons: BTN_JUMP, ..Default::default() });
            w.step();
        }
        // Holding jump for 5 ticks is one jump: velocity only ever falls.
        assert!(w.player(0).unwrap().vel_y < JUMP_SPEED - 4.0 * GRAVITY * DT);
    }

    #[test]
    fn level_shot_is_a_headshot_and_respects_cooldown() {
        let mut w = duel(10.0);
        fire(&mut w, 1);
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH - HEADSHOT_DAMAGE);
        let events = w.drain_events();
        let GameEvent::Shot { hit, end, headshot, .. } = &events[0] else { panic!("{events:?}") };
        assert_eq!((*hit, *headshot), (Some(1), true));
        // The head is centred at eye height, so a level shot meets its front.
        assert!((end[2] + 10.0 - HEAD_RADIUS).abs() < 1e-4, "end {end:?}");
        // Holding fire for the next 7 ticks does nothing; the 8th fires and
        // the second headshot kills.
        for seq in 2..=8 {
            fire(&mut w, seq);
        }
        assert!(w.drain_events().is_empty());
        fire(&mut w, 9);
        assert!(!w.player(1).unwrap().alive);
    }

    /// Fires at height `y` on a target `dist` metres straight ahead.
    fn fire_at_height(w: &mut World, seq: u32, dist: f32, y: f32) -> GameEvent {
        let pitch = ((y - EYE_HEIGHT) / dist).atan();
        w.push_input(0, Input { seq, pitch, buttons: BTN_FIRE, ..Default::default() });
        w.step();
        w.drain_events().into_iter().find(|e| matches!(e, GameEvent::Shot { .. })).unwrap()
    }

    #[test]
    fn body_shot_does_body_damage() {
        let mut w = duel(10.0);
        let GameEvent::Shot { hit, headshot, end, .. } = fire_at_height(&mut w, 1, 10.0, 1.0) else { unreachable!() };
        assert_eq!((hit, headshot), (Some(1), false));
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH - WEAPON_DAMAGE);
        // Player 1 faces us, so the ray meets the front of the box.
        assert!((end[2] + 10.0 - BODY_HALF_DEPTH).abs() < 1e-3, "end {end:?}");
    }

    #[test]
    fn body_box_turns_with_the_player() {
        // 0.25 m off centre: inside the shoulders (0.3) but outside the
        // depth (0.2), so it hits a target facing us and misses one side-on.
        let mut w = duel(10.0);
        place(&mut w, 1, [0.25, 0.0, -10.0]);
        let GameEvent::Shot { hit, .. } = fire_at_height(&mut w, 1, 10.0, 1.0) else { unreachable!() };
        assert_eq!(hit, Some(1));

        let mut w = duel(10.0);
        place(&mut w, 1, [0.25, 0.0, -10.0]);
        w.players[1].as_mut().unwrap().yaw = std::f32::consts::FRAC_PI_2;
        let GameEvent::Shot { hit, .. } = fire_at_height(&mut w, 1, 10.0, 1.0) else { unreachable!() };
        assert_eq!(hit, None);
    }

    #[test]
    fn nothing_between_head_and_shoulders() {
        // Beside the head (more than HEAD_RADIUS out) and above the body.
        let mut w = duel(10.0);
        place(&mut w, 1, [0.25, 0.0, -10.0]);
        let GameEvent::Shot { hit, .. } = fire_at_height(&mut w, 1, 10.0, 1.5) else { unreachable!() };
        assert_eq!(hit, None);
    }

    #[test]
    fn hitscan_misses_to_the_side_and_stops_at_floor() {
        let mut w = duel(10.0);
        place(&mut w, 1, [1.0, 0.0, -10.0]);
        fire(&mut w, 1);
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH);
        // Wait out the cooldown. It only counts down on ticks with an input.
        for seq in 2..2 + FIRE_INTERVAL_TICKS as u32 {
            w.push_input(0, Input { seq, ..Default::default() });
            w.step();
        }
        w.drain_events();
        // Looking down 45 degrees from 1.6 m hits the floor 1.6 m ahead.
        w.push_input(0, Input { seq: 10, pitch: -std::f32::consts::FRAC_PI_4, buttons: BTN_FIRE, ..Default::default() });
        w.step();
        let events = w.drain_events();
        let GameEvent::Shot { end, hit: None, .. } = events[0] else { panic!("{events:?}") };
        assert!(end[1].abs() < 1e-4 && (end[2] + EYE_HEIGHT).abs() < 1e-3, "end {end:?}");
    }

    #[test]
    fn nearest_target_takes_the_hit() {
        let mut w = duel(10.0);
        w.add_player(2, "c".into());
        place(&mut w, 2, [0.0, 0.0, -5.0]);
        fire(&mut w, 1);
        assert_eq!(w.player(2).unwrap().health, MAX_HEALTH - HEADSHOT_DAMAGE);
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH);
    }

    #[test]
    fn kill_then_respawn() {
        let mut w = duel(10.0);
        let mut seq = 0;
        for _ in 0..4 {
            seq += 1;
            fire(&mut w, seq);
            for _ in 1..FIRE_INTERVAL_TICKS {
                seq += 1;
                w.push_input(0, Input { seq, ..Default::default() });
                w.step();
            }
        }
        let b = w.player(1).unwrap();
        assert!(!b.alive);
        assert_eq!(b.health, 0);
        assert!(w.drain_events().contains(&GameEvent::Killed { killer: 0, victim: 1 }));

        // Dead players can't move or shoot.
        w.push_input(1, Input { seq: 1, move_y: 1.0, buttons: BTN_FIRE, ..Default::default() });
        w.step();
        assert_eq!(w.player(1).unwrap().pos, [0.0, 0.0, -10.0]);
        assert!(!w.drain_events().iter().any(|e| matches!(e, GameEvent::Shot { shooter: 1, .. })));

        for _ in 0..RESPAWN_TICKS {
            w.step();
        }
        let b = w.player(1).unwrap();
        assert!(b.alive);
        assert_eq!(b.health, MAX_HEALTH);
        assert!(len(sub(b.pos, pos(&w))) > 10.0, "respawned near the killer at {:?}", b.pos);
    }

    #[test]
    fn simultaneous_shots_trade() {
        let mut w = duel(10.0);
        w.players[1].as_mut().unwrap().health = WEAPON_DAMAGE;
        w.players[0].as_mut().unwrap().health = WEAPON_DAMAGE;
        w.push_input(0, Input { seq: 1, buttons: BTN_FIRE, ..Default::default() });
        // Player 1 faces +Z, back toward player 0.
        w.push_input(1, Input { seq: 1, yaw: std::f32::consts::PI, buttons: BTN_FIRE, ..Default::default() });
        w.step();
        assert!(!w.player(0).unwrap().alive);
        assert!(!w.player(1).unwrap().alive);
    }

    #[test]
    // 1.5708 is the yaw written in OPEN_MAP, not an approximation of pi/2.
    #[allow(clippy::approx_constant)]
    fn spawns_spread_out() {
        let mut w = open_world();
        w.add_player(0, "a".into());
        w.add_player(1, "b".into());
        let d = len(sub(w.player(0).unwrap().pos, w.player(1).unwrap().pos));
        assert!((d - 24.0).abs() < 1e-3, "spawned {d} m apart");
        assert_eq!(w.player(0).unwrap().yaw, 1.5708);
        let events = w.drain_events();
        assert!(matches!(events[..], [GameEvent::Spawned { player: 0, .. }, GameEvent::Spawned { player: 1, .. }]), "{events:?}");
    }

    /// A 1 m step at z -7..-1 running up to a 3 m wall at z -8..-7, in
    /// front of a player at the origin facing -Z.
    const STEP_AND_WALL: &str = "\
lan-fps-map 1
name steps
bounds -20 -20 20 20
box -5 0 -7 5 1 -1
box -5 0 -8 5 3 -7
spawn 0 0 0 0
";

    fn walk(w: &mut World, seq: &mut u32, ticks: u32, buttons: u8) {
        for _ in 0..ticks {
            *seq += 1;
            w.push_input(0, Input { seq: *seq, move_y: 1.0, buttons, ..Default::default() });
            w.step();
        }
    }

    #[test]
    fn walls_block_and_steps_need_a_jump() {
        let mut w = map_world(STEP_AND_WALL);
        w.add_player(0, "a".into());
        let mut seq = 0;
        // Walking without jumping stops flush against the step.
        walk(&mut w, &mut seq, 30, 0);
        assert_eq!(pos(&w), [0.0, 0.0, -1.0 + PLAYER_HALF_WIDTH]);
        // Jumping climbs onto it, then the wall stops us on top.
        walk(&mut w, &mut seq, 60, BTN_JUMP);
        let p = pos(&w);
        assert_eq!(p[2], -7.0 + PLAYER_HALF_WIDTH);
        assert!(p[1] >= 1.0, "fell off the step: {p:?}");
    }

    /// Lanes to walk along -Z from z = 4:
    /// - x = 0: an 18 degree ramp from the floor at z = 0 up to the edge of a
    ///   platform (top y = 2) at z -6..-10.
    /// - x = 10: a 60 degree slab, rising out of the floor at z = 0.23.
    /// - x = -10: three 0.25 m stairs at z -1..0, -2..-1 and -3..-2.
    const SLOPES_MAP: &str = "\
lan-fps-map 1
name slopes
bounds -20 -20 20 20
box -3 0 -10 3 2 -6
box -2 0.6103 -6.2255 2 1.0103 0.099 0 0.32175 0
box 8 -0.2 -2 12 0.2 2 0 1.0472 0
box -12 0 -1 -8 0.25 0
box -12 0 -2 -8 0.5 -1
box -12 0 -3 -8 0.75 -2
spawn 0 0 4 0
";

    /// Walks forward for `ticks` facing `yaw`, checking the player stays
    /// on the ground every tick.
    fn walk_grounded(w: &mut World, seq: &mut u32, ticks: u32, yaw: f32) {
        for _ in 0..ticks {
            *seq += 1;
            w.push_input(0, input(*seq, 0.0, 1.0, yaw));
            w.step();
            let p = w.player(0).unwrap();
            assert!(p.vel_y == 0.0 && w.map.on_ground(p.pos), "left the ground at {:?}", p.pos);
        }
    }

    #[test]
    fn walks_up_and_down_a_ramp() {
        let mut w = map_world(SLOPES_MAP);
        w.add_player(0, "a".into());
        let mut seq = 0;
        // 12 m: up the ramp and onto the platform.
        walk_grounded(&mut w, &mut seq, 72, 0.0);
        assert_eq!(pos(&w)[1], 2.0);
        assert!((pos(&w)[2] + 8.0).abs() < 1e-3, "{:?}", pos(&w));
        // And back down to the floor.
        walk_grounded(&mut w, &mut seq, 72, std::f32::consts::PI);
        assert_eq!(pos(&w)[1], 0.0);
    }

    #[test]
    fn standing_on_a_ramp_doesnt_slide() {
        let mut w = map_world(SLOPES_MAP);
        w.add_player(0, "a".into());
        let mut seq = 0;
        walk_grounded(&mut w, &mut seq, 36, 0.0);
        let on_ramp = pos(&w);
        assert!(on_ramp[1] > 0.5 && on_ramp[1] < 1.5, "{on_ramp:?}");
        for _ in 0..30 {
            seq += 1;
            w.push_input(0, input(seq, 0.0, 0.0, 0.0));
            w.step();
        }
        assert_eq!(pos(&w), on_ramp);
    }

    #[test]
    fn steep_slopes_stop_walkers() {
        let mut w = map_world(SLOPES_MAP);
        w.add_player(0, "a".into());
        place(&mut w, 0, [10.0, 0.0, 4.0]);
        let mut seq = 0;
        walk(&mut w, &mut seq, 60, 0);
        // Stopped where the player's front edge meets the slab at the floor.
        let p = pos(&w);
        assert_eq!(p[1], 0.0);
        assert!((p[2] - 0.631).abs() < 0.01, "{p:?}");
    }

    #[test]
    fn walks_up_and_down_stairs() {
        let mut w = map_world(SLOPES_MAP);
        w.add_player(0, "a".into());
        place(&mut w, 0, [-10.0, 0.0, 4.0]);
        let mut seq = 0;
        walk_grounded(&mut w, &mut seq, 42, 0.0);
        assert_eq!(pos(&w)[1], 0.75);
        walk_grounded(&mut w, &mut seq, 42, std::f32::consts::PI);
        assert_eq!(pos(&w)[1], 0.0);
    }

    /// A 12 m wall at z = -5, turned 30 degrees about Y so its right end is
    /// farther away.
    const ANGLED_WALL: &str = "\
lan-fps-map 1
name wall
bounds -20 -20 20 20
box -6 0 -5.25 6 3 -4.75 0.5236 0 0
spawn 0 0 0 0
";

    #[test]
    fn slides_along_rotated_walls() {
        let mut w = map_world(ANGLED_WALL);
        w.add_player(0, "a".into());
        let mut seq = 0;
        walk(&mut w, &mut seq, 60, 0);
        // Walking straight at it, the player meets the wall after 4.08 m
        // (24.5 ticks), then slides off to the right along it at half speed:
        // 35.5 ticks * 1/12 m * cos 30 degrees = 2.56 m on X.
        let p = pos(&w);
        assert!((p[0] - 2.56).abs() < 0.01, "{p:?}");
        // The wall's face is 0.25 m out from its centre along (0.5, 0, 0.866)
        // and the player reaches 0.4 * (0.5 + 0.866) toward it.
        let gap = 0.5 * p[0] + 0.866 * (p[2] + 5.0) - 0.25 - 0.4 * (0.5 + 0.866);
        assert!(gap > -1e-3 && gap < 0.01, "{gap} m from the wall at {p:?}");
    }

    #[test]
    fn walls_stop_shots() {
        let mut w = map_world(STEP_AND_WALL);
        w.add_player(0, "a".into());
        w.add_player(1, "b".into());
        place(&mut w, 1, [0.0, 0.0, -10.0]);
        fire(&mut w, 1);
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH);
        let events = w.drain_events();
        let Some(GameEvent::Shot { end, hit: None, .. }) = events.iter().find(|e| matches!(e, GameEvent::Shot { .. })) else {
            panic!("{events:?}")
        };
        // Eye height clears the 1 m step; the 3 m wall stops it.
        assert!((end[2] + 7.0).abs() < 1e-4, "shot passed the wall's face at z -7: {end:?}");
    }

    #[test]
    fn no_damage_when_disabled() {
        let mut w = duel(10.0);
        w.damage_enabled = false;
        fire(&mut w, 1);
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH);
    }

    /// Shooter at z = 10 facing -Z, target at the origin.
    const LANE_MAP: &str = "\
lan-fps-map 1
name lane
bounds -20 -20 20 20
spawn 0 0 10 0
spawn 0 0 0 0
";

    /// Steps once with the target still (tick 1), then strafes the target
    /// along +X for `ticks` ticks, 1/6 m per tick. Returns the next input seq
    /// for the shooter.
    fn strafe(w: &mut World, ticks: u32) -> u32 {
        w.add_player(0, "shooter".into());
        w.add_player(1, "target".into());
        w.step();
        for seq in 1..=ticks {
            w.push_input(1, input(seq, 1.0, 0.0, 0.0));
            w.step();
        }
        w.drain_events();
        1
    }

    fn fire_seen(w: &mut World, seq: u32, view_tick: u32, view_frac: u8) -> Option<u8> {
        w.push_input(0, Input { seq, buttons: BTN_FIRE, view_tick, view_frac, ..Default::default() });
        w.step();
        w.drain_events().into_iter().find_map(|e| match e {
            GameEvent::Shot { hit, .. } => Some(hit),
            _ => None,
        })?
    }

    #[test]
    fn lag_compensation_hits_where_the_target_was_seen() {
        let mut w = map_world(LANE_MAP);
        let seq = strafe(&mut w, 6);
        assert!((w.player(1).unwrap().pos[0] - 1.0).abs() < 1e-4);
        // At tick 1 the target was still on the shooter's line.
        assert_eq!(fire_seen(&mut w, seq, 1, 0), Some(1));
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH - HEADSHOT_DAMAGE);
    }

    #[test]
    fn without_view_tick_shots_use_current_positions() {
        let mut w = map_world(LANE_MAP);
        let seq = strafe(&mut w, 6);
        assert_eq!(fire_seen(&mut w, seq, 0, 0), None);
    }

    #[test]
    fn lag_compensation_interpolates_between_ticks() {
        let mut w = map_world(LANE_MAP);
        let seq = strafe(&mut w, 6);
        // A level shot from eye height goes at the head, HEAD_RADIUS (0.2 m)
        // wide. At tick 2.5 the target was 0.25 m along the strafe, so the
        // shot misses; at tick 1.5 (0.083 m) it hits.
        assert_eq!(fire_seen(&mut w, seq, 2, 128), None);
        let mut w = map_world(LANE_MAP);
        let seq = strafe(&mut w, 6);
        assert_eq!(fire_seen(&mut w, seq, 1, 128), Some(1));
    }

    #[test]
    fn rewind_is_capped() {
        let mut w = map_world(LANE_MAP);
        let seq = strafe(&mut w, 30);
        // Tick 1 is beyond MAX_REWIND_TICKS; the shot is traced at the
        // oldest allowed tick instead, where the target was long gone.
        assert_eq!(fire_seen(&mut w, seq, 1, 0), None);
        assert_eq!(w.pose_at(1, 1.0).map(|p| p.pos[0] > 3.0), Some(true));
    }

    #[test]
    fn lag_compensation_ignores_targets_dead_then() {
        let mut w = map_world(LANE_MAP);
        w.add_player(0, "shooter".into());
        w.add_player(1, "target".into());
        let target = w.players[1].as_mut().unwrap();
        target.alive = false;
        target.respawn_tick = 1000;
        w.step();
        w.players[1].as_mut().unwrap().alive = true;
        w.step();
        w.drain_events();
        // Dead at tick 1, alive (and in the same place) from tick 2.
        assert_eq!(fire_seen(&mut w, 1, 1, 0), None);
        for seq in 2..=FIRE_INTERVAL_TICKS as u32 {
            w.push_input(0, Input { seq, ..Default::default() });
            w.step();
        }
        let seen = w.tick - 1;
        assert_eq!(fire_seen(&mut w, FIRE_INTERVAL_TICKS as u32 + 1, seen, 0), Some(1));
    }
}
