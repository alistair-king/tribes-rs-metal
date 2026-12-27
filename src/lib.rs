//! Tribes 2 for macOS. The game is in the original scripts, which `engine`
//! runs. The other modules read its files, move players and find collisions.
mod archive;
mod audio;
mod collision;
pub mod engine;
pub mod frame;
mod interior;
pub mod mac;
mod movement;
pub mod network;
mod spawns;
mod terrain;

use std::io;

/// Where the original installer is expected.
pub const INSTALLER: &str = "original/tribes2gsi.exe";

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
