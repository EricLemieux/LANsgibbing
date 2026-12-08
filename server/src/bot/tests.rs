//! Bots playing each other through `Offline`.

use std::sync::Arc;

use super::{Nav, Offline};
use crate::game::Game;
use crate::map::{Map, Vec3};
use crate::mode::{self, FreeForAll, GameMode, Rules};
use crate::protocol::{KillCause, ObjectiveEvent, ServerMsg, VehicleState, Weapon, MAX_HEALTH, TICK_RATE};
use crate::sim::WeaponRules;

fn load(name: &str) -> Arc<Map> {
    Arc::new(Map::load(format!("{}/tests/maps/{name}.map", env!("CARGO_MANIFEST_DIR")).as_ref()).unwrap())
}

struct Played {
    game: Game,
    /// Every event message, in order.
    events: Vec<ServerMsg>,
    /// Each player's position after every tick.
    trail: Vec<Vec<Vec3>>,
    /// Ticks each player spent sprinting, and crouched.
    stances: Vec<[u32; 2]>,
    /// Ticks each player spent in a vehicle.
    rode: Vec<u32>,
    /// The vehicles after every tick.
    vehicles: Vec<Vec<VehicleState>>,
}

/// Bots of the given skills play `secs` of free-for-all on `map`.
fn play(map: Arc<Map>, rules: WeaponRules, skills: &[u8], secs: u32) -> Played {
    play_after(map, rules, skills, secs, |_| {})
}

/// As `play`, with `setup` run on the game once the bots are in.
fn play_after(map: Arc<Map>, rules: WeaponRules, skills: &[u8], secs: u32, setup: impl FnOnce(&mut Game)) -> Played {
    let mode = FreeForAll(Rules { score_limit: 0, time_limit_ticks: u32::MAX / 2, weapons: rules });
    play_mode(map, Box::new(mode), skills, secs, setup)
}

/// As `play_after`, in another mode.
fn play_mode(map: Arc<Map>, mode: Box<dyn GameMode>, skills: &[u8], secs: u32, setup: impl FnOnce(&mut Game)) -> Played {
    let nav = Arc::new(Nav::build(&map));
    let bots: Vec<_> = skills.iter().enumerate().map(|(i, &skill)| (format!("b{i} (bot)"), skill)).collect();
    let mut offline = Offline::new(Game::new(map, mode, 300), nav, &bots, 1000);
    setup(&mut offline.game);
    let n = skills.len();
    let (mut events, mut trail, mut stances) = (Vec::new(), vec![Vec::new(); n], vec![[0; 2]; n]);
    let (mut rode, mut vehicles) = (vec![0; n], Vec::new());
    for _ in 0..secs * TICK_RATE as u32 {
        events.extend(offline.step());
        for i in 0..n {
            let me = offline.game.world.player(i as u8).unwrap();
            trail[i].push(me.pos);
            stances[i][0] += me.sprinting as u32;
            stances[i][1] += me.crouched as u32;
            rode[i] += me.vehicle.is_some() as u32;
        }
        vehicles.push(offline.game.world.vehicle_states());
    }
    Played { game: offline.game, events, trail, stances, rode, vehicles }
}

fn shots_by(p: &Played, id: u8) -> usize {
    p.events.iter().filter(|m| matches!(m, ServerMsg::ShotFired { shooter, .. } if *shooter == id)).count()
}

fn kills(p: &Played, id: u8) -> u16 {
    p.game.scores[&id].kills
}

#[test]
fn skill_0_stands_still_and_skill_1_only_walks() {
    let p = play(load("arena"), WeaponRules::default(), &[0, 1], 30);
    assert!(p.trail[0].windows(2).all(|w| w[0] == w[1]), "skill 0 moved");
    let walked: f32 = p.trail[1].windows(2).map(|w| super::nav::flat_dist(w[0], w[1])).sum();
    assert!(walked > 30.0, "skill 1 walked {walked} m");
    assert_eq!(shots_by(&p, 0) + shots_by(&p, 1), 0);
}

