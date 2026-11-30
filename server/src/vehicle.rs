//! Vehicle physics. Only the server runs it: clients draw vehicles from
//! snapshots, interpolated like other players, so nothing here is mirrored
//! in GDScript.
//!
//! `Vehicle` is what each kind of vehicle provides, and `Car` is the only
//! kind so far. Everything vehicles have in common (health, who's inside,
//! colour, respawning) belongs to the World in sim.rs.
//!
//! A car is a rigid body. Four suspension rays hold it up and its tyres push
//! it along, and points spread over the surface of its boxes collide with the
//! map, so it can take jumps, roll over and land on its roof.

use crate::map::{add, cross, dot, len, ray_aabb, scale, sub, Aabb, Map, Obb, Vec3};
use crate::protocol::{LocalBox, VehicleKind, GRAVITY, TICK_RATE};

/// A unit quaternion (x, y, z, w).
pub type Quat = [f32; 4];

const DT: f32 = 1.0 / TICK_RATE as f32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    /// Centre of mass.
    pub pos: Vec3,
    pub rot: Quat,
    pub vel: Vec3,
    /// Angular velocity: radians per second about each world axis.
    pub spin: Vec3,
}

impl Body {
    /// At rest with its centre of mass at `pos`, facing `yaw`.
    pub fn at_rest(pos: Vec3, yaw: f32) -> Self {
        Self { pos, rot: yaw_quat(yaw), vel: [0.0; 3], spin: [0.0; 3] }
    }

    /// A point in the vehicle's frame, in world space.
    pub fn to_world(&self, p: Vec3) -> Vec3 {
        add(self.pos, rotate(self.rot, p))
    }

    pub fn speed(&self) -> f32 {
        len(self.vel)
    }
}

/// What the driver asks for, each from -1 to 1: `steer` above 0 turns right
/// and `throttle` above 0 drives forward.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Controls {
    pub steer: f32,
    pub throttle: f32,
}

/// One kind of vehicle's physics. Its shape and health are in its
/// `VehicleStats` (protocol.rs), which clients share.
pub trait Vehicle: Send {
    fn kind(&self) -> VehicleKind;
    fn body(&self) -> &Body;
    /// Puts it at rest at a spawner: `ground` is the point under its centre.
    fn place(&mut self, ground: Vec3, yaw: f32);
    /// Simulates one server tick. `controls` is None while nobody drives.
    /// Returns how fast it hit the map this tick: the hardest contact's speed
    /// along the contact normal, in m/s, or 0 if it hit nothing.
    fn step(&mut self, controls: Option<Controls>, map: &Map) -> f32;
}

pub fn build(kind: VehicleKind) -> Box<dyn Vehicle> {
    match kind {
        VehicleKind::Car => Box::new(Car::new()),
    }
}

/// Distance along a unit ray to the boxes of a vehicle at `pos` turned by
/// `rot`, or None on a miss. Each box is slab-tested in its own frame.
pub fn ray_hit(kind: VehicleKind, pos: Vec3, rot: Quat, origin: Vec3, dir: Vec3) -> Option<f32> {
    let back = conj(rot);
    let (o, d) = (rotate(back, sub(origin, pos)), rotate(back, dir));
    kind.stats()
        .boxes
        .iter()
        .filter_map(|b| {
            let aabb = Aabb { min: sub(b.centre, b.half), max: add(b.centre, b.half) };
            ray_aabb(o, d, &aabb)
        })
        .reduce(f32::min)
}

/// Distance from `p` to the nearest point of a vehicle's boxes, 0 inside.
pub fn distance(kind: VehicleKind, pos: Vec3, rot: Quat, p: Vec3) -> f32 {
    let local = rotate(conj(rot), sub(p, pos));
    kind.stats()
        .boxes
        .iter()
        .map(|b| {
            let d = sub(local, b.centre);
            len([0, 1, 2].map(|i| (d[i].abs() - b.half[i]).max(0.0)))
        })
        .fold(f32::MAX, f32::min)
}

