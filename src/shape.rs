// First-detail rigid geometry for DTS 19/21/22/23/24 shapes.
pub(crate) mod armour;
mod damage;
pub(crate) mod deploy;
mod grenade;
mod hunters;
pub(crate) mod launcher;
pub(crate) mod nexus;
mod power;
pub(crate) mod sensor;
pub(crate) mod skeleton;
pub(crate) mod station;
use crate::{invalid, Inventory, Mesh};
pub use armour::Armour;
pub use grenade::GrenadeModel;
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
pub(crate) fn mission_rotation(field: &str) -> io::Result<[f32; 4]> {
    let [x, y, z, degrees] = crate::interior::vector(field)?;
    axis_rotation([x, y, z], degrees.to_radians())
}
pub(crate) fn axis_rotation([x, y, z]: V, radians: f32) -> io::Result<[f32; 4]> {
    if radians == 0. {
        return Ok([0., 0., 0., 1.]);
    }
    let [x, y, z] = unit([x, y, z])?;
    let (s, c) = (radians * 0.5).sin_cos();
    Ok([x * s, y * s, z * s, c])
}

pub(crate) fn rotate(q: [f32; 4], v: V) -> V {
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

#[derive(Clone, Debug)]
pub struct Shape {
    pub file: String,
    pub position: V,
    pub(crate) scale: V,
    pub(crate) rotation: [f32; 4],
}

pub(crate) struct VehicleSpawn {
    pub class: crate::combat::vehicle::Class,
    pub transform: Shape,
    pub fields: BTreeMap<String, String>,
}
impl VehicleSpawn {
    pub fn parse(text: &str) -> io::Result<Vec<Self>> {
        use crate::combat::vehicle::Class;
        let mut out = Vec::new();
        for (tag, class) in [
            ("new FlyingVehicle(", Class::Flying),
            ("new HoverVehicle(", Class::Hover),
            ("new WheeledVehicle(", Class::Wheeled),
        ] {
            for body in text.split(tag).skip(1) {
                let body = body
                    .split_once('}')
                    .ok_or_else(|| invalid("unterminated vehicle"))?
                    .0;
                let fields: BTreeMap<String, String> = body
                    .lines()
                    .filter_map(|line| {
                        let (k, v) = line.split_once('=')?;
                        Some((
                            k.trim().to_ascii_lowercase(),
                            v.trim().trim_end_matches(';').trim_matches('"').to_owned(),
                        ))
                    })
                    .collect();
                let field = |key: &str| {
                    fields
                        .get(&key.to_ascii_lowercase())
                        .map(String::as_str)
                        .ok_or_else(|| invalid(&format!("missing vehicle {key}")))
                };
                let scale = crate::interior::vector(field("scale")?)?;
                if scale != [1.; 3] {
                    return Err(invalid("unsupported vehicle scale"));
                }
                out.push(Self {
                    class,
                    transform: Shape {
                        file: field("dataBlock")?.to_ascii_lowercase(),
                        position: crate::interior::vector(field("position")?)?,
                        rotation: mission_rotation(field("rotation")?)?,
                        scale,
                    },
                    fields,
                });
            }
        }
        Ok(out)
    }
}
/// Triangles of a shape's collision details in its own space.
pub(crate) fn hull(data: &[u8]) -> io::Result<Vec<[V; 3]>> {
    let model = Model::decode_mesh(data, false, None, Variant::FixtureCollision)?;
    let triangles = model.vertices.as_chunks::<3>().0;
    Ok(triangles
        .iter()
        .map(|tri| std::array::from_fn(|i| tri[i].position))
        .collect())
}
impl Inventory {
    pub(crate) fn fixture_collision(
        &self,
        shape: &Shape,
    ) -> io::Result<Vec<[crate::collision::V; 3]>> {
        let path = format!("shapes/{}", shape.file);
        let data = self.resources.get(&path).ok_or_else(|| invalid(&path))?;
        Ok(hull(data)?
            .iter()
            .map(|tri| {
                std::array::from_fn(|i| {
                    let p = rotate(
                        shape.rotation,
                        std::array::from_fn(|j| tri[i][j] * shape.scale[j]),
                    );
                    let [x, y, z] = std::array::from_fn(|j| shape.position[j] + p[j]);
                    crate::collision::V(x, y, z)
                })
            })
            .collect())
    }

    pub fn append_vehicles(
        &self,
        mesh: &mut Mesh,
        t: &crate::Terrain,
        settings: &crate::settings::Settings,
    ) -> io::Result<()> {
        self.append_shapes(mesh, &self.vehicle_shapes(t, settings)?)
    }
    // Fixtures are already in the collision mesh before the movable scene
    // is built. Assign joints to their existing vertices without duplicating them.
    pub(crate) fn bind_fixture(
        &self,
        mesh: &mut Mesh,
        shape: &Shape,
        sequence: &str,
        base: usize,
    ) -> io::Result<deploy::Track> {
        let start = mesh
            .shape_starts
            .iter()
            .find_map(|(&i, (pos, file))| {
                (*pos == shape.position && file == &shape.file).then_some(i)
            })
            .ok_or_else(|| invalid("missing animated fixture"))?;
        let data = self.asset(&format!("shapes/{}", shape.file))?;
        let model =
            Model::decode_mesh(data, false, None, Variant::Deployment(sequence.as_bytes()))?;
        let mut clip = model
            .deployment
            .ok_or_else(|| invalid("missing fixture animation"))?;
        let groups = clip.rigid_groups(&model.nodes);
        let mut joints = BTreeMap::new();
        let vertices = mesh
            .vertices
            .get_mut(start..start + model.vertices.len())
            .ok_or_else(|| invalid("incomplete fixture geometry"))?;
        for (dst, v) in vertices.iter_mut().zip(&model.vertices) {
            let index = joints.len();
            dst[7] = (2 + base + *joints.entry(groups[v.node]).or_insert(index)) as f32;
        }
        clip.bind(shape, &model.nodes, &joints, base)
    }
    pub(crate) fn append_deployments(
        &self,
        mesh: &mut Mesh,
        shapes: &[Shape],
    ) -> io::Result<Vec<deploy::Track>> {
        self.append_variant(mesh, shapes, Variant::Deployment(b"Deploy"))
    }
    pub(crate) fn vehicle_shapes(
        &self,
        t: &crate::Terrain,
        settings: &crate::settings::Settings,
    ) -> io::Result<Vec<Shape>> {
        t.vehicles
            .iter()
            .map(|spawn| {
                let s = &spawn.transform;
                let model = settings
                    .vehicles
                    .get(&s.file)
                    .filter(|m| m.class == spawn.class)
                    .ok_or_else(|| invalid(&format!("unknown vehicle {}", s.file)))?;
                Ok(Shape {
                    file: model.file.clone(),
                    ..*s
                })
            })
            .collect()
    }
}

impl Shape {
    pub fn is_stackable(&self) -> bool {
        self.file.starts_with("stackable") && self.file.ends_with(".dts")
    }
    pub(super) fn parse(text: &str, inv: &Inventory) -> io::Result<(Vec<Self>, Vec<Self>)> {
        let mut powered = Vec::new();
        let mut default_station = None;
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
                let device = pad
                    && ["GeneratorLarge", "StationInventory"]
                        .iter()
                        .any(|n| field("dataBlock").is_ok_and(|x| x.eq_ignore_ascii_case(n)));
                if pad && !device && !field("dataBlock")?.eq_ignore_ascii_case("StationVehiclePad")
                {
                    continue;
                }
                let output = if device { &mut powered } else { &mut result };
                let mut add = |file: &str, pos: &str, rot: &str, scale: V| -> io::Result<()> {
                    output.push(Self {
                        file: file.to_ascii_lowercase(),
                        position: crate::interior::vector(field(pos)?)?,
                        scale,
                        rotation: mission_rotation(field(rot)?)?,
                    });
                    Ok(())
                };
                let file = if device {
                    field("dataBlock")?
                } else if pad {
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
                if !pad || device {
                    continue;
                }
                if ["stationRot", "stationPos"]
                    .iter()
                    .all(|k| field(k).is_ok_and(|v| !v.is_empty()))
                {
                    add(
                        "vehicle_pad_station.dts",
                        "stationPos",
                        "stationRot",
                        [1.; 3],
                    )?;
                } else {
                    // StationVehiclePad::createStationVehicle falls back to
                    // getSlotTransform(0) when either override is missing.
                    let mount = match default_station {
                        Some(m) => m,
                        None => {
                            let bytes = inv.asset("shapes/vehicle_pad.dts")?;
                            let m =
                                armour::attachment(bytes, &Model::read(bytes)?.nodes, "Mount0")?;
                            default_station = Some(m);
                            m
                        }
                    };
                    let pad = result
                        .last()
                        .ok_or_else(|| invalid("missing vehicle pad"))?;
                    let world = armour::compose(
                        Node {
                            q: pad.rotation,
                            offset: pad.position,
                            ..mount
                        },
                        Node {
                            offset: std::array::from_fn(|i| mount.offset[i] * pad.scale[i]),
                            ..mount
                        },
                    )?;
                    result.push(Self {
                        file: "vehicle_pad_station.dts".into(),
                        position: world.offset,
                        rotation: world.q,
                        scale: [1.; 3],
                    });
                }
            }
        }
        Ok((result, powered))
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

// Both explosion billboards have one 28-frame sequence.
pub(crate) fn explosion_clip_duration(bytes: &[u8]) -> io::Result<f32> {
    let mut src = Stream(bytes);
    match src.u32()? & 255 {
        22 => {
            let words = src.u32()?;
            src.skip(2 + words)?;
            if src.u32()? != 1 {
                return Err(invalid("expected one mortar explosion sequence"));
            }
            src.skip(2)?; // name and flags
        }
        18 => {
            // Legacy disc_explosion.dts has no packed stream offsets.
            // Validate its sequence count and name at byte 5196.
            src.take(5196 - 4)?;
            if src.u32()? != 1 || src.u32()? != 17 {
                return Err(invalid("unexpected disc explosion sequence"));
            }
        }
        _ => return Err(invalid("unsupported explosion version")),
    }
    if src.u32()? != 28 {
        return Err(invalid("unexpected mortar explosion frame count"));
    }
    let [duration] = src.floats()?;
    if !(0.01..=10.).contains(&duration) {
        return Err(invalid("invalid mortar explosion duration"));
    }
    Ok(duration)
}

// Sequences precede the versioned material list. Verify the candidate against
// its exact end offset, including flags, auxiliary maps and reflection fields.
fn materials(tail: &[u8], version: usize) -> io::Result<(Vec<String>, Vec<bool>)> {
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
            if version == 24 && !name.is_empty() && !name.contains(['\\', '/']) {
                names.push(format!("skins/{}", name.to_ascii_lowercase()));
                continue;
            }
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
            // DTS stores a parallel array of material flags before the map
            // indices. Only ordinary translucent materials use alpha cutouts
            // in the static pass. Additive and subtractive effects are separate.
            const TRANSLUCENT: usize = 4;
            const ADDITIVE: usize = 8;
            const SUBTRACTIVE: usize = 16;
            let mut cutouts = Vec::with_capacity(n);
            for _ in 0..n {
                cutouts.push(r.u32()? & (TRANSLUCENT | ADDITIVE | SUBTRACTIVE) == TRANSLUCENT);
            }
            return Ok((names, cutouts));
        }
    }
    Err(invalid("missing DTS materials"))
}

