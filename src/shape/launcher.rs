//! DTS 23 weapon sequences as joint changes from the static mesh pose.
use super::{
    armour::{attachment, blend, bone_names, compose},
    invalid, io, rotate, Node, Stream,
};
use crate::image_state::Sequence;

mod disc;
pub(super) use disc::{Disc, Lights};

pub type Pose = [[f32; 8]; 3];
pub const REST: Pose = [[0., 0., 0., 1., 0., 0., 0., 0.]; 3];

#[derive(Clone)]
pub(crate) struct Animation {
    groups: Vec<usize>,
    fire: Vec<[Pose; 2]>,
    reload: Vec<[Pose; 2]>,
}

pub(super) fn inverse(mut n: Node) -> Node {
    for v in &mut n.q[..3] {
        *v = -*v;
    }
    n.offset = rotate(n.q, n.offset.map(|v| -v));
    n
}
pub(super) fn world(nodes: &[Node], id: usize) -> io::Result<Node> {
    let mut node = nodes[id];
    let mut parent = node.parent;
    while parent != u32::MAX as usize {
        node = compose(nodes[parent], node)?;
        parent = nodes[parent].parent;
    }
    Ok(node)
}
fn pack(n: Node) -> [f32; 8] {
    let [a, b, c, d] = n.q;
    let [x, y, z] = n.offset;
    [a, b, c, d, x, y, z, 0.]
}

pub(super) fn mask(s: &mut Stream) -> io::Result<usize> {
    if s.u32()? != 0 {
        return Err(invalid("launcher channel mask"));
    }
    match s.u32()? {
        0 => Ok(0),
        1 => s.u32(),
        _ => Err(invalid("oversized launcher mask")),
    }
}

// The repair gun opens the emitter panels below the spinning cowling.
// Bake each track relative to bind pose, then apply spin after opening.
pub(super) fn repair_keys(
    bytes: &[u8],
    nodes: &[Node],
    mut translations: Stream,
    mut rotations: Stream,
    mut tail: Stream,
) -> io::Result<Vec<[f32; 8]>> {
    const N: usize = 30;
    let names = bone_names(bytes, nodes, b"Shape\0Start\0")?;
    if nodes.len() != N || tail.u32()? != 2 {
        return Err(invalid("unexpected repair skeleton"));
    }
    let mut keys = vec![[0.; 8]; N * 34];
    let first = bytes
        .windows(12)
        .position(|w| w == b"Shape\0Start\0")
        .ok_or_else(|| invalid("missing repair names"))?;
    for (label, frames, start, rotation_base, translation_base) in
        [("Activate", 16, 0, 0, 0), ("Spin", 18, 16, 64, 96)]
    {
        let id = tail
            .u32()?
            .checked_sub(nodes[0].name_index)
            .ok_or_else(|| invalid("repair track name"))?;
        let flags = tail.u32()?;
        let length = tail.u32()?;
        let [duration] = tail.floats()?;
        tail.skip(3)?;
        if bytes[first..].split(|&b| b == 0).nth(id) != Some(label.as_bytes())
            || length != frames
            || !(0.01..10.).contains(&duration)
            || tail.u32()? != rotation_base
            || tail.u32()? != translation_base
            || (flags & 16 != 0) != (label == "Spin")
        {
            return Err(invalid("unsupported repair track"));
        }
        tail.skip(6)?;
        let r = mask(&mut tail)?;
        let t = mask(&mut tail)?;
        if label == "Spin"
            && (r.count_ones() != 1
                || names.get(r.trailing_zeros() as usize) != Some(&"dumSpin")
                || t != 0)
        {
            return Err(invalid("unsupported repair pivot"));
        }
        for _ in 0..6 {
            if mask(&mut tail)? != 0 {
                return Err(invalid("unsupported repair channels"));
            }
        }
        let mut local = nodes.repeat(frames);
        for i in 0..N {
            for pose in local.as_chunks_mut::<N>().0 {
                if r & (1 << i) != 0 {
                    for v in &mut pose[i].q {
                        *v = rotations.u16()? as i16 as f32 / 32767.;
                    }
                }
                if t & (1 << i) != 0 {
                    pose[i].offset = translations.floats()?;
                }
            }
            let bind = inverse(world(nodes, i)?);
            for (j, pose) in local.as_chunks::<N>().0.iter().enumerate() {
                let mut key = pack(compose(world(pose, i)?, bind)?);
                key[7] = duration;
                keys[i * 34 + start + j] = key;
            }
        }
    }
    if !translations.0.is_empty() || !rotations.0.is_empty() {
        return Err(invalid("unused repair keys"));
    }
    Ok(keys)
}

