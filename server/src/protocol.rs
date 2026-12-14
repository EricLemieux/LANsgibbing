//! Wire format. Mirrors `protocol/PROTOCOL.md`; keep the two in sync.

pub const PROTOCOL_VERSION: u16 = 0;
pub const TICK_RATE: u16 = 64;
pub const MAX_PLAYERS: usize = 32;
/// Spectators watch without a player ID, so they don't count toward MAX_PLAYERS.
pub const MAX_SPECTATORS: usize = 4;
pub const MAX_NAME_BYTES: usize = 16;
pub const MOVE_SPEED: f32 = 6.0;
/// Sprinting (held, moving forward, not crouched or zoomed), crouched and
/// zoomed speeds.
pub const SPRINT_SPEED: f32 = 9.0;
pub const CROUCH_SPEED: f32 = 3.0;
pub const ZOOM_SPEED: f32 = 3.5;
pub const HELLO_TIMEOUT_MS: u64 = 5000;
pub const MAX_PITCH: f32 = 1.55;
/// A burst's spray stops climbing after this many shots.
pub const SPRAY_SHOTS: u8 = 8;
pub const GRAVITY: f32 = 20.0;
pub const JUMP_SPEED: f32 = 7.0;
pub const EYE_HEIGHT: f32 = 1.6;
/// Movement collision box: half its width on X and Z, and its height.
pub const PLAYER_HALF_WIDTH: f32 = 0.4;
pub const PLAYER_HEIGHT: f32 = 1.8;
/// Players walk up steps and slopes this high per move without jumping, and
/// stay on the ground walking down them.
pub const STEP_HEIGHT: f32 = 0.3;
/// A surface is walkable if its normal's Y is at least this: slopes up to
/// about 45 degrees. Players can't jump or step up off anything steeper.
pub const WALKABLE_NORMAL_Y: f32 = 0.7;
/// Hitboxes. The body is a box from the feet up to BODY_HEIGHT, turned with
/// the player's yaw: BODY_HALF_WIDTH across the shoulders, BODY_HALF_DEPTH
/// front to back. The head is a sphere sitting on it, centred at eye height.
pub const BODY_HEIGHT: f32 = 1.4;
pub const BODY_HALF_WIDTH: f32 = 0.3;
pub const BODY_HALF_DEPTH: f32 = 0.2;
pub const HEAD_RADIUS: f32 = 0.2;
/// Crouched, the eye, the head and the top of the body box are this much
/// lower. The movement collision box doesn't change.
pub const CROUCH_DROP: f32 = 0.7;
/// Sprinting, the head and the body box above CROUCH_DROP lean forward this
/// far (radians) about a level line through the body at that height.
pub const SPRINT_LEAN: f32 = 0.35;
pub const MAX_HEALTH: u8 = 100;
/// A player can pick up a weapon this close to their position.
pub const PICKUP_RADIUS: f32 = 1.5;
/// Server ticks from a weapon being picked up to its spawner refilling (10 s).
pub const WEAPON_RESPAWN_TICKS: u32 = 10 * TICK_RATE as u32;
/// A health pack's box: this far either side of its position on X and Z,
/// and this tall from it. A hurt player whose collision box touches it
/// takes it.
pub const HEALTH_PACK_HALF_WIDTH: f32 = 0.3;
pub const HEALTH_PACK_HEIGHT: f32 = 0.8;
/// Server ticks from a health pack being taken to it coming back (20 s).
pub const HEALTH_RESPAWN_TICKS: u32 = 20 * TICK_RATE as u32;
/// An explosive barrel: an upright cylinder this wide and tall, standing on
/// its position. It blows up like a rocket once it's taken BARREL_HEALTH
/// damage. Players walk through barrels; shots and rockets don't.
pub const BARREL_RADIUS: f32 = 0.3;
pub const BARREL_HEIGHT: f32 = 1.0;
pub const BARREL_HEALTH: u16 = 50;
/// Server ticks from a barrel blowing up to it coming back (30 s).
pub const BARREL_RESPAWN_TICKS: u32 = 30 * TICK_RATE as u32;
/// Lag compensation rewinds other players at most this far (~330 ms).
pub const MAX_REWIND_TICKS: u32 = TICK_RATE as u32 / 3;
/// Server ticks from death to respawn (3 s).
pub const RESPAWN_TICKS: u32 = 3 * TICK_RATE as u32;
/// How long players wait, frozen, before a round's fighting starts.
pub const COUNTDOWN_TICKS: u32 = 10 * TICK_RATE as u32;
/// A player can get into a vehicle from this close to it: the distance from
/// the middle of their collision box to the nearest point of its boxes.
pub const VEHICLE_REACH: f32 = 1.5;
/// A vehicle going at least this fast (m/s) kills anyone on foot it touches.
pub const ROADKILL_SPEED: f32 = 6.0;
/// Server ticks from a vehicle blowing up to its spawner filling again (15 s).
pub const VEHICLE_RESPAWN_TICKS: u32 = 15 * TICK_RATE as u32;
/// A vehicle's colour until someone drives it.
pub const VEHICLE_COLOUR: u32 = 0x808080;
/// Rockets fly straight from the shooter's eye at this speed (m/s).
pub const ROCKET_SPEED: f32 = 25.0;
/// A rocket that hasn't hit anything blows up after this many ticks (5 s).
pub const ROCKET_LIFETIME_TICKS: u32 = 5 * TICK_RATE as u32;
/// A rocket's blast hurts what's this close (m), less the further away.
pub const SPLASH_RADIUS: f32 = 3.5;
/// Grenades leave the thrower's eye at this speed (m/s), fall with GRAVITY
/// and bounce off the map until they blow up GRENADE_FUSE_TICKS after the
/// throw (2.5 s). Their blast hurts what's within GRENADE_RADIUS (m).
pub const GRENADE_SPEED: f32 = 34.0;
pub const GRENADE_FUSE_TICKS: u32 = 5 * TICK_RATE as u32 / 2;
pub const GRENADE_RADIUS: f32 = 5.0;
/// Grenades a player spawns with, when the game uses them. Grenade
/// spawners top them up to the grenade's `spare`.
pub const SPAWN_GRENADES: u8 = 1;
/// Every bot's name ends with this, and no one else's may.
pub const BOT_SUFFIX: &str = "(bot)";
/// Bot skill runs from 0 (stands still) to this (about as good as a person).
pub const MAX_BOT_SKILL: u8 = 10;
/// Capture the flag: a living player on foot touches a flag when their
/// position is this close to it on X and Z, and from 1 m below it to 2 m
/// above.
pub const FLAG_RADIUS: f32 = 1.5;
/// A dropped flag goes home by itself after this long (30 s).
pub const FLAG_RETURN_TICKS: u32 = 30 * TICK_RATE as u32;
/// Conquest: a living player is on a point when their position is this close
/// to it on X and Z, and from 1 m below it to POINT_HEIGHT above.
pub const POINT_RADIUS: f32 = 5.0;
pub const POINT_HEIGHT: f32 = 3.0;
/// One player takes a point in this long (10 s); two in half the time, three
/// or more in a third.
pub const CAPTURE_TICKS: u32 = 10 * TICK_RATE as u32;
/// A point scores 1 for the team holding it every this long (10 s).
pub const POINT_SCORE_TICKS: u32 = 10 * TICK_RATE as u32;

pub const BTN_JUMP: u16 = 1 << 0;
pub const BTN_FIRE: u16 = 1 << 1;
/// Picks up a weapon, or gets into or out of a vehicle.
pub const BTN_INTERACT: u16 = 1 << 2;
pub const BTN_SWAP: u16 = 1 << 3;
pub const BTN_SPRINT: u16 = 1 << 4;
pub const BTN_CROUCH: u16 = 1 << 5;
/// Aiming down the sights: slower, no sprinting, no hip spread.
pub const BTN_ZOOM: u16 = 1 << 6;
/// Reloads the weapon in hand, if its clip isn't full and it has spare rounds.
pub const BTN_RELOAD: u16 = 1 << 7;
/// Throws a grenade, if the player has one.
pub const BTN_THROW: u16 = 1 << 8;

pub const FLAG_ALIVE: u8 = 1 << 0;
/// The player has their second weapon slot in hand.
pub const FLAG_SECOND_SLOT: u8 = 1 << 1;
pub const FLAG_SPRINTING: u8 = 1 << 2;
pub const FLAG_CROUCHED: u8 = 1 << 3;
/// The round is counting down: the player can look around but not move,
/// shoot or interact.
pub const FLAG_FROZEN: u8 = 1 << 4;
pub const FLAG_ZOOMED: u8 = 1 << 5;
const NO_PLAYER: u8 = 0xff;
const NO_WEAPON: u8 = 0;
const NO_VEHICLE: u8 = 0xff;