#[derive(Clone, Copy)]
struct Node {
    name_index: usize,
    parent: usize,
    q: [f32; 4],
    offset: V,
}
#[derive(Clone, Copy)]
struct Vertex {
    stage: usize,
    loader_base: usize,
    position: V,
    normal: V,
    uv: [f32; 2],
    layer: usize,
    node: usize,
}
// Some rigid DTS meshes (including the TR2 goal panel) contain zero normals.
// DTS uses clockwise faces. Keep authored smoothing on the other vertices.
fn repair_normals(vertices: &mut [Vertex]) -> io::Result<()> {
    for face in vertices.as_chunks_mut::<3>().0 {
        if face.iter().any(|v| v.normal == [0.; 3]) {
            let [a, b, c] = face.map(|v| v.position);
            let edge = |p: V| std::array::from_fn(|i| p[i] - a[i]);
            let normal = unit(cross(edge(c), edge(b)))?;
            for v in face {
                if v.normal == [0.; 3] {
                    v.normal = normal;
                }
            }
        }
    }
    Ok(())
}
// Armour and opaque weapon surfaces use the PNG alpha as auxiliary data.
// Preserve colour even at zero alpha. Sprites still use premultiplied tiles.
fn opaque_skin(png: &[u8], pixels: &mut [u8]) -> io::Result<()> {
    extern "C" {
        fn decode_skin(bytes: *const u8, size: usize, rgba: *mut u8) -> i32;
    }
    // The native decoder checks dimensions and writes exactly one RGBA tile.
    if pixels.len() != 256 * 256 * 4
        || unsafe { decode_skin(png.as_ptr(), png.len(), pixels.as_mut_ptr()) } != 1
    {
        return Err(invalid("unsupported opaque skin"));
    }
    Ok(())
}

// Read the Activate sequence duration used by Station::onEndSequence.
pub(crate) fn station_duration(bytes: &[u8], sequence: &[u8]) -> io::Result<f32> {
    let mut src = Stream(bytes);
    if !matches!(src.u32()? & 255, 22 | 23) {
        return Err(invalid("unsupported station DTS"));
    }
    let total = src.u32()?;
    src.skip(2)?;
    let data = src.take(total * 4)?;
    let names = data
        .windows(10)
        .position(|s| {
            s.eq_ignore_ascii_case(b"detail128\0") || s == b"Detail_75\0" || s == b"Detail100\0"
        })
        .ok_or_else(|| invalid("station names"))?;
    let count = src.u32()?;
    if count > 32 {
        return Err(invalid("station sequence count"));
    }
    for _ in 0..count {
        let id = src.u32()?;
        src.skip(2)?;
        let [duration] = src.floats()?;
        if data[names..].split(|&x| x == 0).nth(id) == Some(sequence)
            && duration > 0.
            && duration.is_finite()
        {
            return Ok(duration);
        }
        src.skip(11)?;
        for _ in 0..8 {
            src.skip(1)?;
            let words = src.u32()?;
            src.skip(words)?;
        }
    }
    Err(invalid("missing station sequence"))
}

#[derive(Clone, Copy, PartialEq)]
enum Variant<'a> {
    Standard,
    Deployment(&'a [u8]),
    GeneratorWreck,
    Fixture,
    FixtureWreck,
    FixtureCollision,
    NexusHidden,
    InventoryStation,
    Sensor,
    DeployedTurret,
}

struct Model {
    nexus: Option<nexus::Clips>,
    deployment: Option<deploy::Clip>,
    sensor: Option<sensor::Clip>,
    station: Option<station::Track>,
    power: Option<power::Power>,
    loader: Vec<[f32; 8]>,
    animation: Option<launcher::Animation>,
    spin: Option<launcher::Spin>,
    disc: Option<launcher::Disc>,
    nodes: Vec<Node>,
    vertices: Vec<Vertex>,
    names: Vec<String>,
    cutouts: Vec<bool>,
}

