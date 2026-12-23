//! Deployed inventory StaticShape ghosts. Positions and rotations are
//! authoritative world transforms, independent of player interpolation.
use super::{Protocol, Reader};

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
}

#[derive(Default)]
pub(super) struct Stations {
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
    pub(super) fn packet(&mut self, protocol: Protocol, bytes: &[u8], tick: usize) {
        for (i, window) in bytes.windows(4).enumerate() {
            let word = u32::from_le_bytes(window.try_into().unwrap());
            for shift in 0..8 {
                let header = word >> shift;
                if header & 0x1ff != 334 || header >> 20 & 3 != 3 {
                    continue;
                }
                let mut b = Reader {
                    bytes,
                    pos: i * 8 + shift + 22,
                };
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
                        end: usize::MAX,
                        point,
                        axis,
                    });
                }
            }
        }
    }
    pub(super) fn active(
        &self,
        tick: usize,
    ) -> impl Iterator<Item = (usize, [f32; 3], [f32; 2])> + '_ {
        self.slots.values().filter_map(move |versions| {
            let i = versions
                .partition_point(|s| s.start <= tick)
                .checked_sub(1)?;
            let station = &versions[i];
            (tick < station.end).then_some((station.start, station.point, station.axis))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Writer;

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
                    stations.active(8).collect::<Vec<_>>(),
                    [(5, [-287.5, 42., 259.], [0., 1.])]
                );
                assert_eq!(stations.active(4).count(), 0);
            }
        }
    }
}
