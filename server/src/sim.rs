//! Authoritative simulation. Knows nothing about the network.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::map::{add, dot, len, player_height, ray_aabb, scale, sub, Aabb, Map, Spawn, Vec3};
use crate::protocol::{
    EntityState, GrenadeState, Input, KillCause, VehicleState, Weapon, BARREL_HEALTH, BARREL_HEIGHT, BARREL_RADIUS,
    BARREL_RESPAWN_TICKS, BODY_HALF_DEPTH, BODY_HALF_WIDTH, BODY_HEIGHT, BTN_CROUCH, BTN_RELOAD, BTN_ZOOM, ZOOM_SPEED,
    BTN_FIRE, BTN_INTERACT, BTN_JUMP, BTN_SPRINT, BTN_SWAP, BTN_THROW, CROUCH_DROP, CROUCH_SPEED, DEFAULT_COLOURS, EYE_HEIGHT,
    GRAVITY, GRENADE_FUSE_TICKS, GRENADE_RADIUS, GRENADE_SPEED, HEAD_RADIUS, HEALTH_PACK_HALF_WIDTH, HEALTH_PACK_HEIGHT, HEALTH_RESPAWN_TICKS, JUMP_SPEED, MAX_HEALTH, SPRAY_SHOTS,
    MAX_PITCH, MAX_PLAYERS, MAX_REWIND_TICKS, MOVE_SPEED, PICKUP_RADIUS, PLAYER_HALF_WIDTH, PLAYER_HEIGHT,
    RESPAWN_TICKS, ROADKILL_SPEED, ROCKET_LIFETIME_TICKS, ROCKET_SPEED, SPAWN_GRENADES, SPLASH_RADIUS, SPRINT_LEAN,
    SPRINT_SPEED,
    TEAMS, TICK_RATE, VEHICLE_COLOUR, VEHICLE_REACH, VEHICLE_RESPAWN_TICKS, WEAPON_RESPAWN_TICKS,
};
use crate::rng::Rng;
use crate::vehicle::{self, rotate, slerp, Controls, Quat, Vehicle};

/// A player's queued inputs, about 125 ms of them.
const MAX_QUEUED_INPUTS: usize = 8;
/// Between two recorded ticks, a move this long is a respawn, so lag
/// compensation snaps to the nearer tick instead of interpolating. Matches
/// TELEPORT_DISTANCE in the client's interpolation.
const TELEPORT_DISTANCE: f32 = 3.0;
const DT: f32 = 1.0 / TICK_RATE as f32;
/// A vehicle that hits the map faster than this (m/s, along the contact
/// normal) takes CRASH_DAMAGE for every m/s over it.
const CRASH_SPEED: f32 = 10.0;
const CRASH_DAMAGE: f32 = 25.0;
/// An empty vehicle stops being stepped once it's moved slower than
/// SLEEP_SPEED (m/s, and rad/s for spin) for SLEEP_TICKS ticks in a row.
/// Parked planes creep backwards at about 2 mm/s forever, so the speed is
/// above that. Half a second is longer than steering takes to centre.
const SLEEP_SPEED: f32 = 0.01;
const SLEEP_TICKS: u32 = TICK_RATE as u32 / 2;
/// Getting out, a player lands this far clear of the vehicle's sides, front
/// or back.
const EXIT_GAP: f32 = 0.3;
/// A rocket blows up this far short of what it hit, so its blast is clear
/// of the surface.
const BLAST_STANDOFF: f32 = 0.05;
/// A grenade that meets the map keeps GRENADE_BOUNCE of its speed into the
/// surface, coming back out, and GRENADE_FRICTION of its speed along it.
/// One that meets it slower than GRENADE_REST_SPEED (m/s) stops going into
/// it and rolls on, keeping GRENADE_ROLL of its speed along it each time.
/// It ends up GRENADE_STANDOFF off the surface.
const GRENADE_BOUNCE: f32 = 0.4;
const GRENADE_FRICTION: f32 = 0.5;
const GRENADE_REST_SPEED: f32 = 1.0;
const GRENADE_ROLL: f32 = 0.8;
const GRENADE_STANDOFF: f32 = 0.01;

/// Which weapons a game uses. Random weapon spawners pick from `available`,
/// and spawners for any other weapon stay empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeaponRules {
    pub available: Vec<Weapon>,
    /// In the first slot at every spawn: the primary weapon, in hand.
    pub spawn_weapon: SpawnWeapon,
    /// In the second slot at every spawn.
    pub secondary: SpawnWeapon,
}

impl Default for WeaponRules {
    fn default() -> Self {
        Self { available: Weapon::ALL.to_vec(), spawn_weapon: SpawnWeapon::Fixed(Weapon::Pistol), secondary: SpawnWeapon::Nothing }
    }
}

/// What players hold at every spawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpawnWeapon {
    #[default]
    Nothing,
    Fixed(Weapon),
    /// A different one of the game's weapons, picked at random, each spawn.
    Random,
}

pub struct Player {
    pub name: String,
    pub pos: Vec3,
    pub vel_y: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub health: u8,
    pub alive: bool,
    respawn_tick: u32,
    /// The two weapon slots, and the one in hand (0 or 1).
    pub weapons: [Option<Weapon>; 2],
    pub active_slot: usize,
    /// Per slot, inputs until that weapon can fire again. Both count down
    /// once per simulated input, so swapping doesn't skip a wait.
    cooldowns: [u8; 2],
    /// Shots fired since fire was last let go, for the weapon's spray.
    spray: u8,
    /// Per slot, rounds in the clip and spare rounds.
    pub clip: [u8; 2],
    pub spare: [u8; 2],
    /// Inputs until the weapon in hand finishes reloading, or 0.
    reload: u8,
    /// Grenades carried, up to the grenade's `spare`.
    pub grenades: u8,
    /// Buttons held on the last simulated input, to tell presses from holds.
    prev_buttons: u16,
    /// As the last simulated input left them (see `stance`).
    pub sprinting: bool,
    pub crouched: bool,
    pub zoomed: bool,
    queue: VecDeque<Input>,
    last_queued_seq: u32,
    /// Newest input seq that has been simulated; 0 before the first.
    pub last_input_seq: u32,
    /// The vehicle they're in, by spawner index. Inside, their position
    /// follows its centre, and they can't walk, shoot or be shot.
    pub vehicle: Option<usize>,
    /// Their model colour. A vehicle takes it from whoever starts driving.
    pub colour: u32,
    /// Their team in a team mode. Teammates can't hurt each other.
    pub team: Option<u8>,
}

impl Player {
    fn new(name: String, spawn: Spawn, weapons: [Option<Weapon>; 2]) -> Self {
        let mut p = Self {
            name,
            pos: spawn.pos,
            vel_y: 0.0,
            yaw: spawn.yaw,
            pitch: 0.0,
            health: MAX_HEALTH,
            alive: true,
            respawn_tick: 0,
            weapons,
            active_slot: 0,
            cooldowns: [0; 2],
            spray: 0,
            clip: [0; 2],
            spare: [0; 2],
            reload: 0,
            grenades: 0,
            prev_buttons: 0,
            sprinting: false,
            crouched: false,
            zoomed: false,
            queue: VecDeque::new(),
            last_queued_seq: 0,
            last_input_seq: 0,
            vehicle: None,
            colour: VEHICLE_COLOUR,
            team: None,
        };
        p.arm_all(weapons);
        p
    }

    /// Puts `weapon` in a slot with a full clip, full spare rounds and no
    /// cooldown.
    fn arm(&mut self, slot: usize, weapon: Option<Weapon>) {
        self.weapons[slot] = weapon;
        self.clip[slot] = weapon.map_or(0, |w| w.stats().clip);
        self.spare[slot] = weapon.map_or(0, |w| w.stats().spare);
        self.cooldowns[slot] = 0;
    }

    /// Both slots armed as at a spawn, the first in hand.
    fn arm_all(&mut self, weapons: [Option<Weapon>; 2]) {
        (0..2).for_each(|slot| self.arm(slot, weapons[slot]));
        (self.active_slot, self.spray, self.reload) = (0, 0, 0);
    }

    /// The colour they're drawn in: their team's in a team mode, or else
    /// their own.
    pub fn shown_colour(&self) -> u32 {
        self.team.map_or(self.colour, |t| TEAMS[t as usize].1)
    }

    fn eye(&self) -> Vec3 {
        add(self.pos, [0.0, eye_height(self.crouched), 0.0])
    }

    /// Where they are now, for lag compensation. Players inside vehicles
    /// can't be hit, as if dead.
    fn pose(&self) -> Pose {
        let alive = self.alive && self.vehicle.is_none();
        Pose { pos: self.pos, yaw: self.yaw, sprinting: self.sprinting, crouched: self.crouched, alive }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum GameEvent {
    /// `headshot` is true when `hit` is set and the ray met the head first.
    /// `vehicle` is set when the shot hit a vehicle instead.
    Shot { shooter: u8, weapon: Weapon, origin: Vec3, end: Vec3, hit: Option<u8>, headshot: bool, vehicle: Option<u8> },
    Killed { killer: u8, victim: u8, cause: KillCause },
    /// A player appeared at a spawn point, on joining or respawning.
    Spawned { player: u8, pos: Vec3, yaw: f32 },
    /// Some weapon spawner was emptied or refilled, a health pack taken or
    /// put back, or a barrel blown up or put back; see `World::pickups`,
    /// `World::health_packs` and `World::barrels`.
    Pickups,
    /// A vehicle blew up at `pos`, killing everyone inside.
    VehicleDestroyed { vehicle: u8, pos: Vec3 },
    /// A rocket left `origin` on `tick`; see `Rocket`.
    RocketFired { rocket: u16, shooter: u8, tick: u32, origin: Vec3, dir: Vec3, speed: f32 },
    /// A rocket blew up at `pos`. `hit` is true if its blast reached a player
    /// other than whoever fired it.
    RocketExploded { rocket: u16, pos: Vec3, hit: bool },
    /// Map barrel `barrel` blew up, its blast at `pos`, the barrel's middle.
    BarrelExploded { barrel: u8, pos: Vec3 },
    /// A grenade blew up at `pos`. `hit` is true if its blast reached a
    /// player other than whoever threw it.
    GrenadeExploded { grenade: u16, pos: Vec3, hit: bool },
}

/// What a player's input did besides moving them.
#[derive(Debug, Default)]
struct Action {
    fired: Option<Weapon>,
    /// Radians the shot climbs above the player's pitch (WeaponStats::spray).
    spray: f32,
    /// Radians the shot strays from the aim, yaw then pitch (hip_spread).
    stray: [f32; 2],
    /// Interact was pressed.
    interact: bool,
    /// A grenade was thrown.
    thrown: bool,
}

/// One vehicle spawner's vehicle, and what every kind of vehicle has.
struct VehicleSlot {
    model: Box<dyn Vehicle>,
    /// False from blowing up until it respawns at `respawn_tick`.
    alive: bool,
    respawn_tick: u32,
    health: u16,
    /// Who's inside, in seat order. The first drives.
    occupants: Vec<u8>,
    /// From the driver's last simulated input: how they drive, whether
    /// they hold fire, and the time they saw the world at, for lag
    /// compensating the gun's shots.
    controls: Controls,
    trigger: bool,
    view: Option<f64>,
    /// The gun can fire again from this tick.
    ready_tick: u32,
    /// Whoever drove it last, even if they've got out since. They get the
    /// kill if it runs someone over or crashes with nobody at the wheel.
    last_driver: Option<u8>,
    /// Who brought its health to 0, if anyone did, on the tick it happened.
    wrecked_by: Option<u8>,
    colour: u32,
    /// Ticks in a row it's sat empty and nearly still. From SLEEP_TICKS on
    /// it isn't stepped (see `step_vehicles`).
    still_ticks: u32,
}

impl VehicleSlot {
    fn driver(&self) -> Option<u8> {
        self.occupants.first().copied()
    }

    /// Who's to blame for whatever it does now.
    fn blame(&self) -> Option<u8> {
        self.driver().or(self.last_driver)
    }
}

/// A hitscan shot fired this tick, to trace once everyone has moved.
struct Shot {
    shooter: u8,
    weapon: Weapon,
    origin: Vec3,
    dir: Vec3,
    /// The shooter's view time, for lag compensation (see `pose_at`).
    view: Option<f64>,
    /// The vehicle it was fired from, which it can't hit.
    vehicle: Option<usize>,
}

/// A rocket fired this tick, to launch once rockets already in flight have
/// moved.
struct Launch {
    shooter: u8,
    origin: Vec3,
    dir: Vec3,
    speed: f32,
    vehicle: Option<usize>,
}

/// What a shot hit first.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    /// A player, and whether in the head.
    Player(u8, bool),
    Vehicle(usize),
    /// A map barrel, by index.
    Barrel(usize),
}

/// A rocket in flight. On tick t it's at
/// origin + dir * speed * (t - fired) * DT, which is how clients draw it.
struct Rocket {
    id: u16,
    /// Who fired it, or None once they've left. With nobody to blame, anyone
    /// it kills killed themselves.
    owner: Option<u8>,
    origin: Vec3,
    dir: Vec3,
    /// m/s: ROCKET_SPEED from the launcher, faster from a tank.
    speed: f32,
    fired: u32,
    /// The vehicle it was fired from, which it flies through.
    vehicle: Option<usize>,
}

/// A grenade on its way: where it is and how fast it's going. It blows up on
/// `fuse_tick`.
struct Grenade {
    id: u16,
    /// Who threw it, or None once they've left.
    owner: Option<u8>,
    pos: Vec3,
    vel: Vec3,
    fuse_tick: u32,
}

/// One weapon spawner's state.
#[derive(Debug, Clone, Copy)]
struct Pickup {
    /// What's lying there now.
    weapon: Option<Weapon>,
    /// Set while it's empty and waiting to fill again.
    refill_tick: Option<u32>,
}

/// One map barrel's state.
#[derive(Debug, Clone, Copy)]
struct Barrel {
    /// Set from blowing up until it comes back on that tick.
    respawn_tick: Option<u32>,
    health: u16,
    /// Who brought its health to 0, if anyone. Its blast is theirs.
    lit_by: Option<u8>,
}

impl Barrel {
    const FRESH: Barrel = Barrel { respawn_tick: None, health: BARREL_HEALTH, lit_by: None };

    fn there(&self) -> bool {
        self.respawn_tick.is_none()
    }
}

/// What a blast does: the damage each player on foot, vehicle and barrel
/// near it takes.
#[derive(Debug, Default)]
struct Blast {
    players: Vec<(u8, u16)>,
    vehicles: Vec<(usize, u16)>,
    barrels: Vec<(usize, u16)>,
}

/// Where a player was at the end of a tick, for lag compensation.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    pos: Vec3,
    yaw: f32,
    sprinting: bool,
    crouched: bool,
    alive: bool,
}

/// Everyone's pose at the end of one tick, and every vehicle's (None while
/// it's destroyed).
struct Frame {
    tick: u32,
    poses: [Option<Pose>; MAX_PLAYERS],
    vehicles: Vec<Option<(Vec3, Quat)>>,
}

pub struct World {
    pub tick: u32,
    pub map: Arc<Map>,
    /// Off during intermission: shots still fire but do no damage.
    pub damage_enabled: bool,
    /// On during a round's countdown: players only turn and look.
    pub frozen: bool,
    players: [Option<Player>; MAX_PLAYERS],
    events: Vec<GameEvent>,
    /// The last MAX_REWIND_TICKS frames, oldest first.
    history: VecDeque<Frame>,
    rules: WeaponRules,
    /// One per map weapon spawner, in map order.
    pickups: Vec<Pickup>,
    /// One per map health pack, in map order: None while it's there, or the
    /// tick it comes back on.
    health_packs: Vec<Option<u32>>,
    /// One per map barrel, in map order.
    barrels: Vec<Barrel>,
    /// One per map vehicle spawner, in map order.
    vehicles: Vec<VehicleSlot>,
    rockets: Vec<Rocket>,
    next_rocket: u16,
    grenades: Vec<Grenade>,
    next_grenade: u16,
    /// For random weapon spawners and spawn weapons.
    rng: Rng,
}

impl World {
    pub fn new(map: Arc<Map>, rules: WeaponRules) -> Self {
        let pickups = vec![Pickup { weapon: None, refill_tick: None }; map.weapons.len()];
        let health_packs = vec![None; map.health_packs.len()];
        let barrels = vec![Barrel::FRESH; map.barrels.len()];
        let mut w = Self {
            tick: 0,
            map,
            damage_enabled: true,
            frozen: false,
            players: Default::default(),
            events: Vec::new(),
            history: VecDeque::new(),
            rules,
            pickups,
            health_packs,
            barrels,
            vehicles: Vec::new(),
            rockets: Vec::new(),
            next_rocket: 0,
            grenades: Vec::new(),
            next_grenade: 0,
            rng: Rng::from_time(),
        };
        (0..w.pickups.len()).for_each(|i| w.fill(i));
        w.vehicles = new_vehicles(&w.map);
        w
    }

    /// What each map weapon spawner holds now, in map order.
    pub fn pickups(&self) -> Vec<Option<Weapon>> {
        self.pickups.iter().map(|p| p.weapon).collect()
    }

    /// Whether each map health pack is there now, in map order.
    pub fn health_packs(&self) -> Vec<bool> {
        self.health_packs.iter().map(Option::is_none).collect()
    }

    /// Whether each map barrel is there now, in map order.
    pub fn barrels(&self) -> Vec<bool> {
        self.barrels.iter().map(Barrel::there).collect()
    }

    /// Swaps in another map and weapon rules for a round there. Its spawners
    /// start empty and everyone is left dead, so `respawn_all` places players
    /// without regard to where they stood on the old map, and `reset_pickups`
    /// fills them. Lag compensation forgets poses on the old map, and rockets
    /// and grenades in flight there are gone.
    pub fn change_map(&mut self, map: Arc<Map>, rules: WeaponRules) {
        self.pickups = vec![Pickup { weapon: None, refill_tick: None }; map.weapons.len()];
        self.health_packs = vec![None; map.health_packs.len()];
        self.barrels = vec![Barrel::FRESH; map.barrels.len()];
        self.vehicles = new_vehicles(&map);
        self.rockets.clear();
        self.grenades.clear();
        self.map = map;
        self.rules = rules;
        self.history.clear();
        for p in self.players.iter_mut().flatten() {
            p.alive = false;
            p.vehicle = None;
        }
    }

    /// Puts every vehicle back at its spawner, whole and empty, as at the
    /// start of a round.
    pub fn reset_vehicles(&mut self) {
        (0..self.vehicles.len()).for_each(|v| self.respawn_vehicle(v));
    }

    /// Every vehicle that isn't destroyed, for snapshots.
    pub fn vehicle_states(&self) -> Vec<VehicleState> {
        self.vehicles
            .iter()
            .enumerate()
            .filter(|(_, c)| c.alive)
            .map(|(i, c)| {
                let b = c.model.body();
                VehicleState {
                    id: i as u8,
                    kind: c.model.kind(),
                    pos: b.pos,
                    rot: b.rot,
                    health: c.health,
                    colour: c.colour,
                    aim: c.model.aim(),
                }
            })
            .collect()
    }

    pub fn set_name(&mut self, id: u8, name: String) {
        if let Some(Some(p)) = self.players.get_mut(id as usize) {
            p.name = name;
        }
    }

    /// Sets a player's model colour. A vehicle they're driving changes to it.
    pub fn set_colour(&mut self, id: u8, colour: u32) {
        let Some(Some(p)) = self.players.get_mut(id as usize) else { return };
        p.colour = colour;
        if let Some(car) = p.vehicle.map(|v| &mut self.vehicles[v]).filter(|c| c.driver() == Some(id)) {
            car.colour = p.shown_colour();
        }
    }

    /// Puts a player on a team, or none. It takes effect at once, but they
    /// only move to their team's spawns the next time they spawn.
    pub fn set_team(&mut self, id: u8, team: Option<u8>) {
        let Some(Some(p)) = self.players.get_mut(id as usize) else { return };
        p.team = team;
        if let Some(car) = p.vehicle.map(|v| &mut self.vehicles[v]).filter(|c| c.driver() == Some(id)) {
            car.colour = p.shown_colour();
        }
    }

    /// True if `a` and `b` are different players on the same team.
    pub fn teammates(&self, a: u8, b: u8) -> bool {
        let team = |id| self.player(id).and_then(|p| p.team);
        a != b && team(a).is_some() && team(a) == team(b)
    }

    /// Fills every weapon spawner and puts back every health pack and
    /// barrel, as at the start of a round.
    pub fn reset_pickups(&mut self) {
        (0..self.pickups.len()).for_each(|i| self.fill(i));
        self.health_packs.fill(None);
        self.barrels.fill(Barrel::FRESH);
        self.events.push(GameEvent::Pickups);
    }

    /// Leaves a player with `health`, as if hurt, for tests outside this
    /// module.
    #[cfg(test)]
    pub(crate) fn set_health(&mut self, id: u8, health: u8) {
        self.players[id as usize].as_mut().unwrap().health = health;
    }

    /// Moves a player to `pos`, or kills them where they stand, for tests
    /// outside this module.
    #[cfg(test)]
    pub(crate) fn teleport(&mut self, id: u8, pos: Vec3, alive: bool) {
        let p = self.players[id as usize].as_mut().unwrap();
        (p.pos, p.alive) = (pos, alive);
    }

    /// Puts a player in vehicle `v`, as if they'd got in, for tests outside
    /// this module.
    #[cfg(test)]
    pub(crate) fn put_in_vehicle(&mut self, id: u8, v: usize) {
        self.get_in(id, v);
    }

    pub fn player(&self, id: u8) -> Option<&Player> {
        self.players.get(id as usize)?.as_ref()
    }

    pub fn players(&self) -> impl Iterator<Item = (u8, &Player)> {
        self.players.iter().enumerate().filter_map(|(i, p)| Some((i as u8, p.as_ref()?)))
    }

    pub fn add_player(&mut self, id: u8, name: String) {
        self.add_player_on(id, name, None);
    }

