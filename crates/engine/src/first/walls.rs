//! What the box of a player touches of a building: the tree of the building
//! cuts the box into pieces, and those that end up inside of walls count.
//! Follows the original program, see `docs/original-executable.md`.
use super::collision::{along, cut, dot, point};
use crate::matrix::{self, Transform, Vector};

/// How far behind a plane a corner has to be.
const BEHIND: f64 = 1e-5;
/// The number of the first solid part. The empty parts come after all of them.
const FIRST_SOLID: usize = 0x2b;

pub(crate) struct Walls {
    pub bounds: [Vector; 2],
    /// A plane, and what is ahead of it and behind it. Below zero is not
    /// another node, but something empty or solid.
    pub nodes: Vec<(usize, [i16; 2])>,
    /// The planes of the surfaces around each solid part.
    pub solid: Vec<Vec<usize>>,
    pub planes: Vec<[f32; 4]>,
}
/// The directions that the touched surfaces face, and how far the highest
/// piece inside of a wall is above the bottom of the box.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Touch {
    pub normals: Vec<Vector>,
    pub height: f32,
}
impl Walls {
    /// The planes around a part of the building, if it is solid.
    pub(super) fn solid(&self, leaf: i16) -> Option<&[usize]> {
        let number = (-(i32::from(leaf) + 1)) as usize;
        let planes = self.solid.get(number.checked_sub(FIRST_SOLID)?);
        planes.map(Vec::as_slice)
    }
    /// `at` is the place of the box inside of the building.
    pub fn touch(&self, [low, high]: [Vector; 2], at: &Transform) -> Touch {
        let first = point(at, low);
        let [x, y, z]: [Vector; 3] = std::array::from_fn(|axis| {
            let way = at.rotation.map(|row| row[axis]);
            along(
                [0.; 3],
                way,
                cut(f64::from(high[axis]) - f64::from(low[axis])),
            )
        });
        let far = along(first, x, 1.);
        let bottom = [first, along(first, y, 1.), along(far, y, 1.), far];
        let top = bottom.map(|corner| along(corner, z, 1.));
        let edges: Vec<_> = (0..4)
            .flat_map(|i| {
                let (next, last) = ((i + 1) % 4, (i + 3) % 4);
                [
                    Edge([i, next], [i, 4]),
                    Edge([i + 4, next + 4], [i, 5]),
                    Edge([i, i + 4], [i, last]),
                ]
            })
            .collect();
        let half: Vector = std::array::from_fn(|i| (high[i] - low[i]) * 0.5);
        let mut cut = Cut {
            walls: self,
            up: at.rotation.map(|row| row[2]),
            bottom: at.position,
            center: point(at, matrix::add(low, half)),
            radius: dot(half, half).sqrt(),
            corners: [bottom, top].concat(),
            faces: vec![Face::default(); 6],
            touch: Touch::default(),
        };
        if !self.nodes.is_empty() {
            cut.divide(0, &edges);
        }
        cut.touch
    }
}

/// Between two corners and two faces.
#[derive(Clone, Copy)]
struct Edge([usize; 2], [usize; 2]);
#[derive(Clone, Copy, Default)]
struct Face {
    /// None for the faces of the box itself, and once it was counted.
    plane: Option<usize>,
    /// The first corner where the current plane cuts it.
    cut: usize,
    /// The piece is ahead of the plane.
    ahead: bool,
}
struct Cut<'a> {
    walls: &'a Walls,
    up: Vector,
    bottom: Vector,
    center: Vector,
    radius: f32,
    corners: Vec<Vector>,
    faces: Vec<Face>,
    touch: Touch,
}
impl Cut<'_> {
    fn divide(&mut self, node: i16, edges: &[Edge]) {
        if edges.is_empty() {
            return;
        }
        let Ok(i) = usize::try_from(node) else {
            let walls = self.walls;
            if let Some(planes) = walls.solid(node) {
                self.inside(planes, edges);
            }
            return;
        };
        let (number, sides) = self.walls.nodes[i];
        let [x, y, z, distance] = self.walls.planes[number];
        let normal = [x, y, z];
        let ahead = dot(normal, self.center) + distance;
        if ahead.abs() >= self.radius {
            return self.divide(sides[usize::from(ahead < 0.)], edges);
        }
        let known = self.corners.len();
        let new_face = self.faces.len();
        self.faces.push(Face {
            plane: Some(number),
            ..Face::default()
        });
        let mut halves = [Vec::new(), Vec::new()];
        for edge @ Edge(ends, faces) in edges {
            let far = ends.map(|end| dot(normal, self.corners[end]));
            let [a, b] = far.map(|n| usize::from(f64::from(n) + BEHIND < -f64::from(distance)));
            if a == b {
                halves[a].push(*edge);
                continue;
            }
            let [from, to] = ends.map(|end| self.corners[end]);
            let way = along(to, from, -1.);
            let above = f64::from(dot(normal, from)) + f64::from(distance);
            let part = cut(-above / f64::from(dot(normal, way)));
            let new = self.corners.len();
            self.corners.push(along(from, way, part));
            halves[a].push(Edge([ends[0], new], *faces));
            halves[b].push(Edge([ends[1], new], *faces));
            // Where a face is cut twice, a new edge runs across it.
            for face in *faces {
                let first = self.faces[face].cut;
                if first < known {
                    self.faces[face].cut = new;
                } else {
                    for half in &mut halves {
                        half.push(Edge([first, new], [face, new_face]));
                    }
                }
            }
        }
        for (i, half) in halves.iter().enumerate() {
            self.faces[new_face].ahead = i == 0;
            self.divide(sides[i], half);
        }
        self.faces.truncate(new_face);
    }
    /// These edges are inside of a wall.
    fn inside(&mut self, planes: &[usize], edges: &[Edge]) {
        for Edge(ends, faces) in edges {
            for face in faces {
                let face = &mut self.faces[*face];
                // A plane without a surface only divides the inside.
                let Some(plane) = face.plane.filter(|plane| planes.contains(plane)) else {
                    continue;
                };
                let [x, y, z, _] = self.walls.planes[plane];
                let normal = [x, y, z].map(|n| if face.ahead { -n } else { n });
                self.touch.normals.push(normal);
                face.plane = None;
            }
            for end in ends {
                let corner = self.corners[*end];
                let above = std::array::from_fn(|i| corner[i] - self.bottom[i]);
                self.touch.height = self.touch.height.max(dot(above, self.up));
            }
        }
    }
}
