// Static first-detail geometry for the rigid DTS 19/22/23 shapes used by the viewer.
// Animation tracks, decals and collision details are not part of this pass.
use crate::{invalid, Inventory, Mesh};
use std::{collections::BTreeMap, io};

type V = [f32; 3];
fn cross([x, y, z]: V, [a, b, c]: V) -> V {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}
fn unit(v: V) -> io::Result<V> {
    let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if length <= 0. || !length.is_finite() {
        return Err(invalid("invalid DTS direction"));
    }
    Ok(v.map(|x| x / length))
}
fn rotate(q: [f32; 4], v: V) -> V {
    let [x, y, z, w] = q;
    let u = cross([x, y, z], v);
    let t = cross([x, y, z], u);
    std::array::from_fn(|i| v[i] + 2. * (t[i] - w * u[i]))
}
fn item<T>(slice: &[T], index: usize) -> io::Result<&T> {
    slice
        .get(index)
        .ok_or_else(|| invalid("DTS index out of bounds"))
}

pub struct Shape {
    pub file: String,
    pub position: V,
    scale: V,
    rotation: [f32; 4],
}

impl Shape {
    pub(super) fn parse(text: &str) -> io::Result<Vec<Self>> {
        let mut result = Vec::new();
        for (class, pad) in [("new TSStatic(", false), ("new StaticShape(", true)] {
            for section in text.split(class).skip(1) {
                let block = section
                    .split_once('}')
                    .ok_or_else(|| invalid("unterminated shape"))?
                    .0;
                let field = |key: &str| {
                    block
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once('=')?;
                            (k.trim() == key)
                                .then(|| v.trim().trim_end_matches(';').trim_matches('"'))
                        })
                        .ok_or_else(|| invalid(&format!("missing shape {key}")))
                };
                if pad && field("dataBlock")? != "StationVehiclePad" {
                    continue;
                }
                let mut add = |file: &str, pos: &str, rot: &str, scale: V| -> io::Result<()> {
                    let [x, y, z, degrees] = crate::interior::vector(field(rot)?)?;
                    let axis = if degrees == 0. {
                        [0., 0., 1.]
                    } else {
                        unit([x, y, z])?
                    };
                    let (s, c) = (degrees.to_radians() * 0.5).sin_cos();
                    result.push(Self {
                        file: file.to_ascii_lowercase(),
                        position: crate::interior::vector(field(pos)?)?,
                        scale,
                        rotation: [axis[0] * s, axis[1] * s, axis[2] * s, c],
                    });
                    Ok(())
                };
                let file = if pad {
                    "vehicle_pad.dts"
                } else {
                    field("shapeName")?
                };
                add(
                    file,
                    "position",
                    "rotation",
                    crate::interior::vector(field("scale")?)?,
                )?;
                if pad {
                    add(
                        "vehicle_pad_station.dts",
                        "stationPos",
                        "stationRot",
                        [1.; 3],
                    )?;
                }
            }
        }
        Ok(result)
    }
}

struct Stream<'a>(&'a [u8]);
impl<'a> Stream<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let (a, b) = self
            .0
            .split_at_checked(n)
            .ok_or_else(|| invalid("truncated DTS"))?;
        self.0 = b;
        Ok(a)
    }
    fn u32(&mut self) -> io::Result<usize> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }
    fn u16(&mut self) -> io::Result<usize> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as usize)
    }
    fn floats<const N: usize>(&mut self) -> io::Result<[f32; N]> {
        let mut values = [0.; N];
        for x in &mut values {
            *x = f32::from_bits(self.u32()? as u32);
            if !x.is_finite() {
                return Err(invalid("nonfinite DTS value"));
            }
        }
        Ok(values)
    }
    fn skip(&mut self, n: usize) -> io::Result<()> {
        self.take(n * 4)?;
        Ok(())
    }
}

// Sequences precede the versioned material list. Verify the candidate against
// its exact end offset, including flags, auxiliary maps and reflection fields.
fn materials(tail: &[u8], version: usize) -> io::Result<Vec<String>> {
    for (i, header) in tail.windows(5).enumerate().rev() {
        if header[0] != 1 || header[1] == 0 || header[1] > 64 || header[2..] != [0, 0, 0] {
            continue;
        }
        let n = header[1] as usize;
        let mut r = Stream(&tail[i + 5..]);
        let mut names = Vec::new();
        for _ in 0..n {
            let Some(&len) = r.0.first() else { break };
            r.take(1)?;
            let Ok(bytes) = r.take(len as usize) else {
                break;
            };
            let Ok(name) = std::str::from_utf8(bytes) else {
                break;
            };
            if !name.contains('\\') {
                break;
            }
            let name = name.to_ascii_lowercase().replace('\\', "/");
            names.push(if name == "skins/light_red" {
                "skins/light_red01".into()
            } else {
                name
            });
        }
        if names.len() == n && r.0.len() == n * if version == 19 { 20 } else { 24 } {
            return Ok(names);
        }
    }
    Err(invalid("missing DTS materials"))
}