    /// Adds a player on `team`, at one of that team's spawns.
    pub fn add_player_on(&mut self, id: u8, name: String, team: Option<u8>) {
        let weapons = self.spawn_weapons();
        let mut p = Player::new(name, self.map.spawns[0], weapons);
        p.grenades = self.spawn_grenades();
        p.colour = DEFAULT_COLOURS[id as usize];
        p.team = team;
        self.players[id as usize] = Some(p);
        let spawn = self.pick_spawn(id);
        let p = self.players[id as usize].as_mut().unwrap();
        (p.pos, p.yaw) = (spawn.pos, spawn.yaw);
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
        self.player(id)?;
        self.leave_seat(id);
        for car in &mut self.vehicles {
            if car.last_driver == Some(id) {
                car.last_driver = None;
            }
            if car.wrecked_by == Some(id) {
                car.wrecked_by = None;
            }
        }
        for r in self.rockets.iter_mut().filter(|r| r.owner == Some(id)) {
            r.owner = None;
        }
        for g in self.grenades.iter_mut().filter(|g| g.owner == Some(id)) {
            g.owner = None;
        }
        for b in self.barrels.iter_mut().filter(|b| b.lit_by == Some(id)) {
            b.lit_by = None;
        }
        self.players[id as usize].take()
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

    /// One tick: respawns and spawner refills, then every player's input,
    /// then vehicles and their guns, then every shot, then rockets and
    /// grenades, then
    /// barrels and vehicles blowing up, then health packs and interactions. Each shot is
    /// traced against other players and vehicles as they were at the
    /// shooter's view time (see `pose_at`), and against the map as it is.
    /// Rockets meet everything as it is now.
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
        let mut refilled = false;
        for i in 0..self.pickups.len() {
            if self.pickups[i].refill_tick.is_some_and(|t| self.tick >= t) {
                self.fill(i);
                refilled = true;
            }
        }
        let tick = self.tick;
        for pack in self.health_packs.iter_mut().filter(|p| p.is_some_and(|t| tick >= t)) {
            *pack = None;
            refilled = true;
        }
        for barrel in self.barrels.iter_mut().filter(|b| b.respawn_tick.is_some_and(|t| tick >= t)) {
            *barrel = Barrel::FRESH;
            refilled = true;
        }
        if refilled {
            self.events.push(GameEvent::Pickups);
        }
        for v in 0..self.vehicles.len() {
            if !self.vehicles[v].alive && self.tick >= self.vehicles[v].respawn_tick {
                self.respawn_vehicle(v);
            }
        }

        let mut shots = Vec::new();
        let mut launches = Vec::new();
        let mut throws = Vec::new();
        let mut interacting = Vec::new();
        for (id, slot) in self.players.iter_mut().enumerate() {
            let Some(p) = slot else { continue };
            let Some(input) = p.queue.pop_front() else { continue };
            p.last_input_seq = input.seq;
            let action = step_player(p, &input, &self.map, self.frozen);
            if let Some(car) = p.vehicle.map(|v| &mut self.vehicles[v]).filter(|c| c.driver() == Some(id as u8)) {
                car.controls = Controls {
                    steer: input.move_x.clamp(-1.0, 1.0),
                    throttle: input.move_y.clamp(-1.0, 1.0),
                    aim: aim_dir(p.yaw, p.pitch),
                };
                car.trigger = input.buttons & BTN_FIRE != 0;
                car.view = input.view_time();
            }
            let [stray_yaw, stray_pitch] = action.stray;
            let aim = |[yaw, pitch]: [f32; 2]| {
                let pitch = (p.pitch + action.spray + stray_pitch + pitch).min(std::f32::consts::FRAC_PI_2);
                aim_dir(p.yaw + stray_yaw + yaw, pitch)
            };
            let (shooter, origin) = (id as u8, p.eye());
            match action.fired {
                Some(weapon) if weapon.stats().rocket => {
                    launches.push(Launch { shooter, origin, dir: aim([0.0; 2]), speed: ROCKET_SPEED, vehicle: None });
                }
                Some(weapon) => {
                    let stats = weapon.stats();
                    for i in 0..stats.pellets {
                        let dir = aim(pellet_offset(i, stats.pellets, stats.pellet_spread));
                        shots.push(Shot { shooter, weapon, origin, dir, view: input.view_time(), vehicle: None });
                    }
                }
                None => {}
            }
            if action.thrown {
                throws.push((shooter, origin, scale(aim_dir(p.yaw, p.pitch), GRENADE_SPEED)));
            }
            if action.interact {
                interacting.push(id as u8);
            }
        }
        self.step_vehicles();
        self.fire_vehicles(&mut shots, &mut launches);

        // Trace every shot before applying damage, so two players who fire
        // on the same tick can trade kills.
        let traced: Vec<_> = shots.iter().map(|shot| self.trace_shot(shot)).collect();
        for (Shot { shooter, weapon, origin, .. }, (end, target)) in shots.into_iter().zip(traced) {
            let (hit, headshot) = match target {
                Some(Target::Player(id, head)) => (Some(id), head),
                _ => (None, false),
            };
            let vehicle = match target {
                Some(Target::Vehicle(v)) => Some(v),
                _ => None,
            };
            self.events.push(GameEvent::Shot { shooter, weapon, origin, end, hit, headshot, vehicle: vehicle.map(|v| v as u8) });
            let stats = weapon.stats();
            match target {
                Some(Target::Player(victim, head)) if self.damage_enabled => {
                    self.damage(shooter, victim, if head { stats.headshot_damage } else { stats.damage }, KillCause::Shot);
                }
                Some(Target::Vehicle(v)) => self.attack_vehicle(v, Some(shooter), stats.damage),
                Some(Target::Barrel(b)) => self.damage_barrel(b, Some(shooter), stats.damage),
                _ => {}
            }
        }
        // Rockets fired this tick sit at the muzzle until the next.
        self.step_rockets();
        for launch in launches {
            self.launch_rocket(launch);
        }
        // Grenades thrown this tick likewise sit in the thrower's hand.
        self.step_grenades();
        for (owner, pos, vel) in throws {
            let id = self.next_grenade;
            self.next_grenade = id.wrapping_add(1);
            self.grenades.push(Grenade { id, owner: Some(owner), pos, vel, fuse_tick: self.tick + GRENADE_FUSE_TICKS });
        }
        self.blow_up_barrels();
        self.blow_up_wrecks();

        // Lowest player ID first, if two reach for one health pack, weapon or
        // seat.
        self.take_health_packs();
        self.take_ammo();
        for id in interacting {
            self.interact(id);
        }

        self.record_frame();
    }

    /// Runs every vehicle's physics, then crash damage, then roadkills.
    /// Everyone inside moves with their vehicle.
    fn step_vehicles(&mut self) {
        for v in 0..self.vehicles.len() {
            let car = &mut self.vehicles[v];
            if !car.alive {
                continue;
            }
            // Only a driver moves a vehicle: blasts don't push it and the
            // map never moves, so once an empty one stops, stepping it
            // changes nothing. The occupants check also keeps a passenger
            // getting in placed on it.
            if !car.occupants.is_empty() {
                car.still_ticks = 0;
            } else if car.still_ticks >= SLEEP_TICKS {
                continue;
            }
            let controls = car.driver().map(|_| car.controls);
            let impact = car.model.step(controls, &self.map);
            let body = car.model.body();
            if car.occupants.is_empty() && body.speed() < SLEEP_SPEED && len(body.spin) < SLEEP_SPEED {
                car.still_ticks += 1;
            } else {
                car.still_ticks = 0;
            }
            let (pos, blame) = (car.model.body().pos, car.blame());
            for &id in &car.occupants {
                let p = self.players[id as usize].as_mut().unwrap();
                p.pos = pos;
                p.vel_y = 0.0;
            }
            if impact > CRASH_SPEED {
                self.damage_vehicle(v, blame, ((impact - CRASH_SPEED) * CRASH_DAMAGE) as u16);
            }
            self.roadkills(v);
        }
    }

    /// Kills everyone on foot that vehicle `v` touches while going at least
    /// ROADKILL_SPEED.
    fn roadkills(&mut self, v: usize) {
        let car = &self.vehicles[v];
        let body = *car.model.body();
        if !self.damage_enabled || body.speed() < ROADKILL_SPEED {
            return;
        }
        let (kind, blame) = (car.model.kind(), car.blame());
        // The player as a capsule: points up the middle of their collision
        // box, PLAYER_HALF_WIDTH thick.
        let touches = |pos: Vec3| {
            (0..5).any(|i| {
                let y = PLAYER_HALF_WIDTH + (PLAYER_HEIGHT - 2.0 * PLAYER_HALF_WIDTH) * i as f32 / 4.0;
                vehicle::distance(kind, body.pos, body.rot, add(pos, [0.0, y, 0.0])) <= PLAYER_HALF_WIDTH
            })
        };
        let victims: Vec<u8> =
            self.players().filter(|(_, p)| p.alive && p.vehicle.is_none() && touches(p.pos)).map(|(id, _)| id).collect();
        for id in victims {
            self.damage(blame.unwrap_or(id), id, MAX_HEALTH.into(), KillCause::Roadkill);
        }
    }

    /// Every vehicle whose driver holds fire fires its gun, if it has one
    /// and it's ready: a shot or rocket from each muzzle, credited to the
    /// driver.
    fn fire_vehicles(&mut self, shots: &mut Vec<Shot>, launches: &mut Vec<Launch>) {
        for (v, car) in self.vehicles.iter_mut().enumerate() {
            let kind = car.model.kind();
            let (Some(shooter), Some(gun)) = (car.driver(), &kind.stats().gun) else { continue };
            if !car.alive || !car.trigger || self.tick < car.ready_tick {
                continue;
            }
            car.ready_tick = self.tick + gun.fire_interval;
            for (origin, dir) in vehicle::muzzles(kind, car.model.body(), car.model.aim()) {
                if gun.weapon.stats().rocket {
                    launches.push(Launch { shooter, origin, dir, speed: gun.rocket_speed, vehicle: Some(v) });
                } else {
                    shots.push(Shot { shooter, weapon: gun.weapon, origin, dir, view: car.view, vehicle: Some(v) });
                }
            }
        }
    }

    fn launch_rocket(&mut self, launch: Launch) {
        let Launch { shooter, origin, dir, speed, vehicle } = launch;
        let rocket = self.next_rocket;
        self.next_rocket = rocket.wrapping_add(1);
        self.rockets.push(Rocket { id: rocket, owner: Some(shooter), origin, dir, speed, fired: self.tick, vehicle });
        self.events.push(GameEvent::RocketFired { rocket, shooter, tick: self.tick, origin, dir, speed });
    }

    /// Moves every rocket one tick along its path. One that meets a player,
    /// vehicle, map box, the floor or the edge of the bounds on the way blows
    /// up there, and one that has flown ROCKET_LIFETIME_TICKS blows up where
    /// it is. Whoever fired it can't hit themselves directly, nor the vehicle
    /// it was fired from.
    fn step_rockets(&mut self) {
        let mut i = 0;
        while i < self.rockets.len() {
            let r = &self.rockets[i];
            let step = r.speed * DT;
            let age = self.tick.wrapping_sub(r.fired);
            let from = add(r.origin, scale(r.dir, (age - 1) as f32 * step));
            let (t, target) = self.rocket_hit(r.owner, r.vehicle, from, r.dir, step);
            if t < step || age >= ROCKET_LIFETIME_TICKS {
                let short = if t < step { BLAST_STANDOFF } else { 0.0 };
                let at = add(from, scale(r.dir, (t - short).max(0.0)));
                let r = self.rockets.remove(i);
                self.explode(r, at, target);
            } else {
                i += 1;
            }
        }
    }

    /// How far a rocket flying from `from` along `dir` gets, up to `max_t`,
    /// and the player, vehicle or barrel it hits there, if it does. Players
    /// and vehicles move before rockets, so one can move over the point a
    /// rocket has reached. The ray tests miss from inside a box, so that's
    /// checked first: a rocket inside someone's body or a vehicle hits it
    /// there. One inside a barrel hits it too.
    fn rocket_hit(&self, owner: Option<u8>, own: Option<usize>, from: Vec3, dir: Vec3, max_t: f32) -> (f32, Option<Target>) {
        let mut max_t = self.map.raycast(from, dir, max_t);
        // The bounds are walls to rockets, as to players.
        let [x0, z0, x1, z1] = self.map.bounds;
        for (axis, lo, hi) in [(0, x0, x1), (2, z0, z1)] {
            let edge = if dir[axis] > 0.0 { hi } else { lo };
            if dir[axis] != 0.0 {
                max_t = max_t.min(((edge - from[axis]) / dir[axis]).max(0.0));
            }
        }
        let mut target = None;
        for (id, p) in self.players().filter(|&(id, p)| Some(id) != owner && p.alive && p.vehicle.is_none()) {
            let pose = p.pose();
            let hit = if in_body(from, &pose) { Some((0.0, false)) } else { ray_hitboxes(from, dir, &pose) };
            if let Some((t, head)) = hit.filter(|&(t, _)| t < max_t) {
                max_t = t;
                target = Some(Target::Player(id, head));
            }
        }
        for (v, car) in self.vehicles.iter().enumerate().filter(|&(v, c)| c.alive && Some(v) != own) {
            let (kind, b) = (car.model.kind(), car.model.body());
            let hit = if vehicle::distance(kind, b.pos, b.rot, from) == 0.0 {
                Some(0.0)
            } else {
                vehicle::ray_hit(kind, b.pos, b.rot, from, dir)
            };
            if let Some(t) = hit.filter(|&t| t < max_t) {
                max_t = t;
                target = Some(Target::Vehicle(v));
            }
        }
        if let Some((t, b)) = self.ray_barrels(from, dir).filter(|&(t, _)| t < max_t) {
            max_t = t;
            target = Some(Target::Barrel(b));
        }
        (max_t, target)
    }

