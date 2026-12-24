// Offline collision against terrain, rendered structures and fixed turret hulls. Vegetation
// and animated collision details are deliberately excluded from this index.
mod hull;
pub(crate) use hull::{add_edges, Contact, Hull, Pose};

use crate::{
    settings::ground::{Ground, Surface},
    Mesh, Terrain,
};
use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct V(pub f32, pub f32, pub f32);
impl Add for V {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self(self.0 + b.0, self.1 + b.1, self.2 + b.2)
    }
}
impl Sub for V {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self(self.0 - b.0, self.1 - b.1, self.2 - b.2)
    }
}
impl Mul<f32> for V {
    type Output = Self;
    fn mul(self, b: f32) -> Self {
        Self(self.0 * b, self.1 * b, self.2 * b)
    }
}
impl V {
    pub fn dot(self, b: Self) -> f32 {
        self.0 * b.0 + self.1 * b.1 + self.2 * b.2
    }
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }
    pub fn limited(self, max: f32) -> Self {
        self * (max / self.length().max(max).max(1e-8))
    }
    pub fn planar(self, n: Self) -> Self {
        self - n * self.dot(n)
    }
    pub fn cross(self, b: Self) -> Self {
        Self(
            self.1 * b.2 - self.2 * b.1,
            self.2 * b.0 - self.0 * b.2,
            self.0 * b.1 - self.1 * b.0,
        )
    }
}

pub(crate) const UP: V = V(0., 0., 1.);
const RADIUS: f32 = 0.6;
const CELL: f32 = 8.;
const WIDTH: usize = 256;

#[derive(Clone, Copy)]
enum Body {
    Station(u16),
    Geometry,
    Static,
    MovementOnly,
    /// An object of the script engine, with the original's type mask.
    Object {
        id: u32,
        mask: u32,
    },
}
#[derive(Clone, Copy)]
struct Triangle {
    body: Body,
    wreck: bool,
    generator: u8,
    surface: Surface,
    a: V,
    b: V,
    c: V,
    n: V,
}
/// A box that is turned, given by the directions of its sides.
#[derive(Clone, Copy)]
pub(crate) struct Block {
    pub center: V,
    pub half: V,
    pub sides: [V; 3],
}
impl Block {
    /// A point in the box's own space.
    fn local(&self, p: V) -> V {
        self.turned(p - self.center)
    }
    fn turned(&self, p: V) -> V {
        V(
            p.dot(self.sides[0]),
            p.dot(self.sides[1]),
            p.dot(self.sides[2]),
        )
    }
    fn back(&self, V(x, y, z): V) -> V {
        self.sides[0] * x + self.sides[1] * y + self.sides[2] * z
    }
    /// Half the size of the upright box around it.
    fn reach(&self) -> V {
        let far = |axis: fn(V) -> f32| {
            let [x, y, z] = self.sides.map(|side| axis(side).abs());
            x * self.half.0 + y * self.half.1 + z * self.half.2
        };
        V(far(|v| v.0), far(|v| v.1), far(|v| v.2))
    }
}
impl Triangle {
    // A ray can intersect a triangle's plane far outside the triangle,
    // especially on long sight lines through a multi-storey interior.
    #[inline]
    fn near_bounds(&self, p: V, pad: f32) -> bool {
        let overlaps = |v: f32, a: f32, b: f32, c: f32| {
            v + pad >= a.min(b).min(c) && v - pad <= a.max(b).max(c)
        };
        overlaps(p.2, self.a.2, self.b.2, self.c.2)
            && overlaps(p.0, self.a.0, self.b.0, self.c.0)
            && overlaps(p.1, self.a.1, self.b.1, self.c.1)
    }
    /// Separating axes: the box's sides, the face and each pair of edges.
    fn meets_box(&self, center: V, half: V) -> bool {
        let [a, b, c] = [self.a, self.b, self.c].map(|p| p - center);
        let sides = [V(1., 0., 0.), V(0., 1., 0.), UP];
        let apart = |axis: V| {
            let [p, q, r] = [a, b, c].map(|v| v.dot(axis));
            let reach =
                half.0 * axis.0.abs() + half.1 * axis.1.abs() + half.2 * axis.2.abs() + 1e-6;
            p.min(q).min(r) > reach || p.max(q).max(r) < -reach
        };
        let edges = [b - a, c - b, a - c];
        let crossed = || sides.iter().flat_map(|s| edges.map(|e| s.cross(e)));
        !(sides.into_iter().any(apart) || apart(self.n) || crossed().any(apart))
    }
    /// When a box moving by `delta` first meets the face, and the face's normal
    /// on the box's side. Touching is not meeting.
    fn sweep(&self, center: V, half: V, delta: V) -> Option<(f32, V)> {
        let side = (center - self.a).dot(self.n);
        let normal = if side < 0. { self.n * -1. } else { self.n };
        if normal.dot(delta) >= 0. {
            return None;
        }
        let corners = [self.a, self.b, self.c].map(|p| p - center);
        let sides = [V(1., 0., 0.), V(0., 1., 0.), UP];
        let edges = [self.b - self.a, self.c - self.b, self.a - self.c];
        let crossed = sides.iter().flat_map(|s| edges.map(|e| s.cross(e)));
        let (mut first, mut last) = (0f32, 1f32);
        for axis in sides.into_iter().chain([normal]).chain(crossed) {
            let length = axis.length();
            if length < 1e-4 {
                continue;
            }
            let axis = axis * (1. / length);
            let [p, q, r] = corners.map(|v| v.dot(axis));
            // Ignore overlaps smaller than rounding errors.
            let reach =
                half.0 * axis.0.abs() + half.1 * axis.1.abs() + half.2 * axis.2.abs() - 1e-3;
            let (low, high) = (p.min(q).min(r) - reach, p.max(q).max(r) + reach);
            let speed = delta.dot(axis);
            if speed.abs() < 1e-9 {
                if low >= 0. || high <= 0. {
                    return None;
                }
                continue;
            }
            let (enter, leave) = (low / speed, high / speed);
            first = first.max(enter.min(leave));
            last = last.min(enter.max(leave));
            if first >= last {
                return None;
            }
        }
        Some((first, normal))
    }
    fn nearest(self, p: V) -> V {
        let mut best = f32::INFINITY;
        let mut closest = self.a;
        let mut inside = true;
        for (a, b) in [(self.a, self.b), (self.b, self.c), (self.c, self.a)] {
            let side = b - a;
            let ap = p - a;
            if side.cross(ap).dot(self.n) < 0. {
                inside = false;
            }
            let q = a + side * (ap.dot(side) / side.dot(side)).clamp(0., 1.);
            let d = q - p;
            if d.dot(d) < best {
                best = d.dot(d);
                closest = q;
            }
        }
        if inside {
            p - self.n * (p - self.a).dot(self.n)
        } else {
            closest
        }
    }
}

