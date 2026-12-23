//! DTS 22 deployables. Bake each node's world-space keys once. Ambient
//! inherits the final local pose of Deploy for nodes it does not key.
use super::{
    invalid, io,
    launcher::{mask, world},
    Node, Stream,
};

#[derive(Clone, Default)]
pub(crate) struct Clip {
    counts: [usize; 2],
    durations: [f32; 2],
    pub light_layers: Vec<f32>,
    pub delay_ms: u32,
    pub visible: usize,
    pub camera_eye: Option<[f32; 2]>,
}

impl Clip {
    pub fn stride(&self) -> usize {
        self.counts.iter().sum()
    }

    // Two indices relative to a node's key block, blend, and IFL layer.
    pub fn field_sample(&self, age: u64, service: Option<f32>) -> [f32; 4] {
        let mut key = self.sample(age);
        let opening = (self.durations[0] * 1000.).round() as u64;
        if age >= opening {
            if let Some(seconds) = service {
                let active = self.sample(opening + (seconds * 1000.) as u64);
                key[..3].copy_from_slice(&active[..3]);
            } else {
                let rest = (self.counts[0] - 1) as f32;
                key[..3].copy_from_slice(&[rest, rest, 0.]);
            }
        }
        key
    }
    pub fn opened(&self, ms: u64) -> bool {
        ms as f32 >= 1000. * self.durations[0]
    }
    pub fn sample(&self, ms: u64) -> [f32; 4] {
        let [deploy, ambient] = self.counts;
        let [opening, period] = self.durations;
        let elapsed = ms as f64 * 0.001;
        let running = elapsed - f64::from(opening);
        let (base, count, phase) = if running < 0. {
            (
                0,
                deploy,
                elapsed / f64::from(opening) * (deploy - 1) as f64,
            )
        } else {
            (
                deploy,
                ambient,
                (running / f64::from(period)).fract() * ambient as f64,
            )
        };
        let a = phase.floor() as usize;
        let mut layer = 0.;
        if !self.light_layers.is_empty() {
            // Same provisional 30 Hz IFL clock as the spinfusor case lights.
            let powered = (running * 1000. - f64::from(self.delay_ms)).max(0.);
            layer = self.light_layers[(powered * 0.03) as usize % self.light_layers.len()];
        }
        [
            (base + a) as f32,
            (base + (a + 1) % count) as f32,
            phase.fract() as f32,
            layer,
        ]
    }
}

pub(super) fn turret(
    strings: &[u8],
    nodes: &[Node],
    rotations: Stream,
    translations: Stream,
    tail: Stream,
) -> io::Result<(Clip, Vec<[f32; 8]>)> {
    let n = nodes.len();
    let read = |name| {
        super::deploy::Clip::read(
            name,
            strings,
            nodes,
            Stream(rotations.0),
            Stream(translations.0),
            Stream(tail.0),
        )
    };
    let mut deploy = read(b"Deploy")?;
    let activate = read(b"Activate")?;
    let rest = deploy.frames.last().unwrap();
    let mut opening = activate.frames;
    for pose in &mut opening {
        for (i, v) in pose.iter_mut().enumerate() {
            if v.q == nodes[i].q {
                v.q = rest[i].q;
            }
            if v.offset == nodes[i].offset {
                v.offset = rest[i].offset;
            }
        }
    }
    deploy.frames.extend(opening);
    let count = deploy.frames.len();
    let mut keys = Vec::with_capacity(n * (count + 1));
    for i in 0..n {
        for pose in deploy.frames.iter().chain(deploy.frames.last()) {
            let bone = world(pose, i)?;
            let [x, y, z, w] = bone.q;
            let [a, b, c] = bone.offset;
            keys.push([x, y, z, w, a, b, c, 1.]);
        }
    }
    Ok((
        Clip {
            counts: [count, 1],
            durations: [deploy.duration + activate.duration, 1.],
            ..Default::default()
        },
        keys,
    ))
}

