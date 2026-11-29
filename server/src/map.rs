//! Map data: axis-aligned boxes, play-area bounds and spawn points, parsed
//! from the text format in PROTOCOL.md. The client parses the same text, so
//! collision code here and in client/net/map.gd must agree.

use crate::protocol::{PLAYER_HEIGHT, PLAYER_HALF_WIDTH};

pub type Vec3 = [f32; 3];

pub const MAX_MAP_BYTES: usize = 64 * 1024;
pub const MAX_BOXES: usize = 2048;
pub const MAX_SPAWNS: usize = 64;
const MAGIC: &str = "lan-fps-map 1";
/// Slack for touching surfaces, so landing exactly on a box top or sliding
/// along a wall never counts as overlapping it.
pub const COLLISION_EPS: f32 = 1e-4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spawn {
    pub pos: Vec3,
    pub yaw: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Map {
    pub name: String,
    /// The file's text, sent to clients as-is in `MapData`.
    pub source: String,
    /// Play area on X and Z: [min_x, min_z, max_x, max_z]. The floor is y = 0.
    pub bounds: [f32; 4],
    pub boxes: Vec<Aabb>,
    pub spawns: Vec<Spawn>,
}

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
        let mut spawns = Vec::new();
        for (n, line) in lines.filter(|(_, l)| !l.is_empty()) {
            let mut words = line.split_whitespace();
            let keyword = words.next().unwrap();
            let rest: Vec<&str> = words.collect();
            let nums = || -> Result<Vec<f32>, MapError> {
                rest.iter()
                    .map(|w| w.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(|| err(n, format!("bad number {w:?}"))))
                    .collect()
            };
            let expect = |v: Vec<f32>, count: usize| {
                if v.len() == count { Ok(v) } else { Err(err(n, format!("{keyword} takes {count} numbers, got {}", v.len()))) }
            };
            match keyword {
                "name" => {
                    let [word] = rest[..] else { return Err(err(n, "name takes one word".into())) };
                    if word.len() > 32 || !word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                        return Err(err(n, "name must be 1-32 of [A-Za-z0-9_-]".into()));
                    }
                    name = Some(word.to_string());
                }
                "bounds" => {
                    let v = expect(nums()?, 4)?;
                    if v[0] >= v[2] || v[1] >= v[3] {
                        return Err(err(n, "bounds min must be below max".into()));
                    }
                    bounds = Some([v[0], v[1], v[2], v[3]]);
                }
                "box" => {
                    let v = expect(nums()?, 6)?;
                    let b = Aabb { min: [v[0], v[1], v[2]], max: [v[3], v[4], v[5]] };
                    if (0..3).any(|a| b.min[a] >= b.max[a]) {
                        return Err(err(n, "box min must be below max on every axis".into()));
                    }
                    if boxes.len() == MAX_BOXES {
                        return Err(err(n, format!("more than {MAX_BOXES} boxes")));
                    }
                    boxes.push(b);
                }
                "spawn" => {
                    let v = expect(nums()?, 4)?;
                    if spawns.len() == MAX_SPAWNS {
                        return Err(err(n, format!("more than {MAX_SPAWNS} spawns")));
                    }
                    spawns.push((n, Spawn { pos: [v[0], v[1], v[2]], yaw: v[3] }));
                }
                other => return Err(err(n, format!("unknown keyword {other:?}"))),
            }
        }

        let name = name.ok_or_else(|| err(0, "missing name".into()))?;
        let bounds = bounds.ok_or_else(|| err(0, "missing bounds".into()))?;
        if spawns.is_empty() {
            return Err(err(0, "no spawn points".into()));
        }
        let map = Map { name, source: source.to_string(), bounds, boxes, spawns: Vec::new() };
        for (n, s) in &spawns {
            if s.pos[1] < 0.0 || map.clamp_to_bounds(s.pos) != s.pos {
                return Err(err(*n, "spawn is outside the bounds".into()));
            }
            if map.boxes.iter().any(|b| overlaps(&player_box(s.pos), b)) {
                return Err(err(*n, "spawn overlaps a box".into()));
            }
        }
        Ok(Map { spawns: spawns.into_iter().map(|(_, s)| s).collect(), ..map })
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
    pub fn sweep_axis(&self, pos: Vec3, axis: usize, delta: f32) -> (Vec3, bool) {
        let me = player_box(pos);
        let (lo, hi) = (player_extent_neg(axis), player_extent_pos(axis));
        let mut target = pos[axis] + delta;
        let mut blocked = false;
        for b in &self.boxes {
            if !overlaps_except(&me, b, axis) {
                continue;
            }
            if delta > 0.0 && me.max[axis] <= b.min[axis] + COLLISION_EPS {
                let limit = b.min[axis] - hi;
                if limit < target {
                    target = limit;
                    blocked = true;
                }
            } else if delta < 0.0 && me.min[axis] >= b.max[axis] - COLLISION_EPS {
                let limit = b.max[axis] + lo;
                if limit > target {
                    target = limit;
                    blocked = true;
                }
            }
        }
        let mut out = pos;
        out[axis] = target;
        (out, blocked)
    }

    /// True if the player is standing on the floor or on top of a box.
    pub fn on_ground(&self, pos: Vec3) -> bool {
        if pos[1] <= COLLISION_EPS {
            return true;
        }
        let me = player_box(pos);
        self.boxes.iter().any(|b| (me.min[1] - b.max[1]).abs() <= COLLISION_EPS && overlaps_except(&me, b, 1))
    }

    /// Distance along a unit ray to the first box or the floor, capped at
    /// `max_t`.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_t: f32) -> f32 {
        let mut best = max_t;
        if dir[1] < 0.0 {
            best = best.min(-origin[1] / dir[1]);
        }
        for b in &self.boxes {
            if let Some(t) = ray_aabb(origin, dir, b) {
                best = best.min(t);
            }
        }
        best.max(0.0)
    }
}

