//! Both directions of a connection over a network that loses packets. Each
//! packet says which ones arrived. Lost events are sent again. What else was in
//! a lost packet is up to the caller, since only the latest state matters.
use super::{
    bits::{Read, Writer},
    packet::{self, Connection, Head, Order, Packet, Rate, ACK, AHEAD, DATA, PING, SEQUENCES},
    wire::{Known, Record, Value, Wheels},
};
use std::collections::{HashMap, VecDeque};

/// Packets that may be on their way.
const WINDOW: u32 = 30;
/// Events that may be on their way. Their numbers have 7 bits.
const EVENTS: u32 = 126;
/// Texts that have a number.
const TEXTS: usize = 1 << 10;

/// `P` is what the caller wants to know again about each packet it sent.
pub struct Link<P> {
    pub inn: Connection,
    /// What the other side knows, as far as the layouts need it.
    pub out: Known,
    odd: bool,
    /// The last packet sent, and the last one that the other side mentioned.
    sent: u32,
    answered: u32,
    /// Which packets arrived here, the latest in the lowest bit.
    arrived: u32,
    /// The last packet from the other side when each of ours was sent, and up
    /// to where it knows what arrived.
    heard: [u32; 32],
    told: u32,
    next_event: u32,
    events: VecDeque<(u32, Record)>,
    flying: VecDeque<Flying<P>>,
    texts: HashMap<Box<str>, (u32, u64)>,
    uses: u64,
}
struct Flying<P> {
    number: u32,
    events: Vec<(u32, Record)>,
    rest: P,
}
/// What became of a packet that we sent.
pub struct Fate<P> {
    pub arrived: bool,
    /// The events in it, if it arrived.
    pub events: Vec<Record>,
    pub rest: P,
}
pub struct Received<P> {
    pub fates: Vec<Fate<P>>,
    pub packet: Option<Packet>,
    /// The other side wants a sign of life.
    pub asked: bool,
}

impl<P> Link<P> {
    /// `reads` is the first layout of the packets that come in: `packet` from a
    /// server and `client` from a player.
    pub fn new(protocol: u32, odd: bool, reads: &'static str, wheels: [Wheels; 2]) -> Self {
        let [inn, out] = wheels.map(|wheels| Known {
            protocol,
            wheels: Some(wheels),
            ..Known::default()
        });
        Self {
            inn: Connection::new(inn, reads),
            out,
            odd,
            sent: 0,
            answered: 0,
            arrived: 0,
            heard: [0; 32],
            told: 0,
            next_event: 0,
            events: VecDeque::new(),
            flying: VecDeque::new(),
            texts: HashMap::new(),
            uses: 0,
        }
    }
    /// Send an event as soon as there is room.
    pub fn post(&mut self, event: Record) {
        self.events.push_back((self.next_event, event));
        self.next_event += 1;
    }
    /// Everything so far has arrived. For a recording, which loses nothing.
    pub fn arrive(&mut self) -> Vec<Fate<P>> {
        let numbers = self.answered + 1..=self.sent;
        self.answered = self.sent;
        numbers.filter_map(|n| self.settle(n, true)).collect()
    }
    /// The other side knows of all this in another way.
    pub fn forget_events(&mut self) {
        self.events.clear();
    }
    /// The last packet sent, and the event that comes next.
    pub fn place(&self) -> (u32, u32) {
        let waiting = self.events.front().map(|event| event.0);
        (self.sent, waiting.unwrap_or(self.next_event))
    }
    /// The texts that have a number.
    pub fn texts(&self) -> impl Iterator<Item = (u32, &str)> {
        self.texts.iter().map(|(text, (n, _))| (*n, &**text))
    }
    /// The numbers of both directions, as a recording starts with them.
    pub fn counts(&self) -> [u32; 38] {
        let mut counts = [0; 38];
        for back in 0..32.min(self.sent + 1) {
            let slot = (self.sent - back) as usize % 32;
            counts[slot] = self.heard[slot];
        }
        counts[32..].copy_from_slice(&[
            self.inn.sequence,
            self.answered,
            self.sent,
            self.arrived,
            self.odd.into(),
            self.told,
        ]);
        counts
    }
    /// Events that haven't left yet.
    pub fn backlog(&self) -> usize {
        self.events.len()
    }
    /// The number of a text. If it has none yet, the text itself goes first.
    pub fn tag(&mut self, text: &str) -> Value {
        self.uses += 1;
        if let Some((number, used)) = self.texts.get_mut(text) {
            *used = self.uses;
            return Value::Tag(*number);
        }
        let mut number = self.texts.len() as u32;
        if self.texts.len() == TEXTS {
            let oldest = self.texts.iter().min_by_key(|(_, (_, used))| *used);
            let oldest = oldest.map(|(text, _)| text.clone()).expect("a text");
            number = self.texts.remove(&oldest).expect("a text").0;
        }
        self.texts.insert(text.into(), (number, self.uses));
        self.post(Record {
            class: "NetStringEvent",
            fields: vec![
                ("index", Value::Tag(number)),
                ("text", Value::Text(text.into())),
            ],
        });
        Value::Tag(number)
    }

