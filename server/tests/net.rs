//! End-to-end tests: a real server on a loopback port, driven by rusty_enet
//! clients speaking the wire protocol.

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use lan_fps_server::protocol::{
    ClientMsg, Input, RejectReason, ServerMsg, CHANNEL_COUNT, CH_RELIABLE, CH_UNRELIABLE, MOVE_SPEED,
    PROTOCOL_VERSION,
};
use lan_fps_server::server::Server;
use rusty_enet::{Event, Host, HostSettings, Packet, PeerID};

fn start_server() -> SocketAddr {
    let server = Server::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    std::thread::spawn(move || server.run());
    addr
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

    fn wait_until(&mut self, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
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
        self.send(&ClientMsg::Hello { version: PROTOCOL_VERSION, name: name.into() });
        self.wait_until(|c| c.inbox.iter().any(|m| matches!(m, ServerMsg::Welcome { .. })));
        match self.inbox.iter().find(|m| matches!(m, ServerMsg::Welcome { .. })) {
            Some(&ServerMsg::Welcome { player_id, .. }) => player_id,
            _ => unreachable!(),
        }
    }

    fn take(&mut self) -> Vec<ServerMsg> {
        std::mem::take(&mut self.inbox)
    }

    fn latest_snapshot(&self) -> Option<(u32, u32, Vec<lan_fps_server::protocol::EntityState>)> {
        self.inbox.iter().rev().find_map(|m| match m {
            ServerMsg::Snapshot { tick, last_input_seq, entities } => Some((*tick, *last_input_seq, entities.clone())),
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
    assert!(msgs.contains(&ServerMsg::PlayerJoined { player_id: id, name: "ada".into() }), "{msgs:?}");

    c.wait_until(|c| c.latest_snapshot().is_some());
    let (_, ack, entities) = c.latest_snapshot().unwrap();
    assert_eq!(ack, 0);
    let start = entities.iter().find(|e| e.player_id == id).unwrap().pos;

    // One second of "forward" at yaw 0, one input per server tick.
    for seq in 1..=30 {
        c.send(&ClientMsg::Input(Input { seq, move_y: 1.0, ..Default::default() }));
        std::thread::sleep(Duration::from_secs_f64(1.0 / 30.0));
        c.pump();
    }
    c.wait_until(|c| c.latest_snapshot().is_some_and(|(_, ack, _)| ack == 30));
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
    assert!(b_msgs.contains(&ServerMsg::PlayerJoined { player_id: a_id, name: "a".into() }), "{b_msgs:?}");
    a.wait_until(|c| c.inbox.contains(&ServerMsg::PlayerJoined { player_id: b_id, name: "b".into() }));
    a.wait_until(|c| c.latest_snapshot().is_some_and(|(_, _, e)| e.len() == 2));

    b.host.peer_mut(b.peer).disconnect(0);
    b.wait_until(|c| c.disconnected);
    a.wait_until(|c| c.inbox.contains(&ServerMsg::PlayerLeft { player_id: b_id }));
}

#[test]
fn rejects_wrong_version() {
    let addr = start_server();
    let mut c = Client::connect(addr);
    c.send(&ClientMsg::Hello { version: PROTOCOL_VERSION + 1, name: "x".into() });
    c.wait_until(|c| c.disconnected);
    assert_eq!(c.inbox, vec![ServerMsg::Reject(RejectReason::VersionMismatch)]);
}

#[test]
fn rejects_bad_name() {
    let addr = start_server();
    let mut c = Client::connect(addr);
    c.send(&ClientMsg::Hello { version: PROTOCOL_VERSION, name: String::new() });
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
    let mut clients: Vec<_> = (0..lan_fps_server::protocol::MAX_PLAYERS)
        .map(|i| {
            let mut c = Client::connect(addr);
            c.hello(&format!("p{i}"));
            c
        })
        .collect();
    let mut extra = Client::connect(addr);
    extra.send(&ClientMsg::Hello { version: PROTOCOL_VERSION, name: "late".into() });
    extra.wait_until(|c| c.disconnected);
    assert_eq!(extra.inbox, vec![ServerMsg::Reject(RejectReason::ServerFull)]);
    clients.iter_mut().for_each(Client::pump);
}

#[test]
fn shoot_until_killed() {
    use lan_fps_server::protocol::{BTN_FIRE, MAX_HEALTH, WEAPON_DAMAGE};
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

    let shots_to_kill = MAX_HEALTH.div_ceil(WEAPON_DAMAGE) as u32;
    let killed = ServerMsg::Killed { killer: a_id, victim: b_id };
    let mut seq = 0;
    a.wait_until(|c| {
        seq += 1;
        c.send(&ClientMsg::Input(Input { seq, yaw, buttons: BTN_FIRE, ..Default::default() }));
        std::thread::sleep(Duration::from_secs_f64(1.0 / 30.0));
        c.inbox.contains(&killed)
    });
    let hits = a.inbox.iter().filter(|m| matches!(m, ServerMsg::ShotFired { shooter, hit: Some(h), .. } if *shooter == a_id && *h == b_id)).count();
    assert_eq!(hits as u32, shots_to_kill);

    b.wait_until(|c| c.inbox.contains(&killed));
    b.wait_until(|c| c.latest_snapshot().is_some_and(|(_, _, e)| e.iter().any(|e| e.player_id == b_id && !e.alive && e.health == 0)));
}
