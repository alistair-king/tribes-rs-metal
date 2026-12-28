//! Shapes (`.dts`) and the sequences that belong to them (`.dsq`), whatever
//! they show. Players use rigid parts, so skins are not supported.
mod first;

use super::matrix::{self, Transform, Vector};
use crate::{draw::Vertex, invalid};
use std::{io, ops::Range};

/// Positions, normals or texture coordinates of one frame lie together.
pub struct Mesh {
    pub positions: Vec<Vector>,
    pub normals: Vec<Vector>,
    pub uvs: Vec<[f32; 2]>,
    /// Vertices in one frame.
    pub frame: usize,
    /// Texture coordinates in one frame.
    pub uv_frame: usize,
    pub faces: Vec<Face>,
}
/// Triangles of one material, among those of a mesh.
#[derive(Clone, Copy)]
pub struct Piece {
    pub first: u32,
    pub count: u32,
    pub material: Option<usize>,
}
#[derive(Clone, Copy)]
pub struct Face {
    pub corners: [u16; 3],
    /// Nothing for collision meshes.
    pub material: Option<usize>,
}
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    rotation: Quaternion,
    position: Vector,
}
pub struct Object {
    pub name: String,
    pub node: Option<usize>,
    /// One mesh for each level of detail.
    pub meshes: Range<usize>,
    state: State,
}
impl Object {
    /// Without any sequence.
    pub fn visible(&self) -> bool {
        self.state.visible > 0.
    }
}
/// Marks that sequences place on an object, such as scorches.
pub struct Decal {
    pub object: usize,
    pub meshes: Range<usize>,
    frame: i32,
}
/// A mark reuses vertices of its object. Two planes give the texture
/// coordinates.
pub struct Mark {
    pub faces: Vec<Face>,
    pub planes: [[f32; 4]; 2],
}
pub struct Detail {
    pub name: String,
    pub subshape: usize,
    /// Which mesh of each object it uses.
    pub level: usize,
    /// Smallest size on screen in pixels. Collision details are negative.
    pub size: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub visible: f32,
    pub frame: usize,
    pub uv_frame: usize,
}
#[derive(Clone)]
pub struct Material {
    /// Without extension.
    pub name: String,
    pub flags: u32,
    /// Instead of a picture. Only the first game has it.
    pub color: Option<[u8; 3]>,
}
impl Material {
    pub const TRANSLUCENT: u32 = 4;
    pub const ADDITIVE: u32 = 8;
    pub const SUBTRACTIVE: u32 = 16;
    pub const GLOWS: u32 = 32;
    pub const NEVER_REFLECTS: u32 = 64;
    /// The name is a list of frames.
    pub const LIST: u32 = 1 << 27;
}
type Quaternion = [f32; 4];

/// Values of one node, object or decal, one for each key.
struct Track<T> {
    target: usize,
    keys: Vec<T>,
}
pub struct Sequence {
    pub name: String,
    pub duration: f32,
    pub cyclic: bool,
    /// Added on top of the other sequences.
    blend: bool,
    priority: i32,
    keys: usize,
    rotations: Vec<Track<Quaternion>>,
    positions: Vec<Track<Vector>>,
    scales: Vec<Track<Vector>>,
    /// The flags say which of the three values count.
    states: Vec<(Track<State>, [bool; 3])>,
    decals: Vec<Track<i32>>,
    /// How far the shape moves over the ground in one run.
    pub travel: Vector,
    /// Moments, as a part of its length, with a number: 1 and 2 are the feet.
    pub moments: Vec<(f32, u32)>,
    /// In the first game, each node has keys of its own.
    moves: Vec<KeyedMove>,
    /// So does each object.
    shows: Vec<KeyedState>,
    /// Materials that others take the place of.
    swaps: Vec<Swap>,
}
/// When an object is visible, and which of its frames counts.
struct KeyedState {
    object: usize,
    keys: Vec<(f32, Option<bool>, Option<usize>)>,
}
/// From when on which material is there instead of another.
struct Swap {
    material: usize,
    keys: Vec<(f32, usize)>,
}
/// How a node moves: parts of the length, each with what it is there.
struct KeyedMove {
    node: usize,
    keys: Vec<(f32, Quaternion, Vector)>,
}
impl KeyedMove {
    fn at(&self, part: f32) -> Transform {
        let next = self.keys.partition_point(|(at, ..)| *at <= part);
        let last = self.keys.len() - 1;
        let [a, b] = [next.saturating_sub(1), next.min(last)].map(|i| &self.keys[i]);
        let way = b.0 - a.0;
        let part = if way > 0. { (part - a.0) / way } else { 0. };
        Transform {
            position: between([a.2, b.2], part),
            rotation: matrix::from_quaternion(turn_between([a.1, b.1], part)),
        }
    }
}
#[derive(Default)]
pub struct Model {
    /// Lowest and highest corner.
    pub bounds: [Vector; 2],
    pub center: Vector,
    pub radius: f32,
    pub nodes: Vec<Node>,
    pub objects: Vec<Object>,
    pub decals: Vec<Decal>,
    pub details: Vec<Detail>,
    /// Objects and decals of each subshape. Debris uses several.
    pub subshapes: Vec<[Range<usize>; 2]>,
    pub meshes: Vec<Option<Mesh>>,
    pub marks: Vec<Option<Mark>>,
    pub sequences: Vec<Sequence>,
    pub materials: Vec<Material>,
}

/// What a set of running sequences makes of a model.
pub struct Pose {
    pub nodes: Vec<Transform>,
    /// Materials, and what takes their place.
    pub materials: Vec<(usize, usize)>,
    /// Size along each axis of a node, before its transform.
    pub scales: Vec<Vector>,
    pub objects: Vec<State>,
    /// Frame of each decal. Below 0 it is hidden.
    pub decals: Vec<i32>,
}