/// The weapons, by wire ID. 0 on the wire means no weapon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Weapon {
    Pistol = 1,
    Rifle = 2,
    Sniper = 3,
    Rocket = 4,
    /// Thrown with its own button rather than held in a slot.
    Grenade = 5,
    Shotgun = 6,
}

pub struct WeaponStats {
    /// Used in map files, server options and the client's HUD.
    pub name: &'static str,
    pub damage: u16,
    pub headshot_damage: u16,
    /// Fires every time it can while fire is held. Otherwise each shot needs
    /// a new press.
    pub automatic: bool,
    /// Simulated inputs after a shot before this weapon can fire again.
    pub fire_interval: u8,
    /// Fires a rocket instead of a hitscan shot. It does `damage` to what it
    /// hits and to anything at the heart of its blast: enough to destroy a
    /// car, and to kill a player 2.8 m from the blast.
    pub rocket: bool,
    /// Radians each shot of a burst climbs above the last, up to SPRAY_SHOTS
    /// shots. The first shot goes where the player aims.
    pub spray: f32,
    /// Metres a hitscan shot reaches. Rockets fly until they hit something.
    pub range: f32,
    /// Radians a shot fired from the hip (not zoomed) can stray from the aim
    /// (see sim::hip_spread).
    pub hip_spread: f32,
    /// Rounds a full clip holds; each shot takes one.
    pub clip: u8,
    /// The most spare rounds a player carries for it, outside the clip. For
    /// the grenade, the most grenades.
    pub spare: u8,
    /// Simulated inputs a reload takes, after which the clip is filled from
    /// the spare rounds.
    pub reload: u8,
    /// Hitscan shots each round fires at once, spread round the aim (see
    /// sim::pellet_offset). Each does `damage` or `headshot_damage`.
    pub pellets: u8,
    /// Radians the outer pellets go from the middle one, zoomed or not.
    pub pellet_spread: f32,
}

const WEAPON_STATS: [WeaponStats; 6] = [
    WeaponStats { name: "pistol", damage: 50, headshot_damage: 100, automatic: false, fire_interval: 17, rocket: false, spray: 0.0, range: 100.0, hip_spread: 0.025, clip: 12, spare: 48, reload: 96, pellets: 1, pellet_spread: 0.0 },
    WeaponStats { name: "rifle", damage: 20, headshot_damage: 40, automatic: true, fire_interval: 7, rocket: false, spray: 0.004, range: 150.0, hip_spread: 0.035, clip: 30, spare: 120, reload: 128, pellets: 1, pellet_spread: 0.0 },
    WeaponStats { name: "sniper", damage: 100, headshot_damage: 200, automatic: false, fire_interval: 128, rocket: false, spray: 0.0, range: 300.0, hip_spread: 0.1, clip: 5, spare: 20, reload: 192, pellets: 1, pellet_spread: 0.0 },
    WeaponStats { name: "rocket", damage: 500, headshot_damage: 500, automatic: true, fire_interval: 96, rocket: true, spray: 0.0, range: 100.0, hip_spread: 0.03, clip: 1, spare: 4, reload: 96, pellets: 1, pellet_spread: 0.0 },
    WeaponStats { name: "grenade", damage: 200, headshot_damage: 200, automatic: false, fire_interval: 0, rocket: false, spray: 0.0, range: 0.0, hip_spread: 0.0, clip: 0, spare: 3, reload: 0, pellets: 1, pellet_spread: 0.0 },
    WeaponStats { name: "shotgun", damage: 12, headshot_damage: 24, automatic: false, fire_interval: 40, rocket: false, spray: 0.0, range: 40.0, hip_spread: 0.02, clip: 6, spare: 24, reload: 160, pellets: 9, pellet_spread: 0.06 },
];

impl Weapon {
    pub const ALL: [Weapon; 6] =
        [Weapon::Pistol, Weapon::Rifle, Weapon::Sniper, Weapon::Rocket, Weapon::Grenade, Weapon::Shotgun];
    /// The weapons that go in a slot: all but the grenade.
    pub const GUNS: [Weapon; 5] = [Weapon::Pistol, Weapon::Rifle, Weapon::Sniper, Weapon::Rocket, Weapon::Shotgun];

    pub fn stats(self) -> &'static WeaponStats {
        &WEAPON_STATS[self as usize - 1]
    }

    pub fn name(self) -> &'static str {
        self.stats().name
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.name() == name)
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|&w| w as u8 == v)
    }

    /// Thrown, not held: never in a slot, and spawners only top it up.
    pub fn thrown(self) -> bool {
        self == Weapon::Grenade
    }
}

/// A box in a vehicle's own frame, which has its origin at the centre of
/// mass, x to the right, y up and -z forward.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalBox {
    pub centre: [f32; 3],
    pub half: [f32; 3],
}

/// The kinds of vehicle, by wire ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum VehicleKind {
    Car = 1,
    Tank = 2,
    Plane = 3,
}

pub struct VehicleStats {
    /// Used in map files and the client's HUD.
    pub name: &'static str,
    pub health: u16,
    /// The vehicle's shape. Shots, roadkills and getting in go by all of
    /// them; the map collides with their surfaces.
    pub boxes: &'static [LocalBox],
    /// Wheel centres at rest, and their radius. Only drawn.
    pub wheels: &'static [[f32; 3]],
    pub wheel_radius: f32,
    /// How high the centre of mass sits above the ground at rest. A vehicle
    /// spawns this far above its spawner.
    pub ride_height: f32,
    /// What the driver fires, if anything.
    pub gun: Option<VehicleGun>,
}

/// A vehicle's gun, fired by its driver holding fire.
pub struct VehicleGun {
    /// What each shot is: its damage, whether it's a rocket, and how
    /// clients draw it.
    pub weapon: Weapon,
    /// Server ticks from one shot to the next. Vehicles aren't predicted, so
    /// this counts ticks rather than inputs.
    pub fire_interval: u32,
    /// How fast its rockets fly (m/s). Guns that fire shots don't use it.
    pub rocket_speed: f32,
    /// Where shots leave from, one from each per shot, in the turret's frame
    /// if there is one and otherwise the vehicle's. Each fires along that
    /// frame's -Z.
    pub muzzles: &'static [[f32; 3]],
    pub turret: Option<Turret>,
}

/// A gun that turns to where the driver looks: about the vehicle's Y
/// through `pivot` (in the vehicle's frame), any way round, then up or down
/// within `pitch` (radians, positive up).
pub struct Turret {
    pub pivot: [f32; 3],
    pub pitch: [f32; 2],
}

const CAR_BOXES: [LocalBox; 2] = [
    // Body, then the cabin on top of it, set back a little.
    LocalBox { centre: [0.0, 0.0, 0.0], half: [1.0, 0.45, 2.1] },
    LocalBox { centre: [0.0, 0.725, 0.2], half: [0.85, 0.275, 1.1] },
];

const TANK_BOXES: [LocalBox; 2] = [
    // Hull, tracks included, then the turret: square, so it covers the
    // round turret drawn on it whichever way that turns.
    LocalBox { centre: [0.0, 0.0, 0.0], half: [1.6, 0.5, 3.0] },
    LocalBox { centre: [0.0, 0.8, 0.3], half: [1.0, 0.3, 1.0] },
];

const PLANE_BOXES: [LocalBox; 4] = [
    // Fuselage, wings, tailplane, fin.
    LocalBox { centre: [0.0, 0.0, 0.0], half: [0.6, 0.6, 3.5] },
    LocalBox { centre: [0.0, 0.0, -0.3], half: [5.0, 0.08, 0.9] },
    LocalBox { centre: [0.0, 0.2, 3.0], half: [1.8, 0.06, 0.45] },
    LocalBox { centre: [0.0, 1.0, 3.0], half: [0.06, 0.45, 0.45] },
];

