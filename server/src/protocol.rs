//! Wire format. Mirrors `protocol/PROTOCOL.md`; keep the two in sync.

pub const PROTOCOL_VERSION: u16 = 1;
pub const TICK_RATE: u16 = 30;
pub const MAX_PLAYERS: usize = 16;
pub const MAX_NAME_BYTES: usize = 16;
pub const MOVE_SPEED: f32 = 5.0;
pub const ARENA_HALF_SIZE: f32 = 20.0;
pub const HELLO_TIMEOUT_MS: u64 = 5000;
pub const MAX_PITCH: f32 = 1.55;
pub const MAX_CLIENT_PACKET: usize = 256;

pub const CH_UNRELIABLE: u8 = 0;
pub const CH_RELIABLE: u8 = 1;
pub const CHANNEL_COUNT: usize = 2;

const ID_HELLO: u8 = 0x01;
const ID_WELCOME: u8 = 0x02;
const ID_REJECT: u8 = 0x03;
const ID_PLAYER_JOINED: u8 = 0x04;
const ID_PLAYER_LEFT: u8 = 0x05;
const ID_INPUT: u8 = 0x10;
const ID_SNAPSHOT: u8 = 0x20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RejectReason {
    VersionMismatch = 1,
    ServerFull = 2,
    BadName = 3,
    ProtocolError = 4,
}

impl RejectReason {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            1 => Self::VersionMismatch,
            2 => Self::ServerFull,
            3 => Self::BadName,
            4 => Self::ProtocolError,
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
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClientMsg {
    Hello { version: u16, name: String },
    Input(Input),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityState {
    pub player_id: u8,
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerMsg {
    Welcome { player_id: u8, tick_rate: u16, server_tick: u32 },
    Reject(RejectReason),
    PlayerJoined { player_id: u8, name: String },
    PlayerLeft { player_id: u8 },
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

    /// Rejects NaN and infinities so they never reach the sim.
    fn f32(&mut self) -> Result<f32, DecodeError> {
        let v = f32::from_le_bytes(self.take(4)?.try_into().unwrap());
        if v.is_finite() { Ok(v) } else { Err(DecodeError) }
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
            ID_HELLO => ClientMsg::Hello { version: r.u16()?, name: r.str()? },
            ID_INPUT => ClientMsg::Input(Input {
                seq: r.u32()?,
                move_x: r.f32()?,
                move_y: r.f32()?,
                yaw: r.f32()?,
                pitch: r.f32()?,
                buttons: r.u8()?,
            }),
            _ => return Err(DecodeError),
        };
        r.finish()?;
        Ok(msg)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        match self {
            ClientMsg::Hello { version, name } => {
                w.u8(ID_HELLO);
                w.u16(*version);
                w.str(name);
            }
            ClientMsg::Input(i) => {
                w.u8(ID_INPUT);
                w.u32(i.seq);
                w.f32(i.move_x);
                w.f32(i.move_y);
                w.f32(i.yaw);
                w.f32(i.pitch);
                w.u8(i.buttons);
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
            ID_PLAYER_JOINED => ServerMsg::PlayerJoined { player_id: r.u8()?, name: r.str()? },
            ID_PLAYER_LEFT => ServerMsg::PlayerLeft { player_id: r.u8()? },
            ID_SNAPSHOT => {
                let tick = r.u32()?;
                let last_input_seq = r.u32()?;
                let count = r.u8()?;
                let mut entities = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    entities.push(EntityState {
                        player_id: r.u8()?,
                        pos: [r.f32()?, r.f32()?, r.f32()?],
                        yaw: r.f32()?,
                        pitch: r.f32()?,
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
            ServerMsg::PlayerJoined { player_id, name } => {
                w.u8(ID_PLAYER_JOINED);
                w.u8(*player_id);
                w.str(name);
            }
            ServerMsg::PlayerLeft { player_id } => {
                w.u8(ID_PLAYER_LEFT);
                w.u8(*player_id);
            }
            ServerMsg::Snapshot { tick, last_input_seq, entities } => {
                w.u8(ID_SNAPSHOT);
                w.u32(*tick);
                w.u32(*last_input_seq);
                w.u8(u8::try_from(entities.len()).expect("over 255 entities"));
                for e in entities {
                    w.u8(e.player_id);
                    w.f32(e.pos[0]);
                    w.f32(e.pos[1]);
                    w.f32(e.pos[2]);
                    w.f32(e.yaw);
                    w.f32(e.pitch);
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
            ClientMsg::Hello { version: 1, name: "ada".into() },
            ClientMsg::Input(Input { seq: 7, move_x: -1.0, move_y: 0.5, yaw: 3.0, pitch: -0.2, buttons: 1 }),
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
            ServerMsg::PlayerJoined { player_id: 1, name: "bob".into() },
            ServerMsg::PlayerLeft { player_id: 1 },
            ServerMsg::Snapshot {
                tick: 5,
                last_input_seq: 4,
                entities: vec![EntityState { player_id: 0, pos: [1.0, 0.0, -2.0], yaw: 0.1, pitch: 0.2 }],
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
        let mut hello = ClientMsg::Hello { version: 1, name: "a".into() }.encode();
        hello.push(0);
        assert!(ClientMsg::decode(&hello).is_err(), "trailing byte");
        let mut input = ClientMsg::Input(Input::default()).encode();
        input[5..9].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(ClientMsg::decode(&input).is_err(), "NaN");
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
