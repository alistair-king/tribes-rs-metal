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
/// What stops an orbiting view.
const BLOCKING: [&str; 6] = [
    "Terrain",
    "Interior",
    "StaticShape",
    "Player",
    "Item",
    "Vehicle",
];

pub(super) struct Orbit {
    target: u32,
    distance: f32,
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
        let orbit = shape.orbit.as_ref().map(|o| (o.target, o.distance));
        let orbit = orbit.filter(|(target, _)| self.host.get(*target).is_some());
        let position = match orbit {
            Some((target, distance)) => self.behind(target, forward(rotation), distance),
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
    pub(super) fn behind(&mut self, target: u32, ahead: Vector, distance: f32) -> Vector {
        let mut from = center(self.world_box(target));
        from[2] += self.host.data_number(target, "cameraOffset");
        let to = std::array::from_fn(|i| from[i] - ahead[i] * distance);
        let mask = self.types(&BLOCKING);
        let crew = self.host.crew(target);
        match self.cast(from, to, mask, &crew) {
            Some(hit) => std::array::from_fn(|i| hit.point[i] + hit.normal[i] * RADIUS),
            None => to,
        }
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
        vm.host.set_transform(this(a), Transform::parse(&a[2]));
        vm.host.shape(this(a)).orbit = target.map(|target| Orbit {
            target,
            distance: to_float(&a[5]) as f32,
        });
        ().into()
    }),
];
