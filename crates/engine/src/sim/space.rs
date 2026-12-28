//! Where things are, and what a ray or a box meets. Terrain, buildings and
//! fixed shapes are solid geometry. Whatever moves is a box, as in the original.
//!
//! The geometry is built when something first asks for it, so running scripts
//! without a player costs nothing.
use super::{sums::Sum, Data, Sim};
use crate::{
    collision::{
        prism::{Corners, Face},
        Block, Hull, Part, World, V,
    },
    interior,
    matrix::{self, Rotation, Transform, Vector},
    model::Model,
    spawns::Nodes,
    vm::{number::to_float, Level, Vm},
};
use std::{
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

/// Objects that collide as geometry.
const SOLID: [&str; 5] = [
    "InteriorInstance",
    "Vehicle",
    "TSStatic",
    "StaticShape",
    "ForceFieldBare",
];
/// Classes that do something in a tick.
const ACTIVE: [&str; 6] = [
    "ShapeBase",
    "Trigger",
    "Projectile",
    "ForceFieldBare",
    "StationFXPersonal",
    "StationFXVehicle",
];
pub(super) const DEFAULT_GRAVITY: f32 = -20.;
/// Shots, debris and particles fall more slowly than players.
const LIGHT: f32 = 0.4905;

pub(super) type Bounds = [Vector; 2];
type Triangles = Vec<[Vector; 3]>;
#[derive(Default)]
struct Solid {
    triangles: Triangles,
    /// What players collide with instead, if there is any.
    parts: Vec<interior::Part>,
    bounds: Bounds,
}

pub(super) struct Space {
    world: Option<World>,
    /// Every object with a place in the world.
    pub placed: BTreeSet<u32>,
    /// Solid objects whose geometry is in `world`.
    solid: BTreeSet<u32>,
    /// Solid objects whose geometry is out of date.
    changed: BTreeSet<u32>,
    hulls: HashMap<Rc<str>, Rc<Solid>>,
    pub(super) shapes: HashMap<Rc<str>, Option<Rc<Model>>>,
    /// The sums of files, by path. None if a file isn't there.
    pub(super) sums: HashMap<Rc<str>, Option<Sum>>,
    /// What vehicles collide with, by shape.
    bodies: HashMap<Rc<str>, Rc<Hull>>,
    pub gravity: f32,
    /// Places to spawn on the current terrain, once something asks.
    nodes: Option<Rc<Nodes>>,
}
impl Default for Space {
    fn default() -> Self {
        Self {
            world: None,
            placed: BTreeSet::new(),
            solid: BTreeSet::new(),
            changed: BTreeSet::new(),
            hulls: HashMap::new(),
            shapes: HashMap::new(),
            sums: HashMap::new(),
            bodies: HashMap::new(),
            gravity: DEFAULT_GRAVITY,
            nodes: None,
        }
    }
}
impl Space {
    /// Read models again, for example with other sequences.
    pub(super) fn forget_shapes(&mut self) {
        self.shapes.clear();
        self.bodies.clear();
    }
    /// A script has listed sequences for a shape that menus may already show.
    pub(super) fn forget_shape(&mut self, file: &str) {
        self.shapes.retain(|f, _| !f.eq_ignore_ascii_case(file));
    }
    /// Gravity for shots, debris and particles. Servers can change it.
    pub fn light_gravity(&self) -> f32 {
        self.gravity * LIGHT
    }
    fn forget_terrain(&mut self) {
        (self.world, self.nodes) = (None, None);
    }
}
pub(super) struct Hit {
    pub object: u32,
    pub point: Vector,
    pub normal: Vector,
}

pub(super) fn v([x, y, z]: Vector) -> V {
    V(x, y, z)
}
pub(super) fn array(V(x, y, z): V) -> Vector {
    [x, y, z]
}
pub(super) fn center(b: Bounds) -> Vector {
    std::array::from_fn(|i| (b[0][i] + b[1][i]) * 0.5)
}
fn overlap(a: Bounds, b: Bounds) -> bool {
    (0..3).all(|i| a[0][i] <= b[1][i] && b[0][i] <= a[1][i])
}
/// The sides of a box from 0 to 1.
pub(super) fn cube() -> Vec<[Vector; 3]> {
    let side = |axis: usize, at: f32| {
        let corner = |u: f32, v: f32| {
            let mut p = [at; 3];
            (p[(axis + 1) % 3], p[(axis + 2) % 3]) = (u, v);
            p
        };
        let [a, b, c, d] = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|[u, v]| corner(u, v));
        // Seen from outside, corners go round to the left.
        if at > 0. {
            [[a, b, c], [a, c, d]]
        } else {
            [[c, b, a], [d, c, a]]
        }
    };
    let sides = (0..3).flat_map(|axis| [side(axis, 0.), side(axis, 1.)]);
    sides.flatten().collect()
}
/// Where a line enters a box, as a fraction of its length, and the side.
pub(super) fn enter(b: Bounds, from: Vector, delta: Vector) -> Option<(f32, Vector)> {
    let (mut first, mut last, mut normal) = (0f32, 1f32, None);
    for i in 0..3 {
        if delta[i] == 0. {
            if from[i] < b[0][i] || from[i] > b[1][i] {
                return None;
            }
            continue;
        }
        let near = usize::from(delta[i] < 0.);
        let (enter, leave) = (
            (b[near][i] - from[i]) / delta[i],
            (b[1 - near][i] - from[i]) / delta[i],
        );
        if enter >= first {
            first = enter;
            let mut side = [0.; 3];
            side[i] = -delta[i].signum();
            normal = Some(side);
        }
        last = last.min(leave);
    }
    // A line that starts inside does not hit the box.
    normal.filter(|_| first <= last).map(|n| (first, n))
}

