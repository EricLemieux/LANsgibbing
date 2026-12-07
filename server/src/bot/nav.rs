//! Where bots can walk: a grid of spots a player can stand on, over the
//! whole map, joined wherever the movement rules take a player from one spot
//! to another by walking, stepping up, dropping off a ledge, jumping or
//! crouch jumping.
//! Edges are found by running `sim::move_on_foot`, so they follow the game's
//! own collision. Nodes with room round them for a vehicle are marked, so
//! vehicles keep to open ground. Built once per map and shared by every bot
//! on it.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::f32::consts::TAU;

use crate::map::{len, sub, Map, Vec3};
use crate::protocol::{BTN_CROUCH, BTN_JUMP, CROUCH_DROP, MOVE_SPEED, STEP_HEIGHT, TICK_RATE};
use crate::sim::{move_on_foot, OnFoot};

/// Grid spacing (m), so spots reach into any gap a player fits through.
const CELL: f32 = 0.5;
/// Bigger maps get a coarser grid, so building stays quick.
const MAX_CELLS: f32 = 40_000.0;
/// The highest ledge a jump gets onto: a jump peaks at 1.225 m. Crouching
/// in the air pulls the feet up CROUCH_DROP more.
const MAX_CLIMB: f32 = 1.2;
const MAX_CROUCH_CLIMB: f32 = MAX_CLIMB + CROUCH_DROP;
/// Ledges lower than this aren't tried with a crouch jump if a plain one
/// doesn't make it, so building stays quick.
const MIN_CROUCH_CLIMB: f32 = 0.9;
/// A crouch jump crouches from this many inputs (0.1 s) after the jump
/// until it lands, so a bot that's a few ticks late still makes it.
const TUCK_TICKS: u32 = TICK_RATE as u32 / 10;
/// Jumps are tried to spots up to this many cells away on each axis.
const JUMP_CELLS: i32 = 3;
/// A jump costs as much as walking this far, so paths only jump to save
/// a real detour.
const JUMP_COST: f32 = 1.5;
/// The furthest a vehicle's route drops at once (m): more, and it lands
/// hard or rolls over.
const MAX_VEHICLE_DROP: f32 = 1.0;
/// A node has room for a vehicle if there's ground to stand on this far all
/// round it (m), at about its height, or a slope's.
const VEHICLE_ROOM: f32 = 1.5;
/// Inputs one move between spots may take (1.5 s), falls and jumps included.
const MAX_MOVE_TICKS: u32 = 3 * TICK_RATE as u32 / 2;
const STEP: f32 = MOVE_SPEED / TICK_RATE as f32;

pub struct Node {
    pub pos: Vec3,
    /// `Nav::edges[first..end]` leave this node.
    edges: (u32, u32),
    /// Some spawn point leads here, so it's worth going to.
    pub reachable: bool,
    /// There's room round it for a vehicle.
    pub roomy: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Edge {
    pub to: u32,
    /// Only a jump at the start gets there.
    pub jump: bool,
    /// And only by crouching in the air after it, until landing.
    pub crouch: bool,
    cost: f32,
}

pub struct Nav {
    min: [f32; 2],
    cell: f32,
    cols: usize,
    rows: usize,
    /// Cell `c`'s nodes are `nodes[cells[c]..cells[c + 1]]`, lowest first.
    cells: Vec<u32>,
    pub nodes: Vec<Node>,
    edges: Vec<Edge>,
}

impl Nav {
    pub fn build(map: &Map) -> Nav {
        let [x0, z0, x1, z1] = map.bounds;
        let cell = ((x1 - x0) * (z1 - z0) / MAX_CELLS).sqrt().max(CELL);
        let cols = ((x1 - x0) / cell).ceil().max(1.0) as usize;
        let rows = ((z1 - z0) / cell).ceil().max(1.0) as usize;
        let tops = map.boxes.iter().map(|b| b.max[1]).chain(map.obbs.iter().map(|o| o.top()));
        let tops = tops.chain(map.hulls.iter().map(|h| h.top()));
        let top = tops.fold(0.0, f32::max) + 1.0;
        let mut nav = Nav { min: [x0, z0], cell, cols, rows, cells: Vec::new(), nodes: Vec::new(), edges: Vec::new() };
        for r in 0..rows {
            for c in 0..cols {
                nav.cells.push(nav.nodes.len() as u32);
                let x = x0 + (c as f32 + 0.5) * cell;
                let z = z0 + (r as f32 + 0.5) * cell;
                for pos in standing_spots(map, x, z, top) {
                    nav.nodes.push(Node { pos, edges: (0, 0), reachable: false, roomy: false });
                }
            }
        }
        nav.cells.push(nav.nodes.len() as u32);
        for i in 0..nav.nodes.len() {
            let first = nav.edges.len() as u32;
            let out = nav.edges_from(map, i);
            nav.edges.extend(out);
            nav.nodes[i].edges = (first, nav.edges.len() as u32);
        }
        nav.mark_reachable(map);
        nav.mark_roomy();
        nav
    }

