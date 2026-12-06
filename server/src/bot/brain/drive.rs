//! A bot in a vehicle. It sees all round from inside one, and passengers get
//! straight out, since there's nothing for them to do.
//!
//! Cars and tanks drive along a nav route that never jumps, steering for the
//! furthest node ahead that something its width can drive straight to, and
//! back up when they get stuck. A car runs down anyone on foot it sees. A
//! tank stops to shoot whoever it sees in range, its turret following its
//! aim as a person's does, and drives closer to anyone further off.
//!
//! A plane takes off down whatever's in front of it and flies about between
//! points high over the map. It dives at anyone it sees, firing once the
//! line from one of its guns is on them, and pulls up when they're close or
//! the ground is.
//!
//! It gets out when it's stuck, on its side or roof, nearly destroyed, or
//! once it's driven a while with nothing going on.

use super::*;

/// A bot gets out after between these many ticks once nothing's going on.
const RIDE_TICKS: [u32; 2] = [30 * SECOND, 90 * SECOND];
/// Times stuck before it gives up and gets out.
const GIVE_UP: u32 = 8;
/// Slower than this (m/s) with the throttle on is stuck.
const STOPPED: f32 = 1.0;
/// Close enough to a route node to head for the next (m).
const REACHED: f32 = 3.0;
/// Furthest it looks along its route for a node to head straight for (m).
const LOOK_AHEAD: f32 = 25.0;
/// Destinations closer than this aren't worth driving to (m).
const MIN_TRIP: f32 = 30.0;
const TRIP_TICKS: u32 = 40 * SECOND;
/// A tank stops to shoot targets this close (m).
const TANK_RANGE: f32 = 60.0;
/// The most the ground may fall away from one metre to the next ahead of a
/// car or tank (m).
const STEP_DROP: f32 = 1.0;
/// Fastest it drives (m/s) with nobody to run down, since hitting the map
/// faster than 10 m/s does damage.
const CRUISE_SPEED: f32 = 14.0;
/// How hard it counts on braking (m/s²), to stop short of a wall.
const BRAKING: f32 = 6.0;
/// A plane cruises this high over the ground (m), and pulls up below
/// `FLOOR` or when it'd hit something within `SAFE_SECS` going straight on.
const CRUISE: f32 = 50.0;
const FLOOR: f32 = 8.0;
const SAFE_SECS: f32 = 1.0;
/// It breaks off a dive this close to its target (m), and climbs away for
/// `CLIMB_TICKS`, at `CLIMB` radians up.
const BREAK_OFF: f32 = 20.0;
const CLIMB_TICKS: u32 = 3 * SECOND;
const CLIMB: f32 = 0.4;
/// Going this fast (m/s) on the ground, a plane lifts its nose.
const ROTATE: f32 = 18.0;
/// Waypoints are this far in from the bounds, as a share of the map.
const INSET: f32 = 0.2;
const WAYPOINT_TICKS: u32 = 25 * SECOND;

#[derive(Default)]
pub(super) struct Drive {
    /// When it got in; None on foot.
    since: Option<u32>,
    /// It gets out after this tick, once nothing's going on.
    until: u32,
    /// The nav node it's driving to, until the tick after.
    goal: Option<(u32, u32)>,
    /// The way there, and the node it's on its way to.
    route: Vec<u32>,
    next: usize,
    /// Since when it's been stopped with the throttle on.
    stopped_since: Option<u32>,
    /// Backing up until this tick.
    reverse_until: u32,
    stucks: u32,
    /// A plane climbing away after a dive, until this tick.
    climb_until: u32,
    /// Where a plane's flying to, until the tick after.
    waypoint: Option<(Vec3, u32)>,
    /// It looks for somewhere new to drive no sooner than this, after
    /// finding nowhere.
    trip_at: u32,
}

impl Drive {
    pub(super) fn riding(&self) -> bool {
        self.since.is_some()
    }

    /// Notes getting stuck. It finds the way again from wherever it backs up
    /// to, and every other time tries somewhere else.
    fn stuck(&mut self) {
        self.stucks += 1;
        self.route.clear();
        if self.stucks.is_multiple_of(2) {
            self.goal = None;
        }
    }
}