/// The car's physics runs this many steps per server tick. At top speed that
/// moves it about 10 cm a step, well under the thinnest wall's half width,
/// so it can't pass through one.
const SUBSTEPS: u32 = 8;
const MASS: f32 = 1200.0;
/// Where each wheel's suspension meets the body, in the car's frame: front
/// left, front right, back left, back right.
const MOUNTS: [Vec3; 4] = [[-0.85, -0.2, -1.35], [0.85, -0.2, -1.35], [-0.85, -0.2, 1.35], [0.85, -0.2, 1.35]];
/// Suspension length with no weight on it. A quarter of the car's weight
/// squashes it by 0.15 m, which puts the wheels where VehicleStats draws them.
const SUSPENSION: f32 = 0.35;
/// N per metre squashed, and N per m/s squashing.
const SPRING: f32 = 40_000.0;
const DAMPER: f32 = 3500.0;
/// A tyre's pull (forward and sideways together) is at most this times the
/// weight on it. Under the car's tipping point on level ground, so a hard
/// turn slides rather than rolls, but a kerb or a ramp at an angle can still
/// tip it over.
const GRIP: f32 = 0.9;
/// Per wheel, in N. All four drive: about 10 m/s² from a standstill.
const ENGINE: f32 = 3000.0;
/// The engine's pull fades to nothing at these speeds, in m/s.
const TOP_SPEED: f32 = 25.0;
const REVERSE_SPEED: f32 = 10.0;
/// Per wheel, in N, with the throttle against the way the car is rolling.
const BRAKE: f32 = 6000.0;
/// Per wheel, in N, with no throttle: the car coasts to a stop.
const ROLLING: f32 = 500.0;
/// Rolling slower than this, throttle against the roll reverses instead of
/// braking.
const BRAKE_BELOW: f32 = 0.5;
/// With nobody driving, a car coasts like one with no throttle until its
/// wheels roll slower than this, and then its brakes hold it still.
const PARK_BELOW: f32 = 1.0;
/// The front wheels turn at most this far (radians), and that halves at
/// STEER_FADE_SPEED, so fast cars don't spin out on a tap.
const MAX_STEER: f32 = 0.6;
const STEER_FADE_SPEED: f32 = 12.0;
/// How fast the wheels turn toward where the driver steers, in rad/s.
const STEER_RATE: f32 = 3.0;
/// Hitting the map faster than BOUNCE_SPEED bounces back this fraction of
/// the speed. Slower hits, like resting on the floor, don't bounce.
const RESTITUTION: f32 = 0.2;
const BOUNCE_SPEED: f32 = 2.0;
/// Friction between the body and the map, for scraping along walls or
/// sliding on the roof.
const SCRAPE: f32 = 0.5;
/// Passes over the contacts each substep. More share an impact out more
/// evenly between the points that take it.
const SOLVER_PASSES: usize = 4;
/// Fraction of the spin lost per second, so a tumbling car settles.
const SPIN_DAMPING: f32 = 0.6;
/// The most room between the points that collide with the map, in metres.
const SAMPLE_SPACING: f32 = 0.75;

pub struct Car {
    body: Body,
    /// The front wheels' angle, radians, positive to the right.
    steer: f32,
    /// 1 / the moments of inertia about the car's own axes.
    inv_inertia: Vec3,
    /// Points on the surface of the car's boxes, in its frame, that collide
    /// with the map.
    points: Vec<Vec3>,
    /// The farthest a point or a suspension ray reaches from the centre.
    radius: f32,
}

impl Car {
    pub fn new() -> Self {
        let stats = VehicleKind::Car.stats();
        // A solid box the size of the body: I = m/3 (b² + c²) about x, etc.
        let [a, b, c] = stats.boxes[0].half.map(|h| h * h);
        let inv_inertia = [3.0 / (MASS * (b + c)), 3.0 / (MASS * (a + c)), 3.0 / (MASS * (a + b))];
        let points = surface_points(stats.boxes);
        let ray = SUSPENSION + stats.wheel_radius;
        let radius = points
            .iter()
            .map(|&p| len(p))
            .chain(MOUNTS.iter().map(|&m| len(m) + ray))
            .fold(0.0, f32::max);
        Self { body: Body::at_rest([0.0; 3], 0.0), steer: 0.0, inv_inertia, points, radius }
    }

