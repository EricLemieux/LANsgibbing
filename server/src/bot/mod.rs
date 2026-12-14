//! Bots, so there's someone to play against. Each one is an ENet client like
//! the game's: it says Hello, gets the same messages, and sends one input
//! per tick. The server starts them on threads of their own to fill its
//! lobby (`server::BotSettings`), and `lansgibbing-bot` runs them on their
//! own against any server. Either way the server picks each bot's skill and
//! sends it in `BotSkill`.

pub mod brain;
pub mod ladder;
pub mod nav;
pub mod offline;

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rusty_enet::{EventNoRef, Host, HostSettings, Packet, PeerID};

pub use brain::Brain;
pub use nav::Nav;
pub use offline::Offline;

use crate::map::Map;
use crate::protocol::{
    ClientMsg, Input, RejectReason, ServerMsg, BOT_SUFFIX, CHANNEL_COUNT, CH_RELIABLE, CH_UNRELIABLE, PROTOCOL_VERSION,
};
use crate::rng::Rng;

/// Short enough that every one fits MAX_NAME_BYTES with " (bot)" on.
const NAMES: [&str; 48] = [
    "Ada", "Basil", "Cleo", "Dot", "Edgar", "Fern", "Gus", "Hazel", "Iggy", "Juno", "Kit", "Lou", "Mabel", "Ned",
    "Olive", "Pip", "Quinn", "Rex", "Sid", "Tess", "Uma", "Vic", "Wren", "Yuri", "Zed", "Moss", "Nova", "Otis",
    "Pearl", "Rudy", "Sage", "Toby", "Vera", "Wally", "Bruno", "Clem", "Dex", "Fritz", "Gil", "Hugo", "Ivy", "Jinx",
    "Kip", "Lola", "Milo", "Nell", "Ozzy", "Percy",
];
/// Names tried before giving up, in case others are taken.
const NAME_TRIES: usize = 8;
/// Skill before the server says, which it does straight after Welcome.
const START_SKILL: u8 = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a bot waits between looks at its connection.
const POLL: Duration = Duration::from_millis(2);

/// A map's `Nav` once it's built.
type NavSlot = Arc<OnceLock<Arc<Nav>>>;

/// Each map's `Nav`, shared by the bots on it. Building one takes a moment,
/// so it happens on a thread of its own while the bots keep playing.
#[derive(Default)]
pub struct NavCache {
    /// By the hash of the map's text.
    navs: Mutex<Vec<(u32, NavSlot)>>,
}

impl NavCache {
    /// The nav for `map`, whose text hashes to `hash`. None while it's being
    /// built; the first call for a map starts that.
    pub fn get(&self, hash: u32, map: &Arc<Map>) -> Option<Arc<Nav>> {
        let slot = {
            let mut navs = self.navs.lock().unwrap();
            match navs.iter().find(|(h, _)| *h == hash) {
                Some((_, slot)) => slot.clone(),
                None => {
                    let slot = Arc::new(OnceLock::new());
                    let (map, building) = (map.clone(), slot.clone());
                    let spawned = std::thread::Builder::new().name("nav".into()).spawn(move || {
                        let _ = building.set(Arc::new(Nav::build(&map)));
                    });
                    if let Err(e) = spawned {
                        eprintln!("bot: can't start building a nav: {e}");
                    }
                    navs.push((hash, slot.clone()));
                    // Maps change rarely; keep the last few.
                    if navs.len() > 4 {
                        navs.remove(0);
                    }
                    slot
                }
            }
        };
        slot.get().cloned()
    }
}

/// A bot on a thread of its own, started by `spawn`.
pub struct Running {
    /// The address it connects from, so the server can tell it's this one.
    pub addr: SocketAddr,
    pub started: Instant,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Running {
    /// Asks it to disconnect and finish.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn finished(&self) -> bool {
        self.thread.is_finished()
    }
}

/// Starts a bot on a new thread, playing on `server` until it's stopped,
/// kicked or disconnected.
pub fn spawn(server: SocketAddr, navs: Arc<NavCache>) -> io::Result<Running> {
    let socket = UdpSocket::bind(SocketAddr::new(server.ip(), 0))?;
    let addr = socket.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let thread = std::thread::Builder::new().name("bot".into()).spawn(move || {
        if let Err(e) = run(socket, server, &stopped, &navs)
            && !stopped.load(Ordering::Relaxed)
        {
            eprintln!("bot: {e}");
        }
    })?;
    Ok(Running { addr, started: Instant::now(), stop, thread })
}

/// Plays one bot on `server` from `socket` until `stop` is set or the
/// server ends the connection. It picks its own name and colour.
pub fn run(socket: UdpSocket, server: SocketAddr, stop: &AtomicBool, navs: &NavCache) -> Result<(), String> {
    let mut rng = Rng::from_time();
    let colour = random_colour(&mut rng);
    let settings = HostSettings { peer_limit: 1, channel_limit: CHANNEL_COUNT, ..Default::default() };
    let mut host = Host::new(socket, settings).map_err(|e| format!("enet host: {e:?}"))?;
    for _ in 0..NAME_TRIES {
        let name = format!("{} {BOT_SUFFIX}", NAMES[rng.range(0, NAMES.len() as u32 - 1) as usize]);
        match play(&mut host, server, &name, colour, stop, navs, &mut rng)? {
            // Someone has the name: try another.
            Some(RejectReason::NameTaken) => continue,
            Some(reason) => return Err(format!("{name}: the server said {reason:?}")),
            None => return Ok(()),
        }
    }
    Err("no free name".into())
}

