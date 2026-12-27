//! What an upright box meets on its way, by the rules of the original's
//! `ExtrudedPolyList`. Every side that faces forward becomes a prism, and faces
//! are cut to the prisms.
use super::{UP, V};
use std::{ops::Deref, rc::Rc};

/// Points up to this far outside still count as inside.
const SLACK: f32 = 0.01;
/// Differences in time and direction that don't matter.
const SAME: f32 = 0.0001;
/// More are never looked at.
const MOST_HITS: usize = 64;

#[derive(Clone)]
pub(crate) enum Corners {
    Three([V; 3]),
    More(Rc<[V]>),
}
impl Deref for Corners {
    type Target = [V];
    fn deref(&self) -> &[V] {
        match self {
            Self::Three(corners) => corners,
            Self::More(corners) => corners,
        }
    }
}
/// A flat face with the object that it belongs to, or `None` for the terrain.
#[derive(Clone)]
pub(crate) struct Face {
    pub corners: Corners,
    pub normal: V,
    pub owner: Option<u32>,
    /// The types of its object.
    pub mask: u32,
}
/// The points in front of a plane have positive distances.
#[derive(Clone, Copy)]
pub(crate) struct Plane {
    normal: V,
    far: f32,
}
impl Plane {
    fn new(point: V, normal: V) -> Self {
        Self {
            normal,
            far: -normal.dot(point),
        }
    }
    fn distance(&self, point: V) -> f32 {
        self.normal.dot(point) + self.far
    }
    fn flipped(self) -> Self {
        Self {
            normal: self.normal * -1.,
            far: -self.far,
        }
    }
}
/// The sides of a box, facing out.
pub(crate) fn sides(low: V, high: V) -> [Plane; 6] {
    [
        Plane::new(low, V(-1., 0., 0.)),
        Plane::new(high, V(0., 1., 0.)),
        Plane::new(high, V(1., 0., 0.)),
        Plane::new(low, V(0., -1., 0.)),
        Plane::new(low, V(0., 0., -1.)),
        Plane::new(high, UP),
    ]
}
/// The faces of a box.
pub(crate) fn box_faces(low: V, high: V, owner: u32, mask: u32) -> Vec<Face> {
    let x = |p: V, x: f32| V(x, p.1, p.2);
    let p = corners(low, high);
    debug_assert_eq!(x(p[0], high.0), p[3]);
    let quads = [
        ([0, 4, 5, 1], V(-1., 0., 0.)),
        ([1, 5, 6, 2], V(0., 1., 0.)),
        ([2, 6, 7, 3], V(1., 0., 0.)),
        ([3, 7, 4, 0], V(0., -1., 0.)),
        ([0, 1, 2, 3], V(0., 0., -1.)),
        ([4, 7, 6, 5], UP),
    ];
    let halves = quads.into_iter().flat_map(|([a, b, c, d], normal)| {
        [[a, b, c], [a, c, d]].map(|corners| Face {
            corners: Corners::Three(corners.map(|i| p[i])),
            normal,
            owner: Some(owner),
            mask,
        })
    });
    halves.collect()
}
fn corners(a: V, b: V) -> [V; 8] {
    [
        a,
        V(a.0, b.1, a.2),
        V(b.0, b.1, a.2),
        V(b.0, a.1, a.2),
        V(a.0, a.1, b.2),
        V(a.0, b.1, b.2),
        b,
        V(b.0, a.1, b.2),
    ]
}
/// Cut off everything in front of a plane.
fn cut(points: &mut Vec<V>, plane: &Plane) {
    let Some(mut from) = points.last().copied() else {
        return;
    };
    let mut kept = Vec::with_capacity(points.len() + 1);
    let outside = |p: V| plane.distance(p) > 0.;
    for to in points.iter().copied() {
        if outside(to) != outside(from) {
            let way = to - from;
            kept.push(from + way * (-plane.distance(from) / plane.normal.dot(way)));
        }
        if !outside(to) {
            kept.push(to);
        }
        from = to;
    }
    *points = kept;
}
/// The part of a face inside some planes. Empty if there is none.
pub(crate) fn clip(face: &Face, planes: &[Plane]) -> Vec<V> {
    let mut points = face.corners.to_vec();
    for plane in planes {
        cut(&mut points, plane);
        if points.len() < 3 {
            return Vec::new();
        }
    }
    points
}

