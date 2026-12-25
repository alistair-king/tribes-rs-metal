//! Server view fields immediately after the two effect groups. A control
//! correction has a class-dependent payload, so expose the split explicitly.
use super::{Reader, Writer};

#[derive(Default, Debug, Copy, Clone, PartialEq)]
pub enum LockTarget {
    #[default]
    None,
    /// A locked object may have no ghost on this connection yet.
    Object(Option<u16>),
    Position([f32; 3]),
}

#[derive(Default, Debug, Copy, Clone, PartialEq)]
pub enum ControlUpdate {
    #[default]
    Absent,
    Reference([f32; 3]),
    /// The next bit starts the control object's own readPacketData.
    Correction(u16),
}

#[derive(Default, Debug, Copy, Clone, PartialEq)]
pub struct ServerView {
    pub tracking_point: Option<[f32; 3]>,
    pub locked: LockTarget,
    pub sensor_ping: bool,
    pub sensor_jammed: bool,
    pub control: ControlUpdate,
}

fn read_point(bits: &mut Reader<'_>) -> Option<[f32; 3]> {
    let mut v = [0.; 3];
    for coordinate in &mut v {
        *coordinate = f32::from_bits(bits.int(32).ok()?);
        if !coordinate.is_finite() {
            return None;
        }
    }
    Some(v)
}
fn write_point(bits: &mut Writer<'_>, v: [f32; 3]) {
    for coordinate in v {
        bits.put(coordinate.to_bits(), 32);
    }
}
impl ServerView {
    pub fn read(bytes: &[u8], offset: usize) -> Option<(Self, usize)> {
        let mut bits = Reader::at(bytes, offset);
        let mut view = Self::default();
        if bits.int(1).ok()? != 0 {
            if bits.int(1).ok()? != 0 {
                view.tracking_point = Some(read_point(&mut bits)?);
            }
            view.locked = match bits.int(2).ok()? {
                0 => LockTarget::None,
                1 => LockTarget::Object(if bits.int(1).ok()? != 0 {
                    Some(bits.int(10).ok()? as u16)
                } else {
                    None
                }),
                2 => LockTarget::Position(read_point(&mut bits)?),
                _ => return None,
            };
        }
        view.sensor_ping = bits.int(1).ok()? != 0;
        view.sensor_jammed = bits.int(1).ok()? != 0;
        view.control = if bits.int(1).ok()? == 0 {
            ControlUpdate::Absent
        } else if bits.int(1).ok()? != 0 {
            ControlUpdate::Correction(bits.int(10).ok()? as u16)
        } else {
            ControlUpdate::Reference(read_point(&mut bits)?)
        };
        Some((view, bits.pos))
    }

    pub fn write(self, bytes: &mut [u8], offset: usize) -> Option<usize> {
        let present = self.tracking_point.is_some() || self.locked != LockTarget::None;
        let point_size = |v: [f32; 3]| v.into_iter().all(f32::is_finite).then_some(96usize);
        let ghost_size = |id: u16| (id < 1024).then_some(10usize);
        let mut size = 4;
        if present {
            size += 3;
            if let Some(p) = self.tracking_point {
                size += point_size(p)?;
            }
            size += match self.locked {
                LockTarget::None => 0,
                LockTarget::Object(None) => 1,
                LockTarget::Object(Some(id)) => 1 + ghost_size(id)?,
                LockTarget::Position(p) => point_size(p)?,
            };
        }
        size += match self.control {
            ControlUpdate::Absent => 0,
            ControlUpdate::Reference(p) => 1 + point_size(p)?,
            ControlUpdate::Correction(id) => 1 + ghost_size(id)?,
        };
        if offset.checked_add(size)?.div_ceil(8) > bytes.len() {
            return None;
        }
        let mut bits = Writer { bytes, pos: offset };
        bits.put(present.into(), 1);
        if present {
            bits.put(self.tracking_point.is_some().into(), 1);
            if let Some(p) = self.tracking_point {
                write_point(&mut bits, p);
            }
            match self.locked {
                LockTarget::None => bits.put(0, 2),
                LockTarget::Object(id) => {
                    bits.put(1, 2);
                    bits.put(id.is_some().into(), 1);
                    if let Some(id) = id {
                        bits.put(id.into(), 10);
                    }
                }
                LockTarget::Position(p) => {
                    bits.put(2, 2);
                    write_point(&mut bits, p);
                }
            }
        }
        bits.put(self.sensor_ping.into(), 1);
        bits.put(self.sensor_jammed.into(), 1);
        bits.put((self.control != ControlUpdate::Absent).into(), 1);
        match self.control {
            ControlUpdate::Absent => {}
            ControlUpdate::Reference(p) => {
                bits.put(0, 1);
                write_point(&mut bits, p);
            }
            ControlUpdate::Correction(id) => {
                bits.put(1, 1);
                bits.put(id.into(), 10);
            }
        }
        Some(bits.pos)
    }
}