#[test]
fn bots_leave_teammates_alone() {
    let together = |g: &mut Game| {
        for id in [0, 1] {
            g.scores.get_mut(&id).unwrap().team = Some(1);
            g.world.set_team(id, Some(1));
        }
    };
    let p = play_after(load("duel"), WeaponRules::default(), &[10, 10], 30, together);
    assert_eq!(shots_by(&p, 0) + shots_by(&p, 1), 0);
}

#[test]
fn skill_10_beats_skill_2() {
    let p = play(load("duel"), WeaponRules::default(), &[10, 2], 60);
    let (good, poor) = (kills(&p, 0), kills(&p, 1));
    assert!(good >= 8 && good >= 3 * poor.max(1), "skill 10 got {good} kills, skill 2 got {poor}");
}

#[test]
fn skill_6_beats_skill_3() {
    let p = play(load("arena"), WeaponRules::default(), &[6, 3], 180);
    let (good, poor) = (kills(&p, 0), kills(&p, 1));
    assert!(good >= 8 && 2 * good > 3 * poor, "skill 6 got {good} kills, skill 3 got {poor}");
}

#[test]
fn good_bots_sprint_about_and_crouch_in_fights() {
    let p = play(load("arena"), WeaponRules::default(), &[8, 8], 120);
    for (i, [sprinting, crouched]) in p.stances.iter().enumerate() {
        assert!(*sprinting > 5 * TICK_RATE as u32 && *crouched > TICK_RATE as u32, "bot {i}: {:?}", p.stances[i]);
    }
}

#[test]
fn bots_trade_up_to_the_rocket_launcher() {
    let p = play(load("arena"), WeaponRules::default(), &[6], 30);
    let me = p.game.world.player(0).unwrap();
    assert!(me.weapons.contains(&Some(Weapon::Rocket)), "{:?}", me.weapons);
}

#[test]
fn bots_jump_up_blocks_for_a_weapon() {
    let tower = "\
lansgibbing-map 1
name tower
bounds -10 -10 10 10
box -3 0 -3 3 1 3
box -1 1 -1 1 2 1
spawn 0 0 8 0
weapon 0 2 0 sniper
";
    let p = play(Arc::new(Map::parse(tower).unwrap()), WeaponRules::default(), &[7], 20);
    let me = p.game.world.player(0).unwrap();
    assert_eq!(me.weapons, [Some(Weapon::Pistol), Some(Weapon::Sniper)]);
}

#[test]
fn bots_crouch_jump_onto_ledges_for_a_weapon() {
    // 1.7 m: too high for a jump, not for a crouch jump.
    let ledge = "\
lansgibbing-map 1
name ledge
bounds -10 -10 10 10
box -10 0 -10 10 1.7 -6
spawn 0 0 5 0
weapon 0 1.7 -8 sniper
";
    let map = Arc::new(Map::parse(ledge).unwrap());
    let nav = Nav::build(&map);
    let up = nav.nearest([0.0, 1.7, -8.0]).unwrap();
    assert!(nav.nodes[up as usize].reachable);
    let p = play(map, WeaponRules::default(), &[7], 20);
    let me = p.game.world.player(0).unwrap();
    assert_eq!(me.weapons, [Some(Weapon::Pistol), Some(Weapon::Sniper)]);
}

#[test]
fn bots_give_up_on_weapons_they_cant_reach() {
    // The spawn up on the ledge makes it somewhere a bot can be, but nobody
    // on the floor can climb up there.
    let ledge = "\
lansgibbing-map 1
name ledge
bounds -10 -10 10 10
box -10 0 -10 10 2 -6
spawn 0 0 5 0
spawn 0 2 -8 0
weapon 0 2 -8 sniper
";
    let p = play(Arc::new(Map::parse(ledge).unwrap()), WeaponRules::default(), &[6], 20);
    let walked: f32 = p.trail[0].windows(2).map(|w| super::nav::flat_dist(w[0], w[1])).sum();
    assert!(walked > 20.0, "walked {walked} m");
}

