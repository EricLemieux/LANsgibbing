//! End-to-end tests: a real server on a loopback port, driven by rusty_enet
//! clients speaking the wire protocol.

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use lansgibbing_server::protocol::{
    is_bot_name, ClientMsg, Input, KillCause, PlayerUuid, RejectReason, ServerMsg, Weapon, BTN_FIRE, BTN_ZOOM, CHANNEL_COUNT,
    DEFAULT_COLOURS, CH_RELIABLE, CH_UNRELIABLE, MAX_SPECTATORS, MOVE_SPEED, PHASE_COUNTDOWN, PROTOCOL_VERSION, TICK_RATE,
};
use lansgibbing_server::bot::{self, NavCache};
use lansgibbing_server::game::Game;
use lansgibbing_server::map::{fnv1a, Map};
use lansgibbing_server::mode::{FreeForAll, Rules};
use lansgibbing_server::server::{BotSettings, Server};
use lansgibbing_server::sim::{SpawnWeapon, WeaponRules};
use rusty_enet::{Event, Host, HostSettings, Packet, PeerID};

/// Open floor, spawns on a 12 m cross.
const OPEN_MAP: &str = "\
lansgibbing-map 1
name open
bounds -20 -20 20 20
spawn 12 0 0 1.5708
spawn -12 0 0 -1.5708
spawn 0 0 12 0
spawn 0 0 -12 3.1416
";

/// The repo's maps, which the admin offers.
const MAPS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/maps");

fn start_server() -> SocketAddr {
    start_server_with(OPEN_MAP)
}

fn start_server_with(map: &str) -> SocketAddr {
    start_server_full(map, 20, None)
}

fn start_server_full(map: &str, score_limit: i16, db: Option<&std::path::Path>) -> SocketAddr {
    start(map, score_limit, db, false).0
}

/// Returns the game address, and the admin's HTTP address if `admin` is set.
fn start(map: &str, score_limit: i16, db: Option<&std::path::Path>, admin: bool) -> (SocketAddr, Option<SocketAddr>) {
    start_with_rules(map, score_limit, db, admin, WeaponRules::default())
}

fn start_with_rules(
    map: &str,
    score_limit: i16,
    db: Option<&std::path::Path>,
    admin: bool,
    weapons: WeaponRules,
) -> (SocketAddr, Option<SocketAddr>) {
    start_full(map, score_limit, db, admin, weapons, BotSettings::default())
}

/// A server on OPEN_MAP with bots, and its admin.
fn start_with_bots(bots: BotSettings) -> (SocketAddr, SocketAddr) {
    let (addr, admin) = start_full(OPEN_MAP, 20, None, true, WeaponRules::default(), bots);
    (addr, admin.unwrap())
}

fn start_full(
    map: &str,
    score_limit: i16,
    db: Option<&std::path::Path>,
    admin: bool,
    weapons: WeaponRules,
    bots: BotSettings,
) -> (SocketAddr, Option<SocketAddr>) {
    let map = std::sync::Arc::new(Map::parse(map).unwrap());
    let mode = FreeForAll(Rules { score_limit, time_limit_ticks: 600 * TICK_RATE as u32, weapons });
    let game = Game::new(map, Box::new(mode), 10 * TICK_RATE as u32);
    let persist = db.map(|path| lansgibbing_server::persist::Persist::open(path).unwrap());
    let mut server = Server::bind("127.0.0.1:0", game, persist).unwrap();
    server.set_bots(bots);
    let http = admin.then(|| {
        let (http, link) = lansgibbing_server::admin::start("127.0.0.1:0", db.map(Into::into), MAPS.into(), None).unwrap();
        server.set_admin(link);
        http
    });
    let addr = server.local_addr().unwrap();
    std::thread::spawn(move || server.run());
    (addr, http)
}

/// A person's ID made from their name, so each name gets its own.
fn uuid_of(name: &str) -> PlayerUuid {
    let mut id = [0xff; 16];
    id[..name.len()].copy_from_slice(name.as_bytes());
    PlayerUuid(id)
}

/// A Hello, with an ID from `uuid_of` for a person.
fn hello_msg(version: u16, name: &str, colour: Option<u32>, bot: bool, spectator: bool) -> ClientMsg {
    let id = (!bot && !spectator).then(|| uuid_of(name));
    ClientMsg::Hello { version, name: name.into(), colour, bot, spectator, id }
}

struct Client {
    host: Host<UdpSocket>,
    peer: PeerID,
    connected: bool,
    disconnected: bool,
    inbox: Vec<ServerMsg>,
}

impl Client {
    fn connect(addr: SocketAddr) -> Self {
        let mut host = Host::new(
            UdpSocket::bind("127.0.0.1:0").unwrap(),
            HostSettings { peer_limit: 1, channel_limit: CHANNEL_COUNT, ..Default::default() },
        )
        .unwrap();
        let peer = host.connect(addr, CHANNEL_COUNT, 0).unwrap().id();
        let mut c = Self { host, peer, connected: false, disconnected: false, inbox: Vec::new() };
        c.wait_until(|c| c.connected);
        c
    }

    fn pump(&mut self) {
        while let Some(event) = self.host.service().unwrap() {
            match event {
                Event::Connect { .. } => self.connected = true,
                Event::Disconnect { .. } => self.disconnected = true,
                Event::Receive { packet, .. } => self.inbox.push(ServerMsg::decode(packet.data()).unwrap()),
            }
        }
    }

    fn wait_until(&mut self, done: impl FnMut(&mut Self) -> bool) {
        self.wait_secs(3, done);
    }

    fn wait_secs(&mut self, secs: u64, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(secs);
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out; inbox: {:?}", self.inbox);
            self.pump();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn send(&mut self, msg: &ClientMsg) {
        let (ch, packet) = match msg {
            ClientMsg::Input(_) => (CH_UNRELIABLE, Packet::unreliable(msg.encode())),
            _ => (CH_RELIABLE, Packet::reliable(msg.encode())),
        };
        self.host.peer_mut(self.peer).send(ch, &packet).unwrap();
        self.host.flush();
    }

    fn hello(&mut self, name: &str) -> u8 {
        self.send(&hello_msg(PROTOCOL_VERSION, name, None, false, false));
        self.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::Welcome { .. })));
        match self.inbox.iter().find(|m| matches!(m, ServerMsg::Welcome { .. })) {
            Some(&ServerMsg::Welcome { player_id: Some(player_id), .. }) => player_id,
            _ => unreachable!(),
        }
    }

    /// Says Hello as a spectator and waits for the Welcome.
    fn spectate(&mut self, name: &str) {
        self.send(&hello_msg(PROTOCOL_VERSION, name, None, false, true));
        self.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::Welcome { .. })));
        assert!(self.inbox.iter().any(|m| matches!(m, ServerMsg::Welcome { player_id: None, .. })), "{:?}", self.inbox);
    }

    /// Disconnects, and waits for the server to agree.
    fn leave(mut self) {
        self.host.peer_mut(self.peer).disconnect(0);
        self.wait_until(|c| c.disconnected);
    }

    fn take(&mut self) -> Vec<ServerMsg> {
        std::mem::take(&mut self.inbox)
    }

    /// Sends one input per server tick until `done`, which sees every
    /// message so far. Returns the next seq.
    fn play(&mut self, mut seq: u32, mut input: impl FnMut(u32) -> Input, mut done: impl FnMut(&Self) -> bool) -> u32 {
        self.wait_until(|c| {
            seq += 1;
            c.send(&ClientMsg::Input(Input { seq, ..input(seq) }));
            std::thread::sleep(Duration::from_secs_f64(1.0 / TICK_RATE as f64));
            done(c)
        });
        seq
    }

    fn latest_snapshot(&self) -> Option<(u32, u32, Vec<lansgibbing_server::protocol::EntityState>)> {
        self.inbox.iter().rev().find_map(|m| match m {
            ServerMsg::Snapshot { tick, last_input_seq, entities, .. } => Some((*tick, *last_input_seq, entities.clone())),
            _ => None,
        })
    }
}

