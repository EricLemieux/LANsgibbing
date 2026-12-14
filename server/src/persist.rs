//! SQLite persistence on its own thread. The game loop sends `Job`s and polls
//! for `Reply`s, so it never blocks on the database. Only long-term data is
//! stored: players, ratings and round results. Live state stays in memory.

use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::protocol::PlayerUuid;
use crate::rating::{ffa_elo, team_elo, INITIAL_RATING};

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
", "
    DROP TABLE bans;
", "
    ALTER TABLE match_players ADD COLUMN shots INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE match_players ADD COLUMN hits INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE match_players ADD COLUMN headshots INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE ratings ADD COLUMN shots INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE ratings ADD COLUMN hits INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE ratings ADD COLUMN headshots INTEGER NOT NULL DEFAULT 0;
", "
    ALTER TABLE matches ADD COLUMN winning_team INTEGER;
    ALTER TABLE match_players ADD COLUMN team INTEGER;
", "
    UPDATE ratings SET mode = 'free-for-all' WHERE mode = 'deathmatch';
    UPDATE matches SET mode = 'free-for-all' WHERE mode = 'deathmatch';
", "
    -- People are their client's UUID, so names needn't be unique. Players from
    -- before UUIDs (and the ladder's bots) have none, and keep unique names.
    CREATE TABLE new_players (
        id INTEGER PRIMARY KEY,
        uuid TEXT UNIQUE,
        name TEXT NOT NULL COLLATE NOCASE,
        created_at INTEGER NOT NULL,
        last_seen INTEGER NOT NULL,
        colour INTEGER
    );
    INSERT INTO new_players (id, name, created_at, last_seen, colour)
        SELECT id, name, created_at, last_seen, colour FROM players;
    DROP TABLE players;
    ALTER TABLE new_players RENAME TO players;
    CREATE UNIQUE INDEX players_name_without_uuid ON players (name) WHERE uuid IS NULL;
"];

#[derive(Debug, Clone, PartialEq)]
pub struct RoundPlayer {
    /// A person's ID. Without one (the ladder's bots), the name is who they are.
    pub uuid: Option<PlayerUuid>,
    pub name: String,
    /// Their team, in a team mode.
    pub team: Option<u8>,
    pub kills: u16,
    pub deaths: u16,
    pub score: i16,
    /// Hitscan shots, and of those, hits and headshots.
    pub shots: u16,
    pub hits: u16,
    pub headshots: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundRecord {
    pub map: String,
    pub mode: String,
    /// Unix seconds.
    pub started_at: i64,
    pub ended_at: i64,
    /// The player who won, or in a team mode, the team. Neither after a
    /// draw, or if a bot won.
    pub winner: Option<String>,
    pub winning_team: Option<u8>,
    pub players: Vec<RoundPlayer>,
}

#[derive(Debug)]
pub enum Job {
    /// A player joined; record them (under their new name, if they changed
    /// it) and look up their rating. `slot` is the in-game player ID, echoed
    /// back in the reply with `uuid`. A chosen `colour` is saved; with None
    /// the saved one, if any, comes back in the reply.
    Join { slot: u8, uuid: PlayerUuid, name: String, mode: String, colour: Option<u32> },
    /// A player in the game changed their name. Their Join came first, so
    /// their row is there.
    Rename { uuid: PlayerUuid, name: String },
    Round(RoundRecord),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// Answer to `Join`: the player's row in `players`, rating and saved
    /// colour.
    Joined { slot: u8, uuid: PlayerUuid, db_id: i64, rating: f64, colour: Option<u32> },
    /// New ratings, by name, for everyone in a saved round.
    RoundSaved { ratings: Vec<(String, f64)> },
}

pub struct Persist {
    jobs: Sender<Job>,
    replies: Receiver<Reply>,
}

impl Persist {
    /// Opens (creating if needed) and migrates the database, then starts the
    /// worker thread. Errors here are startup errors; errors on the worker
    /// are logged and the job dropped.
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let mut conn = open_db(path)?;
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
        Ok(Self { jobs, replies })
    }

    pub fn send(&self, job: Job) {
        // Only fails if the worker died, which it has already logged.
        let _ = self.jobs.send(job);
    }

    pub fn try_recv(&self) -> Option<Reply> {
        self.replies.try_recv().ok()
    }
}

/// Opens (creating if needed) and migrates the database, for a caller that
/// writes to it directly, like `lansgibbing-ladder`, rather than through a
/// `Persist` thread.
pub fn open_db(path: &Path) -> rusqlite::Result<Connection> {
    let mut conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// WAL lets readers (the admin pages, later) run alongside the one writer.
fn configure(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(())
}

/// Foreign keys are off while migrating, so a migration can rebuild a table
/// that others refer to (SQLite can't change a column's constraints in
/// place). Each one has to leave every reference valid.
fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let version = conn.pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0))? as usize;
    if version > MIGRATIONS.len() {
        return Err(rusqlite::Error::InvalidParameterName(format!(
            "database schema version {version} is newer than this server ({})",
            MIGRATIONS.len()
        )));
    }
    if version == MIGRATIONS.len() {
        return Ok(());
    }
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        let broken = tx.prepare("PRAGMA foreign_key_check")?.exists([])?;
        if broken {
            return Err(rusqlite::Error::InvalidParameterName(format!(
                "migration to schema version {} broke a foreign key",
                i + 1
            )));
        }
        tx.pragma_update(None, "user_version", i as u32 + 1)?;
        tx.commit()?;
        eprintln!("persist: migrated database to schema version {}", i + 1);
    }
    conn.pragma_update(None, "foreign_keys", "ON")
}

