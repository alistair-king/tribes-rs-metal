//! Common remote Player movement update from the base client (5db677–5db9a4).
//! The full ghost/event stream is not decoded. Require both a recognisable
//! movement payload and a spatially consistent sample in a different packet.
use super::super::{Move, Reader};
use super::Protocol;
use crate::{
    combat::Weapon,
    settings::{Pack, StateSound},
};
use std::f32::consts::{PI, TAU};

// The wire protocol determines packet framing, not the server's datablock
// order. Both tables occur in protocol 51 recordings (Beggars and Surreal).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum WeaponTable {
    Early,
    #[default]
    Late,
}

impl WeaponTable {
    fn ids(self) -> [u32; 3] {
        match self {
            Self::Early => [465, 504, 525],
            Self::Late => [466, 505, 526],
        }
    }

    // Sample slot-zero changes before decoding the opening snapshot. Look
    // for the same unaligned image prefix and local/remote tails as mounted().
    // Require repeated evidence from two distinct images, since a lone bit
    // pattern can occur in unrelated payloads. Bound the extra scan.
    pub(super) fn detect(protocol: Protocol, stream: &[u8]) -> Self {
        let fallback = match protocol {
            Protocol::Timestamped => Self::Early,
            Protocol::Compact => Self::Late,
        };
        let mut counts = [[0u32; 3]; 2];
        for w in stream[..stream.len().min(1 << 20)].windows(7) {
            let bits = u64::from_le_bytes([w[0], w[1], w[2], w[3], w[4], w[5], w[6], 0]);
            for shift in 0..8 {
                let record = bits >> shift;
                if record & 0x3ff != 0x388 {
                    continue;
                }
                let tail = record >> 30;
                if tail & 0x3fff != 0x3000 && tail & 0x3ffff != 0x6000 {
                    continue;
                }
                let id = (record >> 10 & 0x7ff) as u32;
                for (votes, table) in counts.iter_mut().zip([Self::Early, Self::Late]) {
                    if let Some(slot) = table.ids().iter().position(|&v| v == id) {
                        votes[slot] += 1;
                    }
                }
            }
        }
        let [early, late] = counts.map(|c| c.into_iter().filter(|&n| n >= 2).count() >= 2);
        match (early, late) {
            (true, false) => Self::Early,
            (false, true) => Self::Late,
            _ => fallback,
        }
    }
}

/// Slot zero can also contain the repair pack's tool, which has its
/// own script graph and no ammunition or projectile weapon index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mount {
    Gun(Weapon),
    Repair,
}
impl Default for Mount {
    fn default() -> Self {
        Self::Gun(Weapon::default())
    }
}
impl Mount {
    pub(crate) fn model_slot(self) -> usize {
        match self {
            Self::Gun(w) => w.model_slot(),
            Self::Repair => 4,
        }
    }
    fn muzzle_flash(self, time: f32) -> f32 {
        match self {
            Self::Gun(w) => w.muzzle_flash(time),
            Self::Repair => 0.,
        }
    }
}
// Unknown images leave the last known equipment unchanged.
fn image(table: WeaponTable, id: u32) -> Option<Mount> {
    let late = table.ids();
    // Slot-zero repair gun, two datablocks after RepairPackImage in
    // the timestamped, compact early and compact late captures.
    if matches!(id, 701 | 705 | 708) {
        return Some(Mount::Repair);
    }
    Some(Mount::Gun(match id {
        250 => Weapon::Blaster,
        281 => Weapon::Plasma,
        321 => Weapon::Chain,
        350 => Weapon::Disc,
        393 => Weapon::Grenade,
        411 => Weapon::Rifle,
        v if v == late[0] => Weapon::Mortar,
        v if v == late[1] => Weapon::Missile,
        v if v == late[2] => Weapon::Lance,
        _ => return None,
    }))
}

// PlayerData order in player.cs includes footprint decals between some
// armour declarations. All three character families use the same rig slots.
fn armour(id: u32) -> Option<usize> {
    Some(match id {
        187 | 192 | 196 => 0,
        189 | 193 | 198 => 1,
        191 | 194 | 200 => 2,
        _ => return None,
    })
}

pub(super) fn pack_image(protocol: Protocol, table: WeaponTable, id: u32) -> Option<Pack> {
    // The supplied recordings have different numbers of preceding
    // turret datablocks. Offsets follow pack.cs and its included scripts.
    // deployables.cs places the turret images after the motion and
    // pulse sensor groups, each followed by its item.
    match id.checked_sub(super::stations::datablock(protocol)) {
        Some(1) => return Some(Pack::Inventory),
        Some(11) => return Some(Pack::Landspike),
        Some(13) => return Some(Pack::SpiderClamp),
        _ => {}
    }
    let base = match protocol {
        Protocol::Timestamped => 686,
        // Beggars Run has the earlier weapons and pack images 696,
        // 703 and 708 where the later table has 699, 706 and 711.
        Protocol::Compact if table == WeaponTable::Early => 690,
        Protocol::Compact => 693,
    };
    Some(match id.checked_sub(base)? {
        0 => Pack::Ammo,
        4 => Pack::Cloak,
        6 => Pack::Energy,
        13 => Pack::Repair,
        18 => Pack::Shield,
        _ => return None,
    })
}

#[derive(Clone, Copy, Default)]
struct Gear {
    target: Option<usize>,
    class: Option<usize>,
    pack: Option<Pack>,
    weapon: Option<Mount>,
}

// Common initial ghost with either a weapon, a pack, or both. Validate
// the class header, ShapeBase flags and tail before accepting the IDs.
fn initial(
    protocol: Protocol,
    table: WeaponTable,
    bytes: &[u8],
    point: usize,
) -> Option<(Gear, usize)> {
    // A player entering scope with a flag has another full image in
    // slot four, including a team skin tag. The extra bits replace the
    // empty slot's single bit. Compact skin handles have an extra flag.
    let skin_bits = if protocol == Protocol::Timestamped {
        16
    } else {
        11
    };
    let extra = 22 + skin_bits;
    for (distance, flag) in [
        (159, 0),
        (137, 0),
        (159 + extra, extra),
        (137 + extra, extra),
    ] {
        let Some(start) = point.checked_sub(distance + 62) else {
            continue;
        };
        let mut b = Reader { bytes, pos: start };
        if b.get(9)? != 0x132 {
            continue;
        }
        let Some(class) = armour(b.get(11)?) else {
            continue;
        };
        let target = if b.get(2)? == 3 {
            Some(b.get(9)? as usize)
        } else {
            b.pos += 9;
            None
        };
        b.pos += 23;
        if b.get(8)? != 0x9f {
            continue;
        }
        // Full images include an initial firing flag. An unchanged
        // slot takes one bit. Slot one is empty in this layout.
        let weapon = match b.get(2)? {
            3 => {
                let id = b.get(11)?;
                b.pos += 10;
                if b.get(1)? != 0 {
                    continue;
                }
                image(table, id)
            }
            0 if distance == 137 + flag => None,
            _ => continue,
        };
        let pack = if b.pos == point - 135 - flag {
            if b.get(2)? != 3 {
                continue;
            }
            let id = b.get(11)?;
            b.pos += 9;
            pack_image(protocol, table, id)
        } else {
            None
        };
        if flag != 0 {
            if b.pos != point - 113 - flag || b.get(3)? != 6 || b.get(11)? == 0 || b.get(1)? != 1 {
                continue;
            }
            // The final two zero bits of the image state overlap the
            // common tail check below.
            b.pos += skin_bits + 7;
        }
        if b.pos == point - 113 && matches!(b.get(14)?, 0x18c0 | 0x1ac0 | 0x1bc0) {
            return Some((
                Gear {
                    target,
                    class: Some(class),
                    pack,
                    weapon,
                },
                start,
            ));
        }
    }
    None
}

fn control_prefix(bytes: &[u8], pos: usize, ghost: u16) -> bool {
    ghost != 0
        && (6..=10).any(|w| {
            pos > w
                && (Reader {
                    bytes,
                    pos: pos - w - 1,
                })
                .get(w + 1)
                    == Some(1 + 2 * u32::from(ghost))
        })
}

// A station can change the GameBase datablock and backpack together.
// Require the damage and cleared-image flags as well as the control ID.
fn control_gear(
    protocol: Protocol,
    table: WeaponTable,
    bytes: &[u8],
    pos: usize,
    ghost: u16,
) -> Option<(Option<usize>, Pack)> {
    let mut b = Reader { bytes, pos };
    let class = match b.get(2)? {
        2 => {
            let class = armour(b.get(11)?)?;
            if b.get(3)? != 6 {
                return None;
            }
            b.pos += 9;
            if b.get(20)? != 0x9feff || b.get(4)? != 12 {
                return None;
            }
            Some(class)
        }
        0 if b.get(10)? == 0x322 => None,
        _ => return None,
    };
    let pack = pack_image(protocol, table, b.get(11)?)?;
    b.pos += 9;
    if !matches!(b.get(12)?, 0x5e0 | 0xc00) || !control_prefix(bytes, pos, ghost) {
        return None;
    }
    Some((class, pack))
}

// Slot zero and the backpack can change in one ShapeBase image group.
// Slot one is unchanged. The pack consumes 23 more bits than a lone weapon
// before the shorter tail. Keep the two layouts separate for backward scans.
fn combined_mount(
    table: WeaponTable,
    bytes: &[u8],
    pos: usize,
    control: Option<u16>,
) -> Option<(Mount, u32)> {
    let mut b = Reader { bytes, pos };
    if b.get(10)? != 0x388 {
        return None;
    }
    let weapon = image(table, b.get(11)?)?;
    b.pos += 9;
    if b.get(3)? != 6 {
        return None;
    }
    let pack = b.get(11)?;
    b.pos += 9;
    if let Some(ghost) = control {
        if b.get(12)? != 0xc00 || !control_prefix(bytes, pos, ghost) {
            return None;
        }
    } else if b.get(16)? != 0x1800 {
        return None;
    }
    Some((weapon, pack))
}

fn mounted(table: WeaponTable, bytes: &[u8], pos: usize, control: Option<u16>) -> Option<Mount> {
    let mut b = Reader { bytes, pos };
    // No deletion or GameBase change, ShapeBase present, only image
    // group present, slot 0 changed and nonempty. 5ef5ba reads 11 bits.
    if b.get(10)? != 0x388 {
        return None;
    }
    let weapon = image(table, b.get(11)?)?;
    b.pos += 9; // skin flag, image flags and fire count
    if let Some(ghost) = control {
        // Control object stops before the remote movement payload.
        if ghost == 0 || b.get(14)? != 0x3000 {
            return None;
        }
        if !control_prefix(bytes, pos, ghost) {
            return None;
        }
    } else if b.get(18)? != 0x6000 {
        return None;
    }
    Some(weapon)
}

