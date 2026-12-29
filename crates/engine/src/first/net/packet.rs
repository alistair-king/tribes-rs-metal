//! What a server puts into one packet for a player.
use crate::first::player::Move;
use crate::network::{
    bits::{Read, Reader, Writer},
    packet::{Change, Rate},
    wire::{self, Known, List, Record, FIRST},
};

/// Events that must arrive have numbers up to here, then again from 0.
pub const EVENTS: u32 = 1 << 7;
/// Where counting starts in a packet.
pub const BEFORE_FIRST: u32 = EVENTS - 4;
/// What comes after an event without a number is counted from here.
const NO_NUMBER: u32 = EVENTS - 2;

/// How often packets come, and how large they are.
pub type Rates = [Option<Rate>; 2];
/// An event, with its number if it must arrive.
pub type Numbered = (Option<u32>, Record);

#[derive(Debug, Default, PartialEq)]
pub struct Body {
    /// What the sender does from now on, and what it wants from the other.
    pub rates: Rates,
    pub events: Option<Vec<Numbered>>,
    /// What the server says to this player alone.
    pub view: Option<Record>,
    pub objects: Option<Objects>,
}
#[derive(Debug, Default, PartialEq)]
pub struct Objects {
    /// The objects that everyone always sees come first. This says if they
    /// are complete now.
    pub always: Option<bool>,
    /// The bits of the numbers of the objects.
    pub width: usize,
    /// With new objects of the first kind comes their number on the server.
    pub list: Vec<(u32, Change, Option<u32>)>,
}

/// What the program of a player puts into one packet.
#[derive(Debug, Default, PartialEq)]
pub struct Request {
    pub rates: Rates,
    pub events: Option<Vec<Numbered>>,
    pub wishes: Option<Wishes>,
}
#[derive(Debug, Default, PartialEq)]
pub struct Wishes {
    /// How many degrees the player sees from side to side.
    pub wide: f32,
    /// They look at themselves from outside. Only version 1.40 says it.
    pub is_outside: bool,
    /// The number of the first move. They go on until the server knows them.
    pub first: u32,
    pub moves: Vec<Wish>,
}
/// A move, and the number of the item that the player uses with it.
pub type Wish = (Move, Option<u8>);
/// More moves than this don't wait.
pub const MOST_WISHES: usize = 30;
/// The widest view that a player can tell.
const WIDEST: f32 = 135.;

