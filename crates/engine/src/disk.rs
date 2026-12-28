//! Files, as the rest of the engine sees them. A Mac or Linux has real ones. A
//! browser has none that can be opened at once, so `memory` takes their place
//! there. Both have the same functions.
#[cfg(any(target_family = "wasm", test))]
pub mod memory;
#[cfg(not(target_family = "wasm"))]
mod native;

#[cfg(target_family = "wasm")]
pub use memory::*;
#[cfg(not(target_family = "wasm"))]
pub use native::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    File,
    Folder,
    /// Links and everything else that the game leaves alone.
    Other,
}
/// Something in a folder.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub kind: Kind,
}

#[cfg(test)]
mod tests;
