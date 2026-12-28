//! Shapes of the first game.
use super::*;
use crate::first::{materials, stored};

/// One mesh on one node.
struct Item {
    name: usize,
    mesh: usize,
    node: usize,
    size: [Vector; 3],
    offset: Vector,
    hidden: bool,
    /// Its parts in sequences.
    parts: Range<usize>,
}
const NAME: usize = 24;
/// What a key says about an object, once its flags are at the lowest bits.
const FRAME: u32 = 1;
const VISIBILITY: u32 = 4;
const IS_VISIBLE: u32 = 8;

pub(super) fn read(bytes: &[u8]) -> io::Result<Model> {
    let bad = || invalid("bad reference in shape");
    let (version, body, _) = stored(bytes, "TS::Shape")?;
    if !(5..=8).contains(&version) {
        return Err(invalid("unsupported shape version"));
    }
    // From version 8 on most numbers are short.
    let short = version > 7;
    let s = &mut Stream(body);
    let [nodes, sequences, parts, keys, places] = [
        s.count(1)?,
        s.count(1)?,
        s.count(1)?,
        s.count(1)?,
        s.count(1)?,
    ];
    let [names, objects, details, meshes, changes, moments] = [
        s.count(1)?,
        s.count(1)?,
        s.count(1)?,
        s.count(1)?,
        s.count(1)?,
        s.count(1)?,
    ];
    let (radius, center) = (s.float()?, s.floats()?);
    let bounds = if short {
        [s.floats()?, s.floats()?]
    } else {
        [center.map(|n: f32| n - radius), center.map(|n| n + radius)]
    };
    let number = |s: &mut Stream| {
        if short {
            Ok(i32::from(s.short()? as i16))
        } else {
            s.int()
        }
    };
    // Those of big shapes only fit without a sign.
    let size = |s: &mut Stream| {
        if short {
            Ok(s.short()?.into())
        } else {
            s.size()
        }
    };
    let index = |n: i32| usize::try_from(n).map_err(|_| bad());
    let nodes = s.list(nodes, |s| {
        let [name, parent, count, first, place] =
            [number(s)?, number(s)?, number(s)?, number(s)?, number(s)?];
        // Its parts in sequences. Without any, the first one means nothing.
        let parts = match index(count)? {
            0 => 0..0,
            count => index(first)?..index(first)? + count,
        };
        let parent = usize::try_from(parent).ok();
        Ok((index(name)?, parent, index(place)?, parts))
    })?;
    let sequences = s.list(sequences, |s| {
        let (name, cyclic, duration) = (s.size()?, s.int()? != 0, s.float()?);
        s.skip(1)?; // which one counts more
        let marks = (s.size()?, s.size()?);
        let (count, first) = (s.size()?, s.int()?);
        // Its parts for materials.
        let parts = match count {
            0 => 0..0,
            count => index(first)?..index(first)? + count,
        };
        Ok((name, cyclic, duration, marks, parts))
    })?;
    // The sequence, how many keys there are, and the first one.
    let parts = s.list(parts, |s| Ok([size(s)?, size(s)?, size(s)?]))?;
    let keys = s.list(keys, |s| {
        // Some have no real time.
        let at = f32::from_bits(s.int()? as u32);
        let at = if at.is_finite() { at } else { 0. };
        let place = size(s)?;
        // For objects also a material, and in the upper four bits what counts.
        let more: u32 = if short {
            u32::from(s.short()?) << 16
        } else {
            s.int()? as u32
        };
        let material = if short {
            more >> 16 & 0xfff
        } else {
            more & 0xfff_ffff
        };
        Ok((at, place, more >> 28, material as usize))
    })?;
    let places = s.list(places, |s| {
        let turn = if version < 7 {
            s.floats()?
        } else {
            s.quaternion()?
        };
        let position: Vector = s.floats()?;
        if !short {
            s.skip(3)?; // the size, which is always 1
        }
        Ok((turn, position))
    })?;
    let names = s.list(names, |s| {
        let name = s.take(NAME)?.split(|byte| *byte == 0).next();
        Ok(String::from_utf8_lossy(name.unwrap_or_default()).into_owned())
    })?;
    let items = s.list(objects, |s| {
        let (name, flags) = (s.short()?.into(), s.short()?);
        let mesh = s.size()?;
        let node = if short {
            let node = s.short()?;
            s.take(2)?;
            node.into()
        } else {
            let node = s.size()?;
            s.skip(1)?;
            node
        };
        let mut size = matrix::IDENTITY;
        if !short {
            size = [s.floats()?, s.floats()?, s.floats()?];
        }
        let offset = s.floats()?;
        let [count, first] = [number(s)?, number(s)?];
        let parts = match index(count)? {
            0 => 0..0,
            count => index(first)?..index(first)? + count,
        };
        Ok(Item {
            name,
            mesh,
            node,
            size,
            offset,
            hidden: flags & 1 != 0,
            parts,
        })
    })?;
    let details = s.list(details, |s| Ok((s.size()?, s.float()?)))?;
    s.skip(
        changes
            * if version < 7 {
                15
            } else if short {
                10
            } else {
                13
            },
    )?;
    // Those that count backwards don't differ for the feet.
    let moments = s.list(moments, |s| Ok((s.float()?.abs(), s.int()? as u32)))?;
    s.skip(1)?; // the number of materials that skins don't replace
    let always = if version > 5 { s.index()? } else { None };
    let mut read = Vec::new();
    for _ in 0..meshes {
        let (mesh, rest) = mesh(s.0)?;
        read.push(mesh);
        s.0 = rest;
    }
    let materials = match s.int()? {
        0 => Vec::new(),
        _ => materials::read(s.0)?.0,
    };

    let mut model = Model {
        bounds,
        center,
        radius,
        nodes: Vec::new(),
        objects: Vec::new(),
        decals: Vec::new(),
        details: Vec::new(),
        subshapes: Vec::new(),
        meshes: Vec::new(),
        marks: Vec::new(),
        sequences: Vec::new(),
        materials,
    };
    let name = |i: usize| names.get(i).cloned().unwrap_or_default();
    for (i, &(title, parent, place, _)) in nodes.iter().enumerate() {
        let &(rotation, position) = places.get(place).ok_or_else(bad)?;
        if parent.is_some_and(|parent| parent >= i) {
            return Err(bad());
        }
        model.nodes.push(Node {
            name: name(title),
            parent,
            rotation,
            position,
        });
    }
    model.sequences = sequences
        .iter()
        .map(|&(title, cyclic, duration, (first, count), _)| Sequence {
            name: name(title),
            duration,
            cyclic,
            blend: false,
            priority: 0,
            keys: 0,
            rotations: Vec::new(),
            positions: Vec::new(),
            scales: Vec::new(),
            states: Vec::new(),
            decals: Vec::new(),
            travel: [0.; 3],
            moments: moments.iter().skip(first).take(count).copied().collect(),
            moves: Vec::new(),
            shows: Vec::new(),
            swaps: Vec::new(),
        })
        .collect();
    for (node, (.., own)) in nodes.iter().enumerate() {
        for part in parts.get(own.clone()).ok_or_else(bad)? {
            let [sequence, count, first] = *part;
            let keys = keys.get(first..first + count).ok_or_else(bad)?;
            let keys = keys.iter().map(|&(at, place, ..)| {
                let &(rotation, position) = places.get(place).ok_or_else(bad)?;
                Ok((at, rotation, position))
            });
            let keys: Vec<_> = keys.collect::<io::Result<_>>()?;
            let sequence = model.sequences.get_mut(sequence);
            let sequence = sequence.ok_or_else(bad)?;
            let (Some(start), Some(end)) = (keys.first(), keys.last()) else {
                continue;
            };
            // The first node is the box around the shape. It only moves over
            // the ground, and takes everything with it.
            if node == 0 {
                sequence.travel = std::array::from_fn(|i| end.2[i] - start.2[i]);
            } else {
                sequence.moves.push(KeyedMove { node, keys });
            }
        }
    }
    for (sequence, (.., own)) in model.sequences.iter_mut().zip(&sequences) {
        for part in parts.get(own.clone()).ok_or_else(bad)? {
            let [_, count, first] = *part;
            let keys = keys.get(first..first + count).ok_or_else(bad)?;
            let Some(&(.., material)) = keys.first() else {
                continue;
            };
            let keys = keys.iter().map(|&(at, new, ..)| (at, new)).collect();
            sequence.swaps.push(Swap { material, keys });
        }
    }
    // Each level of detail is what hangs on a node of its own. Some parts are
    // there in every one.
    let hangs_on = |mut node: usize, on: Option<usize>| loop {
        if Some(node) == on {
            return true;
        }
        match nodes.get(node).and_then(|(_, parent, ..)| *parent) {
            Some(parent) => node = parent,
            None => return false,
        }
    };
    for (root, size) in details {
        let first = model.objects.len();
        for item in &items {
            if !hangs_on(item.node, Some(root)) && !hangs_on(item.node, always) {
                continue;
            }
            let mesh = read.get(item.mesh).ok_or_else(bad)?;
            let at = model.meshes.len();
            model.meshes.push(Some(mesh.moved(item)));
            model.marks.push(None);
            for part in parts.get(item.parts.clone()).ok_or_else(bad)? {
                let [sequence, count, first] = *part;
                let keys = keys.get(first..first + count).ok_or_else(bad)?;
                let keys = keys.iter().map(|&(at, frame, flags, _)| {
                    let visible = (flags & VISIBILITY != 0).then_some(flags & IS_VISIBLE != 0);
                    (at, visible, (flags & FRAME != 0).then_some(frame))
                });
                let sequence = model.sequences.get_mut(sequence);
                sequence.ok_or_else(bad)?.shows.push(KeyedState {
                    object: model.objects.len(),
                    keys: keys.collect(),
                });
            }
            model.objects.push(Object {
                name: name(item.name),
                node: Some(item.node),
                meshes: at..at + 1,
                state: State {
                    visible: f32::from(u8::from(!item.hidden)),
                    frame: 0,
                    uv_frame: 0,
                },
            });
        }
        model.details.push(Detail {
            name: nodes.get(root).map(|node| name(node.0)).unwrap_or_default(),
            subshape: model.subshapes.len(),
            level: 0,
            size,
        });
        model.subshapes.push([first..model.objects.len(), 0..0]);
    }
    if items.iter().any(|item| item.node >= nodes.len()) {
        return Err(bad());
    }
    Ok(model)
}