impl Sim {
    /// Numbers of a built-in field at full precision.
    pub(super) fn floats<const N: usize>(&self, id: u32, name: &str) -> [f32; N] {
        let field = self.class(id).field(name);
        let data = field.and_then(|f| self.objects[&id].fields.get(&(f.slot, 0)));
        match data {
            Some(Data::Floats(n)) if n.len() == N => std::array::from_fn(|i| n[i]),
            _ => matrix::numbers(&self.text(id, name)),
        }
    }
    pub(super) fn number(&self, id: u32, name: &str) -> f32 {
        self.floats::<1>(id, name)[0]
    }
    pub(super) fn is_on(&self, id: u32, name: &str) -> bool {
        to_float(&self.text(id, name)) != 0.
    }
    fn put_floats(&mut self, id: u32, name: &str, values: &[f32]) {
        let slot = self.class(id).field(name).map(|f| f.slot);
        if let (Some(slot), Some(object)) = (slot, self.objects.get_mut(&id)) {
            object
                .fields
                .insert((slot, 0), Data::Floats(values.to_vec()));
        }
    }
    pub(super) fn position(&self, id: u32) -> Vector {
        self.floats(id, "position")
    }
    pub(super) fn transform(&self, id: u32) -> Transform {
        let [x, y, z, degrees] = self.floats(id, "rotation");
        Transform {
            position: self.position(id),
            rotation: matrix::rotation([x, y, z], degrees.to_radians()),
        }
    }
    pub(super) fn set_position(&mut self, id: u32, position: Vector) {
        self.put_floats(id, "position", &position);
        self.moved(id);
    }
    pub(super) fn set_transform(&mut self, id: u32, place: Transform) {
        let [x, y, z, angle] = matrix::axis_angle(place.rotation);
        self.put_floats(id, "rotation", &[x, y, z, angle.to_degrees()]);
        self.set_position(id, place.position);
    }
    /// Note that a solid object moved, appeared or disappeared.
    pub(super) fn moved(&mut self, id: u32) {
        if SOLID.iter().any(|class| self.is_a(id, class)) {
            self.space.changed.insert(id);
        }
    }
    pub(super) fn place(&mut self, id: u32) {
        if self.is_a(id, "TerrainBlock") {
            self.space.forget_terrain();
            self.minds.forget_map();
        }
        self.space.placed.insert(id);
        self.moved(id);
    }
    pub(super) fn displace(&mut self, id: u32) {
        if self.space.placed.remove(&id) {
            if self.is_a(id, "TerrainBlock") {
                self.space.forget_terrain();
                self.minds.forget_map();
            }
            self.moved(id);
        }
    }
    /// Whatever does something in a tick.
    pub(super) fn active(&self) -> Vec<u32> {
        let placed = self.space.placed.iter().copied();
        let active = |id: &u32| ACTIVE.iter().any(|class| self.is_a(*id, class));
        placed.filter(active).collect()
    }
    /// Movable things of these types that collide as boxes.
    pub(super) fn boxed(&self, mask: u32) -> Vec<u32> {
        let mut found = self.matching(mask);
        found.retain(|id| self.is_boxed(*id));
        found
    }
    pub(super) fn placed_of(&self, class: &str) -> Vec<u32> {
        let placed = self.space.placed.iter().copied();
        placed.filter(|id| self.is_a(*id, class)).collect()
    }
    /// Objects that count for searches, by type.
    fn matching(&self, mask: u32) -> Vec<u32> {
        let placed = self.space.placed.iter().copied();
        placed
            .filter(|id| self.type_mask(*id) & mask != 0 && !self.is_hidden(*id))
            .collect()
    }
    pub(super) fn terrain(&self) -> Option<u32> {
        let mut placed = self.space.placed.iter().copied();
        placed.find(|id| self.is_a(*id, "TerrainBlock"))
    }
}