#[test]
fn join_move_and_snapshot() {
    let addr = start_server();
    let mut c = Client::connect(addr);
    let id = c.hello("ada");
    let msgs = c.take();
    assert!(msgs.contains(&ServerMsg::PlayerJoined { player_id: id, name: "ada".into(), colour: DEFAULT_COLOURS[id as usize] }), "{msgs:?}");
    assert!(
        msgs.contains(&ServerMsg::MapData {
            name: "open".into(),
            mode: "free-for-all".into(),
            hash: fnv1a(OPEN_MAP),
            source: OPEN_MAP.into()
        }),
        "{msgs:?}"
    );
    assert!(msgs.iter().any(|m| matches!(m, ServerMsg::MatchState { phase: 1, score_limit: 20, winner: None, .. })));
    c.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::Spawned { player_id, .. } if *player_id == id)));
    c.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::Scoreboard { rows, .. } if rows.len() == 1)));

    c.wait_until(|c| c.latest_snapshot().is_some());
    let (_, ack, entities) = c.latest_snapshot().unwrap();
    assert_eq!(ack, 0);
    let start = entities.iter().find(|e| e.player_id == id).unwrap().pos;

    // One second of "forward" at yaw 0, one input per server tick.
    let n = TICK_RATE as u32;
    for seq in 1..=n {
        c.send(&ClientMsg::Input(Input { seq, move_y: 1.0, ..Default::default() }));
        std::thread::sleep(Duration::from_secs_f64(1.0 / TICK_RATE as f64));
        c.pump();
    }
    c.wait_until(|c| c.latest_snapshot().is_some_and(|(_, ack, _)| ack == n));
    let (_, _, entities) = c.latest_snapshot().unwrap();
    let end = entities.iter().find(|e| e.player_id == id).unwrap().pos;
    let moved = start[2] - end[2];
    assert!((moved - MOVE_SPEED).abs() < 1e-3, "moved {moved} m toward -Z");
    assert!((end[0] - start[0]).abs() < 1e-3);
}

#[test]
fn second_player_sees_join_and_leave() {
    let addr = start_server();
    let mut a = Client::connect(addr);
    let a_id = a.hello("a");
    let mut b = Client::connect(addr);
    let b_id = b.hello("b");
    assert_ne!(a_id, b_id);

    let b_msgs = b.take();
    assert!(b_msgs.contains(&ServerMsg::PlayerJoined { player_id: a_id, name: "a".into(), colour: DEFAULT_COLOURS[a_id as usize] }), "{b_msgs:?}");
    a.wait_until(|c| c.inbox.contains(&ServerMsg::PlayerJoined { player_id: b_id, name: "b".into(), colour: DEFAULT_COLOURS[b_id as usize] }));
    a.wait_until(|c| c.latest_snapshot().is_some_and(|(_, _, e)| e.len() == 2));

    b.host.peer_mut(b.peer).disconnect(0);
    b.wait_until(|c| c.disconnected);
    a.wait_until(|c| c.inbox.contains(&ServerMsg::PlayerLeft { player_id: b_id }));
}

#[test]
fn rejects_wrong_version() {
    let addr = start_server();
    let mut c = Client::connect(addr);
    c.send(&hello_msg(PROTOCOL_VERSION + 1, "x", None, false, false));
    c.wait_until(|c| c.disconnected);
    assert_eq!(c.inbox, vec![ServerMsg::Reject(RejectReason::VersionMismatch)]);
}

#[test]
fn rejects_bad_name() {
    let addr = start_server();
    let mut c = Client::connect(addr);
    c.send(&hello_msg(PROTOCOL_VERSION, "", None, false, false));
    c.wait_until(|c| c.disconnected);
    assert_eq!(c.inbox, vec![ServerMsg::Reject(RejectReason::BadName)]);
}

#[test]
fn rejects_input_before_hello() {
    let addr = start_server();
    let mut c = Client::connect(addr);
    c.send(&ClientMsg::Input(Input { seq: 1, ..Default::default() }));
    c.wait_until(|c| c.disconnected);
    assert_eq!(c.inbox, vec![ServerMsg::Reject(RejectReason::ProtocolError)]);
}

#[test]
fn rejects_when_full() {
    let addr = start_server();
    let mut clients: Vec<_> = (0..lansgibbing_server::protocol::MAX_PLAYERS)
        .map(|i| {
            let mut c = Client::connect(addr);
            c.hello(&format!("p{i}"));
            c
        })
        .collect();
    let mut extra = Client::connect(addr);
    extra.send(&hello_msg(PROTOCOL_VERSION, "late", None, false, false));
    extra.wait_until(|c| c.disconnected);
    assert_eq!(extra.inbox, vec![ServerMsg::Reject(RejectReason::ServerFull)]);
    clients.iter_mut().for_each(Client::pump);
}

#[test]
fn spectators_watch_without_playing() {
    let addr = start_server();
    let mut ada = Client::connect(addr);
    let ada_id = ada.hello("ada");
    // A spectator's name needn't be free, since nobody sees it.
    let mut eye = Client::connect(addr);
    eye.spectate("ada");
    eye.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::Scoreboard { rows, .. } if rows.len() == 1)));
    let msgs = eye.take();
    assert!(msgs.iter().any(|m| matches!(m, ServerMsg::MapData { .. })), "{msgs:?}");
    assert!(msgs.iter().any(|m| matches!(m, ServerMsg::MatchState { .. })), "{msgs:?}");
    assert!(msgs.iter().any(|m| matches!(m, ServerMsg::PlayerJoined { player_id, .. } if *player_id == ada_id)));

    // It sees everyone else come and go, and isn't in snapshots itself.
    let mut bob = Client::connect(addr);
    let bob_id = bob.hello("bob");
    eye.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::PlayerJoined { player_id, .. } if *player_id == bob_id)));
    eye.wait_until(|c| c.latest_snapshot().is_some_and(|(_, ack, e)| ack == 0 && e.len() == 2));
    // Its inputs do nothing.
    eye.send(&ClientMsg::Input(Input { seq: 1, move_y: 1.0, ..Default::default() }));
    bob.leave();
    eye.wait_until(|c| c.inbox.contains(&ServerMsg::PlayerLeft { player_id: bob_id }));
    eye.take();
    eye.wait_until(|c| c.latest_snapshot().is_some_and(|(_, _, e)| e.len() == 1));
    assert!(!eye.disconnected);
    // Players never hear about it.
    ada.pump();
    let joined: Vec<_> = ada
        .inbox
        .iter()
        .filter_map(|m| match m {
            ServerMsg::PlayerJoined { player_id, .. } => Some(*player_id),
            _ => None,
        })
        .collect();
    assert_eq!(joined, vec![ada_id, bob_id]);
}

