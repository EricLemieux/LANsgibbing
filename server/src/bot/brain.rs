//! A bot's mind. It learns about the game only from the server's messages,
//! as a client does, and sees only what's in front of it with nothing in
//! the way. Once a tick it decides an input: where to walk, where to look,
//! and when to shoot, reload, swap weapons or pick one up. Low on spare
//! rounds, it walks over a spawner of that weapon for more, and out of
//! grenades, over a grenade spawner. Now and then it lobs a grenade at
//! someone in range, and canny bots run from grenades. Hurt, it goes for a
//! health pack. Someone in a vehicle is a target like anyone else, aimed at
//! through the vehicle's boxes, and a vehicle bearing down is something to
//! step out of the way of. Now and then it gets into an empty vehicle and
//! drives it (see `drive`). In a mode with objectives it plays them: it
//! goes for the other team's flag, takes it home, returns its own or chases
//! whoever has it (a third of bots guard their base instead), heads for
//! conquest points its team doesn't hold, and hunts the turkey. The
//! objectives come first: the turkey, or whoever has its flag, gets shot
//! before anyone else in sight; hunting the turkey it leaves be anyone not
//! close; and anyone else in sight it shoots on the way to the objective
//! rather than stopping to fight. How well it does all that is its skill, from 0
//! (stands still) through 1 (walks about) to 10 (about as good as a person).
//!
//! Aim works like a hand on a mouse. The bot turns toward where it means to
//! look, as fast as its skill allows, and its view wobbles around that by an
//! amount it doesn't know about. It fires once it believes it's on target, so
//! the wobble decides whether the shot hits.

mod drive;

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use super::nav::{flat_dist, Nav};
use crate::map::{add, dot, len, scale, sub, Map, Vec3};
use crate::protocol::{
    EntityState, Input, LocalBox, Objectives, ServerMsg, VehicleKind, VehicleState, Weapon, BODY_HALF_WIDTH, BTN_CROUCH, BTN_FIRE,
    BTN_INTERACT, BTN_JUMP, BTN_RELOAD, BTN_SPRINT, BTN_SWAP, BTN_THROW, BTN_ZOOM, CROUCH_DROP, EYE_HEIGHT, GRAVITY,
    GRENADE_RADIUS, GRENADE_SPEED, HEAD_RADIUS, MAX_BOT_SKILL, MAX_HEALTH, MAX_PITCH, MAX_PLAYERS, MOVE_SPEED, PICKUP_RADIUS, PLAYER_HEIGHT, ROADKILL_SPEED, ROCKET_SPEED,
    SPLASH_RADIUS, TICK_RATE, VEHICLE_REACH,
};
use crate::rng::Rng;
use crate::sim::{aim_dir, eye_height, head_centre, move_on_foot, touches_health_pack, OnFoot};
use crate::vehicle;

const DT: f32 = 1.0 / TICK_RATE as f32;
const STEP: f32 = MOVE_SPEED * DT;
const SECOND: u32 = TICK_RATE as u32;
/// A bot keeps after a target this long after losing sight of it.
const LOSE_TICKS: u32 = SECOND;
/// It remembers a noise, or being shot at, this long.
const ALERT_TICKS: u32 = 4 * SECOND;
/// Anyone this close is noticed whichever way the bot faces (m).
const FEEL: f32 = 2.0;
/// The aim's wobble drifts back toward nothing over about this long (s).
const WOBBLE_TIME: f32 = 0.3;
/// Close enough to a waypoint to head for the next (m).
const ARRIVE: f32 = 0.35;
/// Ticks without getting closer to the next waypoint before trying again.
const STUCK_TICKS: u32 = SECOND;
/// Goals are dropped after this long, reached or not.
const WANDER_TICKS: u32 = 20 * SECOND;
const PICKUP_TICKS: u32 = 15 * SECOND;
const HUNT_TICKS: u32 = 10 * SECOND;
const OBJECTIVE_TICKS: u32 = 20 * SECOND;
/// An objective that's moved this far from where the bot was heading (a
/// carried flag, the turkey) gets a new route (m).
const OBJECTIVE_MOVED: f32 = 4.0;
/// Hunting the turkey, other players further than this are left be (m).
const DISTRACTION: f32 = 12.0;
/// This close to where the objective wants it, a bot fights from there
/// rather than walking on (m).
const HOLD: f32 = 2.0;
/// Weapons and health packs further than this aren't worth the walk (m).
const PICKUP_RANGE: f32 = 30.0;
/// A bot with this much health or less goes for a health pack.
const HURT: u8 = 60;
/// Empty vehicles further than this aren't worth the walk (m).
const BOARD_RANGE: f32 = 40.0;
/// After getting out, a bot leaves vehicles be this long.
const BOARD_AGAIN_TICKS: u32 = 20 * SECOND;
/// A vehicle this long (s) from passing this close (m) past the sides of a
/// player is one to get out of the way of.
const DODGE_SECS: f32 = 1.5;
const DODGE_GAP: f32 = 1.5;
/// Targets this far off on X and Z are in range for a grenade (m).
const LOB_RANGE: [f32; 2] = [7.0, 20.0];
/// A throw it hasn't got its aim round to in this long is given up.
const LOB_TICKS: u32 = SECOND;
/// It throws once its aim is this close to the throw's (rad).
const LOB_AIM: f32 = 0.04;
/// A grenade bounces and rolls on about a third as far again as it flew,
/// so it's thrown to land this share of the way to the target.
const LOB_SHORT: f32 = 0.7;

/// What a skill level means in practice.
#[derive(Debug, Clone, Copy)]
pub struct Skill {
    pub level: u8,
    /// Walks about (1 and up).
    moves: bool,
    /// Shoots people (2 and up).
    fights: bool,
    /// Ticks from someone coming into view to going for them.
    reaction: u32,
    /// In a fight: the fastest it turns (rad/s), how fast it closes in on
    /// its mark (the gap shrinks by a factor of e every 1/`snap` s), and the
    /// share of a moving target's sweep across its view it follows without
    /// thinking.
    turn: f32,
    snap: f32,
    track: f32,
    /// How fast it turns just looking about (rad/s).
    look: f32,
    /// Spread of the aim's wobble (rad).
    wobble: f32,
    /// It fires once it thinks its aim is within this many times the
    /// radius of what it's aiming at.
    tolerance: f32,
    /// Chance of aiming at a new target's head rather than their body.
    head: f32,
    /// Fewest ticks between clicks of a pistol or sniper.
    click: u32,
    /// Half the angle it sees across (rad).
    fov: f32,
    /// Hears shots this close (m); 0 for not at all.
    hearing: f32,
    /// Share of a fight spent crouched and still, and of the rest spent
    /// strafing.
    duck: f32,
    strafe: f32,
    /// Sprints along its route when there's nobody to shoot (4 and up).
    sprints: bool,
    /// Jumps about in a fight.
    hops: bool,
    /// Goes for better weapons, and swaps to suit the range.
    arms: bool,
    /// Goes for a health pack when hurt (3 and up).
    heals: bool,
    /// Share of a target's movement it leads rockets by.
    lead: f32,
    /// Keeps clear of its own rocket blasts, keeps its distance, goes
    /// looking for people it's lost sight of or heard, and steps out of the
    /// way of vehicles.
    canny: bool,
    /// Drives cars and tanks (3 and up), and flies planes (5 and up).
    drives: bool,
    flies: bool,
    /// Chance of making for an empty vehicle nearby rather than wandering.
    boards: f32,
    /// Chance a second of throwing a grenade at a target in range (3 and up).
    throws: f32,
}

impl Skill {
    pub fn new(level: u8) -> Self {
        let level = level.min(MAX_BOT_SKILL);
        // 0 at level 2, the first that fights, up to 1 at the top.
        let t = ((level as f32 - 2.0) / (MAX_BOT_SKILL as f32 - 2.0)).clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        Skill {
            level,
            moves: level >= 1,
            fights: level >= 2,
            reaction: (lerp(0.9, 0.25) * TICK_RATE as f32).round() as u32,
            turn: lerp(3.0, 14.0),
            snap: lerp(6.7, 27.5),
            track: lerp(0.0, 0.9),
            look: lerp(2.5, 6.0),
            // Geometric, so the middle levels are already fair shots.
            wobble: 0.09 * (0.015f32 / 0.09).powf(t),
            tolerance: lerp(2.5, 0.7),
            head: t * t,
            click: (lerp(0.33, 0.13) * TICK_RATE as f32).round() as u32,
            fov: lerp(50.0, 75.0).to_radians(),
            hearing: if level >= 3 { lerp(15.0, 45.0) } else { 0.0 },
            strafe: if level >= 4 { lerp(0.4, 0.95) } else { 0.0 },
            duck: if level >= 5 { lerp(0.15, 0.35) } else { 0.0 },
            sprints: level >= 4,
            hops: level >= 7,
            arms: level >= 3,
            heals: level >= 3,
            lead: if level >= 5 { t } else { 0.0 },
            canny: level >= 4,
            drives: level >= 3,
            flies: level >= 5,
            boards: if level >= 3 { 0.4 } else { 0.0 },
            throws: if level >= 3 { lerp(0.1, 0.35) } else { 0.0 },
        }
    }
}

