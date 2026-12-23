//! Torque rigid player parts with external version 22–24 locomotion and additive look tracks.
use super::{invalid, io, rotate, Inventory, Model, Node, Stream, V};

pub struct Armour {
    /// XYZ and node, XYZ normal and padding, UV, weapon layer plus one (zero for skin), padding.
    pub vertices: Vec<[f32; 12]>,
    /// Frame-major world-relative bone transforms, quaternion then translation.
    pub poses: Vec<[f32; 8]>,
    pub nodes: usize,
    pub root_frames: usize,
    /// Animated head node and the helmet height above it in the root pose.
    pub marker_head: [f32; 2],
    pub stride: f32,
    mount: usize,
    back_mount: usize,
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
    child.q = compose_rotation(parent.q, child.q)?;
    Ok(child)
}
pub(crate) fn compose_rotation(parent: [f32; 4], child: [f32; 4]) -> io::Result<[f32; 4]> {
    // rotate() uses the conjugate of the usual Hamilton convention.
    let [x, y, z, w] = child;
    let [a, b, c, d] = parent;
    normalized([
        w * a + d * x + y * c - z * b,
        w * b + d * y + z * a - x * c,
        w * c + d * z + x * b - y * a,
        w * d - x * a - y * b - z * c,
    ])
}

