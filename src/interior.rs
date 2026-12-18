use super::{invalid, Inventory};
use std::io;

type Point = [f32; 3];

pub struct Instance {
    pub file: String,
    pub position: Point,
    scale: Point,
    angle: f32,
}

pub(super) fn vector<const N: usize>(s: &str) -> io::Result<[f32; N]> {
    let mut values = s.split_whitespace();
    let mut out = [0.; N];
    for v in &mut out {
        *v = values
            .next()
            .and_then(|x| x.parse::<f32>().ok())
            .filter(|x| x.is_finite())
            .ok_or_else(|| invalid("invalid interior transform"))?;
    }
    if values.next().is_some() {
        return Err(invalid("extra transform component"));
    }
    Ok(out)
}

impl Instance {
    pub(super) fn parse(text: &str) -> io::Result<Vec<Self>> {
        text.split("new InteriorInstance(")
            .skip(1)
            .map(|instance| {
                let block = instance
                    .split_once('}')
                    .ok_or_else(|| invalid("unterminated interior"))?
                    .0;
                let field = |key: &str| {
                    block
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once('=')?;
                            (k.trim() == key)
                                .then(|| v.trim().trim_end_matches(';').trim_matches('"'))
                        })
                        .ok_or_else(|| invalid(&format!("missing interior {key}")))
                };
                let [x, y, z, degrees] = vector(field("rotation")?)?;
                if degrees != 0. && (x != 0. || y != 0. || z.abs() != 1.) {
                    return Err(invalid("unsupported interior rotation"));
                }
                let scale = vector(field("scale")?)?;
                if scale.iter().any(|&x| x <= 0.) {
                    return Err(invalid("invalid scale"));
                }
                Ok(Self {
                    file: field("interiorFile")?.to_ascii_lowercase(),
                    position: vector(field("position")?)?,
                    scale,
                    angle: -z * degrees.to_radians(),
                })
            })
            .collect()
    }

    pub(super) fn landmark(&self) -> Option<[f32; 4]> {
        let f = &self.file;
        let kind = if f.contains("base") || f == "dbunk_nefdcbunk.dif" {
            0.
        } else if f.contains("towr") || f.contains("tower") {
            1.
        } else if f.contains("bridge") || f.ends_with("brdga.dif") || f == "dbrdg3.dif" {
            2.
        } else if f.contains("tunl") {
            3.
        } else {
            return None;
        };
        let [x, y, z] = self.position;
        Some([x, y, z, kind])
    }

    fn rotate(&self, [x, y, z]: Point) -> Point {
        let (s, c) = self.angle.sin_cos();
        [c * x - s * y, s * x + c * y, z]
    }

    fn world(&self, p: Point) -> Point {
        let rotated = self.rotate(std::array::from_fn(|i| p[i] * self.scale[i]));
        std::array::from_fn(|i| rotated[i] + self.position[i])
    }
}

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

struct Model<'a> {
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
        r.records::<6>()?; // BSP nodes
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
        Ok(Self {
            normals,
            planes,
            points,
            texgen,
            materials,
            indices,
            surfaces,
        })
    }

    fn append(&self, instance: &Instance, mesh: &mut Mesh) -> io::Result<()> {
        for face in self.surfaces {
            let start = word(face);
            let count = face[4] as usize;
            let plane_id = short(&face[5..]);
            let plane = at(self.planes, plane_id & 0x7fff)?;
            let normal: Point = floats(at(self.normals, short(plane))?)?;
            let sign = if plane_id & 0x8000 != 0 { -1. } else { 1. };
            let n = instance.rotate(std::array::from_fn(|i| {
                sign * normal[i] / instance.scale[i]
            }));
            let len = n.iter().map(|v| v * v).sum::<f32>().sqrt();
            if len <= 0. || !len.is_finite() {
                return Err(invalid("invalid face normal"));
            }
            let [nx, ny, nz] = n.map(|v| v / len);
            let name = at(&self.materials, short(&face[7..]))?;
            let layer = mesh
                .names
                .iter()
                .position(|x| x == name)
                .unwrap_or_else(|| {
                    mesh.names.push(name.clone());
                    mesh.names.len() - 1
                });
            if layer >= 256 {
                return Err(invalid("interior texture budget exceeded"));
            }
            let uv: [f32; 8] = floats(at(self.texgen, word(&face[9..]))?)?;
            let strip = self
                .indices
                .get(start..start + count)
                .ok_or_else(|| invalid("invalid DIF winding"))?;
            if count < 3 || mesh.vertices.len() + 3 * count > 3_000_000 {
                return Err(invalid("invalid or excessive DIF geometry"));
            }
            let mut prev = [[0.; 12]; 2];
            for (i, index) in strip.iter().enumerate() {
                let p: Point = floats(at(self.points, word(index))?)?;
                let [x, y, z] = instance.world(p);
                let project =
                    |k: usize| uv[k] * p[0] + uv[k + 1] * p[1] + uv[k + 2] * p[2] + uv[k + 3];
                let vertex = [
                    x,
                    y,
                    z,
                    layer as f32,
                    project(0),
                    project(4),
                    0.,
                    0.,
                    nx,
                    ny,
                    nz,
                    0.,
                ];
                if !vertex.iter().all(|v| v.is_finite()) {
                    return Err(invalid("invalid transformed vertex"));
                }
                if i >= 2 {
                    mesh.vertices.extend([prev[0], prev[1], vertex]);
                }
                prev[i % 2] = vertex;
            }
        }
        Ok(())
    }
}

#[derive(Default, Debug)]
pub struct Mesh {
    pub vertices: Vec<[f32; 12]>,
    pub names: Vec<String>,
    pub tiles: Vec<u8>,
}

impl Inventory {
    pub fn interiors(&self, instances: &[Instance]) -> io::Result<Mesh> {
        let mut mesh = Mesh::default();
        for instance in instances {
            let path = format!("interiors/{}", instance.file);
            let bytes = self
                .resources
                .get(&path)
                .ok_or_else(|| invalid(&format!("missing {path}")))?;
            Model::read(bytes)
                .and_then(|m| m.append(instance, &mut mesh))
                .map_err(|e| invalid(&format!("{path}: {e}")))?;
        }
        for name in &mesh.names {
            let path = format!("textures/{name}.png");
            let start = mesh.tiles.len();
            mesh.tiles.resize(start + 256 * 256 * 4, 0);
            self.decode_texture(&path, &mut mesh.tiles[start..])?;
        }
        Ok(mesh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_scale_then_clockwise_rotation_then_translation() {
        let instance = Instance {
            file: "wall.dif".into(),
            position: [2., 3., 4.],
            scale: [1., 1.5, 2.],
            angle: -std::f32::consts::FRAC_PI_2,
        };
        let [x, y, z] = instance.world([1., 2., 3.]);
        assert!((x - 5.).abs() < 1e-5 && (y - 2.).abs() < 1e-5 && z == 10.);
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
