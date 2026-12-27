//! Collision with the terrain and the faces of objects.
mod hull;
pub(crate) mod prism;
pub(crate) use hull::{add_edges, Contact, Hull, Pose};
use prism::Corners;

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
    pub fn cross(self, b: Self) -> Self {
        Self(
            self.1 * b.2 - self.2 * b.1,
            self.2 * b.0 - self.0 * b.2,
            self.0 * b.1 - self.1 * b.0,
        )
    }
}

pub(crate) const UP: V = V(0., 0., 1.);
/// Rounding must not put a face into the cell next to its own.
const EDGE: f32 = 0.01;
const CELL: f32 = 8.;
const WIDTH: usize = 256;

/// Squares of the terrain take turns in how they are cut in two. These are cut
/// from their first corner to the opposite one, the others across.
pub(crate) fn slants(x: usize, y: usize) -> bool {
    (x ^ y) & 1 == 0
}

#[derive(Clone, Copy)]
struct Triangle {
    /// The object and its type mask, or `None` for the terrain.
    owner: Option<(u32, u32)>,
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

// Reject other floors in the same grid cell before fetching a full triangle.
#[derive(Clone, Copy)]
struct CellFace {
    index: u32,
    low: f32,
    high: f32,
}

/// Upright, along the axes.
#[derive(Clone, Copy)]
struct Bounds {
    low: V,
    high: V,
}
impl Bounds {
    /// Around some points.
    fn new(points: impl Iterator<Item = V> + Clone) -> Self {
        let ends = |start: f32, pick: fn(f32, f32) -> f32| {
            let pick = |a: V, b: V| V(pick(a.0, b.0), pick(a.1, b.1), pick(a.2, b.2));
            points.clone().fold(V(start, start, start), pick)
        };
        Self {
            low: ends(f32::MAX, f32::min),
            high: ends(f32::MIN, f32::max),
        }
    }
    fn meets(&self, low: V, high: V) -> bool {
        self.low.0 <= high.0
            && self.low.1 <= high.1
            && self.low.2 <= high.2
            && self.high.0 >= low.0
            && self.high.1 >= low.1
            && self.high.2 >= low.2
    }
}
/// A convex part of an object.
pub(crate) struct Part {
    bounds: Bounds,
    /// Each with a bit for every group that it belongs to.
    faces: Vec<(prism::Face, u8)>,
    /// Normals, with the groups that count when something moves against them.
    planes: Vec<(V, u8)>,
}
impl Part {
    pub fn new(faces: Vec<(prism::Face, u8)>, planes: Vec<(V, u8)>) -> Self {
        let corners = faces.iter().flat_map(|(face, _)| face.corners.iter());
        Self {
            bounds: Bounds::new(corners.copied()),
            faces,
            planes,
        }
    }
    /// The faces that matter for a movement, or all.
    fn against(&self, way: Option<V>) -> impl Iterator<Item = &prism::Face> {
        let planes = self.planes.iter();
        let met = planes.filter(|(normal, _)| way.is_none_or(|way| normal.dot(way) < 0.));
        let groups = met.fold(0, |all, (_, groups)| all | groups);
        let faces = self.faces.iter();
        let faces = faces.filter(move |(_, own)| way.is_none() || own & groups != 0);
        faces.map(|(face, _)| face)
    }
}
pub(crate) struct World {
    /// What players collide with instead of the faces of these objects.
    parts: std::collections::BTreeMap<u32, (Bounds, Vec<Part>)>,
    /// Script objects that whoever moves next can pass.
    pub(crate) passable: Vec<u32>,
    /// Faces of each script object.
    owned: std::collections::HashMap<u32, Vec<u32>>,
    /// Places in `faces` that nothing refers to.
    unused: Vec<u32>,
    terrain_faces: usize,
    /// Terrain's bits in a query mask.
    terrain_mask: u32,
    repeat: Option<(V, f32)>,
    faces: Vec<Triangle>,
    cells: Vec<Vec<CellFace>>,
}
impl World {
    pub fn empty() -> Self {
        Self {
            parts: Default::default(),
            terrain_faces: 0,
            terrain_mask: 0,
            repeat: None,
            faces: Vec::new(),
            passable: vec![],
            owned: Default::default(),
            unused: vec![],
            cells: vec![Vec::new(); WIDTH * WIDTH],
        }
    }
    /// Add the terrain, which must come before everything else.
    fn insert_heights(&mut self, origin: [f32; 3], spacing: f32, heights: &[f32], holes: &[u8]) {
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
                let (a, d) = (point(x, y), point(x + 1, y + 1));
                let halves = if slants(x, y) {
                    [[a, b, d], [a, d, c]]
                } else {
                    [[a, b, c], [b, d, c]]
                };
                for half in halves {
                    self.insert(None, half);
                }
            }
        }
        self.terrain_faces = self.faces.len();
    }
    /// `mask` holds the type bits of the terrain.
    pub(crate) fn with_terrain(
        origin: [f32; 3],
        spacing: f32,
        heights: &[f32],
        holes: &[u8],
        mask: u32,
    ) -> Self {
        let mut world = Self::empty();
        world.terrain_mask = mask;
        world.insert_heights(origin, spacing, heights, holes);
        world
    }
    pub(crate) fn insert_object(&mut self, id: u32, mask: u32, triangles: &[[V; 3]]) {
        for &face in triangles {
            let index = self.insert(Some((id, mask)), face);
            self.owned.entry(id).or_default().extend(index);
        }
    }
    pub(crate) fn insert_parts(&mut self, id: u32, parts: Vec<Part>) {
        let ends = parts
            .iter()
            .flat_map(|part| [part.bounds.low, part.bounds.high]);
        self.parts.insert(id, (Bounds::new(ends), parts));
    }
    /// The places of its faces in the list are used again.
    pub(crate) fn remove_object(&mut self, object: u32) {
        self.parts.remove(&object);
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
    pub fn insert_terrain(&mut self, a: V, b: V, c: V) {
        assert_eq!(self.terrain_faces, self.faces.len());
        self.insert(None, [a, b, c]);
        self.terrain_faces = self.faces.len();
    }
    /// Add a face. The result is its place in the list.
    fn insert(&mut self, owner: Option<(u32, u32)>, [a, b, c]: [V; 3]) -> Option<u32> {
        let n = (b - a).cross(c - a);
        let length = n.length();
        if length < 1e-6 {
            return None;
        }
        let face = Triangle {
            owner,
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
        let range = |a: f32, b: f32, c: f32| {
            Self::index(a.min(b).min(c) - EDGE)..=Self::index(a.max(b).max(c) + EDGE)
        };
        let columns = range(a.0, b.0, c.0);
        range(a.1, b.1, c.1).flat_map(move |y| columns.clone().map(move |x| x + y * WIDTH))
    }
    // The central grid also holds unique mission geometry, including objects
    // beyond its edges. Reuse only the terrain prefix for neighbouring tiles.
    fn offsets(&self, a: V, b: V) -> impl Iterator<Item = V> {
        let (origin, span) = self.repeat.unwrap_or_default();
        let range = |lo: f32, hi: f32, base: f32| {
            let tile = |v: f32| ((v - base) / span).floor() as i32;
            if span <= 0. || !span.is_finite() {
                return 0..=0;
            }
            let first = tile(lo.min(hi));
            let last = tile(lo.max(hi));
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
    fn kind(&self, index: usize) -> u32 {
        self.faces[index]
            .owner
            .map_or(self.terrain_mask, |(_, mask)| mask)
    }
    /// The closest hit: the point, its normal and the
    /// object, or `None` for the terrain. `exempt` is ignored.
    pub(crate) fn cast_types(
        &self,
        origin: V,
        delta: V,
        mask: u32,
        exempt: &[u32],
    ) -> Option<(V, V, Option<u32>)> {
        let (point, normal, index) = self.trace::<true>(origin, delta, mask, exempt)?;
        Some((point, normal, self.owner(index)))
    }
    /// Faces of these types near a box. One face can come up several times.
    fn around(&self, low: V, high: V, mask: u32) -> impl Iterator<Item = (usize, V)> + '_ {
        self.offsets(low, high).flat_map(move |offset| {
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
    /// Every face near a box that whoever moves next can't pass.
    pub(crate) fn faces(&self, low: V, high: V) -> Vec<prism::Face> {
        let found = self.around(low, high, u32::MAX);
        let mut found: Vec<_> = found
            .filter(|(index, offset)| {
                let face = self.faces[*index];
                let owner = face.owner.map(|(id, _)| id);
                let (low, high) = (low - *offset, high - *offset);
                let apart = |axis: fn(V) -> f32| {
                    let [a, b, c] = [face.a, face.b, face.c].map(axis);
                    a.min(b).min(c) > axis(high) || a.max(b).max(c) < axis(low)
                };
                !owner.is_some_and(|id| self.passable.contains(&id))
                    && !(apart(|v| v.0) || apart(|v| v.1) || apart(|v| v.2))
            })
            .collect();
        // Large faces lie in several cells.
        found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1 .0.total_cmp(&b.1 .0)));
        found.dedup();
        let faces = found.into_iter().map(|(index, offset)| {
            let face = self.faces[index];
            prism::Face {
                corners: Corners::Three([face.a, face.b, face.c].map(|p| p + offset)),
                normal: face.n,
                owner: self.owner(index),
                mask: self.kind(index),
            }
        });
        faces.collect()
    }
    /// The same with the parts of objects that have any instead of their faces.
    /// As in the original, a part comes with all of its faces, or for a movement
    /// with those in the same groups as a face that is turned against it.
    pub(crate) fn walls(&self, low: V, high: V, way: Option<V>) -> Vec<prism::Face> {
        let mut faces = self.faces(low, high);
        let whole = |face: &prism::Face| !face.owner.is_some_and(|id| self.parts.contains_key(&id));
        faces.retain(whole);
        for (id, (bounds, parts)) in &self.parts {
            if !self.passable.contains(id) && bounds.meets(low, high) {
                let near = parts.iter().filter(|part| part.bounds.meets(low, high));
                faces.extend(near.flat_map(|part| part.against(way).cloned()));
            }
        }
        faces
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
        self.faces[index].owner.map(|(id, _)| id)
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
            Some((part, normal, self.owner(index)))
        });
        // Of faces met together, take the one that is hit most squarely.
        hits.min_by(|a, b| {
            let square = |n: V| n.dot(delta);
            a.0.total_cmp(&b.0)
                .then(square(a.1).total_cmp(&square(b.1)))
        })
    }
    /// Follow the entire segment, so that nothing fast passes a thin wall.
    /// Without `PRUNE` it looks at every face, for tests.
    fn trace<const PRUNE: bool>(
        &self,
        origin: V,
        delta: V,
        mask: u32,
        exempt: &[u32],
    ) -> Option<(V, V, usize)> {
        let mut hit = 0;
        let mut normal = UP;
        let range = |a: f32, b: f32| Self::index(a.min(b))..=Self::index(a.max(b));
        let mut nearest = 2.;
        for offset in self.offsets(origin, origin + delta) {
            let origin = origin - offset;
            let end = origin + delta;
            for y in range(origin.1, end.1) {
                for x in range(origin.0, end.0) {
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
                        if face.owner.is_some_and(|(id, _)| exempt.contains(&id))
                            || mask != u32::MAX && mask & self.kind(index as usize) == 0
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
                            hit = index as usize;
                            nearest = t;
                            normal = if denom < 0. { face.n } else { face.n * -1. };
                        }
                    }
                }
            }
        }
        (nearest <= 1.).then_some((origin + delta * nearest, normal, hit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Types of the terrain and of the objects in these tests.
    const GROUND: u32 = 4;
    const WALL: u32 = 8;

    fn put(world: &mut World, a: V, b: V, c: V) {
        world.insert_object(7, WALL, &[[a, b, c]]);
    }
    fn height(world: &World, from: V) -> Option<f32> {
        let hit = world.cast_types(from, UP * -5., u32::MAX, &[])?;
        Some((hit.0 .2 * 1000.).round() / 1000.)
    }

    #[test]
    fn stacked_floors_keep_the_nearest_hit() {
        let mut world = World::empty();
        for z in [-20., 0., 4., 20.] {
            put(&mut world, V(-5., -5., z), V(5., -5., z), V(0., 5., z));
        }
        assert_eq!(height(&world, V(0., 0., 3.)), Some(0.));
        for (origin, delta) in [
            (UP * 2., UP * 30.),
            (UP * 6., UP * (-30.)),
            (UP * 2., V(1., 1., 0.)),
        ] {
            assert_eq!(
                world.trace::<true>(origin, delta, u32::MAX, &[]),
                world.trace::<false>(origin, delta, u32::MAX, &[])
            );
        }
    }

    #[test]
    fn pruned_rays_match_full_ones() {
        let mut world = World::empty();
        world.terrain_mask = GROUND;
        world.repeat = Some((V(-1024., -1024., 0.), 2048.));
        for x in -6..=6 {
            for y in -6..=6 {
                let p = V(x as f32 * 16., y as f32 * 16., ((x * y) % 7) as f32);
                world.insert_terrain(p, p + V(13., 0., 0.), p + V(0., 14., 2.));
            }
        }
        for y in [-1120., 0., 1120.] {
            put(&mut world, V(-8., y, -10.), V(8., y, -10.), V(0., y, 10.));
        }
        let check = |a: V, b: V, mask| {
            assert_eq!(
                world.trace::<true>(a, b - a, mask, &[]),
                world.trace::<false>(a, b - a, mask, &[]),
                "{a:?} to {b:?}"
            );
        };
        for i in -48..=48 {
            let d = i as f32 * 2.;
            for mask in [GROUND, WALL, u32::MAX] {
                let a = V(d, -100., 10.);
                let b = V(-d, 100., -10.);
                check(a, b, mask);
                check(b, a, mask);
                check(a, V(-100., d, -10.), mask);
                check(a, a, mask);
            }
        }
        for y in [-1120., 1120.] {
            check(V(-55., y - 30., 0.), V(55., y + 30., 0.), WALL);
        }
        check(V(2016., -32., 30.), V(2080., 32., -30.), GROUND);
    }

    #[test]
    fn periodic_floor_and_sweeps_do_not_duplicate_structures() {
        let mut world = World::empty();
        world.repeat = Some((V(-4., -4., 0.), 8.));
        world.insert_terrain(V(-4., -4., 0.), V(4., -4., 0.), V(-4., 4., 0.));
        world.insert_terrain(V(4., -4., 0.), V(4., 4., 0.), V(-4., 4., 0.));
        world.terrain_mask = GROUND;
        put(&mut world, V(-4., -4., 1.), V(4., -4., 1.), V(-4., 4., 1.));
        assert_eq!(height(&world, V(-1., -1., 3.)), Some(1.));
        let remote = V(-17., 7., 3.);
        assert_eq!(height(&world, remote), Some(0.));
        assert_eq!(world.cast_types(remote, UP * (-5.), WALL, &[]), None);
        let over_the_edge = world.cast_types(V(3., 1., 2.), V(4., 0., -4.), GROUND, &[]);
        assert_eq!(over_the_edge.unwrap().0, V(5., 1., 0.));
        // Next to the border there is a floor on both sides.
        let floor = world.faces(V(3.9, 1., -0.1), V(4.1, 1.1, 0.1));
        let side = |x: f32| {
            floor
                .iter()
                .any(|f| f.corners.iter().any(|c| (c.0 - 4.) * x > 0.))
        };
        assert!(side(1.) && side(-1.));
    }

    #[test]
    fn rays_respect_triangle_edges() {
        let mut world = World::empty();
        put(&mut world, V(0., 0., 0.), V(8., 0., 4.), V(0., 8., 0.));
        assert_eq!(height(&world, V(4., 1., 6.)), Some(2.));
        assert_eq!(height(&world, V(4., 1., 1.)), None);
        assert_eq!(height(&world, V(6., 6., 4.)), None);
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
    fn players_collide_with_parts_instead_of_faces() {
        let mut world = World::empty();
        let seen = [[V(-5., 3., -1.), V(5., 3., -1.), V(0., 3., 9.)]];
        world.insert_object(7, 8, &seen);
        let face = |y: f32, normal| {
            let corners = [V(-5., y, -1.), V(5., y, -1.), V(5., y, 9.), V(-5., y, 9.)];
            prism::Face {
                corners: Corners::More(corners.into()),
                normal,
                owner: Some(7),
                mask: 8,
            }
        };
        let [front, back] = [V(0., -1., 0.), V(0., 1., 0.)];
        let faces = vec![(face(5., front), 1), (face(6., back), 2)];
        world.insert_parts(7, vec![Part::new(faces, vec![(front, 1), (back, 2)])]);
        let walls = |world: &World, high, way| {
            let faces = world.walls(V::default(), high, way);
            faces
                .iter()
                .map(|face| face.corners[0].1)
                .collect::<Vec<_>>()
        };
        let far = V(1., 9., 1.);
        assert_eq!(walls(&world, far, None), [5., 6.]);
        // Only what is turned against the movement.
        assert_eq!(walls(&world, far, Some(V(0., 2., 0.))), [5.]);
        assert!(walls(&world, far, Some(V(2., 0., 0.))).is_empty());
        assert!(walls(&world, V(1., 4., 1.), None).is_empty());
        // Everything else meets what can be seen.
        assert_eq!(world.faces(V::default(), far).len(), 1);
        let hit = world.cast_types(UP, V(0., 9., 0.), u32::MAX, &[]);
        assert_eq!(hit.unwrap().0 .1, 3.);
        world.passable = vec![7];
        assert!(walls(&world, far, None).is_empty());
        world.passable.clear();
        world.remove_object(7);
        assert!(walls(&world, far, None).is_empty());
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