struct Node {
    parent: usize,
    q: [f32; 4],
    offset: V,
}
struct Vertex {
    position: V,
    normal: V,
    uv: [f32; 2],
    layer: usize,
    node: usize,
}
struct Model {
    vertices: Vec<Vertex>,
    names: Vec<String>,
}

impl Model {
    fn read(bytes: &[u8]) -> io::Result<Self> {
        let mut src = Stream(bytes);
        let version = src.u32()? & 255;
        if !matches!(version, 19 | 22 | 23) {
            return Err(invalid("unsupported DTS version"));
        }
        let total = src.u32()?;
        let halves = src.u32()?;
        let chars = src.u32()?;
        if halves > chars || chars > total {
            return Err(invalid("invalid DTS offsets"));
        }
        let mut w = Stream(src.take(halves * 4)?);
        let mut h = Stream(src.take((chars - halves) * 4)?);
        src.skip(total - chars)?;
        let names = materials(src.0, version)?;
        let n = w.u32()?;
        let objects = w.u32()?;
        let decals = w.u32()?;
        if w.u32()? != 1 || n > 512 || objects > 512 {
            return Err(invalid("unsupported DTS hierarchy"));
        }
        let ifls = w.u32()?;
        let (rotations, translations) = if version >= 22 {
            let r = w.u32()?;
            let t = w.u32()?;
            if w.take(12)? != [0; 12] {
                return Err(invalid("animated scales unsupported"));
            }
            (r, t)
        } else {
            let count = w
                .u32()?
                .checked_sub(n)
                .ok_or_else(|| invalid("bad DTS key count"))?;
            (count, count)
        };
        let states = w.u32()?;
        let decal_states = w.u32()?;
        let triggers = w.u32()?;
        let details = w.u32()?;
        let meshes = w.u32()?;
        if states < objects || meshes > 4096 {
            return Err(invalid("bad DTS counts"));
        }
        w.skip(if version == 23 { 16 } else { 17 })?; // skin/name counts, detail limits, bounds and guards
        let mut nodes = Vec::new();
        h.take(16)?;
        for i in 0..n {
            w.skip(1)?;
            let parent = w.u32()?;
            w.skip(3)?;
            if parent != u32::MAX as usize && parent >= i {
                return Err(invalid("invalid DTS parent"));
            }
            let mut q = [0.; 4];
            for x in &mut q {
                *x = h.u16()? as i16 as f32 / 32767.;
            }
            nodes.push(Node {
                parent,
                q,
                offset: [0.; 3],
            });
        }
        w.skip(1)?;
        let mut parts = Vec::new();
        for _ in 0..objects {
            w.skip(2)?;
            let first = w.u32()?;
            let node = w.u32()?;
            w.skip(2)?;
            if first >= meshes {
                return Err(invalid("bad DTS mesh reference"));
            }
            parts.push((first, node));
        }
        w.skip(11 + 5 * decals + 5 * ifls)?;
        for node in &mut nodes {
            node.offset = w.floats()?;
        }
        w.skip(3 * translations + 1 + usize::from(version >= 22))?;
        let mut visible = BTreeMap::new();
        for (first, node) in parts {
            if w.floats::<1>()?[0] > 0. || (version == 23 && node == 7) {
                visible.insert(first, node);
            }
            w.skip(2)?;
        }
        w.skip(3 * (states - objects) + decal_states + triggers * 3 + details * 7 + 4)?;
        h.take(8 * rotations + if version >= 22 { 12 } else { 10 })?;
        let mut model = Self {
            vertices: Vec::new(),
            names,
        };
        for i in 0..meshes {
            if visible.is_empty() {
                break;
            }
            let node = visible.remove(&i);
            let kind = w.u32()?;
            if kind == 4 {
                continue;
            } // empty detail, e.g. a collision-only object
            if kind != 0 && kind != 3 {
                return Err(invalid("unsupported DTS mesh type"));
            }
            let guard = w.u32()?;
            if h.u16()? != guard {
                return Err(invalid("DTS stream guard mismatch"));
            }
            w.skip(2)?;
            let shared = w.u32()? != u32::MAX as usize;
            w.skip(10)?;
            let nv = w.u32()?;
            let positions = w.take(if shared { 0 } else { nv * 12 })?;
            let nt = w.u32()?;
            let uv = w.take(if shared { 0 } else { nt * 8 })?;
            let normals = w.take(if shared { 0 } else { nv * 12 })?;
            let np = w.u32()?;
            let mut flags = Stream(w.take(4 * np)?);
            let mut ranges = Stream(h.take(4 * np)?);
            let ni = w.u32()?;
            let indices = h.take(2 * ni)?;
            h.take(w.u32()? * 2)?;
            w.skip(2)?;
            if w.u32()? != guard + 1 || h.u16()? != guard + 1 {
                return Err(invalid("DTS mesh end mismatch"));
            }
            // Sorted foliage stores alternate draw orders. For alpha testing,
            // follow one path through its cluster tree instead of drawing all copies.
            let mut active = vec![kind == 0; np];
            if kind == 3 {
                let nc = w.u32()?;
                let clusters = w.take(nc * 32)?;
                let mut current = 0;
                for _ in 0..nc {
                    if current == u32::MAX as usize {
                        break;
                    }
                    let mut record = Stream(item(clusters.as_chunks::<32>().0, current)?);
                    let a = record.u32()?;
                    let b = record.u32()?;
                    active
                        .get_mut(a..b)
                        .ok_or_else(|| invalid("bad DTS cluster"))?
                        .fill(true);
                    record.skip(4)?;
                    current = record.u32()?;
                }
                for _ in 0..4 {
                    let count = w.u32()?;
                    w.skip(count)?;
                }
                w.skip(1)?;
                if w.u32()? != guard + 2 || h.u16()? != guard + 2 {
                    return Err(invalid("DTS cluster end mismatch"));
                }
            }
            let Some(node) = node else { continue };
            if shared {
                return Err(invalid("shared first detail"));
            }
            for draw in active {
                let start = ranges.u16()?;
                let count = ranges.u16()?;
                let flag = flags.u32()?;
                if !draw {
                    continue;
                }
                let layer = flag & 0x0fff_ffff;
                item(&model.names, layer)?;
                let strip = indices
                    .as_chunks::<2>()
                    .0
                    .get(start..start + count)
                    .ok_or_else(|| invalid("bad DTS primitive"))?;
                for j in 2..count {
                    if flag >> 30 == 0 && j % 3 != 2 {
                        continue;
                    }
                    if flag >> 30 > 1 {
                        return Err(invalid("unsupported DTS primitive"));
                    }
                    let mut tri = [strip[j - 2], strip[j - 1], strip[j]];
                    if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
                        continue;
                    }
                    if j % 2 == 1 && flag >> 30 == 1 {
                        tri.swap(0, 1);
                    }
                    if model.vertices.len() > 300_000 {
                        return Err(invalid("DTS mesh limit"));
                    }
                    for index in tri {
                        let k = u16::from_le_bytes(index) as usize;
                        let mut position =
                            Stream(item(positions.as_chunks::<12>().0, k)?).floats()?;
                        let mut normal = Stream(item(normals.as_chunks::<12>().0, k)?).floats()?;
                        let uv = Stream(item(uv.as_chunks::<8>().0, k)?).floats()?;
                        let mut parent = node;
                        while parent != u32::MAX as usize {
                            let transform = item(&nodes, parent)?;
                            let p = rotate(transform.q, position);
                            position = std::array::from_fn(|a| p[a] + transform.offset[a]);
                            normal = rotate(transform.q, normal);
                            parent = transform.parent;
                        }
                        model.vertices.push(Vertex {
                            position,
                            normal,
                            uv,
                            layer,
                            node,
                        });
                    }
                }
            }
        }
        if model.vertices.is_empty() || !visible.is_empty() {
            return Err(invalid("missing DTS geometry"));
        }
        Ok(model)
    }
}

