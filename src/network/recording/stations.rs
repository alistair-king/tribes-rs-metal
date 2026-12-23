//! Deployed inventory StaticShape ghosts. Positions and rotations are
//! authoritative world transforms, independent of player interpolation.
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
    beacons: Vec<Beacon>,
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
impl Stations {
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
                if !matches!(header & 0x1ff, 260 | 334) || header >> 20 & 3 != 3 {
                    continue;
                }
                let mut b = Reader {
                    bytes,
                    pos: i * 8 + shift + 22,
                };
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
                let station = (header >> 9) & 2047 == datablock(protocol);
                if !station && !self.slots.contains_key(&id) {
                    continue;
                }
                let Some((point, axis)) = transform(bytes, pos) else {
                    continue;
                };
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