/// A side that faces forward.
struct Side {
    plane: Plane,
    /// How far the way leads along the normal.
    length: f32,
    /// Indices into the prism's pairs of planes, and which of the pair.
    bounds: Vec<(usize, bool)>,
}
pub(crate) struct Prism {
    sides: Vec<Side>,
    /// Each stands for itself and its reverse.
    planes: Vec<Plane>,
    /// The direction of the movement.
    ahead: V,
}
pub(crate) struct Hit {
    pub normal: V,
    /// How squarely it was hit.
    pub square: f32,
    pub owner: Option<u32>,
}
/// The faces that are hit first.
pub(crate) struct Hits {
    /// The part of the way until then.
    pub time: f32,
    /// The highest point of the faces on the way.
    pub height: f32,
    pub list: Vec<Hit>,
}

impl Prism {
    pub fn new(low: V, high: V, way: V, velocity: V) -> Self {
        let mut planes = Vec::new();
        let mut found: [Option<Side>; 6] = sides(low, high).map(|plane| {
            let length = plane.normal.dot(way);
            (length > SAME).then(|| {
                planes.push(plane.flipped());
                Side {
                    plane,
                    length,
                    bounds: vec![(planes.len() - 1, false)],
                }
            })
        });
        let p = corners(low, high);
        for i in 0..4 {
            let next = (i + 1) % 4;
            for (one, other, a, b) in [
                (i, 4, i, next),
                (5, i, i + 4, next + 4),
                ((i + 3) % 4, i, i, i + 4),
            ] {
                if found[one].is_none() && found[other].is_none() {
                    continue;
                }
                let normal = way.cross(p[b] - p[a]);
                let length = normal.length();
                let normal = if length == 0. {
                    UP
                } else {
                    normal * (1. / length)
                };
                planes.push(Plane::new(p[a], normal));
                for (side, reverse) in [(one, false), (other, true)] {
                    if let Some(side) = &mut found[side] {
                        side.bounds.push((planes.len() - 1, reverse));
                    }
                }
            }
        }
        Self {
            sides: found.into_iter().flatten().collect(),
            planes,
            ahead: velocity * (1. / velocity.length().max(f32::MIN_POSITIVE)),
        }
    }
    /// When a side first meets a face, and how high the face is on the way.
    fn meet(&self, side: &Side, face: &Face) -> Option<(f32, f32)> {
        // Whole corners count as inside a little too early on one side of a
        // plane, and a little too late on the other.
        let outside = |p: V, (plane, reverse): (usize, bool)| {
            (self.planes[plane].distance(p) >= SLACK) != reverse
        };
        // Every corner has a bit for each bound that it is outside of.
        let bits = |p: &V| {
            let bounds = side.bounds.iter().enumerate();
            bounds.fold(0u32, |bits, (i, b)| bits | u32::from(outside(*p, *b)) << i)
        };
        let mut points: Vec<_> = face.corners.iter().map(|p| (*p, bits(p))).collect();
        let any = points.iter().fold(0, |all, p| all | p.1);
        let every = points.iter().fold(u32::MAX, |all, p| all & p.1);
        if every != 0 {
            return None;
        }
        let bound = |i: usize| {
            let (plane, reverse) = side.bounds[i];
            let plane = self.planes[plane];
            if reverse {
                plane.flipped()
            } else {
                plane
            }
        };
        for i in (0..side.bounds.len()).filter(|i| any >> i & 1 != 0) {
            let plane = bound(i);
            let out = |p: &(V, u32)| p.1 >> i & 1 != 0;
            let mut kept = Vec::with_capacity(points.len() + 1);
            let mut from = *points.last()?;
            for to in points {
                if out(&from) != out(&to) {
                    let way = to.0 - from.0;
                    let p = from.0 + way * (-plane.distance(from.0) / plane.normal.dot(way));
                    // As in the original, only the first of the bounds that a new
                    // corner is outside of counts, even if that one cuts nothing.
                    let first = (i + 1..side.bounds.len()).find(|i| bound(*i).distance(p) > 0.);
                    kept.push((p, first.map_or(0, |i| 1 << i)));
                }
                if !out(&to) {
                    kept.push(to);
                }
                from = to;
            }
            points = kept;
            if points.len() < 3 {
                return None;
            }
        }
        let (mut nearest, mut height) = (1e30f32, -1e30f32);
        for (p, _) in points {
            let distance = side.plane.distance(p);
            if distance <= nearest {
                nearest = distance.max(0.);
            }
            if p.2 > height && distance < side.length {
                height = p.2;
            }
        }
        (nearest < side.length + SLACK).then_some((nearest / side.length, height))
    }
    pub fn hits(&self, faces: &[Face]) -> Hits {
        let mut hits = Hits {
            time: 2.,
            height: 0.,
            list: Vec::new(),
        };
        for face in faces {
            if hits.list.len() >= MOST_HITS || face.normal.dot(self.ahead) > 0. {
                continue;
            }
            let squarely = |side: &Side| -side.plane.normal.dot(face.normal);
            let best = |front: bool| {
                let sides = self.sides.iter().filter_map(|side| {
                    let square = squarely(side);
                    let (time, height) =
                        ((square > 0.) == front).then(|| self.meet(side, face))??;
                    Some((square, time, height, side.plane.normal * -1.))
                });
                sides.reduce(|a, b| if b.0 > a.0 { b } else { a })
            };
            let (square, time, height, normal) = match best(true) {
                Some((square, time, height, _)) => (square, time, height, face.normal),
                None => match best(false) {
                    Some(found) => found,
                    None => continue,
                },
            };
            if time > hits.time + SAME {
                continue;
            }
            if time < hits.time - SAME {
                (hits.time, hits.height) = (time, height);
                hits.list.clear();
            } else {
                hits.height = hits.height.max(height);
            }
            hits.list.push(Hit {
                normal,
                square,
                owner: face.owner,
            });
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOW: V = V(-0.5, -0.5, 0.);
    const HIGH: V = V(0.5, 0.5, 2.);

    fn face(corners: [V; 3]) -> Face {
        let [a, b, c] = corners;
        let normal = (b - a).cross(c - a);
        Face {
            corners: Corners::Three(corners),
            normal: normal * (1. / normal.length()),
            owner: None,
            mask: 1,
        }
    }
    fn floor(z: f32) -> Face {
        face([V(-9., -9., z), V(9., -9., z), V(0., 9., z)])
    }

    #[test]
    fn a_falling_box_meets_the_nearest_floor() {
        let hits = |faces: &[Face]| Prism::new(LOW, HIGH, UP * -4., UP * -4.).hits(faces);
        let found = hits(&[floor(-3.), floor(-1.), floor(-5.)]);
        assert_eq!((found.time, found.height, found.list.len()), (0.25, -1., 1));
        assert_eq!(found.list[0].normal, UP);
        assert!(hits(&[floor(-5.)]).list.is_empty());
        // From behind a face doesn't count.
        assert!(
            hits(&[face([V(0., 9., -1.), V(9., -9., -1.), V(-9., -9., -1.)])])
                .list
                .is_empty()
        );
    }
    #[test]
    fn a_box_passes_beside_a_wall() {
        let wall = |y: f32| face([V(2., y + 1., 0.), V(2., y - 1., 0.), V(2., y, 3.)]);
        let way = V(3., 0., 0.);
        let hits = |y| Prism::new(LOW, HIGH, way, way).hits(&[wall(y)]);
        assert_eq!(hits(0.).time, 0.5);
        assert!(hits(2.).list.is_empty());
    }
    /// Several sides of the box can meet a face. The one hit most squarely tells when.
    #[test]
    fn a_whole_face_counts_once() {
        let corners = [
            V(2., -9., -9.),
            V(2., 9., -9.),
            V(2., 9., 9.),
            V(2., -9., 9.),
        ];
        let wall = Face {
            corners: Corners::More(corners.into()),
            normal: V(-1., 0., 0.),
            owner: None,
            mask: 1,
        };
        let way = V(3., 1., 0.);
        let found = Prism::new(LOW, HIGH, way, way).hits(&[wall]);
        assert_eq!((found.time, found.list.len()), (0.5, 1));
        assert_eq!(found.list[0].normal, V(-1., 0., 0.));
    }
    #[test]
    fn faces_are_cut_to_a_box() {
        let inside = clip(&floor(1.), &sides(LOW, HIGH));
        assert_eq!(inside.len(), 4);
        assert!(clip(&floor(3.), &sides(LOW, HIGH)).is_empty());
    }
}
