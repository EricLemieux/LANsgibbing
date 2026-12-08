//! Game modes. A mode decides how kills score, when a round ends and whether
//! players play in teams; `Game` runs the rounds and keeps the teams. New
//! modes are new `GameMode` implementations, listed in `MODES` and `new`.

use std::collections::BTreeMap;

use crate::map::{Map, Vec3};
use crate::protocol::{
    FlagState, ObjectiveEvent, Objectives, PointState, Weapon, CAPTURE_TICKS, FLAG_RADIUS, FLAG_RETURN_TICKS,
    POINT_HEIGHT, POINT_RADIUS, POINT_SCORE_TICKS, TEAMS, TICK_RATE,
};
use crate::sim::{SpawnWeapon, WeaponRules, World};

/// Capture the flag: what a player scores for bringing a flag home, and for
/// returning their own.
const CAPTURE_SCORE: i16 = 5;
const RETURN_SCORE: i16 = 2;
/// Conquest: what each player on a point scores when their team takes it.
const POINT_SCORE: i16 = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScoreRow {
    /// Their team in a team mode.
    pub team: Option<u8>,
    pub kills: u16,
    pub deaths: u16,
    pub score: i16,
    /// Hitscan shots fired during the round, those that hit a player, and
    /// those that hit a head. Only the database keeps these.
    pub shots: u16,
    pub hits: u16,
    pub headshots: u16,
}

/// Rows by player ID for everyone in the game.
pub type Scores = BTreeMap<u8, ScoreRow>;

/// Who won a round: a player, or in a team mode, a team.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Player(u8),
    Team(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundEnd {
    Winner(Side),
    Draw,
}

/// What every mode has: its limits and the weapons in play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    /// Shown to clients; 0 means no score limit.
    pub score_limit: i16,
    pub time_limit_ticks: u32,
    pub weapons: WeaponRules,
}

/// Every mode by name, with a line about it for the web admin.
pub const MODES: [(&str, &str); 5] = [
    ("free-for-all", "Everyone for themselves, spawning with a random weapon. Each kill scores 1, and the first to the score limit wins."),
    (
        "team-deathmatch",
        "Red against blue. Each kill scores 1 for the killer's team, and the first team to the score limit wins. \
         Teammates can't hurt each other.",
    ),
    (
        "capture-the-flag",
        "Red against blue. Take the other team's flag from its base and bring it to yours while your own is home. \
         Each capture scores 1 for the team. Needs a map with a flag for each team.",
    ),
    (
        "conquest",
        "Red against blue over the map's points. Stand on one with nobody from the other team to take it. \
         Every point a team holds scores it 1 every 10 seconds. Needs a map with points.",
    ),
    (
        "turkey-hunt",
        "Everyone for themselves. The first to make a kill is the turkey, and whoever kills the turkey takes over. \
         Each second as the turkey scores 1.",
    ),
];

/// The mode called `name`, playing by `rules`.
pub fn new(name: &str, rules: Rules) -> Option<Box<dyn GameMode>> {
    Some(match name {
        "free-for-all" => Box::new(FreeForAll(rules)),
        "team-deathmatch" => Box::new(TeamDeathmatch(rules)),
        "capture-the-flag" => Box::new(CaptureTheFlag { rules, flags: Vec::new(), events: Vec::new() }),
        "conquest" => Box::new(Conquest { rules, points: Vec::new(), events: Vec::new() }),
        "turkey-hunt" => Box::new(TurkeyHunt { rules, turkey: None, ticks: 0, events: Vec::new() }),
        _ => return None,
    })
}

/// Why the mode called `name` can't be played on `map`, if it can't: capture
/// the flag needs a flag for every team, and conquest at least one point.
pub fn check(name: &str, map: &Map) -> Result<(), String> {
    match name {
        "capture-the-flag" if map.flags.len() < TEAMS.len() => {
            Err(format!("{} has no flag for each team, so capture-the-flag can't be played there.", map.name))
        }
        "conquest" if map.points.is_empty() => {
            Err(format!("{} has no points, so conquest can't be played there.", map.name))
        }
        _ => Ok(()),
    }
}

/// What players in the mode called `name` spawn holding, primary and
/// secondary, unless `--spawn-weapon` or the admin's new-round form picks
/// another primary. A `Fixed` weapon that isn't in play is left out.
pub fn loadout(name: &str) -> [SpawnWeapon; 2] {
    match name {
        "free-for-all" => [SpawnWeapon::Random, SpawnWeapon::Fixed(Weapon::Pistol)],
        "team-deathmatch" | "capture-the-flag" | "conquest" => {
            [SpawnWeapon::Fixed(Weapon::Rifle), SpawnWeapon::Fixed(Weapon::Pistol)]
        }
        "turkey-hunt" => [SpawnWeapon::Random, SpawnWeapon::Fixed(Weapon::Pistol)],
        _ => [SpawnWeapon::Nothing; 2],
    }
}