    pub fn edges(&self, node: u32) -> &[Edge] {
        let (first, end) = self.nodes[node as usize].edges;
        &self.edges[first as usize..end as usize]
    }

    /// The edge from `a` to `b`, if there is one.
    pub fn edge(&self, a: u32, b: u32) -> Option<Edge> {
        self.edges(a).iter().find(|e| e.to == b).copied()
    }

    pub fn pos(&self, node: u32) -> Vec3 {
        self.nodes[node as usize].pos
    }

    /// The node nearest a player standing (or jumping) at `pos`.
    pub fn nearest(&self, pos: Vec3) -> Option<u32> {
        let (c, r) = self.cell_of(pos);
        let mut best: Option<(f32, u32)> = None;
        for dr in -2..=2 {
            for dc in -2..=2 {
                for i in self.cell_nodes(c + dc, r + dr) {
                    let p = self.nodes[i as usize].pos;
                    // Players in the air are above where they'll land.
                    let rise = p[1] - pos[1];
                    if !(-2.0..=0.6).contains(&rise) {
                        continue;
                    }
                    let d = flat_dist(p, pos) + rise.abs() * 0.5;
                    if best.is_none_or(|(b, _)| d < b) {
                        best = Some((d, i));
                    }
                }
            }
        }
        best.map(|(_, i)| i)
    }

    /// Nodes from `from` to `to`, both included, by A*. None if `to` can't
    /// be reached.
    pub fn path(&self, from: u32, to: u32) -> Option<Vec<u32>> {
        self.search(from, to, true)
    }

    /// As `path`, but never over a jump or off a high ledge, which vehicles
    /// can't or shouldn't do, and only through nodes with room for one
    /// (`to` apart).
    pub fn drive_path(&self, from: u32, to: u32) -> Option<Vec<u32>> {
        self.search(from, to, false)
    }

    fn search(&self, from: u32, to: u32, jumps: bool) -> Option<Vec<u32>> {
        let n = self.nodes.len();
        let goal = self.pos(to);
        let h = |i: u32| len(sub(self.pos(i), goal));
        let mut cost = vec![f32::INFINITY; n];
        let mut came = vec![u32::MAX; n];
        let mut done = vec![false; n];
        let mut open = BinaryHeap::new();
        cost[from as usize] = 0.0;
        // Costs are never negative, so their bits sort like the numbers.
        open.push(Reverse((h(from).to_bits(), from)));
        while let Some(Reverse((_, i))) = open.pop() {
            if i == to {
                let mut path = vec![to];
                while *path.last().unwrap() != from {
                    path.push(came[*path.last().unwrap() as usize]);
                }
                path.reverse();
                return Some(path);
            }
            if std::mem::replace(&mut done[i as usize], true) {
                continue;
            }
            let drivable = |e: &&Edge| {
                let roomy = e.to == to || self.nodes[e.to as usize].roomy;
                !e.jump && roomy && self.pos(e.to)[1] - self.pos(i)[1] > -MAX_VEHICLE_DROP
            };
            for e in self.edges(i).iter().filter(|e| jumps || drivable(e)) {
                let c = cost[i as usize] + e.cost;
                if c < cost[e.to as usize] {
                    cost[e.to as usize] = c;
                    came[e.to as usize] = i;
                    open.push(Reverse(((c + h(e.to)).to_bits(), e.to)));
                }
            }
        }
        None
    }