// First-person mortar. Bake each joint's change from bind pose, including
// the parent motion, so the renderer needs only two neighbouring keys.
pub(super) fn mortar_recoil(
    bytes: &[u8],
    nodes: &[Node],
    mut translations: Stream,
    mut rotations: Stream,
    mut tail: Stream,
) -> io::Result<Vec<[f32; 8]>> {
    const N: usize = 34;
    const FRAMES: usize = 34;
    let first = bytes
        .windows(12)
        .position(|w| w == b"Shape\0Start\0")
        .ok_or_else(|| invalid("missing mortar names"))?;
    if nodes.len() != N || tail.u32()? != 1 {
        return Err(invalid("unexpected mortar skeleton"));
    }
    let name = tail
        .u32()?
        .checked_sub(nodes[0].name_index)
        .ok_or_else(|| invalid("invalid mortar name"))?;
    if bytes[first..].split(|&b| b == 0).nth(name) != Some(b"Recoil")
        || tail.u32()? != 16
        || tail.u32()? != FRAMES
        || !(0.01..10.).contains(&tail.floats::<1>()?[0])
    {
        return Err(invalid("unexpected mortar sequence"));
    }
    tail.skip(3)?;
    if tail.u32()? != 0 || tail.u32()? != 0 {
        return Err(invalid("invalid mortar key base"));
    }
    tail.skip(6)?;
    let r = mask(&mut tail)?;
    let t = mask(&mut tail)?;
    for _ in 0..6 {
        if mask(&mut tail)? != 0 {
            return Err(invalid("unsupported mortar track"));
        }
    }
    let mut local = nodes.repeat(FRAMES);
    for i in 0..N {
        for pose in local.as_chunks_mut::<N>().0 {
            if r & (1 << i) != 0 {
                for x in &mut pose[i].q {
                    *x = rotations.u16()? as i16 as f32 / 32767.;
                }
            }
            if t & (1 << i) != 0 {
                pose[i].offset = translations.floats()?;
                if pose[i].offset.iter().any(|x| x.abs() > 4.) {
                    return Err(invalid("invalid mortar displacement"));
                }
            }
        }
    }
    if !translations.0.is_empty() || !rotations.0.is_empty() {
        return Err(invalid("unconsumed mortar keys"));
    }
    let mut keys = Vec::with_capacity(N * FRAMES);
    for i in 0..N {
        let bind = inverse(world(nodes, i)?);
        for pose in local.as_chunks::<N>().0 {
            keys.push(pack(compose(world(pose, i)?, bind)?));
        }
    }
    Ok(keys)
}

#[derive(Clone)]
pub(crate) struct Tracks {
    pub grenade: Animation,
    pub disc: Disc,
    pub lights: Lights,
    pub chain: Spin,
}

#[derive(Clone)]
pub(crate) struct Spin {
    pub(super) groups: Vec<usize>,
    duration: f64,
    keys: Vec<[Pose; 2]>,
}