impl Request {
    pub fn read(bytes: &[u8], known: &mut Known) -> Read<Self> {
        let bits = &mut Reader::new(bytes);
        let mut request = Self {
            rates: read_rates(bits)?,
            ..Self::default()
        };
        if bits.flag()? {
            request.events = Some(read_events(bits, known)?);
        }
        if bits.flag()? {
            request.wishes = Some(Wishes::read(bits, known.is_1_40)?);
        }
        if bits.flag()? {
            return Err("only a server has objects".into());
        }
        at_end(bits)?;
        Ok(request)
    }
    pub fn write(&self, known: &mut Known) -> Read<Vec<u8>> {
        let bits = &mut Writer::default();
        write_rates(bits, &self.rates);
        bits.flag(self.events.is_some());
        if let Some(events) = &self.events {
            write_events(bits, known, events)?;
        }
        bits.flag(self.wishes.is_some());
        if let Some(wishes) = &self.wishes {
            wishes.write(bits, known.is_1_40);
        }
        bits.flag(false);
        Ok(std::mem::take(&mut bits.bytes))
    }
}
impl Wishes {
    pub fn read(bits: &mut Reader<'_>, is_1_40: bool) -> Read<Self> {
        let mut wishes = Self {
            is_outside: is_1_40 && bits.flag()?,
            wide: bits.part(8)? * WIDEST,
            first: bits.int(32)?,
            moves: Vec::new(),
        };
        while bits.flag()? {
            if wishes.moves.len() == MOST_WISHES {
                return Err("too many moves".into());
            }
            let before = wishes.moves.last().map(|(wish, _)| *wish);
            wishes.moves.push(read_wish(bits, before)?);
        }
        Ok(wishes)
    }
    pub fn write(&self, bits: &mut Writer, is_1_40: bool) {
        if is_1_40 {
            bits.flag(self.is_outside);
        }
        bits.part((self.wide / WIDEST).into(), 8);
        bits.int(self.first, 32);
        let mut before = None;
        for (wish, item) in &self.moves {
            bits.flag(true);
            write_wish(bits, wish, *item, before);
            before = Some(*wish);
        }
        bits.flag(false);
    }
}
/// Steps of the keys of a joystick.
const KEYS: f32 = 15.;
/// A move as the server gets it.
pub fn rounded(wish: Move) -> Move {
    Move {
        way: wish
            .way
            .map(|n| (n * KEYS).round().clamp(-KEYS, KEYS) / KEYS),
        ..wish
    }
}
/// The part of a move that is often the same as before.
fn steps(wish: &Move) -> ([f32; 2], [bool; 3]) {
    (wish.way, [wish.jet, wish.jump, wish.crouch])
}
fn read_wish(bits: &mut Reader<'_>, before: Option<Move>) -> Read<Wish> {
    let is_same = before.is_some() && bits.flag()?;
    let mut wish = Move::default();
    if let Some(before) = before.filter(|_| is_same) {
        wish = Move {
            turn: [0.; 2],
            fire: false,
            ..before
        };
    } else {
        let mut part = || Ok::<_, String>(bits.int(4)? as f32 / KEYS);
        let [ahead, back, left, right] = [part()?, part()?, part()?, part()?];
        wish.way = [right - left, ahead - back];
        (wish.jet, wish.jump, wish.crouch) = (bits.flag()?, bits.flag()?, bits.flag()?);
    }
    wish.fire = bits.flag()?;
    let item = match bits.flag()? {
        true => Some(bits.int(8)? as u8),
        false => None,
    };
    for i in [1, 0] {
        if bits.flag()? {
            wish.turn[i] = bits.float()?;
        }
    }
    Ok((wish, item))
}
fn write_wish(bits: &mut Writer, wish: &Move, item: Option<u8>, before: Option<Move>) {
    let is_same = before.is_some_and(|before| steps(&before) == steps(wish));
    if before.is_some() {
        bits.flag(is_same);
    }
    if !is_same {
        let [right, ahead] = wish.way;
        for part in [ahead, -ahead, -right, right] {
            bits.int((part * KEYS).round().clamp(0., KEYS) as u32, 4);
        }
        for key in [wish.jet, wish.jump, wish.crouch] {
            bits.flag(key);
        }
    }
    bits.flag(wish.fire);
    bits.flag(item.is_some());
    if let Some(item) = item {
        bits.int(item.into(), 8);
    }
    for turn in [wish.turn[1], wish.turn[0]] {
        bits.flag(turn != 0.);
        if turn != 0. {
            bits.float(turn);
        }
    }
}

