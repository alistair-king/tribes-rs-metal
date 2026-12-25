//! The original's recordings (`.rec`): a header, a picture of everything at
//! the start and the messages that followed.
use super::{
    packet::Connection,
    wire::{Record, Wheels},
    Move, MOVE_MS,
};
use crate::{
    archive,
    engine::{model::Model, vfs::Vfs},
    invalid,
};
use std::{io, path::Path};

const SIGNATURE: &[u8] = b"\x11Tribes2 Recording";
const VERSION: u32 = 4;
/// What the last version of the game writes.
pub const NEWEST: u32 = 51 << 16 | VERSION;
/// A recording of 50 minutes takes 60 MB.
const MOST: usize = 1 << 30;

pub struct Recording {
    /// 51 for the last version of the game, 48 for the one before.
    pub protocol: u32,
    pub length_ms: u32,
    /// The file ends too early, as when the game crashed.
    pub cut: bool,
    start: Vec<u8>,
    stream: Vec<u8>,
}
#[derive(Debug, PartialEq)]
pub enum Block<'a> {
    /// From the server.
    Packet(&'a [u8]),
    /// The game sent a packet to the server.
    Sent,
    /// What the player did for 32 ms.
    Move(Move),
    /// If the view is from inside the player's head, and how wide it is.
    View(bool, f32),
}

/// Counts the wheels of a model in the game's files.
pub fn wheels(files: Vfs) -> Wheels {
    Box::new(move |shape| {
        let bytes = files.read(&format!("shapes/{shape}")).ok()?;
        Some(Model::read(&bytes).ok()?.wheels().len())
    })
}

impl Recording {
    pub fn open(file: &Path) -> io::Result<Self> {
        Self::parse(&std::fs::read(file)?)
    }
    /// The version and the length in milliseconds, without reading further.
    pub fn head(bytes: &[u8]) -> io::Result<(u32, u32)> {
        let words = bytes.strip_prefix(SIGNATURE).and_then(|rest| rest.get(..8));
        let words = words.ok_or_else(|| invalid("not a Tribes 2 recording"))?;
        let word = |i: usize| u32::from_le_bytes(words[i..i + 4].try_into().unwrap());
        Ok((word(0), word(4)))
    }
    pub fn parse(bytes: &[u8]) -> io::Result<Self> {
        let rest = bytes.strip_prefix(SIGNATURE);
        let rest = rest.ok_or_else(|| invalid("not a Tribes 2 recording"))?;
        let word = |i: usize| {
            let bytes = rest.get(i * 4..i * 4 + 4);
            let bytes = bytes.ok_or_else(|| invalid("the recording has no beginning"))?;
            Ok::<_, io::Error>(u32::from_le_bytes(bytes.try_into().unwrap()))
        };
        let (version, length_ms, size) = (word(0)?, word(1)?, word(2)? as usize);
        let protocol = version >> 16;
        if version & 0xffff != VERSION || !matches!(protocol, 48 | 51) {
            return Err(invalid("this version of recordings isn't supported"));
        }
        let Some((start, packed)) = rest[12..].split_at_checked(size) else {
            return Err(invalid("the recording ends in its first picture"));
        };
        let (stream, cut) = archive::inflate_cut(packed, MOST)?;
        Ok(Self {
            protocol,
            length_ms,
            cut,
            start: start.to_vec(),
            stream,
        })
    }
    /// Everything at the start, and the connection as it was then.
    pub fn start(&self, wheels: Wheels) -> Result<(Connection, Record), String> {
        Connection::resume(self.protocol, &self.start, wheels)
    }
    pub fn blocks(&self) -> Blocks<'_> {
        self.blocks_from(Bookmark::default())
    }
    pub fn blocks_from(&self, place: Bookmark) -> Blocks<'_> {
        Blocks {
            stream: &self.stream,
            timed: self.protocol == 48,
            place,
        }
    }
}

/// The blocks in order, each with the time it began in milliseconds. A block that was
/// cut off ends them.
pub struct Blocks<'a> {
    stream: &'a [u8],
    timed: bool,
    /// Where the next block starts.
    pub place: Bookmark,
}
#[derive(Clone, Copy, Default)]
pub struct Bookmark {
    byte: usize,
    now: u32,
}
impl<'a> Iterator for Blocks<'a> {
    type Item = io::Result<(u32, Block<'a>)>;
    fn next(&mut self) -> Option<Self::Item> {
        let mut rest = &self.stream[self.place.byte..];
        if self.timed {
            let (now, after) = rest.split_first_chunk::<4>()?;
            self.place.now = u32::from_le_bytes(*now);
            rest = after;
        }
        let (head, rest) = rest.split_first_chunk::<2>()?;
        let head = u16::from_le_bytes(*head);
        let (body, rest) = rest.split_at_checked(usize::from(head & 0xfff))?;
        self.place.byte = self.stream.len() - rest.len();
        let now = self.place.now;
        let block = match head >> 12 {
            0 => Ok(Block::Packet(body)),
            1 => Ok(Block::Sent),
            2 => movement(body),
            3 if body.len() == 8 => {
                let width = f32::from_le_bytes(body[4..].try_into().unwrap());
                Ok(Block::View(body[0] != 0, width))
            }
            _ => Err(invalid("the recording has an unknown block")),
        };
        // Protocol 51 stores no times. Its only clock is the moves, and none
        // are made while the connection stalls.
        if !self.timed && matches!(block, Ok(Block::Move(_))) {
            self.place.now += MOVE_MS;
        }
        Some(block.map(|block| (now, block)))
    }
}
/// A move as the original has it in memory.
fn movement(body: &[u8]) -> io::Result<Block<'_>> {
    let bad = || invalid("the recording has a broken move");
    let body: &[u8; 64] = body.try_into().map_err(|_| bad())?;
    let word = |i: usize| i32::from_le_bytes(body[i..i + 4].try_into().unwrap());
    let axes = [0, 4, 8].map(word);
    if axes.iter().any(|n| !(0..=32).contains(n)) {
        return Err(bad());
    }
    Ok(Block::Move(Move {
        axes: axes.map(|n| n as u8),
        rotation: [12, 16, 20].map(|i| word(i) as i16),
        free_look: body[56] != 0,
        triggers: std::array::from_fn(|i| body[57 + i] != 0),
    }))
}