#[test]
fn spectators_have_a_limit_of_their_own_and_arent_bots() {
    let addr = start_server();
    let mut eyes: Vec<_> = (0..MAX_SPECTATORS)
        .map(|i| {
            let mut c = Client::connect(addr);
            c.spectate(&format!("eye{i}"));
            c
        })
        .collect();
    let mut extra = Client::connect(addr);
    extra.send(&hello_msg(PROTOCOL_VERSION, "late", None, false, true));
    extra.wait_until(|c| c.disconnected);
    assert_eq!(extra.inbox, vec![ServerMsg::Reject(RejectReason::ServerFull)]);
    // Players still get in.
    Client::connect(addr).hello("ada");
    let mut bot = Client::connect(addr);
    bot.send(&hello_msg(PROTOCOL_VERSION, "x (bot)", None, true, true));
    bot.wait_until(|c| c.disconnected);
    assert_eq!(bot.inbox, vec![ServerMsg::Reject(RejectReason::ProtocolError)]);
    eyes.iter_mut().for_each(Client::pump);
}

/// Fire on odd seqs only, so every one is a new press of the pistol.
fn click_at(yaw: f32) -> impl FnMut(u32) -> Input {
    move |seq| Input { yaw, buttons: if seq % 2 == 1 { BTN_FIRE | BTN_ZOOM } else { 0 }, ..Default::default() }
}

#[test]
fn shoot_until_killed() {
    use lansgibbing_server::protocol::MAX_HEALTH;
    let addr = start_server();
    let mut a = Client::connect(addr);
    let a_id = a.hello("a");
    let mut b = Client::connect(addr);
    let b_id = b.hello("b");

    a.wait_until(|c| c.latest_snapshot().is_some_and(|(_, _, e)| e.len() == 2));
    let (_, _, entities) = a.latest_snapshot().unwrap();
    let pos = |id| entities.iter().find(|e| e.player_id == id).unwrap().pos;
    let (pa, pb) = (pos(a_id), pos(b_id));
    // forward = (-sin yaw, 0, -cos yaw), so yaw = atan2(-dx, -dz).
    let yaw = (-(pb[0] - pa[0])).atan2(-(pb[2] - pa[2]));

    // Level shots from eye height go at the head.
    let shots_to_kill = u16::from(MAX_HEALTH).div_ceil(Weapon::Pistol.stats().headshot_damage) as usize;
    let killed = ServerMsg::Killed { killer: a_id, victim: b_id, cause: KillCause::Shot };
    a.play(0, click_at(yaw), |c| c.inbox.contains(&killed));
    let hits: Vec<(bool, Weapon)> = a
        .inbox
        .iter()
        .filter_map(|m| match m {
            ServerMsg::ShotFired { shooter, hit: Some(h), headshot, weapon, .. } if *shooter == a_id && *h == b_id => {
                Some((*headshot, *weapon))
            }
            _ => None,
        })
        .collect();
    assert_eq!(hits, vec![(true, Weapon::Pistol); shots_to_kill]);

    b.wait_until(|c| c.inbox.contains(&killed));
    b.wait_until(|c| c.latest_snapshot().is_some_and(|(_, _, e)| e.iter().any(|e| e.player_id == b_id && !e.alive && e.health == 0)));
}

#[test]
fn large_map_arrives_intact() {
    // ~2000 boxes is about 50 KB, so ENet has to fragment the MapData packet.
    let mut src = String::from("lansgibbing-map 1\nname big\nbounds -100 -100 100 100\nspawn 0 0 0 0\n");
    for i in 0..2000 {
        let x = 2 + (i % 40) * 2;
        let z = 2 + (i / 40) * 2;
        src.push_str(&format!("box {x} 0 {z} {}.5 1.25 {}.5\n", x, z));
    }
    assert!(src.len() > 40_000, "only {} bytes", src.len());
    let addr = start_server_with(&src);
    let mut c = Client::connect(addr);
    c.hello("ada");
    c.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::MapData { .. })));
    let got = c.inbox.iter().find_map(|m| match m {
        ServerMsg::MapData { hash, source, .. } => Some((*hash, source.clone())),
        _ => None,
    });
    assert_eq!(got, Some((fnv1a(&src), src)));
}

#[test]
fn rejects_duplicate_name() {
    let addr = start_server();
    let mut a = Client::connect(addr);
    a.hello("ada");
    let mut b = Client::connect(addr);
    b.send(&hello_msg(PROTOCOL_VERSION, "ADA", None, false, false));
    b.wait_until(|c| c.disconnected);
    assert_eq!(b.inbox, vec![ServerMsg::Reject(RejectReason::NameTaken)]);
}

#[test]
fn players_rename_themselves() {
    let db = TempDb::new("rename");
    let addr = start_server_full(OPEN_MAP, 20, Some(&db.0));
    let mut a = Client::connect(addr);
    let a_id = a.hello("ada");
    let mut b = Client::connect(addr);
    b.hello("bob");
    for (name, reason) in [("BOB", RejectReason::NameTaken), ("x (bot)", RejectReason::BadName), (" ", RejectReason::BadName)] {
        a.send(&ClientMsg::Rename { name: name.into() });
        a.wait_until(|c| c.inbox.contains(&ServerMsg::RenameRefused(reason)));
        a.take();
    }
    a.send(&ClientMsg::Rename { name: "lovelace".into() });
    let renamed = ServerMsg::PlayerRenamed { player_id: a_id, name: "lovelace".into() };
    a.wait_until(|c| c.inbox.contains(&renamed));
    b.wait_until(|c| c.inbox.contains(&renamed));
    assert!(!b.inbox.iter().any(|m| matches!(m, ServerMsg::RenameRefused(_))));
    // The database has the new name for the same player.
    let conn = rusqlite::Connection::open(&db.0).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let name: Option<String> = conn
            .query_row("SELECT name FROM players WHERE uuid IS NOT NULL ORDER BY id LIMIT 1", [], |r| r.get(0))
            .ok();
        if name.as_deref() == Some("lovelace") {
            break;
        }
        assert!(Instant::now() < deadline, "database name is {name:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn people_need_an_id_of_their_own() {
    let addr = start_server();
    let mut a = Client::connect(addr);
    a.hello("ada");
    let hello = |name: &str, id| ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        name: name.into(),
        colour: None,
        bot: false,
        spectator: false,
        id,
    };
    for (id, reason) in [(Some(uuid_of("ada")), RejectReason::IdTaken), (None, RejectReason::ProtocolError)] {
        let mut b = Client::connect(addr);
        b.send(&hello("bob", id));
        b.wait_until(|c| c.disconnected);
        assert_eq!(b.inbox, vec![ServerMsg::Reject(reason)]);
    }
}

/// A database file under the temp dir, deleted with its WAL files on drop.
struct TempDb(std::path::PathBuf);