// The action precedes the position by a fixed number of bits. Work back
// from it instead of assuming a fixed size for the entire ShapeBase update.
fn death(bytes: &[u8], point: usize) -> Option<(usize, u8)> {
    let action_pos = point.checked_sub(29)?;
    let mut tail = Reader {
        bytes,
        pos: action_pos,
    };
    let action = tail.get(8)? as u8;
    if !(15..=29).contains(&action) || tail.get(19)? != 0xc154 {
        return None;
    }
    // Observed action prefixes after the cleared images. Some updates
    // also have a flagged 64-bit block before the action flags.
    for (width, flags) in [(4, 8), (7, 0x4c), (7, 0x54), (5, 0x12), (8, 0x9a)] {
        let Some(pos) = action_pos.checked_sub(width) else {
            continue;
        };
        if (Reader { bytes, pos }).get(width)? != flags {
            continue;
        }
        for extra in [0, 64] {
            let Some(end) = pos.checked_sub(7 + extra) else {
                continue;
            };
            let mut b = Reader { bytes, pos: end };
            if b.get(7)? != 0x23 {
                continue;
            }
            if extra != 0 && (b.get(32)? != 1 || b.get(32)? != 0) {
                continue;
            }
            // Cleared primary image plus one to three ten-bit groups.
            for groups in 1..=3 {
                let Some(start) = end.checked_sub(42 + 10 * groups) else {
                    break;
                };
                let mut b = Reader { bytes, pos: start };
                if b.get(5)? != 0b11000 || b.get(6)? != 63 || b.get(2)? != 1 {
                    continue;
                }
                b.get(18)?; // damage direction varies with the hit
                if b.get(11)? == 0xc {
                    return Some((start, action));
                }
            }
        }
    }
    None
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Actor {
    pub relation: u32,
    pub motion: [f32; 6],
    pub slot: u32,
    pub armour: u32,
    pub pack: u32,
    pub height: f32,
    pub(crate) flags: u32,
    pub(crate) repair_id: u32,
    pub(crate) pitch: f32,
    pub(crate) jet_seconds: f32,
    pub(crate) velocity: [f32; 3],
    pub death: crate::TargetPose,
    pub launcher: crate::shape::launcher::Pose,
}

#[derive(Clone, Copy)]
struct Sample {
    point: [f32; 3],
    yaw: f32,
    pitch: f32,
    trigger: bool,
    jet: bool,
    gear: Gear,
    identity: Option<u8>,
    death: Option<(usize, u8)>,
    scoped_dead: bool,
}

impl Sample {
    fn repair_id(self) -> u32 {
        self.gear
            .target
            .map(|v| v as u32 + 1)
            .or_else(|| self.identity.map(|v| 513 + u32::from(v)))
            .unwrap_or(0)
    }
}
pub(crate) struct RepairRay {
    pub id: u32,
    pub eye: crate::collision::V,
    pub aim: crate::collision::V,
    pub fire: bool,
    pub enemy: bool,
}
pub(super) fn position(b: &mut Reader<'_>, reference: [f32; 3]) -> Option<[f32; 3]> {
    let width = [16, 18, 20, 32][b.get(2)? as usize];
    let mut point = reference;
    for coord in &mut point {
        if width == 32 {
            *coord = f32::from_bits(b.get(32)?);
        } else {
            let sign = if b.get(1)? == 0 { 1. } else { -1. };
            *coord += sign * b.get(width - 1)? as f32 * 0.01;
        }
        if !coord.is_finite() || coord.abs() >= 32768. {
            return None;
        }
    }
    Some(point)
}

fn read_update(mut b: Reader, reference: [f32; 3], initial: bool) -> Option<Sample> {
    // Two state flags precede the point. 588cf0 reads sign then magnitude
    // independently per coordinate, relative to the connection reference.
    b.get(2)?;
    let point = position(&mut b, reference)?;
    if b.get(1)? != 0 {
        b.pos += 13 + 11 + 10;
    } // speed, vector azimuth and elevation
    let pitch = (0.5 - b.get(6)? as f32 / 63.) * PI; // wire pitch is positive down
    if b.get(6)? != 31 {
        return None;
    } // centred head only
    let yaw = b.get(7)? as f32 * TAU / 127.;
    let input = Move::read(&mut b)?;
    if input.rotation[2] != 0
        || input.axes[2] != 16
        || input.free_look
        || input.axes[..2].iter().any(|a| !matches!(a, 0 | 16 | 32))
        || (b.get(1)? == 0 && !initial)
    {
        return None;
    }
    b.get(5)?; // energy
    Some(Sample {
        point,
        yaw,
        pitch,
        trigger: input.triggers[0],
        jet: input.triggers[3],
        gear: Gear::default(),
        identity: None,
        scoped_dead: false,
        death: None,
    })
}

// A Player first scoped as a corpse has a full class/target header but
// no mounted image. Its action precedes a different movement prefix from
// both the living initial ghost and the in-scope damage update.
fn initial_body(bytes: &[u8], start: usize, tick: usize, reference: [f32; 3]) -> Option<Sample> {
    let mut b = Reader { bytes, pos: start };
    if b.get(9)? != 0x132 {
        return None;
    }
    let class = armour(b.get(11)?)?;
    if b.get(2)? != 3 {
        return None;
    }
    let target = b.get(9)? as usize;
    // Damage present, fully damaged, disabled. The low direction bit varies.
    if b.get(10)? != 0x1ff
        || b.get(13)? >> 1 != 0xeff
        || b.get(8)? != 0x1f
        || b.get(14)? != 0x3f63
        || b.get(16)? != 0x7fb
        || b.get(32)? != 1
        || b.get(32)? != 0
        || b.get(4)? != 8
    {
        return None;
    }
    let action = b.get(8)? as u8;
    if !(15..=29).contains(&action) {
        return None;
    }
    match b.get(4)? {
        6 if b.get(6)? == 6 => (),
        12 => {
            b.get(5)?;
            if b.get(8)? != 0x19 {
                return None;
            }
        }
        _ => return None,
    }
    let mut sample = read_update(b, reference, true)?;
    sample.gear.class = Some(class);
    sample.gear.target = Some(target);
    sample.identity = Some(
        Reader {
            bytes,
            pos: start.checked_sub(8)?,
        }
        .get(8)? as u8,
    );
    sample.death = Some((tick, action));
    sample.scoped_dead = true;
    sample.trigger = false;
    Some(sample)
}

fn squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

// Track only short gaps. IDs have variable width and can be reused after
// death, so require a one-to-one motion match instead of assuming identity.
pub(super) const GAP: usize = 8;
// Bodies receive sparse updates even in nearby fights. In the supplied
// recordings many arrive 9–64 moves apart with the exact same yaw and ID.
// Only interpolate between observations, never extend beyond the last one.
const BODY_GAP: usize = 64;
// After interpolation expires, remember only confirmed stationary bodies.
// This is an association window, never a reason to draw an unseen actor.
const BODY_MEMORY: usize = 4 * BODY_GAP;
const SETTLED_DISTANCE_SQ: f32 = 0.05 * 0.05;

// The fixed eight-bit window before a variable-width ghost header can
// include one more bit of the preceding record (Riverdance 55 <-> 111).
// Only use this weaker match with independent evidence from a known body.
fn shifted_hint(a: Option<u8>, b: Option<u8>) -> bool {
    a.zip(b).is_some_and(|(a, b)| a >> 1 == b || b >> 1 == a)
}

struct Track {
    settled: bool,
    previous: Option<usize>,
    last: Sample,
    tick: usize,
    travel: f32,
    flash: Option<usize>,
}
// Round a velocity discontinuity symmetrically around its recorded tick.
// Integrating a linear velocity ramp gives a quadratic correction to the
// original path. Each corner stays within its two adjacent intervals.
#[derive(Clone, Copy, Default)]
struct Corner {
    radius: f32,
    bend: [f32; 4],
}

impl Corner {
    fn between(a: &Segment, b: &Segment) -> Self {
        let before = a.velocity();
        let after = b.velocity();
        let change: [f32; 4] = std::array::from_fn(|i| after[i] - before[i]);
        let speed_change = change[..3].iter().map(|v| v * v).sum::<f32>().sqrt();
        // At the key the offset is delta velocity * radius / 4. Limit
        // displacement to 35 cm even on abrupt stops or reversals.
        let radius = a
            .duration()
            .min(b.duration())
            .min(2.)
            .min(1.4 / speed_change.max(0.001));
        Self {
            radius,
            bend: change.map(|v| v * radius * 0.25),
        }
    }

    fn weight(self, dt: f32) -> f32 {
        if dt >= self.radius {
            0.
        } else {
            (1. - dt / self.radius).powi(2)
        }
    }
}

struct Segment {
    flags: [u8; GAP],
    jet_start: usize,
    entry: Corner,
    exit: Corner,
    start: usize,
    end: usize,
    from: Sample,
    to: Sample,
    travel: f32,
    distance: f32,
    flash: Option<usize>,
}
impl Segment {
    fn duration(&self) -> f32 {
        (self.end - self.start) as f32
    }

    fn delta(&self) -> [f32; 4] {
        let [x, y, z] = std::array::from_fn(|i| self.to.point[i] - self.from.point[i]);
        [
            x,
            y,
            z,
            (self.to.yaw - self.from.yaw + PI).rem_euclid(TAU) - PI,
        ]
    }

    fn velocity(&self) -> [f32; 4] {
        self.delta().map(|d| d / self.duration())
    }

    fn pose(&self, time: f32) -> ([f32; 3], f32) {
        let elapsed = time - self.start as f32;
        let t = elapsed / self.duration();
        let enter = self.entry.weight(elapsed);
        let leave = self.exit.weight(self.end as f32 - time);
        let delta = self.delta();
        let offset =
            |i: usize| t * delta[i] + enter * self.entry.bend[i] + leave * self.exit.bend[i];
        (
            std::array::from_fn(|i| self.from.point[i] + offset(i)),
            self.from.yaw + offset(3),
        )
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub struct Report {
    pub event: u32,
    pub gain: f32,
    pub pan: f32,
}

struct Shot {
    tick: usize,
    point: [f32; 3],
    gear: Gear,
}

// The preview has no separate distant battle track. Keep the original
// near-field mix and cross into a quieter, inverse-distance tail. Taper
// that tail to silence so a bad track across the map cannot pollute the mix.
fn report_gain(sound: &StateSound, distance: f32) -> f32 {
    let range = distance / sound.far;
    let tail =
        sound.volume * sound.near / distance.max(sound.near) * (2. - 0.5 * range).clamp(0., 1.);
    0.42 * sound.gain(distance).max(tail)
}

#[derive(Default)]
pub(crate) struct Players {
    pub(super) teams: Vec<Option<bool>>,
    pub(super) protocol: Protocol,
    pub(super) weapons: WeaponTable,
    control: Option<u16>,
    departing: Option<DepartingPlayer>,
    pub(crate) gear_changes: Vec<(usize, Option<usize>, Option<Pack>)>,
    pub(crate) exclusive: [Option<usize>; 12],
    pub(super) mounts: Vec<(usize, Mount)>,
    pub(crate) launchers: [crate::shape::launcher::Pose; 12],
    pub(crate) rigs: Option<std::sync::Arc<[crate::shape::armour::AimRig; 3]>>,
    pub(crate) reports: [Option<StateSound>; 12],
    shots: Vec<Shot>,
    active: Vec<Track>,
    ghosts: Ghosts,
    equipment: std::collections::HashMap<u8, Contact>,
    segments: Vec<Segment>,
    // Indices by end tick, so a longer body window does not require
    // scanning every live movement segment on each rendered frame.
    sparse_bodies: Vec<usize>,
}

// Beggars Run tick 28719 changes cameras nine moves before the
// matching disabled update. This window is independent of interpolation.
const HANDOFF_GAP: usize = 9;

struct DepartingPlayer {
    ghost: u16,
    tick: usize,
    camera: [f32; 3],
    class: usize,
}

struct Contact {
    tick: usize,
    point: [f32; 3],
    gear: Gear,
}

fn different_targets(a: Gear, b: Gear) -> bool {
    a.target.zip(b.target).is_some_and(|(x, y)| x != y)
}

impl Contact {
    fn near(&self, sample: &Sample, tick: usize) -> Option<f32> {
        let dt = tick.saturating_sub(self.tick);
        let d = squared(sample.point, self.point);
        (dt <= 64 && d <= (3. + 4. * dt as f32).powi(2)).then_some(d)
    }
}

// The fixed movement tail can also follow a damage or image update.
// Count the extra bits before reading the ghost index. Otherwise the
// high byte of the optional payload is mistaken for the player.
fn movement_header(bytes: &[u8], tail: usize) -> usize {
    let field = |back: usize, width| {
        Reader {
            bytes,
            pos: tail.checked_sub(back)?,
        }
        .get(width)
    };
    if field(32, 32) == Some(0) && field(61, 29) == Some(0) {
        match field(73, 12) {
            Some(0x908) => return tail - 73,
            Some(0x900 | 0x901) if field(102, 10) == Some(0x388) => return tail - 102,
            _ => {}
        }
    }
    if field(32, 32).is_some_and(|v| v & 0xffffc01f == 0x7fbfc018) {
        return tail - 32;
    }
    if matches!(
        (field(45, 32), field(13, 13)),
        (Some(0x3308), Some(0xfe0)) | (Some(0x1b08), Some(0))
    ) {
        return tail - 45;
    }
    if field(24, 24).is_some_and(|v| matches!(v, 0x488 | 0x888) || v & 0xf8ffff == 0x188) {
        return tail - 24;
    }
    if field(13, 13) == Some(0xb08) {
        return tail - 13;
    }
    tail
}

#[derive(Default)]
struct Ghosts {
    width: usize,
    live: std::collections::BTreeMap<u32, Contact>,
}

impl Ghosts {
    fn bind(&mut self, id: u32, c: Contact) {
        self.live.retain(|_, old| old.gear.target != c.gear.target);
        self.live.insert(id, c);
    }

    // A presence bit precedes every index. The width is shared by the
    // packet, including when it shrinks on a quiet frame. Use continuity
    // to disambiguate short packets with several plausible alignments.
    fn resolve(&mut self, tick: usize, prefixes: &[u32], samples: &mut [Sample]) {
        if prefixes.is_empty() {
            return;
        }
        let width = (6..=10)
            .max_by_key(|&w| {
                let mut votes = 0;
                let mut near = 0;
                for (&bits, s) in prefixes.iter().zip(samples.iter()) {
                    if bits & (1 << (10 - w)) == 0 {
                        continue;
                    }
                    votes += 1;
                    if self
                        .live
                        .get(&(bits >> (11 - w)))
                        .is_some_and(|c| c.near(s, tick).is_some())
                    {
                        near += 1;
                    }
                }
                (votes, near, w == self.width, std::cmp::Reverse(w))
            })
            .unwrap();
        self.width = width;
        for (&bits, s) in prefixes.iter().zip(samples) {
            if bits & (1 << (10 - width)) == 0 || s.scoped_dead {
                continue;
            }
            let id = bits >> (11 - width);
            if s.gear.class.is_some() {
                if s.gear.target.is_some() && s.death.is_none() {
                    self.bind(
                        id,
                        Contact {
                            tick,
                            point: s.point,
                            gear: s.gear,
                        },
                    );
                } else {
                    self.live.remove(&id);
                }
            } else if let Some(c) = self.live.get_mut(&id) {
                let dt = tick.saturating_sub(c.tick);
                if squared(c.point, s.point) > (3. + 4. * dt.max(1) as f32).powi(2) {
                    continue;
                }
                s.gear.target = c.gear.target;
                c.gear.weapon = s.gear.weapon.or(c.gear.weapon);
                c.gear.pack = s.gear.pack.or(c.gear.pack);
                c.tick = tick;
                c.point = s.point;
                if s.death.is_some() {
                    self.live.remove(&id);
                }
            }
        }
    }
}

impl Players {
    pub(super) fn change_control(&mut self, tick: usize, id: u16, point: [f32; 3]) {
        if self.control == Some(id) {
            return;
        }
        // The observer owns the camera before the former control ghost
        // arrives as a remote body. Preserve only this life's armour.
        self.departing = self
            .control
            .filter(|&old| old != 0 && id == 0)
            .and_then(|ghost| {
                let class = self
                    .gear_changes
                    .iter()
                    .rev()
                    .take_while(|(_, _, pack)| pack.is_some())
                    .find_map(|(_, class, _)| *class)?;
                Some(DepartingPlayer {
                    ghost,
                    tick,
                    camera: point,
                    class,
                })
            });
        self.gear_changes.push((tick, None, None));
        self.control = Some(id);
    }

    // Snapshot ghosts use a fixed-width index.
    pub(super) fn seed(&mut self, snapshot: &[u8]) {
        for (i, w) in snapshot.windows(2).enumerate().skip(3) {
            let word = u16::from_le_bytes([w[0], w[1]]);
            for shift in 0..8 {
                if word >> shift & 511 != 0x132 {
                    continue;
                }
                let start = i * 8 + shift;
                let Some(id) = (Reader {
                    bytes: snapshot,
                    pos: start - 9,
                })
                .get(9) else {
                    continue;
                };

                for distance in [199, 221] {
                    let point = start + distance;
                    let Some((gear, header)) =
                        initial(self.protocol, self.weapons, snapshot, point)
                    else {
                        continue;
                    };
                    let Some(target) = gear.target else { continue };
                    if header != start || self.teams.get(target).is_none_or(Option::is_none) {
                        continue;
                    }
                    let mut bits = Reader {
                        bytes: snapshot,
                        pos: point,
                    };
                    if bits.get(2) != Some(3) {
                        continue;
                    }
                    bits.pos = point;
                    if let Some(point) = position(&mut bits, [0.; 3]) {
                        self.ghosts.bind(
                            id,
                            Contact {
                                tick: 0,
                                point,
                                gear,
                            },
                        );
                    }
                    break;
                }
            }
        }
    }

    pub fn observe(&mut self, bytes: &[u8], offset: usize, tick: usize, reference: [f32; 3]) {
        let mut samples = Vec::new();
        let mut prefixes = [0; 64];
        let mut record = |samples: &mut Vec<Sample>, sample: Sample, header: Option<usize>| {
            // The death camera can begin inside the departing body.
            let local_body =
                sample.death.is_some() && sample.gear.class.is_some() && !sample.scoped_dead;
            if (local_body || squared(reference, sample.point) > 0.25)
                && !samples
                    .iter()
                    .any(|s| squared(s.point, sample.point) < 0.01)
            {
                prefixes[samples.len()] = header
                    .and_then(|pos| {
                        Reader {
                            bytes,
                            pos: pos.checked_sub(11)?,
                        }
                        .get(11)
                    })
                    .unwrap_or_default();
                samples.push(sample);
            }
            samples.len() == 64
        };
        // Unaligned common no-extra-fields prefix including move presence,
        // normal state and no recovery override. Test all eight bit phases.
        for (i, window) in bytes.windows(3).enumerate().skip(offset / 8) {
            let word = u32::from_le_bytes([window[0], window[1], window[2], 0]);
            for shift in 0..8 {
                let pos = i * 8 + shift;
                if pos < offset {
                    continue;
                }
                let pattern = (word >> shift) & 0x7ff;
                if (pattern & 3 == 2 && armour((word >> (shift + 2)) & 0x7ff).is_some())
                    || pattern == 0x488
                {
                    if let Some((class, pack)) = self
                        .control
                        .and_then(|g| control_gear(self.protocol, self.weapons, bytes, pos, g))
                    {
                        self.gear_changes.push((tick, class, Some(pack)));
                    }
                }
                if pattern & 1023 == 0x388 && self.control.is_some() {
                    if let Some(w) = mounted(self.weapons, bytes, pos, self.control) {
                        self.mounts.push((tick, w));
                    } else if let Some((weapon, id)) =
                        combined_mount(self.weapons, bytes, pos, self.control)
                    {
                        self.mounts.push((tick, weapon));
                        if let Some(pack) = pack_image(self.protocol, self.weapons, id) {
                            self.gear_changes.push((tick, None, Some(pack)));
                        }
                    }
                }
                if pattern & 511 == 0x132 {
                    if let Some(body) = initial_body(bytes, pos, tick, reference) {
                        if record(&mut samples, body, Some(pos)) {
                            break;
                        }
                    }
                }
                if !matches!(pattern, 0xc0 | 0xc1) {
                    continue;
                }
                let point = pos + 13;
                let action = if pattern == 0xc1 {
                    death(bytes, point)
                } else {
                    None
                };
                if pattern == 0xc1 && action.is_none() {
                    continue;
                }
                let loadout = if action.is_none() {
                    initial(self.protocol, self.weapons, bytes, point)
                } else {
                    None
                };
                if let Some(mut sample) = read_update(
                    Reader {
                        bytes,
                        pos: pos + 11,
                    },
                    reference,
                    loadout.is_some(),
                ) {
                    let mut header = action
                        .map(|(start, _)| start)
                        .or_else(|| point.checked_sub(15));
                    if let Some((gear, start)) = loadout {
                        sample.gear = gear;
                        header = Some(start);
                    } else if let Some((start, (weapon, id))) = point
                        .checked_sub(71)
                        .filter(|_| action.is_none())
                        .and_then(|start| {
                            combined_mount(self.weapons, bytes, start, None).map(|m| (start, m))
                        })
                    {
                        sample.gear.weapon = Some(weapon);
                        sample.gear.pack = pack_image(self.protocol, self.weapons, id);
                        header = Some(start);
                    } else if let Some(start) = point.checked_sub(50).filter(|_| action.is_none()) {
                        if let Some(w) = mounted(self.weapons, bytes, start, None) {
                            sample.gear.weapon = Some(w);
                            header = Some(start);
                        } else {
                            let mut b = Reader { bytes, pos: start };
                            if b.get(12) == Some(0xc88) {
                                let pack = b
                                    .get(11)
                                    .and_then(|id| pack_image(self.protocol, self.weapons, id));
                                b.pos += 9;
                                if b.get(16) == Some(0x1800) {
                                    sample.gear.pack = pack;
                                    header = Some(start);
                                }
                            }
                        }
                    }
                    if header == point.checked_sub(15) {
                        header = header.map(|h| movement_header(bytes, h));
                        if let Some(start) = header.filter(|h| point - *h == 117) {
                            sample.gear.weapon = Reader {
                                bytes,
                                pos: start + 10,
                            }
                            .get(11)
                            .and_then(|id| image(self.weapons, id));
                        }
                    }
                    // Retain the raw hint for body and equipment matching.
                    // Resolve roster identities across the whole packet below.
                    sample.identity = header
                        .and_then(|h| h.checked_sub(8))
                        .and_then(|pos| Reader { bytes, pos }.get(8))
                        .map(|id| id as u8);
                    sample.death = action.map(|(_, code)| (tick, code));
                    if let (Some((start, _)), Some(player)) = (action, &self.departing) {
                        // Multiple players can die in the same blast. Require
                        // the original control prefix as well as proximity to
                        // the first camera position, even on delayed updates.
                        let dt = tick.saturating_sub(player.tick);
                        if dt <= HANDOFF_GAP
                            && squared(player.camera, sample.point) <= (4. + dt as f32 * 2.).powi(2)
                            && control_prefix(bytes, start, player.ghost)
                        {
                            sample.gear.class = Some(player.class);
                            self.departing = None;
                        }
                    }
                    if record(&mut samples, sample, header) {
                        break;
                    }
                }
            }
            if samples.len() == 64 {
                break;
            }
        }
        self.ghosts
            .resolve(tick, &prefixes[..samples.len()], &mut samples);
        self.link(tick, samples);
    }

    // A repeated image is useful after a camera reset or a new control
    // object. Deduplicate only after the camera timeline is available.
    pub(super) fn finish_mounts(&mut self, frames: &[[f32; 7]]) {
        let mut resets = self
            .gear_changes
            .iter()
            .filter(|(_, _, pack)| pack.is_none())
            .peekable();
        let mut raw = std::mem::take(&mut self.mounts).into_iter().peekable();
        let mut last = None;
        let mut pending = None;
        for (tick, frame) in frames.iter().enumerate() {
            while resets.next_if(|(at, _, _)| *at <= tick).is_some() {
                last = None;
                pending = None;
            }
            while let Some((_, weapon)) = raw.next_if(|(at, _)| *at <= tick) {
                pending = Some(weapon);
            }
            if frame[6] == 0. {
                last = None;
                continue;
            }
            if tick > 0
                && (0..3)
                    .map(|i| (frames[tick - 1][i] - frame[i]).powi(2))
                    .sum::<f32>()
                    > 400.
            {
                last = None;
            }
            if let Some(weapon) = pending.take() {
                if last != Some(weapon) {
                    self.mounts.push((tick, weapon));
                    last = Some(weapon);
                }
            }
        }
    }

    fn link(&mut self, tick: usize, samples: Vec<Sample>) {
        self.active.retain(|t| {
            let gap = if t.last.death.is_some() && t.last.identity.is_some() {
                if t.settled {
                    BODY_MEMORY
                } else {
                    BODY_GAP
                }
            } else {
                GAP
            };
            t.tick + gap >= tick
        });
        for (index, mut sample) in samples.iter().copied().enumerate() {
            let created = sample.gear.class.is_some();
            let mounted = sample.gear.weapon.is_some();
            // Duplicate packets can report a settled body twice at the
            // same tick. It has already consumed its track and must not
            // pull another nearby player's trajectory onto the corpse.
            if !created
                && !mounted
                && !sample.trigger
                && sample.death.is_none()
                && self.active.iter().any(|t| {
                    t.tick == tick
                        && t.last.death.is_some()
                        && t.last.identity == sample.identity
                        && t.last.yaw == sample.yaw
                        && squared(t.last.point, sample.point) < 0.01
                })
            {
                continue;
            }
            // Retire an old body on positive evidence of slot reuse. An
            // ordinary movement update alone is not a respawn.
            if sample.identity.is_some()
                && (created || mounted || sample.trigger || sample.death.is_some())
            {
                self.active.retain(|t| {
                    t.last.death.is_none()
                        || (t.last.identity != sample.identity
                            && !(shifted_hint(t.last.identity, sample.identity)
                                && t.last.yaw == sample.yaw
                                && squared(t.last.point, sample.point) <= SETTLED_DISTANCE_SQ))
                        || squared(t.last.point, sample.point)
                            > (0.5 + 4. * tick.saturating_sub(t.tick) as f32).powi(2)
                });
            }
            // Several server packets can share one replay tick. Don't
            // create a second track for another copy of the same player.
            let mut owned = false;
            if let Some(target) = sample.gear.target.filter(|_| !sample.scoped_dead) {
                if let Some(i) = self
                    .active
                    .iter()
                    .position(|t| t.last.death.is_none() && t.last.gear.target == Some(target))
                {
                    let t = &self.active[i];
                    if !created
                        && t.tick == tick
                        && sample.death.is_none()
                        && !mounted
                        && !sample.trigger
                    {
                        continue;
                    }
                    if created
                        || t.tick == tick
                        || squared(t.last.point, sample.point)
                            >= (0.5 + 4. * (tick - t.tick) as f32).powi(2)
                    {
                        self.active.remove(i);
                    } else {
                        owned = true;
                    }
                }
            }
            if !created {
                // A repair can run across a movement gap or index-width
                // change. Prefer this player's confirmed mount over the
                // eight-bit equipment hint shared by other players.
                if let Some(c) = sample.gear.target.and_then(|id| {
                    self.ghosts
                        .live
                        .values()
                        .find(|c| c.tick == tick && c.gear.target == Some(id))
                }) {
                    sample.gear.weapon = sample.gear.weapon.or(c.gear.weapon);
                    sample.gear.pack = sample.gear.pack.or(c.gear.pack);
                }
                if let Some(previous) = sample
                    .identity
                    .and_then(|id| self.equipment.get(&id))
                    .filter(|c| {
                        c.near(&sample, tick).is_some() && !different_targets(c.gear, sample.gear)
                    })
                    .map(|c| c.gear)
                {
                    sample.gear.class = sample.gear.class.or(previous.class);
                    sample.gear.pack = sample.gear.pack.or(previous.pack);
                    sample.gear.weapon = sample.gear.weapon.or(previous.weapon);
                }
            }
            if let Some(id) = sample.identity {
                if sample.death.is_some() || created {
                    self.equipment.remove(&id);
                }
                if sample.death.is_none()
                    && (sample.gear.class.is_some()
                        || sample.gear.weapon.is_some()
                        || sample.gear.pack.is_some())
                {
                    self.equipment.insert(
                        id,
                        Contact {
                            tick,
                            point: sample.point,
                            gear: sample.gear,
                        },
                    );
                }
            }
            let nearest = self
                .active
                .iter_mut()
                // A scoped corpse or the former control player starts a
                // new track, even if another player is standing beside it.
                .filter(|t| !(created && sample.death.is_some()) && t.tick < tick)
                .filter_map(|t| {
                    let d = squared(t.last.point, sample.point);
                    let dt = (tick - t.tick) as f32;
                    if d >= (0.5 + 4. * dt).powi(2) {
                        return None;
                    }
                    if owned {
                        return (t.last.death.is_none()
                            && t.last.gear.target == sample.gear.target)
                            .then_some((-1., t));
                    }
                    // A corpse keeps its quantised facing. A new image,
                    // initial ghost or fresh shot belongs to a living actor,
                    // even when it occupies the very same spot.
                    if t.last.death.is_some() {
                        if created
                            || mounted
                            || sample.trigger
                            || sample.death.is_some()
                            || t.last.yaw != sample.yaw
                            || (tick - t.tick > BODY_GAP && d > SETTLED_DISTANCE_SQ)
                        {
                            return None;
                        }
                        if t.last.identity == sample.identity {
                            return Some((-1., t));
                        }
                        // Keep a shifted match local even across sparse updates.
                        // A living track with a better prediction can win.
                        if !shifted_hint(t.last.identity, sample.identity)
                            || d > (0.5 + 2. * dt).powi(2)
                        {
                            return None;
                        }
                        return Some((d / (dt * dt), t));
                    }
                    if different_targets(sample.gear, t.last.gear) {
                        return None;
                    }
                    // Predict for association only. Never render an actor
                    // beyond the last observed position.
                    let predicted = t.previous.map_or(t.last.point, |i| {
                        let velocity = self.segments[i].velocity();
                        std::array::from_fn(|j| t.last.point[j] + velocity[j] * dt)
                    });
                    let error = squared(predicted, sample.point);
                    // Limit the penalty for a sudden stop. Prefer recent
                    // observations when two paths are otherwise similar.
                    let mismatch = sample
                        .identity
                        .zip(t.last.identity)
                        .is_some_and(|(a, b)| a != b);
                    // An earlier update with a different hint must not
                    // take a track from a better match later in the packet.
                    if mismatch
                        && samples[index + 1..].iter().any(|other| {
                            other.identity == t.last.identity
                                && !different_targets(other.gear, t.last.gear)
                                && !other.scoped_dead
                                && squared(other.point, t.last.point) < (0.5 + 4. * dt).powi(2)
                                && squared(other.point, predicted) <= error
                        })
                    {
                        return None;
                    }
                    let penalty = if mismatch { 4. } else { 0. };
                    Some((
                        error.min(d + 4.) * 0.8 + d * 0.2 + 0.1 * dt * dt + penalty,
                        t,
                    ))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, t)) = nearest {
                if tick - t.tick > BODY_GAP {
                    // Resume at the original animation time without connecting
                    // across an unobserved gap or inheriting live equipment.
                    t.last = Sample {
                        point: sample.point,
                        identity: sample.identity,
                        ..t.last
                    };
                    t.tick = tick;
                    t.previous = None;
                    continue;
                }
                let distance = squared(t.last.point, sample.point).sqrt();
                if self.segments.len() >= 1_000_000 {
                    return;
                }
                let mut segment = Segment {
                    flags: [0; GAP],
                    jet_start: t.tick,
                    entry: Corner::default(),
                    exit: Corner::default(),
                    start: t.tick,
                    end: tick,
                    from: t.last,
                    to: sample,
                    travel: t.travel,
                    distance,
                    flash: t.flash,
                };
                if let Some(i) = t.previous {
                    let previous = &mut self.segments[i];
                    if previous.from.jet && segment.from.jet {
                        segment.jet_start = previous.jet_start;
                    }
                    segment.entry = Corner::between(previous, &segment);
                    previous.exit = segment.entry;
                }
                if tick - t.tick > GAP {
                    self.sparse_bodies.push(self.segments.len());
                }
                t.previous = Some(self.segments.len());
                self.segments.push(segment);
                if sample.trigger && !t.last.trigger && sample.death.is_none() {
                    t.flash = Some(tick)
                }
                // A new mount is evidence of a living player even if a ghost
                // was reused or the nearest neighbour changed at a crossing.
                if !created && !mounted {
                    sample.gear.weapon = sample.gear.weapon.or(t.last.gear.weapon);
                    sample.death = t.last.death.or(sample.death);
                    sample.scoped_dead = t.last.scoped_dead;
                }
                if !created {
                    // An eight-bit hint can collide. Prefer continuity on
                    // this track until a new full ghost identifies the player.
                    sample.gear.target = t.last.gear.target.or(sample.gear.target);
                    sample.gear.class = if t.last.death.is_some() {
                        t.last.gear.class.or(sample.gear.class)
                    } else {
                        sample.gear.class.or(t.last.gear.class)
                    };
                    sample.gear.pack = sample.gear.pack.or(t.last.gear.pack);
                }
                if t.flash == Some(tick)
                    && sample.death.is_none()
                    && sample.gear.weapon != Some(Mount::Repair)
                {
                    self.shots.push(Shot {
                        tick,
                        point: sample.point,
                        gear: sample.gear,
                    });
                }
                t.settled = t.last.death.is_some() && distance * distance <= SETTLED_DISTANCE_SQ;
                t.travel += distance;
                t.tick = tick;
                t.last = sample;
            } else if self.active.len() < 128
                && !self
                    .active
                    .iter()
                    .any(|t| t.tick == tick && squared(sample.point, t.last.point) < 0.01)
            {
                self.active.push(Track {
                    settled: false,
                    previous: None,
                    last: sample,
                    tick,
                    travel: 0.,
                    flash: None,
                });
            }
        }
    }
    // Use all linked trigger edges, including players outside the twelve
    // render slots and a final shot immediately before a tracking gap.
    pub(super) fn shot_mix(&self, tick: usize, eye: [f32; 3], yaw: f32) -> [Report; 12] {
        use crate::collision::V;
        let mut mix = [Report::default(); 12];
        let start = self
            .shots
            .partition_point(|s| s.tick.saturating_add(3) <= tick);
        let (sin, cos) = yaw.sin_cos();
        for shot in self.shots[start..].iter().take_while(|s| s.tick <= tick) {
            let slot = shot.gear.weapon.unwrap_or_default().model_slot();
            let Some(sound) = &self.reports[slot] else {
                continue;
            };
            let class = shot.gear.class.or(self.exclusive[slot]).unwrap_or(0);
            let height = self.rigs.as_ref().map_or(0., |r| r[class].eye_height);
            let [x, y, z] = shot.point;
            let delta = V(x - eye[0], y - eye[1], z + height - eye[2]);
            let gain = report_gain(sound, delta.length());
            let event = shot.tick as u32 + 1;
            if gain > 0. && (event > mix[slot].event || gain > mix[slot].gain) {
                mix[slot] = Report {
                    event,
                    gain,
                    pan: crate::combat::stereo_pan(delta, V(cos, -sin, 0.)),
                };
            }
        }
        mix
    }

    pub fn deaths(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| s.from.death.is_some_and(|(tick, _)| tick == s.start))
            .count()
    }
    pub fn count(&self) -> usize {
        self.segments.len()
    }
    // Short ghost indices can alias. Resolve each flag once in time order,
    // before camera culling, so a seek or a change in draw order cannot
    // move it between two tracks with the same inferred target.
    pub(crate) fn mark_flags(
        &mut self,
        flags: &super::radio::Flags,
        ticks: usize,
        homes: [[f32; 3]; 2],
    ) {
        for segment in &mut self.segments {
            segment.flags.fill(0);
        }
        for (team, keys) in flags.0.iter().enumerate() {
            let mut anchor = homes[team];
            for (i, &(start, state)) in keys.iter().enumerate() {
                let id = match state {
                    super::FlagState::Home => {
                        anchor = homes[team];
                        continue;
                    }
                    super::FlagState::Away | super::FlagState::Dropped => continue,
                    super::FlagState::Carried(id) => id,
                };
                let end = keys.get(i + 1).map_or(ticks, |k| k.0);
                let mut first = self.segments.partition_point(|s| s.end <= start);
                for tick in start..end {
                    while self.segments.get(first).is_some_and(|s| s.end <= tick) {
                        first += 1;
                    }
                    let candidates = self.segments[first..]
                        .iter_mut()
                        .take_while(|s| s.end <= tick + GAP)
                        .filter(|s| {
                            s.start <= tick
                                && tick - s.start < GAP
                                && s.from.death.is_none()
                                && s.from.gear.target == Some(id)
                        });
                    if let Some(s) = candidates.min_by(|a, b| {
                        let cost = |s: &Segment| squared(anchor, s.pose(tick as f32).0);
                        cost(a).total_cmp(&cost(b))
                    }) {
                        s.flags[tick - s.start] |= 1 << team;
                        anchor = s.pose(tick as f32).0;
                    }
                }
            }
        }
    }

    pub(crate) fn repairers(&self, tick: usize) -> impl Iterator<Item = RepairRay> + '_ {
        use crate::collision::V;
        self.at_tick(tick).filter_map(move |s| {
            let a = s.from;
            if a.death.is_some() || a.gear.weapon != Some(Mount::Repair) {
                return None;
            }
            let ([x, y, z], yaw) = s.pose(tick as f32);
            let height = self.rigs.as_ref()?[a.gear.class.unwrap_or(0)].eye_height;
            let pitch = a.pitch + (s.to.pitch - a.pitch) * (tick - s.start) as f32 / s.duration();
            Some(RepairRay {
                id: a.repair_id(),
                eye: V(x, y, z + height),
                aim: V(
                    yaw.sin() * pitch.cos(),
                    yaw.cos() * pitch.cos(),
                    pitch.sin(),
                ),
                fire: a.trigger,
                enemy: a.gear.target.and_then(|id| self.teams.get(id)) == Some(&Some(false)),
            })
        })
    }

    pub(super) fn last_carrier(&self, start: usize, team: usize) -> Option<crate::collision::V> {
        let tick = start.checked_sub(1)?;
        let s = self.at_tick(tick).find(|s| {
            s.flags
                .get(tick - s.start)
                .is_some_and(|bits| bits & (1 << team) != 0)
        })?;
        let [x, y, z] = s.pose(start as f32).0;
        let height = self.rigs.as_ref()?[s.from.gear.class.unwrap_or(0)].eye_height;
        Some(crate::collision::V(x, y, z + height * 0.5))
    }

    fn at_tick(&self, tick: usize) -> impl Iterator<Item = &Segment> {
        let start = self.segments.partition_point(|s| s.end <= tick);
        self.segments[start..]
            .iter()
            .take_while(move |s| s.end <= tick.saturating_add(GAP))
            .filter(move |s| s.start <= tick)
    }

    fn visible(&self, tick: usize) -> impl Iterator<Item = &Segment> {
        // at_tick already includes the final GAP ticks of a long segment.
        let first = self
            .sparse_bodies
            .partition_point(|&i| self.segments[i].end <= tick.saturating_add(GAP));
        self.at_tick(tick).chain(
            self.sparse_bodies[first..]
                .iter()
                .map(|&i| &self.segments[i])
                .take_while(move |s| s.end <= tick.saturating_add(BODY_GAP))
                .filter(move |s| s.start <= tick),
        )
    }

    pub(super) fn visitors(
        &self,
        tick: usize,
    ) -> impl Iterator<Item = ([f32; 3], [f32; 3], usize)> + '_ {
        self.at_tick(tick)
            .filter(|s| s.from.death.is_none())
            .map(move |s| {
                let [x, y, z, _] = s.velocity();
                (
                    s.pose(tick as f32).0,
                    [x, y, z],
                    s.from.gear.class.unwrap_or(0),
                )
            })
    }

    // Emit each stride crossing once in replay time. Contacts are checked
    // separately against the map at the interpolated foot position.
    pub(crate) fn steps(
        &self,
        tick: usize,
        max_speed: f32,
    ) -> impl Iterator<Item = ([f32; 3], usize)> + '_ {
        self.at_tick(tick).filter_map(move |s| {
            let per_tick = s.distance / s.duration();
            let speed = per_tick * 1000. / super::MOVE_MS as f32;
            if s.from.death.is_some() || s.from.jet || speed <= 1. || speed > max_speed {
                return None;
            }
            let before = s.travel + (tick - s.start) as f32 * per_tick;
            let foot = ((before + per_tick) / 3.2) as usize;
            if foot == (before / 3.2) as usize {
                return None;
            }
            Some((s.pose(tick as f32).0, foot % 2))
        })
    }

    pub fn sample(&self, time: f32, frame: [f32; 7], out: &mut [Actor; 12]) -> usize {
        let [x, y, z, yaw, pitch, _, _] = frame;
        let eye = [x, y, z];
        let (sin, cos) = yaw.sin_cos();
        let tick = time as usize;
        let mut n = 0;
        let mut distances = [f32::INFINITY; 12];
        for s in self.visible(tick) {
            let t = (time - s.start as f32) / (s.end - s.start) as f32;
            let (point, yaw) = s.pose(time);
            // Prefer actors in front of the viewer when the renderer is full.
            let depth = ((point[0] - x) * sin + (point[1] - y) * cos) * pitch.cos()
                + (point[2] - z) * pitch.sin();
            let d = squared(eye, point) + if depth < -2. { 1e9 } else { 0. };
            let i = distances.partition_point(|&v| v < d);
            if i == out.len() {
                continue;
            }
            distances.copy_within(i..11, i + 1);
            out.copy_within(i..11, i + 1);
            distances[i] = d;
            let travel = if s.distance < 0.05 {
                -1.
            } else {
                s.travel + s.distance * t
            };
            let gear = s.from.gear;
            let weapon = gear.weapon.unwrap_or_default();
            let class = gear
                .class
                .or(self.exclusive[weapon.model_slot()])
                .unwrap_or(0);
            let height = self.rigs.as_ref().map_or(0., |r| r[class].eye_height);
            let death = s
                .from
                .death
                .and_then(|(start, action)| {
                    // Action table offsets vary with the model. Approximate with
                    // the central observed range until player datablocks are known.
                    let label = format!("death{}", action.saturating_sub(16).clamp(1, 11));
                    let rig = &self.rigs.as_ref()?[class];
                    // A re-scoped body has no observed time of death.
                    // Sample the end of the clip instead of replaying the fall.
                    let seconds = if s.from.scoped_dead {
                        f32::INFINITY
                    } else {
                        (time - start as f32) * super::MOVE_MS as f32 / 1000.
                    };
                    rig.death_pose(&label, seconds)
                        .or_else(|| rig.death_pose("death1", seconds))
                })
                .unwrap_or_default();
            out[i] = Actor {
                relation: gear
                    .target
                    .and_then(|id| self.teams.get(id).copied().flatten())
                    .map_or(0, |friend| 1 + u32::from(friend)),
                slot: weapon.model_slot() as u32,
                armour: class as u32,
                pack: gear.pack.map_or(0, |p| p as u32 + 1),
                height,
                flags: s.flags.get(tick - s.start).copied().unwrap_or_default() as u32,
                repair_id: s.from.repair_id(),
                pitch: s.from.pitch + (s.to.pitch - s.from.pitch) * t,
                jet_seconds: if s.from.jet && s.from.death.is_none() {
                    (time - s.jet_start as f32) * super::MOVE_MS as f32 / 1000.
                } else {
                    -1.
                },
                velocity: {
                    let [x, y, z, _] = s.velocity();
                    [x, y, z].map(|v| v * 1000. / super::MOVE_MS as f32)
                },
                launcher: self.launchers[weapon.model_slot()],
                death,
                motion: [
                    point[0],
                    point[1],
                    point[2],
                    yaw,
                    travel,
                    if s.from.death.is_none() {
                        s.flash.map_or(0., |e| {
                            weapon.muzzle_flash((time - e as f32) * super::MOVE_MS as f32 / 1000.)
                        })
                    } else {
                        0.
                    },
                ],
            };
            n = (n + 1).min(out.len());
        }
        n
    }
}