struct Stream<'a>(&'a [u8]);
impl<'a> Stream<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let parts = self.0.split_at_checked(n);
        let (a, b) = parts.ok_or_else(|| invalid("truncated shape"))?;
        self.0 = b;
        Ok(a)
    }
    fn int(&mut self) -> io::Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn size(&mut self) -> io::Result<usize> {
        usize::try_from(self.int()?).map_err(|_| invalid("negative size in shape"))
    }
    /// The number of items that follow, each at least `least` bytes long.
    fn count(&mut self, least: usize) -> io::Result<usize> {
        let n = self.size()?;
        if n.checked_mul(least).is_none_or(|n| n > self.0.len()) {
            return Err(invalid("truncated shape"));
        }
        Ok(n)
    }
    fn index(&mut self) -> io::Result<Option<usize>> {
        Ok(usize::try_from(self.int()?).ok())
    }
    fn short(&mut self) -> io::Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn float(&mut self) -> io::Result<f32> {
        let n = f32::from_bits(self.int()? as u32);
        n.is_finite()
            .then_some(n)
            .ok_or_else(|| invalid("bad number in shape"))
    }
    fn floats<const N: usize>(&mut self) -> io::Result<[f32; N]> {
        let mut values = [0.; N];
        for n in &mut values {
            *n = self.float()?;
        }
        Ok(values)
    }
    fn skip(&mut self, ints: usize) -> io::Result<()> {
        let bytes = ints.checked_mul(4);
        self.take(bytes.ok_or_else(|| invalid("truncated shape"))?)?;
        Ok(())
    }
    fn quaternion(&mut self) -> io::Result<Quaternion> {
        let mut q = [0.; 4];
        for n in &mut q {
            *n = f32::from(self.short()? as i16) / 32767.;
        }
        Ok(q)
    }
    fn list<T>(
        &mut self,
        n: usize,
        read: impl Fn(&mut Self) -> io::Result<T>,
    ) -> io::Result<Vec<T>> {
        (0..n).map(|_| read(self)).collect()
    }
    fn trigger(&mut self) -> io::Result<(u32, f32)> {
        Ok((self.int()? as u32, self.float()?))
    }
    fn state(&mut self) -> io::Result<State> {
        Ok(State {
            visible: self.float()?,
            frame: self.int()?.max(0) as usize,
            uv_frame: self.int()?.max(0) as usize,
        })
    }
    /// Numbers of the members of a set.
    fn set(&mut self) -> io::Result<Vec<usize>> {
        self.skip(1)?;
        let words = self.count(4)?;
        let mut members = Vec::new();
        for i in 0..words {
            let word = self.int()? as u32;
            members.extend((0..32).filter(|b| word >> b & 1 != 0).map(|b| i * 32 + b));
        }
        Ok(members)
    }
    fn text(&mut self) -> io::Result<String> {
        let n = self.count(1)?;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
}

/// Keys of all sequences together. Each sequence knows where its own start.
#[derive(Default)]
struct Keys {
    rotations: Vec<Quaternion>,
    positions: Vec<Vector>,
    uniform: Vec<f32>,
    aligned: Vec<Vector>,
    arbitrary: Vec<Vector>,
    ground: Vec<Vector>,
    states: Vec<State>,
    decals: Vec<i32>,
    /// Bits and place.
    triggers: Vec<(u32, f32)>,
}
/// A sequence as it is stored.
struct Record {
    name: i32,
    flags: u32,
    keys: usize,
    duration: f32,
    priority: i32,
    ground: Range<usize>,
    triggers: Range<usize>,
    /// Where rotations, positions, scales, objects and decals start.
    starts: [usize; 5],
    /// Rotations, positions, scales, decals, lists, visibility, frames and
    /// texture frames.
    sets: [Vec<usize>; 8],
}
const UNIFORM: u32 = 1;
const ALIGNED: u32 = 2;
const ARBITRARY: u32 = 4;
const BLEND: u32 = 8;
const CYCLIC: u32 = 16;
const TRIGGER_ON: u32 = 1 << 31;

fn record(s: &mut Stream, version: u32, named: bool) -> io::Result<Record> {
    let name = if named { s.int()? } else { 0 };
    let mut flags = if version >= 22 { s.int()? as u32 } else { 0 };
    if version < 17 {
        s.skip(1)?;
    }
    let keys = s.size()?;
    let duration = s.float()?;
    if version < 22 {
        for flag in [BLEND, CYCLIC, 32] {
            if s.take(1)? != [0] {
                flags |= flag;
            }
        }
    }
    let priority = s.int()?;
    let first = s.size()?;
    let ground = first..first.saturating_add(s.size()?);
    let mut starts = [0; 5];
    if version >= 22 {
        for start in &mut starts {
            *start = s.size()?;
        }
    } else if version >= 17 {
        starts[0] = s.size()?;
        starts[1] = starts[0];
        starts[3] = s.size()?;
        starts[4] = s.size()?;
    }
    let first = s.size()?;
    let triggers = first..first.saturating_add(s.size()?);
    s.skip(1)?; // the start in the modelling program
    let rotations = s.set()?;
    let (positions, scales) = if version >= 22 {
        (s.set()?, s.set()?)
    } else {
        (rotations.clone(), Vec::new())
    };
    if version < 17 {
        s.set()?;
    }
    let [a, b, c, d, e] = [s.set()?, s.set()?, s.set()?, s.set()?, s.set()?];
    if version < 17 {
        s.set()?;
    }
    Ok(Record {
        name,
        flags,
        keys,
        duration,
        priority,
        ground,
        triggers,
        starts,
        sets: [rotations, positions, scales, a, b, c, d, e],
    })
}
fn tracks<T: Copy, U>(
    all: &[T],
    start: usize,
    keys: usize,
    set: &[usize],
    target: impl Fn(usize) -> Option<usize>,
    change: impl Fn(T) -> U,
) -> io::Result<Vec<Track<U>>> {
    let mut out = Vec::new();
    for (rank, &member) in set.iter().enumerate() {
        // Some files name one node more than they have keys for.
        let Some(target) = target(member) else {
            continue;
        };
        let from = start + rank * keys;
        let keys = all.get(from..from + keys);
        let keys = keys.ok_or_else(|| invalid("missing keys in shape"))?;
        out.push(Track {
            target,
            keys: keys.iter().map(|key| change(*key)).collect(),
        });
    }
    Ok(out)
}
impl Record {
    fn build(
        self,
        name: String,
        all: &Keys,
        node: impl Fn(usize) -> Option<usize>,
        objects: usize,
        decals: usize,
    ) -> io::Result<Sequence> {
        let n = self.keys;
        if n > 1 << 16 || self.starts.iter().any(|s| *s > 1 << 24) {
            return Err(invalid("bad sequence in shape"));
        }
        let [rot, pos, scale, object, decal] = self.starts;
        let [rotations, positions, scales, marks, _, seen, frames, uvs] = &self.sets;
        let scales = match self.flags & (UNIFORM | ALIGNED | ARBITRARY) {
            0 => Vec::new(),
            UNIFORM => tracks(&all.uniform, scale, n, scales, &node, |s| [s; 3])?,
            ALIGNED => tracks(&all.aligned, scale, n, scales, &node, |s| s)?,
            // The turned axes of such a scale are ignored.
            _ => tracks(&all.arbitrary, scale, n, scales, &node, |s| s)?,
        };
        let mut set: Vec<_> = [seen, frames, uvs].into_iter().flatten().copied().collect();
        set.sort_unstable();
        set.dedup();
        let known = |i| (i < objects).then_some(i);
        let states = tracks(&all.states, object, n, &set, known, |s| s)?;
        let which = |t: Track<State>| {
            let counts = [seen, frames, uvs].map(|set| set.contains(&t.target));
            (t, counts)
        };
        let travel = match self.ground.end.checked_sub(1) {
            Some(last) if !self.ground.is_empty() => all.ground.get(last).copied(),
            _ => None,
        };
        Ok(Sequence {
            name,
            duration: self.duration,
            cyclic: self.flags & CYCLIC != 0,
            blend: self.flags & BLEND != 0,
            priority: self.priority,
            keys: n,
            rotations: tracks(&all.rotations, rot, n, rotations, &node, |k| k)?,
            positions: tracks(&all.positions, pos, n, positions, &node, |k| k)?,
            scales,
            states: states.into_iter().map(which).collect(),
            decals: {
                let known = |i| (i < decals).then_some(i);
                tracks(&all.decals, decal, n, marks, known, |k| k)?
            },
            travel: travel.unwrap_or_default(),
            moves: Vec::new(),
            shows: Vec::new(),
            swaps: Vec::new(),
            moments: {
                let triggers = all.triggers.get(self.triggers).unwrap_or_default();
                let on = triggers.iter().filter(|(bits, _)| bits & TRIGGER_ON != 0);
                on.map(|(bits, at)| (*at, bits.trailing_zeros() + 1))
                    .collect()
            },
        })
    }
}

