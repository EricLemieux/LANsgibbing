//! ENet host plus the fixed-tick loop. Owns the Game; nothing else touches it.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusty_enet::consts::{PEER_PACKET_THROTTLE_INTERVAL, PEER_PACKET_THROTTLE_SCALE};
use rusty_enet::{EventNoRef, Host, HostSettings, Packet, PeerID};

use crate::admin::{self, Action, Command};
use crate::bot::{self, NavCache};
use crate::game::{Game, MatchEvent, Phase};
use crate::map::{fnv1a, Map};
use crate::mode::{self, ScoreRow, Side};
use crate::persist::{unix_now, Job, Persist, Reply, RoundPlayer, RoundRecord};
use crate::protocol::{
    is_bot_name, valid_name, ClientMsg, PlayerUuid, RejectReason, DEFAULT_COLOURS, ScoreEntry, ServerMsg, Weapon, CHANNEL_COUNT,
    CH_UNRELIABLE, HELLO_TIMEOUT_MS, MAX_CLIENT_PACKET, MAX_PLAYERS, MAX_SPECTATORS,
    PHASE_COUNTDOWN, PHASE_INTERMISSION, PHASE_PLAYING, PROTOCOL_VERSION, TEAMS, TICK_RATE,
};
use crate::rating::bot_rating;
use crate::rng::Rng;
use crate::sim::{GameEvent, SpawnWeapon, World};

/// Extra ENet slots beyond MAX_PLAYERS and MAX_SPECTATORS, so a client on a
/// full server gets a `Reject(ServerFull)` instead of a silent connection
/// timeout.
const SPARE_PEERS: usize = 4;
/// Ticks between admin status updates (3 a second).
const ADMIN_STATUS_TICKS: u32 = TICK_RATE as u32 / 3;
/// Per-connection packet allowance: a burst of 2 s of input, refilled at
/// twice the input rate. Packets past it are dropped.
const PACKET_BURST: f32 = 2.0 * TICK_RATE as f32;
const PACKET_RATE: f32 = 2.0 * TICK_RATE as f32;
/// Dropping more than this many packets from one connection within a second
/// (so sending at 4x the input rate or more) disconnects it.
const MAX_DROPPED_PER_SEC: u32 = 2 * TICK_RATE as u32;
/// A bot that ends this soon after starting couldn't join, so the next one
/// waits BOT_RETRY_TICKS rather than failing the same way every tick.
const BOT_FAILED_WITHIN: Duration = Duration::from_secs(2);
const BOT_RETRY_TICKS: u32 = 3 * TICK_RATE as u32;
/// Bots play somewhere in this range of skill unless told otherwise.
pub const DEFAULT_BOT_SKILL: (u8, u8) = (3, 8);
/// How the server fills its game with bots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BotSettings {
    /// While at least one person is playing, the server starts bots until
    /// there are this many players, and drops one whenever a person joins.
    /// 0 for no bots.
    pub lobby: usize,
    /// Every bot, the server's or not, plays at a skill picked at random
    /// from this range when it joins and at the start of every round.
    pub skill: (u8, u8),
}

impl Default for BotSettings {
    fn default() -> Self {
        Self { lobby: 0, skill: DEFAULT_BOT_SKILL }
    }
}

/// Token bucket for one connection's packets.
struct RateLimit {
    tokens: f32,
    last: Instant,
    dropped: u32,
    window_start: Instant,
}

#[derive(Debug, PartialEq)]
enum Verdict {
    Accept,
    Drop,
    Flooding,
}

impl RateLimit {
    fn new(now: Instant) -> Self {
        Self { tokens: PACKET_BURST, last: now, dropped: 0, window_start: now }
    }

    fn check(&mut self, now: Instant) -> Verdict {
        self.tokens = (self.tokens + (now - self.last).as_secs_f32() * PACKET_RATE).min(PACKET_BURST);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            return Verdict::Accept;
        }
        if now - self.window_start >= Duration::from_secs(1) {
            self.window_start = now;
            self.dropped = 0;
        }
        self.dropped += 1;
        if self.dropped > MAX_DROPPED_PER_SEC {
            Verdict::Flooding
        } else {
            Verdict::Drop
        }
    }
}

enum Conn {
    /// Connected, waiting for Hello.
    Pending { since: Instant },
    Joined { player_id: u8 },
    /// Watching: gets everything a player does, but isn't in the game.
    Spectating,
    /// Rejected; ignore everything until ENet finishes the disconnect.
    Closing,
}