impl Model {
    fn read(bytes: &[u8]) -> io::Result<Self> {
        Self::decode(bytes, false)
    }
    // Request node-local geometry when the renderer will apply bone transforms.
    fn decode(bytes: &[u8], local: bool) -> io::Result<Self> {
        Self::decode_mesh(bytes, local, None, Variant::Standard)
    }
    fn decode_mesh(
        bytes: &[u8],
        local: bool,
        weapon: Option<crate::combat::Weapon>,
        variant: Variant<'_>,
    ) -> io::Result<Self> {
        let wreck = variant == Variant::GeneratorWreck;
        let mut src = Stream(bytes);
        let version = src.u32()? & 255;
        if !matches!(version, 19 | 21..=24) {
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
        let strings = src.take((total - chars) * 4)?;
        let (names, cutouts) = materials(src.0, version)?;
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
        // Version 24 separates ground animation keys from node transforms.
        let ground = if version >= 24 { w.u32()? } else { 0 };
        let states = w.u32()?;
        let decal_states = w.u32()?;
        let triggers = w.u32()?;
        let details = w.u32()?;
        let meshes = w.u32()?;
        if states < objects || meshes > 4096 {
            return Err(invalid("bad DTS counts"));
        }
        w.skip(if version >= 23 { 16 } else { 17 })?; // skin/name counts, detail limits, bounds and guards
        let mut nodes = Vec::new();
        h.take(16)?;
        for i in 0..n {
            let name_index = w.u32()?;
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
                name_index,
                parent,
                q,
                offset: [0.; 3],
            });
        }
        w.skip(1)?;
        let mut parts = Vec::new();
        let mut counts = Vec::new();
        for _ in 0..objects {
            w.skip(1)?;
            counts.push(w.u32()?);
            let first = w.u32()?;
            let node = w.u32()?;
            w.skip(2)?;
            if first >= meshes {
                return Err(invalid("bad DTS mesh reference"));
            }
            parts.push((first, node));
        }
        let records = w.0;
        w.skip(11 + 5 * decals + 5 * ifls)?;
        for node in &mut nodes {
            node.offset = w.floats()?;
        }
        let recoil = if version == 23 && names == ["skins/weapon_repair"] {
            launcher::repair_keys(
                bytes,
                &nodes,
                Stream(Stream(w.0).take(12 * translations)?),
                Stream(Stream(h.0).take(8 * rotations)?),
                Stream(src.0),
            )?
        } else if weapon == Some(crate::combat::Weapon::Mortar) {
            launcher::mortar_recoil(
                bytes,
                &nodes,
                Stream(Stream(w.0).take(12 * translations)?),
                Stream(Stream(h.0).take(8 * rotations)?),
                Stream(src.0),
            )?
        } else {
            Vec::new()
        };
        let animation = if weapon == Some(crate::combat::Weapon::Grenade) {
            Some(launcher::Animation::read(
                bytes,
                &nodes,
                Stream(Stream(w.0).take(12 * translations)?),
                Stream(Stream(h.0).take(8 * rotations)?),
                Stream(src.0),
            )?)
        } else {
            None
        };
        let translation_keys = Stream(w.0).take(12 * translations)?;
        w.skip(3 * translations + 1 + usize::from(version >= 22))?;
        if version >= 24 {
            w.skip(ground * 3 + 1)?;
        }
        let power =
            if !wreck && version == 22 && names.first().is_some_and(|n| n == "skins/generator") {
                Some(power::Power::read(
                    strings,
                    &nodes,
                    &parts,
                    Stream(translation_keys),
                    Stream(Stream(h.0).take(8 * rotations)?),
                    Stream(Stream(w.0).take(states * 12)?),
                    Stream(src.0),
                )?)
            } else {
                None
            };
        let station = if variant == Variant::InventoryStation {
            Some(station::Track::read(
                strings,
                &nodes,
                &parts,
                Stream(Stream(h.0).take(8 * rotations)?),
                Stream(Stream(w.0).take(12 * states)?),
                Stream(src.0),
            )?)
        } else {
            None
        };
        let disc = if weapon == Some(crate::combat::Weapon::Disc) {
            let mut keys = Stream(w.0);
            keys.skip(objects * 3)?;
            Some(launcher::Disc::read(
                bytes,
                &nodes,
                &parts,
                Stream(Stream(h.0).take(8 * rotations)?),
                Stream(keys.take(12 * (states - objects))?),
                Stream(src.0),
            )?)
        } else {
            None
        };
        let mut damage = if power.is_some() || wreck {
            if version != 22 || objects > 32 || decals != 76 || meshes != damage::MESHES {
                return Err(invalid("unsupported generator details"));
            }
            let mut records = Stream(records);
            records.skip(1)?;
            let mut keys = Stream(w.0);
            keys.skip(states * 3 + 1)?;
            let (wreck_objects, stages) = damage::sequences(
                strings,
                Stream(src.0),
                Stream(w.0),
                objects,
                states,
                Stream(keys.take(decal_states * 4)?),
                wreck,
            )?;
            Some(damage::Damage {
                records,
                stages: stages.to_vec(),
                rigid: damage::RIGID_MESHES,
                meshes,
                wreck_objects,
                receivers: Default::default(),
            })
        } else {
            None
        };
        let (sensor, recoil) = if variant == Variant::DeployedTurret {
            let (clip, keys) = sensor::turret(
                strings,
                &nodes,
                Stream(Stream(h.0).take(8 * rotations)?),
                Stream(translation_keys),
                Stream(src.0),
            )?;
            (Some(clip), keys)
        } else if variant == Variant::Sensor {
            let (clip, keys) = sensor::read(
                strings,
                &nodes,
                &parts,
                Stream(Stream(h.0).take(8 * rotations)?),
                Stream(translation_keys),
                Stream(Stream(w.0).take(12 * states)?),
                Stream(src.0),
            )?;
            (Some(clip), keys)
        } else {
            (None, recoil)
        };
        let wreck_objects = damage.as_ref().map_or(0, |d| d.wreck_objects);
        let fixture_visibility = if matches!(
            variant,
            Variant::Fixture | Variant::FixtureWreck | Variant::InventoryStation
        ) {
            let mut keys = Stream(w.0);
            keys.skip(states * 3 + 1)?;
            if !(1..=64).contains(&decals) {
                return Err(invalid("unsupported fixture decal count"));
            }
            let mut stages = vec![None; decals];
            let mask = damage::fixture_visibility(
                strings,
                Stream(src.0),
                Stream(Stream(w.0).take(states * 12)?),
                nodes[0].name_index,
                objects,
                Stream(keys.take(decal_states * 4)?),
                &mut stages,
            )?;
            let mut records = Stream(records);
            records.skip(1)?;
            let mut first = Stream(records.0);
            first.skip(2)?;
            let rigid = first.u32()?;
            if rigid > meshes {
                return Err(invalid("invalid fixture rigid mesh count"));
            }
            damage = Some(damage::Damage {
                records,
                stages,
                rigid,
                meshes,
                wreck_objects: 0,
                receivers: Default::default(),
            });
            (variant == Variant::FixtureWreck).then_some(mask)
        } else {
            None
        };
        let nexus = if variant == Variant::NexusHidden {
            Some(nexus::Clips::read(
                strings,
                &nodes,
                &parts,
                Stream(Stream(w.0).take(states * 12)?),
                Stream(src.0),
            )?)
        } else {
            None
        };
        let mut visible = BTreeMap::new();
        for (i, (first, node)) in parts.iter().copied().enumerate() {
            let initial = w.floats::<1>()?[0] > 0.;
            let shown = if let Some((mask, visible)) = fixture_visibility {
                if mask & (1 << i) == 0 {
                    initial
                } else {
                    visible & (1 << i) != 0
                }
            } else if nexus.is_some() {
                !initial
            } else if wreck {
                wreck_objects & (1 << i) != 0
            } else {
                initial || disc.as_ref().is_some_and(|d| d.joint == node)
            };
            if shown
                || sensor.as_ref().is_some_and(|s| s.visible & (1 << i) != 0)
                || station
                    .as_ref()
                    .is_some_and(|s| s.groups.get(node).is_some_and(|&g| g >= 4))
                || power
                    .as_ref()
                    .is_some_and(|p| p.channels.get(node).is_some_and(|&c| c < 0))
            {
                visible.insert(first, node);
            }
            w.skip(2)?;
        }
        if let Some(anim) = &animation {
            if states - objects != anim.frame_count() - 1 {
                return Err(invalid("launcher object state count"));
            }
            let mut keys = Stream(w.0);
            for frame in 1..anim.frame_count() {
                if keys.floats::<1>()? != [1.] || keys.u32()? != frame || keys.u32()? != 0 {
                    return Err(invalid("invalid loader frame channel"));
                }
            }
        }
        w.skip(3 * (states - objects) + decal_states + triggers * 3 + 3)?;
        let collision = variant == Variant::FixtureCollision;
        if collision {
            // Fixtures and stackable props end their single subshape with negative
            // collision details. Empty slots are null meshes.
            visible.clear();
            for _ in 0..details {
                w.skip(1)?;
                let subshape = w.u32()?;
                let slot = w.u32()?;
                let [size] = w.floats()?;
                w.skip(3)?;
                if subshape == 0 && size < 0. {
                    for (&(start, node), count) in parts.iter().zip(&counts) {
                        if slot < *count {
                            visible.insert(start + slot, node);
                        }
                    }
                }
            }
        } else {
            w.skip(details * 7)?;
        }
        w.skip(1)?;
        let h_keys = h.take(8 * rotations)?;
        h.take(if version >= 22 { 12 } else { 10 })?;
        if version >= 24 {
            h.take(ground * 8 + 2)?;
        }
        let mut model = Self {
            nexus,
            deployment: if let Variant::Deployment(sequence) = variant {
                Some(deploy::Clip::read(
                    sequence,
                    strings,
                    &nodes,
                    Stream(h_keys),
                    Stream(translation_keys),
                    Stream(src.0),
                )?)
            } else {
                None
            },
            sensor,
            station,
            power,
            spin: if weapon == Some(crate::combat::Weapon::Chain) {
                Some(launcher::Spin::read(
                    bytes,
                    &nodes,
                    Stream(h_keys),
                    Stream(src.0),
                )?)
            } else {
                None
            },
            disc,
            loader: recoil,
            animation,
            nodes: Vec::new(),
            vertices: Vec::new(),
            names,
            cutouts,
        };
        let rigid_meshes = damage.as_ref().map_or(meshes, |d| d.rigid);
        for i in 0..rigid_meshes {
            if damage.is_none() && visible.is_empty() {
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
            let mut loader_stride = 0;
            if let Some(anim) = &model.animation {
                if anim.group(node) == 3 {
                    model.loader = anim.loader(&nodes, node, positions, normals, nt)?;
                    loader_stride = anim.frame_count();
                }
            }
            for draw in active {
                let start = ranges.u16()?;
                let count = ranges.u16()?;
                let flag = flags.u32()?;
                if !draw {
                    continue;
                }
                let layer = flag & 0x0fff_ffff;
                if !collision {
                    item(&model.names, layer)?;
                }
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
                        let uv = if collision {
                            [0.; 2]
                        } else {
                            Stream(item(uv.as_chunks::<8>().0, k)?).floats()?
                        };
                        let local_position = position;
                        let mut parent = if local { u32::MAX as usize } else { node };
                        while parent != u32::MAX as usize {
                            let transform = item(&nodes, parent)?;
                            let p = rotate(transform.q, position);
                            position = std::array::from_fn(|a| p[a] + transform.offset[a]);
                            normal = rotate(transform.q, normal);
                            parent = transform.parent;
                        }
                        if loader_stride > 0 && k >= nt {
                            return Err(invalid("bad loader index"));
                        }
                        let vertex = Vertex {
                            stage: 0,
                            loader_base: k * loader_stride,
                            position,
                            normal,
                            uv,
                            layer,
                            node,
                        };
                        if let Some(d) = &mut damage {
                            d.receivers.record(i, k, local_position, vertex);
                        }
                        model.vertices.push(vertex);
                    }
                }
            }
        }
        if let Some(d) = damage {
            d.append(&mut model, &parts, &mut w, &mut h)?;
        }
        if model.vertices.is_empty() || !visible.is_empty() {
            return Err(invalid("missing DTS geometry"));
        }
        model.nodes = nodes;
        Ok(model)
    }
}

