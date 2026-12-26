//! Where a convex body touches faces of the world.
use super::V;

/// Points nearer to a plane than this are on it.
const FLAT: f32 = 0.005;
/// Deeper than this, a body can leave a face sideways.
const DEEP: f32 = -0.25;

/// A convex body in its own space.
pub(crate) struct Hull {
    points: Vec<V>,
    sides: Vec<Side>,
    edges: Vec<[V; 2]>,
    /// Directions of the edges, each only once.
    ways: Vec<V>,
}
struct Side {
    normal: V,
    distance: f32,
    /// In order around the normal.
    corners: Vec<V>,
}
/// Where a hull is: its origin, and the directions of its axes.
#[derive(Clone, Copy)]
pub(crate) struct Pose {
    pub origin: V,
    pub axes: [V; 3],
}
impl Pose {
    pub(super) fn local(&self, p: V) -> V {
        let [x, y, z] = self.axes.map(|axis| (p - self.origin).dot(axis));
        V(x, y, z)
    }
    fn turn(&self, V(x, y, z): V) -> V {
        self.axes[0] * x + self.axes[1] * y + self.axes[2] * z
    }
}
/// A place where a hull touches a face or nearly does.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Contact {
    pub point: V,
    /// Towards the hull.
    pub normal: V,
    /// Negative if the hull has sunk in.
    pub distance: f32,
    pub object: Option<u32>,
}

fn unit(v: V) -> Option<V> {
    let length = v.length();
    (length > 1e-5).then(|| v * (1. / length))
}
fn extent(points: &[V], axis: V) -> [f32; 2] {
    let along = points.iter().map(|p| p.dot(axis));
    along.fold([f32::INFINITY, f32::NEG_INFINITY], |[low, high], n| {
        [low.min(n), high.max(n)]
    })
}
/// Neighbouring faces share corners, which count once.
fn add(contact: Contact, all: &mut Vec<Contact>) {
    let same = |c: &Contact| {
        (c.point - contact.point).length() < 0.01
            && c.normal.dot(contact.normal) > 0.99
            && c.object == contact.object
    };
    if !all.iter().any(same) {
        all.push(contact);
    }
}

impl Hull {
    /// The hull around some points.
    pub(crate) fn new(cloud: &[V]) -> Self {
        let mut points: Vec<V> = Vec::new();
        for p in cloud {
            if points.iter().all(|q| (*p - *q).length() > FLAT) {
                points.push(*p);
            }
        }
        let mut sides: Vec<Side> = Vec::new();
        for (i, a) in points.iter().enumerate() {
            for (j, b) in points.iter().enumerate().skip(i + 1) {
                for c in &points[j + 1..] {
                    let Some(normal) = unit((*b - *a).cross(*c - *a)) else {
                        continue;
                    };
                    let [low, high] = extent(&points, normal);
                    let at = a.dot(normal);
                    for (outer, sign) in [(high, 1.), (-low, -1.)] {
                        let (normal, distance) = (normal * sign, at * sign);
                        let known = |s: &Side| s.normal.dot(normal) > 0.9999;
                        if outer - distance < FLAT && !sides.iter().any(known) {
                            sides.push(Side::new(normal, distance, &points));
                        }
                    }
                }
            }
        }
        let (mut edges, mut ways): (Vec<[V; 2]>, Vec<V>) = Default::default();
        for side in &sides {
            for (i, a) in side.corners.iter().enumerate() {
                let b = side.corners[(i + 1) % side.corners.len()];
                let near = |p: V, q: V| (p - q).length() < FLAT;
                if !edges.iter().any(|[p, q]| near(*q, *a) && near(*p, b)) {
                    edges.push([*a, b]);
                }
                let way = unit(b - *a).unwrap_or_default();
                if ways.iter().all(|w| w.dot(way).abs() < 0.9999) {
                    ways.push(way);
                }
            }
        }
        Self {
            points,
            sides,
            edges,
            ways,
        }
    }
    /// The upright box around it in the world.
    pub(super) fn bounds(&self, pose: Pose) -> [V; 2] {
        let points = self.points.iter().map(|p| pose.origin + pose.turn(*p));
        let far = f32::INFINITY;
        points.fold([V(far, far, far), V(-far, -far, -far)], |[l, h], p| {
            [
                V(l.0.min(p.0), l.1.min(p.1), l.2.min(p.2)),
                V(h.0.max(p.0), h.1.max(p.1), h.2.max(p.2)),
            ]
        })
    }