    /// True if walking straight from `from` to `to` stays on level ground
    /// clear of the map, so a bot can skip the nodes in between.
    pub fn direct(map: &Map, from: Vec3, to: Vec3) -> bool {
        if (from[1] - to[1]).abs() > 1e-3 {
            return false;
        }
        let steps = (flat_dist(from, to) / 0.3).ceil().max(1.0) as usize;
        (1..=steps).all(|k| {
            let t = k as f32 / steps as f32;
            let p = [from[0] + (to[0] - from[0]) * t, to[1], from[2] + (to[2] - from[2]) * t];
            map.player_fits(p, false) && map.on_ground(p, false)
        })
    }

    fn cell_of(&self, pos: Vec3) -> (i32, i32) {
        (((pos[0] - self.min[0]) / self.cell).floor() as i32, ((pos[2] - self.min[1]) / self.cell).floor() as i32)
    }

    fn cell_nodes(&self, c: i32, r: i32) -> std::ops::Range<u32> {
        if c < 0 || r < 0 || c as usize >= self.cols || r as usize >= self.rows {
            return 0..0;
        }
        let i = r as usize * self.cols + c as usize;
        self.cells[i]..self.cells[i + 1]
    }

    /// Moves from node `a`: walks to the spots around it, and jumps up to
    /// spots a little further.
    fn edges_from(&self, map: &Map, a: usize) -> Vec<Edge> {
        let from = self.nodes[a].pos;
        let (c, r) = self.cell_of(from);
        let mut out = Vec::new();
        for dr in -JUMP_CELLS..=JUMP_CELLS {
            for dc in -JUMP_CELLS..=JUMP_CELLS {
                let near = dr.abs() <= 1 && dc.abs() <= 1;
                for b in self.cell_nodes(c + dc, r + dr) {
                    let to = self.nodes[b as usize].pos;
                    let rise = to[1] - from[1];
                    if b as usize == a || rise > MAX_CROUCH_CLIMB {
                        continue;
                    }
                    let cost = len(sub(to, from));
                    let edge = |jump, crouch| {
                        let cost = if jump { cost + JUMP_COST } else { cost };
                        Edge { to: b, jump, crouch, cost }
                    };
                    if near && rise <= MAX_CLIMB && (level_walk(map, from, to) || reach(map, from, to, false, false)) {
                        out.push(edge(false, false));
                    } else if rise > STEP_HEIGHT && rise <= MAX_CLIMB && reach(map, from, to, true, false) {
                        out.push(edge(true, false));
                    } else if rise > MIN_CROUCH_CLIMB && reach(map, from, to, true, true) {
                        out.push(edge(true, true));
                    }
                }
            }
        }
        out
    }

    /// Marks the nodes with room for a vehicle: every cell within
    /// VEHICLE_ROOM has a spot no higher or lower than a slope would put it.
    fn mark_roomy(&mut self) {
        let reach = (VEHICLE_ROOM / self.cell).ceil() as i32;
        for i in 0..self.nodes.len() {
            let p = self.nodes[i].pos;
            let (c, r) = self.cell_of(p);
            let roomy = (-reach..=reach).all(|dr| {
                (-reach..=reach).all(|dc| {
                    let d = ((dr * dr + dc * dc) as f32).sqrt() * self.cell;
                    let near = |j: u32| (self.nodes[j as usize].pos[1] - p[1]).abs() <= 0.3 + 0.5 * d;
                    d > VEHICLE_ROOM + self.cell / 2.0 || self.cell_nodes(c + dc, r + dr).any(near)
                })
            });
            self.nodes[i].roomy = roomy;
        }
    }