impl Mesh {
    /// Where an object has it, seen from its node.
    fn moved(&self, item: &Item) -> Mesh {
        let place = |p: &Vector| matrix::add(matrix::apply(item.size, *p), item.offset);
        Mesh {
            positions: self.positions.iter().map(place).collect(),
            normals: self.normals.clone(),
            uvs: self.uvs.clone(),
            faces: self.faces.clone(),
            ..*self
        }
    }
}

/// The first mesh, and what follows it.
fn mesh(bytes: &[u8]) -> io::Result<(Mesh, &[u8])> {
    let (version, body, rest) = stored(bytes, "TS::CelAnimMesh")?;
    if !(2..=3).contains(&version) {
        return Err(invalid("unsupported mesh in shape"));
    }
    let s = &mut Stream(body);
    let [vertices, frame, uvs, faces, frames, uv_frame] = [
        s.count(4)?,
        s.size()?,
        s.count(8)?,
        s.count(28)?,
        s.count(4)?,
        // Not filled in if there are none.
        s.index()?.unwrap_or(0),
    ];
    let whole: [Vector; 2] = if version < 3 {
        [s.floats()?, s.floats()?]
    } else {
        Default::default()
    };
    s.float()?; // the radius
    let vertices = s.take(vertices * 4)?.as_chunks::<4>().0;
    let mut uvs = s.list(uvs, Stream::floats)?;
    let mut uv_frame = uv_frame;
    if uvs.is_empty() {
        (uvs, uv_frame) = (vec![[0.; 2]], 1);
    }
    let bad = || invalid("bad vertex in shape");
    // Positions and pictures have corners of their own, which can only be
    // shared if both are the same.
    let faces = s.list(faces, |s| {
        let mut corners = [(0, 0); 3];
        for corner in &mut corners {
            // Without a picture there is no place in it.
            *corner = (s.size()?, s.index()?.unwrap_or(0));
        }
        Ok((corners, s.index()?))
    })?;
    let frames = s.list(frames, |s| {
        let first = s.size()?;
        let [size, origin] = if version < 3 {
            whole
        } else {
            [s.floats()?, s.floats()?]
        };
        let packed = vertices.get(first..).and_then(|v| v.get(..frame));
        let place = |v: &[u8; 4]| std::array::from_fn(|i| f32::from(v[i]) * size[i] + origin[i]);
        Ok(packed
            .ok_or_else(bad)?
            .iter()
            .map(place)
            .collect::<Vec<Vector>>())
    })?;
    let mut pairs: Vec<_> = faces.iter().flat_map(|(corners, _)| *corners).collect();
    pairs.sort_unstable();
    pairs.dedup();
    if pairs.iter().any(|(at, _)| *at >= frame) || pairs.len() > usize::from(u16::MAX) {
        return Err(bad());
    }
    let mut mesh = Mesh {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        frame: pairs.len(),
        uv_frame: pairs.len(),
        faces: Vec::new(),
    };
    for positions in &frames {
        let normals = normals(positions, &faces);
        mesh.positions
            .extend(pairs.iter().map(|(at, _)| positions[*at]));
        mesh.normals
            .extend(pairs.iter().map(|(at, _)| normals[*at]));
    }
    for uvs in uvs.chunks_exact(uv_frame.max(1)) {
        for (_, uv) in &pairs {
            mesh.uvs.push(*uvs.get(*uv).ok_or_else(bad)?);
        }
    }
    for (corners, material) in faces {
        let corners = corners.map(|pair| pairs.binary_search(&pair).unwrap_or_default() as u16);
        mesh.faces.push(Face { corners, material });
    }
    Ok((mesh, rest))
}
/// A position and a place in the picture for each corner, and the material.
type Corners = ([(usize, usize); 3], Option<usize>);
/// The files name normals by their number in a table of the program. The faces
/// around a corner give nearly the same.
fn normals(positions: &[Vector], faces: &[Corners]) -> Vec<Vector> {
    let mut sums = vec![[0.; 3]; positions.len()];
    for (corners, _) in faces {
        let [a, b, c] = corners.map(|(at, _)| positions[at]);
        let [u, v]: [Vector; 2] = [b, c].map(|p| std::array::from_fn(|i| p[i] - a[i]));
        // Seen from the front, corners go round to the right.
        let normal = [
            v[1] * u[2] - v[2] * u[1],
            v[2] * u[0] - v[0] * u[2],
            v[0] * u[1] - v[1] * u[0],
        ];
        for (at, _) in corners {
            sums[*at] = matrix::add(sums[*at], normal);
        }
    }
    let unit = |v: Vector| {
        let length = v.iter().map(|n| n * n).sum::<f32>().sqrt();
        v.map(|n| n / length.max(1e-9))
    };
    sums.into_iter().map(unit).collect()
}
