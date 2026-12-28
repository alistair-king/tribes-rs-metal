//! What stops a player on a mission of the first game: the ground, buildings
//! and shapes. Follows the original program, see `docs/original-executable.md`.
use super::{
    ground::{Ground, CORNERS, EDGE},
    walls::Walls,
    world::{self, World},
};
use crate::{
    interior,
    matrix::{self, Transform, Vector},
    model::Model,
    vm::{Level, Vm},
};
use std::{collections::HashMap, io, rc::Rc};

/// Copies of the ground next to each other, in both directions.
const COPIES: f32 = 3.;
/// Shapes can have a simpler form for this.
const DETAIL: &str = "collision";

pub(super) fn dot(a: Vector, b: Vector) -> f32 {
    cut((0..3).map(|i| f64::from(a[i]) * f64::from(b[i])).sum())
}
pub(super) fn along(from: Vector, way: Vector, by: f32) -> Vector {
    std::array::from_fn(|i| cut(f64::from(from[i]) + f64::from(way[i]) * f64::from(by)))
}
/// The original never rounds up: turning a number into a whole one leaves the
/// processor in that state. Far from the middle of a mission this moves a
/// player by a hair in every tick.
pub(super) fn cut(n: f64) -> f32 {
    let near = n as f32;
    if f64::from(near).abs() > n.abs() {
        f32::from_bits(near.to_bits() - 1)
    } else {
        near
    }
}
/// A point of another space in this one.
pub(super) fn point(at: &Transform, p: Vector) -> Vector {
    std::array::from_fn(|i| {
        let turned = (0..3).map(|j| f64::from(at.rotation[i][j]) * f64::from(p[j]));
        cut(turned.sum::<f64>() + f64::from(at.position[i]))
    })
}
pub(super) fn minus(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(super) fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// A surface that the player is in touch with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// Where it faces.
    pub normal: Vector,
    /// From the surface to the middle of the player.
    pub distance: f32,
    /// How far the feet have to go up to be on top. Only buildings know.
    pub height: Option<f32>,
    /// It can be part of a step. Shapes can't.
    pub is_step: bool,
    /// The object, or 0 for the ground.
    pub object: u32,
}
/// How much room a player takes: half of the width and depth, and the height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size(pub Vector);
impl Size {
    /// Half of the height.
    pub fn half(self) -> f32 {
        self.0[2] * 0.5
    }
    fn bounds(self) -> [Vector; 2] {
        let [x, y, z] = self.0;
        [[-x, -y, 0.], [x, y, z]]
    }
}

pub(super) enum Form {
    Walls(Walls),
    /// Triangles that go round to the right, seen from the front.
    Shape([Vector; 2], Vec<[Vector; 3]>),
}
impl Form {
    fn bounds(&self) -> [Vector; 2] {
        match self {
            Form::Walls(walls) => walls.bounds,
            Form::Shape(bounds, _) => *bounds,
        }
    }
}
pub(super) struct Thing {
    pub(super) object: u32,
    pub(super) at: Transform,
    /// From the mission to its own space.
    pub(super) back: Transform,
    /// In the mission.
    pub(super) bounds: [Vector; 2],
    pub(super) form: Rc<Form>,
}
impl Thing {
    pub(super) fn new(at: Transform, form: Rc<Form>) -> Self {
        let bounds = at.around(form.bounds());
        let turn_back = Transform {
            position: [0.; 3],
            rotation: matrix::transpose(at.rotation),
        };
        let back = Transform {
            position: point(&turn_back, at.position.map(|n| -n)),
            ..turn_back
        };
        Self {
            object: 0,
            at,
            back,
            bounds,
            form,
        }
    }
}

