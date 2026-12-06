//! Vehicle physics. Only the server runs it: clients draw vehicles from
//! snapshots, interpolated like other players, so nothing here is mirrored
//! in GDScript.
//!
//! `Vehicle` is what each kind of vehicle provides: `Car`, `Tank` and
//! `Plane`. Everything vehicles have in common (health, who's inside,
//! colour, guns, respawning) belongs to the World in sim.rs.
//!
//! Every kind is a rigid body on wheels (a `Rig`). Suspension rays hold it
//! up and its tyres push it along, and points spread over the surface of its
//! boxes collide with the map, so it can take jumps, roll over and land on
//! its roof. A car steers its front wheels. A tank's tracks turn it on the
//! spot, and its turret follows where the driver looks. A plane's wheels
//! only roll: a propeller pulls it, its wings lift it, and it turns its
//! nose toward where the pilot looks.

use crate::map::{add, cross, dot, len, ray_aabb, scale, sub, Aabb, Hull, Map, Obb, Vec3};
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

/// What the driver asks for. `steer` and `throttle` run from -1 to 1:
/// `steer` above 0 turns right and `throttle` above 0 drives forward. `aim`
/// is the unit vector the driver looks along, which turns a tank's turret
/// and a plane's nose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Controls {
    pub steer: f32,
    pub throttle: f32,
    pub aim: Vec3,
}

impl Default for Controls {
    fn default() -> Self {
        Self { steer: 0.0, throttle: 0.0, aim: [0.0, 0.0, -1.0] }
    }
}

/// One kind of vehicle's physics. Its shape, health and gun are in its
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
    /// Its turret's yaw and pitch in its own frame (see `VehicleState::aim`),
    /// or 0 for both without one.
    fn aim(&self) -> [f32; 2] {
        [0.0; 2]
    }
}

