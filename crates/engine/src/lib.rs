//! The engine that runs the original scripts: files (`vfs`), TorqueScript
//! (`vm`), objects and their rules (`sim`), what is seen and heard, and the
//! network. The other modules read the game's files, move players and find
//! collisions. Everything that only a system can do goes through `Platform`.
pub mod archive;
mod audio;
pub mod boot;
mod clock;
mod collision;
pub mod disk;
pub mod draw;
pub mod first;
mod hash;
pub mod install;
mod interior;
pub mod keys;
pub mod matrix;
pub mod model;
mod movement;
mod nav;
pub mod network;
mod picture;
pub mod play;
pub mod prefs;
#[cfg(test)]
mod shoot;
mod sight;
pub mod sim;
mod sizes;
mod spawns;
mod terrain;
mod times;
pub mod vfs;
pub mod vm;
pub mod welcome;

use std::io;
use tribes_frame::speaker;

/// Where the original installer is expected.
pub const INSTALLER: &str = "original/tribes2gsi.exe";
/// The folder of the project, with the game and the files of the tests.
#[cfg(test)]
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