fn run_job(conn: &mut Connection, job: Job) -> rusqlite::Result<Option<Reply>> {
    let now = unix_now();
    match job {
        Job::Join { slot, uuid, name, mode, colour } => {
            let tx = conn.transaction()?;
            let id = upsert_player(&tx, Some(uuid), &name, now)?;
            let rating = rating_of(&tx, id, &mode)?;
            if let Some(c) = colour {
                tx.execute("UPDATE players SET colour = ? WHERE id = ?", params![c, id])?;
            }
            let colour = tx.query_row("SELECT colour FROM players WHERE id = ?", [id], |r| r.get(0))?;
            tx.commit()?;
            Ok(Some(Reply::Joined { slot, uuid, db_id: id, rating, colour }))
        }
        Job::Rename { uuid, name } => {
            conn.execute("UPDATE players SET name = ? WHERE uuid = ?", params![name, uuid.to_string()])?;
            Ok(None)
        }
        Job::Round(round) => save_round(conn, &round, now).map(Some),
    }
}

/// One transaction: the match row, a row per player, and updated ratings.
/// A crash mid-write leaves the database as it was before the round.
pub fn save_round(conn: &mut Connection, round: &RoundRecord, now: i64) -> rusqlite::Result<Reply> {
    let tx = conn.transaction()?;
    let mut rows = Vec::new();
    for p in &round.players {
        let id = upsert_player(&tx, p.uuid, &p.name, now)?;
        rows.push((id, p, rating_of(&tx, id, &round.mode)?));
    }
    let winner_id = match &round.winner {
        Some(name) => rows.iter().find(|(_, p, _)| &p.name == name).map(|(id, _, _)| *id),
        None => None,
    };
    // A team round has everyone on a team.
    let teams: Option<Vec<(f64, u8)>> = rows.iter().map(|&(_, p, r)| Some((r, p.team?))).collect();
    let after = match teams {
        Some(teams) => team_elo(&teams, round.winning_team),
        None => ffa_elo(&rows.iter().map(|&(_, p, r)| (r, p.score)).collect::<Vec<_>>()),
    };
    let won = |id: i64, p: &RoundPlayer| Some(id) == winner_id || (p.team.is_some() && p.team == round.winning_team);

    tx.execute(
        "INSERT INTO matches (map, mode, started_at, ended_at, winner_id, winning_team, server_version)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![round.map, round.mode, round.started_at, round.ended_at, winner_id, round.winning_team, crate::VERSION],
    )?;
    let match_id = tx.last_insert_rowid();
    let mut ratings = Vec::new();
    for ((id, p, before), after) in rows.iter().zip(after) {
        tx.execute(
            "INSERT INTO match_players
                (match_id, player_id, team, kills, deaths, score, rating_before, rating_after, shots, hits, headshots)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![match_id, id, p.team, p.kills, p.deaths, p.score, before, after, p.shots, p.hits, p.headshots],
        )?;
        tx.execute(
            "INSERT INTO ratings (player_id, mode, rating, rounds, wins, kills, deaths, shots, hits, headshots)
             VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (player_id, mode) DO UPDATE SET
                rating = ?3, rounds = rounds + 1, wins = wins + ?4, kills = kills + ?5, deaths = deaths + ?6,
                shots = shots + ?7, hits = hits + ?8, headshots = headshots + ?9",
            params![
                id,
                round.mode,
                after,
                won(*id, p) as i64,
                p.kills,
                p.deaths,
                p.shots,
                p.hits,
                p.headshots
            ],
        )?;
        ratings.push((p.name.clone(), after));
    }
    tx.commit()?;
    Ok(Reply::RoundSaved { ratings })
}

