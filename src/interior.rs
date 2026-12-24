use super::{invalid, Inventory};
use std::io;

mod lightmap;
pub(crate) mod power;

type Point = [f32; 3];

pub struct Instance {
    pub file: String,
    pub power_sources: u8,
    pub audio_environment: Option<String>,
    pub audio_profile: Option<String>,
    pub position: Point,
    scale: Point,
    rotation: [f32; 4],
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
                            (k.trim().eq_ignore_ascii_case(key))
                                .then(|| v.trim().trim_end_matches(';').trim_matches('"'))
                        })
                        .ok_or_else(|| invalid(&format!("missing interior {key}")))
                };
                let scale = vector(field("scale")?)?;
                if scale.iter().any(|&x| x <= 0.) {
                    return Err(invalid("invalid scale"));
                }
                Ok(Self {
                    power_sources: 0,
                    file: field("interiorFile")?.to_ascii_lowercase(),
                    audio_profile: field("audioProfile").ok().map(str::to_ascii_lowercase),
                    audio_environment: field("audioEnvironment").ok().map(str::to_ascii_lowercase),
                    position: vector(field("position")?)?,
                    scale,
                    rotation: crate::shape::mission_rotation(field("rotation")?)?,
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

    fn rotate(&self, p: Point) -> Point {
        crate::shape::rotate(self.rotation, p)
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

/// Triangles and bounds in the model's own space, for collision.
pub(crate) fn solid(data: &[u8]) -> io::Result<(Vec<[Point; 3]>, [Point; 2])> {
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
        triangles.extend(points.windows(3).map(|p| [p[0], p[1], p[2]]));
    }
    Ok((triangles, bounds))
}

/// Pixels along each side of a lightmap.
pub(crate) const LIGHT_EDGE: u32 = 256;
/// Faces that share a texture and a lightmap.
pub(crate) struct Piece {
    pub first: u32,
    pub count: u32,
    pub texture: String,
    pub light: usize,
}
/// What a building looks like in its own space.
pub(crate) struct Looks {
    pub vertices: Vec<crate::engine::draw::Vertex>,
    pub pieces: Vec<Piece>,
    /// Pixels of each lightmap.
    pub lights: Vec<Vec<u8>>,
    pub bounds: [Point; 2],
}
pub(crate) fn looks(data: &[u8]) -> io::Result<Looks> {
    let mut model = Model::read(data)?;
    let here = Instance {
        file: String::new(),
        power_sources: 0,
        audio_environment: None,
        audio_profile: None,
        position: [0.; 3],
        scale: [1.; 3],
        rotation: [0., 0., 0., 1.],
    };
    let mut mesh = Mesh::default();
    model.lights.decode(&mut mesh.lightmaps, false)?;
    model.append(&here, 0, &mut mesh)?;
    // The last number of a vertex is its lightmap from 1, negative in the sun.
    let key = |v: &[f32; 12]| (v[3] as usize, v[11].abs() as usize - 1);
    let mut faces: Vec<_> = mesh.vertices.as_chunks::<3>().0.iter().collect();
    faces.sort_by_key(|face| key(&face[0]));
    let mut pieces = Vec::<Piece>::new();
    let mut vertices = Vec::with_capacity(mesh.vertices.len());
    let mut last = None;
    for face in faces {
        let now = key(&face[0]);
        if last != Some(now) {
            last = Some(now);
            pieces.push(Piece {
                first: vertices.len() as u32,
                count: 0,
                texture: mesh.names[now.0].clone(),
                light: now.1,
            });
        }
        pieces.last_mut().expect("a piece").count += 3;
        vertices.extend(face.map(|[x, y, z, _, u, v, lu, lv, nx, ny, nz, layer]| {
            crate::engine::draw::Vertex {
                position: [x, y, z],
                normal: if layer < 0. { [nx, ny, nz] } else { [0.; 3] },
                uv: [u, v],
                light: [lu, lv],
                color: [255; 4],
            }
        }));
    }
    let size = (LIGHT_EDGE * LIGHT_EDGE * 4) as usize;
    Ok(Looks {
        vertices,
        pieces,
        lights: mesh.lightmaps.chunks(size).map(<[u8]>::to_vec).collect(),
        bounds: solid(data)?.1,
    })
}

struct Model<'a> {
    lights: lightmap::Maps<'a>,
    nodes: &'a [[u8; 6]],
    zone_count: usize,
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
        let nodes = r.records::<6>()?;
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
        let zone_count = r.records::<12>()?.len();
        r.records::<2>()?; // zone surfaces
        r.records::<2>()?; // zone portals
        r.records::<12>()?; // portals
        let surfaces = r.records()?;
        let lights = lightmap::Maps::read(&mut r, surfaces.len())?;
        Ok(Self {
            lights,
            nodes,
            zone_count,
            normals,
            planes,
            points,
            texgen,
            materials,
            indices,
            surfaces,
        })
    }

    fn append(
        &self,
        instance: &Instance,
        index_in_mission: usize,
        mesh: &mut Mesh,
    ) -> io::Result<()> {
        if instance.audio_environment.is_some() || instance.audio_profile.is_some() {
            mesh.rooms.push(Room::read(self, instance)?);
        }
        for (index, face) in self.surfaces.iter().enumerate() {
            let chart = self.lights.chart(face, index, instance.power_sources)?;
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
            // Integer part is the material layer (also used for collision).
            // Thirteen fractional bits identify the interior for live alarms.
            // Both parts are exact in f32 for all 256 material layers.
            let material = if instance.power_sources != 0 {
                layer as f32 + index_in_mission as f32 / 8192.
            } else {
                layer as f32
            };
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
                let [lu, lv] = chart.project(p)?;
                let [x, y, z] = instance.world(p);
                let project =
                    |k: usize| uv[k] * p[0] + uv[k + 1] * p[1] + uv[k + 2] * p[2] + uv[k + 3];
                let vertex = [
                    x,
                    y,
                    z,
                    material,
                    project(0),
                    project(4),
                    lu,
                    lv,
                    nx,
                    ny,
                    nz,
                    chart.signed_layer,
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

#[derive(Debug)]
struct Split {
    normal: Point,
    distance: f32,
    children: [u16; 2],
}

#[derive(Clone, Debug)]
pub(crate) struct Room {
    pub environment: Option<String>,
    pub profile: Option<String>,
    origin: Point,
    nodes: std::sync::Arc<[Split]>,
    zones: usize,
}

impl Room {
    fn read(model: &Model, instance: &Instance) -> io::Result<Self> {
        if model.nodes.is_empty() || model.nodes.len() > 0x8000 || model.zone_count > 0xfff {
            return Err(invalid("invalid room BSP dimensions"));
        }
        let mut nodes = Vec::with_capacity(model.nodes.len());
        for record in model.nodes {
            let id = short(record);
            let plane = at(model.planes, id & 0x7fff)?;
            let n: Point = floats(at(model.normals, short(plane))?)?;
            let [distance] = floats(&plane[2..])?;
            // Transform the plane once, relative to the instance origin.
            let normal = instance.rotate(std::array::from_fn(|i| n[i] / instance.scale[i]));
            let mut children = [short(&record[2..]) as u16, short(&record[4..]) as u16];
            for &child in &children {
                if child < 0x8000 && child as usize >= model.nodes.len() {
                    return Err(invalid("invalid room BSP child"));
                }
            }
            if id & 0x8000 != 0 {
                children.swap(0, 1);
            }
            nodes.push(Split {
                normal,
                distance,
                children,
            });
        }
        Ok(Self {
            environment: instance.audio_environment.clone(),
            profile: instance.audio_profile.clone(),
            origin: instance.position,
            nodes: nodes.into(),
            zones: model.zone_count,
        })
    }

    pub fn contains(&self, eye: Point) -> bool {
        let [x, y, z]: Point = std::array::from_fn(|i| eye[i] - self.origin[i]);
        let mut index = 0;
        // Bound traversal even if a malformed child points back to an ancestor.
        for _ in 0..self.nodes.len() {
            let split = &self.nodes[index];
            let [a, b, c] = split.normal;
            let child = split.children[usize::from(a * x + b * y + c * z + split.distance < 0.)];
            if child & 0x8000 != 0 {
                // Zone zero is exterior. Solid leaves and 0x8fff aren't rooms.
                return child > 0x8000 && usize::from(child - 0x8000) < self.zones;
            }
            index = usize::from(child);
        }
        false
    }
}

#[derive(Default, Debug)]
pub struct Mesh {
    pub(crate) shape_starts: std::collections::BTreeMap<usize, ([f32; 3], String)>,
    pub(crate) rooms: Vec<Room>,
    pub vertices: Vec<[f32; 12]>,
    pub names: Vec<String>,
    pub tiles: Vec<u8>,
    pub lightmaps: Vec<u8>,
    pub power_keys: Vec<[f32; 8]>,
    pub(crate) station_track: Option<crate::shape::station::Track>,
    pub station_lights: Vec<u8>,
    pub station_power: Vec<[u32; 8]>,
    pub power_duration: f32,
    pub generator_marks: Vec<[f32; 12]>,
    pub power_lights: Vec<[f32; 12]>,
}

impl Inventory {
    pub fn interiors(&self, instances: &[Instance]) -> io::Result<Mesh> {
        let mut mesh = Mesh::default();
        let mut models = std::collections::BTreeMap::new();
        if instances.len() > 8192 {
            return Err(invalid("interior alarm index exceeds vertex format"));
        }
        for (i, instance) in instances.iter().enumerate() {
            let path = format!("interiors/{}", instance.file);
            let bytes = self
                .resources
                .get(&path)
                .ok_or_else(|| invalid(&format!("missing {path}")))?;
            let model = match models.entry(instance.file.as_str()) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let model = Model::read(bytes).map_err(|e| invalid(&format!("{path}: {e}")))?;
                    e.insert(model)
                }
            };
            model
                .lights
                .decode(&mut mesh.lightmaps, instance.power_sources != 0)?;
            model
                .append(instance, i, &mut mesh)
                .map_err(|e| invalid(&format!("{path}: {e}")))?;
        }
        for name in &mesh.names {
            let path = format!("textures/{name}.png");
            let start = mesh.tiles.len();
            mesh.tiles.resize(start + 256 * 256 * 4, 0);
            // Surreal references a lamp missing from the base archive.
            let path = if path == "textures/lava/tlite1t.png" && !self.resources.contains_key(&path)
            {
                "textures/lava/tlite6.png"
            } else {
                &path
            };
            self.decode_texture(path, &mut mesh.tiles[start..])?;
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
            power_sources: 0,
            audio_environment: None,
            audio_profile: None,
            position: [2., 3., 4.],
            scale: [1., 1.5, 2.],
            rotation: crate::shape::mission_rotation("0 0 1 90").unwrap(),
        };
        let [x, y, z] = instance.world([1., 2., 3.]);
        assert!((x - 5.).abs() < 1e-5 && (y - 2.).abs() < 1e-5 && z == 10.);
    }

    #[test]
    fn room_bsp_obeys_flipped_planes_scale_and_rotation() {
        let mut instance = Instance {
            file: String::new(),
            position: [10., 20., 30.],
            scale: [2., 3., 1.],
            rotation: crate::shape::mission_rotation("0 0 -1 90").unwrap(),
            power_sources: 0,
            audio_environment: None,
            audio_profile: None,
        };
        let mut normals = [[0; 12]];
        normals[0][..4].copy_from_slice(&1f32.to_le_bytes());
        let mut planes = [[0; 6]];
        planes[0][2..].copy_from_slice(&(-1f32).to_le_bytes());
        // Flipped X=1. The front child is interior zone 1.
        let read = |instance: &Instance, node: [u8; 6]| {
            let model = Model {
                lights: Default::default(),
                normals: &normals,
                planes: &planes,
                nodes: &[node],
                zone_count: 2,
                points: &[],
                texgen: &[],
                materials: vec![],
                indices: &[],
                surfaces: &[],
            };
            Room::read(&model, instance)
        };
        let room = read(&instance, [0, 128, 1, 128, 0, 128]).unwrap();
        assert!(room.contains([10., 21., 30.]));
        assert!(!room.contains([10., 23., 30.]));
        instance.rotation = [0., 0., 0., 1.];
        for child in [0xc000u16, 0x8fff, 0x8002, 0] {
            let [lo, hi] = child.to_le_bytes();
            assert!(!read(&instance, [0, 0, lo, hi, 0, 128])
                .unwrap()
                .contains([20., 20., 30.]));
        }
        assert!(read(&instance, [0, 0, 1, 0, 0, 128]).is_err());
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