// A short visual indication of a trigger edge, never a simulated hit.
pub(super) fn flash(time: f32, edge: Option<usize>) -> f32 {
    edge.map_or(0., |e| {
        crate::combat::Weapon::Disc.muzzle_flash((time - e as f32) * super::MOVE_MS as f32 / 1000.)
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::network::Writer;

    pub(in crate::network::recording) fn remote(x: u32, yaw: u32, trigger: bool) -> [u8; 32] {
        remote_move(x, yaw, trigger, false)
    }
    fn remote_move(x: u32, yaw: u32, trigger: bool, jet: bool) -> [u8; 32] {
        let mut bytes = [0; 32];
        let mut b = Writer {
            bytes: &mut bytes,
            pos: 5,
        };
        b.put(0xc0, 11);
        b.put(0, 2);
        b.put(0, 2);
        b.put(x << 1, 16);
        b.put(201, 16); // -1 metre
        b.put(50, 16);
        b.put(1, 1);
        b.put(108, 13);
        b.put(0, 21);
        b.put(31, 6);
        b.put(31, 6);
        b.put(yaw, 7);
        let mut movement = Move {
            axes: [16, 32, 16],
            rotation: [12, -4, 0],
            free_look: false,
            triggers: [false; 6],
        };
        movement.triggers[0] = trigger;
        movement.triggers[3] = jet;
        movement.write(&mut b);
        b.put(1, 1);
        b.put(0, 5);
        bytes
    }

    #[test]
    fn repeated_corpse_update_cannot_redirect_a_living_track() {
        let mut p = Players::default();
        let body = Sample {
            point: [0.; 3],
            yaw: 4.9,
            identity: Some(167),
            gear: Gear::default(),
            jet: false,
            pitch: 0.,
            trigger: false,
            death: Some((0, 15)),
            scoped_dead: false,
        };
        let player = Sample {
            point: [23., 0., 0.],
            identity: Some(66),
            death: None,
            gear: Gear {
                target: Some(72),
                class: Some(0),
                ..Default::default()
            },
            ..body
        };
        p.link(0, vec![body, player]);
        for _ in 0..2 {
            p.link(
                7,
                vec![Sample {
                    death: None,
                    ..body
                }],
            );
        }
        assert_eq!(p.segments.len(), 1);
        assert!(p.segments[0].from.death.is_some());
        assert_eq!(
            p.active
                .iter()
                .find(|t| t.last.gear.target == Some(72))
                .unwrap()
                .tick,
            0
        );
    }

    #[test]
    fn optional_movement_fields_do_not_become_player_indices() {
        for (width, value) in [
            (13, 0xb08u128),
            (24, 0x488),
            (32, 0x7fbfc1f8),
            (45, 0xfe000003308),
            (73, 0x908),
            (102, 0x12029c57b88),
        ] {
            let mut bytes = [0; 24];
            let mut b = Writer {
                bytes: &mut bytes,
                pos: 5,
            };
            b.put(1, 1);
            b.put(59, 8);
            let header = b.pos;
            for i in 0..width {
                b.put(((value >> i) & 1) as u32, 1);
            }
            let tail = b.pos;
            assert_eq!(movement_header(&bytes, tail), header, "{width}");
        }
        assert_eq!(movement_header(&[0; 1], 4), 4);
    }

    #[test]
    fn roster_follows_packet_width_changes_and_reused_indices() {
        let mut p = Players::default();
        let movement = |x| Sample {
            point: [x, 0., 0.],
            yaw: 0.,
            pitch: 0.,
            trigger: false,
            jet: false,
            gear: Gear::default(),
            identity: None,
            death: None,
            scoped_dead: false,
        };
        let spawn = |x, id| Sample {
            gear: Gear {
                class: Some(0),
                target: Some(id),
                ..Default::default()
            },
            ..movement(x)
        };
        for (tick, width) in [(0, 6), (2, 8), (2, 8), (4, 7), (12, 9), (14, 8)] {
            let prefix = |id: u32| (2 * id + 1) << (10 - width);
            let mut samples = if tick == 0 {
                [spawn(0., 64), spawn(10., 69)]
            } else {
                [movement(0.), movement(10.)]
            };
            p.ghosts
                .resolve(tick, &[prefix(38), prefix(39)], &mut samples);
            assert_eq!(p.ghosts.width, width);
            assert_eq!(samples.map(|s| s.gear.target), [Some(64), Some(69)]);
            p.link(tick, samples.to_vec());
            assert_eq!(p.active.len(), 2);
        }
        let mut samples = [spawn(200., 72), movement(10.)];
        p.ghosts.resolve(16, &[77 << 2, 79 << 2], &mut samples);
        let mut next = [movement(200.), movement(10.)];
        p.ghosts.resolve(20, &[77 << 2, 79 << 2], &mut next);
        assert_eq!(next.map(|s| s.gear.target), [Some(72), Some(69)]);
    }

    #[test]
    fn snapshot_enemy_survives_short_updates_but_not_index_reuse() {
        let mut bytes = [0; 64];
        let mut b = Writer {
            bytes: &mut bytes,
            pos: 20,
        };
        b.put(39, 9);
        let start = b.pos;
        b.put(0x132, 9);
        b.put(200, 11);
        b.put(3, 2);
        b.put(64, 9);
        b.pos += 23;
        b.put(0x9f, 8);
        b.put(3, 2);
        b.put(465, 11);
        b.pos += 11;
        b.put(0x18c0, 14);
        b.pos = start + 199;
        let point = [-369.5f32, -616., 261.];
        b.put(3, 2);
        for v in point {
            b.put(v.to_bits(), 32);
        }
        let mut p = Players {
            teams: vec![None; 512],
            ..Default::default()
        };
        p.teams[64] = Some(false);
        p.seed(&bytes);
        let mut sample = Sample {
            point,
            yaw: 0.,
            pitch: 0.,
            trigger: false,
            jet: false,
            gear: Gear::default(),
            identity: Some(159),
            scoped_dead: false,
            death: None,
        };
        let prefix = |id: u32| (2 * id + 1) << 4;
        let mut first = sample;
        p.ghosts
            .resolve(0, &[prefix(39)], std::slice::from_mut(&mut first));
        p.link(0, vec![first]);
        let mut second = sample;
        second.identity = Some(158);
        p.ghosts
            .resolve(2, &[prefix(39)], std::slice::from_mut(&mut second));
        p.link(2, vec![second]);
        let mut out = [Actor::default(); 12];
        assert_eq!(p.sample(1., [0.; 7], &mut out), 1);
        assert_eq!(out[0].relation, 1);

        sample.point = [100.; 3];
        p.ghosts
            .resolve(3, &[prefix(39)], std::slice::from_mut(&mut sample));
        p.link(3, vec![sample]);
        p.link(4, vec![sample]);
        assert_eq!(p.sample(3., [0.; 7], &mut out), 1);
        assert_eq!(out[0].relation, 0);
        assert_eq!(
            pack_image(Protocol::Compact, WeaponTable::Late, 1059),
            Some(Pack::Inventory)
        );
        assert_eq!(
            pack_image(Protocol::Timestamped, WeaponTable::Early, 1041),
            Some(Pack::Inventory)
        );
    }

    #[test]
    fn recorded_head_pitch_aims_down_at_equipment() {
        // The six-bit pitch follows two state bits, the relative point
        // and the velocity payload in remote_move.
        let mut packet = remote(1000, 0, true);
        let start = 16;
        Writer {
            bytes: &mut packet,
            pos: start + 2 + 2 + 48 + 1 + 34,
        }
        .put(40, 6);
        let a = read_update(
            Reader {
                bytes: &packet,
                pos: start,
            },
            [0.; 3],
            false,
        )
        .unwrap();
        assert!(a.pitch < 0.);
    }

    #[test]
    fn remote_repair_trigger_shows_tool_without_a_disc_report() {
        let mut p = Players::default();
        let mut a = Sample {
            point: [2., 3., 4.],
            pitch: 0.,
            yaw: 0.,
            trigger: false,
            jet: false,
            gear: Gear {
                weapon: Some(Mount::Gun(Weapon::Disc)),
                target: Some(45),
                class: Some(0),
                ..Default::default()
            },
            identity: Some(66),
            scoped_dead: false,
            death: None,
        };
        p.link(0, vec![a]);
        a.gear = Gear {
            weapon: Some(Mount::Repair),
            ..Default::default()
        };
        a.trigger = true;
        p.link(1, vec![a]);
        a.gear = Gear::default();
        p.link(2, vec![a]);
        let mut out = [Actor::default(); 12];
        assert_eq!(p.sample(1.5, [0.; 7], &mut out), 1);
        assert_eq!(out[0].slot, 4);
        assert_eq!(out[0].motion[5], 0.);
        assert!(p.shots.is_empty());
        assert_eq!(p.sample(0., [0.; 7], &mut out), 1);
        assert_eq!(out[0].slot, 0);
    }

    #[test]
    fn repair_gun_is_a_slot_zero_mount_in_each_table() {
        for (protocol, table, id) in [
            (Protocol::Timestamped, WeaponTable::Early, 701),
            (Protocol::Compact, WeaponTable::Early, 705),
            (Protocol::Compact, WeaponTable::Late, 708),
        ] {
            let packet = |tail| {
                let mut bytes = [0; 12];
                let mut b = Writer {
                    bytes: &mut bytes,
                    pos: 4,
                };
                b.put(1, 1);
                b.put(23, 7);
                b.put(0x388, 10);
                b.put(id, 11);
                b.put(0, 9);
                b.put(tail, 18);
                bytes
            };
            let mut p = Players {
                protocol,
                weapons: table,
                control: Some(23),
                ..Default::default()
            };
            p.observe(&packet(0x3000), 0, 1, [0.; 3]);
            assert_eq!(p.mounts, [(1, Mount::Repair)]);
            assert_eq!(
                mounted(table, &packet(0x6000), 12, None),
                Some(Mount::Repair)
            );
            assert_eq!(mounted(table, &packet(0x3000), 12, Some(24)), None);
            assert_eq!(pack_image(protocol, table, id - 2), Some(Pack::Repair));
        }
    }

    #[test]
    fn compact_recording_can_use_early_weapon_images() {
        let packet = |id, tail| {
            let mut bytes = [0u8; 10];
            let mut w = Writer {
                bytes: &mut bytes,
                pos: 4,
            };
            w.put(1, 1);
            w.put(23, 7);
            w.put(0x388, 10);
            w.put(id, 11);
            w.put(0, 9);
            w.put(tail, 18);
            bytes
        };
        let mortar = packet(465, 0x3000);
        let missile = packet(504, 0x6000);
        let stream = [mortar, missile, mortar, missile].concat();
        let weapons = WeaponTable::detect(Protocol::Compact, &stream);
        assert_eq!(weapons, WeaponTable::Early);
        let mut players = Players {
            weapons,
            control: Some(23),
            ..Default::default()
        };
        players.observe(&mortar, 0, 10, [0.; 3]);
        assert_eq!(players.mounts, [(10, Mount::Gun(Weapon::Mortar))]);
        assert_eq!(
            mounted(weapons, &missile, 12, None),
            Some(Mount::Gun(Weapon::Missile))
        );
        assert_eq!(
            WeaponTable::detect(Protocol::Compact, &stream[..30]),
            WeaponTable::Late
        );
        let invalid = [mortar, packet(504, 1), mortar, packet(504, 1)].concat();
        assert_eq!(
            WeaponTable::detect(Protocol::Compact, &invalid),
            WeaponTable::Late
        );
        let other = [packet(466, 0x3000), packet(526, 0x6000)]
            .concat()
            .repeat(2);
        assert_eq!(
            WeaponTable::detect(Protocol::Timestamped, &other),
            WeaponTable::Late
        );
        assert_eq!(
            WeaponTable::detect(Protocol::Compact, &[stream, other].concat()),
            WeaponTable::Late
        );
    }

    #[test]
    fn weapon_indices_follow_the_selected_table() {
        for (old, weapon) in [
            (465, Mount::Gun(Weapon::Mortar)),
            (504, Mount::Gun(Weapon::Missile)),
            (525, Mount::Gun(Weapon::Lance)),
        ] {
            assert_eq!(image(WeaponTable::Early, old), Some(weapon));
            assert_eq!(image(WeaponTable::Late, old + 1), Some(weapon));
            assert_eq!(image(WeaponTable::Late, old), None);
        }
    }

    #[test]
    fn combined_weapon_and_pack_use_the_same_actor_header() {
        for local in [true, false] {
            let mut bytes = [0; 48];
            let mut w = Writer {
                bytes: &mut bytes,
                pos: 5,
            };
            w.put(1, 1);
            w.put(23, 7);
            let start = w.pos;
            w.put(0x388, 10);
            w.put(465, 11);
            w.put(0, 9);
            w.put(6, 3);
            w.put(696, 11);
            w.put(0, 9);
            if local {
                w.put(0xc00, 12);
            } else {
                w.put(0x1800, 16);
                let movement = remote(1000, 15, false);
                let mut r = Reader {
                    bytes: &movement,
                    pos: 16,
                };
                while let Some(bit) = r.get(1) {
                    w.put(bit, 1);
                }
            }
            let mut p = Players {
                protocol: Protocol::Compact,
                weapons: WeaponTable::Early,
                control: Some(23),
                ..Default::default()
            };
            assert!(combined_mount(p.weapons, &bytes[..9], start, Some(23)).is_none());
            assert!(combined_mount(p.weapons, &bytes, start, Some(24)).is_none());
            p.observe(&bytes, 0, 20, [0.; 3]);
            if local {
                assert_eq!(p.mounts, [(20, Mount::Gun(Weapon::Mortar))]);
                assert_eq!(p.gear_changes, [(20, None, Some(Pack::Energy))]);
            } else {
                assert!(p.mounts.is_empty() && p.gear_changes.is_empty());
                let actor = p.active[0].last;
                assert_eq!(actor.identity, Some(47));
                assert_eq!(actor.gear.weapon, Some(Mount::Gun(Weapon::Mortar)));
                assert_eq!(actor.gear.pack, Some(Pack::Energy));
            }
        }
    }

    #[test]
    fn repeated_mounts_survive_new_lives_but_observer_data_cannot_cross_control_changes() {
        let mut frames = [[1.; 7]; 12];
        frames[3][6] = 0.;
        frames[6][0] = 50.;
        frames[8][6] = 0.;
        let mut p = Players {
            mounts: vec![
                (0, Mount::Gun(Weapon::Mortar)),
                (1, Mount::Gun(Weapon::Mortar)),
                (3, Mount::Gun(Weapon::Mortar)),
                (5, Mount::Gun(Weapon::Mortar)),
                (6, Mount::Gun(Weapon::Mortar)),
                (8, Mount::Gun(Weapon::Chain)),
                (10, Mount::Gun(Weapon::Mortar)),
            ],
            gear_changes: vec![(5, None, None), (9, None, None)],
            ..Default::default()
        };
        p.finish_mounts(&frames);
        assert_eq!(
            p.mounts,
            [0, 4, 5, 6, 10].map(|tick| (tick, Mount::Gun(Weapon::Mortar)))
        );
    }

    #[test]
    fn changing_prefix_cannot_leave_a_second_friendly_marker() {
        let mut p = Players {
            teams: vec![None; 80],
            ..Default::default()
        };
        p.teams[64] = Some(true);
        let movement = |hint, x| Sample {
            point: [x, 0., 0.],
            identity: Some(hint),
            gear: Gear::default(),
            yaw: 0.,
            jet: false,
            pitch: 0.,
            trigger: false,
            death: None,
            scoped_dead: false,
        };
        let spawn = |hint, x| Sample {
            gear: Gear {
                target: Some(64),
                class: Some(1),
                ..Default::default()
            },
            ..movement(hint, x)
        };
        p.link(0, vec![spawn(159, 0.)]);
        p.link(2, vec![movement(158, 6.)]);
        p.link(4, vec![movement(159, 0.), movement(158, 12.)]);
        p.link(6, vec![movement(159, 0.), movement(158, 18.)]);
        let mut out = [Actor::default(); 12];
        assert_eq!(p.sample(4., [0.; 7], &mut out), 2);
        assert_eq!([out[0].relation, out[1].relation], [0, 2]);
        // A new scope can reuse the roster ID far away. An old body
        // arriving afterwards must not erase the new life.
        p.link(7, vec![spawn(27, 200.)]);
        p.link(
            8,
            vec![
                Sample {
                    scoped_dead: true,
                    death: Some((8, 15)),
                    ..spawn(158, 18.)
                },
                movement(27, 201.),
            ],
        );
        assert_eq!(p.sample(7., [0.; 7], &mut out), 1);
        assert_eq!(out[0].relation, 2);
    }

    #[test]
    fn nearby_targets_keep_their_gear_and_distant_reuse_starts_empty() {
        let mut p = Players::default();
        let sample = |id, x| Sample {
            identity: Some(id),
            point: [x, 0., 0.],
            yaw: 0.,
            pitch: 0.,
            trigger: false,
            jet: false,
            gear: Gear::default(),
            death: None,
            scoped_dead: false,
        };
        let actor = |id, x, target, weapon| Sample {
            gear: Gear {
                target: Some(target),
                weapon: Some(Mount::Gun(weapon)),
                class: Some(1),
                pack: Some(Pack::Energy),
            },
            ..sample(id, x)
        };
        p.link(
            0,
            vec![
                actor(20, 0., 7, Weapon::Mortar),
                actor(21, 1., 8, Weapon::Disc),
            ],
        );
        p.link(1, vec![sample(21, 0.), sample(20, 1.)]);
        assert_eq!(p.segments[0].from.gear.target, Some(8));
        assert_eq!(p.segments[1].from.gear.target, Some(7));
        p.link(2, vec![sample(20, 200.)]);
        let reused = p.active.iter().find(|t| t.tick == 2).unwrap().last.gear;
        assert!(
            reused.target.is_none()
                && reused.class.is_none()
                && reused.pack.is_none()
                && reused.weapon.is_none()
        );
    }

    #[test]
    fn slot_zero_mount_is_scoped_to_the_control_ghost() {
        let mut bytes = [0u8; 12];
        let mut w = Writer {
            bytes: &mut bytes,
            pos: 5,
        };
        w.put(1, 1);
        w.put(23, 7);
        let start = w.pos;
        w.put(0x388, 10);
        w.put(411, 11);
        w.put(0, 9);
        w.put(0x3000, 14);
        assert_eq!(
            mounted(WeaponTable::Late, &bytes, start, Some(23)),
            Some(Mount::Gun(Weapon::Rifle))
        );
        assert_eq!(mounted(WeaponTable::Late, &bytes, start, Some(24)), None);
        assert_eq!(mounted(WeaponTable::Late, &bytes, start, None), None);
        assert_eq!(
            mounted(WeaponTable::Late, &bytes[..6], start, Some(23)),
            None
        );
        let mut p = Players {
            control: Some(23),
            ..Default::default()
        };
        p.observe(&bytes, 0, 5, [0.; 3]);
        p.observe(&bytes, 0, 6, [0.; 3]);
        p.finish_mounts(&[[1.; 7]; 7]);
        assert_eq!(p.mounts, [(5, Mount::Gun(Weapon::Rifle))]);
        assert_eq!(image(WeaponTable::Late, 2047), None);
    }

    #[test]
    fn observer_handoff_preserves_only_the_departing_players_armour() {
        fn disabled(ghost: u32) -> [u8; 40] {
            let mut bytes = [0; 40];
            let mut b = Writer {
                bytes: &mut bytes,
                pos: 3,
            };
            b.put(1, 1);
            b.put(ghost, 8);
            b.put(0x7fbfcff8, 31);
            b.put(12, 11);
            b.put(0, 20);
            b.put(0x423, 11);
            b.put(23, 8);
            b.put(0xc154, 19);
            let mut m = Reader {
                bytes: &remote(1000, 0, false),
                pos: 16,
            };
            for _ in 0..180 {
                b.put(m.get(1).unwrap(), 1);
            }
            bytes
        }
        for (class, delay) in [(1, 0), (2, 4), (2, HANDOFF_GAP)] {
            let mut p = Players::default();
            p.change_control(0, 130, [0.; 3]);
            p.gear_changes.push((2, Some(class), Some(Pack::Energy)));
            p.gear_changes.push((5, None, Some(Pack::Repair)));
            p.change_control(10, 0, [10., -1., 1.]);
            p.change_control(10, 0, [12., 0., 1.]);
            p.observe(&disabled(135), 0, 10, [2., 0., 0.]);
            assert_eq!(p.active[0].last.gear.class, None);
            p.observe(&disabled(130), 0, 10 + delay, [0.; 3]);
            let body = p.active.last().unwrap().last;
            assert_eq!(body.gear.class, Some(class));
            assert!(body.gear.pack.is_none());
            p.link(
                11 + delay,
                vec![Sample {
                    gear: Gear::default(),
                    death: None,
                    ..body
                }],
            );
            let mut out = [Actor::default(); 12];
            assert_eq!(p.sample((10 + delay) as f32, [0.; 7], &mut out), 1);
            assert_eq!(out[0].armour, class as u32);
            p.change_control(20, 130, [0.; 3]);
            p.change_control(25, 0, [10., -1., 1.]);
            assert!(p.departing.is_none());
        }
        for (tick, x) in [(10, 100.), (11 + HANDOFF_GAP, 0.)] {
            let mut p = Players::default();
            p.change_control(0, 130, [0.; 3]);
            p.gear_changes.push((2, Some(2), Some(Pack::Energy)));
            p.change_control(10, 0, [10., -1., 1.]);
            p.observe(&disabled(130), 0, tick, [x, 0., 0.]);
            assert_eq!(p.active[0].last.gear.class, None);
        }
    }

    #[test]
    fn remote_image_and_disabled_action_require_separate_fields() {
        let mut bytes = [0u8; 40];
        let mut b = Writer {
            bytes: &mut bytes,
            pos: 3,
        };
        b.put(0x388, 10);
        b.put(321, 11);
        b.put(0, 9);
        b.put(0x6000, 18);
        assert_eq!(
            mounted(WeaponTable::Late, &bytes, 3, None),
            Some(Mount::Gun(Weapon::Chain))
        );
        assert_eq!(mounted(WeaponTable::Late, &bytes, 3, Some(23)), None);
        let mut b = Writer {
            bytes: &mut bytes,
            pos: 0,
        };
        // Observed full damage and disabled state followed by action 23.
        b.put(0x7fbfcff8, 31);
        b.put(12, 11);
        b.put(0, 20);
        b.put(0x423, 11);
        b.put(23, 8);
        b.put(0xc154, 19);
        let mut m = Reader {
            bytes: &remote(1000, 0, false),
            pos: 16,
        };
        for _ in 0..180 {
            b.put(m.get(1).unwrap(), 1);
        }
        let mut p = Players::default();
        p.observe(&remote(1000, 0, false), 0, 1, [0.; 3]);
        p.observe(&bytes, 0, 2, [0.; 3]);
        p.observe(&remote(1000, 0, false), 0, 3, [0.; 3]);
        assert_eq!(p.deaths(), 1);
        assert_eq!(p.segments.last().unwrap().from.death, Some((2, 23)));
        bytes[1] ^= 8;
        assert_eq!(death(&bytes, 102), None);
        assert_eq!(death(&bytes[..5], 102), None);
    }

    #[test]
    fn death_variants_require_full_damage_and_complete_action() {
        for (groups, extended, width, flags) in [
            (1, false, 4, 8),
            (2, false, 7, 0x4c),
            (3, false, 7, 0x54),
            (1, true, 4, 8),
            (2, true, 7, 0x4c),
            (3, true, 4, 8),
        ] {
            let mut bytes = [0; 48];
            let start = 13;
            let mut w = Writer {
                bytes: &mut bytes,
                pos: start,
            };
            w.put(0xff8, 13);
            w.put(0x14500, 18); // off-centre damage
            w.put(12, 11);
            w.pos += groups * 10;
            w.put(0x23, 7);
            if extended {
                w.put(1, 32);
                w.put(0, 32);
            }
            w.put(flags, width);
            w.put(26, 8);
            w.put(0xc154, 19);
            let point = w.pos + 2;
            assert_eq!(death(&bytes, point), Some((start, 26)));
            assert_eq!(death(&bytes[..(point - 3) / 8], point), None);
            bytes[(start + 5) / 8] ^= 1 << ((start + 5) % 8);
            assert_eq!(death(&bytes, point), None);
        }
    }

    #[test]
    fn sparse_body_keeps_action_when_another_player_walks_through() {
        let mut players = Players::default();
        let body = Sample {
            point: [0., 0., 0.],
            yaw: 0.5,
            pitch: 0.,
            trigger: false,
            jet: false,
            gear: Gear::default(),
            identity: Some(107),
            scoped_dead: false,
            death: Some((10, 24)),
        };
        let walker = Sample {
            identity: Some(111),
            death: None,
            ..body
        };
        players.link(10, vec![body]);
        players.link(25, vec![walker]);
        players.link(26, vec![walker]);
        players.link(
            48,
            vec![Sample {
                death: None,
                ..body
            }],
        );
        players.link(
            50,
            vec![Sample {
                death: None,
                ..body
            }],
        );
        assert_eq!(players.deaths(), 1);
        for tick in [10, 25, 39, 40, 47, 48, 49, 12] {
            let mut frames = players.visible(tick).filter(|s| s.from.death.is_some());
            assert_eq!(frames.next().unwrap().from.death, body.death);
            assert!(frames.next().is_none());
        }
        assert_eq!(players.visitors(25).count(), 1);
        assert_eq!(players.visible(50).count(), 0);
        assert_eq!(players.visible(9).count(), 0);
    }

    #[test]
    fn disabled_initial_ghost_enters_in_final_pose() {
        for extended in [false, true] {
            let mut bytes = [0; 64];
            let mut w = Writer {
                bytes: &mut bytes,
                pos: 3,
            };
            w.put(55, 8);
            let start = w.pos;
            w.put(0x132, 9);
            w.put(193, 11);
            w.put(3, 2);
            w.put(42, 9);
            w.put(0x1ff, 10);
            w.put(0x1dfe, 13);
            w.put(0x1f, 8);
            w.put(0x3f63, 14);
            w.put(0x7fb, 16);
            w.put(1, 32);
            w.put(0, 32);
            w.put(8, 4);
            w.put(22, 8);
            if extended {
                w.put(12, 4);
                w.put(7, 5);
                w.put(0x19, 8);
            } else {
                w.put(0x66, 10);
            }
            let movement = remote(230, 35, false);
            let mut r = Reader {
                bytes: &movement,
                pos: 16,
            };
            while let Some(bit) = r.get(1) {
                w.put(bit, 1);
            }
            let mut players = Players::default();
            players.observe(&bytes, 0, 80, [0.; 3]);
            let body = players.active[0].last;
            assert_eq!(body.gear.class, Some(1));
            assert_eq!(body.gear.target, Some(42));
            assert_eq!(body.identity, Some(55));
            assert_eq!(body.death, Some((80, 22)));
            let next = Sample {
                scoped_dead: false,
                death: None,
                gear: Gear::default(),
                ..body
            };
            players.link(83, vec![next]);
            players.link(85, vec![next]);
            assert!(players.visible(84).next().unwrap().from.scoped_dead);
            assert_eq!(players.visitors(84).count(), 0);
            assert!(initial_body(&bytes[..25], start, 80, [0.; 3]).is_none());
            let bit = start + 33;
            bytes[bit / 8] ^= 1 << (bit % 8);
            assert!(initial_body(&bytes, start, 80, [0.; 3]).is_none());
        }
    }

    #[test]
    fn riverdance_fall_stays_one_body_across_header_width_changes() {
        let mut p = Players::default();
        for (tick, hint, x, y, z) in [
            (8297, 55, -314.88, 408.32, 132.87),
            (8302, 55, -317.53, 408.60, 133.16),
            (8303, 55, -318.58, 408.70, 133.14),
            (8306, 111, -319.63, 408.80, 133.05),
            (8354, 111, -345.28, 409.58, 106.26),
            (8360, 55, -347.87, 409.58, 100.90),
            (8396, 111, -368.73, 397.13, 76.54),
            (8419, 111, -370.20, 395.06, 76.56),
            (8423, 55, -370.20, 395.07, 76.56),
            (8424, 111, -370.21, 395.06, 76.56),
        ] {
            p.link(
                tick,
                vec![Sample {
                    point: [x, y, z],
                    identity: Some(hint),
                    yaw: 3.3147514,
                    scoped_dead: false,
                    death: (tick == 8297).then_some((8297, 26)),
                    pitch: 0.,
                    trigger: false,
                    jet: false,
                    gear: Gear::default(),
                }],
            );
        }
        for tick in [8421, 8423, 8305, 8360, 8422] {
            assert_eq!(p.visible(tick).count(), 1);
            assert_eq!(p.visible(tick).next().unwrap().from.death, Some((8297, 26)));
            assert_eq!(p.visitors(tick).count(), 0);
        }
    }

    #[test]
    fn settled_body_resumes_after_silence_without_drawing_through_it() {
        let plain = Sample {
            point: [0.; 3],
            identity: Some(55),
            yaw: 1.,
            pitch: 0.,
            trigger: false,
            jet: false,
            gear: Gear::default(),
            scoped_dead: false,
            death: None,
        };
        for (tick, next, dead) in [
            (
                70,
                Sample {
                    point: [0.01, 0., 0.],
                    ..plain
                },
                true,
            ),
            (
                70,
                Sample {
                    point: [1., 0., 0.],
                    ..plain
                },
                false,
            ),
            (
                70,
                Sample {
                    identity: Some(111),
                    pitch: 0.,
                    trigger: true,
                    ..plain
                },
                false,
            ),
            (
                70,
                Sample {
                    gear: Gear {
                        class: Some(1),
                        ..Gear::default()
                    },
                    ..plain
                },
                false,
            ),
            (BODY_MEMORY + 2, plain, false),
        ] {
            let mut p = Players::default();
            p.link(
                0,
                vec![Sample {
                    death: Some((0, 22)),
                    ..plain
                }],
            );
            p.link(1, vec![plain]);
            p.link(tick, vec![next]);
            p.link(
                tick + 1,
                vec![Sample {
                    pitch: 0.,
                    trigger: false,
                    jet: false,
                    gear: Gear::default(),
                    ..next
                }],
            );
            assert_eq!(p.visible(35).count(), 0);
            assert_eq!(p.visible(tick).count(), 1);
            assert_eq!(
                p.visible(tick).next().unwrap().from.death,
                dead.then_some((0, 22))
            );
            assert_eq!(p.deaths(), 1);
        }
    }

    #[test]
    fn body_requires_continuity_and_cannot_cross_a_respawn() {
        let body = Sample {
            point: [0.; 3],
            yaw: 0.,
            pitch: 0.,
            trigger: false,
            jet: false,
            gear: Gear::default(),
            identity: Some(7),
            scoped_dead: false,
            death: Some((0, 23)),
        };
        let plain = Sample {
            death: None,
            ..body
        };
        for (tick, next) in [
            (BODY_GAP + 1, plain),
            (
                10,
                Sample {
                    identity: Some(9),
                    ..plain
                },
            ),
            (10, Sample { yaw: 1., ..plain }),
            (
                10,
                Sample {
                    identity: Some(15),
                    yaw: 1.,
                    ..plain
                },
            ),
            (
                10,
                Sample {
                    identity: Some(15),
                    point: [30., 0., 0.],
                    ..plain
                },
            ),
            (
                10,
                Sample {
                    point: [500., 0., 0.],
                    ..plain
                },
            ),
            (
                10,
                Sample {
                    pitch: 0.,
                    trigger: true,
                    ..plain
                },
            ),
            (
                10,
                Sample {
                    gear: Gear {
                        weapon: Some(Mount::Gun(Weapon::Chain)),
                        ..Gear::default()
                    },
                    ..plain
                },
            ),
            (
                10,
                Sample {
                    gear: Gear {
                        class: Some(1),
                        target: Some(43),
                        ..Gear::default()
                    },
                    ..plain
                },
            ),
        ] {
            let mut p = Players::default();
            p.link(0, vec![body]);
            p.link(tick, vec![next]);
            p.link(
                tick + 1,
                vec![Sample {
                    gear: Gear::default(),
                    pitch: 0.,
                    trigger: false,
                    jet: false,
                    ..next
                }],
            );
            assert_eq!(p.deaths(), 0);
            assert_eq!(p.visitors(tick).count(), 1);
        }
    }

    #[test]
    fn carrier_survives_reordering_and_drops_on_the_recorded_tick() {
        use super::super::{radio::Flags, FlagState::*};
        let mut p = Players::default();
        for tick in 0..=5 {
            let mut samples = vec![];
            for x in [1000, 2000] {
                let packet = remote(x + tick * 20, 0, false);
                samples.push(
                    read_update(
                        Reader {
                            bytes: &packet,
                            pos: 16,
                        },
                        [0.; 3],
                        false,
                    )
                    .unwrap(),
                );
            }
            p.link(tick as usize, samples);
        }
        for segment in &mut p.segments {
            segment.from.gear.target = Some(47);
        }
        let flags = Flags([
            vec![(1, Carried(47)), (3, Away), (4, Home)],
            vec![(2, Carried(47)), (4, Home)],
        ]);
        p.mark_flags(&flags, 6, [[0.; 3]; 2]);
        let mut actors = [Actor::default(); 12];
        for (t, expected) in [(4, 0), (3, 2), (2, 3), (1, 1), (0, 0), (2, 3)] {
            let mut eye = [0.; 7];
            if t % 2 == 0 {
                eye[0] = 20.;
            }
            assert_eq!(p.sample(t as f32, eye, &mut actors), 2);
            for a in &actors[..2] {
                assert_eq!(a.flags, if a.motion[0] < 15. { expected } else { 0 });
            }
        }
    }

    #[test]
    fn remote_jet_uses_trigger_time_and_rewinds() {
        let mut players = Players::default();
        for tick in 1..=5 {
            let packet = remote_move(1000 + tick * 20, 0, false, tick < 4);
            players.observe(&packet, 5, tick as usize, [0.; 3]);
        }
        let mut out = [Actor::default(); 12];
        for (tick, expected) in [(3.5, 0.080), (4., -1.), (1.5, 0.016)] {
            assert_eq!(players.sample(tick, [0.; 7], &mut out), 1);
            assert!((out[0].jet_seconds - expected).abs() < 0.0001);
            assert!((out[0].velocity[0] - 6.25).abs() < 0.001);
        }
    }

    #[test]
    fn flag_skin_preserves_initial_carrier_identity() {
        for (protocol, bits, image) in [
            (Protocol::Timestamped, 16, 962),
            (Protocol::Compact, 11, 977),
        ] {
            let mut bytes = [0; 48];
            let mut w = Writer {
                bytes: &mut bytes,
                pos: 5,
            };
            w.put(0x132, 9);
            w.put(187, 11);
            w.put(3, 2);
            w.put(45, 9);
            w.pos += 23;
            w.put(0x9f, 8);
            w.put(3, 2);
            w.put(350, 11);
            w.pos += 11;
            w.put(3, 2);
            w.put(692, 11);
            w.pos += 9;
            w.put(6, 3);
            w.put(image, 11);
            w.put(1, 1);
            w.put(2, bits);
            w.pos += 9;
            w.put(0x1ac0 >> 2, 12);
            let point = 5 + 221 + 22 + bits;
            let (gear, start) = initial(protocol, WeaponTable::Early, &bytes, point).unwrap();
            assert_eq!(start, 5);
            assert_eq!(gear.target, Some(45));
            assert_eq!(gear.weapon, Some(Mount::Gun(Weapon::Disc)));
            assert!(initial(protocol, WeaponTable::Early, &bytes, point - 1).is_none());
        }
    }

    #[test]
    fn unaligned_relative_updates_require_continuity_and_rewind() {
        let mut players = Players::default();
        let origin = [-30., 50., 100.];
        let mut out = [Actor::default(); 12];
        let sample = remote(1000, 126, false);
        players.observe(&sample, 5, 1, origin);
        assert_eq!(players.count(), 0);
        players.observe(&remote(1200, 1, true), 5, 3, origin);
        players.observe(&remote(1400, 2, true), 5, 5, origin);
        assert_eq!(players.count(), 2);
        assert_eq!(players.sample(3., [0.; 7], &mut out), 1);
        assert_eq!(out[0].motion[5], 1.);
        assert_eq!(players.sample(2., [0.; 7], &mut out), 1);
        assert_eq!(out[0].motion[..3], [-19., 49., 100.25]);
        assert!(out[0].motion[3].cos() > 0.999);
        assert_eq!(out[0].motion[5], 0.);
        assert_eq!(players.sample(6., [0.; 7], &mut out), 0);
    }

    #[test]
    fn smooth_stop_is_bounded_and_seek_independent() {
        let mut p = Players::default();
        for (tick, x, yaw) in [(0, 1000, 124), (2, 1400, 1), (5, 1400, 1)] {
            p.observe(&remote(x, yaw, false), 5, tick, [0.; 3]);
        }
        let mut out = [Actor::default(); 12];
        let mut at = |time| {
            assert_eq!(p.sample(time, [0.; 7], &mut out), 1);
            out[0].motion
        };
        let key = at(2.);
        assert!((13.65..14.).contains(&key[0]));
        assert!(key[3].cos() > 0.99);
        let left = at(1.99);
        let right = at(2.01);
        assert!(((key[0] - left[0]) - (right[0] - key[0])).abs() < 0.001);
        assert_eq!(at(4.)[0], 14.);
        assert_eq!(at(0.)[0], 10.);
        assert_eq!(key, at(2.));
    }

    #[test]
    fn crossing_tracks_keep_their_direction_when_packet_order_changes() {
        let mut p = Players::default();
        for (tick, positions) in [[10., 16.], [12., 14.], [12., 14.]].into_iter().enumerate() {
            p.link(
                tick,
                positions
                    .map(|x| Sample {
                        point: [x, 0., 0.],
                        yaw: 0.,
                        pitch: 0.,
                        trigger: false,
                        jet: false,
                        gear: Gear::default(),
                        identity: None,
                        scoped_dead: false,
                        death: None,
                    })
                    .to_vec(),
            );
        }
        assert_eq!(p.segments[2].from.point[0], 14.);
        assert_eq!(p.segments[3].from.point[0], 12.);
        assert_eq!(p.segments[3].pose(1.5).0[0], 13.);
    }

    #[test]
    fn skip_truncation_wrong_offset_distant_jumps_and_gaps() {
        let mut players = Players::default();
        let x = remote(1000, 0, false);
        players.observe(&x[..12], 0, 1, [0.; 3]);
        players.observe(&x, 6, 2, [0.; 3]);
        players.observe(&x, 0, 3, [0.; 3]);
        players.observe(&x, 0, 4, [200.; 3]);
        players.observe(&x, 0, 40, [200.; 3]);
        assert_eq!(players.count(), 0);
    }

    #[test]
    fn unaligned_initial_gear_and_replacement_are_protocol_specific() {
        let mut bytes = [0; 64];
        let mut b = Writer {
            bytes: &mut bytes,
            pos: 13,
        };
        b.put(0x132, 9);
        b.put(200, 11);
        b.put(3, 2);
        b.put(89, 9);
        b.pos += 23;
        b.put(0x9f, 8);
        b.put(3, 2);
        b.put(465, 11);
        b.pos += 11;
        b.put(3, 2);
        b.put(692, 11);
        b.pos += 9;
        b.put(0x1ac0, 14);
        let point = 13 + 62 + 159;
        let (gear, header) =
            initial(Protocol::Timestamped, WeaponTable::Early, &bytes, point).unwrap();
        assert_eq!(header, 13);
        assert_eq!(gear.target, Some(89));
        assert_eq!(gear.class, Some(2));
        assert_eq!(gear.weapon, Some(Mount::Gun(Weapon::Mortar)));
        assert_eq!(gear.pack, Some(Pack::Energy));
        assert_eq!(
            pack_image(Protocol::Compact, WeaponTable::Late, 699),
            Some(Pack::Energy)
        );
        assert_eq!(
            pack_image(Protocol::Timestamped, WeaponTable::Early, 699),
            Some(Pack::Repair)
        );
        assert!(initial(Protocol::Compact, WeaponTable::Late, &bytes[..10], point).is_none());
        assert!(initial(Protocol::Compact, WeaponTable::Late, &bytes, point + 1).is_none());
        assert_eq!(armour(189), Some(1));
        assert_eq!(armour(188), None);
    }

    #[test]
    fn station_change_requires_control_id_and_complete_tail() {
        let mut bytes = [0; 16];
        let mut b = Writer {
            bytes: &mut bytes,
            pos: 3,
        };
        // Katabatic control 93, GameBase change and pack image.
        for bit in "11011101010001001100001110011000011111111011111111001001100101101010001000000000001111010".bytes(){
            b.put((bit-b'0') as u32,1);
        }
        assert_eq!(
            control_gear(Protocol::Timestamped, WeaponTable::Early, &bytes, 11, 93),
            Some((Some(2), Pack::Energy))
        );
        assert_eq!(
            control_gear(Protocol::Timestamped, WeaponTable::Early, &bytes, 11, 92),
            None
        );
        assert_eq!(
            control_gear(
                Protocol::Timestamped,
                WeaponTable::Early,
                &bytes[..9],
                11,
                93
            ),
            None
        );
    }

    #[test]
    fn distant_shooter_survives_render_culling_and_loss_of_contact() {
        let mut p = Players::default();
        p.reports[0] = Some(StateSound {
            path: String::new(),
            looping: false,
            volume: 1.,
            near: 20.,
            far: 100.,
            event: 1,
            weapon: Weapon::Disc,
        });
        for tick in 0..3 {
            let samples = (0..13)
                .map(|i| Sample {
                    point: [0., if i == 12 { 200. } else { 5. + i as f32 }, 0.],
                    gear: Gear::default(),
                    yaw: 0.,
                    identity: Some(i),
                    scoped_dead: false,
                    death: None,
                    jet: false,
                    pitch: 0.,
                    trigger: i == 12 && tick == 1,
                })
                .collect();
            p.link(tick, samples);
        }
        let mut visible = [Actor::default(); 12];
        assert_eq!(p.sample(1., [0.; 7], &mut visible), 12);
        assert!(visible.iter().all(|a| a.motion[1] < 20.));
        let shot = p.shot_mix(1, [0.; 3], 0.)[0];
        assert!(shot.gain > 0. && shot.gain < 0.1);
        assert_eq!(p.shot_mix(2, [0.; 3], 0.)[0].event, shot.event);
        assert_eq!(p.shot_mix(4, [0.; 3], 0.)[0].event, 0);
    }

    #[test]
    fn remote_stride_cue_does_not_repeat_or_follow_fast_flight() {
        let mut p = Players::default();
        for tick in 0..=14 {
            p.observe(
                &remote(1000 + tick * 25, 0, false),
                5,
                tick as usize,
                [0.; 3],
            );
        }
        assert_eq!((0..14).flat_map(|t| p.steps(t, 10.)).count(), 1);
        assert_eq!((0..14).flat_map(|t| p.steps(t, 5.)).count(), 0);
    }

    #[test]
    fn remote_report_follows_camera_and_falls_off_with_distance() {
        let mut p = Players::default();
        p.reports[0] = Some(StateSound {
            path: String::new(),
            looping: false,
            volume: 1.,
            near: 5.,
            far: 25.,
            event: 1,
            weapon: Weapon::Disc,
        });
        for tick in 0..4 {
            p.observe(&remote(1000, 0, tick > 0), 5, tick, [0.; 3]);
        }
        let hear = |x, yaw, t: f32| {
            let r = p.shot_mix(t as usize, [x, 0., 0.], yaw)[0];
            (r.event, r.gain, r.pan)
        };
        let (edge, gain, pan) = hear(0., 0., 1.);
        assert!(edge > 0 && gain > 0. && pan > 0.9);
        assert!(hear(0., PI, 1.).2 < -0.9);
        assert!(hear(-10., 0., 1.).1 < gain);
        let distant = hear(-20., 0., 1.).1;
        assert!(distant > 0. && distant < hear(-10., 0., 1.).1);
        assert_eq!(hear(-100., 0., 1.).1, 0.);
        assert_eq!(hear(0., 0., 4.).0, 0);
        assert_eq!(hear(0., 0., 0.).0, 0);
        assert_eq!(hear(0., 0., 1.), (edge, gain, pan));
    }
}