impl Body {
    pub fn read(bytes: &[u8], known: &mut Known) -> Read<Self> {
        let bits = &mut Reader::new(bytes);
        let mut body = Self {
            rates: read_rates(bits)?,
            ..Self::default()
        };
        if bits.flag()? {
            body.events = Some(read_events(bits, known)?);
        }
        if bits.flag()? {
            body.view = Some(wire::read(bits, known, "packet", false)?);
        }
        if bits.flag()? {
            body.objects = Some(Objects::read(bits, known)?);
        }
        at_end(bits)?;
        Ok(body)
    }
    pub fn write(&self, known: &mut Known) -> Read<Vec<u8>> {
        let bits = &mut Writer::default();
        write_rates(bits, &self.rates);
        bits.flag(self.events.is_some());
        if let Some(events) = &self.events {
            write_events(bits, known, events)?;
        }
        bits.flag(self.view.is_some());
        if let Some(view) = &self.view {
            wire::write(bits, known, view, false)?;
        }
        bits.flag(self.objects.is_some());
        if let Some(objects) = &self.objects {
            objects.write(bits, known)?;
        }
        Ok(std::mem::take(&mut bits.bytes))
    }
}
/// What is left of the last byte holds remains of other packets.
pub fn at_end(bits: &Reader<'_>) -> Read<()> {
    match bits.left() {
        0..8 => Ok(()),
        left => Err(format!("{left} bits are left")),
    }
}
pub fn read_rates(bits: &mut Reader<'_>) -> Read<Rates> {
    let mut rates = Rates::default();
    for rate in &mut rates {
        if bits.flag()? {
            let [pause, size] = [bits.int(10)?, bits.int(10)?];
            *rate = Some(Rate { pause, size });
        }
    }
    Ok(rates)
}
pub fn write_rates(bits: &mut Writer, rates: &Rates) {
    for rate in rates {
        bits.flag(rate.is_some());
        if let Some(rate) = rate {
            bits.int(rate.pause, 10);
            bits.int(rate.size, 10);
        }
    }
}
pub fn read_events(bits: &mut Reader<'_>, known: &mut Known) -> Read<Vec<Numbered>> {
    let mut events = Vec::new();
    let mut last = BEFORE_FIRST;
    while bits.flag()? {
        let must_arrive = bits.flag()?;
        let mut number = None;
        if must_arrive {
            if bits.flag()? {
                last = (last + 1) % EVENTS;
                number = Some(last);
            } else if bits.flag()? {
                last = bits.int(7)?;
                number = Some(last);
            } else {
                last = NO_NUMBER;
            }
        }
        let class = wire::event_class(FIRST, bits.int(7)?)?;
        events.push((number, wire::read(bits, known, class, true)?));
    }
    Ok(events)
}
pub fn write_events(bits: &mut Writer, known: &mut Known, events: &[Numbered]) -> Read<()> {
    let mut last = BEFORE_FIRST;
    for (number, event) in events {
        write_event(bits, known, &mut last, *number, event)?;
    }
    bits.flag(false);
    Ok(())
}
/// `last` is the number of the event before, `BEFORE_FIRST` for the first one.
pub fn write_event(
    bits: &mut Writer,
    known: &mut Known,
    last: &mut u32,
    number: Option<u32>,
    event: &Record,
) -> Read<()> {
    bits.flag(true);
    bits.flag(number.is_some());
    if let Some(number) = number {
        let next = (*last + 1) % EVENTS;
        bits.flag(number == next);
        if number != next {
            bits.flag(true);
            bits.int(number, 7);
        }
        *last = number;
    }
    bits.int(wire::class_number(List::Events, FIRST, event.class), 7);
    wire::write(bits, known, event, true)
}
impl Objects {
    fn read(bits: &mut Reader<'_>, known: &mut Known) -> Read<Self> {
        let is_first = bits.flag()?;
        let mut objects = Self {
            width: bits.int(3)? as usize + 3,
            ..Self::default()
        };
        while bits.flag()? {
            let index = bits.int(objects.width)?;
            let mut own = None;
            let change = if bits.flag()? {
                known.ghosts.remove(&index);
                Change::Delete
            } else if let Some(ghost) = known.ghosts.get(&index).copied() {
                known.object = index;
                Change::Update(wire::read(bits, known, ghost.class, false)?)
            } else {
                if is_first {
                    own = Some(bits.int(32)?);
                }
                let class = wire::object_class(FIRST, bits.int(10)?)?;
                known.object = index;
                let object = wire::read(bits, known, class, true)?;
                remember(known, index, &object);
                Change::New(object)
            };
            objects.list.push((index, change, own));
        }
        if is_first {
            objects.always = Some(bits.flag()?);
        }
        Ok(objects)
    }
    fn write(&self, bits: &mut Writer, known: &mut Known) -> Read<()> {
        bits.flag(self.always.is_some());
        bits.int(self.width as u32 - 3, 3);
        for (index, change, own) in &self.list {
            write_object(bits, known, self.width, *index, change, *own)?;
        }
        bits.flag(false);
        if let Some(complete) = self.always {
            bits.flag(complete);
        }
        Ok(())
    }
}
pub fn write_object(
    bits: &mut Writer,
    known: &mut Known,
    width: usize,
    index: u32,
    change: &Change,
    own: Option<u32>,
) -> Read<()> {
    bits.flag(true);
    bits.int(index, width);
    bits.flag(matches!(change, Change::Delete));
    known.object = index;
    match change {
        Change::Delete => {
            known.ghosts.remove(&index);
        }
        Change::Update(record) => wire::write(bits, known, record, false)?,
        Change::New(record) => {
            if let Some(own) = own {
                bits.int(own, 32);
            }
            bits.int(wire::class_number(List::Objects, FIRST, record.class), 10);
            wire::write(bits, known, record, true)?;
            remember(known, index, record);
        }
    }
    Ok(())
}
fn remember(known: &mut Known, index: u32, object: &Record) {
    known.remember(index, object);
    let lights = object.int("lights").unwrap_or(0);
    known.lights.insert(index, lights as u32);
}
