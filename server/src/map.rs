//! Map data: boxes, hulls, play-area bounds, spawn points, weapon and vehicle
//! spawners, health packs and barrels, parsed from the text format in PROTOCOL.md.
//! The client parses the same text, so collision code here and in
//! client/net/map.gd must agree.
//!
//! Collision treats the player as the point `pos` between their feet. Each
//! box becomes the region of positions where the player's collision box
//! would overlap it. For an axis-aligned box that region is the box grown by
//! the player's size, and the code works on the box directly. For a rotated
//! box it's a convex shape with up to 15 pairs of faces (see `Obb::new`),
//! which costs more to test, so only rotated boxes go that way. A hull (a
//! convex solid with flat faces) gets a region the same way, with more
//! pairs of faces (see `Hull::new`).
//!
//! Crouched, the collision box is CROUCH_DROP shorter. Every movement query
//! takes `crouched`. A rotated box's or hull's region is built for standing
//! players, and `enter` and `Shape::contains` move its faces for crouched ones: the
//! faces whose outward normal points down (the player's top meeting the
//! box) come up by CROUCH_DROP times the normal's Y. For standing players
//! that's a move of exactly 0.
//!
//! Queries don't test every box: `Grid` lists the boxes by where they are on
//! X and Z, and each query tests the ones listed near it, in map order. A box
//! left out could never have changed the answer, so it's the same as testing
//! them all.

use crate::protocol::{
    team_from_name, VehicleKind, Weapon, CROUCH_DROP, PLAYER_HEIGHT, PLAYER_HALF_WIDTH, STEP_HEIGHT, WALKABLE_NORMAL_Y,
};

pub type Vec3 = [f32; 3];

pub const MAX_MAP_BYTES: usize = 256 * 1024;
/// Axis-aligned and rotated boxes together.
pub const MAX_BOXES: usize = 2048;
pub const MAX_HULLS: usize = 512;
pub const MAX_HULL_VERTS: usize = 64;
pub const MAX_HULL_FACES: usize = 32;
/// A hull's region's pairs of faces, the world axes' three included.
pub const MAX_HULL_AXES: usize = 128;
/// How far off its faces' planes a hull's vertices may be, in metres.
const HULL_TOLERANCE: f32 = 1e-3;
pub const MAX_SPAWNS: usize = 64;
pub const MAX_WEAPON_SPAWNERS: usize = 64;
pub const MAX_HEALTH_PACKS: usize = 64;
pub const MAX_BARRELS: usize = 64;
/// Conquest points.
pub const MAX_POINTS: usize = 8;
/// Few enough that every vehicle fits in a snapshot with every player.
pub const MAX_VEHICLE_SPAWNERS: usize = 16;
/// Lights only clients draw: how many, and how far one reaches at most.
pub const MAX_LIGHTS: usize = 128;
pub const MAX_LIGHT_RANGE: f32 = 50.0;
const MAGIC: &str = "lansgibbing-map 1";
/// Slack for touching surfaces, so landing exactly on a box top or sliding
/// along a wall never counts as overlapping it.
pub const COLLISION_EPS: f32 = 1e-4;
/// Below this (a sine, or a rate of change) two directions count as
/// parallel. Rotated boxes drop face pairs that are this close to another.
const PARALLEL: f32 = 1e-6;
/// How wide a `Grid` cell is, in metres.
const GRID_CELL: f32 = 4.0;
/// Room a `Grid` adds round each box, so rounding at a cell's edge never
/// leaves a box out of a cell it touches.
const GRID_MARGIN: f32 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

/// A box rotated about its centre.
#[derive(Debug, Clone, PartialEq)]
pub struct Obb {
    pub centre: Vec3,
    pub half: Vec3,
    /// The box's own X, Y and Z axes in world space.
    pub axes: [Vec3; 3],
    shape: Shape,
}

/// A convex solid with flat faces.
#[derive(Debug, Clone, PartialEq)]
pub struct Hull {
    pub verts: Vec<Vec3>,
    /// Each face's vertices, as indices into `verts`, counter-clockwise seen
    /// from outside.
    pub faces: Vec<Vec<usize>>,
    /// Each face's plane, `dot(n, p) = d` with `n` its outward unit normal.
    pub planes: Vec<(Vec3, f32)>,
    /// The middle of the vertices' bounds, and how far the farthest vertex is
    /// from it.
    pub centre: Vec3,
    pub radius: f32,
    shape: Shape,
}

/// The positions where a player would overlap a rotated box or a hull.
#[derive(Debug, Clone, PartialEq)]
struct Shape {
    /// The region's faces along the world axes.
    region: Aabb,
    /// The region's other faces.
    slabs: Vec<Slab>,
    /// Every side is vertical and as tall as the solid, so stepping up
    /// can't get past it if it's taller than a step.
    upright: bool,
}

/// Positions `p` with `lo < dot(n, p) < hi`, for a unit vector `n`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Slab {
    n: Vec3,
    lo: f32,
    hi: f32,
}

/// Where a player can appear. One with a `team` is only for that team, in
/// team modes; every mode uses every spawn otherwise. An `ffa` one is only
/// for modes without teams, and a map that has any spawns all those
/// players at them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spawn {
    pub pos: Vec3,
    pub yaw: f32,
    pub team: Option<u8>,
    pub ffa: bool,
}

/// Where a weapon appears. `weapon` None picks a random one each time the
/// spawner fills.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeaponSpawner {
    pub pos: Vec3,
    pub weapon: Option<Weapon>,
}

/// Where a vehicle appears: `pos` is the ground under its centre, and it
/// faces `yaw`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VehicleSpawner {
    pub pos: Vec3,
    pub yaw: f32,
    pub kind: VehicleKind,
}

/// A capture-the-flag base: where `team`'s flag stands when it's home, on
/// the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlagBase {
    pub pos: Vec3,
    pub team: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Map {
    pub name: String,
    /// The file's text, sent to clients as-is in `MapData`.
    pub source: String,
    /// Play area on X and Z: [min_x, min_z, max_x, max_z]. The floor is y = 0.
    pub bounds: [f32; 4],
    pub boxes: Vec<Aabb>,
    /// Rotated boxes, kept apart so axis-aligned ones stay on the fast path.
    pub obbs: Vec<Obb>,
    pub hulls: Vec<Hull>,
    pub spawns: Vec<Spawn>,
    pub weapons: Vec<WeaponSpawner>,
    pub vehicles: Vec<VehicleSpawner>,
    /// Where each health pack sits: the bottom of its box.
    pub health_packs: Vec<Vec3>,
    /// Where each barrel stands: the middle of its bottom.
    pub barrels: Vec<Vec3>,
    /// Capture the flag's bases, at most one per team. Other modes ignore
    /// them.
    pub flags: Vec<FlagBase>,
    /// Conquest's points, on the ground. Other modes ignore them.
    pub points: Vec<Vec3>,
    grid: Grid,
}

/// The map's boxes by where they are on X and Z. Each cell lists every box
/// whose region (the positions where a player's collision box would overlap
/// it) reaches into the cell, axis-aligned boxes numbered by their index in
/// `Map::boxes`, rotated ones after them and hulls after those, in ascending
/// order.
#[derive(Debug, Clone, PartialEq)]
struct Grid {
    /// The corner of cell (0, 0), on X and Z.
    min: [f32; 2],
    cell: f32,
    cols: usize,
    rows: usize,
    /// Cell `row * cols + col` lists `items[cells[i]..cells[i + 1]]`.
    cells: Vec<u32>,
    items: Vec<u16>,
}

/// A set of boxes and hulls in `Grid` numbering.
struct Near([u64; (MAX_BOXES + MAX_HULLS) / 64]);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for MapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for MapError {}

/// Where a sweep stopped.
struct Sweep {
    pos: Vec3,
    blocked: bool,
    /// What stopped it is a box whose sides are taller than a step, so
    /// stepping up can't get past it.
    wall: bool,
    /// The outward normal of the rotated box or hull face that stopped it, if
    /// one did.
    normal: Option<Vec3>,
}

