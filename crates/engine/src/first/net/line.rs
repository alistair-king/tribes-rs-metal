//! A connection between two programs, with packets that may get lost, come
//! twice or in another order. Each one says which others arrived. Follows the
//! original program, see `docs/original-executable.md`.
use crate::network::bits::{Read, Reader, Writer};

/// The longest packet of the original.
pub const LONGEST: usize = 1500;
/// Milliseconds of silence before we ask for a sign of life, and each time
/// after that.
const SILENCE: u32 = 3000;
const MOST_ASKS: u32 = 15;
/// Numbers of packets have 9 bits, those in confirmations 5.
const NUMBERS: u32 = 1 << 9;
const RING: usize = 32;
/// Packets that may be on their way.
const WINDOW: u32 = 30;
/// After so many packets, we confirm them even without anything to say.
const UNTOLD: u32 = 11;
/// Milliseconds there and back, until it is known.
const FIRST_DELAY: u32 = 100;

const DATA: u32 = 0;
const LEAVE: u32 = 2;
const ASK: u32 = 3;
const WELCOME: u32 = 4;
const REFUSE: u32 = 5;
const PING: u32 = 7;
/// Added to the kind of a packet that is sent again. It wants an answer.
const AGAIN: u32 = 8;
/// Only confirms.
const ANSWER: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// We want to join, and wait for the answer.
    Asking,
    /// Someone wants to join.
    Asked,
    /// They may, but don't know it yet.
    Welcomed,
    Open,
    Closed,
}
/// What a packet from the other side brought.
#[derive(Debug, Default, PartialEq)]
pub struct Arrival {
    pub news: Option<News>,
    /// Which of our packets arrived, by their numbers.
    pub fates: Vec<(u32, bool)>,
    /// To send at once.
    pub answer: Option<Vec<u8>>,
}
#[derive(Debug, PartialEq)]
pub enum News {
    /// We may join.
    Welcome(Vec<u8>),
    Refused(Vec<u8>),
    /// The other side knows that it may join.
    Joined,
    Left(Vec<u8>),
    Data(Vec<u8>),
}
/// The other side is gone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silence;
struct Sent {
    number: u32,
    time: u32,
}
pub struct Line {
    state: State,
    /// Tells two connections between the same programs apart.
    key: u32,
    /// The numbers of the last packets in each direction.
    sent: u32,
    heard: u32,
    /// Up to here, the other side told us what became of our packets.
    told: u32,
    /// Up to here, it knows what became of its own.
    knows: u32,
    /// Which of its last packets arrived.
    arrived: [bool; RING],
    flying: Vec<Sent>,
    /// The last packet that has a number of its own.
    last: (u32, Vec<u8>),
    /// When the other side was last heard, and how often we asked since then.
    time: u32,
    asks: u32,
    /// Milliseconds there and back, and the part of our packets that got lost.
    pub delay: u32,
    pub loss: f32,
}
struct Head {
    odd: bool,
    number: u32,
    knows: u32,
    ranges: Vec<[u32; 2]>,
    kind: u32,
}
impl Head {
    fn read(bits: &mut Reader<'_>) -> Read<Self> {
        if !bits.flag()? {
            return Err("not a packet of a connection".into());
        }
        let mut head = Self {
            odd: bits.flag()?,
            number: bits.int(9)?,
            knows: bits.int(5)?,
            ranges: Vec::new(),
            kind: 0,
        };
        loop {
            let count = bits.int(3)?;
            let start = bits.int(5)?;
            if count == 0 {
                head.kind = start;
                return Ok(head);
            }
            head.ranges.push([start, count]);
        }
    }
    fn write(&self) -> Writer {
        let mut bits = Writer::default();
        bits.flag(true);
        bits.flag(self.odd);
        bits.int(self.number, 9);
        bits.int(self.knows, 5);
        for [start, count] in &self.ranges {
            bits.int(*count, 3);
            bits.int(*start, 5);
        }
        bits.int(0, 3);
        bits.int(self.kind, 5);
        bits
    }
}
fn slot(number: u32) -> usize {
    number as usize % RING
}
/// The number near `from` that ends in these bits.
fn widen(number: u32, from: u32, all: u32) -> u32 {
    from + number.wrapping_sub(from) % all
}