    /// Angular velocity change from an angular impulse (or torque × time),
    /// through the inverse inertia turned into world space.
    fn turn(&self, v: Vec3) -> Vec3 {
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|a| rotate(self.body.rot, a));
        let mut out = [0.0; 3];
        for (axis, inv) in axes.into_iter().zip(self.inv_inertia) {
            out = add(out, scale(axis, dot(v, axis) * inv));
        }
        out
    }

    fn push(&mut self, impulse: Vec3, r: Vec3) {
        self.body.vel = add(self.body.vel, scale(impulse, 1.0 / MASS));
        self.body.spin = add(self.body.spin, self.turn(cross(r, impulse)));
    }

    /// Speed of the car's point at `r` from its centre.
    fn point_vel(&self, r: Vec3) -> Vec3 {
        add(self.body.vel, cross(self.body.spin, r))
    }

    /// Gravity, suspension and tyres for one substep, then moves the car.
    fn drive(&mut self, controls: Option<Controls>, solids: &Solids, h: f32) {
        let b = self.body;
        let up = rotate(b.rot, [0.0, 1.0, 0.0]);
        let fwd = rotate(b.rot, [0.0, 0.0, -1.0]);
        let right = rotate(b.rot, [1.0, 0.0, 0.0]);
        let reach = SUSPENSION + VehicleKind::Car.stats().wheel_radius;
        // Per unit of speed, the force that would stop a wheel's share of the
        // car in one substep.
        let quarter = MASS / 4.0 / h;
        let gravity = [0.0, -GRAVITY, 0.0];
        // A tyre gripping the ground takes out half its slip each substep, so
        // the four together don't overshoot, and all of gravity's pull along
        // the ground, so a car on a slope doesn't creep.
        let hold = |v: f32, dir: Vec3| -(0.5 * v + dot(gravity, dir) * h) * quarter;
        let mut force = scale(gravity, MASS);
        let mut torque = [0.0; 3];
        for (i, &mount) in MOUNTS.iter().enumerate() {
            let m = b.to_world(mount);
            let t = solids.raycast(m, scale(up, -1.0), reach);
            if t >= reach {
                continue;
            }
            let load = (SPRING * (reach - t) - DAMPER * dot(self.point_vel(sub(m, b.pos)), up)).max(0.0);
            let (sin, cos) = if i < 2 { self.steer.sin_cos() } else { (0.0, 1.0) };
            let along = add(scale(fwd, cos), scale(right, sin));
            let side = cross(along, up);
            let r = sub(add(m, scale(up, -t)), b.pos);
            let v = self.point_vel(r);
            let (v_long, v_side) = (dot(v, along), dot(v, side));
            let mut f_long = match controls {
                None if v_long.abs() < PARK_BELOW => hold(v_long, along),
                None => throttle_force(0.0, v_long, quarter),
                Some(c) => throttle_force(c.throttle.clamp(-1.0, 1.0), v_long, quarter),
            };
            let mut f_side = hold(v_side, side);
            let pull = (f_long * f_long + f_side * f_side).sqrt();
            if pull > GRIP * load {
                f_long *= GRIP * load / pull;
                f_side *= GRIP * load / pull;
            }
            let f = add(add(scale(up, load), scale(along, f_long)), scale(side, f_side));
            force = add(force, f);
            torque = add(torque, cross(r, f));
        }
        let turn = self.turn(scale(torque, h));
        let body = &mut self.body;
        body.vel = add(body.vel, scale(force, h / MASS));
        body.spin = scale(add(body.spin, turn), 1.0 - SPIN_DAMPING * h);
        body.pos = add(body.pos, scale(body.vel, h));
        body.rot = integrate(body.rot, body.spin, h);
    }

    /// Stops the car going into the map at each surface point inside a box,
    /// the floor or past the bounds, then pushes it back out. Returns the
    /// fastest contact speed.
    ///
    /// The impulses are worked out over a few passes, each contact keeping a
    /// running total that never pulls, so the car comes out the same however
    /// its points happen to be ordered.
    fn collide(&mut self, solids: &Solids) -> f32 {
        let mut contacts = Vec::new();
        for &p in &self.points {
            solids.contacts(self.body.to_world(p), &mut contacts);
        }
        if contacts.is_empty() {
            return 0.0;
        }
        let mut impact = 0.0f32;
        // Per axis, the farthest any contact wants to move the car each way.
        let (mut most, mut least) = ([0.0f32; 3], [0.0f32; 3]);
        // Per contact: where it is from the centre, the speed it should end
        // with along its normal, and the impulses so far.
        let mut rows: Vec<(Vec3, f32, f32, Vec3)> = Vec::with_capacity(contacts.len());
        for &Contact { point, normal: n, depth } in &contacts {
            for i in 0..3 {
                most[i] = most[i].max(n[i] * depth);
                least[i] = least[i].min(n[i] * depth);
            }
            let r = sub(point, self.body.pos);
            let vn = dot(self.point_vel(r), n);
            impact = impact.max(-vn);
            let target = if -vn > BOUNCE_SPEED { -RESTITUTION * vn } else { 0.0 };
            rows.push((r, target, 0.0, [0.0; 3]));
        }
        for _ in 0..SOLVER_PASSES {
            for (c, (r, target, total, friction)) in contacts.iter().zip(rows.iter_mut()) {
                let (r, n) = (*r, c.normal);
                let vn = dot(self.point_vel(r), n);
                let j = (*total + (*target - vn) / self.inv_mass_at(r, n)).max(0.0);
                self.push(scale(n, j - *total), r);
                *total = j;
                // Friction, up to SCRAPE times the push so far.
                let v = self.point_vel(r);
                let slip = sub(v, scale(n, dot(v, n)));
                let s = len(slip);
                if s < 1e-6 {
                    continue;
                }
                let mut next = sub(*friction, scale(slip, 1.0 / self.inv_mass_at(r, scale(slip, 1.0 / s))));
                let most = SCRAPE * j;
                if len(next) > most {
                    next = scale(next, most / len(next));
                }
                self.push(sub(next, *friction), r);
                *friction = next;
            }
        }
        self.body.pos = add(self.body.pos, add(most, least));
        impact
    }

    /// How much the car's point at `r` gives along `n` per unit impulse.
    fn inv_mass_at(&self, r: Vec3, n: Vec3) -> f32 {
        let rn = cross(r, n);
        1.0 / MASS + dot(rn, self.turn(rn))
    }
}

