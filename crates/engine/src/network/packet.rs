//! Packets: how a player sees or steers, then events, then what changed about
//! objects.
use super::{
    bits::{Read, Reader, Writer},
    wire::{self, Known, Record, Value, Wheels},
};
use std::collections::BTreeMap;

/// The side of a connection that receives.
pub struct Connection {
    pub known: Known,
    /// The first layout in its packets.
    side: &'static str,
    /// The last packet that arrived.
    pub sequence: u32,
    /// The next event that must be carried out, and later ones that wait.
    next_event: u32,
    waiting: BTreeMap<u32, Record>,
}
#[derive(Debug, Default)]
pub struct Packet {
    /// How the other side sends, and how we may at most.
    pub rates: [Option<Rate>; 2],
    pub view: Record,
    /// The events to carry out now, in this order.
    pub events: Vec<Record>,
    pub objects: Vec<(u32, Change)>,
}
#[derive(Debug, PartialEq)]
pub enum Change {
    New(Record),
    Update(Record),
    Delete,
}

pub const SEQUENCES: u32 = 1 << 9;
/// Packets further ahead than this are from another time.
pub const AHEAD: u32 = 31;
const EVENTS: u32 = 1 << 7;
/// Where counting starts in a packet, so that the next one is the last number.
const BEFORE_FIRST: u32 = EVENTS - 2;
/// The server is about to show another mission.
const END_GHOSTING: i64 = 2;

impl Connection {
    pub fn new(known: Known, side: &'static str) -> Self {
        Self {
            known,
            side,
            sequence: 0,
            next_event: 0,
            waiting: BTreeMap::new(),
        }
    }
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
            sequence: *sequence,
            next_event: start.int("eventSequence").unwrap_or(0) as u32,
            ..Self::new(known, "packet")
        };
        Ok((connection, start))
    }
    /// The number of the next event, unless later ones wait for it.
    pub fn settled(&self) -> Option<u32> {
        self.waiting.is_empty().then_some(self.next_event)
    }
    /// Read a packet. It gives nothing if it holds nothing new.
    pub fn receive(&mut self, bytes: &[u8]) -> Read<Option<Packet>> {
        let bits = &mut Reader::new(bytes);
        let head = Head::read(bits)?;
        let ahead = head.number.wrapping_sub(self.sequence) % SEQUENCES;
        if ahead > AHEAD {
            return Ok(None);
        }
        self.sequence += ahead;
        if ahead == 0 || head.kind != DATA {
            return Ok(None);
        }
        let mut body = Body::read(bits, &mut self.known, self.side)?;
        for (number, event) in body.ordered {
            let ahead = number.wrapping_sub(self.next_event) % EVENTS;
            self.waiting.insert(self.next_event + ahead, event);
        }
        while let Some(event) = self.waiting.remove(&self.next_event) {
            self.next_event += 1;
            body.events.push(event);
        }
        Ok(Some(Packet {
            rates: body.rates,
            view: body.view,
            events: body.events,
            objects: body.objects.changes,
        }))
    }
}

/// Milliseconds between two packets, and how many bytes one has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate {
    pub pause: u32,
    pub size: u32,
}

