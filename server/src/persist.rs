//! SQLite persistence on its own thread. The game loop sends `Job`s and polls
//! for `Reply`s, so it never blocks on the database. Only long-term data is
//! stored: players, ratings and round results. Live state stays in memory.

use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::rating::{ffa_elo, INITIAL_RATING};

/// Each entry moves the schema from version `index` to `index + 1`. Append
/// new migrations; never edit old ones.
const MIGRATIONS: &[&str] = &["
    CREATE TABLE players (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        created_at INTEGER NOT NULL,
        last_seen INTEGER NOT NULL
    );
    CREATE TABLE ratings (
        player_id INTEGER NOT NULL REFERENCES players(id),
        mode TEXT NOT NULL,
        rating REAL NOT NULL,
        rounds INTEGER NOT NULL DEFAULT 0,
        wins INTEGER NOT NULL DEFAULT 0,
        kills INTEGER NOT NULL DEFAULT 0,
        deaths INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (player_id, mode)
    );
    CREATE TABLE matches (
        id INTEGER PRIMARY KEY,
        map TEXT NOT NULL,
        mode TEXT NOT NULL,
        started_at INTEGER NOT NULL,
        ended_at INTEGER NOT NULL,
        winner_id INTEGER REFERENCES players(id),
        server_version TEXT NOT NULL
    );
    CREATE TABLE match_players (
        match_id INTEGER NOT NULL REFERENCES matches(id),
        player_id INTEGER NOT NULL REFERENCES players(id),
        kills INTEGER NOT NULL,
        deaths INTEGER NOT NULL,
        score INTEGER NOT NULL,
        rating_before REAL NOT NULL,
        rating_after REAL NOT NULL,
        PRIMARY KEY (match_id, player_id)
    );
", "
    CREATE TABLE bans (
        name TEXT PRIMARY KEY COLLATE NOCASE,
        ip TEXT,
        reason TEXT NOT NULL,
        created_at INTEGER NOT NULL
    );
", "
    ALTER TABLE players ADD COLUMN colour INTEGER;
"];

#[derive(Debug, Clone, PartialEq)]
pub struct RoundPlayer {
    pub name: String,
    pub kills: u16,
    pub deaths: u16,
    pub score: i16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundRecord {
    pub map: String,
    pub mode: String,
    /// Unix seconds.
    pub started_at: i64,
    pub ended_at: i64,
    pub winner: Option<String>,
    pub players: Vec<RoundPlayer>,
}

/// A banned name, and the IP address it played from if that was banned too.
#[derive(Debug, Clone, PartialEq)]
pub struct Ban {
    pub name: String,
    pub ip: Option<String>,
    pub reason: String,
    /// Unix seconds.
    pub created_at: i64,
}

impl Ban {
    /// True if a player with this name, connecting from `ip`, is banned.
    pub fn matches(&self, name: &str, ip: Option<&str>) -> bool {
        self.name.eq_ignore_ascii_case(name) || (self.ip.is_some() && self.ip.as_deref() == ip)
    }
}

#[derive(Debug)]
pub enum Job {
    /// A player joined; record them and look up their rating. `slot` is the
    /// in-game player ID, echoed back in the reply. A chosen `colour` is
    /// saved; with None the saved one, if any, comes back in the reply.
    Join { slot: u8, name: String, mode: String, colour: Option<u32> },
    Round(RoundRecord),
    /// Adds a ban, or replaces the one for the same name.
    Ban(Ban),
    Unban { name: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// Answer to `Join`: the player's rating and saved colour.
    Joined { slot: u8, name: String, rating: f64, colour: Option<u32> },
    /// New ratings, by name, for everyone in a saved round.
    RoundSaved { ratings: Vec<(String, f64)> },
}

pub struct Persist {
    jobs: Sender<Job>,
    replies: Receiver<Reply>,
    bans: Vec<Ban>,
}

impl Persist {
    /// Opens (creating if needed) and migrates the database, then starts the
    /// worker thread. Errors here are startup errors; errors on the worker
    /// are logged and the job dropped.
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let mut conn = Connection::open(path)?;
        configure(&conn)?;
        migrate(&mut conn)?;
        let bans = load_bans(&conn)?;
        let (jobs, job_rx) = channel::<Job>();
        let (reply_tx, replies) = channel();
        std::thread::Builder::new()
            .name("persist".into())
            .spawn(move || {
                for job in job_rx {
                    match run_job(&mut conn, job) {
                        Ok(Some(reply)) => {
                            if reply_tx.send(reply).is_err() {
                                break;
                            }
                        }
                        Ok(None) => {}
                        Err(e) => eprintln!("persist: {e}"),
                    }
                }
            })
            .expect("spawn persist thread");
        Ok(Self { jobs, replies, bans })
    }

    /// The bans stored when the database was opened. The server keeps the
    /// live list in memory and sends changes back as jobs.
    pub fn take_bans(&mut self) -> Vec<Ban> {
        std::mem::take(&mut self.bans)
    }

    pub fn send(&self, job: Job) {
        // Only fails if the worker died, which it has already logged.
        let _ = self.jobs.send(job);
    }

    pub fn try_recv(&self) -> Option<Reply> {
        self.replies.try_recv().ok()
    }
}

/// WAL lets readers (the admin pages, later) run alongside the one writer.
fn configure(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(())
}

fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let version = conn.pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0))? as usize;
    if version > MIGRATIONS.len() {
        return Err(rusqlite::Error::InvalidParameterName(format!(
            "database schema version {version} is newer than this server ({})",
            MIGRATIONS.len()
        )));
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", i as u32 + 1)?;
        tx.commit()?;
        eprintln!("persist: migrated database to schema version {}", i + 1);
    }
    Ok(())
}

