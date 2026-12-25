//! First two optional groups after the server move cursor (M9–M10).
//! Stop before targeting, control corrections and ghost updates.
use super::{Inbox, MoveQueue, Reader, Writer};

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct PlayerEffects {
    pub damage_flash: f32,
    pub whiteout: f32,
    pub lock_warning: bool,
    pub home_warning: bool,
}

impl Inbox {
    pub fn write_effects(
        &self,
        bytes: &mut [u8],
        offset: usize,
        effects: PlayerEffects,
    ) -> Option<usize> {
        let PlayerEffects {
            damage_flash,
            whiteout,
            lock_warning,
            home_warning,
        } = effects;
        if !(0.0..=1.0).contains(&damage_flash) || !(0.0..=1.5).contains(&whiteout) {
            return None;
        }
        // The outer and inner presence bits test unquantized values. A
        // nonzero input can still truncate to a seven-bit value of zero.
        let levels = [damage_flash, whiteout / 1.5];
        let count = levels.iter().filter(|v| **v != 0.).count();
        let warnings = lock_warning || home_warning;
        let size = 34 + if count > 0 { 2 + count * 7 } else { 0 } + 2 * usize::from(warnings);
        if offset.checked_add(size)?.div_ceil(8) > bytes.len() {
            return None;
        }
        let pos = self.write_ack(bytes, offset)?;
        let mut bits = Writer { bytes, pos };
        bits.put(u32::from(count != 0), 1);
        if count != 0 {
            for level in levels {
                bits.put(u32::from(level != 0.), 1);
                if level != 0. {
                    bits.put((f64::from(level) * 127.) as u32, 7);
                }
            }
        }
        bits.put(warnings.into(), 1);
        if warnings {
            bits.put(lock_warning.into(), 1);
            bits.put(home_warning.into(), 1);
        }
        Some(bits.pos)
    }
}
impl MoveQueue {
    /// Consume the acknowledgement only once both groups have decoded.
    pub fn read_effects(&mut self, bytes: &[u8], offset: usize) -> Option<(PlayerEffects, usize)> {
        let (next, effects, end) = decode_effects(bytes, offset)?;
        self.acknowledge(next).then_some((effects, end))
    }
}
pub(super) fn decode_effects(bytes: &[u8], offset: usize) -> Option<(u32, PlayerEffects, usize)> {
    let mut bits = Reader::at(bytes, offset);
    let next = bits.int(32).ok()?;
    let mut effects = PlayerEffects::default();
    if bits.int(1).ok()? != 0 {
        if bits.int(1).ok()? != 0 {
            effects.damage_flash = bits.int(7).ok()? as f32 / 127.;
        }
        if bits.int(1).ok()? != 0 {
            effects.whiteout = (f64::from(bits.int(7).ok()?) * 1.5 / 127.) as f32;
        }
    }
    if bits.int(1).ok()? != 0 {
        effects.lock_warning = bits.int(1).ok()? != 0;
        effects.home_warning = bits.int(1).ok()? != 0;
    }
    Some((next, effects, bits.pos))
}

#[test]
fn effects_prefix_and_atomic_cursor() {
    let mut queue = MoveQueue::default();
    let mut inbox = Inbox::default();
    let mut bytes = [0; 13];
    queue.collect(super::Sample::default(), [0; 6]).unwrap();
    queue
        .write_client(&mut bytes, 0, Default::default())
        .unwrap();
    inbox.receive(&bytes, 0).unwrap();
    inbox.take_move().unwrap();
    let effects = PlayerEffects {
        damage_flash: 0.5,
        whiteout: 1.5,
        lock_warning: true,
        home_warning: false,
    };
    let mut buf = [0u8; 7];
    assert_eq!(inbox.write_effects(&mut buf, 0, effects), Some(52));
    // cursor 1, flash 63, whiteout 127, lock only
    assert_eq!(buf, [1, 0, 0, 0, 255, 254, 7]);
    assert_eq!(queue.read_effects(&buf[..6], 0), None);
    assert_eq!(queue.first, 0);
    let (out, end) = queue.read_effects(&buf, 0).unwrap();
    assert_eq!(end, 52);
    assert_eq!(queue.first, 1);
    assert_eq!(
        out,
        PlayerEffects {
            damage_flash: 63. / 127.,
            ..effects
        }
    );
    for offset in 0..8 {
        for mask in 0..16 {
            let effects = PlayerEffects {
                damage_flash: if mask & 1 != 0 { 1. } else { 0. },
                whiteout: if mask & 2 != 0 { 0.75 } else { 0. },
                lock_warning: mask & 4 != 0,
                home_warning: mask & 8 != 0,
            };
            let mut buf = [255; 8];
            let end = inbox.write_effects(&mut buf, offset, effects).unwrap();
            let (out, read) = queue.read_effects(&buf, offset).unwrap();
            assert_eq!(end, read);
            assert_eq!(
                out,
                PlayerEffects {
                    whiteout: if mask & 2 != 0 { 94.5 / 127. } else { 0. },
                    ..effects
                }
            );
            let mut short = [255; 8];
            assert_eq!(
                inbox.write_effects(&mut short[..(end - 1) / 8], offset, effects),
                None
            );
            assert_eq!(short, [255; 8]);
        }
    }
}