impl Line {
    fn new(state: State, key: u32, time: u32) -> Self {
        Self {
            state,
            key,
            sent: 0,
            heard: 0,
            told: 0,
            knows: 0,
            arrived: [false; RING],
            flying: Vec::new(),
            last: (DATA, Vec::new()),
            time,
            asks: 0,
            delay: FIRST_DELAY,
            loss: 0.,
        }
    }
    /// Ask another program for a connection. Returns the first packet, too.
    pub fn ask(key: u32, letter: &[u8], time: u32) -> (Self, Vec<u8>) {
        let mut line = Self::new(State::Asking, key, time);
        let packet = line.number(ASK, letter, time);
        (line, packet)
    }
    /// Someone unknown wrote. If they want a connection, returns also what
    /// they say about themselves.
    pub fn asked(bytes: &[u8], time: u32) -> Option<(Self, Vec<u8>)> {
        let bits = &mut Reader::new(bytes);
        let head = Head::read(bits).ok()?;
        let key = bits.int(32).ok()?;
        if head.kind & !AGAIN != ASK || head.odd != (key & 1 != 0) {
            return None;
        }
        let mut line = Self::new(State::Asked, key, time);
        line.heard = head.number;
        line.knows = head.number.saturating_sub(1);
        line.arrived[slot(head.number)] = true;
        Some((line, rest(bytes, bits)))
    }
    pub fn is_open(&self) -> bool {
        self.state == State::Open
    }
    /// If a packet with a connection's first words belongs to a newer one.
    pub fn is_replaced_by(&self, bytes: &[u8]) -> bool {
        Self::asked(bytes, 0).is_some_and(|(new, _)| new.key != self.key)
    }
    pub fn welcome(&mut self, data: &[u8], time: u32) -> Vec<u8> {
        self.state = State::Welcomed;
        self.number(WELCOME, data, time)
    }
    pub fn refuse(&mut self, reason: &[u8], time: u32) -> Vec<u8> {
        self.state = State::Closed;
        self.number(REFUSE, reason, time)
    }
    pub fn leave(&mut self, reason: &[u8], time: u32) -> Vec<u8> {
        self.state = State::Closed;
        self.number(LEAVE, reason, time)
    }
    /// No more packets fit on the way.
    pub fn is_full(&self) -> bool {
        self.sent - self.told >= WINDOW
    }
    /// Returns the number of the packet, too.
    pub fn send(&mut self, data: &[u8], time: u32) -> Option<(u32, Vec<u8>)> {
        if !self.is_open() || self.is_full() {
            return None;
        }
        let packet = self.number(DATA, data, time);
        Some((self.sent, packet))
    }
    /// A packet with a number of its own.
    fn number(&mut self, kind: u32, data: &[u8], time: u32) -> Vec<u8> {
        self.sent += 1;
        self.last = (kind, data.to_vec());
        self.flying.push(Sent {
            number: self.sent,
            time,
        });
        // The other side has to say that it knows.
        let extra = if kind == WELCOME { AGAIN } else { 0 };
        self.write(kind | extra, data)
    }
    fn write(&mut self, kind: u32, data: &[u8]) -> Vec<u8> {
        let mut ranges: Vec<[u32; 2]> = Vec::new();
        let oldest = (self.knows + 1).max((self.heard + 1).saturating_sub(WINDOW));
        for number in oldest..=self.heard {
            if !self.arrived[slot(number)] {
                continue;
            }
            match ranges.last_mut() {
                Some([start, count]) if *count < 7 && *start + *count == number => *count += 1,
                _ => ranges.push([number, 1]),
            }
        }
        let head = Head {
            odd: self.key & 1 != 0,
            number: self.sent % NUMBERS,
            knows: self.told % RING as u32,
            ranges: ranges.iter().map(|[n, c]| [n % RING as u32, *c]).collect(),
            kind,
        };
        let mut bits = head.write();
        if (LEAVE..=REFUSE).contains(&(kind & !(AGAIN | ANSWER))) {
            bits.int(self.key, 32);
        }
        bits.bytes.extend_from_slice(data);
        bits.bytes
    }
    /// Our last packet again if it isn't known to have arrived, or else only
    /// `kind`, which has no number of its own.
    fn repeat(&mut self, kind: u32, extra: u32) -> Vec<u8> {
        if self.told < self.sent {
            let (last, data) = self.last.clone();
            self.write(last | extra, &data)
        } else {
            self.write(kind, &[])
        }
    }
    /// Call this often. Returns what to send, or nothing if all is well. An
    /// error says that the other side is gone.
    pub fn wait(&mut self, time: u32) -> Result<Option<Vec<u8>>, Silence> {
        if self.state == State::Closed {
            return Err(Silence);
        }
        let silence = time.saturating_sub(self.time);
        if silence <= SILENCE * (self.asks + 1) {
            return Ok(None);
        }
        self.asks += 1;
        if self.asks > MOST_ASKS {
            self.state = State::Closed;
            return Err(Silence);
        }
        Ok(Some(self.repeat(PING, AGAIN)))
    }
    /// A packet came from the other side. Without anything of use, all is
    /// empty.
    pub fn receive(&mut self, bytes: &[u8], time: u32) -> Arrival {
        self.take(bytes, time).unwrap_or_default()
    }
    fn take(&mut self, bytes: &[u8], time: u32) -> Option<Arrival> {
        let bits = &mut Reader::new(bytes);
        let head = Head::read(bits).ok()?;
        let kind = head.kind & !(AGAIN | ANSWER);
        if (LEAVE..=REFUSE).contains(&kind) && bits.int(32).ok()? != self.key {
            return None;
        }
        let number = widen(head.number, self.heard, NUMBERS);
        let is_ours = head.odd == (self.key & 1 != 0) && self.state != State::Closed;
        if !is_ours || number > self.heard + WINDOW {
            return None;
        }
        let is_new = number > self.heard;
        for lost in self.heard + 1..number {
            self.arrived[slot(lost)] = false;
        }
        if kind != PING {
            self.arrived[slot(number)] = true;
        } else if is_new {
            self.arrived[slot(number)] = false;
        }
        self.heard = number;
        // Whatever it knows is no longer worth mentioning.
        let behind = number.wrapping_sub(head.knows) % RING as u32;
        self.knows = self.knows.max(number.saturating_sub(behind));
        (self.time, self.asks) = (time, 0);

        let mut arrival = Arrival {
            fates: self.settle(&head.ranges, time)?,
            ..Arrival::default()
        };
        // An answer asks for none, or it would go on without end.
        let asks = kind == PING || head.kind & AGAIN != 0;
        let is_question = asks && head.kind & ANSWER == 0 || kind == WELCOME;
        if is_question || number - self.knows > UNTOLD {
            arrival.answer = Some(self.repeat(ANSWER, ANSWER | AGAIN));
        }
        if self.state == State::Welcomed && self.told > 0 {
            self.state = State::Open;
            arrival.news = Some(News::Joined);
        }
        if !is_new {
            return Some(arrival);
        }
        let (state, news): (_, fn(Vec<u8>) -> News) = match (kind, self.state) {
            (WELCOME, State::Asking) => (State::Open, News::Welcome),
            (REFUSE, State::Asking) => (State::Closed, News::Refused),
            (LEAVE, State::Open | State::Welcomed) => (State::Closed, News::Left),
            (DATA, State::Open) => (State::Open, News::Data),
            _ => return Some(arrival),
        };
        self.state = state;
        arrival.news = Some(news(rest(bytes, bits)));
        Some(arrival)
    }
    /// Everything before the last packet that arrived either did or never will.
    fn settle(&mut self, ranges: &[[u32; 2]], time: u32) -> Option<Vec<(u32, bool)>> {
        let ring = RING as u32;
        let ranges: Vec<_> = (ranges.iter())
            .map(|[start, count]| {
                // Counted back from the last one that we sent.
                let start = self.sent as i64 - i64::from(self.sent.wrapping_sub(*start) % ring);
                start..start + i64::from(*count)
            })
            .collect();
        let Some(end) = ranges.iter().map(|range| range.end - 1).max() else {
            return Some(Vec::new());
        };
        if end > i64::from(self.sent) {
            return None;
        }
        let mut fates = Vec::new();
        self.flying.retain(|sent| {
            let number = i64::from(sent.number);
            if number > end {
                return true;
            }
            let arrived = ranges.iter().any(|range| range.contains(&number));
            if arrived {
                let delay = time.saturating_sub(sent.time);
                self.delay = (self.delay * 31 + delay) / 32;
            }
            self.loss = self.loss * 0.9 + if arrived { 0. } else { 0.1 };
            fates.push((sent.number, arrived));
            false
        });
        self.told = self.told.max(end as u32);
        Some(fates)
    }
}
/// The bytes after the head.
fn rest(bytes: &[u8], bits: &Reader<'_>) -> Vec<u8> {
    let start = bytes.len() - bits.left() / 8;
    bytes[start..].to_vec()
}
