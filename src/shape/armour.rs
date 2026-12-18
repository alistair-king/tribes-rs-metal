//! Torque rigid player parts with external version 22 locomotion and additive look tracks.
use super::{invalid, io, rotate, Inventory, Model, Node, Stream, V};

pub struct Armour {
    /// XYZ and node, XYZ normal and padding, UV, weapon layer plus one (zero for skin), padding.
    pub vertices: Vec<[f32; 12]>,
    /// Frame-major world-relative bone transforms, quaternion then translation.
    pub poses: Vec<[f32; 8]>,
    pub nodes: usize,
    pub root_frames: usize,
    pub stride: f32,
    mount: usize,
    pub(crate) aim: AimRig,
    pub duration: f32,
    pub pixels: Vec<u8>,
}

fn normalized(mut q: [f32; 4]) -> io::Result<[f32; 4]> {
    let len = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !(0.98..=1.02).contains(&len) {
        return Err(invalid("invalid armour quaternion"));
    }
    for x in &mut q {
        *x /= len;
    }
    Ok(q)
}

pub(super) fn compose(parent: Node, mut child: Node) -> io::Result<Node> {
    let t = rotate(parent.q, child.offset);
    child.offset = std::array::from_fn(|i| parent.offset[i] + t[i]);
    // rotate() uses the conjugate of the usual Hamilton convention.
    let [x, y, z, w] = child.q;
    let [a, b, c, d] = parent.q;
    child.q = normalized([
        w * a + d * x + y * c - z * b,
        w * b + d * y + z * a - x * c,
        w * c + d * z + x * b - y * a,
        w * d - x * a - y * b - z * c,
    ])?;
    Ok(child)
}

// The three player shapes use contiguous names beginning with the pelvis.
// Earlier material/guard bytes are not part of this string table.
pub(super) fn bone_names<'a>(
    bytes: &'a [u8],
    nodes: &[Node],
    marker: &[u8],
) -> io::Result<Vec<&'a str>> {
    let mut header = Stream(bytes);
    if !matches!(header.u32()? & 255, 22 | 23) {
        return Err(invalid("expected DTS 22 or 23 node names"));
    }
    let total = header.u32()?;
    header.skip(1)?;
    let chars = header.u32()?;
    let section = header
        .take(total * 4)?
        .get(chars * 4..)
        .ok_or_else(|| invalid("invalid DTS strings"))?;

    let start = section
        .windows(marker.len())
        .position(|s| s == marker)
        .ok_or_else(|| invalid("missing DTS node name table"))?;
    let mut split = section[start..].split(|&b| b == 0);
    nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            if n.name_index != nodes[0].name_index + i {
                return Err(invalid("non-contiguous bone names"));
            }
            std::str::from_utf8(split.next().ok_or_else(|| invalid("missing bone name"))?)
                .map_err(|_| invalid("invalid bone name"))
        })
        .collect()
}

pub(super) fn attachment(bytes: &[u8], nodes: &[Node], label: &str) -> io::Result<Node> {
    let names = bone_names(bytes, nodes, b"Shape\0Start\0")?;
    let slot = names
        .iter()
        .position(|name| name.eq_ignore_ascii_case(label))
        .ok_or_else(|| invalid(&format!("missing attachment {label}")))?;
    let mut transform = nodes[slot];
    let mut parent = transform.parent;
    while parent != u32::MAX as usize {
        transform = compose(nodes[parent], transform)?;
        parent = nodes[parent].parent;
    }
    Ok(transform)
}

