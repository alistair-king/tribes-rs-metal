//! Collision with the terrain and the faces of objects.
mod hull;
pub(crate) use hull::{add_edges, Contact, Hull, Pose};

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

pub(crate) struct World {
    /// The largest body that will move here. Set it before inserting faces.
    pub(crate) pad: f32,
    pub(crate) role_size: Option<V>,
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
            terrain_faces: 0,
            terrain_mask: 0,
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
                self.insert(None, [point(x, y), b, c]);
                self.insert(None, [b, point(x + 1, y + 1), c]);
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
        pad: f32,
    ) -> Self {
        let mut world = Self::empty();
        world.pad = world.pad.max(pad);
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
                    if face
                        .owner
                        .is_some_and(|(id, _)| self.passable.contains(&id))
                    {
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
                    Some(face)
                })
        })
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
    /// Script objects within `margin` of a player at `feet`.
    pub(crate) fn touched(&self, feet: V, margin: f32) -> Vec<u32> {
        let (radius, offsets) = self.spheres();
        let radius = radius + margin;
        let mut found = Vec::new();
        for face in self.nearby(feet, feet.2 - margin, feet.2 + offsets[2] + radius) {
            let Some((id, _)) = face.owner else {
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
        for offset in self.offsets(origin, origin + delta, 0.) {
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
    // Approximate the armour volume with overlapping spheres. Keep the tested base dimensions.
    fn spheres(&self) -> (f32, [f32; 3]) {
        if let Some(V(x, y, z)) = self.role_size {
            let r = x.min(y) * 0.5;
            (r, [r, z * 0.5, z - r])
        } else {
            (RADIUS, [RADIUS, 1.15, 1.7])
        }
    }
    pub fn resolve(&self, feet: &mut V, velocity: &mut V) -> Option<V> {
        let (radius, offsets) = self.spheres();
        let mut support: Option<V> = None;
        for _ in 0..6 {
            let mut depth = 0.;
            let mut normal = UP;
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
            if normal.2 > 0. && support.is_none_or(|old| normal.2 > old.2) {
                support = Some(normal);
            }
        }
        support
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
    fn stacked_floors_keep_nearest_hit_and_sphere_contacts() {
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
        let mut feet = UP * 1.8;
        let mut velocity = UP;
        world.resolve(&mut feet, &mut velocity);
        assert!((feet.2 - 1.7).abs() < 0.001);
        assert!(velocity.length() < 0.001);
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
    fn role_radius_reaches_across_cell_boundary() {
        let mut world = World::empty();
        world.pad = 3.1;
        put(&mut world, V(1., -10., 0.), V(1., 10., 0.), V(1., 0., 20.));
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
        world.terrain_mask = GROUND;
        put(&mut world, V(-4., -4., 1.), V(4., -4., 1.), V(-4., 4., 1.));
        assert_eq!(height(&world, V(-1., -1., 3.)), Some(1.));
        let remote = V(-17., 7., 3.);
        assert_eq!(height(&world, remote), Some(0.));
        assert_eq!(world.cast_types(remote, UP * (-5.), WALL, &[]), None);
        let over_the_edge = world.cast_types(V(3., 1., 2.), V(4., 0., -4.), GROUND, &[]);
        assert_eq!(over_the_edge.unwrap().0, V(5., 1., 0.));
        let mut feet = V(4.01, 1., -0.1);
        assert!(world.resolve(&mut feet, &mut V::default()).is_some());
        assert!(feet.2.abs() < 0.001);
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