impl Vm<Sim> {
    pub(super) fn unusable(&mut self, path: &str, why: impl std::fmt::Display) {
        self.print(Level::Warning, format!("Could not use {path}: {why}"));
    }
    pub(super) fn model(&mut self, file: &str) -> Option<Rc<Model>> {
        if file.is_empty() {
            return None;
        }
        if let Some(known) = self.host.space.shapes.get(file) {
            return known.clone();
        }
        let path = format!("shapes/{file}");
        let found = self.files.read(&path).and_then(|b| Model::read(&b));
        let mut found = found.map_err(|e| self.unusable(&path, e)).ok();
        if let Some(model) = &mut found {
            self.add_sequences(model, file);
        }
        let found = found.map(Rc::new);
        self.host.space.shapes.insert(file.into(), found.clone());
        found
    }
    /// Read the sequence files that a script lists for a shape, each with the
    /// name that scripts use.
    fn add_sequences(&mut self, model: &mut Model, file: &str) {
        const MOST: usize = 128;
        let sim = &self.host;
        let list = sim.ids().find(|id| {
            sim.is_a(*id, "TSShapeConstructor")
                && sim.text(*id, "baseShape").eq_ignore_ascii_case(file)
        });
        let Some(list) = list else { return };
        let lines: Vec<_> = (0..MOST)
            .map(|i| sim.text(list, &format!("sequence{i}")))
            .take_while(|line| !line.is_empty())
            .collect();
        for line in lines {
            let (file, name) = line.split_once(' ').unwrap_or((&line, ""));
            let path = format!("shapes/{file}");
            let read = self.files.read(&path);
            if let Err(e) = read.and_then(|bytes| model.add_sequences(&bytes, name.trim())) {
                self.unusable(&path, e);
            }
        }
    }
    /// The file that gives an object its form.
    pub(super) fn shape_file(&self, id: u32) -> Rc<str> {
        let sim = &self.host;
        if sim.is_a(id, "TSStatic") {
            return sim.text(id, "shapeName");
        }
        let data = sim.reference(id, "dataBlock");
        data.map_or_else(|| "".into(), |data| sim.text(data, "shapeFile"))
    }
    /// The space an object fills, before it is placed.
    pub(super) fn object_box(&mut self, id: u32) -> Bounds {
        let scale: Vector = self.host.floats(id, "scale");
        let bounds = if self.host.is_a(id, "Player") {
            let data = self.host.reference(id, "dataBlock");
            let [x, y, z] = data.map_or([0.; 3], |d| self.host.floats(d, "boundingBox"));
            [[x * -0.5, y * -0.5, 0.], [x * 0.5, y * 0.5, z]]
        } else if self.host.is_a(id, "InteriorInstance") {
            self.solid(id).bounds
        } else if self.host.is_a(id, "VehicleBlocker") {
            let [x, y, z] = self.host.floats(id, "dimensions");
            [[-x, -y, 0.], [x, y, z]]
        } else if self.host.is_a(id, "WaterBlock") || self.host.is_a(id, "ForceFieldBare") {
            [[0.; 3], [1.; 3]]
        } else {
            let file = self.shape_file(id);
            self.model(&file).map_or([[0.; 3]; 2], |s| s.bounds)
        };
        bounds.map(|corner| std::array::from_fn(|i| corner[i] * scale[i]))
    }
    /// The body that a vehicle collides with: its first collision detail, or its
    /// box if it has none.
    pub(super) fn body(&mut self, id: u32) -> Rc<Hull> {
        let file = self.shape_file(id);
        if let Some(known) = self.host.space.bodies.get(&file) {
            return known.clone();
        }
        let model = self.model(&file);
        let triangles = model.as_ref().map(|m| m.collision(1)).unwrap_or_default();
        let mut points: Vec<_> = triangles.into_iter().flatten().map(v).collect();
        if points.is_empty() {
            let [low, high] = model.map_or([[0.; 3]; 2], |m| m.bounds);
            let corner = |p: Vector| std::array::from_fn(|i| low[i] + (high[i] - low[i]) * p[i]);
            points = cube().into_iter().flatten().map(|p| v(corner(p))).collect();
        }
        let hull = Rc::new(Hull::new(&points));
        self.host.space.bodies.insert(file, hull.clone());
        hull
    }
    /// The upright box around an object.
    pub(super) fn world_box(&mut self, id: u32) -> Bounds {
        if ["Trigger", "PhysicalZone"]
            .iter()
            .any(|kind| self.host.is_a(id, kind))
        {
            let [corner, edges @ ..] = self.host.block(id);
            let ends = |pick: fn(f32, f32) -> f32| {
                std::array::from_fn(|i| edges.iter().fold(corner[i], |sum, e| sum + pick(e[i], 0.)))
            };
            return [ends(f32::min), ends(f32::max)];
        }
        let local = self.object_box(id);
        let place = self.host.transform(id);
        // Players keep an upright box that does not turn.
        if self.host.is_a(id, "Player") {
            return local.map(|corner| matrix::add(corner, place.position));
        }
        let middle = place.point(center(local));
        let half: Vector = std::array::from_fn(|i| (local[1][i] - local[0][i]) * 0.5);
        let reach: Vector = place
            .rotation
            .map(|row| (0..3).map(|i| row[i].abs() * half[i]).sum());
        [
            std::array::from_fn(|i| middle[i] - reach[i]),
            std::array::from_fn(|i| middle[i] + reach[i]),
        ]
    }

