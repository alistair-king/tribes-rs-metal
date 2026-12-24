//! Initial updates for field stations, beacons, deployed turrets and their
//! projectiles. Object transforms are independent of player interpolation.
use super::{Protocol, Reader, MOVE_MS};
use crate::collision::V;

pub(crate) struct FieldFrame {
    pub start: usize,
    pub point: [f32; 3],
    pub axis: [f32; 2],
    pub sweep: Option<usize>,
    pub sound: Option<usize>,
}

struct Visit {
    start: usize,
    end: usize,
    sweep: Option<usize>,
    sound: bool,
}

pub(super) fn datablock(protocol: Protocol) -> u32 {
    match protocol {
        Protocol::Timestamped => 1040,
        Protocol::Compact => 1058,
    }
}

struct Station {
    start: usize,
    end: usize,
    point: [f32; 3],
    axis: [f32; 2],
    visits: Vec<Visit>,
}

struct Visitor {
    pos: V,
    vel: V,
    armour: usize,
    radius: f32,
}

impl Station {
    fn service(
        &mut self,
        pad: &mut crate::station::Stations,
        visitor: Visitor,
        combat: &mut crate::combat::Combat,
        tick: usize,
        dt: f32,
    ) {
        // Bridge short holes in the same way as the motion tracker.
        // Longer breaks are new visits, with a fresh script session.
        if self
            .visits
            .last()
            .is_none_or(|v| tick.saturating_sub(v.end) > super::players::GAP)
        {
            pad.clear();
        }
        let Visitor {
            pos,
            vel,
            armour,
            radius,
        } = visitor;
        combat.player_profile = armour;
        let entering = !pad.occupied();
        pad.visit.activated = false;
        pad.service_with_radius(pos, vel, combat, dt, None, radius);
        if !pad.occupied() {
            return;
        }
        if entering {
            self.visits.push(Visit {
                start: tick,
                end: tick + 1,
                sweep: None,
                sound: pad.visit.activated,
            });
        }
        let v = self.visits.last_mut().unwrap();
        v.end = tick + 1;
        if pad.field_playback(0).is_some() {
            v.sweep.get_or_insert(tick);
        }
    }
}

// A BeaconObject uses a sensor group instead of an individually allocated
// target ID. Many distinct objects share the same group.
pub(super) struct Beacon {
    end: usize,
    pub start: usize,
    pub point: [f32; 3],
    pub normal: [f32; 3],
    pub group: usize,
    pub marker: bool,
}
impl Beacon {
    fn decode(protocol: Protocol, header: u32, mut b: Reader<'_>, start: usize) -> Option<Self> {
        let data = match protocol {
            Protocol::Timestamped => 976,
            Protocol::Compact => 991,
        };
        if (header >> 9) & 2047 != data {
            return None;
        }
        let group = b.get(9)? as usize;
        let base = b.pos;
        if group >= 32 || b.get(22)? & !0x7fc != 0x37f803 {
            return None;
        }
        b.pos = base + 141 - 64;
        if b.get(32)? != 0 || b.get(32)? != 0x80000000 {
            return None;
        }
        let mut point = [0.; 3];
        for v in &mut point {
            *v = f32::from_bits(b.get(32)?);
            if !v.is_finite() || v.abs() >= 32768. {
                return None;
            }
        }
        // Beacon::onUse aligns the local Z axis to the surface. Its
        // rotation axis is horizontal, including for ceiling placements.
        let x = f32::from_bits(b.get(32)?);
        let y = f32::from_bits(b.get(32)?);
        let z = f32::from_bits(b.get(32)?);
        let sign = b.get(1)?;
        let ww = 1. - x * x - y * y;
        if z != 0. || !(-1e-5..=1.).contains(&ww) {
            return None;
        }
        let w = ww.max(0.).sqrt() * if sign == 0 { 1. } else { -1. };
        for _ in 0..3 {
            if b.get(32)? != 1f32.to_bits() {
                return None;
            }
        }
        b.get(1)?;
        if b.get(1)? != 1 {
            return None;
        }
        let marker = match b.get(2)? {
            0 => false,
            1 => true,
            _ => return None,
        };
        Some(Self {
            end: usize::MAX,
            start,
            point,
            normal: crate::shape::rotate([x, y, z, w], [0., 0., 1.]),
            group,
            marker,
        })
    }
}