/// The `players` row for `uuid`, made if new, with its name brought up to
/// date. A person new to this database takes over the row of a player from
/// before UUIDs with their name, if there is one, and their history with it.
/// Without a UUID, the row with that name and no UUID.
fn upsert_player(tx: &Transaction, uuid: Option<PlayerUuid>, name: &str, now: i64) -> rusqlite::Result<i64> {
    let Some(uuid) = uuid else {
        return tx.query_row(
            "INSERT INTO players (name, created_at, last_seen) VALUES (?1, ?2, ?2)
             ON CONFLICT (name) WHERE uuid IS NULL DO UPDATE SET last_seen = ?2
             RETURNING id",
            params![name, now],
            |r| r.get(0),
        );
    };
    let uuid = uuid.to_string();
    let known = tx
        .query_row(
            "UPDATE players SET name = ?2, last_seen = ?3 WHERE uuid = ?1 RETURNING id",
            params![uuid, name, now],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = known {
        return Ok(id);
    }
    let claimed = tx
        .query_row(
            "UPDATE players SET uuid = ?1, name = ?2, last_seen = ?3 WHERE uuid IS NULL AND name = ?2 RETURNING id",
            params![uuid, name, now],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = claimed {
        return Ok(id);
    }
    tx.query_row(
        "INSERT INTO players (uuid, name, created_at, last_seen) VALUES (?1, ?2, ?3, ?3) RETURNING id",
        params![uuid, name, now],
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
pub(crate) mod tests {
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

    /// A made-up person's ID: `n` in every byte.
    pub fn uuid(n: u8) -> PlayerUuid {
        PlayerUuid([n; 16])
    }

    /// A Join for `uuid(n)`.
    fn join(n: u8, name: &str) -> Job {
        Job::Join { slot: n, uuid: uuid(n), name: name.into(), mode: "free-for-all".into(), colour: None }
    }

    /// Players' IDs are `uuid` of their name's first byte.
    fn round(winner: &str, players: &[(&str, i16)]) -> RoundRecord {
        RoundRecord {
            map: "arena".into(),
            mode: "free-for-all".into(),
            started_at: 100,
            ended_at: 200,
            winner: Some(winner.into()),
            winning_team: None,
            players: players
                .iter()
                .map(|&(name, score)| RoundPlayer {
                    uuid: Some(uuid(name.as_bytes()[0])),
                    name: name.into(),
                    team: None,
                    kills: score as u16,
                    deaths: 1,
                    score,
                    shots: 10,
                    hits: 2 * score as u16,
                    headshots: score as u16,
                })
                .collect(),
        }
    }

    #[test]
    fn new_player_starts_at_initial_rating() {
        let db = TempDb::new("join");
        let p = Persist::open(&db.0).unwrap();
        p.send(join(3, "ada"));
        assert_eq!(wait(&p), Reply::Joined { slot: 3, uuid: uuid(3), db_id: 1, rating: INITIAL_RATING, colour: None });
    }

    #[test]
    fn round_updates_ratings_and_survives_reopen() {
        let db = TempDb::new("round");
        {
            let p = Persist::open(&db.0).unwrap();
            p.send(Job::Round(round("ada", &[("ada", 5), ("bob", 2)])));
            assert_eq!(wait(&p), Reply::RoundSaved { ratings: vec![("ada".into(), 1016.0), ("bob".into(), 984.0)] });
        }
        // The data is still there after reopening.
        let p = Persist::open(&db.0).unwrap();
        p.send(join(b'a', "ada"));
        assert!(matches!(wait(&p), Reply::Joined { rating: 1016.0, .. }));

        let conn = Connection::open(&db.0).unwrap();
        let (rounds, wins, kills, shots, hits, headshots): (i64, i64, i64, i64, i64, i64) = conn
            .query_row(
                "SELECT rounds, wins, kills, shots, hits, headshots
                 FROM ratings JOIN players ON players.id = player_id WHERE name = 'ada'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .unwrap();
        assert_eq!((rounds, wins, kills, shots, hits, headshots), (1, 1, 5, 10, 10, 5));
        let headshots: i64 = conn
            .query_row(
                "SELECT headshots FROM match_players JOIN players ON players.id = player_id WHERE name = 'bob'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(headshots, 2);
        let players: i64 = conn.query_row("SELECT count(*) FROM players", [], |r| r.get(0)).unwrap();
        assert_eq!(players, 2);
        let winner: String = conn
            .query_row("SELECT name FROM matches JOIN players ON players.id = winner_id", [], |r| r.get(0))
            .unwrap();
        assert_eq!(winner, "ada");
    }

    #[test]
    fn team_round_rates_teams_and_counts_wins_for_the_team() {
        let db = TempDb::new("teams");
        let p = Persist::open(&db.0).unwrap();
        let mut r = round("ada", &[("ada", 5), ("bob", 1), ("cy", 2)]);
        (r.mode, r.winner, r.winning_team) = ("team-deathmatch".into(), None, Some(0));
        for (player, team) in r.players.iter_mut().zip([0, 0, 1]) {
            player.team = Some(team);
        }
        p.send(Job::Round(r));
        assert_eq!(
            wait(&p),
            Reply::RoundSaved { ratings: vec![("ada".into(), 1016.0), ("bob".into(), 1016.0), ("cy".into(), 984.0)] }
        );
        let conn = Connection::open(&db.0).unwrap();
        let wins: Vec<(String, i64, i64)> = conn
            .prepare(
                "SELECT name, wins, mp.team FROM ratings JOIN players ON players.id = ratings.player_id
                 JOIN match_players mp ON mp.player_id = players.id ORDER BY name",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(wins, vec![("ada".into(), 1, 0), ("bob".into(), 1, 0), ("cy".into(), 0, 1)]);
        let team: Option<i64> = conn.query_row("SELECT winning_team FROM matches", [], |r| r.get(0)).unwrap();
        assert_eq!(team, Some(0));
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
    fn colour_is_saved_and_returned_when_not_chosen() {
        let db = TempDb::new("colour");
        let p = Persist::open(&db.0).unwrap();
        let join = |colour| Job::Join { slot: 1, uuid: uuid(1), name: "ada".into(), mode: "free-for-all".into(), colour };
        p.send(join(Some(0x123456)));
        assert!(matches!(wait(&p), Reply::Joined { colour: Some(0x123456), .. }));
        p.send(join(None));
        assert!(matches!(wait(&p), Reply::Joined { colour: Some(0x123456), .. }));
        p.send(join(Some(0xabcdef)));
        assert!(matches!(wait(&p), Reply::Joined { colour: Some(0xabcdef), .. }));
    }

    #[test]
    fn a_rename_keeps_the_player_and_names_can_repeat() {
        let db = TempDb::new("rename");
        let p = Persist::open(&db.0).unwrap();
        p.send(Job::Round(round("ada", &[("ada", 5), ("bob", 2)])));
        wait(&p);
        p.send(join(b'a', "lovelace"));
        let Reply::Joined { db_id, rating, .. } = wait(&p) else { panic!() };
        assert_eq!(rating, 1016.0);
        // Someone else can take the old name, and two people can share one.
        p.send(join(b'c', "ada"));
        let Reply::Joined { db_id: other, rating, .. } = wait(&p) else { panic!() };
        assert_ne!(db_id, other);
        assert_eq!(rating, INITIAL_RATING);
        p.send(join(b'd', "ada"));
        wait(&p);
        let conn = Connection::open(&db.0).unwrap();
        let names: Vec<String> =
            conn.prepare("SELECT name FROM players ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(names, ["lovelace", "bob", "ada", "ada"]);
    }

    #[test]
    fn players_without_uuids_are_their_names() {
        let db = TempDb::new("nameonly");
        let mut conn = open_db(&db.0).unwrap();
        let mut r = round("skill 3 (bot)", &[("skill 3 (bot)", 5), ("skill 5 (bot)", 2)]);
        r.players.iter_mut().for_each(|p| p.uuid = None);
        save_round(&mut conn, &r, 1).unwrap();
        r.players[0].name = "SKILL 3 (BOT)".into();
        save_round(&mut conn, &r, 2).unwrap();
        let players: i64 = conn.query_row("SELECT count(*) FROM players", [], |r| r.get(0)).unwrap();
        assert_eq!(players, 2);
    }

    #[test]
    fn players_from_before_uuids_are_claimed_by_name() {
        let db = TempDb::new("claim");
        {
            // A database from before UUIDs, with one player who has a rating.
            let conn = Connection::open(&db.0).unwrap();
            conn.execute_batch(&MIGRATIONS[..7].concat()).unwrap();
            conn.pragma_update(None, "user_version", 7).unwrap();
            conn.execute_batch(
                "INSERT INTO players (name, created_at, last_seen) VALUES ('ada', 1, 1);
                 INSERT INTO ratings (player_id, mode, rating) VALUES (1, 'free-for-all', 1234);",
            )
            .unwrap();
        }
        let p = Persist::open(&db.0).unwrap();
        p.send(join(1, "ADA"));
        assert_eq!(wait(&p), Reply::Joined { slot: 1, uuid: uuid(1), db_id: 1, rating: 1234.0, colour: None });
        // It's theirs now: someone else with the name is someone new.
        p.send(join(2, "ada"));
        assert!(matches!(wait(&p), Reply::Joined { db_id: 2, rating: INITIAL_RATING, .. }));
        let conn = Connection::open(&db.0).unwrap();
        let claimed: String = conn.query_row("SELECT uuid FROM players WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(claimed, "01010101-0101-0101-0101-010101010101");
    }
}