impl Map {
    pub fn load(path: &std::path::Path) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self::parse(&std::fs::read_to_string(path)?)?)
    }

    pub fn parse(source: &str) -> Result<Self, MapError> {
        let err = |line: usize, message: String| MapError { line, message };
        if source.len() > MAX_MAP_BYTES {
            return Err(err(0, format!("map is over {MAX_MAP_BYTES} bytes")));
        }
        let mut lines = source.lines().enumerate().map(|(i, l)| (i + 1, l.split('#').next().unwrap().trim()));
        match lines.find(|(_, l)| !l.is_empty()) {
            Some((_, MAGIC)) => {}
            other => return Err(err(other.map_or(0, |(n, _)| n), format!("first line must be \"{MAGIC}\""))),
        }

        let mut name = None;
        let mut bounds = None;
        let mut boxes = Vec::new();
        let mut obbs = Vec::new();
        let mut hulls = Vec::new();
        let mut spawns = Vec::new();
        let mut weapons = Vec::new();
        let mut vehicles = Vec::new();
        let mut health_packs = Vec::new();
        let mut barrels = Vec::new();
        let mut flags: Vec<(usize, FlagBase)> = Vec::new();
        let mut conquest = Vec::new();
        // Decoration is checked like any box or hull and counts toward their
        // limits, then dropped: only clients draw it, and nothing collides with it.
        let (mut decor_boxes, mut decor_hulls) = (0, 0);
        // The sky and lights are checked and dropped the same way.
        let (mut sky, mut lights) = (None, 0);
        for (n, line) in lines.filter(|(_, l)| !l.is_empty()) {
            let mut words = line.split_whitespace();
            let mut keyword = words.next().unwrap();
            let decor = keyword == "decor";
            if decor {
                keyword = words.next().unwrap_or("");
                if keyword != "box" && keyword != "hull" {
                    return Err(err(n, "decor takes a box or hull".into()));
                }
            }
            let rest: Vec<&str> = words.collect();
            let nums = |words: &[&str]| -> Result<Vec<f32>, MapError> {
                words
                    .iter()
                    .map(|w| w.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(|| err(n, format!("bad number {w:?}"))))
                    .collect()
            };
            let expect = |v: Vec<f32>, count: usize| {
                if v.len() == count { Ok(v) } else { Err(err(n, format!("{keyword} takes {count} numbers, got {}", v.len()))) }
            };
            // A trailing `colour RRGGBB` only changes how clients draw a solid.
            let uncoloured = || match rest[..] {
                [.., "colour", hex] if valid_colour(hex) => Ok(&rest[..rest.len() - 2]),
                [.., "colour", hex] => Err(err(n, format!("colour must be RRGGBB in hex, got {hex:?}"))),
                _ => Ok(&rest[..]),
            };
            match keyword {
                "name" => {
                    let [word] = rest[..] else { return Err(err(n, "name takes one word".into())) };
                    if !valid_map_name(word) {
                        return Err(err(n, "name must be 1-32 of [A-Za-z0-9_-]".into()));
                    }
                    name = Some(word.to_string());
                }
                "bounds" => {
                    let v = expect(nums(&rest)?, 4)?;
                    if v[0] >= v[2] || v[1] >= v[3] {
                        return Err(err(n, "bounds min must be below max".into()));
                    }
                    bounds = Some([v[0], v[1], v[2], v[3]]);
                }
                "box" => {
                    let v = nums(uncoloured()?)?;
                    if v.len() != 6 && v.len() != 9 {
                        return Err(err(n, format!("box takes 6 or 9 numbers, got {}", v.len())));
                    }
                    let b = Aabb { min: [v[0], v[1], v[2]], max: [v[3], v[4], v[5]] };
                    if (0..3).any(|a| b.min[a] >= b.max[a]) {
                        return Err(err(n, "box min must be below max on every axis".into()));
                    }
                    if boxes.len() + obbs.len() + decor_boxes == MAX_BOXES {
                        return Err(err(n, format!("more than {MAX_BOXES} boxes")));
                    }
                    if decor {
                        decor_boxes += 1;
                        continue;
                    }
                    match v[6..] {
                        [yaw, pitch, roll] if [yaw, pitch, roll] != [0.0; 3] => obbs.push(Obb::new(&b, yaw, pitch, roll)),
                        _ => boxes.push(b),
                    }
                }
                "hull" => {
                    let mut groups = uncoloured()?.split(|w| *w == "|");
                    let coords = nums(groups.next().unwrap())?;
                    if coords.len() % 3 != 0 {
                        return Err(err(n, format!("hull vertices take 3 numbers each, got {}", coords.len())));
                    }
                    let verts = coords.chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
                    let index = |w: &&str| w.parse::<usize>().map_err(|_| err(n, format!("bad index {w:?}")));
                    let faces = groups.map(|g| g.iter().map(index).collect()).collect::<Result<_, _>>()?;
                    if hulls.len() + decor_hulls == MAX_HULLS {
                        return Err(err(n, format!("more than {MAX_HULLS} hulls")));
                    }
                    let hull = Hull::new(verts, faces).map_err(|m| err(n, format!("hull {m}")))?;
                    if decor {
                        decor_hulls += 1;
                    } else {
                        hulls.push(hull);
                    }
                }
                "spawn" => {
                    let (coords, team) = match rest[..] {
                        [.., name] if rest.len() == 5 => (&rest[..4], Some(name)),
                        _ => (&rest[..], None),
                    };
                    let v = expect(nums(coords)?, 4)?;
                    let ffa = team == Some("ffa");
                    let team = match team.filter(|_| !ffa) {
                        Some(name) => Some(team_from_name(name).ok_or_else(|| err(n, format!("unknown team {name:?}")))?),
                        None => None,
                    };
                    if spawns.len() == MAX_SPAWNS {
                        return Err(err(n, format!("more than {MAX_SPAWNS} spawns")));
                    }
                    spawns.push((n, Spawn { pos: [v[0], v[1], v[2]], yaw: v[3], team, ffa }));
                }
                "weapon" => {
                    let (coords, name) = match rest[..] {
                        [.., name] if rest.len() == 4 => (&rest[..3], Some(name)),
                        _ => (&rest[..], None),
                    };
                    let v = expect(nums(coords)?, 3)?;
                    let weapon = match name {
                        Some(name) => Some(Weapon::from_name(name).ok_or_else(|| err(n, format!("unknown weapon {name:?}")))?),
                        None => None,
                    };
                    if weapons.len() == MAX_WEAPON_SPAWNERS {
                        return Err(err(n, format!("more than {MAX_WEAPON_SPAWNERS} weapon spawners")));
                    }
                    weapons.push((n, WeaponSpawner { pos: [v[0], v[1], v[2]], weapon }));
                }
                "vehicle" => {
                    let (coords, name) = match rest[..] {
                        [.., name] if rest.len() == 5 => (&rest[..4], name),
                        _ => (&rest[..], "car"),
                    };
                    let v = expect(nums(coords)?, 4)?;
                    let kind = VehicleKind::from_name(name).ok_or_else(|| err(n, format!("unknown vehicle {name:?}")))?;
                    if vehicles.len() == MAX_VEHICLE_SPAWNERS {
                        return Err(err(n, format!("more than {MAX_VEHICLE_SPAWNERS} vehicle spawners")));
                    }
                    vehicles.push((n, VehicleSpawner { pos: [v[0], v[1], v[2]], yaw: v[3], kind }));
                }
                "health" => {
                    let v = expect(nums(&rest)?, 3)?;
                    if health_packs.len() == MAX_HEALTH_PACKS {
                        return Err(err(n, format!("more than {MAX_HEALTH_PACKS} health packs")));
                    }
                    health_packs.push((n, [v[0], v[1], v[2]]));
                }
                "barrel" => {
                    let v = expect(nums(&rest)?, 3)?;
                    if barrels.len() == MAX_BARRELS {
                        return Err(err(n, format!("more than {MAX_BARRELS} barrels")));
                    }
                    barrels.push((n, [v[0], v[1], v[2]]));
                }
                "flag" => {
                    let [ref coords @ .., name] = rest[..] else { return Err(err(n, "flag takes 3 numbers and a team".into())) };
                    let v = nums(coords).and_then(|v| match v.len() {
                        3 => Ok(v),
                        _ => Err(err(n, "flag takes 3 numbers and a team".into())),
                    })?;
                    let team = team_from_name(name).ok_or_else(|| err(n, format!("unknown team {name:?}")))?;
                    if flags.iter().any(|(_, f)| f.team == team) {
                        return Err(err(n, format!("more than one {name} flag")));
                    }
                    flags.push((n, FlagBase { pos: [v[0], v[1], v[2]], team }));
                }
                "point" => {
                    let v = expect(nums(&rest)?, 3)?;
                    if conquest.len() == MAX_POINTS {
                        return Err(err(n, format!("more than {MAX_POINTS} points")));
                    }
                    conquest.push((n, [v[0], v[1], v[2]]));
                }
                "sky" => {
                    let [word @ ("day" | "night")] = rest[..] else { return Err(err(n, "sky takes day or night".into())) };
                    if sky.replace(word).is_some() {
                        return Err(err(n, "more than one sky".into()));
                    }
                }
                "light" => {
                    let v = expect(nums(uncoloured()?)?, 4)?;
                    if !(v[3] > 0.0 && v[3] <= MAX_LIGHT_RANGE) {
                        return Err(err(n, format!("light range must be above 0 and at most {MAX_LIGHT_RANGE}")));
                    }
                    if lights == MAX_LIGHTS {
                        return Err(err(n, format!("more than {MAX_LIGHTS} lights")));
                    }
                    lights += 1;
                }
                other => return Err(err(n, format!("unknown keyword {other:?}"))),
            }
        }

        let name = name.ok_or_else(|| err(0, "missing name".into()))?;
        let bounds = bounds.ok_or_else(|| err(0, "missing bounds".into()))?;
        if spawns.is_empty() {
            return Err(err(0, "no spawn points".into()));
        }
        let grid = Grid::new(&boxes, &obbs, &hulls, GRID_CELL);
        let map = Map {
            name,
            source: source.to_string(),
            bounds,
            boxes,
            obbs,
            hulls,
            spawns: Vec::new(),
            weapons: Vec::new(),
            vehicles: Vec::new(),
            health_packs: Vec::new(),
            barrels: Vec::new(),
            flags: Vec::new(),
            points: Vec::new(),
            grid,
        };
        // A player has to be able to stand at each of these.
        let points = spawns.iter().map(|(n, s)| (*n, s.pos, "spawn"));
        let points = points.chain(weapons.iter().map(|(n, w)| (*n, w.pos, "weapon spawner")));
        let points = points.chain(health_packs.iter().map(|&(n, pos)| (n, pos, "health pack")));
        let points = points.chain(flags.iter().map(|(n, f)| (*n, f.pos, "flag")));
        for (n, pos, what) in points.chain(conquest.iter().map(|&(n, pos)| (n, pos, "point"))) {
            if pos[1] < 0.0 || map.clamp_to_bounds(pos) != pos {
                return Err(err(n, format!("{what} is outside the bounds")));
            }
            if !map.player_fits(pos, false) {
                return Err(err(n, format!("{what} overlaps a box")));
            }
        }
        // Nobody stands at a barrel, so it only has to be in the play area.
        let [x0, z0, x1, z1] = map.bounds;
        for &(n, [x, y, z]) in &barrels {
            if y < 0.0 || !(x0..=x1).contains(&x) || !(z0..=z1).contains(&z) {
                return Err(err(n, "barrel is outside the bounds".into()));
            }
        }
        for (n, v) in &vehicles {
            if v.pos[1] < 0.0 {
                return Err(err(*n, "vehicle spawner is below the floor".into()));
            }
            match map.vehicle_fits(v) {
                Ok(()) => {}
                Err(why) => return Err(err(*n, format!("vehicle spawner {why}"))),
            }
        }
        Ok(Map {
            spawns: spawns.into_iter().map(|(_, s)| s).collect(),
            weapons: weapons.into_iter().map(|(_, w)| w).collect(),
            vehicles: vehicles.into_iter().map(|(_, v)| v).collect(),
            health_packs: health_packs.into_iter().map(|(_, h)| h).collect(),
            barrels: barrels.into_iter().map(|(_, b)| b).collect(),
            flags: flags.into_iter().map(|(_, f)| f).collect(),
            points: conquest.into_iter().map(|(_, p)| p).collect(),
            ..map
        })
    }

    /// True if a player at `pos`, crouched or not, is inside the bounds and
    /// clear of every box.
    pub fn player_fits(&self, pos: Vec3, crouched: bool) -> bool {
        let near = self.near(pos, pos);
        pos[1] >= 0.0
            && self.clamp_to_bounds(pos) == pos
            && !near.aabbs(self).any(|b| overlaps(&player_box(pos, crouched), b))
            && !near.shapes(self).any(|o| o.contains(pos, shrink(crouched)))
    }

    /// Checks that a vehicle at rest at its spawner stays in bounds and clear
    /// of boxes, going by the corners and centre of each of its boxes.
    fn vehicle_fits(&self, v: &VehicleSpawner) -> Result<(), &'static str> {
        let stats = v.kind.stats();
        let (sin, cos) = v.yaw.sin_cos();
        let [x0, z0, x1, z1] = self.bounds;
        for b in stats.boxes {
            for corner in 0..9 {
                let mut p = b.centre;
                if corner < 8 {
                    for (i, c) in p.iter_mut().enumerate() {
                        *c += if corner >> i & 1 == 0 { -b.half[i] } else { b.half[i] };
                    }
                }
                // Turned by yaw about Y, as a box's axes are in the map format.
                let world = [
                    v.pos[0] + cos * p[0] + sin * p[2],
                    v.pos[1] + stats.ride_height + p[1],
                    v.pos[2] - sin * p[0] + cos * p[2],
                ];
                if world[0] < x0 || world[0] > x1 || world[2] < z0 || world[2] > z1 {
                    return Err("is too close to the edge of the bounds");
                }
                if self.solid_at(world) {
                    return Err("overlaps a box");
                }
            }
        }
        Ok(())
    }

    /// True if `p` is inside some box or hull, by more than COLLISION_EPS.
    pub fn solid_at(&self, p: Vec3) -> bool {
        let inside = |x: f32, lo: f32, hi: f32| x > lo + COLLISION_EPS && x < hi - COLLISION_EPS;
        let near = self.near(p, p);
        near.aabbs(self).any(|b| (0..3).all(|i| inside(p[i], b.min[i], b.max[i])))
            || near.obbs(self).any(|o| {
                let d = sub(p, o.centre);
                (0..3).all(|i| inside(dot(d, o.axes[i]), -o.half[i], o.half[i]))
            })
            || near.hulls(self).any(|h| h.planes.iter().all(|&(n, d)| dot(n, p) - d < -COLLISION_EPS))
    }

    /// Clamps a player position so their collision box stays in bounds.
    pub fn clamp_to_bounds(&self, mut pos: Vec3) -> Vec3 {
        let [x0, z0, x1, z1] = self.bounds;
        let r = PLAYER_HALF_WIDTH;
        pos[0] = pos[0].clamp(x0 + r, x1 - r);
        pos[2] = pos[2].clamp(z0 + r, z1 - r);
        pos
    }

    /// Moves a player along one axis by `delta`, stopping at the first box
    /// in the way. Returns the new position and whether a box stopped it.
    /// Sweeping one axis at a time can't tunnel through thin boxes.
    pub fn sweep_axis(&self, pos: Vec3, axis: usize, delta: f32, crouched: bool) -> (Vec3, bool) {
        let s = self.sweep(pos, axis, delta, crouched);
        (s.pos, s.blocked)
    }

    fn sweep(&self, pos: Vec3, axis: usize, delta: f32, crouched: bool) -> Sweep {
        let me = player_box(pos, crouched);
        let (lo, hi) = (player_extent_neg(axis), player_extent_pos(axis, crouched));
        let mut target = pos[axis] + delta;
        let mut end = pos;
        end[axis] = target;
        let near = self.near(pos, end);
        let mut blocked = false;
        // The top of the nearest box in the way.
        let mut top = 0.0;
        for b in near.aabbs(self) {
            if !overlaps_except(&me, b, axis) {
                continue;
            }
            if delta > 0.0 && me.max[axis] <= b.min[axis] + COLLISION_EPS {
                let limit = b.min[axis] - hi;
                if limit < target {
                    target = limit;
                    blocked = true;
                    top = b.max[1];
                }
            } else if delta < 0.0 && me.min[axis] >= b.max[axis] - COLLISION_EPS {
                let limit = b.max[axis] + lo;
                if limit > target {
                    target = limit;
                    blocked = true;
                    top = b.max[1];
                }
            }
        }
        // A box whose top is above this can't be stepped onto from here.
        let step_top = pos[1] + STEP_HEIGHT + COLLISION_EPS;
        let mut out = Sweep { pos, blocked, wall: blocked && top > step_top, normal: None };
        out.pos[axis] = target;
        if delta != 0.0 && !(self.obbs.is_empty() && self.hulls.is_empty()) {
            self.sweep_shapes(&near, pos, axis, delta, shrink(crouched), &mut out);
        }
        out
    }

    /// The rotated-box and hull half of `sweep`: moves `out` back to the
    /// nearest one in the way, if that's nearer than what already stopped
    /// it. Kept out of line so maps with only axis-aligned boxes pay nothing.
    #[inline(never)]
    fn sweep_shapes(&self, near: &Near, pos: Vec3, axis: usize, delta: f32, shrink: f32, out: &mut Sweep) {
        let step_top = pos[1] + STEP_HEIGHT + COLLISION_EPS;
        let s = delta.signum();
        let mut dir = [0.0; 3];
        dir[axis] = s;
        for o in near.shapes(self) {
            if !inside_except(&o.region, pos, axis) {
                continue;
            }
            let Some((t, n)) = o.enter(pos, dir, shrink) else { continue };
            let limit = pos[axis] + s * t;
            if (s > 0.0 && limit < out.pos[axis]) || (s < 0.0 && limit > out.pos[axis]) {
                out.pos[axis] = limit;
                out.blocked = true;
                out.wall = o.upright && o.region.max[1] > step_top;
                out.normal = Some(n);
            }
        }
    }

    /// Moves a player along X or Z by `delta`, like `sweep_axis`, then
    /// deals with whatever stopped them. A `resting` player (one standing on
    /// something) first tries stepping up onto it: up by at most
    /// STEP_HEIGHT, across, and back down. The step counts if it gets
    /// farther and ends on walkable ground, which is how players walk up
    /// slopes and stairs. Failing that, a player stopped by a rotated box or
    /// hull face too steep to walk on slides along it for the rest of the move.
    pub fn walk_axis(&self, pos: Vec3, axis: usize, delta: f32, resting: bool, crouched: bool) -> Vec3 {
        let flat = self.sweep(pos, axis, delta, crouched);
        if !flat.blocked {
            return flat.pos;
        }
        if resting && !flat.wall && let Some(p) = self.step_up(pos, axis, delta, flat.pos, crouched) {
            return p;
        }
        match flat.normal {
            Some(n) if n[1].abs() < WALKABLE_NORMAL_Y => self.slide(pos, axis, delta, flat.pos, n, crouched),
            _ => flat.pos,
        }
    }

    /// The step-up half of `walk_axis`, given where the plain move stopped.
    fn step_up(&self, pos: Vec3, axis: usize, delta: f32, stopped: Vec3, crouched: bool) -> Option<Vec3> {
        let up = self.sweep(pos, 1, STEP_HEIGHT, crouched).pos;
        let across = self.sweep(up, axis, delta, crouched).pos;
        let s = delta.signum();
        if (across[axis] - pos[axis]) * s <= (stopped[axis] - pos[axis]) * s {
            return None;
        }
        let mut down = self.sweep(across, 1, pos[1] - up[1], crouched).pos;
        down[1] = down[1].max(0.0);
        self.on_ground(down, crouched).then_some(down)
    }

    /// The slide half of `walk_axis`: the rest of the move from `stopped`,
    /// along the face with outward normal `n`. Only the part of the move
    /// that runs along the face survives, and it stays level.
    fn slide(&self, pos: Vec3, axis: usize, delta: f32, stopped: Vec3, n: Vec3, crouched: bool) -> Vec3 {
        let s = delta.signum();
        // The face's normal on the ground plane. It's long enough to divide
        // by: the face is steep, so most of its normal is level.
        let h = (n[0] * n[0] + n[2] * n[2]).sqrt();
        let (mx, mz) = (n[0] / h, n[2] / h);
        let mut along = [0.0; 3];
        along[axis] = s;
        let into = along[0] * mx + along[2] * mz;
        along = [along[0] - into * mx, 0.0, along[2] - into * mz];
        let l = len(along);
        let rest = delta.abs() - (stopped[axis] - pos[axis]) * s;
        if l < PARALLEL || rest <= 0.0 {
            return stopped;
        }
        self.cast(stopped, scale(along, 1.0 / l), rest * l, crouched)
    }

    /// Moves a player from `pos` along the unit vector `dir` by `dist`,
    /// stopping at the first box in the way.
    fn cast(&self, pos: Vec3, dir: Vec3, dist: f32, crouched: bool) -> Vec3 {
        let mut best = dist;
        let near = self.near(pos, add(pos, scale(dir, dist)));
        for b in near.aabbs(self) {
            if let Some((t, _)) = enter(&grown(b, crouched), &[], pos, dir, 0.0) {
                best = best.min(t);
            }
        }
        for o in near.shapes(self) {
            if let Some((t, _)) = o.enter(pos, dir, shrink(crouched)) {
                best = best.min(t);
            }
        }
        add(pos, scale(dir, best))
    }

    /// Where a player who was standing on something, and has walked down a
    /// slope or off a step, lands: on walkable ground at most STEP_HEIGHT
    /// below them. None if there isn't any.
    pub fn snap_down(&self, pos: Vec3, crouched: bool) -> Option<Vec3> {
        let s = self.sweep(pos, 1, -STEP_HEIGHT, crouched);
        let mut p = s.pos;
        if p[1] <= 0.0 {
            p[1] = 0.0;
        } else if !s.blocked {
            return None;
        }
        self.on_ground(p, crouched).then_some(p)
    }

    /// True if the player is standing on the floor or on walkable ground:
    /// the top of an axis-aligned box, or a rotated box or hull face with a
    /// normal at least WALKABLE_NORMAL_Y up.
    pub fn on_ground(&self, pos: Vec3, crouched: bool) -> bool {
        if pos[1] <= COLLISION_EPS {
            return true;
        }
        let me = player_box(pos, crouched);
        let down = [0.0, -1.0, 0.0];
        let near = self.near(pos, pos);
        near.aabbs(self).any(|b| (me.min[1] - b.max[1]).abs() <= COLLISION_EPS && overlaps_except(&me, b, 1))
            || near.shapes(self).any(|o| {
                inside_except(&o.region, pos, 1)
                    && o.enter(pos, down, shrink(crouched))
                        .is_some_and(|(t, n)| t <= COLLISION_EPS && n[1] >= WALKABLE_NORMAL_Y)
            })
    }

    /// Distance along a unit ray to the first box or the floor, capped at
    /// `max_t`.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_t: f32) -> f32 {
        self.raycast_normal(origin, dir, max_t).0
    }

    /// `raycast`, plus the outward normal of the face the ray hit, or None if
    /// it reached `max_t`.
    pub fn raycast_normal(&self, origin: Vec3, dir: Vec3, max_t: f32) -> (f32, Option<Vec3>) {
        let mut best = max_t;
        let mut normal = None;
        if dir[1] < 0.0 && -origin[1] / dir[1] < best {
            best = -origin[1] / dir[1];
            normal = Some([0.0, 1.0, 0.0]);
        }
        // A box spans several cells, so it can turn up more than once.
        let mut seen = Near::empty();
        let (n, m) = (self.boxes.len(), self.boxes.len() + self.obbs.len());
        self.grid.walk(origin, dir, |items, t| {
            if t > best {
                return false;
            }
            for &i in items {
                let i = i as usize;
                if !seen.insert(i) {
                    continue;
                }
                let hit = if i < n {
                    ray_aabb_normal(origin, dir, &self.boxes[i])
                } else if i < m {
                    self.obbs[i - n].ray_normal(origin, dir)
                } else {
                    self.hulls[i - m].ray_normal(origin, dir)
                };
                if let Some((t, n)) = hit.filter(|&(t, _)| t < best) {
                    (best, normal) = (t, Some(n));
                }
            }
            true
        });
        (best.max(0.0), normal)
    }

    /// The boxes a player could touch on the way from `a` to `b`.
    fn near(&self, a: Vec3, b: Vec3) -> Near {
        self.grid.near([a[0].min(b[0]), a[2].min(b[2]), a[0].max(b[0]), a[2].max(b[2])])
    }
}