pub struct Server {
    host: Host<UdpSocket>,
    game: Game,
    conns: HashMap<PeerID, Conn>,
    limits: HashMap<PeerID, RateLimit>,
    /// Built once per map, for joining players.
    map_data: ServerMsg,
    /// None runs without a database: no ratings, nothing saved.
    persist: Option<Persist>,
    /// Each person's ID by player ID. Bots have none.
    uuids: HashMap<u8, PlayerUuid>,
    /// Each person's row in the database's `players` by player ID, filled in
    /// as the database answers.
    db_ids: HashMap<u8, i64>,
    /// Ratings by player ID, filled in as the database answers.
    ratings: HashMap<u8, f64>,
    /// Model colour by player ID, and whether the player chose it in Hello.
    /// An unchosen colour is a default until the database answers.
    colours: HashMap<u8, (u32, bool)>,
    /// Wall-clock start of the current round, for the match record.
    round_started_at: i64,
    admin: Option<admin::Link>,
    bot_settings: BotSettings,
    /// Skill by player ID, for every player who joined as a bot.
    bot_skills: HashMap<u8, u8>,
    /// The bots this server started, oldest first.
    own_bots: Vec<bot::Running>,
    navs: Arc<NavCache>,
    rng: Rng,
    /// No bot starts before this tick.
    next_bot_start: u32,
}