    /// What an object collides with, in its own space.
    fn solid(&mut self, id: u32) -> Rc<Solid> {
        if self.host.is_a(id, "ForceFieldBare") {
            return Rc::new(Solid {
                triangles: cube(),
                parts: Vec::new(),
                bounds: [[0.; 3], [1.; 3]],
            });
        }
        let path: Rc<str> = if self.host.is_a(id, "InteriorInstance") {
            format!("interiors/{}", self.host.text(id, "interiorFile")).into()
        } else {
            format!("shapes/{}", self.shape_file(id)).into()
        };
        if let Some(known) = self.host.space.hulls.get(&path) {
            return known.clone();
        }
        let found = self.files.read(&path).and_then(|bytes| {
            if path.starts_with("interiors/") {
                let solid = interior::solid(&bytes)?;
                return Ok(Solid {
                    triangles: solid.seen,
                    parts: solid.parts,
                    bounds: solid.bounds,
                });
            }
            // Plants and the like have no collision details.
            let model = Model::read(&bytes)?;
            Ok(Solid {
                triangles: model.hull(),
                parts: Vec::new(),
                bounds: model.bounds,
            })
        });
        let solid = Rc::new(found.unwrap_or_else(|e| {
            self.unusable(&path, e);
            Default::default()
        }));
        self.host.space.hulls.insert(path, solid.clone());
        solid
    }
    fn build_world(&mut self) -> World {
        // Cells must be wide enough for the largest player.
        self.host.space.changed.clear();
        self.host.space.solid.clear();
        for id in self.host.space.placed.clone() {
            self.host.moved(id);
        }
        let Some(terrain) = self.host.terrain() else {
            return World::empty();
        };
        let heights = self.terrain_heights(terrain);
        let holes = crate::terrain::empty_squares(&self.host.text(terrain, "emptySquares"));
        World::with_terrain(
            self.host.position(terrain),
            self.host.number(terrain, "squareSize"),
            &heights,
            &holes.unwrap_or_else(|_| vec![0; heights.len()]),
            self.host.type_mask(terrain),
        )
    }
    /// Heights of all 256 rows of a terrain, in metres.
    pub(super) fn terrain_heights(&mut self, terrain: u32) -> Vec<f32> {
        let path = format!("terrains/{}", self.host.text(terrain, "terrainFile"));
        let bytes = self.files.read(&path).unwrap_or_else(|e| {
            self.unusable(&path, e);
            Vec::new()
        });
        // A version byte, then 256 rows of heights in 1/32 m.
        let raw = bytes.get(1..131_073).unwrap_or(&[0; 131_072]);
        raw.as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(u16::from_le_bytes(*b)) / 32.)
            .collect()
    }
    pub(super) fn spawn_nodes(&mut self) -> Rc<Nodes> {
        if let Some(nodes) = &self.host.space.nodes {
            return nodes.clone();
        }
        let terrain = self.host.terrain();
        let name = terrain.map(|id| self.host.text(id, "terrainFile"));
        let name = name.unwrap_or_default();
        let path = format!("terrains/{}.spn", name.trim_end_matches(".ter"));
        let nodes = match self.files.read(&path) {
            Ok(bytes) => Nodes::read(&bytes).unwrap_or_else(|e| {
                self.unusable(&path, e);
                Nodes::default()
            }),
            Err(_) => Nodes::default(),
        };
        let nodes = Rc::new(nodes);
        self.host.space.nodes = Some(nodes.clone());
        nodes
    }
    /// Use the geometry after bringing it up to date.
    pub(super) fn with_world<R>(&mut self, run: impl FnOnce(&mut Self, &mut World) -> R) -> R {
        let world = self.host.space.world.take();
        let mut world = world.unwrap_or_else(|| self.build_world());
        for id in std::mem::take(&mut self.host.space.changed) {
            if self.host.space.solid.remove(&id) {
                world.remove_object(id);
            }
            if !self.host.space.placed.contains(&id) || self.host.is_hidden(id) {
                continue;
            }
            let open = self.host.is_a(id, "ForceFieldBare") && !self.host.is_closed(id);
            if !open {
                let place = self.host.transform(id);
                let scale: Vector = self.host.floats(id, "scale");
                let point = |p: Vector| v(place.point(std::array::from_fn(|i| p[i] * scale[i])));
                let solid = self.solid(id);
                let mask = self.host.type_mask(id);
                let triangles: Vec<_> = solid.triangles.iter().map(|t| t.map(point)).collect();
                world.insert_object(id, mask, &triangles);
                let turned = |normal: Vector| {
                    let normal = std::array::from_fn(|i| normal[i] / scale[i]);
                    let normal = v(matrix::apply(place.rotation, normal));
                    normal * (1. / normal.length())
                };
                let parts = solid.parts.iter().map(|part| {
                    let faces = part.sides.iter().map(|side| {
                        let face = Face {
                            corners: Corners::More(
                                side.corners.iter().map(|p| point(*p)).collect(),
                            ),
                            normal: turned(side.normal),
                            owner: Some(id),
                            mask,
                        };
                        (face, side.groups)
                    });
                    let planes = part.planes.iter().map(|(n, groups)| (turned(*n), *groups));
                    Part::new(faces.collect(), planes.collect())
                });
                let parts: Vec<_> = parts.collect();
                if !parts.is_empty() {
                    world.insert_parts(id, parts);
                }
                self.host.space.solid.insert(id);
            }
        }
        let result = run(self, &mut world);
        self.host.space.world = Some(world);
        result
    }

    /// Where a line goes through the surface of a liquid.
    pub(super) fn cast_surface(&self, from: Vector, to: Vector) -> Option<Hit> {
        let waters = self.host.space.placed.iter().copied();
        let waters = waters.filter(|id| self.host.is_a(*id, "WaterBlock"));
        let hits = waters.filter_map(|id| {
            let corner = self.host.position(id);
            let size: Vector = self.host.floats(id, "scale");
            let top = corner[2] + size[2];
            let (above, below) = (from[2] - top, to[2] - top);
            if above * below > 0. || above == below {
                return None;
            }
            let part = above / (above - below);
            let point: Vector = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part);
            let within = |i: usize| (corner[i]..=corner[i] + size[i]).contains(&point[i]);
            let normal = [0., 0., 1.];
            let hit = Hit {
                object: id,
                point,
                normal,
            };
            (within(0) && within(1)).then_some((part, hit))
        });
        hits.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, hit)| hit)
    }
    /// The first thing on a line. Those in `exempt` are ignored, usually the
    /// shooter.
    pub(super) fn cast(
        &mut self,
        from: Vector,
        to: Vector,
        mask: u32,
        exempt: &[u32],
    ) -> Option<Hit> {
        let delta: Vector = std::array::from_fn(|i| to[i] - from[i]);
        let fixed = self.with_world(|_, world| world.cast_types(v(from), v(delta), mask, exempt));
        let mut best = fixed.map(|(point, normal, object)| Hit {
            object: object.or(self.host.terrain()).unwrap_or(0),
            point: array(point),
            normal: array(normal),
        });
        let length = |p: Vector| (0..3).map(|i| (p[i] - from[i]).powi(2)).sum::<f32>();
        if mask & self.types(&["Water"]) != 0 {
            let surface = self.cast_surface(from, to);
            best = match (best, surface) {
                (Some(a), Some(b)) if length(a.point) <= length(b.point) => Some(a),
                (a, b) => b.or(a),
            };
        }
        for id in self.host.boxed(mask) {
            if exempt.contains(&id) {
                continue;
            }
            let bounds = self.world_box(id);
            let Some((t, normal)) = enter(bounds, from, delta) else {
                continue;
            };
            let point = std::array::from_fn(|i| from[i] + delta[i] * t);
            if best
                .as_ref()
                .is_none_or(|b| length(point) < length(b.point))
            {
                best = Some(Hit {
                    object: id,
                    point,
                    normal,
                });
            }
        }
        best
    }
    pub(super) fn is_box_empty(&mut self, middle: Vector, half: Vector, mask: u32) -> bool {
        if self.with_world(|_, world| world.touches(v(middle), v(half), mask)) {
            return false;
        }
        let around = [
            std::array::from_fn(|i| middle[i] - half[i]),
            std::array::from_fn(|i| middle[i] + half[i]),
        ];
        let mut boxed = self.host.boxed(mask).into_iter();
        !boxed.any(|id| overlap(self.world_box(id), around))
    }
    /// Whether nothing solid reaches into a box that is turned.
    pub(super) fn is_block_empty(
        &mut self,
        middle: Vector,
        half: Vector,
        turn: Rotation,
        mask: u32,
    ) -> bool {
        let block = Block {
            center: v(middle),
            half: v(half),
            sides: matrix::transpose(turn).map(v),
        };
        self.with_world(|_, world| !world.touches_block(block, mask, &[]))
    }
    /// Objects whose boxes reach into this one.
    pub(super) fn inside(&mut self, around: Bounds, mask: u32) -> Vec<u32> {
        let mut found = self.host.matching(mask);
        // Terrain is everywhere.
        found.retain(|id| {
            self.host.is_a(*id, "TerrainBlock") || overlap(self.world_box(*id), around)
        });
        found
    }
}
impl Sim {
    /// Movable things collide as boxes.
    fn is_boxed(&self, id: u32) -> bool {
        self.is_a(id, "ShapeBase") && !SOLID.iter().any(|class| self.is_a(id, class))
    }
}

/// Where a view looks.
pub(super) fn forward(turn: Rotation) -> Vector {
    matrix::apply(turn, [0., 1., 0.])
}