#[derive(Default)]
pub(super) struct Stations {
    pub(super) items: super::flags::Items,
    beacons: Vec<Beacon>,
    turret_base: u32,
    weapons: super::players::WeaponTable,
    turrets: std::collections::BTreeMap<u32, Vec<Turret>>,
    slots: std::collections::BTreeMap<u32, Vec<Station>>,
}

fn transform(bytes: &[u8], pos: usize) -> Option<([f32; 3], [f32; 2])> {
    // The optional animation threads change the length of the ShapeBase
    // update. Require the transform flag, upright quaternion and unit scale.
    for offset in [141, 150, 159, 175] {
        let mut b = Reader {
            bytes,
            pos: pos + offset - 64,
        };
        if b.get(32)? != 0 || b.get(32)? != 0x80000000 {
            continue;
        }
        let mut point = [0.; 3];
        for field in &mut point {
            *field = f32::from_bits(b.get(32)?);
        }
        if !point.iter().all(|v| v.is_finite() && v.abs() < 32768.)
            || b.get(32)? != 0
            || b.get(32)? != 0
        {
            continue;
        }
        let z = f32::from_bits(b.get(32)?);
        let sign = b.get(1)?;
        if !(-1.0..=1.0).contains(&z)
            || b.get(32)? != 1f32.to_bits()
            || b.get(32)? != 1f32.to_bits()
            || b.get(32)? != 1f32.to_bits()
        {
            continue;
        }
        let w = (1. - z * z).sqrt() * if sign == 0 { 1. } else { -1. };
        let [s, c, _] = crate::shape::rotate([0., 0., z, w], [0., 1., 0.]);
        return Some((point, [s, c]));
    }
    None
}
pub(crate) struct Round {
    pub tick: usize,
    pub model: usize,
    pub base: [f32; 3],
    pub rotation: [f32; 4],
    pub start: V,
    pub direction: V,
    pub pose: Vec<[f32; 8]>,
    pub life: f32,
    pub speed: f32,
    pub voice: u32,
}
struct Turret {
    start: usize,
    end: usize,
    model: usize,
    point: [f32; 3],
    rotation: [f32; 4],
}
impl Turret {
    fn decode(bytes: &[u8], pos: usize, start: usize, model: usize) -> Option<Self> {
        // Initial Turret ghosts carry a world transform after the image
        // and optional thread fields. Keep all axes for wall/ceiling mounts.
        for offset in [171, 180, 187, 196] {
            let mut b = Reader {
                bytes,
                pos: pos + offset - 64,
            };
            if b.get(32)? != 0 || b.get(32)? != 0x80000000 {
                continue;
            }
            let mut point = [0.; 3];
            for v in &mut point {
                *v = f32::from_bits(b.get(32)?);
            }
            let mut rotation = [0.; 4];
            for v in &mut rotation[..3] {
                *v = f32::from_bits(b.get(32)?);
            }
            let ww = 1. - rotation.iter().map(|x| x * x).sum::<f32>();
            if !(-1e-5..=1.).contains(&ww) || !point.iter().all(|x| x.abs() < 32768.) {
                continue;
            }
            rotation[3] = ww.max(0.).sqrt() * if b.get(1)? == 0 { 1. } else { -1. };
            if (0..3).all(|_| b.get(32) == Some(1f32.to_bits())) {
                return Some(Self {
                    start,
                    end: usize::MAX,
                    model,
                    point,
                    rotation,
                });
            }
        }
        None
    }
}
impl Stations {
    pub(super) fn set_turret_table(
        &mut self,
        protocol: Protocol,
        weapons: super::players::WeaponTable,
    ) {
        self.weapons = weapons;
        self.turret_base = match (protocol, weapons) {
            (Protocol::Timestamped, _) => 658,
            (Protocol::Compact, super::players::WeaponTable::Early) => 662,
            _ => 665,
        };
    }
    pub(super) fn turrets(
        &self,
        tick: usize,
    ) -> impl Iterator<Item = (usize, usize, [f32; 3], [f32; 4])> + '_ {
        self.turrets.values().filter_map(move |history| {
            let end = history.partition_point(|v| v.start <= tick);
            let t = history[..end].last()?;
            (tick < t.end).then_some((t.start, t.model, t.point, t.rotation))
        })
    }

    // Initial TracerProjectile and LinearFlareProjectile updates. Require a
    // matching base near the muzzle as well as the projectile class and data
    // index, since the bit stream is scanned without a complete ghost table.
    pub(super) fn rounds(
        &self,
        protocol: Protocol,
        bytes: &[u8],
        tick: usize,
        reference: [f32; 3],
        out: &mut Vec<Round>,
    ) {
        use std::f32::consts::PI;
        if self.turrets.is_empty() {
            return;
        }
        for (i, w) in bytes.windows(4).enumerate() {
            let word = u32::from_le_bytes(w.try_into().unwrap());
            for shift in 0..8 {
                let header = word >> shift;
                if header >> 20 & 7 != 5 {
                    continue;
                }
                let indoor = match (header & 511, header >> 9 & 2047) {
                    (348, id) if id + 3 == self.turret_base => false,
                    (292, id) if id == self.turret_base + 11 => true,
                    _ => continue,
                };
                let mut b = Reader {
                    bytes,
                    pos: i * 8 + shift + 24,
                };
                let Some([x, y, z]) = super::players::position(&mut b, reference) else {
                    continue;
                };
                let start = V(x, y, z);
                // Signed normal vector, azimuth has one extra bit. In the
                // two supplied layouts the azimuth sign boundary falls at
                // bit 10 (Riverdance) or 14 (Beggars Run) after the point.
                let bits = if protocol == Protocol::Timestamped {
                    10
                } else {
                    14
                };
                let (Some(az), Some(el)) = (b.get(bits + 1), b.get(bits)) else {
                    continue;
                };
                let signed = |v: u32, n: usize| 2. * v as f32 / ((1_u32 << n) - 1) as f32 - 1.;
                let (sx, cy) = (PI * signed(az, bits + 1)).sin_cos();
                let (sz, r) = (PI * 0.5 * signed(el, bits)).sin_cos();
                let direction = V(sx * r, cy * r, sz);
                let Some((_, model, base, rotation)) = self
                    .turrets(tick)
                    .filter(|(_, m, _, _)| (*m != 0) == indoor)
                    .filter_map(|(_, m, p @ [a, b, c], q)| {
                        let d = (start - V(a, b, c)).length();
                        (d < 2.).then_some((d, m, p, q))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                else {
                    continue;
                };
                if out
                    .iter()
                    .rev()
                    .take_while(|s| s.tick == tick)
                    .any(|s| s.start == start && s.direction == direction)
                {
                    continue;
                }
                out.push(Round {
                    tick,
                    model,
                    base,
                    rotation,
                    start,
                    direction,
                    pose: vec![],
                    life: 0.,
                    speed: 0.,
                    voice: 0,
                });
            }
        }
    }

    pub(super) fn active_beacons(&self, tick: usize) -> impl Iterator<Item = &Beacon> {
        let end = self.beacons.partition_point(|v| v.start <= tick);
        self.beacons[..end]
            .iter()
            .rev()
            .filter(move |v| tick < v.end)
    }

    pub(super) fn packet(&mut self, protocol: Protocol, bytes: &[u8], tick: usize) {
        for (i, window) in bytes.windows(4).enumerate() {
            let word = u32::from_le_bytes(window.try_into().unwrap());
            for shift in 0..8 {
                let header = word >> shift;
                if header & 0x7fc7 == 0x2000 {
                    self.items.update(
                        Reader {
                            bytes,
                            pos: i * 8 + shift + 15,
                        },
                        tick,
                    );
                }
                // ItemData follows its pack image. Loose packs have no target.
                if header & 511 == 288 && header >> 20 & 3 == 1 {
                    let id = header >> 9 & 2047;
                    if id > 0
                        && super::players::pack_image(protocol, self.weapons, id - 1)
                            == Some(crate::settings::Pack::Repair)
                    {
                        self.items.packs.initial(
                            Reader {
                                bytes,
                                pos: i * 8 + shift + 20,
                            },
                            tick,
                        );
                    }
                    continue;
                }
                if !matches!(header & 0x1ff, 260 | 288 | 334 | 352) || header >> 20 & 3 != 3 {
                    continue;
                }
                let mut b = Reader {
                    bytes,
                    pos: i * 8 + shift + 22,
                };
                if header & 0x1ff == 288 {
                    self.items.initial(header, b, tick);
                    continue;
                }
                if header & 0x1ff == 260 {
                    if let Some(new) = Beacon::decode(protocol, header, b, tick) {
                        if let Some(old) = self
                            .beacons
                            .iter_mut()
                            .rev()
                            .find(|v| v.group == new.group && v.point == new.point)
                        {
                            if old.marker == new.marker && old.normal == new.normal {
                                continue;
                            }
                            old.end = tick;
                        }
                        self.beacons.push(new);
                    }
                    continue;
                }
                let Some(id) = b.get(9).filter(|id| *id >= 32) else {
                    continue;
                };
                let pos = b.pos;
                if b.get(22).map(|v| v & !0x7fc) != Some(0x37f803) {
                    continue;
                }
                if header & 511 == 352 {
                    // Outdoor is followed by its barrel resources, then
                    // contiguous floor, wall and ceiling Spider Clamp bases.
                    let model = match ((header >> 9) & 2047).checked_sub(self.turret_base) {
                        Some(0) => Some(0),
                        Some(i @ 8..=10) => Some((i - 7) as usize),
                        _ if self.turrets.contains_key(&id) || self.slots.contains_key(&id) => None,
                        _ => continue,
                    };
                    let Some(new) = Turret::decode(bytes, pos, tick, model.unwrap_or_default())
                    else {
                        continue;
                    };
                    if let Some(old) = self.slots.get_mut(&id).and_then(|v| v.last_mut()) {
                        old.end = old.end.min(tick);
                    }
                    if let Some(old) = self
                        .turrets
                        .get_mut(&id)
                        .and_then(|v| v.last_mut())
                        .filter(|v| v.end == usize::MAX)
                    {
                        if old.point == new.point
                            && Some(old.model) == model
                            && old.rotation == new.rotation
                        {
                            continue;
                        }
                        old.end = tick;
                    }
                    if model.is_some() {
                        self.turrets.entry(id).or_default().push(new);
                    }
                    continue;
                }
                let station = (header >> 9) & 2047 == datablock(protocol);
                if !station && !self.slots.contains_key(&id) && !self.turrets.contains_key(&id) {
                    continue;
                }
                let Some((point, axis)) = transform(bytes, pos) else {
                    continue;
                };
                if let Some(old) = self.turrets.get_mut(&id).and_then(|v| v.last_mut()) {
                    old.end = old.end.min(tick);
                }
                let versions = self.slots.entry(id).or_default();
                if let Some(last) = versions.last_mut().filter(|v| v.end == usize::MAX) {
                    // Leaving scope can resend the same initial update.
                    if station && last.point == point && last.axis == axis {
                        continue;
                    }
                    last.end = tick;
                }
                if station {
                    versions.push(Station {
                        start: tick,
                        visits: Vec::new(),
                        end: usize::MAX,
                        point,
                        axis,
                    });
                }
            }
        }
    }
    // Run field service independently of the viewer and cache only its
    // presentation events. Seeking never advances or resets a live station.
    pub(super) fn visits(
        &mut self,
        frames: &[[f32; 7]],
        players: &super::players::Players,
        settings: &crate::settings::Settings,
    ) {
        let Some(field) = settings.station.as_ref().and_then(|cfg| cfg.field.as_ref()) else {
            return;
        };
        if self.slots.is_empty() {
            return;
        }
        let mut combat = crate::combat::Combat::new(Default::default(), settings.clone());
        combat.clear_targets();
        let dt = MOVE_MS as f32 / 1000.;
        let mut changes = players.gear_changes.iter().peekable();
        let mut class = 0;
        let mut pads = Vec::new();
        let mut pending: Vec<_> = self.slots.values_mut().flatten().collect();
        pending.sort_by_key(|s| s.start);
        let mut pending = pending.into_iter().peekable();
        for (tick, &[x, y, z, _, _, _, body]) in frames.iter().enumerate() {
            while let Some(&&(_, armour, pack)) = changes.peek().filter(|(t, _, _)| *t <= tick) {
                class = armour.unwrap_or(if pack.is_none() { 0 } else { class });
                changes.next();
            }
            while pending
                .peek()
                .is_some_and(|s| s.start <= tick && (tick - s.start) as f32 * dt >= field.opening)
            {
                let station = pending.next().unwrap();
                let [x, y, z] = station.point;
                let [s, c] = station.axis;
                let mut pad = crate::station::Stations::default();
                let mut placed = crate::station::Placed {
                    center: V(x, y, z),
                    forward: V(s, c, 0.),
                    age_ms: 0,
                    // Ownership is absent from this transform. Treat contacts
                    // as eligible in the isolated playback simulation.
                    team: combat.range.team(None),
                    trigger: None,
                };
                placed.advance(field, ((tick - station.start) * MOVE_MS as usize) as u64);
                if placed.trigger.is_some() {
                    pad.placed.push(placed);
                    pads.push((station, pad, None));
                }
            }
            pads.retain(|(s, _, _)| tick < s.end);
            if pads.is_empty() {
                continue;
            }
            let local = (body > 0. && tick > 0).then(|| {
                let prev = frames[tick - 1];
                ([x, y, z], [x - prev[0], y - prev[1], z - prev[2]], class)
            });
            for ([a, b, h], [dx, dy, dz], armour) in local.into_iter().chain(players.visitors(tick))
            {
                let pos = V(a, b, h);
                // Short movement updates do not give a reliable box rotation.
                // Use the horizontal half-diagonal to include corner contacts.
                let size = settings.damage.profiles[armour].size;
                let radius = size.0.hypot(size.1) * 0.5;
                let nearest = pads
                    .iter_mut()
                    .filter(|(_, pad, _)| {
                        pad.placed[0]
                            .trigger
                            .as_ref()
                            .unwrap()
                            .overlaps(pos, radius)
                    })
                    .min_by(|(_, a, _), (_, b, _)| {
                        (a.placed[0].center - pos)
                            .length()
                            .total_cmp(&(b.placed[0].center - pos).length())
                    });
                if let Some((_, _, visitor)) = nearest {
                    visitor.get_or_insert(Visitor {
                        pos,
                        vel: V(dx, dy, dz) * (1. / dt),
                        armour,
                        radius,
                    });
                }
            }
            for (station, pad, visitor) in &mut pads {
                let Some(visitor) = visitor.take() else {
                    continue;
                };
                station.service(pad, visitor, &mut combat, tick, dt);
            }
        }
    }
    pub(super) fn active(&self, tick: usize) -> impl Iterator<Item = FieldFrame> + '_ {
        self.slots.values().filter_map(move |versions| {
            let i = versions
                .partition_point(|s| s.start <= tick)
                .checked_sub(1)?;
            let station = &versions[i];
            if tick >= station.end {
                return None;
            }
            let visits = &station.visits[..station.visits.partition_point(|v| v.start <= tick)];
            // Discard isolated overlaps without a scripted service sweep.
            let visit = visits.last().filter(|v| v.sweep.is_some());
            Some(FieldFrame {
                start: station.start,
                point: station.point,
                axis: station.axis,
                sweep: visit
                    .filter(|v| tick < v.end)
                    .and_then(|v| v.sweep)
                    .filter(|&t| t <= tick),
                sound: visit.filter(|v| v.sound).map(|v| v.start),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Writer;

    #[test]
    fn recorded_beacons_keep_group_rotation_and_seek_history() {
        for (protocol, data) in [(Protocol::Timestamped, 976), (Protocol::Compact, 991)] {
            let packet = |group, mode: u32, x: f32| {
                let mut bytes = shape(data, 141);
                let mut w = Writer {
                    bytes: &mut bytes,
                    pos: 5,
                };
                w.put(260, 9);
                w.pos = 5 + 22;
                w.put(group, 9);
                w.pos = 5 + 172 + 96;
                w.put(x.to_bits(), 32);
                w.pos = 5 + 172 + 289;
                w.put(2 | (mode << 2), 4);
                bytes
            };
            let mut scene = Stations::default();
            let p = packet(1, 0, 0.5);
            scene.packet(protocol, &p[..58], 0);
            scene.packet(protocol, &packet(63, 0, 0.), 0);
            scene.packet(protocol, &packet(1, 0, f32::NAN), 0);
            scene.packet(protocol, &packet(1, 2, 0.), 0);
            assert!(scene.beacons.is_empty());
            scene.packet(protocol, &p, 5);
            scene.packet(protocol, &p, 6);
            scene.packet(protocol, &packet(2, 1, 0.), 7);
            scene.packet(protocol, &packet(1, 1, 0.5), 9);
            let at = |tick| {
                scene
                    .active_beacons(tick)
                    .map(|b| (b.group, b.marker))
                    .collect::<Vec<_>>()
            };
            assert_eq!(at(9), [(1, true), (2, true)]);
            assert_eq!(at(6), [(1, false)]);
            assert!(at(4).is_empty());
            let b = scene.active_beacons(6).next().unwrap();
            assert_eq!(b.start, 5);
            assert_eq!(b.point, [-287.5, 42., 259.]);
            assert!((b.normal[2] - 0.5).abs() < 1e-5);
        }
    }
    fn shape(data: u32, offset: usize) -> [u8; 68] {
        let mut bytes = [0; 68];
        let mut b = Writer {
            bytes: &mut bytes,
            pos: 5,
        };
        b.put(334, 9);
        b.put(data, 11);
        b.put(3, 2);
        b.put(87, 9);
        let base = b.pos;
        b.put(0x37f803, 22);
        b.pos = base + offset - 1;
        b.put(1, 1);
        for v in [-287.5f32, 42., 259., 0., 0., 0.] {
            b.put(v.to_bits(), 32);
        }
        b.put(0, 1);
        for _ in 0..3 {
            b.put(1f32.to_bits(), 32);
        }
        bytes
    }

    #[test]
    fn turret_shots_require_a_matching_mount_and_protocol_precision() {
        for (protocol, base, bits) in [
            (Protocol::Timestamped, 658, 10),
            (Protocol::Compact, 665, 14),
        ] {
            let mut scene = Stations::default();
            scene.set_turret_table(protocol, Default::default());
            for (model, class, data) in [(0, 348, base - 3), (2, 292, base + 11)] {
                let mut packet = [0; 24];
                let mut b = Writer {
                    bytes: &mut packet,
                    pos: 7,
                };
                b.put(class, 9);
                b.put(data, 11);
                b.put(5, 4);
                b.put(0, 2);
                for n in [0, 0, 80] {
                    b.put(0, 1);
                    b.put(n, 15);
                }
                b.put(3 << (bits - 1), bits + 1);
                b.put(1 << (bits - 1), bits);
                let mut out = vec![];
                let p = [30., 60., 50.];
                scene.rounds(protocol, &packet, 5, p, &mut out);
                assert!(out.is_empty());
                scene.turrets.insert(
                    77,
                    vec![Turret {
                        model,
                        start: 4,
                        end: 9,
                        point: p,
                        rotation: [0., 0., 0., 1.],
                    }],
                );
                scene.rounds(protocol, &packet[..10], 5, p, &mut out);
                scene.rounds(protocol, &packet, 5, [0.; 3], &mut out);
                scene.rounds(protocol, &packet, 5, p, &mut out);
                scene.rounds(protocol, &packet, 5, p, &mut out);
                scene.rounds(protocol, &packet, 10, p, &mut out);
                assert_eq!(out.len(), 1);
                assert_eq!(out[0].model, model);
                assert!((out[0].start - V(30., 60., 50.8)).length() < 0.001);
                assert!((out[0].direction - V(1., 0., 0.)).length() < 0.005);
            }
        }
    }

    #[test]
    fn turret_mounts_survive_rescope_reuse_and_rewind() {
        use super::super::players::WeaponTable::{Early, Late};
        for (protocol, table, base) in [
            (Protocol::Timestamped, Early, 658),
            (Protocol::Compact, Early, 662),
            (Protocol::Compact, Late, 665),
        ] {
            let mut scene = Stations::default();
            scene.set_turret_table(protocol, table);
            for (model, (index, offset)) in [(0, 171), (8, 180), (9, 187), (10, 196)]
                .into_iter()
                .enumerate()
            {
                let mut bytes = shape(base + index, offset);
                let mut w = Writer {
                    bytes: &mut bytes,
                    pos: 5,
                };
                w.put(352, 9);
                w.pos = 5 + 31 + offset + 96;
                w.put(0.5f32.to_bits(), 32);
                w.put(0.5f32.to_bits(), 32);
                w.put(0.5f32.to_bits(), 32);
                w.put(1, 1);
                let t = 10 * model + 1;
                scene.packet(protocol, &bytes[..50], t - 1);
                scene.packet(protocol, &bytes, t);
                scene.packet(protocol, &bytes, t + 1);
                assert_eq!(
                    scene.turrets(t + 1).next(),
                    Some((t, model, [-287.5, 42., 259.], [0.5, 0.5, 0.5, -0.5]))
                );
            }
            scene.packet(protocol, &shape(datablock(protocol), 141), 50);
            assert_eq!(scene.turrets(50).count(), 0);
            assert_eq!(scene.turrets(14).next().unwrap().1, 1);
            assert_eq!(scene.turrets(0).count(), 0);
        }
    }
    #[test]
    #[ignore = "requires original installer"]
    fn service_replays_remote_and_local_visits_after_opening() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut stations = Stations::default();
        let bytes = shape(1058, 141);
        stations.packet(Protocol::Compact, &bytes, 0);
        stations.packet(Protocol::Compact, &bytes, 65);
        let mut players = super::super::players::Players::default();
        // Station at (-287.5,42,259), facing +Y. The observed actor is
        // ten metres right, one back and a quarter up from the reference.
        let packet = super::super::players::tests::remote(1000, 0, false);
        for tick in [1, 4, 60, 64, 68, 72] {
            players.observe(&packet, 0, tick, [-297.5, 42., 258.75]);
        }
        let mut frames = vec![[0.; 7]; 140];
        // A stationary spectator at the pad must not operate it.
        frames[80..].fill([-287.5, 41., 259., 0., 0., 0., 0.]);
        for tick in (95..105).chain(108..115) {
            frames[tick][6] = 1.;
        }
        stations.visits(&frames, &players, &settings);
        let frame = |tick| stations.active(tick).next().unwrap();
        assert_eq!(frame(3).sound, None);
        assert_eq!(frame(60).sound, Some(60));
        assert_eq!(frame(70).sweep, Some(61));
        assert_eq!(frame(86).sweep, None);
        assert_eq!(frame(86).sound, Some(60));
        assert_eq!(frame(95).sound, Some(95));
        assert_eq!(frame(114).sound, Some(95));
        assert_eq!(frame(114).sweep, Some(96));
        assert_eq!(frame(120).sweep, None);
        assert_eq!(frame(63).sweep, Some(61));
    }

    #[test]
    fn station_scope_reentry_replacement_and_backward_seek() {
        for (protocol, id) in [(Protocol::Timestamped, 1040), (Protocol::Compact, 1058)] {
            for offset in [141, 150, 159, 175] {
                let mut stations = Stations::default();
                let bytes = shape(id, offset);
                stations.packet(protocol, &bytes[..54], 1);
                stations.packet(protocol, &bytes, 5);
                stations.packet(protocol, &bytes, 7);
                stations.packet(protocol, &shape(id + 4, offset), 9);
                assert_eq!(stations.active(9).count(), 0);
                assert_eq!(
                    stations
                        .active(8)
                        .map(|s| (s.start, s.point, s.axis))
                        .collect::<Vec<_>>(),
                    [(5, [-287.5, 42., 259.], [0., 1.])]
                );
                assert_eq!(stations.active(4).count(), 0);
            }
        }
    }
}
