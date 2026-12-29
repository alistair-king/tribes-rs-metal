//! Recordings of the first Tribes (`.rec`): from the moment the player joined
//! a server, all that it sent and all that the player did.
use super::player::Move;
use crate::{
    disk, invalid,
    network::{
        bits::{Read, Reader},
        packet::{Change, Rate},
        wire::{self, Known, Record, FIRST},
    },
};
use std::{collections::BTreeMap, io, path::Path};

const PACKET: u8 = 0xff;
/// The part of the program that writes down what the player does.
const PLAYER: u8 = 1;
const END: u32 = u32::MAX;

pub struct Recording {
    bytes: Vec<u8>,
    /// The number of the player on the server.
    pub client: u32,
    pub length_ms: u32,
    /// The file ends too early, as when the game crashed.
    pub cut: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Block<'a> {
    /// From the server.
    Packet(&'a [u8]),
    /// What the player did for 32 ms, and the kind of item they used.
    Move(Move, Option<u8>),
    /// The player changed only the own view: the number of the action, and its
    /// value.
    Action(u32, f32),
}

impl Recording {
    pub fn open(file: &Path) -> io::Result<Self> {
        Self::parse(disk::read(file)?)
    }
    pub fn parse(bytes: Vec<u8>) -> io::Result<Self> {
        // The numbers of the server and of the player there.
        let known = matches!(bytes.get(4..8), Some([0, 8, 0, 0]));
        if !known {
            return Err(invalid("not a recording of the first Tribes"));
        }
        let client = u32::from_le_bytes(bytes[..4].try_into().unwrap());
        let mut recording = Self {
            bytes,
            client,
            length_ms: 0,
            cut: false,
        };
        let mut blocks = recording.blocks();
        let length_ms = blocks.by_ref().last().map_or(0, |block| block.0);
        let cut = blocks.cut;
        if length_ms == 0 {
            return Err(invalid("the recording is empty"));
        }
        recording.length_ms = length_ms;
        recording.cut = cut;
        Ok(recording)
    }
    /// All blocks with their times in milliseconds.
    pub fn blocks(&self) -> Blocks<'_> {
        self.blocks_from(8)
    }
    pub fn blocks_from(&self, at: usize) -> Blocks<'_> {
        Blocks {
            bytes: &self.bytes,
            at,
            cut: false,
        }
    }
}
pub struct Blocks<'a> {
    bytes: &'a [u8],
    /// The place of the next block.
    pub at: usize,
    /// There was no mark at the end.
    pub cut: bool,
}
impl<'a> Blocks<'a> {
    fn take(&mut self, size: usize) -> Option<&'a [u8]> {
        let part = self.bytes.get(self.at..self.at + size)?;
        self.at += size;
        Some(part)
    }
    fn word(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn block(&mut self) -> Option<Block<'a>> {
        match self.take(1)?[0] {
            PACKET => {
                let size = u16::from_le_bytes(self.take(2)?.try_into().ok()?);
                self.take(size.into()).map(Block::Packet)
            }
            PLAYER if self.take(1)?[0] == 0 => {
                let value = f32::from_bits(self.word()?);
                Some(Block::Action(self.word()?, value))
            }
            PLAYER => {
                let (steps, item) = steps(self.take(32)?);
                Some(Block::Move(steps, item))
            }
            _ => None,
        }
    }
}
impl<'a> Iterator for Blocks<'a> {
    type Item = (u32, Block<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        let start = self.at;
        let time = self.word();
        if time == Some(END) {
            self.at = start;
            return None;
        }
        let block = time.and_then(|time| Some((time, self.block()?)));
        self.cut |= block.is_none();
        block
    }
}

/// The receiving side of a connection.
pub struct Link {
    pub known: Known,
    next_event: u32,
    waiting: BTreeMap<u32, Record>,
}
#[derive(Debug, Default)]
pub struct Packet {
    pub rates: [Option<Rate>; 2],
    /// The events to carry out now, in this order.
    pub events: Vec<Record>,
    /// What the server says to this player alone.
    pub view: Option<Record>,
    pub objects: Vec<(u32, Change)>,
    /// The objects that everyone always sees are complete.
    pub complete: bool,
}
const EVENTS: u32 = 1 << 7;
/// Where counting starts in a packet.
const BEFORE_FIRST: u32 = EVENTS - 4;

