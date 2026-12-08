use std::process::exit;
use std::sync::Arc;

use lansgibbing_server::admin;
use lansgibbing_server::game::Game;
use lansgibbing_server::map::Map;
use lansgibbing_server::mode::{self, Rules};
use lansgibbing_server::persist::Persist;
use lansgibbing_server::protocol::{Weapon, MAX_BOT_SKILL, MAX_PLAYERS, TICK_RATE};
use lansgibbing_server::server::{BotSettings, Server, DEFAULT_BOT_SKILL};
use lansgibbing_server::sim::{SpawnWeapon, WeaponRules};

const USAGE: &str = "\
usage: lansgibbing-server [options]
  --bind ADDR          UDP address to listen on (default 0.0.0.0:7777)
  --map PATH           map file (default maps/shipment.map)
  --maps DIR           folder of .map files the web admin can switch to
                       (default maps)
  --mode NAME          game mode: free-for-all (random spawn weapons),
                       team-deathmatch (red against blue),
                       capture-the-flag (needs a map with a flag for each
                       team), conquest (needs a map with points) or
                       turkey-hunt (default free-for-all)
  --score-limit N      score to win a round, a team's in team modes, 0 for
                       none: kills (default 20 in free-for-all, 100 in
                       team-deathmatch), captures (3), conquest points
                       (100) or seconds as the turkey (90)
  --time-limit SECS    round length (default 600)
  --intermission SECS  pause between rounds (default 10)
  --weapons LIST       weapons in the game, comma-separated (default
                       pistol,rifle,sniper,rocket,grenade,shotgun). Random weapon
                       spawners pick from these; spawners for other weapons
                       stay empty. With grenade, players spawn with one
  --spawn-weapon NAME  what players spawn holding: one of --weapons other than
                       grenade, none, or random for a random one each spawn
                       (default the mode's: random in free-for-all and
                       turkey-hunt, rifle in the team modes). Each mode
                       also gives a pistol as a secondary weapon
  --db PATH            SQLite file for players, ratings and results
                       (default data/lansgibbing.db; created if missing)
  --no-db              run without a database: no ratings, nothing saved
  --admin ADDR         web admin address (default 127.0.0.1:7780). It asks
                       for the password in LANSGIBBING_ADMIN_PASSWORD; unset,
                       the server makes one up and prints it, and set but
                       empty, there's no login
  --no-admin           don't start the web admin
  --lobby N            while at least one person is playing or watching, the
                       server adds bots until there are N players, and drops
                       one for each person who joins; 0 for no bots
                       (default 8)
  --bot-skill MIN-MAX  each bot plays at a skill picked at random from this
                       range when it joins and every round: 0 stands still,
                       1 walks about, 10 is about as good as a person. One
                       number sets them all (default 3-8)
  -V, --version        print the version

The web admin can change --lobby, --bot-skill, --score-limit, --time-limit
and --intermission while the server runs, and start a round on another map
in another --mode with other --weapons and --spawn-weapon.";