impl Spin {
    pub(super) fn read(
        bytes: &[u8],
        nodes: &[Node],
        mut rotations: Stream,
        mut tail: Stream,
    ) -> io::Result<Self> {
        let names = bone_names(bytes, nodes, b"Shape\0Start\0")?;
        let index = |name: &str| {
            names
                .iter()
                .position(|&n| n.eq_ignore_ascii_case(name))
                .ok_or_else(|| invalid("missing chaingun joint"))
        };
        let pivot = index("DumSpin")?;
        let child = index("Chg_boxBottom60")?;
        let flash = index("DumMuzzleflashRotate")?;
        if nodes.len() > 32 || pivot >= child || nodes[child].parent != pivot || tail.u32()? != 3 {
            return Err(invalid("unexpected chaingun skeleton"));
        }
        let first = bytes
            .windows(12)
            .position(|w| w == b"Shape\0Start\0")
            .ok_or_else(|| invalid("missing chaingun names"))?;
        let mut sequence = |label: &[u8], base, channels| {
            let slot = tail
                .u32()?
                .checked_sub(nodes[0].name_index)
                .ok_or_else(|| invalid("invalid chaingun name"))?;
            if bytes[first..].split(|&b| b == 0).nth(slot) != Some(label) || tail.u32()? != 16 {
                return Err(invalid("unexpected chaingun sequence"));
            }
            let count = tail.u32()?;
            let duration = tail.floats::<1>()?[0];
            tail.skip(3)?;
            if !(2..=1024).contains(&count)
                || !(0.01..60.).contains(&duration)
                || tail.u32()? != base
            {
                return Err(invalid("invalid chaingun timing or key base"));
            }
            tail.skip(7)?;
            if mask(&mut tail)? != channels {
                return Err(invalid("unexpected chaingun rotation channels"));
            }
            for _ in 0..7 {
                if mask(&mut tail)? != 0 {
                    return Err(invalid("unsupported chaingun channel"));
                }
            }
            Ok((count, duration as f64))
        };
        // Fire rotates only the hidden flash planes. Their separate Fire_Vis
        // track doesn't affect the solid weapon or our billboard flash.
        let (fire, _) = sequence(b"Fire", 0, 1usize << flash)?;
        rotations.take(8 * fire)?;
        let (frames, duration) = sequence(b"Spin", fire, (1usize << pivot) | (1usize << child))?;
        let mut bottom = Stream(rotations.0);
        let mut barrel = Stream(bottom.take(8 * frames)?);
        if bottom.0.len() != 8 * frames {
            return Err(invalid("invalid chaingun key count"));
        }
        let mut groups = Vec::new();
        for (i, node) in nodes.iter().enumerate() {
            groups.push(if i == pivot {
                1
            } else if i == child {
                2
            } else {
                groups.get(node.parent).copied().unwrap_or(0)
            });
        }
        let grip = attachment(bytes, nodes, "Mountpoint")?;
        let mut local = nodes.to_vec();
        let mut keys = vec![[REST; 2]; frames];
        for key in &mut keys {
            for (group, (joint, channel)) in [(pivot, &mut barrel), (child, &mut bottom)]
                .into_iter()
                .enumerate()
            {
                for v in &mut local[joint].q {
                    *v = channel.u16()? as i16 as f32 / 32767.;
                }
                let delta = compose(world(&local, joint)?, inverse(world(nodes, joint)?))?;
                key[0][group] = pack(delta);
                key[1][group] = pack(compose(inverse(grip), compose(delta, grip)?)?);
            }
        }
        Ok(Self {
            groups,
            duration,
            keys,
        })
    }

    pub(crate) fn sample(&self, seconds: f64, mounted: bool) -> Pose {
        let count = self.keys.len();
        let phase = seconds.rem_euclid(self.duration) / self.duration * count as f64;
        let i = phase as usize % count;
        let j = (i + 1) % count;
        let space = usize::from(mounted);
        std::array::from_fn(|g| {
            blend(
                self.keys[i][space][g],
                self.keys[j][space][g],
                phase.fract() as f32,
            )
        })
    }
}