/// One connection as `name`, until it ends. Returns why the server turned
/// the bot away, if it did.
fn play(
    host: &mut Host<UdpSocket>,
    server: SocketAddr,
    name: &str,
    colour: u32,
    stop: &AtomicBool,
    navs: &NavCache,
    rng: &mut Rng,
) -> Result<Option<RejectReason>, String> {
    let peer = host.connect(server, CHANNEL_COUNT, 0).map_err(|e| format!("connect: {e:?}"))?.id();
    let started = Instant::now();
    let mut connected = false;
    let mut rejected = None;
    let mut brain: Option<Brain> = None;
    let mut skill = START_SKILL;
    let mut map: Option<(u32, Arc<Map>)> = None;
    let mut seq = 0;
    let mut thought = 0;
    loop {
        if stop.load(Ordering::Relaxed) {
            leave(host, peer);
            return Ok(None);
        }
        while let Some(event) = host.service().map_err(|e| format!("enet: {e:?}"))? {
            match event.no_ref() {
                EventNoRef::Connect { .. } => {
                    connected = true;
                    let version = PROTOCOL_VERSION;
                    let name = name.into();
                    let hello = ClientMsg::Hello { version, name, colour: Some(colour), bot: true, spectator: false, id: None };
                    send(host, peer, &hello);
                }
                EventNoRef::Disconnect { .. } if connected => return Ok(rejected),
                EventNoRef::Disconnect { .. } => return Err(format!("can't connect to {server}")),
                EventNoRef::Receive { packet, .. } => {
                    let Ok(msg) = ServerMsg::decode(packet.data()) else { continue };
                    match msg {
                        ServerMsg::Welcome { player_id: Some(player_id), .. } => {
                            brain = Some(Brain::new(player_id, skill, rng.next_u64()));
                        }
                        ServerMsg::Reject(reason) => rejected = Some(reason),
                        ServerMsg::BotSkill { skill: s } => {
                            skill = s;
                            if let Some(b) = &mut brain {
                                b.set_skill(s);
                            }
                        }
                        ServerMsg::MapData { source, hash, name, .. } => {
                            let m = Arc::new(Map::parse(&source).map_err(|e| format!("bad map {name}: {e}"))?);
                            if let Some(b) = &mut brain {
                                b.set_map(m.clone());
                            }
                            map = Some((hash, m));
                        }
                        ServerMsg::Snapshot { tick, .. } => {
                            let Some(b) = &mut brain else { continue };
                            b.handle(&msg);
                            // One input per server tick.
                            if tick > thought {
                                thought = tick;
                                seq += 1;
                                send(host, peer, &ClientMsg::Input(Input { seq, ..b.think() }));
                            }
                        }
                        other => {
                            if let Some(b) = &mut brain {
                                b.handle(&other);
                            }
                        }
                    }
                }
            }
        }
        if let (Some(b), Some((hash, m))) = (&mut brain, &map)
            && !b.has_nav()
            && let Some(nav) = navs.get(*hash, m)
        {
            b.set_nav(nav);
        }
        if !connected && started.elapsed() > CONNECT_TIMEOUT {
            return Err(format!("timed out connecting to {server}"));
        }
        host.flush();
        std::thread::sleep(POLL);
    }
}

/// Disconnects, waiting a moment for the server to hear it.
fn leave(host: &mut Host<UdpSocket>, peer: PeerID) {
    host.peer_mut(peer).disconnect(0);
    let until = Instant::now() + Duration::from_millis(200);
    while Instant::now() < until {
        match host.service().map(|e| e.map(|e| e.no_ref())) {
            Ok(Some(EventNoRef::Disconnect { .. })) | Err(_) => return,
            Ok(Some(_)) => {}
            Ok(None) => std::thread::sleep(POLL),
        }
    }
}

fn send(host: &mut Host<UdpSocket>, peer: PeerID, msg: &ClientMsg) {
    let (channel, packet) = match msg {
        ClientMsg::Input(_) => (CH_UNRELIABLE, Packet::unreliable(msg.encode())),
        _ => (CH_RELIABLE, Packet::reliable(msg.encode())),
    };
    let _ = host.peer_mut(peer).send(channel, &packet);
}

/// A bright colour, 0xRRGGBB: any hue, fairly saturated, never dark.
fn random_colour(rng: &mut Rng) -> u32 {
    let (h, s, v) = (rng.f32() * 6.0, rng.between(0.55, 0.9), rng.between(0.75, 1.0));
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |f: f32| ((f + v - c) * 255.0).round() as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

#[cfg(test)]
mod tests;