impl Grid {
    /// Lists `boxes`, `obbs` and `hulls` in cells `cell` metres square, over
    /// as much of X and Z as their regions cover.
    fn new(boxes: &[Aabb], obbs: &[Obb], hulls: &[Hull], cell: f32) -> Self {
        let (r, m) = (PLAYER_HALF_WIDTH + GRID_MARGIN, GRID_MARGIN);
        let shapes = obbs.iter().map(|o| &o.shape).chain(hulls.iter().map(|h| &h.shape));
        let rects: Vec<[f32; 4]> = boxes
            .iter()
            .map(|b| [b.min[0] - r, b.min[2] - r, b.max[0] + r, b.max[2] + r])
            .chain(shapes.map(|o| [o.region.min[0] - m, o.region.min[2] - m, o.region.max[0] + m, o.region.max[2] + m]))
            .collect();
        let mut grid = Grid { min: [0.0; 2], cell, cols: 0, rows: 0, cells: vec![0], items: Vec::new() };
        let Some(&first) = rects.first() else { return grid };
        let all = rects.iter().fold(first, |a, q| [a[0].min(q[0]), a[1].min(q[1]), a[2].max(q[2]), a[3].max(q[3])]);
        grid.min = [all[0], all[1]];
        grid.cols = ((all[2] - all[0]) / cell).ceil().max(1.0) as usize;
        grid.rows = ((all[3] - all[1]) / cell).ceil().max(1.0) as usize;
        let mut lists = vec![Vec::new(); grid.cols * grid.rows];
        for (i, &q) in rects.iter().enumerate() {
            if let Some((cols, rows)) = grid.span(q) {
                for row in rows {
                    for col in cols.clone() {
                        lists[row * grid.cols + col].push(i as u16);
                    }
                }
            }
        }
        grid.cells.clear();
        for list in lists {
            grid.cells.push(grid.items.len() as u32);
            grid.items.extend(list);
        }
        grid.cells.push(grid.items.len() as u32);
        grid
    }