#[test]
fn hurt_bots_fetch_health_from_behind_a_wall() {
    let clinic = "\
lansgibbing-map 1
name clinic
bounds -10 -10 10 10
box -4 0 -1 4 2 1
spawn 0 0 5 0
health 0 0 -5
";
    let p = play_after(Arc::new(Map::parse(clinic).unwrap()), WeaponRules::default(), &[5], 10, |g| {
        g.world.set_health(0, 40)
    });
    assert_eq!(p.game.world.player(0).unwrap().health, MAX_HEALTH);
    assert_eq!(p.game.world.health_packs(), vec![false]);
}

/// An open field with a spawn at each end and a vehicle of `kind` beside
/// the first, on `half` metres either way of the middle.
fn field(half: f32, kind: &str) -> Arc<Map> {
    let (h, end) = (half, half - 10.0);
    let text = format!(
        "lansgibbing-map 1\nname field\nbounds {} {} {h} {h}\nspawn 0 0 {end} 0\nspawn 0 0 {} 3.14159\n\
         vehicle 6 0 {end} 0 {kind}\n",
        -h,
        -h,
        -end
    );
    Arc::new(Map::parse(&text).unwrap())
}

/// How far vehicle `v` went over the play.
fn driven(p: &Played, v: u8) -> f32 {
    let at = |states: &Vec<VehicleState>| states.iter().find(|s| s.id == v).map(|s| s.pos);
    p.vehicles.windows(2).filter_map(|w| Some(super::nav::flat_dist(at(&w[0])?, at(&w[1])?))).sum()
}

#[test]
fn bots_get_into_a_car_and_drive_it() {
    let p = play(field(40.0, "car"), WeaponRules::default(), &[6], 60);
    assert!(p.rode[0] > 10 * TICK_RATE as u32, "rode for {} ticks", p.rode[0]);
    let far = driven(&p, 0);
    assert!(far > 100.0, "drove {far} m");
}

#[test]
fn poor_bots_leave_vehicles_alone() {
    let p = play(field(40.0, "car"), WeaponRules::default(), &[2], 60);
    assert_eq!(p.rode[0], 0);
}

#[test]
fn bots_shoot_enemies_in_vehicles() {
    // Player 1 stands still in the car; player 0 has to shoot through it.
    let p = play_after(field(40.0, "car"), WeaponRules::default(), &[8, 0], 30, |g| g.world.put_in_vehicle(1, 0));
    assert!(p.events.iter().any(|m| matches!(m, ServerMsg::VehicleDestroyed { vehicle: 0, .. })));
    assert!(kills(&p, 0) >= 1);
}

#[test]
fn bots_run_people_over() {
    let p = play_after(field(40.0, "car"), WeaponRules::default(), &[8, 0], 30, |g| g.world.put_in_vehicle(0, 0));
    let roadkill = |m: &&ServerMsg| matches!(m, ServerMsg::Killed { cause: KillCause::Roadkill, .. });
    let roadkills = p.events.iter().filter(roadkill).count();
    assert!(roadkills >= 2, "{roadkills} roadkills");
}

#[test]
fn bots_shoot_from_tanks() {
    let p = play_after(field(40.0, "tank"), WeaponRules::default(), &[8, 0], 30, |g| g.world.put_in_vehicle(0, 0));
    let rockets = p.events.iter().filter(|m| matches!(m, ServerMsg::RocketFired { shooter: 0, .. })).count();
    assert!(rockets >= 3 && kills(&p, 0) >= 2, "{rockets} rockets, {} kills", kills(&p, 0));
}

#[test]
fn bots_fly_planes() {
    let p = play_after(field(150.0, "plane"), WeaponRules::default(), &[8], 60, |g| g.world.put_in_vehicle(0, 0));
    let heights: Vec<f32> = p.vehicles.iter().map(|s| s.first().map_or(0.0, |v| v.pos[1])).collect();
    let up = heights.iter().filter(|&&h| h > 20.0).count();
    assert!(up > 40 * TICK_RATE as usize, "{up} ticks above 20 m");
    assert!(!p.events.iter().any(|m| matches!(m, ServerMsg::VehicleDestroyed { .. })), "crashed");
}

