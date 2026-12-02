//! Game modes. A mode decides how kills score, when a round ends and whether
//! players play in teams; `Game` runs the rounds and keeps the teams. New
//! modes are new `GameMode` implementations, listed in `MODES` and `new`.

use std::collections::BTreeMap;

use crate::protocol::TEAMS;
use crate::protocol::Weapon;
use crate::sim::{SpawnWeapon, WeaponRules};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScoreRow {
    /// Their team in a team mode.
    pub team: Option<u8>,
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

/// Who won a round: a player, or in a team mode, a team.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Player(u8),
    Team(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundEnd {
    Winner(Side),
    Draw,
}

/// What every mode has: its limits and the weapons in play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    /// Shown to clients; 0 means no score limit.
    pub score_limit: i16,
    pub time_limit_ticks: u32,
    pub weapons: WeaponRules,
}

/// Every mode by name, with a line about it for the web admin.
pub const MODES: [(&str, &str); 2] = [
    ("free-for-all", "Everyone for themselves, spawning with a random weapon. Each kill scores 1, and the first to the score limit wins."),
    (
        "team-deathmatch",
        "Red against blue. Each kill scores 1 for the killer's team, and the first team to the score limit wins. \
         Teammates can't hurt each other.",
    ),
];

/// The mode called `name`, playing by `rules`.
pub fn new(name: &str, rules: Rules) -> Option<Box<dyn GameMode>> {
    Some(match name {
        "free-for-all" => Box::new(FreeForAll(rules)),
        "team-deathmatch" => Box::new(TeamDeathmatch(rules)),
        _ => return None,
    })
}

/// What players in the mode called `name` spawn holding, primary and
/// secondary, unless `--spawn-weapon` or the admin's new-round form picks
/// another primary. A `Fixed` weapon that isn't in play is left out.
pub fn loadout(name: &str) -> [SpawnWeapon; 2] {
    match name {
        "free-for-all" => [SpawnWeapon::Random, SpawnWeapon::Fixed(Weapon::Pistol)],
        "team-deathmatch" => [SpawnWeapon::Fixed(Weapon::Rifle), SpawnWeapon::Fixed(Weapon::Pistol)],
        _ => [SpawnWeapon::Nothing; 2],
    }
}

/// Kills to win a round in the mode called `name` (a team's, in a team
/// mode), unless `--score-limit` or the web admin's settings say otherwise.
pub fn score_limit(name: &str) -> i16 {
    match name {
        "team-deathmatch" => 100,
        _ => 20,
    }
}

pub trait GameMode: Send {
    fn name(&self) -> &'static str;
    fn rules(&self) -> &Rules;
    /// For `Game::new_round` (weapons) and the web admin's settings
    /// (limits).
    fn rules_mut(&mut self) -> &mut Rules;
    /// How many teams play, each from `TEAMS`. 0 is free-for-all.
    fn teams(&self) -> usize {
        0
    }
    /// Called after `Game` has counted the kill and death. `teams` holds
    /// each team's score.
    fn on_kill(&mut self, scores: &mut Scores, teams: &mut [i16], killer: u8, victim: u8);
    /// Checked every tick while a round is being played.
    fn round_end(&self, scores: &Scores, teams: &[i16], elapsed_ticks: u32) -> Option<RoundEnd>;
}

/// Free-for-all: a kill scores 1, and players spawn with a random weapon
/// unless `--spawn-weapon` says otherwise. The round ends when someone reaches the
/// score limit, or at the time limit with the leader winning (a tie is a
/// draw).
pub struct FreeForAll(pub Rules);

impl GameMode for FreeForAll {
    fn name(&self) -> &'static str {
        "free-for-all"
    }

    fn rules(&self) -> &Rules {
        &self.0
    }

    fn rules_mut(&mut self) -> &mut Rules {
        &mut self.0
    }

    fn on_kill(&mut self, scores: &mut Scores, _teams: &mut [i16], killer: u8, victim: u8) {
        if killer != victim && let Some(row) = scores.get_mut(&killer) {
            row.score = row.score.saturating_add(1);
        }
    }

    fn round_end(&self, scores: &Scores, _teams: &[i16], elapsed_ticks: u32) -> Option<RoundEnd> {
        let scores = scores.iter().map(|(&id, r)| (id, r.score));
        decide(&self.0, scores, elapsed_ticks).map(|end| match end {
            Some(id) => RoundEnd::Winner(Side::Player(id)),
            None => RoundEnd::Draw,
        })
    }
}

/// Two teams: a kill scores 1 for the killer and their team. The round ends
/// when a team reaches the score limit, or at the time limit with the
/// leading team winning (a tie is a draw). `Game` keeps the teams even, and
/// the world stops teammates hurting each other.
pub struct TeamDeathmatch(pub Rules);

