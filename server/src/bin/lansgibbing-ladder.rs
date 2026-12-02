use std::path::{Path, PathBuf};
use std::process::exit;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Instant;

use lansgibbing_server::bot::{ladder, Nav};
use lansgibbing_server::map::Map;
use lansgibbing_server::persist::{open_db, save_round, unix_now, Reply};
use lansgibbing_server::protocol::{MAX_BOT_SKILL, MAX_PLAYERS, TICK_RATE};
use lansgibbing_server::rng::Rng;

const USAGE: &str = "\
usage: lansgibbing-ladder [options]
  --rounds N           rounds to play (default 100); 0 only exports
  --players N          bots in each round, each a different skill (default 4)
  --skills MIN-MAX     skill levels in the ladder (default 0-10)
  --maps LIST          maps, comma-separated: names in maps/ or paths to .map
                       files; each round is on one at random
                       (default arena,duel,ramps,shipment)
  --score-limit N      kills to win a round, 0 for none (default 20)
  --time-limit SECS    round length (default 600)
  --threads N          rounds played at once (default one per CPU)
  --db PATH            SQLite file for the bots' ratings and rounds (default
                       data/bot-ladder.db; created if missing). Ratings carry
                       on from earlier runs
  --fresh              delete the database first
  --out DIR            where the CSV files go (default dist/bot-ladder)
  -V, --version        print the version

