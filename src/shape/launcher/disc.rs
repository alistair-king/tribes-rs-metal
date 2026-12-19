//! Spinfusor rotation and visibility. The case lights use an image file list.
use super::{
    attachment, blend, bone_names, compose, invalid, inverse, io, mask, pack, rotate, world, Node,
    Pose, Sequence, Stream, REST,
};

#[derive(Clone)]
pub(crate) struct Disc {
    pub(crate) joint: usize,
    duration: f64,
    pivots: [[f32; 3]; 2],
    spin: Vec<[[f32; 8]; 2]>,
    reload: Vec<[[f32; 8]; 2]>,
}

impl Disc {
    pub(in crate::shape) fn read(
        bytes: &[u8],
        nodes: &[Node],
        parts: &[(usize, usize)],
        mut rotations: Stream,
        mut states: Stream,
        mut tail: Stream,
    ) -> io::Result<Self> {
        let names = bone_names(bytes, nodes, b"Shape\0Start\0")?;
        let joint = names
            .iter()
            .position(|&s| s == "Disc110")
            .ok_or_else(|| invalid("missing disc joint"))?;
        let object = parts
            .iter()
            .position(|&(_, id)| id == joint)
            .ok_or_else(|| invalid("missing disc object"))?;
        if joint >= 32 || object >= 32 || tail.u32()? != 5 {
            return Err(invalid("unexpected disc layout"));
        }
        let grip = attachment(bytes, nodes, "Mountpoint")?;
        let rest = world(nodes, joint)?;
        let pivots = [rest.offset, compose(inverse(grip), rest)?.offset];
        let bind = inverse(rest);
        let first = bytes
            .windows(12)
            .position(|s| s == b"Shape\0Start\0")
            .ok_or_else(|| invalid("missing disc names"))?;
        let mut local = nodes.to_vec();
        let mut rbase = 0;
        let mut obase = parts.len();
        let mut read = |label: &[u8], cyclic: bool, turn: bool, visible: bool, lights: bool| {
            let slot = tail
                .u32()?
                .checked_sub(nodes[0].name_index)
                .ok_or_else(|| invalid("disc sequence name"))?;
            if bytes[first..].split(|&b| b == 0).nth(slot) != Some(label)
                || tail.u32()? != 16 * usize::from(cyclic)
            {
                return Err(invalid("unexpected disc sequence"));
            }
            let frames = tail.u32()?;
            let duration = tail.floats::<1>()?[0];
            tail.skip(3)?;
            if !(2..=1024).contains(&frames)
                || !(0.01..10.).contains(&duration)
                || tail.u32()? != rbase
                || tail.u32()? != 0
                || tail.u32()? != 0
                || tail.u32()? != obase
            {
                return Err(invalid("invalid disc sequence keys"));
            }
            tail.skip(4)?;
            for expected in [
                usize::from(turn) << joint,
                0,
                0,
                0,
                usize::from(lights),
                usize::from(visible) << object,
                0,
                0,
            ] {
                if mask(&mut tail)? != expected {
                    return Err(invalid("unsupported disc channel"));
                }
            }
            let mut keys = Vec::new();
            for _ in 0..frames {
                if visible {
                    // All three visibility tracks are solid throughout this model.
                    if states.floats::<1>()? != [1.] {
                        return Err(invalid("unexpected disc visibility"));
                    }
                    states.skip(2)?;
                    obase += 1;
                }
                if turn {
                    for q in &mut local[joint].q {
                        *q = rotations.u16()? as i16 as f32 / 32767.;
                    }
                    let delta = compose(world(&local, joint)?, bind)?;
                    keys.push([
                        pack(delta),
                        pack(compose(inverse(grip), compose(delta, grip)?)?),
                    ]);
                    rbase += 1;
                }
            }
            Ok((keys, duration as f64))
        };
        let (spin, duration) = read(b"discSpin", true, true, true, true)?;
        read(b"Fire", false, false, false, true)?;
        read(b"Activation", true, false, true, false)?;
        let (reload, _) = read(b"Reload", false, true, true, true)?;
        read(b"NoAmmo", true, false, false, false)?;
        if !rotations.0.is_empty() || !states.0.is_empty() {
            return Err(invalid("unconsumed disc keys"));
        }
        Ok(Self {
            joint,
            pivots,
            duration,
            spin,
            reload,
        })
    }