pub fn build(kind: VehicleKind) -> Box<dyn Vehicle> {
    match kind {
        VehicleKind::Car => Box::new(Car::new()),
        VehicleKind::Tank => Box::new(Tank::new()),
        VehicleKind::Plane => Box::new(Plane::new()),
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

/// Where each of a vehicle's guns fires from, in world space, and the unit
/// vector it fires along, with its turret (if it has one) at `aim`. Empty
/// for vehicles without a gun.
pub fn muzzles(kind: VehicleKind, body: &Body, aim: [f32; 2]) -> Vec<(Vec3, Vec3)> {
    let Some(gun) = &kind.stats().gun else { return Vec::new() };
    let (pivot, turn) = match &gun.turret {
        Some(t) => (t.pivot, turret_quat(aim)),
        None => ([0.0; 3], [0.0, 0.0, 0.0, 1.0]),
    };
    let dir = rotate(body.rot, rotate(turn, [0.0, 0.0, -1.0]));
    gun.muzzles.iter().map(|&m| (body.to_world(add(pivot, rotate(turn, m))), dir)).collect()
}

/// A turret turned `aim[0]` about Y, then tipped `aim[1]` up about its X.
fn turret_quat(aim: [f32; 2]) -> Quat {
    let (s, c) = (aim[1] / 2.0).sin_cos();
    mul(yaw_quat(aim[0]), [s, 0.0, 0.0, c])
}

/// Vehicle physics runs this many steps per server tick (256 a second). At
/// a plane's top speed that moves it about 21 cm a step, under the thinnest
/// wall's half width, so it can't pass through one.
const SUBSTEPS: u32 = 4;
/// Rolling slower than this, throttle against the roll reverses instead of
/// braking.
const BRAKE_BELOW: f32 = 0.5;
/// With nobody driving, a vehicle coasts like one with no throttle until its
/// wheels roll slower than this, and then its brakes hold it still.
const PARK_BELOW: f32 = 1.0;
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
/// Fraction of the spin lost per second, so a tumbling vehicle settles.
const SPIN_DAMPING: f32 = 0.6;
/// The most room between the points that collide with the map, in metres.
const SAMPLE_SPACING: f32 = 0.75;

/// How one kind of vehicle sits on its wheels and drives.
struct Chassis {
    mass: f32,
    /// Half the size of the solid box its moments of inertia are worked out
    /// for.
    inertia_box: Vec3,
    /// Where each wheel's suspension meets the body, in the vehicle's frame.
    mounts: &'static [Vec3],
    /// Suspension length with no weight on it; N per metre squashed, and N
    /// per m/s squashing.
    suspension: f32,
    spring: f32,
    damper: f32,
    /// A tyre's pull (forward and sideways together) is at most this times
    /// the weight on it.
    grip: f32,
    /// Per wheel, in N. 0 for wheels that only roll.
    engine: f32,
    /// The engine's pull fades to nothing at these speeds, in m/s. A reverse
    /// speed of 0 means throttle back only ever brakes.
    top_speed: f32,
    reverse_speed: f32,
    /// Per wheel, in N, with the throttle against the way it's rolling.
    brake: f32,
    /// Per wheel, in N, with no throttle: it coasts to a stop.
    rolling: f32,
    /// How many of the first mounts have wheels that steer.
    steered: usize,
    /// Tracks rather than tyres: they hold the whole vehicle against
    /// sliding sideways, going by its centre's speed, so they don't fight
    /// it turning on the spot.
    tracks: bool,
}

/// A rigid body on wheels: what every kind of vehicle is built on.
struct Rig {
    kind: VehicleKind,
    chassis: &'static Chassis,
    body: Body,
    /// 1 / the moments of inertia about the vehicle's own axes.
    inv_inertia: Vec3,
    /// Points on the surface of its boxes, in its frame, that collide with
    /// the map.
    points: Vec<Vec3>,
    /// The farthest a point or a suspension ray reaches from the centre.
    radius: f32,
}

impl Rig {
    fn new(kind: VehicleKind, chassis: &'static Chassis) -> Self {
        let stats = kind.stats();
        // A solid box: I = m/3 (b² + c²) about x, etc.
        let [a, b, c] = chassis.inertia_box.map(|h| h * h);
        let m = chassis.mass;
        let inv_inertia = [3.0 / (m * (b + c)), 3.0 / (m * (a + c)), 3.0 / (m * (a + b))];
        let points = surface_points(stats.boxes);
        let ray = chassis.suspension + stats.wheel_radius;
        let radius = points
            .iter()
            .map(|&p| len(p))
            .chain(chassis.mounts.iter().map(|&m| len(m) + ray))
            .fold(0.0, f32::max);
        Self { kind, chassis, body: Body::at_rest([0.0; 3], 0.0), inv_inertia, points, radius }
    }

    fn place(&mut self, ground: Vec3, yaw: f32) {
        self.body = Body::at_rest(add(ground, [0.0, self.kind.stats().ride_height, 0.0]), yaw);
    }

    /// The map's boxes it could touch this tick.
    fn solids<'a>(&self, map: &'a Map) -> Solids<'a> {
        Solids::near(map, self.body.pos, self.radius + self.body.speed() * DT + 0.5)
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
        self.body.vel = add(self.body.vel, scale(impulse, 1.0 / self.chassis.mass));
        self.body.spin = add(self.body.spin, self.turn(cross(r, impulse)));
    }

    /// Speed of the body's point at `r` from its centre.
    fn point_vel(&self, r: Vec3) -> Vec3 {
        add(self.body.vel, cross(self.body.spin, r))
    }

    /// The suspension and tyres for one substep: the force and torque (about
    /// the centre) the ground puts on the body, and how many wheels touch it.
    /// `steer` is the steered wheels' angle, radians, positive to the right,
    /// and `throttle` None while nobody drives.
    fn wheels(&self, steer: f32, throttle: Option<f32>, solids: &Solids, h: f32) -> (Vec3, Vec3, usize) {
        let (c, b) = (self.chassis, self.body);
        let up = rotate(b.rot, [0.0, 1.0, 0.0]);
        let fwd = rotate(b.rot, [0.0, 0.0, -1.0]);
        let right = rotate(b.rot, [1.0, 0.0, 0.0]);
        let reach = c.suspension + self.kind.stats().wheel_radius;
        // Per unit of speed, the force that would stop a wheel's share of the
        // body in one substep.
        let share = c.mass / c.mounts.len() as f32 / h;
        let gravity = [0.0, -GRAVITY, 0.0];
        // A tyre gripping the ground takes out half its slip each substep, so
        // they all together don't overshoot, and all of gravity's pull along
        // the ground, so a vehicle on a slope doesn't creep.
        let hold = |v: f32, dir: Vec3| -(0.5 * v + dot(gravity, dir) * h) * share;
        let (mut force, mut torque, mut grounded) = ([0.0; 3], [0.0; 3], 0);
        for (i, &mount) in c.mounts.iter().enumerate() {
            let m = b.to_world(mount);
            let t = solids.raycast(m, scale(up, -1.0), reach);
            if t >= reach {
                continue;
            }
            grounded += 1;
            let load = (c.spring * (reach - t) - c.damper * dot(self.point_vel(sub(m, b.pos)), up)).max(0.0);
            let (sin, cos) = if i < c.steered { steer.sin_cos() } else { (0.0, 1.0) };
            let along = add(scale(fwd, cos), scale(right, sin));
            let side = cross(along, up);
            let r = sub(add(m, scale(up, -t)), b.pos);
            let v = if c.tracks { b.vel } else { self.point_vel(r) };
            let (v_long, v_side) = (dot(v, along), dot(v, side));
            let mut f_long = match throttle {
                None if v_long.abs() < PARK_BELOW => hold(v_long, along),
                None => throttle_force(c, 0.0, v_long, share),
                Some(throttle) => throttle_force(c, throttle.clamp(-1.0, 1.0), v_long, share),
            };
            let mut f_side = hold(v_side, side);
            let pull = (f_long * f_long + f_side * f_side).sqrt();
            if pull > c.grip * load {
                f_long *= c.grip * load / pull;
                f_side *= c.grip * load / pull;
            }
            let f = add(add(scale(up, load), scale(along, f_long)), scale(side, f_side));
            force = add(force, f);
            torque = add(torque, cross(r, f));
        }
        (force, torque, grounded)
    }

    /// Moves the body on by `h` seconds under `force` and `torque` (about its
    /// centre) and gravity.
    fn integrate(&mut self, force: Vec3, torque: Vec3, h: f32) {
        let turn = self.turn(scale(torque, h));
        let mass = self.chassis.mass;
        let body = &mut self.body;
        body.vel = add(body.vel, scale(add(force, [0.0, -GRAVITY * mass, 0.0]), h / mass));
        body.spin = scale(add(body.spin, turn), 1.0 - SPIN_DAMPING * h);
        body.pos = add(body.pos, scale(body.vel, h));
        body.rot = integrate(body.rot, body.spin, h);
    }

    /// Stops the body going into the map at each surface point inside a box,
    /// the floor or past the bounds, then pushes it back out. Returns the
    /// fastest contact speed.
    ///
    /// The impulses are worked out over a few passes, each contact keeping a
    /// running total that never pulls, so the body comes out the same however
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
        // Per axis, the farthest any contact wants to move the body each way.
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

    /// How much the body's point at `r` gives along `n` per unit impulse.
    fn inv_mass_at(&self, r: Vec3, n: Vec3) -> f32 {
        let rn = cross(r, n);
        1.0 / self.chassis.mass + dot(rn, self.turn(rn))
    }
}

/// A 1200 kg car on four wheels. Its tyre's grip is under its tipping point
/// on level ground, so a hard turn slides rather than rolls, but a kerb or a
/// ramp at an angle can still tip it over. All four wheels drive: about
/// 10 m/s² from a standstill.
const CAR: Chassis = Chassis {
    mass: 1200.0,
    inertia_box: [1.0, 0.45, 2.1],
    // Front left, front right, back left, back right. A quarter of the car's
    // weight squashes each spring by 0.15 m, which puts the wheels where
    // VehicleStats draws them.
    mounts: &[[-0.85, -0.2, -1.35], [0.85, -0.2, -1.35], [-0.85, -0.2, 1.35], [0.85, -0.2, 1.35]],
    suspension: 0.35,
    spring: 40_000.0,
    damper: 3500.0,
    grip: 0.9,
    engine: 3000.0,
    top_speed: 25.0,
    reverse_speed: 10.0,
    brake: 6000.0,
    rolling: 500.0,
    steered: 2,
    tracks: false,
};
/// The front wheels turn at most this far (radians), and that halves at
/// STEER_FADE_SPEED, so fast cars don't spin out on a tap.
const MAX_STEER: f32 = 0.6;
const STEER_FADE_SPEED: f32 = 12.0;
/// How fast the wheels turn toward where the driver steers, in rad/s.
const STEER_RATE: f32 = 3.0;

