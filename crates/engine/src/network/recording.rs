//! The original's recordings (`.rec`): a header, a picture of everything at
//! the start and the messages that followed.
use super::{
    bits::{Read, Writer},
    packet::Connection,
    wire::{self, Known, Record, Wheels},
    Move, MOVE_MS,
};
use crate::{archive, disk, invalid, model::Model, vfs::Vfs};
use std::{io, path::Path};

const SIGNATURE: &[u8] = b"\x11Tribes2 Recording";
/// Signature, version, length and the size of what follows.
const HEADER: usize = SIGNATURE.len() + 12;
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
    pub(super) start: Vec<u8>,
    pub(super) stream: Vec<u8>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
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
        Self::parse(&disk::read(file)?)
    }
    /// Only the picture of the start, without what happens then.
    pub fn opening(file: &disk::File) -> io::Result<Self> {
        let all = file.size()? as usize;
        let (protocol, length_ms, size) = Self::header(&file.read_at(0, HEADER.min(all))?)?;
        if size > all - HEADER {
            return Err(invalid("the recording ends in its first picture"));
        }
        Ok(Self {
            protocol,
            length_ms,
            cut: false,
            start: file.read_at(HEADER, size)?,
            stream: Vec::new(),
        })
    }
    /// The version and the length in milliseconds, without reading further.
    pub fn head(bytes: &[u8]) -> io::Result<(u32, u32)> {
        let words = bytes.strip_prefix(SIGNATURE).and_then(|rest| rest.get(..8));
        let words = words.ok_or_else(|| invalid("not a Tribes 2 recording"))?;
        let word = |i: usize| u32::from_le_bytes(words[i..i + 4].try_into().unwrap());
        Ok((word(0), word(4)))
    }
    /// The protocol, the length and the size of the picture of the start.
    fn header(bytes: &[u8]) -> io::Result<(u32, u32, usize)> {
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
        Ok((protocol, length_ms, size))
    }
    pub fn parse(bytes: &[u8]) -> io::Result<Self> {
        let (protocol, length_ms, size) = Self::header(bytes)?;
        let Some((start, packed)) = bytes[HEADER..].split_at_checked(size) else {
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

/// A recording in the making, as the last version of the game writes it.
#[derive(Default)]
pub struct Tape {
    start: Vec<u8>,
    pub(super) stream: Vec<u8>,
    moves: u32,
}
/// The size of a block has 12 bits.
const LONGEST_BLOCK: usize = 0xfff;
impl Tape {
    /// `start` is everything that the packets don't say again.
    pub fn new(start: &Record) -> Read<Self> {
        let mut known = Known {
            protocol: NEWEST >> 16,
            ..Known::default()
        };
        let mut bits = Writer::default();
        wire::write(&mut bits, &mut known, start, true)?;
        Ok(Self {
            start: bits.bytes,
            stream: Vec::new(),
            moves: 0,
        })
    }
    pub fn add(&mut self, block: Block<'_>) {
        let step;
        let mut view = [0; 8];
        let (kind, body): (u16, &[u8]) = match block {
            Block::Packet(bytes) => (0, bytes),
            Block::Sent => (1, &[]),
            Block::Move(own) => {
                self.moves += 1;
                step = in_memory(own);
                (2, &step)
            }
            Block::View(first, width) => {
                view[0] = first.into();
                view[4..].copy_from_slice(&width.to_le_bytes());
                (3, &view)
            }
        };
        assert!(body.len() <= LONGEST_BLOCK, "a packet is too long");
        let head = kind << 12 | body.len() as u16;
        self.stream.extend(head.to_le_bytes());
        self.stream.extend(body);
    }
    /// Milliseconds.
    pub fn length(&self) -> u32 {
        self.moves * MOVE_MS
    }
    /// The whole file.
    pub fn file(&self) -> io::Result<Vec<u8>> {
        let mut file = SIGNATURE.to_vec();
        for word in [NEWEST, self.length(), self.start.len() as u32] {
            file.extend(word.to_le_bytes());
        }
        file.extend(&self.start);
        file.extend(archive::deflate(&self.stream)?);
        Ok(file)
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
/// A move as the original has it in memory: what is sent, the same as real
/// numbers, eight bytes that it never fills, and the buttons.
fn in_memory(step: Move) -> [u8; 64] {
    let mut body = [0; 64];
    let real = step.expand();
    let whole = step.axes.map(i32::from).into_iter();
    let whole = whole.chain(step.rotation.map(|n| i32::from(n as u16)));
    let words = whole.map(|n| n.to_le_bytes());
    let real = real.axes.into_iter().chain(real.rotation);
    let words = words.chain(real.map(|n| n.to_le_bytes()));
    for (place, word) in body.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *place = word;
    }
    body[56] = step.free_look.into();
    for (place, held) in body[57..].iter_mut().zip(step.triggers) {
        *place = held.into();
    }
    body
}
/// The other way round.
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