impl Default for Car {
    fn default() -> Self {
        Self::new()
    }
}

impl Vehicle for Car {
    fn kind(&self) -> VehicleKind {
        VehicleKind::Car
    }

    fn body(&self) -> &Body {
        &self.body
    }

    fn place(&mut self, ground: Vec3, yaw: f32) {
        self.body = Body::at_rest(add(ground, [0.0, VehicleKind::Car.stats().ride_height, 0.0]), yaw);
        self.steer = 0.0;
    }

    fn step(&mut self, controls: Option<Controls>, map: &Map) -> f32 {
        let h = DT / SUBSTEPS as f32;
        let fwd = rotate(self.body.rot, [0.0, 0.0, -1.0]);
        let fade = 1.0 + dot(self.body.vel, fwd).abs() / STEER_FADE_SPEED;
        let target = controls.map_or(0.0, |c| c.steer.clamp(-1.0, 1.0)) * MAX_STEER / fade;
        let solids = Solids::near(map, self.body.pos, self.radius + self.body.speed() * DT + 0.5);
        let mut impact = 0.0f32;
        for _ in 0..SUBSTEPS {
            self.steer += (target - self.steer).clamp(-STEER_RATE * h, STEER_RATE * h);
            self.drive(controls, &solids, h);
            impact = impact.max(self.collide(&solids));
        }
        impact
    }
}