fn faces(
    count: usize,
    mut primitive: impl FnMut() -> io::Result<(usize, usize, u32)>,
    indices: impl FnOnce() -> io::Result<Vec<u16>>,
) -> io::Result<Vec<Vec<Face>>> {
    const STRIP: u32 = 1 << 30;
    const FAN: u32 = 1 << 31;
    const NO_MATERIAL: u32 = 1 << 28;
    let primitives: Vec<_> = (0..count).map(|_| primitive()).collect::<io::Result<_>>()?;
    let indices = indices()?;
    let mut out = Vec::new();
    for (start, count, kind) in primitives {
        let part = indices.get(start..start + count);
        let part = part.ok_or_else(|| invalid("bad face in shape"))?;
        let material = (kind & NO_MATERIAL == 0).then_some((kind & (NO_MATERIAL - 1)) as usize);
        let mut list = Vec::new();
        for i in 2..count {
            let corners = match kind & (STRIP | FAN) {
                0 if i % 3 != 2 => continue,
                STRIP if i % 2 == 1 => [part[i - 1], part[i - 2], part[i]],
                FAN => [part[0], part[i - 1], part[i]],
                _ => [part[i - 2], part[i - 1], part[i]],
            };
            let [a, b, c] = corners;
            if a != b && b != c && a != c {
                list.push(Face { corners, material });
            }
        }
        out.push(list);
    }
    Ok(out)
}
/// Translucent meshes store their faces several times, sorted for different
/// views. Follow one way through them.
fn sorted(clusters: &[[usize; 3]], all: Vec<Vec<Face>>) -> Vec<Vec<Face>> {
    let mut used = vec![false; all.len()];
    let mut at = Some(0);
    for _ in 0..clusters.len() {
        let Some([from, to, next]) = at.and_then(|i| clusters.get(i)) else {
            break;
        };
        for used in used.iter_mut().take(*to).skip(*from) {
            *used = true;
        }
        at = Some(*next);
    }
    let kept = all.into_iter().zip(used).filter(|(_, used)| *used);
    kept.map(|(faces, _)| faces).collect()
}
impl Mesh {
    /// How many frames of positions and of places in pictures there are.
    pub fn frames(&self) -> [usize; 2] {
        [
            (self.positions.len(), self.frame),
            (self.uvs.len(), self.uv_frame),
        ]
        .map(|(all, one)| (all / one.max(1)).max(1))
    }
    /// What to draw of one frame, sorted by material.
    pub fn triangles(&self, frame: usize, uv_frame: usize) -> (Vec<Vertex>, Vec<Piece>) {
        let point = |corner: u16| {
            let i = usize::from(corner) + frame * self.frame;
            Some(Vertex {
                position: *self.positions.get(i)?,
                normal: self.normals.get(i).copied().unwrap_or_default(),
                uv: *self
                    .uvs
                    .get(usize::from(corner) + uv_frame * self.uv_frame)?,
                light: [0.; 2],
                color: [255; 4],
            })
        };
        let mut faces = self.faces.clone();
        faces.sort_by_key(|face| face.material);
        let (mut vertices, mut pieces) = (Vec::new(), Vec::<Piece>::new());
        for face in faces {
            let [Some(a), Some(b), Some(c)] = face.corners.map(point) else {
                continue;
            };
            match pieces.last_mut().filter(|p| p.material == face.material) {
                Some(piece) => piece.count += 3,
                None => pieces.push(Piece {
                    first: vertices.len() as u32,
                    count: 3,
                    material: face.material,
                }),
            }
            vertices.extend([a, b, c]);
        }
        (vertices, pieces)
    }
    fn new(
        positions: Vec<Vector>,
        normals: Vec<Vector>,
        uvs: Vec<[f32; 2]>,
        [frames, uv_frames]: [usize; 2],
        faces: Vec<Vec<Face>>,
    ) -> io::Result<Self> {
        let mesh = Self {
            frame: positions.len() / frames.max(1),
            uv_frame: uvs.len() / uv_frames.max(1),
            positions,
            normals,
            uvs,
            faces: faces.into_iter().flatten().collect(),
        };
        let within = |face: &Face| {
            let corners = face.corners.iter().map(|i| usize::from(*i));
            corners.max().is_some_and(|i| {
                i < mesh.frame && (face.material.is_none() || i < mesh.uv_frame.max(1))
            })
        };
        if mesh.normals.len() < mesh.positions.len() || !mesh.faces.iter().all(within) {
            return Err(invalid("bad vertex in shape"));
        }
        Ok(mesh)
    }
}