impl Server {
    pub fn bind(addr: &str, game: Game, persist: Option<Persist>) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        let host = Host::new(
            socket,
            HostSettings {
                peer_limit: MAX_PLAYERS + MAX_SPECTATORS + SPARE_PEERS,
                channel_limit: CHANNEL_COUNT,
                ..Default::default()
            },
        )
        .map_err(|e| io::Error::other(format!("enet host: {e:?}")))?;
        Ok(Self {
            host,
            map_data: map_data(&game),
            game,
            conns: HashMap::new(),
            limits: HashMap::new(),
            persist,
            uuids: HashMap::new(),
            db_ids: HashMap::new(),
            ratings: HashMap::new(),
            colours: HashMap::new(),
            round_started_at: unix_now(),
            admin: None,
            bot_settings: BotSettings::default(),
            bot_skills: HashMap::new(),
            own_bots: Vec::new(),
            navs: Arc::new(NavCache::default()),
            rng: Rng::from_time(),
            next_bot_start: 0,
        })
    }

    /// Bots to fill the game with, and how good they are.
    pub fn set_bots(&mut self, settings: BotSettings) {
        self.bot_settings = settings;
    }

    /// Publishes a status straight away, so the admin's first page load has
    /// the map and weapons.
    pub fn set_admin(&mut self, link: admin::Link) {
        self.admin = Some(link);
        self.publish_admin_status();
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
                    self.limits.insert(peer, RateLimit::new(Instant::now()));
                }
                EventNoRef::Disconnect { peer, .. } => self.on_disconnect(peer),
                EventNoRef::Receive { peer, packet, .. } => {
                    let verdict = self.limits.get_mut(&peer).map_or(Verdict::Accept, |l| l.check(Instant::now()));
                    match verdict {
                        Verdict::Accept => self.on_packet(peer, packet.data()),
                        Verdict::Drop => {}
                        Verdict::Flooding => self.on_flooding(peer),
                    }
                }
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
            (Some(Conn::Pending { .. }), ClientMsg::Hello { version, name, colour, bot, spectator, id }) => {
                self.on_hello(peer, version, name, colour, bot, spectator, id)
            }
            (Some(Conn::Pending { .. }), ClientMsg::Input(_)) => self.reject(peer, RejectReason::ProtocolError),
            (Some(&Conn::Joined { player_id }), ClientMsg::Input(input)) => self.game.push_input(player_id, input),
            (Some(&Conn::Joined { player_id }), ClientMsg::Rename { name }) => self.on_rename(peer, player_id, name),
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_hello(
        &mut self,
        peer: PeerID,
        version: u16,
        name: String,
        colour: Option<u32>,
        bot: bool,
        spectator: bool,
        id: Option<PlayerUuid>,
    ) {
        if version != PROTOCOL_VERSION {
            return self.reject(peer, RejectReason::VersionMismatch);
        }
        if bot && spectator {
            return self.reject(peer, RejectReason::ProtocolError);
        }
        // "(bot)" on the end of a name means a bot, and only a bot.
        if !valid_name(&name) || is_bot_name(&name) != bot {
            return self.reject(peer, RejectReason::BadName);
        }
        if spectator {
            return self.on_spectate(peer, name);
        }
        // A person is their ID in the database. Bots have none.
        let id = match (bot, id) {
            (true, _) => None,
            (false, None) => return self.reject(peer, RejectReason::ProtocolError),
            (false, Some(id)) if self.uuids.values().any(|&u| u == id) => {
                return self.reject(peer, RejectReason::IdTaken);
            }
            (false, id) => id,
        };
        // Two players with one name would be hard to tell apart.
        if self.game.world.players().any(|(_, p)| p.name.eq_ignore_ascii_case(&name)) {
            return self.reject(peer, RejectReason::NameTaken);
        }
        let mut free = (0..MAX_PLAYERS as u8).find(|&id| self.game.world.player(id).is_none());
        // A person takes a bot's place in a full game.
        if free.is_none()
            && !bot
            && let Some(id) = self.bot_to_drop()
        {
            self.drop_bot(id);
            free = Some(id);
        }
        let Some(player_id) = free else {
            return self.reject(peer, RejectReason::ServerFull);
        };

        eprintln!("peer {} joined as player {player_id} {name:?}", peer.0);
        // add_player queues Spawned and Scoreboard events, which go out to
        // everyone, including this peer, on the next tick.
        self.game.add_player(player_id, name.clone());
        self.conns.insert(peer, Conn::Joined { player_id });
        self.colours.insert(player_id, (colour.unwrap_or(DEFAULT_COLOURS[player_id as usize]), colour.is_some()));
        self.game.world.set_colour(player_id, self.colour(player_id));
        // Bots have no rating or saved colour.
        if let Some(uuid) = id {
            self.uuids.insert(player_id, uuid);
            if let Some(persist) = &self.persist {
                let mode = self.game.mode_name().into();
                persist.send(Job::Join { slot: player_id, uuid, name: name.clone(), mode, colour });
            }
        }

        self.send(peer, &self.welcome(Some(player_id)));
        if bot {
            let skill = self.roll_skill();
            self.set_bot_skill(player_id, skill);
            self.send(peer, &ServerMsg::BotSkill { skill });
        }
        self.send_game(peer);
        let joined = ServerMsg::PlayerJoined { player_id, name, colour: self.colour(player_id) };
        for other in self.joined_peers().filter(|&p| p != peer).collect::<Vec<_>>() {
            self.send(other, &joined);
        }
    }

    /// A person's new name goes to everyone and the database, if it's valid
    /// and nobody else in the game has it. Bots keep theirs.
    fn on_rename(&mut self, peer: PeerID, player_id: u8, name: String) {
        let Some(&uuid) = self.uuids.get(&player_id) else { return };
        let refused = if !valid_name(&name) || is_bot_name(&name) {
            Some(RejectReason::BadName)
        } else if self.game.world.players().any(|(id, p)| id != player_id && p.name.eq_ignore_ascii_case(&name)) {
            Some(RejectReason::NameTaken)
        } else {
            None
        };
        if let Some(reason) = refused {
            return self.send(peer, &ServerMsg::RenameRefused(reason));
        }
        if self.game.world.player(player_id).is_some_and(|p| p.name == name) {
            return;
        }
        eprintln!("player {player_id} is now {name:?}");
        self.game.world.set_name(player_id, name.clone());
        if let Some(persist) = &self.persist {
            persist.send(Job::Rename { uuid, name: name.clone() });
        }
        let renamed = ServerMsg::PlayerRenamed { player_id, name };
        for other in self.joined_peers().collect::<Vec<_>>() {
            self.send(other, &renamed);
        }
    }

    /// Lets `peer` watch. Spectators take no player ID and their names
    /// needn't be unique, since they're never shown or saved.
    fn on_spectate(&mut self, peer: PeerID, name: String) {
        if self.conns.values().filter(|c| matches!(c, Conn::Spectating)).count() >= MAX_SPECTATORS {
            return self.reject(peer, RejectReason::ServerFull);
        }
        eprintln!("peer {} is spectating as {name:?}", peer.0);
        self.conns.insert(peer, Conn::Spectating);
        self.send(peer, &self.welcome(None));
        self.send_game(peer);
        // A player gets one on the tick after joining, with their Spawned.
        self.send(peer, &self.scoreboard());
    }

    /// What a peer needs once welcomed: the map, the round, the pickups and
    /// everyone in the game.
    fn send_game(&mut self, peer: PeerID) {
        self.send(peer, &self.map_data.clone());
        self.send(peer, &self.match_state());
        self.send(peer, &pickups_msg(&self.game.world));
        let roster: Vec<_> = self
            .game
            .world
            .players()
            .map(|(id, p)| ServerMsg::PlayerJoined { player_id: id, name: p.name.clone(), colour: self.colour(id) })
            .collect();
        for msg in &roster {
            self.send(peer, msg);
        }
    }

    fn on_disconnect(&mut self, peer: PeerID) {
        self.limits.remove(&peer);
        let conn = self.conns.remove(&peer);
        eprintln!("peer {} disconnected", peer.0);
        if let Some(Conn::Joined { player_id }) = conn {
            self.remove_player(player_id);
        }
    }

    /// Takes a player out of the game and tells everyone still joined.
    fn remove_player(&mut self, player_id: u8) {
        self.game.remove_player(player_id);
        self.uuids.remove(&player_id);
        self.db_ids.remove(&player_id);
        self.ratings.remove(&player_id);
        self.colours.remove(&player_id);
        self.bot_skills.remove(&player_id);
        let left = ServerMsg::PlayerLeft { player_id };
        for other in self.joined_peers().collect::<Vec<_>>() {
            self.send(other, &left);
        }
    }

    fn on_flooding(&mut self, peer: PeerID) {
        match self.conns.get(&peer) {
            Some(&Conn::Joined { player_id }) => {
                eprintln!("peer {} is flooding; disconnecting player {player_id}", peer.0);
                self.reject(peer, RejectReason::ProtocolError);
                self.remove_player(player_id);
            }
            Some(Conn::Pending { .. } | Conn::Spectating) => {
                eprintln!("peer {} is flooding", peer.0);
                self.reject(peer, RejectReason::ProtocolError);
            }
            _ => {}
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

        self.run_admin_commands();
        self.manage_bots();
        self.game.step();

        let peers: Vec<_> = self.joined_peers().collect();
        let mut scores_changed = self.poll_persist();
        let mut pickups_changed = false;
        let mut round_started = false;
        for event in self.game.drain_events() {
            let msg = match event {
                // Like scores, pickups go out once per tick at most.
                MatchEvent::World(GameEvent::Pickups) => {
                    pickups_changed = true;
                    continue;
                }
                MatchEvent::World(event) => event_msg(event).expect("only Pickups has no message"),
                MatchEvent::Objective(event) => ServerMsg::Objective(event),
                MatchEvent::Phase => {
                    if self.game.phase() == Phase::Playing {
                        self.round_started_at = unix_now();
                        round_started = true;
                    }
                    self.match_state()
                }
                MatchEvent::RoundOver { winner, rows } => {
                    self.save_round(winner, rows);
                    continue;
                }
                // Ahead of the new round's spawns and pickups, as in
                // new_round. Ratings are per mode, so another mode looks
                // them up again.
                MatchEvent::MapChanged { mode_changed } => {
                    eprintln!("rotation: {} in {}", self.game.world.map.name, self.game.mode_name());
                    if mode_changed {
                        self.ratings.clear();
                        self.lookup_ratings();
                    }
                    self.map_data = map_data(&self.game);
                    self.map_data.clone()
                }
                // Several score changes in one tick go out as one Scoreboard.
                MatchEvent::Scores => {
                    scores_changed = true;
                    continue;
                }
            };
            for &peer in &peers {
                self.send(peer, &msg);
            }
        }
        if scores_changed {
            let board = self.scoreboard();
            for &peer in &peers {
                self.send(peer, &board);
            }
        }
        if pickups_changed {
            let pickups = pickups_msg(&self.game.world);
            for &peer in &peers {
                self.send(peer, &pickups);
            }
        }
        // Every bot plays the new round at a new skill.
        if round_started {
            self.reroll_bot_skills();
        }

        let entities = self.game.world.snapshot();
        let vehicles = self.game.world.vehicle_states();
        let objectives = self.game.objectives();
        let grenades = self.game.world.grenades();
        let tick = self.game.world.tick;
        for peer in self.joined_peers().collect::<Vec<_>>() {
            let player = match self.conns.get(&peer) {
                Some(&Conn::Joined { player_id }) => self.game.world.player(player_id),
                _ => None,
            };
            let last_input_seq = player.map_or(0, |p| p.last_input_seq);
            let snapshot = ServerMsg::Snapshot {
                tick,
                last_input_seq,
                entities: entities.clone(),
                vehicles: vehicles.clone(),
                objectives: objectives.clone(),
                grenades: grenades.clone(),
            };
            self.send(peer, &snapshot);
        }
        if tick.is_multiple_of(ADMIN_STATUS_TICKS) {
            self.publish_admin_status();
        }
        self.host.flush();
    }

    /// Starts or drops bots so that, while at least one person is playing or
    /// watching, there are `lobby` players. Bots that joined by themselves
    /// count as players; only the server's own come and go. With no people
    /// left, the server's bots all leave.
    fn manage_bots(&mut self) {
        let tick = self.game.world.tick;
        let (finished, running): (Vec<_>, Vec<_>) = self.own_bots.drain(..).partition(|b| b.finished());
        self.own_bots = running;
        if finished.iter().any(|b| b.started.elapsed() < BOT_FAILED_WITHIN) {
            self.next_bot_start = tick + BOT_RETRY_TICKS;
        }

        let (mut people, mut guests) = (0, 0);
        let watching = self.conns.values().any(|c| matches!(c, Conn::Spectating));
        for (peer, id) in self.joined() {
            if !self.bot_skills.contains_key(&id) {
                people += 1;
            } else if self.own_bot(peer).is_none() {
                guests += 1;
            }
        }
        let lobby = self.bot_settings.lobby.min(MAX_PLAYERS);
        let want = if people == 0 && !watching { 0 } else { lobby.saturating_sub(people + guests) };
        while self.own_bots.len() > want {
            // One in the game, if any, or else one still joining.
            match self.joined().filter(|&(peer, _)| self.own_bot(peer).is_some()).map(|(_, id)| id).max() {
                Some(id) => self.drop_bot(id),
                None => self.own_bots.pop().unwrap().stop(),
            }
        }
        if self.own_bots.len() < want && tick >= self.next_bot_start {
            let Ok(addr) = self.local_addr() else { return };
            // A server on every address takes bots on loopback.
            let server = match addr.ip() {
                IpAddr::V4(ip) if ip.is_unspecified() => SocketAddr::new(Ipv4Addr::LOCALHOST.into(), addr.port()),
                IpAddr::V6(ip) if ip.is_unspecified() => SocketAddr::new(Ipv6Addr::LOCALHOST.into(), addr.port()),
                _ => addr,
            };
            for _ in self.own_bots.len()..want {
                match bot::spawn(server, self.navs.clone()) {
                    Ok(b) => self.own_bots.push(b),
                    Err(e) => {
                        eprintln!("can't start a bot: {e}");
                        self.next_bot_start = tick + BOT_RETRY_TICKS;
                        break;
                    }
                }
            }
        }
    }

    /// The index in `own_bots` of the bot connected as `peer`, if the server
    /// started it.
    fn own_bot(&self, peer: PeerID) -> Option<usize> {
        let addr = self.host.peer(peer).address()?;
        self.own_bots.iter().position(|b| b.addr == addr)
    }

    /// The bot to make room for a person: the newest of the server's own,
    /// or else any.
    fn bot_to_drop(&self) -> Option<u8> {
        let bots = self.joined().filter(|(_, id)| self.bot_skills.contains_key(id));
        bots.max_by_key(|&(peer, id)| (self.own_bot(peer).map(|i| i + 1), id)).map(|(_, id)| id)
    }

    /// Takes a bot out of the game now. One of the server's own also stops.
    fn drop_bot(&mut self, player_id: u8) {
        eprintln!("dropping bot player {player_id}");
        let own = self.joined().find(|&(_, id)| id == player_id).and_then(|(peer, _)| self.own_bot(peer));
        if let Some(i) = own {
            self.own_bots.remove(i).stop();
        }
        let _ = self.kick(player_id, RejectReason::Kicked);
    }

    /// Sends every bot in the game a new skill. Teams were already picked
    /// for the round with the old ones.
    fn reroll_bot_skills(&mut self) {
        for (peer, id) in self.joined().filter(|(_, id)| self.bot_skills.contains_key(id)).collect::<Vec<_>>() {
            let skill = self.roll_skill();
            self.set_bot_skill(id, skill);
            self.send(peer, &ServerMsg::BotSkill { skill });
        }
    }

    fn set_bot_skill(&mut self, player_id: u8, skill: u8) {
        self.bot_skills.insert(player_id, skill);
        self.game.set_strength(player_id, bot_rating(skill));
    }

    fn roll_skill(&mut self) -> u8 {
        let (lo, hi) = self.bot_settings.skill;
        self.rng.range(lo.min(hi) as u32, hi.max(lo) as u32) as u8
    }

    /// Applies admin actions before the game steps, so their events go out
    /// this tick. Each reply is sent after the new status is published, so
    /// the admin page's refresh already shows the change.
    fn run_admin_commands(&mut self) {
        let mut done = Vec::new();
        while let Some(Command { action, reply }) = self.admin.as_ref().and_then(|a| a.try_recv()) {
            let result = match action {
                Action::Kick(player_id) => self.kick(player_id, RejectReason::Kicked).map(|name| format!("Kicked {name}.")),
                Action::EndRound => {
                    if !matches!(self.game.phase(), Phase::Intermission { .. }) {
                        self.game.end_round();
                        Ok("Round ended.".to_string())
                    } else {
                        Err("The round is already over.".to_string())
                    }
                }
                Action::NewRound { map, mode, weapons, spawn } => self.new_round(map, mode, weapons, spawn),
                Action::Settings(settings) => Ok(self.apply_settings(settings)),
            };
            eprintln!("admin: {}", result.as_ref().unwrap_or_else(|e| e));
            done.push((reply, result));
        }
        if !done.is_empty() {
            self.publish_admin_status();
            for (reply, result) in done {
                let _ = reply.send(result);
            }
        }
    }

    /// Starts a round on `map` now and sends everyone its `MapData`, ahead of
    /// this tick's spawns and pickups. In another mode, everyone's rating is
    /// that mode's, so it's looked up again. Returns the admin's message, or
    /// why the mode can't be played on `map`.
    fn new_round(
        &mut self,
        map: Arc<Map>,
        mode: Option<&str>,
        weapons: Vec<Weapon>,
        spawn: Option<SpawnWeapon>,
    ) -> Result<String, String> {
        mode::check(mode.unwrap_or(self.game.mode_name()), &map)?;
        let names: Vec<_> = weapons.iter().map(|w| w.name()).collect();
        let mut message = format!("New round on {} with {}.", map.name, names.join(", "));
        let switching = mode.is_some_and(|m| m != self.game.mode_name());
        if let Some(mode) = mode.filter(|_| switching) {
            message.push_str(&format!(" The mode is now {mode}."));
        }
        match map.weapons.iter().filter(|s| s.weapon.is_some_and(|w| !weapons.contains(&w))).count() {
            0 => {}
            1 => message.push_str(" 1 weapon spawner stays empty, since its weapon is off."),
            n => message.push_str(&format!(" {n} weapon spawners stay empty, since their weapons are off.")),
        }
        self.game.new_round(map, weapons, spawn, mode);
        if switching {
            self.ratings.clear();
            self.lookup_ratings();
        }
        match self.game.weapons().spawn_weapon {
            SpawnWeapon::Random => message.push_str(" Players spawn with a random weapon."),
            SpawnWeapon::Nothing => message.push_str(" Players spawn empty-handed."),
            SpawnWeapon::Fixed(w) => message.push_str(&format!(" Players spawn with the {}.", w.name())),
        }
        if let SpawnWeapon::Fixed(w) = self.game.weapons().secondary {
            message.push_str(&format!(" Their secondary is the {}.", w.name()));
        }
        self.map_data = map_data(&self.game);
        let msg = self.map_data.clone();
        for peer in self.joined_peers().collect::<Vec<_>>() {
            self.send(peer, &msg);
        }
        Ok(message)
    }

    /// Applies the admin's settings. Bots get a new skill if the range
    /// changed, and everyone a new `MatchState` if the limits did. Returns
    /// the admin's message.
    fn apply_settings(&mut self, s: admin::Settings) -> String {
        let mut message = "Settings saved.".to_string();
        if s.bot_skill != self.bot_settings.skill {
            self.bot_settings.skill = s.bot_skill;
            self.reroll_bot_skills();
        }
        self.bot_settings.lobby = s.lobby.min(MAX_PLAYERS);
        let ticks = TICK_RATE as u32;
        let (time_limit, intermission) = (s.time_limit_secs * ticks, s.intermission_secs * ticks);
        let limits = (self.game.score_limit(), self.game.time_limit_ticks(), self.game.intermission_ticks());
        if limits != (s.score_limit, time_limit, intermission) {
            if self.game.set_limits(s.score_limit, time_limit, intermission) {
                message.push_str(" The round is past the new limits, so it ends now.");
            }
            let msg = self.match_state();
            for peer in self.joined_peers().collect::<Vec<_>>() {
                self.send(peer, &msg);
            }
        }
        message
    }

    /// Asks the database for every person's rating in the current mode.
    /// Bots have none.
    fn lookup_ratings(&self) {
        let Some(persist) = &self.persist else { return };
        for (&slot, &uuid) in &self.uuids {
            let Some(p) = self.game.world.player(slot) else { continue };
            let mode = self.game.mode_name().into();
            persist.send(Job::Join { slot, uuid, name: p.name.clone(), mode, colour: None });
        }
    }

    /// Disconnects a player with `reason`. Returns their name.
    fn kick(&mut self, player_id: u8, reason: RejectReason) -> Result<String, String> {
        let Some(name) = self.game.world.player(player_id).map(|p| p.name.clone()) else {
            return Err(format!("No player {player_id}."));
        };
        let Some(peer) = self.joined().find(|&(_, id)| id == player_id).map(|(peer, _)| peer) else {
            return Err(format!("No connection for player {player_id}."));
        };
        // reject() marks the connection Closing, so the disconnect event that
        // follows won't remove the player a second time.
        self.reject(peer, reason);
        self.remove_player(player_id);
        Ok(name)
    }

    fn publish_admin_status(&self) {
        let Some(admin) = &self.admin else { return };
        let winner_name = |side| match side {
            Side::Player(id) => self.game.world.player(id).map(|p| p.name.clone()),
            Side::Team(t) => Some(format!("the {} team", TEAMS[t as usize].0)),
        };
        let mut players = self
            .joined()
            .filter_map(|(peer, id)| {
                let p = self.game.world.player(id)?;
                let row = self.game.scores.get(&id).copied().unwrap_or_default();
                let peer = self.host.peer(peer);
                Some(admin::PlayerStatus {
                    id,
                    name: p.name.clone(),
                    team: row.team,
                    score: row.score,
                    kills: row.kills,
                    deaths: row.deaths,
                    rating: self.ratings.get(&id).copied(),
                    db_id: self.db_ids.get(&id).copied(),
                    colour: self.colour(id),
                    ping_ms: peer.round_trip_time().as_millis() as u32,
                    addr: peer.address().map_or_else(String::new, |a| a.to_string()),
                    alive: p.alive,
                    health: p.health,
                    bot_skill: self.bot_skills.get(&id).copied(),
                })
            })
            .collect::<Vec<_>>();
        players.sort_by_key(|p| (p.team, std::cmp::Reverse(p.score), p.id));
        let tick = self.game.world.tick;
        admin.publish(admin::Status {
            map: self.game.world.map.name.clone(),
            mode: self.game.mode_name().into(),
            next: self.game.next_in_rotation().map(|(map, mode)| (map.to_string(), mode.to_string())),
            weapons: self.game.weapons().available.clone(),
            spawn_weapon: self.game.weapons().spawn_weapon,
            secondary: self.game.weapons().secondary,
            intermission: match self.game.phase() {
                Phase::Countdown | Phase::Playing => None,
                Phase::Intermission { winner } => Some(winner.and_then(winner_name)),
            },
            secs_left: self.game.phase_ends_at().saturating_sub(tick) / TICK_RATE as u32,
            score_limit: self.game.score_limit(),
            team_scores: self.game.team_scores().to_vec(),
            settings: admin::Settings {
                lobby: self.bot_settings.lobby,
                bot_skill: self.bot_settings.skill,
                score_limit: self.game.score_limit(),
                time_limit_secs: self.game.time_limit_ticks() / TICK_RATE as u32,
                intermission_secs: self.game.intermission_ticks() / TICK_RATE as u32,
            },
            players,
        });
    }

    fn welcome(&self, player_id: Option<u8>) -> ServerMsg {
        ServerMsg::Welcome { player_id, tick_rate: TICK_RATE, server_tick: self.game.world.tick }
    }

    fn match_state(&self) -> ServerMsg {
        let (phase, winner) = match self.game.phase() {
            Phase::Countdown => (PHASE_COUNTDOWN, None),
            Phase::Playing => (PHASE_PLAYING, None),
            Phase::Intermission { winner } => (PHASE_INTERMISSION, winner),
        };
        ServerMsg::MatchState {
            phase,
            ends_at_tick: self.game.phase_ends_at(),
            score_limit: self.game.score_limit(),
            winner: match winner {
                Some(Side::Player(id)) => Some(id),
                _ => None,
            },
            winning_team: match winner {
                Some(Side::Team(t)) => Some(t),
                _ => None,
            },
        }
    }

    fn scoreboard(&self) -> ServerMsg {
        scoreboard_msg(&self.game, &self.ratings)
    }

    fn save_round(&mut self, winner: Option<Side>, rows: Vec<(u8, String, ScoreRow)>) {
        let Some(persist) = &self.persist else { return };
        // Bots aren't in the database: they have no ratings, and a round
        // one wins is saved without a winner.
        let rows: Vec<_> = rows.into_iter().filter_map(|(id, name, r)| Some((id, self.uuids.get(&id)?, name, r))).collect();
        if rows.is_empty() {
            return;
        }
        let name_of = |id| rows.iter().find(|(i, _, _, _)| *i == id).map(|(_, _, n, _)| n.clone());
        persist.send(Job::Round(RoundRecord {
            map: self.game.world.map.name.clone(),
            mode: self.game.mode_name().into(),
            started_at: self.round_started_at,
            ended_at: unix_now(),
            winner: match winner {
                Some(Side::Player(id)) => name_of(id),
                _ => None,
            },
            winning_team: match winner {
                Some(Side::Team(t)) => Some(t),
                _ => None,
            },
            players: rows
                .iter()
                .map(|(_, uuid, name, r)| RoundPlayer {
                    uuid: Some(**uuid),
                    name: name.clone(),
                    team: r.team,
                    kills: r.kills,
                    deaths: r.deaths,
                    score: r.score,
                    shots: r.shots,
                    hits: r.hits,
                    headshots: r.headshots,
                })
                .collect(),
        }));
    }

    /// Applies database replies. Returns true if any rating changed. A reply
    /// for a player ID whose occupant has since changed is ignored.
    fn poll_persist(&mut self) -> bool {
        let Some(persist) = &self.persist else { return false };
        let mut changed = false;
        let mut recoloured = Vec::new();
        while let Some(reply) = persist.try_recv() {
            match reply {
                Reply::Joined { slot, uuid, db_id, rating, colour } => {
                    if self.uuids.get(&slot) == Some(&uuid) {
                        self.db_ids.insert(slot, db_id);
                        self.ratings.insert(slot, rating);
                        self.game.set_strength(slot, rating);
                        changed = true;
                        // A player who didn't choose gets their saved colour.
                        if let (Some(saved), Some(&(current, false))) = (colour, self.colours.get(&slot))
                            && saved != current
                        {
                            recoloured.push((slot, saved));
                        }
                    }
                }
                Reply::RoundSaved { ratings } => {
                    for (name, rating) in ratings {
                        let slot = self.game.world.players().find(|(_, p)| p.name == name).map(|(id, _)| id);
                        if let Some(slot) = slot {
                            self.ratings.insert(slot, rating);
                            self.game.set_strength(slot, rating);
                            changed = true;
                        }
                    }
                }
            }
        }
        for (player_id, colour) in recoloured {
            self.colours.insert(player_id, (colour, false));
            self.game.world.set_colour(player_id, colour);
            let msg = ServerMsg::PlayerColour { player_id, colour };
            for peer in self.joined_peers().collect::<Vec<_>>() {
                self.send(peer, &msg);
            }
        }
        changed
    }

    fn colour(&self, player_id: u8) -> u32 {
        self.colours.get(&player_id).map_or(DEFAULT_COLOURS[player_id as usize], |&(c, _)| c)
    }

    /// Every player's connection, with their ID.
    fn joined(&self) -> impl Iterator<Item = (PeerID, u8)> + '_ {
        self.conns.iter().filter_map(|(&peer, c)| match c {
            Conn::Joined { player_id } => Some((peer, *player_id)),
            _ => None,
        })
    }

    /// Everyone who gets the game's messages: players and spectators.
    fn joined_peers(&self) -> impl Iterator<Item = PeerID> + '_ {
        self.conns.iter().filter(|(_, c)| matches!(c, Conn::Joined { .. } | Conn::Spectating)).map(|(&peer, _)| peer)
    }

    fn send(&mut self, peer: PeerID, msg: &ServerMsg) {
        let data = msg.encode();
        let packet = if msg.channel() == CH_UNRELIABLE { Packet::unreliable(data) } else { Packet::reliable(data) };
        if let Err(e) = self.host.peer_mut(peer).send(msg.channel(), &packet) {
            eprintln!("send to peer {} failed: {e:?}", peer.0);
        }
    }
}

