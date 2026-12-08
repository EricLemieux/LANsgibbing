//! Bots playing a `Game` with no network in between. They get the messages
//! the server would send them, built the same way, so a minute of play
//! takes a moment. The bot tests and `ladder` use it.

use std::collections::HashMap;
use std::sync::Arc;

use super::{Brain, Nav};
use crate::game::{Game, MatchEvent};
use crate::protocol::{Input, ServerMsg};
use crate::server::{event_msg, pickups_msg, scoreboard_msg};

pub struct Offline {
    pub game: Game,
    brains: Vec<Brain>,
    seq: u32,
}

impl Offline {
    /// Adds a bot per `(name, skill)` to `game`, as players 0, 1 and so on.
    /// Bot `i` plays with the seed `seed + i`.
    pub fn new(mut game: Game, nav: Arc<Nav>, bots: &[(String, u8)], seed: u64) -> Self {
        let map = game.world.map.clone();
        let mut brains = Vec::new();
        for (i, (name, skill)) in bots.iter().enumerate() {
            game.add_player(i as u8, name.clone());
            let mut b = Brain::new(i as u8, *skill, seed.wrapping_add(i as u64));
            b.set_map(map.clone());
            b.set_nav(nav.clone());
            b.handle(&pickups_msg(&game.world));
            brains.push(b);
        }
        Self { game, brains, seq: 0 }
    }

    /// One tick: the game steps, every bot hears what happened in it and a
    /// snapshot, and sends its input for the next. Returns the event
    /// messages the bots heard, in order.
    pub fn step(&mut self) -> Vec<ServerMsg> {
        let game = &mut self.game;
        game.step();
        let mut scores = false;
        let mut msgs: Vec<_> = game
            .drain_events()
            .into_iter()
            .filter_map(|e| match e {
                MatchEvent::World(e) => event_msg(e),
                MatchEvent::Objective(e) => Some(ServerMsg::Objective(e)),
                MatchEvent::Scores => {
                    scores = true;
                    None
                }
                _ => None,
            })
            .collect();
        // Like the server, one Scoreboard for all of a tick's changes. Bots
        // have no ratings.
        if scores {
            msgs.push(scoreboard_msg(game, &HashMap::new()));
        }
        let events = msgs.len();
        msgs.push(pickups_msg(&game.world));
        let (entities, vehicles) = (game.world.snapshot(), game.world.vehicle_states());
        let (objectives, grenades) = (game.objectives(), game.world.grenades());
        msgs.push(ServerMsg::Snapshot { tick: game.world.tick, last_input_seq: 0, entities, vehicles, objectives, grenades });
        self.seq += 1;
        for (i, b) in self.brains.iter_mut().enumerate() {
            msgs.iter().for_each(|m| b.handle(m));
            game.push_input(i as u8, Input { seq: self.seq, ..b.think() });
        }
        msgs.truncate(events);
        msgs
    }
}