const VEHICLE_STATS: [VehicleStats; 3] = [
    VehicleStats {
        name: "car",
        health: 500,
        boxes: &CAR_BOXES,
        wheels: &[[-0.85, -0.4, -1.35], [0.85, -0.4, -1.35], [-0.85, -0.4, 1.35], [0.85, -0.4, 1.35]],
        wheel_radius: 0.35,
        ride_height: 0.75,
        gun: None,
    },
    VehicleStats {
        name: "tank",
        health: 1500,
        boxes: &TANK_BOXES,
        wheels: &[
            [-1.3, -0.55, -2.2], [1.3, -0.55, -2.2], [-1.3, -0.55, -1.1], [1.3, -0.55, -1.1], [-1.3, -0.55, 0.0],
            [1.3, -0.55, 0.0], [-1.3, -0.55, 1.1], [1.3, -0.55, 1.1], [-1.3, -0.55, 2.2], [1.3, -0.55, 2.2],
        ],
        wheel_radius: 0.35,
        ride_height: 0.9,
        gun: Some(VehicleGun {
            weapon: Weapon::Rocket,
            fire_interval: 192,
            rocket_speed: ROCKET_SPEED * 2.0,
            muzzles: &[[0.0, 0.2, -3.6]],
            // Tipped down any further, the barrel would go through the hull.
            turret: Some(Turret { pivot: [0.0, 0.8, 0.3], pitch: [-0.1, 0.5] }),
        }),
    },
    VehicleStats {
        name: "plane",
        health: 300,
        boxes: &PLANE_BOXES,
        // Nose wheel, then the main wheels under the wings.
        wheels: &[[0.0, -0.9, -2.5], [-1.2, -0.9, 0.5], [1.2, -0.9, 0.5]],
        wheel_radius: 0.3,
        ride_height: 1.2,
        gun: Some(VehicleGun {
            weapon: Weapon::Rifle,
            fire_interval: 6,
            rocket_speed: 0.0,
            // One on each wing, just ahead of it.
            muzzles: &[[-2.5, 0.0, -1.3], [2.5, 0.0, -1.3]],
            turret: None,
        }),
    },
];

impl VehicleKind {
    pub const ALL: [VehicleKind; 3] = [VehicleKind::Car, VehicleKind::Tank, VehicleKind::Plane];

    pub fn stats(self) -> &'static VehicleStats {
        &VEHICLE_STATS[self as usize - 1]
    }

    pub fn name(self) -> &'static str {
        self.stats().name
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|&k| k as u8 == v)
    }
}

/// What killed a player, in `Killed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum KillCause {
    /// The killer's last hit on them; `ShotFired` said with what.
    Shot = 0,
    /// Run over by a vehicle the killer was driving, or drove last.
    Roadkill = 1,
    /// In a vehicle that blew up. The killer destroyed it.
    Explosion = 2,
    /// Hit by the killer's rocket, or caught in its blast.
    Rocket = 3,
    /// Caught in the blast of a barrel the killer set off.
    Barrel = 4,
    /// Caught in the blast of the killer's grenade.
    Grenade = 5,
}

impl KillCause {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::Shot,
            1 => Self::Roadkill,
            2 => Self::Explosion,
            3 => Self::Rocket,
            4 => Self::Barrel,
            5 => Self::Grenade,
            _ => return None,
        })
    }
}

/// `Hello` flags.
const HELLO_BOT: u8 = 1 << 0;
const HELLO_SPECTATOR: u8 = 1 << 1;

/// Colours are 0x00RRGGBB. In `Hello`, NO_COLOUR means "no choice": use the
/// colour saved for this name, or a default.
pub const NO_COLOUR: u32 = 0xffff_ffff;
/// Defaults by player ID for players with no colour of their own.
pub const DEFAULT_COLOURS: [u32; MAX_PLAYERS] = [
    0xe6194b, 0x3cb44b, 0xffe119, 0x4363d8, 0xf58231, 0x911eb4, 0x42d4f4, 0xf032e6, 0xbfef45, 0xfabed4, 0x469990,
    0xdcbeff, 0x9a6324, 0xfffac8, 0x800000, 0xaaffc3, 0x808000, 0xffd8b1, 0x000075, 0xa9a9a9, 0x2f4f4f, 0xff7f50,
    0x7fffd4, 0xda70d6, 0x8b4513, 0x00ced1, 0xadff2f, 0xc71585, 0x1e90ff, 0xffa07a, 0x6b8e23, 0xf0e68c,
];

/// Teams by ID: the name maps use for their spawns, and the colour every
/// player on the team is drawn in.
pub const TEAMS: [(&str, u32); 2] = [("red", 0xe6194b), ("blue", 0x4363d8)];
const NO_TEAM: u8 = 0xff;

/// The team called `name` in a map, if there is one.
pub fn team_from_name(name: &str) -> Option<u8> {
    TEAMS.iter().position(|&(n, _)| n == name).map(|t| t as u8)
}

pub const PHASE_PLAYING: u8 = 1;
pub const PHASE_INTERMISSION: u8 = 2;
pub const PHASE_COUNTDOWN: u8 = 3;
pub const MAX_CLIENT_PACKET: usize = 256;

pub const CH_UNRELIABLE: u8 = 0;
pub const CH_RELIABLE: u8 = 1;
pub const CHANNEL_COUNT: usize = 2;

const ID_HELLO: u8 = 0x01;
const ID_WELCOME: u8 = 0x02;
const ID_REJECT: u8 = 0x03;
const ID_PLAYER_JOINED: u8 = 0x04;
const ID_PLAYER_LEFT: u8 = 0x05;
const ID_SHOT_FIRED: u8 = 0x06;
const ID_KILLED: u8 = 0x07;
const ID_MAP_DATA: u8 = 0x08;
const ID_SPAWNED: u8 = 0x09;
const ID_SCOREBOARD: u8 = 0x0a;
const ID_MATCH_STATE: u8 = 0x0b;
const ID_PLAYER_COLOUR: u8 = 0x0c;
const ID_PICKUPS: u8 = 0x0d;
const ID_VEHICLE_DESTROYED: u8 = 0x0e;
const ID_ROCKET_FIRED: u8 = 0x0f;
const ID_INPUT: u8 = 0x10;
const ID_ROCKET_EXPLODED: u8 = 0x11;
const ID_BOT_SKILL: u8 = 0x12;
const ID_BARREL_EXPLODED: u8 = 0x13;
const ID_OBJECTIVE: u8 = 0x14;
const ID_GRENADE_EXPLODED: u8 = 0x15;
const ID_RENAME: u8 = 0x16;
const ID_PLAYER_RENAMED: u8 = 0x17;
const ID_RENAME_REFUSED: u8 = 0x18;
const ID_SNAPSHOT: u8 = 0x20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RejectReason {
    VersionMismatch = 1,
    ServerFull = 2,
    BadName = 3,
    ProtocolError = 4,
    /// Someone in the game already has this name (case-insensitively).
    NameTaken = 5,
    Kicked = 6,
    /// A player with the same ID is already in the game.
    IdTaken = 7,
}