impl Inventory {
    pub fn append_shapes<'a>(
        &self,
        mesh: &mut Mesh,
        shapes: impl IntoIterator<Item = &'a Shape>,
    ) -> io::Result<()> {
        let mut models = BTreeMap::new();
        let first = mesh.names.len();
        for shape in shapes {
            let path = format!("shapes/{}", shape.file);
            if !models.contains_key(&path) {
                let data = self
                    .resources
                    .get(&path)
                    .ok_or_else(|| invalid(&format!("missing {path}")))?;
                let model = Model::read(data).map_err(|e| invalid(&format!("{path}: {e}")))?;
                models.insert(path.clone(), model);
            }
            let model = &models[&path];
            if mesh.vertices.len() + model.vertices.len() > 3_000_000 {
                return Err(invalid("scene geometry limit"));
            }
            let mut layers = vec![None; model.names.len()];
            for v in &model.vertices {
                let layer = *layers[v.layer].get_or_insert_with(|| {
                    let name = &model.names[v.layer];
                    mesh.names
                        .iter()
                        .position(|s| s == name)
                        .unwrap_or_else(|| {
                            mesh.names.push(name.clone());
                            mesh.names.len() - 1
                        })
                });
                let [x, y, z] = rotate(
                    shape.rotation,
                    std::array::from_fn(|i| v.position[i] * shape.scale[i]),
                );
                let n = rotate(
                    shape.rotation,
                    unit(std::array::from_fn(|i| v.normal[i] / shape.scale[i]))?,
                );

                let [a, b, c] = shape.position;
                mesh.vertices.push([
                    a + x,
                    b + y,
                    c + z,
                    layer as f32,
                    v.uv[0],
                    v.uv[1],
                    0.,
                    if shape.file.starts_with("borg") {
                        1.
                    } else {
                        0.
                    },
                    n[0],
                    n[1],
                    n[2],
                    0.,
                ]);
            }
        }
        if mesh.names.len() > 256 {
            return Err(invalid("scene texture limit"));
        }
        for name in &mesh.names[first..] {
            let start = mesh.tiles.len();
            mesh.tiles.resize(start + 256 * 256 * 4, 0);
            self.decode_texture(&format!("textures/{name}.png"), &mut mesh.tiles[start..])?;
        }
        Ok(())
    }
}