Rounds of free-for-all between bots, played in memory as fast as the CPU
allows, each rated by Elo as the server rates people. The bot for skill N is
the player \"skill N (bot)\". After the rounds, DIR gets rounds.csv (each
player's score, shots, hits, headshots and rating in every round), elo.csv
(everyone's rating after each round, a column per player) and skills.csv
(totals). Shots, hits and headshots count hitscan weapons only.";

fn main() {
    let mut rounds: usize = 100;
    let mut players: usize = 4;
    let mut skills = (0, MAX_BOT_SKILL);
    let mut maps = "arena,duel,ramps,shipment".to_string();
    let mut score_limit: i16 = 20;
    let mut time_limit: u32 = 600;
    let mut threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut db_path = PathBuf::from("data/bot-ladder.db");
    let mut fresh = false;
    let mut out = PathBuf::from("dist/bot-ladder");

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")));
        match flag.as_str() {
            "--rounds" => rounds = parse(&flag, &value()),
            "--players" => players = parse(&flag, &value()),
            "--skills" => skills = parse_skills(&value()),
            "--maps" => maps = value(),
            "--score-limit" => score_limit = parse(&flag, &value()),
            "--time-limit" => time_limit = parse(&flag, &value()),
            "--threads" => threads = parse(&flag, &value()),
            "--db" => db_path = value().into(),
            "--fresh" => fresh = true,
            "--out" => out = value().into(),
            "-V" | "--version" => {
                println!("lansgibbing-ladder {}", lansgibbing_server::VERSION);
                return;
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return;
            }
            other => fail(&format!("unknown option {other}")),
        }
    }
    let levels: Vec<u8> = (skills.0..=skills.1).collect();
    // Each bot plays a different skill, so there can't be more than skills.
    let most = levels.len().min(MAX_PLAYERS);
    if players < 2 || players > most {
        fail(&format!("--players must be 2 to {most} with --skills {}-{}", skills.0, skills.1));
    }
    if score_limit == 0 && time_limit == 0 {
        fail("rounds need a --score-limit or a --time-limit");
    }
    if threads == 0 {
        fail("--threads must be at least 1");
    }

    if fresh {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", db_path.display()));
        }
    }
    if let Some(dir) = db_path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("can't create {}: {e}", dir.display())));
    }
    let mut conn =
        open_db(&db_path).unwrap_or_else(|e| fail(&format!("can't open database {}: {e}", db_path.display())));

    if rounds > 0 {
        let maps = load_maps(&maps);
        let started = Instant::now();
        let (tx, rx) = channel();
        let next = AtomicUsize::new(0);
        let mut seeds = Rng::from_time();
        let seed = seeds.next_u64();
        eprintln!(
            "{rounds} rounds of {players} bots from skill {}-{} on {} threads, saving to {}",
            skills.0,
            skills.1,
            threads.min(rounds),
            db_path.display()
        );
        std::thread::scope(|s| {
            for _ in 0..threads.min(rounds) {
                let (tx, next, maps, levels) = (tx.clone(), &next, &maps, &levels);
                s.spawn(move || {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= rounds {
                            break;
                        }
                        let mut rng = Rng::new(seed ^ (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                        let (map, nav) = &maps[rng.range(0, maps.len() as u32 - 1) as usize];
                        // The first `players` of a shuffle.
                        let mut picked = levels.clone();
                        for j in 0..players {
                            let k = rng.range(j as u32, picked.len() as u32 - 1) as usize;
                            picked.swap(j, k);
                        }
                        picked.truncate(players);
                        let ticks = time_limit.saturating_mul(TICK_RATE as u32);
                        let round = ladder::play(map.clone(), nav.clone(), &picked, score_limit, ticks, rng.next_u64());
                        if tx.send(round).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(tx);
            for (done, round) in rx.into_iter().enumerate() {
                let reply = save_round(&mut conn, &round, unix_now())
                    .unwrap_or_else(|e| fail(&format!("can't save a round: {e}")));
                let Reply::RoundSaved { ratings } = reply else { unreachable!() };
                let mut rows: Vec<_> = round.players.iter().zip(&ratings).collect();
                rows.sort_by_key(|(p, _)| std::cmp::Reverse(p.score));
                let rows: Vec<_> = rows
                    .iter()
                    .map(|(p, (name, rating))| {
                        let skill = ladder::skill_of(name).map_or(name.clone(), |s| format!("skill {s}"));
                        format!("{skill} {} ({rating:.0})", p.score)
                    })
                    .collect();
                let secs = round.ended_at - round.started_at;
                println!("{}/{rounds} {} {}:{:02}  {}", done + 1, round.map, secs / 60, secs % 60, rows.join(", "));
            }
        });
        eprintln!("played {rounds} rounds in {:.1} s", started.elapsed().as_secs_f32());
    }

    ladder::export(&conn, &out).unwrap_or_else(|e| fail(&format!("can't export to {}: {e}", out.display())));
    let standings = ladder::standings(&conn).unwrap_or_else(|e| fail(&format!("can't read ratings: {e}")));
    println!("\nplayer          rating  rounds  wins  kills  deaths  accuracy  headshots");
    for s in &standings {
        println!(
            "{:15} {:6.0}  {:6}  {:4}  {:5}  {:6}  {:7.1}%  {:5} ({:.1}% of hits)",
            s.name,
            s.rating,
            s.rounds,
            s.wins,
            s.kills,
            s.deaths,
            100.0 * s.accuracy(),
            s.headshots,
            100.0 * s.headshot_share(),
        );
    }
    eprintln!("\n{}: rounds.csv, elo.csv, skills.csv", out.display());
}

/// Each map with its nav, built at once on threads of their own.
fn load_maps(list: &str) -> Vec<(Arc<Map>, Arc<Nav>)> {
    let paths: Vec<PathBuf> = list
        .split(',')
        .map(str::trim)
        .map(|m| match m.ends_with(".map") || m.contains('/') {
            true => m.into(),
            false => Path::new("maps").join(format!("{m}.map")),
        })
        .collect();
    std::thread::scope(|s| {
        let built: Vec<_> = paths
            .iter()
            .map(|path| {
                s.spawn(move || {
                    let map =
                        Map::load(path).unwrap_or_else(|e| fail(&format!("can't load map {}: {e}", path.display())));
                    let nav = Nav::build(&map);
                    (Arc::new(map), Arc::new(nav))
                })
            })
            .collect();
        built.into_iter().map(|t| t.join().unwrap_or_else(|_| exit(1))).collect()
    })
}

/// `MIN-MAX` or one number, each 0..=MAX_BOT_SKILL.
fn parse_skills(value: &str) -> (u8, u8) {
    let (lo, hi) = value.split_once('-').unwrap_or((value, value));
    let (lo, hi): (u8, u8) = (parse("--skills", lo.trim()), parse("--skills", hi.trim()));
    if lo > hi || hi > MAX_BOT_SKILL {
        fail(&format!("--skills must be 0 to {MAX_BOT_SKILL}, low then high, like 2-10"));
    }
    (lo, hi)
}

fn parse<T: std::str::FromStr>(flag: &str, value: &str) -> T {
    value.parse().unwrap_or_else(|_| fail(&format!("bad value for {flag}: {value}")))
}

fn fail(message: &str) -> ! {
    eprintln!("{message}\n{USAGE}");
    exit(2);
}
