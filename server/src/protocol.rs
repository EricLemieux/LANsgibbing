//! Wire format. Mirrors `protocol/PROTOCOL.md`; keep the two in sync.

pub const PROTOCOL_VERSION: u16 = 9;
pub const TICK_RATE: u16 = 30;
pub const MAX_PLAYERS: usize = 16;
pub const MAX_NAME_BYTES: usize = 16;
pub const MOVE_SPEED: f32 = 5.0;
pub const HELLO_TIMEOUT_MS: u64 = 5000;
pub const MAX_PITCH: f32 = 1.55;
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
pub const MAX_HEALTH: u8 = 100;
/// Every weapon's shots stop here.
pub const WEAPON_RANGE: f32 = 100.0;
/// A player can pick up a weapon this close to their position.
pub const PICKUP_RADIUS: f32 = 1.5;
/// Server ticks from a weapon being picked up to its spawner refilling (10 s).
pub const WEAPON_RESPAWN_TICKS: u32 = 300;
/// Lag compensation rewinds other players at most this far (~333 ms).
pub const MAX_REWIND_TICKS: u32 = 10;
pub const RESPAWN_TICKS: u32 = 90;

pub const BTN_JUMP: u8 = 1 << 0;
pub const BTN_FIRE: u8 = 1 << 1;
pub const BTN_PICKUP: u8 = 1 << 2;
pub const BTN_SWAP: u8 = 1 << 3;

pub const FLAG_ALIVE: u8 = 1 << 0;
/// The player has their second weapon slot in hand.
pub const FLAG_SECOND_SLOT: u8 = 1 << 1;
const NO_PLAYER: u8 = 0xff;
const NO_WEAPON: u8 = 0;

/// The weapons, by wire ID. 0 on the wire means no weapon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Weapon {
    Pistol = 1,
    Rifle = 2,
    Sniper = 3,
}

pub struct WeaponStats {
    /// Used in map files, server options and the client's HUD.
    pub name: &'static str,
    pub damage: u8,
    pub headshot_damage: u8,
    /// Fires every time it can while fire is held. Otherwise each shot needs
    /// a new press.
    pub automatic: bool,
    /// Simulated inputs after a shot before this weapon can fire again.
    pub fire_interval: u8,
}

const WEAPON_STATS: [WeaponStats; 3] = [
    WeaponStats { name: "pistol", damage: 50, headshot_damage: 100, automatic: false, fire_interval: 0 },
    WeaponStats { name: "rifle", damage: 20, headshot_damage: 40, automatic: true, fire_interval: 15 },
    WeaponStats { name: "sniper", damage: 100, headshot_damage: 200, automatic: false, fire_interval: 60 },
];

impl Weapon {
    pub const ALL: [Weapon; 3] = [Weapon::Pistol, Weapon::Rifle, Weapon::Sniper];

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
}

/// Colours are 0x00RRGGBB. In `Hello`, NO_COLOUR means "no choice": use the
/// colour saved for this name, or a default.
pub const NO_COLOUR: u32 = 0xffff_ffff;
/// Defaults by player ID for players with no colour of their own.
pub const DEFAULT_COLOURS: [u32; MAX_PLAYERS] = [
    0xe6194b, 0x3cb44b, 0xffe119, 0x4363d8, 0xf58231, 0x911eb4, 0x42d4f4, 0xf032e6, 0xbfef45, 0xfabed4, 0x469990,
    0xdcbeff, 0x9a6324, 0xfffac8, 0x800000, 0xaaffc3,
];

pub const PHASE_PLAYING: u8 = 1;
pub const PHASE_INTERMISSION: u8 = 2;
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
const ID_INPUT: u8 = 0x10;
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
    Banned = 7,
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
            7 => Self::Banned,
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
    pub buttons: u8,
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