/// The score that wins a round in the mode called `name` (a team's, in a
/// team mode), unless `--score-limit` or the web admin's settings say
/// otherwise: kills, captures, points or seconds as the turkey.
pub fn score_limit(name: &str) -> i16 {
    match name {
        "team-deathmatch" | "conquest" => 100,
        "capture-the-flag" => 3,
        "turkey-hunt" => 90,
        _ => 20,
    }
}

pub trait GameMode: Send {
    fn name(&self) -> &'static str;
    fn rules(&self) -> &Rules;
    /// For `Game::new_round` (weapons) and the web admin's settings
    /// (limits).
    fn rules_mut(&mut self) -> &mut Rules;
    /// How many teams play, each from `TEAMS`. 0 is free-for-all.
    fn teams(&self) -> usize {
        0
    }
    /// Called after `Game` has counted the kill and death. `teams` holds
    /// each team's score.
    fn on_kill(&mut self, scores: &mut Scores, teams: &mut [i16], killer: u8, victim: u8);
    /// Checked every tick while a round is being played.
    fn round_end(&self, scores: &Scores, teams: &[i16], elapsed_ticks: u32) -> Option<RoundEnd>;
    /// Puts the objectives back where `map` starts them, for a new round.
    fn start(&mut self, _map: &Map) {}
    /// Called every tick while a round is being played, after the world has
    /// stepped and `Game` has counted its kills. Returns true if any score
    /// changed.
    fn tick(&mut self, _world: &World, _scores: &mut Scores, _teams: &mut [i16]) -> bool {
        false
    }
    /// Where the objectives are, for snapshots.
    fn objectives(&self) -> Objectives {
        Objectives::default()
    }
    /// What happened to the objectives since the last call.
    fn drain_events(&mut self) -> Vec<ObjectiveEvent> {
        Vec::new()
    }
}

/// Free-for-all: a kill scores 1, and players spawn with a random weapon
/// unless `--spawn-weapon` says otherwise. The round ends when someone reaches the
/// score limit, or at the time limit with the leader winning (a tie is a
/// draw).
pub struct FreeForAll(pub Rules);

impl GameMode for FreeForAll {
    fn name(&self) -> &'static str {
        "free-for-all"
    }

    fn rules(&self) -> &Rules {
        &self.0
    }

    fn rules_mut(&mut self) -> &mut Rules {
        &mut self.0
    }

    fn on_kill(&mut self, scores: &mut Scores, _teams: &mut [i16], killer: u8, victim: u8) {
        if killer != victim && let Some(row) = scores.get_mut(&killer) {
            row.score = row.score.saturating_add(1);
        }
    }

    fn round_end(&self, scores: &Scores, _teams: &[i16], elapsed_ticks: u32) -> Option<RoundEnd> {
        let scores = scores.iter().map(|(&id, r)| (id, r.score));
        decide(&self.0, scores, elapsed_ticks).map(|end| match end {
            Some(id) => RoundEnd::Winner(Side::Player(id)),
            None => RoundEnd::Draw,
        })
    }
}

/// Two teams: a kill scores 1 for the killer and their team. The round ends
/// when a team reaches the score limit, or at the time limit with the
/// leading team winning (a tie is a draw). `Game` keeps the teams even, and
/// the world stops teammates hurting each other.
pub struct TeamDeathmatch(pub Rules);

impl GameMode for TeamDeathmatch {
    fn name(&self) -> &'static str {
        "team-deathmatch"
    }

    fn rules(&self) -> &Rules {
        &self.0
    }

    fn rules_mut(&mut self) -> &mut Rules {
        &mut self.0
    }

    fn teams(&self) -> usize {
        TEAMS.len()
    }

    fn on_kill(&mut self, scores: &mut Scores, teams: &mut [i16], killer: u8, victim: u8) {
        if killer == victim {
            return;
        }
        let Some(row) = scores.get_mut(&killer) else { return };
        row.score = row.score.saturating_add(1);
        if let Some(total) = row.team.and_then(|t| teams.get_mut(t as usize)) {
            *total = total.saturating_add(1);
        }
    }

    fn round_end(&self, _scores: &Scores, teams: &[i16], elapsed_ticks: u32) -> Option<RoundEnd> {
        team_round_end(&self.0, teams, elapsed_ticks)
    }
}

/// The round ends when a team reaches the score limit, or at the time limit
/// with the leading team winning (a tie is a draw).
fn team_round_end(rules: &Rules, teams: &[i16], elapsed_ticks: u32) -> Option<RoundEnd> {
    let teams = teams.iter().enumerate().map(|(t, &score)| (t as u8, score));
    decide(rules, teams, elapsed_ticks).map(|end| match end {
        Some(t) => RoundEnd::Winner(Side::Team(t)),
        None => RoundEnd::Draw,
    })
}

/// Adds `points` to player `id`'s score, if they're in the game.
fn add_score(scores: &mut Scores, id: u8, points: i16) {
    if let Some(row) = scores.get_mut(&id) {
        row.score = row.score.saturating_add(points);
    }
}