// Sequential vertex ranges share one texture array. Layers 0..36 are
// reserved for the spinfusor and the effect sprites in terrain.metal.
pub struct Arsenal {
    pub mesh: Mesh,
    pub starts: [usize; 4],
}

impl Inventory {
    pub fn arsenal(&self) -> io::Result<Arsenal> {
        let mut mesh = Mesh::default();
        mesh.names.push("weapon_disc".into());
        mesh.names.extend((0..6).map(|i| format!("dcase{i:02}")));
        mesh.names.extend((0..28).map(|i| format!("disc{i:02}")));
        mesh.names.push("discshield2".into());
        mesh.names.push("disc_muzzle".into());
        let mut starts = [0; 4];
        for (slot, name) in ["weapon_disc", "weapon_chaingun", "weapon_grenade_launcher"]
            .iter()
            .enumerate()
        {
            let model = Model::read(self.asset(&format!("shapes/{name}.dts"))?)?;
            if slot != 0 {
                mesh.names.push(name.to_string());
            }
            let layer = if slot == 0 { 0 } else { mesh.names.len() - 1 };
            for v in model.vertices {
                let material = model
                    .names
                    .get(v.layer)
                    .ok_or_else(|| invalid("weapon layer"))?;
                if material.strip_prefix("skins/")
                    != Some(
                        mesh.names
                            .get(layer + v.layer)
                            .ok_or_else(|| invalid("weapon texture"))?
                            .as_str(),
                    )
                {
                    return Err(invalid("unexpected weapon material"));
                }
                let [x, y, z] = v.position;
                let [nx, ny, nz] = v.normal;
                mesh.vertices.push([
                    x,
                    y,
                    z,
                    (layer + v.layer) as f32,
                    v.uv[0],
                    v.uv[1],
                    v.node as f32,
                    0.,
                    nx,
                    ny,
                    nz,
                    0.,
                ]);
            }
            starts[slot + 1] = mesh.vertices.len();
        }
        for name in &mesh.names {
            let start = mesh.tiles.len();
            mesh.tiles.resize(start + 256 * 256 * 4, 0);
            self.decode_texture(
                &format!("textures/skins/{name}.png"),
                &mut mesh.tiles[start..],
            )?;
        }
        Ok(Arsenal { mesh, starts })
    }
    pub fn asset(&self, path: &str) -> io::Result<&[u8]> {
        self.resources
            .get(path)
            .map(Vec::as_slice)
            .ok_or_else(|| invalid(&format!("missing {path}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_truncated_headers_and_reversed_offsets() {
        let bytes = [22u32, 8, 5, 4].map(u32::to_le_bytes).concat();
        for end in 0..=bytes.len() {
            assert!(Model::read(&bytes[..end]).is_err());
        }
    }

    #[test]
    fn pad_and_station_have_independent_transforms() {
        let shapes = Shape::parse(
            r#"new StaticShape() {
            dataBlock = "StationVehiclePad";
            position = "1 2 3";
            scale = "1 1 1";
            rotation = "0 0 1 90";
            stationPos = "10 20 30";
            stationRot = "0 0 -1 90";
        };"#,
        )
        .unwrap();
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[0].position, [1., 2., 3.]);
        assert_eq!(shapes[1].position, [10., 20., 30.]);
        assert!(rotate(shapes[0].rotation, [1., 0., 0.])[1] < -0.99);
        assert!(rotate(shapes[1].rotation, [1., 0., 0.])[1] > 0.99);
    }
}