pub struct Car {
    rig: Rig,
    /// The front wheels' angle, radians, positive to the right.
    steer: f32,
}

impl Car {
    pub fn new() -> Self {
        Self { rig: Rig::new(VehicleKind::Car, &CAR), steer: 0.0 }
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
        &self.rig.body
    }

    fn place(&mut self, ground: Vec3, yaw: f32) {
        self.rig.place(ground, yaw);
        self.steer = 0.0;
    }

    fn step(&mut self, controls: Option<Controls>, map: &Map) -> f32 {
        let h = DT / SUBSTEPS as f32;
        let rig = &mut self.rig;
        let fwd = rotate(rig.body.rot, [0.0, 0.0, -1.0]);
        let fade = 1.0 + dot(rig.body.vel, fwd).abs() / STEER_FADE_SPEED;
        let target = controls.map_or(0.0, |c| c.steer.clamp(-1.0, 1.0)) * MAX_STEER / fade;
        let solids = rig.solids(map);
        let mut impact = 0.0f32;
        for _ in 0..SUBSTEPS {
            self.steer += (target - self.steer).clamp(-STEER_RATE * h, STEER_RATE * h);
            let (force, torque, _) = rig.wheels(self.steer, controls.map(|c| c.throttle), &solids, h);
            rig.integrate(force, torque, h);
            impact = impact.max(rig.collide(&solids));
        }
        impact
    }
}

/// An 8 t tank on five road wheels a side. Slow, but it pulls hard and
/// grips well.
const TANK: Chassis = Chassis {
    mass: 8000.0,
    inertia_box: [1.6, 0.5, 3.0],
    // A tenth of the weight squashes each spring by 0.1 m.
    mounts: &[
        [-1.3, -0.35, -2.2], [1.3, -0.35, -2.2], [-1.3, -0.35, -1.1], [1.3, -0.35, -1.1], [-1.3, -0.35, 0.0],
        [1.3, -0.35, 0.0], [-1.3, -0.35, 1.1], [1.3, -0.35, 1.1], [-1.3, -0.35, 2.2], [1.3, -0.35, 2.2],
    ],
    suspension: 0.3,
    spring: 160_000.0,
    damper: 11_000.0,
    grip: 1.0,
    engine: 3600.0,
    top_speed: 12.0,
    reverse_speed: 6.0,
    brake: 8000.0,
    rolling: 1600.0,
    steered: 0,
    tracks: true,
};
/// A tank on the ground turns on the spot at up to this many rad/s, and
/// gets there at TRACK_TURN_ACCEL rad/s².
const TRACK_TURN: f32 = 1.0;
const TRACK_TURN_ACCEL: f32 = 4.0;

pub struct Tank {
    rig: Rig,
    /// The turret's yaw and pitch: see `Vehicle::aim`.
    aim: [f32; 2],
}

impl Tank {
    pub fn new() -> Self {
        Self { rig: Rig::new(VehicleKind::Tank, &TANK), aim: [0.0; 2] }
    }

    /// Turns the turret to point along the world direction `dir`, as far as
    /// its pitch allows.
    fn aim_at(&mut self, dir: Vec3) {
        let local = rotate(conj(self.rig.body.rot), dir);
        let flat = local[0].hypot(local[2]);
        if flat < 1e-6 && local[1].abs() < 1e-6 {
            return;
        }
        let [lo, hi] = VehicleKind::Tank.stats().gun.as_ref().and_then(|g| g.turret.as_ref()).unwrap().pitch;
        self.aim = [(-local[0]).atan2(-local[2]), local[1].atan2(flat).clamp(lo, hi)];
    }
}

impl Default for Tank {
    fn default() -> Self {
        Self::new()
    }
}

impl Vehicle for Tank {
    fn kind(&self) -> VehicleKind {
        VehicleKind::Tank
    }

    fn body(&self) -> &Body {
        &self.rig.body
    }

    fn place(&mut self, ground: Vec3, yaw: f32) {
        self.rig.place(ground, yaw);
        self.aim = [0.0; 2];
    }

    fn step(&mut self, controls: Option<Controls>, map: &Map) -> f32 {
        if let Some(c) = controls {
            self.aim_at(c.aim);
        }
        let h = DT / SUBSTEPS as f32;
        let rig = &mut self.rig;
        let solids = rig.solids(map);
        // Turning right is turning clockwise from above: negative about up.
        let turn = -controls.map_or(0.0, |c| c.steer.clamp(-1.0, 1.0)) * TRACK_TURN;
        let mut impact = 0.0f32;
        for _ in 0..SUBSTEPS {
            let (force, torque, grounded) = rig.wheels(0.0, controls.map(|c| c.throttle), &solids, h);
            if grounded > 0 {
                let up = rotate(rig.body.rot, [0.0, 1.0, 0.0]);
                let most = TRACK_TURN_ACCEL * h * grounded as f32 / TANK.mounts.len() as f32;
                let change = (turn - dot(rig.body.spin, up)).clamp(-most, most);
                rig.body.spin = add(rig.body.spin, scale(up, change));
            }
            rig.integrate(force, torque, h);
            impact = impact.max(rig.collide(&solids));
        }
        impact
    }

    fn aim(&self) -> [f32; 2] {
        self.aim
    }
}