    pub(crate) fn sample(
        &self,
        (sequence, progress): (Sequence, f32),
        elapsed: f64,
        mounted: bool,
    ) -> Pose {
        let mut pose = REST;
        let (keys, phase) = match sequence {
            Sequence::DiscSpin => (
                &self.spin,
                elapsed.rem_euclid(self.duration) / self.duration * self.spin.len() as f64,
            ),
            Sequence::Reload => (
                &self.reload,
                f64::from(progress) * (self.reload.len() - 1) as f64,
            ),
            Sequence::Activated => return pose,
            _ => {
                // Default visibility is zero, including Fire, NoAmmo and DryFire.
                pose[0][7] = -1.;
                return pose;
            }
        };
        let i = phase as usize % keys.len();
        let j = (i + 1) % keys.len();
        let space = usize::from(mounted);
        pose[0] = blend(keys[i][space], keys[j][space], phase.fract() as f32);
        // Disc110 has rotation keys only. Interpolating the baked offsets
        // linearly would pull the disc off its axle between keys.
        let pivot = self.pivots[space];
        let turned = rotate(pose[0][..4].try_into().unwrap(), pivot);
        for axis in 0..3 {
            pose[0][axis + 4] = pivot[axis] - turned[axis];
        }
        pose
    }
}

#[derive(Clone)]
pub(crate) struct Lights([u32; 6]);
impl Lights {
    pub(crate) fn read(bytes: &[u8], names: &mut Vec<String>) -> io::Result<Self> {
        let mut lines = std::str::from_utf8(bytes)
            .map_err(|_| invalid("invalid case light list"))?
            .lines();
        let mut ends = [0; 6];
        let mut total = 0u32;
        for (i, end) in ends.iter_mut().enumerate() {
            let mut fields = lines.next().unwrap_or_default().split_whitespace();
            let name = format!("dcase{i:02}");
            if !fields
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case(&format!("{name}.png")))
            {
                return Err(invalid("unexpected case texture"));
            }
            let ticks = fields
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|&v| v > 0)
                .ok_or_else(|| invalid("invalid case duration"))?;
            total = total
                .checked_add(ticks)
                .ok_or_else(|| invalid("case duration overflow"))?;
            if fields.next().is_some() {
                return Err(invalid("extra case fields"));
            }
            *end = total;
            names.push(name);
        }
        if lines.next().is_some() {
            return Err(invalid("extra case texture"));
        }
        Ok(Self(ends))
    }
    pub(crate) fn layer(&self, ms: u32) -> f32 {
        let tick = (u64::from(ms) * 30 / 1000) % u64::from(self.0[5]);
        self.0.partition_point(|&end| u64::from(end) <= tick) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the local installer"]
    fn disc_stays_on_axle_in_both_views_between_keys() {
        let (inv, _) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let guns = inv.arsenal().unwrap();
        let disc = &guns.animation.disc;
        let grip = guns.mounts[0];
        let to_hand = |p: [f32; 3]| {
            rotate(
                inverse(grip).q,
                std::array::from_fn(|i| p[i] - grip.offset[i]),
            )
        };
        let transform = |key: [f32; 8], p| {
            let r = rotate(key[..4].try_into().unwrap(), p);
            std::array::from_fn::<_, 3, _>(|i| r[i] + key[i + 4])
        };
        let near = |a: [f32; 3], b: [f32; 3]| {
            for i in 0..3 {
                assert!((a[i] - b[i]).abs() < 0.00001, "{a:?} != {b:?}");
            }
        };
        let tip = guns.mesh.vertices[..guns.starts[1]]
            .iter()
            .find(|v| v[7] == 1.)
            .unwrap();
        let point = tip[..3].try_into().unwrap();
        for step in 0..=120 {
            let t = step as f64 / 120.;
            for sequence in [Sequence::DiscSpin, Sequence::Reload] {
                let sample =
                    |mounted| disc.sample((sequence, t as f32), t * disc.duration, mounted)[0];
                let model = sample(false);
                let hand = sample(true);
                near(transform(model, disc.pivots[0]), disc.pivots[0]);
                near(transform(hand, disc.pivots[1]), disc.pivots[1]);
                near(
                    to_hand(transform(model, point)),
                    transform(hand, to_hand(point)),
                );
            }
        }
    }

    #[test]
    fn case_light_holds_wrap_and_reject_invalid_lists() {
        let list = (0..6)
            .map(|i| format!("dcase{i:02}.png {}\r\n", i + 1))
            .collect::<String>();
        let mut names = vec![];
        let lights = Lights::read(list.as_bytes(), &mut names).unwrap();
        assert_eq!(names.len(), 6);
        assert_eq!(lights.layer(33), 0.);
        assert_eq!(lights.layer(34), 1.);
        assert_eq!(lights.layer(699), 5.);
        assert_eq!(lights.layer(700), 0.);
        for bad in [
            list.replace(" 1", " 0"),
            list.replace(" 2", " 4294967295"),
            list.replace("dcase02", "other"),
            list[..10].to_string(),
        ] {
            assert!(Lights::read(bad.as_bytes(), &mut vec![]).is_err());
        }
    }
}
