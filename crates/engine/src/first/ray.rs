//! What a straight line meets first on a mission of the first game: for shots,
//! and for scripts that look around.
use super::{
    collision::{cross, dot, minus, point, Form, Solids},
    functions::number,
    ground::EDGE,
    walls::Walls,
    world::World,
};
use crate::{
    matrix::{self, Transform, Vector},
    vm::{Native, Vm},
};

/// Closer than this to the end of a piece counts as on it.
const CLOSE: f32 = 1e-6;

#[derive(Clone, Copy, Debug)]
pub(super) struct Hit {
    /// How far along the line, from 0 to 1.
    pub part: f32,
    /// Where the surface faces.
    pub normal: Vector,
    pub object: u32,
}
fn nearest(a: Option<Hit>, b: Option<Hit>) -> Option<Hit> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if b.part < a.part { b } else { a }),
        (a, b) => a.or(b),
    }
}
fn between(from: Vector, way: Vector, part: f32) -> Vector {
    std::array::from_fn(|i| from[i] + way[i] * part)
}

/// What counts as a box for a line.
pub(super) const LOOSE: [&str; 3] = ["Player", "Item", "Mine"];

/// The first thing between two places, except for one object. Loose things
/// and players count as boxes.
pub(super) fn cast(world: &World, from: Vector, to: Vector, except: u32) -> Option<Hit> {
    cast_to(world, from, to, except, &LOOSE)
}
/// The same with only some of the loose things.
pub(super) fn cast_to(
    world: &World,
    from: Vector,
    to: Vector,
    except: u32,
    loose: &[&str],
) -> Option<Hit> {
    let mut first = None;
    if let Some(solids) = &world.solids {
        let land = world.all(&["SimTerrain"]).next().unwrap_or(0);
        first = solids.cast(from, to, except);
        first = nearest(first, solids.ground_hit(from, to, land));
    }
    for id in world.all(loose) {
        let base = world.base(id);
        let is_there = base.is_some_and(|base| !base.gear.is_dead() && !base.gear.is_mounted());
        if id == except || !is_there || world.flag(id, "hidden") {
            continue;
        }
        let hit = boxed(world.bounds(id), from, minus(to, from));
        first = nearest(
            first,
            hit.map(|(part, normal)| Hit {
                part,
                normal,
                object: id,
            }),
        );
    }
    first
}
/// A camera that far behind a place, or closer so that no wall is between.
pub(super) fn behind(world: &World, at: Transform, far: f32, except: u32) -> Transform {
    /// Metres that are left to the wall.
    const GAP: f32 = 0.025;
    let ahead = matrix::apply(at.rotation, [0., 1., 0.]);
    let reach = far * 2.5;
    let hit = cast_to(world, at.position, at.point([0., -reach, 0.]), except, &[]);
    let room = hit.map_or(far, |hit| match dot(ahead, hit.normal) {
        facing if facing < 0.01 => far,
        facing => (hit.part * reach - GAP / facing).min(far).max(0.),
    });
    Transform {
        position: at.point([0., -room, 0.]),
        ..at
    }
}
/// Where a line enters a box, and the side.
pub(super) fn boxed([low, high]: [Vector; 2], from: Vector, way: Vector) -> Option<(f32, Vector)> {
    let (mut enters, mut leaves) = (0.0f32, 1.0f32);
    let mut normal = [0.; 3];
    for i in 0..3 {
        if way[i] == 0. {
            if from[i] < low[i] || from[i] > high[i] {
                return None;
            }
            continue;
        }
        let ends = [low[i], high[i]].map(|side| (side - from[i]) / way[i]);
        let near = ends[0].min(ends[1]);
        if near > enters {
            enters = near;
            normal = [0.; 3];
            normal[i] = -way[i].signum();
        }
        leaves = leaves.min(ends[0].max(ends[1]));
    }
    (enters <= leaves).then_some((enters, normal))
}