impl TempDb {
    fn new(tag: &str) -> Self {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        Self(std::env::temp_dir().join(format!("lansgibbing-net-{tag}-{}-{n}.db", std::process::id())))
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

fn ratings(c: &Client) -> Option<Vec<(u8, u16)>> {
    c.inbox.iter().rev().find_map(|m| match m {
        ServerMsg::Scoreboard { rows, .. } => Some(rows.iter().map(|r| (r.player_id, r.rating)).collect()),
        _ => None,
    })
}

#[test]
fn round_result_updates_ratings_and_database() {
    let db = TempDb::new("rating");
    let addr = start_server_full(OPEN_MAP, 1, Some(&db.0));
    let mut a = Client::connect(addr);
    let a_id = a.hello("ada");
    let mut b = Client::connect(addr);
    let b_id = b.hello("bob");

    // Both start at 1000 once the database answers the join lookups.
    a.wait_until(|c| ratings(c).is_some_and(|r| r.len() == 2 && r.iter().all(|&(_, rating)| rating == 1000)));
    a.wait_until(|c| c.latest_snapshot().is_some_and(|(_, _, e)| e.len() == 2));
    let (_, _, entities) = a.latest_snapshot().unwrap();
    let pos = |id| entities.iter().find(|e| e.player_id == id).unwrap().pos;
    let (pa, pb) = (pos(a_id), pos(b_id));
    let yaw = (-(pb[0] - pa[0])).atan2(-(pb[2] - pa[2]));

    let killed = ServerMsg::Killed { killer: a_id, victim: b_id, cause: KillCause::Shot };
    a.play(0, click_at(yaw), |c| c.inbox.contains(&killed));
    // Score limit 1: that kill ends the round, and the saved result moves
    // the ratings by K/2 each way.
    a.wait_until(|c| ratings(c).is_some_and(|r| r.contains(&(a_id, 1016)) && r.contains(&(b_id, 984))));
    b.pump();

    let conn = rusqlite::Connection::open(&db.0).unwrap();
    let rows: Vec<(String, i64, f64)> = conn
        .prepare(
            "SELECT p.name, mp.score, mp.rating_after FROM match_players mp
             JOIN players p ON p.id = mp.player_id ORDER BY p.name",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows, vec![("ada".into(), 1, 1016.0), ("bob".into(), 0, 984.0)]);
    let (map, winner): (String, String) = conn
        .query_row("SELECT map, p.name FROM matches m JOIN players p ON p.id = m.winner_id", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((map.as_str(), winner.as_str()), ("open", "ada"));
}

/// A minimal HTTP/1.1 request. Returns the status code and body.
fn http(addr: SocketAddr, method: &str, path: &str, htmx: bool) -> (u16, String) {
    let headers: &[(&str, &str)] = if htmx { &[("HX-Request", "true")] } else { &[] };
    http_with(addr, method, path, headers, "")
}

fn http_with(addr: SocketAddr, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut extra = String::new();
    for (k, v) in headers {
        extra.push_str(&format!("{k}: {v}\r\n"));
    }
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let body = response.split_once("\r\n\r\n").map_or(String::new(), |(_, b)| b.to_string());
    (status, body)
}

/// Polls an admin page until `done` accepts its body.
fn wait_for_page(addr: SocketAddr, path: &str, done: impl Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let (status, body) = http(addr, "GET", path, false);
        if status == 200 && done(&body) {
            return body;
        }
        assert!(Instant::now() < deadline, "{path} never matched; last: {status} {body}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn admin_asks_for_its_password() {
    let (web, _link) = lansgibbing_server::admin::start("127.0.0.1:0", None, MAPS.into(), Some("hunter2".into())).unwrap();
    let get = |auth: &str| http_with(web, "GET", "/settings", &[("Authorization", auth)], "").0;
    assert_eq!(http(web, "GET", "/", false).0, 401);
    assert_eq!(get("Basic YWRtaW46d3Jvbmc="), 401); // admin:wrong
    assert_eq!(get("Basic YWRtaW46aHVudGVyMg=="), 200); // admin:hunter2
    assert_eq!(get("Basic Omh1bnRlcjI="), 200); // no user name
}

#[test]
fn admin_lists_and_kicks_players() {
    let (addr, http_addr) = start(OPEN_MAP, 20, None, true);
    let web = http_addr.unwrap();
    let mut a = Client::connect(addr);
    let a_id = a.hello("<ada>");
    let mut b = Client::connect(addr);
    b.hello("bob");

    // Names are escaped, and the page shows players as they join.
    let live = wait_for_page(web, "/live", |b| b.contains("bob"));
    assert!(live.contains("&lt;ada&gt;") && !live.contains("<ada>"), "{live}");
    let (status, page) = http(web, "GET", "/", false);
    assert_eq!(status, 200);
    assert!(page.contains("htmx.min.js") && page.contains("hx-get=\"/live\""));
    let (status, js) = http(web, "GET", "/htmx.min.js", false);
    assert_eq!((status, js.len()), (200, 50917));

    // Actions need the htmx header.
    let (status, _) = http(web, "POST", &format!("/kick/{a_id}"), false);
    assert_eq!(status, 403);
    assert!(!a.disconnected);

    let (status, flash) = http(web, "POST", &format!("/kick/{a_id}"), true);
    assert_eq!(status, 200);
    assert!(flash.contains("Kicked &lt;ada&gt;."), "{flash}");
    a.wait_until(|c| c.disconnected);
    assert!(a.inbox.contains(&ServerMsg::Reject(RejectReason::Kicked)), "{:?}", a.inbox);
    b.wait_until(|c| c.inbox.contains(&ServerMsg::PlayerLeft { player_id: a_id }));
    // The status was published before the reply, so the page already shows it.
    let (_, live) = http(web, "GET", "/live", false);
    assert!(!live.contains("ada"), "{live}");

    let (_, flash) = http(web, "POST", &format!("/kick/{a_id}"), true);
    assert!(flash.contains("No player"), "{flash}");
    // No database: history pages say so.
    let (status, body) = http(web, "GET", "/leaderboard", false);
    assert_eq!(status, 404);
    assert!(body.contains("No database"));
    assert_eq!(http(web, "GET", "/stats", false).0, 404);
}

#[test]
fn admin_ends_round_and_shows_history() {
    let db = TempDb::new("admin");
    let (addr, http_addr) = start(OPEN_MAP, 20, Some(&db.0), true);
    let web = http_addr.unwrap();
    let mut a = Client::connect(addr);
    a.hello("ada");
    let mut b = Client::connect(addr);
    b.hello("bob");
    wait_for_page(web, "/live", |b| b.contains("bob") && b.contains("1000"));

    let (_, flash) = http(web, "POST", "/end-round", true);
    assert!(flash.contains("Round ended."), "{flash}");
    a.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::MatchState { phase: 2, winner: None, .. })));
    let (_, flash) = http(web, "POST", "/end-round", true);
    assert!(flash.contains("already over"), "{flash}");
    let (_, live) = http(web, "GET", "/live", false);
    assert!(live.contains("Intermission, draw"), "{live}");

    // A 0-0 round between equals is a draw that leaves both at 1000.
    let rounds = wait_for_page(web, "/matches", |b| b.contains("/matches/1"));
    assert!(rounds.contains("draw"), "{rounds}");
    let round = http(web, "GET", "/matches/1", false).1;
    assert!(round.contains(r#"/players/1">ada<"#) && round.contains(r#"/players/2">bob<"#), "{round}");
    let board = http(web, "GET", "/leaderboard", false).1;
    assert!(board.contains("ada") && board.contains(">1000<"), "{board}");
    let (status, profile) = http(web, "GET", "/players/1", false);
    assert_eq!(status, 200);
    assert!(profile.contains("<h1>ada</h1>") && profile.contains("/matches/1"), "{profile}");
    assert!(profile.contains("Rivals") && profile.contains("<svg class=\"chart\""), "{profile}");
    assert_eq!(http(web, "GET", "/players/99", false).0, 404);
    assert_eq!(http(web, "GET", "/matches/99", false).0, 404);
    let (status, stats) = http(web, "GET", "/stats", false);
    assert_eq!(status, 200);
    assert!(stats.contains("<dt>Rounds</dt><dd>1</dd>") && stats.contains(r#"/players/1">ada<"#), "{stats}");
}

#[test]
fn the_rotation_moves_everyone_to_its_next_map_and_mode() {
    let map = std::sync::Arc::new(Map::parse(OPEN_MAP).unwrap());
    let duel = std::fs::read_to_string(format!("{MAPS}/duel.map")).unwrap();
    let rules = Rules { score_limit: 20, time_limit_ticks: 600 * TICK_RATE as u32, weapons: WeaponRules::default() };
    let mut game = Game::new(map.clone(), Box::new(FreeForAll(rules)), TICK_RATE as u32);
    let rotation = vec![(map, "free-for-all"), (std::sync::Arc::new(Map::parse(&duel).unwrap()), "team-deathmatch")];
    game.set_rotation(rotation, 1);
    let mut server = Server::bind("127.0.0.1:0", game, None).unwrap();
    let (web, link) = lansgibbing_server::admin::start("127.0.0.1:0", None, MAPS.into(), None).unwrap();
    server.set_admin(link);
    let addr = server.local_addr().unwrap();
    std::thread::spawn(move || server.run());

    let mut a = Client::connect(addr);
    a.hello("ada");
    let live = wait_for_page(web, "/live", |b| b.contains("ada"));
    assert!(live.contains("<dt>Next</dt><dd>duel in team-deathmatch</dd>"), "{live}");
    assert!(http(web, "POST", "/end-round", true).1.contains("Round ended."));
    a.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::MatchState { phase: PHASE_COUNTDOWN, .. })));
    let msgs = a.take();
    let round = &msgs[msgs.iter().rposition(|m| matches!(m, ServerMsg::MapData { .. })).unwrap()..];
    assert_eq!(
        round[0],
        ServerMsg::MapData { name: "duel".into(), mode: "team-deathmatch".into(), hash: fnv1a(&duel), source: duel }
    );
    assert!(round.iter().any(|m| matches!(m, ServerMsg::MatchState { phase: PHASE_COUNTDOWN, .. })), "{round:?}");
    let live = wait_for_page(web, "/live", |b| b.contains("<dt>Map</dt><dd>duel</dd>"));
    assert!(live.contains("<dt>Next</dt><dd>open in free-for-all</dd>"), "{live}");
}

#[test]
fn admin_starts_a_new_round_on_another_map() {
    let (addr, http_addr) = start(OPEN_MAP, 20, None, true);
    let web = http_addr.unwrap();
    let mut a = Client::connect(addr);
    let id = a.hello("ada");
    wait_for_page(web, "/live", |b| b.contains("ada"));

    // The live page shows the round's weapons and spawn rule.
    let live = http(web, "GET", "/live", false).1;
    assert!(live.contains("<dt>Primary weapon</dt><dd>pistol</dd>"), "{live}");
    assert_eq!(live.matches("In play</span>").count(), Weapon::ALL.len(), "{live}");

    // The form lists the maps folder with every weapon checked. The server's
    // map isn't a file there, so nothing is picked yet.
    let page = http(web, "GET", "/round", false).1;
    for map in ["arena", "duel", "ramps"] {
        assert!(page.contains(&format!(r#"<option value="{map}">"#)), "{page}");
    }
    assert!(page.contains(r#"<option value="">Pick a map</option>"#), "{page}");
    assert_eq!(page.matches(r#"name="weapon" value"#).count(), Weapon::ALL.len(), "{page}");
    assert_eq!(page.matches(r#"name="weapon" value="pistol" checked"#).count(), 1, "{page}");
    assert!(page.contains(r#"name="spawn" value="pistol" data-weapon checked"#), "{page}");

    let form = [("HX-Request", "true"), ("Content-Type", "application/x-www-form-urlencoded")];
    let post = |body: &str| http_with(web, "POST", "/new-round", &form, body).1;
    // A cross-site form can send this, but not the htmx header.
    let cross_site = http_with(web, "POST", "/new-round", &form[1..], "map=duel&weapon=rifle");
    assert_eq!(cross_site.0, 403);
    assert!(post("map=duel").contains("Pick at least one weapon."));
    assert!(post("map=..%2Fsecret&weapon=rifle").contains("Pick a map."));
    assert!(post("map=nope&weapon=rifle").contains("Can&#39;t load nope.map"));
    assert!(post("map=duel&weapon=rifle&spawn=sniper").contains("can&#39;t spawn with the sniper"));
    assert!(post("map=duel&weapon=rifle&spawn=laser").contains("Pick a spawn weapon."));
    assert!(post("map=duel&weapon=rifle&weapon=grenade&spawn=grenade").contains("Grenades are thrown"));
    assert!(!page.contains(r#"name="spawn" value="grenade""#), "{page}");

    let flash = post("map=duel&weapon=rifle");
    // The duel map's sniper and rocket spawners have nothing to hold.
    assert!(flash.contains("New round on duel with rifle. 2 weapon spawners stay empty"), "{flash}");
    let duel = std::fs::read_to_string(format!("{MAPS}/duel.map")).unwrap();
    a.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::Pickups { weapons, .. } if weapons.len() == 3)));
    // Everything about the new round comes after its map. The join's
    // messages are still in the inbox before it.
    let msgs = a.take();
    let round = &msgs[msgs.iter().rposition(|m| matches!(m, ServerMsg::MapData { .. })).unwrap()..];
    assert_eq!(
        round[0],
        ServerMsg::MapData { name: "duel".into(), mode: "free-for-all".into(), hash: fnv1a(&duel), source: duel.clone() }
    );
    assert!(round.iter().any(|m| matches!(m, ServerMsg::MatchState { phase: PHASE_COUNTDOWN, .. })), "{round:?}");
    let pickups =
        ServerMsg::Pickups { weapons: vec![Some(Weapon::Rifle), None, None], health: vec![], barrels: vec![] };
    assert!(round.contains(&pickups), "{round:?}");
    let spawn = round.iter().find_map(|m| match m {
        ServerMsg::Spawned { player_id, pos, .. } if *player_id == id => Some(*pos),
        _ => None,
    });
    let duel = Map::parse(&duel).unwrap();
    assert!(duel.spawns.iter().any(|s| Some(s.pos) == spawn), "{spawn:?}");
    // The pistol is out, so players spawn with the first weapon in.
    a.wait_until(|c| loadout(c, id).is_some());
    assert_eq!(loadout(&a, id), Some(([Some(Weapon::Rifle), None], 0)));

    // The page shows the new map and weapons, and the form starts from them.
    let live = http(web, "GET", "/live", false).1;
    assert!(live.contains("<dt>Map</dt><dd>duel</dd>"), "{live}");
    assert_eq!(live.matches("In play</span>").count(), 1, "{live}");
    let page = http(web, "GET", "/round", false).1;
    assert!(page.contains(r#"<option value="duel" selected>"#) && !page.contains("Pick a map"), "{page}");
    assert_eq!(page.matches(r#"name="weapon" value="rifle" checked"#).count(), 1, "{page}");
    assert_eq!(page.matches(r#"name="weapon" value="pistol" checked"#).count(), 0, "{page}");

    // The admin can turn random spawn weapons on, and they stay on.
    let flash = post("map=duel&weapon=rifle&weapon=rocket&spawn=random");
    assert!(flash.contains("Players spawn with a random weapon."), "{flash}");
    let live = http(web, "GET", "/live", false).1;
    assert!(live.contains("<dt>Primary weapon</dt><dd><span class=\"badge on\">Random</span></dd>"), "{live}");
    assert_eq!(live.matches("random primary").count(), 2, "{live}");
    assert!(post("map=duel&weapon=pistol").contains("Players spawn with a random weapon."));
    let page = http(web, "GET", "/round", false).1;
    assert!(page.contains(r#"name="spawn" value="random" checked"#), "{page}");

    // Someone joining now gets the new map.
    let mut b = Client::connect(addr);
    b.hello("bob");
    b.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::MapData { name, .. } if name == "duel")));

    // The form lists every mode, and switching puts the two on opposite teams.
    assert!(page.contains(r#"name="mode" value="free-for-all" checked"#), "{page}");
    assert!(post("map=duel&weapon=rifle&mode=capture").contains("Pick a mode."));
    let flash = post("map=duel&weapon=rifle&mode=team-deathmatch");
    assert!(flash.contains("The mode is now team-deathmatch."), "{flash}");
    b.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::MapData { mode, .. } if mode == "team-deathmatch")));
    b.wait_until(|c| {
        c.inbox.iter().any(|m| match m {
            ServerMsg::Scoreboard { rows, teams } => {
                let mut on: Vec<_> = rows.iter().map(|r| r.team).collect();
                on.sort();
                teams.len() == 2 && on == [Some(0), Some(1)]
            }
            _ => false,
        })
    });
    let live = http(web, "GET", "/live", false).1;
    assert!(live.contains("<dt>Mode</dt><dd>team-deathmatch</dd>") && live.contains("red team</dt>"), "{live}");
    let page = http(web, "GET", "/round", false).1;
    assert!(page.contains(r#"name="mode" value="team-deathmatch" checked"#), "{page}");

    // duel has no flags or points, so the objective modes can't start there.
    let flash = post("map=duel&weapon=rifle&mode=capture-the-flag");
    assert!(flash.contains("duel has no flag for each team"), "{flash}");
    let flash = post("map=duel&weapon=rifle&mode=conquest");
    assert!(flash.contains("duel has no points"), "{flash}");
    let live = http(web, "GET", "/live", false).1;
    assert!(live.contains("<dt>Mode</dt><dd>team-deathmatch</dd>"), "{live}");
}

#[test]
fn flooding_client_is_disconnected() {
    let addr = start_server();
    let mut calm = Client::connect(addr);
    calm.hello("calm");
    let mut c = Client::connect(addr);
    let id = c.hello("flood");
    // Two seconds' worth at once fits the burst allowance.
    for seq in 1..=60 {
        c.send(&ClientMsg::Input(Input { seq, ..Default::default() }));
    }
    std::thread::sleep(Duration::from_millis(300));
    c.pump();
    assert!(!c.disconnected);
    // Then a steady flood, the way a real one arrives. Sent all at once, the
    // kernel drops much of it when the server's socket buffer fills, and too
    // little gets through to count as flooding.
    let mut seq = 60;
    c.wait_until(|c| {
        if c.disconnected {
            return true;
        }
        for _ in 0..8 {
            seq += 1;
            c.send(&ClientMsg::Input(Input { seq, ..Default::default() }));
        }
        false
    });
    assert!(c.inbox.contains(&ServerMsg::Reject(RejectReason::ProtocolError)));
    calm.wait_until(|c| c.inbox.contains(&ServerMsg::PlayerLeft { player_id: id }));
    assert!(!calm.disconnected);
}

#[test]
fn colours_are_chosen_saved_and_restored() {
    let db = TempDb::new("colour");
    let addr = start_server_full(OPEN_MAP, 20, Some(&db.0));
    // The ID goes with the name ignoring case, so "ADA" is ada renamed.
    let hello = |c: &mut Client, name: &str, colour| {
        let id = Some(uuid_of(&name.to_lowercase()));
        c.send(&ClientMsg::Hello { version: PROTOCOL_VERSION, name: name.into(), colour, bot: false, spectator: false, id });
        c.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::Welcome { .. })));
    };
    let mut watcher = Client::connect(addr);
    hello(&mut watcher, "watcher", None);

    // A chosen colour goes to everyone straight away.
    let mut a = Client::connect(addr);
    hello(&mut a, "ada", Some(0x112233));
    let joined = |c: &Client| {
        c.inbox.iter().find_map(|m| match m {
            ServerMsg::PlayerJoined { name, colour, player_id } if name == "ada" => Some((*player_id, *colour)),
            _ => None,
        })
    };
    watcher.wait_until(|c| joined(c).is_some());
    let (a_id, colour) = joined(&watcher).unwrap();
    assert_eq!(colour, 0x112233);
    a.host.peer_mut(a.peer).disconnect(0);
    a.wait_until(|c| c.disconnected);
    watcher.wait_until(|c| c.inbox.contains(&ServerMsg::PlayerLeft { player_id: a_id }));
    watcher.take();

    // Rejoining without choosing, under another name, starts on the
    // default, then switches to the saved colour once the database answers.
    let mut a = Client::connect(addr);
    hello(&mut a, "ADA", None);
    a.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::PlayerColour { colour: 0x112233, .. })));
    let id = match a.inbox.iter().find(|m| matches!(m, ServerMsg::Welcome { .. })) {
        Some(&ServerMsg::Welcome { player_id: Some(player_id), .. }) => player_id,
        _ => unreachable!(),
    };
    assert!(a.inbox.contains(&ServerMsg::PlayerJoined {
        player_id: id,
        name: "ADA".into(),
        colour: DEFAULT_COLOURS[id as usize]
    }));
    watcher.wait_until(|c| c.inbox.contains(&ServerMsg::PlayerColour { player_id: id, colour: 0x112233 }));

    // A name with nothing saved keeps its default.
    let mut b = Client::connect(addr);
    hello(&mut b, "bob", None);
    std::thread::sleep(Duration::from_millis(200));
    b.pump();
    assert!(!b.inbox.iter().any(|m| matches!(m, ServerMsg::PlayerColour { player_id, .. } if *player_id != id)));
}

fn pickups(c: &Client) -> Option<Vec<Option<Weapon>>> {
    c.inbox.iter().rev().find_map(|m| match m {
        ServerMsg::Pickups { weapons, .. } => Some(weapons.clone()),
        _ => None,
    })
}

fn health_packs(c: &Client) -> Option<Vec<bool>> {
    c.inbox.iter().rev().find_map(|m| match m {
        ServerMsg::Pickups { health, .. } => Some(health.clone()),
        _ => None,
    })
}

/// Our weapons and the slot in hand, from the newest snapshot.
fn loadout(c: &Client, id: u8) -> Option<([Option<Weapon>; 2], u8)> {
    let (_, _, entities) = c.latest_snapshot()?;
    entities.iter().find(|e| e.player_id == id).map(|e| (e.weapons, e.active_slot))
}

#[test]
fn weapon_rules_pickups_and_swaps() {
    use lansgibbing_server::protocol::{BTN_INTERACT, BTN_SWAP};
    use Weapon::*;
    // The lone player spawns at (12, 0, 0), a metre from the rifle.
    let map = format!("{OPEN_MAP}weapon 12 0 1 rifle\nweapon 0 0 0 sniper\nweapon 0 0 5\n");
    let rules = WeaponRules { available: vec![Rifle, Pistol], spawn_weapon: SpawnWeapon::Fixed(Pistol), secondary: SpawnWeapon::Nothing };
    let (addr, _) = start_with_rules(&map, 20, None, false, rules);
    let mut c = Client::connect(addr);
    let id = c.hello("ada");

    // The sniper isn't in this game, so its spawner is empty, and the
    // random one has a pistol or a rifle.
    c.wait_until(|c| pickups(c).is_some());
    let first = pickups(&c).unwrap();
    assert!(first[..2] == [Some(Rifle), None] && matches!(first[2], Some(Rifle | Pistol)), "{first:?}");
    c.wait_until(|c| loadout(c, id).is_some());
    assert_eq!(loadout(&c, id), Some(([Some(Pistol), None], 0)));

    let seq = c.play(0, |_| Input { buttons: BTN_INTERACT, ..Default::default() }, |c| {
        loadout(c, id) == Some(([Some(Pistol), Some(Rifle)], 1))
    });
    c.wait_until(|c| pickups(c).is_some_and(|p| p[0].is_none()));
    // Swap needs a press, so let go of everything first.
    let seq = c.play(seq, |_| Input::default(), |_| true);
    c.play(seq, |_| Input { buttons: BTN_SWAP, ..Default::default() }, |c| {
        loadout(c, id) == Some(([Some(Pistol), Some(Rifle)], 0))
    });
}

#[test]
fn health_packs_heal_whoever_stands_on_them_when_hurt() {
    use lansgibbing_server::protocol::MAX_HEALTH;
    // The second player spawns at (-12, 0, 0), on the pack, and the first
    // at (12, 0, 0).
    let addr = start_server_with(&format!("{OPEN_MAP}health -12 0 0\n"));
    let mut a = Client::connect(addr);
    let a_id = a.hello("a");
    let mut b = Client::connect(addr);
    let b_id = b.hello("b");
    a.wait_until(|c| c.latest_snapshot().is_some_and(|(_, _, e)| e.len() == 2));
    // At full health they leave it there.
    assert_eq!(health_packs(&a), Some(vec![true]));

    // One pistol shot, at the body 24 m off.
    let pitch = (-0.9f32 / 24.0).atan();
    let yaw = std::f32::consts::FRAC_PI_2;
    let input = |seq| Input { yaw, pitch, buttons: if seq == 1 { BTN_FIRE | BTN_ZOOM } else { 0 }, ..Default::default() };
    a.play(0, input, |c| health_packs(c) == Some(vec![false]));
    let body_shot = |m: &ServerMsg| match m {
        ServerMsg::ShotFired { shooter, hit: Some(h), headshot, .. } => (*shooter, *h, *headshot) == (a_id, b_id, false),
        _ => false,
    };
    assert!(a.inbox.iter().any(body_shot), "{:?}", a.inbox);
    // It took the pack on the tick the shot hurt them, so no snapshot shows
    // the hurt.
    a.take();
    a.wait_until(|c| c.latest_snapshot().is_some());
    let (_, _, entities) = a.latest_snapshot().unwrap();
    let b_now = entities.iter().find(|e| e.player_id == b_id).unwrap();
    assert!(b_now.alive && b_now.health == MAX_HEALTH, "{b_now:?}");
}

fn barrels(c: &Client) -> Option<Vec<bool>> {
    c.inbox.iter().rev().find_map(|m| match m {
        ServerMsg::Pickups { barrels, .. } => Some(barrels.clone()),
        _ => None,
    })
}

#[test]
fn a_pistol_shot_blows_up_a_barrel() {
    // The lone player spawns at (12, 0, 0) facing -X, 6 m from the barrel
    // and out of its blast.
    let addr = start_server_with(&format!("{OPEN_MAP}barrel 6 0 0\n"));
    let mut c = Client::connect(addr);
    c.hello("ada");
    c.wait_until(|c| barrels(c).is_some());
    assert_eq!(barrels(&c), Some(vec![true]));
    let pitch = ((0.5 - lansgibbing_server::protocol::EYE_HEIGHT) / 6.0f32).atan();
    let yaw = std::f32::consts::FRAC_PI_2;
    let input = |seq| Input { yaw, pitch, buttons: if seq == 1 { BTN_FIRE | BTN_ZOOM } else { 0 }, ..Default::default() };
    c.play(0, input, |c| barrels(c) == Some(vec![false]));
    assert!(c.inbox.contains(&ServerMsg::BarrelExploded { barrel: 0, pos: [6.0, 0.5, 0.0] }), "{:?}", c.inbox);
    assert!(!c.inbox.iter().any(|m| matches!(m, ServerMsg::Killed { .. })), "{:?}", c.inbox);
}

fn vehicles(c: &Client) -> Option<Vec<lansgibbing_server::protocol::VehicleState>> {
    c.inbox.iter().rev().find_map(|m| match m {
        ServerMsg::Snapshot { vehicles, .. } => Some(vehicles.clone()),
        _ => None,
    })
}

/// The vehicle we're in and our seat, from the newest snapshot.
fn seat(c: &Client, id: u8) -> Option<(Option<u8>, u8)> {
    let (_, _, entities) = c.latest_snapshot()?;
    entities.iter().find(|e| e.player_id == id).map(|e| (e.vehicle, e.seat))
}

#[test]
fn getting_in_driving_and_getting_out() {
    use lansgibbing_server::protocol::{VehicleKind, BTN_INTERACT, VEHICLE_COLOUR};
    // The lone player spawns at (12, 0, 0), just behind a car facing -Z.
    let (addr, _) = start_with_rules(&format!("{OPEN_MAP}vehicle 12 0 -3 0\n"), 20, None, false, WeaponRules::default());
    let mut c = Client::connect(addr);
    let id = c.hello("ada");
    c.wait_until(|c| vehicles(c).is_some_and(|v| !v.is_empty()));
    let car = vehicles(&c).unwrap()[0];
    assert_eq!((car.id, car.kind, car.health, car.colour), (0, VehicleKind::Car, 500, VEHICLE_COLOUR));

    let seq = c.play(0, |_| Input { buttons: BTN_INTERACT, ..Default::default() }, |c| seat(c, id) == Some((Some(0), 0)));
    c.wait_until(|c| vehicles(c).is_some_and(|v| v[0].colour == DEFAULT_COLOURS[id as usize]));
    let seq = c.play(seq, |_| Input { move_y: 1.0, ..Default::default() }, |c| vehicles(c).is_some_and(|v| v[0].pos[2] < -10.0));
    let seq = c.play(seq, |_| Input::default(), |_| true);
    c.play(seq, |_| Input { buttons: BTN_INTERACT, ..Default::default() }, |c| seat(c, id) == Some((None, 0)));
}

/// The bots in the game, by name, going by the PlayerJoined and PlayerLeft
/// messages `c` has had.
fn bots(c: &Client) -> Vec<String> {
    let mut names = std::collections::BTreeMap::new();
    for m in &c.inbox {
        match m {
            ServerMsg::PlayerJoined { player_id, name, .. } => {
                names.insert(*player_id, name.clone());
            }
            ServerMsg::PlayerLeft { player_id } => {
                names.remove(player_id);
            }
            _ => {}
        }
    }
    names.into_values().filter(|n| is_bot_name(n)).collect()
}

#[test]
fn bots_fill_the_lobby_and_make_room() {
    let (addr, web) = start_with_bots(BotSettings { lobby: 3, skill: (10, 10) });
    // Nobody's playing, so no bots.
    std::thread::sleep(Duration::from_millis(200));
    assert!(wait_for_page(web, "/live", |_| true).contains("No one is playing"));

    let mut ada = Client::connect(addr);
    let ada_id = ada.hello("ada");
    ada.wait_until(|c| bots(c).len() == 2);
    let names = bots(&ada);
    assert_ne!(names[0], names[1]);
    wait_for_page(web, "/live", |b| b.matches(r#"<span class="badge">bot</span> skill 10<"#).count() == 2);
    // Bots of skill 10 soon find someone standing still in the open.
    ada.wait_secs(15, |c| c.inbox.iter().any(|m| matches!(m, ServerMsg::Killed { victim, .. } if *victim == ada_id)));

    // A person joining takes a bot's place, and one leaving gives it back.
    let mut bob = Client::connect(addr);
    bob.hello("bob");
    ada.wait_until(|c| bots(c).len() == 1);
    bob.leave();
    ada.wait_until(|c| bots(c).len() == 2);

    // Once nobody's left, nor are the bots.
    ada.leave();
    wait_for_page(web, "/live", |b| b.contains("No one is playing"));
}

#[test]
fn admin_changes_settings() {
    let (addr, web) = start_with_bots(BotSettings { lobby: 3, skill: (0, 0) });
    let page = http(web, "GET", "/settings", false).1;
    for field in [
        r#"name="lobby" type="number" min="0" max="32" value="3""#,
        r#"name="skill_max" type="number" min="0" max="10" value="0""#,
        r#"name="score_limit" type="number" min="0" max="32767" value="20""#,
    ] {
        assert!(page.contains(field), "{page}");
    }
    let mut ada = Client::connect(addr);
    ada.hello("ada");
    ada.wait_until(|c| bots(c).len() == 2);

    let form = [("HX-Request", "true"), ("Content-Type", "application/x-www-form-urlencoded")];
    let post = |lobby: &str, skill: (&str, &str), score_limit: &str| {
        let body = format!(
            "lobby={lobby}&skill_min={}&skill_max={}&score_limit={score_limit}&time_limit=600&intermission=10",
            skill.0, skill.1
        );
        http_with(web, "POST", "/settings", &form, &body).1
    };
    assert_eq!(http_with(web, "POST", "/settings", &form[1..], "lobby=1").0, 403);
    assert!(post("33", ("0", "0"), "20").contains("The lobby size is a number from 0 to 32."));
    assert!(post("many", ("0", "0"), "20").contains("The lobby size is a number from 0 to 32."));
    assert!(post("3", ("5", "4"), "20").contains("The lowest skill can&#39;t be over the highest."));

    // Fewer bots, and the ones left pick a skill from the new range at once.
    assert!(post("2", ("7", "7"), "20").contains("Settings saved."));
    ada.wait_until(|c| bots(c).len() == 1);
    wait_for_page(web, "/live", |b| b.contains("<dd>Fill to 2, skill 7</dd>") && b.contains("skill 7<"));

    // A new score limit reaches the players straight away.
    assert!(post("2", ("7", "7"), "5").contains("Settings saved."));
    ada.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::MatchState { score_limit: 5, .. })));

    assert!(post("0", ("7", "7"), "5").contains("Settings saved."));
    ada.wait_until(|c| bots(c).is_empty());
    assert!(wait_for_page(web, "/live", |_| true).contains("<dt>Bots</dt><dd>Off</dd>"));
}

#[test]
fn a_spectator_fills_the_lobby_with_bots_and_takes_no_place() {
    let (addr, web) = start_with_bots(BotSettings { lobby: 3, skill: (0, 0) });
    let mut eye = Client::connect(addr);
    eye.spectate("eye");
    eye.wait_secs(10, |c| bots(c).len() == 3);
    eye.leave();
    wait_for_page(web, "/live", |b| b.contains("No one is playing"));
}

#[test]
fn a_person_takes_a_bots_place_in_a_full_game() {
    let (addr, _) = start_with_bots(BotSettings { lobby: 32, skill: (0, 0) });
    let mut ada = Client::connect(addr);
    ada.hello("ada");
    ada.wait_secs(10, |c| bots(c).len() == 31);
    let mut bob = Client::connect(addr);
    let bob_id = bob.hello("bob");
    ada.wait_until(|c| bots(c).len() == 30);
    // Bob's ID is the one the dropped bot had.
    assert!(ada.inbox.iter().any(|m| matches!(m, ServerMsg::PlayerLeft { player_id } if *player_id == bob_id)));
}

#[test]
fn bot_names_end_in_bot_and_nobody_elses_do() {
    let addr = start_server();
    for (name, bot) in [("ada (bot)", false), ("ADA (BOT)", false), ("ada", true)] {
        let mut c = Client::connect(addr);
        c.send(&hello_msg(PROTOCOL_VERSION, name, None, bot, false));
        c.wait_until(|c| c.disconnected);
        assert_eq!(c.inbox, vec![ServerMsg::Reject(RejectReason::BadName)], "{name}");
    }
}

#[test]
fn bots_run_on_their_own_get_the_servers_skill() {
    // The server adds no bots of its own, but sets this one's skill.
    let (addr, web) = start_with_bots(BotSettings { lobby: 0, skill: (7, 7) });
    let mut ada = Client::connect(addr);
    ada.hello("ada");
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    std::thread::spawn(move || bot::run(socket, addr, &std::sync::atomic::AtomicBool::new(false), &NavCache::default()));
    ada.wait_until(|c| bots(c).len() == 1);
    wait_for_page(web, "/live", |b| b.contains(r#"<span class="badge">bot</span> skill 7<"#));
    // And it plays: walks about and turns.
    let id = ada.inbox.iter().find_map(|m| match m {
        ServerMsg::PlayerJoined { player_id, name, .. } if is_bot_name(name) => Some(*player_id),
        _ => None,
    });
    let pose = |c: &Client| {
        c.latest_snapshot().and_then(|(_, _, es)| es.into_iter().find(|e| Some(e.player_id) == id)).map(|e| (e.pos, e.yaw))
    };
    ada.wait_until(|c| pose(c).is_some());
    let start = pose(&ada).unwrap();
    ada.wait_secs(5, |c| pose(c).is_some_and(|(pos, yaw)| pos != start.0 && yaw != start.1));
}

#[test]
fn bots_stay_out_of_the_database() {
    let db = TempDb::new("bots");
    let bots_on = BotSettings { lobby: 2, skill: (0, 0) };
    let (addr, web) = start_full(OPEN_MAP, 20, Some(&db.0), true, WeaponRules::default(), bots_on);
    let mut ada = Client::connect(addr);
    ada.hello("ada");
    ada.wait_until(|c| bots(c).len() == 1);
    let (_, flash) = http(web.unwrap(), "POST", "/end-round", true);
    assert!(flash.contains("Round ended"), "{flash}");

    // The round is saved with ada alone, and the bot isn't a player.
    let conn = rusqlite::Connection::open(&db.0).unwrap();
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let deadline = Instant::now() + Duration::from_secs(3);
    while count("SELECT COUNT(*) FROM matches") == 0 {
        assert!(Instant::now() < deadline, "the round was never saved");
        std::thread::sleep(Duration::from_millis(20));
    }
    let names: Vec<String> =
        conn.prepare("SELECT name FROM players").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(names, ["ada"]);
    assert_eq!(count("SELECT COUNT(*) FROM match_players"), 1);
}