/// Another player as the bot knows them.
struct Seen {
    now: EntityState,
    /// From the last two snapshots (m/s).
    vel: Vec3,
    /// When they came into view, while they're in it.
    in_view_since: Option<u32>,
    /// When they were last in view, and where.
    last_seen: Option<(u32, Vec3)>,
}

/// A vehicle as the bot knows it.
struct SeenVehicle {
    now: VehicleState,
    /// From the last two snapshots (m/s).
    vel: Vec3,
}

/// Something to look at: where a shot came from, or a noise.
#[derive(Debug, Clone, Copy)]
struct Alert {
    pos: Vec3,
    tick: u32,
    /// The shot was at us.
    shot: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Why {
    Wander,
    /// The weapon at this spawner.
    Pickup(usize),
    /// This health pack.
    Heal(usize),
    /// Someone seen or heard there.
    Hunt,
    /// This empty vehicle, to drive it.
    Board(u8),
    /// Wherever the mode's objectives want it (see `objective`).
    Objective,
}

/// How the bot moves on one input: `walk` is a world X/Z direction up to 1
/// long.
#[derive(Debug, Clone, Copy, Default)]
struct Legs {
    walk: [f32; 2],
    jump: bool,
    sprint: bool,
    crouch: bool,
}

impl Legs {
    fn walk(walk: [f32; 2]) -> Self {
        Legs { walk, ..Default::default() }
    }

    fn buttons(&self) -> u16 {
        let bit = |on: bool, b: u16| if on { b } else { 0 };
        bit(self.jump, BTN_JUMP) | bit(self.sprint, BTN_SPRINT) | bit(self.crouch, BTN_CROUCH)
    }
}

/// Where the bot is walking to, and why.
#[derive(Debug, Clone, Copy)]
struct Goal {
    node: u32,
    until: u32,
    why: Why,
}

/// The way to the goal, as nav nodes.
#[derive(Default)]
struct Route {
    goal: Option<u32>,
    nodes: Vec<u32>,
    /// The node being walked to.
    next: usize,
    /// The nearest it's been to that node, and when it got there.
    best: f32,
    progress: u32,
    /// When it last walked this route. Anything else it did since, like
    /// fighting, moved it off.
    walked: u32,
}

pub struct Brain {
    id: u8,
    skill: Skill,
    rng: Rng,
    map: Option<Arc<Map>>,
    nav: Option<Arc<Nav>>,
    /// The newest snapshot's tick.
    tick: u32,
    players: [Option<Seen>; MAX_PLAYERS],
    /// Everyone's team, from the scoreboard. Teammates aren't targets.
    teams: [Option<u8>; MAX_PLAYERS],
    vehicles: Vec<SeenVehicle>,
    pickups: Vec<Option<Weapon>>,
    /// Whether each health pack is there.
    health_packs: Vec<bool>,
    /// The mode's flags, points and turkey, from the newest snapshot.
    objectives: Objectives,
    /// Where every grenade on its way is, from the newest snapshot.
    grenades: Vec<Vec3>,
    /// A grenade throw at this target under way, given up on this tick.
    lob: Option<(u8, u32)>,
    /// Where it means to look (yaw, pitch), and the wobble on top.
    aim: [f32; 2],
    wobble: [f32; 2],
    /// This tick's wobble, as a multiple of the skill's.
    shake: f32,
    target: Option<u8>,
    /// Aiming at the target's head rather than their body.
    head: bool,
    /// Where it last meant to look at the target, to follow them across.
    last_mark: Option<(u8, [f32; 2])>,
    alert: Option<Alert>,
    goal: Option<Goal>,
    route: Route,
    /// Times in a row it got stuck on the way to the goal.
    stuck: u32,
    /// Weapon spawners it found no way to, and the tick it'll try again.
    out_of_reach: Vec<(usize, u32)>,
    /// What it's doing at the wheel.
    drive: drive::Drive,
    /// When it last got out of a vehicle.
    left_vehicle: Option<u32>,
    /// -1, 0 or 1: strafing left, standing or strafing right, until the
    /// tick after, and whether standing is crouched.
    strafe: f32,
    strafe_until: u32,
    duck: bool,
    /// What it sent last tick.
    buttons: u16,
    last_click: u32,
    last_swap: u32,
}

impl Brain {
    pub fn new(id: u8, level: u8, seed: u64) -> Self {
        Self {
            id,
            skill: Skill::new(level),
            rng: Rng::new(seed),
            map: None,
            nav: None,
            tick: 0,
            players: Default::default(),
            teams: [None; MAX_PLAYERS],
            vehicles: Vec::new(),
            pickups: Vec::new(),
            health_packs: Vec::new(),
            objectives: Objectives::default(),
            grenades: Vec::new(),
            lob: None,
            aim: [0.0; 2],
            wobble: [0.0; 2],
            shake: 1.0,
            target: None,
            head: false,
            last_mark: None,
            alert: None,
            goal: None,
            route: Route::default(),
            stuck: 0,
            out_of_reach: Vec::new(),
            drive: drive::Drive::default(),
            left_vehicle: None,
            strafe: 0.0,
            strafe_until: 0,
            duck: false,
            buttons: 0,
            last_click: 0,
            last_swap: 0,
        }
    }

    pub fn skill(&self) -> u8 {
        self.skill.level
    }

    pub fn set_skill(&mut self, level: u8) {
        self.skill = Skill::new(level);
    }

    /// A new map. Until `set_nav` the bot can look and shoot but not walk.
    pub fn set_map(&mut self, map: Arc<Map>) {
        self.map = Some(map);
        self.nav = None;
        self.forget_plans();
        self.drive = drive::Drive::default();
    }

    pub fn set_nav(&mut self, nav: Arc<Nav>) {
        self.nav = Some(nav);
        self.forget_plans();
    }

    pub fn has_nav(&self) -> bool {
        self.nav.is_some()
    }

    /// Takes in a message from the server.
    pub fn handle(&mut self, msg: &ServerMsg) {
        match msg {
            ServerMsg::Snapshot { tick, entities, vehicles, objectives, grenades, .. } if *tick > self.tick => {
                self.objectives = objectives.clone();
                self.grenades = grenades.iter().map(|g| g.pos).collect();
                self.on_snapshot(*tick, entities, vehicles);
            }
            ServerMsg::Spawned { player_id, yaw, .. } if *player_id == self.id => {
                self.aim = [*yaw, 0.0];
                self.forget_fight();
                self.forget_plans();
                self.drive = drive::Drive::default();
            }
            ServerMsg::Killed { victim, .. } => {
                if *victim == self.id {
                    self.forget_fight();
                    self.forget_plans();
                    self.drive = drive::Drive::default();
                } else if self.target == Some(*victim) {
                    self.target = None;
                }
            }
            ServerMsg::Scoreboard { rows, .. } => {
                self.teams = [None; MAX_PLAYERS];
                for row in rows {
                    self.teams[row.player_id as usize] = row.team;
                }
                if self.target.is_some_and(|t| !self.enemy(t)) {
                    self.target = None;
                }
            }
            ServerMsg::ShotFired { shooter, origin, end, hit, vehicle, .. } if self.enemy(*shooter) => {
                let mine = self.me().and_then(|me| me.vehicle);
                if *hit == Some(self.id) || vehicle.is_some() && *vehicle == mine {
                    self.alert = Some(Alert { pos: *origin, tick: self.tick, shot: true });
                } else if self.hears(*origin) || self.near_line(*origin, *end) {
                    self.notice(*origin);
                }
            }
            ServerMsg::RocketFired { shooter, origin, .. } if self.enemy(*shooter) && self.hears(*origin) => {
                self.notice(*origin);
            }
            ServerMsg::Pickups { weapons, health, .. } => {
                (self.pickups, self.health_packs) = (weapons.clone(), health.clone());
            }
            ServerMsg::PlayerLeft { player_id } => {
                self.players[*player_id as usize] = None;
                if self.target == Some(*player_id) {
                    self.target = None;
                }
            }
            _ => {}
        }
    }