fn materials(s: &mut Stream, version: u32) -> io::Result<Vec<Material>> {
    if s.take(1)? != [1] {
        return Err(invalid("missing materials in shape"));
    }
    let n = s.count(1)?;
    let mut list = s.list(n, |s| {
        let n = s.take(1)?[0].into();
        let name = String::from_utf8_lossy(s.take(n)?).to_ascii_lowercase();
        Ok(Material {
            name: name.replace('\\', "/"),
            flags: 0,
            color: None,
        })
    })?;
    for material in &mut list {
        material.flags = s.int()? as u32;
    }
    // Extra textures and how strongly they show.
    s.skip(n * if version > 20 { 5 } else { 4 })?;
    Ok(list)
}

impl Model {
    pub fn read(bytes: &[u8]) -> io::Result<Self> {
        if bytes.starts_with(b"PERS") {
            return first::read(bytes);
        }
        let mut s = Stream(bytes);
        match s.int()? as u32 & 255 {
            version @ 15..=18 => Self::streamed(s, version),
            version @ 19..=24 => Self::packed(s, version),
            _ => Err(invalid("unsupported shape version")),
        }
    }

    /// Up to version 18 everything stands in one line.
    fn streamed(mut s: Stream, version: u32) -> io::Result<Self> {
        let s = &mut s;
        let [radius, _] = s.floats()?;
        let (center, bounds) = (s.floats()?, [s.floats()?, s.floats()?]);
        let n = s.count(8)?;
        let nodes = s.list(n, |s| {
            let node = (s.size()?, s.index()?);
            s.take(if version < 17 { 1 } else { 0 })?;
            Ok(node)
        })?;
        let n = s.count(16)?;
        let objects = s.list(n, |s| {
            Ok([s.size()?, s.size()?, s.size()?, s.int()? as usize])
        })?;
        let n = s.count(16)?;
        let decals = s.list(n, |s| Ok([s.size()?, s.size()?, s.size()?, s.size()?]))?;
        let lists = s.count(8)?;
        s.skip(lists * 2)?;
        let parts = s.count(12)?;
        s.skip(parts)?;
        s.skip(1)?;
        let first_objects = s.list(parts, Stream::size)?;
        s.skip(1)?;
        let first_decals = s.list(parts, Stream::size)?;
        if version < 16 {
            let n = s.count(4)?;
            s.skip(n)?;
        }
        if version < 17 {
            let n = s.count(12)?;
            s.skip(n * 3)?;
        }
        let n = s.count(20)?;
        let states = s.list(n, |s| Ok((s.quaternion()?, s.floats()?)))?;
        let mut keys = Keys::default();
        (keys.rotations, keys.positions) = states.into_iter().unzip();
        let n = s.count(12)?;
        keys.states = s.list(n, Stream::state)?;
        let n = s.count(4)?;
        keys.decals = s.list(n, Stream::int)?;
        let triggers = s.count(8)?;
        keys.triggers = s.list(triggers, Stream::trigger)?;
        let n = s.count(16)?;
        let details = s.list(n, |s| Ok((s.size()?, s.index()?, s.size()?, s.float()?)))?;
        let n = s.count(20)?;
        let mut records = s.list(n, |s| record(s, version, true))?;
        if version < 17 {
            // These find their keys another way. No installed file needs it.
            records.clear();
        }
        let n = s.count(4)?;
        let mut meshes = Vec::new();
        for _ in 0..n {
            meshes.push(match s.int()? {
                4 => None,
                kind @ (0 | 3) => Some(streamed_mesh(s, version, kind == 3)?),
                _ => return Err(invalid("unsupported mesh in shape")),
            });
        }
        let n = s.count(4)?;
        let names = s.list(n, Stream::text)?;
        let materials = if s.int()? != 0 {
            materials(s, version)?
        } else {
            Vec::new()
        };
        let marks = meshes.iter().map(|_| None).collect();
        let raw = Raw {
            version,
            names,
            nodes,
            objects,
            decals,
            details,
            firsts: [first_objects, first_decals],
            defaults: keys
                .rotations
                .iter()
                .copied()
                .zip(keys.positions.iter().copied())
                .collect(),
            keys,
            records,
        };
        raw.build(radius, center, bounds, meshes, marks, materials)
    }

