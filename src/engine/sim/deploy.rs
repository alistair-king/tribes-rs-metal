//! Room for things that players put on floors and walls.
use super::{
    methods::{add_rows, this, Row},
    space::center,
    Sim,
};
use crate::engine::{
    matrix::{self, Transform, Vector},
    vm::{
        number::{to_float, to_int},
        Vm,
    },
};
use std::f32::consts::TAU;

/// The share of an object's box that has to be free.
const FREE: f32 = 0.8;
/// Points around an object that need ground, and how far above and below its
/// base they reach.
const POINTS: u32 = 8;
const DEPTH: f32 = 0.2;
/// How uneven the ground may be, for each metre from the middle.
const UNEVEN: f32 = 0.13;

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

fn cross(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        a[j] * b[k] - a[k] * b[j]
    })
}
fn unit(v: Vector) -> Vector {
    let length = v.iter().map(|n| n * n).sum::<f32>().sqrt();
    v.map(|n| n / length.max(f32::EPSILON))
}
/// Stand on a surface with this normal.
fn upright(position: &str, normal: &str) -> Transform {
    let z = unit(matrix::numbers(normal));
    let steep = z[0].abs() > z[2].abs() || z[1].abs() > z[2].abs();
    let aside = if steep { [0., 0., 1.] } else { [0., 1., 0.] };
    let x = unit(cross(aside, z));
    Transform {
        position: matrix::numbers(position),
        rotation: matrix::transpose([x, cross(z, x), z]),
    }
}

impl Vm<Sim> {
    fn has_room(&mut self, data: u32, place: Transform) -> bool {
        let file = self.host.text(data, "shapeFile");
        let Some(model) = self.model(&file) else {
            return false;
        };
        let middle = place.point(center(model.bounds));
        let [low, high] = model.bounds;
        let half: Vector = std::array::from_fn(|i| (high[i] - low[i]) * 0.5 * FREE);
        let mask = self.types(&["Interior", "StaticShape"]);
        self.is_block_empty(middle, half, place.rotation, mask)
    }
    /// Whether there is even ground all around.
    fn has_ground(&mut self, place: Transform, radius: f32, mask: u32) -> bool {
        let up = matrix::apply(place.rotation, [0., 0., 1.]);
        radius < 0.01
            || (0..POINTS).all(|i| {
                let (sin, cos) = (i as f32 * TAU / POINTS as f32).sin_cos();
                let end = |z| place.point([cos * radius, sin * radius, z]);
                let hit = self.cast(end(DEPTH), end(-DEPTH), mask, &[]);
                hit.is_some_and(|hit| {
                    let way = |i: usize| (hit.point[i] - place.position[i]) / radius;
                    (0..3).map(|i| way(i) * up[i]).sum::<f32>().abs() <= UNEVEN
                })
            })
    }
}

const CALLS: &[Row] = &[
    // Position and normal of the surface.
    ("ShapeBase", "setDeployRotation", |vm, a| {
        vm.host.set_transform(this(a), upright(&a[1], &a[2]));
        ().into()
    }),
    ("ShapeBaseData", "getDeployTransform", |_, a| {
        upright(&a[1], &a[2]).to_string().into()
    }),
    ("ShapeBaseData", "checkDeployPos", |vm, a| {
        vm.has_room(this(a), Transform::parse(&a[1])).into()
    }),
    // Place, radius and types of ground.
    ("ShapeBaseData", "checkDeployPurchase", |vm, a| {
        let mask = match a.get(3) {
            Some(mask) => to_int(mask),
            None => vm.types(&["Interior"]),
        };
        let radius = to_float(&a[2]) as f32;
        vm.has_ground(Transform::parse(&a[1]), radius, mask).into()
    }),
];