    /// The input for the next tick. The caller sets `seq`.
    pub fn think(&mut self) -> Input {
        let Some(me) = self.me() else { return self.output([0.0; 2], 0) };
        if !me.alive || !self.skill.moves || self.map.is_none() {
            self.target = None;
            return self.output([0.0; 2], 0);
        }
        let map = self.map.clone().unwrap();
        if self.alert.is_some_and(|a| self.tick.wrapping_sub(a.tick) > ALERT_TICKS) {
            self.alert = None;
        }
        if me.vehicle.is_some() {
            return self.ride(&me, &map);
        }
        if self.drive.riding() {
            self.drive = drive::Drive::default();
            self.left_vehicle = Some(self.tick);
            self.forget_plans();
        }
        let held = me.weapons[me.active_slot as usize];
        let eye = add(me.pos, [0.0, eye_height(me.crouched), 0.0]);
        let range = held.unwrap_or(Weapon::Pistol).stats().range;
        self.perceive(&map, eye, self.skill.fov, range, true);
        let target = if self.skill.fights { self.choose_target(&me) } else { None };
        let fighting = target.and_then(|t| self.visible(t));
        let armoured = target.and_then(|t| self.players[t as usize].as_ref()).is_some_and(|s| s.now.vehicle.is_some());

        let legs = self.steer(&me, &map, fighting);
        let walk = legs.walk;
        let fight = fighting.map(|pos| (flat_dist(pos, me.pos), armoured));
        let mut buttons = legs.buttons() | self.handle_weapons(&me, &map, fight);
        if let Some(Goal { why: Why::Board(v), .. }) = self.goal
            && fighting.is_none()
            && buttons & (BTN_SWAP | BTN_INTERACT) == 0
            && self.in_reach(&me, v)
        {
            buttons |= self.press(BTN_INTERACT);
        }
        // With someone in sight to shoot, aim down the sights, for shots that
        // go where they aim (and no sprinting).
        // A flag carrier shoots from the hip, so as not to slow down.
        if fighting.is_some() && !self.carrying() {
            buttons |= BTN_ZOOM;
        }
        // Shots leave from where this input puts our eye, going by where it
        // looks now.
        let yaw = self.view()[0];
        let [mx, my] = view_frame(walk, yaw);
        let feet = OnFoot { pos: me.pos, vel_y: me.vel_y, crouched: me.crouched };
        let next = move_on_foot(&map, feet, yaw, mx, my, buttons);
        let eye = add(next.pos, [0.0, eye_height(next.crouched), 0.0]);
        if self.lob.is_some_and(|(t, until)| target != Some(t) || self.tick >= until || me.grenades == 0) {
            self.lob = None;
        }
        if let (Some(t), Some((dist, false))) = (target, fight)
            && self.lob.is_none()
            && me.grenades > 0
            && (LOB_RANGE[0]..LOB_RANGE[1]).contains(&dist)
            && self.rng.chance(self.skill.throws * DT)
        {
            self.lob = Some((t, self.tick + LOB_TICKS));
        }
        match target {
            Some(t) if self.lob.is_some() => {
                if self.lob_at(eye, t) {
                    buttons |= self.press(BTN_THROW);
                    self.lob = None;
                }
            }
            Some(t) => {
                let rocket = held.filter(|w| w.stats().rocket).map(|_| ROCKET_SPEED);
                let clear = if rocket.is_some() && self.skill.canny { SPLASH_RADIUS + 1.0 } else { 0.0 };
                // Swapping and firing on one input would fire the new weapon
                // with the old one's aim.
                if self.aim_at(&map, eye, t, rocket, clear) && held.is_some() && buttons & BTN_SWAP == 0 {
                    buttons |= self.trigger(&me);
                }
            }
            None => self.look_around(eye, walk),
        }
        // Sprinting holds fire and throws.
        if buttons & (BTN_FIRE | BTN_THROW) != 0 {
            buttons &= !BTN_SPRINT;
        }
        self.output(walk, buttons)
    }

    /// Turns toward where a grenade has to leave to land just short of
    /// target `t`, which then rolls on toward them. True once the aim is
    /// there. A target out of a throw's reach ends the throw.
    fn lob_at(&mut self, eye: Vec3, t: u8) -> bool {
        self.last_mark = None;
        let Some(pos) = self.players[t as usize].as_ref().map(|s| s.now.pos) else { return false };
        let d = sub(pos, eye);
        let Some(pitch) = lob_pitch(d[0].hypot(d[2]) * LOB_SHORT, d[1]) else {
            self.lob = None;
            return false;
        };
        let want = [yaw_of(d), pitch];
        self.turn(want, self.skill.turn, self.skill.snap);
        wrap(want[0] - self.aim[0]).hypot(want[1] - self.aim[1]) <= LOB_AIM
    }

    fn me(&self) -> Option<EntityState> {
        self.players[self.id as usize].as_ref().map(|s| s.now)
    }

    /// True for anyone else not on our team.
    fn enemy(&self, id: u8) -> bool {
        let (mine, theirs) = (self.teams[self.id as usize], self.teams.get(id as usize).copied().flatten());
        id != self.id && (mine.is_none() || mine != theirs)
    }

    /// Where a player is now, if the bot can see them.
    fn visible(&self, id: u8) -> Option<Vec3> {
        let s = self.players[id as usize].as_ref()?;
        s.in_view_since.map(|_| s.now.pos)
    }

    fn on_snapshot(&mut self, tick: u32, entities: &[EntityState], vehicles: &[VehicleState]) {
        // Snapshots are unreliable, so an old one can come late.
        if tick <= self.tick {
            return;
        }
        let gap = tick - self.tick;
        let mut present = [false; MAX_PLAYERS];
        for e in entities {
            let id = e.player_id as usize;
            present[id] = true;
            match &mut self.players[id] {
                Some(s) => {
                    let moved = s.now.alive && e.alive && gap <= SECOND / 10;
                    s.vel = if moved { scale(sub(e.pos, s.now.pos), TICK_RATE as f32 / gap as f32) } else { [0.0; 3] };
                    s.now = *e;
                }
                slot => *slot = Some(Seen { now: *e, vel: [0.0; 3], in_view_since: None, last_seen: None }),
            }
        }
        for (id, slot) in self.players.iter_mut().enumerate() {
            if !present[id] {
                *slot = None;
            }
        }
        let mut seen = Vec::with_capacity(vehicles.len());
        for v in vehicles {
            let last = self.vehicles.iter().find(|s| s.now.id == v.id).filter(|_| gap <= SECOND / 10);
            let vel = last.map_or([0.0; 3], |s| scale(sub(v.pos, s.now.pos), TICK_RATE as f32 / gap as f32));
            seen.push(SeenVehicle { now: *v, vel });
        }
        self.vehicles = seen;
        self.tick = tick;
    }

    fn forget_fight(&mut self) {
        self.target = None;
        self.alert = None;
        self.last_mark = None;
    }

    fn forget_plans(&mut self) {
        self.goal = None;
        self.route = Route::default();
        self.stuck = 0;
    }

    fn hears(&self, at: Vec3) -> bool {
        self.me().is_some_and(|me| me.alive && len(sub(at, me.pos)) < self.skill.hearing)
    }

    /// A shot that passed within a couple of metres of us, which anyone
    /// would notice.
    fn near_line(&self, from: Vec3, to: Vec3) -> bool {
        let Some(me) = self.me().filter(|me| me.alive) else { return false };
        let chest = add(me.pos, [0.0, 1.0, 0.0]);
        let line = sub(to, from);
        let t = (dot(sub(chest, from), line) / dot(line, line).max(1e-6)).clamp(0.0, 1.0);
        len(sub(chest, add(from, scale(line, t)))) < FEEL
    }

    /// Notes a noise to look at, unless something more pressing is on.
    fn notice(&mut self, pos: Vec3) {
        if self.alert.is_none_or(|a| !a.shot) {
            self.alert = Some(Alert { pos, tick: self.tick, shot: false });
        }
    }

    /// Which enemies are in view from `eye`: within `fov` of where it looks,
    /// or very close, nearer than `range`, with nothing in the way of their
    /// head or chest (or in a vehicle, of its boxes). Only with `vehicles`
    /// does it count anyone in one, and never a vehicle with a teammate in.
    fn perceive(&mut self, map: &Map, eye: Vec3, fov: f32, range: f32, vehicles: bool) {
        let [yaw, pitch] = self.view();
        let view = aim_dir(yaw, pitch);
        let tick = self.tick;
        let marks: [Option<[Vec3; 2]>; MAX_PLAYERS] = std::array::from_fn(|id| {
            let s = self.players[id].as_ref()?;
            let open = match s.now.vehicle {
                None => true,
                Some(v) => vehicles && !self.friend_in(v),
            };
            (self.enemy(id as u8) && s.now.alive && open).then(|| self.marks(&s.now, s.now.pos).map(|(m, _)| m))
        });
        for (id, slot) in self.players.iter_mut().enumerate() {
            let Some(s) = slot.as_mut() else { continue };
            if marks[id].is_some_and(|m| sees(map, eye, view, fov, range, m)) {
                s.in_view_since.get_or_insert(tick);
                s.last_seen = Some((tick, s.now.pos));
            } else {
                s.in_view_since = None;
            }
        }
    }

