//! Base game move sections. See docs/move-evidence.md for the scope of
//! the recovered format. No transport, simulation clock or input device here.
use std::collections::VecDeque;
mod effects;
mod game;
pub mod recording;
mod view;
pub use effects::PlayerEffects;
pub use game::{ClientFields, Inbox};
pub use view::{ControlUpdate, LockTarget, ServerView, VisibilityDelta};
const MAX_PENDING: usize = 46;

pub const MOVE_MS: u32 = 32;
const MAX_MOVES: usize = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// Right, forward and up.
    pub axes: [f32; 3],
    /// Yaw, pitch and roll deltas in radians.
    pub rotation: [f32; 3],
    pub free_look: bool,
    pub triggers: [bool; 6],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    axes: [u8; 3],
    rotation: [i16; 3],
    free_look: bool,
    triggers: [bool; 6],
}

impl Sample {
    pub fn quantize(self) -> Option<Move> {
        if !self
            .axes
            .iter()
            .chain(&self.rotation)
            .all(|x| x.is_finite())
        {
            return None;
        }
        Some(Move {
            axes: self
                .axes
                .map(|x| ((1.0 + f64::from(x.clamp(-1., 1.))) * 16.) as u8),
            rotation: self.rotation.map(|x| {
                ((f64::from(x) * std::f64::consts::TAU.recip() * 65536.) % 65536.) as i32 as i16
            }),
            free_look: self.free_look,
            triggers: self.triggers,
        })
    }
}

impl Move {
    /// Use the same values for prediction as the remote decoder.
    pub fn expand(self) -> Sample {
        Sample {
            axes: self.axes.map(|x| f32::from(x) / 16. - 1.),
            rotation: self
                .rotation
                .map(|x| (f64::from(x) * std::f64::consts::TAU / 65536.) as f32),
            free_look: self.free_look,
            triggers: self.triggers,
        }
    }

    fn write(self, bits: &mut Writer) {
        for a in self.rotation {
            bits.put(u32::from(a != 0), 1);
            if a != 0 {
                bits.put(a as u16 as u32, 16)
            }
        }
        for a in self.axes {
            bits.put(a.into(), 6)
        }
        bits.put(self.free_look.into(), 1);
        for t in self.triggers {
            bits.put(t.into(), 1)
        }
    }

    fn read(bits: &mut Reader) -> Option<Self> {
        let mut rotation = [0; 3];
        for a in &mut rotation {
            if bits.get(1)? != 0 {
                *a = bits.get(16)? as i16
            }
        }
        let mut axes = [0; 3];
        for x in &mut axes {
            *x = bits.get(6)? as u8;
            if *x > 32 {
                return None;
            }
        }
        let free_look = bits.get(1)? != 0;
        let mut triggers = [false; 6];
        for t in &mut triggers {
            *t = bits.get(1)? != 0;
        }
        Some(Self {
            axes,
            rotation,
            free_look,
            triggers,
        })
    }
}

