//! Tribes 2 in a browser. The engine runs in a worker, where files can be read
//! at once. The page, in `www`, has the canvas, the keys, the mouse and the sound.
mod keys;
pub mod parcel;
#[cfg(target_family = "wasm")]
mod player;
pub mod probe;
#[cfg(target_family = "wasm")]
mod screen;
pub mod shelf;
pub mod sight;
pub mod speed;
#[cfg(target_family = "wasm")]
mod things;
#[cfg(target_family = "wasm")]
mod welcome;
#[cfg(target_family = "wasm")]
mod worker;

/// Where the files are for the engine.
#[cfg(target_family = "wasm")]
const GAME: &str = "game";
#[cfg(target_family = "wasm")]
const USER: &str = "user";