#[derive(Debug, Clone, PartialEq)]
pub enum ClientMsg {
    /// `colour` is None for "no choice" (NO_COLOUR on the wire).
    Hello { version: u16, name: String, colour: Option<u32> },
    Input(Input),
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
    /// What's in the player's two weapon slots, and which one is in hand.
    pub weapons: [Option<Weapon>; 2],
    pub active_slot: u8,
    /// Per slot, simulated inputs until that weapon can fire again.
    pub cooldowns: [u8; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoreEntry {
    pub player_id: u8,
    pub score: i16,
    pub kills: u16,
    pub deaths: u16,
    /// Rounded rating for the current mode, or 0 while it's being looked up
    /// or when the server runs without a database.
    pub rating: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerMsg {
    Welcome { player_id: u8, tick_rate: u16, server_tick: u32 },
    Reject(RejectReason),
    PlayerJoined { player_id: u8, name: String, colour: u32 },
    /// A player's colour changed, e.g. once the server has looked up the
    /// colour saved for their name.
    PlayerColour { player_id: u8, colour: u32 },
    PlayerLeft { player_id: u8 },
    ShotFired { shooter: u8, origin: [f32; 3], end: [f32; 3], hit: Option<u8>, headshot: bool, weapon: Weapon },
    Killed { killer: u8, victim: u8 },
    MapData { name: String, mode: String, hash: u32, source: String },
    Spawned { player_id: u8, pos: [f32; 3], yaw: f32 },
    Scoreboard(Vec<ScoreEntry>),
    MatchState { phase: u8, ends_at_tick: u32, score_limit: i16, winner: Option<u8> },
    /// What each of the map's weapon spawners holds now, in map order. None
    /// while it waits to refill, or if this game doesn't use its weapon.
    Pickups(Vec<Option<Weapon>>),
    Snapshot { tick: u32, last_input_seq: u32, entities: Vec<EntityState> },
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

    fn weapon(&mut self) -> Result<Option<Weapon>, DecodeError> {
        match self.u8()? {
            NO_WEAPON => Ok(None),
            v => Weapon::from_u8(v).map(Some).ok_or(DecodeError),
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
    fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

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
                let (version, name) = (r.u16()?, r.str()?);
                // Absent in Hellos from before version 7, so those still get
                // a VersionMismatch rather than a ProtocolError.
                let colour = if r.is_empty() { NO_COLOUR } else { r.u32()? };
                ClientMsg::Hello { version, name, colour: (colour <= 0xff_ffff).then_some(colour) }
            }
            ID_INPUT => ClientMsg::Input(Input {
                seq: r.u32()?,
                move_x: r.f32()?,
                move_y: r.f32()?,
                yaw: r.f32()?,
                pitch: r.f32()?,
                buttons: r.u8()?,
                view_tick: r.u32()?,
                view_frac: r.u8()?,
            }),
            _ => return Err(DecodeError),
        };
        r.finish()?;
        Ok(msg)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        match self {
            ClientMsg::Hello { version, name, colour } => {
                w.u8(ID_HELLO);
                w.u16(*version);
                w.str(name);
                w.u32(colour.unwrap_or(NO_COLOUR));
            }
            ClientMsg::Input(i) => {
                w.u8(ID_INPUT);
                w.u32(i.seq);
                w.f32(i.move_x);
                w.f32(i.move_y);
                w.f32(i.yaw);
                w.f32(i.pitch);
                w.u8(i.buttons);
                w.u32(i.view_tick);
                w.u8(i.view_frac);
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
                player_id: r.u8()?,
                tick_rate: r.u16()?,
                server_tick: r.u32()?,
            },
            ID_REJECT => ServerMsg::Reject(RejectReason::from_u8(r.u8()?).ok_or(DecodeError)?),
            ID_PLAYER_JOINED => ServerMsg::PlayerJoined { player_id: r.u8()?, name: r.str()?, colour: r.u32()? },
            ID_PLAYER_COLOUR => ServerMsg::PlayerColour { player_id: r.u8()?, colour: r.u32()? },
            ID_PLAYER_LEFT => ServerMsg::PlayerLeft { player_id: r.u8()? },
            ID_SHOT_FIRED => ServerMsg::ShotFired {
                shooter: r.u8()?,
                origin: r.vec3()?,
                end: r.vec3()?,
                hit: r.player()?,
                headshot: r.u8()? != 0,
                weapon: r.weapon()?.ok_or(DecodeError)?,
            },
            ID_KILLED => ServerMsg::Killed { killer: r.u8()?, victim: r.u8()? },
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
                    });
                }
                ServerMsg::Scoreboard(rows)
            }
            ID_MATCH_STATE => ServerMsg::MatchState {
                phase: r.u8()?,
                ends_at_tick: r.u32()?,
                score_limit: r.i16()?,
                winner: r.player()?,
            },
            ID_PICKUPS => {
                let count = r.u8()?;
                ServerMsg::Pickups((0..count).map(|_| r.weapon()).collect::<Result<_, _>>()?)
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
                        weapons: [r.weapon()?, r.weapon()?],
                        active_slot: (flags & FLAG_SECOND_SLOT != 0) as u8,
                        cooldowns: [r.u8()?, r.u8()?],
                    });
                }
                ServerMsg::Snapshot { tick, last_input_seq, entities }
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
                w.u8(*player_id);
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
            ServerMsg::PlayerLeft { player_id } => {
                w.u8(ID_PLAYER_LEFT);
                w.u8(*player_id);
            }
            ServerMsg::ShotFired { shooter, origin, end, hit, headshot, weapon } => {
                w.u8(ID_SHOT_FIRED);
                w.u8(*shooter);
                w.vec3(*origin);
                w.vec3(*end);
                w.u8(hit.unwrap_or(NO_PLAYER));
                w.u8(*headshot as u8);
                w.weapon(Some(*weapon));
            }
            ServerMsg::Killed { killer, victim } => {
                w.u8(ID_KILLED);
                w.u8(*killer);
                w.u8(*victim);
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
            ServerMsg::Scoreboard(rows) => {
                w.u8(ID_SCOREBOARD);
                w.u8(u8::try_from(rows.len()).expect("over 255 rows"));
                for row in rows {
                    w.u8(row.player_id);
                    w.i16(row.score);
                    w.u16(row.kills);
                    w.u16(row.deaths);
                    w.u16(row.rating);
                }
            }
            ServerMsg::MatchState { phase, ends_at_tick, score_limit, winner } => {
                w.u8(ID_MATCH_STATE);
                w.u8(*phase);
                w.u32(*ends_at_tick);
                w.i16(*score_limit);
                w.u8(winner.unwrap_or(NO_PLAYER));
            }
            ServerMsg::Pickups(weapons) => {
                w.u8(ID_PICKUPS);
                w.u8(u8::try_from(weapons.len()).expect("over 255 pickups"));
                weapons.iter().for_each(|&v| w.weapon(v));
            }
            ServerMsg::Snapshot { tick, last_input_seq, entities } => {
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
                    let second = if e.active_slot == 1 { FLAG_SECOND_SLOT } else { 0 };
                    w.u8(if e.alive { FLAG_ALIVE } else { 0 } | second);
                    e.weapons.iter().for_each(|&v| w.weapon(v));
                    e.cooldowns.iter().for_each(|&c| w.u8(c));
                }
            }
        }
        w.buf
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_msgs_round_trip() {
        let msgs = [
            ClientMsg::Hello { version: 1, name: "ada".into(), colour: None },
            ClientMsg::Hello { version: 1, name: "bob".into(), colour: Some(0x12ab34) },
            ClientMsg::Input(Input {
                seq: 7,
                move_x: -1.0,
                move_y: 0.5,
                yaw: 3.0,
                pitch: -0.2,
                buttons: 1,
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
            ServerMsg::Welcome { player_id: 3, tick_rate: 30, server_tick: 99 },
            ServerMsg::Reject(RejectReason::ServerFull),
            ServerMsg::PlayerJoined { player_id: 1, name: "bob".into(), colour: 0x4363d8 },
            ServerMsg::PlayerColour { player_id: 1, colour: 0x123456 },
            ServerMsg::PlayerLeft { player_id: 1 },
            ServerMsg::ShotFired {
                shooter: 1,
                origin: [0.0, 1.6, 0.0],
                end: [0.0, 1.6, -100.0],
                hit: None,
                headshot: false,
                weapon: Weapon::Pistol,
            },
            ServerMsg::ShotFired {
                shooter: 1,
                origin: [0.0, 1.6, 0.0],
                end: [0.0, 1.6, -3.0],
                hit: Some(2),
                headshot: true,
                weapon: Weapon::Sniper,
            },
            ServerMsg::Killed { killer: 1, victim: 2 },
            ServerMsg::MapData { name: "arena".into(), mode: "deathmatch".into(), hash: 7, source: "x\n".repeat(40_000) },
            ServerMsg::Spawned { player_id: 3, pos: [1.0, 0.0, 2.0], yaw: 1.5 },
            ServerMsg::Scoreboard(vec![
                ScoreEntry { player_id: 0, score: -1, kills: 0, deaths: 1, rating: 0 },
                ScoreEntry { player_id: 4, score: 9, kills: 9, deaths: 2, rating: 1016 },
            ]),
            ServerMsg::MatchState { phase: PHASE_PLAYING, ends_at_tick: 9000, score_limit: 20, winner: None },
            ServerMsg::MatchState { phase: PHASE_INTERMISSION, ends_at_tick: 9300, score_limit: 20, winner: Some(4) },
            ServerMsg::Pickups(vec![Some(Weapon::Rifle), None, Some(Weapon::Sniper)]),
            ServerMsg::Pickups(vec![]),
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
                        weapons: [Some(Weapon::Pistol), Some(Weapon::Sniper)],
                        active_slot: 1,
                        cooldowns: [0, 42],
                    },
                    EntityState {
                        player_id: 1,
                        pos: [0.0; 3],
                        vel_y: 0.0,
                        yaw: 0.0,
                        pitch: 0.0,
                        health: 0,
                        alive: false,
                        weapons: [None; 2],
                        active_slot: 0,
                        cooldowns: [0; 2],
                    },
                ],
            },
        ];
        for m in msgs {
            assert_eq!(ServerMsg::decode(&m.encode()), Ok(m));
        }
    }

    #[test]
    fn rejects_malformed() {
        assert!(ClientMsg::decode(&[]).is_err());
        assert!(ClientMsg::decode(&[0xff]).is_err());
        let mut hello = ClientMsg::Hello { version: 1, name: "a".into(), colour: None }.encode();
        hello.push(0);
        assert!(ClientMsg::decode(&hello).is_err(), "trailing byte");
        let mut input = ClientMsg::Input(Input::default()).encode();
        input[5..9].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(ClientMsg::decode(&input).is_err(), "NaN");
        assert!(ServerMsg::decode(&[ID_PICKUPS, 1, 4]).is_err(), "unknown weapon");
    }

    #[test]
    fn weapon_names_and_ids() {
        for w in Weapon::ALL {
            assert_eq!(Weapon::from_name(w.name()), Some(w));
            assert_eq!(Weapon::from_u8(w as u8), Some(w));
        }
        assert_eq!(Weapon::from_u8(NO_WEAPON), None);
        assert_eq!(Weapon::from_name("Rifle"), None);
        assert_eq!((Weapon::Rifle.stats().damage, Weapon::Rifle.stats().fire_interval), (20, 15));
    }

    #[test]
    fn hello_without_colour_is_no_choice() {
        // Version 6 and earlier Hellos end after the name.
        let old = [ID_HELLO, 6, 0, 1, b'a'];
        assert_eq!(ClientMsg::decode(&old), Ok(ClientMsg::Hello { version: 6, name: "a".into(), colour: None }));
        assert!(ClientMsg::decode(&[ID_HELLO, 7, 0, 1, b'a', 1, 2]).is_err(), "partial colour");
    }

    #[test]
    fn name_rules() {
        assert!(valid_name("ada"));
        assert!(!valid_name(""));
        assert!(!valid_name(" ada"));
        assert!(!valid_name("a\nb"));
        assert!(!valid_name("seventeen_bytes__"));
    }
}
