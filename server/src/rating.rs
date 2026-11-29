//! Free-for-all Elo. Each round counts as a set of pairwise games: for every
//! pair of players, the higher score wins (equal scores draw), and each
//! player's change is the average over their opponents, scaled by K.

pub const INITIAL_RATING: f64 = 1000.0;
pub const K: f64 = 32.0;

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

#[cfg(test)]
mod tests {
    use super::*;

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