/// A 1500 kg plane on three wheels: a nose wheel that steers, and two main
/// wheels under the wings. They only roll, and throttle back brakes them,
/// as does nobody flying it.
const PLANE: Chassis = Chassis {
    mass: 1500.0,
    // Wider than the fuselage, for the wings.
    inertia_box: [3.0, 0.6, 3.0],
    mounts: &[[0.0, -0.6, -2.5], [-1.2, -0.6, 0.5], [1.2, -0.6, 0.5]],
    suspension: 0.4,
    spring: 100_000.0,
    damper: 8000.0,
    grip: 0.8,
    engine: 0.0,
    top_speed: 0.0,
    reverse_speed: 0.0,
    brake: 5000.0,
    rolling: 150.0,
    steered: 1,
    tracks: false,
};
/// The nose wheel turns at most this far, halved at PLANE_STEER_FADE_SPEED.
const PLANE_MAX_STEER: f32 = 0.5;
const PLANE_STEER_FADE_SPEED: f32 = 8.0;
/// The propeller's pull at full throttle from a standstill, in N, fading
/// to nothing at PLANE_TOP_SPEED (m/s). Off the ground, with the throttle
/// left alone, it pulls at PLANE_CRUISE of full throttle.
const THRUST: f32 = 18_000.0;
const PLANE_TOP_SPEED: f32 = 55.0;
const PLANE_CRUISE: f32 = 0.5;
/// Air resistance: m/s² of slowing at 1 m/s, growing with the square of the
/// speed. With full throttle the plane tops out at 44 m/s, and cruises at
/// about 38 m/s. Throttle back in the air puts out air brakes, which slow
/// it AIR_BRAKE times as hard again.
const DRAG: f32 = 0.00125;
const AIR_BRAKE: f32 = 3.0;
/// Going forward at FLY_SPEED (m/s) or faster, the wings hold the plane up
/// against gravity (off the ground), turn its path toward where its nose
/// points (taking out
/// ALIGN of the speed across it each second, but at most MAX_TURN_ACCEL
/// m/s²), and it steers as well as it can. Slower, all three fade, the
/// lift and the turning with the square of the speed.
const FLY_SPEED: f32 = 22.0;
const ALIGN: f32 = 3.0;
const MAX_TURN_ACCEL: f32 = 4.0 * GRAVITY;
/// The nose turns toward where the pilot looks at TURN_GAIN rad/s for every
/// radian it's off, at most TURN_RATE rad/s.
const TURN_GAIN: f32 = 3.0;
const TURN_RATE: f32 = 1.2;
/// Steering left or right rolls the plane at up to ROLL_RATE rad/s.
/// Otherwise it banks into its turns, BANK_GAIN radians for every rad/s it
/// turns, up to MAX_BANK, rolling at ROLL_GAIN rad/s per radian off.
const ROLL_RATE: f32 = 2.5;
const BANK_GAIN: f32 = 0.8;
const MAX_BANK: f32 = 0.8;
const ROLL_GAIN: f32 = 3.0;
/// The spin closes this fraction of the gap to what the controls want each
/// second, at FLY_SPEED.
const RESPONSE: f32 = 6.0;
/// The propeller pulls less from CEILING - CEILING_FADE up, and not at all
/// at CEILING, in metres.
const CEILING: f32 = 140.0;
const CEILING_FADE: f32 = 20.0;
/// With nobody flying it, a plane points its nose this far (radians) below
/// level, so it comes down, and within FLARE_HEIGHT (m) of the ground only
/// FLARE below, so it settles onto its wheels rather than bouncing off them.
const GLIDE: f32 = 0.2;
const FLARE: f32 = 0.05;
const FLARE_HEIGHT: f32 = 6.0;
/// While the point this far (m) ahead of its nose is outside the bounds,
/// the plane turns for the middle of the map instead of where the pilot
/// looks.
const TURN_BACK: f32 = 60.0;

pub struct Plane {
    rig: Rig,
    /// The nose wheel's angle, radians, positive to the right.
    steer: f32,
}

impl Plane {
    pub fn new() -> Self {
        Self { rig: Rig::new(VehicleKind::Plane, &PLANE), steer: 0.0 }
    }

    /// Thrust, drag, lift and the wings turning its path, for one substep.
    fn air(&self, controls: Option<Controls>, grounded: bool) -> Vec3 {
        let b = &self.rig.body;
        let fwd = rotate(b.rot, [0.0, 0.0, -1.0]);
        let up = rotate(b.rot, [0.0, 1.0, 0.0]);
        let mass = PLANE.mass;
        let ahead = dot(b.vel, fwd);
        let lift = (ahead / FLY_SPEED).clamp(0.0, 1.0).powi(2);
        // On its wheels the wings only turn its path: lifting the nose is
        // what takes off, and a plane that's landed settles onto its brakes.
        let hold_up = if grounded { 0.0 } else { GRAVITY * lift };
        let throttle = match controls {
            None => 0.0,
            Some(c) if c.throttle == 0.0 && !grounded => PLANE_CRUISE,
            Some(c) => c.throttle.clamp(0.0, 1.0),
        };
        let high = ((CEILING - b.pos[1]) / CEILING_FADE).clamp(0.0, 1.0);
        let pull = THRUST * throttle * (1.0 - ahead / PLANE_TOP_SPEED).clamp(0.0, 1.0) * high;
        let brakes = controls.filter(|c| c.throttle < 0.0 && !grounded).map_or(0.0, |c| -c.throttle * AIR_BRAKE);
        let drag = scale(b.vel, -DRAG * (1.0 + brakes) * b.speed() * mass);
        let across = sub(b.vel, scale(fwd, ahead));
        let mut turn = scale(across, -ALIGN * lift);
        if len(turn) > MAX_TURN_ACCEL {
            turn = scale(turn, MAX_TURN_ACCEL / len(turn));
        }
        add(add(scale(fwd, pull), drag), scale(add(scale(up, hold_up), turn), mass))
    }