impl Animation {
    pub(super) fn read(
        bytes: &[u8],
        nodes: &[Node],
        mut translations: Stream,
        mut rotations: Stream,
        mut tail: Stream,
    ) -> io::Result<Self> {
        let names = bone_names(bytes, nodes, b"Shape\0Start\0")?;
        let index = |label: &str| {
            names
                .iter()
                .position(|&n| n.eq_ignore_ascii_case(label))
                .ok_or_else(|| invalid("missing launcher joint"))
        };
        let ids = [
            index("DumReload")?,
            index("DumFire")?,
            index("Gn_loader65")?,
        ];
        if nodes.len() > 32 || tail.u32()? != 2 {
            return Err(invalid("unexpected launcher sequences"));
        }
        let grip = attachment(bytes, nodes, "Mountpoint")?;
        // Model-space vertex deltas are also valid in the weapon grip space
        // for this file because the grip is translated without a rotation.
        if grip.q != [0., 0., 0., 1.] {
            return Err(invalid("unexpected launcher grip orientation"));
        }
        let mut groups = Vec::new();
        for (i, n) in nodes.iter().enumerate() {
            groups.push(
                ids.iter()
                    .position(|&j| j == i)
                    .map_or_else(|| groups.get(n.parent).copied().unwrap_or(0), |j| j + 1),
            );
        }
        if groups[index("Muzzlepoint")?] != 0 {
            return Err(invalid("animated launcher muzzle unsupported"));
        }
        let mut read = |label: &[u8],
                        expected_r: usize,
                        expected_t: usize,
                        rbase: usize,
                        tbase: usize|
         -> io::Result<Vec<[Pose; 2]>> {
            let name = tail.u32()?;
            let first = bytes
                .windows(12)
                .position(|w| w == b"Shape\0Start\0")
                .ok_or_else(|| invalid("missing launcher names"))?;
            let slot = name
                .checked_sub(nodes[0].name_index)
                .ok_or_else(|| invalid("invalid launcher name"))?;
            if bytes[first..].split(|&b| b == 0).nth(slot) != Some(label) || tail.u32()? != 0 {
                return Err(invalid("unexpected launcher sequence"));
            }
            let frames = tail.u32()?;
            let [duration] = tail.floats()?;
            if !(2..=128).contains(&frames) || !(0.01..=10.).contains(&duration) {
                return Err(invalid("invalid launcher frames"));
            }
            tail.skip(3)?;
            if tail.u32()? != rbase || tail.u32()? != tbase {
                return Err(invalid("invalid launcher key base"));
            }
            tail.skip(6)?;
            if mask(&mut tail)? != expected_r || mask(&mut tail)? != expected_t {
                return Err(invalid("unexpected launcher tracks"));
            }
            // Scale, decal, IFL and visibility masks are empty.
            for _ in 0..4 {
                if mask(&mut tail)? != 0 {
                    return Err(invalid("unsupported launcher channel"));
                }
            }
            if mask(&mut tail)? != if label == b"Reload" { 1 << 9 } else { 0 }
                || mask(&mut tail)? != 0
            {
                return Err(invalid("unexpected loader object channel"));
            }
            let mut local = nodes.repeat(frames);
            for i in 0..nodes.len() {
                for frame in local.chunks_exact_mut(nodes.len()) {
                    if expected_r & (1 << i) != 0 {
                        for v in &mut frame[i].q {
                            *v = rotations.u16()? as i16 as f32 / 32767.;
                        }
                    }
                    if expected_t & (1 << i) != 0 {
                        frame[i].offset = translations.floats()?;
                        if frame[i].offset.iter().any(|v| v.abs() > 4.) {
                            return Err(invalid("invalid launcher displacement"));
                        }
                    }
                }
            }
            let mut keys = Vec::new();
            for frame in local.chunks_exact(nodes.len()) {
                let mut key = [REST; 2];
                for (group, id) in ids.into_iter().enumerate() {
                    let delta = compose(world(frame, id)?, inverse(world(nodes, id)?))?;
                    key[0][group] = pack(delta);
                    key[1][group] = pack(compose(inverse(grip), compose(delta, grip)?)?);
                }
                keys.push(key);
            }
            Ok(keys)
        };
        let fire = read(b"Fire", 0, 1 << ids[1], 0, 0)?;
        let reload = read(
            b"Reload",
            (1 << ids[0]) | (1 << ids[2]),
            1 << ids[2],
            0,
            fire.len(),
        )?;
        if !translations.0.is_empty() || !rotations.0.is_empty() {
            return Err(invalid("unconsumed launcher keys"));
        }
        Ok(Self {
            groups,
            fire,
            reload,
        })
    }
    pub(super) fn frame_count(&self) -> usize {
        self.reload.len() + 1
    }