    /// Keeps after the current target while it's in view or only just
    /// lost, or else takes the nearest player it's had time to react to.
    /// The mode's prey (see `prey`) comes before anyone else once it's had
    /// time to react to them, and hunting a turkey, nobody else counts
    /// unless they're close.
    fn choose_target(&mut self, me: &EntityState) -> Option<u8> {
        let tick = self.tick;
        if let Some(t) = self.target {
            let s = self.players[t as usize].as_ref();
            let alive = s.is_some_and(|s| s.now.alive);
            let last_seen = s.and_then(|s| s.last_seen);
            if !alive || last_seen.is_none_or(|(at, _)| tick.wrapping_sub(at) > LOSE_TICKS) {
                self.target = None;
                // Go and look where they were.
                if let Some((_, pos)) = last_seen.filter(|_| alive && self.skill.canny) {
                    self.notice(add(pos, [0.0, EYE_HEIGHT, 0.0]));
                }
            }
        }
        let reaction = self.skill.reaction;
        let ready = |s: &Option<Seen>| s.as_ref().and_then(|s| s.in_view_since).is_some_and(|at| tick.wrapping_sub(at) >= reaction);
        let prey = self.prey();
        let prey_ready = prey.filter(|&p| ready(&self.players[p as usize]));
        if self.target.is_some_and(|t| self.visible(t).is_some()) && (prey_ready.is_none() || self.target == prey_ready) {
            return self.target;
        }
        let picky = prey.is_some() && self.objectives.turkey.is_some();
        let ready = prey_ready.map(|p| (0.0, p)).or_else(|| {
            self.players
                .iter()
                .enumerate()
                .filter(|&(id, s)| id != self.id as usize && ready(s))
                .filter_map(|(id, s)| Some((len(sub(s.as_ref()?.now.pos, me.pos)), id as u8)))
                .filter(|&(d, _)| !picky || d <= DISTRACTION)
                .min_by(|a, b| a.0.total_cmp(&b.0))
        });
        if let Some((_, id)) = ready
            && self.target != Some(id)
        {
            self.target = Some(id);
            self.head = self.rng.chance(self.skill.head);
        }
        self.target
    }

    /// Turns toward target `t` and says whether to shoot from `eye`: the bot
    /// believes its aim is on them, it can see them, and they're at least
    /// `clear` away. `rocket` is how fast its shots fly if they're rockets.
    fn aim_at(&mut self, map: &Map, eye: Vec3, t: u8, rocket: Option<f32>, clear: f32) -> bool {
        let Some(s) = self.players[t as usize].as_ref() else { return false };
        let in_view = s.in_view_since.is_some();
        let pos = if in_view { s.now.pos } else { s.last_seen.map_or(s.now.pos, |(_, p)| p) };
        let (vel, grounded) = (s.vel, s.now.vel_y == 0.0 && s.now.vehicle.is_none());
        let [head, chest] = self.marks(&s.now, pos);
        let dist = len(sub(chest.0, eye)).max(0.5);
        let marks = if let Some(speed) = rocket {
            // Rockets aren't lag compensated and take a while to get there,
            // so lead the target. At their feet the blast gets them even on
            // a near miss, but from further off a shot that low only grazes
            // the ground, and a little high or low lands far off.
            let ahead = scale(vel, self.skill.lead * (dist / speed + DT));
            let low = if self.skill.canny && grounded && dist < 20.0 {
                [pos[0] + ahead[0], (pos[1] + ahead[1]).max(0.0) + 0.15, pos[2] + ahead[2]]
            } else {
                add(chest.0, ahead)
            };
            [(low, chest.1.max(1.0)), (add(chest.0, ahead), chest.1.max(1.0))]
        } else if self.head {
            [head, chest]
        } else {
            [chest, head]
        };
        // Whichever of the two isn't behind cover.
        let open = |m: Vec3| {
            let d = sub(m, eye);
            let l = len(d);
            l < 1e-3 || map.raycast(eye, scale(d, 1.0 / l), l) >= l - 0.05
        };
        let (mark, radius) = marks.into_iter().find(|&(m, _)| open(m)).unwrap_or(marks[0]);
        let d = sub(mark, eye);
        let want = [yaw_of(d), pitch_of(d)];
        // Follow a target sweeping across the view, as a hand does.
        if let Some((id, last)) = self.last_mark
            && id == t
        {
            self.aim[0] += wrap(want[0] - last[0]) * self.skill.track;
            self.aim[1] += (want[1] - last[1]) * self.skill.track;
        }
        self.last_mark = Some((t, want));
        self.turn(want, self.skill.turn, self.skill.snap);
        // Fast-moving targets are harder to stay on.
        let across = len(sub(vel, scale(d, dot(vel, d) / dot(d, d).max(1e-6))));
        self.shake = 1.0 + 2.0 * across / dist;

        let off = wrap(want[0] - self.aim[0]).hypot(want[1] - self.aim[1]);
        let sure = off <= radius / dist * self.skill.tolerance;
        in_view && sure && dist >= clear && open(mark)
    }

    /// Where to aim at player `e` if they were at `pos`, and how far off a
    /// shot can be: their head and chest, or in a vehicle its body and top.
    fn marks(&self, e: &EntityState, pos: Vec3) -> [(Vec3, f32); 2] {
        if let Some(v) = e.vehicle.and_then(|v| self.vehicle(v)) {
            return vehicle_marks(&v.now).map(|(m, r)| (add(m, sub(pos, e.pos)), r));
        }
        let low = if e.crouched { CROUCH_DROP } else { 0.0 };
        let head = head_centre(pos, e.yaw, e.sprinting, e.crouched);
        [(head, HEAD_RADIUS), (add(pos, [0.0, 1.0 - low, 0.0]), BODY_HALF_WIDTH)]
    }

    /// Fire for this input: held for automatic weapons, or a click when
    /// the weapon's ready and it isn't too soon after the last.
    fn trigger(&mut self, me: &EntityState) -> u16 {
        let slot = me.active_slot as usize;
        let Some(w) = me.weapons[slot] else { return 0 };
        if w.stats().automatic {
            return BTN_FIRE;
        }
        // The server counts the cooldown down before firing.
        let ready = me.cooldowns[slot] <= 1;
        if ready && self.buttons & BTN_FIRE == 0 && self.tick.wrapping_sub(self.last_click) >= self.skill.click {
            self.last_click = self.tick;
            return BTN_FIRE;
        }
        0
    }

    /// With nobody to shoot, look toward trouble, or where it's walking.
    fn look_around(&mut self, eye: Vec3, walk: [f32; 2]) {
        self.last_mark = None;
        if let Some(a) = self.alert {
            let d = sub(a.pos, eye);
            let rate = if a.shot { self.skill.turn } else { self.skill.look };
            self.turn([yaw_of(d), pitch_of(d)], rate, 10.7);
        } else if walk[0].hypot(walk[1]) > 0.1 {
            self.turn([yaw_of([walk[0], 0.0, walk[1]]), 0.0], self.skill.look, 6.7);
        }
    }

    /// Turns the aim toward `want`, closing the gap at `snap` (see
    /// `Skill::snap`) but no faster than `rate` (rad/s).
    fn turn(&mut self, want: [f32; 2], rate: f32, snap: f32) {
        let dy = wrap(want[0] - self.aim[0]);
        let dp = want[1] - self.aim[1];
        let off = dy.hypot(dp);
        if off < 1e-6 {
            return;
        }
        let k = (off * (1.0 - (-snap * DT).exp())).min(rate * DT) / off;
        self.aim = [wrap(self.aim[0] + dy * k), (self.aim[1] + dp * k).clamp(-MAX_PITCH, MAX_PITCH)];
    }

    /// How to move this tick. `fighting` is where the target is, while in
    /// view.
    fn steer(&mut self, me: &EntityState, map: &Map, fighting: Option<Vec3>) -> Legs {
        if self.skill.canny
            && let Some(away) = self.dodge_vehicles(me, map).or_else(|| self.flee_grenades(me, map))
        {
            return Legs { walk: away, sprint: fighting.is_none() && self.skill.sprints, ..Default::default() };
        }
        let Some(nav) = self.nav.clone() else { return Legs::default() };
        if let Some(enemy) = fighting {
            // Someone in the way of the objective gets shot on the move, or
            // from the spot it wants, not squared up to.
            if let Some(spot) = self.objective(me).filter(|_| self.target != self.prey()) {
                let (dx, dz) = (spot[0] - me.pos[0], spot[2] - me.pos[2]);
                let d = dx.hypot(dz);
                if d <= HOLD {
                    return if d > 0.5 { Legs::walk([dx / d, dz / d]) } else { Legs::default() };
                }
                self.pick_goal(me, &nav);
                if let Some(goal) = self.goal.filter(|g| g.why == Why::Objective)
                    && let Some(legs) = self.follow(me, map, &nav, goal.node)
                {
                    return legs;
                }
            }
            return self.dodge(me, map, &nav, enemy);
        }
        self.pick_goal(me, &nav);
        let Some(goal) = self.goal else { return Legs::default() };
        if let Some(legs) = self.follow(me, map, &nav, goal.node) {
            return legs;
        }
        // There, or there's no way there. Beside a weapon, wait for the
        // pickup; beside a health pack, step onto it; after a noise, it's
        // been looked into.
        match goal.why {
            Why::Pickup(i) if map.weapons.get(i).is_some_and(|w| len(sub(w.pos, me.pos)) <= PICKUP_RADIUS) => {}
            // Somewhere a spawn leads but nowhere from here does, like a
            // ledge too high to climb: leave it be for a while.
            Why::Pickup(i) => {
                self.out_of_reach.retain(|&(_, until)| self.tick < until);
                self.out_of_reach.push((i, self.tick + PICKUP_TICKS));
                self.goal = None;
            }
            Why::Heal(i) if let Some(&pack) = map.health_packs.get(i) => {
                let (dx, dz) = (pack[0] - me.pos[0], pack[2] - me.pos[2]);
                let d = dx.hypot(dz);
                if d > 0.1 {
                    return Legs::walk([dx / d, dz / d]);
                }
                self.goal = None;
            }
            Why::Hunt => (self.goal, self.alert) = (None, None),
            // Right onto it, and stay there: a conquest point holds while
            // it's stood on, and a flag base is guarded by standing at it.
            Why::Objective => {
                if let Some(spot) = self.objective(me) {
                    let (dx, dz) = (spot[0] - me.pos[0], spot[2] - me.pos[2]);
                    let d = dx.hypot(dz);
                    if d > 0.5 {
                        return Legs::walk([dx / d, dz / d]);
                    }
                }
            }
            // Right up to it, so interact reaches it.
            Why::Board(v) if let Some(car) = self.vehicle(v) => {
                let (dx, dz) = (car.now.pos[0] - me.pos[0], car.now.pos[2] - me.pos[2]);
                let d = dx.hypot(dz);
                if d > 0.3 {
                    return Legs::walk([dx / d, dz / d]);
                }
            }
            _ => self.goal = None,
        }
        Legs::default()
    }