impl Inventory {
    pub fn append_shapes<'a>(
        &self,
        mesh: &mut Mesh,
        shapes: impl IntoIterator<Item = &'a Shape>,
    ) -> io::Result<()> {
        self.append_variant(mesh, shapes, Variant::Standard)
            .map(drop)
    }
    pub(crate) fn append_fixture<T>(
        &self,
        mesh: &mut Mesh,
        shape: &Shape,
        joint: usize,
        bind: impl FnOnce(&mut Mesh) -> io::Result<T>,
    ) -> io::Result<T> {
        let marks = mesh.generator_marks.len();
        self.append_variant(mesh, [shape], Variant::Fixture)?;
        let result = bind(mesh)?;
        // A decal follows the joint of the surface it was projected onto.
        for v in &mut mesh.generator_marks[marks..] {
            v[7] = item(&mesh.vertices, v[7] as usize)?[7];
        }
        self.append_fixture_wreck(mesh, shape, joint)?;
        Ok(result)
    }
    fn append_fixture_wreck(&self, mesh: &mut Mesh, shape: &Shape, joint: usize) -> io::Result<()> {
        let first = mesh.vertices.len();
        let marks = mesh.generator_marks.len();
        self.append_variant(mesh, [shape], Variant::FixtureWreck)?;
        // Reuse an intact joint as the visibility switch. The hulk is authored
        // in the rest pose, so it needs no additional transform slots.
        for v in mesh.vertices[first..]
            .iter_mut()
            .chain(&mut mesh.generator_marks[marks..])
        {
            v[7] = (2 + joint) as f32 + 0.5;
        }
        Ok(())
    }
    pub(crate) fn append_station_wrecks(
        &self,
        mesh: &mut Mesh,
        stations: &[Shape],
        file: &str,
    ) -> io::Result<()> {
        let mut shapes = stations.to_vec();
        for s in &mut shapes {
            s.file = file.into();
        }
        let first = mesh.vertices.len();
        self.append_variant(mesh, &shapes, Variant::FixtureWreck)?;
        if shapes.is_empty() {
            return Ok(());
        }
        let count = (mesh.vertices.len() - first) / shapes.len();
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "empty station wreck",
            ));
        }
        for (index, vertices) in mesh.vertices[first..].chunks_exact_mut(count).enumerate() {
            for v in vertices {
                v[7] = -((((index + 1) << 11) | 1) as f32);
            }
        }
        Ok(())
    }
    pub(crate) fn append_flag(&self, mesh: &mut Mesh, shape: &Shape, skin: &str) -> io::Result<()> {
        self.append_skinned(mesh, [shape], Variant::Standard, Some(skin))
            .map(drop)
    }
    fn append_variant<'a>(
        &self,
        mesh: &mut Mesh,
        shapes: impl IntoIterator<Item = &'a Shape>,
        variant: Variant<'_>,
    ) -> io::Result<Vec<deploy::Track>> {
        self.append_skinned(mesh, shapes, variant, None)
    }
    fn append_skinned<'a>(
        &self,
        mesh: &mut Mesh,
        shapes: impl IntoIterator<Item = &'a Shape>,
        variant: Variant<'_>,
        skin: Option<&str>,
    ) -> io::Result<Vec<deploy::Track>> {
        let mut tracks = Vec::new();
        let mut next = 0;
        let mut models = BTreeMap::new();
        let first = mesh.names.len();
        let mut fixture_skins = std::collections::BTreeSet::new();
        for (instance, shape) in shapes.into_iter().enumerate() {
            let path = format!("shapes/{}", shape.file);
            if !models.contains_key(&path) {
                let data = self
                    .resources
                    .get(&path)
                    .ok_or_else(|| invalid(&format!("missing {path}")))?;
                let mut model = Model::decode_mesh(data, false, None, variant)
                    .map_err(|e| invalid(&format!("{path}: {e}")))?;
                if let Some(skin) = skin {
                    for name in &mut model.names {
                        if let Some(suffix) = name.strip_prefix("skins/base.") {
                            *name = format!("skins/{skin}.{suffix}");
                        }
                    }
                }
                repair_normals(&mut model.vertices)?;
                models.insert(path.clone(), model);
            }
            let model = &models[&path];
            mesh.shape_starts
                .insert(mesh.vertices.len(), (shape.position, shape.file.clone()));
            if mesh.vertices.len() + model.vertices.len() > 3_000_000 {
                return Err(invalid("scene geometry limit"));
            }
            let base = model
                .power
                .as_ref()
                .map(|p| p.append(mesh, shape))
                .transpose()?
                .unwrap_or(0);
            if instance == 0 && model.station.is_some() {
                mesh.station_track = model.station.clone();
            }
            let mut joints = BTreeMap::new();
            let mut receivers = BTreeMap::new();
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
                if v.stage == 0 && matches!(variant, Variant::Fixture | Variant::FixtureWreck) {
                    fixture_skins.insert(layer);
                }
                let group = match &model.station {
                    Some(track) => *item(&track.groups, v.node)?,
                    None => 0,
                };
                if group >= 4 {
                    if instance == 0 {
                        let [x, y, z] = v.position;
                        mesh.station_track.as_mut().unwrap().overlay.push([
                            x,
                            y,
                            z,
                            layer as f32,
                            v.uv[0],
                            v.uv[1],
                            group as f32,
                        ]);
                    }
                    continue;
                }
                let [x, y, z] = rotate(
                    shape.rotation,
                    std::array::from_fn(|i| v.position[i] * shape.scale[i]),
                );
                let n = rotate(
                    shape.rotation,
                    unit(std::array::from_fn(|i| v.normal[i] / shape.scale[i]))?,
                );

                let [a, b, c] = shape.position;
                let channel = if let Some(power) = &model.power {
                    *item(&power.channels, v.node)?
                } else {
                    0
                };
                if variant == Variant::Fixture && v.stage == 0 {
                    receivers.entry(v.node).or_insert(mesh.vertices.len());
                }
                let dest = if v.stage != 0 {
                    &mut mesh.generator_marks
                } else if channel < 0 {
                    &mut mesh.power_lights
                } else {
                    &mut mesh.vertices
                };
                dest.push([
                    a + x,
                    b + y,
                    c + z,
                    layer as f32,
                    v.uv[0],
                    v.uv[1],
                    0.,
                    if variant == Variant::Fixture && v.stage != 0 {
                        *receivers
                            .get(&v.node)
                            .ok_or_else(|| invalid("missing fixture receiver"))?
                            as f32
                    } else if variant == Variant::FixtureWreck && v.stage != 0 {
                        -((((instance + 1) << 11) | 1) as f32)
                    } else if model.deployment.is_some() {
                        let index = joints.len();
                        (2 + next + *joints.entry(v.node).or_insert(index)) as f32
                    } else if model.station.is_some() {
                        // Negative material.w packs the one-based station ID,
                        // three part bits and eight reserved bits.
                        -((((instance + 1) << 11) | ((group as usize) << 8)) as f32)
                    } else if channel != 0 {
                        let key = base + (channel.unsigned_abs() as usize - 1) * power::FRAMES;
                        (key + 1) as f32 * channel.signum() as f32
                    } else if variant == Variant::Standard
                        && model.power.is_none()
                        && model.cutouts[v.layer]
                    {
                        1.
                    } else {
                        0.
                    },
                    n[0],
                    n[1],
                    n[2],
                    v.stage as f32 / 16.,
                ]);
            }
            if let Some(clip) = &model.deployment {
                let track = clip.bind(shape, &model.nodes, &joints, next)?;
                next = track.end();
                tracks.push(track);
            }
        }
        if mesh.names.len() > 256 {
            return Err(invalid("scene texture limit"));
        }
        for (layer, name) in mesh.names.iter().enumerate().skip(first) {
            let start = mesh.tiles.len();
            mesh.tiles.resize(start + 256 * 256 * 4, 0);
            let path = format!("textures/{name}.png");
            // A static image may name an image file list instead of a PNG.
            // Use its initial frame until the sequence is animated.
            let path = if !self.resources.contains_key(&path) {
                if let Some(list) = self.resources.get(&format!("textures/{name}.ifl")) {
                    let first = std::str::from_utf8(list)
                        .map_err(|_| invalid("invalid image list"))?
                        .split_whitespace()
                        .next()
                        .ok_or_else(|| invalid("empty image list"))?;
                    let (folder, _) = path.rsplit_once('/').unwrap();
                    format!("{folder}/{}", first.to_ascii_lowercase())
                } else {
                    path
                }
            } else {
                path
            };
            // The team flag artwork is in RGB even when alpha is zero.
            if skin.is_some() && name.ends_with(".flag") {
                mesh.tiles[start..].copy_from_slice(&hunters::cloth(self.asset(&path)?)?);
                continue;
            }
            // Fixed equipment skins store material data in alpha. Keep their
            // original RGB, but retain transparency for projected damage.
            if !(name == "skins/station_inventory" || fixture_skins.contains(&layer))
                || opaque_skin(self.asset(&path)?, &mut mesh.tiles[start..]).is_err()
            {
                self.decode_texture(&path, &mut mesh.tiles[start..])?;
            }
        }
        Ok(tracks)
    }
}