impl RejectReason {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            1 => Self::VersionMismatch,
            2 => Self::ServerFull,
            3 => Self::BadName,
            4 => Self::ProtocolError,
            5 => Self::NameTaken,
            6 => Self::Kicked,
            7 => Self::IdTaken,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Input {
    pub seq: u32,
    pub move_x: f32,
    pub move_y: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub buttons: u16,
    /// The server tick the client was showing other players at when it
    /// made this input, for lag compensation. 0 means "now".
    pub view_tick: u32,
    /// Fraction of a tick past `view_tick`, in 1/256ths.
    pub view_frac: u8,
}

impl Input {
    /// `view_tick` plus its fraction, or None for "now".
    pub fn view_time(&self) -> Option<f64> {
        (self.view_tick != 0).then(|| self.view_tick as f64 + self.view_frac as f64 / 256.0)
    }
}

/// A person's ID, a UUID their client makes once and keeps in its settings.
/// It's who they are in the database, so they can change their name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlayerUuid(pub [u8; 16]);

impl std::fmt::Display for PlayerUuid {
    /// Lowercase and hyphenated, the way the database keeps it.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for (i, b) in self.0.iter().enumerate() {
            if matches!(i, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClientMsg {
    /// `colour` is None for "no choice" (NO_COLOUR on the wire). `bot` is
    /// set by bots, whose names must end with BOT_SUFFIX. `spectator` watches
    /// without playing. `id` is None (all zeros on the wire) from bots and
    /// spectators; a person must send one.
    Hello { version: u16, name: String, colour: Option<u32>, bot: bool, spectator: bool, id: Option<PlayerUuid> },
    Input(Input),
    /// A person in the game asks to go by `name` from now on.
    Rename { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityState {
    pub player_id: u8,
    pub pos: [f32; 3],
    pub vel_y: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub health: u8,
    pub alive: bool,
    /// As their last simulated input left them.
    pub sprinting: bool,
    pub crouched: bool,
    pub zoomed: bool,
    pub frozen: bool,
    /// What's in the player's two weapon slots, and which one is in hand.
    pub weapons: [Option<Weapon>; 2],
    pub active_slot: u8,
    /// Per slot, simulated inputs until that weapon can fire again.
    pub cooldowns: [u8; 2],
    /// Shots fired since fire was last let go (see WeaponStats::spray).
    pub spray: u8,
    /// Per slot, rounds in the clip and spare rounds.
    pub clip: [u8; 2],
    pub spare: [u8; 2],
    /// Simulated inputs until the weapon in hand finishes reloading; 0 when
    /// it isn't.
    pub reload: u8,
    /// Grenades they carry.
    pub grenades: u8,
    /// The vehicle they're in, and their seat in it: 0 drives.
    pub vehicle: Option<u8>,
    pub seat: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VehicleState {
    /// The vehicle spawner's index in the map.
    pub id: u8,
    pub kind: VehicleKind,
    /// Centre of mass.
    pub pos: [f32; 3],
    /// Orientation as a unit quaternion (x, y, z, w).
    pub rot: [f32; 4],
    pub health: u16,
    pub colour: u32,
    /// The turret's yaw (positive left) and pitch (positive up) in the
    /// vehicle's frame, radians. Both 0 for vehicles without one.
    pub aim: [f32; 2],
}

/// A grenade on its way, in snapshots. IDs count up from 0 and wrap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrenadeState {
    pub id: u16,
    pub pos: [f32; 3],
}

/// A capture-the-flag flag, in snapshots: who carries it, if anyone, and
/// whether it's at its base. `pos` is where it is, on the ground or on its
/// carrier's position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlagState {
    pub carrier: Option<u8>,
    pub home: bool,
    pub pos: [f32; 3],
}

/// A conquest point, in snapshots: the team holding it, the team taking it
/// (from its holder or from nobody) and how far along, 0..=255 of
/// CAPTURE_TICKS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointState {
    pub owner: Option<u8>,
    pub capturer: Option<u8>,
    pub progress: u8,
}

/// What the game mode's objectives look like now. Empty outside the modes
/// that have them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Objectives {
    /// Turkey hunt's turkey.
    pub turkey: Option<u8>,
    /// Capture the flag's flags, in map order.
    pub flags: Vec<FlagState>,
    /// Conquest's points, in map order.
    pub points: Vec<PointState>,
}

/// Something that happened to an objective, for the kill feed. Flags and
/// points are by their index in the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectiveEvent {
    FlagTaken { player: u8, flag: u8 },
    /// Its carrier died, left or got into a vehicle.
    FlagDropped { player: u8, flag: u8 },
    /// A teammate touched it where it lay, or (None) it lay there too long.
    FlagReturned { player: Option<u8>, flag: u8 },
    /// `player` brought flag `flag` to their base.
    FlagCaptured { player: u8, flag: u8 },
    PointCaptured { team: u8, point: u8 },
    /// Someone is the new turkey, or nobody is.
    Turkey { player: Option<u8> },
}

const OBJ_FLAG_TAKEN: u8 = 0;
const OBJ_FLAG_DROPPED: u8 = 1;
const OBJ_FLAG_RETURNED: u8 = 2;
const OBJ_FLAG_CAPTURED: u8 = 3;
const OBJ_POINT_CAPTURED: u8 = 4;
const OBJ_TURKEY: u8 = 5;
const NO_INDEX: u8 = 0xff;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoreEntry {
    pub player_id: u8,
    pub score: i16,
    pub kills: u16,
    pub deaths: u16,
    /// Rounded rating for the current mode, or 0 while it's being looked up
    /// or when the server runs without a database.
    pub rating: u16,
    /// Their team in a team mode.
    pub team: Option<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerMsg {
    /// `player_id` is None for a spectator (NO_PLAYER on the wire).
    Welcome { player_id: Option<u8>, tick_rate: u16, server_tick: u32 },
    Reject(RejectReason),
    PlayerJoined { player_id: u8, name: String, colour: u32 },
    /// A player's colour changed, e.g. once the server has looked up the
    /// colour saved for their name.
    PlayerColour { player_id: u8, colour: u32 },
    /// A player changed their name.
    PlayerRenamed { player_id: u8, name: String },
    /// Only to the player who asked: why their `Rename` didn't happen,
    /// `BadName` or `NameTaken`.
    RenameRefused(RejectReason),
    PlayerLeft { player_id: u8 },
    /// `vehicle` is the vehicle the shot hit, if it hit one rather than a
    /// player or the map.
    ShotFired {
        shooter: u8,
        origin: [f32; 3],
        end: [f32; 3],
        hit: Option<u8>,
        headshot: bool,
        weapon: Weapon,
        vehicle: Option<u8>,
    },
    Killed { killer: u8, victim: u8, cause: KillCause },
    MapData { name: String, mode: String, hash: u32, source: String },
    Spawned { player_id: u8, pos: [f32; 3], yaw: f32 },
    /// Every player's row, then each team's score, by team ID (none outside
    /// team modes).
    Scoreboard { rows: Vec<ScoreEntry>, teams: Vec<i16> },
    /// `winner` is the player who won the round, `winning_team` the team.
    /// Both are None while playing or after a draw.
    MatchState { phase: u8, ends_at_tick: u32, score_limit: i16, winner: Option<u8>, winning_team: Option<u8> },
    /// What each of the map's weapon spawners holds now, in map order. None
    /// while it waits to refill, or if this game doesn't use its weapon. Then
    /// whether each of its health packs is there, and each of its barrels,
    /// also in map order.
    Pickups { weapons: Vec<Option<Weapon>>, health: Vec<bool>, barrels: Vec<bool> },
    /// A vehicle blew up at `pos`. It's gone from snapshots until it respawns.
    VehicleDestroyed { vehicle: u8, pos: [f32; 3] },
    /// A rocket left `origin` on server tick `tick`, flying along the unit
    /// vector `dir` at `speed` (m/s; ROCKET_SPEED from the launcher), so at
    /// tick t it's at origin + dir * speed * (t - tick) / TICK_RATE.
    RocketFired { rocket: u16, shooter: u8, tick: u32, origin: [f32; 3], dir: [f32; 3], speed: f32 },
    /// A rocket blew up at `pos`. `hit` is true if the blast reached a
    /// player other than whoever fired it. Every rocket ends with one.
    RocketExploded { rocket: u16, pos: [f32; 3], hit: bool },
    /// The map's barrel `barrel` blew up, its blast at `pos`, the middle of
    /// the barrel. It's gone until it comes back in `Pickups`.
    BarrelExploded { barrel: u8, pos: [f32; 3] },
    /// A grenade blew up at `pos`. `hit` is true if the blast reached a
    /// player other than whoever threw it. Every grenade ends with one.
    GrenadeExploded { grenade: u16, pos: [f32; 3], hit: bool },
    Snapshot {
        tick: u32,
        last_input_seq: u32,
        entities: Vec<EntityState>,
        vehicles: Vec<VehicleState>,
        objectives: Objectives,
        grenades: Vec<GrenadeState>,
    },
    Objective(ObjectiveEvent),
    /// Only to bots: how well to play, 0..=MAX_BOT_SKILL. Comes after
    /// `Welcome` and again at the start of every round.
    BotSkill { skill: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeError;

struct Reader<'a> {
    buf: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if self.buf.len() < n {
            return Err(DecodeError);
        }
        let (head, tail) = self.buf.split_at(n);
        self.buf = tail;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, DecodeError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn i16(&mut self) -> Result<i16, DecodeError> {
        Ok(self.u16()? as i16)
    }

    fn player(&mut self) -> Result<Option<u8>, DecodeError> {
        Ok(Some(self.u8()?).filter(|&p| p != NO_PLAYER))
    }

    fn team(&mut self) -> Result<Option<u8>, DecodeError> {
        match self.u8()? {
            NO_TEAM => Ok(None),
            t if (t as usize) < TEAMS.len() => Ok(Some(t)),
            _ => Err(DecodeError),
        }
    }

    fn weapon(&mut self) -> Result<Option<Weapon>, DecodeError> {
        match self.u8()? {
            NO_WEAPON => Ok(None),
            v => Weapon::from_u8(v).map(Some).ok_or(DecodeError),
        }
    }

    fn vehicle(&mut self) -> Result<Option<u8>, DecodeError> {
        Ok(Some(self.u8()?).filter(|&v| v != NO_VEHICLE))
    }

    /// A u8 that must be 0 or 1.
    fn flag(&mut self) -> Result<bool, DecodeError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(DecodeError),
        }
    }

    /// u32 byte length, then UTF-8.
    fn long_str(&mut self) -> Result<String, DecodeError> {
        let len = self.u32()? as usize;
        String::from_utf8(self.take(len)?.to_vec()).map_err(|_| DecodeError)
    }

    /// Rejects NaN and infinities so they never reach the sim.
    fn f32(&mut self) -> Result<f32, DecodeError> {
        let v = f32::from_le_bytes(self.take(4)?.try_into().unwrap());
        if v.is_finite() { Ok(v) } else { Err(DecodeError) }
    }

    fn vec3(&mut self) -> Result<[f32; 3], DecodeError> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }

