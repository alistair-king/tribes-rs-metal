//! Rigid deployment sequences in DTS 22 and 23. Channel sets span multiple
//! words on the vehicle, with a separate base key for each kind of channel.
pub(crate) mod rig;
use super::{
    armour::{blend, compose},
    invalid, io,
    launcher::{inverse, world},
    rotate, Node, Shape, Stream,
};
use std::collections::BTreeMap;

pub(crate) struct Clip {
    pub(super) duration: f32,
    pub(super) frames: Vec<Vec<Node>>,
    slots: BTreeMap<usize, usize>,
}
pub(crate) struct Track {
    base: usize,
    pub mounts: BTreeMap<usize, usize>,
    pub parent: Option<usize>,
    duration: f32,
    origin: [f32; 3],
    keys: Vec<Vec<[f32; 8]>>,
}
pub(super) fn mask(s: &mut Stream, count: usize) -> io::Result<Vec<usize>> {
    s.skip(1)?;
    let words = s.u32()?;
    if words > count.div_ceil(32) {
        return Err(invalid("deployment channel mask"));
    }
    let mut ids = Vec::new();
    for i in 0..words {
        let word = s.u32()?;
        for bit in 0..32 {
            if word & (1 << bit) != 0 {
                let id = i * 32 + bit;
                if id >= count {
                    return Err(invalid("deployment channel index"));
                }
                ids.push(id);
            }
        }
    }
    Ok(ids)
}

// Nodes are decoded parent first. An unchanged local transform cancels
// against its inverse in the bind pose, including for mounted children.
fn rigid_groups(nodes: &[Node], animated: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut groups = Vec::with_capacity(nodes.len());
    for (i, n) in nodes.iter().enumerate() {
        groups.push(if animated(i) || n.parent >= i {
            i
        } else {
            groups[n.parent]
        });
    }
    groups
}

