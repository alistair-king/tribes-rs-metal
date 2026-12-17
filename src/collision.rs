// Offline collision against the same triangles used for drawing. Vegetation
// and animated collision details are deliberately excluded from this index.
use crate::{Mesh, Terrain};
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
    a: V,
    b: V,
    c: V,
    n: V,
}
impl Triangle {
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

pub(crate) struct World {
    faces: Vec<Triangle>,
    cells: Vec<Vec<u32>>,
}
impl World {
    pub fn new(t: &Terrain, mesh: &Mesh) -> Self {
        let mut world = Self::empty();
        let point = |x: usize, y: usize| {
            V(
                t.origin[0] + x as f32 * t.spacing,
                t.origin[1] + y as f32 * t.spacing,
                t.origin[2] + t.heights[(x & 255) + 256 * (y & 255)],
            )
        };
        for y in 0..256 {
            for x in 0..256 {
                if t.holes[x + 256 * y] != 0 {
                    continue;
                }
                let b = point(x + 1, y);
                let c = point(x, y + 1);
                world.insert(point(x, y), b, c);
                world.insert(b, point(x + 1, y + 1), c);
            }
        }
        for tri in mesh.vertices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|v| V(v[0], v[1], v[2]));
            world.insert(a, b, c);
        }
        world
    }
    pub fn empty() -> Self {
        Self {
            faces: Vec::new(),
            cells: vec![Vec::new(); WIDTH * WIDTH],
        }
    }
    fn index(x: f32) -> usize {
        (((x + 1024.) / CELL).floor() as usize).min(WIDTH - 1)
    }
    pub fn insert(&mut self, a: V, b: V, c: V) {
        let n = (b - a).cross(c - a);
        let length = n.length();
        if length < 1e-6 {
            return;
        }
        let index = self.faces.len() as u32;
        self.faces.push(Triangle {
            a,
            b,
            c,
            n: n * (1. / length),
        });
        // Pad each triangle by the body radius so a single cell lookup suffices.
        let range = |a: f32, b: f32, c: f32| {
            Self::index(a.min(b).min(c) - RADIUS)..=Self::index(a.max(b).max(c) + RADIUS)
        };
        for y in range(a.1, b.1, c.1) {
            for x in range(a.0, b.0, c.0) {
                self.cells[x + y * WIDTH].push(index);
            }
        }
    }
    fn nearby(&self, p: V) -> impl Iterator<Item = Triangle> + '_ {
        self.cells[Self::index(p.0) + WIDTH * Self::index(p.1)]
            .iter()
            .map(|&i| self.faces[i as usize])
    }
    // Trace the entire segment so a fast disc cannot pass through a thin wall.
    pub fn cast(&self, origin: V, delta: V) -> Option<V> {
        self.cast_normal(origin, delta).map(|(point, _)| point)
    }
    pub fn cast_normal(&self, origin: V, delta: V) -> Option<(V, V)> {
        let mut normal = UP;
        let end = origin + delta;
        let range = |a: f32, b: f32| Self::index(a.min(b))..=Self::index(a.max(b));
        let mut nearest = 2.;
        for y in range(origin.1, end.1) {
            for x in range(origin.0, end.0) {
                for &index in &self.cells[x + WIDTH * y] {
                    let face = self.faces[index as usize];
                    let denom = delta.dot(face.n);
                    if denom.abs() < 1e-7 {
                        continue;
                    }
                    let t = (face.a - origin).dot(face.n) / denom;
                    if !(0.0..=1.).contains(&t) || t >= nearest {
                        continue;
                    }
                    let point = origin + delta * t;
                    if (face.nearest(point) - point).length() < 0.0005 {
                        nearest = t;
                        normal = if denom < 0. { face.n } else { face.n * -1. };
                    }
                }
            }
        }
        (nearest <= 1.).then_some((origin + delta * nearest, normal))
    }
    pub fn floor(&self, p: V) -> Option<f32> {
        self.nearby(p)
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
    // Approximate the 1.2 x 1.2 x 2.3 armour volume with overlapping spheres.
    pub fn resolve(&self, feet: &mut V, velocity: &mut V) -> Option<V> {
        let mut support: Option<V> = None;
        for _ in 0..6 {
            let mut depth = 0.;
            let mut normal = UP;
            for face in self.nearby(*feet) {
                for offset in [RADIUS, 1.15, 1.7] {
                    let center = *feet + UP * offset;
                    if (center - face.a).dot(face.n).abs() >= RADIUS {
                        continue;
                    }
                    let delta = center - face.nearest(center);
                    let distance = delta.length();
                    if RADIUS - distance > depth && distance > 1e-6 {
                        normal = delta * (1. / distance);
                        depth = RADIUS - distance;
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
    #[test]
    fn floor_respects_triangle_edges_and_height() {
        let mut world = World::empty();
        world.insert(V(0., 0., 0.), V(8., 0., 4.), V(0., 8., 0.));
        assert_eq!(world.floor(V(4., 1., 10.)), Some(2.));
        assert_eq!(world.floor(V(4., 1., 1.)), None);
        assert_eq!(world.floor(V(6., 6., 10.)), None);
    }
}
