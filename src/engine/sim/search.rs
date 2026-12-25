//! Script calls that look for things in the world, and places to spawn.
use super::{
    methods::{add_rows, truth, Row},
    space::{center, Bounds},
    Sim,
};
use crate::{
    collision::V,
    engine::{
        matrix::{self, Vector},
        vm::{
            number::{to_float, to_int},
            Objects, Value, Vm,
        },
    },
};
use std::{f32::consts::TAU, rc::Rc};

/// The last search. Scripts step through its results one by one.
#[derive(Default)]
pub(super) struct Search {
    around: Vector,
    found: Vec<u32>,
    next: usize,
    current: Option<u32>,
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CONTAINER);
    add_rows(vm, NAVIGATION);
}

fn next(vm: &mut Vm<Sim>) -> Option<u32> {
    loop {
        let search = &mut vm.host.search;
        let id = search.found.get(search.next).copied();
        search.next += 1;
        search.current = id;
        // Something found earlier may be gone by now.
        if id.is_none_or(|id| vm.host.get(id).is_some()) {
            return id;
        }
    }
}
fn distance(a: Vector, b: Vector) -> f32 {
    let squares = (0..3).map(|i| (a[i] - b[i]).powi(2));
    squares.sum::<f32>().sqrt()
}
fn grown(middle: Vector, half: Vector) -> Bounds {
    [
        std::array::from_fn(|i| middle[i] - half[i]),
        std::array::from_fn(|i| middle[i] + half[i]),
    ]
}
/// Distance to the current object, less `reach` of its box.
fn current(vm: &mut Vm<Sim>, reach: fn(Vector) -> f32) -> Value {
    let id = vm.host.search.current;
    let Some(id) = id.filter(|id| vm.host.get(*id).is_some()) else {
        return 0.into();
    };
    let bounds = vm.world_box(id);
    let size = std::array::from_fn(|i| bounds[1][i] - bounds[0][i]);
    let far = distance(center(bounds), vm.host.search.around);
    f64::from((far - reach(size)).max(0.)).into()
}

const CONTAINER: &[Row] = &[
    ("", "ContainerRayCast", |vm, a| {
        let exempt = a.get(3).and_then(|text| vm.host.find(text));
        let (from, to) = (matrix::numbers(&a[0]), matrix::numbers(&a[1]));
        match vm.cast(from, to, to_int(&a[2]), exempt.as_slice()) {
            Some(hit) => {
                let numbers = [hit.point, hit.normal];
                let numbers = matrix::print(numbers.as_flattened());
                format!("{} {numbers}", hit.object).into()
            }
            None => "0".into(),
        }
    }),
    ("", "ContainerBoxEmpty", |vm, a| {
        let size = |i: usize| to_float(a.get(i).unwrap_or(&a[2])) as f32;
        let half = [size(2), size(3), size(4)];
        vm.is_box_empty(matrix::numbers(&a[1]), half, to_int(&a[0]))
            .into()
    }),
    // Everything whose box reaches into a cube, nearest centre first.
    ("", "InitContainerRadiusSearch", |vm, a| {
        let around: Vector = matrix::numbers(&a[0]);
        let radius = to_float(&a[1]) as f32;
        let found = vm.inside(grown(around, [radius; 3]), to_int(&a[2]));
        let mut found: Vec<_> = found
            .into_iter()
            .map(|id| (distance(center(vm.world_box(id)), around), id))
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        vm.host.search = Search {
            around,
            found: found.into_iter().map(|(_, id)| id).collect(),
            ..Default::default()
        };
        ().into()
    }),
    ("", "ContainerSearchNext", |vm, _| {
        next(vm).unwrap_or(0).into()
    }),
    ("", "ContainerSearchCurrDist", |vm, _| current(vm, |_| 0.)),
    ("", "ContainerSearchCurrRadDamageDist", |vm, _| {
        current(vm, |[x, y, z]| x.min(y).min(z))
    }),
    // Whether an explosion at a point reaches the middle of an object. If
    // something is in the way, it tries again from a little higher.
    ("", "calcExplosionCoverage", |vm, a| {
        let from: Vector = matrix::numbers(&a[0]);
        let Some(id) = vm.host.find(&a[1]) else {
            return 1.into();
        };
        let (to, mask) = (center(vm.world_box(id)), to_int(&a[2]));
        let above = [from[0], from[1], from[2] + 1.];
        let mut open = |from, to| vm.cast(from, to, mask, &[id]).is_none();
        let reached = open(from, to) || (open(from, above) && open(above, to));
        u32::from(reached).into()
    }),
    ("", "containerFindFirst", |vm, a| {
        let around = matrix::numbers(&a[1]);
        let size = |i: usize| to_float(&a[i]) as f32;
        let half = [size(2), size(3), size(4)];
        let found = vm.inside(grown(around, half), to_int(&a[0]));
        vm.host.search = Search {
            around,
            found,
            ..Default::default()
        };
        found_text(vm)
    }),
    ("", "containerFindNext", |vm, _| found_text(vm)),
    ("", "getTerrainHeight", |vm, a| {
        let [x, y] = matrix::numbers(&a[0]);
        let mask = vm.types(&["Terrain"]);
        let hit = vm.cast([x, y, 5000.], [x, y, -5000.], mask, &[]);
        hit.map_or(0., |hit| hit.point[2]).into()
    }),
    ("", "setGravity", |vm, a| {
        // Older recordings lack this value, and scripts take a line of chat.
        if vm.host.mirrored && a[0].trim().parse::<f32>().is_err() {
            return ().into();
        }
        vm.host.space.gravity = to_float(&a[0]) as f32;
        ().into()
    }),
    ("", "getGravity", |vm, _| {
        f64::from(vm.host.space.gravity).into()
    }),
];
fn found_text(vm: &mut Vm<Sim>) -> Value {
    let id = next(vm).map_or(String::new(), |id| id.to_string());
    id.into()
}

