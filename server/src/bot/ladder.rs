//! Bots of different skills playing whole rounds against each other, to rate
//! each skill level by Elo. `lansgibbing-ladder` plays the rounds through
//! `Offline`, faster than real time, and saves each to a database like the
//! server's with `persist::save_round`, which rates them the same way it
//! rates people. The bot for each level is a player named `skill N (bot)`.
//! `export` turns that database into CSV files for graphing.

use std::error::Error;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use rusqlite::Connection;

use super::{Nav, Offline};
use crate::game::{Game, Phase};
use crate::map::Map;
use crate::mode::{FreeForAll, Rules, Side};
use crate::persist::{unix_now, RoundPlayer, RoundRecord};
use crate::protocol::TICK_RATE;
use crate::rating::INITIAL_RATING;
use crate::sim::WeaponRules;

pub fn bot_name(skill: u8) -> String {
    format!("skill {skill} (bot)")
}

/// The skill in a name from `bot_name`, ignoring case like the database.
pub fn skill_of(name: &str) -> Option<u8> {
    let lower = name.to_ascii_lowercase();
    lower.strip_prefix("skill ")?.strip_suffix(" (bot)")?.parse().ok()
}

/// One bot per skill in `skills` (no repeats, since each is one player in
/// the database) plays a round of free-for-all on `map` until someone reaches
/// `score_limit` or the time runs out. A round's `ended_at` is when it
/// finished and its `started_at` that minus the time played in the game, so
/// their difference is the round's length.
pub fn play(
    map: Arc<Map>,
    nav: Arc<Nav>,
    skills: &[u8],
    score_limit: i16,
    time_limit_ticks: u32,
    seed: u64,
) -> RoundRecord {
    let mode = FreeForAll(Rules { score_limit, time_limit_ticks, weapons: WeaponRules::default() });
    let bots: Vec<_> = skills.iter().map(|&s| (bot_name(s), s)).collect();
    let mut offline = Offline::new(Game::new(map.clone(), Box::new(mode), 0), nav, &bots, seed);
    let winner = loop {
        offline.step();
        if let Phase::Intermission { winner } = offline.game.phase() {
            break winner;
        }
    };
    let game = &offline.game;
    let ended_at = unix_now();
    RoundRecord {
        map: map.name.clone(),
        mode: game.mode_name().into(),
        started_at: ended_at - (game.world.tick / TICK_RATE as u32) as i64,
        ended_at,
        winner: match winner {
            Some(Side::Player(id)) => Some(bots[id as usize].0.clone()),
            _ => None,
        },
        winning_team: None,
        players: game
            .scores
            .iter()
            .map(|(&id, r)| RoundPlayer {
                uuid: None,
                name: bots[id as usize].0.clone(),
                team: None,
                kills: r.kills,
                deaths: r.deaths,
                score: r.score,
                shots: r.shots,
                hits: r.hits,
                headshots: r.headshots,
            })
            .collect(),
    }
}

/// A player's totals over every round in the database.
#[derive(Debug, Clone, PartialEq)]
pub struct Standing {
    pub name: String,
    pub skill: Option<u8>,
    pub rating: f64,
    pub rounds: i64,
    pub wins: i64,
    pub kills: i64,
    pub deaths: i64,
    pub shots: i64,
    pub hits: i64,
    pub headshots: i64,
}

impl Standing {
    /// Share of shots that hit someone.
    pub fn accuracy(&self) -> f64 {
        ratio(self.hits, self.shots)
    }

    /// Share of hits that were headshots.
    pub fn headshot_share(&self) -> f64 {
        ratio(self.headshots, self.hits)
    }
}

fn ratio(a: i64, b: i64) -> f64 {
    if b == 0 { 0.0 } else { a as f64 / b as f64 }
}