// Sequential vertex ranges share one texture array. Layers 0..36 are
// reserved for the spinfusor and the effect sprites in terrain.metal.
pub struct Arsenal {
    pub loader: Vec<[f32; 8]>,
    pub(crate) animation: launcher::Tracks,
    pub mesh: Mesh,
    pub starts: [usize; 5],
    mounts: [Node; 4],
    repair_mount: Option<(Node, V)>,
    plasma_mount: Option<(usize, Node, V)>,
    blaster_mount: Option<(usize, Node, V)>,
    rifle_mount: Option<(usize, Node, V)>,
    elf_mount: Option<(usize, Node, V)>,
    lance_mount: Option<(usize, Node, V)>,
    target_mount: Option<(usize, Node, V)>,
    missile_mount: Option<(usize, Node, V)>,
    muzzles: [V; 4],
}

impl Inventory {
    pub(crate) fn debris_model(
        &self,
        file: &str,
    ) -> io::Result<(Mesh, Vec<std::ops::Range<usize>>)> {
        let model = Model::read(self.asset(&format!("shapes/{}", file.to_ascii_lowercase()))?)?;
        let mut mesh = Mesh {
            names: model.names,
            ..Default::default()
        };
        let mut pieces = Vec::new();
        // Each rigid object is an independent fragment, rotating around its own centre.
        for group in model.vertices.chunk_by(|a, b| a.node == b.node) {
            let start = mesh.vertices.len();
            let center: V = std::array::from_fn(|i| {
                let (lo, hi) = group
                    .iter()
                    .map(|v| v.position[i])
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), x| {
                        (a.min(x), b.max(x))
                    });
                (lo + hi) * 0.5
            });
            for v in group {
                let [x, y, z] = std::array::from_fn(|i| v.position[i] - center[i]);
                let [a, b, c] = v.normal;
                mesh.vertices.push([
                    x,
                    y,
                    z,
                    v.layer as f32,
                    v.uv[0],
                    v.uv[1],
                    0.,
                    pieces.len() as f32,
                    a,
                    b,
                    c,
                    0.,
                ]);
            }
            pieces.push(start..mesh.vertices.len());
        }
        if pieces.is_empty() || pieces.len() > 32 {
            return Err(invalid("unsupported debris count"));
        }
        for name in &mesh.names {
            let start = mesh.tiles.len();
            mesh.tiles.resize(start + 256 * 256 * 4, 0);
            let path = format!("textures/{name}.png");
            let tile = &mut mesh.tiles[start..];
            // The generator material is RGB. Other skins use auxiliary alpha.
            if opaque_skin(self.asset(&path)?, tile).is_err() {
                self.decode_texture(&path, tile)?;
            }
        }
        Ok((mesh, pieces))
    }

    pub(crate) fn casing_model(&self, file: &str, weapon: &str) -> io::Result<(Mesh, f32, V)> {
        let shape = Shape {
            file: file.to_ascii_lowercase(),
            position: [0.; 3],
            scale: [1.; 3],
            rotation: [0., 0., 0., 1.],
        };
        let mut mesh = Mesh::default();
        self.append_shapes(&mut mesh, [&shape])?;
        if mesh.vertices.is_empty() || mesh.names.len() != 1 {
            return Err(invalid("unsupported casing mesh"));
        }
        // The long axis is Y. Rotate around the bounding centre, with the
        // larger transverse half extent supporting a casing lying on its side.
        let mut radius = 0_f32;
        for i in 0..3 {
            let (lo, hi) = mesh
                .vertices
                .iter()
                .map(|v| v[i])
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), x| {
                    (lo.min(x), hi.max(x))
                });
            for v in &mut mesh.vertices {
                v[i] -= (hi + lo) * 0.5;
            }
            if i != 1 {
                radius = radius.max((hi - lo) * 0.5);
            }
        }
        let bytes = self.asset(&format!("shapes/{}", weapon.to_ascii_lowercase()))?;
        let gun = Model::read(bytes)?;
        let muzzle = armour::attachment(bytes, &gun.nodes, "Muzzlepoint")?.offset;
        Ok((mesh, radius, muzzle))
    }
    pub fn arsenal(&self) -> io::Result<Arsenal> {
        let mut mesh = Mesh::default();
        mesh.names.push("weapon_disc".into());
        let lights =
            launcher::Lights::read(self.asset("textures/skins/dcase00.ifl")?, &mut mesh.names)?;
        let mut disc = None;
        mesh.names.extend((0..28).map(|i| format!("disc{i:02}")));
        mesh.names.push("discshield2".into());
        mesh.names.push("disc_muzzle".into());
        let mut starts = [0; 5];
        let mut mounts = Vec::new();
        let mut launcher_animation = None;
        let mut spin = None;
        let mut loader = Vec::new();
        let mut muzzles = [[0.; 3]; 4];
        for (slot, name) in [
            "weapon_disc",
            "weapon_chaingun",
            "weapon_grenade_launcher",
            "weapon_mortar",
        ]
        .iter()
        .enumerate()
        {
            let bytes = self.asset(&format!("shapes/{name}.dts"))?;
            let model = Model::decode_mesh(
                bytes,
                false,
                match slot {
                    0 => Some(crate::combat::Weapon::Disc),
                    1 => Some(crate::combat::Weapon::Chain),
                    2 => Some(crate::combat::Weapon::Grenade),
                    3 => Some(crate::combat::Weapon::Mortar),
                    _ => None,
                },
                Variant::Standard,
            )?;
            mounts.push(armour::attachment(bytes, &model.nodes, "Mountpoint")?);
            muzzles[slot] = armour::attachment(bytes, &model.nodes, "Muzzlepoint")?.offset;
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
                    model
                        .animation
                        .as_ref()
                        .map(|a| a.group(v.node))
                        .or_else(|| model.spin.as_ref().map(|a| a.groups[v.node]))
                        .or_else(|| model.disc.as_ref().map(|d| usize::from(d.joint == v.node)))
                        .unwrap_or(0) as f32,
                    nx,
                    ny,
                    nz,
                    if slot == crate::combat::Weapon::Mortar as usize {
                        (loader.len() + v.node * 34) as f32
                    } else {
                        v.loader_base as f32
                    },
                ]);
            }
            starts[slot + 1] = mesh.vertices.len();
            if model.disc.is_some() {
                disc = model.disc;
            }
            if model.spin.is_some() {
                spin = model.spin;
            }
            if model.animation.is_some() {
                launcher_animation = model.animation;
                loader = model.loader;
            } else if slot == crate::combat::Weapon::Mortar as usize {
                if loader.is_empty() {
                    return Err(invalid("missing grenade loader"));
                }
                loader.extend(model.loader);
            }
        }
        // The chaingun's front flash is hidden in the default model pose.
        // Append it after the rigid weapon materials to preserve their indices.
        mesh.names.push("chg_fmzl".into());
        mesh.names.extend((0..28).map(|i| format!("mort{i:03}")));
        for name in &mesh.names {
            let start = mesh.tiles.len();
            mesh.tiles.resize(start + 256 * 256 * 4, 0);
            let path = format!("textures/skins/{name}.png");
            let tile = &mut mesh.tiles[start..];
            if name.starts_with("weapon_") {
                opaque_skin(self.asset(&path)?, tile)?;
            } else {
                self.decode_texture(&path, tile)?;
            }
        }
        if loader.is_empty() {
            return Err(invalid("missing launcher loader"));
        }
        Ok(Arsenal {
            loader,
            animation: launcher::Tracks {
                lights,
                disc: disc.ok_or_else(|| invalid("missing disc animation"))?,
                grenade: launcher_animation.ok_or_else(|| invalid("missing launcher animation"))?,
                chain: spin.ok_or_else(|| invalid("missing chaingun animation"))?,
            },
            mesh,
            starts,
            muzzles,
            repair_mount: None,
            plasma_mount: None,
            blaster_mount: None,
            rifle_mount: None,
            elf_mount: None,
            lance_mount: None,
            target_mount: None,
            missile_mount: None,
            mounts: mounts.try_into().map_err(|_| invalid("weapon count"))?,
        })
    }
    pub fn asset(&self, path: &str) -> io::Result<&[u8]> {
        self.resources
            .get(path)
            .map(Vec::as_slice)
            .ok_or_else(|| invalid(&format!("missing {path}")))
    }
}