/// What every packet starts with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    /// Tells this connection from the one before it.
    pub odd: bool,
    pub number: u32,
    /// The last packet that arrived from the other side.
    pub seen: u32,
    pub kind: u32,
    /// Which of the packets up to that one arrived, one bit each.
    pub arrived: Vec<u8>,
}
pub const DATA: u32 = 0;
/// Asks for an answer, and the answer.
pub const PING: u32 = 1;
pub const ACK: u32 = 2;
impl Head {
    pub fn read(bits: &mut Reader<'_>) -> Read<Self> {
        bits.flag()?; // that this is no message from outside a connection
        let odd = bits.flag()?;
        let (number, seen, kind) = (bits.int(9)?, bits.int(9)?, bits.int(2)?);
        let count = bits.int(3)?;
        if count > 4 {
            return Err("bad acknowledgement".into());
        }
        let arrived = (0..count).map(|_| bits.int(8).map(|n| n as u8));
        Ok(Self {
            odd,
            number,
            seen,
            kind,
            arrived: arrived.collect::<Read<_>>()?,
        })
    }
    pub fn write(&self, bits: &mut Writer) {
        bits.flag(true);
        bits.flag(self.odd);
        bits.int(self.number, 9);
        bits.int(self.seen, 9);
        bits.int(self.kind, 2);
        bits.int(self.arrived.len() as u32, 3);
        for byte in &self.arrived {
            bits.int((*byte).into(), 8);
        }
    }
}
/// The rest of a packet with data.
#[derive(Debug, Default, PartialEq)]
pub struct Body {
    /// How often and how much to send, if that changed.
    pub rates: [Option<Rate>; 2],
    pub view: Record,
    /// Events that may get lost.
    pub events: Vec<Record>,
    /// Those that must arrive in order, with their numbers.
    pub ordered: Vec<(u32, Record)>,
    pub objects: Objects,
}
#[derive(Debug, Default, PartialEq)]
pub struct Objects {
    /// Bits of an object's number, at least 3.
    pub width: u32,
    pub changes: Vec<(u32, Change)>,
}
impl Body {
    /// `side` is the layout of the first part: `packet` from a server, and
    /// `client` from a player. Only servers send objects.
    pub fn read(bits: &mut Reader<'_>, known: &mut Known, side: &'static str) -> Read<Self> {
        let mut body = Self::default();
        for rate in &mut body.rates {
            if bits.flag()? {
                *rate = Some(Rate {
                    pause: bits.int(10)?,
                    size: bits.int(10)?,
                });
            }
        }
        bits.share_text();
        body.view = wire::read(bits, known, side, false)?;
        while bits.flag()? {
            body.events.push(event(bits, known)?);
        }
        let mut last = BEFORE_FIRST;
        while bits.flag()? {
            last = if bits.flag()? {
                (last + 1) % EVENTS
            } else {
                bits.int(7)?
            };
            body.ordered.push((last, event(bits, known)?));
        }
        if side == "packet" {
            body.objects = Objects::read(bits, known)?;
        }
        if bits.left() >= 8 {
            return Err(format!("{} bits are left", bits.left()));
        }
        Ok(body)
    }
    pub fn write(&self, bits: &mut Writer, known: &mut Known) -> Read<()> {
        write_view(bits, known, self.rates, &self.view)?;
        for event in &self.events {
            bits.flag(true);
            write_event(bits, known, event)?;
        }
        bits.flag(false);
        let mut order = Order::default();
        for (number, event) in &self.ordered {
            order.write(bits, known, *number, event)?;
        }
        bits.flag(false);
        if self.view.class == "packet" {
            self.objects.write(bits, known)?;
        }
        Ok(())
    }
}
/// Everything before the events.
pub fn write_view(
    bits: &mut Writer,
    known: &mut Known,
    rates: [Option<Rate>; 2],
    view: &Record,
) -> Read<()> {
    for rate in rates {
        bits.flag(rate.is_some());
        if let Some(rate) = rate {
            bits.int(rate.pause, 10);
            bits.int(rate.size, 10);
        }
    }
    bits.share_text();
    // Until the packet names a place, all places are sent exactly.
    known.origin = [f32::INFINITY; 3];
    wire::write(bits, known, view, false)
}
fn write_event(bits: &mut Writer, known: &mut Known, event: &Record) -> Read<()> {
    let class = wire::class_number(wire::List::Events, known.protocol, event.class);
    bits.int(class, 6);
    wire::write(bits, known, event, true)?;
    known.note(event);
    Ok(())
}
/// Writes events with their numbers.
#[derive(Default)]
pub struct Order {
    last: Option<u32>,
}
impl Order {
    pub fn write(
        &mut self,
        bits: &mut Writer,
        known: &mut Known,
        number: u32,
        event: &Record,
    ) -> Read<()> {
        bits.flag(true);
        let number = number % EVENTS;
        let follows = self.last.is_some_and(|last| number == (last + 1) % EVENTS);
        bits.flag(follows);
        if !follows {
            bits.int(number, 7);
        }
        self.last = Some(number);
        write_event(bits, known, event)
    }
}
fn event(bits: &mut Reader<'_>, known: &mut Known) -> Read<Record> {
    let class = wire::event_class(known.protocol, bits.int(6)?)?;
    let event = wire::read(bits, known, class, true)?;
    known.note(&event);
    Ok(event)
}
impl Known {
    /// An event may end what was known.
    fn note(&mut self, event: &Record) {
        if event.class == "GhostingMessageEvent" && event.int("message") == Some(END_GHOSTING) {
            self.ghosts.clear();
            self.control = None;
        }
    }
}
impl Objects {
    fn read(bits: &mut Reader<'_>, known: &mut Known) -> Read<Self> {
        let mut objects = Self::default();
        if !bits.flag()? {
            return Ok(objects);
        }
        objects.width = bits.int(3)? + 3;
        while bits.flag()? {
            let change = Change::read(bits, known, objects.width as usize)?;
            objects.changes.push(change);
        }
        Ok(objects)
    }
    fn write(&self, bits: &mut Writer, known: &mut Known) -> Read<()> {
        bits.flag(self.width > 0);
        if self.width == 0 {
            return Ok(());
        }
        bits.int(self.width - 3, 3);
        for (index, change) in &self.changes {
            change.write(bits, known, *index, self.width as usize)?;
        }
        bits.flag(false);
        Ok(())
    }
}
impl Change {
    /// After the flag that says there is another one.
    pub fn read(bits: &mut Reader<'_>, known: &mut Known, width: usize) -> Read<(u32, Self)> {
        let index = bits.int(width)?;
        known.direct = known.control == Some(index);
        let change = if bits.flag()? {
            known.ghosts.remove(&index);
            known.control.take_if(|control| *control == index);
            Self::Delete
        } else if let Some(ghost) = known.ghosts.get(&index).copied() {
            known.datablock = ghost.datablock;
            let object = wire::read(bits, known, ghost.class, false)?;
            if object.int("datablock").is_some() {
                known.remember(index, &object);
            }
            Self::Update(object)
        } else {
            let class = wire::object_class(known.protocol, bits.int(7)?)?;
            let object = wire::read(bits, known, class, true)?;
            known.remember(index, &object);
            Self::New(object)
        };
        Ok((index, change))
    }
    /// `width` is how many bits the numbers in this packet have.
    pub fn write(
        &self,
        bits: &mut Writer,
        known: &mut Known,
        index: u32,
        width: usize,
    ) -> Read<()> {
        bits.flag(true);
        bits.int(index, width);
        bits.flag(*self == Self::Delete);
        match self {
            Self::Delete => {
                known.ghosts.remove(&index);
            }
            Self::Update(object) => {
                let ghost = known.ghosts.get(&index);
                known.datablock = ghost.and_then(|ghost| ghost.datablock);
                wire::write(bits, known, object, false)?;
                if object.int("datablock").is_some() {
                    known.remember(index, object);
                }
            }
            Self::New(object) => {
                let find = wire::List::Objects;
                bits.int(wire::class_number(find, known.protocol, object.class), 7);
                wire::write(bits, known, object, true)?;
                known.remember(index, object);
            }
        }
        Ok(())
    }
}
