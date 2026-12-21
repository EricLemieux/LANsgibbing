//! Rounds, scoring and teams on top of the World. Owns the World and the
//! active GameMode.

use std::collections::HashMap;
use std::sync::Arc;

use crate::map::Map;
use crate::mode::{self, GameMode, RoundEnd, ScoreRow, Scores, Side};
use crate::protocol::{COUNTDOWN_TICKS, Input, ObjectiveEvent, Objectives, Weapon};
use crate::rating::INITIAL_RATING;
use crate::sim::{GameEvent, SpawnWeapon, WeaponRules, World};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Before a round's fighting starts: everyone is frozen at their spawn.
    Countdown,
    Playing,
    /// Between rounds. Players can move and shoot, but shots do no damage.
    Intermission { winner: Option<Side> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatchEvent {
    World(GameEvent),
    /// `Game::scores` changed.
    Scores,
    /// `Game::phase` changed.
    Phase,
    /// Something happened to one of the mode's objectives.
    Objective(ObjectiveEvent),
    /// Intermission ended on the next map of the rotation, in the mode
    /// given; its round's events follow. `mode_changed` if that mode isn't
    /// the last round's.
    MapChanged { mode_changed: bool },
    /// A round just ended. Rows are everyone present at the end, with their
    /// final scores, by player ID.
    RoundOver { winner: Option<Side>, rows: Vec<(u8, String, ScoreRow)> },
}

pub struct Game {
    pub world: World,
    /// Rows for every player, their team included.
    pub scores: Scores,
    /// Each team's score, by team ID; empty outside team modes.
    team_scores: Vec<i16>,
    /// How good each player is, as a rating, for picking even teams.
    /// Players without one count as `INITIAL_RATING`.
    strengths: HashMap<u8, f64>,
    mode: Box<dyn GameMode>,
    phase: Phase,
    phase_started: u32,
    intermission_ticks: u32,
    /// How long `Phase::Countdown` lasts; 0 starts rounds without one.
    pub countdown_ticks: u32,
    /// What players spawn holding, primary and secondary, before leaving
    /// out weapons that aren't in play. Kept so that a round without one
    /// can fall back, and a later round with it goes back.
    loadout: [SpawnWeapon; 2],
    /// Maps and modes to play in turn, one per round; empty replays the
    /// same map.
    rotation: Vec<(Arc<Map>, &'static str)>,
    /// The entry in `rotation` that the next intermission ends on.
    next: usize,
    /// A score limit and spawn weapon that every mode in the rotation plays
    /// by, instead of its own, as `--score-limit` and `--spawn-weapon` ask.
    pub fixed_score_limit: Option<i16>,
    pub fixed_spawn: Option<SpawnWeapon>,
    events: Vec<MatchEvent>,
}

impl Game {
    pub fn new(map: Arc<Map>, mode: Box<dyn GameMode>, intermission_ticks: u32) -> Self {
        let mut mode = mode;
        mode.start(&map);
        Self {
            world: World::new(map, mode.rules().weapons.clone()),
            scores: Scores::new(),
            team_scores: vec![0; mode.teams()],
            strengths: HashMap::new(),
            loadout: [mode.rules().weapons.spawn_weapon, mode.rules().weapons.secondary],
            mode,
            phase: Phase::Playing,
            phase_started: 0,
            intermission_ticks,
            countdown_ticks: COUNTDOWN_TICKS,
            rotation: Vec::new(),
            next: 0,
            fixed_score_limit: None,
            fixed_spawn: None,
            events: Vec::new(),
        }
    }

    pub fn mode_name(&self) -> &'static str {
        self.mode.name()
    }

    /// Where the mode's objectives are now.
    pub fn objectives(&self) -> Objectives {
        self.mode.objectives()
    }

    pub fn weapons(&self) -> &WeaponRules {
        &self.mode.rules().weapons
    }

    pub fn score_limit(&self) -> i16 {
        self.mode.rules().score_limit
    }

    pub fn time_limit_ticks(&self) -> u32 {
        self.mode.rules().time_limit_ticks
    }

    /// Each team's score, by team ID; empty outside team modes.
    pub fn team_scores(&self) -> &[i16] {
        &self.team_scores
    }

    /// Records how good a player is, as a rating, for the next time teams
    /// are picked.
    pub fn set_strength(&mut self, id: u8, rating: f64) {
        self.strengths.insert(id, rating);
    }

    pub fn intermission_ticks(&self) -> u32 {
        self.intermission_ticks
    }

    /// Changes the limits from now on, the round or intermission under way
    /// included. Returns true if the round is already past them, in which
    /// case it ends, scored, on the next step.
    pub fn set_limits(&mut self, score_limit: i16, time_limit_ticks: u32, intermission_ticks: u32) -> bool {
        let rules = self.mode.rules_mut();
        (rules.score_limit, rules.time_limit_ticks) = (score_limit, time_limit_ticks);
        self.intermission_ticks = intermission_ticks;
        let elapsed = self.world.tick.wrapping_sub(self.phase_started);
        self.phase == Phase::Playing && self.mode.round_end(&self.scores, &self.team_scores, elapsed).is_some()
    }

    /// Plays `rotation`'s maps and modes in turn from now on, starting with
    /// `rotation[next]` after the next intermission and going back to the
    /// first after the last. Callers check each mode can be played on its
    /// map (`mode::check`) and that the names are in `mode::MODES`.
    pub fn set_rotation(&mut self, rotation: Vec<(Arc<Map>, &'static str)>, next: usize) {
        self.next = if rotation.is_empty() { 0 } else { next % rotation.len() };
        self.rotation = rotation;
    }

    /// The map and mode the next intermission ends on, if there's a rotation.
    pub fn next_in_rotation(&self) -> Option<(&str, &str)> {
        self.rotation.get(self.next).map(|(map, mode)| (map.name.as_str(), *mode))
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Server tick when the current round or intermission ends.
    pub fn phase_ends_at(&self) -> u32 {
        let length = match self.phase {
            Phase::Countdown => self.countdown_ticks,
            Phase::Playing => self.mode.rules().time_limit_ticks,
            Phase::Intermission { .. } => self.intermission_ticks,
        };
        self.phase_started.wrapping_add(length)
    }

    /// Adds a player, in a team mode to the team with the fewest players
    /// (or of those, the one behind).
    pub fn add_player(&mut self, id: u8, name: String) {
        let team = (0..self.team_scores.len() as u8).min_by_key(|&t| {
            let size = self.scores.values().filter(|r| r.team == Some(t)).count();
            (size, self.team_scores[t as usize])
        });
        self.world.add_player_on(id, name, team);
        self.scores.insert(id, ScoreRow { team, ..ScoreRow::default() });
        self.forward_world_events();
        self.events.push(MatchEvent::Scores);
    }

    pub fn remove_player(&mut self, id: u8) {
        self.world.remove_player(id);
        self.scores.remove(&id);
        self.strengths.remove(&id);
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
            Phase::Countdown => {
                if elapsed >= self.countdown_ticks {
                    self.fight();
                }
            }
            Phase::Playing => {
                if self.mode.tick(&self.world, &mut self.scores, &mut self.team_scores) {
                    self.events.push(MatchEvent::Scores);
                }
                self.forward_mode_events();
                if let Some(end) = self.mode.round_end(&self.scores, &self.team_scores, elapsed) {
                    self.finish_round(end);
                }
            }
            Phase::Intermission { .. } => {
                if elapsed >= self.intermission_ticks {
                    self.rotate();
                }
            }
        }
    }

    /// Starts a new round on `map` with `weapons` in play, straight away. A
    /// round in progress ends there and isn't scored. `spawn`, if set,
    /// replaces the primary spawn weapon for this round and later ones.
    /// Players spawn with that weapon if it's one of `weapons`, or else the
    /// first of them, and with a secondary only if it's one of them. `mode`,
    /// if it names one in `mode::MODES`, switches to that mode with the same
    /// time limit, its own `mode::score_limit` and its own `mode::loadout`
    /// from this round on. Callers check the mode can be played on `map`
    /// first (`mode::check`).
    pub fn new_round(&mut self, map: Arc<Map>, weapons: Vec<Weapon>, spawn: Option<SpawnWeapon>, mode: Option<&str>) {
        if let Some(mode) = mode.and_then(|name| mode::new(name, self.mode.rules().clone())) {
            let mut mode = mode;
            mode.rules_mut().score_limit = mode::score_limit(mode.name());
            self.loadout = mode::loadout(mode.name());
            self.mode = mode;
        }
        if let Some(spawn) = spawn {
            self.loadout[0] = spawn;
        }
        let spawn_weapon = match self.loadout[0] {
            SpawnWeapon::Fixed(w) if !weapons.contains(&w) => {
                weapons.iter().find(|w| !w.thrown()).map_or(SpawnWeapon::Nothing, |&w| SpawnWeapon::Fixed(w))
            }
            w => w,
        };
        let secondary = match self.loadout[1] {
            SpawnWeapon::Fixed(w) if !weapons.contains(&w) => SpawnWeapon::Nothing,
            w => w,
        };
        let rules = WeaponRules { available: weapons, spawn_weapon, secondary };
        self.mode.rules_mut().weapons = rules.clone();
        self.world.change_map(map, rules);
        self.start_round();
    }

    /// Starts the next round on the rotation's next map and mode, keeping the
    /// weapons in play, or on the same map without a rotation. Staying in
    /// the same mode keeps its limits and spawn weapon; another mode brings
    /// its own, as `new_round` does, unless they're fixed.
    fn rotate(&mut self) {
        let Some((map, mode)) = self.rotation.get(self.next).cloned() else {
            return self.start_round();
        };
        self.next = (self.next + 1) % self.rotation.len();
        let mode_changed = mode != self.mode.name();
        self.events.push(MatchEvent::MapChanged { mode_changed });
        let weapons = self.mode.rules().weapons.available.clone();
        self.new_round(map, weapons, self.fixed_spawn.filter(|_| mode_changed), mode_changed.then_some(mode));
        if let Some(limit) = self.fixed_score_limit.filter(|_| mode_changed) {
            self.mode.rules_mut().score_limit = limit;
        }
    }

    /// Scores back to zero, teams picked again, everyone respawned, every
    /// spawner filled and every vehicle back at its spawner, then the
    /// countdown.
    fn start_round(&mut self) {
        self.scores.values_mut().for_each(|row| *row = ScoreRow::default());
        self.team_scores = vec![0; self.mode.teams()];
        self.pick_teams();
        self.mode.start(&self.world.map);
        self.forward_mode_events();
        self.events.push(MatchEvent::Scores);
        self.world.respawn_all();
        self.world.reset_pickups();
        self.world.reset_vehicles();
        self.forward_world_events();
        if self.countdown_ticks == 0 {
            self.fight();
        } else {
            (self.world.frozen, self.world.damage_enabled) = (true, false);
            self.set_phase(Phase::Countdown);
        }
    }

    /// Ends the countdown: everyone can move and hurt each other, and the
    /// time limit starts.
    fn fight(&mut self) {
        self.world.frozen = false;
        self.world.damage_enabled = true;
        self.set_phase(Phase::Playing);
    }

    /// Splits everyone into the mode's teams, or none, as evenly as it can:
    /// strongest first, each to the team with the fewest players, or of
    /// those, the least strength so far. Ties go to the lower player ID and
    /// team ID, so the same players and ratings always make the same teams.
    fn pick_teams(&mut self) {
        let mut players: Vec<(u8, f64)> = self
            .scores
            .keys()
            .map(|&id| (id, self.strengths.get(&id).copied().unwrap_or(INITIAL_RATING)))
            .collect();
        players.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let teams = self.mode.teams();
        let mut picked = vec![(0usize, 0.0f64); teams];
        for (id, strength) in players {
            let team = (0..teams).min_by(|&a, &b| {
                let (a, b) = (picked[a], picked[b]);
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
            });
            if let Some(t) = team {
                picked[t].0 += 1;
                picked[t].1 += strength;
            }
            let team = team.map(|t| t as u8);
            self.scores.get_mut(&id).unwrap().team = team;
            self.world.set_team(id, team);
        }
    }

    /// Ends the current round now, scored as if the time limit had run out
    /// (a draw during the countdown). Does nothing during intermission.
    pub fn end_round(&mut self) {
        if !matches!(self.phase, Phase::Intermission { .. }) {
            let end = self.mode.round_end(&self.scores, &self.team_scores, u32::MAX).unwrap_or(RoundEnd::Draw);
            self.finish_round(end);
        }
    }

    fn finish_round(&mut self, end: RoundEnd) {
        let winner = match end {
            RoundEnd::Winner(side) => Some(side),
            RoundEnd::Draw => None,
        };
        let rows = self
            .scores
            .iter()
            .filter_map(|(&id, &row)| Some((id, self.world.player(id)?.name.clone(), row)))
            .collect();
        self.events.push(MatchEvent::RoundOver { winner, rows });
        self.set_phase(Phase::Intermission { winner });
        (self.world.frozen, self.world.damage_enabled) = (false, false);
    }

    fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.phase_started = self.world.tick;
        self.events.push(MatchEvent::Phase);
    }

    fn forward_mode_events(&mut self) {
        self.events.extend(self.mode.drain_events().into_iter().map(MatchEvent::Objective));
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
                self.mode.on_kill(&mut self.scores, &mut self.team_scores, killer, victim);
                self.events.push(MatchEvent::Scores);
                self.events.push(MatchEvent::World(event));
                self.forward_mode_events();
                continue;
            }
            self.events.push(MatchEvent::World(event));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mode::{self, FreeForAll, Rules};
    use crate::protocol::{Input, Weapon, BTN_FIRE, BTN_INTERACT, MAX_HEALTH, RESPAWN_TICKS, TICK_RATE};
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
        let mode = FreeForAll(Rules { score_limit, time_limit_ticks, weapons: WeaponRules::default() });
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
        assert_eq!(g.scores[&0], ScoreRow { team: None, kills: 1, deaths: 0, score: 1, shots: 1, hits: 1, headshots: 1 });
        assert_eq!(g.scores[&1], ScoreRow { kills: 0, deaths: 1, ..Default::default() });
        assert_eq!(g.phase(), Phase::Playing);

        wait_for_respawn(&mut g);
        kill(&mut g, &mut seq);
        assert_eq!(g.phase(), Phase::Intermission { winner: Some(Side::Player(0)) });
        let events = g.drain_events();
        assert!(events.contains(&MatchEvent::Phase));
        assert!(events.contains(&MatchEvent::RoundOver {
            winner: Some(Side::Player(0)),
            rows: vec![
                (0, "a".into(), ScoreRow { team: None, kills: 2, deaths: 0, score: 2, shots: 2, hits: 2, headshots: 2 }),
                (1, "b".into(), ScoreRow { kills: 0, deaths: 2, ..Default::default() }),
            ],
        }));

        // No damage during intermission.
        wait_for_respawn(&mut g);
        assert_eq!(g.phase(), Phase::Intermission { winner: Some(Side::Player(0)) }, "intermission ended before the respawn");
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
        assert_eq!(g.phase(), Phase::Countdown);
        assert!(g.scores.values().all(|r| *r == ScoreRow::default()));
        let events = g.drain_events();
        let spawned = events.iter().filter(|e| matches!(e, MatchEvent::World(GameEvent::Spawned { .. }))).count();
        assert_eq!(spawned, 2);
    }

    #[test]
    fn countdown_freezes_everyone_then_starts_the_clock() {
        let mut g = game(10, 10_000);
        g.end_round();
        g.new_round(Arc::new(Map::parse(DUEL_MAP).unwrap()), Weapon::ALL.to_vec(), None, None);
        assert_eq!(g.phase(), Phase::Countdown);
        assert_eq!(g.phase_ends_at(), g.world.tick + COUNTDOWN_TICKS);
        assert!(g.world.frozen && !g.world.damage_enabled);
        let start = g.world.player(0).unwrap().pos;
        let mut seq = 0;
        while g.phase() == Phase::Countdown {
            seq += 1;
            let buttons = if seq % 2 == 0 { BTN_FIRE } else { 0 };
            g.push_input(0, Input { seq, move_y: 1.0, yaw: 1.0, buttons, ..Default::default() });
            g.step();
            assert!(!g.drain_events().iter().any(|e| matches!(e, MatchEvent::World(GameEvent::Shot { .. }))));
        }
        let p = g.world.player(0).unwrap();
        assert_eq!((p.pos, p.yaw), (start, 1.0), "turns but doesn't move");
        assert!(!g.world.frozen && g.world.damage_enabled);
        assert_eq!(g.phase_ends_at(), g.world.tick + 10_000);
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
        g.new_round(other.clone(), vec![Weapon::Rifle, Weapon::Sniper], None, None);

        assert_eq!(g.world.map.name, "other");
        assert_eq!(g.phase(), Phase::Countdown);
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
        g.new_round(Arc::new(Map::parse(DUEL_MAP).unwrap()), Weapon::ALL.to_vec(), None, None);
        assert_eq!(g.world.player(0).unwrap().weapons, [Some(Weapon::Pistol), None]);
        assert_eq!(g.world.pickups(), vec![Some(Weapon::Rifle)]);
        assert_eq!(g.weapons().available, Weapon::ALL);
    }

    #[test]
    fn new_round_ends_intermission() {
        let mut g = game(10, 10_000);
        g.end_round();
        assert!(!g.world.damage_enabled);
        g.new_round(Arc::new(Map::parse(DUEL_MAP).unwrap()), Weapon::ALL.to_vec(), None, None);
        assert_eq!(g.phase(), Phase::Countdown);
    }

    fn team_game(players: u8) -> Game {
        let map = Arc::new(Map::parse(OTHER_MAP).unwrap());
        let rules = Rules { score_limit: 2, time_limit_ticks: 10_000, weapons: WeaponRules::default() };
        let mut g = Game::new(map, mode::new("team-deathmatch", rules).unwrap(), RESPAWN_TICKS * 2);
        for id in 0..players {
            g.add_player(id, format!("p{id}"));
        }
        g.drain_events();
        g
    }

    fn teams(g: &Game) -> Vec<Option<u8>> {
        g.scores.values().map(|r| r.team).collect()
    }

    #[test]
    fn joiners_go_to_the_smaller_team() {
        let mut g = team_game(3);
        assert_eq!(teams(&g), [Some(0), Some(1), Some(0)]);
        g.remove_player(1);
        g.add_player(5, "late".into());
        assert_eq!(g.scores[&5].team, Some(1));
        assert_eq!(g.world.player(5).unwrap().team, Some(1));
    }

    #[test]
    fn rounds_pick_even_teams_by_strength() {
        let mut g = team_game(4);
        for (id, rating) in [(0, 1400.0), (1, 1300.0), (2, 900.0), (3, 800.0)] {
            g.set_strength(id, rating);
        }
        g.end_round();
        while matches!(g.phase(), Phase::Intermission { .. }) {
            g.step();
        }
        // 1400 and 800 against 1300 and 900.
        assert_eq!(teams(&g), [Some(0), Some(1), Some(1), Some(0)]);
        assert_eq!(g.team_scores(), [0, 0]);
    }

    #[test]
    fn team_kills_score_for_the_team_and_win_the_round() {
        let mut g = team_game(2);
        // Players 0 and 1 are on opposite teams; put them face to face.
        g.world.change_map(Arc::new(Map::parse(DUEL_MAP).unwrap()), WeaponRules::default());
        g.world.respawn_all();
        g.drain_events();
        let mut seq = 0;
        kill(&mut g, &mut seq);
        assert_eq!(g.team_scores(), [1, 0]);
        wait_for_respawn(&mut g);
        kill(&mut g, &mut seq);
        assert_eq!(g.phase(), Phase::Intermission { winner: Some(Side::Team(0)) });
        let events = g.drain_events();
        let rows = events.iter().find_map(|e| match e {
            MatchEvent::RoundOver { winner: Some(Side::Team(0)), rows } => Some(rows),
            _ => None,
        });
        assert_eq!(rows.unwrap().iter().map(|r| r.2.team).collect::<Vec<_>>(), [Some(0), Some(1)]);
    }

    #[test]
    fn new_round_switches_mode_and_back() {
        let mut g = game(10, 10_000);
        g.new_round(Arc::new(Map::parse(DUEL_MAP).unwrap()), Weapon::ALL.to_vec(), None, Some("team-deathmatch"));
        assert_eq!(g.mode_name(), "team-deathmatch");
        assert_eq!((g.score_limit(), g.time_limit_ticks()), (100, 10_000));
        assert_eq!(teams(&g), [Some(0), Some(1)]);
        assert!(!g.world.teammates(0, 0) && !g.world.teammates(0, 1));
        g.new_round(Arc::new(Map::parse(DUEL_MAP).unwrap()), Weapon::ALL.to_vec(), None, Some("free-for-all"));
        assert_eq!(g.score_limit(), 20);
        assert_eq!(teams(&g), [None, None]);
        assert!(g.team_scores().is_empty());
    }

    #[test]
    fn intermission_ends_on_the_rotation_s_next_map_and_mode() {
        let mut g = game(7, 10_000);
        let (duel, other) = (Arc::new(Map::parse(DUEL_MAP).unwrap()), Arc::new(Map::parse(OTHER_MAP).unwrap()));
        g.set_rotation(vec![(duel, "free-for-all"), (other, "team-deathmatch")], 1);
        assert_eq!(g.next_in_rotation(), Some(("other", "team-deathmatch")));
        let mut maps = Vec::new();
        for _ in 0..3 {
            g.end_round();
            g.drain_events();
            while matches!(g.phase(), Phase::Intermission { .. }) {
                g.step();
            }
            let events = g.drain_events();
            let changed = events.iter().position(|e| matches!(e, MatchEvent::MapChanged { mode_changed: true }));
            let phase = events.iter().position(|e| *e == MatchEvent::Phase);
            assert!(changed.is_some() && changed < phase, "{events:?}");
            maps.push((g.world.map.name.clone(), g.mode_name(), g.score_limit(), teams(&g)));
        }
        assert_eq!(
            maps,
            [
                ("other".into(), "team-deathmatch", 100, vec![Some(0), Some(1)]),
                ("duel".into(), "free-for-all", 20, vec![None, None]),
                ("other".into(), "team-deathmatch", 100, vec![Some(0), Some(1)]),
            ]
        );
    }

    #[test]
    fn a_fixed_score_limit_and_spawn_weapon_hold_in_every_mode() {
        let mut g = game(7, 10_000);
        let other = Arc::new(Map::parse(OTHER_MAP).unwrap());
        g.set_rotation(vec![(other, "team-deathmatch")], 0);
        (g.fixed_score_limit, g.fixed_spawn) = (Some(7), Some(SpawnWeapon::Fixed(Weapon::Sniper)));
        g.end_round();
        while matches!(g.phase(), Phase::Intermission { .. }) {
            g.step();
        }
        assert_eq!((g.mode_name(), g.score_limit()), ("team-deathmatch", 7));
        assert_eq!(g.weapons().spawn_weapon, SpawnWeapon::Fixed(Weapon::Sniper));
    }

    #[test]
    fn the_mode_scores_objectives_each_tick_and_resets_them_each_round() {
        let map = Arc::new(Map::parse(DUEL_MAP).unwrap());
        let rules = Rules { score_limit: 0, time_limit_ticks: 10_000, weapons: WeaponRules::default() };
        let mut g = Game::new(map, mode::new("turkey-hunt", rules).unwrap(), RESPAWN_TICKS * 2);
        g.add_player(0, "a".into());
        g.add_player(1, "b".into());
        g.drain_events();
        let mut seq = 0;
        kill(&mut g, &mut seq);
        let events = g.drain_events();
        let killed = events.iter().position(|e| matches!(e, MatchEvent::World(GameEvent::Killed { .. })));
        let crowned = events.iter().position(|e| *e == MatchEvent::Objective(ObjectiveEvent::Turkey { player: Some(0) }));
        assert!(killed < crowned && crowned.is_some(), "{events:?}");
        assert_eq!(g.objectives().turkey, Some(0));
        assert_eq!(g.scores[&0].score, 0);
        for _ in 0..TICK_RATE {
            g.step();
        }
        assert_eq!(g.scores[&0].score, 1);
        assert!(g.drain_events().contains(&MatchEvent::Scores));
        g.end_round();
        while matches!(g.phase(), Phase::Intermission { .. }) {
            g.step();
        }
        assert_eq!(g.objectives().turkey, None);
        assert!(g.drain_events().contains(&MatchEvent::Objective(ObjectiveEvent::Turkey { player: None })));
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
        assert_eq!(g.phase(), Phase::Intermission { winner: Some(Side::Player(0)) });
        assert_eq!(g.phase_ends_at(), g.world.tick + 64);
    }

    #[test]
    fn end_round_scores_the_leader_and_ignores_intermission() {
        let mut g = game(10, 10_000);
        let mut seq = 0;
        kill(&mut g, &mut seq);
        g.drain_events();
        g.end_round();
        assert_eq!(g.phase(), Phase::Intermission { winner: Some(Side::Player(0)) });
        let events = g.drain_events();
        assert!(events.iter().any(|e| matches!(e, MatchEvent::RoundOver { winner: Some(Side::Player(0)), .. })));
        g.end_round();
        assert!(g.drain_events().is_empty());
    }
}