impl Inventory {
    /// Append the repair tool after the four firing weapons and their effect layers.
    pub fn append_repair(
        &self,
        arsenal: &mut Arsenal,
        settings: &crate::settings::Settings,
    ) -> io::Result<[f32; 8]> {
        let mesh = &mut arsenal.mesh;
        let r = settings
            .repair
            .as_ref()
            .ok_or_else(|| invalid("missing repair pack"))?;
        let bytes = self.asset(&format!("shapes/{}", r.file))?;
        let model = Model::read(bytes)?;
        let grip = armour::attachment(bytes, &model.nodes, "Mountpoint")?;
        let muzzle = armour::attachment(bytes, &model.nodes, "Muzzlepoint")?.offset;
        arsenal.repair_mount = Some((grip, muzzle));
        if mesh.names.len() != 69
            || model.names.len() != 1
            || model.loader.len() != model.nodes.len() * 34
            || model.loader.is_empty()
        {
            return Err(invalid("unexpected repair materials"));
        }
        let base = arsenal.loader.len();
        arsenal.loader.extend(model.loader);
        for v in model.vertices {
            let [x, y, z] = v.position;
            let [a, b, c] = v.normal;
            mesh.vertices.push([
                x,
                y,
                z,
                69.,
                v.uv[0],
                v.uv[1],
                0.,
                0.,
                a,
                b,
                c,
                (base + 34 * v.node) as f32,
            ]);
        }
        for name in [&model.names[0], &r.textures[0], &r.textures[1]] {
            let start = mesh.tiles.len();
            mesh.names.push(name.clone());
            mesh.tiles.resize(start + 256 * 256 * 4, 0);
            let path = format!("textures/{name}.png");
            if name.starts_with("skins/") {
                opaque_skin(self.asset(&path)?, &mut mesh.tiles[start..])?;
            } else {
                self.decode_texture(&path, &mut mesh.tiles[start..])?;
            }
        }
        let [x, y, z] = muzzle;
        let [width, count, repeat, freq] = r.beam;
        Ok([x, y, z, r.range, width, count, repeat, freq])
    }
    // Preserve the existing repair tool slot and the effect layers used by Metal.
    pub fn append_plasma(
        &self,
        arsenal: &mut Arsenal,
        settings: &crate::settings::Settings,
    ) -> io::Result<usize> {
        let mesh = &mut arsenal.mesh;
        if mesh.names.len() != 72 || arsenal.repair_mount.is_none() {
            return Err(invalid("expected repair layers before plasma"));
        }
        let bytes = self.asset(&format!("shapes/{}", settings.plasma_shape))?;
        let model = Model::read(bytes)?;
        let grip = armour::attachment(bytes, &model.nodes, "Mountpoint")?;
        let muzzle = armour::attachment(bytes, &model.nodes, "Muzzlepoint")?.offset;
        let start = mesh.vertices.len();
        let mut layer = |name: &str, opaque: bool| -> io::Result<usize> {
            let path = format!("textures/skins/{name}.png");
            let i = mesh.names.len();
            mesh.names.push(name.into());
            let offset = mesh.tiles.len();
            mesh.tiles.resize(offset + 256 * 256 * 4, 0);
            let tile = &mut mesh.tiles[offset..];
            if opaque {
                opaque_skin(self.asset(&path)?, tile)?;
            } else {
                self.decode_texture(&path, tile)?;
            }
            Ok(i)
        };
        // The projectile and explosion shapes use camera-facing image file lists.
        for (list, count) in [("plasma", 10), ("orange1", 6)] {
            let frames = std::str::from_utf8(self.asset(&format!("textures/skins/{list}.ifl"))?)
                .map_err(|_| invalid("invalid plasma frame list"))?;
            if frames.lines().count() != count {
                return Err(invalid("unexpected plasma frame count"));
            }
            for row in frames.lines() {
                let file = row
                    .split_whitespace()
                    .next()
                    .ok_or_else(|| invalid("missing plasma frame"))?
                    .to_ascii_lowercase();
                layer(
                    file.strip_suffix(".png")
                        .ok_or_else(|| invalid("invalid plasma frame"))?,
                    false,
                )?;
            }
        }
        let skins = [
            layer("weapon_plasma1", true)?,
            layer("weapon_plasma2", true)?,
            layer("plsam00", true)?,
        ];
        for v in model.vertices {
            let texture = match model.names.get(v.layer).map(String::as_str) {
                Some("skins/weapon_plasma1") => skins[0],
                Some("skins/weapon_plasma2") => skins[1],
                Some("skins/plsam00") => skins[2],
                // The separate flash and exhaust surfaces require their own blend pass.
                Some("skins/plasma_exhaust" | "skins/missile_flash" | "skins/plsrec") => continue,
                _ => {
                    return Err(invalid(&format!(
                        "unknown plasma material {:?}",
                        model.names.get(v.layer)
                    )))
                }
            };
            let [x, y, z] = v.position;
            let [a, b, c] = v.normal;
            mesh.vertices.push([
                x,
                y,
                z,
                texture as f32,
                v.uv[0],
                v.uv[1],
                0.,
                0.,
                a,
                b,
                c,
                0.,
            ]);
        }
        if mesh.vertices.len() == start {
            return Err(invalid("empty plasma model"));
        }
        arsenal.plasma_mount = Some((start, grip, muzzle));
        Ok(start)
    }
    pub fn append_blaster(
        &self,
        arsenal: &mut Arsenal,
        settings: &crate::settings::Settings,
    ) -> io::Result<usize> {
        let mesh = &mut arsenal.mesh;
        if mesh.names.len() != 91 || arsenal.plasma_mount.is_none() {
            return Err(invalid("expected plasma layers before blaster"));
        }
        let bytes = self.asset(&format!("shapes/{}", settings.blaster_shape))?;
        let model = Model::read(bytes)?;
        let grip = armour::attachment(bytes, &model.nodes, "Mountpoint")?;
        let muzzle = armour::attachment(bytes, &model.nodes, "Muzzlepoint")?.offset;
        let start = mesh.vertices.len();
        let layer = mesh.names.len();
        for name in ["skins/weapon_energy", "special/blasterhit"] {
            let offset = mesh.tiles.len();
            mesh.tiles.resize(offset + 256 * 256 * 4, 0);
            let tile = &mut mesh.tiles[offset..];
            let path = format!("textures/{name}.png");
            if name.starts_with("skins/") {
                opaque_skin(self.asset(&path)?, tile)?
            } else {
                self.decode_texture(&path, tile)?
            }
            mesh.names.push(name.into());
        }
        for v in model.vertices {
            match model.names.get(v.layer).map(String::as_str) {
                Some("skins/weapon_energy") => {}
                Some("skins/energy_muzzle00" | "skins/energy_side_muzzle00") => continue,
                _ => return Err(invalid("unknown blaster material")),
            }
            let [x, y, z] = v.position;
            let [a, b, c] = v.normal;
            mesh.vertices
                .push([x, y, z, layer as f32, v.uv[0], v.uv[1], 0., 0., a, b, c, 0.]);
        }
        if mesh.vertices.len() == start {
            return Err(invalid("empty blaster geometry"));
        }
        arsenal.blaster_mount = Some((start, grip, muzzle));
        Ok(start)
    }
    pub fn append_rifle(
        &self,
        arsenal: &mut Arsenal,
        settings: &crate::settings::Settings,
    ) -> io::Result<usize> {
        if arsenal.blaster_mount.is_none() || arsenal.rifle_mount.is_some() {
            return Err(invalid("expected blaster before rifle"));
        }
        let mount =
            self.append_weapon_model(arsenal, &settings.rifle_shape, "skins/weapon_sniper")?;
        arsenal.rifle_mount = Some(mount);
        Ok(mount.0)
    }
    pub fn append_elf(
        &self,
        arsenal: &mut Arsenal,
        settings: &crate::settings::Settings,
    ) -> io::Result<usize> {
        if arsenal.rifle_mount.is_none() || arsenal.elf_mount.is_some() {
            return Err(invalid("expected rifle before ELF"));
        }
        let mount = self.append_weapon_model(arsenal, &settings.elf_shape, "skins/weapon_elf")?;
        arsenal.elf_mount = Some(mount);
        Ok(mount.0)
    }
    pub fn append_lance(
        &self,
        arsenal: &mut Arsenal,
        settings: &crate::settings::Settings,
    ) -> io::Result<usize> {
        if arsenal.elf_mount.is_none() || arsenal.lance_mount.is_some() {
            return Err(invalid("expected ELF before lance"));
        }
        let mount =
            self.append_weapon_model(arsenal, &settings.lance_shape, "skins/weapon_shocklance")?;
        arsenal.lance_mount = Some(mount);
        Ok(mount.0)
    }
    /// Pack the missile casing, powered missile and hand grenade in draw order.
    pub fn ordnance_models(
        &self,
        settings: &crate::settings::Settings,
    ) -> io::Result<(Mesh, [usize; 2], f32)> {
        let rules = settings
            .seeker
            .as_ref()
            .ok_or_else(|| invalid("missing seeker"))?;
        let mut mesh = Mesh::default();
        let mut split = [0; 2];
        let grenade = &settings
            .grenade
            .as_ref()
            .ok_or_else(|| invalid("missing grenade settings"))?
            .shape;
        for (i, name) in rules.models.iter().chain([grenade]).enumerate() {
            let model = Model::read(self.asset(&format!("shapes/{name}"))?)?;
            if model.vertices.is_empty() {
                return Err(invalid("empty ordnance geometry"));
            }
            if i > 0 {
                split[i - 1] = mesh.vertices.len();
            }
            for v in model.vertices {
                let skin = model
                    .names
                    .get(v.layer)
                    .ok_or_else(|| invalid("missing ordnance material"))?;
                let layer = if let Some(j) = mesh.names.iter().position(|n| n == skin) {
                    j
                } else {
                    let path = format!("textures/{skin}.png");
                    let offset = mesh.tiles.len();
                    mesh.tiles.resize(offset + 256 * 256 * 4, 0);
                    if opaque_skin(self.asset(&path)?, &mut mesh.tiles[offset..]).is_err() {
                        self.decode_texture(&path, &mut mesh.tiles[offset..])?
                    }
                    mesh.names.push(skin.clone());
                    mesh.names.len() - 1
                };
                let [x, y, z] = v.position;
                let [a, b, c] = v.normal;
                mesh.vertices
                    .push([x, y, z, layer as f32, v.uv[0], v.uv[1], 0., 0., a, b, c, 0.]);
            }
        }
        Ok((
            mesh,
            split,
            settings.tuning.guns[crate::combat::Weapon::Missile as usize].life - rules.flight.delay,
        ))
    }
    pub fn append_missile(
        &self,
        arsenal: &mut Arsenal,
        settings: &crate::settings::Settings,
    ) -> io::Result<usize> {
        if arsenal.lance_mount.is_none() || arsenal.missile_mount.is_some() {
            return Err(invalid("expected lance before missile launcher"));
        }
        let rules = settings
            .seeker
            .as_ref()
            .ok_or_else(|| invalid("missing seeker"))?;
        let mount = self.append_weapon_model(arsenal, &rules.shape, "skins/weapon_missile")?;
        arsenal.missile_mount = Some(mount);
        Ok(mount.0)
    }
    pub fn append_targeter(
        &self,
        arsenal: &mut Arsenal,
        settings: &crate::settings::Settings,
    ) -> io::Result<usize> {
        if arsenal.missile_mount.is_none() || arsenal.target_mount.is_some() {
            return Err(invalid("expected missile launcher before targeting laser"));
        }
        let mount =
            self.append_weapon_model(arsenal, &settings.target_shape, "skins/weapon_targeting")?;
        arsenal.target_mount = Some(mount);
        Ok(mount.0)
    }
    fn append_weapon_model(
        &self,
        arsenal: &mut Arsenal,
        shape: &str,
        skin: &str,
    ) -> io::Result<(usize, Node, V)> {
        let bytes = self.asset(&format!("shapes/{}", shape))?;
        let model = Model::read(bytes)?;
        let grip = armour::attachment(bytes, &model.nodes, "Mountpoint")?;
        let muzzle = armour::attachment(bytes, &model.nodes, "Muzzlepoint")?.offset;
        let mesh = &mut arsenal.mesh;
        let start = mesh.vertices.len();
        let layer = mesh.names.len();
        let offset = mesh.tiles.len();
        mesh.tiles.resize(offset + 256 * 256 * 4, 0);
        opaque_skin(
            self.asset(&format!("textures/{skin}.png"))?,
            &mut mesh.tiles[offset..],
        )?;
        mesh.names.push(skin.into());
        // The original material and PNG both have a space before the extension.
        let glow = "skins/weapon_shocklance_glow ";
        if model.names.iter().any(|n| n == glow) {
            let offset = mesh.tiles.len();
            mesh.tiles.resize(offset + 256 * 256 * 4, 0);
            self.decode_texture(&format!("textures/{glow}.png"), &mut mesh.tiles[offset..])?;
            mesh.names.push(glow.into());
        }
        for v in model.vertices {
            let layer = match model.names.get(v.layer).map(String::as_str) {
                Some(name) if name == skin => layer,
                Some(name) if name == glow => layer + 1,
                Some("skins/greenlight" | "skins/lite_red") => continue,
                other => return Err(invalid(&format!("unknown weapon material {other:?}"))),
            };
            let [x, y, z] = v.position;
            let [a, b, c] = v.normal;
            mesh.vertices
                .push([x, y, z, layer as f32, v.uv[0], v.uv[1], 0., 0., a, b, c, 0.]);
        }
        if mesh.vertices.len() == start {
            return Err(invalid("empty weapon geometry"));
        }
        Ok((start, grip, muzzle))
    }
    pub fn append_stations(
        &self,
        mesh: &mut Mesh,
        t: &crate::Terrain,
        settings: &crate::settings::Settings,
    ) -> io::Result<()> {
        let config = settings
            .station
            .as_ref()
            .ok_or_else(|| invalid("missing inventory station"))?;
        let file = &config.file;
        let mut stations = t.stations.clone();
        if stations.len() > 8191 {
            return Err(invalid("station index limit"));
        }
        for s in &mut stations {
            if s.scale != [1.; 3] {
                return Err(invalid("unsupported station scale"));
            }
            s.file.clone_from(file);
        }
        let start = mesh.vertices.len();
        self.append_variant(mesh, &stations, Variant::InventoryStation)?;
        if stations.is_empty() {
            return Ok(());
        }
        let list = std::str::from_utf8(self.asset("textures/skins/blue_blink0.ifl")?)
            .map_err(|_| invalid("station indicator list"))?;
        for line in list.lines().filter(|s| !s.trim().is_empty()) {
            let mut fields = line.split_whitespace();
            let file = fields.next().unwrap().to_ascii_lowercase();
            let duration = fields
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .ok_or_else(|| invalid("station light duration"))?;
            if fields.next().is_some()
                || !(1..=255).contains(&duration)
                || mesh.station_lights.len() + duration > 4096
                || !file.starts_with("blue_blink")
                || file.contains('/')
                || !file.ends_with(".png")
            {
                return Err(invalid("invalid station indicator frame"));
            }
            let name = format!("skins/{}", file.trim_end_matches(".png"));
            let slot = if let Some(i) = mesh.names.iter().position(|s| s == &name) {
                i
            } else {
                let start = mesh.tiles.len();
                mesh.tiles.resize(start + 256 * 256 * 4, 0);
                self.decode_texture(&format!("textures/{name}.png"), &mut mesh.tiles[start..])?;
                mesh.names.push(name);
                mesh.names.len() - 1
            };
            let layer = u8::try_from(slot).map_err(|_| invalid("station texture limit"))?;
            mesh.station_lights
                .extend(std::iter::repeat_n(layer, duration));
        }
        if mesh.station_lights.is_empty() {
            return Err(invalid("missing station indicator frames"));
        }
        let fx = settings
            .station
            .as_ref()
            .and_then(|s| s.effect.as_ref())
            .ok_or_else(|| invalid("missing station effect"))?;
        let track = mesh
            .station_track
            .as_mut()
            .ok_or_else(|| invalid("missing station motion"))?;
        for (node, slot) in fx.nodes.iter().zip(&mut track.fx) {
            *slot = track
                .attachments
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(node))
                .ok_or_else(|| invalid("missing station FX node"))?
                .1;
        }
        if mesh.names.len() >= 256 {
            return Err(invalid("station FX texture limit"));
        }
        track.light_layer = mesh.names.len() as f32;
        mesh.names.push(fx.texture.clone());
        let offset = mesh.tiles.len();
        mesh.tiles.resize(offset + 256 * 256 * 4, 0);
        self.decode_texture(
            &format!("textures/{}.png", fx.texture),
            &mut mesh.tiles[offset..],
        )?;
        // The light mesh can be stationary, so give it an instance ID even
        // when it was not tagged for joint animation.
        let stride = (mesh.vertices.len() - start) / stations.len();
        if stride == 0
            || stride * stations.len() != mesh.vertices.len() - start
            || t.station_groups.stations.len() != stations.len()
        {
            return Err(invalid("invalid station mesh or group count"));
        }
        for (i, vertices) in mesh.vertices[start..].chunks_exact_mut(stride).enumerate() {
            mesh.station_power.push(
                config
                    .indicator(&t.station_groups.path(i))
                    .map_err(|e| invalid(&e))?,
            );
            for v in vertices {
                if mesh.names[v[3] as usize] == "skins/blue_blink0" {
                    let joint = (-(v[7]) as usize >> 8) & 3;
                    v[7] = -((((i + 1) << 11) | 1024 | (joint << 8)) as f32);
                }
            }
        }
        Ok(())
    }
    pub fn append_generators(
        &self,
        mesh: &mut Mesh,
        t: &crate::Terrain,
        settings: &crate::settings::Settings,
    ) -> io::Result<()> {
        let config = settings
            .generator
            .as_ref()
            .ok_or_else(|| invalid("missing generator settings"))?;
        for (i, shape) in t.generator_shapes.iter().enumerate() {
            let mut shape = shape.clone();
            shape.file.clone_from(&config.file);
            for wreck in [false, true] {
                let marks = mesh.generator_marks.len();
                let lights = mesh.power_lights.len();
                let start = mesh.vertices.len();
                self.append_variant(
                    mesh,
                    [&shape],
                    if wreck {
                        Variant::GeneratorWreck
                    } else {
                        Variant::Standard
                    },
                )?;
                let bit = (1u32 << i) as f32;
                for v in mesh.vertices[start..]
                    .iter_mut()
                    .chain(&mut mesh.power_lights[lights..])
                    .chain(&mut mesh.generator_marks[marks..])
                {
                    v[6] = if wreck { -bit } else { bit };
                }
            }
        }
        Ok(())
    }
}

