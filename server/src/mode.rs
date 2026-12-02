//! Game modes. A mode decides how kills score, when a round ends and which
//! weapons are in play; `Game` runs the rounds. New modes are new `GameMode`
//! implementations.

use std::collections::BTreeMap;

use crate::sim::WeaponRules;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScoreRow {
    pub kills: u16,
    pub deaths: u16,
    pub score: i16,
    /// Hitscan shots fired during the round, those that hit a player, and
    /// those that hit a head. Only the database keeps these.
    pub shots: u16,
    pub hits: u16,
    pub headshots: u16,
}

/// Rows by player ID for everyone in the game.
pub type Scores = BTreeMap<u8, ScoreRow>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundEnd {
    Winner(u8),
    Draw,
}

pub trait GameMode: Send {
    fn name(&self) -> &'static str;
    /// Shown to clients; 0 means no score limit.
    fn score_limit(&self) -> i16;
    fn time_limit_ticks(&self) -> u32;
    fn weapons(&self) -> &WeaponRules;
    /// Replaces the rules, as `Game::new_round` does when it starts a round.
    fn set_weapons(&mut self, rules: WeaponRules);
    /// Replaces the limits, as the web admin's settings do.
    fn set_limits(&mut self, score_limit: i16, time_limit_ticks: u32);
    /// Called after `Game` has counted the kill and death.
    fn on_kill(&mut self, scores: &mut Scores, killer: u8, victim: u8);
    /// Checked every tick while a round is being played.
    fn round_end(&self, scores: &Scores, elapsed_ticks: u32) -> Option<RoundEnd>;
}

/// Free-for-all: a kill scores 1. The round ends when someone reaches the
/// score limit, or at the time limit with the leader winning (a tie is a
/// draw).
pub struct Deathmatch {
    pub score_limit: i16,
    pub time_limit_ticks: u32,
    pub weapons: WeaponRules,
}

impl GameMode for Deathmatch {
    fn name(&self) -> &'static str {
        "deathmatch"
    }

    fn score_limit(&self) -> i16 {
        self.score_limit
    }

    fn time_limit_ticks(&self) -> u32 {
        self.time_limit_ticks
    }

    fn weapons(&self) -> &WeaponRules {
        &self.weapons
    }

    fn set_weapons(&mut self, rules: WeaponRules) {
        self.weapons = rules;
    }

    fn set_limits(&mut self, score_limit: i16, time_limit_ticks: u32) {
        self.score_limit = score_limit;
        self.time_limit_ticks = time_limit_ticks;
    }

    fn on_kill(&mut self, scores: &mut Scores, killer: u8, victim: u8) {
        if killer != victim && let Some(row) = scores.get_mut(&killer) {
            row.score = row.score.saturating_add(1);
        }
    }

    fn round_end(&self, scores: &Scores, elapsed_ticks: u32) -> Option<RoundEnd> {
        let leader = leader(scores);
        if let Some((id, score)) = leader && self.score_limit > 0 && score >= self.score_limit {
            return Some(RoundEnd::Winner(id));
        }
        if elapsed_ticks < self.time_limit_ticks {
            return None;
        }
        let tied = scores.values().filter(|r| Some(r.score) == leader.map(|l| l.1)).count() > 1;
        Some(match leader {
            Some((id, _)) if !tied => RoundEnd::Winner(id),
            _ => RoundEnd::Draw,
        })
    }
}

/// The highest score and the lowest ID holding it.
fn leader(scores: &Scores) -> Option<(u8, i16)> {
    scores.iter().map(|(&id, r)| (id, r.score)).fold(None, |best, (id, s)| match best {
        Some((_, bs)) if bs >= s => best,
        _ => Some((id, s)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scores(rows: &[(u8, i16)]) -> Scores {
        rows.iter().map(|&(id, score)| (id, ScoreRow { score, ..Default::default() })).collect()
    }

    fn dm() -> Deathmatch {
        Deathmatch { score_limit: 3, time_limit_ticks: 100, weapons: WeaponRules::default() }
    }

    #[test]
    fn kill_scores_one() {
        let mut dm = dm();
        let mut s = scores(&[(0, 0), (1, 0)]);
        dm.on_kill(&mut s, 0, 1);
        assert_eq!(s[&0].score, 1);
        assert_eq!(s[&1].score, 0);
    }

    #[test]
    fn score_limit_ends_round() {
        assert_eq!(dm().round_end(&scores(&[(0, 2), (1, 1)]), 10), None);
        assert_eq!(dm().round_end(&scores(&[(0, 2), (1, 3)]), 10), Some(RoundEnd::Winner(1)));
    }

    #[test]
    fn time_limit_picks_leader_or_draw() {
        assert_eq!(dm().round_end(&scores(&[(0, 2), (1, 1)]), 100), Some(RoundEnd::Winner(0)));
        assert_eq!(dm().round_end(&scores(&[(0, 1), (1, 1)]), 100), Some(RoundEnd::Draw));
        assert_eq!(dm().round_end(&Scores::new(), 100), Some(RoundEnd::Draw));
    }
}