/// Follows the optional control payload. Each bit toggles one target's
/// visibility relative to a prior snapshot. Apply a given update only once.
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub struct VisibilityDelta {
    pub toggles: [u32; 16],
    pub fov: Option<u8>,
}
impl VisibilityDelta {
    pub fn read(bytes: &[u8], offset: usize) -> Option<(Self, usize)> {
        let mut bits = Reader::at(bytes, offset);
        let mut delta = Self::default();
        let mut next = 0;
        while bits.int(1).ok()? != 0 {
            let index = bits.int(4).ok()? as usize;
            if index < next {
                return None;
            }
            delta.toggles[index] = bits.int(32).ok()?;
            next = index + 1;
        }
        if bits.int(1).ok()? != 0 {
            delta.fov = Some(bits.int(8).ok()?.clamp(1, 179) as u8);
        }
        Some((delta, bits.pos))
    }
    pub fn write(&self, bytes: &mut [u8], offset: usize) -> Option<usize> {
        let size = 2
            + 37 * self.toggles.iter().filter(|v| **v != 0).count()
            + 8 * usize::from(self.fov.is_some());
        if offset.checked_add(size)?.div_ceil(8) > bytes.len() {
            return None;
        }
        let mut bits = Writer { bytes, pos: offset };
        for (i, &word) in self.toggles.iter().enumerate() {
            if word != 0 {
                bits.put(1, 1);
                bits.put(i as u32, 4);
                bits.put(word, 32);
            }
        }
        bits.put(0, 1);
        bits.put(self.fov.is_some().into(), 1);
        if let Some(fov) = self.fov {
            bits.put(fov.clamp(1, 179).into(), 8);
        }
        Some(bits.pos)
    }
}

impl super::MoveQueue {
    /// Decode through the camera field, leaving parent data to the caller.
    /// Corrections require a class decoder before visibility can be read.
    pub fn read_uncorrected(
        &mut self,
        bytes: &[u8],
        offset: usize,
    ) -> Option<(super::PlayerEffects, ServerView, VisibilityDelta, usize)> {
        let (next, effects, pos) = super::effects::decode_effects(bytes, offset)?;
        let (view, pos) = ServerView::read(bytes, pos)?;
        if matches!(view.control, ControlUpdate::Correction(_)) {
            return None;
        }
        let (delta, end) = VisibilityDelta::read(bytes, pos)?;
        self.acknowledge(next)
            .then_some((effects, view, delta, end))
    }
}

#[test]
fn pending_moves_survive_incomplete_server_data() {
    let mut queue = super::MoveQueue::default();
    queue.collect(Default::default(), [0; 6]).unwrap();
    let mut buf = [0; 16];
    buf[0] = 1;
    let mut view = ServerView {
        control: ControlUpdate::Correction(17),
        ..Default::default()
    };
    view.write(&mut buf, 34).unwrap();
    assert!(queue.read_uncorrected(&buf, 0).is_none());
    assert_eq!(queue.pending.len(), 1);
    view.control = ControlUpdate::Absent;
    let pos = view.write(&mut buf, 34).unwrap();
    let delta = VisibilityDelta {
        fov: Some(90),
        ..Default::default()
    };
    let end = delta.write(&mut buf, pos).unwrap();
    for n in 0..end.div_ceil(8) {
        assert!(queue.read_uncorrected(&buf[..n], 0).is_none());
        assert_eq!(queue.pending.len(), 1);
    }
    assert_eq!(
        queue.read_uncorrected(&buf, 0),
        Some((Default::default(), view, delta, end))
    );
    assert!(queue.pending.is_empty());
    buf[0] = 0;
    assert!(queue.read_uncorrected(&buf, 0).is_none());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn control_header_bit_order() {
        let view = ServerView {
            sensor_ping: true,
            control: ControlUpdate::Correction(0x201),
            ..Default::default()
        };
        let mut raw = [0; 2];
        assert_eq!(view.write(&mut raw, 0), Some(15));
        assert_eq!(raw, [0x3a, 0x40]);
        assert_eq!(ServerView::read(&raw, 0), Some((view, 15)));
        assert_eq!(ServerView::read(&raw[..1], 0), None);
        assert_eq!(ServerView::read(&[0b1101], 0), None);
        let mut invalid = view;
        invalid.control = ControlUpdate::Correction(1024);
        assert_eq!(invalid.write(&mut raw, 0), None);
        assert_eq!(raw, [0x3a, 0x40]);
    }
    #[test]
    fn tracking_and_control_at_all_offsets() {
        let p = [-0.125, 0., 2123.75];
        for offset in 0..8 {
            for locked in [
                LockTarget::None,
                LockTarget::Object(None),
                LockTarget::Object(Some(1023)),
                LockTarget::Position(p),
            ] {
                for control in [
                    ControlUpdate::Absent,
                    ControlUpdate::Correction(0),
                    ControlUpdate::Reference(p),
                ] {
                    for tracking_point in [None, Some(p)] {
                        let view = ServerView {
                            tracking_point,
                            locked,
                            sensor_ping: false,
                            sensor_jammed: true,
                            control,
                        };
                        let mut buf = [0xff; 40];
                        let end = view.write(&mut buf, offset).unwrap();
                        assert_eq!(ServerView::read(&buf, offset), Some((view, end)));
                        let len = (end - 1) / 8;
                        assert_eq!(ServerView::read(&buf[..len], offset), None);
                        let mut small = [0; 40];
                        assert_eq!(view.write(&mut small[..len], offset), None);
                        assert_eq!(small, [0; 40]);
                    }
                }
            }
        }
    }
    #[test]
    fn visibility_words_and_camera() {
        for mut delta in [
            VisibilityDelta::default(),
            VisibilityDelta {
                toggles: [u32::MAX; 16],
                fov: Some(105),
            },
        ] {
            delta.toggles[0] = 1;
            delta.toggles[15] = 1 << 31;
            for offset in 0..8 {
                let mut buf = [0xff; 80];
                let end = delta.write(&mut buf, offset).unwrap();
                assert_eq!(VisibilityDelta::read(&buf, offset), Some((delta, end)));
                assert_eq!(VisibilityDelta::read(&buf[..(end - 1) / 8], offset), None);
            }
        }
        assert_eq!(VisibilityDelta::read(&[255; 12], 0), None);
    }
}