    pub fn receive(&mut self, bytes: &[u8]) -> Read<Received<P>> {
        let mut received = Received {
            fates: Vec::new(),
            packet: None,
            asked: false,
        };
        let head = Head::read(&mut super::bits::Reader::new(bytes))?;
        let answered = self.answered + head.seen.wrapping_sub(self.answered) % SEQUENCES;
        let before = self.inn.sequence;
        let ahead = head.number.wrapping_sub(before) % SEQUENCES;
        if head.odd != self.odd || answered > self.sent || ahead > AHEAD {
            return Ok(received);
        }
        self.arrived = self.arrived.checked_shl(ahead).unwrap_or(0);
        // One that a sign of life with the same number has overtaken isn't read,
        // so it has to count as lost.
        if head.kind == DATA && ahead > 0 {
            self.arrived |= 1;
        }
        for number in self.answered + 1..=answered {
            let back = answered - number;
            let bits = head.arrived.get(back as usize / 8).copied().unwrap_or(0);
            let arrived = bits >> (back % 8) & 1 != 0;
            if arrived {
                self.told = self.heard[number as usize % self.heard.len()];
            }
            received.fates.extend(self.settle(number, arrived));
        }
        self.answered = answered;
        self.told = self.told.max((before + ahead).saturating_sub(32));
        received.packet = self.inn.receive(bytes)?;
        received.asked = head.kind == PING;
        Ok(received)
    }
    fn settle(&mut self, number: u32, arrived: bool) -> Option<Fate<P>> {
        let flying = self.flying.pop_front_if(|flying| flying.number == number)?;
        let mut events = flying.events;
        if !arrived {
            let all = events.drain(..).chain(self.events.drain(..));
            let mut all: Vec<_> = all.collect();
            all.sort_by_key(|event| event.0);
            self.events = all.into();
        }
        Some(Fate {
            arrived,
            events: events.into_iter().map(|event| event.1).collect(),
            rest: flying.rest,
        })
    }

    fn head(&self, kind: u32) -> Head {
        let count = (self.inn.sequence - self.told).div_ceil(8).min(4);
        Head {
            odd: self.odd,
            number: self.sent % SEQUENCES,
            seen: self.inn.sequence % SEQUENCES,
            kind,
            arrived: self.arrived.to_le_bytes()[..count as usize].to_vec(),
        }
    }
    /// A packet without content. It still says what arrived here.
    pub fn sign(&self, answer: bool) -> Vec<u8> {
        let mut bits = Writer::default();
        self.head(if answer { ACK } else { PING }).write(&mut bits);
        bits.bytes
    }
    /// Too much is on its way without an answer.
    pub fn is_full(&self) -> bool {
        self.sent - self.answered >= WINDOW
    }
    /// The next packet: the view, waiting events, then whatever `more` adds. It
    /// is full once it is longer than `size` bytes.
    pub fn send(
        &mut self,
        size: usize,
        rates: [Option<Rate>; 2],
        view: &Record,
        more: impl FnOnce(&mut Writer, &mut Known) -> Read<P>,
    ) -> Read<Vec<u8>> {
        self.sent += 1;
        self.heard[self.sent as usize % self.heard.len()] = self.inn.sequence;
        let mut bits = Writer::default();
        self.head(DATA).write(&mut bits);
        packet::write_view(&mut bits, &mut self.out, rates, view)?;
        bits.flag(false);
        let oldest = self.flying.iter().flat_map(|flying| &flying.events);
        let oldest = oldest.chain(self.events.front()).map(|event| event.0).min();
        // Those that go into this packet count as well.
        let last = oldest.unwrap_or(0) + EVENTS;
        let mut order = Order::default();
        let mut events = Vec::new();
        while bits.bytes.len() < size {
            let Some((number, event)) = self.events.pop_front_if(|event| event.0 < last) else {
                break;
            };
            order.write(&mut bits, &mut self.out, number, &event)?;
            events.push((number, event));
        }
        bits.flag(false);
        let rest = more(&mut bits, &mut self.out)?;
        self.flying.push_back(Flying {
            number: self.sent,
            events,
            rest,
        });
        Ok(bits.bytes)
    }
}