/// The player's collision box for movement. Hitboxes are separate (sim.rs).
pub fn player_box(pos: Vec3) -> Aabb {
    let r = PLAYER_HALF_WIDTH;
    Aabb { min: [pos[0] - r, pos[1], pos[2] - r], max: [pos[0] + r, pos[1] + PLAYER_HEIGHT, pos[2] + r] }
}

fn player_extent_neg(axis: usize) -> f32 {
    if axis == 1 { 0.0 } else { PLAYER_HALF_WIDTH }
}

fn player_extent_pos(axis: usize) -> f32 {
    if axis == 1 { PLAYER_HEIGHT } else { PLAYER_HALF_WIDTH }
}

/// Strict overlap, ignoring contact within COLLISION_EPS.
fn overlaps(a: &Aabb, b: &Aabb) -> bool {
    (0..3).all(|i| a.min[i] < b.max[i] - COLLISION_EPS && a.max[i] > b.min[i] + COLLISION_EPS)
}

/// Overlap on the two axes other than `skip`.
fn overlaps_except(a: &Aabb, b: &Aabb, skip: usize) -> bool {
    (0..3).filter(|&i| i != skip).all(|i| a.min[i] < b.max[i] - COLLISION_EPS && a.max[i] > b.min[i] + COLLISION_EPS)
}

/// Slab test. Returns the entry distance, or None if the ray misses or
/// starts inside the box.
pub(crate) fn ray_aabb(origin: Vec3, dir: Vec3, b: &Aabb) -> Option<f32> {
    let mut t0 = f32::NEG_INFINITY;
    let mut t1 = f32::INFINITY;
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
        t0 = t0.max(a);
        t1 = t1.min(c);
    }
    (t0 <= t1 && t0 >= 0.0).then_some(t0)
}

/// FNV-1a over the text with `\r` removed, so CRLF checkouts hash the same.
/// Clients compare it against their own parse to catch transfer bugs.
pub fn fnv1a(text: &str) -> u32 {
    text.bytes().filter(|&b| b != b'\r').fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Open 40 x 40 m floor with one 2 m cube at the origin and spawns on
    /// either side of it.
    pub const TEST_MAP: &str = "\
lan-fps-map 1
name test
bounds -20 -20 20 20
box -1 0 -1 1 2 1   # cube
spawn 10 0 0 1.5708
spawn -10 0 0 -1.5708
";

    #[test]
    fn parses_test_map() {
        let m = Map::parse(TEST_MAP).unwrap();
        assert_eq!(m.name, "test");
        assert_eq!(m.boxes, vec![Aabb { min: [-1.0, 0.0, -1.0], max: [1.0, 2.0, 1.0] }]);
        assert_eq!(m.spawns.len(), 2);
    }

    #[test]
    fn rejects_bad_maps() {
        let cases = [
            ("name x\n", "first line"),
            ("lan-fps-map 1\nbounds 0 0 1 1\nspawn 0.5 0 0.5 0\n", "missing name"),
            ("lan-fps-map 1\nname x\nbounds 0 0 10 10\n", "no spawn"),
            ("lan-fps-map 1\nname x\nbounds 0 0 10 10\nbox 0 0 0 1 1\nspawn 5 0 5 0\n", "takes 6"),
            ("lan-fps-map 1\nname x\nbounds 0 0 10 10\nbox 2 0 0 1 1 1\nspawn 5 0 5 0\n", "below max"),
            ("lan-fps-map 1\nname x\nbounds 0 0 10 10\nbox 4 0 4 6 1 6\nspawn 5 0 5 0\n", "overlaps a box"),
            ("lan-fps-map 1\nname x\nbounds 0 0 10 10\nspawn 20 0 5 0\n", "outside"),
            ("lan-fps-map 1\nname x\nbounds 0 0 10 10\nspawn 5 0 nan 0\n", "bad number"),
            ("lan-fps-map 1\nname x\nbounds 0 0 10 10\nwall 1\n", "unknown keyword"),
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
        let (p, hit) = m.sweep_axis([3.0, 0.0, 0.0], 0, -5.0);
        assert!(hit);
        assert_eq!(p[0], 1.0 + PLAYER_HALF_WIDTH);
        // Flush against the face, sliding along Z isn't blocked.
        let (q, hit) = m.sweep_axis(p, 2, 3.0);
        assert!(!hit);
        assert_eq!(q[2], 3.0);
        // And pushing into the face again doesn't move or tunnel.
        let (r, hit) = m.sweep_axis(p, 0, -0.1);
        assert!(hit);
        assert_eq!(r[0], p[0]);
    }

    #[test]
    fn lands_on_box_and_walks_off() {
        let m = Map::parse(TEST_MAP).unwrap();
        let (p, hit) = m.sweep_axis([0.0, 3.0, 0.0], 1, -5.0);
        assert!(hit);
        assert_eq!(p[1], 2.0);
        assert!(m.on_ground(p));
        let (q, _) = m.sweep_axis(p, 0, 1.5);
        assert!(!m.on_ground(q));
        assert!(m.on_ground([5.0, 0.0, 5.0]));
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

    #[test]
    fn hash_ignores_crlf() {
        assert_eq!(fnv1a("a\r\nb"), fnv1a("a\nb"));
        assert_ne!(fnv1a("a"), fnv1a("b"));
    }
}