impl Clip {
    pub(super) fn read(
        sequence: &[u8],
        strings: &[u8],
        nodes: &[Node],
        mut rot: Stream,
        mut trans: Stream,
        mut tail: Stream,
    ) -> io::Result<Self> {
        let start = strings
            .windows(12)
            .position(|s| s == b"Shape\0Start\0")
            .ok_or_else(|| invalid("deployment names"))?;
        let first = nodes
            .first()
            .ok_or_else(|| invalid("deployment nodes"))?
            .name_index;
        let count = tail.u32()?;
        if count > 64 {
            return Err(invalid("deployment sequence count"));
        }
        for _ in 0..count {
            let name = tail
                .u32()?
                .checked_sub(first)
                .ok_or_else(|| invalid("deployment name"))?;
            let flags = tail.u32()?;
            let additive = flags & 8 != 0;
            let frames = tail.u32()?;
            let [duration] = tail.floats()?;
            tail.skip(3)?;
            let r = tail.u32()?;
            let t = tail.u32()?;
            tail.skip(6)?;
            if !strings[start..]
                .split(|b| *b == 0)
                .nth(name)
                .is_some_and(|s| s.eq_ignore_ascii_case(sequence))
            {
                for _ in 0..8 {
                    tail.skip(1)?;
                    let words = tail.u32()?;
                    tail.skip(words)?;
                }
                continue;
            }
            if !(1..=512).contains(&frames) || duration <= 0. {
                return Err(invalid(&format!(
                    "deployment duration {sequence:?} {frames} {duration}"
                )));
            }
            let mut initial = nodes.to_vec();
            if additive {
                // A blend sequence stores local deltas. Unkeyed components
                // must be identity before composing with the bind transform.
                for n in &mut initial {
                    n.offset = [0.; 3];
                    n.q = [0., 0., 0., 1.];
                }
            }
            let mut poses = vec![initial; frames];
            // Some exporters (ext_flagstand.dts) include a trailing
            // sentinel in a full mask. Only accept it if the remaining
            // stream has exactly one channel per actual node.
            let channels = |tail: &mut Stream,
                            remaining: usize,
                            stride: usize|
             -> io::Result<Vec<usize>> {
                let mut ids = mask(tail, nodes.len() + 1)?;
                if ids.last() == Some(&nodes.len()) {
                    if ids.len() != nodes.len() + 1 || remaining != nodes.len() * frames * stride {
                        return Err(invalid("invalid trailing animation channel"));
                    }
                    ids.pop();
                }
                Ok(ids)
            };
            rot.skip(r * 2)?;
            trans.skip(t * 3)?;
            for node in channels(&mut tail, rot.0.len(), 8)? {
                for pose in &mut poses {
                    for q in &mut pose[node].q {
                        *q = rot.u16()? as i16 as f32 / 32767.;
                    }
                }
            }
            for node in channels(&mut tail, trans.0.len(), 12)? {
                for pose in &mut poses {
                    pose[node].offset = trans.floats()?;
                }
            }
            if additive {
                for pose in &mut poses {
                    for (n, &bind) in pose.iter_mut().zip(nodes) {
                        *n = compose(bind, *n)?;
                    }
                }
            }
            // Cyclic ambient clips include the interval from the final key
            // back to the first. Keep the ordinary one-shot track sampler.
            if flags & 16 != 0 && sequence.eq_ignore_ascii_case(b"ambient") {
                poses.push(poses[0].clone());
            }
            let names: Vec<_> = strings[start..].split(|b| *b == 0).collect();
            let mut slots = BTreeMap::new();
            for (i, n) in nodes.iter().enumerate() {
                let Some(name) = n
                    .name_index
                    .checked_sub(first)
                    .and_then(|idx| names.get(idx))
                else {
                    continue;
                };
                if let Some(slot) = std::str::from_utf8(name).ok().and_then(|s| {
                    s.to_ascii_lowercase()
                        .strip_prefix("mount")?
                        .parse::<usize>()
                        .ok()
                }) {
                    slots.insert(slot, i);
                }
            }
            return Ok(Self {
                slots,
                duration,
                frames: poses,
            });
        }
        Err(invalid("missing rigid animation track"))
    }
    pub(super) fn rigid_groups(&mut self, nodes: &[Node]) -> Vec<usize> {
        let groups = rigid_groups(nodes, |i| {
            self.frames
                .iter()
                .any(|p| p[i].offset != nodes[i].offset || p[i].q != nodes[i].q)
        });
        for node in self.slots.values_mut() {
            *node = groups[*node]
        }
        groups
    }
    pub(super) fn bind(
        &self,
        shape: &Shape,
        nodes: &[Node],
        groups: &BTreeMap<usize, usize>,
        base: usize,
    ) -> io::Result<Track> {
        let mut groups = groups.clone();
        let mut mounts = BTreeMap::new();
        for (&slot, &node) in &self.slots {
            let i = groups.len();
            mounts.insert(slot, base + *groups.entry(node).or_insert(i));
        }
        if shape.scale.iter().any(|v| !v.is_finite() || *v <= 0.) || base + groups.len() > 120 {
            return Err(invalid(&format!(
                "deployment transform limits {} {:?} {}",
                shape.file,
                shape.scale,
                base + groups.len()
            )));
        }
        let root = Node {
            q: shape.rotation,
            offset: [0.; 3],
            parent: u32::MAX as usize,
            name_index: 0,
        };
        let mut keys = vec![Vec::new(); groups.len()];
        for (&joint, &group) in &groups {
            let bind = inverse(world(nodes, joint)?);
            for pose in &self.frames {
                let mut delta = compose(world(pose, joint)?, bind)?;
                // Static vertices already include local scale. A rigid delta survives
                // that scale only when rotation never mixes differently scaled axes.
                if shape.scale != [1.; 3] {
                    for axis in 0..3 {
                        let mut basis = [0.; 3];
                        basis[axis] = 1.;
                        let rotated = rotate(delta.q, basis);
                        if rotated
                            .iter()
                            .enumerate()
                            .any(|(i, v)| (v * (shape.scale[i] - shape.scale[axis])).abs() > 1e-5)
                        {
                            return Err(invalid("deployment would shear scaled geometry"));
                        }
                        delta.offset[axis] *= shape.scale[axis];
                    }
                }
                let n = compose(compose(root, delta)?, inverse(root))?;
                let [a, b, c, d] = n.q;
                let [x, y, z] = n.offset;
                keys[group].push([a, b, c, d, x, y, z, 0.]);
            }
        }
        Ok(Track {
            mounts,
            parent: None,
            base,
            keys,
            duration: self.duration,
            origin: shape.position,
        })
    }
}