/// What every weapon spawner holds and which health packs and barrels are
/// there.
pub(crate) fn pickups_msg(world: &World) -> ServerMsg {
    ServerMsg::Pickups { weapons: world.pickups(), health: world.health_packs(), barrels: world.barrels() }
}

/// Everyone's scores and teams, with their `ratings` where known.
pub(crate) fn scoreboard_msg(game: &Game, ratings: &HashMap<u8, f64>) -> ServerMsg {
    let rows = game
        .scores
        .iter()
        .map(|(&player_id, r)| ScoreEntry {
            player_id,
            score: r.score,
            kills: r.kills,
            deaths: r.deaths,
            rating: ratings.get(&player_id).map_or(0, |&r| r.round().clamp(0.0, u16::MAX as f64) as u16),
            team: r.team,
        })
        .collect();
    ServerMsg::Scoreboard { rows, teams: game.team_scores().to_vec() }
}

/// The message that tells clients about a world event. Pickups has none:
/// the server sends one `Pickups` (`pickups_msg`) for all of a tick's.
pub(crate) fn event_msg(event: GameEvent) -> Option<ServerMsg> {
    Some(match event {
        GameEvent::Shot { shooter, weapon, origin, end, hit, headshot, vehicle } => {
            ServerMsg::ShotFired { shooter, origin, end, hit, headshot, weapon, vehicle }
        }
        GameEvent::Killed { killer, victim, cause } => ServerMsg::Killed { killer, victim, cause },
        GameEvent::VehicleDestroyed { vehicle, pos } => ServerMsg::VehicleDestroyed { vehicle, pos },
        GameEvent::RocketFired { rocket, shooter, tick, origin, dir, speed } => {
            ServerMsg::RocketFired { rocket, shooter, tick, origin, dir, speed }
        }
        GameEvent::RocketExploded { rocket, pos, hit } => ServerMsg::RocketExploded { rocket, pos, hit },
        GameEvent::BarrelExploded { barrel, pos } => ServerMsg::BarrelExploded { barrel, pos },
        GameEvent::GrenadeExploded { grenade, pos, hit } => ServerMsg::GrenadeExploded { grenade, pos, hit },
        GameEvent::Spawned { player, pos, yaw } => ServerMsg::Spawned { player_id: player, pos, yaw },
        GameEvent::Pickups => return None,
    })
}