// Internal collision bits, independent of the network representation.
pub(crate) const TERRAIN: u32 = 1;
pub(crate) const INTERIOR: u32 = 2;
pub(crate) const PLAYER_MASK: u32 = 4;
pub(crate) const DAMAGEABLE_ITEM_MASK: u32 = 4096;
pub(crate) const ITEM_MASK: u32 = 64;
pub(crate) const VEHICLE_MASK: u32 = 16;
pub(crate) const TURRET_MASK: u32 = 32;
pub(crate) const STATIC: u32 = 8;

pub(crate) fn type_mask(name: &str) -> Option<u32> {
    Some(match name {
        "$typemasks::playerobjecttype" => PLAYER_MASK,
        "$typemasks::staticshapeobjecttype" | "$typemasks::staticobjecttype" => STATIC,
        "$typemasks::stationobjecttype" => 512,
        "$typemasks::generatorobjecttype" => 1024,
        "$typemasks::sensorobjecttype" => 2048,
        "$typemasks::damagableitemobjecttype" => DAMAGEABLE_ITEM_MASK,
        "$typemasks::terrainobjecttype" => TERRAIN,
        "$typemasks::interiorobjecttype" => INTERIOR,
        "$typemasks::vehicleobjecttype" => VEHICLE_MASK,
        "$typemasks::turretobjecttype" => TURRET_MASK,
        "$typemasks::itemobjecttype" => ITEM_MASK,
        "$typemasks::forcefieldobjecttype" => 128,
        "$typemasks::moveableobjecttype" => 256,
        _ => return None,
    })
}

// Reject other floors in the same grid cell before fetching a full triangle.
#[derive(Clone, Copy)]
struct CellFace {
    index: u32,
    low: f32,
    high: f32,
}