/// Where a flag dropped at `pos` lands: on the first thing below it, inside
/// the bounds.
fn ground(map: &Map, pos: Vec3) -> Vec3 {
    let p = map.clamp_to_bounds(pos);
    let top = [p[0], p[1] + 0.1, p[2]];
    [p[0], top[1] - map.raycast(top, [0.0, -1.0, 0.0], top[1]), p[2]]
}

/// True if a player at `pos` is close enough to a flag at `flag` to touch it.
pub fn touches_flag(pos: Vec3, flag: Vec3) -> bool {
    let (dx, dz) = (pos[0] - flag[0], pos[2] - flag[2]);
    dx * dx + dz * dz <= FLAG_RADIUS * FLAG_RADIUS && (flag[1] - 1.0..=flag[1] + 2.0).contains(&pos[1])
}

/// True if a player at `pos` is on a conquest point at `point`.
pub fn on_point(pos: Vec3, point: Vec3) -> bool {
    let (dx, dz) = (pos[0] - point[0], pos[2] - point[2]);
    dx * dx + dz * dz <= POINT_RADIUS * POINT_RADIUS && (point[1] - 1.0..=point[1] + POINT_HEIGHT).contains(&pos[1])
}

/// Where a capture-the-flag flag is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum FlagAt {
    Home,
    /// `last` is where the carrier was at the end of the last tick, in case
    /// they leave.
    Carried { by: u8, last: Vec3 },
    /// On the ground since tick `since`.
    Dropped { pos: Vec3, since: u32 },
}

#[derive(Debug, Clone, Copy)]
struct Flag {
    team: u8,
    base: Vec3,
    at: FlagAt,
}

impl Flag {
    fn pos(&self) -> Vec3 {
        match self.at {
            FlagAt::Home => self.base,
            FlagAt::Carried { last, .. } => last,
            FlagAt::Dropped { pos, .. } => pos,
        }
    }
}

/// Two teams, each with a flag at its base. A player on foot touching the
/// other team's flag picks it up, and touching their own base with it while
/// their own flag is home captures it: 1 for the team, CAPTURE_SCORE for
/// them, and the flag goes home. A carrier who dies, leaves or gets into a
/// vehicle drops it where they were. Touching your own dropped flag returns
/// it home (RETURN_SCORE), and one left lying FLAG_RETURN_TICKS goes home by
/// itself. Kills score 1 for the killer but nothing for the team. The round
/// ends like team deathmatch's, on captures.
pub struct CaptureTheFlag {
    rules: Rules,
    /// One per map flag base, in map order.
    flags: Vec<Flag>,
    events: Vec<ObjectiveEvent>,
}