    /// Contacts with one face, closer than `reach`. The result is a contact
    /// between two edges, for `add_edges`. Everything below a face of the
    /// `ground` is solid.
    pub(crate) fn touch(
        &self,
        pose: Pose,
        corners: [V; 3],
        reach: f32,
        ground: bool,
        object: Option<u32>,
        found: &mut Vec<Contact>,
    ) -> Option<Contact> {
        let corners = corners.map(|p| pose.local(p));
        let [a, b, c] = corners;
        let edges = [[a, b], [b, c], [c, a]];
        let up = unit((b - a).cross(c - a))?;
        // The gap along an axis, and the way from the face to the hull.
        let gap = |axis: V| {
            let ([low, high], [bottom, top]) = (extent(&corners, axis), extent(&self.points, axis));
            if bottom - high > low - top {
                (bottom - high, axis)
            } else {
                (low - top, axis * -1.)
            }
        };
        let mut face = gap(up);
        let above = V(pose.axes[0].2, pose.axes[1].2, pose.axes[2].2);
        if ground {
            let up = if up.dot(above) < 0. { up * -1. } else { up };
            face = (extent(&self.points, up)[0] - a.dot(up), up);
        }
        if face.0 > reach {
            return None;
        }
        // Prefer the face, then the sides of the hull, then edges. Something
        // that has already sunk in only leaves by the side if it is far in.
        let deep = !ground && face.0 < DEEP;
        let better = |new: f32, old: f32| new > old + 0.001 && (new > 0. || deep);
        let mut best = face;
        let mut by_edge = None;
        let mut on_face = true;
        for side in &self.sides {
            let gap = extent(&corners, side.normal)[0] - side.distance;
            if gap > reach {
                return None;
            }
            if better(gap, best.0) {
                (best, on_face) = ((gap, side.normal * -1.), false);
            }
        }
        for way in &self.ways {
            for [p, q] in edges {
                let Some(axis) = unit(way.cross(q - p)) else {
                    continue;
                };
                let gap = gap(axis);
                if gap.0 > reach {
                    return None;
                }
                if better(gap.0, best.0) {
                    (best, by_edge) = (gap, Some((*way, [p, q])));
                }
            }
        }
        let (distance, normal) = best;
        let contact = |p: V, distance: f32| Contact {
            point: pose.origin + pose.turn(p),
            normal: pose.turn(normal),
            distance,
            object,
        };
        if let Some((way, [p, q])) = by_edge {
            let lowest = extent(&self.points, normal)[0];
            let nearest = |[a, b]: &&[V; 2]| {
                let along = unit(*b - *a).is_some_and(|w| w.dot(way).abs() > 0.999);
                along && a.dot(normal) - lowest < FLAT
            };
            let [corner, _] = self.edges.iter().find(nearest)?;
            let flat = |v: V| v - way * v.dot(way);
            let (across, off) = (flat(q - p), flat(*corner - p));
            let part = (off.dot(across) / across.dot(across).max(1e-9)).clamp(0., 1.);
            return Some(contact(p + (q - p) * part, distance));
        }
        if on_face {
            // Corners of the hull over the face.
            for corner in &self.points {
                let distance = (*corner - a).dot(normal);
                let turn = (b - a).cross(c - a);
                let inside = |[p, q]: [V; 2]| (q - p).cross(*corner - p).dot(turn) >= -1e-4;
                if distance < reach && edges.into_iter().all(inside) {
                    add(contact(*corner - normal * distance, distance), found);
                }
            }
        }
        // Edges of the face over the side of the hull that looks at it.
        let facing = |side: &&Side| -side.normal.dot(normal);
        let side = self
            .sides
            .iter()
            .max_by(|a, b| facing(a).total_cmp(&facing(b)))?;
        for [p, q] in edges {
            let Some([first, last]) = side.clip(p, q) else {
                continue;
            };
            for point in [first, last] {
                let gap = (point.dot(side.normal) - side.distance) * facing(&side);
                if gap < reach {
                    add(contact(point, gap), found);
                }
            }
        }
        None
    }
}
impl Side {
    fn new(normal: V, distance: f32, points: &[V]) -> Self {
        let on = points
            .iter()
            .filter(|p| (p.dot(normal) - distance).abs() < FLAT);
        let mut corners: Vec<V> = on.copied().collect();
        let middle = corners.iter().fold(V::default(), |sum, p| sum + *p);
        let middle = middle * (1. / corners.len() as f32);
        let x = unit(corners[0] - middle).unwrap_or_default();
        let y = normal.cross(x);
        let angle = |p: &V| (*p - middle).dot(y).atan2((*p - middle).dot(x));
        corners.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
        Self {
            normal,
            distance,
            corners,
        }
    }
    /// The part of a line that is over this side.
    fn clip(&self, p: V, q: V) -> Option<[V; 2]> {
        let (mut first, mut last) = (0f32, 1f32);
        for (i, a) in self.corners.iter().enumerate() {
            let b = self.corners[(i + 1) % self.corners.len()];
            // Towards the inside.
            let inside = self.normal.cross(b - *a);
            let (from, way) = ((p - *a).dot(inside), (q - p).dot(inside));
            if way.abs() < 1e-7 {
                if from < 0. {
                    return None;
                }
            } else if way > 0. {
                first = first.max(-from / way);
            } else {
                last = last.min(-from / way);
            }
        }
        (first <= last).then(|| [p + (q - p) * first, p + (q - p) * last])
    }
}