struct Writer<'a> {
    bytes: &'a mut [u8],
    pos: usize,
}
impl Writer<'_> {
    fn put(&mut self, value: u32, width: usize) {
        for i in 0..width {
            let b = &mut self.bytes[self.pos / 8];
            let shift = self.pos % 8;
            *b = (*b & !(1 << shift)) | ((((value >> i) & 1) as u8) << shift);
            self.pos += 1;
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl Reader<'_> {
    fn get(&mut self, width: usize) -> Option<u32> {
        let mut value = 0;
        for i in 0..width {
            let bit = (self.bytes.get(self.pos / 8)? >> (self.pos % 8)) & 1;
            value |= u32::from(bit) << i;
            self.pos += 1;
        }
        Some(value)
    }
}

/// Returns the starting sequence number, moves and next bit offset.
pub fn read_moves(bytes: &[u8], offset: usize) -> Option<(u32, Vec<Move>, usize)> {
    let mut bits = Reader { bytes, pos: offset };
    let start = bits.get(32)?;
    let count = bits.get(5)? as usize;
    if count > MAX_MOVES {
        return None;
    }
    let moves = (0..count)
        .map(|_| Move::read(&mut bits))
        .collect::<Option<_>>()?;
    Some((start, moves, bits.pos))
}

#[derive(Default)]
pub struct MoveQueue {
    first: u32,
    pending: VecDeque<(Move, u8)>,
    last_counts: [u32; 6],
}

impl MoveQueue {
    /// Counters are the script's trigger counts. Preserve a press and
    /// release between two samples. Only consume them on successful queuing.
    pub fn collect(&mut self, mut sample: Sample, counts: [u32; 6]) -> Option<Move> {
        if self.pending.len() >= MAX_PENDING {
            return None;
        }
        for ((trigger, old), new) in sample.triggers.iter_mut().zip(self.last_counts).zip(counts) {
            *trigger |= new & 1 != 0 || (old & 1 == 0 && old != new);
        }
        let m = sample.quantize()?;
        self.pending.push_back((m, 0));
        self.last_counts = counts;
        Some(m)
    }
    /// Drop inputs before the next expected index, ignoring stale or future acks.
    pub fn acknowledge(&mut self, next: u32) -> bool {
        let n = next.wrapping_sub(self.first) as usize;
        if n > self.pending.len() {
            return false;
        }
        self.pending.drain(..n);
        self.first = next;
        true
    }
    fn section(&self) -> (usize, usize, usize) {
        let skip = self
            .pending
            .iter()
            .take_while(|(_, n)| *n >= 4)
            .count()
            .min(self.pending.len().saturating_sub(1));
        let count = (self.pending.len() - skip).min(MAX_MOVES);
        let angles = self
            .pending
            .iter()
            .skip(skip)
            .take(count)
            .flat_map(|(m, _)| m.rotation)
            .filter(|a| *a != 0)
            .count();
        (skip, count, 37 + count * 28 + angles * 16)
    }
    /// Write one section at an arbitrary bit offset, preserving surrounding
    /// bits. Returns the new offset. A short buffer leaves sends unchanged.
    pub fn write_moves(&mut self, bytes: &mut [u8], offset: usize) -> Option<usize> {
        let (skip, count, size) = self.section();
        let end = offset.checked_add(size)?;
        if end.div_ceil(8) > bytes.len() {
            return None;
        }
        let mut bits = Writer { bytes, pos: offset };
        bits.put(self.first.wrapping_add(skip as u32), 32);
        bits.put(count as u32, 5);
        for (m, sends) in self.pending.iter_mut().skip(skip).take(count) {
            m.write(&mut bits);
            *sends = sends.saturating_add(1);
        }
        debug_assert_eq!(bits.pos, end);
        Some(end)
    }
}

/// One per connection. Consume the complete section before updating the
/// sequence, so malformed or truncated sections never acknowledge a move.
#[derive(Default)]
pub struct MoveReceiver {
    pub next: u32,
}

impl MoveReceiver {
    pub fn receive(&mut self, bytes: &[u8], offset: usize) -> Option<(Vec<Move>, usize)> {
        let (start, mut moves, end) = read_moves(bytes, offset)?;
        let overlap = self.next.wrapping_sub(start) as i32;
        if overlap < 0 {
            self.next = start;
        } else {
            moves.drain(..(overlap as usize).min(moves.len()));
        }
        self.next = self.next.wrapping_add(moves.len() as u32);
        Some((moves, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn move_fields() {
        let active = Sample {
            axes: [-1., 1., 0.],
            rotation: [FRAC_PI_2, 0., -FRAC_PI_2],
            free_look: true,
            triggers: [true, false, false, false, false, true],
        };
        for (s, end, expected) in [
            (
                Sample::default(),
                65,
                &[0x78, 0x56, 0x34, 0x12, 1, 0x10, 4, 1, 0][..],
            ),
            (
                active,
                97,
                &[0x78, 0x56, 0x34, 0x12, 0x21, 0, 0x90, 0, 0xc0, 0, 8, 13, 1][..],
            ),
        ] {
            let mut q = MoveQueue {
                first: 0x12345678,
                ..Default::default()
            };
            let m = q.collect(s, [0; 6]).unwrap();
            assert_eq!(m.expand(), s);
            let mut buf = [0; 13];
            assert_eq!(q.write_moves(&mut buf, 0), Some(end));
            assert_eq!(&buf[..expected.len()], expected);
            assert_eq!(read_moves(expected, 0), Some((q.first, vec![m], end)));
            for n in 0..expected.len() {
                assert!(read_moves(&expected[..n], 0).is_none())
            }
        }
    }
    #[test]
    fn trigger_edges_and_precision() {
        let mut q = MoveQueue::default();
        let sample = Sample {
            axes: [-0.01, 0.99, 1.1],
            rotation: [-0.00001, 0.00001, 0.0001],
            ..Default::default()
        };
        for (count, active) in [
            (2, true),
            (2, false),
            (3, true),
            (3, true),
            (4, false),
            (6, true),
        ] {
            let m = q.collect(sample, [count; 6]).unwrap();
            assert_eq!(m.triggers, [active; 6]);
            assert_eq!(m.expand().axes, [-0.0625, 0.9375, 1.]);
            assert_eq!(m.rotation, [0, 0, 1]);
        }
        assert!(Sample {
            axes: [0., f32::NAN, 0.],
            ..sample
        }
        .quantize()
        .is_none());
    }
    #[test]
    fn unaligned_and_loss() {
        for offset in 0..8 {
            let mut q = MoveQueue::default();
            let mut peer = MoveReceiver::default();
            let mut buf = [0xff; 300];
            for _ in 0..46 {
                q.collect(Sample::default(), [0; 6]).unwrap();
            }
            assert!(q.collect(Sample::default(), [0; 6]).is_none());
            assert_eq!(q.write_moves(&mut buf[..4], offset), None);
            for _ in 0..4 {
                let end = q.write_moves(&mut buf, offset).unwrap();
                assert_eq!(end, offset + 37 + 28 * 30);
                assert_eq!(buf[0] & ((1 << offset) - 1), (1 << offset) - 1);
                assert_eq!(buf[end / 8] >> (end % 8), 255 >> (end % 8));
                assert_eq!(read_moves(&buf, offset).unwrap().0, 0);
            }
            assert_eq!(peer.receive(&buf[..20], offset), None);
            assert_eq!(peer.next, 0);
            let end = q.write_moves(&mut buf, offset).unwrap();
            let (moves, used) = peer.receive(&buf, offset).unwrap();
            assert_eq!((moves.len(), used, peer.next), (16, end, 46));
            assert!(peer.receive(&buf, offset).unwrap().0.is_empty());
            assert!(!q.acknowledge(47));
            assert!(q.acknowledge(peer.next));
            assert!(!q.acknowledge(1));
            assert_eq!(q.write_moves(&mut buf, offset), Some(offset + 37));
        }
    }
    #[test]
    fn repeated_tail_and_sequence_wrap() {
        let mut q = MoveQueue {
            first: u32::MAX,
            ..Default::default()
        };
        let mut peer = MoveReceiver { next: q.first };
        let mut bytes = [0; 64];
        let idle = q.collect(Sample::default(), [0; 6]).unwrap();
        for i in 0..6 {
            q.write_moves(&mut bytes, 0).unwrap();
            assert_eq!(read_moves(&bytes, 0).unwrap().1, [idle]);
            assert_eq!(
                peer.receive(&bytes, 0).unwrap().0.len(),
                usize::from(i == 0)
            );
        }
        let next = q.collect(Sample::default(), [1; 6]).unwrap();
        q.write_moves(&mut bytes, 0).unwrap();
        assert_eq!(peer.receive(&bytes, 0).unwrap().0, [next]);
        assert!(q.acknowledge(1));
        assert!(q.pending.is_empty());
    }
}