impl Inventory {
    pub(crate) fn shape_node(&self, file: &str, label: &str) -> io::Result<Shape> {
        let bytes = self.asset(&format!("shapes/{file}"))?;
        let model = Model::read(bytes)?;
        let mount = armour::attachment(bytes, &model.nodes, label)?;
        Ok(Shape {
            file: String::new(),
            position: mount.offset,
            rotation: mount.q,
            scale: [1.; 3],
        })
    }
    pub(crate) fn weapon_mount(
        &self,
        vehicle: &str,
        slot: usize,
        offset: V,
        file: &str,
    ) -> io::Result<(Shape, Shape)> {
        let mut mount = self.shape_node(vehicle, &format!("Mount{slot}"))?;
        let delta = rotate(mount.rotation, offset);
        mount.position = std::array::from_fn(|i| mount.position[i] + delta[i]);
        let bytes = self.asset(&format!("shapes/{file}"))?;
        let model = Model::read(bytes)?;
        let inverse = launcher::inverse(armour::attachment(bytes, &model.nodes, "Mountpoint")?);
        let weapon = mount.mounted(&Shape {
            file: file.into(),
            position: inverse.offset,
            rotation: inverse.q,
            scale: [1.; 3],
        })?;
        let muzzle = armour::attachment(bytes, &model.nodes, "Muzzlepoint")?;
        let tip = weapon.mounted(&Shape {
            file: String::new(),
            position: muzzle.offset,
            rotation: muzzle.q,
            scale: [1.; 3],
        })?;
        Ok((weapon, tip))
    }
}