impl GameMode for TeamDeathmatch {
    fn name(&self) -> &'static str {
        "team-deathmatch"
    }

    fn rules(&self) -> &Rules {
        &self.0
    }

    fn rules_mut(&mut self) -> &mut Rules {
        &mut self.0
    }

    fn teams(&self) -> usize {
        TEAMS.len()
    }

    fn on_kill(&mut self, scores: &mut Scores, teams: &mut [i16], killer: u8, victim: u8) {
        if killer == victim {
            return;
        }
        let Some(row) = scores.get_mut(&killer) else { return };
        row.score = row.score.saturating_add(1);
        if let Some(total) = row.team.and_then(|t| teams.get_mut(t as usize)) {
            *total = total.saturating_add(1);
        }
    }

    fn round_end(&self, _scores: &Scores, teams: &[i16], elapsed_ticks: u32) -> Option<RoundEnd> {
        let teams = teams.iter().enumerate().map(|(t, &score)| (t as u8, score));
        decide(&self.0, teams, elapsed_ticks).map(|end| match end {
            Some(t) => RoundEnd::Winner(Side::Team(t)),
            None => RoundEnd::Draw,
        })
    }
}

/// Whether a round between these sides (IDs and scores, in ID order) is
/// over: Some(Some(winner)) when one has reached the score limit, or at the
/// time limit when one leads, and Some(None) for a draw at the time limit.
fn decide(rules: &Rules, sides: impl Iterator<Item = (u8, i16)>, elapsed_ticks: u32) -> Option<Option<u8>> {
    let sides: Vec<_> = sides.collect();
    // The highest score and the lowest ID holding it.
    let leader = sides.iter().copied().fold(None, |best, (id, s)| match best {
        Some((_, bs)) if bs >= s => best,
        _ => Some((id, s)),
    });
    if let Some((id, score)) = leader && rules.score_limit > 0 && score >= rules.score_limit {
        return Some(Some(id));
    }
    if elapsed_ticks < rules.time_limit_ticks {
        return None;
    }
    let tied = sides.iter().filter(|&&(_, s)| Some(s) == leader.map(|l| l.1)).count() > 1;
    Some(leader.filter(|_| !tied).map(|(id, _)| id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scores(rows: &[(u8, i16)]) -> Scores {
        rows.iter().map(|&(id, score)| (id, ScoreRow { score, ..Default::default() })).collect()
    }

    fn rules() -> Rules {
        Rules { score_limit: 3, time_limit_ticks: 100, weapons: WeaponRules::default() }
    }

    fn ffa() -> FreeForAll {
        FreeForAll(rules())
    }

    fn winner(id: u8) -> Option<RoundEnd> {
        Some(RoundEnd::Winner(Side::Player(id)))
    }

    #[test]
    fn kill_scores_one() {
        let mut dm = ffa();
        let mut s = scores(&[(0, 0), (1, 0)]);
        dm.on_kill(&mut s, &mut [], 0, 1);
        assert_eq!(s[&0].score, 1);
        assert_eq!(s[&1].score, 0);
    }

    #[test]
    fn score_limit_ends_round() {
        assert_eq!(ffa().round_end(&scores(&[(0, 2), (1, 1)]), &[], 10), None);
        assert_eq!(ffa().round_end(&scores(&[(0, 2), (1, 3)]), &[], 10), winner(1));
    }

    #[test]
    fn time_limit_picks_leader_or_draw() {
        assert_eq!(ffa().round_end(&scores(&[(0, 2), (1, 1)]), &[], 100), winner(0));
        assert_eq!(ffa().round_end(&scores(&[(0, 1), (1, 1)]), &[], 100), Some(RoundEnd::Draw));
        assert_eq!(ffa().round_end(&Scores::new(), &[], 100), Some(RoundEnd::Draw));
    }

    #[test]
    fn team_kill_scores_for_the_team() {
        let mut tdm = TeamDeathmatch(rules());
        let mut s = scores(&[(0, 0), (1, 0), (2, 0)]);
        s.get_mut(&0).unwrap().team = Some(1);
        s.get_mut(&1).unwrap().team = Some(0);
        let mut teams = [0, 0];
        tdm.on_kill(&mut s, &mut teams, 0, 1);
        tdm.on_kill(&mut s, &mut teams, 1, 1);
        assert_eq!((s[&0].score, s[&1].score), (1, 0));
        assert_eq!(teams, [0, 1]);
    }

    #[test]
    fn teams_win_on_their_totals() {
        let tdm = TeamDeathmatch(rules());
        // One player out-scoring the other team doesn't end it; the team total does.
        let s = scores(&[(0, 5)]);
        assert_eq!(tdm.round_end(&s, &[2, 1], 10), None);
        assert_eq!(tdm.round_end(&s, &[2, 3], 10), Some(RoundEnd::Winner(Side::Team(1))));
        assert_eq!(tdm.round_end(&s, &[2, 1], 100), Some(RoundEnd::Winner(Side::Team(0))));
        assert_eq!(tdm.round_end(&s, &[2, 2], 100), Some(RoundEnd::Draw));
    }

    #[test]
    fn every_listed_mode_exists() {
        for (name, _) in MODES {
            assert_eq!(new(name, rules()).map(|m| m.name()), Some(name));
        }
        assert!(new("capture-the-flag", rules()).is_none());
    }
}