    /// Which way to step to get out of the path of a vehicle fast enough to
    /// run us over, if one's coming.
    fn dodge_vehicles(&self, me: &EntityState, map: &Map) -> Option<[f32; 2]> {
        let middle = add(me.pos, [0.0, PLAYER_HEIGHT / 2.0, 0.0]);
        let mut worst: Option<(f32, [f32; 2])> = None;
        for v in &self.vehicles {
            let u = [v.vel[0], v.vel[2]];
            let speed = u[0].hypot(u[1]);
            if speed < ROADKILL_SPEED * 0.8 || (v.now.pos[1] - middle[1]).abs() > 4.0 {
                continue;
            }
            // Where it passes nearest, going straight on.
            let r = [middle[0] - v.now.pos[0], middle[2] - v.now.pos[2]];
            let t = (r[0] * u[0] + r[1] * u[1]) / (speed * speed);
            let side = [r[0] - u[0] * t, r[1] - u[1] * t];
            let gap = side[0].hypot(side[1]);
            if !(0.0..DODGE_SECS).contains(&t) || gap > vehicle_half_width(v.now.kind) + DODGE_GAP {
                continue;
            }
            // Away from its line, or to its left when dead ahead of it.
            let away = if gap > 0.1 { [side[0] / gap, side[1] / gap] } else { [-u[1] / speed, u[0] / speed] };
            if worst.is_none_or(|(w, _)| t < w) {
                worst = Some((t, away));
            }
        }
        let (_, away) = worst?;
        let back = [-away[0], -away[1]];
        Some(if clear_ahead(map, me, away) || !clear_ahead(map, me, back) { away } else { back })
    }

    /// The way out of the blast of the nearest grenade close enough to hurt,
    /// if any: straight away from it, or else to one side.
    fn flee_grenades(&self, me: &EntityState, map: &Map) -> Option<[f32; 2]> {
        let near = |g: &&Vec3| len(sub(**g, me.pos)) < GRENADE_RADIUS;
        let g = self.grenades.iter().filter(near).min_by(|a, b| len(sub(**a, me.pos)).total_cmp(&len(sub(**b, me.pos))))?;
        let (dx, dz) = (me.pos[0] - g[0], me.pos[2] - g[2]);
        let d = dx.hypot(dz);
        let away = if d > 0.1 { [dx / d, dz / d] } else { [1.0, 0.0] };
        [away, [-away[1], away[0]], [away[1], -away[0]]].into_iter().find(|&dir| clear_ahead(map, me, dir))
    }

    /// Moving in a fight. The lower levels stand and shoot. Better bots
    /// close in or back off to suit their weapon, strafe, crouch while they
    /// stand, and hop.
    fn dodge(&mut self, me: &EntityState, map: &Map, nav: &Nav, enemy: Vec3) -> Legs {
        if !self.skill.canny {
            return Legs::default();
        }
        let (dx, dz) = (enemy[0] - me.pos[0], enemy[2] - me.pos[2]);
        let dist = dx.hypot(dz).max(1e-3);
        let dir = [dx / dist, dz / dist];
        let range = match me.weapons[me.active_slot as usize] {
            Some(Weapon::Sniper) => 25.0,
            Some(Weapon::Rocket) => 12.0,
            Some(Weapon::Rifle) => 12.0,
            Some(Weapon::Shotgun) => 8.0,
            _ => 9.0,
        };
        let mut walk = [0.0; 2];
        if dist > range + 5.0 {
            if let Some(legs) = nav.nearest(enemy).and_then(|node| self.follow(me, map, nav, node)) {
                walk = legs.walk;
            }
        } else if dist < range - 4.0 && clear_ahead(map, me, [-dir[0], -dir[1]]) {
            walk = [-dir[0], -dir[1]];
        }
        if self.tick >= self.strafe_until {
            self.duck = self.rng.chance(self.skill.duck);
            self.strafe = match !self.duck && self.rng.chance(self.skill.strafe) {
                true if self.rng.chance(0.5) => 1.0,
                true => -1.0,
                false => 0.0,
            };
            self.strafe_until = self.tick + self.rng.range(3 * SECOND / 10, SECOND);
        }
        if self.strafe != 0.0 {
            let side = [-dir[1] * self.strafe, dir[0] * self.strafe];
            if clear_ahead(map, me, side) {
                walk = [walk[0] + side[0], walk[1] + side[1]];
            } else {
                self.strafe = -self.strafe;
            }
        }
        let l = walk[0].hypot(walk[1]);
        if l > 1.0 {
            walk = [walk[0] / l, walk[1] / l];
        }
        // Ducking, it holds its ground.
        if self.duck {
            return Legs { crouch: true, ..Default::default() };
        }
        // About once a second.
        let hop = self.skill.hops && me.vel_y == 0.0 && self.rng.chance(0.9 * DT);
        Legs { walk, jump: hop, ..Default::default() }
    }

    /// Settles what to do outside a fight. Hurt, a health pack comes first.
    /// Going after someone it's heard or lost, or a better weapon, beats
    /// wandering about.
    fn pick_goal(&mut self, me: &EntityState, nav: &Nav) {
        let tick = self.tick;
        if let Some(g) = self.goal {
            let gone = match g.why {
                Why::Pickup(i) => self.pickup_gain(me, i) <= 0.0,
                Why::Heal(i) => me.health >= MAX_HEALTH || self.health_packs.get(i) != Some(&true),
                Why::Board(v) => !self.boardable(v, Some(nav.pos(g.node))),
                _ => false,
            };
            if tick >= g.until || gone || self.stuck >= 3 {
                self.goal = None;
                self.stuck = 0;
            }
        }
        if !self.goal.is_some_and(|g| matches!(g.why, Why::Heal(_)))
            && let Some((i, node)) = self.best_health_pack(me, nav)
        {
            self.goal = Some(Goal { node, until: tick + PICKUP_TICKS, why: Why::Heal(i) });
            return;
        }
        if let Some(spot) = self.objective(me) {
            let heading = self.goal.filter(|g| g.why == Why::Objective).map(|g| nav.pos(g.node));
            if heading.is_some_and(|at| flat_dist(at, spot) <= OBJECTIVE_MOVED) {
                return;
            }
            if let Some(node) = nav.nearest(spot).filter(|&n| nav.nodes[n as usize].reachable) {
                self.goal = Some(Goal { node, until: tick + OBJECTIVE_TICKS, why: Why::Objective });
                return;
            }
        } else if self.goal.is_some_and(|g| g.why == Why::Objective) {
            self.goal = None;
        }
        if self.goal.is_some_and(|g| g.why != Why::Wander) {
            return;
        }
        let chase = self.alert.filter(|a| self.skill.fights && (a.shot || self.skill.canny));
        let new = if let Some(node) = chase.and_then(|a| nav.nearest(a.pos)) {
            Some(Goal { node, until: tick + HUNT_TICKS, why: Why::Hunt })
        } else if let Some((i, node)) = self.best_pickup(me, nav) {
            Some(Goal { node, until: tick + PICKUP_TICKS, why: Why::Pickup(i) })
        } else {
            None
        };
        if new.is_some() {
            self.goal = new;
        } else if self.goal.is_none() {
            self.goal = match self.best_vehicle(me, nav) {
                Some((v, node)) if self.rng.chance(self.skill.boards) => {
                    Some(Goal { node, until: tick + PICKUP_TICKS, why: Why::Board(v) })
                }
                _ => self.wander(me, nav).map(|node| Goal { node, until: tick + WANDER_TICKS, why: Why::Wander }),
            };
        }
    }

