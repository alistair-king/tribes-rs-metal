//! Buildings in `.dif` files, in their own space.
use crate::{engine::draw::Vertex, invalid};
use std::{collections::BTreeMap, io};

mod lightmap;
mod solids;
pub(crate) use solids::Part;

type Point = [f32; 3];

// DIF 44, first detail only. All records are packed little endian.
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let (head, tail) = self
            .0
            .split_at_checked(n)
            .ok_or_else(|| invalid("truncated DIF"))?;
        self.0 = tail;
        Ok(head)
    }
    fn count(&mut self) -> io::Result<usize> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }
    fn records<const N: usize>(&mut self) -> io::Result<&'a [[u8; N]]> {
        let count = self.count()?;
        Ok(self.take(count * N)?.as_chunks::<N>().0)
    }
}

fn at<T>(array: &[T], i: usize) -> io::Result<&T> {
    array
        .get(i)
        .ok_or_else(|| invalid("DIF index out of bounds"))
}
fn short(b: &[u8]) -> usize {
    u16::from_le_bytes([b[0], b[1]]) as usize
}
fn word(b: &[u8]) -> usize {
    u32::from_le_bytes(b[..4].try_into().unwrap()) as usize
}
fn floats<const N: usize>(b: &[u8]) -> io::Result<[f32; N]> {
    let v = std::array::from_fn(|i| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap()));
    if v.iter().all(|x| x.is_finite()) {
        Ok(v)
    } else {
        Err(invalid("nonfinite DIF coordinate"))
    }
}

/// What stops things, in the model's own space.
pub(crate) struct Solid {
    /// Triangles of the faces that can be seen.
    pub seen: Vec<[Point; 3]>,
    /// Players collide with these instead.
    pub parts: Vec<Part>,
    pub bounds: [Point; 2],
}
pub(crate) fn solid(data: &[u8]) -> io::Result<Solid> {
    let model = Model::read(data)?;
    // After the versions: detail level, smallest size, then the bounds.
    let edge = |at: usize| floats(data.get(at..at + 12).ok_or_else(|| invalid("short DIF"))?);
    let bounds = [edge(21)?, edge(33)?];
    let mut triangles = Vec::new();
    for face in model.surfaces {
        let start = word(face);
        let strip = model
            .indices
            .get(start..start + face[4] as usize)
            .ok_or_else(|| invalid("invalid DIF winding"))?;
        let points = strip
            .iter()
            .map(|index| floats(at(model.points, word(index))?))
            .collect::<io::Result<Vec<Point>>>()?;
        // Seen from the front, corners go round to the left. Strips start the
        // other way, and every other triangle is turned again.
        triangles.extend(points.windows(3).enumerate().map(|(i, p)| match i % 2 {
            0 => [p[1], p[0], p[2]],
            _ => [p[0], p[1], p[2]],
        }));
    }
    Ok(Solid {
        seen: triangles,
        parts: model.solids.parts(&model)?,
        bounds,
    })
}

/// Pixels along each side of a lightmap.
pub(crate) const LIGHT_EDGE: u32 = 256;
/// Faces that share a texture and a lightmap.
pub(crate) struct Piece {
    pub first: u32,
    pub count: u32,
    pub texture: String,
    pub light: usize,
    /// The lightmap while an alarm is on.
    pub alarm: usize,
}
/// What a building looks like in its own space.
pub(crate) struct Looks {
    pub vertices: Vec<Vertex>,
    pub pieces: Vec<Piece>,
    /// Pixels of each lightmap.
    pub lights: Vec<Vec<u8>>,
    pub bounds: [Point; 2],
}
pub(crate) fn looks(data: &[u8]) -> io::Result<Looks> {
    let mut model = Model::read(data)?;
    let mut pixels = Vec::new();
    model.lights.decode(&mut pixels)?;
    let mut groups = BTreeMap::<(&str, usize, usize), Vec<Vertex>>::new();
    for (index, face) in model.surfaces.iter().enumerate() {
        let chart = model.lights.chart(face, index)?;
        let texture = at(&model.materials, short(&face[7..]))?;
        let alarm = model.lights.alarm(index)?.unwrap_or(chart.layer);
        let group = groups.entry((texture, chart.layer, alarm)).or_default();
        let corners = model.corners(face, &chart)?;
        for (i, triangle) in corners.windows(3).enumerate() {
            let &[a, b, c] = triangle else { continue };
            // Every other triangle of a strip runs the other way round.
            group.extend(if i % 2 == 0 { [a, b, c] } else { [b, a, c] });
        }
    }
    let (mut vertices, mut pieces) = (Vec::new(), Vec::new());
    for ((texture, light, alarm), group) in groups {
        pieces.push(Piece {
            first: vertices.len() as u32,
            count: group.len() as u32,
            texture: texture.to_owned(),
            light,
            alarm,
        });
        vertices.extend(group);
    }
    let size = (LIGHT_EDGE * LIGHT_EDGE * 4) as usize;
    Ok(Looks {
        vertices,
        pieces,
        lights: pixels.chunks(size).map(<[u8]>::to_vec).collect(),
        bounds: solid(data)?.bounds,
    })
}

struct Model<'a> {
    lights: lightmap::Maps<'a>,
    solids: solids::Solids<'a>,
    normals: &'a [[u8; 12]],
    planes: &'a [[u8; 6]],
    points: &'a [[u8; 12]],
    texgen: &'a [[u8; 32]],
    materials: Vec<String>,
    indices: &'a [[u8; 4]],
    surfaces: &'a [[u8; 38]],
}