    /// The columns and rows of the cells the rectangle [min_x, min_z, max_x,
    /// max_z] touches, or None if it misses the grid.
    fn span(&self, q: [f32; 4]) -> Option<(std::ops::RangeInclusive<usize>, std::ops::RangeInclusive<usize>)> {
        let index = |v: f32, min: f32| ((v - min) / self.cell).floor();
        let (c0, r0) = (index(q[0], self.min[0]), index(q[1], self.min[1]));
        let (c1, r1) = (index(q[2], self.min[0]), index(q[3], self.min[1]));
        if self.cols == 0 || c1 < 0.0 || r1 < 0.0 || c0 >= self.cols as f32 || r0 >= self.rows as f32 {
            return None;
        }
        let last = |v: f32, n: usize| (v as usize).min(n - 1);
        Some((c0.max(0.0) as usize..=last(c1, self.cols), r0.max(0.0) as usize..=last(r1, self.rows)))
    }

    fn cell_items(&self, col: usize, row: usize) -> &[u16] {
        let i = row * self.cols + col;
        &self.items[self.cells[i] as usize..self.cells[i + 1] as usize]
    }

    /// Every box listed in the cells the rectangle touches.
    fn near(&self, q: [f32; 4]) -> Near {
        let mut near = Near::empty();
        if let Some((cols, rows)) = self.span(q) {
            for row in rows {
                for col in cols.clone() {
                    for &i in self.cell_items(col, row) {
                        near.insert(i as usize);
                    }
                }
            }
        }
        near
    }

    /// Calls `visit` with the boxes listed in each cell a ray from `origin`
    /// along `dir` passes over, nearest first, and the distance along the
    /// ray to where it enters the cell, until `visit` returns false.
    fn walk(&self, origin: Vec3, dir: Vec3, mut visit: impl FnMut(&[u16], f32) -> bool) {
        if self.cols == 0 {
            return;
        }
        let (px, pz) = (origin[0] - self.min[0], origin[2] - self.min[1]);
        let (dx, dz) = (dir[0], dir[2]);
        let (w, h) = (self.cols as f32 * self.cell, self.rows as f32 * self.cell);
        // The part of the ray over the grid.
        let (mut t, mut t_end) = (0.0f32, f32::INFINITY);
        for (p, d, size) in [(px, dx, w), (pz, dz, h)] {
            if d.abs() < PARALLEL {
                if p < 0.0 || p > size {
                    return;
                }
            } else {
                let (a, b) = (-p / d, (size - p) / d);
                t = t.max(a.min(b));
                t_end = t_end.min(a.max(b));
            }
        }
        if t > t_end {
            return;
        }
        let index = |p: f32, n: usize| ((p / self.cell).floor().max(0.0) as usize).min(n - 1);
        let (mut col, mut row) = (index(px + t * dx, self.cols), index(pz + t * dz, self.rows));
        // Distance along the ray to the next column (or row) edge it
        // crosses, and between one edge and the next.
        let edge = |p: f32, d: f32, i: usize| {
            if d >= PARALLEL {
                (((i + 1) as f32 * self.cell - p) / d, self.cell / d)
            } else if d <= -PARALLEL {
                ((i as f32 * self.cell - p) / d, -self.cell / d)
            } else {
                (f32::INFINITY, f32::INFINITY)
            }
        };
        let ((mut next_x, step_x), (mut next_z, step_z)) = (edge(px, dx, col), edge(pz, dz, row));
        while visit(self.cell_items(col, row), t) {
            t = next_x.min(next_z);
            if t > t_end || t == f32::INFINITY {
                return;
            }
            if next_x <= next_z {
                if dx > 0.0 && col + 1 < self.cols {
                    col += 1;
                } else if dx < 0.0 && col > 0 {
                    col -= 1;
                } else {
                    return;
                }
                next_x += step_x;
            } else {
                if dz > 0.0 && row + 1 < self.rows {
                    row += 1;
                } else if dz < 0.0 && row > 0 {
                    row -= 1;
                } else {
                    return;
                }
                next_z += step_z;
            }
        }
    }
}

impl Near {
    fn empty() -> Self {
        Near([0; (MAX_BOXES + MAX_HULLS) / 64])
    }

    /// Adds box `i`. False if it was already in.
    fn insert(&mut self, i: usize) -> bool {
        let (word, bit) = (i / 64, 1u64 << (i % 64));
        let new = self.0[word] & bit == 0;
        self.0[word] |= bit;
        new
    }

    /// The boxes numbered `from..to`, in order, as indices from `from`.
    fn range(&self, from: usize, to: usize) -> impl Iterator<Item = usize> + '_ {
        (from / 64..to.div_ceil(64)).flat_map(move |w| {
            let mut bits = self.0[w];
            std::iter::from_fn(move || {
                while bits != 0 {
                    let i = w * 64 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    if (from..to).contains(&i) {
                        return Some(i - from);
                    }
                }
                None
            })
        })
    }

    /// The axis-aligned boxes in the set, in map order.
    fn aabbs<'a>(&'a self, map: &'a Map) -> impl Iterator<Item = &'a Aabb> + 'a {
        self.range(0, map.boxes.len()).map(|i| &map.boxes[i])
    }

    /// The rotated boxes in the set, in map order.
    fn obbs<'a>(&'a self, map: &'a Map) -> impl Iterator<Item = &'a Obb> + 'a {
        let n = map.boxes.len();
        self.range(n, n + map.obbs.len()).map(|i| &map.obbs[i])
    }

    /// The hulls in the set, in map order.
    fn hulls<'a>(&'a self, map: &'a Map) -> impl Iterator<Item = &'a Hull> + 'a {
        let n = map.boxes.len() + map.obbs.len();
        self.range(n, n + map.hulls.len()).map(|i| &map.hulls[i])
    }

    /// The regions of the rotated boxes and then the hulls in the set, in
    /// map order.
    fn shapes<'a>(&'a self, map: &'a Map) -> impl Iterator<Item = &'a Shape> + 'a {
        self.obbs(map).map(|o| &o.shape).chain(self.hulls(map).map(|h| &h.shape))
    }
}