impl Armour {
    /// Transform the arsenal's model-space vertices into the grip frame,
    /// then skin them as rigid parts of the animated hand.
    pub fn equip(&mut self, arsenal: &super::Arsenal, weapon: crate::combat::Weapon) {
        let slot = weapon as usize;
        let grip = arsenal.mounts[slot];
        let [a, b, c, w] = grip.q;
        let inverse = [-a, -b, -c, w];
        self.aim.muzzle = rotate(
            inverse,
            std::array::from_fn(|i| arsenal.muzzles[slot][i] - grip.offset[i]),
        );
        self.vertices.retain(|v| v[10] == 0.);
        for v in &arsenal.mesh.vertices[arsenal.starts[slot]..arsenal.starts[slot + 1]] {
            let [x, y, z] = rotate(inverse, std::array::from_fn(|i| v[i] - grip.offset[i]));
            let [nx, ny, nz] = rotate(inverse, [v[8], v[9], v[10]]);
            self.vertices.push([
                x,
                y,
                z,
                self.mount as f32,
                nx,
                ny,
                nz,
                v[11],
                v[4],
                v[5],
                1. + v[3],
                v[7],
            ]);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Track {
    Root,
    Forward,
    Side,
    Back,
    Look,
}

#[derive(Clone)]
pub(crate) struct AimRig {
    mount: usize,
    upper: Vec<bool>,
    look: Clip,
    root: Clip,
    forward: Clip,
    side: Clip,
    back: Clip,
    muzzle: [f32; 3],
}

#[derive(Clone)]
struct Clip {
    bones: Vec<[f32; 8]>,
    duration: f32,
    stride: f32,
}

/// A single CPU-sampled pose, shared by the muzzle calculation and Metal.
/// The supplied armour skeletons contain at most 36 rigid nodes.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct TargetPose {
    pub bones: [[f32; 8]; 36],
    pub count: u32,
}
impl Default for TargetPose {
    fn default() -> Self {
        Self {
            bones: [[0.; 8]; 36],
            count: 0,
        }
    }
}

pub(super) fn blend(a: [f32; 8], mut b: [f32; 8], t: f32) -> [f32; 8] {
    if a[..4].iter().zip(&b).map(|(x, y)| x * y).sum::<f32>() < 0. {
        for q in &mut b[..4] {
            *q = -*q;
        }
    }
    let mut out: [f32; 8] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
    let length = out[..4].iter().map(|q| q * q).sum::<f32>().sqrt();
    for q in &mut out[..4] {
        *q /= length;
    }
    out
}

impl AimRig {
    // Select the authored look keys by measured Mount0 elevation. The keys
    // need not have uniform angular spacing or symmetric end angles.
    fn look_keys(&self, pitch: f32) -> (usize, usize, f32) {
        let n = self.upper.len();
        let mut prev = 0.;
        for (i, pose) in self.look.bones.chunks_exact(n).enumerate() {
            let q = pose[self.mount][..4].try_into().unwrap();
            let [x, y, z] = rotate(q, [0., 1., 0.]);
            let angle = z.atan2(x.hypot(y));
            if i == 0 && pitch >= angle {
                return (0, 0, 0.);
            }
            if i > 0 && pitch >= angle {
                return (
                    (i - 1) * n,
                    i * n,
                    ((prev - pitch) / (prev - angle)).clamp(0., 1.),
                );
            }
            prev = angle;
        }
        let last = self.look.bones.len() - n;
        (last, last, 0.)
    }

    pub(crate) fn sample(
        &self,
        travel: f32,
        local_velocity: [f32; 2],
        phase_offset: f32,
        [pitch, twist, weight]: [f32; 3],
        out: &mut TargetPose,
    ) -> V {
        let [x, y] = local_velocity;
        let (clip, phase) = if x.abs().max(y.abs()) < 0.001 {
            (&self.root, travel / self.root.duration)
        } else if x.abs() > y.abs() {
            (&self.side, -x.signum() * travel / self.side.stride)
        } else if y < 0. {
            (&self.back, travel / self.back.stride)
        } else {
            (&self.forward, travel / self.forward.stride)
        };
        let n = self.upper.len();
        out.count = n as u32;
        let frames = clip.bones.len() / n;
        let phase = (phase + phase_offset).rem_euclid(1.) * frames as f32;
        let a = phase as usize % frames * n;
        let b = (a + n) % clip.bones.len();
        let (lo, hi, t) = self.look_keys(pitch);
        let pelvis = blend(clip.bones[a], clip.bones[b], phase.fract());
        // Rotate spine descendants about the moving pelvis, keeping both
        // hands, the head and Mount0 in the same frame. Torque stores the
        // conjugate quaternion, so positive yaw uses negative half-angle.
        let (s, c) = (-twist * 0.5).sin_cos();
        for (i, &upper) in self.upper.iter().enumerate() {
            let gait = blend(clip.bones[a + i], clip.bones[b + i], phase.fract());
            out.bones[i] = if upper {
                let bone = blend(self.look.bones[lo + i], self.look.bones[hi + i], t);
                let [x, y, z, w, _, _, _, _] = bone;
                let offset = rotate(
                    [0., 0., s, c],
                    std::array::from_fn(|j| bone[j + 4] - self.look.bones[lo][j + 4]),
                );
                let turned = [
                    c * x + s * y,
                    c * y - s * x,
                    c * z + s * w,
                    c * w - s * z,
                    pelvis[4] + offset[0],
                    pelvis[5] + offset[1],
                    pelvis[6] + offset[2],
                    0.,
                ];
                blend(gait, turned, weight)
            } else {
                gait
            };
        }
        self.muzzle_point(out)
    }

    pub(crate) fn muzzle_point(&self, out: &TargetPose) -> V {
        let mount = out.bones[self.mount];
        let p = rotate(mount[..4].try_into().unwrap(), self.muzzle);
        std::array::from_fn(|i| mount[i + 4] + p[i])
    }
}

fn poses(
    bytes: &[u8],
    names: &[&str],
    nodes: &[Node],
    track: Track,
    base: Option<&[Node]>,
) -> io::Result<(Clip, Vec<Node>)> {
    let mut s = Stream(bytes);
    if s.u32()? != 22 {
        return Err(invalid("unsupported DSQ version"));
    }
    let count = s.u32()?;
    if count == 0 || count > 32 || count > nodes.len() {
        return Err(invalid("invalid DSQ track count"));
    }
    let mut map = Vec::new();
    for _ in 0..count {
        let len = s.u32()?;
        let name = s.take(len)?;
        let idx = names
            .iter()
            .position(|n| n.as_bytes().eq_ignore_ascii_case(name))
            .ok_or_else(|| invalid("missing DSQ bone"))?;
        if map.contains(&idx) {
            return Err(invalid("duplicate DSQ bone"));
        }
        map.push(idx);
    }
    if s.u32()? != 0 {
        return Err(invalid("unexpected DSQ object names"));
    }
    let objects = s.u32()?;
    let nr = s.u32()?;
    let mut rotations = Stream(s.take(nr * 8)?);
    let nt = s.u32()?;
    let mut translations = Stream(s.take(nt * 12)?);
    if s.take(12)? != [0; 12] || s.u32()? != 1 {
        return Err(invalid("unsupported DSQ scales or ground frames"));
    }
    let [dx, dy, _] = s.floats::<3>()?;
    let moving = matches!(track, Track::Forward | Track::Side | Track::Back);
    let stride = dx.hypot(dy);
    s.take(8)?;
    let label: &[u8] = match track {
        Track::Root => b"Root",
        Track::Forward => b"Forward",
        Track::Side => b"Side",
        Track::Back => b"Back",
        Track::Look => b"Lookde",
    };
    if s.u32()? != 0 || s.u32()? != 1 {
        return Err(invalid("unexpected DSQ sequence count"));
    }
    let length = s.u32()?;
    let actual = s.take(length)?;
    // The medium side file is labelled Back internally. Its constructor
    // names it side and its ground track travels along negative X.
    let lateral = track == Track::Side && dx < -0.1 && dy.abs() < 0.001;
    if !(actual.eq_ignore_ascii_case(label) || lateral && actual.eq_ignore_ascii_case(b"Back")) {
        return Err(invalid("unexpected armour DSQ sequence"));
    }
    if moving && !(0.1..=10.).contains(&stride) {
        return Err(invalid("invalid ground travel"));
    }
    let flags = s.u32()?;
    let frames = s.u32()?;
    let [duration] = s.floats()?;
    if flags != (if track == Track::Look { 40 } else { 48 })
        || !(2..=256).contains(&frames)
        || !(0.01..=60.).contains(&duration)
    {
        return Err(invalid("invalid DSQ metadata"));
    }
    let triggers = if moving { 2 } else { 0 };
    for expected in [0, 0, 1, 0, 0, 0, objects, 0, 0, triggers] {
        if s.u32()? != expected {
            return Err(invalid("unexpected DSQ track offsets"));
        }
    }
    let [tool_time] = s.floats()?;
    if !(0.0..=duration).contains(&tool_time) {
        return Err(invalid("invalid DSQ tool time"));
    }
    let mut mask = |values: usize| -> io::Result<usize> {
        if s.u32()? != 0 || s.u32()? != 1 {
            return Err(invalid("unsupported DSQ track mask"));
        }
        let m = s.u32()?;
        if m >> count != 0 || m.count_ones() as usize * frames != values {
            return Err(invalid("inconsistent DSQ keys"));
        }
        Ok(m)
    };
    let rm = mask(nr)?;
    let tm = mask(nt)?;
    if s.take(48)? != [0; 48] || s.u32()? != triggers {
        return Err(invalid("unsupported DSQ channels"));
    }
    for _ in 0..triggers {
        s.skip(1)?;
        if !(0. ..=1.).contains(&s.floats::<1>()?[0]) {
            return Err(invalid("invalid DSQ trigger phase"));
        }
    }
    if !s.0.is_empty() {
        return Err(invalid("unexpected DSQ channels"));
    }
    let mut local = nodes.repeat(frames);
    if track == Track::Look {
        for n in &mut local {
            n.q = [0., 0., 0., 1.];
            n.offset = [0.; 3];
        }
    }
    for (i, &j) in map.iter().enumerate() {
        for frame in local.chunks_exact_mut(nodes.len()) {
            if rm & (1 << i) != 0 {
                for v in &mut frame[j].q {
                    *v = rotations.u16()? as i16 as f32 / 32767.;
                }
            }
            if tm & (1 << i) != 0 {
                frame[j].offset = translations.floats()?;
            }
        }
    }
    if let Some(reference) = base {
        for frame in local.chunks_exact_mut(nodes.len()) {
            for (bone, &rest) in frame.iter_mut().zip(reference) {
                *bone = compose(rest, *bone)?;
            }
        }
    }
    let first = local[..nodes.len()].to_vec();
    let mut result = Vec::with_capacity(local.len());
    for frame in local.chunks_exact_mut(nodes.len()) {
        for i in 0..frame.len() {
            let mut bone = frame[i];
            bone.q = normalized(bone.q)?;
            if bone.parent != u32::MAX as usize {
                bone = compose(frame[bone.parent], bone)?;
            }
            frame[i] = bone;
            let [x, y, z, w] = bone.q;
            let [a, b, c] = bone.offset;
            if !bone.offset.iter().all(|x| x.abs() < 16.) {
                return Err(invalid("invalid DSQ bone position"));
            }
            result.push([x, y, z, w, a, b, c, 0.]);
        }
    }
    Ok((
        Clip {
            bones: result,
            duration,
            stride,
        },
        first,
    ))
}

impl Inventory {
    pub fn armour(&self, settings: &crate::settings::Settings) -> io::Result<[Armour; 3]> {
        let load = |[model, clip, run, side, back, look]: &[String; 6]| -> io::Result<Armour> {
            let bytes = self.asset(&format!("shapes/{model}"))?;
            let m = Model::decode(bytes, true)?;
            let rig = &m.nodes;
            let names = bone_names(bytes, rig, b"Bip01 Pelvis\0")?;
            let mount = names
                .iter()
                .position(|n| n.eq_ignore_ascii_case("Mount0"))
                .ok_or_else(|| invalid("missing player Mount0"))?;
            if rig.len() > 36 {
                return Err(invalid("oversized armour rig"));
            }
            let read = |path: &str, track, base| {
                poses(
                    self.asset(&format!("shapes/{path}"))?,
                    &names,
                    rig,
                    track,
                    base,
                )
            };
            let (root, first) = read(clip, Track::Root, None)?;
            let (forward, _) = read(run, Track::Forward, None)?;
            let (side, _) = read(side, Track::Side, None)?;
            let (back, _) = read(back, Track::Back, None)?;
            let (look, _) = read(look, Track::Look, Some(&first))?;
            let duration = root.duration;
            let stride = forward.stride;
            let root_frames = root.bones.len() / rig.len();
            let mut poses = root.bones.clone();
            poses.extend_from_slice(&forward.bones);
            let mut upper = Vec::new();
            for (i, node) in rig.iter().enumerate() {
                upper.push(
                    names[i].eq_ignore_ascii_case("Bip01 Spine")
                        || upper.get(node.parent) == Some(&true),
                );
            }
            if !upper[mount] || names[0] != "Bip01 Pelvis" {
                return Err(invalid("unexpected weapon hierarchy"));
            }
            let aim = AimRig {
                mount,
                upper,
                look,
                root,
                forward,
                side,
                back,
                muzzle: [0.; 3],
            };
            let mut vertices = Vec::with_capacity(m.vertices.len());
            for v in m.vertices {
                if v.node >= rig.len() || v.layer != 0 {
                    return Err(invalid("unexpected armour mesh"));
                }
                let [x, y, z] = v.position;
                let [a, b, c] = v.normal;
                vertices.push([
                    x,
                    y,
                    z,
                    v.node as f32,
                    a,
                    b,
                    c,
                    0.,
                    v.uv[0],
                    v.uv[1],
                    0.,
                    0.,
                ]);
            }
            let png = self.asset(&format!("textures/{}.png", m.names[0]))?;
            let mut pixels = vec![0; 256 * 256 * 4];
            super::opaque_skin(png, &mut pixels)?;
            Ok(Armour {
                aim,
                vertices,
                poses,
                nodes: rig.len(),
                root_frames,
                stride,
                mount,
                duration,
                pixels,
            })
        };
        let [a, b, c] = settings.armour_assets.as_ref();
        Ok([load(a)?, load(b)?, load(c)?])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the local installer"]
    fn clips_and_mounts_align_with_armour_and_preserve_skin_rgb() {
        let (inv, settings) = Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let guns = inv.arsenal().unwrap();
        for (i, mut a) in inv.armour(&settings).unwrap().into_iter().enumerate() {
            assert_eq!(a.vertices.len() / 3, [1616, 1637, 1591][i]);
            assert_eq!(a.nodes, [32, 32, 36][i]);
            assert_eq!(a.root_frames, [13, 20, 13][i]);
            assert_eq!(a.poses.len() / a.nodes - a.root_frames, [11, 13, 13][i]);
            assert!((a.duration - 1.36667).abs() < 0.0001);
            assert!(a
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] > p[3].saturating_add(80)));
            let pelvis = a.poses[0][6];
            assert!(a
                .poses
                .chunks_exact(a.nodes)
                .any(|f| (f[0][6] - pelvis).abs() > 0.001));
            let mut lo = [100f32; 3];
            let mut hi = [-100f32; 3];
            for pose in a.poses.chunks(a.nodes).take(a.root_frames) {
                for v in &a.vertices {
                    let p = pose[v[3] as usize];
                    let r = rotate(p[..4].try_into().unwrap(), v[..3].try_into().unwrap());
                    for i in 0..3 {
                        lo[i] = lo[i].min(r[i] + p[i + 4]);
                        hi[i] = hi[i].max(r[i] + p[i + 4]);
                    }
                }
            }
            assert!(lo[2].abs() < 0.03);
            assert!((hi[2] - settings.damage.profiles[i].size.2).abs() < 0.04);
            assert!((0..2).all(|axis| lo[axis] > -1.0 && hi[axis] < 1.0));
            assert!(a.poses.chunks_exact(a.nodes).all(|p| p[6][5] > 0.));
            assert!((a.stride - [4.02005, 4.02812, 3.51777][i]).abs() < 0.001);
            a.equip(&guns, crate::combat::TARGET_WEAPONS[i]);
            for velocity in [[0., 0.], [2., 0.], [-2., 0.], [0., -2.], [0., 2.]] {
                for pitch in [-0.65, 0., 0.7] {
                    let mut sample = TargetPose::default();
                    let muzzle = a
                        .aim
                        .sample(0.33, velocity, 0., [pitch, 0., 1.], &mut sample);
                    let hand = sample.bones[a.mount];
                    let axis = rotate(hand[..4].try_into().unwrap(), [0., 1., 0.]);
                    assert!((axis[2].asin() - pitch).abs() < 0.025);
                    assert!(muzzle[1] > 0.5);
                    assert_eq!(sample.count as usize, a.nodes);
                }
            }
            // At identical stride phase the turn must leave the pelvis
            // and legs unchanged while rotating the actual mounted weapon.
            let mut straight = TargetPose::default();
            let mut turned = TargetPose::default();
            let yaw = 70f32.to_radians();
            a.aim.sample(1., [0., 7.], 0., [0., 0., 1.], &mut straight);
            a.aim.sample(1., [0., 7.], 0., [0., yaw, 1.], &mut turned);
            for (j, &upper) in a.aim.upper.iter().enumerate() {
                if !upper {
                    assert_eq!(straight.bones[j], turned.bones[j]);
                }
            }
            let [x, y, _] = rotate(turned.bones[a.mount][..4].try_into().unwrap(), [0., 1., 0.]);
            assert!(((-x).atan2(y) - yaw).abs() < 0.002);
            a.vertices.retain(|v| v[10] == 0.);
            let body = a.vertices.len();
            use crate::combat::Weapon;
            for weapon in [Weapon::Disc, Weapon::Chain, Weapon::Grenade] {
                a.equip(&guns, weapon);
                let slot = weapon as usize;
                let added = &a.vertices[body..];
                assert_eq!(added.len(), guns.starts[slot + 1] - guns.starts[slot]);
                assert!(added
                    .iter()
                    .all(|v| v[3] == a.mount as f32 && (1.0..=39.).contains(&v[10])));
            }
            let [model, clip, ..] = &settings.armour_assets[i];
            let bytes = inv.asset(&format!("shapes/{model}")).unwrap();
            let nodes = Model::decode(bytes, true).unwrap().nodes;
            let names = bone_names(bytes, &nodes, b"Bip01 Pelvis\0").unwrap();
            let dsq = inv.asset(&format!("shapes/{clip}")).unwrap();
            for len in [0, 7, 32, dsq.len() / 2, dsq.len() - 1] {
                assert!(poses(&dsq[..len], &names, &nodes, Track::Root, None).is_err());
            }
        }
    }
    #[test]
    fn hierarchy_composes_rotations_in_torque_order() {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let parent = Node {
            name_index: 0,
            parent: u32::MAX as usize,
            q: [0., 0., s, s],
            offset: [1., 2., 3.],
        };
        let child = Node {
            name_index: 1,
            parent: 0,
            q: [s, 0., 0., s],
            offset: [1., 0., 0.],
        };
        let out = compose(parent, child).unwrap();
        let point = [1., 2., 3.];
        let expected = rotate(parent.q, rotate(child.q, point));
        let actual = rotate(out.q, point);
        for i in 0..3 {
            assert!((expected[i] - actual[i]).abs() < 1e-5);
            assert!((out.offset[i] - [1., 1., 3.][i]).abs() < 1e-5);
        }
        assert!(normalized([0.; 4]).is_err());
    }
}
