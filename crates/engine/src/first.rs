//! The first Tribes, from 1998. It has the same kinds of files as Tribes 2, in
//! older forms. The readers here and in `model` and `interior` turn them into
//! what drawing and collision already use.
pub mod ground;
mod lzh;
pub mod palette;
pub mod unpack;
pub mod volume;

/// Where the ZIP file with the game is expected.
pub const ARCHIVE: &str = "original/tribes_fullgame.zip";

#[cfg(test)]
pub(crate) mod tests;