impl Obb {
    /// `b` before rotation, turned about its centre. The box's axes are the
    /// columns of Ry(yaw) * Rx(pitch) * Rz(roll), Godot's default rotation
    /// order.
    ///
    /// The player's collision box overlaps this one unless some axis
    /// separates them, and for two boxes it's enough to check 15: the
    /// player's 3 face normals (the world axes), this box's 3, and the cross
    /// product of each pair of edges, one from each. Projected onto each
    /// axis, the positions where the player overlaps the box form an
    /// interval, which is a pair of faces of the region. Pairs parallel to
    /// another are dropped, so a box turned about one axis has 5.
    fn new(b: &Aabb, yaw: f32, pitch: f32, roll: f32) -> Self {
        let centre = scale(add(b.min, b.max), 0.5);
        let half = scale(sub(b.max, b.min), 0.5);
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let (sr, cr) = roll.sin_cos();
        let axes = [
            [cy * cr + sy * sp * sr, cp * sr, cy * sp * sr - sy * cr],
            [sy * sp * cr - cy * sr, cp * cr, sy * sr + cy * sp * cr],
            [sy * cp, -sp, cy * cp],
        ];
        // The positions between the faces with unit normal `n`.
        let faces = |n: Vec3| -> (f32, f32) {
            let r = half[0] * dot(n, axes[0]).abs()
                + half[1] * dot(n, axes[1]).abs()
                + half[2] * dot(n, axes[2]).abs()
                + PLAYER_HALF_WIDTH * (n[0].abs() + n[2].abs())
                + PLAYER_HEIGHT / 2.0 * n[1].abs();
            // The player's centre is PLAYER_HEIGHT / 2 above their feet.
            let mid = dot(n, centre) - PLAYER_HEIGHT / 2.0 * n[1];
            (mid - r, mid + r)
        };
        const WORLD: [Vec3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mut region = Aabb { min: [0.0; 3], max: [0.0; 3] };
        for (i, w) in WORLD.into_iter().enumerate() {
            (region.min[i], region.max[i]) = faces(w);
        }
        let mut slabs: Vec<Slab> = Vec::new();
        let edges = WORLD.into_iter().flat_map(|w| axes.map(|a| cross(w, a)));
        for c in axes.into_iter().chain(edges) {
            let l = len(c);
            if l < PARALLEL {
                continue;
            }
            let n = scale(c, 1.0 / l);
            if WORLD.iter().chain(slabs.iter().map(|s| &s.n)).any(|&m| len(cross(n, m)) < PARALLEL) {
                continue;
            }
            let (lo, hi) = faces(n);
            slabs.push(Slab { n, lo, hi });
        }
        Obb { centre, half, axes, shape: Shape { region, slabs, upright: pitch == 0.0 && roll == 0.0 } }
    }

    /// The height of the box's highest point.
    pub fn top(&self) -> f32 {
        self.shape.region.max[1]
    }

    /// Distance along a unit ray to the box, in the box's own frame.
    pub(crate) fn ray(&self, origin: Vec3, dir: Vec3) -> Option<f32> {
        self.ray_normal(origin, dir).map(|(t, _)| t)
    }

    /// `ray`, plus the outward normal of the face it enters.
    pub(crate) fn ray_normal(&self, origin: Vec3, dir: Vec3) -> Option<(f32, Vec3)> {
        let local = |v: Vec3| [dot(v, self.axes[0]), dot(v, self.axes[1]), dot(v, self.axes[2])];
        let h = self.half;
        let (t, n) = ray_aabb_normal(local(sub(origin, self.centre)), local(dir), &Aabb { min: [-h[0], -h[1], -h[2]], max: h })?;
        let world = (0..3).fold([0.0; 3], |acc, i| add(acc, scale(self.axes[i], n[i])));
        Some((t, world))
    }
}

impl Hull {
    /// Checks a hull from the map text (see PROTOCOL.md) and builds its
    /// region. The error says what's wrong with it.
    ///
    /// As for a rotated box, the player overlaps the hull unless some axis
    /// separates them: the world axes (the player's face normals), the
    /// hull's face normals, or the cross product of an edge of each. The
    /// player's edges run along the world axes, so the last are each world
    /// axis crossed with each of the hull's edge directions.
    pub fn new(verts: Vec<Vec3>, faces: Vec<Vec<usize>>) -> Result<Self, String> {
        if !(4..=MAX_HULL_VERTS).contains(&verts.len()) {
            return Err(format!("takes 4 to {MAX_HULL_VERTS} vertices, got {}", verts.len()));
        }
        if !(4..=MAX_HULL_FACES).contains(&faces.len()) {
            return Err(format!("takes 4 to {MAX_HULL_FACES} faces, got {}", faces.len()));
        }
        let mut planes: Vec<(Vec3, f32)> = Vec::new();
        for (f, face) in faces.iter().enumerate() {
            if face.len() < 3 {
                return Err(format!("face {f} has fewer than 3 vertices"));
            }
            if face.iter().any(|&i| i >= verts.len()) {
                return Err(format!("face {f} has an index past the last vertex"));
            }
            if (1..face.len()).any(|k| face[..k].contains(&face[k])) {
                return Err(format!("face {f} repeats a vertex"));
            }
            let a = verts[face[0]];
            let c = cross(sub(verts[face[1]], a), sub(verts[face[2]], a));
            let l = len(c);
            if l < PARALLEL {
                return Err(format!("face {f} starts with three vertices in a line"));
            }
            let n = scale(c, 1.0 / l);
            let d = dot(n, a);
            if face[3..].iter().any(|&i| (dot(n, verts[i]) - d).abs() > HULL_TOLERANCE) {
                return Err(format!("face {f} isn't flat"));
            }
            if verts.iter().any(|&v| dot(n, v) - d > HULL_TOLERANCE) {
                return Err(format!("isn't convex, or face {f} is wound clockwise"));
            }
            if planes.iter().any(|&(m, _)| len(cross(n, m)) < PARALLEL && dot(n, m) > 0.0) {
                return Err(format!("face {f} faces the same way as an earlier one"));
            }
            planes.push((n, d));
        }
        if let Some(i) = (0..verts.len()).find(|i| !faces.iter().any(|f| f.contains(i))) {
            return Err(format!("vertex {i} isn't in any face"));
        }
        // Closed: every edge is one face's a -> b and another's b -> a.
        let mut edges: Vec<(usize, usize)> =
            faces.iter().flat_map(|f| (0..f.len()).map(move |k| (f[k], f[(k + 1) % f.len()]))).collect();
        edges.sort_unstable();
        if edges.windows(2).any(|w| w[0] == w[1]) || edges.iter().any(|&(a, b)| edges.binary_search(&(b, a)).is_err()) {
            return Err("faces don't close up: every edge must be in exactly two faces, once each way".into());
        }

        let mut dirs: Vec<Vec3> = Vec::new();
        for face in &faces {
            for k in 0..face.len() {
                let e = sub(verts[face[(k + 1) % face.len()]], verts[face[k]]);
                let l = len(e);
                if l < PARALLEL {
                    continue;
                }
                let e = scale(e, 1.0 / l);
                if !dirs.iter().any(|&m| len(cross(e, m)) < PARALLEL) {
                    dirs.push(e);
                }
            }
        }
        // The positions between the faces with unit normal `n`.
        let bounds = |n: Vec3| -> (f32, f32) {
            let (lo, hi) = verts.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                let x = dot(n, v);
                (lo.min(x), hi.max(x))
            });
            let ext = PLAYER_HALF_WIDTH * (n[0].abs() + n[2].abs()) + PLAYER_HEIGHT / 2.0 * n[1].abs();
            // The player's centre is PLAYER_HEIGHT / 2 above their feet.
            let off = PLAYER_HEIGHT / 2.0 * n[1];
            (lo - (ext + off), hi + (ext - off))
        };
        const WORLD: [Vec3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mut region = Aabb { min: [0.0; 3], max: [0.0; 3] };
        for (i, w) in WORLD.into_iter().enumerate() {
            (region.min[i], region.max[i]) = bounds(w);
        }
        let mut slabs: Vec<Slab> = Vec::new();
        let edges = WORLD.into_iter().flat_map(|w| dirs.iter().map(move |&e| cross(w, e)));
        for c in planes.iter().map(|p| p.0).chain(edges) {
            let l = len(c);
            if l < PARALLEL {
                continue;
            }
            let n = scale(c, 1.0 / l);
            if WORLD.iter().chain(slabs.iter().map(|s| &s.n)).any(|&m| len(cross(n, m)) < PARALLEL) {
                continue;
            }
            if slabs.len() + 3 == MAX_HULL_AXES {
                return Err(format!("needs more than {MAX_HULL_AXES} collision axes; give it fewer faces"));
            }
            let (lo, hi) = bounds(n);
            slabs.push(Slab { n, lo, hi });
        }
        let upright = planes.iter().all(|&(n, _)| n[1] == 0.0 || (n[0] == 0.0 && n[2] == 0.0));
        let lo = verts.iter().fold(verts[0], |a, v| [a[0].min(v[0]), a[1].min(v[1]), a[2].min(v[2])]);
        let hi = verts.iter().fold(verts[0], |a, v| [a[0].max(v[0]), a[1].max(v[1]), a[2].max(v[2])]);
        let centre = scale(add(lo, hi), 0.5);
        let radius = verts.iter().map(|&v| len(sub(v, centre))).fold(0.0, f32::max);
        Ok(Hull { verts, faces, planes, centre, radius, shape: Shape { region, slabs, upright } })
    }

    /// The height of the hull's highest vertex.
    pub fn top(&self) -> f32 {
        self.shape.region.max[1]
    }

    /// How many pairs of faces the hull's region has, the world axes' three
    /// included.
    pub fn axes(&self) -> usize {
        3 + self.shape.slabs.len()
    }

    /// Distance along a unit ray to the hull: where it has entered every
    /// face's plane. None if it misses or starts inside.
    pub(crate) fn ray(&self, origin: Vec3, dir: Vec3) -> Option<f32> {
        self.ray_normal(origin, dir).map(|(t, _)| t)
    }

    /// `ray`, plus the outward normal of the face it enters.
    pub(crate) fn ray_normal(&self, origin: Vec3, dir: Vec3) -> Option<(f32, Vec3)> {
        let (mut t0, mut t1) = (f32::NEG_INFINITY, f32::INFINITY);
        let mut entered = [0.0; 3];
        for &(n, d) in &self.planes {
            // How far outside the plane the ray starts.
            let x = dot(n, origin) - d;
            let v = dot(n, dir);
            if v.abs() < 1e-8 {
                if x > 0.0 {
                    return None;
                }
                continue;
            }
            let t = -x / v;
            if v < 0.0 {
                if t > t0 {
                    (t0, entered) = (t, n);
                }
            } else {
                t1 = t1.min(t);
            }
        }
        (t0 <= t1 && t0 >= 0.0).then_some((t0, entered))
    }
}

impl Shape {
    /// Where a player at `p` moving along the unit vector `dir` first
    /// touches the solid. See `enter`.
    fn enter(&self, p: Vec3, dir: Vec3, shrink: f32) -> Option<(f32, Vec3)> {
        enter(&self.region, &self.slabs, p, dir, shrink)
    }

    /// True if a player at `p` overlaps the solid by more than COLLISION_EPS.
    fn contains(&self, p: Vec3, shrink: f32) -> bool {
        let inside = |x: f32, (lo, hi): (f32, f32)| x > lo + COLLISION_EPS && x < hi - COLLISION_EPS;
        (0..3).all(|i| inside(p[i], shrunk(axis_n(i), self.region.min[i], self.region.max[i], shrink)))
            && self.slabs.iter().all(|s| inside(dot(s.n, p), shrunk(s.n, s.lo, s.hi, shrink)))
    }
}

/// Where a player at `p` moving along the unit vector `dir` first touches a
/// convex region: the positions inside `region` and every slab. Returns the
/// distance to its surface (at least -COLLISION_EPS, so touching faces can
/// push back a little) and the outward normal of the face there.
///
/// It's None unless the path enters the region shrunk by COLLISION_EPS on
/// every face, from outside it, as for axis-aligned boxes: grazing an edge,
/// or touching a face and moving along it, isn't in the way. A player
/// already deeper inside than that can move out freely.
///
/// `shrink` is how much shorter the player is than the region was built
/// for (see `shrunk`).
fn enter(region: &Aabb, slabs: &[Slab], p: Vec3, dir: Vec3, shrink: f32) -> Option<(f32, Vec3)> {
    let mut e = Entry { hit: f32::NEG_INFINITY, normal: [0.0; 3], t_in: f32::NEG_INFINITY, t_out: f32::INFINITY };
    for i in 0..3 {
        let (lo, hi) = shrunk(axis_n(i), region.min[i], region.max[i], shrink);
        if !e.faces(axis_n(i), p[i], dir[i], lo, hi) {
            return None;
        }
    }
    for s in slabs {
        let (lo, hi) = shrunk(s.n, s.lo, s.hi, shrink);
        if !e.faces(s.n, dot(s.n, p), dot(s.n, dir), lo, hi) {
            return None;
        }
    }
    (e.t_in >= 0.0 && e.t_in < e.t_out).then_some((e.hit.max(-COLLISION_EPS), e.normal))
}

/// `enter`'s running state: distances along the path to the region's
/// surface, and to where it enters and leaves the shrunk region.
struct Entry {
    hit: f32,
    normal: Vec3,
    t_in: f32,
    t_out: f32,
}

impl Entry {
    /// Adds the pair of faces `dot(n, p) = lo` and `= hi`. `x` is
    /// `dot(n, p)` at the start of the path and `v` is its rate of change
    /// along it. False if the path never gets between them.
    fn faces(&mut self, n: Vec3, x: f32, v: f32, lo: f32, hi: f32) -> bool {
        if v.abs() < PARALLEL {
            return x > lo + COLLISION_EPS && x < hi - COLLISION_EPS;
        }
        let (near, far, eps) = if v > 0.0 { (lo, hi, COLLISION_EPS) } else { (hi, lo, -COLLISION_EPS) };
        let hit = (near - x) / v;
        if hit > self.hit {
            self.hit = hit;
            self.normal = if v > 0.0 { scale(n, -1.0) } else { n };
        }
        self.t_in = self.t_in.max((near + eps - x) / v);
        self.t_out = self.t_out.min((far - eps - x) / v);
        true
    }
}

/// How tall a player's collision box is, standing or crouched.
pub fn player_height(crouched: bool) -> f32 {
    if crouched { PLAYER_HEIGHT - CROUCH_DROP } else { PLAYER_HEIGHT }
}

/// How much shorter than standing a player's collision box is.
fn shrink(crouched: bool) -> f32 {
    if crouched { CROUCH_DROP } else { 0.0 }
}

/// A face pair of a rotated box's or hull's region, `lo < dot(n, p) < hi` for a
/// standing player, moved for a player `shrink` shorter. Their top is that
/// much lower, so faces they'd meet with their top (outward normal pointing
/// down) come up. Exact for `shrink` 0.
fn shrunk(n: Vec3, lo: f32, hi: f32, shrink: f32) -> (f32, f32) {
    (lo + shrink * n[1].max(0.0), hi - shrink * (-n[1]).max(0.0))
}

/// The world axis `i` as a unit vector.
fn axis_n(i: usize) -> Vec3 {
    let mut n = [0.0; 3];
    n[i] = 1.0;
    n
}

/// The player's collision box for movement. Hitboxes are separate (sim.rs).
pub fn player_box(pos: Vec3, crouched: bool) -> Aabb {
    let r = PLAYER_HALF_WIDTH;
    Aabb { min: [pos[0] - r, pos[1], pos[2] - r], max: [pos[0] + r, pos[1] + player_height(crouched), pos[2] + r] }
}

