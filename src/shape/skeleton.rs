//! A shape's size and named nodes in its default pose, without its geometry.
use super::{invalid, rotate, Stream, V};
use std::io;

pub(crate) struct Skeleton {
    /// Lowest and highest corner.
    pub bounds: [V; 2],
    nodes: Vec<Bone>,
}
struct Bone {
    name: String,
    position: V,
    /// Where the node's X, Y and Z axes point.
    axes: [V; 3],
}

impl Skeleton {
    pub fn read(bytes: &[u8]) -> io::Result<Self> {
        let mut src = Stream(bytes);
        let version = src.u32()? & 255;
        if !(19..=24).contains(&version) {
            return Err(invalid(&format!("unsupported DTS version {version}")));
        }
        let [total, halves, chars] = [src.u32()?, src.u32()?, src.u32()?];
        if halves > chars || chars > total {
            return Err(invalid("invalid DTS offsets"));
        }
        let mut w = Stream(src.take(halves * 4)?);
        let mut h = Stream(src.take((chars - halves) * 4)?);
        let strings = src.take((total - chars) * 4)?;
        let count = w.u32()?;
        let [objects, decals, subshapes, ifls] = [w.u32()?, w.u32()?, w.u32()?, w.u32()?];
        if count.max(objects).max(decals).max(subshapes).max(ifls) > 4096 {
            return Err(invalid("bad DTS counts"));
        }
        // Key counts, then states, decal states, triggers, details and meshes.
        w.skip(match version {
            24.. => 6,
            22.. => 5,
            _ => 1,
        })?;
        // Names, detail limits, a guard and the radii come before the bounds.
        w.skip(5 + if version >= 23 { 9 } else { 10 })?;
        let bounds = [w.floats()?, w.floats()?];
        w.skip(1)?;
        h.take(16)?;
        let mut records = Vec::new();
        for i in 0..count {
            let (name, parent) = (w.u32()?, w.u32()?);
            if parent != u32::MAX as usize && parent >= i {
                return Err(invalid("invalid DTS parent"));
            }
            w.skip(3)?;
            let mut q = [0.; 4];
            for x in &mut q {
                *x = h.u16()? as i16 as f32 / 32767.;
            }
            records.push((name, parent, q));
        }
        w.skip(6 + 6 * objects + 5 * decals + 5 * ifls + 6 * subshapes)?;
        let mut nodes: Vec<Bone> = Vec::new();
        for (name, parent, q) in records {
            let mut position: V = w.floats()?;
            let mut axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|v| rotate(q, v));
            if let Some(parent) = nodes.get(parent) {
                let turn = |v: V| -> V {
                    std::array::from_fn(|i| (0..3).map(|k| parent.axes[k][i] * v[k]).sum())
                };
                let offset = turn(position);
                position = std::array::from_fn(|i| parent.position[i] + offset[i]);
                axes = axes.map(turn);
            }
            let name = strings.split(|c| *c == 0).nth(name).unwrap_or_default();
            nodes.push(Bone {
                name: String::from_utf8_lossy(name).to_lowercase(),
                position,
                axes,
            });
        }
        Ok(Self { bounds, nodes })
    }
    /// A node's position and axes.
    pub fn node(&self, name: &str) -> Option<(V, [V; 3])> {
        let mut nodes = self.nodes.iter();
        let node = nodes.find(|node| node.name.eq_ignore_ascii_case(name))?;
        Some((node.position, node.axes))
    }
}