    /// Turns the plane toward what the controls want, for one substep. In the
    /// air its nose turns toward `aim` and it rolls or banks; on the ground
    /// it can only lift its nose, to take off. With nobody flying, it holds
    /// its heading, levels its wings and glides down at GLIDE, or FLARE when
    /// `low`.
    fn steer_air(&mut self, controls: Option<Controls>, grounded: bool, low: bool, map: &Map, h: f32) {
        let b = &self.rig.body;
        let fwd = rotate(b.rot, [0.0, 0.0, -1.0]);
        let up = rotate(b.rot, [0.0, 1.0, 0.0]);
        let right = rotate(b.rot, [1.0, 0.0, 0.0]);
        let control = (dot(b.vel, fwd) / FLY_SPEED).clamp(0.0, 1.0);
        let mut target = match controls {
            Some(c) => c.aim,
            None => {
                let (sin, cos) = (-if low { FLARE } else { GLIDE }).sin_cos();
                let flat = len([fwd[0], 0.0, fwd[2]]).max(1e-3);
                [fwd[0] / flat * cos, sin, fwd[2] / flat * cos]
            }
        };
        let [x0, z0, x1, z1] = map.bounds;
        let ahead = add(b.pos, scale(fwd, TURN_BACK));
        if ahead[0] < x0 || ahead[0] > x1 || ahead[2] < z0 || ahead[2] > z1 {
            let home = [(x0 + x1) / 2.0 - b.pos[0], 0.0, (z0 + z1) / 2.0 - b.pos[2]];
            target = if len(home) > 1e-3 { scale(home, 1.0 / len(home)) } else { fwd };
        }
        // Heading about the world's up and climb about the level line through
        // its wings, separately, so turning round is a level turn rather than
        // a loop.
        let heading = |d: Vec3| (-d[0]).atan2(-d[2]);
        let climb = |d: Vec3| d[1].clamp(-1.0, 1.0).asin();
        let pi = std::f32::consts::PI;
        let turn = (heading(target) - heading(fwd) + pi).rem_euclid(std::f32::consts::TAU) - pi;
        let rate = |off: f32| (off * TURN_GAIN).clamp(-TURN_RATE, TURN_RATE);
        let level = [-fwd[2], 0.0, fwd[0]];
        let level = if len(level) > 1e-3 { scale(level, 1.0 / len(level)) } else { right };
        let nose = add([0.0, rate(turn), 0.0], scale(level, rate(climb(target) - climb(fwd))));
        let spin = &mut self.rig.body.spin;
        if grounded {
            // Only lifting the nose, about its wings: the wheels hold the rest.
            let lift = dot(nose, right);
            if lift > 0.0 {
                let change = (lift * control - dot(*spin, right)) * (RESPONSE * h).min(1.0);
                *spin = add(*spin, scale(right, change));
            }
            return;
        }
        let steer = controls.map_or(0.0, |c| c.steer.clamp(-1.0, 1.0));
        // Positive about the nose rolls right; the bank is positive left.
        let roll = if steer != 0.0 {
            steer * ROLL_RATE
        } else {
            let bank = right[1].atan2(up[1]);
            let want = (nose[1] * BANK_GAIN).clamp(-MAX_BANK, MAX_BANK);
            let off = (want - bank + pi).rem_euclid(std::f32::consts::TAU) - pi;
            (-off * ROLL_GAIN).clamp(-ROLL_RATE, ROLL_RATE)
        };
        let want = scale(add(nose, scale(fwd, roll)), control);
        *spin = add(*spin, scale(sub(want, *spin), (RESPONSE * control * h).min(1.0)));
    }
}

impl Default for Plane {
    fn default() -> Self {
        Self::new()
    }
}

impl Vehicle for Plane {
    fn kind(&self) -> VehicleKind {
        VehicleKind::Plane
    }

    fn body(&self) -> &Body {
        &self.rig.body
    }

    fn place(&mut self, ground: Vec3, yaw: f32) {
        self.rig.place(ground, yaw);
        self.steer = 0.0;
    }

    fn step(&mut self, controls: Option<Controls>, map: &Map) -> f32 {
        let h = DT / SUBSTEPS as f32;
        let fwd = rotate(self.rig.body.rot, [0.0, 0.0, -1.0]);
        let fade = 1.0 + dot(self.rig.body.vel, fwd).abs() / PLANE_STEER_FADE_SPEED;
        let target = controls.map_or(0.0, |c| c.steer.clamp(-1.0, 1.0)) * PLANE_MAX_STEER / fade;
        let solids = self.rig.solids(map);
        let low = solids.raycast(self.rig.body.pos, [0.0, -1.0, 0.0], FLARE_HEIGHT) < FLARE_HEIGHT;
        let mut impact = 0.0f32;
        for _ in 0..SUBSTEPS {
            self.steer += (target - self.steer).clamp(-STEER_RATE * h, STEER_RATE * h);
            // With nobody flying it, it brakes on the ground.
            let throttle = controls.map_or(-1.0, |c| c.throttle);
            let (force, torque, grounded) = self.rig.wheels(self.steer, Some(throttle), &solids, h);
            let force = add(force, self.air(controls, grounded > 0));
            self.steer_air(controls, grounded > 0, low, map, h);
            self.rig.integrate(force, torque, h);
            impact = impact.max(self.rig.collide(&solids));
        }
        impact
    }
}

/// One wheel's push along the ground from the throttle, given how fast its
/// tyre rolls forward and the force that would stop it in one substep.
fn throttle_force(c: &Chassis, throttle: f32, v_long: f32, stop: f32) -> f32 {
    if throttle == 0.0 || (throttle > 0.0 && c.engine == 0.0) {
        return (-v_long * stop).clamp(-c.rolling, c.rolling);
    }
    let against = throttle * v_long < 0.0 && v_long.abs() > BRAKE_BELOW;
    if against || (throttle < 0.0 && c.reverse_speed == 0.0) {
        let most = c.brake * throttle.abs();
        return (-v_long * stop).clamp(-most, most);
    }
    let fade = if throttle > 0.0 { 1.0 - v_long / c.top_speed } else { 1.0 + v_long / c.reverse_speed };
    c.engine * throttle * fade.clamp(0.0, 1.0)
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

/// The map's boxes and hulls near a vehicle, gathered once a tick so its
/// substeps don't test the whole map.
struct Solids<'a> {
    bounds: [f32; 4],
    boxes: Vec<&'a Aabb>,
    obbs: Vec<&'a Obb>,
    hulls: Vec<&'a Hull>,
}

impl<'a> Solids<'a> {
    fn near(map: &'a Map, centre: Vec3, radius: f32) -> Self {
        let boxes = map
            .boxes
            .iter()
            .filter(|b| (0..3).all(|i| b.min[i] < centre[i] + radius && b.max[i] > centre[i] - radius))
            .collect();
        let obbs = map.obbs.iter().filter(|o| len(sub(o.centre, centre)) < radius + len(o.half)).collect();
        let hulls = map.hulls.iter().filter(|h| len(sub(h.centre, centre)) < radius + h.radius).collect();
        Self { bounds: map.bounds, boxes, obbs, hulls }
    }