fn map_data(game: &Game) -> ServerMsg {
    let map = &game.world.map;
    ServerMsg::MapData {
        name: map.name.clone(),
        mode: game.mode_name().into(),
        hash: fnv1a(&map.source),
        source: map.source.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_allows_input_rate_and_bursts_but_not_floods() {
        let start = Instant::now();
        let mut l = RateLimit::new(start);
        // Ten seconds at the input rate, all accepted.
        for i in 0..TICK_RATE as u32 * 10 {
            let now = start + Duration::from_secs_f64(i as f64 / TICK_RATE as f64);
            assert_eq!(l.check(now), Verdict::Accept);
        }
        // A burst lands in one instant: the bucket covers 2 s of input,
        // drops the next MAX_DROPPED_PER_SEC, then calls it flooding.
        let now = start + Duration::from_secs(20);
        let packets = PACKET_BURST as usize + MAX_DROPPED_PER_SEC as usize + 10;
        let verdicts: Vec<_> = (0..packets).map(|_| l.check(now)).collect();
        let accepted = verdicts.iter().filter(|v| **v == Verdict::Accept).count();
        assert_eq!(accepted, PACKET_BURST as usize);
        assert_eq!(verdicts[PACKET_BURST as usize + MAX_DROPPED_PER_SEC as usize - 1], Verdict::Drop);
        assert_eq!(verdicts[PACKET_BURST as usize + MAX_DROPPED_PER_SEC as usize], Verdict::Flooding);
    }
}
