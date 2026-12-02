//! Rounds and scoring on top of the World. Owns the World and the active
//! GameMode.

use std::sync::Arc;

use crate::map::Map;
use crate::mode::{GameMode, RoundEnd, ScoreRow, Scores};
use crate::protocol::{Input, Weapon};
use crate::sim::{GameEvent, SpawnWeapon, WeaponRules, World};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Playing,
    /// Between rounds. Players can move and shoot, but shots do no damage.
    Intermission { winner: Option<u8> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatchEvent {
    World(GameEvent),
    /// `Game::scores` changed.
    Scores,
    /// `Game::phase` changed.
    Phase,
    /// A round just ended. Rows are everyone present at the end, with their
    /// final scores, by player ID.
    RoundOver { winner: Option<u8>, rows: Vec<(u8, String, ScoreRow)> },
}

pub struct Game {
    pub world: World,
    pub scores: Scores,
    mode: Box<dyn GameMode>,
    phase: Phase,
    phase_started: u32,
    intermission_ticks: u32,
    /// The mode's spawn weapon at startup. Kept so that a round without it
    /// can fall back to another weapon, and a later round with it goes back.
    spawn_weapon: SpawnWeapon,
    events: Vec<MatchEvent>,
}

impl Game {
    pub fn new(map: Arc<Map>, mode: Box<dyn GameMode>, intermission_ticks: u32) -> Self {
        Self {
            world: World::new(map, mode.weapons().clone()),
            scores: Scores::new(),
            spawn_weapon: mode.weapons().spawn_weapon,
            mode,
            phase: Phase::Playing,
            phase_started: 0,
            intermission_ticks,
            events: Vec::new(),
        }
    }

    pub fn mode_name(&self) -> &'static str {
        self.mode.name()
    }

    pub fn weapons(&self) -> &WeaponRules {
        self.mode.weapons()
    }

    pub fn score_limit(&self) -> i16 {
        self.mode.score_limit()
    }

    pub fn time_limit_ticks(&self) -> u32 {
        self.mode.time_limit_ticks()
    }

    pub fn intermission_ticks(&self) -> u32 {
        self.intermission_ticks
    }

    /// Changes the limits from now on, the round or intermission under way
    /// included. Returns true if the round is already past them, in which
    /// case it ends, scored, on the next step.
    pub fn set_limits(&mut self, score_limit: i16, time_limit_ticks: u32, intermission_ticks: u32) -> bool {
        self.mode.set_limits(score_limit, time_limit_ticks);
        self.intermission_ticks = intermission_ticks;
        let elapsed = self.world.tick.wrapping_sub(self.phase_started);
        self.phase == Phase::Playing && self.mode.round_end(&self.scores, elapsed).is_some()
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Server tick when the current round or intermission ends.
    pub fn phase_ends_at(&self) -> u32 {
        let length = match self.phase {
            Phase::Playing => self.mode.time_limit_ticks(),
            Phase::Intermission { .. } => self.intermission_ticks,
        };
        self.phase_started.wrapping_add(length)
    }

    pub fn add_player(&mut self, id: u8, name: String) {
        self.world.add_player(id, name);
        self.scores.insert(id, ScoreRow::default());
        self.forward_world_events();
        self.events.push(MatchEvent::Scores);
    }

    pub fn remove_player(&mut self, id: u8) {
        self.world.remove_player(id);
        self.scores.remove(&id);
        self.events.push(MatchEvent::Scores);
    }

    pub fn push_input(&mut self, id: u8, input: Input) {
        self.world.push_input(id, input);
    }

    pub fn drain_events(&mut self) -> Vec<MatchEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn step(&mut self) {
        self.world.step();
        self.forward_world_events();

        let elapsed = self.world.tick.wrapping_sub(self.phase_started);
        match self.phase {
            Phase::Playing => {
                if let Some(end) = self.mode.round_end(&self.scores, elapsed) {
                    self.finish_round(end);
                }
            }
            Phase::Intermission { .. } => {
                if elapsed >= self.intermission_ticks {
                    self.start_round();
                }
            }
        }
    }

    /// Starts a new round on `map` with `weapons` in play, straight away. A
    /// round in progress ends there and isn't scored. `spawn`, if set,
    /// replaces the startup spawn weapon for this round and later ones.
    /// Players spawn with that weapon if it's one of `weapons`, or else the
    /// first of them.
    pub fn new_round(&mut self, map: Arc<Map>, weapons: Vec<Weapon>, spawn: Option<SpawnWeapon>) {
        if let Some(spawn) = spawn {
            self.spawn_weapon = spawn;
        }
        let spawn_weapon = match self.spawn_weapon {
            SpawnWeapon::Fixed(w) if !weapons.contains(&w) => {
                weapons.first().map_or(SpawnWeapon::Nothing, |&w| SpawnWeapon::Fixed(w))
            }
            w => w,
        };
        let rules = WeaponRules { available: weapons, spawn_weapon };
        self.mode.set_weapons(rules.clone());
        self.world.change_map(map, rules);
        self.start_round();
    }

    /// Scores back to zero, everyone respawned, every spawner filled and
    /// every vehicle back at its spawner.
    fn start_round(&mut self) {
        self.scores.values_mut().for_each(|row| *row = ScoreRow::default());
        self.events.push(MatchEvent::Scores);
        self.world.respawn_all();
        self.world.reset_pickups();
        self.world.reset_vehicles();
        self.forward_world_events();
        self.world.damage_enabled = true;
        self.set_phase(Phase::Playing);
    }

    /// Ends the current round now, scored as if the time limit had run out.
    /// Does nothing during intermission.
    pub fn end_round(&mut self) {
        if self.phase == Phase::Playing {
            let end = self.mode.round_end(&self.scores, u32::MAX).unwrap_or(RoundEnd::Draw);
            self.finish_round(end);
        }
    }

    fn finish_round(&mut self, end: RoundEnd) {
        let winner = match end {
            RoundEnd::Winner(id) => Some(id),
            RoundEnd::Draw => None,
        };
        let rows = self
            .scores
            .iter()
            .filter_map(|(&id, &row)| Some((id, self.world.player(id)?.name.clone(), row)))
            .collect();
        self.events.push(MatchEvent::RoundOver { winner, rows });
        self.set_phase(Phase::Intermission { winner });
        self.world.damage_enabled = false;
    }

    fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.phase_started = self.world.tick;
        self.events.push(MatchEvent::Phase);
    }

    /// Moves World events into ours, counting kills, and shots during a
    /// round, on the way.
    fn forward_world_events(&mut self) {
        for event in self.world.drain_events() {
            if let GameEvent::Shot { shooter, hit, headshot, .. } = event
                && self.phase == Phase::Playing
                && let Some(row) = self.scores.get_mut(&shooter)
            {
                row.shots = row.shots.saturating_add(1);
                row.hits = row.hits.saturating_add(hit.is_some() as u16);
                row.headshots = row.headshots.saturating_add(headshot as u16);
            }
            if let GameEvent::Killed { killer, victim, .. } = event {
                if let Some(row) = self.scores.get_mut(&victim) {
                    row.deaths = row.deaths.saturating_add(1);
                }
                if killer != victim && let Some(row) = self.scores.get_mut(&killer) {
                    row.kills = row.kills.saturating_add(1);
                }
                self.mode.on_kill(&mut self.scores, killer, victim);
                self.events.push(MatchEvent::Scores);
            }
            self.events.push(MatchEvent::World(event));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mode::Deathmatch;
    use crate::protocol::{Input, Weapon, BTN_FIRE, BTN_INTERACT, MAX_HEALTH, RESPAWN_TICKS};
    use crate::sim::WeaponRules;

    /// Two spawns 10 m apart on the Z axis, facing each other, and a rifle
    /// next to the first.
    const DUEL_MAP: &str = "\
lansgibbing-map 1
name duel
bounds -20 -20 20 20
spawn 0 0 5 0
spawn 0 0 -5 3.14159265
weapon 0 0 4 rifle
";

    /// Intermission outlasts RESPAWN_TICKS so tests can respawn inside it.
    fn game(score_limit: i16, time_limit_ticks: u32) -> Game {
        let map = Arc::new(Map::parse(DUEL_MAP).unwrap());
        let mode = Deathmatch { score_limit, time_limit_ticks, weapons: WeaponRules::default() };
        let mut g = Game::new(map, Box::new(mode), RESPAWN_TICKS * 2);
        g.add_player(0, "a".into());
        g.add_player(1, "b".into());
        g.drain_events();
        g
    }

    /// Player 0 clicks their pistol at player 1 until they die.
    fn kill(g: &mut Game, seq: &mut u32) {
        for i in 0..20 {
            *seq += 1;
            let buttons = if i % 2 == 0 { BTN_FIRE } else { 0 };
            g.push_input(0, Input { seq: *seq, buttons, ..Default::default() });
            g.step();
            if !g.world.player(1).unwrap().alive {
                return;
            }
        }
        panic!("player 1 survived");
    }

    fn wait_for_respawn(g: &mut Game) {
        while !g.world.player(1).unwrap().alive {
            g.step();
        }
    }

    #[test]
    fn kills_score_and_end_the_round() {
        let mut g = game(2, 10_000);
        let mut seq = 0;
        kill(&mut g, &mut seq);
        assert_eq!(g.scores[&0], ScoreRow { kills: 1, deaths: 0, score: 1, shots: 1, hits: 1, headshots: 1 });
        assert_eq!(g.scores[&1], ScoreRow { kills: 0, deaths: 1, ..Default::default() });
        assert_eq!(g.phase(), Phase::Playing);

        wait_for_respawn(&mut g);
        kill(&mut g, &mut seq);
        assert_eq!(g.phase(), Phase::Intermission { winner: Some(0) });
        let events = g.drain_events();
        assert!(events.contains(&MatchEvent::Phase));
        assert!(events.contains(&MatchEvent::RoundOver {
            winner: Some(0),
            rows: vec![
                (0, "a".into(), ScoreRow { kills: 2, deaths: 0, score: 2, shots: 2, hits: 2, headshots: 2 }),
                (1, "b".into(), ScoreRow { kills: 0, deaths: 2, ..Default::default() }),
            ],
        }));

        // No damage during intermission.
        wait_for_respawn(&mut g);
        assert_eq!(g.phase(), Phase::Intermission { winner: Some(0) }, "intermission ended before the respawn");
        // Click until the pistol is done waiting after the last kill.
        let mut shot = false;
        for i in 0..=Weapon::Pistol.stats().fire_interval {
            seq += 1;
            let buttons = if i % 2 == 0 { BTN_FIRE } else { 0 };
            g.push_input(0, Input { seq, buttons, ..Default::default() });
            g.step();
            shot |= g.drain_events().iter().any(|e| matches!(e, MatchEvent::World(GameEvent::Shot { shooter: 0, .. })));
        }
        assert!(shot);
        assert_eq!(g.world.player(1).unwrap().health, MAX_HEALTH);
        // Nor are shots counted.
        assert_eq!(g.scores[&0].shots, 2);
    }

    #[test]
    fn intermission_resets_scores_and_respawns() {
        let mut g = game(1, 10_000);
        let mut seq = 0;
        kill(&mut g, &mut seq);
        let ends = g.phase_ends_at();
        while g.world.tick + 1 < ends {
            g.step();
        }
        assert!(matches!(g.phase(), Phase::Intermission { .. }));
        g.drain_events();
        g.step();
        assert_eq!(g.phase(), Phase::Playing);
        assert!(g.scores.values().all(|r| *r == ScoreRow::default()));
        let events = g.drain_events();
        let spawned = events.iter().filter(|e| matches!(e, MatchEvent::World(GameEvent::Spawned { .. }))).count();
        assert_eq!(spawned, 2);
        assert!(g.world.damage_enabled);
    }

    #[test]
    fn new_round_refills_weapon_spawners() {
        let mut g = game(10, 10_000);
        g.push_input(0, Input { seq: 1, buttons: BTN_INTERACT, ..Default::default() });
        g.step();
        assert_eq!(g.world.pickups(), vec![None]);
        assert_eq!(g.world.player(0).unwrap().weapons, [Some(Weapon::Pistol), Some(Weapon::Rifle)]);
        g.end_round();
        while matches!(g.phase(), Phase::Intermission { .. }) {
            g.step();
        }
        assert_eq!(g.world.pickups(), vec![Some(Weapon::Rifle)]);
        assert_eq!(g.world.player(0).unwrap().weapons, [Some(Weapon::Pistol), None]);
        assert!(g.drain_events().contains(&MatchEvent::World(GameEvent::Pickups)));
    }

    /// Spawns 20 m apart on the X axis, a sniper and a random spawner.
    const OTHER_MAP: &str = "\
lansgibbing-map 1
name other
bounds -20 -20 20 20
spawn 10 0 0 1.5708
spawn -10 0 0 -1.5708
weapon 0 0 3 sniper
weapon 0 0 -3
";

    #[test]
    fn new_round_moves_everyone_to_another_map_unscored() {
        let mut g = game(10, 10_000);
        let mut seq = 0;
        kill(&mut g, &mut seq);
        g.drain_events();
        let other = Arc::new(Map::parse(OTHER_MAP).unwrap());
        g.new_round(other.clone(), vec![Weapon::Rifle, Weapon::Sniper], None);

        assert_eq!(g.world.map.name, "other");
        assert_eq!(g.phase(), Phase::Playing);
        assert_eq!(g.phase_ends_at(), g.world.tick + 10_000);
        assert!(g.scores.values().all(|r| *r == ScoreRow::default()));
        let events = g.drain_events();
        assert!(!events.iter().any(|e| matches!(e, MatchEvent::RoundOver { .. })), "{events:?}");
        assert!(events.contains(&MatchEvent::Phase) && events.contains(&MatchEvent::Scores));
        assert!(events.contains(&MatchEvent::World(GameEvent::Pickups)));
        // One player per spawn, with a rifle since the pistol is out.
        let spawned: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                MatchEvent::World(GameEvent::Spawned { pos, .. }) => Some(*pos),
                _ => None,
            })
            .collect();
        assert_eq!(spawned, vec![other.spawns[0].pos, other.spawns[1].pos]);
        for id in [0, 1] {
            let p = g.world.player(id).unwrap();
            assert!(p.alive && p.health == MAX_HEALTH);
            assert_eq!(p.weapons, [Some(Weapon::Rifle), None]);
        }
        let pickups = g.world.pickups();
        assert_eq!(pickups[0], Some(Weapon::Sniper));
        assert!(matches!(pickups[1], Some(Weapon::Rifle | Weapon::Sniper)), "{pickups:?}");

        // With the pistol back in play, players spawn with it again.
        g.new_round(Arc::new(Map::parse(DUEL_MAP).unwrap()), Weapon::ALL.to_vec(), None);
        assert_eq!(g.world.player(0).unwrap().weapons, [Some(Weapon::Pistol), None]);
        assert_eq!(g.world.pickups(), vec![Some(Weapon::Rifle)]);
        assert_eq!(g.weapons().available, Weapon::ALL);
    }

    #[test]
    fn new_round_ends_intermission() {
        let mut g = game(10, 10_000);
        g.end_round();
        assert!(!g.world.damage_enabled);
        g.new_round(Arc::new(Map::parse(DUEL_MAP).unwrap()), Weapon::ALL.to_vec(), None);
        assert_eq!(g.phase(), Phase::Playing);
        assert!(g.world.damage_enabled);
    }

    #[test]
    fn time_limit_draw() {
        let mut g = game(10, 5);
        for _ in 0..5 {
            g.step();
        }
        assert_eq!(g.phase(), Phase::Intermission { winner: None });
    }

    #[test]
    fn new_limits_apply_to_the_round_under_way() {
        let mut g = game(10, 10_000);
        let mut seq = 0;
        kill(&mut g, &mut seq);
        assert!(!g.set_limits(10, 20_000, 64));
        assert_eq!(g.phase_ends_at(), 20_000);
        // Player 0 already has the 1 kill a limit of 1 asks for.
        assert!(g.set_limits(1, 20_000, 64));
        g.step();
        assert_eq!(g.phase(), Phase::Intermission { winner: Some(0) });
        assert_eq!(g.phase_ends_at(), g.world.tick + 64);
    }

    #[test]
    fn end_round_scores_the_leader_and_ignores_intermission() {
        let mut g = game(10, 10_000);
        let mut seq = 0;
        kill(&mut g, &mut seq);
        g.drain_events();
        g.end_round();
        assert_eq!(g.phase(), Phase::Intermission { winner: Some(0) });
        let events = g.drain_events();
        assert!(events.iter().any(|e| matches!(e, MatchEvent::RoundOver { winner: Some(0), .. })));
        g.end_round();
        assert!(g.drain_events().is_empty());
    }
}