/// One wheel's push along the ground from the throttle, given how fast its
/// tyre rolls forward and the force that would stop it in one substep.
fn throttle_force(throttle: f32, v_long: f32, stop: f32) -> f32 {
    if throttle == 0.0 {
        return (-v_long * stop).clamp(-ROLLING, ROLLING);
    }
    if throttle * v_long < 0.0 && v_long.abs() > BRAKE_BELOW {
        let most = BRAKE * throttle.abs();
        return (-v_long * stop).clamp(-most, most);
    }
    let fade = if throttle > 0.0 { 1.0 - v_long / TOP_SPEED } else { 1.0 + v_long / REVERSE_SPEED };
    ENGINE * throttle * fade.clamp(0.0, 1.0)
}

/// Points spread over the surface of each box, no more than SAMPLE_SPACING
/// apart along an edge.
fn surface_points(boxes: &[LocalBox]) -> Vec<Vec3> {
    let mut points = Vec::new();
    for b in boxes {
        let n = b.half.map(|h| (2.0 * h / SAMPLE_SPACING).ceil().max(1.0) as usize + 1);
        let at = |axis: usize, i: usize| b.centre[axis] - b.half[axis] + 2.0 * b.half[axis] * i as f32 / (n[axis] - 1) as f32;
        for i in 0..n[0] {
            for j in 0..n[1] {
                for k in 0..n[2] {
                    let edge = [i, j, k].iter().zip(n).any(|(&x, n)| x == 0 || x == n - 1);
                    if edge {
                        points.push([at(0, i), at(1, j), at(2, k)]);
                    }
                }
            }
        }
    }
    points
}

/// A point of a vehicle that's gone `depth` into the map, and the way out.
#[derive(Debug, Clone, Copy)]
struct Contact {
    point: Vec3,
    normal: Vec3,
    depth: f32,
}

/// The map's boxes near a vehicle, gathered once a tick so its substeps
/// don't test the whole map.
struct Solids<'a> {
    bounds: [f32; 4],
    boxes: Vec<&'a Aabb>,
    obbs: Vec<&'a Obb>,
}

impl<'a> Solids<'a> {
    fn near(map: &'a Map, centre: Vec3, radius: f32) -> Self {
        let boxes = map
            .boxes
            .iter()
            .filter(|b| (0..3).all(|i| b.min[i] < centre[i] + radius && b.max[i] > centre[i] - radius))
            .collect();
        let obbs = map.obbs.iter().filter(|o| len(sub(o.centre, centre)) < radius + len(o.half)).collect();
        Self { bounds: map.bounds, boxes, obbs }
    }

    /// Distance along a unit ray to the floor or a box, capped at `max_t`.
    fn raycast(&self, origin: Vec3, dir: Vec3, max_t: f32) -> f32 {
        let mut best = max_t;
        if dir[1] < 0.0 {
            best = best.min(-origin[1] / dir[1]);
        }
        for b in &self.boxes {
            if let Some(t) = ray_aabb(origin, dir, b) {
                best = best.min(t);
            }
        }
        for o in &self.obbs {
            if let Some(t) = o.ray(origin, dir) {
                best = best.min(t);
            }
        }
        best.max(0.0)
    }