    fn str(&mut self) -> Result<String, DecodeError> {
        let len = self.u8()? as usize;
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| DecodeError)
    }

    /// Trailing bytes mean the sender and receiver disagree on the layout.
    fn finish(self) -> Result<(), DecodeError> {
        if self.buf.is_empty() { Ok(()) } else { Err(DecodeError) }
    }
}

#[derive(Default)]
struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn i16(&mut self, v: i16) {
        self.u16(v as u16);
    }

    fn weapon(&mut self, v: Option<Weapon>) {
        self.u8(v.map_or(NO_WEAPON, |w| w as u8));
    }

    fn long_str(&mut self, v: &str) {
        self.u32(u32::try_from(v.len()).expect("str over 4 GiB"));
        self.buf.extend_from_slice(v.as_bytes());
    }

    fn vec3(&mut self, v: [f32; 3]) {
        v.iter().for_each(|&c| self.f32(c));
    }

    /// Panics on strings over 255 bytes; callers validate lengths first.
    fn str(&mut self, v: &str) {
        self.u8(u8::try_from(v.len()).expect("str over 255 bytes"));
        self.buf.extend_from_slice(v.as_bytes());
    }
}

impl ClientMsg {
    pub fn decode(buf: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader { buf };
        let msg = match r.u8()? {
            ID_HELLO => {
                let (version, name, colour, flags) = (r.u16()?, r.str()?, r.u32()?, r.u8()?);
                let colour = (colour <= 0xff_ffff).then_some(colour);
                let (bot, spectator) = (flags & HELLO_BOT != 0, flags & HELLO_SPECTATOR != 0);
                let id: [u8; 16] = r.take(16)?.try_into().unwrap();
                let id = (id != [0; 16]).then_some(PlayerUuid(id));
                ClientMsg::Hello { version, name, colour, bot, spectator, id }
            }
            ID_INPUT => ClientMsg::Input(Input {
                seq: r.u32()?,
                move_x: r.f32()?,
                move_y: r.f32()?,
                yaw: r.f32()?,
                pitch: r.f32()?,
                buttons: r.u16()?,
                view_tick: r.u32()?,
                view_frac: r.u8()?,
            }),
            ID_RENAME => ClientMsg::Rename { name: r.str()? },
            _ => return Err(DecodeError),
        };
        r.finish()?;
        Ok(msg)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        match self {
            ClientMsg::Hello { version, name, colour, bot, spectator, id } => {
                w.u8(ID_HELLO);
                w.u16(*version);
                w.str(name);
                w.u32(colour.unwrap_or(NO_COLOUR));
                w.u8(flag(*bot, HELLO_BOT) | flag(*spectator, HELLO_SPECTATOR));
                w.buf.extend_from_slice(&id.map_or([0; 16], |id| id.0));
            }
            ClientMsg::Input(i) => {
                w.u8(ID_INPUT);
                w.u32(i.seq);
                w.f32(i.move_x);
                w.f32(i.move_y);
                w.f32(i.yaw);
                w.f32(i.pitch);
                w.u16(i.buttons);
                w.u32(i.view_tick);
                w.u8(i.view_frac);
            }
            ClientMsg::Rename { name } => {
                w.u8(ID_RENAME);
                w.str(name);
            }
        }
        w.buf
    }
}

impl ServerMsg {
    pub fn channel(&self) -> u8 {
        match self {
            ServerMsg::Snapshot { .. } => CH_UNRELIABLE,
            _ => CH_RELIABLE,
        }
    }