/// Rays to try when looking for a good direction to face.
const DIRECTIONS: usize = 64;
const VIEW: f32 = 60.;
const EVERYTHING: u32 = u32::MAX;

/// Face the way that is open ahead and closed to both sides. Returns a turn
/// about the vertical axis.
fn open_direction(vm: &mut Vm<Sim>, mut eye: Vector) -> f32 {
    eye[2] += 1.;
    let angle = |i: usize| i as f32 * TAU / DIRECTIONS as f32;
    let mut open = [VIEW * VIEW; DIRECTIONS];
    for (i, open) in open.iter_mut().enumerate() {
        let (sin, cos) = angle(i).sin_cos();
        let end = [eye[0] - sin * VIEW, eye[1] + cos * VIEW, eye[2]];
        if let Some(hit) = vm.cast(eye, end, EVERYTHING, &[]) {
            *open = distance(hit.point, eye).powi(2);
        }
    }
    let (mut best, mut found) = (f32::NEG_INFINITY, 0);
    for i in 0..DIRECTIONS {
        let side = |by: usize| open[(i + by) % DIRECTIONS];
        let gain = open[i] - side(17).max(side(DIRECTIONS - 17));
        if gain > best {
            (best, found) = (gain, i);
        }
    }
    -angle(found)
}
/// Put a node on the ground, a little higher where it slopes.
fn grounded(vm: &mut Vm<Sim>, V(x, y, z): V) -> Vector {
    let from = [x, y, z + 1.3];
    match vm.cast(from, [x, y, from[2] - 20.], EVERYTHING, &[]) {
        Some(hit) => {
            let [nx, ny, _] = hit.normal;
            let [x, y, z] = hit.point;
            [x, y, z + 0.5 * nx.hypot(ny) + 0.2]
        }
        None => from,
    }
}

const NAVIGATION: &[Row] = &[
    ("", "navGraphExists", |vm, _| {
        (!vm.spawn_nodes().points.is_empty()).into()
    }),
    // A node of the nearest indoor or outdoor zone. As in the original, the
    // radius does not limit the search.
    ("NavigationGraph", "randNode", |vm, a| {
        let near = matrix::numbers(a.get(1).unwrap_or(&Rc::from("")));
        let indoor = a.get(3).is_some_and(|text| truth(text));
        let nodes = vm.spawn_nodes();
        let zones = nodes.zones.iter();
        let nearest = zones
            .filter(|zone| zone.indoor == indoor && !zone.range.is_empty())
            .map(|zone| {
                let V(x, y, z) = zone.center;
                (distance([x, y, z], near), zone.range.clone())
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        match nearest {
            Some((_, range)) => {
                let pick = vm.next_random() as usize % range.len();
                ((range.start + pick) as u32).into()
            }
            None => Value::from(-1),
        }
    }),
    ("NavigationGraph", "randNodeLoc", |vm, a| {
        let index = a.get(1).map_or(0, |text| to_int(text) as usize);
        match vm.spawn_nodes().points.get(index) {
            Some(point) => matrix::print(&grounded(vm, *point)).into(),
            None => "".into(),
        }
    }),
    ("NavigationGraph", "numSpawns", |vm, _| {
        (vm.spawn_nodes().points.len() as u32).into()
    }),
    ("", "WhereToLook", |vm, a| {
        let place: Vector = matrix::numbers(&a[0]);
        let turn = open_direction(vm, place);
        let [x, y, z] = place;
        matrix::print(&[x, y, z, 0., 0., 1., turn]).into()
    }),
];