pub(super) fn read(
    strings: &[u8],
    nodes: &[Node],
    parts: &[(usize, usize)],
    rotations: Stream,
    translations: Stream,
    states: Stream,
    mut tail: Stream,
) -> io::Result<(Clip, Vec<[f32; 8]>)> {
    let start = strings
        .windows(12)
        .position(|s| s == b"Shape\0Start\0")
        .ok_or_else(|| invalid("missing sensor names"))?;
    let n = nodes.len();
    let field = strings[start..]
        .split(|&b| b == 0)
        .any(|s| s == b"Activate1");
    let beacon = strings[start..]
        .split(|&b| b == 0)
        .any(|s| s == b"Redglow_25");
    let satchel = strings[start..]
        .split(|&b| b == 0)
        .any(|s| s == b"ActivationLightDummy");
    let mine = strings[start..]
        .split(|&b| b == 0)
        .any(|s| s == b"Finger03_");
    let camera = strings[start..]
        .split(|&b| b == 0)
        .any(|s| s == b"DumDeployBall");
    if !(1..=34).contains(&n)
        || parts.len() > 32
        || parts.iter().any(|&(_, node)| node >= n)
        || tail.u32()?
            != if beacon {
                1
            } else if mine || satchel {
                2
            } else if camera {
                6
            } else if field {
                5
            } else {
                4
            }
    {
        return Err(invalid("unsupported sensor skeleton"));
    }
    let mut clip = Clip::default();
    let mut all = Vec::new();
    let mut rest = nodes.to_vec();
    let mut visibility = vec![1.; n];
    if field || satchel {
        let mut initial = Stream(states.0);
        for &(_, node) in parts {
            visibility[node] = initial.floats::<1>()?[0];
            initial.skip(2)?;
        }
    }
    let labels: &[&str] = if beacon {
        &["Ambient"]
    } else if mine || satchel {
        &["Activate", "Deploy"]
    } else if camera {
        &["Turn", "Elevate", "Deploy", "Ambient"]
    } else if field {
        &["Deploy", "Activate1", "Power"]
    } else {
        &["Deploy", "Ambient", "Power"]
    };
    for (track, label) in labels.iter().enumerate() {
        let index = if beacon {
            1
        } else if satchel {
            1 - track
        } else {
            track.saturating_sub(if mine {
                1
            } else if camera {
                2
            } else {
                0
            })
        };
        let id = tail
            .u32()?
            .checked_sub(nodes[0].name_index)
            .ok_or_else(|| invalid("sensor sequence name"))?;
        let flags = tail.u32()?;
        let frames = tail.u32()?;
        let [duration] = tail.floats()?;
        tail.skip(3)?;
        let rbase = tail.u32()?;
        let tbase = tail.u32()?;
        tail.skip(1)?;
        let obase = tail.u32()?;
        tail.skip(4)?;
        let mut masks = [0; 8];
        for m in &mut masks {
            *m = mask(&mut tail)?;
        }
        let [r, t, 0, 0, ifl, visible, 0, 0] = masks else {
            return Err(invalid("unsupported sensor channels"));
        };
        if strings[start..].split(|&b| b == 0).nth(id) != Some(label.as_bytes())
            || !(1..=128).contains(&frames)
            || !(0.01..60.).contains(&duration)
            || (flags & 16 != 0) != (index > 0)
            || (r | t) >> n != 0
            || visible >> parts.len() != 0
            || ifl > 1
        {
            return Err(invalid("unsupported sensor sequence"));
        }
        if (mine && track == 0) || (camera && track < 2) {
            continue;
        }
        if index == 2 {
            if (r | t) != 0 || visible != if field { 1 << 27 } else { 0 } || ifl != 1 {
                return Err(invalid("unsupported sensor power track"));
            }
            break;
        }
        clip.counts[index] = frames;
        clip.durations[index] = duration;
        let mut poses = rest.repeat(frames);
        let mut alpha = visibility.repeat(frames);
        let mut rk = Stream(rotations.0);
        let mut tk = Stream(translations.0);
        rk.skip(2 * rbase)?;
        tk.skip(3 * tbase)?;
        for i in 0..n {
            for pose in poses.chunks_exact_mut(n) {
                if r & (1 << i) != 0 {
                    for v in &mut pose[i].q {
                        *v = rk.u16()? as i16 as f32 / 32767.;
                    }
                }
                if t & (1 << i) != 0 {
                    pose[i].offset = tk.floats()?;
                }
            }
        }
        let mut vis = Stream(states.0);
        vis.skip(3 * obase)?;
        for (i, &(_, node)) in parts.iter().enumerate() {
            if visible & (1 << i) == 0 {
                continue;
            }
            clip.visible |= 1 << i;
            for a in alpha.chunks_exact_mut(n) {
                a[node] = vis.floats::<1>()?[0].clamp(0., 1.);
                vis.skip(2)?;
            }
        }
        for (pose, a) in poses.chunks_exact(n).zip(alpha.chunks_exact(n)) {
            for (i, &value) in a.iter().enumerate() {
                let bone = world(pose, i)?;
                let [x, y, z, w] = bone.q;
                let [u, v, h] = bone.offset;
                all.push([x, y, z, w, u, v, h, value]);
            }
        }
        rest.copy_from_slice(&poses[poses.len() - n..]);
        visibility.copy_from_slice(&alpha[alpha.len() - n..]);
    }
    if mine {
        // The mine has no ambient loop. Keep its final deploy pose.
        clip.counts[1] = 1;
        clip.durations[1] = 1.;
        all.extend_from_within(all.len() - n..);
    }
    if satchel {
        // The light visibility loop and non-looping antenna translations
        // start together. Sample both into the existing per-node pose buffer.
        let [deploy, light] = clip.counts;
        let poses = all.split_off(light * n);
        let flash = std::mem::take(&mut all);
        let [opening, period] = clip.durations;
        for frame in 0..deploy + light {
            let time = if frame < deploy {
                opening * frame as f32 / (deploy - 1).max(1) as f32
            } else {
                opening + period * (frame - deploy) as f32 / light as f32
            };
            let blink = ((time / period).fract() * light as f32).floor() as usize % light;
            for node in 0..n {
                let mut pose = poses[frame.min(deploy - 1) * n + node];
                pose[7] = flash[blink * n + node][7];
                all.push(pose);
            }
        }
    }
    let mut keys = Vec::with_capacity(all.len());
    for i in 0..n {
        keys.extend(all.iter().skip(i).step_by(n).copied());
    }
    if camera {
        // Deployed Eye and DumElevate lie on the mount's local Z axis.
        let height = |name: &[u8]| -> io::Result<f32> {
            let i = strings[start..]
                .split(|&b| b == 0)
                .take(n)
                .position(|s| s == name)
                .ok_or_else(|| invalid("missing camera eye node"))?;
            Ok(keys[i * clip.stride() + clip.counts[0]][6])
        };
        let pivot = height(b"DumElevate")?;
        clip.camera_eye = Some([pivot, height(b"Eye")? - pivot]);
    }
    Ok((clip, keys))
}

