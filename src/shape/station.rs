//! Activate1 in the supplied DTS 22 inventory station. Both mounts spin
//! about Z. Their child meshes, indicators and FX nodes follow the same keys.
use super::{
    armour::{blend, compose},
    invalid, io,
    launcher::{inverse, mask, world},
    Node, Stream, V,
};

#[derive(Clone, Debug)]
pub(crate) struct Track {
    pub duration: f32,
    pub fx: [V; 2],
    keys: [Vec<[f32; 8]>; 2],
    pub groups: Vec<u8>,
    pub attachments: Vec<(String, V)>,
    // Local position, material, UV and visibility channel.
    pub overlay: Vec<[f32; 7]>,
    pub light_layer: f32,
}

impl Track {
    pub(super) fn read(
        strings: &[u8],
        nodes: &[Node],
        parts: &[(usize, usize)],
        mut rotations: Stream,
        mut states: Stream,
        mut tail: Stream,
    ) -> io::Result<Self> {
        let start = strings
            .windows(10)
            .position(|s| s == b"Detail128\0")
            .ok_or_else(|| invalid("station names"))?;
        let name = |i| {
            strings[start..]
                .split(|&b| b == 0)
                .nth(i)
                .ok_or_else(|| invalid("missing station name"))
        };
        if nodes.len() != 29
            || parts.len() != 17
            || tail.u32()? != 5
            || name(tail.u32()?)? != b"Activate1"
            || tail.u32()? != 0
        {
            return Err(invalid("unsupported station animation"));
        }
        let frames = tail.u32()?;
        let [duration] = tail.floats()?;
        tail.skip(3)?;
        if !(2..=120).contains(&frames) || duration <= 0. || tail.u32()? != 0 {
            return Err(invalid("invalid station key range"));
        }
        tail.skip(2)?;
        let base = tail.u32()?;
        tail.skip(4)?;
        let moving = mask(&mut tail)?;
        if moving.count_ones() != 2 || moving >> nodes.len() != 0 {
            return Err(invalid("invalid station joints"));
        }
        for _ in 0..4 {
            if mask(&mut tail)? != 0 {
                return Err(invalid("unsupported station track"));
            }
        }
        let visibility = mask(&mut tail)?;
        let mut groups = vec![0; nodes.len()];
        let mut keys = [Vec::new(), Vec::new()];
        let mut pose = nodes.to_vec();
        let mut attachments = Vec::new();
        let mut side = 0;
        for (i, node) in nodes.iter().enumerate() {
            if moving & (1 << i) != 0 {
                let bind = inverse(world(nodes, i)?);
                for _ in 0..frames {
                    for v in &mut pose[i].q {
                        *v = rotations.u16()? as i16 as f32 / 32767.;
                    }
                    let delta = compose(world(&pose, i)?, bind)?;
                    let [x, y, z, w] = delta.q;
                    let [a, b, c] = delta.offset;
                    keys[side].push([x, y, z, w, a, b, c, 0.]);
                }
                pose[i] = *node;
                side += 1;
                groups[i] = side as u8;
            } else if node.parent < i {
                groups[i] = groups[node.parent];
            }
            let label = std::str::from_utf8(name(node.name_index)?)
                .map_err(|_| invalid("station node name"))?;
            if groups[i] != 0 {
                attachments.push((label.to_owned(), world(nodes, i)?.offset));
            }
        }
        states.skip(base * 3)?;
        // Resting pad, lit pad and beam. Keep the keyed fade on each.
        if visibility != (1 << 11 | 1 << 13 | 1 << 16) {
            return Err(invalid("unsupported station visibility"));
        }
        for (i, group) in [(11, 3), (13, 4), (16, 5)] {
            let node = parts[i].1;
            *groups
                .get_mut(node)
                .ok_or_else(|| invalid("invalid station object"))? = group;
            for j in 0..frames {
                let [alpha] = states.floats()?;
                if !(0.0..=1.).contains(&alpha) || states.u32()? != 0 || states.u32()? != 0 {
                    return Err(invalid("invalid station visibility key"));
                }
                match group {
                    3 => keys[0][j][7] = alpha,
                    4 => keys[1][j][7] = alpha,
                    _ if (keys[1][j][7] - alpha).abs() > 0.001 => {
                        return Err(invalid("independent station beam"))
                    }
                    _ => (),
                }
            }
        }
        Ok(Self {
            fx: [[0.; 3]; 2],
            duration,
            keys,
            groups,
            attachments,
            overlay: Vec::new(),
            light_layer: 0.,
        })
    }
    pub fn sample(&self, time: f32, side: usize) -> [f32; 8] {
        let keys = &self.keys[side];
        let frame = (time / self.duration).clamp(0., 1.) * (keys.len() - 1) as f32;
        let i = (frame as usize).min(keys.len() - 2);
        blend(keys[i], keys[i + 1], frame - i as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotation_uses_the_short_arc_without_inverting_the_fade() {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let keys = vec![
            [0., 0., 0., 1., 0., 0., 0., 0.],
            [0., 0., -q, -q, 1., 0., 0., 1.],
        ];
        let track = Track {
            duration: 1.,
            keys: [keys.clone(), keys],
            fx: [[0.; 3]; 2],
            groups: vec![],
            attachments: vec![],
            overlay: vec![],
            light_layer: 0.,
        };
        let half = track.sample(0.5, 0);
        assert!((half[2] - 0.38268343).abs() < 1e-5);
        assert_eq!(half[7], 0.5);
        assert_eq!(track.sample(-1., 0)[7], 0.);
        assert_eq!(track.sample(2., 1)[7], 1.);
    }
}