    /// Adds a contact for each solid `p` is inside: the floor, the walls the
    /// bounds make, and boxes. A box pushes out through its nearest face.
    fn contacts(&self, p: Vec3, out: &mut Vec<Contact>) {
        let mut add_contact = |normal: Vec3, depth: f32| out.push(Contact { point: p, normal, depth });
        if p[1] < 0.0 {
            add_contact([0.0, 1.0, 0.0], -p[1]);
        }
        let [x0, z0, x1, z1] = self.bounds;
        for (axis, lo, hi) in [(0, x0, x1), (2, z0, z1)] {
            let mut n = [0.0; 3];
            if p[axis] < lo {
                n[axis] = 1.0;
                add_contact(n, lo - p[axis]);
            } else if p[axis] > hi {
                n[axis] = -1.0;
                add_contact(n, p[axis] - hi);
            }
        }
        for b in &self.boxes {
            if !(0..3).all(|i| p[i] > b.min[i] && p[i] < b.max[i]) {
                continue;
            }
            let (mut normal, mut depth) = ([0.0; 3], f32::MAX);
            for i in 0..3 {
                for (d, s) in [(p[i] - b.min[i], -1.0), (b.max[i] - p[i], 1.0)] {
                    if d < depth {
                        depth = d;
                        normal = [0.0; 3];
                        normal[i] = s;
                    }
                }
            }
            add_contact(normal, depth);
        }
        for o in &self.obbs {
            let d = sub(p, o.centre);
            let local = o.axes.map(|a| dot(d, a));
            if !(0..3).all(|i| local[i].abs() < o.half[i]) {
                continue;
            }
            let i = (0..3).min_by(|&i, &j| (o.half[i] - local[i].abs()).total_cmp(&(o.half[j] - local[j].abs()))).unwrap();
            add_contact(scale(o.axes[i], local[i].signum()), o.half[i] - local[i].abs());
        }
    }
}

/// Turns `v` by the unit quaternion `q`.
pub fn rotate(q: Quat, v: Vec3) -> Vec3 {
    let u = [q[0], q[1], q[2]];
    let t = scale(cross(u, v), 2.0);
    add(add(v, scale(t, q[3])), cross(u, t))
}

fn conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

/// A turn of `yaw` radians about +Y, as for players: 0 faces -Z.
pub fn yaw_quat(yaw: f32) -> Quat {
    let (s, c) = (yaw / 2.0).sin_cos();
    [0.0, s, 0.0, c]
}