/// Add contacts between edges, except where flat ground goes on beyond the edge.
pub(crate) fn add_edges(edges: Vec<Contact>, found: &mut Vec<Contact>) {
    let faces = found.clone();
    for edge in edges {
        let flat = |c: &Contact| (edge.point - c.point).dot(c.normal).abs() < 0.01;
        if !faces.iter().any(flat) {
            add(edge, found);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(half: V) -> Hull {
        let sign = |i: usize, bit| if i & bit == 0 { -1. } else { 1. };
        let corner = |i| {
            V(
                half.0 * sign(i, 1),
                half.1 * sign(i, 2),
                half.2 * sign(i, 4),
            )
        };
        Hull::new(&(0..8).map(corner).collect::<Vec<_>>())
    }
    fn contacts(hull: &Hull, pose: Pose, face: [V; 3], ground: bool) -> Vec<Contact> {
        let mut found = Vec::new();
        let edge = hull.touch(pose, face, 0.07, ground, None, &mut found);
        add_edges(edge.into_iter().collect(), &mut found);
        found
    }
    const UPRIGHT: [V; 3] = [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)];

    #[test]
    fn hulls_have_sides_and_edges() {
        let block = block(V(1., 2., 0.5));
        let sizes = (block.points.len(), block.sides.len(), block.edges.len());
        assert_eq!((sizes, block.ways.len()), ((8, 6, 12), 3));
        assert!(block.sides.iter().all(|s| s.corners.len() == 4));
    }

    #[test]
    fn hulls_find_what_they_touch() {
        let block = block(V(1., 2., 0.5));
        let ground = [V(-50., -50., 0.), V(50., -50., 0.), V(0., 50., 0.)];
        let (sin, cos) = 0.5f32.sin_cos();
        let leaning = |z| Pose {
            origin: V(0., 0., z),
            axes: [V(1., 0., 0.), V(0., cos, sin), V(0., -sin, cos)],
        };
        let lowest = 2. * sin + 0.5 * cos;
        // It stands on the two corners of its lower edge.
        let found = contacts(&block, leaning(lowest + 0.05), ground, true);
        assert_eq!(found.len(), 2);
        for contact in found {
            assert!((contact.distance - 0.05).abs() < 1e-4 && contact.normal.2 > 0.999);
            assert!(contact.point.2.abs() < 1e-4);
        }
        assert!(contacts(&block, leaning(lowest + 0.1), ground, true).is_empty());
        // The ground pushes up however far something has sunk in.
        let sunk = contacts(&block, leaning(lowest - 1.8), ground, true);
        assert!(!sunk.is_empty() && sunk.iter().all(|c| c.normal.2 > 0.999));

        // A narrow wall under the middle of a wide block touches no corner.
        let wall = [V(-0.1, 0., 0.), V(0.1, 0., 0.), V(0., 0., -5.)];
        let flat = |x, y| Pose {
            origin: V(x, y, 0.55),
            axes: UPRIGHT,
        };
        let found = contacts(&block, flat(0., 0.), wall, false);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found
            .iter()
            .all(|c| c.normal.2 > 0.99 && (c.distance - 0.05).abs() < 1e-4));

        // An edge that passes beside it.
        let ridge = [V(1.03, -9., -0.47), V(1.03, 9., 0.53), V(5., 0., -9.)];
        let found = contacts(&block, flat(0., 0.), ridge, false);
        assert!(!found.is_empty() && found.iter().all(|c| c.normal.0 < 0. && c.distance > 0.));
    }
}