/// Everything that stands still and stops a player.
pub struct Solids {
    /// The south west corner of the first copy of the ground.
    pub(super) corner: Vector,
    pub(super) ground: Ground,
    pub(super) things: Vec<Thing>,
    pub(super) forms: Forms,
}
/// What was already read from files.
type Forms = HashMap<String, Option<Rc<Form>>>;
impl Solids {
    pub fn load(vm: &mut Vm<World>) -> io::Result<Self> {
        let (corner, ground) = world::ground(vm)?;
        let mut solids = Self {
            corner,
            ground,
            things: Vec::new(),
            forms: Forms::new(),
        };
        solids.refresh(vm);
        Ok(solids)
    }
    /// Look again at what stands where.
    pub(super) fn refresh(&mut self, vm: &mut Vm<World>) {
        let Self { things, forms, .. } = self;
        things.clear();
        for (id, file) in world::things(vm) {
            let world = &vm.host;
            let data = world.data(id);
            let is_loose = world.is_item(id) || world.is_a(id, "Mine");
            if is_loose || data.is_some_and(|id| world.flag(id, "disableCollision")) {
                continue;
            }
            let at = world.place(id);
            if !forms.contains_key(&file) {
                let form = form(vm, &file).map(Rc::new);
                let form = form.map_err(|e| {
                    vm.print(Level::Warning, format!("Could not use {file}: {e}"));
                });
                forms.insert(file.clone(), form.ok());
            }
            things.extend(forms[&file].clone().map(|form| Thing {
                object: id,
                ..Thing::new(at, form)
            }));
        }
    }
    /// Something is at another place now.
    pub(super) fn put(&mut self, object: u32, at: Transform) {
        for thing in &mut self.things {
            if thing.object == object {
                let form = thing.form.clone();
                *thing = Thing {
                    object,
                    ..Thing::new(at, form)
                };
            }
        }
    }
    /// What a player can meet on the way to `to` and one step further.
    pub(super) fn near(&self, to: Vector, step: Vector, size: Size) -> Near<'_> {
        let [low, high] = size.bounds();
        let low: Vector = std::array::from_fn(|i| to[i] + low[i] + step[i].min(0.));
        let high: Vector = std::array::from_fn(|i| to[i] + high[i] + step[i].max(0.));
        let meets = |thing: &&Thing| {
            let [from, to] = thing.bounds;
            (0..3).all(|i| from[i] <= high[i] && to[i] >= low[i])
        };
        Near {
            solids: self,
            things: self.things.iter().filter(meets).collect(),
            size,
        }
    }
    /// The height of the ground and where it faces. Nothing over a hole.
    pub fn ground(&self, [x, y]: [f32; 2]) -> Option<(f32, Vector)> {
        let Ground {
            square,
            heights,
            squares,
            ..
        } = &self.ground;
        let side = EDGE as f32 * square;
        let place = [x - self.corner[0], y - self.corner[1]];
        if !place.iter().all(|n| (0. ..COPIES * side).contains(n)) {
            return None;
        }
        let place = place.map(|n| n % side);
        let [column, row] = place.map(|n| ((n / square) as usize).min(EDGE - 1));
        if squares[row * EDGE + column].is_hole() {
            return None;
        }
        let [x, y] = [
            place[0] - column as f32 * square,
            place[1] - row as f32 * square,
        ];
        let height = |dx, dy| heights[(row + dy) * CORNERS + column + dx];
        let [a, b, c, d] = [height(0, 0), height(1, 0), height(1, 1), height(0, 1)];
        // How much it rises to the east and to the north.
        let (start, [east, north]) = if (column + row) % 2 == 0 {
            (
                a,
                if x > y {
                    [b - a, c - b]
                } else {
                    [c - d, d - a]
                },
            )
        } else if square - x > y {
            (a, [b - a, d - a])
        } else {
            (b + d - c, [c - d, c - b])
        };
        let normal = [-east, -north, *square];
        let length = dot(normal, normal).sqrt();
        let z = start + (x * east + y * north) / square;
        Some((self.corner[2] + z, normal.map(|n| n / length)))
    }
}
/// What is close enough to look at.
pub(super) struct Near<'a> {
    solids: &'a Solids,
    things: Vec<&'a Thing>,
    size: Size,
}
impl Near<'_> {
    /// Everything that a player with the feet at `at` is in touch with. For the
    /// ground and for shapes the player is a ball. For buildings it is a box,
    /// which never turns with the player.
    /// Leave out things that don't count.
    pub(super) fn keep(&mut self, counts: impl Fn(&Thing) -> bool) {
        self.things.retain(|thing| counts(thing));
    }
    pub fn touch(&self, at: Vector) -> Vec<Contact> {
        let mut found = Vec::new();
        let half = self.size.half();
        let [x, y, z] = at;
        let middle = [x, y, z + half];
        if let Some((height, normal)) = self.solids.ground([x, y]) {
            let distance = normal[2] * (middle[2] - height);
            if distance.abs() < half {
                found.push(Contact {
                    normal,
                    distance,
                    height: None,
                    is_step: true,
                    object: 0,
                });
            }
        }
        for thing in &self.things {
            let turn = |normal| matrix::apply(thing.at.rotation, normal);
            match &*thing.form {
                Form::Walls(walls) => {
                    let at = Transform {
                        position: point(&thing.back, at),
                        ..thing.back
                    };
                    let touch = walls.touch(self.size.bounds(), &at);
                    found.extend(touch.normals.into_iter().map(|normal| Contact {
                        normal: turn(normal),
                        distance: 1.,
                        height: Some(touch.height),
                        is_step: true,
                        object: thing.object,
                    }));
                }
                Form::Shape(_, triangles) => {
                    let middle = point(&thing.back, middle);
                    let all = triangles.iter();
                    let touched = all.filter_map(|triangle| ball(triangle, middle, half));
                    found.extend(touched.map(|(normal, distance)| Contact {
                        normal: turn(normal),
                        distance,
                        height: None,
                        is_step: false,
                        object: thing.object,
                    }));
                }
            }
        }
        found
    }
}

