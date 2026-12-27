//! Tribes 2 in a browser. The engine runs in a worker, where files can be read
//! at once. So far there is nothing to see or hear.
pub mod probe;
#[cfg(target_family = "wasm")]
mod worker;