fn mul(a: Quat, b: Quat) -> Quat {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

fn normalize(q: Quat) -> Quat {
    let l = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    q.map(|c| c / l)
}

/// `q` turned by angular velocity `w` for `h` seconds.
fn integrate(q: Quat, w: Vec3, h: f32) -> Quat {
    let dq = mul([w[0], w[1], w[2], 0.0], q);
    normalize([0, 1, 2, 3].map(|i| q[i] + 0.5 * h * dq[i]))
}

/// Spherical interpolation from `a` to `b`, the short way round, as Godot's
/// Quaternion.slerp does.
pub fn slerp(a: Quat, mut b: Quat, t: f32) -> Quat {
    let mut cos = (0..4).map(|i| a[i] * b[i]).sum::<f32>();
    if cos < 0.0 {
        b = b.map(|c| -c);
        cos = -cos;
    }
    if cos > 0.9995 {
        return normalize([0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * t));
    }
    let angle = cos.acos();
    let (wa, wb) = (((1.0 - t) * angle).sin() / angle.sin(), (t * angle).sin() / angle.sin());
    [0, 1, 2, 3].map(|i| a[i] * wa + b[i] * wb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    /// A big empty floor.
    const FLAT: &str = "\
lansgibbing-map 1
name flat
bounds -200 -200 200 200
spawn 0 0 0 0
";

    fn map(src: &str) -> Map {
        Map::parse(src).unwrap()
    }

    fn car_at(ground: Vec3, yaw: f32) -> Car {
        let mut car = Car::new();
        car.place(ground, yaw);
        car
    }

    fn run(car: &mut Car, map: &Map, controls: Option<Controls>, ticks: u32) -> f32 {
        (0..ticks).map(|_| car.step(controls, map)).fold(0.0, f32::max)
    }

    fn up(car: &Car) -> Vec3 {
        rotate(car.body.rot, [0.0, 1.0, 0.0])
    }

    fn throttle(throttle: f32) -> Option<Controls> {
        Some(Controls { steer: 0.0, throttle })
    }

    #[test]
    fn quaternions_turn_like_yaw() {
        let f = rotate(yaw_quat(FRAC_PI_2), [0.0, 0.0, -1.0]);
        assert!(len(sub(f, [-1.0, 0.0, 0.0])) < 1e-6, "{f:?}");
        let half = slerp(yaw_quat(0.0), yaw_quat(1.0), 0.5);
        assert!((0..4).all(|i| (half[i] - yaw_quat(0.5)[i]).abs() < 1e-5), "{half:?}");
    }

    #[test]
    fn settles_on_its_wheels_at_ride_height() {
        let m = map(FLAT);
        let mut car = car_at([0.0; 3], 0.0);
        let impact = run(&mut car, &m, None, 60);
        let b = car.body;
        assert!((b.pos[1] - 0.75).abs() < 0.02, "{:?}", b.pos);
        assert!(b.speed() < 0.01 && len(b.spin) < 0.01, "{b:?}");
        assert!(up(&car)[1] > 0.999);
        assert!(impact < 1.0, "the body touched down at {impact} m/s");
    }

    #[test]
    fn drives_forward_and_tops_out() {
        let m = map(FLAT);
        let mut car = car_at([0.0, 0.0, 150.0], 0.0);
        run(&mut car, &m, throttle(1.0), 90);
        let b = car.body;
        // From rest, three seconds of throttle goes about 31 m at 17.5 m/s.
        assert!(b.pos[2] < 150.0 - 25.0 && b.pos[0].abs() < 0.01, "{:?}", b.pos);
        assert!((15.0..20.0).contains(&b.speed()), "{} m/s", b.speed());
        run(&mut car, &m, throttle(1.0), 240);
        assert!((23.0..=TOP_SPEED).contains(&car.body.speed()), "{} m/s", car.body.speed());
    }

    #[test]
    fn brakes_then_reverses() {
        let m = map(FLAT);
        let mut car = car_at([0.0; 3], 0.0);
        run(&mut car, &m, throttle(1.0), 60);
        let fast = car.body.speed();
        run(&mut car, &m, throttle(-1.0), 40);
        let fwd = rotate(car.body.rot, [0.0, 0.0, -1.0]);
        assert!(dot(car.body.vel, fwd) < 0.0, "still rolling forward after braking from {fast} m/s");
        run(&mut car, &m, throttle(-1.0), 150);
        let speed = car.body.speed();
        assert!((8.0..=REVERSE_SPEED).contains(&speed), "{speed} m/s in reverse");
    }

    #[test]
    fn coasts_to_a_stop() {
        let m = map(FLAT);
        let mut car = car_at([0.0; 3], 0.0);
        run(&mut car, &m, throttle(1.0), 30);
        run(&mut car, &m, throttle(0.0), 30 * 8);
        assert!(car.body.speed() < 0.05, "{} m/s", car.body.speed());
    }

    #[test]
    fn steering_right_turns_right() {
        let m = map(FLAT);
        let mut car = car_at([0.0; 3], 0.0);
        run(&mut car, &m, throttle(1.0), 30);
        run(&mut car, &m, Some(Controls { steer: 1.0, throttle: 0.5 }), 30);
        let fwd = rotate(car.body.rot, [0.0, 0.0, -1.0]);
        // Facing -Z, right is +X.
        assert!(fwd[0] > 0.5 && car.body.pos[0] > 1.0, "facing {fwd:?} at {:?}", car.body.pos);
        assert!(up(&car)[1] > 0.95, "rolled over turning");
    }

    #[test]
    fn falls_and_lands_on_its_wheels() {
        let m = map(FLAT);
        let mut car = car_at([0.0, 4.0, 0.0], 0.3);
        run(&mut car, &m, None, 90);
        assert!((car.body.pos[1] - 0.75).abs() < 0.03 && up(&car)[1] > 0.99, "{:?}", car.body);
    }

    #[test]
    fn upside_down_it_rests_on_its_roof() {
        let m = map(FLAT);
        let mut car = car_at([0.0, 2.0, 0.0], 0.0);
        car.body.rot = mul([0.0, 0.0, 1.0, 0.0], car.body.rot);
        run(&mut car, &m, throttle(1.0), 120);
        // The cabin's roof is 1 m above the centre.
        assert!(up(&car)[1] < -0.95, "turned back over: {:?}", up(&car));
        assert!((car.body.pos[1] - 1.0).abs() < 0.03 && car.body.speed() < 0.05, "{:?}", car.body);
    }

    /// A 3 m wall across the car's path at z -20..-19.5, and an 18 degree
    /// ramp at x = 40 up to the edge of a 2 m drop.
    const WALLS: &str = "\
lansgibbing-map 1
name walls
bounds -100 -100 100 100
box -10 0 -20 10 3 -19.5
box 38 0.6103 -6.2255 42 1.0103 0.099 0 0.32175 0
box 38 0 -10 42 2 -6
spawn 0 0 50 0
";

    #[test]
    fn hitting_a_wall_fast_is_a_crash() {
        let m = map(WALLS);
        let mut car = car_at([0.0, 0.0, 30.0], 0.0);
        let impact = run(&mut car, &m, throttle(1.0), 150);
        assert!(impact > 15.0, "hit at {impact} m/s");
        // It stops at the wall rather than going through.
        assert!(car.body.pos[2] > -19.5 + 1.9, "{:?}", car.body.pos);
        assert!(car.body.speed() < 5.0, "{} m/s", car.body.speed());

        // Rolling into it slowly isn't.
        let mut car = car_at([0.0, 0.0, -14.0], 0.0);
        let impact = run(&mut car, &m, throttle(0.2), 60);
        assert!(impact < 5.0, "hit at {impact} m/s");
    }

    #[test]
    fn jumps_off_a_ramp_and_lands() {
        let m = map(WALLS);
        let mut car = car_at([40.0, 0.0, 30.0], 0.0);
        let mut airborne = 0;
        let mut highest = 0.0f32;
        let solids = Solids::near(&m, car.body.pos, 1000.0);
        for _ in 0..150 {
            car.step(throttle(1.0), &m);
            highest = highest.max(car.body.pos[1]);
            let down = scale(up(&car), -1.0);
            let touching = MOUNTS.iter().any(|&w| solids.raycast(car.body.to_world(w), down, 0.7) < 0.7);
            if !touching {
                airborne += 1;
            }
        }
        // Off the end of the platform at z = -10, it flies for a while.
        assert!(airborne > 10 && highest > 2.5, "{airborne} ticks in the air, {highest} m up");
        assert!(car.body.pos[2] < -15.0 && car.body.pos[1] > 0.4, "{:?}", car.body.pos);
    }

    #[test]
    fn one_side_up_a_ramp_rolls_it_over() {
        // Only the left wheels go up the ramp, at about 15 m/s.
        let m = map(WALLS);
        let mut car = car_at([42.3, 0.0, 42.0], 0.0);
        run(&mut car, &m, throttle(1.0), 180);
        assert!(up(&car)[1] < -0.99, "still upright: {:?}", up(&car));
        assert!((car.body.pos[1] - 1.0).abs() < 0.03, "{:?}", car.body.pos);
    }

    #[test]
    fn parked_cars_stay_put_on_a_ramp() {
        let m = map(WALLS);
        let mut car = car_at([40.0, 1.7, -3.0], 0.0);
        run(&mut car, &m, None, 60);
        let parked = car.body.pos;
        run(&mut car, &m, None, 60);
        assert!(len(sub(car.body.pos, parked)) < 0.02, "rolled from {parked:?} to {:?}", car.body.pos);
    }

    #[test]
    fn shapes_for_shots_and_reach() {
        let rot = yaw_quat(PI / 2.0);
        let pos = [0.0, 0.75, 0.0];
        // Turned a quarter, the car's 2.1 m half length lies along X.
        let t = ray_hit(VehicleKind::Car, pos, rot, [10.0, 0.75, 0.0], [-1.0, 0.0, 0.0]).unwrap();
        assert!((t - 7.9).abs() < 1e-4, "{t}");
        assert_eq!(ray_hit(VehicleKind::Car, pos, rot, [10.0, 0.75, 1.1], [-1.0, 0.0, 0.0]), None);
        assert!((distance(VehicleKind::Car, pos, rot, [0.0, 0.75, 2.5]) - 1.5).abs() < 1e-4);
        assert_eq!(distance(VehicleKind::Car, pos, rot, pos), 0.0);
    }
}
