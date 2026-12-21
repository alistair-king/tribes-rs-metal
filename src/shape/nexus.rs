//! DTS 22 Nexus visibility keys share the rigid scene buffer with ambient
//! rotation. Append initially hidden objects only after collision construction.
use super::*;
#[derive(Default, Clone, Copy)]
pub(crate) struct Thread {
    pub sequence: Sequence,
    pub started: u64,
    pub reverse: bool,
}
#[derive(Default, Clone, Copy, PartialEq)]
pub(crate) enum Sequence {
    #[default]
    Stopped,
    Ambient,
    Transition,
    Flash,
}
#[derive(Default)]
struct Visibility {
    duration: u32,
    channels: BTreeMap<usize, Vec<f32>>,
}
pub(super) struct Clips {
    initial: BTreeMap<usize, f32>,
    sequences: [Visibility; 3],
}
impl Clips {
    pub(super) fn read(
        strings: &[u8],
        nodes: &[Node],
        parts: &[(usize, usize)],
        states: Stream,
        mut tail: Stream,
    ) -> io::Result<Self> {
        let start = strings
            .windows(12)
            .position(|s| s == b"Shape\0Start\0")
            .ok_or_else(|| invalid("missing Nexus names"))?;
        let first = nodes
            .first()
            .ok_or_else(|| invalid("missing Nexus nodes"))?
            .name_index;
        let read = |index: usize| -> io::Result<f32> {
            let mut src = Stream(states.0);
            src.skip(3 * index)?;
            let [value] = src.floats()?;
            if !(0. ..=1.).contains(&value) {
                return Err(invalid("Nexus visibility key"));
            }
            Ok(value)
        };
        let mut initial = BTreeMap::new();
        for (index, &(_, node)) in parts.iter().enumerate() {
            if node >= nodes.len() || initial.insert(node, read(index)?).is_some() {
                return Err(invalid("Nexus object node"));
            }
        }
        let mut sequences: [Visibility; 3] = Default::default();
        if tail.u32()? != sequences.len() {
            return Err(invalid("Nexus sequences"));
        }
        for _ in 0..sequences.len() {
            let name = tail
                .u32()?
                .checked_sub(first)
                .and_then(|i| strings[start..].split(|b| *b == 0).nth(i))
                .ok_or_else(|| invalid("Nexus sequence name"))?;
            let index = ["ambient", "transition", "flash"]
                .iter()
                .position(|s| name.eq_ignore_ascii_case(s.as_bytes()))
                .ok_or_else(|| invalid("unknown Nexus sequence"))?;
            let clip = &mut sequences[index];
            let cyclic = tail.u32()? & 16 != 0;
            let frames = tail.u32()?;
            let [seconds] = tail.floats()?;
            if !(2..=512).contains(&frames)
                || !(0.001..=60.).contains(&seconds)
                || clip.duration != 0
            {
                return Err(invalid("invalid Nexus duration"));
            }
            clip.duration = (seconds * 1000.).round() as u32;
            tail.skip(6)?;
            let mut base = tail.u32()?;
            tail.skip(4)?;
            for mask in 0..8 {
                if mask == 5 {
                    for object in deploy::mask(&mut tail, parts.len())? {
                        let mut keys = (base..base + frames)
                            .map(read)
                            .collect::<io::Result<Vec<_>>>()?;
                        if cyclic {
                            keys.push(keys[0]);
                        }
                        clip.channels.insert(parts[object].1, keys);
                        base += frames;
                    }
                } else {
                    tail.skip(1)?;
                    let words = tail.u32()?;
                    tail.skip(words)?;
                }
            }
        }
        Ok(Self { initial, sequences })
    }
}
impl Visibility {
    fn sample(&self, node: usize, time: u64, thread: Thread) -> Option<f32> {
        let keys = self.channels.get(&node)?;
        let elapsed = time.saturating_sub(thread.started);
        let ms = if thread.sequence == Sequence::Ambient {
            (elapsed % self.duration as u64) as u32
        } else {
            elapsed.min(self.duration as u64) as u32
        };
        let pos = if thread.reverse {
            self.duration - ms
        } else {
            ms
        };
        let t = pos as f32 / self.duration as f32 * (keys.len() - 1) as f32;
        let i = t as usize;
        let a = keys[i];
        Some(a + (keys[(i + 1).min(keys.len() - 1)] - a) * t.fract())
    }
}
pub(crate) struct Rig {
    component: usize,
    rotation: deploy::Track,
    visibility: Clips,
    images: Vec<Vec<u32>>,
    joints: BTreeMap<usize, usize>,
}
impl Rig {
    pub fn image_layers(&self, ms: u64) -> Option<[u32; 4]> {
        if self.images.is_empty() {
            return None;
        }
        // Image-file-list hold counts are measured in 30 Hz frames.
        let tick = ms * 30 / 1000;
        Some(std::array::from_fn(|i| {
            let list = &self.images[i];
            list[(tick % list.len() as u64) as usize]
        }))
    }
    pub fn end(&self) -> usize {
        self.rotation.end()
    }
    pub fn sample(&self, time: u64, threads: &[[Thread; 2]; 3], out: &mut [[f32; 8]; 120]) {
        let [ambient, effect] = threads[self.component];
        let duration = self.rotation.duration_ms();
        let mut ms = if ambient.sequence == Sequence::Ambient {
            (time.saturating_sub(ambient.started) % duration as u64) as u32
        } else {
            0
        };
        if ambient.reverse {
            ms = duration - ms;
        }
        self.rotation.sample(ms, false, out);
        for (&node, &joint) in &self.joints {
            let mut value = self.visibility.initial[&node];
            for thread in [ambient, effect] {
                let index = match thread.sequence {
                    Sequence::Stopped => continue,
                    Sequence::Ambient => 0,
                    Sequence::Transition => 1,
                    Sequence::Flash => 2,
                };
                if let Some(v) = self.visibility.sequences[index].sample(node, time, thread) {
                    value = v;
                }
            }
            out[self.rotation.start() + joint][7] = if value < 0.001 { -1. } else { value };
        }
    }
}
impl Inventory {
    fn nexus_images(&self, mesh: &mut Mesh, name: &str) -> io::Result<Vec<u32>> {
        let data = self.asset(&format!("textures/{name}.ifl"))?;
        let mut frames = Vec::new();
        for line in std::str::from_utf8(data)
            .map_err(|_| invalid("Nexus image list"))?
            .lines()
        {
            let mut words = line.split_whitespace();
            let Some(file) = words.next() else { continue };
            let count = words
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|n| (1..=256).contains(n))
                .ok_or_else(|| invalid("Nexus frame duration"))?;
            let stem = file
                .strip_suffix(".png")
                .ok_or_else(|| invalid("Nexus frame"))?;
            let key = format!("skins/{stem}");
            let layer = if let Some(i) = mesh.names.iter().position(|s| s == &key) {
                i
            } else {
                let i = mesh.names.len();
                if i >= 256 {
                    return Err(invalid("Nexus texture limit"));
                }
                let start = mesh.tiles.len();
                mesh.tiles.resize(start + 256 * 256 * 4, 0);
                self.decode_texture(&format!("textures/skins/{file}"), &mut mesh.tiles[start..])?;
                mesh.names.push(key);
                i
            };
            frames.resize(frames.len() + count, layer as u32);
        }
        if frames.is_empty() {
            return Err(invalid("empty Nexus list"));
        }
        Ok(frames)
    }
    pub(crate) fn bind_nexus(
        &self,
        mesh: &mut Mesh,
        component: usize,
        shape: &Shape,
        base: usize,
    ) -> io::Result<Rig> {
        let start = mesh
            .shape_starts
            .iter()
            .find_map(|(&i, (p, file))| (*p == shape.position && *file == shape.file).then_some(i))
            .ok_or_else(|| invalid("missing Nexus geometry"))?;
        let data = self.asset(&format!("shapes/{}", shape.file))?;
        let normal = Model::decode_mesh(data, false, None, Variant::Deployment(b"ambient"))?;
        let hidden = Model::decode_mesh(data, false, None, Variant::NexusHidden)?;
        let extra = mesh.vertices.len();
        self.append_variant(mesh, [shape], Variant::NexusHidden)?;
        let mut images = Vec::new();
        if component == 0 {
            if normal.names.len() != 4 {
                return Err(invalid("Nexus effect materials"));
            }
            for name in &normal.names {
                images.push(self.nexus_images(mesh, name)?);
            }
        }
        let mut joints = BTreeMap::new();
        for (first, vertices) in [(start, &normal.vertices), (extra, &hidden.vertices)] {
            let slice = mesh
                .vertices
                .get_mut(first..first + vertices.len())
                .ok_or_else(|| invalid("short Nexus geometry"))?;
            for (vertex, v) in slice.iter_mut().zip(vertices) {
                let index = joints.len();
                vertex[7] = (base + 2 + *joints.entry(v.node).or_insert(index)) as f32;
                if first == extra {
                    vertex[7] += 0.25;
                }
                if component == 0 {
                    // Route additive materials to the lamp pass. Leave degenerate
                    // triangles behind to preserve the other shapes' vertex offsets.
                    vertex[3] += (v.layer + 1) as f32 / 8.;
                    mesh.power_lights.push(std::mem::take(vertex));
                }
            }
        }
        let rotation = normal
            .deployment
            .ok_or_else(|| invalid("missing ambient"))?
            .bind(shape, &normal.nodes, &joints, base)?;
        Ok(Rig {
            component,
            images,
            rotation,
            visibility: hidden
                .nexus
                .ok_or_else(|| invalid("missing Nexus states"))?,
            joints,
        })
    }
}
