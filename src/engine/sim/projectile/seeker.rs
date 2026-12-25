//! Guided shots. The scripts say what to follow. A flare can draw a missile
//! away from an object.
use super::*;
use crate::engine::{
    sim::{
        lock::Aim,
        methods::{add_rows, this, Row},
        space::center,
    },
    vm::Objects,
};

/// A missile that flies past its target goes off within this distance.
const PROXIMITY: f32 = 10.;
/// Cosine of an angle too small to correct.
const STRAIGHT: f32 = 0.99985;
/// Milliseconds are whole ticks here.
const STEP: f32 = TICK as f32 * 0.001;

pub(super) struct Seeker {
    pub velocity: Vector,
    /// The part of the shooter's velocity that it keeps.
    pub drift: Vector,
    pub aim: Aim,
    /// What it returns to after a flare.
    first: Option<u32>,
}

fn unit(v: Vector) -> Vector {
    let far = length(v);
    if far > 0.0001 {
        v.map(|n| n / far)
    } else {
        [0., 0., 1.]
    }
}
/// Turn towards a direction by at most an angle.
fn turned(v: Vector, towards: Vector, most: f32) -> Vector {
    let ahead = unit(v);
    let along = dot(ahead, towards).clamp(-1., 1.);
    let angle = along.acos().min(most);
    let side = unit(sum(towards, ahead, -along));
    let speed = length(v);
    std::array::from_fn(|i| (ahead[i] * angle.cos() + side[i] * angle.sin()) * speed)
}

impl Seeker {
    pub fn new(direction: Vector, speed: f32, drift: Vector) -> Self {
        // Only as much of the shooter's velocity as points ahead.
        let kept = length(drift);
        let part = if kept > 0. {
            (dot(drift, direction).abs()).trunc() / kept
        } else {
            0.
        };
        let drift = drift.map(|n| n * part);
        Self {
            velocity: sum(drift, direction, speed),
            drift,
            aim: Aim::None,
            first: None,
        }
    }
}

impl Sim {
    fn seeker(&mut self, id: u32) -> Option<&mut Seeker> {
        match &mut self.shots.get_mut(&id)?.flight {
            Flight::Seeking(seeker) => Some(seeker),
            _ => None,
        }
    }
    /// The missiles that follow an object.
    pub(in crate::engine::sim) fn followers(&self, target: u32) -> usize {
        let follows = |shot: &&Shot| {
            matches!(&shot.flight, Flight::Seeking(s) if s.aim == Aim::Object(target))
                && !shot.exploded
        };
        self.shots.values().filter(follows).count()
    }
    fn nearest_flare(&self, from: Vector, velocity: Vector, data: u32) -> Option<u32> {
        let far = self.number(data, "flareDistance");
        let angle = self.number(data, "flareAngle").to_radians();
        let flares = &self.get(self.find("FlareSet")?)?.members;
        let mut best = (far, None);
        for &flare in flares {
            if !self.is_a(flare, "FlareProjectile") || self.followers(flare) > 0 {
                continue;
            }
            let way = sum(self.position(flare), from, -1.);
            if length(way) < best.0 && dot(unit(way), unit(velocity)) > angle.cos() {
                best = (length(way), Some(flare));
            }
        }
        best.1
    }
}

impl Vm<Sim> {
    /// Where the missile is headed, if anywhere.
    fn destination(&mut self, id: u32, data: u32) -> Option<Vector> {
        let from = self.host.position(id);
        let seeker = self.host.seeker(id)?;
        let (aim, first, velocity) = (seeker.aim, seeker.first, seeker.velocity);
        if let Aim::Point(point) = aim {
            return Some(point);
        }
        let mut target = match aim {
            Aim::Object(target) => Some(target),
            _ => return None,
        };
        target = target.filter(|t| self.host.get(*t).is_some());
        target = target.or(first.filter(|t| self.host.get(*t).is_some()));
        if target.is_some() && target == first {
            target = self.host.nearest_flare(from, velocity, data).or(target);
        }
        self.host.seeker(id)?.aim = target.map_or(Aim::None, Aim::Object);
        Some(center(self.world_box(target?)))
    }
    /// The velocity after steering, and whether the target is still ahead.
    fn steer(&mut self, id: u32, data: u32, velocity: Vector, to: Vector) -> (Vector, bool) {
        let n = |vm: &Self, name| vm.host.number(data, name);
        let from = self.host.position(id);
        let way = sum(to, from, -1.);
        let (ahead, wanted) = (unit(velocity), unit(way));
        let along = dot(ahead, wanted);
        let mut result = velocity;
        if along < STRAIGHT {
            let mut most = (n(self, "turningSpeed") * STEP).to_radians();
            // Something cold cannot be followed. Heat hardly matters
            // otherwise, as the original compares degrees with radians.
            if let Some(Aim::Object(target)) = self.host.seeker(id).map(|s| s.aim) {
                most = most.min(n(self, "turningSpeed") * self.host.heat(target));
            }
            result = turned(velocity, wanted, most);
        }
        let scan = n(self, "terrainScanAhead");
        if scan > 0. && self.must_climb(data, from, to, unit(result), scan) {
            let most = (n(self, "terrainAvoidanceSpeed") * STEP).to_radians();
            result = turned(result, [0., 0., 1.], most);
        }
        (result, along >= 0.)
    }
    /// Whether the ground is in the way soon.
    fn must_climb(
        &mut self,
        data: u32,
        from: Vector,
        to: Vector,
        ahead: Vector,
        scan: f32,
    ) -> bool {
        let terrain = self.types(&["Terrain"]);
        let near = length(sum(to, from, -1.)) < self.host.number(data, "terrainAvoidanceRadius");
        if near && self.cast(from, to, terrain, &[]).is_none() {
            return false;
        }
        let low = [0., 0., -self.host.number(data, "terrainHeightFail")];
        let end = sum(sum(from, ahead, scan), low, 1.);
        self.cast(from, end, terrain, &[]).is_some()
            || self.cast(from, sum(from, low, 1.), terrain, &[]).is_some()
    }