    /// Where the mode's objectives want the bot, if anywhere. Hunting the
    /// turkey, it's wherever the turkey is (everyone can see the turkey's
    /// marker through walls). In capture the flag, carrying the flag, it's
    /// home; with our flag dropped, wherever it lies; with our flag taken,
    /// wherever the carrier is; otherwise a third of bots (by ID) guard our
    /// base and the rest go for the other flag, or after whoever of ours
    /// has it. In conquest, it's the nearest point we don't hold, or are
    /// losing, or the next nearest for every other bot so they spread out.
    fn objective(&self, me: &EntityState) -> Option<Vec3> {
        let map = self.map.as_deref()?;
        let o = &self.objectives;
        if let Some(t) = o.turkey {
            let s = self.players[t as usize].as_ref().filter(|s| s.now.alive && t != self.id)?;
            return Some(s.now.pos);
        }
        let team = self.teams[self.id as usize]?;
        if o.flags.len() == map.flags.len() && !o.flags.is_empty() {
            let ours = map.flags.iter().position(|f| f.team == team)?;
            let theirs = map.flags.iter().position(|f| f.team != team)?;
            let (own, other) = (o.flags[ours], o.flags[theirs]);
            return Some(if other.carrier == Some(self.id) {
                map.flags[ours].pos
            } else if !own.home {
                own.pos
            } else if self.id.is_multiple_of(3) {
                map.flags[ours].pos
            } else {
                other.pos
            });
        }
        if o.points.len() == map.points.len() {
            let mut open: Vec<_> = map
                .points
                .iter()
                .zip(&o.points)
                .filter(|(_, p)| p.owner != Some(team) || p.capturer.is_some())
                .map(|(&pos, _)| (flat_dist(pos, me.pos), pos))
                .collect();
            open.sort_by(|a, b| a.0.total_cmp(&b.0));
            return open.get(self.id as usize % 2).or(open.first()).map(|&(_, pos)| pos);
        }
        None
    }

    /// The player the mode wants shot before anyone else: the turkey, unless
    /// that's us, or whoever has our flag.
    fn prey(&self) -> Option<u8> {
        let o = &self.objectives;
        if let Some(t) = o.turkey {
            return (t != self.id).then_some(t);
        }
        let (map, team) = (self.map.as_deref()?, self.teams[self.id as usize]?);
        let ours = map.flags.iter().position(|f| f.team == team)?;
        o.flags.get(ours)?.carrier
    }

    /// True while we have the other team's flag.
    fn carrying(&self) -> bool {
        self.objectives.flags.iter().any(|f| f.carrier == Some(self.id))
    }

    /// The nearest empty vehicle it would drive, and the node under it.
    fn best_vehicle(&self, me: &EntityState, nav: &Nav) -> Option<(u8, u32)> {
        if self.left_vehicle.is_some_and(|t| self.tick.wrapping_sub(t) < BOARD_AGAIN_TICKS) {
            return None;
        }
        self.vehicles
            .iter()
            .filter(|v| self.boardable(v.now.id, None))
            .map(|v| (len(sub(v.now.pos, me.pos)), v))
            .filter(|&(d, _)| d < BOARD_RANGE)
            .filter_map(|(d, v)| {
                let ground = sub(v.now.pos, [0.0, v.now.kind.stats().ride_height, 0.0]);
                Some((d, v.now.id, nav.nearest(ground).filter(|&n| nav.nodes[n as usize].reachable)?))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, v, node)| (v, node))
    }

    /// True if vehicle `v` is there to be driven, by this bot: nobody's in
    /// it, it's upright, still and not badly damaged, and (if given) still
    /// near `at`.
    fn boardable(&self, v: u8, at: Option<Vec3>) -> bool {
        let Some(car) = self.vehicle(v) else { return false };
        let can = match car.now.kind {
            VehicleKind::Plane => self.skill.flies,
            _ => self.skill.drives,
        };
        let empty = !self.players.iter().flatten().any(|s| s.now.vehicle == Some(v));
        let upright = vehicle::rotate(car.now.rot, [0.0, 1.0, 0.0])[1] > 0.8;
        let near = at.is_none_or(|p| flat_dist(car.now.pos, p) < 3.0);
        let whole = car.now.health >= car.now.kind.stats().health / 3;
        can && empty && upright && whole && len(car.vel) < 1.5 && near
    }

    /// True if interact would get into vehicle `v`: it's in reach, and no
    /// weapon we'd pick up is nearer.
    fn in_reach(&self, me: &EntityState, v: u8) -> bool {
        let Some(car) = self.vehicle(v) else { return false };
        let middle = add(me.pos, [0.0, PLAYER_HEIGHT / 2.0, 0.0]);
        let d = vehicle::distance(car.now.kind, car.now.pos, car.now.rot, middle);
        let map = self.map.as_deref();
        let weapon_nearer = map.is_some_and(|map| {
            (0..self.pickups.len().min(map.weapons.len())).any(|i| {
                let w = self.pickups[i];
                w.is_some() && !me.weapons.contains(&w) && len(sub(map.weapons[i].pos, me.pos)) <= PICKUP_RADIUS.min(d)
            })
        });
        d <= VEHICLE_REACH - 0.1 && !weapon_nearer
    }

    fn vehicle(&self, id: u8) -> Option<&SeenVehicle> {
        self.vehicles.iter().find(|v| v.now.id == id)
    }

    /// True if one of our teammates is in vehicle `v`, so shots can't hurt
    /// it.
    fn friend_in(&self, v: u8) -> bool {
        self.players.iter().enumerate().any(|(id, s)| {
            s.as_ref().is_some_and(|s| s.now.vehicle == Some(v)) && id != self.id as usize && !self.enemy(id as u8)
        })
    }

    /// Somewhere to wander to: a weapon spawner now and then, since that's
    /// where people go, or else any spot a fair way off.
    fn wander(&mut self, me: &EntityState, nav: &Nav) -> Option<u32> {
        let map = self.map.clone()?;
        if !map.weapons.is_empty() && self.rng.chance(0.3) {
            let spot = map.weapons[self.rng.range(0, map.weapons.len() as u32 - 1) as usize].pos;
            if let Some(node) = nav.nearest(spot).filter(|&n| nav.nodes[n as usize].reachable) {
                return Some(node);
            }
        }
        let mut best = None;
        for _ in 0..12 {
            let node = self.rng.range(0, nav.nodes.len().max(1) as u32 - 1);
            let n = nav.nodes.get(node as usize)?;
            if !n.reachable {
                continue;
            }
            best = Some(node);
            if flat_dist(n.pos, me.pos) > 8.0 {
                break;
            }
        }
        best
    }

    /// The nearest weapon worth fetching, and the node beside it.
    fn best_pickup(&self, me: &EntityState, nav: &Nav) -> Option<(usize, u32)> {
        let map = self.map.as_ref()?;
        let armed = me.weapons.iter().any(Option::is_some);
        if !self.skill.arms && (armed || !self.skill.fights) {
            return None;
        }
        (0..self.pickups.len().min(map.weapons.len()))
            .filter(|&i| self.pickup_gain(me, i) > 0.25)
            .filter(|&i| !self.out_of_reach.iter().any(|&(j, until)| j == i && self.tick < until))
            .map(|i| (len(sub(map.weapons[i].pos, me.pos)), i))
            .filter(|&(d, _)| d < PICKUP_RANGE)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .and_then(|(_, i)| Some((i, nav.nearest(map.weapons[i].pos).filter(|&n| nav.nodes[n as usize].reachable)?)))
    }

    /// The nearest health pack, if the bot is hurt enough to want one, and
    /// the node beside it. Packs it can't touch from there, like one hung up
    /// out of reach, are left alone.
    fn best_health_pack(&self, me: &EntityState, nav: &Nav) -> Option<(usize, u32)> {
        let map = self.map.as_ref()?;
        if !self.skill.heals || me.health > HURT {
            return None;
        }
        (0..self.health_packs.len().min(map.health_packs.len()))
            .filter(|&i| self.health_packs[i])
            .map(|i| (len(sub(map.health_packs[i], me.pos)), i))
            .filter(|&(d, _)| d < PICKUP_RANGE)
            .filter_map(|(d, i)| {
                let pack = map.health_packs[i];
                let node = nav.nearest(pack).filter(|&n| nav.nodes[n as usize].reachable)?;
                touches_health_pack(nav.pos(node), false, pack).then_some((d, i, node))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i, node)| (i, node))
    }

    /// How much better off picking up spawner `i`'s weapon would leave us:
    /// it fills an empty slot or replaces the worse weapon. One we hold is
    /// ammo, worth fetching once we're down to half its spare rounds.
    fn pickup_gain(&self, me: &EntityState, i: usize) -> f32 {
        let Some(&Some(w)) = self.pickups.get(i) else { return 0.0 };
        // Grenades go in no slot; out of them, more are worth the walk.
        if w.thrown() {
            return if me.grenades == 0 { 0.5 } else { 0.0 };
        }
        if let Some(slot) = me.weapons.iter().position(|&h| h == Some(w)) {
            return if me.spare[slot] <= w.stats().spare / 2 { 0.5 } else { 0.0 };
        }
        let worst = me.weapons.iter().map(|h| h.map_or(0.0, |h| self.value(h, None, false))).fold(f32::MAX, f32::min);
        self.value(w, None, false) - worst
    }