    /// Marks every node some spawn point leads to.
    fn mark_reachable(&mut self, map: &Map) {
        let mut queue: VecDeque<u32> = map.spawns.iter().filter_map(|s| self.nearest(s.pos)).collect();
        for &i in &queue {
            self.nodes[i as usize].reachable = true;
        }
        while let Some(i) = queue.pop_front() {
            let (first, end) = self.nodes[i as usize].edges;
            for e in first..end {
                let to = self.edges[e as usize].to;
                if !std::mem::replace(&mut self.nodes[to as usize].reachable, true) {
                    queue.push_back(to);
                }
            }
        }
    }
}

/// Where a player can stand on the vertical line through (x, z): on every
/// surface under it, from the top down, that has room above.
fn standing_spots(map: &Map, x: f32, z: f32, top: f32) -> Vec<Vec3> {
    let mut spots: Vec<Vec3> = Vec::new();
    let mut y = top;
    for _ in 0..64 {
        let surface = y - map.raycast([x, y, z], [0.0, -1.0, 0.0], y + 1.0);
        if let Some(p) = settle(map, [x, surface, z])
            && !spots.iter().any(|s| (s[1] - p[1]).abs() < 0.05)
        {
            spots.push(p);
        }
        if surface <= 1e-3 {
            break;
        }
        // From just inside what we hit, the next cast finds what's below it.
        y = surface - 0.01;
    }
    spots.sort_by(|a, b| a[1].total_cmp(&b[1]));
    spots
}

/// Drops a player onto the surface at `p` from a little above, so on a
/// slope they rest where their box touches it. None if there's no room or
/// it's too steep to stand on.
fn settle(map: &Map, p: Vec3) -> Option<Vec3> {
    let start = [0.5, 0.05].into_iter().map(|up| [p[0], p[1] + up, p[2]]).find(|&s| map.player_fits(s, false))?;
    let (mut pos, _) = map.sweep_axis(start, 1, -(start[1] - p[1] + 0.5), false);
    pos[1] = pos[1].max(0.0);
    (map.on_ground(pos, false) && map.player_fits(pos, false)).then_some(pos)
}

/// Two spots at the same height with flat, clear ground between.
fn level_walk(map: &Map, a: Vec3, b: Vec3) -> bool {
    a[1] == b[1]
        && [0.25, 0.5, 0.75].iter().all(|&t| {
            let p = [a[0] + (b[0] - a[0]) * t, a[1], a[2] + (b[2] - a[2]) * t];
            map.player_fits(p, false) && map.on_ground(p, false)
        })
}

/// Runs the movement rules from `from`, heading for `to` (jumping on the
/// first input if `jump`, and then crouching in the air if `crouch`), and
/// says whether the player comes to rest there, standing.
fn reach(map: &Map, from: Vec3, to: Vec3, jump: bool, crouch: bool) -> bool {
    let mut s = OnFoot { pos: from, vel_y: 0.0, crouched: false };
    let (mut best, mut stalled) = (f32::MAX, 0);
    for tick in 0..MAX_MOVE_TICKS {
        let (dx, dz) = (to[0] - s.pos[0], to[2] - s.pos[2]);
        let d = (dx * dx + dz * dz).sqrt();
        if d < 0.01 && s.vel_y == 0.0 && !s.crouched {
            return (s.pos[1] - to[1]).abs() < 0.1;
        }
        if d < best - 0.01 {
            (best, stalled) = (d, 0);
        } else if s.vel_y == 0.0 {
            stalled += 1;
            if stalled > 3 {
                return false;
            }
        }
        let yaw = if d > 1e-4 { (-dx).atan2(-dz).rem_euclid(TAU) } else { 0.0 };
        let mut buttons = if jump && tick == 0 { BTN_JUMP } else { 0 };
        if crouch && tick >= TUCK_TICKS && s.vel_y != 0.0 {
            buttons |= BTN_CROUCH;
        }
        s = move_on_foot(map, s, yaw, 0.0, (d / STEP).min(1.0), buttons);
    }
    false
}

pub fn flat_dist(a: Vec3, b: Vec3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(name: &str) -> Map {
        Map::load(format!("{}/tests/maps/{name}.map", env!("CARGO_MANIFEST_DIR")).as_ref()).unwrap()
    }

    /// Path from the node nearest `a` to the one nearest `b`.
    fn route(nav: &Nav, a: Vec3, b: Vec3) -> Option<Vec<u32>> {
        nav.path(nav.nearest(a)?, nav.nearest(b)?)
    }

    #[test]
    fn open_floor_is_one_level_everywhere() {
        let map = Map::parse("lansgibbing-map 1\nname open\nbounds -5 -5 5 5\nspawn 0 0 0 0\n").unwrap();
        let nav = Nav::build(&map);
        // 20 by 20 cells, less the ring against the bounds.
        assert_eq!(nav.nodes.len(), 18 * 18);
        assert!(nav.nodes.iter().all(|n| n.pos[1] == 0.0 && n.reachable));
        let path = route(&nav, [-4.0, 0.0, -4.0], [4.0, 0.0, 4.0]).unwrap();
        // Diagonally across: one node per cell.
        assert_eq!(path.len(), 17);
    }

    #[test]
    fn arena_sniper_takes_two_jumps() {
        let map = load("arena");
        let nav = Nav::build(&map);
        let sniper = map.weapons.iter().find(|w| w.pos[1] == 2.0).unwrap().pos;
        let path = route(&nav, map.spawns[0].pos, sniper).expect("no way up to the sniper");
        let end = nav.pos(*path.last().unwrap());
        assert!(flat_dist(end, sniper) < 0.5 && end[1] == 2.0, "{end:?}");
        let jumps = path.windows(2).filter(|w| nav.edge(w[0], w[1]).unwrap().jump).count();
        assert_eq!(jumps, 2);
        // The pillars are too tall to climb.
        let pillar = nav.nearest([10.0, 2.5, 0.0]).unwrap();
        assert_eq!(nav.pos(pillar)[1], 2.5);
        assert!(!nav.nodes[pillar as usize].reachable);
    }

    #[test]
    fn ramps_lead_up_without_jumping() {
        let map = load("ramps");
        let nav = Nav::build(&map);
        // Onto the 2 m block in the middle, up a ramp.
        let path = route(&nav, map.spawns[0].pos, [0.0, 2.0, 0.0]).unwrap();
        assert!(path.windows(2).all(|w| !nav.edge(w[0], w[1]).unwrap().jump));
        // And up the stairs onto the 1.5 m platform to the east.
        let path = route(&nav, map.spawns[0].pos, [17.0, 1.5, 0.0]).unwrap();
        assert!(path.windows(2).all(|w| !nav.edge(w[0], w[1]).unwrap().jump));
        assert_eq!(nav.pos(*path.last().unwrap())[1], 1.5);
    }

    #[test]
    fn direct_lines_stop_at_walls() {
        let map = load("arena");
        assert!(Nav::direct(&map, [-15.0, 0.0, 0.0], [-12.0, 0.0, 0.0]));
        assert!(!Nav::direct(&map, [-15.0, 0.0, 0.0], [-5.0, 0.0, 0.0]), "through a pillar");
        assert!(!Nav::direct(&map, [-15.0, 0.0, 0.0], [-2.0, 1.0, 0.0]), "up onto the block");
    }
}