fn form(vm: &Vm<World>, file: &str) -> io::Result<Form> {
    let bytes = vm.files.read(file)?;
    if !file.ends_with(".dts") {
        let index = interior::first::index(&bytes)?;
        let form = vm.files.read(&index.form)?;
        return Ok(Form::Walls(interior::first::walls(&form)?));
    }
    let model = Model::read(&bytes)?;
    let nodes = model.pose(&[]).nodes;
    let mut details = model.details.iter();
    let detail = details.find(|detail| detail.name.eq_ignore_ascii_case(DETAIL));
    let mut triangles = Vec::new();
    if let Some(detail) = detail.or(model.details.first()) {
        let [objects, _] = &model.subshapes[detail.subshape];
        for object in &model.objects[objects.clone()] {
            let mesh = model.meshes[object.meshes.start].as_ref();
            let (Some(node), Some(mesh)) = (object.node, mesh.filter(|_| object.visible())) else {
                continue;
            };
            let place = |corner: u16| nodes[node].point(mesh.positions[usize::from(corner)]);
            triangles.extend(mesh.faces.iter().map(|face| face.corners.map(place)));
        }
    }
    Ok(Form::Shape(model.bounds, triangles))
}

/// Where a triangle faces and how far the middle of a ball is from it, if they
/// touch.
pub(super) fn ball(triangle: &[Vector; 3], middle: Vector, radius: f32) -> Option<(Vector, f32)> {
    let [a, b, c] = *triangle;
    let normal = cross(minus(c, a), minus(b, a));
    let length = dot(normal, normal).sqrt();
    if length == 0. {
        return None;
    }
    let normal = normal.map(|n| n / length);
    let distance = dot(normal, minus(middle, a));
    if !(0. ..radius).contains(&distance) {
        return None;
    }
    let point: Vector = std::array::from_fn(|i| middle[i] - normal[i] * distance);
    let sides = [(a, b), (b, c), (c, a)];
    let inside = |(from, to)| dot(cross(minus(to, from), minus(point, from)), normal) <= 0.;
    let near = |(from, to)| {
        let way = minus(to, from);
        let part = (dot(minus(point, from), way) / dot(way, way)).clamp(0., 1.);
        let closest = std::array::from_fn(|i| from[i] + way[i] * part);
        let far = minus(point, closest);
        dot(far, far) <= radius * radius - distance * distance
    };
    let touches = sides.into_iter().all(inside) || sides.into_iter().any(near);
    touches.then_some((normal, distance))
}
