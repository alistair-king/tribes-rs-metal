//! Local DTS channels for a turret and its mounted image. Keep the CPU
//! attachment even when the simulation has no scene mesh.
use super::{blend, compose, invalid, inverse, io, world, Clip, Node, Shape};
use crate::{Inventory, Mesh};
use std::collections::BTreeMap;
type Key = [f32; 8];

struct Channel {
    node: usize,
    keys: Vec<Key>,
}
impl Channel {
    fn read(clip: &Clip, rest: &[Node], moving_only: bool) -> Vec<Self> {
        let mut out = Vec::new();
        for (i, bind) in rest.iter().enumerate() {
            // Sentry aim tracks also export constant activation channels.
            let reference = if moving_only {
                &clip.frames[0][i]
            } else {
                bind
            };
            if clip
                .frames
                .iter()
                .all(|p| p[i].q == reference.q && p[i].offset == reference.offset)
            {
                continue;
            }
            let keys = clip.frames.iter().map(|p| key(p[i])).collect();
            out.push(Self { node: i, keys });
        }
        out
    }
    fn apply(&self, pose: &mut [Node], phase: f32) {
        let frame = phase.clamp(0., 1.) * (self.keys.len() - 1) as f32;
        let i = frame as usize;
        let a = self.keys[i];
        let b = self.keys[(i + 1).min(self.keys.len() - 1)];
        let t = frame.fract();
        // Reparameterize normalized interpolation for constant angular speed.
        let dot = a[..4].iter().zip(b).map(|(x, y)| x * y).sum::<f32>().abs();
        let weight = if dot < 0.9995 {
            let angle = dot.acos();
            let right = (t * angle).sin();
            right / (right + ((1. - t) * angle).sin())
        } else {
            t
        };
        let k = blend(a, b, weight);
        let node = &mut pose[self.node];
        node.q.copy_from_slice(&k[..4]);
        node.offset = std::array::from_fn(|j| a[j + 4] + (b[j + 4] - a[j + 4]) * t);
    }
}
fn key(n: Node) -> Key {
    let [a, b, c, d] = n.q;
    let [x, y, z] = n.offset;
    [a, b, c, d, x, y, z, 1.]
}

pub(crate) struct Rig {
    root: Node,
    rest: Vec<Node>,
    channels: [Vec<Channel>; 3],
    groups: Vec<(usize, Node)>,
    vertices: Vec<usize>,
    socket: usize,
    deployed: bool,
}
impl Inventory {
    pub(crate) fn turret_rig(&self, shape: &Shape, base: bool, deployed: bool) -> io::Result<Rig> {
        use super::super::{Model, Variant};
        if shape.scale != [1.; 3] {
            return Err(invalid("scaled turret"));
        }
        let bytes = self.asset(&format!("shapes/{}", shape.file))?;
        let load = |seq| Model::decode_mesh(bytes, false, None, Variant::Deployment(seq));
        let model = load(if base { b"Activate" } else { b"Deploy" })?;
        let rest = model.nodes;
        let mut channels = [
            Channel::read(
                &model
                    .deployment
                    .ok_or_else(|| invalid("missing activation"))?,
                &rest,
                false,
            ),
            vec![],
            vec![],
        ];
        if deployed {
            let deploy = load(b"Deploy")?
                .deployment
                .ok_or_else(|| invalid("missing deployment"))?;
            let mut opened = Channel::read(&deploy, &rest, false);
            for c in &mut opened {
                c.keys = vec![*c.keys.last().unwrap()];
            }
            opened.append(&mut channels[0]);
            channels[0] = opened;
        }
        if base {
            for (slot, seq) in [(1, &b"Turn"[..]), (2, &b"Elevate"[..])] {
                let clip = load(seq)?
                    .deployment
                    .ok_or_else(|| invalid("missing aim sequence"))?;
                channels[slot] = Channel::read(&clip, &rest, true);
            }
        }
        let names = super::super::armour::bone_names(bytes, &rest, b"Shape\0Start\0")?;
        let socket = names
            .iter()
            .position(|name| name.eq_ignore_ascii_case(if base { "Mount0" } else { "Muzzlepoint" }))
            .ok_or_else(|| invalid("missing turret socket"))?;
        let ids = super::rigid_groups(&rest, |i| channels.iter().flatten().any(|c| c.node == i));
        let mut joints = BTreeMap::new();
        let mut groups = Vec::new();
        let mut vertices = Vec::new();
        for v in model.vertices {
            let id = ids[v.node];
            let next = groups.len();
            let slot = *joints.entry(id).or_insert(next);
            if slot == next {
                groups.push((id, inverse(world(&rest, id)?)))
            }
            vertices.push(slot);
        }
        let root = Node {
            q: shape.rotation,
            offset: shape.position,
            parent: u32::MAX as usize,
            name_index: 0,
        };
        Ok(Rig {
            root,
            rest,
            channels,
            groups,
            vertices,
            socket,
            deployed,
        })
    }
}
impl Rig {
    pub fn pivot(&self) -> io::Result<[f32; 3]> {
        let mut nodes = self.rest.clone();
        for c in &self.channels[0] {
            c.apply(&mut nodes, 1.)
        }
        let axis = self.channels[2]
            .first()
            .ok_or_else(|| invalid("missing elevation axis"))?;
        Ok(compose(self.root, world(&nodes, axis.node)?)?.offset)
    }
    pub fn bind(&self, mesh: &mut Mesh, start: usize, base: usize) -> io::Result<usize> {
        let end = base + self.groups.len();
        if end > 120 {
            return Err(invalid("turret joint limit"));
        }
        let dst = mesh
            .vertices
            .get_mut(start..start + self.vertices.len())
            .ok_or_else(|| invalid("missing turret vertices"))?;
        for (v, g) in dst.iter_mut().zip(&self.vertices) {
            v[7] = (2 + base + g) as f32
        }
        Ok(end)
    }
    pub fn sample(
        &self,
        phases: [f32; 3],
        parent: Option<Key>,
        out: &mut Vec<Key>,
    ) -> io::Result<Key> {
        let mut nodes = self.rest.clone();
        for (channels, t) in self.channels.iter().zip(phases) {
            for c in channels {
                c.apply(&mut nodes, t)
            }
        }
        let root = if let Some([a, b, c, d, x, y, z, _]) = parent {
            compose(
                Node {
                    q: [a, b, c, d],
                    offset: [x, y, z],
                    ..self.root
                },
                self.root,
            )?
        } else {
            self.root
        };
        let back = inverse(self.root);
        let delta =
            |id, bind| compose(compose(root, compose(world(&nodes, id)?, bind)?)?, back).map(key);
        if self.deployed {
            // Instanced deployable vertices are node-local. Fixed mission
            // vertices instead need a delta relative to the world bind pose.
            for i in 0..nodes.len() {
                out.push(key(world(&nodes, i)?));
            }
        } else {
            for &(id, bind) in &self.groups {
                out.push(delta(id, bind)?)
            }
        }
        delta(self.socket, inverse(world(&self.rest, self.socket)?))
    }
}
