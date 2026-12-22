//! Common remote Player movement update from the base client (5db677–5db9a4).
//! The full ghost/event stream is not decoded. Require both a recognisable
//! movement payload and a spatially consistent sample in a different packet.
use super::super::{Move, Reader};
use super::Protocol;
use crate::combat::Weapon;
use std::f32::consts::{PI, TAU};

// Candidate slot-zero ShapeBase image indices in the supplied v4 recordings.
// Unknown images leave the last known equipment unchanged.
fn image(protocol: Protocol, id: u32) -> Option<Weapon> {
    // The earlier weapon list has one fewer datablock after the rifle.
    let late = match protocol {
        Protocol::Timestamped => [465, 504, 525],
        Protocol::Compact => [466, 505, 526],
    };
    Some(match id {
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
    })
}

fn mounted(protocol: Protocol, bytes: &[u8], pos: usize, control: Option<u16>) -> Option<Weapon> {
    let mut b = Reader { bytes, pos };
    // No deletion or GameBase change, ShapeBase present, only image
    // group present, slot 0 changed and nonempty. 5ef5ba reads 11 bits.
    if b.get(10)? != 0x388 {
        return None;
    }
    let weapon = image(protocol, b.get(11)?)?;
    b.pos += 9; // skin flag, image flags and fire count
    if let Some(ghost) = control {
        // Control object stops before the remote movement payload.
        if ghost == 0 || b.get(14)? != 0x3000 {
            return None;
        }
        if !(6..=10).any(|w| {
            pos > w
                && (Reader {
                    bytes,
                    pos: pos - w - 1,
                })
                .get(w + 1)
                    == Some(1 + 2 * u32::from(ghost))
        }) {
            return None;
        }
    } else if b.get(18)? != 0x6000 {
        return None;
    }
    Some(weapon)
}

