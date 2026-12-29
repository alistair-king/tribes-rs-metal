//! Recordings of the first Tribes (`.rec`): from the moment the player joined
//! a server, all that it sent and all that the player did.
use super::player::Move;
use crate::{disk, invalid};
use std::{io, path::Path};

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
