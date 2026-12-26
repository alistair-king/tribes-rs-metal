//! Locking on to a target, for weapons whose image is a seeker. Something
//! warm in front of the muzzle has to stay there for a while. A friendly
//! enemy beacon marks a point to lock on to.
use super::{
    methods::{add_rows, this, Row},
    shape::Health,
    space::center,
    Sim,
};
use crate::engine::{
    matrix::{self, Vector},
    vm::{number::to_float, Objects, Vm},
};

/// Original engine time in a tick, in seconds.
const STEP: f32 = 1. / 32.;
/// Ticks that a beacon has to stay in front of the muzzle.
const BEACON_TICKS: u32 = 8;
const WARM: [&str; 4] = ["Player", "Vehicle", "Turret", "Sensor"];
const BLOCKING: [&str; 4] = ["Terrain", "Interior", "Vehicle", "Player"];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Aim {
    #[default]
    None,
    Object(u32),
    Point(Vector),
}
#[derive(Default)]
pub(super) struct Lock {
    pub aim: Aim,
    /// What is in front of the muzzle, and for how many ticks.
    seen: Vec<(u32, u32)>,
}

impl Sim {
    pub(super) fn heat(&self, id: u32) -> f32 {
        self.shapes.get(&id).map_or(0., |shape| shape.heat)
    }
}

impl Vm<Sim> {
    /// One tick of searching. `data` is the seeker image, if there is one.
    pub(super) fn tick_lock(&mut self, id: u32, data: Option<u32>) {
        let Some(data) = data else {
            self.host.shape(id).lock = Lock::default();
            return;
        };
        let place = self.muzzle(id, 0).position;
        let ahead = self.muzzle_vector(id, 0);
        let found = self.lockable(id, data, place, ahead);
        let old = std::mem::take(&mut self.host.shape(id).lock.seen);
        let mut best: [Option<(f32, u32)>; 2] = [None; 2];
        let mut seen = Vec::new();
        let time = self.host.number(data, "seekTime");
        for (other, along) in found {
            let before = old.iter().find(|(id, _)| *id == other);
            let ticks = before.map_or(0, |(_, ticks)| *ticks) + 1;
            seen.push((other, ticks));
            let beacon = self.host.is_a(other, "BeaconObject");
            let ready = if beacon {
                ticks > BEACON_TICKS
            } else {
                // A cooler target takes longer.
                ticks as f32 * STEP >= (2. - self.host.heat(other)) * time
            };
            let best = &mut best[usize::from(beacon)];
            if ready && best.is_none_or(|(most, _)| along > most) {
                *best = Some((along, other));
            }
        }
        let aim = match best {
            [Some((_, target)), _] => Aim::Object(target),
            [_, Some((_, beacon))] => Aim::Point(self.host.position(beacon)),
            _ => Aim::None,
        };
        self.host.shape(id).lock = Lock { aim, seen };
    }
    /// Everything that can be locked on to from here, with the cosine of the
    /// angle to it.
    fn lockable(&mut self, id: u32, data: u32, from: Vector, ahead: Vector) -> Vec<(u32, f32)> {
        let n = |vm: &Self, name| vm.host.number(data, name);
        let (reach, coolest) = (n(self, "seekRadius"), n(self, "minSeekHeat"));
        let nearest = n(self, "minTargetingDistance");
        let narrow = (n(self, "maxSeekAngle") * 0.5).to_radians().cos();
        // A missile has to get there in time.
        let shot = self.host.text(data, "projectile");
        let range = self.host.find(&shot).map_or(f32::MAX, |shot| {
            self.host.number(shot, "lifetimeMS") * 0.001 * self.host.number(shot, "maxVelocity")
        });
        let (warm, blocking) = (self.types(&WARM), self.types(&BLOCKING));
        let around = [from.map(|n| n - reach), from.map(|n| n + reach)];
        let mut found = Vec::new();
        for other in self.host.space.placed.clone() {
            let beacon =
                self.host.is_a(other, "BeaconObject") && beacon_kind(&self.host, other) == 0;
            if other == id || !beacon && self.host.type_mask(other) & warm == 0 {
                continue;
            }
            // Beacons help their own side. Everything else has to be hostile.
            if self.host.targets.allied(id, other) != beacon {
                continue;
            }
            // Players can lock on without the help of sensors.
            let unseen = !beacon && !self.host.targets.shows(id, other);
            if unseen && !self.host.is_a(id, "Player") {
                continue;
            }
            let middle = if beacon {
                self.host.position(other)
            } else {
                if self.host.is_hidden(other)
                    || self.host.heat(other) < coolest
                    || self.host.shape(other).health == Health::Destroyed
                {
                    continue;
                }
                center(self.world_box(other))
            };
            let way: Vector = std::array::from_fn(|i| middle[i] - from[i]);
            let far = way.iter().map(|n| n * n).sum::<f32>().sqrt();
            let along = (0..3).map(|i| way[i] * ahead[i]).sum::<f32>() / far.max(f32::EPSILON);
            let inside = (0..3).all(|i| (around[0][i]..=around[1][i]).contains(&middle[i]));
            if !inside || far <= nearest || far > range || along < narrow {
                continue;
            }
            if beacon || self.cast(from, middle, blocking, &[id, other]).is_none() {
                found.push((other, along));
            }
        }
        found
    }
}

/// The kinds of beacons, by their number in messages. New ones are of the
/// first kind.
pub(super) const BEACONS: [&str; 3] = ["enemy", "friend", "vehicle"];
pub(super) fn beacon_kind(sim: &Sim, id: u32) -> usize {
    let kind = sim.text(id, "beaconType");
    let mut kinds = BEACONS.iter();
    let kind = kinds.position(|own| own.eq_ignore_ascii_case(&kind));
    kind.unwrap_or(0)
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
const CALLS: &[Row] = &[
    ("BeaconObject", "getBeaconType", |vm, a| {
        BEACONS[beacon_kind(&vm.host, this(a))].into()
    }),
    ("BeaconObject", "setBeaconType", |vm, a| {
        vm.host.set(this(a), "beaconType", &a[1]);
        ().into()
    }),
    ("", "setBeaconNames", |vm, a| {
        vm.host.screen.beacons = [0, 1, 2].map(|i| a[i].clone());
        ().into()
    }),
    ("ShapeBase", "isLocked", |vm, a| {
        (vm.host.shape(this(a)).lock.aim != Aim::None).into()
    }),
    ("ShapeBase", "getLockedTarget", |vm, a| {
        let aim = vm.host.shape(this(a)).lock.aim;
        match aim {
            Aim::Object(id) if vm.host.get(id).is_some() => id.into(),
            _ => 0.into(),
        }
    }),
    ("ShapeBase", "getLockedPosition", |vm, a| {
        let point = match vm.host.shape(this(a)).lock.aim {
            Aim::Point(point) => point,
            _ => [0.; 3],
        };
        matrix::print(&point).into()
    }),
    ("ShapeBase", "setLockedTarget", |vm, a| {
        let target = vm.host.find(&a[1]);
        vm.host.shape(this(a)).lock.aim = target.map_or(Aim::None, Aim::Object);
        (target.is_some() || to_float(&a[1]) == 0.).into()
    }),
    ("ShapeBase", "setHeat", |vm, a| {
        let heat = to_float(&a[1]) as f32;
        vm.host.shape(this(a)).heat = heat.clamp(0., 1.);
        ().into()
    }),
    ("ShapeBase", "getHeat", |vm, a| {
        f64::from(vm.host.heat(this(a))).into()
    }),
];