// The three player shapes use contiguous names beginning with the pelvis.
// Earlier material/guard bytes are not part of this string table.
pub(super) fn bone_names<'a>(
    bytes: &'a [u8],
    nodes: &[Node],
    marker: &[u8],
) -> io::Result<Vec<&'a str>> {
    let mut header = Stream(bytes);
    if !matches!(header.u32()? & 255, 21..=24) {
        return Err(invalid("expected DTS 21–24 node names"));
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
    // The TR2 lance exports its handle as the root without the helper nodes.
    let names = bone_names(bytes, nodes, b"Shape\0Start\0")
        .or_else(|_| bone_names(bytes, nodes, b"Shocklance_Handle_65\0Main_Housing_65\0"))?;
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
    pub fn eye_height(&self) -> f32 {
        self.aim.eye_height
    }
    /// Transform the arsenal's model-space vertices into the grip frame,
    /// then skin them as rigid parts of the animated hand.
    pub fn equip(&mut self, arsenal: &super::Arsenal, weapon: crate::combat::Weapon) {
        let (vertices, grip, muzzle) = match weapon {
            crate::combat::Weapon::Targeter => {
                let Some((start, grip, muzzle)) = arsenal.target_mount else {
                    return;
                };
                (&arsenal.mesh.vertices[start..], grip, muzzle)
            }
            crate::combat::Weapon::Missile => {
                let Some((start, grip, muzzle)) = arsenal.missile_mount else {
                    return;
                };
                let end = arsenal
                    .target_mount
                    .map_or(arsenal.mesh.vertices.len(), |m| m.0);
                (&arsenal.mesh.vertices[start..end], grip, muzzle)
            }
            crate::combat::Weapon::Lance => {
                let Some((start, grip, muzzle)) = arsenal.lance_mount else {
                    return;
                };
                let end = arsenal
                    .missile_mount
                    .map_or(arsenal.mesh.vertices.len(), |m| m.0);
                (&arsenal.mesh.vertices[start..end], grip, muzzle)
            }
            crate::combat::Weapon::Elf => {
                let Some((start, grip, muzzle)) = arsenal.elf_mount else {
                    return;
                };
                let end = arsenal
                    .lance_mount
                    .map_or(arsenal.mesh.vertices.len(), |m| m.0);
                (&arsenal.mesh.vertices[start..end], grip, muzzle)
            }
            crate::combat::Weapon::Rifle => {
                let Some((start, grip, muzzle)) = arsenal.rifle_mount else {
                    return;
                };
                let end = arsenal
                    .elf_mount
                    .map_or(arsenal.mesh.vertices.len(), |m| m.0);
                (&arsenal.mesh.vertices[start..end], grip, muzzle)
            }
            crate::combat::Weapon::Blaster => {
                let Some((start, grip, muzzle)) = arsenal.blaster_mount else {
                    return;
                };
                let end = arsenal
                    .rifle_mount
                    .map_or(arsenal.mesh.vertices.len(), |m| m.0);
                (&arsenal.mesh.vertices[start..end], grip, muzzle)
            }
            crate::combat::Weapon::Plasma => {
                let Some((start, grip, muzzle)) = arsenal.plasma_mount else {
                    return;
                };
                let end = arsenal
                    .blaster_mount
                    .map_or(arsenal.mesh.vertices.len(), |m| m.0);
                (&arsenal.mesh.vertices[start..end], grip, muzzle)
            }
            _ => {
                let slot = weapon as usize;
                (
                    &arsenal.mesh.vertices[arsenal.starts[slot]..arsenal.starts[slot + 1]],
                    arsenal.mounts[slot],
                    arsenal.muzzles[slot],
                )
            }
        };
        let [a, b, c, w] = grip.q;
        self.aim.muzzle = rotate(
            [-a, -b, -c, w],
            std::array::from_fn(|i| muzzle[i] - grip.offset[i]),
        );
        self.vertices.retain(|v| v[10] == 0.);
        self.append_gripped(vertices, grip);
    }

    /// Append player weapons in first-person buffer order. Leave the target
    /// weapon and muzzle intact so range animation can share this buffer.
    pub fn append_player_weapons(&mut self, arsenal: &super::Arsenal) {
        let tip = |grip: Node, point: V| {
            let [a, b, c, w] = grip.q;
            rotate(
                [-a, -b, -c, w],
                std::array::from_fn(|i| point[i] - grip.offset[i]),
            )
        };
        for (slot, grip) in arsenal.mounts.iter().enumerate() {
            self.aim.player_tips[slot] = tip(*grip, arsenal.muzzles[slot]);
            self.append_gripped(
                &arsenal.mesh.vertices[arsenal.starts[slot]..arsenal.starts[slot + 1]],
                *grip,
            );
        }
        if let Some((grip, muzzle)) = arsenal.repair_mount {
            self.aim.player_tips[4] = tip(grip, muzzle);
            let end = arsenal
                .plasma_mount
                .map_or(arsenal.mesh.vertices.len(), |m| m.0);
            self.append_gripped(&arsenal.mesh.vertices[arsenal.starts[4]..end], grip);
        }
        if let Some((start, grip, muzzle)) = arsenal.plasma_mount {
            self.aim.player_tips[5] = tip(grip, muzzle);
            let end = arsenal
                .blaster_mount
                .map_or(arsenal.mesh.vertices.len(), |m| m.0);
            self.append_gripped(&arsenal.mesh.vertices[start..end], grip);
        }
        if let Some((start, grip, muzzle)) = arsenal.blaster_mount {
            self.aim.player_tips[6] = tip(grip, muzzle);
            let end = arsenal
                .rifle_mount
                .map_or(arsenal.mesh.vertices.len(), |m| m.0);
            self.append_gripped(&arsenal.mesh.vertices[start..end], grip);
        }
        if let Some((start, grip, muzzle)) = arsenal.rifle_mount {
            self.aim.player_tips[7] = tip(grip, muzzle);
            let end = arsenal
                .elf_mount
                .map_or(arsenal.mesh.vertices.len(), |m| m.0);
            self.append_gripped(&arsenal.mesh.vertices[start..end], grip);
        }
        if let Some((start, grip, muzzle)) = arsenal.elf_mount {
            self.aim.player_tips[8] = tip(grip, muzzle);
            let end = arsenal
                .lance_mount
                .map_or(arsenal.mesh.vertices.len(), |m| m.0);
            self.append_gripped(&arsenal.mesh.vertices[start..end], grip);
        }
        if let Some((start, grip, muzzle)) = arsenal.lance_mount {
            self.aim.player_tips[9] = tip(grip, muzzle);
            let end = arsenal
                .missile_mount
                .map_or(arsenal.mesh.vertices.len(), |m| m.0);
            self.append_gripped(&arsenal.mesh.vertices[start..end], grip);
        }
        if let Some((start, grip, muzzle)) = arsenal.missile_mount {
            self.aim.player_tips[10] = tip(grip, muzzle);
            let end = arsenal
                .target_mount
                .map_or(arsenal.mesh.vertices.len(), |m| m.0);
            self.append_gripped(&arsenal.mesh.vertices[start..end], grip);
        }
        if let Some((start, grip, muzzle)) = arsenal.target_mount {
            self.aim.player_tips[11] = tip(grip, muzzle);
            self.append_gripped(&arsenal.mesh.vertices[start..], grip);
        }
    }

    fn append_gripped(&mut self, vertices: &[[f32; 12]], grip: Node) {
        let [a, b, c, w] = grip.q;
        let inverse = [-a, -b, -c, w];
        for v in vertices {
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
    Ski,
    Jump,
    Jet,
    Fall,
    Land,
    Death,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) enum Motion {
    #[default]
    Idle,
    Run,
    Ski,
    Jump,
    StandJump,
    Jet,
    Fall,
    Land,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Playback {
    pub motion: Motion,
    pub seconds: f32,
    pub stride_phase: f32,
    pub velocity: [f32; 2],
}

#[derive(Clone)]
pub(crate) struct AimRig {
    pub(crate) mounts: std::collections::BTreeMap<u32, usize>,
    pub(crate) eye_height: f32,
    mount: usize,
    upper: Vec<bool>,
    look: Clip,
    root: Clip,
    forward: Clip,
    side: Clip,
    back: Clip,
    ski: Clip,
    jump: Clip,
    stand_jump: Clip,
    jet: Clip,
    fall: Clip,
    land: Clip,
    deaths: std::collections::BTreeMap<String, Clip>,
    muzzle: [f32; 3],
    player_tips: [V; 12],
    pub(crate) nozzles: [Option<usize>; 2],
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

pub(crate) fn blend(a: [f32; 8], mut b: [f32; 8], t: f32) -> [f32; 8] {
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

    fn gait(&self, [x, y]: [f32; 2]) -> (&Clip, f32) {
        if x.abs() > y.abs() {
            (&self.side, -x.signum())
        } else if y < 0. {
            (&self.back, 1.)
        } else {
            (&self.forward, 1.)
        }
    }

    // Full movement speed can cover nearly three authored strides in one
    // clip duration. Match slow steps to travel and cap at recorded cadence.
    pub(crate) fn advance_stride(&self, play: &mut Playback, dt: f32) {
        let (clip, direction) = self.gait(play.velocity);
        let [x, y] = play.velocity;
        let rate = (x.hypot(y) / clip.stride).min(1. / clip.duration);
        play.stride_phase = (play.stride_phase + direction * dt * rate).rem_euclid(1.);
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
        } else {
            let (clip, direction) = self.gait(local_velocity);
            (clip, direction * travel / clip.stride)
        };
        self.pose(
            clip,
            (phase + phase_offset).rem_euclid(1.),
            true,
            [pitch, twist, weight],
            out,
        )
    }

    pub(crate) fn death_pose(&self, label: &str, seconds: f32) -> Option<TargetPose> {
        let clip = self.deaths.get(label)?;
        let mut pose = TargetPose::default();
        self.pose(
            clip,
            (seconds / clip.duration).clamp(0., 1.),
            false,
            [0.; 3],
            &mut pose,
        );
        Some(pose)
    }
    pub(crate) fn landing_duration(&self) -> f32 {
        self.land.duration
    }

    pub(crate) fn player_pose(&self, play: Playback, pitch: f32, aim: f32) -> TargetPose {
        let mut out = TargetPose::default();
        // Leave the authored torso swing visible until aiming or firing.
        let look = [pitch, 0., aim.max((pitch.abs() * 1.5).min(1.))];
        self.sample_motion(play, look, &mut out);
        out
    }
    pub(crate) fn sample_motion(&self, play: Playback, look: [f32; 3], out: &mut TargetPose) -> V {
        let clip = match play.motion {
            Motion::Run => {
                let (clip, _) = self.gait(play.velocity);
                return self.pose(clip, play.stride_phase, true, look, out);
            }
            Motion::Idle => &self.root,
            Motion::Ski => &self.ski,
            Motion::Jump => &self.jump,
            Motion::StandJump => &self.stand_jump,
            Motion::Jet => &self.jet,
            Motion::Fall => &self.fall,
            Motion::Land => &self.land,
        };
        let cycle = matches!(play.motion, Motion::Idle | Motion::Ski);
        let phase = play.seconds / clip.duration;
        self.pose(
            clip,
            if cycle { phase.fract() } else { phase.min(1.) },
            cycle,
            look,
            out,
        )
    }

    fn pose(
        &self,
        clip: &Clip,
        phase: f32,
        cycle: bool,
        [pitch, twist, weight]: [f32; 3],
        out: &mut TargetPose,
    ) -> V {
        let n = self.upper.len();
        out.count = n as u32;
        let frames = clip.bones.len() / n;
        let phase = phase * (if cycle { frames } else { frames - 1 }) as f32;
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
        self.tip_point(out, self.muzzle)
    }

    pub(crate) fn player_tip(&self, out: &TargetPose, slot: usize) -> V {
        self.tip_point(out, self.player_tips[slot])
    }

    fn tip_point(&self, out: &TargetPose, tip: V) -> V {
        let mount = out.bones[self.mount];
        let p = rotate(mount[..4].try_into().unwrap(), tip);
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
    let version = s.u32()?;
    if !(22..=24).contains(&version) {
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
    if s.take(12)? != [0; 12] {
        return Err(invalid("unsupported DSQ scales or ground frames"));
    }
    // Light armour Fall has no ground channel.
    let ground = s.u32()?;
    // TR2 light root contains two empty object sequences and no bone
    // animation. Its enlarged bind pose is the only authored idle pose.
    if version == 24 && track == Track::Root && (nr, nt, ground) == (0, 0, 0) {
        if s.u32()? != 0 || s.u32()? != 2 {
            return Err(invalid("invalid idle sequence count"));
        }
        let mut duration = 0.;
        for label in ["Jetflare", "Damage"] {
            let len = s.u32()?;
            if s.take(len)? != label.as_bytes() || s.u32()? != 0 || s.u32()? == 0 {
                return Err(invalid("invalid idle sequence"));
            }
            [duration] = s.floats()?;
            s.skip(11)?;
            if s.take(64)? != [0; 64] {
                return Err(invalid("unexpected idle animation channels"));
            }
        }
        if s.u32()? != 0 || !s.0.is_empty() || !(0.01..=60.).contains(&duration) {
            return Err(invalid("invalid idle track"));
        }
        return bake_pose(nodes.repeat(2), nodes.len(), duration, 0.);
    }
    let [dx, dy, _] = match ground {
        0 if track == Track::Fall => [0.; 3],
        1..=256 if track == Track::Death => {
            // Non-looping death sequences carry sampled ground tracks.
            for _ in 0..ground {
                s.floats::<3>()?;
            }
            s.take(ground * 8)?;
            [0.; 3]
        }
        1 => {
            let p = s.floats::<3>()?;
            s.take(8)?;
            p
        }
        _ => return Err(invalid("unexpected armour ground channel")),
    };
    let moving = matches!(track, Track::Forward | Track::Side | Track::Back);
    let stride = dx.hypot(dy);
    let label: &[u8] = match track {
        Track::Root => b"Root",
        Track::Forward => b"Forward",
        Track::Side => b"Side",
        Track::Back => b"Back",
        Track::Look => b"Lookde",
        Track::Ski => b"Ski",
        Track::Jump => b"Jump",
        Track::Jet => b"Jet",
        Track::Fall => b"Fall",
        Track::Land => b"Land",
        Track::Death => b"Die",
    };
    if s.u32()? != 0 || s.u32()? != 1 {
        return Err(invalid("unexpected DSQ sequence count"));
    }
    let length = s.u32()?;
    let actual = s.take(length)?;
    // The medium side file is labelled Back internally. Its constructor
    // names it side and its ground track travels along negative X.
    let lateral = track == Track::Side && dx < -0.1 && dy.abs() < 0.001;
    let death = track == Track::Death
        && actual
            .get(..3)
            .is_some_and(|s| s.eq_ignore_ascii_case(label));
    if !(death
        || actual.eq_ignore_ascii_case(label)
        || lateral && actual.eq_ignore_ascii_case(b"Back"))
    {
        return Err(invalid("unexpected armour DSQ sequence"));
    }
    if moving && !(0.1..=12.).contains(&stride) {
        return Err(invalid("invalid ground travel"));
    }
    let flags = s.u32()?;
    let frames = s.u32()?;
    let [duration] = s.floats()?;
    let expected_flags = match track {
        Track::Look => 40,
        Track::Death => 32,
        Track::Jump | Track::Jet | Track::Fall | Track::Land => ground * 32,
        _ => 48,
    };
    if flags != expected_flags || !(2..=256).contains(&frames) || !(0.01..=60.).contains(&duration)
    {
        return Err(invalid("invalid DSQ metadata"));
    }
    let triggers = if moving { 2 } else { 0 };
    for expected in [0, 0, ground, 0, 0, 0, objects, 0, 0, triggers] {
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
        let mut m = s.u32()?;
        // Jet, Fall and medium Ski set one extra bit immediately after
        // the named tracks. No keys follow for that bit in either channel.
        if matches!(track, Track::Jet | Track::Fall | Track::Ski) && count < 32 && m >> count == 1 {
            m &= (1 << count) - 1;
        }
        if (count < 32 && m >> count != 0) || m.count_ones() as usize * frames != values {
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
    bake_pose(local, nodes.len(), duration, stride)
}
fn bake_pose(
    mut local: Vec<Node>,
    count: usize,
    duration: f32,
    stride: f32,
) -> io::Result<(Clip, Vec<Node>)> {
    let first = local[..count].to_vec();
    let mut result = Vec::with_capacity(local.len());
    for frame in local.chunks_exact_mut(count) {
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
        let load = |assets: &crate::settings::ArmourAssets| -> io::Result<Armour> {
            let [model, clip, run, side, back, look, ski, jump, stand_jump, jet, fall, land] =
                &assets.motion;
            let bytes = self.asset(&format!("shapes/{model}"))?;
            let m = Model::decode(bytes, true).map_err(|e| invalid(&format!("{model}: {e}")))?;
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
                .map_err(|e| invalid(&format!("{path}: {e}")))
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
                // The supplied rigs parent both thighs to Spine. Start the
                // aim overlay above that fork so it cannot replace the legs.
                upper.push(
                    names[i].eq_ignore_ascii_case("Bip01 Spine1")
                        || upper.get(node.parent) == Some(&true),
                );
            }
            if !upper[mount] || names[0] != "Bip01 Pelvis" {
                return Err(invalid("unexpected weapon hierarchy"));
            }
            let back_mount = names
                .iter()
                .position(|n| n.eq_ignore_ascii_case("Mount1"))
                .ok_or_else(|| invalid("missing pack mount"))?;
            let eye = names
                .iter()
                .position(|name| name.eq_ignore_ascii_case("Eye"))
                .ok_or_else(|| invalid("missing armour eye"))?;
            let aim = AimRig {
                mounts: names
                    .iter()
                    .enumerate()
                    .filter_map(|(i, name)| {
                        let mount = name.to_ascii_lowercase();
                        Some((mount.strip_prefix("mount")?.parse().ok()?, i))
                    })
                    .collect(),
                eye_height: root.bones[eye][6],
                mount,
                upper,
                look,
                root,
                forward,
                side,
                back,
                ski: read(ski, Track::Ski, None)?.0,
                jump: read(jump, Track::Jump, None)?.0,
                stand_jump: read(stand_jump, Track::Jump, None)?.0,
                jet: read(jet, Track::Jet, None)?.0,
                fall: read(fall, Track::Fall, None)?.0,
                land: read(land, Track::Land, None)?.0,
                deaths: assets
                    .deaths
                    .iter()
                    .map(|(label, path)| Ok((label.clone(), read(path, Track::Death, None)?.0)))
                    .collect::<io::Result<_>>()?,
                muzzle: [0.; 3],
                player_tips: [[0.; 3]; 12],
                nozzles: [
                    Some(
                        names
                            .iter()
                            .position(|n| n.eq_ignore_ascii_case("Jetnozzle0"))
                            .ok_or_else(|| invalid("missing jet nozzle"))?,
                    ),
                    names
                        .iter()
                        .position(|n| n.eq_ignore_ascii_case("Jetnozzle1")),
                ],
            };
            let head = names
                .iter()
                .position(|name| name.eq_ignore_ascii_case("Bip01 Head"))
                .ok_or_else(|| invalid("missing armour head"))?;
            let rotation = poses[head][..4].try_into().unwrap();
            let crown = m
                .vertices
                .iter()
                .filter(|v| v.node == head)
                .map(|v| rotate(rotation, v.position)[2])
                .reduce(f32::max)
                .filter(|z| z.is_finite() && *z > 0.)
                .ok_or_else(|| invalid("missing helmet geometry"))?;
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
                marker_head: [head as f32, crown],
                back_mount,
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

/// Ranges relative to the end of the hand weapons. The same pack geometry
/// uses each skeleton's own Mount1 index.
pub struct Packs {
    pub(crate) clips: [super::sensor::Clip; 11],
    pub kits: Vec<[u32; 2]>,
    pub repair: [u32; 2],
    pub turret_packs: [[u32; 2]; 2],
    pub sensors: [[u32; 2]; 11],
    pub vertex_count: usize,
}

impl Inventory {
    pub fn append_packs(
        &self,
        armour: &mut [Armour; 3],
        arsenal: &mut super::Arsenal,
        settings: &crate::settings::Settings,
    ) -> io::Result<Packs> {
        let mut models = std::collections::BTreeMap::new();
        let mut layers = std::collections::BTreeMap::new();
        let mut count = 0;
        let [Some(motion), Some(pulse)] = &settings.sensor_packs else {
            return Err(invalid("missing sensor models"));
        };
        let field = &settings
            .station
            .as_ref()
            .and_then(|s| s.field.as_ref())
            .ok_or_else(|| invalid("missing field station"))?
            .file;
        let camera = &settings
            .grenade
            .as_ref()
            .ok_or_else(|| invalid("missing camera settings"))?
            .camera_shape;
        let mine = &settings.grenade.as_ref().unwrap().mine_scripts.shape;
        let satchel = &settings
            .satchel
            .as_ref()
            .ok_or_else(|| invalid("missing satchel"))?
            .shape;
        let beacon = &settings
            .beacon
            .as_ref()
            .ok_or_else(|| invalid("missing beacon"))?
            .0;
        let mut clips: [super::sensor::Clip; 11] = Default::default();
        let turrets = &settings.turret_files;
        let mut blink_layers = std::collections::BTreeMap::new();
        let mut append = |file: &str, thrown: bool| -> io::Result<[u32; 2]> {
            if file.is_empty() {
                return Ok([0; 2]);
            }
            if let Some(range) = models.get(&(file.to_owned(), thrown)) {
                return Ok(*range);
            }
            let bytes = self.asset(&format!("shapes/{file}"))?;
            let sensor = if let Some(i) = turrets.iter().position(|f| f == file) {
                Some(i + 7)
            } else if file == beacon {
                Some(6)
            } else if thrown {
                Some(5)
            } else {
                [&motion.shape, &pulse.shape, field, camera, mine]
                    .iter()
                    .position(|p| *p == file)
            };
            let mut model = if sensor.is_some_and(|i| i >= 7) {
                Model::decode_mesh(bytes, true, None, super::Variant::DeployedTurret)?
            } else if sensor.is_some() {
                Model::decode_mesh(bytes, true, None, super::Variant::Sensor)?
            } else {
                Model::read(bytes)?
            };
            let mut blink_material = None;
            let key_base = arsenal.loader.len();
            let grip = if let Some(i) = sensor {
                clips[i] = model
                    .sensor
                    .take()
                    .ok_or_else(|| invalid("missing sensor animation"))?;
                clips[i].delay_ms = match i {
                    0 => motion.power_delay_ms,
                    1 => pulse.power_delay_ms,
                    _ => 0,
                };
                arsenal.loader.append(&mut model.loader);
                for (layer, name) in model.names.iter().enumerate() {
                    // Static DTS material loading resolves light_red to its first frame.
                    let name = if file == beacon && name == "skins/light_red01" {
                        "skins/light_red"
                    } else {
                        name
                    };
                    if let Ok(list) = self.asset(&format!("textures/{name}.ifl")) {
                        if blink_material.replace(layer).is_some() {
                            return Err(invalid("multiple sensor light tracks"));
                        }
                        clips[i].light_layers = super::sensor::lights(
                            self,
                            list,
                            &mut arsenal.mesh.tiles,
                            &mut blink_layers,
                        )?;
                    }
                }
                if i < 7 && blink_material.is_none() && file != camera && !thrown {
                    return Err(invalid("missing sensor light track"));
                }
                None
            } else {
                Some(super::launcher::inverse(attachment(
                    bytes,
                    &model.nodes,
                    "Mountpoint",
                )?))
            };
            let range = [count as u32, model.vertices.len() as u32];
            count += model.vertices.len();
            for v in model.vertices {
                let name = &model.names[v.layer];
                let layer = if let Some(&layer) = layers.get(name) {
                    layer
                } else {
                    let base = format!("textures/{name}");
                    let path = if let Ok(list) = self.asset(&format!("{base}.ifl")) {
                        let first = std::str::from_utf8(list)
                            .ok()
                            .and_then(|l| l.split_whitespace().next())
                            .ok_or_else(|| invalid("missing pack IFL frame"))?;
                        format!("textures/skins/{}", first.to_ascii_lowercase())
                    } else {
                        format!("{base}.png")
                    };
                    let pixels = &mut arsenal.mesh.tiles;
                    let offset = pixels.len();
                    let layer = offset / (256 * 256 * 4);
                    pixels.resize(offset + 256 * 256 * 4, 0);
                    if super::opaque_skin(self.asset(&path)?, &mut pixels[offset..]).is_err() {
                        self.decode_texture(&path, &mut pixels[offset..])?;
                    }
                    layers.insert(name.clone(), layer);
                    layer
                };
                let key = sensor.map_or(0, |i| key_base + v.node * clips[i].stride());
                let blink = blink_material == Some(v.layer);
                // Deployed geometry stays node-local for the sensor animation.
                let ([x, y, z], [a, b, c]) = if let Some(grip) = grip {
                    let p = rotate(grip.q, v.position);
                    (
                        std::array::from_fn(|i| p[i] + grip.offset[i]),
                        rotate(grip.q, v.normal),
                    )
                } else {
                    (v.position, v.normal)
                };
                for rig in armour.iter_mut() {
                    rig.vertices.push([
                        x,
                        y,
                        z,
                        if sensor.is_some_and(|n| n >= 7) {
                            v.node as f32
                        } else {
                            rig.back_mount as f32
                        },
                        a,
                        b,
                        c,
                        key as f32,
                        v.uv[0],
                        v.uv[1],
                        1. + layer as f32,
                        u8::from(blink) as f32,
                    ]);
                }
            }
            models.insert((file.to_owned(), thrown), range);
            Ok(range)
        };
        let kits = settings
            .loadouts()
            .iter()
            .map(|kit| append(&kit.pack_file, false))
            .collect::<io::Result<_>>()?;
        let repair = append(
            &settings
                .repair
                .as_ref()
                .ok_or_else(|| invalid("missing Repair Pack"))?
                .pack_file,
            false,
        )?;
        let turret_packs = [
            append(&settings.turret_packs[0], false)?,
            append(&settings.turret_packs[1], false)?,
        ];
        let sensors = [
            append(&motion.shape, false)?,
            append(&pulse.shape, false)?,
            append(field, false)?,
            append(camera, false)?,
            append(mine, false)?,
            append(satchel, true)?,
            append(beacon, false)?,
            append(&turrets[0], false)?,
            append(&turrets[1], false)?,
            append(&turrets[2], false)?,
            append(&turrets[3], false)?,
        ];
        if clips.iter().any(|c| c.stride() == 0) {
            return Err(invalid("missing sensor clip"));
        }
        // The first IFL on effect_plasma_explosion.dts supplies 34 frames.
        // Keep this strip immediately before the three shared effect layers.
        let frames = std::str::from_utf8(self.asset("textures/skins/deb01.ifl")?)
            .map_err(|_| invalid("sensor explosion IFL"))?;
        let mut lines = frames.split_whitespace();
        for i in 1..=34 {
            let file = format!("deb{i:02}.png");
            if !lines
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case(&file))
                || lines.next() != Some(if i == 34 { "10" } else { "1" })
            {
                return Err(invalid("unexpected sensor explosion strip"));
            }
            let pixels = &mut arsenal.mesh.tiles;
            let offset = pixels.len();
            pixels.resize(offset + 256 * 256 * 4, 0);
            self.decode_texture(&format!("textures/skins/{file}"), &mut pixels[offset..])?;
        }
        // Keep the common plume and particle textures at the end of the array.
        let jets = settings
            .jets
            .as_ref()
            .ok_or_else(|| invalid("missing jets"))?;
        let texture = &jets[0]
            .plume
            .as_ref()
            .ok_or_else(|| invalid("missing Scout jet effect"))?
            .texture;
        if jets.iter().any(|j| {
            j.particle != jets[0].particle
                || j.plume.as_ref().is_some_and(|p| p.texture != *texture)
        }) {
            return Err(invalid("unsupported distinct jet textures"));
        }
        for name in ["special/cloaktexture", texture, &jets[0].particle] {
            let pixels = &mut arsenal.mesh.tiles;
            let offset = pixels.len();
            pixels.resize(offset + 256 * 256 * 4, 0);
            self.decode_texture(&format!("textures/{name}.png"), &mut pixels[offset..])?;
        }
        Ok(Packs {
            clips,
            kits,
            repair,
            turret_packs,
            sensors,
            vertex_count: count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the local installer"]
    fn clips_and_mounts_align_with_armour_and_preserve_skin_rgb() {
        let (inv, settings) = Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut guns = inv.arsenal().unwrap();
        inv.append_repair(&mut guns, &settings).unwrap();
        inv.append_plasma(&mut guns, &settings).unwrap();
        let blaster = inv.append_blaster(&mut guns, &settings).unwrap();
        inv.append_rifle(&mut guns, &settings).unwrap();
        inv.append_elf(&mut guns, &settings).unwrap();
        inv.append_lance(&mut guns, &settings).unwrap();
        inv.append_missile(&mut guns, &settings).unwrap();
        inv.append_targeter(&mut guns, &settings).unwrap();
        for (i, mut a) in inv.armour(&settings).unwrap().into_iter().enumerate() {
            assert_eq!(a.vertices.len() / 3, [1616, 1637, 1591][i]);
            assert_eq!(a.nodes, [32, 32, 36][i]);
            let [head, offset] = a.marker_head;
            let top = a.poses[head as usize][6] + offset;
            assert!(top > a.eye_height() && top < settings.damage.profiles[i].size.2);
            assert_eq!(a.aim.deaths.len(), 11);
            for label in a.aim.deaths.keys() {
                let start = a.aim.death_pose(label, 0.).unwrap();
                let end = a.aim.death_pose(label, 60.).unwrap();
                assert_ne!(start.bones, end.bones);
                assert_eq!(end.bones, a.aim.death_pose(label, 120.).unwrap().bones);
            }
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
            a.equip(&guns, Weapon::Plasma);
            assert_eq!(
                a.vertices.len() - body,
                blaster - guns.plasma_mount.unwrap().0
            );
            a.equip(&guns, Weapon::Grenade);
            let before = a.vertices.len();
            let target_tip = a.aim.muzzle_point(&straight);
            a.append_player_weapons(&guns);
            assert_eq!(a.vertices.len() - before, guns.mesh.vertices.len());
            assert_eq!(a.aim.muzzle_point(&straight), target_tip);
            assert_eq!(a.aim.player_tip(&straight, 2), target_tip);
            for slot in 0..12 {
                let [x, y, z] = a.aim.player_tip(&straight, slot);
                assert!(x.is_finite() && y > 0. && z.is_finite());
            }
            let [model, clip, ..] = &settings.armour_assets[i].motion;
            let bytes = inv.asset(&format!("shapes/{model}")).unwrap();
            let nodes = Model::decode(bytes, true).unwrap().nodes;
            let names = bone_names(bytes, &nodes, b"Bip01 Pelvis\0").unwrap();
            // At full speed, half a clip duration should advance half
            // a stride, regardless of simulation step subdivision.
            for (velocity, clip, expected) in [
                ([0., 15.], &a.aim.forward, 0.5),
                ([0., -13.], &a.aim.back, 0.5),
                ([13., 0.], &a.aim.side, 0.5),
                ([-13., 0.], &a.aim.side, 0.5),
                (
                    [0., 0.5 * a.aim.forward.stride / a.aim.forward.duration],
                    &a.aim.forward,
                    0.25,
                ),
            ] {
                let mut play = Playback {
                    motion: Motion::Run,
                    velocity,
                    ..Default::default()
                };
                for _ in 0..50 {
                    a.aim.advance_stride(&mut play, clip.duration / 100.);
                }
                assert!((play.stride_phase - expected).abs() < 0.0001);
            }
            // A full aim overlay previously replaced every leg channel.
            let foot = names
                .iter()
                .position(|name| *name == "Bip01 L Foot")
                .unwrap();
            assert!(!a.aim.upper[foot]);
            let mut low = f32::MAX;
            let mut high = f32::MIN;
            for frame in 0..12 {
                let play = Playback {
                    motion: Motion::Run,
                    stride_phase: frame as f32 / 12.,
                    velocity: [0., 10.],
                    ..Default::default()
                };
                let pose = a.aim.player_pose(play, 0.4, 1.);
                let z = pose.bones[foot][6];
                low = low.min(z);
                high = high.max(z);
            }
            assert!(high - low > 0.2, "armour {i}: {low}..{high}");
            for motion in [
                Motion::Jet,
                Motion::Jump,
                Motion::StandJump,
                Motion::Fall,
                Motion::Land,
                Motion::Ski,
            ] {
                let at = |seconds| {
                    a.aim.player_pose(
                        Playback {
                            motion,
                            seconds,
                            ..Default::default()
                        },
                        0.,
                        0.,
                    )
                };
                let start = at(0.);
                let middle = at(0.16);
                assert!(middle.bones.iter().flatten().all(|x| x.is_finite()));
                assert_ne!(start.bones, middle.bones, "armour {i}: {motion:?}");
                if motion != Motion::Ski {
                    assert_eq!(at(1.).bones, at(1.5).bones);
                }
            }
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