impl Brain {
    /// The input for a tick in a vehicle.
    pub(super) fn ride(&mut self, me: &EntityState, map: &Map) -> Input {
        let tick = self.tick;
        if !self.drive.riding() {
            let until = tick + self.rng.range(RIDE_TICKS[0], RIDE_TICKS[1]);
            self.drive = Drive { since: Some(tick), until, ..Default::default() };
            self.forget_plans();
        }
        let Some((v, vel)) = me.vehicle.and_then(|v| self.vehicle(v)).map(|v| (v.now, v.vel)) else {
            return self.output([0.0; 2], 0);
        };
        if me.seat != 0 || self.time_to_get_out(&v, vel) {
            self.target = None;
            let b = self.press(BTN_INTERACT);
            return self.output([0.0; 2], b);
        }
        let stats = v.kind.stats();
        let eye = match stats.gun.as_ref().and_then(|g| g.turret.as_ref()) {
            Some(t) => add(v.pos, vehicle::rotate(v.rot, t.pivot)),
            None => add(v.pos, vehicle::rotate(v.rot, [0.0, 1.0, 0.0])),
        };
        let range = stats.gun.as_ref().map_or(Weapon::Pistol, |g| g.weapon).stats().range;
        // A car can only run people over.
        self.perceive(map, eye, PI, range, v.kind != VehicleKind::Car);
        let target = if self.skill.fights { self.choose_target(me) } else { None };
        match v.kind {
            VehicleKind::Plane => self.fly(map, &v, vel, target),
            _ => self.drive_on(map, &v, vel, eye, target),
        }
    }

    /// True if it should get out of `v`, going at `vel`: it can't drive it,
    /// it's given up getting anywhere, or it's stopped on its side or roof,
    /// nearly destroyed, or with nothing to do and time up.
    fn time_to_get_out(&self, v: &VehicleState, vel: Vec3) -> bool {
        let d = &self.drive;
        let slow = len(vel) < 3.0;
        let can = match v.kind {
            VehicleKind::Plane => self.skill.flies,
            _ => self.skill.drives,
        };
        let upright = vehicle::rotate(v.rot, [0.0, 1.0, 0.0])[1] > 0.3;
        let wrecked = self.skill.canny && v.health < v.kind.stats().health / 5;
        let bored = self.tick >= d.until && self.target.is_none();
        !can || d.stucks >= GIVE_UP || slow && (!upright || wrecked || bored)
    }