impl Default for Link {
    fn default() -> Self {
        let known = Known {
            protocol: FIRST,
            ..Known::default()
        };
        Self {
            known,
            next_event: 0,
            waiting: BTreeMap::new(),
        }
    }
}
impl Link {
    pub fn receive(&mut self, bytes: &[u8]) -> Read<Packet> {
        let bits = &mut Reader::new(bytes);
        let mut packet = Packet::default();
        for rate in &mut packet.rates {
            if bits.flag()? {
                let [pause, size] = [bits.int(10)?, bits.int(10)?];
                *rate = Some(Rate { pause, size });
            }
        }
        if bits.flag()? {
            self.events(bits, &mut packet)?;
        }
        if bits.flag()? {
            packet.view = Some(wire::read(bits, &mut self.known, "packet", false)?);
        }
        if bits.flag()? {
            self.objects(bits, &mut packet)?;
        }
        // What is left of the last byte holds remains of other packets.
        if bits.left() >= 8 {
            return Err(format!("{} bits are left", bits.left()));
        }
        Ok(packet)
    }
    fn events(&mut self, bits: &mut Reader<'_>, packet: &mut Packet) -> Read<()> {
        let mut last = BEFORE_FIRST;
        while bits.flag()? {
            let ordered = bits.flag()?;
            let mut number = None;
            if ordered {
                if bits.flag()? {
                    last = (last + 1) % EVENTS;
                    number = Some(last);
                } else if bits.flag()? {
                    last = bits.int(7)?;
                    number = Some(last);
                } else {
                    last = BEFORE_FIRST + 2;
                }
            }
            let class = wire::event_class(FIRST, bits.int(7)?)?;
            let event = wire::read(bits, &mut self.known, class, true)?;
            let Some(number) = number else {
                packet.events.push(event);
                continue;
            };
            let ahead = number.wrapping_sub(self.next_event) % EVENTS;
            self.waiting.insert(self.next_event + ahead, event);
            while let Some(event) = self.waiting.remove(&self.next_event) {
                self.next_event += 1;
                packet.events.push(event);
            }
        }
        Ok(())
    }
    fn objects(&mut self, bits: &mut Reader<'_>, packet: &mut Packet) -> Read<()> {
        // At the start of a mission come the objects that stay in sight.
        let always = bits.flag()?;
        let width = bits.int(3)? as usize + 3;
        let known = &mut self.known;
        while bits.flag()? {
            let index = bits.int(width)?;
            let change = if bits.flag()? {
                known.ghosts.remove(&index);
                Change::Delete
            } else if let Some(ghost) = known.ghosts.get(&index).copied() {
                known.object = index;
                Change::Update(wire::read(bits, known, ghost.class, false)?)
            } else {
                if always {
                    bits.int(32)?; // the number on the server
                }
                let class = wire::object_class(FIRST, bits.int(10)?)?;
                known.object = index;
                let object = wire::read(bits, known, class, true)?;
                known.remember(index, &object);
                let lights = object.int("lights").unwrap_or(0);
                known.lights.insert(index, lights as u32);
                Change::New(object)
            };
            packet.objects.push((index, change));
        }
        if always {
            packet.complete = bits.flag()?;
        }
        Ok(())
    }
}

/// The 32 bytes that the program keeps of a move.
fn steps(bytes: &[u8]) -> (Move, Option<u8>) {
    let word = |i: usize| u32::from_le_bytes(bytes[i * 4..][..4].try_into().unwrap());
    let part = |i| f32::from_bits(word(i));
    let steps = Move {
        way: [part(3) - part(2), part(0) - part(1)],
        turn: [part(6), part(7)],
        jet: bytes[16] != 0,
        crouch: bytes[17] != 0,
        jump: bytes[18] != 0,
        fire: bytes[19] != 0,
    };
    (steps, u8::try_from(word(5)).ok())
}