pub(crate) struct World {
    pub pad_fixtures: Vec<Option<usize>>,
    /// The largest body that will move here. Set it before inserting faces.
    pub(crate) pad: f32,
    pub(crate) role_size: Option<V>,
    /// Script objects that whoever moves next can pass.
    pub(crate) passable: Vec<u32>,
    /// Faces of each script object.
    owned: std::collections::HashMap<u32, Vec<u32>>,
    /// Places in `faces` that nothing refers to.
    unused: Vec<u32>,
    pub destroyed: u8,
    pub generators: Vec<(u8, V, V)>,
    terrain_faces: usize,
    /// Terrain's bits in a query mask.
    terrain_mask: u32,
    object_starts: std::collections::BTreeMap<u32, Option<u32>>,
    repeat: Option<(V, f32)>,
    faces: Vec<Triangle>,
    cells: Vec<Vec<CellFace>>,
}
impl World {
    pub fn new(t: &Terrain, mesh: &Mesh, ground: &Ground) -> Self {
        let layers: Vec<_> = t
            .materials
            .names
            .iter()
            .map(|name| ground.material(&format!("terrain/{name}"), Surface::Soft))
            .collect();
        let structures: Vec<_> = mesh
            .names
            .iter()
            .map(|name| ground.material(name, Surface::Metal))
            .collect();
        // The terrain shader interpolates weights on each triangle. Use the
        // strongest layer at its centroid for a stable contact sound.
        let surface = |corners: [usize; 3]| {
            let mut best = Surface::Soft;
            let mut weight = 0u16;
            for (i, &layer) in layers.iter().enumerate() {
                let total = corners
                    .iter()
                    .map(|&j| u16::from(t.materials.weights[j][i]))
                    .sum::<u16>();
                if total > weight {
                    weight = total;
                    best = layer;
                }
            }
            best
        };
        let mut world = Self::empty();
        if let Some(tr2) = &t.tr2 {
            world.pad = world.pad.max(tr2.max_radius());
        }
        world.insert_heights(t.origin, t.spacing, &t.heights, &t.holes, surface);
        for &[a, b, c] in &t.crate_hulls {
            world.insert_tagged(a, b, c, Surface::Metal, 0, Body::Static);
        }
        let mut bounds = [None::<(V, V)>; 8];
        // Convert mesh offsets to face offsets while skipping degenerate triangles.
        let mut shapes = mesh.shape_starts.iter().peekable();
        for (i, tri) in mesh.vertices.as_chunks::<3>().0.iter().enumerate() {
            if let Some(live) = &t.tr2 {
                if let Some((_, (pos, file))) = shapes.next_if(|(start, _)| **start == i * 3) {
                    world
                        .object_starts
                        .insert(world.faces.len() as u32, live.mission_object(*pos, file));
                }
            }
            let [a, b, c] = tri.map(|v| V(v[0], v[1], v[2]));
            let layer = tri[0][3] as usize;
            // DTS generators use the otherwise unused lightmap U slot.
            let tag = if tri[0][11] == 0. {
                tri[0][6] as i16
            } else {
                0
            };
            let bit = tag as u8;
            if tag > 0 && bit.is_power_of_two() {
                let (lo, hi) = bounds[bit.trailing_zeros() as usize].get_or_insert((a, a));
                for p in [a, b, c] {
                    *lo = V(lo.0.min(p.0), lo.1.min(p.1), lo.2.min(p.2));
                    *hi = V(hi.0.max(p.0), hi.1.max(p.1), hi.2.max(p.2));
                }
            }
            world.insert_tagged(
                a,
                b,
                c,
                structures.get(layer).copied().unwrap_or(Surface::Metal),
                tag,
                if tri[0][11] == 0. && tri[0][6] == 0. && tri[0][7] <= -2048. {
                    Body::Station((((-tri[0][7] as usize) >> 11) - 1) as u16)
                } else if tri[0][11] == 0. {
                    Body::Static
                } else {
                    Body::Geometry
                },
            );
        }
        for (i, b) in bounds.into_iter().enumerate() {
            if let Some((lo, hi)) = b {
                world
                    .generators
                    .push((1 << i, (lo + hi) * 0.5, (hi - lo) * 0.5));
            }
        }
        world
    }
    pub fn empty() -> Self {
        Self {
            destroyed: 0,
            generators: Vec::new(),
            terrain_faces: 0,
            terrain_mask: TERRAIN,
            pad_fixtures: vec![],
            object_starts: Default::default(),
            repeat: None,
            faces: Vec::new(),
            pad: RADIUS,
            role_size: None,
            passable: vec![],
            owned: Default::default(),
            unused: vec![],
            cells: vec![Vec::new(); WIDTH * WIDTH],
        }
    }
    /// Add the terrain, which must come before everything else. `surface` gets
    /// the corners of each triangle.
    fn insert_heights(
        &mut self,
        origin: [f32; 3],
        spacing: f32,
        heights: &[f32],
        holes: &[u8],
        surface: impl Fn([usize; 3]) -> Surface,
    ) {
        self.repeat = Some((V(origin[0], origin[1], 0.), spacing * 256.));
        let point = |x: usize, y: usize| {
            V(
                origin[0] + x as f32 * spacing,
                origin[1] + y as f32 * spacing,
                origin[2] + heights[(x & 255) + 256 * (y & 255)],
            )
        };
        for y in 0..256 {
            for x in 0..256 {
                if holes[x + 256 * y] != 0 {
                    continue;
                }
                let b = point(x + 1, y);
                let c = point(x, y + 1);
                let next = (x + 1) & 255;
                let row = 256 * ((y + 1) & 255);
                let left = x + row;
                let right = next + 256 * y;
                self.insert_surface(point(x, y), b, c, surface([x + 256 * y, right, left]));
                self.insert_surface(
                    b,
                    point(x + 1, y + 1),
                    c,
                    surface([right, next + row, left]),
                );
            }
        }
        self.terrain_faces = self.faces.len();
    }
    /// The script engine's terrain. `mask` holds its type bits.
    pub(crate) fn with_terrain(
        origin: [f32; 3],
        spacing: f32,
        heights: &[f32],
        holes: &[u8],
        mask: u32,
        pad: f32,
    ) -> Self {
        let mut world = Self::empty();
        world.pad = world.pad.max(pad);
        world.terrain_mask = mask;
        world.insert_heights(origin, spacing, heights, holes, |_| Surface::Soft);
        world
    }
    pub(crate) fn insert_object(&mut self, id: u32, mask: u32, triangles: &[[V; 3]]) {
        for &[a, b, c] in triangles {
            let body = Body::Object { id, mask };
            let index = self.insert_tagged(a, b, c, Surface::Metal, 0, body);
            self.owned.entry(id).or_default().extend(index);
        }
    }
    /// The places of its faces in the list are used again.
    pub(crate) fn remove_object(&mut self, object: u32) {
        let Some(owned) = self.owned.remove(&object) else {
            return;
        };
        for &index in &owned {
            for cell in self.cells_of(index) {
                self.cells[cell].retain(|entry| entry.index != index);
            }
        }
        self.unused.extend(owned);
    }
    fn index(x: f32) -> usize {
        (((x + 1024.) / CELL).floor() as usize).min(WIDTH - 1)
    }
    #[cfg(test)]
    pub fn insert(&mut self, a: V, b: V, c: V) {
        self.insert_surface(a, b, c, Surface::Soft);
    }
    #[cfg(test)]
    pub fn insert_terrain(&mut self, a: V, b: V, c: V) {
        assert_eq!(self.terrain_faces, self.faces.len());
        self.insert(a, b, c);
        self.terrain_faces = self.faces.len();
    }
    pub fn insert_surface(&mut self, a: V, b: V, c: V, surface: Surface) {
        self.insert_tagged(a, b, c, surface, 0, Body::Geometry);
    }
    pub fn insert_body(&mut self, [a, b, c]: [V; 3]) {
        self.insert_tagged(a, b, c, Surface::Metal, 0, Body::MovementOnly);
    }
    /// Add a face. The result is its place in the list.
    fn insert_tagged(
        &mut self,
        a: V,
        b: V,
        c: V,
        surface: Surface,
        tag: i16,
        body: Body,
    ) -> Option<u32> {
        let n = (b - a).cross(c - a);
        let length = n.length();
        if length < 1e-6 {
            return None;
        }
        let face = Triangle {
            body,
            generator: tag.unsigned_abs() as u8,
            wreck: tag < 0,
            surface,
            a,
            b,
            c,
            n: n * (1. / length),
        };
        let index = if let Some(index) = self.unused.pop() {
            self.faces[index as usize] = face;
            index
        } else {
            self.faces.push(face);
            self.faces.len() as u32 - 1
        };
        let entry = CellFace {
            index,
            low: a.2.min(b.2).min(c.2) - 0.001,
            high: a.2.max(b.2).max(c.2) + 0.001,
        };
        for cell in self.cells_of(index) {
            self.cells[cell].push(entry);
        }
        Some(index)
    }
    fn cells_of(&self, index: u32) -> impl Iterator<Item = usize> + use<> {
        let Triangle { a, b, c, .. } = self.faces[index as usize];
        let pad = self.pad;
        // Pad each triangle by the body radius so a single cell lookup suffices.
        let range = |a: f32, b: f32, c: f32| {
            Self::index(a.min(b).min(c) - pad)..=Self::index(a.max(b).max(c) + pad)
        };
        let columns = range(a.0, b.0, c.0);
        range(a.1, b.1, c.1).flat_map(move |y| columns.clone().map(move |x| x + y * WIDTH))
    }
    // The central grid also holds unique mission geometry, including objects
    // beyond its edges. Reuse only the terrain prefix for neighbouring tiles.
    fn offsets(&self, a: V, b: V, pad: f32) -> impl Iterator<Item = V> {
        let (origin, span) = self.repeat.unwrap_or_default();
        let range = |lo: f32, hi: f32, base: f32| {
            let tile = |v: f32| ((v - base) / span).floor() as i32;
            if span <= 0. || !span.is_finite() {
                return 0..=0;
            }
            let first = tile(lo.min(hi) - pad);
            let last = tile(lo.max(hi) + pad);
            if last.saturating_sub(first) > 64 {
                return 0..=0;
            }
            first..=last
        };
        let x = range(a.0, b.0, origin.0);
        let y = range(a.1, b.1, origin.1);
        std::iter::once(V::default()).chain(y.flat_map(move |j| {
            x.clone().filter_map(move |i| {
                (i != 0 || j != 0).then_some(V(i as f32 * span, j as f32 * span, 0.))
            })
        }))
    }
    fn nearby(&self, p: V, bottom: f32, top: f32) -> impl Iterator<Item = Triangle> + '_ {
        self.offsets(p, p, self.pad).flat_map(move |offset| {
            let local = p - offset;
            self.cells[Self::index(local.0) + WIDTH * Self::index(local.1)]
                .iter()
                .filter_map(move |entry| {
                    if entry.high < bottom || entry.low > top {
                        return None;
                    }
                    let i = entry.index;
                    let mut face = self.faces[i as usize];
                    if matches!(face.body, Body::Object { id, .. } if self.passable.contains(&id)) {
                        return None;
                    }
                    if offset != V::default() {
                        if i as usize >= self.terrain_faces {
                            return None;
                        }
                        face.a = face.a + offset;
                        face.b = face.b + offset;
                        face.c = face.c + offset;
                    }
                    (face.wreck == (self.destroyed & face.generator != 0)).then_some(face)
                })
        })
    }
    // Trace the entire segment so a fast disc cannot pass through a thin wall.
    pub fn cast(&self, origin: V, delta: V) -> Option<V> {
        self.cast_normal(origin, delta).map(|(point, _)| point)
    }
    pub fn cast_normal(&self, origin: V, delta: V) -> Option<(V, V)> {
        self.cast_tagged(origin, delta).map(|(p, n, _)| (p, n))
    }
    pub fn cast_tagged(&self, origin: V, delta: V) -> Option<(V, V, u8)> {
        self.cast_except(origin, delta, 0)
    }
    pub fn cast_except(&self, origin: V, delta: V, ignore: u8) -> Option<(V, V, u8)> {
        self.cast_masked(origin, delta, ignore, u32::MAX)
    }
    pub fn cast_masked(&self, origin: V, delta: V, ignore: u8, mask: u32) -> Option<(V, V, u8)> {
        self.cast_face(origin, delta, ignore, mask)
            .map(|(p, n, g, _)| (p, n, g))
    }
    pub(crate) fn cast_combat(
        &self,
        origin: V,
        delta: V,
        mask: u32,
    ) -> Option<(V, V, u8, Option<usize>)> {
        let (p, n, g, i) = self.cast_face(origin, delta, 0, mask)?;
        let fixture = match self.faces[i as usize].body {
            Body::Station(pad) => self.pad_fixtures.get(pad as usize).copied().flatten(),
            _ => None,
        };
        Some((p, n, g, fixture))
    }
    pub(crate) fn cast_object(&self, origin: V, delta: V) -> Option<(V, V, Option<u32>)> {
        let (p, n, _, i) = self.cast_face(origin, delta, 0, u32::MAX)?;
        let id = self
            .object_starts
            .range(..=i)
            .next_back()
            .and_then(|(_, id)| *id);
        Some((p, n, id))
    }
    fn cast_face(&self, origin: V, delta: V, ignore: u8, mask: u32) -> Option<(V, V, u8, u32)> {
        self.trace::<false, true>(origin, delta, ignore, mask, &[])
    }

    fn kind(&self, index: usize) -> u32 {
        match self.faces[index].body {
            Body::Object { mask, .. } => mask,
            Body::Static | Body::Station(_) => STATIC,
            _ if index < self.terrain_faces => self.terrain_mask,
            _ => INTERIOR,
        }
    }
    /// The closest hit for the script engine: the point, its normal and the
    /// object, or `None` for the terrain. `exempt` is ignored.
    pub(crate) fn cast_types(
        &self,
        origin: V,
        delta: V,
        mask: u32,
        exempt: &[u32],
    ) -> Option<(V, V, Option<u32>)> {
        let (point, normal, _, index) =
            self.trace::<false, true>(origin, delta, 0, mask, exempt)?;
        let object = match self.faces[index as usize].body {
            Body::Object { id, .. } => Some(id),
            _ => None,
        };
        Some((point, normal, object))
    }
    /// Faces of these types near a box. One face can come up several times.
    fn around(&self, low: V, high: V, mask: u32) -> impl Iterator<Item = (usize, V)> + '_ {
        self.offsets(low, high, 0.).flat_map(move |offset| {
            let (low, high) = (low - offset, high - offset);
            let columns = Self::index(low.0)..=Self::index(high.0);
            let cells = (Self::index(low.1)..=Self::index(high.1))
                .flat_map(move |y| columns.clone().map(move |x| x + WIDTH * y));
            cells.flat_map(move |cell| {
                self.cells[cell].iter().filter_map(move |entry| {
                    let index = entry.index as usize;
                    let near = entry.high >= low.2
                        && entry.low <= high.2
                        && (offset == V::default() || index < self.terrain_faces)
                        && mask & self.kind(index) != 0;
                    near.then_some((index, offset))
                })
            })
        })
    }
    /// Whether any face of these types reaches into a box.
    pub(crate) fn touches(&self, center: V, half: V, mask: u32) -> bool {
        self.around(center - half, center + half, mask)
            .any(|(index, offset)| self.faces[index].meets_box(center - offset, half))
    }
    /// The same for a box that is turned.
    pub(crate) fn touches_block(&self, block: Block, mask: u32, exempt: &[u32]) -> bool {
        let reach = block.reach();
        self.around(block.center - reach, block.center + reach, mask)
            .any(|(index, offset)| {
                let owner = self.owner(index);
                !owner.is_some_and(|id| exempt.contains(&id))
                    && self
                        .turned(&block, index, offset)
                        .meets_box(V::default(), block.half)
            })
    }
    /// A face as the box sees it.
    fn turned(&self, block: &Block, index: usize, offset: V) -> Triangle {
        let face = self.faces[index];
        let [a, b, c] = [face.a, face.b, face.c].map(|p| block.local(p + offset));
        let n = block.turned(face.n);
        Triangle { a, b, c, n, ..face }
    }
    fn owner(&self, index: usize) -> Option<u32> {
        match self.faces[index].body {
            Body::Object { id, .. } => Some(id),
            _ => None,
        }
    }
    /// Where a hull touches faces of these types, or is within `reach` of them.
    pub(crate) fn contacts(
        &self,
        hull: &Hull,
        pose: Pose,
        reach: f32,
        mask: u32,
        exempt: &[u32],
        found: &mut Vec<Contact>,
    ) {
        let [low, high] = hull.bounds(pose);
        let around = V(reach, reach, reach);
        let mut edges = Vec::new();
        for (index, offset) in self.around(low - around, high + around, mask) {
            let owner = self.owner(index);
            if owner.is_some_and(|id| exempt.contains(&id)) {
                continue;
            }
            let face = self.faces[index];
            let corners = [face.a, face.b, face.c].map(|p| p + offset);
            let ground = index < self.terrain_faces;
            edges.extend(hull.touch(pose, corners, reach, ground, owner, found));
        }
        add_edges(edges, found);
    }
    /// The first face that a turned box meets, as in `sweep`.
    pub(crate) fn sweep_block(
        &self,
        block: Block,
        delta: V,
        mask: u32,
        exempt: &[u32],
    ) -> Option<(f32, V, Option<u32>)> {
        let (reach, end) = (block.reach(), block.center + delta);
        let low = V(
            block.center.0.min(end.0),
            block.center.1.min(end.1),
            block.center.2.min(end.2),
        ) - reach;
        let high = V(
            block.center.0.max(end.0),
            block.center.1.max(end.1),
            block.center.2.max(end.2),
        ) + reach;
        let way = block.turned(delta);
        let hits = self.around(low, high, mask).filter_map(|(index, offset)| {
            let owner = self.owner(index);
            if owner.is_some_and(|id| exempt.contains(&id)) {
                return None;
            }
            let face = self.turned(&block, index, offset);
            let (part, normal) = face.sweep(V::default(), block.half, way)?;
            Some((part, block.back(normal), owner))
        });
        hits.min_by(|a, b| {
            let square = |n: V| n.dot(delta);
            a.0.total_cmp(&b.0)
                .then(square(a.1).total_cmp(&square(b.1)))
        })
    }
    /// The first face a moving box meets: how far along `delta`, the normal
    /// towards the box and the object, or `None` for the terrain.
    pub(crate) fn sweep(
        &self,
        center: V,
        half: V,
        delta: V,
        mask: u32,
    ) -> Option<(f32, V, Option<u32>)> {
        let end = center + delta;
        let low = V(
            center.0.min(end.0),
            center.1.min(end.1),
            center.2.min(end.2),
        ) - half;
        let high = V(
            center.0.max(end.0),
            center.1.max(end.1),
            center.2.max(end.2),
        ) + half;
        let hits = self.around(low, high, mask).filter_map(|(index, offset)| {
            let (part, normal) = self.faces[index].sweep(center - offset, half, delta)?;
            let object = match self.faces[index].body {
                Body::Object { id, .. } => Some(id),
                _ => None,
            };
            Some((part, normal, object))
        });
        // Of faces met together, take the one that is hit most squarely.
        hits.min_by(|a, b| {
            let square = |n: V| n.dot(delta);
            a.0.total_cmp(&b.0)
                .then(square(a.1).total_cmp(&square(b.1)))
        })
    }
    /// Script objects within `margin` of a player at `feet`.
    pub(crate) fn touched(&self, feet: V, margin: f32) -> Vec<u32> {
        let (radius, offsets) = self.spheres();
        let radius = radius + margin;
        let mut found = Vec::new();
        for face in self.nearby(feet, feet.2 - margin, feet.2 + offsets[2] + radius) {
            let Body::Object { id, .. } = face.body else {
                continue;
            };
            let near = |offset: f32| {
                let center = feet + UP * offset;
                (center - face.nearest(center)).length() < radius
            };
            if !found.contains(&id) && offsets.into_iter().any(near) {
                found.push(id);
            }
        }
        found
    }

    /// Visibility needs only an obstruction. Keep closest-hit queries independent.
    pub(crate) fn obstructed(&self, origin: V, delta: V, mask: u32) -> bool {
        self.trace::<true, true>(origin, delta, 0, mask, &[])
            .is_some()
    }

    fn trace<const ANY: bool, const PRUNE: bool>(
        &self,
        origin: V,
        delta: V,
        ignore: u8,
        mask: u32,
        exempt: &[u32],
    ) -> Option<(V, V, u8, u32)> {
        let mut hit = 0;
        let mut generator = 0;
        let mut normal = UP;
        let range = |a: f32, b: f32| Self::index(a.min(b))..=Self::index(a.max(b));
        let mut nearest = 2.;
        for offset in self.offsets(origin, origin + delta, 0.) {
            let origin = origin - offset;
            let end = origin + delta;
            for y in range(origin.1, end.1) {
                let mut columns = range(origin.0, end.0);
                if ANY && delta.1.abs() > CELL && delta.0.abs() > CELL {
                    // Clip the segment to this row. Border cells also hold outlying
                    // objects, so leave the outward edge unbounded. Expand for
                    // floating point error at cell boundaries.
                    let pad = 0.001
                        + 8. * f32::EPSILON
                            * (origin.0.abs()
                                + origin.1.abs()
                                + delta.0.abs()
                                + delta.1.abs()
                                + 1024.);
                    let x_at =
                        |y: f32| origin.0 + delta.0 * ((y - origin.1) / delta.1).clamp(0., 1.);
                    let low = y as f32 * CELL - 1024.;
                    let a = x_at(if y == 0 { f32::NEG_INFINITY } else { low - pad });
                    let b = x_at(if y == WIDTH - 1 {
                        f32::INFINITY
                    } else {
                        low + CELL + pad
                    });
                    columns = (*columns.start()).max(Self::index(a.min(b) - pad))
                        ..=(*columns.end()).min(Self::index(a.max(b) + pad));
                }
                for x in columns {
                    for entry in &self.cells[x + WIDTH * y] {
                        let index = entry.index;
                        if offset != V::default() && index as usize >= self.terrain_faces {
                            // Terrain indices precede every structure in this cell.
                            break;
                        }
                        if PRUNE
                            && (entry.high < origin.2.min(end.2) || entry.low > origin.2.max(end.2))
                        {
                            continue;
                        }
                        let face = self.faces[index as usize];
                        // Weapon sweeps and repair rays use the combat object ID.
                        if matches!(face.body, Body::MovementOnly) {
                            continue;
                        }
                        if matches!(face.body, Body::Object { id, .. } if exempt.contains(&id)) {
                            continue;
                        }
                        if mask != u32::MAX {
                            let kind = self.kind(index as usize);
                            if mask & kind == 0 {
                                continue;
                            }
                        }
                        if face.generator & ignore != 0
                            || face.wreck != (self.destroyed & face.generator != 0)
                        {
                            continue;
                        }
                        let denom = delta.dot(face.n);
                        if denom.abs() < 1e-7 {
                            continue;
                        }
                        let t = (face.a - origin).dot(face.n) / denom;
                        if !(0.0..=1.).contains(&t) || t >= nearest {
                            continue;
                        }
                        let point = origin + delta * t;
                        if PRUNE && !face.near_bounds(point, 0.001) {
                            continue;
                        }
                        if (face.nearest(point) - point).length() < 0.0005 {
                            if ANY {
                                return Some((point + offset, face.n, face.generator, index));
                            }
                            hit = index;
                            generator = face.generator;
                            nearest = t;
                            normal = if denom < 0. { face.n } else { face.n * -1. };
                        }
                    }
                }
            }
        }
        (nearest <= 1.).then_some((origin + delta * nearest, normal, generator, hit))
    }
    // Recorded feet can lie slightly above or below the reconstructed
    // mesh. Use a short vertical probe without moving the actor.
    pub(crate) fn foot_surface(&self, feet: V) -> Option<Surface> {
        let (_, normal, _, index) = self.cast_face(feet + UP * 0.2, UP * (-0.5), 0, u32::MAX)?;
        (normal.2 > 0.5).then(|| self.faces[index as usize].surface)
    }

    pub fn floor(&self, p: V) -> Option<f32> {
        self.nearby(p, f32::NEG_INFINITY, p.2)
            .filter_map(|face| {
                if face.n.2.abs() < 0.001 {
                    return None;
                }
                let z = p.2 + (face.a - p).dot(face.n) / face.n.2;
                let q = V(p.0, p.1, z);
                (z <= p.2 && (face.nearest(q) - q).length() < 0.001).then_some(z)
            })
            .max_by(f32::total_cmp)
    }
    // Approximate the armour volume with overlapping spheres. Keep the tested base dimensions.
    fn spheres(&self) -> (f32, [f32; 3]) {
        if let Some(V(x, y, z)) = self.role_size {
            let r = x.min(y) * 0.5;
            (r, [r, z * 0.5, z - r])
        } else {
            (RADIUS, [RADIUS, 1.15, 1.7])
        }
    }
    pub fn resolve(&self, feet: &mut V, velocity: &mut V) -> Option<(V, Surface)> {
        let (radius, offsets) = self.spheres();
        let mut support: Option<(V, Surface)> = None;
        for _ in 0..6 {
            let mut depth = 0.;
            let mut normal = UP;
            let mut surface = Surface::Soft;
            for face in self.nearby(
                *feet,
                feet.2 + offsets[0].min(offsets[2]) - radius,
                feet.2 + offsets[0].max(offsets[2]) + radius,
            ) {
                for offset in offsets {
                    let center = *feet + UP * offset;
                    if (center - face.a).dot(face.n).abs() >= radius {
                        continue;
                    }
                    let delta = center - face.nearest(center);
                    let distance = delta.length();
                    if radius - distance > depth && distance > 1e-6 {
                        normal = delta * (1. / distance);
                        surface = face.surface;
                        depth = radius - distance;
                    }
                }
            }
            if depth <= 0. {
                break;
            }
            *feet = *feet + normal * (depth + 0.00005);
            let into = velocity.dot(normal);
            if into < 0. {
                *velocity = *velocity - normal * into;
            }
            if normal.2 > 0. && support.is_none_or(|(old, _)| normal.2 > old.2) {
                support = Some((normal, surface));
            }
        }
        support
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires local installer"]
    fn interior_crates_block_motion_and_support_players() -> std::io::Result<()> {
        let (inv, settings) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER))?;
        let (t, _, _) = inv.hunters("agentsoffortune")?;
        let crates: Vec<_> = t.shapes.iter().filter(|s| s.is_stackable()).collect();
        assert_eq!(crates.len(), 16);
        assert_eq!(t.crate_hulls.len(), 12 * crates.len());
        // No render geometry. Test a rotated box from the actual mission.
        let world = World::new(&t, &Mesh::default(), &settings.ground);
        let shape = crates
            .iter()
            .find(|s| s.file == "stackable3m.dts" && s.rotation[2].abs() > 0.1)
            .unwrap();
        let [x, y, z] = shape.position;
        let origin = V(x, y, z);
        let [a, b, c] = crate::shape::rotate(shape.rotation, [0., 1., 0.]);
        let outward = V(a, b, c);
        let mut feet = origin + outward * 1.5;
        let mut velocity = outward * (-6.);
        world.resolve(&mut feet, &mut velocity);
        assert!((feet - origin).dot(outward) > 1.59);
        assert!(velocity.length() < 0.001);
        let eye = origin + UP + outward * 1.8;
        let hit = world.cast_masked(eye, outward * (-2.), 0, STATIC).unwrap();
        assert!(((hit.0 - origin).dot(outward) - 1.01).abs() < 0.01);
        assert!(world
            .cast_masked(eye, outward * (-2.), 0, INTERIOR)
            .is_none());
        let mut feet = origin + UP * 2.;
        let mut fall = UP * (-3.);
        let (normal, _) = world.resolve(&mut feet, &mut fall).unwrap();
        assert!(normal.2 > 0.999 && fall.length() < 0.001);
        assert!((feet.2 - z - 2.036).abs() < 0.002);
        Ok(())
    }

    #[test]
    fn stacked_floors_keep_nearest_hit_and_sphere_contacts() {
        let mut world = World::empty();
        for z in [-20., 0., 4., 20.] {
            world.insert(V(-5., -5., z), V(5., -5., z), V(0., 5., z));
        }
        assert_eq!(world.floor(V(0., 0., 3.)), Some(0.));
        for (origin, delta) in [
            (UP * 2., UP * 30.),
            (UP * 6., UP * (-30.)),
            (UP * 2., V(1., 1., 0.)),
        ] {
            assert_eq!(
                world.cast_face(origin, delta, 0, u32::MAX),
                world.trace::<false, false>(origin, delta, 0, u32::MAX, &[])
            );
        }
        let mut feet = UP * 1.8;
        let mut velocity = UP;
        world.resolve(&mut feet, &mut velocity);
        assert!((feet.2 - 1.7).abs() < 0.001);
        assert!(velocity.length() < 0.001);
    }

    #[test]
    fn visibility_matches_full_ray() {
        let mut world = World::empty();
        world.repeat = Some((V(-1024., -1024., 0.), 2048.));
        for x in -6..=6 {
            for y in -6..=6 {
                let p = V(x as f32 * 16., y as f32 * 16., ((x * y) % 7) as f32);
                world.insert_terrain(p, p + V(13., 0., 0.), p + V(0., 14., 2.));
            }
        }
        for y in [-1120., 0., 1120.] {
            world.insert(V(-8., y, -10.), V(8., y, -10.), V(0., y, 10.));
        }
        let check = |a: V, b: V, mask| {
            // Retain the exhaustive rectangle scan as a test oracle for
            // closest-hit position, normal and object identity as well.
            assert_eq!(
                world.cast_face(a, b - a, 0, mask),
                world.trace::<false, false>(a, b - a, 0, mask, &[]),
                "{a:?} to {b:?}"
            );
            assert_eq!(
                world.obstructed(a, b - a, mask),
                world.cast_masked(a, b - a, 0, mask).is_some(),
                "{a:?} to {b:?}"
            );
        };
        for i in -48..=48 {
            let d = i as f32 * 2.;
            for mask in [TERRAIN, INTERIOR, u32::MAX] {
                let a = V(d, -100., 10.);
                let b = V(-d, 100., -10.);
                check(a, b, mask);
                check(b, a, mask);
                check(a, V(-100., d, -10.), mask);
                check(a, a, mask);
            }
        }
        for y in [-1120., 1120.] {
            check(V(-55., y - 30., 0.), V(55., y + 30., 0.), INTERIOR);
        }
        check(V(2016., -32., 30.), V(2080., 32., -30.), TERRAIN);
    }

    #[test]
    #[ignore = "requires local installer"]
    fn turret_hulls() {
        let (inv, _) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        // The large base has a second, raised hull offset along local -Y.
        for (file, faces, x, height, left, side_z) in [
            ("turret_base_large.dts", 24, 40.55, 12.513, 38.88, 10.65),
            ("turret_sentry.dts", 12, 40., 9.967, 39.553, 9.68),
        ] {
            let shape = crate::Shape {
                file: file.into(),
                position: [40., 20., 10.],
                scale: [1.; 3],
                rotation: crate::shape::mission_rotation("0 0 1 90").unwrap(),
            };
            let mut world = World::empty();
            for tri in inv.fixture_collision(&shape).unwrap() {
                world.insert_body(tri);
            }
            assert_eq!(world.faces.len(), faces);
            let above = V(x, 20., 30.);
            let top = world.floor(above).unwrap();
            assert!((top - height).abs() < 0.001);
            assert!(world.cast(above, UP * -40.).is_none());
            let mut feet = V(x, 20., top - 0.05);
            let mut velocity = UP * -4.;
            let (normal, surface) = world.resolve(&mut feet, &mut velocity).unwrap();
            assert!(matches!(surface, Surface::Metal) && normal.2 > 0.99 && feet.2 >= top);
            assert!(velocity.length() < 0.001);
            let mut feet = V(left - RADIUS + 0.1, 20., side_z - RADIUS);
            let mut velocity = V(4., 0., 0.);
            world.resolve(&mut feet, &mut velocity);
            assert!((feet.0 + RADIUS - left).abs() < 0.001);
            assert!(velocity.length() < 0.001);
        }
    }
    #[test]
    fn role_radius_reaches_across_cell_boundary() {
        let mut world = World::empty();
        world.pad = 3.1;
        world.insert(V(1., -10., 0.), V(1., 10., 0.), V(1., 0., 20.));
        let mut feet = V(-1., 0., 0.);
        let mut velocity = V(1., 0., 0.);
        world.resolve(&mut feet, &mut velocity);
        assert_eq!(feet.0, -1.);
        world.role_size = Some(V(6.2, 6.2, 9.));
        world.resolve(&mut feet, &mut velocity);
        assert!((feet.0 + 2.1).abs() < 0.001);
        assert_eq!(velocity.0, 0.);
    }
    #[test]
    fn periodic_floor_and_sweeps_do_not_duplicate_structures() {
        let mut world = World::empty();
        world.repeat = Some((V(-4., -4., 0.), 8.));
        world.insert_terrain(V(-4., -4., 0.), V(4., -4., 0.), V(-4., 4., 0.));
        world.insert_terrain(V(4., -4., 0.), V(4., 4., 0.), V(-4., 4., 0.));
        world.insert(V(-4., -4., 1.), V(4., -4., 1.), V(-4., 4., 1.));
        assert_eq!(world.floor(V(-1., -1., 3.)), Some(1.));
        let remote = V(-17., 7., 3.);
        assert_eq!(world.floor(remote), Some(0.));
        assert_eq!(world.cast(remote, UP * (-5.)), Some(V(-17., 7., 0.)));
        assert_eq!(world.cast_masked(remote, UP * (-5.), 0, INTERIOR), None);
        assert_eq!(
            world.cast(V(3., 1., 2.), V(4., 0., -4.)),
            Some(V(5., 1., 0.))
        );
        let mut feet = V(4.01, 1., -0.1);
        assert!(world.resolve(&mut feet, &mut V::default()).is_some());
        assert!(feet.2.abs() < 0.001);
    }

    #[test]
    fn wreck_replaces_intact_collision_and_blast_can_ignore_its_source() {
        let mut w = World::empty();
        for (height, tag) in [(3., 1), (1., -1), (0., 0)] {
            w.insert_tagged(
                V(-2., -2., height),
                V(2., -2., height),
                V(0., 2., height),
                Surface::Metal,
                tag,
                Body::Static,
            );
        }
        let eye = UP * 4.;
        assert_eq!(w.floor(eye), Some(3.));
        assert_eq!(w.cast(eye, UP * -5.), Some(UP * 3.));
        assert_eq!(w.cast_except(eye, UP * -5., 1).unwrap().0, V::default());
        w.destroyed = 1;
        assert_eq!(w.floor(eye), Some(1.));
        assert_eq!(w.cast(eye, UP * -5.), Some(UP));
    }

    #[test]
    fn floor_respects_triangle_edges_and_height() {
        let mut world = World::empty();
        world.insert(V(0., 0., 0.), V(8., 0., 4.), V(0., 8., 0.));
        assert_eq!(world.floor(V(4., 1., 10.)), Some(2.));
        assert_eq!(world.floor(V(4., 1., 1.)), None);
        assert_eq!(world.floor(V(6., 6., 10.)), None);
    }

    #[test]
    fn sticky_surface_mask_excludes_static_shapes_but_keeps_the_wall() {
        let mut world = World::empty();
        for (z, shape) in [(1., true), (0., false)] {
            world.insert_tagged(
                V(-1., -1., z),
                V(1., -1., z),
                V(0., 1., z),
                Surface::Metal,
                0,
                if shape { Body::Static } else { Body::Geometry },
            );
        }
        let cast = |mask| world.cast_masked(UP * 2., UP * -3., 0, mask).unwrap().0;
        assert_eq!(cast(STATIC), UP);
        assert_eq!(cast(TERRAIN | INTERIOR), V::default());
    }

    #[test]
    fn objects_have_types_and_can_be_removed() {
        let mut world = World::empty();
        world.insert_terrain(V(-50., -50., 0.), V(50., -50., 0.), V(0., 50., 0.));
        world.terrain_mask = 4;
        let wall = [[V(-5., 3., -1.), V(5., 3., -1.), V(0., 3., 9.)]];
        world.insert_object(7, 8, &wall);
        let ahead = |world: &World, mask, exempt| {
            let hit = world.cast_types(UP, V(0., 10., 0.), mask, exempt);
            hit.map(|(point, _, object)| (point.1, object))
        };
        assert_eq!(ahead(&world, 8, &[][..]), Some((3., Some(7))));
        assert_eq!(ahead(&world, 4, &[]), None);
        assert_eq!(ahead(&world, u32::MAX, &[2, 7]), None);
        let ground = world.cast_types(UP, UP * -5., 4, &[]).unwrap();
        assert_eq!((ground.0, ground.2), (V::default(), None));

        let half = V(0.5, 0.5, 0.5);
        assert!(world.touches(V(0., 3.4, 2.), half, 8));
        assert!(!world.touches(V(0., 3.6, 2.), half, 8));
        assert!(!world.touches(V(0., 3., 2.), half, 4));
        let turned = |angle: f32, mask| {
            let (sin, cos) = angle.sin_cos();
            let sides = [V(cos, sin, 0.), V(-sin, cos, 0.), UP];
            let center = V(0., 3.6, 2.);
            world.touches_block(
                Block {
                    center,
                    half,
                    sides,
                },
                mask,
                &[],
            )
        };
        // Only a corner reaches the wall.
        assert!(!turned(0., 8) && turned(0.785, 8) && !turned(0.785, 4));
        // Beside the slanted edge, where only the bounds overlap.
        assert!(!world.touches(V(4.4, 3., 8.), half, 8));
        world.remove_object(7);
        assert_eq!(ahead(&world, 8, &[]), None);
        assert!(!world.touches(V(0., 3., 2.), half, 8));
        // Something that moves all the time takes no more room.
        let faces = world.faces.len();
        world.insert_object(9, 8, &wall);
        assert_eq!(
            (ahead(&world, 8, &[]), world.faces.len()),
            (Some((3., Some(9))), faces)
        );
    }

    #[test]
    fn turned_boxes_sweep() {
        let mut world = World::empty();
        world.insert_terrain(V(-50., -50., 0.), V(50., -50., 0.), V(0., 50., 0.));
        world.terrain_mask = 4;
        let (sin, cos) = 0.5f32.sin_cos();
        let block = Block {
            center: UP * (2. * sin + 0.5 * cos + 1.),
            half: V(1., 2., 0.5),
            sides: [V(1., 0., 0.), V(0., cos, sin), V(0., -sin, cos)],
        };
        let (part, normal, _) = world.sweep_block(block, UP * -2., 4, &[]).unwrap();
        assert!((part - 0.5).abs() < 0.001 && normal.2 > 0.999);
    }

    #[test]
    fn moving_boxes_stop_at_the_first_face() {
        let mut world = World::empty();
        world.insert_terrain(V(-50., -50., 0.), V(50., -50., 0.), V(0., 50., 0.));
        world.terrain_mask = 4;
        world.insert_object(7, 8, &[[V(5., -9., -9.), V(5., 9., -9.), V(5., 0., 9.)]]);
        let half = V(0.5, 0.5, 0.5);
        let (part, normal, object) = world.sweep(UP * 2., half, UP * -3., 12).unwrap();
        assert!((part - 0.5).abs() < 1e-3 && normal == UP && object.is_none());
        let hit = world.sweep(UP, half, V(9., 0., 0.), 12).unwrap();
        assert!((hit.0 - 0.5).abs() < 1e-3 && hit.2 == Some(7));
        assert_eq!(hit.1, V(-1., 0., 0.));
        assert!(world.sweep(UP, half, V(9., 0., 0.), 4).is_none());
        // Lying on the ground does not stop a box from sliding or rising.
        assert!(world.sweep(UP * 0.5, half, V(2., 0., 0.), 12).is_none());
        assert!(world.sweep(UP * 0.5, half, UP, 12).is_none());
    }
}
