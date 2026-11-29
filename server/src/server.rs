//! ENet host plus the fixed-tick loop. Owns the World; nothing else touches it.

use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use rusty_enet::consts::{PEER_PACKET_THROTTLE_INTERVAL, PEER_PACKET_THROTTLE_SCALE};
use rusty_enet::{EventNoRef, Host, HostSettings, Packet, PeerID};

use crate::protocol::{
    valid_name, ClientMsg, RejectReason, ServerMsg, CHANNEL_COUNT, CH_UNRELIABLE, HELLO_TIMEOUT_MS,
    MAX_CLIENT_PACKET, MAX_PLAYERS, PROTOCOL_VERSION, TICK_RATE,
};
use crate::sim::{GameEvent, World};

/// Extra ENet slots beyond MAX_PLAYERS, so a client on a full server gets a
/// `Reject(ServerFull)` instead of a silent connection timeout.
const SPARE_PEERS: usize = 4;

enum Conn {
    /// Connected, waiting for Hello.
    Pending { since: Instant },
    Joined { player_id: u8 },
    /// Rejected; ignore everything until ENet finishes the disconnect.
    Closing,
}

pub struct Server {
    host: Host<UdpSocket>,
    world: World,
    conns: HashMap<PeerID, Conn>,
}

impl Server {
    pub fn bind(addr: &str) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        let host = Host::new(
            socket,
            HostSettings {
                peer_limit: MAX_PLAYERS + SPARE_PEERS,
                channel_limit: CHANNEL_COUNT,
                ..Default::default()
            },
        )
        .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("enet host: {e:?}")))?;
        Ok(Self { host, world: World::default(), conns: HashMap::new() })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.host.socket().local_addr()
    }

    pub fn run(mut self) -> ! {
        let period = Duration::from_secs_f64(1.0 / TICK_RATE as f64);
        let mut next = Instant::now() + period;
        loop {
            self.pump();
            let now = Instant::now();
            if now >= next {
                self.tick();
                next += period;
                // After a long stall, resync instead of running a burst of ticks.
                if now > next + period * 5 {
                    eprintln!("tick loop fell behind by {:?}; resyncing", now - next);
                    next = now + period;
                }
            } else {
                std::thread::sleep((next - now).min(Duration::from_millis(1)));
            }
        }
    }

    fn pump(&mut self) {
        loop {
            let event = match self.host.service() {
                Ok(Some(e)) => e.no_ref(),
                Ok(None) => break,
                Err(e) => {
                    eprintln!("enet service error: {e:?}");
                    break;
                }
            };
            match event {
                EventNoRef::Connect { peer, .. } => {
                    eprintln!("peer {} connected from {:?}", peer.0, self.host.peer(peer).address());
                    // ENet's throttle drops unreliable packets when RTT jitters,
                    // which loses inputs even on loopback. Pin it at 100% with
                    // zero deceleration. ENet forwards this to the client too, so
                    // it covers both directions.
                    self.host.peer_mut(peer).set_throttle(PEER_PACKET_THROTTLE_INTERVAL, PEER_PACKET_THROTTLE_SCALE, 0);
                    self.conns.insert(peer, Conn::Pending { since: Instant::now() });
                }
                EventNoRef::Disconnect { peer, .. } => self.on_disconnect(peer),
                EventNoRef::Receive { peer, packet, .. } => self.on_packet(peer, packet.data()),
            }
        }
    }

    fn on_packet(&mut self, peer: PeerID, data: &[u8]) {
        if data.len() > MAX_CLIENT_PACKET {
            return;
        }
        let Ok(msg) = ClientMsg::decode(data) else {
            if matches!(self.conns.get(&peer), Some(Conn::Pending { .. })) {
                self.reject(peer, RejectReason::ProtocolError);
            }
            return;
        };
        match (self.conns.get(&peer), msg) {
            (Some(Conn::Pending { .. }), ClientMsg::Hello { version, name }) => self.on_hello(peer, version, name),
            (Some(Conn::Pending { .. }), ClientMsg::Input(_)) => self.reject(peer, RejectReason::ProtocolError),
            (Some(&Conn::Joined { player_id }), ClientMsg::Input(input)) => self.world.push_input(player_id, input),
            _ => {}
        }
    }

    fn on_hello(&mut self, peer: PeerID, version: u16, name: String) {
        if version != PROTOCOL_VERSION {
            return self.reject(peer, RejectReason::VersionMismatch);
        }
        if !valid_name(&name) {
            return self.reject(peer, RejectReason::BadName);
        }
        let Some(player_id) = (0..MAX_PLAYERS as u8).find(|&id| self.world.player(id).is_none()) else {
            return self.reject(peer, RejectReason::ServerFull);
        };

        eprintln!("peer {} joined as player {player_id} {name:?}", peer.0);
        self.world.add_player(player_id, name.clone());
        self.conns.insert(peer, Conn::Joined { player_id });

        self.send(peer, &ServerMsg::Welcome { player_id, tick_rate: TICK_RATE, server_tick: self.world.tick });
        let roster: Vec<_> = self
            .world
            .players()
            .map(|(id, p)| ServerMsg::PlayerJoined { player_id: id, name: p.name.clone() })
            .collect();
        for msg in &roster {
            self.send(peer, msg);
        }
        let joined = ServerMsg::PlayerJoined { player_id, name };
        for other in self.joined_peers().filter(|&p| p != peer).collect::<Vec<_>>() {
            self.send(other, &joined);
        }
    }

    fn on_disconnect(&mut self, peer: PeerID) {
        let conn = self.conns.remove(&peer);
        eprintln!("peer {} disconnected", peer.0);
        if let Some(Conn::Joined { player_id }) = conn {
            self.world.remove_player(player_id);
            let left = ServerMsg::PlayerLeft { player_id };
            for other in self.joined_peers().collect::<Vec<_>>() {
                self.send(other, &left);
            }
        }
    }

    fn reject(&mut self, peer: PeerID, reason: RejectReason) {
        eprintln!("rejecting peer {}: {reason:?}", peer.0);
        self.send(peer, &ServerMsg::Reject(reason));
        // disconnect_later flushes queued reliable packets (the Reject) first.
        self.host.peer_mut(peer).disconnect_later(reason as u32);
        self.conns.insert(peer, Conn::Closing);
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let timeout = Duration::from_millis(HELLO_TIMEOUT_MS);
        let stale: Vec<_> = self
            .conns
            .iter()
            .filter(|(_, c)| matches!(c, Conn::Pending { since } if now - *since > timeout))
            .map(|(&p, _)| p)
            .collect();
        for peer in stale {
            self.reject(peer, RejectReason::ProtocolError);
        }

        self.world.step();

        let peers: Vec<_> = self.joined_peers().collect();
        for event in self.world.drain_events() {
            let msg = match event {
                GameEvent::Shot { shooter, origin, end, hit } => ServerMsg::ShotFired { shooter, origin, end, hit },
                GameEvent::Killed { killer, victim } => ServerMsg::Killed { killer, victim },
            };
            for &peer in &peers {
                self.send(peer, &msg);
            }
        }

        let entities = self.world.snapshot();
        let tick = self.world.tick;
        for (peer, player_id) in self.joined().collect::<Vec<_>>() {
            let last_input_seq = self.world.player(player_id).map_or(0, |p| p.last_input_seq);
            self.send(peer, &ServerMsg::Snapshot { tick, last_input_seq, entities: entities.clone() });
        }
        self.host.flush();
    }

    fn joined(&self) -> impl Iterator<Item = (PeerID, u8)> + '_ {
        self.conns.iter().filter_map(|(&peer, c)| match c {
            Conn::Joined { player_id } => Some((peer, *player_id)),
            _ => None,
        })
    }

    fn joined_peers(&self) -> impl Iterator<Item = PeerID> + '_ {
        self.joined().map(|(peer, _)| peer)
    }

    fn send(&mut self, peer: PeerID, msg: &ServerMsg) {
        let data = msg.encode();
        let packet = if msg.channel() == CH_UNRELIABLE { Packet::unreliable(data) } else { Packet::reliable(data) };
        if let Err(e) = self.host.peer_mut(peer).send(msg.channel(), &packet) {
            eprintln!("send to peer {} failed: {e:?}", peer.0);
        }
    }
}