    /// How much the bot likes a weapon, for a fight at `dist` if there is
    /// one. A good shot likes the sniper's one-shot kills up close too.
    fn value(&self, w: Weapon, dist: Option<f32>, armoured: bool) -> f32 {
        let d = dist.unwrap_or(12.0);
        match w {
            // Against a vehicle, what does the most damage.
            Weapon::Rocket if armoured && d >= SPLASH_RADIUS + 1.0 => 2.0,
            Weapon::Sniper if armoured => 1.2,
            Weapon::Pistol => 1.0,
            // Spraying suits a poor shot.
            Weapon::Rifle if self.skill.level <= 4 => 1.1,
            Weapon::Rifle => 0.8,
            Weapon::Sniper if d > 15.0 => 1.4,
            Weapon::Sniper if self.skill.level >= 7 => 1.2,
            Weapon::Sniper => 0.7,
            Weapon::Rocket if d < SPLASH_RADIUS + 1.0 => {
                if self.skill.canny {
                    0.0
                } else {
                    0.5
                }
            }
            Weapon::Rocket if d > 30.0 => 0.7,
            Weapon::Rocket => 1.5,
            // Up close, a kill a shot; past a spread or two, a few pellets.
            Weapon::Shotgun if armoured => 0.5,
            Weapon::Shotgun if d < 12.0 => 1.6,
            Weapon::Shotgun if d < 15.0 => 1.0,
            Weapon::Shotgun => 0.3,
            Weapon::Grenade => 0.0,
        }
    }

    /// Swap and interact for this input: picking up the weapon it's walked
    /// to, or swapping to the weapon that suits the fight better. `fight` is
    /// how far off the target is, and whether they're in a vehicle.
    fn handle_weapons(&mut self, me: &EntityState, map: &Map, fight: Option<(f32, bool)>) -> u16 {
        let slot = me.active_slot as usize;
        let (held, other) = (me.weapons[slot], me.weapons[1 - slot]);
        // Walking over a weapon we hold, or grenades, takes it as ammo, no
        // interact needed.
        if let Some(Goal { why: Why::Pickup(i), .. }) = self.goal
            && fight.is_none()
            && let Some(spawner) = map.weapons.get(i)
            && let Some(&Some(w)) = self.pickups.get(i)
            && !w.thrown()
            && !me.weapons.contains(&Some(w))
        {
            let d = len(sub(spawner.pos, me.pos));
            if d <= PICKUP_RADIUS - 0.2 && !self.vehicle_nearer(me, d) {
                // A pickup replaces the weapon in hand, so hold the worse one.
                if let (Some(h), Some(o)) = (held, other)
                    && self.value(h, None, false) > self.value(o, None, false)
                {
                    return self.press(BTN_SWAP);
                }
                return self.press(BTN_INTERACT);
            }
        }
        // Out of a fight, top up the clip.
        let reload = match held {
            Some(h) if fight.is_none() && me.reload == 0 && me.clip[slot] < h.stats().clip && me.spare[slot] > 0 => {
                self.press(BTN_RELOAD)
            }
            _ => 0,
        };
        let Some(o) = other else { return reload };
        if !self.skill.arms || self.tick.wrapping_sub(self.last_swap) < 2 * SECOND / 3 {
            return reload;
        }
        let (dist, armoured) = (fight.map(|(d, _)| d), fight.is_some_and(|(_, a)| a));
        let mut here = held.map_or(0.0, |h| self.value(h, dist, armoured));
        let mut there = self.value(o, dist, armoured);
        // A weapon out of rounds is no use, and in a fight neither is one
        // that has to reload first.
        for (value, s) in [(&mut here, slot), (&mut there, 1 - slot)] {
            if me.clip[s] == 0 && me.spare[s] == 0 {
                *value = 0.0;
            } else if fight.is_some() && (me.clip[s] == 0 || s == slot && me.reload > 0) {
                *value = value.min(0.3);
            }
        }
        // A good shot swaps off a sniper that's waiting to fire, and not
        // back to one.
        if self.skill.level >= 7 && fight.is_some() {
            if held == Some(Weapon::Sniper) && me.cooldowns[slot] as u32 > SECOND / 3 {
                here = 0.3;
            }
            if o == Weapon::Sniper && me.cooldowns[1 - slot] as u32 > SECOND / 3 {
                there = 0.3;
            }
        }
        if there > here + 0.25 && self.press(BTN_SWAP) != 0 {
            self.last_swap = self.tick;
            return BTN_SWAP;
        }
        reload
    }

    /// True if a vehicle is closer than a weapon `d` away, so interact
    /// would get into it instead.
    fn vehicle_nearer(&self, me: &EntityState, d: f32) -> bool {
        let middle = add(me.pos, [0.0, PLAYER_HEIGHT / 2.0, 0.0]);
        self.vehicles.iter().map(|v| &v.now).any(|v| {
            let reach = vehicle::distance(v.kind, v.pos, v.rot, middle);
            reach <= VEHICLE_REACH && reach < d
        })
    }

    /// `bit`, unless it was held last input: presses need a release first.
    fn press(&self, bit: u16) -> u16 {
        if self.buttons & bit == 0 { bit } else { 0 }
    }

    /// Walks the route to `goal`, sprinting if it can, and jumping and
    /// crouch jumping where the nav says. None once there or if there's no
    /// way.
    fn follow(&mut self, me: &EntityState, map: &Map, nav: &Nav, goal: u32) -> Option<Legs> {
        let tick = self.tick;
        let end = nav.pos(goal);
        if flat_dist(me.pos, end) < ARRIVE && (me.pos[1] - end[1]).abs() < 0.9 {
            return None;
        }
        let r = &mut self.route;
        if r.goal != Some(goal) || tick.wrapping_sub(r.walked) > 2 {
            let nodes = nav.path(nav.nearest(me.pos)?, goal)?;
            *r = Route { goal: Some(goal), nodes, next: 0, best: f32::MAX, progress: tick, walked: tick };
        }
        r.walked = tick;
        while let Some(&n) = r.nodes.get(r.next) {
            let p = nav.pos(n);
            if flat_dist(me.pos, p) >= ARRIVE || (me.pos[1] - p[1]).abs() > 0.9 {
                break;
            }
            r.next += 1;
            r.best = f32::MAX;
            r.progress = tick;
        }
        let &next = r.nodes.get(r.next)?;
        let from = r.next.checked_sub(1).map(|i| r.nodes[i]);
        let edge = from.and_then(|f| nav.edge(f, next));
        let leap = edge.is_some_and(|e| e.jump);
        // Jump from where the nav found the jump works, and crouch in the
        // air if it needs that too.
        let jump = leap && me.vel_y == 0.0 && from.is_some_and(|f| flat_dist(me.pos, nav.pos(f)) < 0.5);
        let crouch = edge.is_some_and(|e| e.crouch) && me.vel_y != 0.0;
        // Cut corners: head for the furthest of the next few nodes that's a
        // straight walk away, and count the ones in between as passed.
        if !leap {
            let mut aim = r.next;
            for j in r.next + 1..(r.next + 8).min(r.nodes.len()) {
                if nav.edge(r.nodes[j - 1], r.nodes[j]).is_none_or(|e| e.jump)
                    || !Nav::direct(map, me.pos, nav.pos(r.nodes[j]))
                {
                    break;
                }
                aim = j;
            }
            if aim != r.next {
                (r.next, r.best) = (aim, f32::MAX);
            }
        }
        let aim = r.next;

        let d = flat_dist(me.pos, nav.pos(r.nodes[aim]));
        if d < r.best - 0.05 {
            (r.best, r.progress) = (d, tick);
        } else if tick.wrapping_sub(r.progress) > STUCK_TICKS {
            // Hop, and find the way again from wherever this is.
            r.goal = None;
            self.stuck += 1;
            return Some(Legs { jump: true, ..Default::default() });
        }
        let p = nav.pos(r.nodes[aim]);
        let (dx, dz) = (p[0] - me.pos[0], p[2] - me.pos[2]);
        let d = dx.hypot(dz);
        if d < 1e-4 {
            return Some(Legs { jump, crouch, ..Default::default() });
        }
        // Slow down onto the last node rather than overshoot it. Jumps go
        // at the speed the nav tried them at.
        let last = aim + 1 == r.nodes.len();
        let speed = if last { (d / STEP).min(1.0) } else { 1.0 };
        let sprint = self.skill.sprints && !last && !leap;
        Some(Legs { walk: [dx / d * speed, dz / d * speed], jump, sprint, crouch })
    }

    /// Finishes an input: the wobble, the view, and the walk turned into
    /// the view's frame.
    fn output(&mut self, walk: [f32; 2], buttons: u16) -> Input {
        self.drift();
        let [move_x, move_y] = view_frame(walk, self.view()[0]);
        self.input(move_x, move_y, buttons)
    }

    /// Moves the aim's wobble on a tick.
    fn drift(&mut self) {
        let a = DT / WOBBLE_TIME;
        let spread = if self.skill.moves { self.skill.wobble * self.shake } else { 0.0 };
        for w in &mut self.wobble {
            *w += -*w * a + spread * (2.0 * a).sqrt() * self.rng.normal();
        }
        self.shake = 1.0;
    }

    /// An input with these controls and the current view.
    fn input(&mut self, move_x: f32, move_y: f32, buttons: u16) -> Input {
        let [yaw, pitch] = self.view();
        self.buttons = buttons;
        Input {
            seq: 0,
            move_x,
            move_y,
            yaw,
            pitch,
            buttons,
            view_tick: self.tick,
            view_frac: 0,
        }
    }