    /// Distance along a unit ray to the floor, a box or a hull, capped at
    /// `max_t`.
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
        for h in &self.hulls {
            if let Some(t) = h.ray(origin, dir) {
                best = best.min(t);
            }
        }
        best.max(0.0)
    }

    /// Adds a contact for each solid `p` is inside: the floor, the walls the
    /// bounds make, boxes and hulls. Each pushes out through its nearest face.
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
        for h in &self.hulls {
            // How far behind the nearest face's plane `p` is.
            let (mut normal, mut depth) = ([0.0; 3], f32::MAX);
            for &(n, d) in &h.planes {
                let below = d - dot(n, p);
                if below < depth {
                    (normal, depth) = (n, below);
                }
            }
            if depth > 0.0 {
                add_contact(normal, depth);
            }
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

    fn ticks(secs: f32) -> u32 {
        (secs * TICK_RATE as f32).round() as u32
    }

    /// Steps `v` for `secs` seconds. Returns the hardest impact.
    fn run(v: &mut impl Vehicle, map: &Map, controls: Option<Controls>, secs: f32) -> f32 {
        (0..ticks(secs)).map(|_| v.step(controls, map)).fold(0.0, f32::max)
    }

    fn up(v: &impl Vehicle) -> Vec3 {
        rotate(v.body().rot, [0.0, 1.0, 0.0])
    }

    fn fwd(v: &impl Vehicle) -> Vec3 {
        rotate(v.body().rot, [0.0, 0.0, -1.0])
    }

    fn throttle(throttle: f32) -> Option<Controls> {
        Some(Controls { throttle, ..Default::default() })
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
        let impact = run(&mut car, &m, None, 2.0);
        let b = car.rig.body;
        assert!((b.pos[1] - 0.75).abs() < 0.02, "{:?}", b.pos);
        assert!(b.speed() < 0.01 && len(b.spin) < 0.01, "{b:?}");
        assert!(up(&car)[1] > 0.999);
        assert!(impact < 1.0, "the body touched down at {impact} m/s");
    }

    #[test]
    fn drives_forward_and_tops_out() {
        let m = map(FLAT);
        let mut car = car_at([0.0, 0.0, 150.0], 0.0);
        run(&mut car, &m, throttle(1.0), 3.0);
        let b = car.rig.body;
        // From rest, three seconds of throttle goes about 31 m at 17.5 m/s.
        assert!(b.pos[2] < 150.0 - 25.0 && b.pos[0].abs() < 0.01, "{:?}", b.pos);
        assert!((15.0..20.0).contains(&b.speed()), "{} m/s", b.speed());
        run(&mut car, &m, throttle(1.0), 8.0);
        assert!((23.0..=CAR.top_speed).contains(&car.rig.body.speed()), "{} m/s", car.rig.body.speed());
    }

    #[test]
    fn brakes_then_reverses() {
        let m = map(FLAT);
        let mut car = car_at([0.0; 3], 0.0);
        run(&mut car, &m, throttle(1.0), 2.0);
        let fast = car.rig.body.speed();
        run(&mut car, &m, throttle(-1.0), 4.0 / 3.0);
        let fwd = rotate(car.rig.body.rot, [0.0, 0.0, -1.0]);
        assert!(dot(car.rig.body.vel, fwd) < 0.0, "still rolling forward after braking from {fast} m/s");
        run(&mut car, &m, throttle(-1.0), 5.0);
        let speed = car.rig.body.speed();
        assert!((8.0..=CAR.reverse_speed).contains(&speed), "{speed} m/s in reverse");
    }

    #[test]
    fn coasts_to_a_stop() {
        let m = map(FLAT);
        let mut car = car_at([0.0; 3], 0.0);
        run(&mut car, &m, throttle(1.0), 1.0);
        run(&mut car, &m, throttle(0.0), 8.0);
        assert!(car.rig.body.speed() < 0.05, "{} m/s", car.rig.body.speed());
    }

    #[test]
    fn steering_right_turns_right() {
        let m = map(FLAT);
        let mut car = car_at([0.0; 3], 0.0);
        run(&mut car, &m, throttle(1.0), 1.0);
        run(&mut car, &m, Some(Controls { steer: 1.0, throttle: 0.5, ..Default::default() }), 1.0);
        let fwd = rotate(car.rig.body.rot, [0.0, 0.0, -1.0]);
        // Facing -Z, right is +X.
        assert!(fwd[0] > 0.5 && car.rig.body.pos[0] > 1.0, "facing {fwd:?} at {:?}", car.rig.body.pos);
        assert!(up(&car)[1] > 0.95, "rolled over turning");
    }

    #[test]
    fn falls_and_lands_on_its_wheels() {
        let m = map(FLAT);
        let mut car = car_at([0.0, 4.0, 0.0], 0.3);
        run(&mut car, &m, None, 3.0);
        assert!((car.rig.body.pos[1] - 0.75).abs() < 0.03 && up(&car)[1] > 0.99, "{:?}", car.rig.body);
    }

    #[test]
    fn upside_down_it_rests_on_its_roof() {
        let m = map(FLAT);
        let mut car = car_at([0.0, 2.0, 0.0], 0.0);
        car.rig.body.rot = mul([0.0, 0.0, 1.0, 0.0], car.rig.body.rot);
        run(&mut car, &m, throttle(1.0), 4.0);
        // The cabin's roof is 1 m above the centre.
        assert!(up(&car)[1] < -0.95, "turned back over: {:?}", up(&car));
        assert!((car.rig.body.pos[1] - 1.0).abs() < 0.03 && car.rig.body.speed() < 0.05, "{:?}", car.rig.body);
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
        let impact = run(&mut car, &m, throttle(1.0), 5.0);
        assert!(impact > 15.0, "hit at {impact} m/s");
        // It stops at the wall rather than going through.
        assert!(car.rig.body.pos[2] > -19.5 + 1.9, "{:?}", car.rig.body.pos);
        assert!(car.rig.body.speed() < 5.0, "{} m/s", car.rig.body.speed());

        // Rolling into it slowly isn't.
        let mut car = car_at([0.0, 0.0, -14.0], 0.0);
        let impact = run(&mut car, &m, throttle(0.2), 2.0);
        assert!(impact < 5.0, "hit at {impact} m/s");
    }

    #[test]
    fn jumps_off_a_ramp_and_lands() {
        let m = map(WALLS);
        let mut car = car_at([40.0, 0.0, 30.0], 0.0);
        let mut airborne = 0;
        let mut highest = 0.0f32;
        let solids = Solids::near(&m, car.rig.body.pos, 1000.0);
        for _ in 0..ticks(5.0) {
            car.step(throttle(1.0), &m);
            highest = highest.max(car.rig.body.pos[1]);
            let down = scale(up(&car), -1.0);
            let touching = CAR.mounts.iter().any(|&w| solids.raycast(car.rig.body.to_world(w), down, 0.7) < 0.7);
            if !touching {
                airborne += 1;
            }
        }
        // Off the end of the platform at z = -10, it flies for a while.
        assert!(airborne > ticks(1.0 / 3.0) && highest > 2.5, "{airborne} ticks in the air, {highest} m up");
        assert!(car.rig.body.pos[2] < -15.0 && car.rig.body.pos[1] > 0.4, "{:?}", car.rig.body.pos);
    }

    #[test]
    fn one_side_up_a_ramp_rolls_it_over() {
        // Only the left wheels go up the ramp, at about 15 m/s.
        let m = map(WALLS);
        let mut car = car_at([42.3, 0.0, 42.0], 0.0);
        run(&mut car, &m, throttle(1.0), 6.0);
        assert!(up(&car)[1] < -0.99, "still upright: {:?}", up(&car));
        assert!((car.rig.body.pos[1] - 1.0).abs() < 0.03, "{:?}", car.rig.body.pos);
    }

    #[test]
    fn parked_cars_stay_put_on_a_ramp() {
        let m = map(WALLS);
        let mut car = car_at([40.0, 1.7, -3.0], 0.0);
        run(&mut car, &m, None, 2.0);
        let parked = car.rig.body.pos;
        run(&mut car, &m, None, 2.0);
        assert!(len(sub(car.rig.body.pos, parked)) < 0.02, "rolled from {parked:?} to {:?}", car.rig.body.pos);
    }

    /// A wedge 6 m wide rising 2 m from z = 0 to z = -6, onto a platform as
    /// high, and an eight-sided pillar 1 m round at z = -40.
    fn hull_map() -> Map {
        let wedge = "hull -3 0 0  3 0 0  3 0 -6  -3 0 -6  -3 2 -6  3 2 -6 | 0 3 2 1 | 3 4 5 2 | 0 1 5 4 | 0 4 3 | 1 2 5";
        let pillar = crate::map::tests::pillar(0.0, -40.0, 1.0, 3.0);
        map(&format!(
            "lansgibbing-map 1\nname hulls\nbounds -100 -100 100 100\n{wedge}\nbox -3 0 -16 3 2 -6\n{pillar}\nspawn 0 0 50 0\n"
        ))
    }

    #[test]
    fn drives_up_a_wedge() {
        let m = hull_map();
        let mut car = car_at([0.0, 0.0, 15.0], 0.0);
        while car.rig.body.pos[2] > -11.0 {
            car.step(throttle(0.5), &m);
            assert!(car.rig.body.pos[1] < 4.0, "{:?}", car.rig.body.pos);
        }
        // On the platform, at ride height above it.
        assert!(car.rig.body.pos[1] > 2.5 && up(&car)[1] > 0.95, "{:?}, up {:?}", car.rig.body.pos, up(&car));
    }

    #[test]
    fn hitting_a_pillar_fast_is_a_crash() {
        let m = hull_map();
        let mut car = car_at([20.0, 0.0, -40.0], FRAC_PI_2);
        let impact = run(&mut car, &m, throttle(1.0), 5.0);
        assert!(impact > 10.0, "hit at {impact} m/s");
        // The pillar's corner at x = 1 stops it, 1.9 m from the car's centre.
        assert!(car.rig.body.pos[0] > 1.0 + 1.8, "{:?}", car.rig.body.pos);
        assert!(car.rig.body.speed() < 5.0, "{} m/s", car.rig.body.speed());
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

    fn tank_at(ground: Vec3, yaw: f32) -> Tank {
        let mut tank = Tank::new();
        tank.place(ground, yaw);
        tank
    }

    #[test]
    fn tanks_settle_and_drive_slowly() {
        let m = map(FLAT);
        let mut tank = tank_at([0.0, 0.0, 150.0], 0.0);
        run(&mut tank, &m, None, 2.0);
        let b = tank.rig.body;
        assert!((b.pos[1] - 0.9).abs() < 0.02 && b.speed() < 0.01 && up(&tank)[1] > 0.999, "{b:?}");
        run(&mut tank, &m, throttle(1.0), 3.0);
        let speed = tank.rig.body.speed();
        assert!((6.0..10.0).contains(&speed), "{speed} m/s after 3 s");
        run(&mut tank, &m, throttle(1.0), 5.0);
        let speed = tank.rig.body.speed();
        assert!((10.5..=TANK.top_speed).contains(&speed), "{speed} m/s after 8 s");
        assert!(tank.rig.body.pos[0].abs() < 0.01, "{:?}", tank.rig.body.pos);
    }

    #[test]
    fn tanks_turn_on_the_spot() {
        let m = map(FLAT);
        let mut tank = tank_at([0.0; 3], 0.0);
        run(&mut tank, &m, None, 1.0);
        run(&mut tank, &m, Some(Controls { steer: 1.0, ..Default::default() }), 1.0);
        // Facing -Z, right is +X.
        assert!(fwd(&tank)[0] > 0.5, "facing {:?}", fwd(&tank));
        let moved = len(sub(tank.rig.body.pos, [0.0, 0.9, 0.0]));
        assert!(moved < 0.05 && up(&tank)[1] > 0.999, "moved {moved} m");
    }

    #[test]
    fn turrets_follow_the_aim_as_far_as_they_tip() {
        let m = map(FLAT);
        let mut tank = tank_at([0.0; 3], 0.0);
        let right_and_up = [0.6, 0.8, 0.0];
        tank.step(Some(Controls { aim: right_and_up, ..Default::default() }), &m);
        let [yaw, pitch] = tank.aim();
        assert!((yaw + FRAC_PI_2).abs() < 1e-4 && pitch == 0.5, "{yaw} {pitch}");
        // The muzzle is out past the hull, and fires along the turret.
        let [(origin, dir)] = muzzles(VehicleKind::Tank, &tank.rig.body, tank.aim())[..] else { panic!() };
        assert!(origin[0] > 3.0 && distance(VehicleKind::Tank, tank.rig.body.pos, tank.rig.body.rot, origin) > 0.1);
        assert!(len(sub(dir, [0.5f32.cos(), 0.5f32.sin(), 0.0])) < 1e-3, "{dir:?}");
        // Nobody aiming leaves it where it was.
        tank.step(None, &m);
        assert_eq!(tank.aim(), [yaw, pitch]);
    }

    fn plane_at(ground: Vec3, yaw: f32) -> Plane {
        let mut plane = Plane::new();
        plane.place(ground, yaw);
        plane
    }

    /// A plane in level flight `y` m up at 35 m/s, facing -Z.
    fn flying(y: f32) -> Plane {
        let mut plane = plane_at([0.0; 3], 0.0);
        plane.rig.body = Body { pos: [0.0, y, 0.0], rot: yaw_quat(0.0), vel: [0.0, 0.0, -35.0], spin: [0.0; 3] };
        plane
    }

    fn fly(throttle: f32, aim: Vec3) -> Option<Controls> {
        Some(Controls { throttle, aim, ..Default::default() })
    }

    #[test]
    fn planes_take_off_and_climb() {
        let m = map(FLAT);
        let mut plane = plane_at([0.0, 0.0, 150.0], 0.0);
        run(&mut plane, &m, None, 2.0);
        assert!((plane.rig.body.pos[1] - 1.2).abs() < 0.05 && plane.rig.body.speed() < 0.01, "{:?}", plane.rig.body);
        // Full throttle along the ground, then pull up.
        run(&mut plane, &m, fly(1.0, [0.0, 0.0, -1.0]), 2.0);
        assert!(plane.rig.body.pos[1] < 1.5, "off the ground too soon: {:?}", plane.rig.body.pos);
        let up_a_bit = [0.0, 0.25f32.sin(), -(0.25f32.cos())];
        run(&mut plane, &m, fly(1.0, up_a_bit), 4.0);
        let b = plane.rig.body;
        assert!(b.pos[1] > 15.0 && b.speed() > 20.0, "{b:?}");
        assert!(b.pos[0].abs() < 0.01 && up(&plane)[1] > 0.95, "{b:?}");
    }

    #[test]
    fn planes_cruise_level_with_the_throttle_left_alone() {
        let m = map(FLAT);
        let mut plane = flying(50.0);
        plane.rig.body.pos[2] = 150.0;
        run(&mut plane, &m, fly(0.0, [0.0, 0.0, -1.0]), 4.0);
        let b = plane.rig.body;
        assert!((b.pos[1] - 50.0).abs() < 2.0 && (34.0..40.0).contains(&b.speed()), "{b:?}");
        assert!(len(b.spin) < 0.01 && up(&plane)[1] > 0.999, "{b:?}");
    }

    #[test]
    fn planes_turn_round_level_and_bank_into_it() {
        let m = map(FLAT);
        let mut plane = flying(50.0);
        let mut most_bank = 0.0f32;
        for _ in 0..ticks(4.0) {
            plane.step(fly(0.0, [0.0, 0.0, 1.0]), &m);
            most_bank = most_bank.max(up(&plane)[0].abs());
        }
        let b = plane.rig.body;
        assert!(fwd(&plane)[2] > 0.95, "facing {:?}", fwd(&plane));
        assert!((b.pos[1] - 50.0).abs() < 10.0 && b.speed() > 25.0, "{b:?}");
        assert!(most_bank > 0.3, "banked at most {most_bank}");
    }

    #[test]
    fn steering_rolls_planes() {
        let m = map(FLAT);
        let mut plane = flying(50.0);
        // Rolling right puts the right wing down.
        run(&mut plane, &m, Some(Controls { steer: 1.0, ..Default::default() }), 1.0 / 3.0);
        let right = rotate(plane.rig.body.rot, [1.0, 0.0, 0.0]);
        assert!(right[1] < -0.3, "right wing at {right:?}");
    }

    #[test]
    fn planes_turn_back_from_the_bounds() {
        let m = map(FLAT);
        let mut plane = flying(50.0);
        plane.rig.body.pos[2] = -150.0;
        run(&mut plane, &m, fly(1.0, [0.0, 0.0, -1.0]), 10.0);
        let b = plane.rig.body;
        assert!(b.pos[2] > -200.0 + 5.0 && b.pos[1] > 30.0, "{b:?}");
    }

    #[test]
    fn empty_planes_come_down() {
        let m = map(FLAT);
        let mut plane = flying(30.0);
        plane.rig.body.pos[2] = 150.0;
        let impact = run(&mut plane, &m, None, 10.0);
        let b = plane.rig.body;
        // It lands on its wheels, gently enough not to crash, and stops.
        assert!(b.pos[1] < 1.5 && up(&plane)[1] > 0.99 && impact < 10.0, "{b:?} hit at {impact} m/s");
        assert!(b.speed() < 0.2, "{b:?}");
    }

    #[test]
    fn planes_brake_on_the_ground_and_never_reverse() {
        let m = map(FLAT);
        let mut plane = plane_at([0.0, 0.0, 150.0], 0.0);
        run(&mut plane, &m, fly(1.0, [0.0, 0.0, -1.0]), 1.0);
        let fast = plane.rig.body.speed();
        run(&mut plane, &m, fly(-1.0, [0.0, 0.0, -1.0]), 3.0);
        let b = plane.rig.body;
        assert!(fast > 5.0 && b.speed() < 0.05, "{fast} m/s, then {b:?}");
        assert!(dot(b.vel, fwd(&plane)) > -0.05);
    }
}