    /// From version 19 there is one block for each size of number.
    fn packed(mut s: Stream, version: u32) -> io::Result<Self> {
        let [total, shorts, chars] = [s.count(4)?, s.size()?, s.size()?];
        if shorts > chars || chars > total {
            return Err(invalid("bad blocks in shape"));
        }
        let mut w = Stream(s.take(shorts * 4)?);
        let mut h = Stream(s.take((chars - shorts) * 4)?);
        let mut b = Stream(s.take((total - chars) * 4)?);
        let s = &mut s;
        let n = s.count(20)?;
        let records = s.list(n, |s| record(s, version, true))?;
        let materials = materials(s, version)?;

        // Parts are separated by numbers that count up in every block.
        let mut parts = 0;
        let mut part = |w: &mut Stream, h: &mut Stream, b: &mut Stream| {
            let same = w.int()? == parts && h.short()? == parts as u16;
            let same = b.take(1)? == [parts as u8] && same;
            parts += 1;
            same.then_some(())
                .ok_or_else(|| invalid("bad part in shape"))
        };
        let [nodes, objects, decals, subshapes, lists] =
            [w.size()?, w.size()?, w.size()?, w.size()?, w.size()?];
        let turns = w.size()?;
        let (rotations, positions, scales) = if version >= 22 {
            (turns, w.size()?, [w.size()?, w.size()?, w.size()?])
        } else {
            let n = turns.checked_sub(nodes);
            let n = n.ok_or_else(|| invalid("bad key count in shape"))?;
            (n, n, [0; 3])
        };
        let ground = if version >= 24 { w.size()? } else { 0 };
        let [states, marks, triggers, details, count] =
            [w.size()?, w.size()?, w.size()?, w.size()?, w.size()?];
        if version < 23 && w.size()? != 0 {
            return Err(invalid("skins are not supported"));
        }
        let names = w.size()?;
        w.skip(2)?;
        part(&mut w, &mut h, &mut b)?;
        let [radius, _] = w.floats()?;
        let (center, bounds) = (w.floats()?, [w.floats()?, w.floats()?]);
        part(&mut w, &mut h, &mut b)?;
        let nodes = w.list(nodes, |w| {
            let node = (w.size()?, w.index()?);
            w.skip(3)?;
            Ok(node)
        })?;
        part(&mut w, &mut h, &mut b)?;
        let objects = w.list(objects, |w| {
            let object = [w.size()?, w.size()?, w.size()?, w.int()? as usize];
            w.skip(2)?;
            Ok(object)
        })?;
        part(&mut w, &mut h, &mut b)?;
        let decals = w.list(decals, |w| {
            let decal = [w.size()?, w.size()?, w.size()?, w.size()?];
            w.skip(1)?;
            Ok(decal)
        })?;
        part(&mut w, &mut h, &mut b)?;
        w.skip(lists * 5)?;
        part(&mut w, &mut h, &mut b)?;
        w.skip(subshapes)?;
        let first_objects = w.list(subshapes, Stream::size)?;
        let first_decals = w.list(subshapes, Stream::size)?;
        part(&mut w, &mut h, &mut b)?;
        w.skip(subshapes * 3)?;
        part(&mut w, &mut h, &mut b)?;
        let turns = h.list(nodes.len(), Stream::quaternion)?;
        let places = w.list(nodes.len(), Stream::floats)?;
        let mut keys = Keys {
            positions: w.list(positions, Stream::floats)?,
            rotations: h.list(rotations, Stream::quaternion)?,
            ..Keys::default()
        };
        part(&mut w, &mut h, &mut b)?;
        if version >= 22 {
            keys.uniform = w.list(scales[0], Stream::float)?;
            keys.aligned = w.list(scales[1], Stream::floats)?;
            keys.arbitrary = w.list(scales[2], Stream::floats)?;
            h.take(scales[2] * 8)?;
            part(&mut w, &mut h, &mut b)?;
        }
        if version >= 24 {
            keys.ground = w.list(ground, Stream::floats)?;
            h.take(ground * 8)?;
            part(&mut w, &mut h, &mut b)?;
        }
        keys.states = w.list(states, Stream::state)?;
        part(&mut w, &mut h, &mut b)?;
        keys.decals = w.list(marks, Stream::int)?;
        part(&mut w, &mut h, &mut b)?;
        keys.triggers = w.list(triggers, Stream::trigger)?;
        part(&mut w, &mut h, &mut b)?;
        let details = w.list(details, |w| {
            let detail = (w.size()?, w.index()?, w.int()? as usize, w.float()?);
            w.skip(3)?;
            Ok(detail)
        })?;
        part(&mut w, &mut h, &mut b)?;
        let mut meshes: Vec<Option<Mesh>> = Vec::new();
        let mut marks = Vec::new();
        for _ in 0..count {
            let (mut mesh, mut mark) = (None, None);
            match w.int()? {
                4 => (),
                2 => {
                    if version < 20 {
                        // An empty mesh comes first.
                        part(&mut w, &mut h, &mut b)?;
                        w.skip(15)?;
                    }
                    let faces = packed_faces(&mut w, &mut h)?;
                    if version < 20 {
                        w.skip(3)?;
                        part(&mut w, &mut h, &mut b)?;
                    }
                    mark = Some(packed_mark(&mut w, faces)?);
                    part(&mut w, &mut h, &mut b)?;
                }
                kind @ (0 | 3) => {
                    part(&mut w, &mut h, &mut b)?;
                    let (source, sizes, faces) = packed_mesh(&mut w, &mut h)?;
                    // Normals stand here again in one byte each.
                    if let (22.., Source::Own(_, normals, _)) = (version, &source) {
                        b.take(normals.len())?;
                    }
                    part(&mut w, &mut h, &mut b)?;
                    let faces = if kind == 3 {
                        let n = w.count(32)?;
                        let clusters = w.list(n, cluster)?;
                        for _ in 0..4 {
                            let n = w.count(4)?;
                            w.skip(n)?;
                        }
                        w.skip(1)?;
                        part(&mut w, &mut h, &mut b)?;
                        sorted(&clusters, faces)
                    } else {
                        faces
                    };
                    let (positions, normals, uvs) = match source {
                        Source::Own(positions, normals, uvs) => (positions, normals, uvs),
                        Source::Mesh(parent) => {
                            let parent = meshes.get(parent).and_then(Option::as_ref);
                            let of = parent.ok_or_else(|| invalid("bad parent mesh in shape"))?;
                            (of.positions.clone(), of.normals.clone(), of.uvs.clone())
                        }
                    };
                    mesh = Some(Mesh::new(positions, normals, uvs, sizes, faces)?);
                }
                _ => return Err(invalid("unsupported mesh in shape")),
            }
            meshes.push(mesh);
            marks.push(mark);
        }
        part(&mut w, &mut h, &mut b)?;
        let mut texts = b.0.split(|byte| *byte == 0);
        let names = (0..names).map(|_| {
            let name = texts.next().unwrap_or_default();
            String::from_utf8_lossy(name).into_owned()
        });
        let names = names.collect();
        let raw = Raw {
            version,
            names,
            nodes,
            objects,
            decals,
            details,
            firsts: [first_objects, first_decals],
            defaults: turns.into_iter().zip(places).collect(),
            keys,
            records,
        };
        raw.build(radius, center, bounds, meshes, marks, materials)
    }
}

