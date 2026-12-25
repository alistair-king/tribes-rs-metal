//! Base GameConnection fields around a client move list. The control
//! object's 32-bit value is opaque. Framing and ghost updates are separate.
use super::{Move, MoveQueue, MoveReceiver, Reader, Writer};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientFields {
    pub first_person: bool,
    pub control_value: u32,
    /// Optional camera FOV update, whole degrees.
    pub fov: Option<u8>,
}

impl MoveQueue {
    /// Write only the client section. Failure cannot spend a resend.
    pub fn write_client(
        &mut self,
        bytes: &mut [u8],
        offset: usize,
        fields: ClientFields,
    ) -> Option<usize> {
        let start = offset.checked_add(33)?;
        let end = start.checked_add(self.section().2)?;
        let next = end.checked_add(if fields.fov.is_some() { 9 } else { 1 })?;
        if next.div_ceil(8) > bytes.len() {
            return None;
        }
        let mut bits = Writer { bytes, pos: offset };
        bits.put(u32::from(fields.first_person), 1);
        bits.put(fields.control_value, 32);
        let pos = self.write_moves(bytes, start)?;
        let mut bits = Writer { bytes, pos };
        bits.put(u32::from(fields.fov.is_some()), 1);
        if let Some(fov) = fields.fov {
            bits.put(u32::from(fov.clamp(1, 179)), 8)
        }
        Some(bits.pos)
    }
    pub fn read_ack(&mut self, bytes: &[u8], offset: usize) -> Option<usize> {
        let mut bits = Reader::at(bytes, offset);
        self.acknowledge(bits.int(32).ok()?).then_some(bits.pos)
    }
}

#[derive(Default)]
pub struct Inbox {
    receiver: MoveReceiver,
    pending: VecDeque<Move>,
}

impl Inbox {
    /// Decode into temporary state. A bad suffix must not advance the cursor.
    pub fn receive(&mut self, bytes: &[u8], offset: usize) -> Option<(ClientFields, usize)> {
        let mut bits = Reader::at(bytes, offset);
        let first_person = bits.int(1).ok()? != 0;
        let control_value = bits.int(32).ok()?;
        let mut next = MoveReceiver {
            next: self.receiver.next,
        };
        let (moves, end) = next.receive(bytes, bits.pos)?;
        // Bound local buffering to what a base client can have in flight.
        if self.pending.len() + moves.len() > super::MAX_PENDING {
            return None;
        }
        bits.pos = end;
        let fov = if bits.int(1).ok()? != 0 {
            Some(bits.int(8).ok()?.clamp(1, 179) as u8)
        } else {
            None
        };
        self.pending.extend(moves);
        self.receiver = next;
        Some((
            ClientFields {
                first_person,
                control_value,
                fov,
            },
            bits.pos,
        ))
    }
    pub fn take_move(&mut self) -> Option<Move> {
        self.pending.pop_front()
    }
    /// Acknowledge processed moves, not merely received ones.
    pub fn write_ack(&self, bytes: &mut [u8], offset: usize) -> Option<usize> {
        if offset.checked_add(32)?.div_ceil(8) > bytes.len() {
            return None;
        }
        let mut bits = Writer { bytes, pos: offset };
        bits.put(
            self.receiver.next.wrapping_sub(self.pending.len() as u32),
            32,
        );
        Some(bits.pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Sample;

    #[test]
    fn partial_ack_and_reordered_move_sections() {
        let mut q = MoveQueue::default();
        let mut peer = Inbox::default();
        let fields = ClientFields {
            first_person: true,
            control_value: 0x82f53311,
            fov: Some(110),
        };
        let mut buf = [0xff; 48];
        let a = q.collect(Sample::default(), [0; 6]).unwrap();
        let end = q.write_client(&mut buf, 3, fields).unwrap();
        assert_eq!(end, 3 + 33 + 37 + 28 + 9);
        let first = buf;
        let b = q.collect(Sample::default(), [1; 6]).unwrap();
        let end = q.write_client(&mut buf, 3, fields).unwrap();
        assert!(peer.receive(&buf[..(end - 8) / 8], 3).is_none());
        assert!(peer.take_move().is_none());
        assert_eq!(peer.receive(&buf, 3), Some((fields, end)));
        assert_eq!(peer.receive(&first, 3).unwrap().0, fields);
        let mut ack = [0xff; 5];
        assert_eq!(peer.write_ack(&mut ack, 7), Some(39));
        assert_eq!(q.read_ack(&ack, 7), Some(39));
        assert_eq!(q.pending.len(), 2);
        assert_eq!(peer.take_move(), Some(a));
        peer.write_ack(&mut ack, 7).unwrap();
        q.read_ack(&ack, 7).unwrap();
        assert_eq!(q.pending.len(), 1);
        assert_eq!(peer.take_move(), Some(b));
        assert!(peer.take_move().is_none());
        peer.write_ack(&mut ack, 7).unwrap();
        q.read_ack(&ack, 7).unwrap();
        assert!(q.pending.is_empty());
    }

    #[test]
    fn short_buffer_preserves_bytes_and_sends() {
        let mut q = MoveQueue::default();
        q.collect(Sample::default(), [0; 6]).unwrap();
        let mut buf = [0xaa; 14];
        let fields = ClientFields {
            fov: Some(200),
            ..Default::default()
        };
        assert!(q.write_client(&mut buf[..13], 0, fields).is_none());
        assert_eq!(buf, [0xaa; 14]);
        assert_eq!(q.pending[0].1, 0);
        assert_eq!(q.write_client(&mut buf, 0, fields), Some(107));
        assert_eq!(Inbox::default().receive(&buf, 0).unwrap().0.fov, Some(179));
        assert!(q.write_client(&mut buf, usize::MAX, fields).is_none());
    }
}
