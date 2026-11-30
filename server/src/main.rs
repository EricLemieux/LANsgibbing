use std::process::exit;
use std::sync::Arc;

use lansgibbing_server::admin;
use lansgibbing_server::game::Game;
use lansgibbing_server::map::Map;
use lansgibbing_server::mode::Deathmatch;
use lansgibbing_server::persist::Persist;
use lansgibbing_server::protocol::{Weapon, TICK_RATE};
use lansgibbing_server::server::Server;
use lansgibbing_server::sim::WeaponRules;

const USAGE: &str = "\
usage: lansgibbing-server [options]
  --bind ADDR          UDP address to listen on (default 0.0.0.0:7777)
  --map PATH           map file (default maps/arena.map)
  --maps DIR           folder of .map files the web admin can switch to
                       (default maps)
  --score-limit N      kills to win a round, 0 for none (default 20)
  --time-limit SECS    round length (default 600)
  --intermission SECS  pause between rounds (default 10)
  --weapons LIST       weapons in the game, comma-separated (default
                       pistol,rifle,sniper,rocket). Random weapon spawners pick
                       from these; spawners for other weapons stay empty
  --spawn-weapon NAME  what players spawn holding: one of --weapons, or none
                       (default the first of --weapons)
  --db PATH            SQLite file for players, ratings and results
                       (default data/lansgibbing.db; created if missing)
  --no-db              run without a database: no ratings, nothing saved
  --admin ADDR         web admin address (default 127.0.0.1:7780). It has
                       no login, so only bind it beyond loopback on a
                       network you trust
  --no-admin           don't start the web admin
  -V, --version        print the version";

fn main() {
    let mut bind = "0.0.0.0:7777".to_string();
    let mut map_path = "maps/arena.map".to_string();
    let mut maps_dir = "maps".to_string();
    let mut score_limit: i16 = 20;
    let mut time_limit: u32 = 600;
    let mut intermission: u32 = 10;
    let mut weapons = Weapon::ALL.to_vec();
    let mut spawn_weapon: Option<Option<Weapon>> = None;
    let mut db_path = Some("data/lansgibbing.db".to_string());
    let mut admin_addr = Some("127.0.0.1:7780".to_string());

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")));
        match flag.as_str() {
            "--bind" => bind = value(),
            "--map" => map_path = value(),
            "--maps" => maps_dir = value(),
            "--score-limit" => score_limit = parse(&flag, &value()),
            "--time-limit" => time_limit = parse(&flag, &value()),
            "--intermission" => intermission = parse(&flag, &value()),
            "--weapons" => weapons = parse_weapons(&value()),
            "--spawn-weapon" => {
                let name = value();
                spawn_weapon = Some(match name.as_str() {
                    "none" => None,
                    _ => Some(weapon(&name)),
                });
            }
            "--db" => db_path = Some(value()),
            "--no-db" => db_path = None,
            "--admin" => admin_addr = Some(value()),
            "--no-admin" => admin_addr = None,
            "-V" | "--version" => {
                println!("lansgibbing-server {}", lansgibbing_server::VERSION);
                return;
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return;
            }
            other => fail(&format!("unknown option {other}")),
        }
    }

    let map = Map::load(map_path.as_ref()).unwrap_or_else(|e| fail(&format!("can't load map {map_path}: {e}")));
    let boxes = map.boxes.len() + map.obbs.len();
    eprintln!(
        "map {:?}: {boxes} boxes ({} rotated), {} spawns, {} weapon spawners",
        map.name,
        map.obbs.len(),
        map.spawns.len(),
        map.weapons.len()
    );
    let spawn_weapon = spawn_weapon.unwrap_or(Some(weapons[0]));
    if let Some(w) = spawn_weapon.filter(|w| !weapons.contains(w)) {
        fail(&format!("--spawn-weapon {} isn't one of --weapons", w.name()));
    }
    eprintln!("weapons: {}; players spawn with {}", names(&weapons), spawn_weapon.map_or("none", Weapon::name));
    let empty = map.weapons.iter().filter(|s| s.weapon.is_some_and(|w| !weapons.contains(&w))).count();
    if empty > 0 {
        let unused: Vec<_> =
            Weapon::ALL.into_iter().filter(|&w| !weapons.contains(&w) && map.weapons.iter().any(|s| s.weapon == Some(w))).collect();
        eprintln!("warning: {empty} weapon spawners stay empty: {} not in --weapons", names(&unused));
    }
    let weapons = WeaponRules { available: weapons, spawn_weapon };
    let mode = Deathmatch { score_limit, time_limit_ticks: time_limit * TICK_RATE as u32, weapons };
    let game = Game::new(Arc::new(map), Box::new(mode), intermission * TICK_RATE as u32);
    let persist = db_path.clone().map(|path| {
        let path = std::path::PathBuf::from(path);
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("can't create {}: {e}", dir.display())));
        }
        let p = Persist::open(&path).unwrap_or_else(|e| fail(&format!("can't open database {}: {e}", path.display())));
        eprintln!("database {}", path.display());
        p
    });
    let mut server = Server::bind(&bind, game, persist).unwrap_or_else(|e| fail(&format!("failed to bind {bind}: {e}")));
    if let Some(addr) = admin_addr {
        let (local, link) = admin::start(&addr, db_path.as_ref().map(Into::into), std::path::PathBuf::from(&maps_dir))
            .unwrap_or_else(|e| fail(&format!("failed to start admin on {addr}: {e}")));
        server.set_admin(link);
        eprintln!("admin at http://{local}/, with maps from {maps_dir}");
        if !local.ip().is_loopback() {
            eprintln!("warning: the admin has no login; anyone who can reach {local} can kick players");
        }
    }
    eprintln!("LANsgibbing server {} listening on {}", lansgibbing_server::VERSION, server.local_addr().map_or(bind, |a| a.to_string()));
    server.run();
}

fn weapon(name: &str) -> Weapon {
    Weapon::from_name(name).unwrap_or_else(|| fail(&format!("unknown weapon {name}")))
}

fn names(weapons: &[Weapon]) -> String {
    weapons.iter().map(|w| w.name()).collect::<Vec<_>>().join(", ")
}

/// A comma-separated list of weapon names, at least one, no repeats.
fn parse_weapons(list: &str) -> Vec<Weapon> {
    let mut weapons = Vec::new();
    for w in list.split(',').map(|name| weapon(name.trim())) {
        if weapons.contains(&w) {
            fail(&format!("--weapons lists {} twice", w.name()));
        }
        weapons.push(w);
    }
    weapons
}

fn parse<T: std::str::FromStr>(flag: &str, value: &str) -> T {
    value.parse().unwrap_or_else(|_| fail(&format!("bad value for {flag}: {value}")))
}

fn fail(message: &str) -> ! {
    eprintln!("{message}\n{USAGE}");
    exit(2);
}