    /// The nearest barrel standing in the way of a ray: its distance and
    /// index. 0 if the ray starts inside one.
    fn ray_barrels(&self, origin: Vec3, dir: Vec3) -> Option<(f32, usize)> {
        let standing = self.barrels.iter().zip(&self.map.barrels).enumerate().filter(|(_, (b, _))| b.there());
        standing
            .filter_map(|(i, (_, &base))| Some((ray_cylinder(origin, dir, base, BARREL_RADIUS, BARREL_HEIGHT)?, i)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Blows up every grenade whose fuse is up, then moves the rest one tick
    /// along (see `fly_grenade`).
    fn step_grenades(&mut self) {
        let mut i = 0;
        while i < self.grenades.len() {
            if self.tick >= self.grenades[i].fuse_tick {
                let g = self.grenades.remove(i);
                let blast = self.blast(g.pos, None, Weapon::Grenade.stats().damage as f32, GRENADE_RADIUS);
                let hit = blast.players.iter().any(|&(id, _)| Some(id) != g.owner);
                self.events.push(GameEvent::GrenadeExploded { grenade: g.id, pos: g.pos, hit });
                self.apply_blast(blast, g.owner, KillCause::Grenade);
                continue;
            }
            let g = &mut self.grenades[i];
            (g.pos, g.vel) = fly_grenade(&self.map, g.pos, g.vel);
            i += 1;
        }
    }

    /// Every grenade on its way, for snapshots.
    pub fn grenades(&self) -> Vec<GrenadeState> {
        self.grenades.iter().map(|g| GrenadeState { id: g.id, pos: g.pos }).collect()
    }

    /// Blows up a rocket at `at` (see `blast`), credited to whoever fired it.
    fn explode(&mut self, r: Rocket, at: Vec3, direct: Option<Target>) {
        let blast = self.blast(at, direct, Weapon::Rocket.stats().damage as f32, SPLASH_RADIUS);
        let hit = blast.players.iter().any(|&(id, _)| Some(id) != r.owner);
        self.events.push(GameEvent::RocketExploded { rocket: r.id, pos: at, hit });
        self.apply_blast(blast, r.owner, KillCause::Rocket);
    }

    /// What a blast at `at` does. `direct`, what a rocket hit, takes `full`
    /// damage. Every other player on foot, vehicle and standing barrel
    /// within `radius` takes less the further away its nearest point is,
    /// unless the map shields all of it from the blast.
    fn blast(&self, at: Vec3, direct: Option<Target>, full: f32, radius: f32) -> Blast {
        let falloff = |d: f32| (full * (1.0 - d / radius)).round().max(0.0);
        let mut blast = Blast::default();
        for (id, p) in self.players().filter(|(_, p)| p.alive && p.vehicle.is_none()) {
            let amount = if matches!(direct, Some(Target::Player(v, _)) if v == id) {
                full
            } else {
                let lo = [p.pos[0] - PLAYER_HALF_WIDTH, p.pos[1], p.pos[2] - PLAYER_HALF_WIDTH];
                let height = player_height(p.crouched);
                let hi = [p.pos[0] + PLAYER_HALF_WIDTH, p.pos[1] + height, p.pos[2] + PLAYER_HALF_WIDTH];
                let nearest = [0, 1, 2].map(|i| at[i].clamp(lo[i], hi[i]));
                let middle = add(p.pos, [0.0, height / 2.0, 0.0]);
                let shielded = !self.clear_between(at, nearest) && !self.clear_between(at, middle);
                if shielded { 0.0 } else { falloff(len(sub(nearest, at))) }
            };
            if amount > 0.0 {
                blast.players.push((id, amount as u16));
            }
        }
        for (v, car) in self.vehicles.iter().enumerate().filter(|(_, c)| c.alive) {
            let b = car.model.body();
            let amount = if direct == Some(Target::Vehicle(v)) {
                full
            } else if self.clear_between(at, b.pos) {
                falloff(vehicle::distance(car.model.kind(), b.pos, b.rot, at))
            } else {
                0.0
            };
            if amount > 0.0 {
                blast.vehicles.push((v, amount as u16));
            }
        }
        for (i, &base) in self.map.barrels.iter().enumerate().filter(|&(i, _)| self.barrels[i].there()) {
            let amount = if direct == Some(Target::Barrel(i)) {
                full
            } else if self.clear_between(at, barrel_centre(base)) {
                falloff(barrel_distance(base, at))
            } else {
                0.0
            };
            if amount > 0.0 {
                blast.barrels.push((i, amount as u16));
            }
        }
        blast
    }

    /// Does a blast's damage, blamed on `owner`. With nobody to blame,
    /// anyone it kills killed themselves.
    fn apply_blast(&mut self, blast: Blast, owner: Option<u8>, cause: KillCause) {
        for (id, amount) in blast.players {
            if self.damage_enabled {
                self.damage(owner.unwrap_or(id), id, amount, cause);
            }
        }
        for (v, amount) in blast.vehicles {
            self.attack_vehicle(v, owner, amount);
        }
        for (b, amount) in blast.barrels {
            self.damage_barrel(b, owner, amount);
        }
    }

    /// Takes health off a barrel. One with none left blows up later in the
    /// tick (see `blow_up_barrels`), set off by `attacker`.
    fn damage_barrel(&mut self, b: usize, attacker: Option<u8>, amount: u16) {
        let barrel = &mut self.barrels[b];
        if !self.damage_enabled || !barrel.there() || barrel.health == 0 {
            return;
        }
        barrel.health = barrel.health.saturating_sub(amount);
        if barrel.health == 0 {
            barrel.lit_by = attacker;
        }
    }

    /// Every standing barrel with no health left blows up at its middle,
    /// like a rocket that hit nothing, credited to whoever set it off.
    /// Barrels that its blast sets off wait for the next tick, so a row of
    /// them goes off one after another.
    fn blow_up_barrels(&mut self) {
        let lit = |b: &usize| self.barrels[*b].there() && self.barrels[*b].health == 0;
        let lit: Vec<usize> = (0..self.barrels.len()).filter(lit).collect();
        for b in lit {
            self.barrels[b].respawn_tick = Some(self.tick + BARREL_RESPAWN_TICKS);
            let at = barrel_centre(self.map.barrels[b]);
            let blast = self.blast(at, None, Weapon::Rocket.stats().damage as f32, SPLASH_RADIUS);
            self.events.push(GameEvent::BarrelExploded { barrel: b as u8, pos: at });
            self.events.push(GameEvent::Pickups);
            self.apply_blast(blast, self.barrels[b].lit_by, KillCause::Barrel);
        }
    }

    /// True if no map box or the floor comes between `a` and `b`.
    fn clear_between(&self, a: Vec3, b: Vec3) -> bool {
        let d = len(sub(b, a));
        d < 1e-3 || self.map.raycast(a, scale(sub(b, a), 1.0 / d), d) >= d - 1e-3
    }

    /// Damages a vehicle on purpose, as shots and blasts do: one with any of
    /// the attacker's teammates inside takes none.
    fn attack_vehicle(&mut self, v: usize, attacker: Option<u8>, amount: u16) {
        if let Some(a) = attacker
            && self.vehicles[v].occupants.iter().any(|&id| self.teammates(a, id))
        {
            return;
        }
        self.damage_vehicle(v, attacker, amount);
    }

    /// Takes health off a vehicle. Destroyed vehicles blow up later in the
    /// tick (see `blow_up_wrecks`), blamed on `attacker`.
    fn damage_vehicle(&mut self, v: usize, attacker: Option<u8>, amount: u16) {
        let car = &mut self.vehicles[v];
        if !self.damage_enabled || !car.alive || car.health == 0 {
            return;
        }
        car.health = car.health.saturating_sub(amount);
        if car.health == 0 {
            car.wrecked_by = attacker;
        }
    }

    /// Every vehicle with no health left explodes, killing everyone inside.
    /// Whoever wrecked it gets the kills; with nobody to blame, or for their
    /// own teammates (a driver crashing with them aboard), each occupant
    /// killed themselves.
    fn blow_up_wrecks(&mut self) {
        for v in 0..self.vehicles.len() {
            let car = &mut self.vehicles[v];
            if !car.alive || car.health > 0 {
                continue;
            }
            car.alive = false;
            car.respawn_tick = self.tick + VEHICLE_RESPAWN_TICKS;
            let killer = car.wrecked_by;
            let inside = std::mem::take(&mut car.occupants);
            self.events.push(GameEvent::VehicleDestroyed { vehicle: v as u8, pos: car.model.body().pos });
            for id in inside {
                self.players[id as usize].as_mut().unwrap().vehicle = None;
                let killer = killer.filter(|&k| !self.teammates(k, id)).unwrap_or(id);
                self.damage(killer, id, MAX_HEALTH.into(), KillCause::Explosion);
            }
        }
    }

    fn respawn_vehicle(&mut self, v: usize) {
        for id in std::mem::take(&mut self.vehicles[v].occupants) {
            self.players[id as usize].as_mut().unwrap().vehicle = None;
        }
        let spawner = self.map.vehicles[v];
        let car = &mut self.vehicles[v];
        car.model.place(spawner.pos, spawner.yaw);
        car.alive = true;
        car.health = spawner.kind.stats().health;
        car.controls = Controls::default();
        car.trigger = false;
        car.ready_tick = 0;
        car.last_driver = None;
        car.wrecked_by = None;
        car.colour = VEHICLE_COLOUR;
        car.still_ticks = 0;
    }

    fn record_frame(&mut self) {
        let mut poses = [None; MAX_PLAYERS];
        for (id, p) in self.players() {
            poses[id as usize] = Some(p.pose());
        }
        let vehicles = self.vehicles.iter().map(|c| c.alive.then(|| (c.model.body().pos, c.model.body().rot))).collect();
        self.history.push_back(Frame { tick: self.tick, poses, vehicles });
        while self.history.len() > MAX_REWIND_TICKS as usize {
            self.history.pop_front();
        }
    }

    /// The recorded frame for `tick`, if it's still in the history.
    fn frame(&self, tick: u32) -> Option<&Frame> {
        let newest = self.history.back()?.tick;
        let back = newest.checked_sub(tick)? as usize;
        self.history.get(self.history.len().checked_sub(back + 1)?)
    }

    /// A player's pose at fractional tick `t`, clamped to the last
    /// MAX_REWIND_TICKS. Between two recorded ticks it interpolates like the
    /// client does, snapping to the nearer tick across a respawn or death.
    /// None if the player didn't exist then.
    fn pose_at(&self, id: u8, t: f64) -> Option<Pose> {
        let p = self.player(id)?;
        let now = p.pose();
        let t = t.clamp(self.tick.saturating_sub(MAX_REWIND_TICKS) as f64, self.tick as f64);
        let lo_tick = t.floor() as u32;
        if lo_tick >= self.tick {
            return Some(now);
        }
        let recorded = |tick: u32| -> Option<Pose> {
            if tick == self.tick {
                return Some(now);
            }
            self.frame(tick)?.poses[id as usize]
        };
        let frac = (t - lo_tick as f64) as f32;
        let (lo, hi) = match (recorded(lo_tick), recorded(lo_tick + 1)) {
            (Some(lo), Some(hi)) => (lo, hi),
            (lo, hi) => return lo.or(hi),
        };
        let nearer = if frac < 0.5 { lo } else { hi };
        if lo.alive != hi.alive || len(sub(hi.pos, lo.pos)) > TELEPORT_DISTANCE {
            return Some(nearer);
        }
        // Turn the short way round, as the client's lerp_angle does.
        let turn = (hi.yaw - lo.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        Some(Pose {
            pos: add(lo.pos, scale(sub(hi.pos, lo.pos), frac)),
            yaw: lo.yaw + turn * frac,
            sprinting: nearer.sprinting,
            crouched: nearer.crouched,
            alive: lo.alive,
        })
    }

    /// Vehicle `v`'s position and rotation at fractional tick `t`, the way
    /// `pose_at` places players. None if it was destroyed then.
    fn vehicle_pose_at(&self, v: usize, t: f64) -> Option<(Vec3, Quat)> {
        let car = &self.vehicles[v];
        let now = car.alive.then(|| (car.model.body().pos, car.model.body().rot));
        let t = t.clamp(self.tick.saturating_sub(MAX_REWIND_TICKS) as f64, self.tick as f64);
        let lo_tick = t.floor() as u32;
        let recorded = |tick: u32| if tick >= self.tick { now } else { *self.frame(tick)?.vehicles.get(v)? };
        let frac = (t - lo_tick as f64) as f32;
        match (recorded(lo_tick), recorded(lo_tick + 1)) {
            (Some(lo), Some(hi)) if len(sub(hi.0, lo.0)) <= TELEPORT_DISTANCE => {
                Some((add(lo.0, scale(sub(hi.0, lo.0), frac)), slerp(lo.1, hi.1, frac)))
            }
            // Respawned or destroyed in between: the nearer tick.
            (lo, hi) => if frac < 0.5 { lo } else { hi },
        }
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
                sprinting: p.sprinting,
                crouched: p.crouched,
                zoomed: p.zoomed,
                frozen: self.frozen,
                weapons: p.weapons,
                active_slot: p.active_slot as u8,
                cooldowns: p.cooldowns,
                spray: p.spray,
                clip: p.clip,
                spare: p.spare,
                reload: p.reload,
                grenades: p.grenades,
                vehicle: p.vehicle.map(|v| v as u8),
                seat: p.vehicle.map_or(0, |v| self.vehicles[v].occupants.iter().position(|&o| o == id).unwrap() as u8),
            })
            .collect()
    }

    /// Returns where a shot ends and what it hit there. The ray stops at the
    /// first hitbox, vehicle, barrel, map box, the floor, or the weapon's range.
    /// Hitboxes and vehicles are where they were at the shot's view time
    /// (None means now), and barrels as they are now. A player must be on
    /// foot and alive both then and now, and a vehicle not destroyed. It
    /// can't hit the shooter or the vehicle it was fired from.
    fn trace_shot(&self, shot: &Shot) -> (Vec3, Option<Target>) {
        let &Shot { shooter, weapon, origin, dir, view, vehicle: own } = shot;
        let view = view.unwrap_or(self.tick as f64);
        let mut max_t = self.map.raycast(origin, dir, weapon.stats().range);
        let mut target = None;
        for (id, _) in self.players().filter(|&(id, p)| id != shooter && p.alive && p.vehicle.is_none()) {
            let Some(pose) = self.pose_at(id, view).filter(|p| p.alive) else {
                continue;
            };
            if let Some((t, head)) = ray_hitboxes(origin, dir, &pose).filter(|&(t, _)| t < max_t) {
                max_t = t;
                target = Some(Target::Player(id, head));
            }
        }
        for (v, car) in self.vehicles.iter().enumerate().filter(|&(v, c)| c.alive && Some(v) != own) {
            let Some((pos, rot)) = self.vehicle_pose_at(v, view) else { continue };
            if let Some(t) = vehicle::ray_hit(car.model.kind(), pos, rot, origin, dir).filter(|&t| t < max_t) {
                max_t = t;
                target = Some(Target::Vehicle(v));
            }
        }
        if let Some((t, b)) = self.ray_barrels(origin, dir).filter(|&(t, _)| t < max_t) {
            max_t = t;
            target = Some(Target::Barrel(b));
        }
        (add(origin, scale(dir, max_t)), target)
    }

    /// Hurts `victim`, unless `attacker` is their teammate.
    fn damage(&mut self, attacker: u8, victim: u8, amount: u16, cause: KillCause) {
        if self.teammates(attacker, victim) {
            return;
        }
        let tick = self.tick;
        let Some(Some(v)) = self.players.get_mut(victim as usize) else { return };
        if !v.alive {
            return;
        }
        v.health = u16::from(v.health).saturating_sub(amount) as u8;
        if v.health == 0 {
            v.alive = false;
            v.vel_y = 0.0;
            v.respawn_tick = tick + RESPAWN_TICKS;
            self.events.push(GameEvent::Killed { killer: attacker, victim, cause });
            self.leave_seat(victim);
        }
    }

    fn respawn(&mut self, id: u8) {
        self.leave_seat(id);
        let spawn = self.pick_spawn(id);
        let weapons = self.spawn_weapons();
        let grenades = self.spawn_grenades();
        let p = self.players[id as usize].as_mut().unwrap();
        p.grenades = grenades;
        p.pos = spawn.pos;
        p.yaw = spawn.yaw;
        p.vel_y = 0.0;
        p.health = MAX_HEALTH;
        p.alive = true;
        p.arm_all(weapons);
        self.events.push(GameEvent::Spawned { player: id, pos: spawn.pos, yaw: spawn.yaw });
    }

    /// Puts a weapon in spawner `i`: its own, if this game uses it, or for a
    /// spawner without one, a random weapon from the game's list.
    fn fill(&mut self, i: usize) {
        let weapon = match self.map.weapons[i].weapon {
            Some(w) => Some(w).filter(|w| self.rules.available.contains(w)),
            None => self.random_weapon(),
        };
        self.pickups[i] = Pickup { weapon, refill_tick: None };
    }

    /// What a player spawning now starts with, primary and secondary. A
    /// random primary avoids the secondary when there's another gun, and a
    /// secondary that matches the primary is left out. Random ones are never
    /// grenades, which go in no slot.
    fn spawn_weapons(&mut self) -> [Option<Weapon>; 2] {
        let guns: Vec<_> = self.rules.available.iter().copied().filter(|w| !w.thrown()).collect();
        let secondary = match self.rules.secondary {
            SpawnWeapon::Random => self.pick(&guns),
            other => self.fixed(other),
        };
        let primary = match self.rules.spawn_weapon {
            SpawnWeapon::Random => {
                let others: Vec<_> = guns.iter().copied().filter(|&w| Some(w) != secondary).collect();
                if others.is_empty() { self.pick(&guns) } else { self.pick(&others) }
            }
            other => self.fixed(other),
        };
        // The same weapon twice is just the one.
        [primary, secondary.filter(|&w| Some(w) != primary)]
    }

    fn fixed(&self, spawn: SpawnWeapon) -> Option<Weapon> {
        match spawn {
            SpawnWeapon::Fixed(w) => Some(w),
            _ => None,
        }
    }

    /// SPAWN_GRENADES if the game uses grenades, else none.
    fn spawn_grenades(&self) -> u8 {
        if self.rules.available.contains(&Weapon::Grenade) { SPAWN_GRENADES } else { 0 }
    }

    /// One of the game's weapons at random, or None if it has none.
    fn random_weapon(&mut self) -> Option<Weapon> {
        let available = self.rules.available.clone();
        self.pick(&available)
    }

    /// One of `weapons` at random, or None if it's empty.
    fn pick(&mut self, weapons: &[Weapon]) -> Option<Weapon> {
        if weapons.is_empty() {
            return None;
        }
        Some(weapons[(self.rng.next_u64() % weapons.len() as u64) as usize])
    }

    /// Every hurt player on foot takes a health pack they touch, if there's
    /// one there, and is back to full health.
    fn take_health_packs(&mut self) {
        for p in self.players.iter_mut().flatten() {
            if !p.alive || p.vehicle.is_some() || p.health >= MAX_HEALTH {
                continue;
            }
            let packs = &self.map.health_packs;
            let there =
                |i: &usize| self.health_packs[*i].is_none() && touches_health_pack(p.pos, p.crouched, packs[*i]);
            let Some(i) = (0..packs.len()).find(there) else { continue };
            p.health = MAX_HEALTH;
            self.health_packs[i] = Some(self.tick + HEALTH_RESPAWN_TICKS);
            self.events.push(GameEvent::Pickups);
        }
    }

    /// Interact pressed: a player in a vehicle gets out. Otherwise they pick
    /// up the nearest weapon in reach or get into the nearest vehicle in
    /// reach, whichever is nearer, the weapon on a tie.
    fn interact(&mut self, id: u8) {
        let Some(p) = self.player(id).filter(|p| p.alive) else { return };
        if p.vehicle.is_some() {
            return self.get_out(id);
        }
        match (self.weapon_in_reach(p), self.vehicle_in_reach(p)) {
            (Some((dw, _)), Some((dv, v))) if dv < dw => self.get_in(id, v),
            (Some((_, i)), _) => self.pick_up(id, i),
            (None, Some((_, v))) => self.get_in(id, v),
            (None, None) => {}
        }
    }

    /// The nearest weapon within PICKUP_RADIUS of a player that they aren't
    /// already holding, and not a grenade: its distance and spawner.
    fn weapon_in_reach(&self, p: &Player) -> Option<(f32, usize)> {
        let mut nearest: Option<(f32, usize)> = None;
        for (i, pickup) in self.pickups.iter().enumerate() {
            let Some(w) = pickup.weapon.filter(|w| !w.thrown()) else { continue };
            let d = len(sub(self.map.weapons[i].pos, p.pos));
            if d <= PICKUP_RADIUS && !p.weapons.contains(&Some(w)) && nearest.is_none_or(|(best, _)| d < best) {
                nearest = Some((d, i));
            }
        }
        nearest
    }

    /// The nearest vehicle within VEHICLE_REACH of the middle of a player's
    /// collision box: its distance and index.
    fn vehicle_in_reach(&self, p: &Player) -> Option<(f32, usize)> {
        let middle = add(p.pos, [0.0, PLAYER_HEIGHT / 2.0, 0.0]);
        let mut nearest: Option<(f32, usize)> = None;
        for (v, car) in self.vehicles.iter().enumerate().filter(|(_, c)| c.alive) {
            let b = car.model.body();
            let d = vehicle::distance(car.model.kind(), b.pos, b.rot, middle);
            if d <= VEHICLE_REACH && nearest.is_none_or(|(best, _)| d < best) {
                nearest = Some((d, v));
            }
        }
        nearest
    }

    /// Takes the next seat in vehicle `v`. With nobody else in, that's the
    /// driver's, and the vehicle changes to the player's colour (their
    /// team's, in a team mode).
    fn get_in(&mut self, id: u8, v: usize) {
        let p = self.players[id as usize].as_mut().unwrap();
        let car = &mut self.vehicles[v];
        car.occupants.push(id);
        if car.occupants.len() == 1 {
            car.last_driver = Some(id);
            car.colour = p.shown_colour();
            car.controls = Controls::default();
            car.trigger = false;
        }
        p.vehicle = Some(v);
        p.pos = car.model.body().pos;
        p.vel_y = 0.0;
    }

    /// Gets out of a vehicle, onto the first clear spot beside it (see
    /// `exit_spot`). With nowhere clear, the player stays in.
    fn get_out(&mut self, id: u8) {
        let Some(v) = self.player(id).and_then(|p| p.vehicle) else { return };
        let Some(spot) = self.exit_spot(v) else { return };
        self.leave_seat(id);
        let p = self.players[id as usize].as_mut().unwrap();
        p.pos = spot;
        p.vel_y = 0.0;
    }

    /// Where someone getting out of vehicle `v` stands: beside the driver's
    /// door (its left), else beside the other side, behind, in front, or on
    /// top, the first spot inside the bounds and clear of the map. The sides
    /// and ends are past the farthest of its boxes, so out of a plane they're
    /// clear of its wings. Their feet go level with the bottom of a vehicle
    /// at rest on its wheels, so out of a plane in the air they fall.
    fn exit_spot(&self, v: usize) -> Option<Vec3> {
        let car = &self.vehicles[v];
        let (b, stats) = (car.model.body(), car.model.kind().stats());
        let mut fwd = rotate(b.rot, [0.0, 0.0, -1.0]);
        fwd[1] = 0.0;
        // Standing on its nose or tail, go by which way its roof faces.
        if len(fwd) < 0.1 {
            fwd = rotate(b.rot, [0.0, 1.0, 0.0]);
            fwd[1] = 0.0;
        }
        let fwd = if len(fwd) < 1e-3 { [0.0, 0.0, -1.0] } else { scale(fwd, 1.0 / len(fwd)) };
        let right = [-fwd[2], 0.0, fwd[0]];
        let reach = |axis: usize| stats.boxes.iter().map(|x| x.centre[axis].abs() + x.half[axis]).fold(0.0, f32::max);
        let side = reach(0) + PLAYER_HALF_WIDTH + EXIT_GAP;
        let end = reach(2) + PLAYER_HALF_WIDTH + EXIT_GAP;
        let feet = (b.pos[1] - stats.ride_height).max(0.0);
        let roof = stats.boxes.iter().map(|x| x.centre[1] + x.half[1]).fold(0.0, f32::max);
        let spots = [
            [b.pos[0] - right[0] * side, feet, b.pos[2] - right[2] * side],
            [b.pos[0] + right[0] * side, feet, b.pos[2] + right[2] * side],
            [b.pos[0] - fwd[0] * end, feet, b.pos[2] - fwd[2] * end],
            [b.pos[0] + fwd[0] * end, feet, b.pos[2] + fwd[2] * end],
            [b.pos[0], b.pos[1] + roof, b.pos[2]],
        ];
        spots.into_iter().find(|&s| self.map.player_fits(s, false))
    }

    /// Takes a player out of their vehicle's seats. If they were driving,
    /// the next one in takes the wheel, and the vehicle changes to their
    /// colour. Leaves the player's position alone.
    fn leave_seat(&mut self, id: u8) {
        let Some(v) = self.players[id as usize].as_mut().and_then(|p| p.vehicle.take()) else { return };
        let car = &mut self.vehicles[v];
        let drove = car.driver() == Some(id);
        car.occupants.retain(|&o| o != id);
        if !drove {
            return;
        }
        car.controls = Controls::default();
        car.trigger = false;
        if let Some(next) = car.driver() {
            car.last_driver = Some(next);
            car.colour = self.players[next as usize].as_ref().unwrap().colour;
        }
    }

    /// Gives a player the weapon at spawner `i`. It goes in an empty slot if
    /// they have one, or replaces the weapon in hand, and either way is in
    /// hand after.
    fn pick_up(&mut self, id: u8, i: usize) {
        let weapon = self.pickups[i].weapon.take();
        self.pickups[i].refill_tick = Some(self.tick + WEAPON_RESPAWN_TICKS);
        let p = self.players[id as usize].as_mut().unwrap();
        let slot = p.weapons.iter().position(Option::is_none).unwrap_or(p.active_slot);
        p.arm(slot, weapon);
        (p.active_slot, p.spray, p.reload) = (slot, 0, 0);
        self.events.push(GameEvent::Pickups);
    }

    /// Every player on foot within PICKUP_RADIUS of a weapon they're already
    /// holding, short of spare rounds for it, takes it as ammo: their spare
    /// rounds for it are full again and the spawner empties. Grenades work
    /// the same way for anyone short of them, held or not.
    fn take_ammo(&mut self) {
        for p in self.players.iter_mut().flatten() {
            if !p.alive || p.vehicle.is_some() {
                continue;
            }
            for (i, pickup) in self.pickups.iter_mut().enumerate() {
                let Some(w) = pickup.weapon else { continue };
                if len(sub(self.map.weapons[i].pos, p.pos)) > PICKUP_RADIUS {
                    continue;
                }
                let full = w.stats().spare;
                if w.thrown() {
                    if p.grenades >= full {
                        continue;
                    }
                    p.grenades = full;
                } else {
                    let Some(slot) = p.weapons.iter().position(|&h| h == Some(w)) else { continue };
                    if p.spare[slot] >= full {
                        continue;
                    }
                    p.spare[slot] = full;
                }
                *pickup = Pickup { weapon: None, refill_tick: Some(self.tick + WEAPON_RESPAWN_TICKS) };
                self.events.push(GameEvent::Pickups);
            }
        }
    }

    /// The spawn farthest from every living enemy (everyone else, outside
    /// team modes). A player on a team picks from their team's spawns and
    /// those with no team, or from all of them if the map has none of
    /// those. A player on no team picks from the map's `ffa` spawns if it
    /// has any, else from all of them. Ties go to the first in order
    /// starting at index `id`, so players joining an empty server spread
    /// across the list.
    fn pick_spawn(&self, id: u8) -> Spawn {
        let team = self.player(id).and_then(|p| p.team);
        let ffa = team.is_none() && self.map.spawns.iter().any(|s| s.ffa);
        let mut spawns: Vec<Spawn> = self
            .map
            .spawns
            .iter()
            .filter(|s| match team {
                None => s.ffa || !ffa,
                Some(_) => !s.ffa && (s.team.is_none() || s.team == team),
            })
            .copied()
            .collect();
        if spawns.is_empty() {
            spawns = self.map.spawns.clone();
        }
        let others: Vec<Vec3> = self
            .players()
            .filter(|&(o, p)| o != id && p.alive && (team.is_none() || p.team != team))
            .map(|(_, p)| p.pos)
            .collect();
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

/// True if the collision box of a player at `pos`, crouched or not,
/// touches the box of a health pack at `pack`.
pub fn touches_health_pack(pos: Vec3, crouched: bool, pack: Vec3) -> bool {
    let reach = PLAYER_HALF_WIDTH + HEALTH_PACK_HALF_WIDTH;
    (pos[0] - pack[0]).abs() <= reach
        && (pos[2] - pack[2]).abs() <= reach
        && pos[1] <= pack[1] + HEALTH_PACK_HEIGHT
        && pack[1] <= pos[1] + player_height(crouched)
}

/// Movement and weapon rules from PROTOCOL.md; the client mirrors this in
/// net/movement.gd for prediction. Interacting and driving need the world,
/// so they're left to the caller.
fn step_player(p: &mut Player, input: &Input, map: &Map, frozen: bool) -> Action {
    p.yaw = input.yaw.rem_euclid(std::f32::consts::TAU);
    p.pitch = input.pitch.clamp(-MAX_PITCH, MAX_PITCH);
    // Frozen, nothing else changes, not even the buttons a press is told by.
    if frozen {
        return Action::default();
    }
    p.cooldowns = p.cooldowns.map(|c| c.saturating_sub(1));
    let pressed = input.buttons & !p.prev_buttons;
    p.prev_buttons = input.buttons;
    if !p.alive || p.vehicle.is_some() {
        (p.sprinting, p.crouched, p.zoomed, p.spray, p.reload) = (false, false, false, 0, 0);
    }
    if !p.alive {
        return Action::default();
    }
    // Inside a vehicle nobody walks or shoots, but they can get out.
    if p.vehicle.is_some() {
        return Action { interact: pressed & BTN_INTERACT != 0, ..Action::default() };
    }

    let feet = OnFoot { pos: p.pos, vel_y: p.vel_y, crouched: p.crouched };
    let feet = move_on_foot(map, feet, p.yaw, input.move_x, input.move_y, input.buttons);
    (p.pos, p.vel_y, p.crouched) = (feet.pos, feet.vel_y, feet.crouched);
    p.sprinting = sprinting(input.buttons, input.move_y, p.crouched);
    p.zoomed = input.buttons & BTN_ZOOM != 0;

    let other = 1 - p.active_slot;
    if pressed & BTN_SWAP != 0 && p.weapons[other].is_some() {
        p.active_slot = other;
        (p.spray, p.reload) = (0, 0);
    }
    if input.buttons & BTN_FIRE == 0 || p.sprinting {
        p.spray = 0;
    }
    let slot = p.active_slot;
    let (mut fired, mut spray, mut stray) = (None, 0.0, [0.0; 2]);
    if let Some(weapon) = p.weapons[slot] {
        let stats = weapon.stats();
        if p.reload > 0 {
            p.reload -= 1;
            if p.reload == 0 {
                let rounds = (stats.clip - p.clip[slot]).min(p.spare[slot]);
                p.clip[slot] += rounds;
                p.spare[slot] -= rounds;
            }
        }
        let reloadable = p.reload == 0 && p.clip[slot] < stats.clip && p.spare[slot] > 0;
        if pressed & BTN_RELOAD != 0 && reloadable {
            p.reload = stats.reload;
        }
        let trigger = if stats.automatic { input.buttons } else { pressed };
        // Sprinting, the gun is put away.
        if trigger & BTN_FIRE != 0 && p.cooldowns[slot] == 0 && p.reload == 0 && !p.sprinting {
            if p.clip[slot] == 0 {
                // An empty clip reloads instead.
                if reloadable {
                    p.reload = stats.reload;
                }
            } else {
                p.clip[slot] -= 1;
                p.cooldowns[slot] = stats.fire_interval;
                fired = Some(weapon);
                spray = p.spray.min(SPRAY_SHOTS) as f32 * stats.spray;
                p.spray = p.spray.saturating_add(1);
                if !p.zoomed {
                    stray = hip_spread(input.seq, stats.hip_spread);
                }
                // The last round reloads by itself.
                if p.clip[slot] == 0 && p.spare[slot] > 0 {
                    p.reload = stats.reload;
                }
            }
        }
    }
    // Grenades have their own button, whatever is in hand.
    let thrown = pressed & BTN_THROW != 0 && p.grenades > 0 && !p.sprinting;
    if thrown {
        p.grenades -= 1;
    }
    Action { fired, spray, stray, interact: pressed & BTN_INTERACT != 0, thrown }
}

/// One tick of a grenade's flight: gravity, then a move that bounces off map
/// boxes, the floor and the edge of the bounds (see GRENADE_BOUNCE). It
/// passes through players, vehicles and barrels. Returns where it ends up
/// and how fast it's going.
fn fly_grenade(map: &Map, mut pos: Vec3, mut vel: Vec3) -> (Vec3, Vec3) {
    vel[1] -= GRAVITY * DT;
    let mut left = DT;
    // A few bounces a tick is plenty, even into a corner.
    for _ in 0..4 {
        let step = scale(vel, left);
        let d = len(step);
        if d < 1e-6 {
            break;
        }
        let dir = scale(step, 1.0 / d);
        let (mut t, mut normal) = map.raycast_normal(pos, dir, d);
        let [x0, z0, x1, z1] = map.bounds;
        for (axis, lo, hi) in [(0, x0, x1), (2, z0, z1)] {
            if dir[axis] == 0.0 {
                continue;
            }
            let edge = if dir[axis] > 0.0 { hi } else { lo };
            let te = ((edge - pos[axis]) / dir[axis]).max(0.0);
            if te < t {
                let mut n = [0.0; 3];
                n[axis] = -dir[axis].signum();
                (t, normal) = (te, Some(n));
            }
        }
        pos = add(pos, scale(dir, t));
        let Some(n) = normal else { break };
        pos = add(pos, scale(n, GRENADE_STANDOFF));
        let into = dot(vel, n);
        if into < 0.0 {
            let along = sub(vel, scale(n, into));
            vel = if -into > GRENADE_REST_SPEED {
                add(scale(along, GRENADE_FRICTION), scale(n, -into * GRENADE_BOUNCE))
            } else {
                scale(along, GRENADE_ROLL)
            };
        }
        left *= 1.0 - t / d;
    }
    (pos, vel)
}

/// How far a shot fired from the hip on input `seq` strays from the aim, as
/// radians of yaw and pitch, up to `spread` away. It comes from a hash of
/// `seq`, so the client draws its own shots where they go.
pub fn hip_spread(seq: u32, spread: f32) -> [f32; 2] {
    let mut h = seq;
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846ca68b);
    h ^= h >> 16;
    let angle = (h & 0xffff) as f32 / 65536.0 * std::f32::consts::TAU;
    let r = ((h >> 16) as f32 / 65536.0).sqrt() * spread;
    [r * angle.cos(), r * angle.sin()]
}

/// Where pellet `i` of a shot with `pellets` pellets goes, as radians of yaw
/// and pitch off the aim: the first down the middle, the rest in a ring round
/// it, every other one `spread` out and the ones between half that. The
/// pattern is the same every shot, so the client draws its own pellets where
/// they go.
pub fn pellet_offset(i: u8, pellets: u8, spread: f32) -> [f32; 2] {
    if i == 0 {
        return [0.0; 2];
    }
    let angle = (i - 1) as f32 / (pellets - 1) as f32 * std::f32::consts::TAU;
    let r = if i % 2 == 1 { spread } else { spread / 2.0 };
    [r * angle.cos(), r * angle.sin()]
}

/// Whether an input with `buttons` held, moving `move_y` forward, has a
/// player on foot sprinting, given whether it left them crouched. Only
/// running forward standing up, not zoomed, is sprinting.
pub fn sprinting(buttons: u16, move_y: f32, crouched: bool) -> bool {
    buttons & BTN_SPRINT != 0 && buttons & BTN_ZOOM == 0 && !crouched && move_y > 0.0
}

/// How far above their feet a player's eye is.
pub fn eye_height(crouched: bool) -> f32 {
    if crouched { EYE_HEIGHT - CROUCH_DROP } else { EYE_HEIGHT }
}

/// A player on foot, as the movement rules see them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnFoot {
    pub pos: Vec3,
    /// Up is positive. Exactly 0 standing on something.
    pub vel_y: f32,
    pub crouched: bool,
}

/// The walking, jumping and falling part of `step_player`: where one input
/// takes a player on foot. Of `buttons`, only jump, sprint and crouch
/// matter. `yaw` must already be in 0..TAU, as `step_player` leaves it.
/// Bots use this to tell where an input will take them.
pub fn move_on_foot(map: &Map, s: OnFoot, yaw: f32, move_x: f32, move_y: f32, buttons: u16) -> OnFoot {
    // Standing on something, or just bumped a ceiling, after the last input.
    let resting = s.vel_y == 0.0;
    let (mut pos, crouched) = crouch(map, s.pos, s.crouched, buttons & BTN_CROUCH != 0, resting);
    let (mut mx, mut my) = (move_x, move_y);
    let l = (mx * mx + my * my).sqrt();
    if l > 1.0 {
        mx /= l;
        my /= l;
    }
    let (sin, cos) = yaw.sin_cos();
    // Crouching slows a player down on the ground, not in the air.
    let speed = if sprinting(buttons, move_y, crouched) {
        SPRINT_SPEED
    } else if crouched && resting {
        CROUCH_SPEED
    } else if buttons & BTN_ZOOM != 0 {
        ZOOM_SPEED
    } else {
        MOVE_SPEED
    };
    let step = speed * DT;
    // right = (cos, 0, -sin), forward = (-sin, 0, -cos)
    let dx = (cos * mx - sin * my) * step;
    let dz = (-sin * mx - cos * my) * step;
    pos = map.walk_axis(pos, 0, dx, resting, crouched);
    pos = map.walk_axis(pos, 2, dz, resting, crouched);
    pos = map.clamp_to_bounds(pos);

    let mut vel_y = s.vel_y;
    let jumped = buttons & BTN_JUMP != 0 && map.on_ground(pos, crouched);
    if jumped {
        vel_y = JUMP_SPEED;
    }
    vel_y -= GRAVITY * DT;
    let blocked;
    (pos, blocked) = map.sweep_axis(pos, 1, vel_y * DT, crouched);
    // Landing on a box, or bumping your head on one.
    if blocked {
        vel_y = 0.0;
    }
    if pos[1] <= 0.0 {
        pos[1] = 0.0;
        vel_y = 0.0;
    } else if resting && !jumped && !blocked {
        // Walked down a slope or off a step: stay on the ground.
        if let Some(p) = map.snap_down(pos, crouched) {
            pos = p;
            vel_y = 0.0;
        }
    }
    OnFoot { pos, vel_y, crouched }
}

/// Crouching and standing up, at the start of an input: where the player
/// at `pos` ends up and whether they're crouched, if they `want` to be.
/// Crouching always works. On the ground (`resting`) it lowers their top;
/// in the air it pulls their feet up CROUCH_DROP instead, which is how a
/// crouch jump gets onto higher ledges. Standing up needs room: in the air
/// the feet go back down if they can, or else the top goes up; on the
/// ground the top goes up. With no room they stay crouched.
fn crouch(map: &Map, pos: Vec3, crouched: bool, want: bool, resting: bool) -> (Vec3, bool) {
    if want && !crouched {
        return (if resting { pos } else { add(pos, [0.0, CROUCH_DROP, 0.0]) }, true);
    }
    if !want && crouched {
        let below = (!resting).then_some([pos[0], pos[1] - CROUCH_DROP, pos[2]]);
        if let Some(p) = below.into_iter().chain([pos]).find(|&p| map.player_fits(p, false)) {
            return (p, false);
        }
    }
    (pos, crouched)
}

fn new_vehicles(map: &Map) -> Vec<VehicleSlot> {
    map.vehicles
        .iter()
        .map(|s| {
            let mut model = vehicle::build(s.kind);
            model.place(s.pos, s.yaw);
            VehicleSlot {
                model,
                alive: true,
                respawn_tick: 0,
                health: s.kind.stats().health,
                occupants: Vec::new(),
                controls: Controls::default(),
                trigger: false,
                view: None,
                ready_tick: 0,
                last_driver: None,
                wrecked_by: None,
                colour: VEHICLE_COLOUR,
                still_ticks: 0,
            }
        })
        .collect()
}

/// Unit view vector. yaw 0 / pitch 0 looks down -Z; positive pitch looks up.
pub fn aim_dir(yaw: f32, pitch: f32) -> Vec3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    [-sy * cp, sp, -cy * cp]
}

/// Distance along a unit ray to the hitboxes of a player in `pose`, and
/// whether the nearer one hit is the head. None on a miss.
fn ray_hitboxes(origin: Vec3, dir: Vec3, pose: &Pose) -> Option<(f32, bool)> {
    let head = ray_sphere(origin, dir, head_centre(pose.pos, pose.yaw, pose.sprinting, pose.crouched), HEAD_RADIUS);
    let body = ray_body(origin, dir, pose);
    match (head, body) {
        (Some(h), Some(b)) => Some(if h <= b { (h, true) } else { (b, false) }),
        (Some(h), None) => Some((h, true)),
        (None, Some(b)) => Some((b, false)),
        (None, None) => None,
    }
}

/// The hips are as high as crouching drops a player: the legs are what it
/// takes off. Sprinting, everything above them leans forward.
const HIPS: f32 = CROUCH_DROP;

/// The centre of the head hitbox of a player at `pos` facing `yaw`.
pub fn head_centre(pos: Vec3, yaw: f32, sprinting: bool, crouched: bool) -> Vec3 {
    if !sprinting {
        return add(pos, [0.0, eye_height(crouched), 0.0]);
    }
    let (above, (sin, cos)) = (EYE_HEIGHT - HIPS, SPRINT_LEAN.sin_cos());
    let ahead = above * sin;
    add(pos, [-yaw.sin() * ahead, HIPS + above * cos, -yaw.cos() * ahead])
}

/// A box in the player's own frame (see `body_frame`) from their feet up
/// to `top`.
fn upright(top: f32) -> Aabb {
    Aabb { min: [-BODY_HALF_WIDTH, 0.0, -BODY_HALF_DEPTH], max: [BODY_HALF_WIDTH, top, BODY_HALF_DEPTH] }
}

/// `v` in the frame of a player facing `yaw`: x along their right, z along
/// their forward, feet at the origin.
fn body_frame(v: Vec3, yaw: f32) -> Vec3 {
    let (sin, cos) = yaw.sin_cos();
    [dot(v, [cos, 0.0, -sin]), v[1], dot(v, [-sin, 0.0, -cos])]
}

/// `v`, in a player's frame and relative to their hips, in the frame of
/// their upper body leaning forward SPRINT_LEAN.
fn unlean(v: Vec3) -> Vec3 {
    let (sin, cos) = SPRINT_LEAN.sin_cos();
    [v[0], v[1] * cos + v[2] * sin, v[2] * cos - v[1] * sin]
}

/// The body box, turned with the player: the ray is moved into the box's
/// frame and slab-tested. Sprinting, it's two boxes: the legs as they are,
/// and the rest leaning forward about the hips.
fn ray_body(origin: Vec3, dir: Vec3, pose: &Pose) -> Option<f32> {
    let (o, d) = (body_frame(sub(origin, pose.pos), pose.yaw), body_frame(dir, pose.yaw));
    if !pose.sprinting {
        return ray_aabb(o, d, &body(pose.crouched));
    }
    let legs = ray_aabb(o, d, &upright(HIPS));
    let chest = ray_aabb(unlean(sub(o, [0.0, HIPS, 0.0])), unlean(d), &upright(BODY_HEIGHT - HIPS));
    legs.into_iter().chain(chest).min_by(f32::total_cmp)
}

/// The body box of someone standing or crouched, as for `upright`.
fn body(crouched: bool) -> Aabb {
    upright(if crouched { BODY_HEIGHT - CROUCH_DROP } else { BODY_HEIGHT })
}

/// Whether `p` is inside the body box of a player in `pose`.
fn in_body(p: Vec3, pose: &Pose) -> bool {
    let inside = |v: Vec3, b: Aabb| (0..3).all(|i| v[i] >= b.min[i] && v[i] <= b.max[i]);
    let local = body_frame(sub(p, pose.pos), pose.yaw);
    if !pose.sprinting {
        return inside(local, body(pose.crouched));
    }
    inside(local, upright(HIPS)) || inside(unlean(sub(local, [0.0, HIPS, 0.0])), upright(BODY_HEIGHT - HIPS))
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

/// The middle of a barrel standing at `base`, where its blast goes off.
fn barrel_centre(base: Vec3) -> Vec3 {
    add(base, [0.0, BARREL_HEIGHT / 2.0, 0.0])
}

/// How far `p` is from the nearest point of a barrel standing at `base`.
fn barrel_distance(base: Vec3, p: Vec3) -> f32 {
    let out = ((p[0] - base[0]).hypot(p[2] - base[2]) - BARREL_RADIUS).max(0.0);
    let up = (base[1] - p[1]).max(p[1] - base[1] - BARREL_HEIGHT).max(0.0);
    out.hypot(up)
}

/// Entry distance along a unit ray to an upright cylinder `r` wide and `h`
/// tall standing on `base`, or None on a miss. 0 if the ray starts inside.
fn ray_cylinder(origin: Vec3, dir: Vec3, base: Vec3, r: f32, h: f32) -> Option<f32> {
    let (ox, oz) = (origin[0] - base[0], origin[2] - base[2]);
    // Where the ray is within r of the axis...
    let a = dir[0] * dir[0] + dir[2] * dir[2];
    let c = ox * ox + oz * oz - r * r;
    let (mut near, mut far) = if a < 1e-12 {
        if c > 0.0 {
            return None;
        }
        (f32::NEG_INFINITY, f32::INFINITY)
    } else {
        let b = ox * dir[0] + oz * dir[2];
        let disc = b * b - a * c;
        if disc < 0.0 {
            return None;
        }
        ((-b - disc.sqrt()) / a, (-b + disc.sqrt()) / a)
    };
    // ...and between its bottom and top.
    let (lo, hi) = (base[1], base[1] + h);
    if dir[1].abs() < 1e-12 {
        if origin[1] < lo || origin[1] > hi {
            return None;
        }
    } else {
        let (t0, t1) = ((lo - origin[1]) / dir[1], (hi - origin[1]) / dir[1]);
        near = near.max(t0.min(t1));
        far = far.min(t0.max(t1));
    }
    (near <= far && far >= 0.0).then(|| near.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{VehicleKind, PLAYER_HALF_WIDTH};

    /// Fire aimed down the sights, so shots go exactly where they aim.
    const FIRE_ADS: u16 = BTN_FIRE | BTN_ZOOM;

    /// No boxes, spawns on a 12 m cross facing the centre.
    const OPEN_MAP: &str = "\
lansgibbing-map 1
name open
bounds -20 -20 20 20
spawn 12 0 0 1.5708
spawn -12 0 0 -1.5708
spawn 0 0 12 0
spawn 0 0 -12 3.1416
";

    fn open_world() -> World {
        map_world(OPEN_MAP)
    }

    /// Inputs (or ticks) in `secs` seconds.
    fn ticks(secs: f32) -> u32 {
        (secs * TICK_RATE as f32).round() as u32
    }

    fn map_world(src: &str) -> World {
        World::new(Arc::new(Map::parse(src).unwrap()), WeaponRules::default())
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

    /// Player 0 holds `buttons` for one input.
    fn press(w: &mut World, seq: u32, buttons: u16) {
        w.push_input(0, Input { seq, buttons, ..Default::default() });
        w.step();
    }

    fn fire(w: &mut World, seq: u32) {
        press(w, seq, FIRE_ADS);
    }

    /// Puts `weapon` in a player's first slot, in hand.
    fn arm(w: &mut World, id: u8, weapon: Weapon) {
        let p = w.players[id as usize].as_mut().unwrap();
        p.arm(0, Some(weapon));
        p.active_slot = 0;
    }

    /// Lets a player fire again at once: no cooldowns, no reload, full clips.
    fn ready(w: &mut World, id: u8) {
        let p = w.players[id as usize].as_mut().unwrap();
        p.cooldowns = [0; 2];
        p.reload = 0;
        p.clip = p.weapons.map(|w| w.map_or(0, |w| w.stats().clip));
    }

    /// Player 0 presses fire `count` times, one input held and one released
    /// each time, with seqs following on from `seq`. Returns the seqs of the
    /// inputs that fired.
    fn click(w: &mut World, seq: &mut u32, count: u32) -> Vec<u32> {
        let mut fired = Vec::new();
        for _ in 0..count {
            for buttons in [FIRE_ADS, 0] {
                *seq += 1;
                press(w, *seq, buttons);
                if w.drain_events().iter().any(|e| matches!(e, GameEvent::Shot { shooter: 0, .. })) {
                    fired.push(*seq);
                }
            }
        }
        fired
    }

    #[test]
    fn forward_at_zero_yaw_is_minus_z() {
        let mut w = open_world();
        w.add_player(0, "a".into());
        let start = pos(&w);
        // One second of walking.
        let n = TICK_RATE as u32;
        for seq in 1..=n {
            w.push_input(0, input(seq, 0.0, 1.0, 0.0));
            w.step();
        }
        let end = pos(&w);
        assert!((end[0] - start[0]).abs() < 1e-4);
        assert!((end[2] - start[2] + MOVE_SPEED).abs() < 1e-3, "moved {} m", start[2] - end[2]);
        assert_eq!(w.player(0).unwrap().last_input_seq, n);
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
        for seq in 1..=20 {
            w.push_input(0, input(seq, 0.0, 0.0, 0.0));
        }
        w.step();
        assert_eq!(w.player(0).unwrap().last_input_seq, 20 - MAX_QUEUED_INPUTS as u32 + 1);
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
    fn level_shot_is_a_headshot() {
        let mut w = duel(10.0);
        arm(&mut w, 0, Weapon::Rifle);
        fire(&mut w, 1);
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH - Weapon::Rifle.stats().headshot_damage as u8);
        let events = w.drain_events();
        let GameEvent::Shot { hit, end, headshot, weapon, .. } = &events[0] else { panic!("{events:?}") };
        assert_eq!((*hit, *headshot, *weapon), (Some(1), true, Weapon::Rifle));
        // The head is centred at eye height, so a level shot meets its front.
        assert!((end[2] + 10.0 - HEAD_RADIUS).abs() < 1e-4, "end {end:?}");
    }

    #[test]
    fn players_spawn_with_a_pistol() {
        let w = duel(10.0);
        let p = w.player(0).unwrap();
        assert_eq!((p.weapons, p.active_slot), ([Some(Weapon::Pistol), None], 0));
    }

    #[test]
    fn pistol_fires_once_per_press_every_17_inputs() {
        let mut w = duel(10.0);
        place(&mut w, 1, [5.0, 0.0, -10.0]);
        // Held for five inputs: one shot.
        for seq in 1..=5 {
            fire(&mut w, seq);
        }
        let shots = w.drain_events().iter().filter(|e| matches!(e, GameEvent::Shot { .. })).count();
        assert_eq!(shots, 1);
        // Presses during the wait are wasted; the first one after it fires.
        press(&mut w, 6, 0);
        let mut seq = 6;
        assert_eq!(click(&mut w, &mut seq, 34), vec![19, 37, 55, 73]);
    }

    #[test]
    fn rifle_fires_every_7_inputs_while_held() {
        let mut w = duel(10.0);
        place(&mut w, 1, [5.0, 0.0, -10.0]);
        arm(&mut w, 0, Weapon::Rifle);
        let mut fired = Vec::new();
        for seq in 1..=29 {
            fire(&mut w, seq);
            if w.drain_events().iter().any(|e| matches!(e, GameEvent::Shot { .. })) {
                fired.push(seq);
            }
        }
        assert_eq!(fired, vec![1, 8, 15, 22, 29]);
        // Clicking doesn't get round the wait.
        let mut seq = 29;
        assert_eq!(click(&mut w, &mut seq, 4), vec![36]);
    }

    #[test]
    fn rifle_bursts_climb_until_fire_is_let_go() {
        let mut w = duel(10.0);
        place(&mut w, 1, [5.0, 0.0, -10.0]);
        arm(&mut w, 0, Weapon::Rifle);
        let pitches = |w: &mut World| -> Vec<f32> {
            let events = w.drain_events();
            let shot = |e: &GameEvent| match *e {
                GameEvent::Shot { origin, end, .. } => {
                    let d = sub(end, origin);
                    Some(d[1].atan2(d[0].hypot(d[2])))
                }
                _ => None,
            };
            events.iter().filter_map(shot).collect()
        };
        let mut seq = 0;
        let mut climbs = Vec::new();
        for _ in 0..7 * 10 {
            seq += 1;
            fire(&mut w, seq);
            climbs.extend(pitches(&mut w));
        }
        let step = Weapon::Rifle.stats().spray;
        let want: Vec<f32> = (0..10).map(|i| i.min(SPRAY_SHOTS) as f32 * step).collect();
        assert!(climbs.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-4) && climbs.len() == 10, "{climbs:?}");
        // Letting go for one input starts the next burst on the crosshair.
        for _ in 0..7 {
            seq += 1;
            press(&mut w, seq, 0);
        }
        seq += 1;
        fire(&mut w, seq);
        assert_eq!(pitches(&mut w), vec![0.0]);
    }

    #[test]
    fn sniper_waits_two_seconds_between_shots() {
        let mut w = duel(10.0);
        place(&mut w, 1, [5.0, 0.0, -10.0]);
        arm(&mut w, 0, Weapon::Sniper);
        let mut seq = 0;
        // Presses during the wait are wasted; the first one after it fires.
        let fired = click(&mut w, &mut seq, 2 * TICK_RATE as u32 + 1);
        assert_eq!(fired, vec![1, 129, 257]);
    }

    #[test]
    fn swapping_keeps_each_weapon_waiting() {
        let mut w = duel(10.0);
        place(&mut w, 1, [5.0, 0.0, -10.0]);
        w.players[0].as_mut().unwrap().arm_all([Some(Weapon::Sniper), Some(Weapon::Pistol)]);
        let mut seq = 0;
        assert_eq!(click(&mut w, &mut seq, 1), vec![1]);
        // Swap to the pistol and fire it straight away.
        press(&mut w, 3, BTN_SWAP);
        assert_eq!(w.player(0).unwrap().active_slot, 1);
        seq = 3;
        assert_eq!(click(&mut w, &mut seq, 1), vec![4]);
        // Swap back: the sniper still waits out its two seconds.
        press(&mut w, 6, BTN_SWAP | FIRE_ADS);
        assert_eq!(w.player(0).unwrap().active_slot, 0);
        assert!(w.drain_events().is_empty());
        seq = 6;
        let fired = click(&mut w, &mut seq, TICK_RATE as u32);
        assert_eq!(fired.first(), Some(&129));
    }

    #[test]
    fn teammates_cant_hurt_each_other() {
        // On the other team, or with no teams, the same shot hurts.
        for (team, hurt) in [(Some(1), false), (Some(0), true), (None, true)] {
            let mut w = duel(10.0);
            w.set_team(0, Some(1));
            w.set_team(1, team);
            fire(&mut w, 1);
            let shot = w.drain_events();
            assert!(matches!(shot[..], [GameEvent::Shot { hit: Some(1), .. }, ..]), "{shot:?}");
            assert_eq!(w.player(1).unwrap().health < MAX_HEALTH, hurt, "{team:?}");
        }
    }

    #[test]
    fn teams_spawn_at_their_own_spawns_or_untagged_ones() {
        let src = "lansgibbing-map 1\nname t\nbounds -20 -20 20 20\nspawn 10 0 0 0 red\nspawn -10 0 0 0 blue\nspawn 0 0 10 0\n";
        let mut w = map_world(src);
        for round in 0..4 {
            w.add_player_on(0, "r".into(), Some(0));
            w.add_player_on(1, "b".into(), Some(1));
            w.add_player(2, "x".into());
            let at = |w: &World, id| w.player(id).unwrap().pos[0];
            assert!(at(&w, 0) >= 0.0 && at(&w, 1) <= 0.0, "round {round}");
            (0..3).for_each(|id| _ = w.remove_player(id));
        }
        // A map with spawns only for the other team still has room.
        let mut w = map_world("lansgibbing-map 1\nname t\nbounds -20 -20 20 20\nspawn 10 0 0 0 red\n");
        w.add_player_on(0, "b".into(), Some(1));
        assert_eq!(w.player(0).unwrap().pos, [10.0, 0.0, 0.0]);
    }

    #[test]
    fn ffa_spawns_are_only_for_players_on_no_team() {
        let src = "lansgibbing-map 1\nname t\nbounds -20 -20 20 20\nspawn 10 0 0 0 red\nspawn -10 0 0 0\nspawn 0 0 10 0 ffa\n";
        let mut w = map_world(src);
        for round in 0..4 {
            w.add_player(0, "x".into());
            w.add_player(1, "y".into());
            w.add_player_on(2, "r".into(), Some(0));
            let at = |w: &World, id| w.player(id).unwrap().pos;
            assert_eq!((at(&w, 0), at(&w, 1)), ([0.0, 0.0, 10.0], [0.0, 0.0, 10.0]), "round {round}");
            assert_ne!(at(&w, 2), [0.0, 0.0, 10.0], "round {round}");
            (0..3).for_each(|id| _ = w.remove_player(id));
        }
    }

    fn shots(w: &mut World) -> usize {
        w.drain_events().iter().filter(|e| matches!(e, GameEvent::Shot { shooter: 0, .. })).count()
    }

    #[test]
    fn the_last_round_reloads_from_the_spare_ones() {
        let mut w = duel(10.0);
        arm(&mut w, 0, Weapon::Rifle);
        w.players[0].as_mut().unwrap().clip[0] = 1;
        fire(&mut w, 1);
        assert_eq!(shots(&mut w), 1);
        assert_eq!(w.player(0).unwrap().reload, Weapon::Rifle.stats().reload);
        // Fire held all through the reload fires nothing.
        for seq in 2..=Weapon::Rifle.stats().reload as u32 {
            fire(&mut w, seq);
        }
        assert_eq!(shots(&mut w), 0);
        fire(&mut w, Weapon::Rifle.stats().reload as u32 + 1);
        assert_eq!(shots(&mut w), 1);
        let p = w.player(0).unwrap();
        assert_eq!((p.clip[0], p.spare[0], p.reload), (29, 90, 0));
    }

    #[test]
    fn reloading_needs_room_spare_rounds_and_the_weapon_in_hand() {
        let mut w = duel(10.0);
        // A full clip doesn't reload.
        press(&mut w, 1, BTN_RELOAD);
        assert_eq!(w.player(0).unwrap().reload, 0);
        w.players[0].as_mut().unwrap().clip[0] = 5;
        press(&mut w, 2, 0);
        press(&mut w, 3, BTN_RELOAD);
        assert_eq!(w.player(0).unwrap().reload, Weapon::Pistol.stats().reload);
        // Swapping away stops it.
        w.players[0].as_mut().unwrap().arm(1, Some(Weapon::Rifle));
        press(&mut w, 4, BTN_SWAP);
        let p = w.player(0).unwrap();
        assert_eq!((p.reload, p.clip[0]), (0, 5));
        // With no spare rounds, an empty clip neither fires nor reloads.
        press(&mut w, 5, 0);
        press(&mut w, 6, BTN_SWAP);
        let p = w.players[0].as_mut().unwrap();
        (p.clip[0], p.spare[0]) = (0, 0);
        fire(&mut w, 7);
        press(&mut w, 8, BTN_RELOAD);
        assert_eq!(shots(&mut w), 0);
        assert_eq!(w.player(0).unwrap().reload, 0);
    }

    #[test]
    fn swap_needs_a_second_weapon_and_a_press() {
        let mut w = duel(10.0);
        press(&mut w, 1, BTN_SWAP);
        assert_eq!(w.player(0).unwrap().active_slot, 0);
        w.players[0].as_mut().unwrap().weapons[1] = Some(Weapon::Rifle);
        // Still held from the last input, so not a press.
        press(&mut w, 2, BTN_SWAP);
        assert_eq!(w.player(0).unwrap().active_slot, 0);
        press(&mut w, 3, 0);
        press(&mut w, 4, BTN_SWAP);
        assert_eq!(w.player(0).unwrap().active_slot, 1);
    }

    #[test]
    fn no_weapon_no_shot() {
        let mut w = duel(10.0);
        w.players[0].as_mut().unwrap().weapons = [None; 2];
        fire(&mut w, 1);
        assert!(w.drain_events().is_empty());
    }

    /// Fires at height `y` on a target `dist` metres straight ahead.
    fn fire_at_height(w: &mut World, seq: u32, dist: f32, y: f32) -> GameEvent {
        let pitch = ((y - EYE_HEIGHT) / dist).atan();
        w.push_input(0, Input { seq, pitch, buttons: FIRE_ADS, ..Default::default() });
        w.step();
        w.drain_events().into_iter().find(|e| matches!(e, GameEvent::Shot { .. })).unwrap()
    }

    #[test]
    fn hip_spread_stays_inside_the_spread_and_varies() {
        let strays: Vec<_> = (0..1000).map(|seq| hip_spread(seq, 0.1)).collect();
        assert!(strays.iter().all(|[y, p]| (y * y + p * p).sqrt() <= 0.1 + 1e-6));
        // Spread over the whole circle, not bunched up.
        for quadrant in [[1.0, 1.0], [1.0, -1.0], [-1.0, 1.0], [-1.0, -1.0]] {
            let n = strays.iter().filter(|[y, p]| y * quadrant[0] > 0.0 && p * quadrant[1] > 0.0).count();
            assert!(n > 200, "{quadrant:?}: {n}");
        }
        assert!(strays.iter().filter(|[y, p]| (y * y + p * p).sqrt() > 0.07).count() > 400);
    }

    #[test]
    fn hip_fire_strays_and_aimed_fire_does_not() {
        for (buttons, zoomed) in [(BTN_FIRE, false), (FIRE_ADS, true)] {
            let mut w = duel(10.0);
            place(&mut w, 1, [50.0, 0.0, 0.0]);
            press(&mut w, 7, buttons);
            assert_eq!(w.player(0).unwrap().zoomed, zoomed);
            assert_eq!(w.snapshot()[0].zoomed, zoomed);
            let shot = w.drain_events().into_iter().find(|e| matches!(e, GameEvent::Shot { .. })).unwrap();
            let GameEvent::Shot { origin, end, .. } = shot else { unreachable!() };
            let d = sub(end, origin);
            let dir = scale(d, 1.0 / len(d));
            let [yaw, pitch] = if zoomed { [0.0; 2] } else { hip_spread(7, Weapon::Pistol.stats().hip_spread) };
            let want = aim_dir(yaw, pitch);
            assert!(len(sub(dir, want)) < 1e-4, "{dir:?} {want:?}");
            assert!(zoomed || len(sub(dir, aim_dir(0.0, 0.0))) > 1e-3);
        }
    }

    #[test]
    fn shotgun_fires_every_pellet_and_kills_up_close_only() {
        for (dist, kills) in [(3.0, true), (12.0, true), (25.0, false)] {
            let mut w = duel(dist);
            arm(&mut w, 0, Weapon::Shotgun);
            // Aimed at the chest rather than the head.
            place(&mut w, 1, [0.0, EYE_HEIGHT - 0.8, -dist]);
            fire(&mut w, 1);
            let events = w.drain_events();
            let pellets = events.iter().filter(|e| matches!(e, GameEvent::Shot { weapon: Weapon::Shotgun, .. })).count();
            assert_eq!(pellets, Weapon::Shotgun.stats().pellets as usize);
            let hits = events.iter().filter(|e| matches!(e, GameEvent::Shot { hit: Some(1), .. })).count();
            assert_eq!(w.player(1).unwrap().alive, !kills, "{dist} m: {hits} hits");
            assert_eq!(w.player(0).unwrap().clip[0], Weapon::Shotgun.stats().clip - 1);
        }
    }

    #[test]
    fn pellets_ring_the_aim() {
        let stats = Weapon::Shotgun.stats();
        let offsets: Vec<_> = (0..stats.pellets).map(|i| pellet_offset(i, stats.pellets, stats.pellet_spread)).collect();
        assert_eq!(offsets[0], [0.0; 2]);
        for (i, [y, p]) in offsets.iter().enumerate().skip(1) {
            let want = if i % 2 == 1 { stats.pellet_spread } else { stats.pellet_spread / 2.0 };
            assert!(((y * y + p * p).sqrt() - want).abs() < 1e-6, "{i}");
        }
    }

    #[test]
    fn body_shot_does_body_damage() {
        let mut w = duel(10.0);
        let GameEvent::Shot { hit, headshot, end, .. } = fire_at_height(&mut w, 1, 10.0, 1.0) else { unreachable!() };
        assert_eq!((hit, headshot), (Some(1), false));
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH - Weapon::Pistol.stats().damage as u8);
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

    /// Metres player 0 covers in one second holding `buttons` and moving
    /// `(move_x, move_y)` facing -Z, and whether they were sprinting and
    /// crouched after it.
    fn second_of(move_x: f32, move_y: f32, buttons: u16) -> (f32, bool, bool) {
        let mut w = open_world();
        w.add_player(0, "a".into());
        let start = pos(&w);
        for seq in 1..=TICK_RATE as u32 {
            w.push_input(0, Input { seq, move_x, move_y, buttons, ..Default::default() });
            w.step();
        }
        let e = w.snapshot()[0];
        (len(sub(pos(&w), start)), e.sprinting, e.crouched)
    }

    #[test]
    fn sprinting_is_faster_forward_and_crouching_slower() {
        let cases = [
            (0.0, 1.0, 0, MOVE_SPEED, false, false),
            (0.0, 1.0, BTN_SPRINT, SPRINT_SPEED, true, false),
            // Only running forward is sprinting, a diagonal included.
            (0.0, -1.0, BTN_SPRINT, MOVE_SPEED, false, false),
            (1.0, 0.0, BTN_SPRINT, MOVE_SPEED, false, false),
            (1.0, 1.0, BTN_SPRINT, SPRINT_SPEED, true, false),
            (0.0, 1.0, BTN_CROUCH, CROUCH_SPEED, false, true),
            (0.0, 0.0, BTN_CROUCH, 0.0, false, true),
            // Crouching wins.
            (0.0, 1.0, BTN_SPRINT | BTN_CROUCH, CROUCH_SPEED, false, true),
            // Zooming slows, stops a sprint and gives way to crouching.
            (0.0, 1.0, BTN_ZOOM, ZOOM_SPEED, false, false),
            (0.0, 1.0, BTN_SPRINT | BTN_ZOOM, ZOOM_SPEED, false, false),
            (0.0, 1.0, BTN_CROUCH | BTN_ZOOM, CROUCH_SPEED, false, true),
        ];
        for (x, y, buttons, speed, sprinting, crouched) in cases {
            let (moved, s, c) = second_of(x, y, buttons);
            assert!((moved - speed).abs() < 1e-3, "{x} {y} {buttons:#b}: moved {moved} m");
            assert_eq!((s, c), (sprinting, crouched), "{x} {y} {buttons:#b}");
        }
    }

    /// A 1.7 m ledge ahead of the spawn (from z = -12 to -4), and behind it
    /// a roof 1.3 m up (from z = 4 to 8).
    const LEDGE_MAP: &str = "\
lansgibbing-map 1
name ledge
bounds -20 -20 20 20
box -3 0 -12 3 1.7 -4
box -3 1.3 4 3 3 8
spawn 0 0 0 0
";

    /// Player 0 at `z` walks `ticks` inputs facing `yaw`, holding `buttons`
    /// on each from `buttons(tick)`. Returns where they ended up.
    fn walk_with(w: &mut World, seq: &mut u32, ticks: u32, yaw: f32, buttons: impl Fn(u32) -> u16) -> Vec3 {
        for t in 0..ticks {
            *seq += 1;
            w.push_input(0, Input { seq: *seq, move_y: 1.0, yaw, buttons: buttons(t), ..Default::default() });
            w.step();
        }
        pos(w)
    }

    #[test]
    fn crouching_in_the_air_reaches_higher_ledges() {
        let ledge = |crouch_jump: bool| {
            let mut w = map_world(LEDGE_MAP);
            w.add_player(0, "a".into());
            place(&mut w, 0, [0.0, 0.0, -2.5]);
            let mut seq = 0;
            // Crouched from 0.1 s after the jump to 1 s.
            let tuck = ticks(0.1)..TICK_RATE as u32;
            let p = walk_with(&mut w, &mut seq, ticks(4.0 / 3.0), 0.0, |t| match t {
                0 => BTN_JUMP,
                t if crouch_jump && tuck.contains(&t) => BTN_CROUCH,
                _ => 0,
            });
            (p, w.player(0).unwrap().crouched)
        };
        // A jump peaks at 1.225 m, short of the ledge.
        let (p, _) = ledge(false);
        assert_eq!(p[1], 0.0, "{p:?}");
        // Crouching on the way up pulls the feet up 0.7 m, enough to land on
        // it, and once crouch is let go they stand up there.
        let (p, crouched) = ledge(true);
        assert_eq!((p[1], crouched), (1.7, false), "{p:?}");
        assert!(p[2] < -4.4, "{p:?}");
    }

    #[test]
    fn crouching_in_the_air_keeps_the_head_where_it_was() {
        let mut w = open_world();
        w.add_player(0, "a".into());
        let mut seq = 0;
        walk_with(&mut w, &mut seq, 3, 0.0, |t| if t == 0 { BTN_JUMP } else { 0 });
        let (before, vel_y) = (pos(&w), w.player(0).unwrap().vel_y);
        walk_with(&mut w, &mut seq, 1, 0.0, |_| BTN_CROUCH);
        let after = pos(&w);
        // The feet come up by CROUCH_DROP on top of the jump's own rise.
        let rise = (vel_y - GRAVITY * DT) * DT;
        assert!((after[1] - before[1] - CROUCH_DROP - rise).abs() < 1e-4, "{before:?} {after:?}");
        let e = w.snapshot()[0];
        assert!(e.crouched);
    }

    #[test]
    fn crouched_players_fit_under_low_roofs_and_stand_up_past_them() {
        let roof = |buttons: u16| {
            let mut w = map_world(LEDGE_MAP);
            w.add_player(0, "a".into());
            let mut seq = 0;
            let p = walk_with(&mut w, &mut seq, ticks(1.5), std::f32::consts::PI, |_| buttons);
            (w, seq, p)
        };
        // Standing, the roof's edge stops them.
        let (_, _, p) = roof(0);
        assert!((p[2] - 3.6).abs() < 1e-3, "{p:?}");
        // Crouched (3 m/s for 1.5 s) they get 4.5 m in, under it.
        let (mut w, mut seq, p) = roof(BTN_CROUCH);
        assert!((p[2] - 4.5).abs() < 1e-3, "{p:?}");
        // Letting go of crouch there, they can't stand up, so they stay
        // crouched, and slow, until they're out from under it.
        let p = walk_with(&mut w, &mut seq, ticks(0.5), std::f32::consts::PI, |_| 0);
        assert!(w.player(0).unwrap().crouched && (p[2] - 6.0).abs() < 1e-3, "{p:?}");
        let p = walk_with(&mut w, &mut seq, ticks(1.0), std::f32::consts::PI, |_| BTN_SPRINT);
        assert!(!w.player(0).unwrap().crouched && p[2] > 8.4, "{p:?}");
    }

    #[test]
    fn sprinting_holds_fire_until_it_stops() {
        let mut w = duel(10.0);
        arm(&mut w, 0, Weapon::Rifle);
        for seq in 1..=10 {
            w.push_input(0, Input { seq, move_y: 1.0, buttons: BTN_SPRINT | BTN_FIRE, ..Default::default() });
            w.step();
        }
        assert!(w.drain_events().is_empty());
        // Still holding fire: the rifle goes off as soon as the sprint ends.
        w.push_input(0, Input { seq: 11, move_y: 1.0, buttons: BTN_FIRE, ..Default::default() });
        w.step();
        assert!(matches!(w.drain_events()[..], [GameEvent::Shot { hit: Some(1), .. }]));
    }

    #[test]
    fn crouching_lowers_the_eye_head_and_body() {
        let crouched = |w: &mut World, id: u8| {
            let yaw = w.player(id).unwrap().yaw;
            w.push_input(id, Input { seq: 1, yaw, buttons: BTN_CROUCH, ..Default::default() });
        };
        // A level shot from standing eye height goes over a crouched head.
        let mut w = duel(10.0);
        crouched(&mut w, 1);
        w.step();
        let GameEvent::Shot { hit, .. } = fire_at_height(&mut w, 1, 10.0, EYE_HEIGHT) else { unreachable!() };
        assert_eq!(hit, None);
        // The head is at the crouched eye, on top of a body box half as tall.
        for (y, head) in [(EYE_HEIGHT - CROUCH_DROP, true), (BODY_HEIGHT - CROUCH_DROP - 0.1, false)] {
            let mut w = duel(10.0);
            crouched(&mut w, 1);
            w.step();
            let GameEvent::Shot { hit, headshot, .. } = fire_at_height(&mut w, 1, 10.0, y) else { unreachable!() };
            assert_eq!((hit, headshot), (Some(1), head), "at {y} m");
        }
        // Crouched shooters shoot from lower down.
        let mut w = duel(10.0);
        crouched(&mut w, 0);
        w.push_input(0, Input { seq: 2, buttons: BTN_CROUCH | BTN_FIRE, ..Default::default() });
        w.step();
        w.step();
        let events = w.drain_events();
        let Some(GameEvent::Shot { origin, hit, .. }) = events.first() else { panic!("{events:?}") };
        assert_eq!((origin[1], *hit), (EYE_HEIGHT - CROUCH_DROP, Some(1)));
    }

    #[test]
    fn sprinting_leans_the_head_and_chest_forward() {
        // Player 1, 10 m ahead, sprints side-on toward -X, so their head is
        // ahead of where it would be standing.
        let sprinter = || {
            let mut w = duel(10.0);
            arm(&mut w, 0, Weapon::Rifle);
            let yaw = std::f32::consts::FRAC_PI_2;
            w.push_input(1, Input { seq: 1, yaw, move_y: 1.0, buttons: BTN_SPRINT, ..Default::default() });
            w.step();
            w.drain_events();
            w
        };
        let head = head_centre(sprinter().player(1).unwrap().pos, std::f32::consts::FRAC_PI_2, true, false);
        let shoot = |at: Vec3| {
            let mut w = sprinter();
            let d = sub(at, [0.0, EYE_HEIGHT, 0.0]);
            let (yaw, pitch) = ((-d[0]).atan2(-d[2]), d[1].atan2(d[0].hypot(d[2])));
            w.push_input(0, Input { seq: 1, yaw, pitch, buttons: FIRE_ADS, ..Default::default() });
            w.step();
            w.drain_events().into_iter().find_map(|e| match e {
                GameEvent::Shot { hit, headshot, .. } => Some((hit, headshot)),
                _ => None,
            })
        };
        let standing_head = add(sprinter().player(1).unwrap().pos, [0.0, EYE_HEIGHT, 0.0]);
        assert!(head[0] < standing_head[0] - 0.3 && head[1] < standing_head[1], "{head:?}");
        assert_eq!(shoot(head), Some((Some(1), true)));
        assert_eq!(shoot(standing_head), Some((None, false)));
        // The top of the chest leans out over the front of the legs.
        let p = sprinter().player(1).unwrap().pos;
        assert_eq!(shoot(add(p, [-BODY_HALF_DEPTH - 0.1, BODY_HEIGHT - 0.1, 0.0])), Some((Some(1), false)));
        assert_eq!(shoot(add(p, [-BODY_HALF_DEPTH - 0.1, 0.3, 0.0])), Some((None, false)));
    }

    #[test]
    fn hitscan_misses_to_the_side_and_stops_at_floor() {
        let mut w = duel(10.0);
        place(&mut w, 1, [1.0, 0.0, -10.0]);
        fire(&mut w, 1);
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH);
        // Let go of fire, so the next input is a new press, and skip the wait.
        press(&mut w, 2, 0);
        w.drain_events();
        ready(&mut w, 0);
        // Looking down 45 degrees from 1.6 m hits the floor 1.6 m ahead.
        w.push_input(0, Input { seq: 10, pitch: -std::f32::consts::FRAC_PI_4, buttons: FIRE_ADS, ..Default::default() });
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
        arm(&mut w, 0, Weapon::Rifle);
        fire(&mut w, 1);
        assert_eq!(w.player(2).unwrap().health, MAX_HEALTH - Weapon::Rifle.stats().headshot_damage as u8);
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH);
    }

    #[test]
    fn kill_then_respawn() {
        let mut w = duel(10.0);
        let b = w.players[1].as_mut().unwrap();
        b.weapons = [Some(Weapon::Rifle), Some(Weapon::Sniper)];
        b.active_slot = 1;
        // A pistol headshot kills.
        fire(&mut w, 1);
        let b = w.player(1).unwrap();
        assert!(!b.alive);
        assert_eq!(b.health, 0);
        assert!(w.drain_events().contains(&GameEvent::Killed { killer: 0, victim: 1, cause: KillCause::Shot }));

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
        assert_eq!((b.weapons, b.active_slot), ([Some(Weapon::Pistol), None], 0));
    }

    #[test]
    fn simultaneous_shots_trade() {
        let mut w = duel(10.0);
        w.players[1].as_mut().unwrap().health = 1;
        w.players[0].as_mut().unwrap().health = 1;
        w.push_input(0, Input { seq: 1, buttons: FIRE_ADS, ..Default::default() });
        // Player 1 faces +Z, back toward player 0.
        w.push_input(1, Input { seq: 1, yaw: std::f32::consts::PI, buttons: FIRE_ADS, ..Default::default() });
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
lansgibbing-map 1
name steps
bounds -20 -20 20 20
box -5 0 -7 5 1 -1
box -5 0 -8 5 3 -7
spawn 0 0 0 0
";

    fn walk(w: &mut World, seq: &mut u32, ticks: u32, buttons: u16) {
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
        walk(&mut w, &mut seq, ticks(1.0), 0);
        assert_eq!(pos(&w), [0.0, 0.0, -1.0 + PLAYER_HALF_WIDTH]);
        // Jumping climbs onto it, then the wall stops us on top.
        walk(&mut w, &mut seq, ticks(2.0), BTN_JUMP);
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
lansgibbing-map 1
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
            assert!(p.vel_y == 0.0 && w.map.on_ground(p.pos, false), "left the ground at {:?}", p.pos);
        }
    }

    #[test]
    fn walks_up_and_down_a_ramp() {
        let mut w = map_world(SLOPES_MAP);
        w.add_player(0, "a".into());
        let mut seq = 0;
        // 12 m: up the ramp and onto the platform.
        walk_grounded(&mut w, &mut seq, ticks(2.0), 0.0);
        assert_eq!(pos(&w)[1], 2.0);
        assert!((pos(&w)[2] + 8.0).abs() < 1e-3, "{:?}", pos(&w));
        // And back down to the floor.
        walk_grounded(&mut w, &mut seq, ticks(2.0), std::f32::consts::PI);
        assert_eq!(pos(&w)[1], 0.0);
    }

    #[test]
    fn standing_on_a_ramp_doesnt_slide() {
        let mut w = map_world(SLOPES_MAP);
        w.add_player(0, "a".into());
        let mut seq = 0;
        walk_grounded(&mut w, &mut seq, ticks(1.0), 0.0);
        let on_ramp = pos(&w);
        assert!(on_ramp[1] > 0.5 && on_ramp[1] < 1.5, "{on_ramp:?}");
        for _ in 0..ticks(1.0) {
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
        walk(&mut w, &mut seq, ticks(2.0), 0);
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
        // 7 m each way.
        walk_grounded(&mut w, &mut seq, ticks(7.0 / MOVE_SPEED), 0.0);
        assert_eq!(pos(&w)[1], 0.75);
        walk_grounded(&mut w, &mut seq, ticks(7.0 / MOVE_SPEED), std::f32::consts::PI);
        assert_eq!(pos(&w)[1], 0.0);
    }

    /// A 12 m wall at z = -5, turned 30 degrees about Y so its right end is
    /// farther away.
    const ANGLED_WALL: &str = "\
lansgibbing-map 1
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
        walk(&mut w, &mut seq, ticks(2.0), 0);
        // Walking straight at it, the player meets the wall after 4.08 m
        // (0.68 s), then slides off to the right along it at half speed:
        // 1.32 s * 3 m/s * cos 30 degrees = 3.43 m on X.
        let p = pos(&w);
        assert!((p[0] - 3.43).abs() < 0.01, "{p:?}");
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

    /// A spawn at the origin with weapons around it, and a random spawner
    /// out of reach.
    const ARMORY_MAP: &str = "\
lansgibbing-map 1
name armory
bounds -20 -20 20 20
spawn 0 0 0 0
weapon 0.5 0 0 rifle
weapon 0 0 1 sniper
weapon -1 0 0 pistol
weapon 10 0 10
";

    fn armory(rules: WeaponRules) -> World {
        let mut w = World::new(Arc::new(Map::parse(ARMORY_MAP).unwrap()), rules);
        w.add_player(0, "a".into());
        w.drain_events();
        w
    }

    fn held(w: &World) -> ([Option<Weapon>; 2], usize) {
        let p = w.player(0).unwrap();
        (p.weapons, p.active_slot)
    }

    #[test]
    fn pickup_fills_the_empty_slot_then_replaces_the_weapon_in_hand() {
        use Weapon::*;
        let mut w = armory(WeaponRules::default());
        assert_eq!(w.pickups()[..3], [Some(Rifle), Some(Sniper), Some(Pistol)]);
        assert!(w.pickups()[3].is_some());
        // The nearest is the rifle. It goes in the empty slot, in hand.
        press(&mut w, 1, BTN_INTERACT);
        assert_eq!(held(&w), ([Some(Pistol), Some(Rifle)], 1));
        assert_eq!(w.pickups()[..3], [None, Some(Sniper), Some(Pistol)]);
        assert_eq!(w.drain_events(), vec![GameEvent::Pickups]);
        // Holding the key doesn't take another.
        press(&mut w, 2, BTN_INTERACT);
        assert_eq!(w.pickups()[1], Some(Sniper));
        // The next press skips the pistol we already have and swaps the
        // rifle in hand for the sniper.
        press(&mut w, 3, 0);
        press(&mut w, 4, BTN_INTERACT);
        assert_eq!(held(&w), ([Some(Pistol), Some(Sniper)], 1));
        // Nothing left in reach that we don't have.
        press(&mut w, 5, 0);
        press(&mut w, 6, BTN_INTERACT);
        assert_eq!(held(&w), ([Some(Pistol), Some(Sniper)], 1));
        assert_eq!(w.drain_events(), vec![GameEvent::Pickups]);
    }

    #[test]
    fn weapons_out_of_reach_stay_put() {
        let mut w = armory(WeaponRules::default());
        place(&mut w, 0, [0.0, 0.0, -1.1]);
        // The rifle is 1.21 m away and the sniper 2.1 m.
        press(&mut w, 1, BTN_INTERACT);
        assert_eq!(held(&w).0[1], Some(Weapon::Rifle));
        place(&mut w, 0, [5.0, 0.0, 5.0]);
        w.players[0].as_mut().unwrap().weapons[1] = None;
        press(&mut w, 2, 0);
        press(&mut w, 3, BTN_INTERACT);
        assert_eq!(held(&w).0[1], None);
    }

    #[test]
    fn dead_players_cant_pick_up() {
        let mut w = armory(WeaponRules::default());
        w.players[0].as_mut().unwrap().alive = false;
        w.players[0].as_mut().unwrap().respawn_tick = 1000;
        press(&mut w, 1, BTN_INTERACT);
        assert_eq!(w.pickups()[0], Some(Weapon::Rifle));
    }

    #[test]
    fn walking_over_a_weapon_you_hold_refills_its_spare_rounds() {
        let mut w = armory(WeaponRules::default());
        // Full of spare rounds, the pistol beside us stays put.
        press(&mut w, 1, 0);
        assert_eq!(w.pickups()[2], Some(Weapon::Pistol));
        let p = w.players[0].as_mut().unwrap();
        (p.clip[0], p.spare[0]) = (4, 3);
        press(&mut w, 2, 0);
        let p = w.player(0).unwrap();
        assert_eq!((p.clip[0], p.spare[0]), (4, Weapon::Pistol.stats().spare));
        // It's taken, and the rifle we don't hold isn't.
        assert_eq!(w.pickups()[..3], [Some(Weapon::Rifle), Some(Weapon::Sniper), None]);
        assert_eq!(w.drain_events(), vec![GameEvent::Pickups]);
    }

    #[test]
    fn picked_up_weapons_come_loaded() {
        let mut w = armory(WeaponRules::default());
        press(&mut w, 1, BTN_INTERACT);
        let p = w.player(0).unwrap();
        assert_eq!((p.clip[1], p.spare[1]), (Weapon::Rifle.stats().clip, Weapon::Rifle.stats().spare));
    }

    #[test]
    fn spawners_refill_after_a_wait() {
        let mut w = armory(WeaponRules::default());
        press(&mut w, 1, BTN_INTERACT);
        w.drain_events();
        for _ in 1..WEAPON_RESPAWN_TICKS {
            w.step();
        }
        assert_eq!(w.pickups()[0], None);
        assert!(w.drain_events().is_empty());
        w.step();
        assert_eq!(w.pickups()[0], Some(Weapon::Rifle));
        assert_eq!(w.drain_events(), vec![GameEvent::Pickups]);
    }

    #[test]
    fn rules_pick_the_weapons_in_play() {
        use Weapon::*;
        let mut w = armory(WeaponRules { available: vec![Sniper], spawn_weapon: SpawnWeapon::Nothing, secondary: SpawnWeapon::Nothing });
        // Rifle and pistol spawners stay empty; the random one is a sniper.
        assert_eq!(w.pickups(), vec![None, Some(Sniper), None, Some(Sniper)]);
        assert_eq!(held(&w), ([None, None], 0));
        fire(&mut w, 1);
        assert!(w.drain_events().is_empty());
        press(&mut w, 2, BTN_INTERACT);
        assert_eq!(held(&w), ([Some(Sniper), None], 0));
    }

    #[test]
    fn random_spawners_pick_from_the_available_weapons() {
        use Weapon::*;
        let mut w = armory(WeaponRules { available: vec![Pistol, Rifle], spawn_weapon: SpawnWeapon::Fixed(Pistol), secondary: SpawnWeapon::Nothing });
        let mut seen = Vec::new();
        for _ in 0..50 {
            w.reset_pickups();
            let got = w.pickups()[3].unwrap();
            if !seen.contains(&got) {
                seen.push(got);
            }
        }
        assert!(seen.len() == 2 && !seen.contains(&Sniper), "{seen:?}");
    }

    #[test]
    fn random_spawn_weapons_pick_from_the_available_weapons() {
        use Weapon::*;
        let mut w = armory(WeaponRules { available: vec![Rifle, Rocket], spawn_weapon: SpawnWeapon::Random, secondary: SpawnWeapon::Nothing });
        let mut seen = vec![held(&w).0[0].unwrap()];
        for _ in 0..50 {
            w.respawn(0);
            let (weapons, _) = held(&w);
            assert_eq!(weapons[1], None);
            if !seen.contains(&weapons[0].unwrap()) {
                seen.push(weapons[0].unwrap());
            }
        }
        assert!(seen.len() == 2 && seen.iter().all(|w| [Rifle, Rocket].contains(w)), "{seen:?}");
    }

    #[test]
    fn players_spawn_with_both_slots_filled() {
        use Weapon::*;
        let rules = WeaponRules {
            available: vec![Pistol, Rifle],
            spawn_weapon: SpawnWeapon::Random,
            secondary: SpawnWeapon::Fixed(Pistol),
        };
        let mut w = armory(rules);
        for _ in 0..20 {
            w.respawn(0);
            assert_eq!(held(&w), ([Some(Rifle), Some(Pistol)], 0));
        }
    }

    /// A spawn at the origin, a health pack 2 m along X and another out of
    /// the way.
    const CLINIC_MAP: &str = "\
lansgibbing-map 1
name clinic
bounds -20 -20 20 20
spawn 0 0 0 0
spawn 10 0 10 0
health 2 0 0
health -10 0 -10
";

    /// Player 0 at the origin with `health` left.
    fn clinic(health: u8) -> World {
        let mut w = map_world(CLINIC_MAP);
        w.add_player(0, "a".into());
        w.players[0].as_mut().unwrap().health = health;
        w.drain_events();
        w
    }

    #[test]
    fn hurt_players_take_health_packs_they_touch() {
        let mut w = clinic(40);
        w.step();
        assert_eq!((w.player(0).unwrap().health, w.health_packs()), (40, vec![true, true]));
        // Boxes 0.4 and 0.3 m wide either side touch with their centres 0.7 m
        // apart. Standing still, with no input to simulate, is enough.
        place(&mut w, 0, [1.31, 0.0, 0.0]);
        w.step();
        assert_eq!((w.player(0).unwrap().health, w.health_packs()), (MAX_HEALTH, vec![false, true]));
        assert_eq!(w.drain_events(), vec![GameEvent::Pickups]);
    }

    #[test]
    fn health_packs_stay_for_the_unhurt_the_dead_and_anyone_above() {
        let mut w = clinic(MAX_HEALTH);
        place(&mut w, 0, [2.0, 0.0, 0.0]);
        w.step();
        assert_eq!(w.health_packs(), vec![true, true]);
        // Hurt, but with their feet just over the top of the pack.
        let p = w.players[0].as_mut().unwrap();
        (p.health, p.pos) = (40, [2.0, HEALTH_PACK_HEIGHT + 0.01, 0.0]);
        w.step();
        assert_eq!(w.health_packs(), vec![true, true]);
        let p = w.players[0].as_mut().unwrap();
        (p.health, p.alive, p.respawn_tick, p.pos) = (0, false, 1000, [2.0, 0.0, 0.0]);
        w.step();
        assert_eq!(w.health_packs(), vec![true, true]);
        assert!(w.drain_events().is_empty());
    }

    #[test]
    fn the_lowest_id_gets_a_health_pack_two_touch() {
        let mut w = clinic(40);
        w.add_player(1, "b".into());
        w.players[1].as_mut().unwrap().health = 30;
        place(&mut w, 0, [2.0, 0.0, 0.0]);
        place(&mut w, 1, [2.0, 0.0, 0.0]);
        w.step();
        assert_eq!((w.player(0).unwrap().health, w.player(1).unwrap().health), (MAX_HEALTH, 30));
    }

    #[test]
    fn health_packs_come_back_after_a_wait_or_at_a_new_round() {
        let mut w = clinic(40);
        place(&mut w, 0, [2.0, 0.0, 0.0]);
        w.step();
        place(&mut w, 0, [0.0; 3]);
        w.drain_events();
        for _ in 1..HEALTH_RESPAWN_TICKS {
            w.step();
        }
        assert_eq!(w.health_packs(), vec![false, true]);
        assert!(w.drain_events().is_empty());
        w.step();
        assert_eq!(w.health_packs(), vec![true, true]);
        assert_eq!(w.drain_events(), vec![GameEvent::Pickups]);

        let p = w.players[0].as_mut().unwrap();
        (p.health, p.pos) = (40, [2.0, 0.0, 0.0]);
        w.step();
        assert_eq!(w.health_packs(), vec![false, true]);
        w.reset_pickups();
        assert_eq!(w.health_packs(), vec![true, true]);
    }

    /// Shooter at z = 10 facing -Z, target at the origin.
    const LANE_MAP: &str = "\
lansgibbing-map 1
name lane
bounds -20 -20 20 20
spawn 0 0 10 0
spawn 0 0 0 0
";

    /// Steps once with the target still (tick 1), then strafes the target
    /// along +X for `n` ticks, MOVE_SPEED * DT (0.09375 m) per tick. Returns
    /// the next input seq for the shooter.
    fn strafe(w: &mut World, n: u32) -> u32 {
        w.add_player(0, "shooter".into());
        w.add_player(1, "target".into());
        w.step();
        for seq in 1..=n {
            w.push_input(1, input(seq, 1.0, 0.0, 0.0));
            w.step();
        }
        w.drain_events();
        1
    }

    fn fire_seen(w: &mut World, seq: u32, view_tick: u32, view_frac: u8) -> Option<u8> {
        w.push_input(0, Input { seq, buttons: FIRE_ADS, view_tick, view_frac, ..Default::default() });
        w.step();
        w.drain_events().into_iter().find_map(|e| match e {
            GameEvent::Shot { hit, .. } => Some(hit),
            _ => None,
        })?
    }

    #[test]
    fn lag_compensation_hits_where_the_target_was_seen() {
        let mut w = map_world(LANE_MAP);
        let seq = strafe(&mut w, ticks(0.2));
        assert!((w.player(1).unwrap().pos[0] - ticks(0.2) as f32 * MOVE_SPEED * DT).abs() < 1e-4);
        // At tick 1 the target was still on the shooter's line.
        assert_eq!(fire_seen(&mut w, seq, 1, 0), Some(1));
        assert_eq!(w.player(1).unwrap().health, MAX_HEALTH.saturating_sub(Weapon::Pistol.stats().headshot_damage as u8));
    }

    #[test]
    fn without_view_tick_shots_use_current_positions() {
        let mut w = map_world(LANE_MAP);
        let seq = strafe(&mut w, ticks(0.2));
        assert_eq!(fire_seen(&mut w, seq, 0, 0), None);
    }

    #[test]
    fn lag_compensation_interpolates_between_ticks() {
        let mut w = map_world(LANE_MAP);
        let seq = strafe(&mut w, ticks(0.2));
        // A level shot from eye height goes at the head, HEAD_RADIUS (0.2 m)
        // wide. At tick 3.5 the target was 0.23 m along the strafe, so the
        // shot misses, though at tick 3 (0.19 m) it would hit. At tick
        // 3.0625 (0.19 m) it hits, though at tick 4 (0.28 m) it would miss.
        assert_eq!(fire_seen(&mut w, seq, 3, 128), None);
        let mut w = map_world(LANE_MAP);
        let seq = strafe(&mut w, ticks(0.2));
        assert_eq!(fire_seen(&mut w, seq, 3, 16), Some(1));
    }

    #[test]
    fn rewind_is_capped() {
        let mut w = map_world(LANE_MAP);
        let seq = strafe(&mut w, ticks(1.0));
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
        press(&mut w, 2, 0);
        ready(&mut w, 0);
        let seen = w.tick - 1;
        assert_eq!(fire_seen(&mut w, 3, seen, 0), Some(1));
    }

    /// Player 0 spawns 1.3 m behind a car facing -Z, with a rifle lying
    /// 0.4 m in front of them. Player 1 spawns 16 m ahead of the car.
    const GARAGE_MAP: &str = "\
lansgibbing-map 1
name garage
bounds -30 -30 30 30
spawn 0 0 9.4 0
spawn 0 0 -10 3.1416
vehicle 0 0 6 0
weapon 0 0 9 rifle
";

    fn garage() -> World {
        let mut w = map_world(GARAGE_MAP);
        w.add_player(0, "driver".into());
        w.add_player(1, "other".into());
        w.set_colour(0, 0x112233);
        w.set_colour(1, 0x445566);
        w.drain_events();
        w
    }

    /// One input for player `id`, then a tick.
    fn act(w: &mut World, id: u8, seq: u32, move_y: f32, buttons: u16) {
        w.push_input(id, Input { seq, move_y, buttons, ..Default::default() });
        w.step();
    }

    fn car(w: &World) -> &VehicleSlot {
        &w.vehicles[0]
    }

    /// Player 0 gets into the car: picks up the rifle, then presses again.
    fn drive_off(w: &mut World) -> u32 {
        act(w, 0, 1, 0.0, BTN_INTERACT);
        act(w, 0, 2, 0.0, 0);
        act(w, 0, 3, 0.0, BTN_INTERACT);
        assert_eq!(w.player(0).unwrap().vehicle, Some(0));
        3
    }

    #[test]
    fn empty_vehicles_sleep_until_someone_gets_in() {
        let mut w = garage();
        for _ in 0..ticks(2.0) {
            w.step();
        }
        assert!(car(&w).still_ticks >= SLEEP_TICKS, "still for {} ticks", car(&w).still_ticks);
        // Asleep, it isn't stepped at all, so lifted off the ground it hangs there.
        let spawner = w.map.vehicles[0];
        w.vehicles[0].model.place(add(spawner.pos, [0.0, 0.5, 0.0]), spawner.yaw);
        let lifted = car(&w).model.body().pos;
        w.step();
        assert_eq!(car(&w).model.body().pos, lifted);
        // Getting in wakes it, and it drops back down.
        let seq = drive_off(&mut w);
        act(&mut w, 0, seq + 1, 0.0, 0);
        assert!(car(&w).model.body().pos[1] < lifted[1], "{:?} from {lifted:?}", car(&w).model.body().pos);
        assert_eq!(car(&w).still_ticks, 0);
    }

    #[test]
    fn interact_takes_whichever_is_nearer() {
        let mut w = garage();
        // The rifle is nearer than the car.
        act(&mut w, 0, 1, 0.0, BTN_INTERACT);
        assert_eq!(held(&w), ([Some(Weapon::Pistol), Some(Weapon::Rifle)], 1));
        assert_eq!(w.player(0).unwrap().vehicle, None);
        // Now it's held, so the next press is for the car: the driver's seat,
        // and the car takes the driver's colour.
        act(&mut w, 0, 2, 0.0, 0);
        act(&mut w, 0, 3, 0.0, BTN_INTERACT);
        let p = w.player(0).unwrap();
        assert_eq!(p.vehicle, Some(0));
        assert_eq!(p.pos, car(&w).model.body().pos);
        assert_eq!(car(&w).colour, 0x112233);
        let me = w.snapshot().into_iter().find(|e| e.player_id == 0).unwrap();
        assert_eq!((me.vehicle, me.seat), (Some(0), 0));
        let states = w.vehicle_states();
        assert_eq!((states.len(), states[0].colour, states[0].health), (1, 0x112233, 500));
    }

    #[test]
    fn cars_start_grey_and_out_of_reach_stay_shut() {
        let mut w = garage();
        assert_eq!(car(&w).colour, VEHICLE_COLOUR);
        place(&mut w, 0, [0.0, 0.0, 12.0]);
        w.players[0].as_mut().unwrap().weapons[1] = Some(Weapon::Rifle);
        act(&mut w, 0, 1, 0.0, BTN_INTERACT);
        assert_eq!(w.player(0).unwrap().vehicle, None);
    }

    #[test]
    fn driving_takes_everyone_inside_along() {
        let mut w = garage();
        let mut seq = drive_off(&mut w);
        let start = car(&w).model.body().pos;
        for _ in 0..ticks(2.0) {
            seq += 1;
            act(&mut w, 0, seq, 1.0, 0);
        }
        let end = car(&w).model.body().pos;
        assert!(start[2] - end[2] > 10.0, "drove from {start:?} to {end:?}");
        let p = w.player(0).unwrap();
        assert_eq!((p.pos, p.last_input_seq), (end, seq));
    }

    #[test]
    fn nobody_shoots_from_inside() {
        let mut w = garage();
        let mut seq = drive_off(&mut w);
        for buttons in [FIRE_ADS, 0, FIRE_ADS, BTN_SWAP] {
            seq += 1;
            act(&mut w, 0, seq, 0.0, buttons);
        }
        assert!(!w.drain_events().iter().any(|e| matches!(e, GameEvent::Shot { .. })));
        assert_eq!(w.player(0).unwrap().active_slot, 1, "swapped inside");
    }

    #[test]
    fn passengers_take_the_wheel_when_the_driver_gets_out() {
        let mut w = garage();
        let seq = drive_off(&mut w);
        place(&mut w, 1, [2.0, 0.0, 6.0]);
        act(&mut w, 1, 1, 0.0, BTN_INTERACT);
        let me = w.snapshot().into_iter().find(|e| e.player_id == 1).unwrap();
        assert_eq!((me.vehicle, me.seat), (Some(0), 1));
        assert_eq!(car(&w).colour, 0x112233);

        act(&mut w, 0, seq + 1, 0.0, 0);
        act(&mut w, 0, seq + 2, 0.0, BTN_INTERACT);
        let p = w.player(0).unwrap();
        assert_eq!(p.vehicle, None);
        // Out of the driver's door, on the car's left, standing on the floor.
        let body = car(&w).model.body();
        assert!(p.pos[0] < body.pos[0] - 1.5 && (p.pos[2] - body.pos[2]).abs() < 0.1, "{:?}", p.pos);
        assert_eq!((p.pos[1], p.vel_y), (0.0, 0.0));
        assert_eq!((car(&w).driver(), car(&w).colour), (Some(1), 0x445566));
        // Player 1 drives now.
        for seq in 2..ticks(4.0 / 3.0) {
            act(&mut w, 1, seq, 1.0, 0);
        }
        assert!(car(&w).model.body().pos[2] < 0.0);
    }

    #[test]
    fn walled_in_nobody_gets_out() {
        let src = GARAGE_MAP.replace("bounds -30 -30 30 30", "bounds -1.8 -30 1.8 30");
        let mut w = map_world(&src);
        w.add_player(0, "a".into());
        w.players[0].as_mut().unwrap().weapons[1] = Some(Weapon::Rifle);
        act(&mut w, 0, 1, 0.0, BTN_INTERACT);
        // Too narrow to get out of the sides; the back's clear.
        act(&mut w, 0, 2, 0.0, 0);
        act(&mut w, 0, 3, 0.0, BTN_INTERACT);
        let p = w.player(0).unwrap();
        assert!(p.vehicle.is_none() && p.pos[2] > 8.5, "{:?}", p.pos);
    }

    #[test]
    fn shots_hit_vehicles_and_not_who_is_inside() {
        let mut w = garage();
        drive_off(&mut w);
        // Player 1 is in front of the car, facing it.
        w.players[1].as_mut().unwrap().yaw = 0.0;
        place(&mut w, 1, [0.0, 0.0, -2.0]);
        let pitch = ((0.75 - EYE_HEIGHT) / 6.0f32).atan();
        w.players[1].as_mut().unwrap().yaw = std::f32::consts::PI;
        w.push_input(1, Input { seq: 1, yaw: std::f32::consts::PI, pitch, buttons: FIRE_ADS, ..Default::default() });
        w.step();
        let shot = w.drain_events().into_iter().find(|e| matches!(e, GameEvent::Shot { .. })).unwrap();
        let GameEvent::Shot { hit, vehicle, end, .. } = shot else { unreachable!() };
        assert_eq!((hit, vehicle), (None, Some(0)));
        // The car's nose is 2.1 m in front of its centre at z = 6.
        assert!((end[2] - 3.9).abs() < 0.05, "{end:?}");
        assert_eq!(car(&w).health, 500 - Weapon::Pistol.stats().damage);
        assert_eq!(w.player(0).unwrap().health, MAX_HEALTH);
    }

    #[test]
    fn wrecked_vehicles_blow_up_with_everyone_inside() {
        let mut w = garage();
        drive_off(&mut w);
        place(&mut w, 1, [2.0, 0.0, 6.0]);
        act(&mut w, 1, 1, 0.0, BTN_INTERACT);
        w.add_player(2, "shooter".into());
        place(&mut w, 2, [0.0, 0.0, -2.0]);
        w.drain_events();
        w.vehicles[0].health = 40;
        let pitch = ((0.75 - EYE_HEIGHT) / 6.0f32).atan();
        w.push_input(2, Input { seq: 1, yaw: std::f32::consts::PI, pitch, buttons: FIRE_ADS, ..Default::default() });
        w.step();
        let events = w.drain_events();
        assert!(events.iter().any(|e| matches!(e, GameEvent::VehicleDestroyed { vehicle: 0, .. })), "{events:?}");
        for victim in [0, 1] {
            assert!(events.contains(&GameEvent::Killed { killer: 2, victim, cause: KillCause::Explosion }), "{events:?}");
            let p = w.player(victim).unwrap();
            assert!(!p.alive && p.vehicle.is_none());
        }
        assert!(w.vehicle_states().is_empty());
        assert!(car(&w).occupants.is_empty());
        // Shots pass where it was.
        w.push_input(2, Input { seq: 2, yaw: std::f32::consts::PI, pitch, ..Default::default() });
        w.step();
        for _ in 1..VEHICLE_RESPAWN_TICKS {
            w.step();
        }
        let states = w.vehicle_states();
        assert_eq!(states.len(), 1);
        assert_eq!((states[0].health, states[0].colour), (500, VEHICLE_COLOUR));
        assert!((states[0].pos[2] - 6.0).abs() < 0.01 && (states[0].pos[1] - 0.75).abs() < 0.05, "{:?}", states[0].pos);
    }

    #[test]
    fn fast_vehicles_run_people_over() {
        let mut w = garage();
        let mut seq = drive_off(&mut w);
        let mut killed = None;
        for _ in 0..ticks(2.0) {
            seq += 1;
            act(&mut w, 0, seq, 1.0, 0);
            killed = killed.or(w.drain_events().into_iter().find(|e| matches!(e, GameEvent::Killed { .. })));
        }
        assert_eq!(killed, Some(GameEvent::Killed { killer: 0, victim: 1, cause: KillCause::Roadkill }));
    }

    #[test]
    fn slow_vehicles_pass_through_people() {
        let mut w = garage();
        let mut seq = drive_off(&mut w);
        place(&mut w, 1, [0.0, 0.0, 3.0]);
        // A gentle push forward: under ROADKILL_SPEED the whole way.
        for _ in 0..ticks(2.0) {
            seq += 1;
            act(&mut w, 0, seq, 0.25, 0);
            assert!(car(&w).model.body().speed() < ROADKILL_SPEED);
        }
        assert!(car(&w).model.body().pos[2] < 3.0, "didn't reach player 1");
        assert!(w.player(1).unwrap().alive);
    }

    #[test]
    fn empty_cars_still_run_people_over_for_the_last_driver() {
        let mut w = garage();
        let mut seq = drive_off(&mut w);
        place(&mut w, 1, [10.0, 0.0, -10.0]);
        for _ in 0..ticks(1.0) {
            seq += 1;
            act(&mut w, 0, seq, 1.0, 0);
        }
        // Bail out, and let it roll on into player 1.
        act(&mut w, 0, seq + 1, 0.0, 0);
        act(&mut w, 0, seq + 2, 0.0, BTN_INTERACT);
        assert_eq!(w.player(0).unwrap().vehicle, None);
        w.drain_events();
        let ahead = add(car(&w).model.body().pos, [0.0, -0.75, -4.0]);
        place(&mut w, 1, ahead);
        let mut killed = None;
        for _ in 0..ticks(1.0) {
            w.step();
            killed = killed.or(w.drain_events().into_iter().find(|e| matches!(e, GameEvent::Killed { .. })));
        }
        assert_eq!(killed, Some(GameEvent::Killed { killer: 0, victim: 1, cause: KillCause::Roadkill }));
    }

    /// GARAGE_MAP with a wall across the car's path, 8 m ahead.
    fn crash_course() -> World {
        let mut w = map_world(&GARAGE_MAP.replace("vehicle 0 0 6 0", "vehicle 0 0 6 0\nbox -10 0 -16 10 3 -15"));
        w.add_player(0, "driver".into());
        w.players[0].as_mut().unwrap().weapons[1] = Some(Weapon::Rifle);
        w
    }

    #[test]
    fn crashing_hurts_the_car_and_a_wreck_kills_its_driver() {
        let mut w = crash_course();
        let mut seq = 1;
        act(&mut w, 0, seq, 0.0, BTN_INTERACT);
        for _ in 0..ticks(3.0) {
            seq += 1;
            act(&mut w, 0, seq, 1.0, 0);
        }
        let health = car(&w).health;
        assert!(health < 500 && health > 0, "health {health}");

        let mut w = crash_course();
        act(&mut w, 0, 1, 0.0, BTN_INTERACT);
        w.vehicles[0].health = 10;
        w.drain_events();
        for seq in 2..ticks(3.0) {
            act(&mut w, 0, seq, 1.0, 0);
        }
        let events = w.drain_events();
        assert!(events.contains(&GameEvent::Killed { killer: 0, victim: 0, cause: KillCause::Explosion }), "{events:?}");
    }

    #[test]
    fn no_vehicle_damage_or_roadkills_when_damage_is_off() {
        let mut w = garage();
        w.damage_enabled = false;
        let mut seq = drive_off(&mut w);
        for _ in 0..ticks(2.0) {
            seq += 1;
            act(&mut w, 0, seq, 1.0, 0);
        }
        assert!(w.player(1).unwrap().alive);
        assert_eq!(car(&w).health, 500);
    }

    #[test]
    fn leaving_the_game_or_a_new_round_empties_the_seats() {
        let mut w = garage();
        let mut seq = drive_off(&mut w);
        for _ in 0..ticks(2.0 / 3.0) {
            seq += 1;
            act(&mut w, 0, seq, 1.0, 0);
        }
        // A round starts: everyone respawns on foot, and the car goes back.
        w.respawn_all();
        w.reset_vehicles();
        assert_eq!(w.player(0).unwrap().vehicle, None);
        assert!(car(&w).occupants.is_empty() && car(&w).model.body().pos[2] == 6.0 + 0.0);

        let mut w = garage();
        drive_off(&mut w);
        w.remove_player(0);
        assert!(car(&w).occupants.is_empty() && car(&w).last_driver.is_none());
    }

    /// A tank facing -Z at the origin and a plane facing -Z at x = 30, with
    /// room to fly.
    const HANGAR_MAP: &str = "\
lansgibbing-map 1
name hangar
bounds -300 -300 300 300
spawn 0 0 200 0
spawn 0 0 -200 3.1416
vehicle 0 0 0 0 tank
vehicle 30 0 0 0 plane
";

    /// Player 0 gets into vehicle `v` of HANGAR_MAP from beside its left
    /// side; player 1 stands at `target`. Returns the next input seq.
    fn board(v: usize, target: Vec3) -> (World, u32) {
        let mut w = map_world(HANGAR_MAP);
        w.add_player(0, "driver".into());
        w.add_player(1, "target".into());
        place(&mut w, 0, if v == 0 { [-2.5, 0.0, 0.0] } else { [24.5, 0.0, 0.0] });
        place(&mut w, 1, target);
        act(&mut w, 0, 1, 0.0, BTN_INTERACT);
        assert_eq!(w.player(0).unwrap().vehicle, Some(v));
        w.drain_events();
        (w, 2)
    }

    /// One input for player `id` looking along `yaw` and `pitch`, then a tick.
    fn aim(w: &mut World, id: u8, seq: u32, move_y: f32, yaw: f32, pitch: f32, buttons: u16) {
        w.push_input(id, Input { seq, move_y, yaw, pitch, buttons, ..Default::default() });
        w.step();
    }

    #[test]
    fn tanks_fire_rockets_where_the_driver_looks_every_three_seconds() {
        let (mut w, seq) = board(0, [-20.0, 0.0, -20.0]);
        // Over the front left corner, at player 1's middle, from the turret.
        let pivot = [0.0, 0.9 + 0.8, 0.3];
        let to = sub([-20.0, 0.9, -20.0], pivot);
        let (yaw, pitch) = ((-to[0]).atan2(-to[2]), to[1].atan2(to[0].hypot(to[2])));
        let mut fired = Vec::new();
        let mut events = Vec::new();
        for i in 0..ticks(10.0 / 3.0) {
            aim(&mut w, 0, seq + i, 0.0, yaw, pitch, FIRE_ADS);
            for e in w.drain_events() {
                if let GameEvent::RocketFired { shooter, tick, origin, dir, speed, .. } = e {
                    fired.push((shooter, tick, origin, dir, speed));
                }
                events.push(e);
            }
        }
        assert_eq!(fired.len(), 2, "{fired:?}");
        assert_eq!(fired[1].1 - fired[0].1, 3 * TICK_RATE as u32);
        let (shooter, _, origin, dir, speed) = fired[0];
        assert_eq!((shooter, speed), (0, 2.0 * ROCKET_SPEED));
        // From the end of the barrel, outside the tank, toward player 1.
        assert!(vehicle::distance(VehicleKind::Tank, w.vehicles[0].model.body().pos, w.vehicles[0].model.body().rot, origin) > 0.1);
        assert!(len(sub(dir, scale(to, 1.0 / len(to)))) < 0.01, "{dir:?}");
        assert!(events.contains(&GameEvent::Killed { killer: 0, victim: 1, cause: KillCause::Rocket }), "{events:?}");
        assert_eq!(w.vehicles[0].health, VehicleKind::Tank.stats().health);
        let state = &w.vehicle_states()[0];
        assert!((state.aim[0] - yaw).abs() < 1e-3 && (state.aim[1] - pitch).abs() < 1e-3, "{:?}", state.aim);
    }

    #[test]
    fn planes_fire_a_shot_from_each_wing_like_a_rifle() {
        // Straight ahead of the left wing's gun.
        let (mut w, seq) = board(1, [27.5, 0.0, -15.0]);
        let mut shots = Vec::new();
        for i in 0..7 {
            aim(&mut w, 0, seq + i, 0.0, 0.0, 0.0, FIRE_ADS);
            shots.extend(w.drain_events().into_iter().filter(|e| matches!(e, GameEvent::Shot { .. })).map(|e| (w.tick, e)));
        }
        // Two volleys six ticks apart, a shot from each wing in each.
        assert_eq!(shots.len(), 4, "{shots:?}");
        assert_eq!((shots[0].0, shots[2].0 - shots[0].0), (shots[1].0, 6));
        let mut hits = 0;
        for (_, shot) in &shots[..2] {
            let GameEvent::Shot { shooter, weapon, origin, hit, vehicle, .. } = *shot else { unreachable!() };
            assert_eq!((shooter, weapon, vehicle), (0, Weapon::Rifle, None));
            assert!((origin[0] - 30.0).abs() > 2.0 && origin[2] < -1.2, "{origin:?}");
            hits += usize::from(hit == Some(1));
        }
        assert_eq!(hits, 1);
        assert!(w.player(1).unwrap().health < MAX_HEALTH);
    }

    #[test]
    fn passengers_and_cars_dont_fire() {
        let (mut w, _) = board(0, [0.0, 0.0, -20.0]);
        place(&mut w, 1, [2.5, 0.0, 0.0]);
        act(&mut w, 1, 1, 0.0, BTN_INTERACT);
        for i in 0..10 {
            aim(&mut w, 1, 2 + i, 0.0, 0.0, 0.0, FIRE_ADS);
        }
        let mut w2 = garage();
        let seq2 = drive_off(&mut w2);
        for i in 1..10 {
            act(&mut w2, 0, seq2 + i, 0.0, FIRE_ADS);
        }
        for e in w.drain_events().into_iter().chain(w2.drain_events()) {
            assert!(!matches!(e, GameEvent::RocketFired { .. } | GameEvent::Shot { .. }), "{e:?}");
        }
    }

    #[test]
    fn bailing_out_of_a_plane_in_the_air_is_safe() {
        let (mut w, mut seq) = board(1, [0.0, 0.0, 250.0]);
        // Take off down -Z and climb.
        for i in 0..ticks(8.0) {
            let pitch = if i < ticks(2.5) { 0.0 } else { 0.3 };
            aim(&mut w, 0, seq, 1.0, 0.0, pitch, 0);
            seq += 1;
        }
        let plane = *w.vehicles[1].model.body();
        assert!(plane.pos[1] > 20.0, "only {:?} up", plane.pos);
        aim(&mut w, 0, seq, 0.0, 0.0, 0.0, BTN_INTERACT);
        seq += 1;
        let p = w.player(0).unwrap();
        assert!(p.vehicle.is_none() && p.pos[1] > 15.0, "{:?}", p.pos);
        // Out past the left wing, clear of everything the plane has.
        let beside = vehicle::distance(VehicleKind::Plane, plane.pos, plane.rot, p.pos);
        assert!(beside > 0.5, "{beside} m from the plane");
        // A long fall, and a landing that does no harm.
        for _ in 0..ticks(4.0) {
            aim(&mut w, 0, seq, 0.0, 0.0, 0.0, 0);
            seq += 1;
        }
        let p = w.player(0).unwrap();
        assert_eq!((p.pos[1], p.alive, p.health), (0.0, true, MAX_HEALTH));
        assert!(!w.drain_events().iter().any(|e| matches!(e, GameEvent::Killed { .. })));
    }

    #[test]
    fn lag_compensation_hits_vehicles_where_they_were_seen() {
        let mut w = garage();
        let mut seq = drive_off(&mut w);
        place(&mut w, 1, [10.0, 0.0, -10.0]);
        for _ in 0..ticks(2.0) {
            seq += 1;
            act(&mut w, 0, seq, 1.0, 0);
        }
        // Side on to the car's path, at its centre a quarter second ago.
        // It's gone more than half its length since, so it isn't there now.
        let seen = w.tick - ticks(0.25);
        let was = w.vehicle_pose_at(0, seen as f64).unwrap().0;
        let now = car(&w).model.body().pos;
        assert!(len(sub(now, was)) > 2.2, "only moved {was:?} -> {now:?}");
        place(&mut w, 1, [10.0, 0.0, was[2]]);
        let pitch = ((was[1] - EYE_HEIGHT) / 10.0f32).atan();
        let yaw = std::f32::consts::FRAC_PI_2;
        let aim = Input { seq: 1, yaw, pitch, buttons: FIRE_ADS, view_tick: seen, ..Default::default() };
        w.push_input(1, aim);
        w.step();
        let shot = w.drain_events().into_iter().find(|e| matches!(e, GameEvent::Shot { .. })).unwrap();
        assert!(matches!(shot, GameEvent::Shot { vehicle: Some(0), .. }), "{shot:?}");
        // The same shot as of now misses.
        let aim = Input { seq: 2, yaw, pitch, buttons: 0, ..Default::default() };
        w.push_input(1, aim);
        w.step();
        ready(&mut w, 1);
        let aim = Input { seq: 3, yaw, pitch, buttons: FIRE_ADS, ..Default::default() };
        w.push_input(1, aim);
        w.step();
        let shot = w.drain_events().into_iter().find(|e| matches!(e, GameEvent::Shot { .. })).unwrap();
        assert!(matches!(shot, GameEvent::Shot { vehicle: None, .. }), "{shot:?}");
    }


    /// Ticks until a rocket blows up, at most `ticks` times. Returns where,
    /// whether it hit another player, and every event on the way.
    fn fly(w: &mut World, ticks: u32) -> (Vec3, bool, Vec<GameEvent>) {
        let mut events = Vec::new();
        for _ in 0..ticks {
            w.step();
            events.extend(w.drain_events());
            if let Some(&GameEvent::RocketExploded { pos, hit, .. }) =
                events.iter().find(|e| matches!(e, GameEvent::RocketExploded { .. }))
            {
                return (pos, hit, events);
            }
        }
        panic!("no explosion in {ticks} ticks: {events:?}");
    }

    #[test]
    fn rockets_fly_and_kill_what_they_hit() {
        let mut w = duel(10.0);
        arm(&mut w, 0, Weapon::Rocket);
        fire(&mut w, 1);
        let fired = w.drain_events();
        let tick = w.tick;
        let [GameEvent::RocketFired { shooter: 0, tick: t, origin, dir, .. }] = fired[..] else { panic!("{fired:?}") };
        assert_eq!((t, origin, dir), (tick, [0.0, EYE_HEIGHT, 0.0], [0.0, 0.0, -1.0]));
        // Their head's front is 9.8 m away, 25.09 ticks at 25 m/s. The rocket
        // flies through the shooter's own head on the way out.
        let (pos, hit, events) = fly(&mut w, ticks(1.0));
        assert_eq!(w.tick - tick, 26);
        assert!(hit);
        // It blows up BLAST_STANDOFF short of the head, or where its last
        // tick's flight began if that's nearer.
        let short = (9.8 - BLAST_STANDOFF).max(25.0 * ROCKET_SPEED * DT);
        assert!((pos[2] + short).abs() < 1e-4, "{pos:?}");
        assert!(events.contains(&GameEvent::Killed { killer: 0, victim: 1, cause: KillCause::Rocket }), "{events:?}");
        assert_eq!(w.player(0).unwrap().health, MAX_HEALTH);
    }

    #[test]
    fn blasts_hurt_less_further_out_and_not_through_walls() {
        // A wall at x 1 to 1.2 shields z -14 to -12 from blasts at x > 1.2.
        let mut w = map_world(&format!("{OPEN_MAP}box 1 0 -14 1.2 3 -12\n"));
        for id in 0..3 {
            w.add_player(id, format!("p{id}"));
        }
        place(&mut w, 0, [0.0; 3]);
        place(&mut w, 1, [0.0, 0.0, -10.0]);
        place(&mut w, 2, [0.0, 0.0, -13.0]);
        w.drain_events();
        let rocket = || Rocket {
            id: 7,
            owner: Some(0),
            origin: [0.0; 3],
            dir: [0.0, 0.0, -1.0],
            speed: ROCKET_SPEED,
            fired: 0,
            vehicle: None,
        };
        // Player 1's nearest point is (0.4, 1, -10.4), sqrt(10.21) m away, so
        // 1 - 3.2 / 3.5 of the damage. Player 2's is as far, but the wall is
        // in the way of it and of their middle.
        w.explode(rocket(), [3.4, 1.0, -11.5], None);
        assert_eq!(w.drain_events(), [GameEvent::RocketExploded { rocket: 7, pos: [3.4, 1.0, -11.5], hit: true }]);
        let health = |w: &World, id| w.player(id).unwrap().health;
        assert_eq!((health(&w, 0), health(&w, 1), health(&w, 2)), (100, 100 - 44, 100));
        // From the open side, 2.5 m off kills player 2 outright, but not
        // during intermission, though it still counts as a hit.
        let open_side = [-2.9, 1.0, -13.0];
        w.damage_enabled = false;
        w.explode(rocket(), open_side, None);
        assert_eq!(w.drain_events(), [GameEvent::RocketExploded { rocket: 7, pos: open_side, hit: true }]);
        assert_eq!(health(&w, 2), 100);
        w.damage_enabled = true;
        w.explode(rocket(), open_side, None);
        assert!(w.drain_events().contains(&GameEvent::Killed { killer: 0, victim: 2, cause: KillCause::Rocket }));
        assert_eq!(health(&w, 1), 100 - 44);
    }

    #[test]
    fn rockets_hurt_whoever_fired_them() {
        // Facing a wall 3.4 m away, which the rocket reaches on its fifth
        // tick: the blast is 2.95 m from the front of their box, so it does
        // 1 - 2.95 / 3.5 of the damage. Any nearer than 2.8 m kills.
        let mut w = map_world(&format!("{OPEN_MAP}box -1 0 -3.9 1 3 -3.4\n"));
        w.add_player(0, "a".into());
        place(&mut w, 0, [0.0; 3]);
        arm(&mut w, 0, Weapon::Rocket);
        fire(&mut w, 1);
        let (pos, hit, _) = fly(&mut w, ticks(0.25));
        assert!((pos[2] + 3.4 - BLAST_STANDOFF).abs() < 1e-4, "{pos:?}");
        assert!(!hit);
        assert_eq!(w.player(0).unwrap().health, 100 - 79);
        // The next one kills them, and the kill is theirs.
        ready(&mut w, 0);
        fire(&mut w, 2);
        let (_, _, events) = fly(&mut w, ticks(0.25));
        assert!(events.contains(&GameEvent::Killed { killer: 0, victim: 0, cause: KillCause::Rocket }), "{events:?}");
    }

    #[test]
    fn rocket_kills_after_the_shooter_leaves_are_suicides() {
        let mut w = duel(10.0);
        arm(&mut w, 0, Weapon::Rocket);
        fire(&mut w, 1);
        w.remove_player(0);
        let (_, hit, events) = fly(&mut w, ticks(1.0));
        assert!(hit);
        assert!(events.contains(&GameEvent::Killed { killer: 1, victim: 1, cause: KillCause::Rocket }), "{events:?}");
    }

    #[test]
    fn rockets_blow_up_at_the_bounds_or_after_their_lifetime() {
        let mut w = duel(10.0);
        place(&mut w, 0, [0.3, 0.0, 0.0]);
        arm(&mut w, 0, Weapon::Rocket);
        // Facing -X, toward the edge of the bounds at x -20.
        let aim = |seq, pitch| Input { seq, yaw: std::f32::consts::FRAC_PI_2, pitch, buttons: FIRE_ADS, ..Default::default() };
        w.push_input(0, aim(1, 0.0));
        w.step();
        let (pos, hit, _) = fly(&mut w, ticks(1.0));
        assert!((pos[0] + 20.0 - BLAST_STANDOFF).abs() < 1e-3 && !hit, "{pos:?}");
        // Almost straight up, it blows up in the sky.
        ready(&mut w, 0);
        w.push_input(0, aim(2, MAX_PITCH));
        w.step();
        let fired = w.tick;
        let (pos, _, _) = fly(&mut w, ROCKET_LIFETIME_TICKS + 10);
        assert_eq!(w.tick - fired, ROCKET_LIFETIME_TICKS);
        assert!(pos[1] > 120.0, "{pos:?}");
    }

    #[test]
    fn rockets_destroy_vehicles_in_one_hit() {
        let mut w = garage();
        drive_off(&mut w);
        w.drain_events();
        // A blast 1 m beside the car takes 1 - 1 / 3.5 of the damage off it,
        // and nothing off who's inside.
        let beside = add(car(&w).model.body().pos, [2.0, 0.0, 0.0]);
        let rocket = Rocket { id: 7, owner: Some(1), origin: [0.0; 3], dir: [1.0, 0.0, 0.0], speed: ROCKET_SPEED, fired: 0, vehicle: None };
        w.explode(rocket, beside, None);
        assert_eq!(w.drain_events(), [GameEvent::RocketExploded { rocket: 7, pos: beside, hit: false }]);
        assert_eq!(car(&w).health, 500 - 357);
        assert_eq!(w.player(0).unwrap().health, MAX_HEALTH);
        // Player 1 is in front of the car, facing it, aiming at its nose. A
        // direct hit does all 500, so the car blows up with them inside.
        place(&mut w, 1, [0.0, 0.0, -2.0]);
        arm(&mut w, 1, Weapon::Rocket);
        let pitch = ((0.75 - EYE_HEIGHT) / 6.0f32).atan();
        w.push_input(1, Input { seq: 1, yaw: std::f32::consts::PI, pitch, buttons: FIRE_ADS, ..Default::default() });
        w.step();
        let (pos, hit, events) = fly(&mut w, ticks(0.5));
        assert!((pos[2] - 3.9).abs() < 0.1 && !hit, "{pos:?}");
        assert_eq!(Weapon::Rocket.stats().damage, VehicleKind::Car.stats().health);
        assert!(events.iter().any(|e| matches!(e, GameEvent::VehicleDestroyed { vehicle: 0, .. })), "{events:?}");
        assert!(events.contains(&GameEvent::Killed { killer: 1, victim: 0, cause: KillCause::Explosion }), "{events:?}");
    }

    #[test]
    fn rockets_hit_cars_that_drive_onto_them() {
        // Head on, the car can cover the point a rocket has reached between
        // ticks, so that the rocket's next stretch starts inside it. Shifting
        // the shooter back 0.1 m at a time puts that point everywhere along
        // a tick's travel; every one is a direct hit on the cabin.
        for shift in 0..10 {
            let mut w = garage();
            let mut seq = drive_off(&mut w);
            place(&mut w, 1, [0.0, 0.0, -20.0 - shift as f32 * 0.1]);
            arm(&mut w, 1, Weapon::Rocket);
            for _ in 0..ticks(1.0 / 3.0) {
                seq += 1;
                act(&mut w, 0, seq, 1.0, 0);
            }
            let level = Input { seq: 1, yaw: std::f32::consts::PI, buttons: FIRE_ADS, ..Default::default() };
            w.push_input(1, level);
            // Through the car, it would fly on to the bounds, 50 m away.
            let (_, _, events) = fly(&mut w, ticks(7.0 / 3.0));
            assert!(
                events.contains(&GameEvent::Killed { killer: 1, victim: 0, cause: KillCause::Explosion }),
                "shift {shift}: {events:?}"
            );
        }
    }

    #[test]
    fn rockets_hit_players_who_walk_onto_them() {
        // The same for someone walking into one, aimed under their head at
        // their body, which they can walk over a rocket between ticks. The
        // shooter steps back, as the bounds stop the target 20 m out.
        for shift in 0..10 {
            let mut w = duel(18.0);
            place(&mut w, 0, [0.0, 0.0, shift as f32 * 0.1]);
            arm(&mut w, 0, Weapon::Rocket);
            let pitch = (-0.6f32 / 18.0).atan();
            w.push_input(0, Input { seq: 1, pitch, buttons: FIRE_ADS, ..Default::default() });
            let mut events = Vec::new();
            for seq in 1..ticks(4.0 / 3.0) {
                w.push_input(1, input(seq, 0.0, 1.0, std::f32::consts::PI));
                w.step();
                events.extend(w.drain_events());
                if events.iter().any(|e| matches!(e, GameEvent::RocketExploded { .. })) {
                    break;
                }
            }
            assert!(
                events.contains(&GameEvent::Killed { killer: 0, victim: 1, cause: KillCause::Rocket }),
                "shift {shift}: {events:?}"
            );
        }
    }

    #[test]
    fn rockets_are_gone_on_another_map() {
        let mut w = duel(10.0);
        arm(&mut w, 0, Weapon::Rocket);
        fire(&mut w, 1);
        w.change_map(Arc::new(Map::parse(OPEN_MAP).unwrap()), WeaponRules::default());
        assert!(w.rockets.is_empty());
    }

    /// A barrel 5 m in front of player 0, who faces it, and player 1 beside
    /// it, 0.6 m from its middle.
    fn barrel_range() -> World {
        let mut w = map_world(&format!("{OPEN_MAP}barrel 0 0 -5\n"));
        w.add_player(0, "a".into());
        w.add_player(1, "b".into());
        place(&mut w, 0, [0.0; 3]);
        place(&mut w, 1, [1.0, 0.0, -5.0]);
        w.drain_events();
        w
    }

    /// Player 0's input aimed at the middle of the barrel on `barrel_range`.
    fn at_barrel(seq: u32, buttons: u16) -> Input {
        Input { seq, pitch: ((0.5 - EYE_HEIGHT) / 5.0f32).atan(), buttons, ..Default::default() }
    }

    #[test]
    fn shot_barrels_blow_up_and_come_back() {
        let mut w = barrel_range();
        arm(&mut w, 0, Weapon::Rifle);
        let mut events = Vec::new();
        for seq in 1..ticks(1.0) {
            w.push_input(0, at_barrel(seq, FIRE_ADS));
            w.step();
            events.extend(w.drain_events());
            if events.iter().any(|e| matches!(e, GameEvent::BarrelExploded { .. })) {
                break;
            }
        }
        // Three 20-damage rifle shots, each stopped at the barrel's front.
        let shots: Vec<_> = events.iter().filter_map(|e| if let GameEvent::Shot { end, .. } = e { Some(end) } else { None }).collect();
        assert_eq!(shots.len(), 3, "{events:?}");
        assert!(shots.iter().all(|end| (end[2] + 5.0 - BARREL_RADIUS).abs() < 1e-3), "{shots:?}");
        // Its blast kills player 1 beside it and leaves player 0, 4.6 m off.
        assert!(events.contains(&GameEvent::BarrelExploded { barrel: 0, pos: [0.0, 0.5, -5.0] }), "{events:?}");
        assert!(events.contains(&GameEvent::Killed { killer: 0, victim: 1, cause: KillCause::Barrel }), "{events:?}");
        assert!(events.contains(&GameEvent::Pickups));
        assert_eq!((w.barrels(), w.player(0).unwrap().health), (vec![false], MAX_HEALTH));
        let gone = w.tick;
        // Shots go through where it was.
        ready(&mut w, 0);
        w.push_input(0, at_barrel(ticks(1.0), FIRE_ADS));
        w.step();
        let shot = w.drain_events().into_iter().find_map(|e| if let GameEvent::Shot { end, .. } = e { Some(end) } else { None });
        assert!(shot.is_some_and(|end| end[1] < 1e-3), "{shot:?}");
        while w.tick < gone + BARREL_RESPAWN_TICKS - 1 {
            w.step();
        }
        assert_eq!(w.barrels(), vec![false]);
        w.drain_events();
        w.step();
        assert_eq!((w.barrels(), w.drain_events()), (vec![true], vec![GameEvent::Pickups]));
        assert_eq!(w.barrels[0].health, BARREL_HEALTH);
    }

    #[test]
    fn barrels_set_each_other_off_a_tick_apart() {
        // Barrel 1 is 1.2 m from barrel 0's middle, and player 1 out of
        // barrel 0's reach but 2.1 m from barrel 1's. Barrel 2 is far off.
        let mut w = map_world(&format!("{OPEN_MAP}barrel 0 0 -5\nbarrel 1.5 0 -5\nbarrel 10 0 -5\n"));
        w.add_player(0, "a".into());
        w.add_player(1, "b".into());
        place(&mut w, 0, [0.0; 3]);
        place(&mut w, 1, [4.0, 0.0, -5.0]);
        w.drain_events();
        // Not during intermission.
        w.damage_enabled = false;
        w.damage_barrel(0, Some(0), BARREL_HEALTH);
        assert_eq!(w.barrels[0].health, BARREL_HEALTH);
        w.damage_enabled = true;
        w.damage_barrel(0, Some(0), BARREL_HEALTH);
        w.step();
        let events = w.drain_events();
        assert!(events.iter().any(|e| matches!(e, GameEvent::BarrelExploded { barrel: 0, .. })), "{events:?}");
        assert!(!events.iter().any(|e| matches!(e, GameEvent::BarrelExploded { barrel: 1, .. })), "{events:?}");
        assert_eq!((w.barrels(), w.player(1).unwrap().health), (vec![false, true, true], MAX_HEALTH));
        w.step();
        let events = w.drain_events();
        assert!(events.iter().any(|e| matches!(e, GameEvent::BarrelExploded { barrel: 1, .. })), "{events:?}");
        assert!(events.contains(&GameEvent::Killed { killer: 0, victim: 1, cause: KillCause::Barrel }), "{events:?}");
        assert_eq!(w.barrels(), vec![false, false, true]);
        w.reset_pickups();
        assert_eq!(w.barrels(), vec![true; 3]);
    }

    #[test]
    fn barrel_kills_after_whoever_set_it_off_leaves_are_suicides() {
        let mut w = barrel_range();
        w.damage_barrel(0, Some(0), BARREL_HEALTH);
        w.remove_player(0);
        w.step();
        assert!(w.drain_events().contains(&GameEvent::Killed { killer: 1, victim: 1, cause: KillCause::Barrel }));
    }

    #[test]
    fn rockets_blow_up_barrels_they_hit() {
        let mut w = barrel_range();
        arm(&mut w, 0, Weapon::Rocket);
        w.push_input(0, at_barrel(1, FIRE_ADS));
        w.step();
        let (pos, hit, events) = fly(&mut w, ticks(0.5));
        // It stops BLAST_STANDOFF back along its path from the barrel's front.
        assert!(hit && pos[2] > -5.0 + BARREL_RADIUS && pos[2] < -5.0 + BARREL_RADIUS + BLAST_STANDOFF, "{pos:?}");
        // The rocket's blast gets player 1 first; the barrel goes off on the
        // same tick.
        assert!(events.contains(&GameEvent::Killed { killer: 0, victim: 1, cause: KillCause::Rocket }), "{events:?}");
        assert!(events.iter().any(|e| matches!(e, GameEvent::BarrelExploded { barrel: 0, .. })), "{events:?}");
        assert_eq!(w.player(0).unwrap().health, MAX_HEALTH);
    }

    #[test]
    fn rays_meet_barrels_on_their_sides_and_top() {
        let base = [0.0, 0.0, -5.0];
        let hit = |o: Vec3, d: Vec3| ray_cylinder(o, d, base, BARREL_RADIUS, BARREL_HEIGHT);
        assert_eq!(hit([0.0, 0.5, 0.0], [0.0, 0.0, -1.0]), Some(5.0 - BARREL_RADIUS));
        assert_eq!(hit([0.0, 3.0, -5.0], [0.0, -1.0, 0.0]), Some(2.0));
        assert_eq!(hit([0.0, 0.5, -5.1], [1.0, 0.0, 0.0]), Some(0.0));
        assert_eq!(hit([0.0, 1.1, 0.0], [0.0, 0.0, -1.0]), None);
        assert_eq!(hit([0.31, 0.5, 0.0], [0.0, 0.0, -1.0]), None);
        assert_eq!(hit([0.0, 0.5, -6.0], [0.0, 0.0, -1.0]), None);
        assert_eq!(barrel_distance(base, [1.0, 0.5, -5.0]), 0.7);
        assert!((barrel_distance(base, [0.0, 4.0, -1.0]) - 3.7f32.hypot(3.0)).abs() < 1e-6);
    }

    /// Player 0 presses throw for one input, looking `pitch` up.
    fn throw(w: &mut World, seq: u32, pitch: f32) {
        w.push_input(0, Input { seq, pitch, buttons: BTN_THROW, ..Default::default() });
        w.step();
    }

    #[test]
    fn players_spawn_with_a_grenade_when_the_game_uses_them() {
        let w = duel(5.0);
        assert_eq!(w.player(0).unwrap().grenades, SPAWN_GRENADES);
        assert_eq!(w.snapshot()[0].grenades, SPAWN_GRENADES);
        let rules = WeaponRules { available: vec![Weapon::Pistol], ..WeaponRules::default() };
        let mut w = World::new(Arc::new(Map::parse(OPEN_MAP).unwrap()), rules);
        w.add_player(0, "a".into());
        assert_eq!(w.player(0).unwrap().grenades, 0);
    }

    #[test]
    fn throwing_takes_a_grenade_and_a_press() {
        let mut w = duel(10.0);
        w.players[0].as_mut().unwrap().grenades = 2;
        throw(&mut w, 1, 0.0);
        assert_eq!(w.grenades().len(), 1);
        assert_eq!(w.grenades()[0].pos, [0.0, EYE_HEIGHT, 0.0], "in hand until the next tick");
        // Held isn't pressed.
        throw(&mut w, 2, 0.0);
        assert_eq!((w.player(0).unwrap().grenades, w.grenades().len()), (1, 1));
        press(&mut w, 3, 0);
        throw(&mut w, 4, 0.0);
        assert_eq!((w.player(0).unwrap().grenades, w.grenades().len()), (0, 2));
        // None left, and sprinting holds throws as it holds fire.
        press(&mut w, 5, 0);
        throw(&mut w, 6, 0.0);
        assert_eq!(w.grenades().len(), 2);
        w.players[0].as_mut().unwrap().grenades = 1;
        w.push_input(0, Input { seq: 7, move_y: 1.0, buttons: BTN_SPRINT, ..Default::default() });
        w.step();
        w.push_input(0, Input { seq: 8, move_y: 1.0, buttons: BTN_SPRINT | BTN_THROW, ..Default::default() });
        w.step();
        assert_eq!((w.player(0).unwrap().grenades, w.grenades().len()), (1, 2));
    }

    #[test]
    fn grenades_blow_up_after_the_fuse_and_hurt_everyone_near() {
        // Dropped at our feet, with them 2 m away.
        let mut w = duel(2.0);
        throw(&mut w, 1, -MAX_PITCH);
        let thrown = w.tick;
        let mut events = Vec::new();
        while w.tick < thrown + GRENADE_FUSE_TICKS {
            assert!(w.grenades().len() == 1 && w.grenades()[0].pos[1] >= 0.0, "{:?}", w.grenades());
            w.step();
            events.extend(w.drain_events());
        }
        assert!(w.grenades().is_empty());
        let [GameEvent::GrenadeExploded { grenade: 0, pos, hit: true }, ..] = events[..] else { panic!("{events:?}") };
        assert!(len(sub(pos, [0.0, 0.0, 0.0])) < 1.0, "{pos:?}");
        assert!(events.contains(&GameEvent::Killed { killer: 0, victim: 1, cause: KillCause::Grenade }), "{events:?}");
        assert!(events.contains(&GameEvent::Killed { killer: 0, victim: 0, cause: KillCause::Grenade }), "{events:?}");
    }

    #[test]
    fn grenades_bounce_off_walls_and_come_to_rest() {
        let map = Map::parse(&format!("{OPEN_MAP}box 5 0 -5 6 4 5\n")).unwrap();
        let (mut pos, mut vel) = ([3.0, 1.0, 0.0], [10.0, 0.0, 0.0]);
        let mut bounced = false;
        for _ in 0..ticks(5.0) {
            (pos, vel) = fly_grenade(&map, pos, vel);
            assert!(pos[0] < 5.0 && pos[1] >= 0.0, "{pos:?}");
            bounced |= vel[0] < 0.0;
        }
        assert!(bounced);
        assert!(pos[1] < 0.02 && len(vel) < 0.5, "{pos:?} {vel:?}");
        // The bounds are walls too.
        let (mut pos, mut vel) = ([18.0, 1.0, 0.0], [10.0, 3.0, 0.0]);
        for _ in 0..ticks(2.0) {
            (pos, vel) = fly_grenade(&map, pos, vel);
            assert!(pos[0] < 20.0, "{pos:?}");
        }
        assert!(vel[0] <= 0.0, "{vel:?}");
    }

    #[test]
    fn grenade_spawners_top_up_grenades_and_cant_be_picked_up() {
        let src = "lansgibbing-map 1\nname g\nbounds -20 -20 20 20\nspawn 0 0 0 0\nweapon 0.5 0 0 grenade\n";
        let mut w = World::new(Arc::new(Map::parse(src).unwrap()), WeaponRules::default());
        w.add_player(0, "a".into());
        w.players[0].as_mut().unwrap().grenades = Weapon::Grenade.stats().spare;
        // With all we can carry, interact leaves it be.
        press(&mut w, 1, BTN_INTERACT);
        assert_eq!(w.pickups(), vec![Some(Weapon::Grenade)]);
        assert_eq!(held(&w).0, [Some(Weapon::Pistol), None]);
        w.players[0].as_mut().unwrap().grenades = 0;
        press(&mut w, 2, 0);
        assert_eq!(w.player(0).unwrap().grenades, Weapon::Grenade.stats().spare);
        assert_eq!(w.pickups(), vec![None]);
    }

    #[test]
    fn random_spawn_weapons_are_never_grenades() {
        use Weapon::*;
        let rules = WeaponRules { available: vec![Grenade, Rifle], spawn_weapon: SpawnWeapon::Random, secondary: SpawnWeapon::Random };
        let mut w = armory(rules);
        for _ in 0..20 {
            w.respawn(0);
            assert_eq!(held(&w).0, [Some(Rifle), None]);
        }
    }
}
