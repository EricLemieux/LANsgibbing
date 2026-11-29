use std::process::exit;
use std::sync::Arc;

use lan_fps_server::game::Game;
use lan_fps_server::map::Map;
use lan_fps_server::mode::Deathmatch;
use lan_fps_server::persist::Persist;
use lan_fps_server::protocol::TICK_RATE;
use lan_fps_server::server::Server;

const USAGE: &str = "\
usage: lan-fps-server [options]
  --bind ADDR          UDP address to listen on (default 0.0.0.0:7777)
  --map PATH           map file (default maps/arena.map)
  --score-limit N      kills to win a round, 0 for none (default 20)
  --time-limit SECS    round length (default 600)
  --intermission SECS  pause between rounds (default 10)
  --db PATH            SQLite file for players, ratings and results
                       (default data/lan-fps.db; created if missing)
  --no-db              run without a database: no ratings, nothing saved";

fn main() {
    let mut bind = "0.0.0.0:7777".to_string();
    let mut map_path = "maps/arena.map".to_string();
    let mut score_limit: i16 = 20;
    let mut time_limit: u32 = 600;
    let mut intermission: u32 = 10;
    let mut db_path = Some("data/lan-fps.db".to_string());

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")));
        match flag.as_str() {
            "--bind" => bind = value(),
            "--map" => map_path = value(),
            "--score-limit" => score_limit = parse(&flag, &value()),
            "--time-limit" => time_limit = parse(&flag, &value()),
            "--intermission" => intermission = parse(&flag, &value()),
            "--db" => db_path = Some(value()),
            "--no-db" => db_path = None,
            "-h" | "--help" => {
                println!("{USAGE}");
                return;
            }
            other => fail(&format!("unknown option {other}")),
        }
    }

    let map = Map::load(map_path.as_ref()).unwrap_or_else(|e| fail(&format!("can't load map {map_path}: {e}")));
    eprintln!("map {:?}: {} boxes, {} spawns", map.name, map.boxes.len(), map.spawns.len());
    let mode = Deathmatch { score_limit, time_limit_ticks: time_limit * TICK_RATE as u32 };
    let game = Game::new(Arc::new(map), Box::new(mode), intermission * TICK_RATE as u32);
    let persist = db_path.map(|path| {
        let path = std::path::PathBuf::from(path);
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("can't create {}: {e}", dir.display())));
        }
        let p = Persist::open(&path).unwrap_or_else(|e| fail(&format!("can't open database {}: {e}", path.display())));
        eprintln!("database {}", path.display());
        p
    });
    let server = Server::bind(&bind, game, persist).unwrap_or_else(|e| fail(&format!("failed to bind {bind}: {e}")));
    eprintln!("lan-fps server listening on {}", server.local_addr().map_or(bind, |a| a.to_string()));
    server.run();
}

fn parse<T: std::str::FromStr>(flag: &str, value: &str) -> T {
    value.parse().unwrap_or_else(|_| fail(&format!("bad value for {flag}: {value}")))
}

fn fail(message: &str) -> ! {
    eprintln!("{message}\n{USAGE}");
    exit(2);
}
