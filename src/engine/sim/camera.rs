//! Observer cameras: free flight, or a view that circles something.
use super::{
    input::Move,
    methods::{add_rows, this, Row},
    space::{center, forward},
    Sim,
};
use crate::engine::{
    boot::TICK,
    matrix::{self, Transform, Vector},
    vm::{number::to_float, Objects, Vm},
};
use std::f32::consts::TAU;

const SPEED: &str = "Camera::movementSpeed";
const DEFAULT_SPEED: f32 = 40.;
const MAX_PITCH: f32 = 1.3962;
/// Space to keep between the view and a wall.
const RADIUS: f32 = 0.05;
const AHEAD: f32 = 2.5;
/// What stops an orbiting view.
const BLOCKING: [&str; 6] = [
    "Terrain",
    "Interior",
    "StaticShape",
    "Player",
    "Item",
    "Vehicle",
];

/// What a view circles.
#[derive(Clone, Copy)]
pub(super) struct Orbit {
    pub target: Option<u32>,
    /// Where that is, or was at last.
    pub point: Vector,
    /// The original stays at the furthest distance less the nearest.
    pub distance: f32,
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    vm.set_global(SPEED, f64::from(DEFAULT_SPEED));
    add_rows(vm, CALLS);
}

impl Vm<Sim> {
    pub(super) fn tick_camera(&mut self, id: u32, input: Move) {
        let place = self.host.transform(id);
        let ahead = forward(place.rotation);
        let shape = self.host.shape(id);
        shape.pitch = (-ahead[2]).clamp(-1., 1.).asin() + input.pitch;
        shape.pitch = shape.pitch.clamp(-MAX_PITCH, MAX_PITCH);
        shape.yaw = (ahead[0].atan2(ahead[1]) + input.yaw).rem_euclid(TAU);
        let rotation = matrix::multiply(
            matrix::rotation([0., 0., 1.], shape.yaw),
            matrix::rotation([1., 0., 0.], shape.pitch),
        );
        let position = match shape.orbit {
            Some(_) => self.orbiting(id, rotation),
            None => {
                let faster = input.triggers[0] || input.triggers[1];
                let speed = to_float(&self.global(SPEED)) as f32;
                let step = speed * if faster { 2. } else { 1. } * TICK as f32 / 1000.;
                let by = matrix::apply(rotation, input.axes.map(|n| n * step));
                matrix::add(place.position, by)
            }
        };
        self.host
            .set_transform(id, Transform { position, rotation });
    }
    /// Where a camera that circles something is, for the way it looks.
    pub(super) fn orbiting(&mut self, id: u32, rotation: matrix::Rotation) -> Vector {
        let mut orbit = self.host.shape(id).orbit.expect("an orbit");
        orbit.target = orbit.target.filter(|id| self.host.get(*id).is_some());
        if let Some(target) = orbit.target {
            orbit.point = center(self.world_box(target));
        }
        self.host.shape(id).orbit = Some(orbit);
        self.back_off(orbit.target, orbit.point, forward(rotation), orbit.distance)
    }
    pub(super) fn behind(&mut self, target: u32, ahead: Vector, distance: f32) -> Vector {
        let mut from = center(self.world_box(target));
        from[2] += self.host.data_number(target, "cameraOffset");
        self.back_off(Some(target), from, ahead, distance)
    }
    fn back_off(
        &mut self,
        target: Option<u32>,
        from: Vector,
        ahead: Vector,
        distance: f32,
    ) -> Vector {
        let at = |distance: f32| std::array::from_fn(|i| from[i] - ahead[i] * distance);
        let mask = self.types(&BLOCKING);
        let crew = target.map_or_else(Vec::new, |target| self.host.crew(target));
        let dot = |a: Vector, b: Vector| (0..3).map(|i| a[i] * b[i]).sum::<f32>();
        // Look further than it goes, to keep off walls that are close to it.
        let hit = self.cast(from, at(distance * AHEAD), mask, &crew);
        let facing = hit.map(|hit| (hit.point, dot(hit.normal, ahead)));
        at(match facing.filter(|(_, facing)| *facing > 0.01) {
            Some((point, facing)) => {
                let gap = dot(std::array::from_fn(|i| from[i] - point[i]), ahead);
                (gap - RADIUS / facing).min(distance).max(0.)
            }
            None => distance,
        })
    }
}

const CALLS: &[Row] = &[
    ("Camera", "getPosition", |vm, a| {
        vm.host.text(this(a), "position").into()
    }),
    ("Camera", "setFlyMode", |vm, a| {
        vm.host.shape(this(a)).orbit = None;
        ().into()
    }),
    // Object, transform, nearest, furthest and current distance.
    ("Camera", "setOrbitMode", |vm, a| {
        let target = vm.host.find(&a[1]);
        let place = Transform::parse(&a[2]);
        vm.host.set_transform(this(a), place);
        vm.host.shape(this(a)).orbit = Some(Orbit {
            target,
            point: place.position,
            distance: (to_float(&a[4]) - to_float(&a[3])) as f32,
        });
        ().into()
    }),
];
