//! Events on their way in both directions. Those that must arrive are sent
//! again until they did, and take place in the right order.
use super::packet::{self, Body, Numbered, Rates, BEFORE_FIRST, EVENTS};
use crate::network::{
    bits::{Read, Writer},
    packet::Change,
    wire::{Known, Record, Value, FIRST},
};
use std::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

/// Events that must arrive, brought back into their order.
#[derive(Default)]
pub struct Order {
    next: u32,
    waiting: BTreeMap<u32, Record>,
}
impl Order {
    /// The events to carry out now.
    pub fn sort(&mut self, events: Vec<Numbered>) -> Vec<Record> {
        let mut now = Vec::new();
        for (number, event) in events {
            let Some(number) = number else {
                now.push(event);
                continue;
            };
            let ahead = number.wrapping_sub(self.next) % EVENTS;
            self.waiting.insert(self.next + ahead, event);
            while let Some(event) = self.waiting.remove(&self.next) {
                self.next += 1;
                now.push(event);
            }
        }
        now
    }
}

/// Events that wait for a packet, or for word that they arrived.
#[derive(Default)]
pub struct Post {
    /// The next one that gets a number.
    next: u32,
    /// Those that got lost have one, and come first.
    waiting: VecDeque<(Option<u32>, Record)>,
    /// Those that only make sense now. Nobody misses them.
    passing: Vec<Record>,
    /// By the packets that they are in.
    flying: BTreeMap<u32, Vec<(u32, Record)>>,
}
impl Post {
    pub fn push(&mut self, event: Record) {
        self.waiting.push_back((None, event));
    }
    /// Something that may get lost.
    pub fn mention(&mut self, event: Record) {
        self.passing.push(event);
    }
    /// Something of a class still didn't arrive.
    pub fn has(&self, class: &str) -> bool {
        let flying = self.flying.values().flatten().map(|event| &event.1);
        let mut all = flying.chain(self.waiting.iter().map(|event| &event.1));
        all.any(|event| event.class == class)
    }
    /// Write events until the packet has so many bits. Returns those that are
    /// in it, and an error for one that can't be written.
    pub fn fill(
        &mut self,
        bits: &mut Writer,
        known: &mut Known,
        most: usize,
    ) -> (Vec<(u32, Record)>, Read<()>) {
        let mut done = Vec::new();
        let mut result = Ok(());
        let flying = self.flying.values().flatten().map(|event| event.0);
        let numbers = flying.chain(self.waiting.iter().filter_map(|event| event.0));
        let oldest = numbers.min().unwrap_or(self.next);
        let mut last = BEFORE_FIRST;
        let start = bits.pos;
        bits.flag(true);
        while bits.pos <= most {
            let Some((number, event)) = self.waiting.pop_front() else {
                break;
            };
            let full = number.unwrap_or(self.next);
            // The other side has to tell the numbers apart.
            if full - oldest >= EVENTS - 2 {
                self.waiting.push_front((number, event));
                break;
            }
            let (place, before) = (bits.pos, last);
            let number = Some(full % EVENTS);
            if let Err(e) = packet::write_event(bits, known, &mut last, number, &event) {
                bits.back_to(place);
                (last, result) = (before, Err(e));
                continue;
            }
            self.next = self.next.max(full + 1);
            done.push((full, event));
        }
        let mut count = done.len();
        for event in std::mem::take(&mut self.passing) {
            let place = bits.pos;
            if place > most {
                break;
            }
            match packet::write_event(bits, known, &mut last, None, &event) {
                Ok(()) => count += 1,
                Err(e) => {
                    bits.back_to(place);
                    result = Err(e);
                }
            }
        }
        if count == 0 {
            bits.back_to(start);
        }
        bits.flag(false);
        (done, result)
    }
    /// These left with a packet.
    pub fn sent(&mut self, packet: u32, events: Vec<(u32, Record)>) {
        if !events.is_empty() {
            self.flying.insert(packet, events);
        }
    }
    /// What became of a packet.
    pub fn settle(&mut self, packet: u32, arrived: bool) {
        let events = self.flying.remove(&packet).unwrap_or_default();
        if !arrived {
            let events = events
                .into_iter()
                .map(|(number, event)| (Some(number), event));
            self.waiting.extend(events);
            let order = |event: &(Option<u32>, Record)| event.0.unwrap_or(u32::MAX);
            self.waiting.make_contiguous().sort_by_key(order);
        }
    }
    /// Nothing waits for a packet.
    pub fn is_sent(&self) -> bool {
        self.waiting.is_empty()
    }
    /// All of them arrived.
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty() && self.flying.is_empty()
    }
}
/// A call of a function of the other side.
pub fn remote(name: &str, args: &[Rc<str>]) -> Record {
    /// Their number has 5 bits.
    const MOST: usize = 30;
    let args = &args[..args.len().min(MOST)];
    let text = |text: &str| Value::Text(text.to_owned());
    let mut fields = vec![
        ("count", Value::Number(args.len() as f64)),
        ("function", text(name)),
    ];
    fields.extend(args.iter().map(|arg| ("arg", text(arg))));
    Record {
        class: "RemoteCommandEvent",
        fields,
    }
}
/// The name of such a function and what it gets.
pub fn called(event: &Record) -> Option<(Rc<str>, Vec<Rc<str>>)> {
    let name = event
        .text("function")
        .filter(|_| event.class == "RemoteCommandEvent")?;
    let args = event.all("arg").map(|arg| match arg {
        Value::Text(text) => Rc::from(&**text),
        _ => "".into(),
    });
    Some((name.into(), args.collect()))
}

/// The receiving side of a player.
pub struct Link {
    pub known: Known,
    order: Order,
}
#[derive(Debug, Default)]
pub struct Packet {
    pub rates: Rates,
    /// The events to carry out now, in this order.
    pub events: Vec<Record>,
    /// What the server says to this player alone.
    pub view: Option<Record>,
    pub objects: Vec<(u32, Change)>,
    /// The objects that everyone always sees are complete.
    pub complete: bool,
}
impl Default for Link {
    fn default() -> Self {
        let known = Known {
            protocol: FIRST,
            ..Known::default()
        };
        Self {
            known,
            order: Order::default(),
        }
    }
}
impl Link {
    pub fn receive(&mut self, bytes: &[u8]) -> Read<Packet> {
        let body = Body::read(bytes, &mut self.known)?;
        let objects = body.objects.unwrap_or_default();
        Ok(Packet {
            rates: body.rates,
            events: self.order.sort(body.events.unwrap_or_default()),
            view: body.view,
            complete: objects.always == Some(true),
            objects: (objects.list.into_iter())
                .map(|(index, change, _)| (index, change))
                .collect(),
        })
    }
}
