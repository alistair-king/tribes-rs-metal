//! GeneratorLarge, DTS 22. Two panel joints and independently keyed emissive objects.
use super::{
    armour::compose,
    invalid, io,
    launcher::{inverse, mask, world},
    rotate, Mesh, Node, Shape, Stream,
};

pub(super) const FRAMES: usize = 59;
pub(super) struct Power {
    duration: f32,
    // One-based channel numbers. Negative channels are additive surfaces.
    pub channels: [i32; 26],
    keys: Vec<[f32; 8]>,
}

impl Power {
    pub fn read(
        strings: &[u8],
        nodes: &[Node],
        parts: &[(usize, usize)],
        mut t: Stream,
        mut r: Stream,
        mut states: Stream,
        mut tail: Stream,
    ) -> io::Result<Self> {
        let names = strings
            .windows(9)
            .position(|s| s == b"Detail32\0")
            .ok_or_else(|| invalid("missing generator names"))?;
        if nodes.len() != 26
            || parts.len() != 22
            || tail.u32()? != 3
            || strings[names..].split(|&c| c == 0).nth(tail.u32()?) != Some(b"Power")
            || tail.u32()? & 16 == 0
            || tail.u32()? != FRAMES
        {
            return Err(invalid("unsupported generator Power sequence"));
        }
        let [duration] = tail.floats()?;
        tail.skip(3)?;
        if !(0.1..10.).contains(&duration)
            || tail.u32()? != 0
            || tail.u32()? != 0
            || tail.u32()? != 0
            || tail.u32()? != parts.len()
        {
            return Err(invalid("invalid generator Power bases"));
        }
        tail.skip(4)?;
        let joints = mask(&mut tail)?;
        if joints.count_ones() != 2
            || mask(&mut tail)? != joints
            || mask(&mut tail)? != 0
            || mask(&mut tail)? != 0
            || mask(&mut tail)? != 0
        {
            return Err(invalid("unsupported generator motion"));
        }
        let lights = mask(&mut tail)?;
        if lights.count_ones() != 11
            || lights >> parts.len() != 0
            || mask(&mut tail)? != 0
            || mask(&mut tail)? != 0
        {
            return Err(invalid("unsupported generator lights"));
        }
        let mut keys = Vec::new();
        let mut channels = [0i32; 26];
        let mut pose = nodes.to_vec();
        for i in 0..nodes.len() {
            if joints & (1 << i) == 0 {
                continue;
            }
            channels[i] = (keys.len() / FRAMES + 1) as i32;
            let bind = inverse(world(nodes, i)?);
            for _ in 0..FRAMES {
                for v in &mut pose[i].q {
                    *v = r.u16()? as i16 as f32 / 32767.;
                }
                pose[i].offset = t.floats()?;
                let delta = compose(world(&pose, i)?, bind)?;
                let [x, y, z, w] = delta.q;
                let [a, b, c] = delta.offset;
                if delta.offset.iter().any(|v| v.abs() > 10.) {
                    return Err(invalid("invalid generator motion key"));
                }
                keys.push([x, y, z, w, a, b, c, 1.]);
            }
            pose[i] = nodes[i];
        }
        if !r.0.is_empty() || !t.0.is_empty() {
            return Err(invalid("unused generator motion keys"));
        }
        for (i, node) in nodes.iter().enumerate() {
            if let Some(&parent) = channels.get(node.parent) {
                if channels[i] == 0 {
                    channels[i] = parent;
                }
            }
        }
        states.skip(3 * parts.len())?;
        for (i, &(_, node)) in parts.iter().enumerate() {
            if lights & (1 << i) == 0 {
                continue;
            }
            if node >= nodes.len() || channels[node] != 0 {
                return Err(invalid("invalid generator lamp joint"));
            }
            channels[node] = -((keys.len() / FRAMES + 1) as i32);
            for _ in 0..FRAMES {
                let [alpha] = states.floats()?;
                if !(0.0..=1.).contains(&alpha) || states.u32()? != 0 || states.u32()? != 0 {
                    return Err(invalid("invalid generator lamp key"));
                }
                keys.push([0., 0., 0., 1., 0., 0., 0., alpha]);
            }
        }
        Ok(Self {
            duration,
            channels,
            keys,
        })
    }
    pub fn append(&self, mesh: &mut Mesh, shape: &Shape) -> io::Result<usize> {
        if shape.scale != [1.; 3] {
            return Err(invalid("unsupported generator scale"));
        }
        let base = mesh.power_keys.len();
        mesh.power_duration = self.duration;
        // Express the bind-relative transforms in the mission instance's axes.
        for &[x, y, z, w, a, b, c, strength] in &self.keys {
            let [x, y, z] = rotate(shape.rotation, [x, y, z]);
            let [a, b, c] = rotate(shape.rotation, [a, b, c]);
            mesh.power_keys.push([x, y, z, w, a, b, c, strength]);
        }
        Ok(base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_instances_transform_axes_and_displacement_without_moving_origins() {
        let power = Power {
            duration: 2.,
            channels: [0; 26],
            keys: vec![[0.6, 0., 0., 0.8, 1., 2., 3., 0.4]],
        };
        let mut shape = Shape {
            position: [100., 200., 300.],
            scale: [1.; 3],
            file: String::new(),
            rotation: [0., 0., 0., 1.],
        };
        let mut mesh = Mesh::default();
        assert_eq!(power.append(&mut mesh, &shape).unwrap(), 0);
        let q = std::f32::consts::FRAC_1_SQRT_2;
        shape.rotation = [0., 0., q, q];
        assert_eq!(power.append(&mut mesh, &shape).unwrap(), 1);
        for (actual, expected) in mesh.power_keys[1]
            .iter()
            .zip([0., -0.6, 0., 0.8, 2., -1., 3., 0.4])
        {
            assert!((actual - expected).abs() < 1e-5);
        }
        shape.scale[0] = 2.;
        assert!(power.append(&mut mesh, &shape).is_err());
    }
}