impl Track {
    pub fn stationary(base: usize) -> io::Result<Self> {
        if base >= 120 {
            return Err(invalid("too many vehicle transforms"));
        }
        Ok(Self {
            base,
            mounts: Default::default(),
            parent: None,
            duration: 1.,
            origin: [0.; 3],
            keys: vec![vec![[0., 0., 0., 1., 0., 0., 0., 0.]]],
        })
    }
    pub fn translate(
        &self,
        out: &mut [[f32; 8]; 120],
        crate::collision::V(x, y, z): crate::collision::V,
    ) {
        for key in &mut out[self.base..self.end()] {
            key[4] += x;
            key[5] += y;
            key[6] += z;
        }
    }
    pub fn duration_ms(&self) -> u32 {
        (self.duration * 1000.).round().max(1.) as u32
    }
    pub fn start(&self) -> usize {
        self.base
    }
    pub fn end(&self) -> usize {
        self.base + self.keys.len()
    }
    pub fn sample(&self, ms: u32, hidden: bool, out: &mut [[f32; 8]; 120]) {
        let t = (ms as f32 / self.duration_ms() as f32).min(1.);
        let parent = self.parent.map(|i| out[i]);
        for (dst, keys) in out[self.base..self.end()].iter_mut().zip(&self.keys) {
            let frame = t * (keys.len() - 1) as f32;
            let i = frame as usize;
            let mut key = blend(keys[i], keys[(i + 1).min(keys.len() - 1)], frame.fract());
            // Apply rotation about the vehicle after interpolation, avoiding
            // world-space drift when the map origin is far from the pad.
            let p = rotate([key[0], key[1], key[2], key[3]], self.origin);
            for j in 0..3 {
                key[j + 4] += self.origin[j] - p[j];
            }
            key[7] = if hidden { -1. } else { 1. };
            if let Some(mount) = parent {
                let node = |[a, b, c, d, x, y, z, _]: [f32; 8]| Node {
                    q: [a, b, c, d],
                    offset: [x, y, z],
                    name_index: 0,
                    parent: u32::MAX as usize,
                };
                // Both poses are normalized at load time and on interpolation.
                let attached = compose(node(mount), node(key)).expect("validated mount pose");
                key[..4].copy_from_slice(&attached.q);
                key[4..7].copy_from_slice(&attached.offset);
                if mount[7] < 0. {
                    key[7] = -1.;
                }
            }
            *dst = key;
        }
    }
}
#[test]
fn channel_sets_cross_word_boundaries() {
    let words = [0u32, 2, 1 << 31, 5].map(u32::to_le_bytes).concat();
    assert_eq!(mask(&mut Stream(&words), 35).unwrap(), vec![31, 32, 34]);
    assert!(mask(&mut Stream(&words), 34).is_err());
    assert!(mask(&mut Stream(&words[..15]), 35).is_err());
}

#[test]
fn blend_keys_preserve_the_resting_mount() {
    let bind = Node {
        q: [0., 0., 0., 1.],
        offset: [2., -8., 3.],
        parent: u32::MAX as usize,
        name_index: 0,
    };
    // One two-frame sequence, no rotations and one translation channel.
    let tail = [
        1u32,
        2,
        8,
        2,
        1f32.to_bits(),
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        1,
        1,
    ]
    .map(u32::to_le_bytes)
    .concat();
    let translations = [0f32, 0., 0., 0., 1., 0.].map(f32::to_le_bytes).concat();
    let clip = Clip::read(
        b"Deploy",
        b"Shape\0Start\0Deploy\0",
        &[bind],
        Stream(&[]),
        Stream(&translations),
        Stream(&tail),
    )
    .unwrap();
    assert_eq!(clip.frames[0][0].offset, bind.offset);
    assert_eq!(clip.frames[1][0].offset, [2., -7., 3.]);
}