fn death(bytes: &[u8], point: usize) -> Option<u8> {
    // Common unmounted death update. Require full six-bit damage, Disabled,
    // damage direction, cleared images and a non-looping action thread.
    let mut b = Reader {
        bytes,
        pos: point.checked_sub(102)?,
    };
    if b.get(5)? != 0b11000 || b.get(6)? != 63 || b.get(2)? != 1 {
        return None;
    }
    // Unblown, centred damage vector and cleared primary image.
    if b.get(18)? != 0x3fdfe || b.get(11)? != 0xc {
        return None;
    }
    b.pos += 20;
    if b.get(11)? != 0x423 {
        return None;
    }
    let action = b.get(8)? as u8;
    if b.get(19)? != 0xc154 || !(15..=29).contains(&action) {
        return None;
    }
    Some(action)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Actor {
    pub motion: [f32; 6],
    pub slot: u32,
    pub death: crate::TargetPose,
    pub launcher: crate::shape::launcher::Pose,
}

#[derive(Clone, Copy)]
struct Sample {
    point: [f32; 3],
    yaw: f32,
    trigger: bool,
    weapon: Option<Weapon>,
    death: Option<(usize, u8)>,
}

fn read_update(mut b: Reader, reference: [f32; 3]) -> Option<Sample> {
    // Two state flags precede the point. 588cf0 reads sign then magnitude
    // independently per coordinate, relative to the connection reference.
    b.get(2)?;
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
    if b.get(1)? != 0 {
        b.pos += 13 + 11 + 10;
    } // speed, vector azimuth and elevation
    b.get(6)?; // head pitch
    if b.get(6)? != 31 {
        return None;
    } // centred head only
    let yaw = b.get(7)? as f32 * TAU / 127.;
    let input = Move::read(&mut b)?;
    if input.rotation[2] != 0
        || input.axes[2] != 16
        || input.free_look
        || input.axes[..2].iter().any(|a| !matches!(a, 0 | 16 | 32))
        || b.get(1)? != 1
    {
        return None;
    }
    b.get(5)?; // energy
    Some(Sample {
        point,
        yaw,
        trigger: input.triggers[0],
        weapon: None,
        death: None,
    })
}

fn squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

// Track only short gaps. IDs have variable width and can be reused after
// death, so require a one-to-one motion match instead of assuming identity.
const GAP: usize = 8;
struct Track {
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

#[derive(Default)]
pub(crate) struct Players {
    pub(super) protocol: Protocol,
    pub(super) control: Option<u16>,
    pub(super) mounts: Vec<(usize, Weapon)>,
    pub(crate) launchers: [crate::shape::launcher::Pose; 12],
    pub(crate) rigs: Option<std::sync::Arc<[crate::shape::armour::AimRig; 3]>>,
    active: Vec<Track>,
    segments: Vec<Segment>,
}

impl Players {
    pub fn observe(&mut self, bytes: &[u8], offset: usize, tick: usize, reference: [f32; 3]) {
        let mut samples = Vec::new();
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
                if pattern & 1023 == 0x388 && self.control.is_some() {
                    if let Some(w) = mounted(self.protocol, bytes, pos, self.control) {
                        if self.mounts.last().is_none_or(|&(_, last)| last != w) {
                            self.mounts.push((tick, w));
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
                if let Some(mut sample) = read_update(
                    Reader {
                        bytes,
                        pos: pos + 11,
                    },
                    reference,
                ) {
                    sample.weapon = point
                        .checked_sub(50)
                        .and_then(|start| mounted(self.protocol, bytes, start, None));
                    sample.death = action.map(|code| (tick, code));
                    if squared(reference, sample.point) > 0.25
                        && !samples
                            .iter()
                            .any(|s: &Sample| squared(s.point, sample.point) < 0.01)
                    {
                        samples.push(sample);
                        if samples.len() == 64 {
                            break;
                        }
                    }
                }
            }
            if samples.len() == 64 {
                break;
            }
        }
        self.link(tick, samples);
    }

    fn link(&mut self, tick: usize, samples: Vec<Sample>) {
        self.active.retain(|t| t.tick + GAP >= tick);
        for mut sample in samples {
            let nearest = self
                .active
                .iter_mut()
                .filter(|t| t.tick < tick)
                .filter_map(|t| {
                    let d = squared(t.last.point, sample.point);
                    let dt = (tick - t.tick) as f32;
                    if d >= (0.5 + 4. * dt).powi(2) {
                        return None;
                    }
                    // Predict for association only. Never render an actor
                    // beyond the last observed position.
                    let error = if let Some(i) = t.previous {
                        let velocity = self.segments[i].velocity();
                        let predicted = std::array::from_fn(|j| t.last.point[j] + velocity[j] * dt);
                        squared(predicted, sample.point)
                    } else {
                        d
                    };
                    // Limit the penalty for a sudden stop. Prefer recent
                    // observations when two paths are otherwise similar.
                    Some((error.min(d + 4.) * 0.8 + d * 0.2 + 0.1 * dt * dt, t))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, t)) = nearest {
                let distance = squared(t.last.point, sample.point).sqrt();
                if self.segments.len() >= 1_000_000 {
                    return;
                }
                let mut segment = Segment {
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
                    segment.entry = Corner::between(previous, &segment);
                    previous.exit = segment.entry;
                }
                t.previous = Some(self.segments.len());
                self.segments.push(segment);
                if sample.trigger && !t.last.trigger {
                    t.flash = Some(tick)
                }
                // A new mount is evidence of a living player even if a ghost
                // was reused or the nearest neighbour changed at a crossing.
                if sample.weapon.is_none() {
                    sample.weapon = t.last.weapon;
                    sample.death = t.last.death.or(sample.death);
                }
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
                    previous: None,
                    last: sample,
                    tick,
                    travel: 0.,
                    flash: None,
                });
            }
        }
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
    pub fn sample(&self, time: f32, frame: [f32; 7], out: &mut [Actor; 12]) -> usize {
        let [x, y, z, yaw, pitch, _, _] = frame;
        let eye = [x, y, z];
        let (sin, cos) = yaw.sin_cos();
        let tick = time as usize;
        let start = self.segments.partition_point(|s| s.end <= tick);
        let mut n = 0;
        let mut distances = [f32::INFINITY; 12];
        for s in self.segments[start..]
            .iter()
            .take_while(|s| s.end <= tick + GAP)
        {
            if s.start > tick {
                continue;
            }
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
            let weapon = s.from.weapon.unwrap_or_default();
            let death = s
                .from
                .death
                .and_then(|(start, action)| {
                    // Action table offsets vary with the model. Approximate with
                    // the central observed range until player datablocks are known.
                    let label = format!("death{}", action.saturating_sub(16).clamp(1, 11));
                    self.rigs.as_ref()?[0].death_pose(
                        &label,
                        (time - start as f32) * super::MOVE_MS as f32 / 1000.,
                    )
                })
                .unwrap_or_default();
            out[i] = Actor {
                slot: weapon.model_slot() as u32,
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
mod tests {
    use super::*;
    use crate::network::Writer;

    fn remote(x: u32, yaw: u32, trigger: bool) -> [u8; 32] {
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
        movement.write(&mut b);
        b.put(1, 1);
        b.put(0, 5);
        bytes
    }

    #[test]
    fn weapon_indices_follow_the_recording_protocol() {
        for (old, weapon) in [
            (465, Weapon::Mortar),
            (504, Weapon::Missile),
            (525, Weapon::Lance),
        ] {
            assert_eq!(image(Protocol::Timestamped, old), Some(weapon));
            assert_eq!(image(Protocol::Compact, old + 1), Some(weapon));
            assert_eq!(image(Protocol::Compact, old), None);
        }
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
            mounted(Protocol::Compact, &bytes, start, Some(23)),
            Some(Weapon::Rifle)
        );
        assert_eq!(mounted(Protocol::Compact, &bytes, start, Some(24)), None);
        assert_eq!(mounted(Protocol::Compact, &bytes, start, None), None);
        assert_eq!(
            mounted(Protocol::Compact, &bytes[..6], start, Some(23)),
            None
        );
        let mut p = Players {
            control: Some(23),
            ..Default::default()
        };
        p.observe(&bytes, 0, 5, [0.; 3]);
        p.observe(&bytes, 0, 6, [0.; 3]);
        assert_eq!(p.mounts, [(5, Weapon::Rifle)]);
        assert_eq!(image(Protocol::Compact, 2047), None);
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
            mounted(Protocol::Compact, &bytes, 3, None),
            Some(Weapon::Chain)
        );
        assert_eq!(mounted(Protocol::Compact, &bytes, 3, Some(23)), None);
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
                        trigger: false,
                        weapon: None,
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
}