    /// A car or tank: run down or shoot whoever's in sight, or else drive
    /// somewhere.
    fn drive_on(&mut self, map: &Map, v: &VehicleState, vel: Vec3, eye: Vec3, target: Option<u8>) -> Input {
        let tank = v.kind == VehicleKind::Tank;
        let fwd = vehicle::rotate(v.rot, [0.0, 0.0, -1.0]);
        let speed = dot(vel, fwd);
        let ground = sub(v.pos, [0.0, v.kind.stats().ride_height, 0.0]);
        let fighting = target.and_then(|t| self.visible(t).map(|pos| (t, pos)));
        let (dest, last) = match fighting {
            Some((_, pos)) if tank && flat_dist(pos, v.pos) < TANK_RANGE => (None, false),
            // Where they'll be when it gets there.
            Some((t, pos)) if !tank => {
                let lead = (flat_dist(pos, v.pos) / speed.max(8.0)).min(1.5);
                (Some(add(pos, scale(self.players[t as usize].as_ref().map_or([0.0; 3], |s| s.vel), lead))), false)
            }
            _ => {
                let chase = fighting.map(|(_, pos)| pos).or(self.alert.map(|a| a.pos));
                self.route_point(map, ground, vehicle_half_width(v.kind), chase)
            }
        };
        let ramming = fighting.is_some() && !tank;
        let mut turn_round = false;
        let (mut steer, mut throttle) = match dest {
            Some(p) => {
                let off = wrap(yaw_of(sub(p, v.pos)) - yaw_of(fwd));
                // A car with where it's going behind it backs round first,
                // if there's room.
                turn_round = !tank && off.abs() > 1.6 && speed < 3.0;
                let mut throttle = match off.abs() {
                    // A tank turns on the spot.
                    a if tank && a > 0.8 => 0.0,
                    a if a > 1.2 => 0.5,
                    a if a > 0.4 && speed > 10.0 => 0.0,
                    _ if speed > CRUISE_SPEED && !ramming => 0.0,
                    _ => 1.0,
                };
                // Slow down onto the end of the trip rather than overshoot.
                if last {
                    throttle *= (flat_dist(p, v.pos) / 10.0).min(1.0);
                }
                ((-off * 2.0).clamp(-1.0, 1.0), throttle)
            }
            None => (0.0, 0.0),
        };
        let level = len([fwd[0], 0.0, fwd[2]]).max(1e-3);
        let level = [fwd[0] / level, 0.0, fwd[2] / level];
        let (half, long) = (vehicle_half_width(v.kind), vehicle_half_length(v.kind));
        turn_round = turn_round && !ledge(map, ground, scale(level, -1.0), long + 2.0, half);
        // Brake for a wall it'd hit otherwise.
        let stop = speed * speed / (2.0 * BRAKING) + 2.0;
        if speed > 8.0 {
            let ahead = scale([vel[0], 0.0, vel[2]], 1.0 / len([vel[0], 0.0, vel[2]]).max(1e-3));
            let nose = add(add(ground, [0.0, 0.6, 0.0]), scale(level, long));
            if map.raycast(nose, ahead, stop) < stop {
                throttle = -1.0;
            }
        }
        let tick = self.tick;
        let d = &mut self.drive;
        if turn_round && tick >= d.reverse_until {
            d.reverse_until = tick + SECOND;
        }
        if tick < d.reverse_until {
            // Front wheels turn a car the other way going backwards.
            (steer, throttle) = (if tank { steer } else { -steer }, -1.0);
        } else if throttle > 0.0 && speed.abs() < STOPPED {
            let since = *d.stopped_since.get_or_insert(tick);
            if tick.wrapping_sub(since) > SECOND {
                d.reverse_until = tick + SECOND;
                d.stopped_since = None;
                d.stuck();
            }
        } else {
            d.stopped_since = None;
        }
        // Never off a ledge, going either way. Forward to one, it brakes and
        // backs up; backing up to one, it stops.
        let braking = long + 1.0 + speed.max(0.0).powi(2) / (2.0 * BRAKING);
        if throttle > 0.0 && ledge(map, ground, level, braking, half) {
            // Usually it just came at a ramp or a gap at an angle: back up
            // and try again the same way.
            (throttle, d.reverse_until) = (-1.0, tick + SECOND);
            d.stucks += 1;
        } else if throttle < 0.0 && speed < 0.5 && ledge(map, ground, scale(level, -1.0), long + 2.0, half) {
            (throttle, d.reverse_until) = (if speed < -0.5 { 1.0 } else { 0.0 }, tick);
        }

        let mut buttons = 0;
        match fighting {
            Some((t, _)) if tank => {
                let speed = v.kind.stats().gun.as_ref().map_or(ROCKET_SPEED, |g| g.rocket_speed);
                // Its own rockets' blasts hurt it too.
                let clear = SPLASH_RADIUS + vehicle_half_width(v.kind) + 1.0;
                if self.aim_at(map, eye, t, Some(speed), clear) {
                    buttons |= BTN_FIRE;
                }
            }
            _ => {
                let ahead = dest.map_or([0.0; 2], |p| {
                    let (dx, dz) = (p[0] - v.pos[0], p[2] - v.pos[2]);
                    let l = dx.hypot(dz).max(1e-3);
                    [dx / l, dz / l]
                });
                self.look_around(eye, ahead);
            }
        }
        self.drift();
        self.input(steer, throttle, buttons)
    }