impl<'a> Model<'a> {
    fn read(data: &'a [u8]) -> io::Result<Self> {
        let mut r = Reader(data);
        if r.count()? != 44 || r.take(1)? != [0] || r.count()? == 0 || r.count()? != 0 {
            return Err(invalid(
                "expected DIF 44 without preview, interior version 0",
            ));
        }
        r.take(53)?; // detail, pixel threshold, bounds, sphere, alarm flag, light states
        let normals = r.records()?;
        let planes = r.records()?;
        let points = r.records()?;
        r.records::<1>()?; // visibility
        let texgen = r.records()?;
        r.records::<6>()?; // nodes
        r.records::<6>()?; // solid leaves
        if r.take(1)? != [1] {
            return Err(invalid("unsupported DIF material list"));
        }
        let mut materials = Vec::new();
        let count = r.count()?;
        if count > 65536 {
            return Err(invalid("too many DIF materials"));
        }
        for _ in 0..count {
            let len = r.take(1)?[0] as usize;
            materials.push(
                std::str::from_utf8(r.take(len)?)
                    .map_err(|_| invalid("invalid DIF material"))?
                    .to_ascii_lowercase(),
            );
        }
        let indices = r.records()?;
        r.records::<8>()?; // winding ranges
        r.records::<12>()?; // zones
        r.records::<2>()?; // zone surfaces
        r.records::<2>()?; // zone portals
        r.records::<12>()?; // portals
        let surfaces = r.records()?;
        let lights = lightmap::Maps::read(&mut r, surfaces.len())?;
        let solids = solids::Solids::read(&mut r)?;
        Ok(Self {
            lights,
            solids,
            normals,
            planes,
            points,
            texgen,
            materials,
            indices,
            surfaces,
        })
    }

    /// Planes are shared by faces on both sides.
    fn normal(&self, plane: usize) -> io::Result<Point> {
        let normal: Point = floats(at(self.normals, short(at(self.planes, plane & 0x7fff)?))?)?;
        Ok(normal.map(|n| if plane & 0x8000 == 0 { n } else { -n }))
    }
    /// The corners of a face, a strip of triangles.
    fn corners(&self, face: &[u8; 38], chart: &lightmap::Chart) -> io::Result<Vec<Vertex>> {
        let start = word(face);
        let normal = self.normal(short(&face[5..]))?;
        // Only faces in the sun have a normal, and get its light.
        let normal = if chart.sunny { normal } else { [0.; 3] };
        let uv: [f32; 8] = floats(at(self.texgen, word(&face[9..]))?)?;
        let strip = self
            .indices
            .get(start..start + face[4] as usize)
            .ok_or_else(|| invalid("invalid DIF winding"))?;
        let corner = |index: &[u8; 4]| {
            let position: Point = floats(at(self.points, word(index))?)?;
            let [x, y, z] = position;
            let along = |k: usize| uv[k] * x + uv[k + 1] * y + uv[k + 2] * z + uv[k + 3];
            Ok(Vertex {
                position,
                normal,
                uv: [along(0), along(4)],
                light: chart.project(position)?,
                color: [255; 4],
            })
        };
        strip.iter().map(corner).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Faces in the sun have a normal, which shows their front.
    #[test]
    #[ignore = "requires the local installer"]
    fn all_triangles_face_the_same_way() {
        use crate::{
            collision::V,
            engine::{install, vfs::Vfs},
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let game = install::game_data(crate::INSTALLER.as_ref(), &root.join("cache")).unwrap();
        let files = Vfs::open(&game, &root.join("cache/nobody")).unwrap();
        let base = looks(&files.read("interiors/sbase1.dif").unwrap()).unwrap();
        let mut fronts = [0, 0];
        for triangle in base.vertices.as_chunks::<3>().0 {
            let point = |[x, y, z]: Point| V(x, y, z);
            let [a, b, c] = triangle.each_ref().map(|corner| point(corner.position));
            let along = (b - a).cross(c - a).dot(point(triangle[0].normal));
            if along.abs() > 1e-4 {
                fronts[usize::from(along < 0.)] += 1;
            }
        }
        assert!(fronts[0].max(fronts[1]) > 50, "{fronts:?}");
        assert_eq!(fronts[0].min(fronts[1]), 0, "{fronts:?}");
    }

    #[test]
    #[ignore = "requires the local installer"]
    fn buildings_have_solid_parts() {
        use crate::engine::{install, vfs::Vfs};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let game = install::game_data(crate::INSTALLER.as_ref(), &root.join("cache")).unwrap();
        let mut files = Vfs::open(&game, &root.join("cache/nobody")).unwrap();
        let first = files.find_first("interiors/*.dif");
        let names = std::iter::successors(first, |_| files.find_next()).collect::<Vec<_>>();
        assert!(names.len() > 300, "{}", names.len());
        let mut with_parts = 0;
        for name in &names {
            let parts = solid(&files.read(name).unwrap()).unwrap().parts;
            with_parts += usize::from(!parts.is_empty());
            for part in &parts {
                for side in &part.sides {
                    let along = |p: &Point| (0..3).map(|i| p[i] * side.normal[i]).sum::<f32>();
                    let far = along(&side.corners[0]);
                    let flat = |p| (along(p) - far).abs() < 0.05;
                    assert!(side.corners.iter().all(flat), "{name}");
                    let own = |plane: &&(Point, u8)| plane.0 == side.normal;
                    let own = part.planes.iter().find(own).expect(name);
                    assert_ne!(own.1 & side.groups, 0, "{name}");
                }
            }
        }
        assert!(with_parts * 10 > names.len() * 9, "{with_parts}");
    }

    #[test]
    fn rejects_truncated_and_oversized_tables() {
        let mut data = vec![0; 66];
        data[0] = 44;
        data[5] = 1;
        data.extend(u32::MAX.to_le_bytes());
        for end in 0..=data.len() {
            assert!(Model::read(&data[..end]).is_err());
        }
    }
}
