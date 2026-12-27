//! Tribes 2 in a browser. The engine runs in a worker, where files can be read
//! at once. So far it shows missions, without sound and without playing.
pub mod probe;
#[cfg(target_family = "wasm")]
mod screen;
pub mod sight;
#[cfg(target_family = "wasm")]
mod worker;