    /// Where to steer for along the route to the trip's end, which is near
    /// `chase` if given, and whether it's the end. None with nowhere to go.
    /// `half` is how far the vehicle reaches to each side.
    fn route_point(&mut self, map: &Map, ground: Vec3, half: f32, chase: Option<Vec3>) -> (Option<Vec3>, bool) {
        let Some(nav) = self.nav.clone() else { return (None, false) };
        let Some(from) = nav.nearest(ground) else { return (None, false) };
        let tick = self.tick;
        if let Some(c) = chase
            && tick >= self.drive.trip_at
            && let Some(node) = nav.nearest(c)
            && self.drive.goal.is_none_or(|(g, _)| flat_dist(nav.pos(g), c) > REACHED * 2.0)
        {
            self.drive.goal = Some((node, tick + TRIP_TICKS));
            self.drive.route.clear();
        }
        if self.drive.goal.is_none_or(|(_, until)| tick >= until) && tick >= self.drive.trip_at {
            self.drive.goal = self.trip(&nav, from, ground).map(|n| (n, tick + TRIP_TICKS));
            self.drive.route.clear();
            if self.drive.goal.is_none() {
                self.drive.trip_at = tick + SECOND;
                self.drive.stucks += 1;
            }
        }
        let Some((goal, _)) = self.drive.goal else { return (None, false) };
        let d = &mut self.drive;
        if d.route.is_empty() {
            match nav.drive_path(from, goal) {
                Some(route) => (d.route, d.next) = (route, 0),
                None => {
                    d.goal = None;
                    d.trip_at = tick + SECOND;
                    d.stucks += 1;
                    return (None, false);
                }
            }
        }
        while d.next < d.route.len() && flat_dist(ground, nav.pos(d.route[d.next])) < REACHED {
            d.next += 1;
        }
        if d.next >= d.route.len() {
            d.goal = None;
            d.stucks = 0;
            return (None, false);
        }
        let ahead = d.route[d.next + 1..].iter().take(60).map(|&n| nav.pos(n));
        let open: Vec<Vec3> =
            ahead.take_while(|&p| flat_dist(ground, p) <= LOOK_AHEAD && wide_open(map, ground, p, half)).collect();
        // The furthest of those with no drop on the way, like off the side
        // of a ramp. Checking the ground costs more, so it's checked last.
        let skip = (1..=open.len()).rev().find(|&k| !ledge_on_way(map, ground, open[k - 1], half)).unwrap_or(0);
        let aim = d.next + skip;
        (Some(nav.pos(d.route[aim])), aim + 1 == d.route.len())
    }

    /// Somewhere a fair way off to drive to, with a way there.
    fn trip(&mut self, nav: &Nav, from: u32, ground: Vec3) -> Option<u32> {
        let mut best = None;
        for _ in 0..12 {
            let node = self.rng.range(0, nav.nodes.len().max(1) as u32 - 1);
            let n = nav.nodes.get(node as usize)?;
            if !n.reachable || !n.roomy || flat_dist(n.pos, ground) < MIN_TRIP {
                continue;
            }
            if nav.drive_path(from, node).is_some() {
                best = Some(node);
                break;
            }
        }
        best
    }

    /// A plane: take off, then dive at whoever's in sight or fly about.
    fn fly(&mut self, map: &Map, v: &VehicleState, vel: Vec3, target: Option<u8>) -> Input {
        let tick = self.tick;
        let fwd = vehicle::rotate(v.rot, [0.0, 0.0, -1.0]);
        let heading = yaw_of(fwd);
        let speed = len(vel);
        let height = map.raycast(v.pos, [0.0, -1.0, 0.0], 1000.0);
        let grounded = height < v.kind.stats().ride_height + 0.4;
        let ahead = if speed > 1.0 { scale(vel, 1.0 / speed) } else { fwd };
        let look = speed * SAFE_SECS + 5.0;
        let danger = !grounded && (height < FLOOR || map.raycast(v.pos, ahead, look) < look);
        let climb = [heading, CLIMB];
        let (mut buttons, mut throttle) = (0, 1.0);
        if grounded && speed < ROTATE + 4.0 {
            // Down the runway, nose up once it's going fast enough.
            self.turn([heading, if speed > ROTATE { CLIMB } else { 0.0 }], 20.0, 30.0);
            let d = &mut self.drive;
            if speed < STOPPED {
                let since = *d.stopped_since.get_or_insert(tick);
                if tick.wrapping_sub(since) > 2 * SECOND {
                    d.stopped_since = None;
                    d.stucks += 1;
                }
            } else {
                d.stopped_since = None;
            }
        } else if danger || tick < self.drive.climb_until && height < CRUISE {
            self.turn(climb, self.skill.turn, 6.7);
        } else if let Some(t) = target.filter(|&t| self.visible(t).is_some()) {
            // Steer one gun's line onto them: the left one, out on the wing.
            let left = v.kind.stats().gun.as_ref().map_or([0.0; 3], |g| g.muzzles[0]);
            let muzzle = add(v.pos, vehicle::rotate(v.rot, left));
            let s = self.players[t as usize].as_ref().unwrap();
            let [body, top] = self.marks(&s.now, s.now.pos);
            let (mark, radius) = if s.now.vehicle.is_some() { body } else { top };
            let to = sub(mark, muzzle);
            let dist = len(to).max(1.0);
            let want = [yaw_of(to), pitch_of(to)];
            // The nose trails its aim while they sweep across the view, so
            // aim past them by as much as it's behind.
            let behind = [wrap(want[0] - heading), want[1] - pitch_of(fwd)].map(|a| a.clamp(-0.15, 0.15));
            self.last_mark = None;
            self.turn([want[0] + behind[0], want[1] + behind[1]], self.skill.turn, self.skill.snap);
            let off = dot(fwd, scale(to, 1.0 / dist)).clamp(-1.0, 1.0).acos();
            if off < 0.01 + radius / dist * self.skill.tolerance && dist < Weapon::Rifle.stats().range {
                buttons |= BTN_FIRE;
            }
            if dist < BREAK_OFF.max(speed * 0.5) || height < FLOOR + 4.0 {
                self.drive.climb_until = tick + CLIMB_TICKS;
            }
            // Half power in the dive, for longer on target.
            throttle = 0.0;
        } else {
            let wp = match self.drive.waypoint {
                Some((p, until)) if tick < until && flat_dist(p, v.pos) > 40.0 => p,
                _ => {
                    let p = self.waypoint(map);
                    self.drive.waypoint = Some((p, tick + WAYPOINT_TICKS));
                    p
                }
            };
            // Toward trouble, if there's any.
            let to = self.alert.map_or(wp, |a| [a.pos[0], wp[1], a.pos[2]]);
            let off = sub(to, v.pos);
            self.turn([yaw_of(off), pitch_of(off).clamp(-0.3, 0.35)], self.skill.look, 6.7);
        }
        self.drift();
        self.input(0.0, throttle, buttons)
    }