    pub fn decode(buf: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader { buf };
        let msg = match r.u8()? {
            ID_WELCOME => ServerMsg::Welcome {
                player_id: r.player()?,
                tick_rate: r.u16()?,
                server_tick: r.u32()?,
            },
            ID_REJECT => ServerMsg::Reject(RejectReason::from_u8(r.u8()?).ok_or(DecodeError)?),
            ID_PLAYER_JOINED => ServerMsg::PlayerJoined { player_id: r.u8()?, name: r.str()?, colour: r.u32()? },
            ID_PLAYER_COLOUR => ServerMsg::PlayerColour { player_id: r.u8()?, colour: r.u32()? },
            ID_PLAYER_RENAMED => ServerMsg::PlayerRenamed { player_id: r.u8()?, name: r.str()? },
            ID_RENAME_REFUSED => ServerMsg::RenameRefused(RejectReason::from_u8(r.u8()?).ok_or(DecodeError)?),
            ID_PLAYER_LEFT => ServerMsg::PlayerLeft { player_id: r.u8()? },
            ID_SHOT_FIRED => ServerMsg::ShotFired {
                shooter: r.u8()?,
                origin: r.vec3()?,
                end: r.vec3()?,
                hit: r.player()?,
                headshot: r.u8()? != 0,
                weapon: r.weapon()?.ok_or(DecodeError)?,
                vehicle: r.vehicle()?,
            },
            ID_KILLED => ServerMsg::Killed {
                killer: r.u8()?,
                victim: r.u8()?,
                cause: KillCause::from_u8(r.u8()?).ok_or(DecodeError)?,
            },
            ID_VEHICLE_DESTROYED => ServerMsg::VehicleDestroyed { vehicle: r.u8()?, pos: r.vec3()? },
            ID_ROCKET_FIRED => ServerMsg::RocketFired {
                rocket: r.u16()?,
                shooter: r.u8()?,
                tick: r.u32()?,
                origin: r.vec3()?,
                dir: r.vec3()?,
                speed: r.f32()?,
            },
            ID_ROCKET_EXPLODED => ServerMsg::RocketExploded { rocket: r.u16()?, pos: r.vec3()?, hit: r.u8()? != 0 },
            ID_BARREL_EXPLODED => ServerMsg::BarrelExploded { barrel: r.u8()?, pos: r.vec3()? },
            ID_GRENADE_EXPLODED => ServerMsg::GrenadeExploded { grenade: r.u16()?, pos: r.vec3()?, hit: r.u8()? != 0 },
            ID_BOT_SKILL => ServerMsg::BotSkill { skill: r.u8()? },
            ID_OBJECTIVE => {
                let (kind, who, index) = (r.u8()?, r.player()?, r.u8()?);
                let need = |v: Option<u8>| v.ok_or(DecodeError);
                ServerMsg::Objective(match kind {
                    OBJ_FLAG_TAKEN => ObjectiveEvent::FlagTaken { player: need(who)?, flag: index },
                    OBJ_FLAG_DROPPED => ObjectiveEvent::FlagDropped { player: need(who)?, flag: index },
                    OBJ_FLAG_RETURNED => ObjectiveEvent::FlagReturned { player: who, flag: index },
                    OBJ_FLAG_CAPTURED => ObjectiveEvent::FlagCaptured { player: need(who)?, flag: index },
                    OBJ_POINT_CAPTURED => match who {
                        Some(team) if (team as usize) < TEAMS.len() => ObjectiveEvent::PointCaptured { team, point: index },
                        _ => return Err(DecodeError),
                    },
                    OBJ_TURKEY if index == NO_INDEX => ObjectiveEvent::Turkey { player: who },
                    _ => return Err(DecodeError),
                })
            }
            ID_MAP_DATA => ServerMsg::MapData { name: r.str()?, mode: r.str()?, hash: r.u32()?, source: r.long_str()? },
            ID_SPAWNED => ServerMsg::Spawned { player_id: r.u8()?, pos: r.vec3()?, yaw: r.f32()? },
            ID_SCOREBOARD => {
                let count = r.u8()?;
                let mut rows = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    rows.push(ScoreEntry {
                        player_id: r.u8()?,
                        score: r.i16()?,
                        kills: r.u16()?,
                        deaths: r.u16()?,
                        rating: r.u16()?,
                        team: r.team()?,
                    });
                }
                let count = r.u8()?;
                if count as usize > TEAMS.len() {
                    return Err(DecodeError);
                }
                let teams = (0..count).map(|_| r.i16()).collect::<Result<_, _>>()?;
                ServerMsg::Scoreboard { rows, teams }
            }
            ID_MATCH_STATE => ServerMsg::MatchState {
                phase: r.u8()?,
                ends_at_tick: r.u32()?,
                score_limit: r.i16()?,
                winner: r.player()?,
                winning_team: r.team()?,
            },
            ID_PICKUPS => {
                let count = r.u8()?;
                let weapons = (0..count).map(|_| r.weapon()).collect::<Result<_, _>>()?;
                let count = r.u8()?;
                let health = (0..count).map(|_| r.flag()).collect::<Result<_, _>>()?;
                let count = r.u8()?;
                let barrels = (0..count).map(|_| r.flag()).collect::<Result<_, _>>()?;
                ServerMsg::Pickups { weapons, health, barrels }
            }
            ID_SNAPSHOT => {
                let tick = r.u32()?;
                let last_input_seq = r.u32()?;
                let count = r.u8()?;
                let mut entities = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    let (player_id, pos, vel_y, yaw, pitch, health, flags) =
                        (r.u8()?, r.vec3()?, r.f32()?, r.f32()?, r.f32()?, r.u8()?, r.u8()?);
                    entities.push(EntityState {
                        player_id,
                        pos,
                        vel_y,
                        yaw,
                        pitch,
                        health,
                        alive: flags & FLAG_ALIVE != 0,
                        sprinting: flags & FLAG_SPRINTING != 0,
                        crouched: flags & FLAG_CROUCHED != 0,
                        zoomed: flags & FLAG_ZOOMED != 0,
                        frozen: flags & FLAG_FROZEN != 0,
                        weapons: [r.weapon()?, r.weapon()?],
                        active_slot: (flags & FLAG_SECOND_SLOT != 0) as u8,
                        cooldowns: [r.u8()?, r.u8()?],
                        spray: r.u8()?,
                        clip: [r.u8()?, r.u8()?],
                        spare: [r.u8()?, r.u8()?],
                        reload: r.u8()?,
                        grenades: r.u8()?,
                        vehicle: r.vehicle()?,
                        seat: r.u8()?,
                    });
                }
                let count = r.u8()?;
                let mut vehicles = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    vehicles.push(VehicleState {
                        id: r.u8()?,
                        kind: VehicleKind::from_u8(r.u8()?).ok_or(DecodeError)?,
                        pos: r.vec3()?,
                        rot: [r.f32()?, r.f32()?, r.f32()?, r.f32()?],
                        health: r.u16()?,
                        colour: r.u32()?,
                        aim: [r.f32()?, r.f32()?],
                    });
                }
                let turkey = r.player()?;
                let count = r.u8()?;
                let mut flags = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    flags.push(FlagState { carrier: r.player()?, home: r.flag()?, pos: r.vec3()? });
                }
                let count = r.u8()?;
                let mut points = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    points.push(PointState { owner: r.team()?, capturer: r.team()?, progress: r.u8()? });
                }
                let objectives = Objectives { turkey, flags, points };
                let count = r.u8()?;
                let grenades = (0..count).map(|_| Ok(GrenadeState { id: r.u16()?, pos: r.vec3()? })).collect::<Result<_, _>>()?;
                ServerMsg::Snapshot { tick, last_input_seq, entities, vehicles, objectives, grenades }
            }
            _ => return Err(DecodeError),
        };
        r.finish()?;
        Ok(msg)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        match self {
            ServerMsg::Welcome { player_id, tick_rate, server_tick } => {
                w.u8(ID_WELCOME);
                w.u8(player_id.unwrap_or(NO_PLAYER));
                w.u16(*tick_rate);
                w.u32(*server_tick);
            }
            ServerMsg::Reject(reason) => {
                w.u8(ID_REJECT);
                w.u8(*reason as u8);
            }
            ServerMsg::PlayerJoined { player_id, name, colour } => {
                w.u8(ID_PLAYER_JOINED);
                w.u8(*player_id);
                w.str(name);
                w.u32(*colour);
            }
            ServerMsg::PlayerColour { player_id, colour } => {
                w.u8(ID_PLAYER_COLOUR);
                w.u8(*player_id);
                w.u32(*colour);
            }
            ServerMsg::PlayerRenamed { player_id, name } => {
                w.u8(ID_PLAYER_RENAMED);
                w.u8(*player_id);
                w.str(name);
            }
            ServerMsg::RenameRefused(reason) => {
                w.u8(ID_RENAME_REFUSED);
                w.u8(*reason as u8);
            }
            ServerMsg::PlayerLeft { player_id } => {
                w.u8(ID_PLAYER_LEFT);
                w.u8(*player_id);
            }
            ServerMsg::ShotFired { shooter, origin, end, hit, headshot, weapon, vehicle } => {
                w.u8(ID_SHOT_FIRED);
                w.u8(*shooter);
                w.vec3(*origin);
                w.vec3(*end);
                w.u8(hit.unwrap_or(NO_PLAYER));
                w.u8(*headshot as u8);
                w.weapon(Some(*weapon));
                w.u8(vehicle.unwrap_or(NO_VEHICLE));
            }
            ServerMsg::Killed { killer, victim, cause } => {
                w.u8(ID_KILLED);
                w.u8(*killer);
                w.u8(*victim);
                w.u8(*cause as u8);
            }
            ServerMsg::VehicleDestroyed { vehicle, pos } => {
                w.u8(ID_VEHICLE_DESTROYED);
                w.u8(*vehicle);
                w.vec3(*pos);
            }
            ServerMsg::RocketFired { rocket, shooter, tick, origin, dir, speed } => {
                w.u8(ID_ROCKET_FIRED);
                w.u16(*rocket);
                w.u8(*shooter);
                w.u32(*tick);
                w.vec3(*origin);
                w.vec3(*dir);
                w.f32(*speed);
            }
            ServerMsg::RocketExploded { rocket, pos, hit } => {
                w.u8(ID_ROCKET_EXPLODED);
                w.u16(*rocket);
                w.vec3(*pos);
                w.u8(*hit as u8);
            }
            ServerMsg::BarrelExploded { barrel, pos } => {
                w.u8(ID_BARREL_EXPLODED);
                w.u8(*barrel);
                w.vec3(*pos);
            }
            ServerMsg::GrenadeExploded { grenade, pos, hit } => {
                w.u8(ID_GRENADE_EXPLODED);
                w.u16(*grenade);
                w.vec3(*pos);
                w.u8(*hit as u8);
            }
            ServerMsg::BotSkill { skill } => {
                w.u8(ID_BOT_SKILL);
                w.u8(*skill);
            }
            ServerMsg::Objective(event) => {
                let (kind, who, index) = match *event {
                    ObjectiveEvent::FlagTaken { player, flag } => (OBJ_FLAG_TAKEN, Some(player), flag),
                    ObjectiveEvent::FlagDropped { player, flag } => (OBJ_FLAG_DROPPED, Some(player), flag),
                    ObjectiveEvent::FlagReturned { player, flag } => (OBJ_FLAG_RETURNED, player, flag),
                    ObjectiveEvent::FlagCaptured { player, flag } => (OBJ_FLAG_CAPTURED, Some(player), flag),
                    ObjectiveEvent::PointCaptured { team, point } => (OBJ_POINT_CAPTURED, Some(team), point),
                    ObjectiveEvent::Turkey { player } => (OBJ_TURKEY, player, NO_INDEX),
                };
                w.u8(ID_OBJECTIVE);
                w.u8(kind);
                w.u8(who.unwrap_or(NO_PLAYER));
                w.u8(index);
            }
            ServerMsg::MapData { name, mode, hash, source } => {
                w.u8(ID_MAP_DATA);
                w.str(name);
                w.str(mode);
                w.u32(*hash);
                w.long_str(source);
            }
            ServerMsg::Spawned { player_id, pos, yaw } => {
                w.u8(ID_SPAWNED);
                w.u8(*player_id);
                w.vec3(*pos);
                w.f32(*yaw);
            }
            ServerMsg::Scoreboard { rows, teams } => {
                w.u8(ID_SCOREBOARD);
                w.u8(u8::try_from(rows.len()).expect("over 255 rows"));
                for row in rows {
                    w.u8(row.player_id);
                    w.i16(row.score);
                    w.u16(row.kills);
                    w.u16(row.deaths);
                    w.u16(row.rating);
                    w.u8(row.team.unwrap_or(NO_TEAM));
                }
                w.u8(u8::try_from(teams.len()).expect("over 255 teams"));
                teams.iter().for_each(|&score| w.i16(score));
            }
            ServerMsg::MatchState { phase, ends_at_tick, score_limit, winner, winning_team } => {
                w.u8(ID_MATCH_STATE);
                w.u8(*phase);
                w.u32(*ends_at_tick);
                w.i16(*score_limit);
                w.u8(winner.unwrap_or(NO_PLAYER));
                w.u8(winning_team.unwrap_or(NO_TEAM));
            }
            ServerMsg::Pickups { weapons, health, barrels } => {
                w.u8(ID_PICKUPS);
                w.u8(u8::try_from(weapons.len()).expect("over 255 pickups"));
                weapons.iter().for_each(|&v| w.weapon(v));
                w.u8(u8::try_from(health.len()).expect("over 255 health packs"));
                health.iter().for_each(|&there| w.u8(there.into()));
                w.u8(u8::try_from(barrels.len()).expect("over 255 barrels"));
                barrels.iter().for_each(|&there| w.u8(there.into()));
            }
            ServerMsg::Snapshot { tick, last_input_seq, entities, vehicles, objectives, grenades } => {
                w.u8(ID_SNAPSHOT);
                w.u32(*tick);
                w.u32(*last_input_seq);
                w.u8(u8::try_from(entities.len()).expect("over 255 entities"));
                for e in entities {
                    w.u8(e.player_id);
                    w.vec3(e.pos);
                    w.f32(e.vel_y);
                    w.f32(e.yaw);
                    w.f32(e.pitch);
                    w.u8(e.health);
                    w.u8(flag(e.alive, FLAG_ALIVE)
                        | flag(e.active_slot == 1, FLAG_SECOND_SLOT)
                        | flag(e.sprinting, FLAG_SPRINTING)
                        | flag(e.crouched, FLAG_CROUCHED)
                        | flag(e.frozen, FLAG_FROZEN)
                        | flag(e.zoomed, FLAG_ZOOMED));
                    e.weapons.iter().for_each(|&v| w.weapon(v));
                    e.cooldowns.iter().for_each(|&c| w.u8(c));
                    w.u8(e.spray);
                    e.clip.iter().chain(&e.spare).for_each(|&c| w.u8(c));
                    w.u8(e.reload);
                    w.u8(e.grenades);
                    w.u8(e.vehicle.unwrap_or(NO_VEHICLE));
                    w.u8(e.seat);
                }
                w.u8(u8::try_from(vehicles.len()).expect("over 255 vehicles"));
                for v in vehicles {
                    w.u8(v.id);
                    w.u8(v.kind as u8);
                    w.vec3(v.pos);
                    v.rot.iter().for_each(|&c| w.f32(c));
                    w.u16(v.health);
                    w.u32(v.colour);
                    v.aim.iter().for_each(|&a| w.f32(a));
                }
                w.u8(objectives.turkey.unwrap_or(NO_PLAYER));
                w.u8(u8::try_from(objectives.flags.len()).expect("over 255 flags"));
                for f in &objectives.flags {
                    w.u8(f.carrier.unwrap_or(NO_PLAYER));
                    w.u8(f.home.into());
                    w.vec3(f.pos);
                }
                w.u8(u8::try_from(objectives.points.len()).expect("over 255 points"));
                for p in &objectives.points {
                    w.u8(p.owner.unwrap_or(NO_TEAM));
                    w.u8(p.capturer.unwrap_or(NO_TEAM));
                    w.u8(p.progress);
                }
                w.u8(u8::try_from(grenades.len()).expect("over 255 grenades"));
                for g in grenades {
                    w.u16(g.id);
                    w.vec3(g.pos);
                }
            }
        }
        w.buf
    }
}