impl Solids {
    /// Buildings and shapes.
    fn cast(&self, from: Vector, to: Vector, except: u32) -> Option<Hit> {
        let way = minus(to, from);
        let mut first: Option<Hit> = None;
        for thing in self.things.iter().filter(|thing| thing.object != except) {
            let enters = boxed(thing.bounds, from, way);
            let is_closer = |(part, _): (f32, _)| first.is_none_or(|hit| part <= hit.part);
            if !enters.is_some_and(is_closer) {
                continue;
            }
            let [start, end] = [from, to].map(|p| point(&thing.back, p));
            let found = match &*thing.form {
                Form::Walls(walls) => walls.cast(start, end),
                Form::Shape(_, triangles) => {
                    let way = minus(end, start);
                    let hits = triangles.iter().filter_map(|t| triangle(t, start, way));
                    hits.min_by(|a, b| a.0.total_cmp(&b.0))
                }
            };
            let found = found.map(|(part, normal)| Hit {
                part,
                normal: matrix::apply(thing.at.rotation, normal),
                object: thing.object,
            });
            first = nearest(first, found);
        }
        first
    }
    /// The ground, square by square. Each is two triangles.
    fn ground_hit(&self, from: Vector, to: Vector, land: u32) -> Option<Hit> {
        let way = minus(to, from);
        let square = self.ground.square;
        let place =
            |part: f32, axis: usize| (from[axis] + way[axis] * part - self.corner[axis]) / square;
        let mut cuts = vec![0., 1.];
        for axis in 0..2 {
            let [a, b] = [place(0., axis), place(1., axis)];
            let first = a.min(b).ceil().max(0.) as i32;
            let last = a.max(b).floor().min((EDGE * 3) as f32) as i32;
            cuts.extend((first..=last).map(|line| (line as f32 - a) / (b - a)));
        }
        cuts.retain(|part| (0. ..=1.).contains(part));
        cuts.sort_by(f32::total_cmp);
        for pair in cuts.windows(2) {
            let [start, end] = [pair[0], pair[1]];
            let middle = (start + end) * 0.5;
            // Where the line crosses from one triangle to the other.
            let inside = |part: f32| {
                let [x, y] = [0, 1].map(|axis| place(part, axis) - place(middle, axis).floor());
                let cell = [0, 1].map(|axis| place(middle, axis).floor() as i32);
                if (cell[0] + cell[1]) % 2 == 0 {
                    x - y
                } else {
                    x + y - 1.
                }
            };
            let sides = [inside(start), inside(end)];
            let mut ends = vec![start];
            if sides[0] * sides[1] < 0. {
                ends.push(start + (end - start) * sides[0] / (sides[0] - sides[1]));
            }
            ends.push(end);
            for piece in ends.windows(2) {
                let [x, y, _] = between(from, way, (piece[0] + piece[1]) * 0.5);
                let Some((height, normal)) = self.ground([x, y]) else {
                    continue;
                };
                let above = |part| dot(minus(between(from, way, part), [x, y, height]), normal);
                let [a, b] = [above(piece[0]), above(piece[1])];
                if a >= -CLOSE && b < 0. {
                    let part = piece[0] + (piece[1] - piece[0]) * (a / (a - b)).clamp(0., 1.);
                    return Some(Hit {
                        part,
                        normal,
                        object: land,
                    });
                }
            }
        }
        None
    }
}
impl Walls {
    /// Where a line comes into something solid.
    pub(super) fn cast(&self, from: Vector, to: Vector) -> Option<(f32, Vector)> {
        if self.nodes.is_empty() {
            return None;
        }
        let way = minus(to, from);
        let length = dot(way, way).sqrt();
        let start = way.map(|n| -n / length.max(f32::MIN_POSITIVE));
        self.search(0, from, way, [0., 1.], start)
    }
    fn search(
        &self,
        node: i16,
        from: Vector,
        way: Vector,
        [start, end]: [f32; 2],
        entered: Vector,
    ) -> Option<(f32, Vector)> {
        let Ok(i) = usize::try_from(node) else {
            return self.solid(node).map(|_| (start, entered));
        };
        let (number, sides) = self.nodes[i];
        let [x, y, z, distance] = self.planes[number];
        let normal = [x, y, z];
        let (at, speed) = (dot(normal, from) + distance, dot(normal, way));
        let [a, b] = [start, end].map(|part| at + speed * part);
        // On the plane, it belongs to the side it goes to.
        let side = |n: f32, other: f32| usize::from(n < 0. || n == 0. && other < 0.);
        let [first, last] = [side(a, b), side(b, a)];
        if first == last {
            return self.search(sides[first], from, way, [start, end], entered);
        }
        let cut = (-at / speed).clamp(start, end);
        let faces = if first == 0 {
            normal
        } else {
            normal.map(|n| -n)
        };
        self.search(sides[first], from, way, [start, cut], entered)
            .or_else(|| self.search(sides[last], from, way, [cut, end], faces))
    }
}
/// Where a line meets the front of a triangle, whose corners go round to the
/// right.
fn triangle([a, b, c]: &[Vector; 3], from: Vector, way: Vector) -> Option<(f32, Vector)> {
    let normal = cross(minus(*c, *a), minus(*b, *a));
    let speed = dot(normal, way);
    if speed >= 0. {
        return None;
    }
    let part = dot(normal, minus(*a, from)) / speed;
    if !(0. ..=1.).contains(&part) {
        return None;
    }
    let place = between(from, way, part);
    let inside = [(a, b), (b, c), (c, a)].into_iter().all(|(from, to)| {
        let side = cross(minus(*to, *from), minus(place, *from));
        dot(side, normal) <= 0.
    });
    let length = dot(normal, normal).sqrt();
    inside.then(|| (part, normal.map(|n| n / length)))
}

/// Look from the middle of an object, or from the eyes of a player. Scripts
/// find what is there in `$los::…`.
pub(super) const LOOK: Native<World> = |vm, a| {
    let world = &vm.host;
    let Some(id) = world.object(&a[0]).filter(|id| world.base(*id).is_some()) else {
        return "False".into();
    };
    let [from, ahead] = view(world, id, a.get(2).map(|text| &**text));
    let way = ahead.map(|n| n * number(&a[1]));
    let Some(hit) = cast(world, from, matrix::add(from, way), id) else {
        return "False".into();
    };
    tell(vm, from, way, hit);
    "True".into()
};
fn tell(vm: &mut Vm<World>, from: Vector, way: Vector, hit: Hit) {
    let place = matrix::print(&between(from, way, hit.part));
    vm.set_global("los::position", place);
    vm.set_global("los::normal", matrix::print(&hit.normal));
    vm.set_global("los::object", hit.object.to_string());
}
/// Where an object looks from and to.
pub(super) fn view(world: &World, id: u32, turned: Option<&str>) -> [Vector; 2] {
    let base = world.base(id);
    let at = world.place(id);
    let mut rotation = at.rotation;
    let from = match base.and_then(|base| base.body.as_ref()) {
        Some(body) => {
            let eye = body.eye(at, 0.);
            rotation = eye.rotation;
            eye.position
        }
        None => {
            let [low, high] = world.bounds(id);
            std::array::from_fn(|i| (low[i] + high[i]) * 0.5)
        }
    };
    if let Some(turned) = turned {
        let more = matrix::from_euler(matrix::numbers(turned));
        rotation = matrix::multiply(rotation, more);
    }
    [from, matrix::apply(rotation, [0., 1., 0.])]
}