fn main() {
    let mut bind = "0.0.0.0:7777".to_string();
    let mut map_path = "maps/shipment.map".to_string();
    let mut maps_dir = "maps".to_string();
    let mut mode_name = "free-for-all".to_string();
    let mut score_limit: Option<i16> = None;
    let mut time_limit: u32 = 600;
    let mut intermission: u32 = 10;
    let mut weapons = Weapon::ALL.to_vec();
    let mut spawn_weapon: Option<SpawnWeapon> = None;
    let mut db_path = Some("data/lansgibbing.db".to_string());
    let mut admin_addr = Some("127.0.0.1:7780".to_string());
    let mut bots = BotSettings { lobby: 8, skill: DEFAULT_BOT_SKILL };

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")));
        match flag.as_str() {
            "--bind" => bind = value(),
            "--map" => map_path = value(),
            "--maps" => maps_dir = value(),
            "--mode" => mode_name = value(),
            "--score-limit" => score_limit = Some(parse(&flag, &value())),
            "--time-limit" => time_limit = parse(&flag, &value()),
            "--intermission" => intermission = parse(&flag, &value()),
            "--weapons" => weapons = parse_weapons(&value()),
            "--spawn-weapon" => {
                let name = value();
                spawn_weapon = Some(match name.as_str() {
                    "none" => SpawnWeapon::Nothing,
                    "random" => SpawnWeapon::Random,
                    _ => match weapon(&name) {
                        w if w.thrown() => fail(&format!("--spawn-weapon can't be {name}: it's thrown, not held")),
                        w => SpawnWeapon::Fixed(w),
                    },
                });
            }
            "--db" => db_path = Some(value()),
            "--no-db" => db_path = None,
            "--admin" => admin_addr = Some(value()),
            "--no-admin" => admin_addr = None,
            "--lobby" => bots.lobby = parse(&flag, &value()),
            "--bot-skill" => bots.skill = parse_skill(&value()),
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
        "map {:?}: {boxes} boxes ({} rotated), {} hulls ({} collision axes), {} spawns, {} weapon spawners, \
         {} health packs, {} barrels, {} flags, {} points",
        map.name,
        map.obbs.len(),
        map.hulls.len(),
        map.hulls.iter().map(|h| h.axes()).sum::<usize>(),
        map.spawns.len(),
        map.weapons.len(),
        map.health_packs.len(),
        map.barrels.len(),
        map.flags.len(),
        map.points.len()
    );
    let [default_spawn, secondary] = mode::loadout(&mode_name);
    let spawn_weapon = spawn_weapon.unwrap_or(match default_spawn {
        SpawnWeapon::Fixed(w) if !weapons.contains(&w) => {
            weapons.iter().find(|w| !w.thrown()).map_or(SpawnWeapon::Nothing, |&w| SpawnWeapon::Fixed(w))
        }
        w => w,
    });
    let secondary = match secondary {
        SpawnWeapon::Fixed(w) if !weapons.contains(&w) => SpawnWeapon::Nothing,
        w => w,
    };
    let holding = match spawn_weapon {
        SpawnWeapon::Fixed(w) if !weapons.contains(&w) => {
            fail(&format!("--spawn-weapon {} isn't one of --weapons", w.name()))
        }
        SpawnWeapon::Fixed(w) => w.name(),
        SpawnWeapon::Nothing => "none",
        SpawnWeapon::Random => "a random one",
    };
    let holding = match secondary {
        SpawnWeapon::Fixed(w) if w.name() != holding => format!("{holding} and {}", w.name()),
        SpawnWeapon::Random => format!("{holding} and a random one"),
        _ => holding.to_string(),
    };
    let holding = if weapons.contains(&Weapon::Grenade) { format!("{holding}, and a grenade") } else { holding };
    eprintln!("weapons: {}; players spawn with {holding}", names(&weapons));
    let empty = map.weapons.iter().filter(|s| s.weapon.is_some_and(|w| !weapons.contains(&w))).count();
    if empty > 0 {
        let unused: Vec<_> =
            Weapon::ALL.into_iter().filter(|&w| !weapons.contains(&w) && map.weapons.iter().any(|s| s.weapon == Some(w))).collect();
        eprintln!("warning: {empty} weapon spawners stay empty: {} not in --weapons", names(&unused));
    }
    let weapons = WeaponRules { available: weapons, spawn_weapon, secondary };
    let score_limit = score_limit.unwrap_or_else(|| mode::score_limit(&mode_name));
    let rules = Rules { score_limit, time_limit_ticks: time_limit * TICK_RATE as u32, weapons };
    let mode = mode::new(&mode_name, rules).unwrap_or_else(|| fail(&format!("unknown mode {mode_name}")));
    mode::check(&mode_name, &map).unwrap_or_else(|e| fail(&e));
    eprintln!("mode: {}", mode.name());
    let game = Game::new(Arc::new(map), mode, intermission * TICK_RATE as u32);
    let persist = db_path.clone().map(|path| {
        let path = std::path::PathBuf::from(path);
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("can't create {}: {e}", dir.display())));
        }
        let p = Persist::open(&path).unwrap_or_else(|e| fail(&format!("can't open database {}: {e}", path.display())));
        eprintln!("database {}", path.display());
        p
    });
    if bots.lobby > MAX_PLAYERS {
        fail(&format!("--lobby can't be over {MAX_PLAYERS}"));
    }
    let mut server = Server::bind(&bind, game, persist).unwrap_or_else(|e| fail(&format!("failed to bind {bind}: {e}")));
    server.set_bots(bots);
    if bots.lobby > 0 {
        let (lo, hi) = bots.skill;
        let skill = if lo == hi { lo.to_string() } else { format!("{lo}-{hi}") };
        eprintln!("bots fill the game to {} players, at skill {skill}", bots.lobby);
    }
    if let Some(addr) = admin_addr {
        // Unset makes one up, empty means no login.
        let (password, generated) = match std::env::var("LANSGIBBING_ADMIN_PASSWORD") {
            Ok(p) if p.is_empty() => (None, false),
            Ok(p) => (Some(p), false),
            Err(std::env::VarError::NotPresent) => (Some(admin::generate_password()), true),
            Err(e) => fail(&format!("LANSGIBBING_ADMIN_PASSWORD: {e}")),
        };
        let path = std::path::PathBuf::from(&maps_dir);
        let (local, link) = admin::start(&addr, db_path.as_ref().map(Into::into), path, password.clone())
            .unwrap_or_else(|e| fail(&format!("failed to start admin on {addr}: {e}")));
        server.set_admin(link);
        eprintln!("admin at http://{local}/, with maps from {maps_dir}");
        if let Some(p) = password.as_deref().filter(|_| generated) {
            eprintln!("admin password: {p} (any user name; set LANSGIBBING_ADMIN_PASSWORD to choose one, or to empty for none)");
        }
        if password.is_none() && !local.ip().is_loopback() {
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

/// `MIN-MAX` or one number, each 0..=MAX_BOT_SKILL.
fn parse_skill(value: &str) -> (u8, u8) {
    let (lo, hi) = value.split_once('-').unwrap_or((value, value));
    let (lo, hi): (u8, u8) = (parse("--bot-skill", lo.trim()), parse("--bot-skill", hi.trim()));
    if lo > hi || hi > MAX_BOT_SKILL {
        fail(&format!("--bot-skill must be 0 to {MAX_BOT_SKILL}, low then high, like 3-8"));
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