/// `f` if `on`, else no bits.
fn flag(on: bool, f: u8) -> u8 {
    if on { f } else { 0 }
}

/// A name is valid if it is 1..=MAX_NAME_BYTES bytes after trimming and has
/// no control characters.
pub fn valid_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed.len() == name.len()
        && name.len() <= MAX_NAME_BYTES
        && !name.chars().any(char::is_control)
}

/// True if the name ends with BOT_SUFFIX, ignoring ASCII case. Bots' names
/// must, and nobody else's may.
pub fn is_bot_name(name: &str) -> bool {
    name.len() >= BOT_SUFFIX.len()
        && name.as_bytes()[name.len() - BOT_SUFFIX.len()..].eq_ignore_ascii_case(BOT_SUFFIX.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_msgs_round_trip() {
        let msgs = [
            ClientMsg::Hello {
                version: 1,
                name: "ada".into(),
                colour: None,
                bot: false,
                spectator: false,
                id: Some(PlayerUuid([7; 16])),
            },
            ClientMsg::Hello {
                version: 1,
                name: "bob".into(),
                colour: Some(0x12ab34),
                bot: false,
                spectator: false,
                id: Some(PlayerUuid([0xab; 16])),
            },
            ClientMsg::Hello { version: 1, name: "Pip (bot)".into(), colour: Some(0x336699), bot: true, spectator: false, id: None },
            ClientMsg::Hello { version: 1, name: "eye".into(), colour: None, bot: false, spectator: true, id: None },
            ClientMsg::Rename { name: "lovelace".into() },
            ClientMsg::Input(Input {
                seq: 7,
                move_x: -1.0,
                move_y: 0.5,
                yaw: 3.0,
                pitch: -0.2,
                buttons: BTN_THROW | BTN_JUMP,
                view_tick: 90_000,
                view_frac: 128,
            }),
        ];
        for m in msgs {
            assert_eq!(ClientMsg::decode(&m.encode()), Ok(m));
        }
    }

    #[test]
    fn server_msgs_round_trip() {
        let msgs = [
            ServerMsg::Welcome { player_id: Some(3), tick_rate: 30, server_tick: 99 },
            ServerMsg::Welcome { player_id: None, tick_rate: 30, server_tick: 99 },
            ServerMsg::BotSkill { skill: 7 },
            ServerMsg::Reject(RejectReason::ServerFull),
            ServerMsg::PlayerJoined { player_id: 1, name: "bob".into(), colour: 0x4363d8 },
            ServerMsg::PlayerColour { player_id: 1, colour: 0x123456 },
            ServerMsg::PlayerRenamed { player_id: 1, name: "robert".into() },
            ServerMsg::RenameRefused(RejectReason::NameTaken),
            ServerMsg::PlayerLeft { player_id: 1 },
            ServerMsg::ShotFired {
                shooter: 1,
                origin: [0.0, 1.6, 0.0],
                end: [0.0, 1.6, -100.0],
                hit: None,
                headshot: false,
                weapon: Weapon::Pistol,
                vehicle: Some(2),
            },
            ServerMsg::ShotFired {
                shooter: 1,
                origin: [0.0, 1.6, 0.0],
                end: [0.0, 1.6, -3.0],
                hit: Some(2),
                headshot: true,
                weapon: Weapon::Sniper,
                vehicle: None,
            },
            ServerMsg::Killed { killer: 1, victim: 2, cause: KillCause::Shot },
            ServerMsg::Killed { killer: 1, victim: 1, cause: KillCause::Explosion },
            ServerMsg::Killed { killer: 2, victim: 1, cause: KillCause::Rocket },
            ServerMsg::Killed { killer: 3, victim: 3, cause: KillCause::Barrel },
            ServerMsg::VehicleDestroyed { vehicle: 3, pos: [1.0, 2.0, 3.0] },
            ServerMsg::RocketFired {
                rocket: 65535,
                shooter: 2,
                tick: 1234,
                origin: [1.0, 1.6, -2.0],
                dir: [0.0, 0.6, -0.8],
                speed: 50.0,
            },
            ServerMsg::RocketExploded { rocket: 65535, pos: [1.0, 7.6, -10.0], hit: true },
            ServerMsg::BarrelExploded { barrel: 63, pos: [4.0, 0.5, -2.0] },
            ServerMsg::GrenadeExploded { grenade: 513, pos: [2.0, 0.01, -6.0], hit: false },
            ServerMsg::Killed { killer: 1, victim: 4, cause: KillCause::Grenade },
            ServerMsg::Objective(ObjectiveEvent::FlagTaken { player: 3, flag: 1 }),
            ServerMsg::Objective(ObjectiveEvent::FlagDropped { player: 3, flag: 1 }),
            ServerMsg::Objective(ObjectiveEvent::FlagReturned { player: None, flag: 0 }),
            ServerMsg::Objective(ObjectiveEvent::FlagReturned { player: Some(4), flag: 0 }),
            ServerMsg::Objective(ObjectiveEvent::FlagCaptured { player: 5, flag: 1 }),
            ServerMsg::Objective(ObjectiveEvent::PointCaptured { team: 1, point: 2 }),
            ServerMsg::Objective(ObjectiveEvent::Turkey { player: Some(7) }),
            ServerMsg::Objective(ObjectiveEvent::Turkey { player: None }),
            ServerMsg::MapData { name: "arena".into(), mode: "free-for-all".into(), hash: 7, source: "x\n".repeat(40_000) },
            ServerMsg::Spawned { player_id: 3, pos: [1.0, 0.0, 2.0], yaw: 1.5 },
            ServerMsg::Scoreboard {
                rows: vec![
                    ScoreEntry { player_id: 0, score: -1, kills: 0, deaths: 1, rating: 0, team: None },
                    ScoreEntry { player_id: 4, score: 9, kills: 9, deaths: 2, rating: 1016, team: None },
                ],
                teams: vec![],
            },
            ServerMsg::Scoreboard {
                rows: vec![ScoreEntry { player_id: 2, score: 3, kills: 3, deaths: 0, rating: 990, team: Some(1) }],
                teams: vec![-2, 3],
            },
            ServerMsg::MatchState {
                phase: PHASE_PLAYING,
                ends_at_tick: 9000,
                score_limit: 20,
                winner: None,
                winning_team: None,
            },
            ServerMsg::MatchState {
                phase: PHASE_INTERMISSION,
                ends_at_tick: 9300,
                score_limit: 20,
                winner: Some(4),
                winning_team: None,
            },
            ServerMsg::MatchState {
                phase: PHASE_INTERMISSION,
                ends_at_tick: 9300,
                score_limit: 20,
                winner: None,
                winning_team: Some(0),
            },
            ServerMsg::Pickups {
                weapons: vec![Some(Weapon::Rifle), None, Some(Weapon::Sniper)],
                health: vec![true, false],
                barrels: vec![false, true, true],
            },
            ServerMsg::Pickups { weapons: vec![], health: vec![], barrels: vec![] },
            ServerMsg::Snapshot {
                tick: 5,
                last_input_seq: 4,
                entities: vec![
                    EntityState {
                        player_id: 0,
                        pos: [1.0, 0.5, -2.0],
                        vel_y: -3.0,
                        yaw: 0.1,
                        pitch: 0.2,
                        health: 75,
                        alive: true,
                        sprinting: true,
                        crouched: false,
                        zoomed: true,
                        frozen: true,
                        weapons: [Some(Weapon::Pistol), Some(Weapon::Sniper)],
                        active_slot: 1,
                        cooldowns: [0, 42],
                        spray: 3,
                        clip: [7, 1],
                        spare: [48, 0],
                        reload: 9,
                        grenades: 2,
                        vehicle: None,
                        seat: 0,
                    },
                    EntityState {
                        player_id: 1,
                        pos: [0.0; 3],
                        vel_y: 0.0,
                        yaw: 0.0,
                        pitch: 0.0,
                        health: 0,
                        alive: false,
                        sprinting: false,
                        crouched: true,
                        zoomed: false,
                        frozen: false,
                        weapons: [None; 2],
                        active_slot: 0,
                        cooldowns: [0; 2],
                        spray: 0,
                        clip: [0; 2],
                        spare: [0; 2],
                        reload: 0,
                        grenades: 0,
                        vehicle: Some(1),
                        seat: 2,
                    },
                ],
                vehicles: vec![VehicleState {
                    id: 1,
                    kind: VehicleKind::Car,
                    pos: [3.0, 0.75, -4.0],
                    rot: [0.0, 0.38, 0.0, 0.92],
                    health: 480,
                    colour: VEHICLE_COLOUR,
                    aim: [0.0; 2],
                },
                VehicleState {
                    id: 2,
                    kind: VehicleKind::Tank,
                    pos: [3.0, 0.9, 4.0],
                    rot: [0.0, 0.0, 0.0, 1.0],
                    health: 1500,
                    colour: 0x123456,
                    aim: [-2.5, 0.3],
                }],
                objectives: Objectives::default(),
                grenades: vec![GrenadeState { id: 7, pos: [1.0, 2.0, 3.0] }, GrenadeState { id: 65535, pos: [0.0; 3] }],
            },
            ServerMsg::Snapshot {
                tick: 6,
                last_input_seq: 0,
                entities: vec![],
                vehicles: vec![],
                objectives: Objectives {
                    turkey: Some(2),
                    flags: vec![
                        FlagState { carrier: None, home: true, pos: [1.0, 0.0, 2.0] },
                        FlagState { carrier: Some(4), home: false, pos: [3.0, 1.5, -2.0] },
                    ],
                    points: vec![
                        PointState { owner: None, capturer: Some(1), progress: 128 },
                        PointState { owner: Some(0), capturer: None, progress: 0 },
                    ],
                },
                grenades: vec![],
            },
        ];
        for m in msgs {
            assert_eq!(ServerMsg::decode(&m.encode()), Ok(m));
        }
    }

    #[test]
    fn uuids_print_lowercase_and_hyphenated() {
        let id = PlayerUuid([0x12, 0x3e, 0x45, 0x67, 0xe8, 0x9b, 0x42, 0xd3, 0xa4, 0x56, 0x42, 0x66, 0x14, 0x17, 0x40, 0x00]);
        assert_eq!(id.to_string(), "123e4567-e89b-42d3-a456-426614174000");
    }

    #[test]
    fn rejects_malformed() {
        assert!(ClientMsg::decode(&[]).is_err());
        assert!(ClientMsg::decode(&[0xff]).is_err());
        let mut hello =
            ClientMsg::Hello { version: 1, name: "a".into(), colour: None, bot: false, spectator: false, id: None }.encode();
        hello.push(0);
        assert!(ClientMsg::decode(&hello).is_err(), "trailing byte");
        hello.truncate(hello.len() - 2);
        assert!(ClientMsg::decode(&hello).is_err(), "short ID");
        let mut input = ClientMsg::Input(Input::default()).encode();
        input[5..9].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(ClientMsg::decode(&input).is_err(), "NaN");
        assert!(ServerMsg::decode(&[ID_PICKUPS, 1, 6, 0]).is_err(), "unknown weapon");
        assert!(ServerMsg::decode(&[ID_PICKUPS, 0, 1, 2]).is_err(), "health pack neither there nor gone");
        assert!(ServerMsg::decode(&[ID_PICKUPS, 1, 0]).is_err(), "no health pack count");
        assert!(ServerMsg::decode(&[ID_PICKUPS, 0, 0]).is_err(), "no barrel count");
        assert!(ServerMsg::decode(&[ID_PICKUPS, 0, 0, 1, 2]).is_err(), "barrel neither there nor gone");
        assert!(ServerMsg::decode(&[ID_KILLED, 1, 2, 6]).is_err(), "unknown kill cause");
        assert!(ServerMsg::decode(&[ID_OBJECTIVE, 6, 1, 0]).is_err(), "unknown objective event");
        assert!(ServerMsg::decode(&[ID_OBJECTIVE, OBJ_FLAG_TAKEN, NO_PLAYER, 0]).is_err(), "nobody took the flag");
        assert!(ServerMsg::decode(&[ID_OBJECTIVE, OBJ_POINT_CAPTURED, 2, 0]).is_err(), "unknown team");
    }

    #[test]
    fn weapon_names_and_ids() {
        for w in Weapon::ALL {
            assert_eq!(Weapon::from_name(w.name()), Some(w));
            assert_eq!(Weapon::from_u8(w as u8), Some(w));
        }
        assert_eq!(Weapon::from_u8(NO_WEAPON), None);
        assert_eq!(Weapon::from_name("Rifle"), None);
        assert_eq!((Weapon::Rifle.stats().damage, Weapon::Rifle.stats().fire_interval), (20, 7));
    }

    #[test]
    fn vehicle_names_and_ids() {
        for k in VehicleKind::ALL {
            assert_eq!(VehicleKind::from_name(k.name()), Some(k));
            assert_eq!(VehicleKind::from_u8(k as u8), Some(k));
        }
        assert_eq!(VehicleKind::from_u8(0), None);
        assert_eq!(VehicleKind::Car.stats().health, 500);
        assert_eq!(VehicleKind::from_name("plane"), Some(VehicleKind::Plane));
    }

    #[test]
    fn name_rules() {
        assert!(valid_name("ada"));
        assert!(!valid_name(""));
        assert!(!valid_name(" ada"));
        assert!(!valid_name("a\nb"));
        assert!(!valid_name("seventeen_bytes__"));
        assert!(is_bot_name("Pip (bot)") && is_bot_name("pip (BOT)") && is_bot_name("(bot)"));
        assert!(!is_bot_name("ada") && !is_bot_name("bot") && !is_bot_name("(bot) ada"));
    }
}