    /// A point well inside the bounds, CRUISE over the ground there.
    fn waypoint(&mut self, map: &Map) -> Vec3 {
        let [x0, z0, x1, z1] = map.bounds;
        let x = x0 + (x1 - x0) * self.rng.between(INSET, 1.0 - INSET);
        let z = z0 + (z1 - z0) * self.rng.between(INSET, 1.0 - INSET);
        let top = 200.0;
        let ground = top - map.raycast([x, top, z], [0.0, -1.0, 0.0], top);
        [x, ground + CRUISE, z]
    }
}

/// How far a vehicle's boxes reach ahead of its centre (m).
fn vehicle_half_length(kind: VehicleKind) -> f32 {
    kind.stats().boxes.iter().map(|b| -b.centre[2] + b.half[2]).fold(0.0, f32::max)
}

/// True if something `half` either side of the line from `from` to `to`
/// (points on the ground), with a little room to spare, gets there with
/// nothing in the way, down to about the height of its underside.
fn wide_open(map: &Map, from: Vec3, to: Vec3, half: f32) -> bool {
    let d = [to[0] - from[0], 0.0, to[2] - from[2]];
    let l = len(d);
    if l < 1e-3 {
        return true;
    }
    let side = scale([-d[2] / l, 0.0, d[0] / l], half + 0.4);
    [-1.0, 0.0, 1.0].into_iter().all(|k| {
        let a = add(add(from, scale(side, k)), [0.0, 0.4, 0.0]);
        let b = add(add(to, scale(side, k)), [0.0, 0.4, 0.0]);
        let ray = sub(b, a);
        let dist = len(ray);
        map.raycast(a, scale(ray, 1.0 / dist), dist) >= dist - 0.05
    })
}

/// True if the ground drops away somewhere between `from` and `to`, across
/// a vehicle's width and a little more.
fn ledge_on_way(map: &Map, from: Vec3, to: Vec3, half: f32) -> bool {
    let d = [to[0] - from[0], 0.0, to[2] - from[2]];
    let l = len(d);
    l > 1e-3 && ledge(map, from, scale(d, 1.0 / l), l, half + 0.4)
}

/// True if the ground drops away more than a vehicle should go off within
/// `reach` along `dir` from `ground`, anywhere across its width (`half`
/// either side). A slope comes down a little at a time, so it doesn't count.
fn ledge(map: &Map, ground: Vec3, dir: Vec3, reach: f32, half: f32) -> bool {
    let side = [-dir[2] * half, 0.0, dir[0] * half];
    [-1.0, 0.0, 1.0].into_iter().any(|k| {
        let mut last = ground[1];
        let mut d = 1.0;
        while d <= reach {
            let p = add(add(ground, scale(dir, d)), scale(side, k));
            let top = last + 1.5;
            let y = top - map.raycast([p[0], top, p[2]], [0.0, -1.0, 0.0], top);
            if last - y > STEP_DROP {
                return true;
            }
            last = y;
            d += 1.0;
        }
        false
    })
}