/// A 60 m square with a flag at each end and three points down the
/// middle, each team spawning by its flag.
fn objective_field() -> Arc<Map> {
    let text = "lansgibbing-map 1\nname objectives\nbounds -30 -30 30 30\nspawn 0 0 25 3.14159 red\n\
                spawn 0 0 -25 0 blue\nflag 0 0 27 red\nflag 0 0 -27 blue\npoint -15 0 0\npoint 0 0 0\npoint 15 0 0\n";
    Arc::new(Map::parse(text).unwrap())
}

fn untimed(name: &str) -> Box<dyn GameMode> {
    mode::new(name, Rules { score_limit: 0, time_limit_ticks: u32::MAX / 2, weapons: WeaponRules::default() }).unwrap()
}

#[test]
fn bots_capture_the_flag() {
    // Skill 1 walks but never shoots. Bot 0, red, guards its base; bot 1,
    // blue, takes red's flag home.
    let p = play_mode(objective_field(), untimed("capture-the-flag"), &[1, 1], 60, |_| {});
    let caps = p.events.iter().filter(|m| matches!(m, ServerMsg::Objective(ObjectiveEvent::FlagCaptured { player: 1, .. })));
    assert!(caps.count() >= 1);
    assert!(p.game.team_scores()[1] >= 1);
    let guard = p.trail[0].last().unwrap();
    assert!(super::nav::flat_dist(*guard, [0.0, 0.0, 27.0]) < 3.0, "bot 0 left its base for {guard:?}");
}

#[test]
fn bots_take_and_hold_points() {
    let p = play_mode(objective_field(), untimed("conquest"), &[1, 1, 1, 1], 60, |_| {});
    let taken = p.events.iter().filter(|m| matches!(m, ServerMsg::Objective(ObjectiveEvent::PointCaptured { .. })));
    assert!(taken.count() >= 3);
    let scores = p.game.team_scores();
    assert!(scores[0] + scores[1] >= 3, "{scores:?}");
}

#[test]
fn bots_hunt_the_turkey() {
    // Once someone's the turkey, everyone goes after them.
    let p = play_mode(load("arena"), untimed("turkey-hunt"), &[6, 6, 6, 6], 90, |_| {});
    let turkeys = p.events.iter().filter(|m| matches!(m, ServerMsg::Objective(ObjectiveEvent::Turkey { player: Some(_) })));
    assert!(turkeys.count() >= 3);
    assert!(p.game.scores.values().map(|r| r.score).sum::<i16>() >= 30);
}

/// Not a check: a table of two-minute duels between skill levels, for
/// tuning `Skill`. Run it with
/// `cargo test --release --lib bot::tests::ladder -- --ignored --nocapture`.
#[test]
#[ignore]
fn ladder() {
    let count = |p: &Played, id: u8, f: fn(&ServerMsg) -> bool| {
        p.events.iter().filter(|m| matches!(m, ServerMsg::ShotFired { shooter, .. } if *shooter == id) && f(m)).count()
    };
    let hit = |m: &ServerMsg| matches!(m, ServerMsg::ShotFired { hit: Some(_), .. });
    let head = |m: &ServerMsg| matches!(m, ServerMsg::ShotFired { headshot: true, .. });
    println!("map     skills   kills    shots      hits     heads    walked (m)");
    for map in ["duel", "arena", "ramps"] {
        for (a, b) in [(10, 2), (10, 4), (10, 6), (10, 8), (8, 6), (6, 4), (4, 2), (3, 2), (10, 10)] {
            let p = play(load(map), WeaponRules::default(), &[a, b], 120);
            let walked = |i: usize| p.trail[i].windows(2).map(|w| super::nav::flat_dist(w[0], w[1])).sum::<f32>();
            println!(
                "{map:6} {a:2} v {b:2}  {:3} {:3}  {:4} {:4}  {:3} {:3}  {:3} {:3}  {:5.0} {:5.0}",
                kills(&p, 0),
                kills(&p, 1),
                shots_by(&p, 0),
                shots_by(&p, 1),
                count(&p, 0, hit),
                count(&p, 1, hit),
                count(&p, 0, head),
                count(&p, 1, head),
                walked(0),
                walked(1),
            );
        }
    }
}