    pub(super) fn loader(
        &self,
        nodes: &[Node],
        id: usize,
        positions: &[u8],
        normals: &[u8],
        count: usize,
    ) -> io::Result<Vec<[f32; 8]>> {
        let frames = self.frame_count();
        if count == 0
            || count > 4096
            || positions.len() != count * frames * 12
            || normals.len() != positions.len()
        {
            return Err(invalid("invalid launcher loader frames"));
        }
        let q = world(nodes, id)?.q;
        let mut out = Vec::with_capacity(count * frames);
        for i in 0..count {
            let delta = |data: &[u8], frame: usize| -> io::Result<[f32; 3]> {
                let a = Stream(&data[i * 12..]).floats::<3>()?;
                let b = Stream(&data[(frame * count + i) * 12..]).floats::<3>()?;
                let diff = std::array::from_fn(|j| b[j] - a[j]);
                if diff.iter().any(|x| x.abs() > 2.01) {
                    return Err(invalid("invalid loader vertex"));
                }
                Ok(rotate(q, diff))
            };
            for frame in 0..frames {
                let [x, y, z] = delta(positions, frame)?;
                let [a, b, c] = delta(normals, frame)?;
                out.push([x, y, z, 0., a, b, c, 0.]);
            }
        }
        Ok(out)
    }
    pub(super) fn group(&self, node: usize) -> usize {
        self.groups[node]
    }
    pub(crate) fn sample(&self, (sequence, progress): (Sequence, f32), mounted: bool) -> Pose {
        let keys = match sequence {
            Sequence::Fire => &self.fire,
            Sequence::Reload => &self.reload,
            _ => return REST,
        };
        let phase = progress.clamp(0., 1.) * (keys.len() - 1) as f32;
        let i = phase as usize;
        let j = (i + 1).min(keys.len() - 1);
        let space = usize::from(mounted);
        let mut pose =
            std::array::from_fn(|k| blend(keys[i][space][k], keys[j][space][k], phase.fract()));
        if sequence == Sequence::Reload {
            pose[2][7] = phase + 1.;
        }
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{combat::Weapon, shape::Model, Inventory, INSTALLER};
    #[test]
    fn spin_blends_across_the_loop_in_both_spaces() {
        let mut end = [REST; 2];
        end[0][0][4] = 1.;
        end[1][0][4] = 2.;
        let spin = Spin {
            groups: vec![],
            duration: 2.,
            keys: vec![[REST; 2], end],
        };
        assert_eq!(spin.sample(1.75, false)[0][4], 0.25);
        assert_eq!(spin.sample(3.75, true)[0][4], 0.5);
        assert_eq!(spin.sample(2., true), REST);
    }

    #[test]
    fn samples_both_spaces_without_wrapping_the_last_frame() {
        let mut end = [REST; 2];
        end[0][1][5] = -0.1;
        end[1][1][5] = -0.2;
        let anim = Animation {
            groups: Vec::new(),
            fire: vec![[REST; 2], end],
            reload: vec![[REST; 2], end],
        };
        assert_eq!(anim.sample((Sequence::Fire, 0.5), false)[1][5], -0.05);
        assert_eq!(anim.sample((Sequence::Fire, 0.5), true)[1][5], -0.1);
        assert_eq!(anim.sample((Sequence::Reload, 1.), true)[2][7], 2.);
        assert_eq!(anim.sample((Sequence::Other, 0.5), true), REST);
    }

    #[test]
    #[ignore = "requires the local installer"]
    fn launcher_tracks_grip_and_loader_frames() {
        let (inv, _) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
        let guns = inv.arsenal().unwrap();
        // Transparent texels retain their painted colour on opaque weapons.
        for &start in &guns.starts[..4] {
            let layer = guns.mesh.vertices[start][3] as usize;
            let tile = &guns.mesh.tiles[layer * 256 * 256 * 4..(layer + 1) * 256 * 256 * 4];
            assert!(
                tile.as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[0] > p[3].saturating_add(32)),
                "layer {layer}"
            );
        }
        let spin = &guns.animation.chain;
        assert_eq!(spin.keys.len(), 120);
        assert!((spin.duration - 4.).abs() < 1e-4);
        let chain = &guns.mesh.vertices[guns.starts[1]..guns.starts[2]];
        for node in 4..=10 {
            let group = match node {
                8 => 2.,
                10 => 0.,
                _ => 1.,
            };
            assert!(chain.iter().any(|v| v[6] == node as f32 && v[7] == group));
        }
        let model = spin.sample(spin.duration / 120., false);
        let mounted = spin.sample(spin.duration / 120., true);
        let grip = guns.mounts[1].offset;
        for group in 0..2 {
            let a = model[group];
            let b = mounted[group];
            assert!(a[1].abs() > 0.17);
            let pivot = rotate(a[..4].try_into().unwrap(), grip);
            for i in 0..3 {
                assert!((pivot[i] + a[i + 4] - grip[i] - b[i + 4]).abs() < 1e-5);
            }
        }
        let mut bad = inv.asset("shapes/weapon_chaingun.dts").unwrap().to_vec();
        let tail = 16 + 4 * u32::from_le_bytes(bad[4..8].try_into().unwrap()) as usize;
        bad[tail + 4 + 128 + 12..tail + 4 + 128 + 16].copy_from_slice(&0f32.to_le_bytes());
        assert!(Model::decode_mesh(
            &bad,
            false,
            Some(Weapon::Chain),
            crate::shape::Variant::Standard
        )
        .is_err());
        let anim = &guns.animation.grenade;
        assert_eq!((anim.fire.len(), anim.reload.len()), (11, 13));
        let (loader, recoil) = guns.loader.split_at(122 * 14);
        assert_eq!(recoil.len(), 34 * 34);
        assert!(recoil
            .as_chunks::<34>()
            .0
            .iter()
            .any(|k| k.iter().any(|p| (p[5] - k[0][5]).abs() > 0.02)));
        assert!(guns.mesh.vertices[guns.starts[3]..]
            .iter()
            .all(|v| v[11] as usize + 33 < guns.loader.len()));
        assert!(loader
            .as_chunks::<14>()
            .0
            .iter()
            .all(|keys| keys[0] == [0.; 8]));
        assert!(loader
            .iter()
            .any(|p| p[..3].iter().any(|x| x.abs() > 0.001)));
        let slot = Weapon::Grenade as usize;
        let vertices = &guns.mesh.vertices;
        assert!(vertices[..guns.starts[1]]
            .iter()
            .all(|v| (v[7] == 1.) == (v[6] as usize == guns.animation.disc.joint)));
        for group in 1..=3 {
            assert!(vertices[guns.starts[slot]..]
                .iter()
                .any(|v| v[7] == group as f32));
        }
        for v in vertices.iter().filter(|v| v[7] == 3.) {
            assert!(v[11] as usize + 13 < guns.loader.len());
        }
        let fire = anim.sample((Sequence::Fire, 0.1), false);
        assert!((fire[1][5] + 0.1004).abs() < 0.0001);
        assert_eq!(fire[0], REST[0]);
        let grip = guns.mounts[slot].offset;
        let model = anim.sample((Sequence::Reload, 0.5), false);
        let hand = anim.sample((Sequence::Reload, 0.5), true);
        for (a, b) in model.iter().zip(hand) {
            let pivot = rotate(a[..4].try_into().unwrap(), grip);
            for i in 0..3 {
                assert!((pivot[i] + a[i + 4] - grip[i] - b[i + 4]).abs() < 1e-5);
            }
        }
        let mut bad = inv
            .asset("shapes/weapon_grenade_launcher.dts")
            .unwrap()
            .to_vec();
        let tail = 16 + 4 * u32::from_le_bytes(bad[4..8].try_into().unwrap()) as usize;
        bad[tail + 12..tail + 16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Model::decode_mesh(
            &bad,
            false,
            Some(Weapon::Grenade),
            crate::shape::Variant::Standard
        )
        .is_err());
    }
}