/// Everyone with a free-for-all rating, by skill and then name, people (no
/// skill) last.
pub fn standings(conn: &Connection) -> rusqlite::Result<Vec<Standing>> {
    let mut stmt = conn.prepare(
        "SELECT p.name, r.rating, r.rounds, r.wins, r.kills, r.deaths, r.shots, r.hits, r.headshots
         FROM ratings r JOIN players p ON p.id = r.player_id WHERE r.mode = 'free-for-all'",
    )?;
    let mut rows = stmt
        .query_map([], |r| {
            let name: String = r.get(0)?;
            Ok(Standing {
                skill: skill_of(&name),
                name,
                rating: r.get(1)?,
                rounds: r.get(2)?,
                wins: r.get(3)?,
                kills: r.get(4)?,
                deaths: r.get(5)?,
                shots: r.get(6)?,
                hits: r.get(7)?,
                headshots: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.sort_by(|a, b| (a.skill.is_none(), a.skill, &a.name).cmp(&(b.skill.is_none(), b.skill, &b.name)));
    Ok(rows)
}

/// Writes three CSV files to `dir`, from every free-for-all round in the
/// database, in the order they were saved:
/// - `rounds.csv`: a row per player per round, with their score, shots and
///   rating before and after.
/// - `elo.csv`: a row per round, starting from round 0 before any, and a
///   column per player with their rating after it. Players keep their last
///   rating through rounds they sat out, and start at `INITIAL_RATING`.
/// - `skills.csv`: each player's totals and final rating.
pub fn export(conn: &Connection, dir: &Path) -> Result<(), Box<dyn Error>> {
    std::fs::create_dir_all(dir)?;
    let standings = standings(conn)?;

    let mut stmt = conn.prepare(
        "SELECT m.id, m.map, m.ended_at - m.started_at, p.name, m.winner_id IS mp.player_id, mp.score, mp.kills,
                mp.deaths, mp.shots, mp.hits, mp.headshots, mp.rating_before, mp.rating_after,
                (SELECT count(*) FROM match_players o WHERE o.match_id = m.id)
         FROM match_players mp JOIN matches m ON m.id = mp.match_id JOIN players p ON p.id = mp.player_id
         WHERE m.mode = 'free-for-all'
         ORDER BY m.id, mp.score DESC, p.name",
    )?;
    let mut rounds = String::from(concat!(
        "round,map,seconds,players,player,skill,won,score,kills,deaths,",
        "shots,hits,headshots,rating_before,rating_after\n",
    ));
    let mut elo = String::from("round");
    for s in &standings {
        let _ = write!(elo, ",{}", field(&s.name));
    }
    elo.push('\n');
    let mut ratings = vec![INITIAL_RATING; standings.len()];
    let elo_row = |elo: &mut String, round: usize, ratings: &[f64]| {
        let _ = write!(elo, "{round}");
        ratings.iter().for_each(|r| {
            let _ = write!(elo, ",{r:.1}");
        });
        elo.push('\n');
    };
    elo_row(&mut elo, 0, &ratings);
    let (mut round, mut last_id) = (0, None);
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        if last_id != Some(id) {
            if last_id.is_some() {
                elo_row(&mut elo, round, &ratings);
            }
            (round, last_id) = (round + 1, Some(id));
        }
        let name: String = r.get(3)?;
        let after: f64 = r.get(12)?;
        if let Some(i) = standings.iter().position(|s| s.name == name) {
            ratings[i] = after;
        }
        let _ = writeln!(
            rounds,
            "{round},{},{},{},{},{},{},{},{},{},{},{},{},{:.1},{after:.1}",
            field(&r.get::<_, String>(1)?),
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(13)?,
            field(&name),
            skill_of(&name).map_or(String::new(), |s| s.to_string()),
            r.get::<_, bool>(4)? as u8,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, i64>(7)?,
            r.get::<_, i64>(8)?,
            r.get::<_, i64>(9)?,
            r.get::<_, i64>(10)?,
            r.get::<_, f64>(11)?,
        );
    }
    if last_id.is_some() {
        elo_row(&mut elo, round, &ratings);
    }

    let mut skills =
        String::from("player,skill,rating,rounds,wins,kills,deaths,shots,hits,headshots,accuracy,headshot_share\n");
    for s in &standings {
        let _ = writeln!(
            skills,
            "{},{},{:.1},{},{},{},{},{},{},{},{:.4},{:.4}",
            field(&s.name),
            s.skill.map_or(String::new(), |s| s.to_string()),
            s.rating,
            s.rounds,
            s.wins,
            s.kills,
            s.deaths,
            s.shots,
            s.hits,
            s.headshots,
            s.accuracy(),
            s.headshot_share(),
        );
    }

    std::fs::write(dir.join("rounds.csv"), rounds)?;
    std::fs::write(dir.join("elo.csv"), elo)?;
    std::fs::write(dir.join("skills.csv"), skills)?;
    Ok(())
}

/// A CSV field, quoted if it needs to be. Only people's names can.
fn field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::{open_db, save_round, tests::TempDb};

    #[test]
    fn names_carry_the_skill() {
        assert_eq!(skill_of(&bot_name(7)), Some(7));
        assert_eq!(skill_of("SKILL 10 (BOT)"), Some(10));
        assert_eq!(skill_of("Ada (bot)"), None);
        assert_eq!(skill_of("skill 3"), None);
    }

    #[test]
    fn rounds_are_saved_rated_and_exported() {
        let map = Arc::new(Map::load(format!("{}/tests/maps/duel.map", env!("CARGO_MANIFEST_DIR")).as_ref()).unwrap());
        let nav = Arc::new(Nav::build(&map));
        // A good shot against one that only walks about: it wins by the
        // score limit, a long way inside the time limit.
        let round = play(map.clone(), nav.clone(), &[10, 1], 3, 120 * TICK_RATE as u32, 7);
        assert_eq!(round.winner.as_deref(), Some("skill 10 (bot)"));
        assert!(round.ended_at - round.started_at < 120);
        let good = &round.players[0];
        assert_eq!((good.kills, good.score), (3, 3));
        // Rockets kill too, and aren't counted as shots.
        assert!(good.shots >= good.hits && good.hits >= good.headshots, "{good:?}");
        assert_eq!((round.players[1].kills, round.players[1].shots), (0, 0));

        let db = TempDb::new("ladder");
        let mut conn = open_db(&db.0).unwrap();
        save_round(&mut conn, &round, 0).unwrap();
        save_round(&mut conn, &play(map, nav, &[10, 1, 0], 1, 120 * TICK_RATE as u32, 8), 0).unwrap();
        let standings = standings(&conn).unwrap();
        let skills: Vec<_> = standings.iter().map(|s| s.skill).collect();
        assert_eq!(skills, [Some(0), Some(1), Some(10)]);
        assert_eq!(standings[2].wins, 2);
        assert!(standings[2].headshots >= good.headshots as i64);
        assert!(standings[2].rating > INITIAL_RATING && standings[1].rating < INITIAL_RATING);

        let dir = std::path::PathBuf::from(format!("{}-csv", db.0.display()));
        export(&conn, &dir).unwrap();
        let read = |name| std::fs::read_to_string(dir.join(name)).unwrap();
        let (rounds, elo, skills) = (read("rounds.csv"), read("elo.csv"), read("skills.csv"));
        std::fs::remove_dir_all(&dir).unwrap();

        // Two players in the first round, three in the second.
        assert_eq!(rounds.lines().count(), 1 + 2 + 3);
        assert!(rounds.lines().nth(1).unwrap().starts_with("1,duel,"), "{rounds}");
        assert!(rounds.lines().nth(1).unwrap().contains(",2,skill 10 (bot),10,1,3,3,"), "{rounds}");
        let elo: Vec<Vec<&str>> = elo.lines().map(|l| l.split(',').collect()).collect();
        assert_eq!(elo[0], ["round", "skill 0 (bot)", "skill 1 (bot)", "skill 10 (bot)"]);
        assert_eq!(elo[1], ["0", "1000.0", "1000.0", "1000.0"]);
        // Skill 0 sat out round 1 and kept its rating; the winner gained
        // half of K against an equal.
        assert_eq!(elo[2], ["1", "1000.0", "984.0", "1016.0"]);
        assert_eq!(elo.len(), 4);
        assert_eq!(elo[3][3], format!("{:.1}", standings[2].rating));
        assert_eq!(skills.lines().count(), 4);
        assert!(skills.lines().nth(3).unwrap().starts_with("skill 10 (bot),10,"), "{skills}");
    }

    #[test]
    fn fields_with_commas_or_quotes_are_quoted() {
        assert_eq!(field("ada"), "ada");
        assert_eq!(field("a,b"), "\"a,b\"");
        assert_eq!(field("say \"hi\""), "\"say \"\"hi\"\"\"");
    }
}
