//! One packet from a server: what the player's own view needs, then events,
//! then changes to objects.
use super::{
    bits::{Read, Reader},
    wire::{self, Known, Record, Value, Wheels},
};
use std::collections::BTreeMap;

/// The side of a connection that receives.
pub struct Connection {
    pub known: Known,
    /// The last packet that arrived.
    sequence: u32,
    /// The next event that must be carried out, and later ones that wait.
    next_event: u32,
    waiting: BTreeMap<u32, Record>,
}
#[derive(Debug, Default)]
pub struct Packet {
    pub view: Record,
    /// The events to carry out now, in this order.
    pub events: Vec<Record>,
    pub objects: Vec<(u32, Change)>,
}
#[derive(Debug)]
pub enum Change {
    New(Record),
    Update(Record),
    Delete,
}

const SEQUENCES: u32 = 1 << 9;
/// Packets further ahead than this are from another time.
const AHEAD: u32 = 31;
const EVENTS: u32 = 1 << 7;
/// The server is about to show another mission.
const END_GHOSTING: i64 = 2;

impl Connection {
    /// Go on from the picture at the start of a recording.
    pub fn resume(protocol: u32, start: &[u8], wheels: Wheels) -> Read<(Self, Record)> {
        let mut known = Known {
            protocol,
            wheels: Some(wheels),
            ..Known::default()
        };
        let mut bits = Reader::new(start);
        let start = wire::read(&mut bits, &mut known, "start", true)?;
        if bits.left() >= 16 {
            return Err(format!("{} bits are left at the start", bits.left()));
        }
        let link: Vec<_> = start.all("link").collect();
        let Some(Value::Word(sequence)) = link.get(32) else {
            return Err("the start has no packet number".into());
        };
        let connection = Self {
            known,
            sequence: *sequence,
            next_event: start.int("eventSequence").unwrap_or(0) as u32,
            waiting: BTreeMap::new(),
        };
        Ok((connection, start))
    }
    /// Read a packet. It gives nothing if it holds nothing new.
    pub fn receive(&mut self, bytes: &[u8]) -> Read<Option<Packet>> {
        let bits = &mut Reader::new(bytes);
        bits.int(2)?; // that this is a packet of a game, and of which connection
        let number = bits.int(9)?;
        bits.int(9)?;
        let kind = bits.int(2)?;
        let acknowledged = bits.int(3)?;
        if acknowledged > 4 {
            return Err("bad acknowledgement".into());
        }
        bits.int(8 * acknowledged as usize)?;
        let ahead = number.wrapping_sub(self.sequence) % SEQUENCES;
        if ahead > AHEAD {
            return Ok(None);
        }
        self.sequence += ahead;
        if ahead == 0 || kind != 0 {
            return Ok(None);
        }
        for _ in 0..2 {
            // How often and how much to send.
            if bits.flag()? {
                bits.int(20)?;
            }
        }
        bits.share_text();
        let mut packet = Packet {
            view: wire::read(bits, &mut self.known, "packet", false)?,
            ..Packet::default()
        };
        self.events(bits, &mut packet)?;
        self.objects(bits, &mut packet)?;
        if bits.left() >= 8 {
            return Err(format!("{} bits are left", bits.left()));
        }
        Ok(Some(packet))
    }
    fn events(&mut self, bits: &mut Reader<'_>, packet: &mut Packet) -> Read<()> {
        while bits.flag()? {
            let event = self.event(bits)?;
            packet.events.push(event);
        }
        // Those that must arrive, and in order.
        let mut last = None;
        while bits.flag()? {
            let number = match last {
                Some(last) if bits.flag()? => (last + 1) % EVENTS,
                None if bits.flag()? => EVENTS - 1,
                _ => bits.int(7)?,
            };
            last = Some(number);
            let ahead = number.wrapping_sub(self.next_event) % EVENTS;
            let event = self.event(bits)?;
            self.waiting.insert(self.next_event + ahead, event);
        }
        while let Some(event) = self.waiting.remove(&self.next_event) {
            self.next_event += 1;
            packet.events.push(event);
        }
        Ok(())
    }
    fn event(&mut self, bits: &mut Reader<'_>) -> Read<Record> {
        let class = wire::event_class(self.known.protocol, bits.int(6)?)?;
        let event = wire::read(bits, &mut self.known, class, true)?;
        if class == "GhostingMessageEvent" && event.int("message") == Some(END_GHOSTING) {
            self.known.ghosts.clear();
        }
        Ok(event)
    }
    fn objects(&mut self, bits: &mut Reader<'_>, packet: &mut Packet) -> Read<()> {
        if !bits.flag()? {
            return Ok(());
        }
        let width = bits.int(3)? as usize + 3;
        while bits.flag()? {
            let index = bits.int(width)?;
            let change = if bits.flag()? {
                self.known.ghosts.remove(&index);
                Change::Delete
            } else if let Some(ghost) = self.known.ghosts.get(&index).copied() {
                self.known.datablock = ghost.datablock;
                let object = wire::read(bits, &mut self.known, ghost.class, false)?;
                if object.int("datablock").is_some() {
                    self.known.remember(index, &object);
                }
                Change::Update(object)
            } else {
                let class = wire::object_class(self.known.protocol, bits.int(7)?)?;
                let object = wire::read(bits, &mut self.known, class, true)?;
                self.known.remember(index, &object);
                Change::New(object)
            };
            packet.objects.push((index, change));
        }
        Ok(())
    }
}
