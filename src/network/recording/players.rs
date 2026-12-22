//! Common remote Player movement update from the base client (5db677–5db9a4).
//! The full ghost/event stream is not decoded. Require both a recognisable
//! movement payload and a spatially consistent sample in a different packet.
use super::super::{Move, Reader};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy)]
struct Sample {
    point: [f32; 3],
    yaw: f32,
    trigger: bool,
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
    })
}

fn squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

// Track only short gaps. IDs have variable width and can be reused after
// death, so require a one-to-one nearest match instead of assuming identity.
const GAP: usize = 8;
struct Track {
    last: Sample,
    tick: usize,
    travel: f32,
    flash: Option<usize>,
}
struct Segment {
    start: usize,
    end: usize,
    from: Sample,
    to: Sample,
    travel: f32,
    distance: f32,
    flash: Option<usize>,
}
#[derive(Default)]
pub(super) struct Players {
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
                if pos < offset || (word >> shift) & 0x7ff != 0xc0 {
                    continue;
                }
                if let Some(sample) = read_update(
                    Reader {
                        bytes,
                        pos: pos + 11,
                    },
                    reference,
                ) {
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
        for sample in samples {
            let nearest = self
                .active
                .iter_mut()
                .filter(|t| t.tick < tick)
                .filter_map(|t| {
                    let d = squared(t.last.point, sample.point);
                    let limit = 0.5 + 4. * (tick - t.tick) as f32;
                    (d < limit * limit).then_some((d, t))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((d, t)) = nearest {
                let distance = d.sqrt();
                if self.segments.len() >= 1_000_000 {
                    return;
                }
                self.segments.push(Segment {
                    start: t.tick,
                    end: tick,
                    from: t.last,
                    to: sample,
                    travel: t.travel,
                    distance,
                    flash: t.flash,
                });
                if sample.trigger && !t.last.trigger {
                    t.flash = Some(tick)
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
                    last: sample,
                    tick,
                    travel: 0.,
                    flash: None,
                });
            }
        }
    }
    pub fn count(&self) -> usize {
        self.segments.len()
    }
    pub fn sample(&self, time: f32, frame: [f32; 7], out: &mut [[f32; 6]; 12]) -> usize {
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
            let point =
                std::array::from_fn(|i| s.from.point[i] + t * (s.to.point[i] - s.from.point[i]));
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
            let yaw = s.from.yaw + ((s.to.yaw - s.from.yaw + PI).rem_euclid(TAU) - PI) * t;
            let travel = if s.distance < 0.05 {
                -1.
            } else {
                s.travel + s.distance * t
            };
            out[i] = [
                point[0],
                point[1],
                point[2],
                yaw,
                travel,
                flash(time, s.flash),
            ];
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
    fn unaligned_relative_updates_require_continuity_and_rewind() {
        let mut players = Players::default();
        let origin = [-30., 50., 100.];
        let mut out = [[0.; 6]; 12];
        let sample = remote(1000, 126, false);
        players.observe(&sample, 5, 1, origin);
        assert_eq!(players.count(), 0);
        players.observe(&remote(1200, 1, true), 5, 3, origin);
        players.observe(&remote(1400, 2, true), 5, 5, origin);
        assert_eq!(players.count(), 2);
        assert_eq!(players.sample(3., [0.; 7], &mut out), 1);
        assert_eq!(out[0][5], 1.);
        assert_eq!(players.sample(2., [0.; 7], &mut out), 1);
        assert_eq!(out[0][..3], [-19., 49., 100.25]);
        assert!(out[0][3].cos() > 0.999);
        assert_eq!(out[0][5], 0.);
        assert_eq!(players.sample(6., [0.; 7], &mut out), 0);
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