    /// Where it's really looking: its aim plus the wobble.
    fn view(&self) -> [f32; 2] {
        [(self.aim[0] + self.wobble[0]).rem_euclid(TAU), (self.aim[1] + self.wobble[1]).clamp(-MAX_PITCH, MAX_PITCH)]
    }
}

/// How far a vehicle's boxes reach to its side (m).
fn vehicle_half_width(kind: VehicleKind) -> f32 {
    kind.stats().boxes.iter().map(|b| b.centre[0].abs() + b.half[0]).fold(0.0, f32::max)
}

/// A world X/Z walk as an input's move_x and move_y for a player facing
/// `yaw`.
fn view_frame(walk: [f32; 2], yaw: f32) -> [f32; 2] {
    let (sin, cos) = yaw.sin_cos();
    // right = (cos, -sin), forward = (-sin, -cos) on X/Z.
    [walk[0] * cos - walk[1] * sin, -walk[0] * sin - walk[1] * cos]
}

/// The middle of a vehicle's body and of the box on top, if that's not too
/// thin to aim at (a plane's wings are), with each one's smallest half size.
fn vehicle_marks(v: &VehicleState) -> [(Vec3, f32); 2] {
    let boxes = v.kind.stats().boxes;
    let mark = |b: &LocalBox| {
        (add(v.pos, vehicle::rotate(v.rot, b.centre)), b.half.into_iter().fold(f32::MAX, f32::min))
    };
    let top = boxes.get(1).filter(|b| b.half.iter().all(|&h| h >= 0.25)).unwrap_or(&boxes[0]);
    [mark(&boxes[0]), mark(top)]
}

/// True if someone whose head and chest are at `marks` is in view from
/// `eye`: closer than `range`, within `fov` of `view` or very close, with
/// nothing in the way of either.
fn sees(map: &Map, eye: Vec3, view: Vec3, fov: f32, range: f32, marks: [Vec3; 2]) -> bool {
    marks.into_iter().any(|m| {
        let d = sub(m, eye);
        let dist = len(d);
        if dist < 1e-3 {
            return true;
        }
        let dir = scale(d, 1.0 / dist);
        dist < range
            && (dist < FEEL || dot(dir, view) >= fov.cos())
            && map.raycast(eye, dir, dist) >= dist - 0.05
    })
}

/// The pitch to throw a grenade at to land `d` away on X and Z and `dy`
/// higher, the lower of the two arcs that get there; None if it can't.
fn lob_pitch(d: f32, dy: f32) -> Option<f32> {
    let (v2, g) = (GRENADE_SPEED * GRENADE_SPEED, GRAVITY);
    let disc = v2 * v2 - g * (g * d * d + 2.0 * dy * v2);
    (disc >= 0.0 && d > 0.1).then(|| ((v2 - disc.sqrt()) / (g * d)).atan())
}

/// True if a sixth of a second's walk that way keeps a player on their feet and
/// gets them somewhere: no wall in the way, no ledge to fall off.
fn clear_ahead(map: &Map, me: &EntityState, dir: [f32; 2]) -> bool {
    if me.vel_y != 0.0 {
        return true;
    }
    let mut s = OnFoot { pos: me.pos, vel_y: 0.0, crouched: me.crouched };
    for _ in 0..SECOND / 6 {
        s = move_on_foot(map, s, 0.0, dir[0], -dir[1], 0);
    }
    s.vel_y == 0.0 && flat_dist(s.pos, me.pos) > 0.5
}

/// Yaw facing along `d`: 0 faces -Z.
fn yaw_of(d: Vec3) -> f32 {
    (-d[0]).atan2(-d[2])
}

fn pitch_of(d: Vec3) -> f32 {
    d[1].atan2(d[0].hypot(d[2]))
}

/// An angle in -PI..PI.
fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{VehicleKind, VEHICLE_COLOUR};

    fn me_at(pos: Vec3) -> EntityState {
        EntityState {
            player_id: 0,
            pos,
            vel_y: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            health: MAX_HEALTH,
            alive: true,
            sprinting: false,
            crouched: false,
            zoomed: false,
            frozen: false,
            weapons: [Some(Weapon::Pistol), None],
            active_slot: 0,
            cooldowns: [0; 2],
            spray: 0,
            clip: [12, 0],
            spare: [48, 0],
            reload: 0,
            grenades: 0,
            vehicle: None,
            seat: 0,
        }
    }

    /// A brain on open ground that's seen a car at `from` and then at `to`
    /// a tick later, going `kind`'s way.
    fn watching(kind: VehicleKind, from: Vec3, to: Vec3) -> (Brain, EntityState, Map) {
        let map = Map::parse("lansgibbing-map 1\nname open\nbounds -50 -50 50 50\nspawn 0 0 0 0\n").unwrap();
        let mut b = Brain::new(0, 8, 1);
        b.set_map(Arc::new(map.clone()));
        let me = me_at([0.0; 3]);
        for (tick, pos) in [(1, from), (2, to)] {
            let car = VehicleState {
                id: 0,
                kind,
                pos,
                rot: [0.0, 0.0, 0.0, 1.0],
                health: kind.stats().health,
                colour: VEHICLE_COLOUR,
                aim: [0.0; 2],
            };
            let objectives = Default::default();
            b.handle(&ServerMsg::Snapshot { tick, last_input_seq: 0, entities: vec![me], vehicles: vec![car], objectives, grenades: vec![] });
        }
        (b, me, map)
    }

    #[test]
    fn bots_step_out_of_the_way_of_a_car_coming_at_them() {
        // 16 m/s down Z, passing half a metre to our left.
        let step = 16.0 / TICK_RATE as f32;
        let (b, me, map) = watching(VehicleKind::Car, [-0.5, 0.75, -15.0], [-0.5, 0.75, -15.0 + step]);
        let away = b.dodge_vehicles(&me, &map).expect("no dodge");
        assert!(away[0] > 0.9, "stepped {away:?}");
    }

    #[test]
    fn bots_stand_their_ground_when_a_car_goes_past() {
        let step = 16.0 / TICK_RATE as f32;
        // Going away, and passing well wide.
        let (b, me, map) = watching(VehicleKind::Car, [0.0, 0.75, 5.0], [0.0, 0.75, 5.0 + step]);
        assert_eq!(b.dodge_vehicles(&me, &map), None);
        let (b, me, map) = watching(VehicleKind::Car, [8.0, 0.75, -15.0], [8.0, 0.75, -15.0 + step]);
        assert_eq!(b.dodge_vehicles(&me, &map), None);
    }

    #[test]
    fn lob_pitch_lands_the_grenade_where_asked() {
        for (d, dy) in [(8.0, -1.6), (14.0, -1.6), (10.0, 2.0)] {
            let pitch = lob_pitch(d, dy).unwrap();
            let (vx, vy) = (GRENADE_SPEED * pitch.cos(), GRENADE_SPEED * pitch.sin());
            // At height dy, going up or coming down: a fast, flat throw can
            // reach a higher target on the way up.
            let root = (vy * vy - 2.0 * GRAVITY * dy).sqrt();
            let miss = [vy - root, vy + root].map(|t| (vx * t / GRAVITY - d).abs());
            let miss = miss[0].min(miss[1]);
            assert!(miss < 1e-3, "{d} {dy}: missed by {miss}");
        }
        assert_eq!(lob_pitch(80.0, 0.0), None, "too far for any throw");
    }

    #[test]
    fn bots_lob_grenades_at_targets_in_range() {
        let map = Map::parse("lansgibbing-map 1\nname open\nbounds -50 -50 50 50\nspawn 0 0 0 0\n").unwrap();
        let mut b = Brain::new(0, 8, 1);
        b.set_map(Arc::new(map));
        let me = EntityState { grenades: 1, ..me_at([0.0; 3]) };
        let them = EntityState { player_id: 1, ..me_at([0.0, 0.0, -14.0]) };
        let objectives = Objectives::default();
        for tick in 1..40 * SECOND {
            let entities = vec![me, them];
            let snapshot = ServerMsg::Snapshot { tick, last_input_seq: 0, entities, vehicles: vec![], objectives: objectives.clone(), grenades: vec![] };
            b.handle(&snapshot);
            let input = b.think();
            if input.buttons & BTN_THROW != 0 {
                let want = lob_pitch(14.0 * LOB_SHORT, -EYE_HEIGHT).unwrap();
                assert!((input.pitch - want).abs() < 0.1 && input.buttons & BTN_FIRE == 0, "{input:?}, want pitch {want}");
                return;
            }
        }
        panic!("never threw");
    }

    #[test]
    fn canny_bots_run_from_grenades() {
        let map = Map::parse("lansgibbing-map 1\nname open\nbounds -50 -50 50 50\nspawn 0 0 0 0\n").unwrap();
        let mut b = Brain::new(0, 8, 1);
        b.grenades = vec![[1.0, 0.0, 0.5]];
        let away = b.flee_grenades(&me_at([0.0; 3]), &map).expect("stayed put");
        assert!(away[0] < -0.8 && away[1] < 0.0, "{away:?}");
        b.grenades = vec![[GRENADE_RADIUS + 1.0, 0.0, 0.0]];
        assert_eq!(b.flee_grenades(&me_at([0.0; 3]), &map), None);
    }
}