fn run_job(conn: &mut Connection, job: Job) -> rusqlite::Result<Option<Reply>> {
    let now = unix_now();
    match job {
        Job::Join { slot, name, mode, colour } => {
            let tx = conn.transaction()?;
            let id = upsert_player(&tx, &name, now)?;
            let rating = rating_of(&tx, id, &mode)?;
            if let Some(c) = colour {
                tx.execute("UPDATE players SET colour = ? WHERE id = ?", params![c, id])?;
            }
            let colour = tx.query_row("SELECT colour FROM players WHERE id = ?", [id], |r| r.get(0))?;
            tx.commit()?;
            Ok(Some(Reply::Joined { slot, name, rating, colour }))
        }
        Job::Round(round) => save_round(conn, &round, now).map(Some),
        Job::Ban(ban) => {
            conn.execute(
                "INSERT OR REPLACE INTO bans (name, ip, reason, created_at) VALUES (?, ?, ?, ?)",
                params![ban.name, ban.ip, ban.reason, ban.created_at],
            )?;
            Ok(None)
        }
        Job::Unban { name } => {
            conn.execute("DELETE FROM bans WHERE name = ?", [name])?;
            Ok(None)
        }
    }
}

fn load_bans(conn: &Connection) -> rusqlite::Result<Vec<Ban>> {
    let mut stmt = conn.prepare("SELECT name, ip, reason, created_at FROM bans ORDER BY created_at")?;
    let bans = stmt.query_map([], |r| Ok(Ban { name: r.get(0)?, ip: r.get(1)?, reason: r.get(2)?, created_at: r.get(3)? }))?;
    bans.collect()
}

/// One transaction: the match row, a row per player, and updated ratings.
/// A crash mid-write leaves the database as it was before the round.
fn save_round(conn: &mut Connection, round: &RoundRecord, now: i64) -> rusqlite::Result<Reply> {
    let tx = conn.transaction()?;
    let mut rows = Vec::new();
    for p in &round.players {
        let id = upsert_player(&tx, &p.name, now)?;
        rows.push((id, p, rating_of(&tx, id, &round.mode)?));
    }
    let winner_id = match &round.winner {
        Some(name) => rows.iter().find(|(_, p, _)| &p.name == name).map(|(id, _, _)| *id),
        None => None,
    };
    let after = ffa_elo(&rows.iter().map(|&(_, p, r)| (r, p.score)).collect::<Vec<_>>());

    tx.execute(
        "INSERT INTO matches (map, mode, started_at, ended_at, winner_id, server_version) VALUES (?, ?, ?, ?, ?, ?)",
        params![round.map, round.mode, round.started_at, round.ended_at, winner_id, crate::VERSION],
    )?;
    let match_id = tx.last_insert_rowid();
    let mut ratings = Vec::new();
    for ((id, p, before), after) in rows.iter().zip(after) {
        tx.execute(
            "INSERT INTO match_players (match_id, player_id, kills, deaths, score, rating_before, rating_after)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![match_id, id, p.kills, p.deaths, p.score, before, after],
        )?;
        tx.execute(
            "INSERT INTO ratings (player_id, mode, rating, rounds, wins, kills, deaths) VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6)
             ON CONFLICT (player_id, mode) DO UPDATE SET
                rating = ?3, rounds = rounds + 1, wins = wins + ?4, kills = kills + ?5, deaths = deaths + ?6",
            params![id, round.mode, after, (Some(*id) == winner_id) as i64, p.kills, p.deaths],
        )?;
        ratings.push((p.name.clone(), after));
    }
    tx.commit()?;
    Ok(Reply::RoundSaved { ratings })
}

fn upsert_player(tx: &Transaction, name: &str, now: i64) -> rusqlite::Result<i64> {
    tx.query_row(
        "INSERT INTO players (name, created_at, last_seen) VALUES (?1, ?2, ?2)
         ON CONFLICT (name) DO UPDATE SET last_seen = ?2
         RETURNING id",
        params![name, now],
        |r| r.get(0),
    )
}

fn rating_of(tx: &Transaction, player_id: i64, mode: &str) -> rusqlite::Result<f64> {
    Ok(tx
        .query_row("SELECT rating FROM ratings WHERE player_id = ? AND mode = ?", params![player_id, mode], |r| r.get(0))
        .optional()?
        .unwrap_or(INITIAL_RATING))
}