    pub(super) fn seek(&mut self, id: u32) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let n = |vm: &Self, name| vm.host.number(data, name);
        let from = self.host.position(id);
        let ticks = self.host.shots[&id].ticks;
        let Some(mut velocity) = self.host.seeker(id).map(|s| s.velocity) else {
            return;
        };
        let back = |v: Vector| unit(v).map(|n| -n);
        if ticks >= n(self, "lifetimeMS") as u32 / TICK {
            return self.burst(id, from, back(velocity));
        }
        match self.destination(id, data) {
            Some(to) => {
                let ahead;
                (velocity, ahead) = self.steer(id, data, velocity, to);
                if !ahead && length(sum(to, from, -1.)) < PROXIMITY {
                    return self.burst(id, from, back(velocity));
                }
            }
            None => {
                if let Some(seeker) = self.host.seeker(id) {
                    seeker.aim = Aim::None;
                }
            }
        }
        // It coasts until its engine starts.
        let started = ticks >= n(self, "flechetteDelayMs") as u32 / TICK;
        if started && length(velocity) < n(self, "maxVelocity") {
            let drift = self.host.seeker(id).map_or([0.; 3], |s| s.drift);
            let own = unit(sum(velocity, drift, -1.));
            velocity = sum(velocity, own, n(self, "acceleration") * STEP);
        }
        if let Some(seeker) = self.host.seeker(id) {
            seeker.velocity = velocity;
        }
        let to = sum(from, velocity, STEP);
        let splashes = self.host.is_on(data, "explodeOnWaterImpact");
        let mut mask = self.types(&FIXED) | self.types(&MOVING);
        if splashes {
            mask |= self.types(&["Water"]);
        }
        let source = self.host.numbered(id, "sourceObject");
        let Some(hit) = self.cast(from, to, mask, source.as_slice()) else {
            return self.host.set_position(id, to);
        };
        let wet = splashes && self.cast_surface(from, to).is_some();
        self.host.set_position(id, hit.point);
        if self.host.mirrored || started && !wet {
            self.burst(id, hit.point, hit.normal);
        } else if let Some(shot) = self.host.shots.get_mut(&id) {
            // A dud.
            (shot.exploded, shot.last) = (true, ticks + LINGER_TICKS);
        }
    }
    fn burst(&mut self, id: u32, point: Vector, normal: Vector) {
        // A message will say so.
        if self.host.mirrored {
            return;
        }
        if let Some(shot) = self.host.shots.get_mut(&id) {
            shot.last = shot.ticks + LINGER_TICKS;
        }
        self.explode(id, point, normal, false);
    }
}

fn follow(vm: &mut Vm<Sim>, id: u32, aim: Aim) {
    if let Some(seeker) = vm.host.seeker(id) {
        seeker.aim = aim;
        seeker.first = match aim {
            Aim::Object(target) => Some(target),
            _ => None,
        };
    }
}
pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
const CALLS: &[Row] = &[
    ("SeekerProjectile", "setObjectTarget", |vm, a| {
        // An unknown target changes nothing.
        if let Some(target) = vm.host.find(&a[1]) {
            follow(vm, this(a), Aim::Object(target));
        }
        ().into()
    }),
    ("SeekerProjectile", "setPositionTarget", |vm, a| {
        let point = crate::engine::matrix::numbers(&a[1]);
        follow(vm, this(a), Aim::Point(point));
        ().into()
    }),
    ("SeekerProjectile", "setNoTarget", |vm, a| {
        follow(vm, this(a), Aim::None);
        ().into()
    }),
];