impl GameMode for CaptureTheFlag {
    fn name(&self) -> &'static str {
        "capture-the-flag"
    }

    fn rules(&self) -> &Rules {
        &self.rules
    }

    fn rules_mut(&mut self) -> &mut Rules {
        &mut self.rules
    }

    fn teams(&self) -> usize {
        TEAMS.len()
    }

    fn on_kill(&mut self, scores: &mut Scores, _teams: &mut [i16], killer: u8, victim: u8) {
        if killer != victim {
            add_score(scores, killer, 1);
        }
    }

    fn round_end(&self, _scores: &Scores, teams: &[i16], elapsed_ticks: u32) -> Option<RoundEnd> {
        team_round_end(&self.rules, teams, elapsed_ticks)
    }

    fn start(&mut self, map: &Map) {
        self.flags = map.flags.iter().map(|f| Flag { team: f.team, base: f.pos, at: FlagAt::Home }).collect();
    }

    fn tick(&mut self, world: &World, scores: &mut Scores, teams: &mut [i16]) -> bool {
        let mut changed = false;
        for (i, flag) in self.flags.iter_mut().enumerate() {
            match flag.at {
                FlagAt::Carried { by, last } => match world.player(by) {
                    Some(p) if p.alive && p.vehicle.is_none() => flag.at = FlagAt::Carried { by, last: p.pos },
                    p => {
                        let pos = ground(&world.map, p.map_or(last, |p| p.pos));
                        flag.at = FlagAt::Dropped { pos, since: world.tick };
                        self.events.push(ObjectiveEvent::FlagDropped { player: by, flag: i as u8 });
                    }
                },
                FlagAt::Dropped { since, .. } if world.tick.wrapping_sub(since) >= FLAG_RETURN_TICKS => {
                    flag.at = FlagAt::Home;
                    self.events.push(ObjectiveEvent::FlagReturned { player: None, flag: i as u8 });
                }
                _ => {}
            }
        }
        for (id, p) in world.players() {
            let Some(team) = p.team.filter(|_| p.alive && p.vehicle.is_none()) else { continue };
            for i in 0..self.flags.len() {
                let flag = self.flags[i];
                if !touches_flag(p.pos, flag.pos()) {
                    continue;
                }
                match flag.at {
                    FlagAt::Home | FlagAt::Dropped { .. } if flag.team != team => {
                        self.flags[i].at = FlagAt::Carried { by: id, last: p.pos };
                        self.events.push(ObjectiveEvent::FlagTaken { player: id, flag: i as u8 });
                    }
                    FlagAt::Dropped { .. } => {
                        self.flags[i].at = FlagAt::Home;
                        self.events.push(ObjectiveEvent::FlagReturned { player: Some(id), flag: i as u8 });
                        add_score(scores, id, RETURN_SCORE);
                        changed = true;
                    }
                    FlagAt::Home if flag.team == team => {
                        let carried = self.flags.iter().position(|f| matches!(f.at, FlagAt::Carried { by, .. } if by == id));
                        if let Some(g) = carried {
                            self.flags[g].at = FlagAt::Home;
                            self.events.push(ObjectiveEvent::FlagCaptured { player: id, flag: g as u8 });
                            add_score(scores, id, CAPTURE_SCORE);
                            if let Some(total) = teams.get_mut(team as usize) {
                                *total = total.saturating_add(1);
                            }
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        changed
    }

    fn objectives(&self) -> Objectives {
        let flags = self
            .flags
            .iter()
            .map(|f| FlagState {
                carrier: match f.at {
                    FlagAt::Carried { by, .. } => Some(by),
                    _ => None,
                },
                home: f.at == FlagAt::Home,
                pos: f.pos(),
            })
            .collect();
        Objectives { flags, ..Objectives::default() }
    }

    fn drain_events(&mut self) -> Vec<ObjectiveEvent> {
        std::mem::take(&mut self.events)
    }
}

/// A conquest point.
#[derive(Debug, Clone, Copy)]
struct Point {
    pos: Vec3,
    owner: Option<u8>,
    /// The team taking it, and how many ticks' worth of the capture it's
    /// done (out of CAPTURE_TICKS).
    capturer: Option<u8>,
    progress: u32,
    /// Ticks its owner has held it.
    held: u32,
}

/// Two teams and the map's points. Each tick, a point with living players of
/// only one team on it moves toward that team: it pushes back the other
/// team's capture, or else counts up toward its own at one tick per player
/// on it (up to three), and at CAPTURE_TICKS the point is theirs, scoring
/// POINT_SCORE for each of them there. Players of both teams on a point
/// stop it moving. Nobody from the capturing team on it, it counts back
/// down. Every point scores 1 for the team holding it each
/// POINT_SCORE_TICKS. Kills score 1 for the killer but nothing for the team.
/// The round ends like team deathmatch's, on points.
pub struct Conquest {
    rules: Rules,
    points: Vec<Point>,
    events: Vec<ObjectiveEvent>,
}

impl GameMode for Conquest {
    fn name(&self) -> &'static str {
        "conquest"
    }

    fn rules(&self) -> &Rules {
        &self.rules
    }

    fn rules_mut(&mut self) -> &mut Rules {
        &mut self.rules
    }

    fn teams(&self) -> usize {
        TEAMS.len()
    }

    fn on_kill(&mut self, scores: &mut Scores, _teams: &mut [i16], killer: u8, victim: u8) {
        if killer != victim {
            add_score(scores, killer, 1);
        }
    }

    fn round_end(&self, _scores: &Scores, teams: &[i16], elapsed_ticks: u32) -> Option<RoundEnd> {
        team_round_end(&self.rules, teams, elapsed_ticks)
    }

    fn start(&mut self, map: &Map) {
        self.points =
            map.points.iter().map(|&pos| Point { pos, owner: None, capturer: None, progress: 0, held: 0 }).collect();
    }

    fn tick(&mut self, world: &World, scores: &mut Scores, teams: &mut [i16]) -> bool {
        let mut changed = false;
        for (i, point) in self.points.iter_mut().enumerate() {
            let on: Vec<(u8, u8)> = world
                .players()
                .filter(|(_, p)| p.alive && on_point(p.pos, point.pos))
                .filter_map(|(id, p)| Some((id, p.team?)))
                .collect();
            let count = |t: u8| on.iter().filter(|&&(_, team)| team == t).count() as u32;
            let present: Vec<u8> = (0..TEAMS.len() as u8).filter(|&t| count(t) > 0).collect();
            match present[..] {
                [t] if point.owner != Some(t) && point.capturer.is_none_or(|c| c == t) => {
                    point.capturer = Some(t);
                    point.progress += count(t).min(3);
                    if point.progress >= CAPTURE_TICKS {
                        (point.owner, point.capturer, point.progress, point.held) = (Some(t), None, 0, 0);
                        self.events.push(ObjectiveEvent::PointCaptured { team: t, point: i as u8 });
                        for &(id, _) in on.iter().filter(|&&(_, team)| team == t) {
                            add_score(scores, id, POINT_SCORE);
                        }
                        changed = true;
                    }
                }
                // The owner, or a team the other is taking it from, pushes
                // the capture back.
                [t] => {
                    point.progress = point.progress.saturating_sub(count(t).min(3));
                    if point.progress == 0 {
                        point.capturer = (point.owner != Some(t)).then_some(t);
                    }
                }
                [] => {
                    point.progress = point.progress.saturating_sub(1);
                    if point.progress == 0 {
                        point.capturer = None;
                    }
                }
                _ => {}
            }
            if let Some(t) = point.owner {
                point.held += 1;
                if point.held.is_multiple_of(POINT_SCORE_TICKS)
                    && let Some(total) = teams.get_mut(t as usize)
                {
                    *total = total.saturating_add(1);
                    changed = true;
                }
            }
        }
        changed
    }

    fn objectives(&self) -> Objectives {
        let points = self
            .points
            .iter()
            .map(|p| PointState {
                owner: p.owner,
                capturer: p.capturer,
                progress: (p.progress.min(CAPTURE_TICKS) * 255 / CAPTURE_TICKS) as u8,
            })
            .collect();
        Objectives { points, ..Objectives::default() }
    }

    fn drain_events(&mut self) -> Vec<ObjectiveEvent> {
        std::mem::take(&mut self.events)
    }
}

/// Everyone for themselves, and one of them is the turkey: nobody at first,
/// then whoever makes the first kill, then whoever kills the turkey. A
/// turkey who dies any other way, or leaves, leaves nobody the turkey until
/// the next kill. Each second as the turkey scores 1, and the round ends
/// like free-for-all's, on those scores.
pub struct TurkeyHunt {
    rules: Rules,
    turkey: Option<u8>,
    /// Ticks the turkey has been it since they last scored.
    ticks: u32,
    events: Vec<ObjectiveEvent>,
}

impl TurkeyHunt {
    fn crown(&mut self, turkey: Option<u8>) {
        if self.turkey != turkey {
            (self.turkey, self.ticks) = (turkey, 0);
            self.events.push(ObjectiveEvent::Turkey { player: turkey });
        }
    }
}

impl GameMode for TurkeyHunt {
    fn name(&self) -> &'static str {
        "turkey-hunt"
    }

    fn rules(&self) -> &Rules {
        &self.rules
    }

    fn rules_mut(&mut self) -> &mut Rules {
        &mut self.rules
    }

    fn on_kill(&mut self, _scores: &mut Scores, _teams: &mut [i16], killer: u8, victim: u8) {
        if killer != victim && self.turkey.is_none_or(|t| t == victim) {
            self.crown(Some(killer));
        } else if self.turkey == Some(victim) {
            self.crown(None);
        }
    }

    fn round_end(&self, scores: &Scores, _teams: &[i16], elapsed_ticks: u32) -> Option<RoundEnd> {
        let scores = scores.iter().map(|(&id, r)| (id, r.score));
        decide(&self.rules, scores, elapsed_ticks).map(|end| match end {
            Some(id) => RoundEnd::Winner(Side::Player(id)),
            None => RoundEnd::Draw,
        })
    }

    fn start(&mut self, _map: &Map) {
        self.crown(None);
    }

    fn tick(&mut self, world: &World, scores: &mut Scores, _teams: &mut [i16]) -> bool {
        let Some(t) = self.turkey else { return false };
        if world.player(t).is_none() {
            self.crown(None);
            return false;
        }
        self.ticks += 1;
        if self.ticks < TICK_RATE as u32 {
            return false;
        }
        self.ticks = 0;
        add_score(scores, t, 1);
        true
    }

    fn objectives(&self) -> Objectives {
        Objectives { turkey: self.turkey, ..Objectives::default() }
    }

    fn drain_events(&mut self) -> Vec<ObjectiveEvent> {
        std::mem::take(&mut self.events)
    }
}

/// Whether a round between these sides (IDs and scores, in ID order) is
/// over: Some(Some(winner)) when one has reached the score limit, or at the
/// time limit when one leads, and Some(None) for a draw at the time limit.
fn decide(rules: &Rules, sides: impl Iterator<Item = (u8, i16)>, elapsed_ticks: u32) -> Option<Option<u8>> {
    let sides: Vec<_> = sides.collect();
    // The highest score and the lowest ID holding it.
    let leader = sides.iter().copied().fold(None, |best, (id, s)| match best {
        Some((_, bs)) if bs >= s => best,
        _ => Some((id, s)),
    });
    if let Some((id, score)) = leader && rules.score_limit > 0 && score >= rules.score_limit {
        return Some(Some(id));
    }
    if elapsed_ticks < rules.time_limit_ticks {
        return None;
    }
    let tied = sides.iter().filter(|&&(_, s)| Some(s) == leader.map(|l| l.1)).count() > 1;
    Some(leader.filter(|_| !tied).map(|(id, _)| id))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn scores(rows: &[(u8, i16)]) -> Scores {
        rows.iter().map(|&(id, score)| (id, ScoreRow { score, ..Default::default() })).collect()
    }

    fn rules() -> Rules {
        Rules { score_limit: 3, time_limit_ticks: 100, weapons: WeaponRules::default() }
    }

    fn ffa() -> FreeForAll {
        FreeForAll(rules())
    }

    fn winner(id: u8) -> Option<RoundEnd> {
        Some(RoundEnd::Winner(Side::Player(id)))
    }

    #[test]
    fn kill_scores_one() {
        let mut dm = ffa();
        let mut s = scores(&[(0, 0), (1, 0)]);
        dm.on_kill(&mut s, &mut [], 0, 1);
        assert_eq!(s[&0].score, 1);
        assert_eq!(s[&1].score, 0);
    }

    #[test]
    fn score_limit_ends_round() {
        assert_eq!(ffa().round_end(&scores(&[(0, 2), (1, 1)]), &[], 10), None);
        assert_eq!(ffa().round_end(&scores(&[(0, 2), (1, 3)]), &[], 10), winner(1));
    }

    #[test]
    fn time_limit_picks_leader_or_draw() {
        assert_eq!(ffa().round_end(&scores(&[(0, 2), (1, 1)]), &[], 100), winner(0));
        assert_eq!(ffa().round_end(&scores(&[(0, 1), (1, 1)]), &[], 100), Some(RoundEnd::Draw));
        assert_eq!(ffa().round_end(&Scores::new(), &[], 100), Some(RoundEnd::Draw));
    }

    #[test]
    fn team_kill_scores_for_the_team() {
        let mut tdm = TeamDeathmatch(rules());
        let mut s = scores(&[(0, 0), (1, 0), (2, 0)]);
        s.get_mut(&0).unwrap().team = Some(1);
        s.get_mut(&1).unwrap().team = Some(0);
        let mut teams = [0, 0];
        tdm.on_kill(&mut s, &mut teams, 0, 1);
        tdm.on_kill(&mut s, &mut teams, 1, 1);
        assert_eq!((s[&0].score, s[&1].score), (1, 0));
        assert_eq!(teams, [0, 1]);
    }

    #[test]
    fn teams_win_on_their_totals() {
        let tdm = TeamDeathmatch(rules());
        // One player out-scoring the other team doesn't end it; the team total does.
        let s = scores(&[(0, 5)]);
        assert_eq!(tdm.round_end(&s, &[2, 1], 10), None);
        assert_eq!(tdm.round_end(&s, &[2, 3], 10), Some(RoundEnd::Winner(Side::Team(1))));
        assert_eq!(tdm.round_end(&s, &[2, 1], 100), Some(RoundEnd::Winner(Side::Team(0))));
        assert_eq!(tdm.round_end(&s, &[2, 2], 100), Some(RoundEnd::Draw));
    }

    #[test]
    fn every_listed_mode_exists() {
        for (name, _) in MODES {
            assert_eq!(new(name, rules()).map(|m| m.name()), Some(name));
        }
        assert!(new("king-of-the-hill", rules()).is_none());
    }

    /// Two flag bases 20 m apart on the X axis, three points down the Z axis
    /// and a spawn for each team by its flag.
    const OBJECTIVE_MAP: &str = "\
lansgibbing-map 1
name objectives
bounds -30 -30 30 30
spawn -18 0 0 0 red
spawn 18 0 0 0 blue
flag -20 0 0 red
flag 20 0 0 blue
point 0 0 -15
point 0 0 0
point 0 0 15
";

    /// A world on OBJECTIVE_MAP with players 0 and 2 on red and 1 on blue.
    fn world() -> (World, Scores) {
        let mut w = World::new(Arc::new(Map::parse(OBJECTIVE_MAP).unwrap()), WeaponRules::default());
        let mut scores = Scores::new();
        for (id, team) in [(0, 0), (1, 1), (2, 0)] {
            w.add_player_on(id, format!("p{id}"), Some(team));
            scores.insert(id, ScoreRow { team: Some(team), ..Default::default() });
        }
        (w, scores)
    }

    fn started(name: &str, w: &World) -> Box<dyn GameMode> {
        let mut m = new(name, rules()).unwrap();
        m.start(&w.map);
        m
    }

    #[test]
    fn objective_modes_need_their_objectives() {
        let bare = Map::parse("lansgibbing-map 1\nname bare\nbounds -5 -5 5 5\nspawn 0 0 0 0\n").unwrap();
        let full = Map::parse(OBJECTIVE_MAP).unwrap();
        for (name, _) in MODES {
            assert!(check(name, &full).is_ok(), "{name}");
        }
        assert!(check("capture-the-flag", &bare).unwrap_err().contains("no flag for each team"));
        assert!(check("conquest", &bare).unwrap_err().contains("no points"));
        assert!(check("turkey-hunt", &bare).is_ok());
    }

    #[test]
    fn flags_are_taken_carried_and_captured() {
        let (mut w, mut s) = world();
        let mut m = started("capture-the-flag", &w);
        let mut teams = [0, 0];
        // Red's player 0 walks onto blue's flag and takes it.
        w.teleport(0, [19.0, 0.0, 0.5], true);
        assert!(!m.tick(&w, &mut s, &mut teams));
        assert_eq!(m.drain_events(), [ObjectiveEvent::FlagTaken { player: 0, flag: 1 }]);
        // It goes where they go.
        w.teleport(0, [0.0, 0.0, 0.0], true);
        m.tick(&w, &mut s, &mut teams);
        assert_eq!(m.objectives().flags[1], FlagState { carrier: Some(0), home: false, pos: [0.0; 3] });
        // At their own base, with their own flag home, it's a capture.
        w.teleport(0, [-20.0, 0.0, 1.0], true);
        assert!(m.tick(&w, &mut s, &mut teams));
        assert_eq!(m.drain_events(), [ObjectiveEvent::FlagCaptured { player: 0, flag: 1 }]);
        assert_eq!(teams, [1, 0]);
        assert_eq!(s[&0].score, CAPTURE_SCORE);
        assert!(m.objectives().flags.iter().all(|f| f.home && f.carrier.is_none()));
    }

    #[test]
    fn no_capture_while_your_own_flag_is_away() {
        let (mut w, mut s) = world();
        let mut m = started("capture-the-flag", &w);
        let mut teams = [0, 0];
        w.teleport(0, [20.0, 0.0, 0.0], true);
        w.teleport(1, [-20.0, 0.0, 0.0], true);
        m.tick(&w, &mut s, &mut teams);
        assert_eq!(m.objectives().flags.iter().map(|f| f.carrier).collect::<Vec<_>>(), [Some(1), Some(0)]);
        w.teleport(0, [-20.0, 0.0, 0.0], true);
        w.teleport(1, [5.0, 0.0, 0.0], true);
        assert!(!m.tick(&w, &mut s, &mut teams));
        assert_eq!(teams, [0, 0]);
    }

    #[test]
    fn a_dead_carrier_drops_the_flag_which_goes_home_by_touch_or_time() {
        let (mut w, mut s) = world();
        let mut m = started("capture-the-flag", &w);
        let mut teams = [0, 0];
        w.teleport(0, [20.0, 0.0, 0.0], true);
        m.tick(&w, &mut s, &mut teams);
        // Killed in the air, they drop it on the floor below.
        w.teleport(0, [10.0, 3.0, 0.0], false);
        m.tick(&w, &mut s, &mut teams);
        assert_eq!(m.drain_events()[1..], [ObjectiveEvent::FlagDropped { player: 0, flag: 1 }]);
        assert_eq!(m.objectives().flags[1], FlagState { carrier: None, home: false, pos: [10.0, 0.0, 0.0] });
        // Blue's player 1 touches it, and it's home.
        w.teleport(1, [10.5, 0.0, 0.0], true);
        assert!(m.tick(&w, &mut s, &mut teams));
        assert_eq!(m.drain_events(), [ObjectiveEvent::FlagReturned { player: Some(1), flag: 1 }]);
        assert_eq!(s[&1].score, RETURN_SCORE);
        assert!(m.objectives().flags[1].home);

        // Red takes it again and gets into... well, dies again; this time
        // nobody touches it.
        w.teleport(1, [0.0, 0.0, 20.0], true);
        w.teleport(0, [20.0, 0.0, 0.0], true);
        m.tick(&w, &mut s, &mut teams);
        w.teleport(0, [10.0, 0.0, 0.0], false);
        m.tick(&w, &mut s, &mut teams);
        m.drain_events();
        for _ in 0..FLAG_RETURN_TICKS {
            w.tick += 1;
            m.tick(&w, &mut s, &mut teams);
        }
        assert_eq!(m.drain_events(), [ObjectiveEvent::FlagReturned { player: None, flag: 1 }]);
        assert!(m.objectives().flags[1].home);
    }

    #[test]
    fn a_carrier_who_gets_into_a_vehicle_drops_the_flag() {
        let map = format!("{OBJECTIVE_MAP}vehicle 15 0 10 0\n");
        let mut w = World::new(Arc::new(Map::parse(&map).unwrap()), WeaponRules::default());
        w.add_player_on(0, "a".into(), Some(0));
        let mut s = Scores::new();
        let mut m = started("capture-the-flag", &w);
        w.teleport(0, [20.0, 0.0, 0.0], true);
        m.tick(&w, &mut s, &mut [0, 0]);
        w.put_in_vehicle(0, 0);
        m.tick(&w, &mut s, &mut [0, 0]);
        assert_eq!(m.drain_events()[1..], [ObjectiveEvent::FlagDropped { player: 0, flag: 1 }]);
    }

    /// Ticks `m` `n` times on `w`.
    fn run(m: &mut Box<dyn GameMode>, w: &World, s: &mut Scores, teams: &mut [i16], n: u32) {
        for _ in 0..n {
            m.tick(w, s, teams);
        }
    }

    #[test]
    fn points_are_taken_faster_by_more_players() {
        let (mut w, mut s) = world();
        let mut m = started("conquest", &w);
        let mut teams = [0, 0];
        w.teleport(0, [0.0, 0.0, -14.0], true);
        run(&mut m, &w, &mut s, &mut teams, CAPTURE_TICKS - 1);
        assert_eq!(m.objectives().points[0], PointState { owner: None, capturer: Some(0), progress: 254 });
        run(&mut m, &w, &mut s, &mut teams, 1);
        assert_eq!(m.drain_events(), [ObjectiveEvent::PointCaptured { team: 0, point: 0 }]);
        assert_eq!(m.objectives().points[0], PointState { owner: Some(0), capturer: None, progress: 0 });
        assert_eq!(s[&0].score, POINT_SCORE);
        // Two red players take the middle one in half the time.
        w.teleport(0, [1.0, 0.0, 0.0], true);
        w.teleport(2, [-1.0, 0.0, 1.0], true);
        run(&mut m, &w, &mut s, &mut teams, CAPTURE_TICKS / 2);
        assert_eq!(m.objectives().points[1].owner, Some(0));
    }

    #[test]
    fn contested_points_stand_still_and_captures_get_pushed_back() {
        let (mut w, mut s) = world();
        let mut m = started("conquest", &w);
        let mut teams = [0, 0];
        w.teleport(0, [0.0, 0.0, 0.0], true);
        run(&mut m, &w, &mut s, &mut teams, CAPTURE_TICKS / 2);
        // Blue arrives: nothing moves.
        w.teleport(1, [2.0, 0.0, 0.0], true);
        run(&mut m, &w, &mut s, &mut teams, 100);
        assert_eq!(m.objectives().points[1], PointState { owner: None, capturer: Some(0), progress: 127 });
        // Red dies: blue pushes red's capture back, then starts its own.
        w.teleport(0, [0.0, 0.0, 0.0], false);
        run(&mut m, &w, &mut s, &mut teams, CAPTURE_TICKS / 2 - 1);
        assert_eq!(m.objectives().points[1].capturer, Some(0));
        run(&mut m, &w, &mut s, &mut teams, 2);
        assert_eq!(m.objectives().points[1], PointState { owner: None, capturer: Some(1), progress: 0 });
        // Nobody there, it counts back down.
        w.teleport(1, [20.0, 0.0, 20.0], true);
        run(&mut m, &w, &mut s, &mut teams, 2);
        assert_eq!(m.objectives().points[1], PointState { owner: None, capturer: None, progress: 0 });
        assert!(m.drain_events().is_empty());
    }

    #[test]
    fn held_points_score_every_ten_seconds() {
        let (mut w, mut s) = world();
        let mut m = started("conquest", &w);
        let mut teams = [0, 0];
        w.teleport(1, [0.0, 0.0, 15.0], true);
        run(&mut m, &w, &mut s, &mut teams, CAPTURE_TICKS);
        w.teleport(1, [0.0, 0.0, 0.0], true);
        run(&mut m, &w, &mut s, &mut teams, CAPTURE_TICKS);
        assert_eq!(teams, [0, 1], "the first point has been held for one capture's time");
        run(&mut m, &w, &mut s, &mut teams, POINT_SCORE_TICKS);
        assert_eq!(teams, [0, 3]);
        // rules() wins at 3.
        assert_eq!(m.round_end(&s, &teams, 10), Some(RoundEnd::Winner(Side::Team(1))));
        assert_eq!(m.round_end(&s, &[0, 2], 10), None);
    }

    #[test]
    fn the_turkey_passes_to_whoever_kills_it() {
        let (w, mut s) = world();
        let mut m = started("turkey-hunt", &w);
        let mut teams = [];
        run(&mut m, &w, &mut s, &mut teams, TICK_RATE as u32);
        assert!(s.values().all(|r| r.score == 0), "nobody is the turkey yet");
        m.on_kill(&mut s, &mut teams, 1, 2);
        assert_eq!(m.objectives().turkey, Some(1));
        // A kill by someone else isn't the turkey's.
        m.on_kill(&mut s, &mut teams, 0, 2);
        assert_eq!(m.objectives().turkey, Some(1));
        run(&mut m, &w, &mut s, &mut teams, 3 * TICK_RATE as u32);
        assert_eq!(s[&1].score, 3);
        m.on_kill(&mut s, &mut teams, 0, 1);
        assert_eq!(m.objectives().turkey, Some(0));
        run(&mut m, &w, &mut s, &mut teams, TICK_RATE as u32 - 1);
        // A turkey who kills themselves leaves nobody it.
        m.on_kill(&mut s, &mut teams, 0, 0);
        assert_eq!(m.objectives().turkey, None);
        assert_eq!((s[&0].score, s[&1].score), (0, 3));
        let turkeys: Vec<_> = m
            .drain_events()
            .into_iter()
            .map(|e| match e {
                ObjectiveEvent::Turkey { player } => player,
                e => panic!("{e:?}"),
            })
            .collect();
        assert_eq!(turkeys, [Some(1), Some(0), None]);
    }

    #[test]
    fn a_turkey_who_leaves_leaves_nobody_it() {
        let (mut w, mut s) = world();
        let mut m = started("turkey-hunt", &w);
        m.on_kill(&mut s, &mut [], 2, 0);
        w.remove_player(2);
        m.tick(&w, &mut s, &mut []);
        assert_eq!(m.objectives().turkey, None);
        m.start(&w.map);
        assert_eq!(m.drain_events().last(), Some(&ObjectiveEvent::Turkey { player: None }));
    }
}