/// Vertices of a mesh, or the number of the mesh it shares them with.
enum Source {
    Own(Vec<Vector>, Vec<Vector>, Vec<[f32; 2]>),
    Mesh(usize),
}
fn cluster(s: &mut Stream) -> io::Result<[usize; 3]> {
    let [from, to] = [s.size()?, s.size()?];
    s.skip(4)?;
    let next = s.index()?.unwrap_or(usize::MAX);
    s.skip(1)?;
    Ok([from, to, next])
}
type PackedMesh = (Source, [usize; 2], Vec<Vec<Face>>);
fn packed_mesh(w: &mut Stream, h: &mut Stream) -> io::Result<PackedMesh> {
    let frames = [w.size()?, w.size()?];
    let parent = w.index()?;
    w.skip(10)?;
    let vertices = w.size()?;
    let own = |n: usize| if parent.is_some() { 0 } else { n };
    let positions = w.list(own(vertices), Stream::floats)?;
    let n = w.size()?;
    let uvs = w.list(own(n), Stream::floats)?;
    let normals = w.list(own(vertices), Stream::floats)?;
    let faces = packed_faces(w, h)?;
    let merges = w.size()?;
    h.take(merges * 2)?;
    w.skip(2)?;
    let source = parent.map_or(Source::Own(positions, normals, uvs), Source::Mesh);
    Ok((source, frames, faces))
}
fn packed_faces(w: &mut Stream, h: &mut Stream) -> io::Result<Vec<Vec<Face>>> {
    let count = w.count(4)?;
    let kinds = w.list(count, Stream::int)?;
    let mut kinds = kinds.into_iter();
    let ranges = h.list(count, |h| Ok((h.short()?.into(), h.short()?.into())))?;
    let mut ranges = ranges.into_iter();
    let n = w.size()?;
    let primitive = || {
        let (start, count) = ranges.next().unwrap_or_default();
        Ok((start, count, kinds.next().unwrap_or_default() as u32))
    };
    faces(count, primitive, || h.list(n, Stream::short))
}
fn packed_mark(w: &mut Stream, faces: Vec<Vec<Face>>) -> io::Result<Mark> {
    // One pair of planes for each frame. Only the first is used.
    let n = w.count(36)?;
    w.skip(n)?;
    let s = w.list(n, Stream::floats)?;
    let t = w.list(n, Stream::floats)?;
    w.skip(1)?;
    let first = |planes: Vec<[f32; 4]>| planes.first().copied().unwrap_or_default();
    Ok(Mark {
        faces: faces.into_iter().flatten().collect(),
        planes: [first(s), first(t)],
    })
}
fn streamed_mesh(s: &mut Stream, version: u32, translucent: bool) -> io::Result<Mesh> {
    let frames = [s.size()?, s.size()?];
    let n = s.count(12)?;
    let positions = s.list(n, Stream::floats)?;
    let n = s.count(8)?;
    let uvs = s.list(n, Stream::floats)?;
    let n = s.count(12)?;
    let normals = s.list(n, Stream::floats)?;
    let n = s.count(8)?;
    let primitives = s.list(n, |s| {
        Ok(if version < 18 {
            (s.size()?, s.size()?, s.int()? as u32)
        } else {
            (s.short()?.into(), s.short()?.into(), s.int()? as u32)
        })
    })?;
    let mut primitives = primitives.into_iter();
    let count = s.count(2)?;
    let indices = s.list(count, |s| {
        if version < 18 {
            Ok(s.int()? as u16)
        } else {
            s.short()
        }
    })?;
    let mut all = faces(
        n,
        || Ok(primitives.next().unwrap_or_default()),
        || Ok(indices),
    )?;
    s.skip(2)?;
    if translucent {
        let n = s.count(32)?;
        let clusters = s.list(n, cluster)?;
        for _ in 0..4 {
            let n = s.count(4)?;
            s.skip(n)?;
        }
        s.take(1)?;
        all = sorted(&clusters, all);
    }
    Mesh::new(positions, normals, uvs, frames, all)
}

/// What both layouts have in common, before names and numbers are resolved.
struct Raw {
    version: u32,
    names: Vec<String>,
    nodes: Vec<(usize, Option<usize>)>,
    /// Name, meshes, first mesh and node, or the object for a decal.
    objects: Vec<[usize; 4]>,
    decals: Vec<[usize; 4]>,
    details: Vec<(usize, Option<usize>, usize, f32)>,
    firsts: [Vec<usize>; 2],
    /// Nodes at rest.
    defaults: Vec<(Quaternion, Vector)>,
    keys: Keys,
    records: Vec<Record>,
}
impl Raw {
    fn build(
        mut self,
        radius: f32,
        center: Vector,
        bounds: [Vector; 2],
        meshes: Vec<Option<Mesh>>,
        marks: Vec<Option<Mark>>,
        materials: Vec<Material>,
    ) -> io::Result<Model> {
        let bad = || invalid("bad reference in shape");
        let name = |i: usize| self.names.get(i).cloned().unwrap_or_default();
        let range = |first: usize, n: usize| {
            let end = first.checked_add(n).filter(|end| *end <= meshes.len());
            end.map(|end| first..end).ok_or_else(bad)
        };
        let mut nodes = Vec::new();
        for (i, &(title, parent)) in self.nodes.iter().enumerate() {
            if parent.is_some_and(|parent| parent >= i) {
                return Err(bad());
            }
            let &(rotation, position) = self.defaults.get(i).ok_or_else(bad)?;
            nodes.push(Node {
                name: name(title),
                parent,
                rotation,
                position,
            });
        }
        let mut objects = Vec::new();
        for (i, &[title, n, first, node]) in self.objects.iter().enumerate() {
            objects.push(Object {
                name: name(title),
                node: (node < nodes.len()).then_some(node),
                meshes: range(first, n)?,
                state: *self.keys.states.get(i).ok_or_else(bad)?,
            });
        }
        let mut decals = Vec::new();
        for (i, &[_, n, first, object]) in self.decals.iter().enumerate() {
            if object >= objects.len() {
                return Err(bad());
            }
            decals.push(Decal {
                object,
                meshes: range(first, n)?,
                frame: self.keys.decals.get(i).copied().unwrap_or(-1),
            });
        }
        let ends = |firsts: &[usize], all: usize| -> Vec<Range<usize>> {
            let next = firsts.iter().skip(1).copied().chain([all]);
            let parts = firsts.iter().zip(next);
            parts.map(|(first, next)| *first..next.min(all)).collect()
        };
        let [a, b] = &self.firsts;
        let subshapes = ends(a, objects.len()).into_iter();
        let subshapes = subshapes.zip(ends(b, decals.len()));
        let details = self
            .details
            .iter()
            .filter_map(|&(title, part, level, size)| {
                Some(Detail {
                    name: name(title),
                    subshape: part?,
                    level,
                    size,
                })
            });
        if self.version < 19 {
            // Keys of old files begin with the pose at rest, as their numbers
            // expect.
        } else if self.version < 22 {
            let rest = self.defaults.iter().copied();
            let (turns, places): (Vec<_>, Vec<_>) = rest.unzip();
            self.keys.rotations.splice(..0, turns);
            self.keys.positions.splice(..0, places);
        }
        let known = |i| (i < nodes.len()).then_some(i);
        let mut sequences = Vec::new();
        for record in std::mem::take(&mut self.records) {
            let title = usize::try_from(record.name).map(name).unwrap_or_default();
            let built = record.build(title, &self.keys, known, objects.len(), decals.len());
            sequences.push(built?);
        }
        Ok(Model {
            bounds,
            center,
            radius,
            subshapes: subshapes.map(|(a, b)| [a, b]).collect(),
            details: details.collect(),
            nodes,
            objects,
            decals,
            meshes,
            marks,
            sequences,
            materials,
        })
    }
}

