//! The first Tribes, from 1998. It has the same kinds of files as Tribes 2, in
//! older forms. The readers here and in `model` and `interior` turn them into
//! what drawing and collision already use.
mod base;
mod bots;
mod chat;
pub mod client;
pub mod collision;
mod command;
mod effects;
mod functions;
pub mod ground;
mod inventory;
mod keys;
mod local;
pub(crate) mod lzh;
pub(crate) mod materials;
mod mirror;
mod moving;
pub mod net;
mod observer;
pub mod palette;
pub mod player;
mod posture;
pub mod program;
mod ray;
pub mod recording;
mod scene;
pub mod screen;
mod sensors;
pub mod server;
mod shots;
mod sounds;
mod space;
mod turrets;
pub mod unpack;
mod vehicles;
pub mod viewer;
pub mod volume;
mod walker;
pub(crate) mod walls;
mod weapons;
pub mod world;

use crate::invalid;
use std::io;

/// Where the ZIP file with the game is expected.
pub const ARCHIVE: &str = "original/tribes_fullgame.zip";

/// An object as the first game stores it: the version, what it holds and what
/// follows it.
pub(crate) fn stored<'a>(bytes: &'a [u8], class: &str) -> io::Result<(u32, &'a [u8], &'a [u8])> {
    let bad = || invalid(&format!("expected a stored {class}"));
    let body = bytes.strip_prefix(b"PERS").ok_or_else(bad)?;
    let (size, body) = body.split_first_chunk().ok_or_else(bad)?;
    // The highest bit asks for alignment, which nothing here needs.
    let size = (u32::from_le_bytes(*size) & !(1 << 31)) as usize;
    let (body, rest) = body.split_at_checked(size).ok_or_else(bad)?;
    let (length, body) = body.split_first_chunk().ok_or_else(bad)?;
    let length = usize::from(u16::from_le_bytes(*length));
    let (name, body) = body
        .split_at_checked(length.next_multiple_of(2))
        .ok_or_else(bad)?;
    if &name[..length] != class.as_bytes() {
        return Err(bad());
    }
    let (version, body) = body.split_first_chunk().ok_or_else(bad)?;
    Ok((u32::from_le_bytes(*version), body, rest))
}

#[cfg(test)]
pub(crate) mod tests;