/// The positions where the player would overlap `b`.
fn grown(b: &Aabb, crouched: bool) -> Aabb {
    let (r, h) = (PLAYER_HALF_WIDTH, player_height(crouched));
    Aabb { min: [b.min[0] - r, b.min[1] - h, b.min[2] - r], max: [b.max[0] + r, b.max[1], b.max[2] + r] }
}

fn player_extent_neg(axis: usize) -> f32 {
    if axis == 1 { 0.0 } else { PLAYER_HALF_WIDTH }
}

fn player_extent_pos(axis: usize, crouched: bool) -> f32 {
    if axis == 1 { player_height(crouched) } else { PLAYER_HALF_WIDTH }
}

/// Strict overlap, ignoring contact within COLLISION_EPS.
fn overlaps(a: &Aabb, b: &Aabb) -> bool {
    (0..3).all(|i| a.min[i] < b.max[i] - COLLISION_EPS && a.max[i] > b.min[i] + COLLISION_EPS)
}

/// Overlap on the two axes other than `skip`.
fn overlaps_except(a: &Aabb, b: &Aabb, skip: usize) -> bool {
    (0..3).filter(|&i| i != skip).all(|i| a.min[i] < b.max[i] - COLLISION_EPS && a.max[i] > b.min[i] + COLLISION_EPS)
}

/// The point `p` strictly inside `r` on the two axes other than `skip`. For
/// a quick reject before `enter`.
fn inside_except(r: &Aabb, p: Vec3, skip: usize) -> bool {
    (0..3).filter(|&i| i != skip).all(|i| p[i] > r.min[i] + COLLISION_EPS && p[i] < r.max[i] - COLLISION_EPS)
}

/// Slab test. Returns the entry distance, or None if the ray misses or
/// starts inside the box.
pub(crate) fn ray_aabb(origin: Vec3, dir: Vec3, b: &Aabb) -> Option<f32> {
    ray_aabb_normal(origin, dir, b).map(|(t, _)| t)
}