impl Model {
    /// Add the sequences of another file under a name of their own.
    pub fn add_sequences(&mut self, bytes: &[u8], alias: &str) -> io::Result<()> {
        let s = &mut Stream(bytes);
        let version = s.int()? as u32 & 255;
        if !(19..=24).contains(&version) {
            return Err(invalid("unsupported sequence version"));
        }
        let n = s.count(4)?;
        let names = s.list(n, Stream::text)?;
        let map: Vec<_> = names.iter().map(|name| self.find_node(name)).collect();
        let (_, objects) = (s.int()?, s.size()?);
        let mut keys = Keys::default();
        let n = s.count(8)?;
        if version >= 22 {
            keys.rotations = s.list(n, Stream::quaternion)?;
            let n = s.count(12)?;
            keys.positions = s.list(n, Stream::floats)?;
            let n = s.count(4)?;
            keys.uniform = s.list(n, Stream::float)?;
            let n = s.count(12)?;
            keys.aligned = s.list(n, Stream::floats)?;
            let n = s.count(20)?;
            s.take(n * 8)?;
            keys.arbitrary = s.list(n, Stream::floats)?;
        } else {
            let states = s.list(n, |s| Ok((s.quaternion()?, s.floats()?)))?;
            (keys.rotations, keys.positions) = states.into_iter().unzip();
        }
        let n = s.count(20)?;
        keys.ground = s.list(n, Stream::floats)?;
        s.take(n * 8)?;
        let n = s.count(12)?;
        keys.states = s.list(n, Stream::state)?;
        let _ = objects;
        let n = s.count(24)?;
        let records = s.list(n, |s| Ok((s.text()?, record(s, version, false)?)))?;
        let n = s.count(8)?;
        keys.triggers = s.list(n, Stream::trigger)?;
        for (title, record) in records {
            let title = if alias.is_empty() {
                title
            } else {
                alias.into()
            };
            let node = |i: usize| map.get(i).copied().flatten();
            // Objects of the other shape mean nothing here.
            let built = record.build(title, &keys, node, 0, 0)?;
            self.sequences.push(built);
        }
        Ok(())
    }
    pub fn find_node(&self, name: &str) -> Option<usize> {
        let mut nodes = self.nodes.iter();
        nodes.position(|node| node.name.eq_ignore_ascii_case(name))
    }
    pub fn find_sequence(&self, name: &str) -> Option<usize> {
        let mut sequences = self.sequences.iter();
        sequences.position(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// The sequence that shows and hides the parts of another one.
    pub fn find_flash(&self, sequence: usize) -> Option<usize> {
        self.find_sequence(&format!("{}_vis", self.sequences.get(sequence)?.name))
    }

    /// The number of each wheel, its node and the sequence of its spring.
    pub fn wheels(&self) -> Vec<(usize, usize, usize)> {
        const MOST: usize = 8;
        let wheel = |number| {
            let node = self.find_node(&format!("ground{number}"))?;
            let spring = self.find_sequence(&format!("spring{number}"))?;
            Some((number, node, spring))
        };
        (0..MOST).filter_map(wheel).collect()
    }

    /// The model at rest, or with sequences at a part of their length. The
    /// one with the highest priority moves a node. Blends come on top.
    pub fn pose(&self, running: &[(usize, f32)]) -> Pose {
        self.pose_with(running, &[])
    }
    /// The same, but only blends move the nodes that are kept `still`.
    pub fn pose_with(&self, running: &[(usize, f32)], still: &[usize]) -> Pose {
        let running = running.iter().copied();
        let moving = running.clone();
        let moving = moving.filter_map(|(i, at)| Some((self.sequences.get(i)?, at)));
        let mut running: Vec<_> = running
            .filter_map(|(i, at)| {
                let sequence = self.sequences.get(i).filter(|s| s.keys > 0)?;
                Some((sequence, sequence.keys_at(at)))
            })
            .collect();
        running.sort_by_key(|(sequence, _)| (sequence.blend, sequence.priority));
        let rest = |node: &Node| Transform {
            position: node.position,
            rotation: matrix::from_quaternion(node.rotation),
        };
        let mut local: Vec<_> = self.nodes.iter().map(rest).collect();
        let mut materials = Vec::new();
        for (sequence, at) in moving.clone() {
            for moved in &sequence.moves {
                local[moved.node] = moved.at(at);
            }
            for swap in &sequence.swaps {
                let key = swap.keys.iter().rfind(|(from, _)| *from <= at);
                materials.extend(key.map(|(_, new)| (swap.material, *new)));
            }
        }
        let mut scales = vec![[1.; 3]; local.len()];
        let mut objects: Vec<_> = self.objects.iter().map(|o| o.state).collect();
        for (sequence, at) in moving {
            for shown in &sequence.shows {
                let state = &mut objects[shown.object];
                for (_, visible, frame) in shown.keys.iter().filter(|key| key.0 <= at) {
                    state.visible = visible.map_or(state.visible, |is| f32::from(u8::from(is)));
                    state.frame = frame.unwrap_or(state.frame);
                    state.uv_frame = state.frame;
                }
            }
        }
        let mut decals: Vec<_> = self.decals.iter().map(|d| d.frame).collect();
        for (sequence, at) in &running {
            let turns = sequence.rotations.iter().map(|t| {
                let q = turn_between(at.of(&t.keys), at.part);
                (t.target, matrix::from_quaternion(q))
            });
            let places = sequence.positions.iter();
            let places = places.map(|t| (t.target, between(at.of(&t.keys), at.part)));
            if sequence.blend {
                let nothing = Transform {
                    position: [0.; 3],
                    rotation: matrix::IDENTITY,
                };
                let mut added = vec![None; local.len()];
                for (node, rotation) in turns {
                    added[node].get_or_insert(nothing).rotation = rotation;
                }
                for (node, position) in places {
                    added[node].get_or_insert(nothing).position = position;
                }
                for (node, added) in local.iter_mut().zip(added) {
                    if let Some(added) = added {
                        *node = node.then(added);
                    }
                }
            } else {
                for (node, rotation) in turns.filter(|(node, _)| !still.contains(node)) {
                    local[node].rotation = rotation;
                }
                for (node, position) in places.filter(|(node, _)| !still.contains(node)) {
                    local[node].position = position;
                }
            }
            for track in &sequence.scales {
                scales[track.target] = between(at.of(&track.keys), at.part);
            }
            for (track, [visible, frame, uv]) in &sequence.states {
                let state = &mut objects[track.target];
                let [a, b] = at.of(&track.keys);
                if *visible {
                    state.visible = a.visible + (b.visible - a.visible) * at.part;
                }
                if *frame {
                    state.frame = a.frame;
                }
                if *uv {
                    state.uv_frame = a.uv_frame;
                }
            }
            for track in &sequence.decals {
                decals[track.target] = at.of(&track.keys)[0];
            }
        }
        let mut nodes: Vec<Transform> = Vec::new();
        for (node, own) in self.nodes.iter().zip(local) {
            let parent = node.parent.map(|parent| nodes[parent]);
            nodes.push(parent.map_or(own, |parent| parent.then(own)));
        }
        Pose {
            nodes,
            materials,
            scales,
            objects,
            decals,
        }
    }
    /// Triangles that stop things, in the space of the shape.
    pub fn hull(&self) -> Vec<[Vector; 3]> {
        self.collision(usize::MAX)
    }
    /// Triangles of the first collision details.
    pub fn collision(&self, details: usize) -> Vec<[Vector; 3]> {
        let pose = self.pose(&[]);
        let mut triangles = Vec::new();
        for detail in self
            .details
            .iter()
            .filter(|d| d.size < 0. && d.subshape == 0)
            .take(details)
        {
            let Some([objects, _]) = self.subshapes.first() else {
                continue;
            };
            for object in &self.objects[objects.clone()] {
                let index = object.meshes.clone().nth(detail.level);
                let Some(mesh) = index.and_then(|i| self.meshes[i].as_ref()) else {
                    continue;
                };
                let place = |i: u16| {
                    let point = mesh.positions[usize::from(i)];
                    object
                        .node
                        .map_or(point, |node| pose.nodes[node].point(point))
                };
                // Files list corners the other way round.
                triangles.extend(mesh.faces.iter().map(|face| {
                    let [a, b, c] = face.corners.map(place);
                    [c, b, a]
                }));
            }
        }
        triangles
    }
}

/// Two neighbouring keys and the way between them.
struct At {
    keys: [usize; 2],
    part: f32,
}
impl At {
    fn of<T: Copy>(&self, keys: &[T]) -> [T; 2] {
        self.keys.map(|i| keys[i])
    }
}
impl Sequence {
    /// The last key of a cycle leads back to the first.
    fn keys_at(&self, at: f32) -> At {
        let last = self.keys - 1;
        let steps = if self.cyclic { self.keys } else { last };
        let place = at.clamp(0., 1.) * steps as f32;
        let first = (place as usize).min(last);
        let next = if first < last {
            first + 1
        } else if self.cyclic {
            0
        } else {
            last
        };
        At {
            keys: [first, next],
            part: (place - first as f32).clamp(0., 1.),
        }
    }
}
fn between([a, b]: [Vector; 2], part: f32) -> Vector {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part)
}
fn turn_between([a, b]: [Quaternion; 2], part: f32) -> Quaternion {
    let dot: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
    let side = if dot < 0. { -1. } else { 1. };
    std::array::from_fn(|i| a[i] + (b[i] * side - a[i]) * part)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{install, vfs::Vfs};
    use std::path::Path;

    fn files() -> Vfs {
        let root = Path::new(crate::ROOT);
        let game = install::game_data(&root.join(crate::INSTALLER), &root.join("cache")).unwrap();
        Vfs::open(&game, &root.join("cache/nobody")).unwrap()
    }
    fn all(files: &mut Vfs, pattern: &str) -> Vec<String> {
        let first = files.find_first(pattern);
        let rest = std::iter::from_fn(|| files.find_next());
        first.into_iter().chain(rest).collect()
    }

    /// Every part of a file is followed by a number that must match, so a file
    /// that loads was read in step to its end.
    #[test]
    #[ignore = "requires the local installer"]
    fn every_shape_and_sequence_loads() {
        let mut files = files();
        let mut unusable = Vec::new();
        let (mut shapes, mut sequences) = (0, 0);
        for path in all(&mut files, "shapes/*.dts") {
            let Ok(model) = Model::read(&files.read(&path).unwrap()) else {
                unusable.push(path);
                continue;
            };
            shapes += 1;
            sequences += model.sequences.len();
            for i in 0..model.sequences.len() {
                for at in [0., 0.3, 1.] {
                    model.pose(&[(i, at)]);
                }
            }
        }
        assert_eq!((shapes, sequences), (243, 328));
        let mut man = Model::read(&files.read("shapes/light_male.dts").unwrap()).unwrap();
        for path in all(&mut files, "shapes/*.dsq") {
            let bytes = files.read(&path).unwrap();
            if bytes.is_empty() {
                unusable.push(path);
                continue;
            }
            man.add_sequences(&bytes, "")
                .unwrap_or_else(|e| panic!("{path}: {e}"));
        }
        // These two are empty.
        assert_eq!(
            unusable,
            ["shapes/xorg2.dts", "shapes/medium_male_dieslump.dsq"]
        );
    }
    /// The hand moves up when the arm looks up.
    #[test]
    #[ignore = "requires the local installer"]
    fn sequences_move_named_nodes() {
        let files = files();
        let mut man = Model::read(&files.read("shapes/light_male.dts").unwrap()).unwrap();
        for (file, name) in [("root", "root"), ("lookde", "look"), ("forward", "run")] {
            let file = format!("shapes/light_male_{file}.dsq");
            man.add_sequences(&files.read(&file).unwrap(), name)
                .unwrap();
        }
        let [root, look, run] = ["root", "look", "run"].map(|n| man.find_sequence(n).unwrap());
        let hand = man.find_node("mount0").unwrap();
        let aim = |at: f32| man.pose(&[(look, at), (root, 0.)]).nodes[hand];
        let rise = |at| matrix::apply(aim(at).rotation, [0., 1., 0.])[2];
        assert!(rise(0.) > 0.9 && rise(0.5).abs() < 0.01 && rise(1.) < -0.9);
        let [x, y, _] = man.sequences[run].travel;
        assert!(x.abs() < 0.01 && y > 3.5, "{x} {y}");
    }
}