pub(crate) fn vehicle_mounts(inv: &Inventory, file: &str) -> io::Result<Vec<Shape>> {
    let bytes = inv.asset(&format!("shapes/{file}"))?;
    let model = Model::read(bytes)?;
    let mut slots = Vec::new();
    for slot in 0..32 {
        let label = format!("Mount{slot}");
        if !armour::bone_names(bytes, &model.nodes, b"Shape\0Start\0")?
            .iter()
            .any(|n| n.eq_ignore_ascii_case(&label))
        {
            break;
        }
        let mount = armour::attachment(bytes, &model.nodes, &label)?;
        slots.push(Shape {
            file: String::new(),
            scale: [1.; 3],
            position: mount.offset,
            rotation: mount.q,
        });
    }
    Ok(slots)
}
impl Shape {
    pub(crate) fn mounted(&self, slot: &Shape) -> io::Result<Shape> {
        let node = |s: &Shape| Node {
            name_index: 0,
            parent: usize::MAX,
            q: s.rotation,
            offset: s.position,
        };
        let mount = armour::compose(node(self), node(slot))?;
        Ok(Shape {
            rotation: mount.q,
            position: mount.offset,
            ..slot.clone()
        })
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
    fn missing_normals_preserve_authored_smoothing() {
        let mut face = [[0., 0., 0.], [0., 1., 0.], [1., 0., 0.]].map(|position| Vertex {
            position,
            normal: [0.; 3],
            uv: [0.; 2],
            stage: 0,
            loader_base: 0,
            layer: 0,
            node: 0,
        });
        face[0].normal = [0.6, 0., 0.8];
        repair_normals(&mut face).unwrap();
        assert_eq!(
            face.map(|v| v.normal),
            [[0.6, 0., 0.8], [0., 0., 1.], [0., 0., 1.]]
        );
    }
    /// Walk the sequences by the published layout (tsShape.cpp, Sequence::read).
    fn count_sequences(bytes: &[u8]) -> io::Result<usize> {
        let mut src = Stream(bytes);
        let version = src.u32()? & 255;
        if !(19..=24).contains(&version) {
            return Err(invalid("unsupported DTS version"));
        }
        let total = src.u32()?;
        src.skip(2 + total)?;
        let count = src.u32()?;
        for _ in 0..count {
            src.skip(if version > 21 { 3 } else { 2 })?; // name, flags, key count
            let [duration] = src.floats()?;
            if !(duration.is_finite() && duration >= 0.) {
                return Err(invalid("sequence duration"));
            }
            if version < 22 {
                src.take(3)?; // blend, cyclic and path flags
            }
            // Priority, ground frames, key bases, triggers and tool start.
            src.skip(if version > 21 { 11 } else { 9 })?;
            for _ in 0..if version > 21 { 8 } else { 6 } {
                src.skip(1)?;
                let words = src.u32()?;
                src.skip(words)?;
            }
        }
        // The material list must follow directly.
        if src.take(1)? != [1] {
            return Err(invalid("sequence end"));
        }
        Ok(count)
    }
    /// Which installed models the engine rework still has to teach the loader.
    #[test]
    #[ignore = "requires local installer"]
    fn every_installed_model() {
        const OLD: &str = "unsupported DTS version";
        const UNREADABLE: [(&str, &str); 9] = [
            ("borg11", OLD),
            ("borg3", OLD),
            ("chaingun_shot", OLD),
            ("disc_explosion", OLD),
            ("grenade_projectile", OLD),
            ("mortar_projectile", OLD),
            ("octahedron", OLD),
            ("plasmabolt", OLD),
            ("xorg2", "truncated DTS"), // empty file
        ];
        const NO_GEOMETRY: [(&str, &str); 5] = [
            ("bombers_eye", "missing DTS materials"),
            ("disc", "animated scales unsupported"),
            ("effect_plasma_explosion", "missing DTS geometry"),
            ("heavy_male_dead", "missing DTS geometry"),
            ("turret_muzzlepoint", "missing DTS materials"),
        ];
        let inv = Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
        let (mut geometry, mut animation) = (BTreeMap::new(), BTreeMap::new());
        let (mut models, mut animated, mut sequences) = (0, 0, 0);
        for (path, bytes) in &inv.resources {
            let Some(name) = path
                .strip_prefix("shapes/")
                .and_then(|p| p.strip_suffix(".dts"))
            else {
                continue;
            };
            models += 1;
            if let Err(e) = Model::read(bytes) {
                geometry.insert(name, e.to_string());
            }
            match count_sequences(bytes) {
                Ok(n) => {
                    animated += usize::from(n > 0);
                    sequences += n;
                }
                Err(e) => {
                    animation.insert(name, e.to_string());
                }
            }
        }
        assert_eq!((models, animated, sequences), (244, 116, 324));
        let list = |items: &[(&'static str, &str)]| -> BTreeMap<&str, String> {
            items.iter().map(|(n, e)| (*n, e.to_string())).collect()
        };
        assert_eq!(animation, list(&UNREADABLE));
        assert_eq!(geometry, list(&[&UNREADABLE[..], &NO_GEOMETRY].concat()));
    }
    #[test]
    #[ignore = "requires local installer"]
    fn foliage_cutouts() -> io::Result<()> {
        let (inv, _) = Inventory::load_game(std::path::Path::new(crate::INSTALLER))?;
        let terrain = inv.terrain("dusttodust")?;
        let mut mesh = Mesh::default();
        inv.append_shapes(&mut mesh, &terrain.shapes)?;
        // Mixed opaque trunk and translucent branches in a single DTS.
        let mut tree = terrain.shapes[0].clone();
        for file in ["borg17.dts", "xorg5.dts"] {
            tree.file = file.into();
            inv.append_shapes(&mut mesh, [&tree])?;
        }
        for (name, cutout) in [
            ("porg2", true),
            ("leafydome", true),
            ("cactus", false),
            ("oldwood", false),
            ("oldwoodbranch", true),
            ("a7branch1", true),
        ] {
            let layer = mesh
                .names
                .iter()
                .position(|s| *s == format!("skins/{name}"))
                .unwrap();
            let mut vertices = mesh
                .vertices
                .iter()
                .filter(|v| v[3] == layer as f32)
                .peekable();
            assert!(vertices.peek().is_some(), "{name}");
            assert!(
                vertices.all(|v| v[7] == if cutout { 1. } else { 0. }),
                "{name}"
            );
            if cutout {
                let tile = &mesh.tiles.as_chunks::<{ 256 * 256 * 4 }>().0[layer];
                let pixels = tile.as_chunks::<4>().0;
                assert!(pixels.iter().any(|p| p[3] == 0), "{name}");
                assert!(pixels.iter().any(|p| p[3] > 102), "{name}");
            }
        }
        Ok(())
    }

    #[test]
    fn pad_and_station_have_independent_transforms() {
        let (shapes, _) = Shape::parse(
            r#"new StaticShape() {
            dataBlock = "StationVehiclePad";
            position = "1 2 3";
            scale = "1 1 1";
            rotation = "0 0 1 90";
            stationPos = "10 20 30";
            stationRot = "0 0 -1 90";
        };"#,
            &Inventory::default(),
        )
        .unwrap();
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[0].position, [1., 2., 3.]);
        assert_eq!(shapes[1].position, [10., 20., 30.]);
        assert!(rotate(shapes[0].rotation, [1., 0., 0.])[1] < -0.99);
        assert!(rotate(shapes[1].rotation, [1., 0., 0.])[1] > 0.99);
    }
}