pub fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh database file that's deleted when dropped.
    pub struct TempDb(pub std::path::PathBuf);

    impl TempDb {
        pub fn new(tag: &str) -> Self {
            let n = std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            Self(std::env::temp_dir().join(format!("lansgibbing-{tag}-{}-{n}.db", std::process::id())))
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
            }
        }
    }

    fn wait(p: &Persist) -> Reply {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(r) = p.try_recv() {
                return r;
            }
            assert!(std::time::Instant::now() < deadline, "no reply");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn round(winner: &str, players: &[(&str, i16)]) -> RoundRecord {
        RoundRecord {
            map: "arena".into(),
            mode: "deathmatch".into(),
            started_at: 100,
            ended_at: 200,
            winner: Some(winner.into()),
            players: players
                .iter()
                .map(|&(name, score)| RoundPlayer { name: name.into(), kills: score as u16, deaths: 1, score })
                .collect(),
        }
    }

    #[test]
    fn new_player_starts_at_initial_rating() {
        let db = TempDb::new("join");
        let p = Persist::open(&db.0).unwrap();
        p.send(Job::Join { slot: 3, name: "ada".into(), mode: "deathmatch".into(), colour: None });
        assert_eq!(wait(&p), Reply::Joined { slot: 3, name: "ada".into(), rating: INITIAL_RATING, colour: None });
    }

    #[test]
    fn round_updates_ratings_and_survives_reopen() {
        let db = TempDb::new("round");
        {
            let p = Persist::open(&db.0).unwrap();
            p.send(Job::Round(round("ada", &[("ada", 5), ("bob", 2)])));
            assert_eq!(wait(&p), Reply::RoundSaved { ratings: vec![("ada".into(), 1016.0), ("bob".into(), 984.0)] });
        }
        // Names match case-insensitively, and the data is still there after reopening.
        let p = Persist::open(&db.0).unwrap();
        p.send(Job::Join { slot: 0, name: "ADA".into(), mode: "deathmatch".into(), colour: None });
        assert_eq!(wait(&p), Reply::Joined { slot: 0, name: "ADA".into(), rating: 1016.0, colour: None });

        let conn = Connection::open(&db.0).unwrap();
        let (rounds, wins, kills): (i64, i64, i64) = conn
            .query_row(
                "SELECT rounds, wins, kills FROM ratings JOIN players ON players.id = player_id WHERE name = 'ada'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((rounds, wins, kills), (1, 1, 5));
        let players: i64 = conn.query_row("SELECT count(*) FROM players", [], |r| r.get(0)).unwrap();
        assert_eq!(players, 2);
        let winner: String = conn
            .query_row("SELECT name FROM matches JOIN players ON players.id = winner_id", [], |r| r.get(0))
            .unwrap();
        assert_eq!(winner, "ada");
    }

    #[test]
    fn migrations_are_idempotent_and_reject_newer_schemas() {
        let db = TempDb::new("migrate");
        drop(Persist::open(&db.0).unwrap());
        drop(Persist::open(&db.0).unwrap());
        let conn = Connection::open(&db.0).unwrap();
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v as usize, MIGRATIONS.len());
        conn.pragma_update(None, "user_version", 99).unwrap();
        drop(conn);
        assert!(Persist::open(&db.0).is_err());
    }

    #[test]
    fn bans_persist_across_reopen() {
        let db = TempDb::new("bans");
        let ban = |name: &str, ip: Option<&str>| Ban {
            name: name.into(),
            ip: ip.map(Into::into),
            reason: "griefing".into(),
            created_at: 5,
        };
        {
            let mut p = Persist::open(&db.0).unwrap();
            assert!(p.take_bans().is_empty());
            p.send(Job::Ban(ban("ada", Some("10.0.0.5"))));
            p.send(Job::Ban(ban("bob", None)));
            p.send(Job::Unban { name: "BOB".into() });
            // A round-trip through the worker means the jobs before it ran.
            p.send(Job::Join { slot: 0, name: "x".into(), mode: "deathmatch".into(), colour: None });
            wait(&p);
        }
        let mut p = Persist::open(&db.0).unwrap();
        assert_eq!(p.take_bans(), vec![ban("ada", Some("10.0.0.5"))]);
    }

    #[test]
    fn colour_is_saved_and_returned_when_not_chosen() {
        let db = TempDb::new("colour");
        let p = Persist::open(&db.0).unwrap();
        let join = |colour| Job::Join { slot: 1, name: "ada".into(), mode: "deathmatch".into(), colour };
        p.send(join(Some(0x123456)));
        assert!(matches!(wait(&p), Reply::Joined { colour: Some(0x123456), .. }));
        p.send(join(None));
        assert!(matches!(wait(&p), Reply::Joined { colour: Some(0x123456), .. }));
        p.send(join(Some(0xabcdef)));
        assert!(matches!(wait(&p), Reply::Joined { colour: Some(0xabcdef), .. }));
    }
}
