//! Elo. In free-for-all, each round counts as a set of pairwise games: for
//! every pair of players, the higher score wins (equal scores draw), and each
//! player's change is the average over their opponents, scaled by K. In a
//! team round, each team plays every other as one player rated at its
//! players' average, and everyone on a team gets the team's change.

use crate::protocol::MAX_BOT_SKILL;

pub const INITIAL_RATING: f64 = 1000.0;
pub const K: f64 = 32.0;
/// How much better each bot skill level plays, in rating. `just bot-ladder`
/// put levels 2 to 10 about 200 apart (175 to 300 after 3000 rounds).
pub const BOT_RATING_PER_SKILL: f64 = 200.0;
/// Skills below this never shoot, so they never win, and the ladder gives
/// them no settled rating.
const LOWEST_RATED_SKILL: u8 = 2;

/// What a bot at `skill` counts as for picking teams. Bots aren't rated, so
/// this ties the ladder's ratings to people's: skill MAX_BOT_SKILL plays
/// about as well as a person, so it counts as a new player, and each level
/// below as BOT_RATING_PER_SKILL less. Skills that never shoot count as the
/// lowest that does.
pub fn bot_rating(skill: u8) -> f64 {
    let below = MAX_BOT_SKILL - skill.clamp(LOWEST_RATED_SKILL, MAX_BOT_SKILL);
    INITIAL_RATING - f64::from(below) * BOT_RATING_PER_SKILL
}

/// Takes (rating, score) per player and returns their new ratings, in order.
/// With fewer than two players, ratings don't change.
pub fn ffa_elo(players: &[(f64, i16)]) -> Vec<f64> {
    let n = players.len();
    if n < 2 {
        return players.iter().map(|&(r, _)| r).collect();
    }
    players
        .iter()
        .enumerate()
        .map(|(i, &(ri, si))| {
            let delta: f64 = players
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, &(rj, sj))| {
                    let actual = match si.cmp(&sj) {
                        std::cmp::Ordering::Greater => 1.0,
                        std::cmp::Ordering::Equal => 0.5,
                        std::cmp::Ordering::Less => 0.0,
                    };
                    let expected = 1.0 / (1.0 + 10f64.powf((rj - ri) / 400.0));
                    actual - expected
                })
                .sum();
            ri + K * delta / (n - 1) as f64
        })
        .collect()
}

/// Takes (rating, team) per player and the winning team (None for a draw),
/// and returns their new ratings, in order. With fewer than two teams
/// present, ratings don't change.
pub fn team_elo(players: &[(f64, u8)], winner: Option<u8>) -> Vec<f64> {
    let mut teams: Vec<(u8, f64)> = Vec::new();
    for &(_, team) in players {
        if !teams.iter().any(|&(t, _)| t == team) {
            let ratings: Vec<f64> = players.iter().filter(|p| p.1 == team).map(|p| p.0).collect();
            teams.push((team, ratings.iter().sum::<f64>() / ratings.len() as f64));
        }
    }
    if teams.len() < 2 {
        return players.iter().map(|&(r, _)| r).collect();
    }
    let delta = |team: u8| {
        let ri = teams.iter().find(|t| t.0 == team).unwrap().1;
        let sum: f64 = teams
            .iter()
            .filter(|t| t.0 != team)
            .map(|&(other, rj)| {
                let actual = match winner {
                    Some(w) if w == team => 1.0,
                    Some(w) if w == other => 0.0,
                    _ => 0.5,
                };
                actual - 1.0 / (1.0 + 10f64.powf((rj - ri) / 400.0))
            })
            .sum();
        K * sum / (teams.len() - 1) as f64
    };
    players.iter().map(|&(r, team)| r + delta(team)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_ratings_step_200_from_a_new_player_at_the_top() {
        assert_eq!(bot_rating(MAX_BOT_SKILL), INITIAL_RATING);
        assert_eq!(bot_rating(MAX_BOT_SKILL - 1), INITIAL_RATING - 200.0);
        assert_eq!(bot_rating(2), INITIAL_RATING - f64::from(MAX_BOT_SKILL - 2) * 200.0);
        assert_eq!(bot_rating(0), bot_rating(2));
        assert_eq!(bot_rating(u8::MAX), INITIAL_RATING);
    }

    #[test]
    fn even_teams_winners_gain_half_k_each() {
        let r = team_elo(&[(1000.0, 0), (1200.0, 1), (1200.0, 0), (1000.0, 1)], Some(1));
        assert_eq!(r, vec![984.0, 1216.0, 1184.0, 1016.0]);
    }

    #[test]
    fn team_draw_moves_the_stronger_team_down() {
        let r = team_elo(&[(1300.0, 0), (1000.0, 1)], None);
        assert!(r[0] < 1300.0 && r[1] > 1000.0);
        assert!((r[0] - 1300.0 + r[1] - 1000.0).abs() < 1e-9);
    }

    #[test]
    fn one_team_alone_is_unchanged() {
        assert_eq!(team_elo(&[(1000.0, 1), (900.0, 1)], Some(1)), vec![1000.0, 900.0]);
    }

    #[test]
    fn equal_ratings_winner_gains_half_k() {
        let r = ffa_elo(&[(1000.0, 5), (1000.0, 2)]);
        assert_eq!(r, vec![1016.0, 984.0]);
    }

    #[test]
    fn draw_between_equals_changes_nothing() {
        assert_eq!(ffa_elo(&[(1200.0, 3), (1200.0, 3)]), vec![1200.0, 1200.0]);
    }

    #[test]
    fn upset_moves_more_than_expected_win() {
        let upset = ffa_elo(&[(800.0, 5), (1200.0, 1)]);
        let expected = ffa_elo(&[(1200.0, 5), (800.0, 1)]);
        assert!(upset[0] - 800.0 > expected[0] - 1200.0);
    }

    #[test]
    fn total_rating_is_conserved() {
        let before = [(1000.0, 4), (1100.0, 4), (950.0, 9), (1300.0, 0)];
        let after = ffa_elo(&before);
        let sum_before: f64 = before.iter().map(|p| p.0).sum();
        let sum_after: f64 = after.iter().sum();
        assert!((sum_before - sum_after).abs() < 1e-9);
    }

    #[test]
    fn single_player_unchanged() {
        assert_eq!(ffa_elo(&[(1000.0, 10)]), vec![1000.0]);
    }
}