pub(super) fn lights(
    inv: &super::Inventory,
    list: &[u8],
    tiles: &mut Vec<u8>,
    layers: &mut std::collections::BTreeMap<String, f32>,
) -> io::Result<Vec<f32>> {
    let mut ticks = Vec::new();
    for line in std::str::from_utf8(list)
        .map_err(|_| invalid("sensor IFL encoding"))?
        .lines()
    {
        let mut words = line.split_whitespace();
        let Some(name) = words.next() else { continue };
        let name = name.to_ascii_lowercase();
        let count = words
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or_else(|| invalid("sensor IFL hold"))?;
        if !(1..=4096 - ticks.len()).contains(&count)
            || words.next().is_some()
            || !(name.starts_with("red_blink")
                || name.starts_with("blue_blink")
                || name.starts_with("light_red")
                || name.starts_with("green_blink"))
            || !name.ends_with(".png")
            || name.contains('/')
            || name.contains("..")
        {
            return Err(invalid("unsupported sensor IFL"));
        }
        let layer = if let Some(&layer) = layers.get(&name) {
            layer
        } else {
            let offset = tiles.len();
            let layer = 1. + (offset / (256 * 256 * 4)) as f32;
            tiles.resize(offset + 256 * 256 * 4, 0);
            let path = format!("textures/skins/{name}");
            if super::opaque_skin(inv.asset(&path)?, &mut tiles[offset..]).is_err() {
                inv.decode_texture(&path, &mut tiles[offset..])?;
            }
            layers.insert(name, layer);
            layer
        };
        ticks.resize(ticks.len() + count, layer);
    }
    if ticks.is_empty() {
        return Err(invalid("empty sensor IFL"));
    }
    Ok(ticks)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_station_holds_open_and_restarts_the_service_loop() {
        let clip = Clip {
            counts: [3, 4],
            durations: [0.5, 1.],
            ..Default::default()
        };
        assert_eq!(clip.field_sample(250, None)[..3], [1., 2., 0.]);
        assert_eq!(clip.field_sample(900, None)[..3], [2., 2., 0.]);
        assert_eq!(clip.field_sample(900, Some(0.25))[..3], [4., 5., 0.]);
        assert_eq!(clip.field_sample(1900, None)[..3], [2., 2., 0.]);
        assert_eq!(clip.field_sample(2000, Some(0.))[..3], [3., 4., 0.]);
    }

    #[test]
    fn opening_plays_once_and_the_loop_wraps_to_its_own_first_key() {
        let clip = Clip {
            counts: [3, 4],
            durations: [0.5, 1.],
            delay_ms: 750,
            light_layers: vec![2., 3.],
            visible: 0,
            camera_eye: None,
        };
        assert_eq!(clip.sample(0), [0., 1., 0., 2.]);
        assert_eq!(clip.sample(375), [1., 2., 0.5, 2.]);
        assert_eq!(clip.sample(500), [3., 4., 0., 2.]);
        assert_eq!(clip.sample(1375), [6., 3., 0.5, 3.]);
        assert_eq!(clip.sample(1500)[..3], clip.sample(500)[..3]);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn original_sensor_mounts_stay_fixed_and_the_heads_turn() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let satchel = &settings.satchel.as_ref().unwrap().shape;
        let charge = super::super::Model::decode_mesh(
            inv.asset(&format!("shapes/{satchel}")).unwrap(),
            true,
            None,
            super::super::Variant::Sensor,
        )
        .unwrap();
        let clip = charge.sensor.unwrap();
        assert_eq!(clip.counts, [51, 31]);
        assert!(charge
            .loader
            .chunks_exact(clip.stride())
            .any(|bone| bone[0][4..7] != bone[50][4..7]));
        assert!(charge
            .loader
            .chunks_exact(clip.stride())
            .any(|bone| bone[51..].windows(2).any(|w| w[0][7] != w[1][7])));
        let camera = &settings.grenade.as_ref().unwrap().camera_shape;
        let model = super::super::Model::decode_mesh(
            inv.asset(&format!("shapes/{camera}")).unwrap(),
            true,
            None,
            super::super::Variant::Sensor,
        )
        .unwrap();
        let clip = model.sensor.unwrap();
        let [pivot, lens] = clip.camera_eye.unwrap();
        assert!(pivot > 0. && lens > 0.);
        assert_eq!(clip.counts, [16, 1]);
        assert!((clip.durations[0] - 0.5).abs() < 0.00001);
        assert!(model
            .loader
            .chunks_exact(clip.stride())
            .any(|track| track[0] != track[15]));
        assert!(model
            .loader
            .chunks_exact(clip.stride())
            .all(|track| track[15] == track[16]));
        for (config, base, head, frames) in [
            (&settings.sensor_packs[0], "Wallmount16", "SpinnerA16", 31),
            (&settings.sensor_packs[1], "Base28", "DishTop28", 30),
        ] {
            let config = config.as_ref().unwrap();
            assert_eq!(config.power_delay_ms, 750);
            let bytes = inv.asset(&format!("shapes/{}", config.shape)).unwrap();
            let model =
                super::super::Model::decode_mesh(bytes, true, None, super::super::Variant::Sensor)
                    .unwrap();
            let clip = model.sensor.unwrap();
            assert_eq!(clip.counts, [16, frames]);
            assert!((clip.durations[0] - 0.5).abs() < 0.00001);
            let names =
                super::super::armour::bone_names(bytes, &model.nodes, b"Shape\0Start\0").unwrap();
            let track = |name: &str| {
                let id = names.iter().position(|&n| n == name).unwrap();
                &model.loader[id * clip.stride()..(id + 1) * clip.stride()]
            };
            let mount = track(base);
            assert!(mount.iter().all(|v| v == &mount[0]));
            let top = track(head);
            assert!((top[15][6] - top[0][6]).abs() > 0.02);
            let dot: f32 = top[16][..4]
                .iter()
                .zip(&top[16 + frames / 4])
                .map(|(a, b)| a * b)
                .sum();
            assert!(dot.abs() < 0.95);
        }
    }
}