/// `ray_aabb`, plus the outward normal of the face the ray enters.
fn ray_aabb_normal(origin: Vec3, dir: Vec3, b: &Aabb) -> Option<(f32, Vec3)> {
    let mut t0 = f32::NEG_INFINITY;
    let mut t1 = f32::INFINITY;
    let mut normal = [0.0; 3];
    for i in 0..3 {
        if dir[i].abs() < 1e-8 {
            if origin[i] < b.min[i] || origin[i] > b.max[i] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / dir[i];
        let (mut a, mut c) = ((b.min[i] - origin[i]) * inv, (b.max[i] - origin[i]) * inv);
        if a > c {
            std::mem::swap(&mut a, &mut c);
        }
        if a > t0 {
            t0 = a;
            normal = [0.0; 3];
            normal[i] = -dir[i].signum();
        }
        t1 = t1.min(c);
    }
    (t0 <= t1 && t0 >= 0.0).then_some((t0, normal))
}

/// 1-32 of [A-Za-z0-9_-], for a map's `name`. The admin holds map file names
/// to it too, so one from a form can't reach outside the maps folder.
pub fn valid_map_name(name: &str) -> bool {
    (1..=32).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A box colour in a map: six hex digits, RRGGBB.
fn valid_colour(hex: &str) -> bool {
    hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit())
}

/// FNV-1a over the text with `\r` removed, so CRLF checkouts hash the same.
/// Clients compare it against their own parse to catch transfer bugs.
pub fn fnv1a(text: &str) -> u32 {
    text.bytes().filter(|&b| b != b'\r').fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

pub(crate) fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn scale(a: Vec3, k: f32) -> Vec3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub(crate) fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn len(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

pub(crate) fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Open 40 x 40 m floor with one 2 m cube at the origin and spawns on
    /// either side of it.
    pub const TEST_MAP: &str = "\
lansgibbing-map 1
name test
bounds -20 -20 20 20
box -1 0 -1 1 2 1   # cube
box 15 0 15 16 3 16 colour 3366cc
spawn 10 0 0 1.5708
spawn -10 0 0 -1.5708 blue
spawn 0 0 10 0 ffa
weapon 0 2 0 sniper # on the cube
weapon 5 0 5
vehicle -8 0 8 0.5   # a car, the default
health -5 0 -5
barrel 3 0 -4
flag -15 0 -15 red
flag 15 0 -15 blue
point 0 2 0   # on the cube
point 10 0 10
";

    #[test]
    fn parses_test_map() {
        let m = Map::parse(TEST_MAP).unwrap();
        assert_eq!(m.name, "test");
        assert_eq!(
            m.boxes,
            vec![
                Aabb { min: [-1.0, 0.0, -1.0], max: [1.0, 2.0, 1.0] },
                Aabb { min: [15.0, 0.0, 15.0], max: [16.0, 3.0, 16.0] },
            ]
        );
        assert_eq!(m.spawns.len(), 3);
        let tags: Vec<_> = m.spawns.iter().map(|s| (s.team, s.ffa)).collect();
        assert_eq!(tags, vec![(None, false), (Some(1), false), (None, true)]);
        assert_eq!(
            m.weapons,
            vec![
                WeaponSpawner { pos: [0.0, 2.0, 0.0], weapon: Some(Weapon::Sniper) },
                WeaponSpawner { pos: [5.0, 0.0, 5.0], weapon: None },
            ]
        );
        assert_eq!(m.vehicles, vec![VehicleSpawner { pos: [-8.0, 0.0, 8.0], yaw: 0.5, kind: VehicleKind::Car }]);
        assert_eq!(m.health_packs, vec![[-5.0, 0.0, -5.0]]);
        assert_eq!(m.barrels, vec![[3.0, 0.0, -4.0]]);
        assert_eq!(m.flags, vec![FlagBase { pos: [-15.0, 0.0, -15.0], team: 0 }, FlagBase { pos: [15.0, 0.0, -15.0], team: 1 }]);
        assert_eq!(m.points, vec![[0.0, 2.0, 0.0], [10.0, 0.0, 10.0]]);
    }

    #[test]
    fn rejects_bad_maps() {
        let cases = [
            ("name x\n", "first line"),
            ("lansgibbing-map 1\nbounds 0 0 1 1\nspawn 0.5 0 0.5 0\n", "missing name"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\n", "no spawn"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nbox 0 0 0 1 1\nspawn 5 0 5 0\n", "takes 6 or 9"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nbox 0 0 0 1 1 1 0.5\nspawn 5 0 5 0\n", "takes 6 or 9"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nbox 2 0 0 1 1 1\nspawn 5 0 5 0\n", "below max"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nbox 0 0 0 1 1 1 colour 36c\nspawn 5 0 5 0\n", "RRGGBB"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nbox 0 0 0 1 1 1 colour #3366cc\nspawn 5 0 5 0\n", "bad number \"colour\""),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nbox 4 0 4 6 1 6\nspawn 5 0 5 0\n", "overlaps a box"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\ndecor spawn 5 0 5 0\n", "decor takes a box or hull"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\ndecor box 2 0 0 1 1 1\nspawn 5 0 5 0\n", "below max"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 20 0 5 0\n", "outside"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 nan 0\n", "bad number"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0 green\n", "unknown team \"green\""),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nwall 1\n", "unknown keyword"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nweapon 1 0 1 bow\n", "unknown weapon \"bow\""),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nweapon 1 0\n", "takes 3 numbers"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nweapon 11 0 1\n", "weapon spawner is outside"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nbox 0 0 0 2 2 2\nweapon 1 0 1 rifle\n", "weapon spawner overlaps"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nhealth 1 0 1 big\n", "bad number \"big\""),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nhealth 1 0\n", "health takes 3 numbers"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nhealth 5 -1 5\n", "health pack is outside"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nbox 0 0 0 2 2 2\nhealth 1 1 1\n", "health pack overlaps"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nbarrel 1 0\n", "barrel takes 3 numbers"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nflag 1 0 1\n", "flag takes 3 numbers and a team"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nflag 1 0 1 green\n", "unknown team \"green\""),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nflag 1 0 1 red\nflag 2 0 2 red\n", "more than one red flag"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nflag 11 0 1 blue\n", "flag is outside"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\npoint 1 0\n", "point takes 3 numbers"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nbox 0 0 0 2 2 2\npoint 1 1 1\n", "point overlaps"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nbarrel 11 0 5\n", "barrel is outside"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nvehicle 2 0 2 0 boat\n", "unknown vehicle \"boat\""),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nvehicle 2 0 2\n", "takes 4 numbers"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 5 0\nvehicle 5 0 1 0\n", "edge of the bounds"),
            ("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nspawn 1 0 1 0\nbox 3 0 3 7 2 7\nvehicle 5 0 7.5 0 car\n", "vehicle spawner overlaps"),
        ];
        for (src, want) in cases {
            let e = Map::parse(src).unwrap_err();
            assert!(e.to_string().contains(want), "{src:?}: got {e}");
        }
    }

    #[test]
    fn sweep_stops_at_wall_and_slides_flush() {
        let m = Map::parse(TEST_MAP).unwrap();
        // Walking -X into the cube from x = 3 stops with the player's edge on its face.
        let (p, hit) = m.sweep_axis([3.0, 0.0, 0.0], 0, -5.0, false);
        assert!(hit);
        assert_eq!(p[0], 1.0 + PLAYER_HALF_WIDTH);
        // Flush against the face, sliding along Z isn't blocked.
        let (q, hit) = m.sweep_axis(p, 2, 3.0, false);
        assert!(!hit);
        assert_eq!(q[2], 3.0);
        // And pushing into the face again doesn't move or tunnel.
        let (r, hit) = m.sweep_axis(p, 0, -0.1, false);
        assert!(hit);
        assert_eq!(r[0], p[0]);
    }

    #[test]
    fn lands_on_box_and_walks_off() {
        let m = Map::parse(TEST_MAP).unwrap();
        let (p, hit) = m.sweep_axis([0.0, 3.0, 0.0], 1, -5.0, false);
        assert!(hit);
        assert_eq!(p[1], 2.0);
        assert!(m.on_ground(p, false));
        let (q, _) = m.sweep_axis(p, 0, 1.5, false);
        assert!(!m.on_ground(q, false));
        assert!(m.on_ground([5.0, 0.0, 5.0], false));
    }

    #[test]
    fn raycast_hits_box_then_floor() {
        let m = Map::parse(TEST_MAP).unwrap();
        let t = m.raycast([5.0, 1.0, 0.0], [-1.0, 0.0, 0.0], 100.0);
        assert!((t - 4.0).abs() < 1e-5);
        let t = m.raycast([5.0, 1.0, 5.0], [0.0, -1.0, 0.0], 100.0);
        assert!((t - 1.0).abs() < 1e-5);
        let t = m.raycast([5.0, 1.0, 5.0], [0.0, 0.0, 1.0], 100.0);
        assert_eq!(t, 100.0);
    }

    /// A 2 m cube at the origin turned 45 degrees about Y: a diamond whose
    /// corners point along X and Z, 1.414 m out.
    const DIAMOND_MAP: &str = "\
lansgibbing-map 1
name diamond
bounds -20 -20 20 20
box -1 0 -1 1 2 1 0.785398 0 0
spawn 0 0 5 0
";

    #[test]
    fn parses_rotated_boxes() {
        let m = Map::parse(DIAMOND_MAP).unwrap();
        assert!(m.boxes.is_empty());
        assert_eq!(m.obbs.len(), 1);
        // Turned about one axis, the region has 2 faces besides the world axes.
        assert_eq!(m.obbs[0].shape.slabs.len(), 2);
        // A general rotation needs edge-against-edge faces as well.
        let m = Map::parse(&DIAMOND_MAP.replace("0.785398 0 0", "0.5 0.4 0.3")).unwrap();
        assert!(m.obbs[0].shape.slabs.len() > 3, "{} slabs", m.obbs[0].shape.slabs.len());
        // A colour after the angles leaves the shape alone.
        let m = Map::parse(&DIAMOND_MAP.replace("0.785398 0 0", "0.785398 0 0 colour A0b1C2")).unwrap();
        assert_eq!((m.boxes.len(), m.obbs.len()), (0, 1));
        // No rotation at all is an axis-aligned box.
        let m = Map::parse(&DIAMOND_MAP.replace("0.785398 0 0", "0 -0 0")).unwrap();
        assert_eq!((m.boxes.len(), m.obbs.len()), (1, 0));
    }

    #[test]
    fn spawn_check_uses_the_rotated_shape() {
        // Beside the diamond's flat face: inside its world-space bounds, but
        // clear of the box itself.
        assert!(Map::parse(&DIAMOND_MAP.replace("spawn 0 0 5 0", "spawn 1.3 0 1.3 0")).is_ok());
        let e = Map::parse(&DIAMOND_MAP.replace("spawn 0 0 5 0", "spawn 1.5 0 0 0")).unwrap_err();
        assert!(e.to_string().contains("overlaps a box"), "{e}");
    }

    #[test]
    fn rotated_box_stops_movement_and_shots() {
        let m = Map::parse(DIAMOND_MAP).unwrap();
        // Walking -Z, the player's flat front meets the diamond's corner.
        let (p, hit) = m.sweep_axis([0.0, 0.0, 5.0], 2, -5.0, false);
        assert!(hit);
        assert!((p[2] - (2f32.sqrt() + PLAYER_HALF_WIDTH)).abs() < 1e-4, "{p:?}");
        // Off to the side, the player's corner (x = 0.9) meets the face
        // x + z = 1.414, well past where the world-space bounds would stop.
        let (p, hit) = m.sweep_axis([1.3, 0.0, 5.0], 2, -5.0, false);
        assert!(hit);
        assert!((p[2] - (2f32.sqrt() - 0.5)).abs() < 1e-4, "{p:?}");
        let (_, hit) = m.sweep_axis([1.9, 0.0, 5.0], 2, -10.0, false);
        assert!(!hit);
        // Shots hit the corner, and miss just past it.
        let t = m.raycast([0.0, 1.0, 5.0], [0.0, 0.0, -1.0], 100.0);
        assert!((t - (5.0 - 2f32.sqrt())).abs() < 1e-4, "{t}");
        assert_eq!(m.raycast([1.5, 1.0, 5.0], [0.0, 0.0, -1.0], 100.0), 100.0);
    }

    /// A 0.5 m thick slab tilted 0.3 rad (17 degrees) about X, rising
    /// toward -Z, and a 1 rad (57 degree) one off to the side.
    const SLOPES_MAP: &str = "\
lansgibbing-map 1
name slopes
bounds -20 -20 20 20
box -2 -0.25 -3 2 0.25 3 0 0.3 0
box 8 -0.25 -3 12 0.25 3 0 1 0
spawn 0 0 10 0
";

    #[test]
    fn walkable_slopes_are_ground() {
        let m = Map::parse(SLOPES_MAP).unwrap();
        // Dropped onto the slab at z = -1, the player's uphill edge (z = -1.4)
        // lands on its top face.
        let (p, hit) = m.sweep_axis([0.0, 3.0, -1.0], 1, -5.0, false);
        assert!(hit);
        let want = (0.25 + 0.3f32.sin() * 1.4) / 0.3f32.cos();
        assert!((p[1] - want).abs() < 1e-4, "landed at {p:?}, want y {want}");
        assert!(m.on_ground(p, false));
        assert!(!m.on_ground([p[0], p[1] + 0.01, p[2]], false));
    }

    #[test]
    fn steep_slopes_are_not_ground() {
        let m = Map::parse(SLOPES_MAP).unwrap();
        let (p, hit) = m.sweep_axis([10.0, 5.0, 0.0], 1, -5.0, false);
        assert!(hit && p[1] > 0.5, "{p:?}");
        assert!(!m.on_ground(p, false));
    }

    /// A wedge 4 m wide rising from z = 0 to 2 m high at z = -4, its back a
    /// wall, and an eight-sided pillar 3 m tall off to the side.
    const HULLS_MAP: &str = "\
lansgibbing-map 1
name hulls
bounds -20 -20 20 20
hull -2 0 0  2 0 0  2 0 -4  -2 0 -4  -2 2 -4  2 2 -4 | 0 3 2 1 | 3 4 5 2 | 0 1 5 4 | 0 4 3 | 1 2 5 colour 806040
PILLAR
spawn 0 0 10 0
";

    /// An eight-sided prism `r` m from its axis at (x, z), from y = 0 to `h`.
    pub fn pillar(x: f32, z: f32, r: f32, h: f32) -> String {
        let mut verts = Vec::new();
        for y in [0.0, h] {
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                verts.push(format!("{} {y} {}", x + r * a.cos(), z - r * a.sin()));
            }
        }
        // Counter-clockwise about +Y seen from above is clockwise from below.
        let mut faces = vec![(0..8).rev().map(|k| k.to_string()).collect::<Vec<_>>().join(" ")];
        faces.push((8..16).map(|k| k.to_string()).collect::<Vec<_>>().join(" "));
        for k in 0..8 {
            let j = (k + 1) % 8;
            faces.push(format!("{k} {j} {} {}", j + 8, k + 8));
        }
        format!("hull {} | {}", verts.join("  "), faces.join(" | "))
    }

    fn hulls_map() -> Map {
        Map::parse(&HULLS_MAP.replace("PILLAR", &pillar(8.0, 0.0, 1.0, 3.0))).unwrap()
    }

    #[test]
    fn parses_hulls() {
        let m = hulls_map();
        assert_eq!(m.hulls.len(), 2);
        let wedge = &m.hulls[0];
        assert_eq!((wedge.verts.len(), wedge.faces.len()), (6, 5));
        assert!(!wedge.shape.upright);
        assert_eq!(wedge.top(), 2.0);
        let slope = wedge.planes[2].0;
        assert!((slope[1] - 2.0 / 5f32.sqrt()).abs() < 1e-6 && slope[2] > 0.0, "{slope:?}");
        // Straight sides and a flat top, so stepping up can't get past it.
        assert!(m.hulls[1].shape.upright);
        assert_eq!(m.hulls[1].faces.len(), 10);
    }

    #[test]
    fn decor_does_not_collide() {
        let tet = "4 0 6  6 0 6  4 0 4  4 2 6";
        let faces = "0 2 1 | 0 1 3 | 0 3 2 | 1 2 3";
        // Both over the spawn, which would be rejected if they were solid.
        let source = format!(
            "lansgibbing-map 1\nname x\nbounds 0 0 10 10\nbox 0 0 0 1 1 1\n\
             decor box 4 0 4 6 3 6 0.3 0 0 colour 3366cc\ndecor hull {tet} | {faces}\nspawn 5 0 5 0\n"
        );
        let m = Map::parse(&source).unwrap();
        assert_eq!((m.boxes.len(), m.obbs.len(), m.hulls.len()), (1, 0, 0));
        assert_eq!(m.raycast([5.0, 1.0, 0.0], [0.0, 0.0, 1.0], 10.0), 10.0);
        // Decoration counts toward the limits all the same.
        let many = "decor box 0 0 0 1 1 1\n".repeat(MAX_BOXES);
        let source = format!("lansgibbing-map 1\nname x\nbounds 0 0 10 10\n{many}spawn 5 0 5 0\n");
        assert!(Map::parse(&source).is_ok());
        let source = format!("lansgibbing-map 1\nname x\nbounds 0 0 10 10\nbox 0 0 0 1 1 1\n{many}spawn 5 0 5 0\n");
        assert!(Map::parse(&source).unwrap_err().message.contains("more than"));
    }

    #[test]
    fn sky_and_lights_only_get_checked() {
        let map = |extra: &str| format!("lansgibbing-map 1\nname x\nbounds 0 0 10 10\n{extra}spawn 5 0 5 0\n");
        let m = Map::parse(&map("sky night\nlight 5 3 5 12 colour ffcc88\nlight 1 2 1 4\n")).unwrap();
        assert_eq!(m, Map::parse(&map("")).map(|e| Map { source: m.source.clone(), ..e }).unwrap());
        let cases = [
            ("sky dusk\n", "day or night"),
            ("sky day\nsky night\n", "more than one sky"),
            ("light 5 3 5\n", "takes 4 numbers"),
            ("light 5 3 5 0\n", "light range"),
            ("light 5 3 5 51\n", "light range"),
            ("light 5 3 5 4 colour fc8\n", "RRGGBB"),
        ];
        for (extra, why) in cases {
            let e = Map::parse(&map(extra)).unwrap_err();
            assert!(e.message.contains(why), "{extra:?}: {}", e.message);
        }
        let many = "light 5 3 5 4\n".repeat(MAX_LIGHTS + 1);
        assert!(Map::parse(&map(&many)).unwrap_err().message.contains("more than"));
    }

    #[test]
    fn rejects_bad_hulls() {
        let tet = "0 0 0  1 0 0  0 0 -1  0 1 0";
        let faces = "0 2 1 | 0 1 3 | 0 3 2 | 1 2 3";
        let map = |hull: &str| format!("lansgibbing-map 1\nname x\nbounds -10 -10 10 10\n{hull}\nspawn 5 0 5 0\n");
        assert!(Map::parse(&map(&format!("hull {tet} | {faces}"))).is_ok());
        let cases = [
            (format!("hull {tet} 1 | {faces}"), "3 numbers each"),
            ("hull 0 0 0  1 0 0  0 0 -1 | 0 2 1 | 0 1 2 | 1 2 0 | 2 0 1".to_string(), "4 to 64 vertices"),
            (format!("hull {tet} | 0 2 1 | 0 1 3 | 0 3 2"), "4 to 32 faces"),
            (format!("hull {tet} | {faces} | 0 1"), "fewer than 3"),
            (format!("hull {tet} | 0 2 1 | 0 1 3 | 0 3 2 | 1 2 4"), "past the last vertex"),
            (format!("hull {tet} | 0 2 1 | 0 1 3 | 0 3 2 | 1 2 x"), "bad index"),
            (format!("hull {tet} | 0 2 1 | 0 1 3 | 0 3 2 | 1 2 1"), "repeats"),
            (format!("hull {tet} | 0 1 2 | 0 1 3 | 0 3 2 | 1 2 3"), "wound clockwise"),
            (format!("hull {tet} 0.1 0.1 -0.1 | {faces}"), "vertex 4 isn't in any face"),
            (format!("hull {tet} | {faces} colour 12"), "RRGGBB"),
            ("hull 0 0 0  1 0 0  0 0 -1  0 1 0  0.5 0.5 0.1 | 0 2 1 | 0 1 4 3 | 0 3 2 | 1 2 3".to_string(), "isn't flat"),
            (format!("hull 0 0 0  1 0 0  0 0 -1  0 1 0  0.25 0.25 -0.25 | {faces} | 0 1 4"), "isn't convex"),
            ("hull 0 0 0  1 0 0  0 0 -1  0 1 0  0.5 0 0 | 1 4 0 2 | 0 1 3 | 0 3 2 | 1 2 3".to_string(), "in a line"),
            // The front face cut in two along an edge.
            ("hull 0 0 0  1 0 0  0 0 -1  0 1 0  0.5 0.5 0 | 0 2 1 | 0 1 4 | 0 4 3 | 0 3 2 | 1 2 3 4".to_string(), "same way"),
            (format!("hull {tet} | 0 2 1 | 0 1 3 | 0 3 2 | 1 2 3 | 1 2 3"), "same way"),
        ];
        for (hull, want) in cases {
            let e = Map::parse(&map(&hull)).unwrap_err();
            assert!(e.to_string().contains(want), "{hull:?}: got {e}");
        }
        let many = "lansgibbing-map 1\nname x\nbounds -10 -10 10 10\nspawn 5 0 5 0\n".to_string()
            + &format!("hull {tet} | {faces}\n").repeat(MAX_HULLS + 1);
        assert!(Map::parse(&many).unwrap_err().to_string().contains("more than 512 hulls"));
    }

    #[test]
    fn walks_up_a_wedge_and_stops_at_a_pillar() {
        let m = hulls_map();
        // Dropped onto the slope at z = -2, the player's uphill edge
        // (z = -2.4) lands on it.
        let (p, hit) = m.sweep_axis([0.0, 5.0, -2.0], 1, -10.0, false);
        assert!(hit && (p[1] - 1.2).abs() < 1e-4, "{p:?}");
        assert!(m.on_ground(p, false));
        assert!(!m.player_fits([0.0, 1.0, -2.0], false));
        // Walking -Z from in front of it climbs to the top.
        let mut p = [0.0, 0.0, 2.0];
        for _ in 0..200 {
            p = m.walk_axis(p, 2, -0.05, m.on_ground(p, false), false);
            if let Some(q) = m.snap_down(p, false) {
                p = q;
            }
        }
        assert!((p[1] - 2.0).abs() < 1e-3 && p[2] < -3.0, "{p:?}");
        // Walking +X along the floor into the pillar stops at its corner.
        let (p, hit) = m.sweep_axis([3.0, 0.0, 0.0], 0, 10.0, false);
        assert!(hit);
        assert!((p[0] - (7.0 - PLAYER_HALF_WIDTH)).abs() < 1e-4, "{p:?}");
        assert_eq!(m.walk_axis([3.0, 0.0, 0.0], 0, 10.0, true, false), p);
        assert!(m.solid_at([8.0, 1.0, 0.0]) && !m.solid_at([8.0, 3.1, 0.0]));
    }

    #[test]
    fn rays_hit_hull_faces() {
        let m = hulls_map();
        // Down onto the slope, into the wedge's side, and just over the slope.
        assert!((m.raycast([0.0, 5.0, -2.0], [0.0, -1.0, 0.0], 100.0) - 4.0).abs() < 1e-5);
        assert!((m.raycast([5.0, 0.5, -3.0], [-1.0, 0.0, 0.0], 100.0) - 3.0).abs() < 1e-5);
        assert_eq!(m.raycast([5.0, 1.6, -3.0], [-1.0, 0.0, 0.0], 4.5), 4.5);
        // The pillar has corners at x = 9 and z = 1, and a flat side between.
        assert!((m.raycast([12.0, 1.0, 0.0], [-1.0, 0.0, 0.0], 100.0) - 3.0).abs() < 1e-5);
        assert!((m.raycast([8.0, 1.0, 5.0], [0.0, 0.0, -1.0], 100.0) - 4.0).abs() < 1e-5);
        let (sin, cos) = (std::f32::consts::TAU / 16.0).sin_cos();
        let t = m.raycast([8.0 + 5.0 * cos, 1.0, -5.0 * sin], [-cos, 0.0, sin], 100.0);
        assert!((t - (5.0 - cos)).abs() < 1e-5, "{t}");
    }

    /// A hull made from a rotated box's corners collides like the box, to
    /// within rounding.
    #[test]
    fn box_shaped_hull_matches_the_rotated_box() {
        let src = DIAMOND_MAP.replace("0.785398 0 0", "0.5 0.4 0.3");
        let boxed = Map::parse(&src).unwrap();
        let o = &boxed.obbs[0];
        let corners: Vec<String> = (0..8)
            .map(|k: usize| {
                let mut p = o.centre;
                for (i, &axis) in o.axes.iter().enumerate() {
                    let s = if k >> i & 1 == 0 { -o.half[i] } else { o.half[i] };
                    p = add(p, scale(axis, s));
                }
                format!("{} {} {}", p[0], p[1], p[2])
            })
            .collect();
        let hull = format!("hull {} | 0 4 6 2 | 1 3 7 5 | 0 1 5 4 | 2 6 7 3 | 0 2 3 1 | 4 5 7 6", corners.join("  "));
        let hulled = Map::parse(&src.replace("box -1 0 -1 1 2 1 0.5 0.4 0.3", &hull)).unwrap();
        assert_eq!((hulled.obbs.len(), hulled.hulls.len()), (0, 1));
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rand = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        let close = |a: Vec3, b: Vec3| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3);
        for _ in 0..5000 {
            let pos = [(rand() - 0.5) * 6.0, rand() * 4.0 - 1.0, (rand() - 0.5) * 6.0];
            let pos = [pos[0], pos[1].max(0.0), pos[2]];
            let crouched = rand() < 0.3;
            let axis = (rand() * 3.0) as usize % 3;
            let delta = (rand() - 0.5) * 6.0;
            let what = format!("at {pos:?}, axis {axis}, delta {delta}, crouched {crouched}");
            let (a, b) = (boxed.sweep_axis(pos, axis, delta, crouched), hulled.sweep_axis(pos, axis, delta, crouched));
            assert!(close(a.0, b.0) && a.1 == b.1, "{what}: {a:?} vs {b:?}");
            if axis != 1 {
                let (a, b) = (boxed.walk_axis(pos, axis, delta, true, crouched), hulled.walk_axis(pos, axis, delta, true, crouched));
                assert!(close(a, b), "{what}: {a:?} vs {b:?}");
            }
            let a = (boxed.player_fits(pos, crouched), boxed.solid_at(pos));
            assert_eq!(a, (hulled.player_fits(pos, crouched), hulled.solid_at(pos)), "{what}");
            let dir = [rand() - 0.5, rand() - 0.5, rand() - 0.5];
            let dir = scale(dir, 1.0 / len(dir));
            let (a, b) = (boxed.raycast(pos, dir, 100.0), hulled.raycast(pos, dir, 100.0));
            assert!((a - b).abs() < 1e-3, "{what}, dir {dir:?}: {a} vs {b}");
        }
        // Landed on top, both are on the ground.
        let (a, _) = boxed.sweep_axis([0.0, 5.0, 0.0], 1, -10.0, false);
        let (b, _) = hulled.sweep_axis([0.0, 5.0, 0.0], 1, -10.0, false);
        assert!(close(a, b) && boxed.on_ground(a, false) == hulled.on_ground(b, false), "{a:?} vs {b:?}");
    }

    #[test]
    fn hash_ignores_crlf() {
        assert_eq!(fnv1a("a\r\nb"), fnv1a("a\nb"));
        assert_ne!(fnv1a("a"), fnv1a("b"));
    }

    /// The grid answers exactly as testing every box would: here against a
    /// grid of one cell, which lists every box, at random places on every
    /// map in maps/ and the test maps, most of them on or beside a box.
    #[test]
    fn grid_matches_testing_every_box() {
        let root = env!("CARGO_MANIFEST_DIR");
        let dirs = [format!("{root}/../maps"), format!("{root}/tests/maps")];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rand = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        for entry in dirs.iter().flat_map(|dir| std::fs::read_dir(dir).unwrap()) {
            let m = Map::load(&entry.unwrap().path()).unwrap();
            let whole = Map { grid: Grid::new(&m.boxes, &m.obbs, &m.hulls, 1e9), ..m.clone() };
            assert!(whole.grid.cols <= 1 && whole.grid.rows <= 1);
            let [x0, z0, x1, z1] = m.bounds;
            for _ in 0..20_000 {
                let mut pos = [x0 + rand() * (x1 - x0), rand() * 10.0, z0 + rand() * (z1 - z0)];
                if !whole.grid.items.is_empty() && rand() < 0.7 {
                    // On top of a box, or up against one.
                    let i = (rand() * (m.boxes.len() + m.obbs.len() + m.hulls.len()) as f32) as usize;
                    let (lo, hi) = match (m.boxes.get(i), m.obbs.get(i.wrapping_sub(m.boxes.len()))) {
                        (Some(b), _) => (b.min, b.max),
                        (None, Some(o)) => (sub(o.centre, o.half), add(o.centre, o.half)),
                        _ => {
                            let h = &m.hulls[i - m.boxes.len() - m.obbs.len()];
                            let r = [h.radius; 3];
                            (sub(h.centre, r), add(h.centre, r))
                        }
                    };
                    pos = [lo[0] - 1.0 + rand() * (hi[0] - lo[0] + 2.0), hi[1], lo[2] - 1.0 + rand() * (hi[2] - lo[2] + 2.0)];
                    if rand() < 0.5 {
                        pos[1] = lo[1] + rand() * (hi[1] - lo[1]);
                    }
                }
                let crouched = rand() < 0.3;
                let axis = [0, 1, 2][(rand() * 3.0) as usize % 3];
                let delta = (rand() - 0.5) * if rand() < 0.8 { 0.4 } else { 12.0 };
                let resting = rand() < 0.7;
                let a = (rand() - 0.5) * 6.4;
                let b = (rand() - 0.5) * 3.2;
                let dir = [a.sin() * b.cos(), b.sin(), a.cos() * b.cos()];
                let what = format!("{} at {pos:?}, axis {axis}, delta {delta}, crouched {crouched}, dir {dir:?}", m.name);
                assert_eq!(m.sweep_axis(pos, axis, delta, crouched), whole.sweep_axis(pos, axis, delta, crouched), "{what}");
                assert_eq!(
                    m.walk_axis(pos, axis, delta, resting, crouched),
                    whole.walk_axis(pos, axis, delta, resting, crouched),
                    "{what}"
                );
                assert_eq!(m.on_ground(pos, crouched), whole.on_ground(pos, crouched), "{what}");
                assert_eq!(m.snap_down(pos, crouched), whole.snap_down(pos, crouched), "{what}");
                assert_eq!(m.player_fits(pos, crouched), whole.player_fits(pos, crouched), "{what}");
                assert_eq!(m.solid_at(pos), whole.solid_at(pos), "{what}");
                let eye = add(pos, [0.0, 1.6, 0.0]);
                assert_eq!(m.raycast(eye, dir, 100.0), whole.raycast(eye, dir, 100.0), "{what}");
                let far = [eye[0] - dir[0] * 300.0, eye[1] - dir[1] * 300.0, eye[2] - dir[2] * 300.0];
                assert_eq!(m.raycast(far, dir, 600.0), whole.raycast(far, dir, 600.0), "{what}, from far");
            }
        }
    }
}
