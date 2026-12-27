//! What `www/worker.js` calls.
use crate::probe::Probe;
use std::{
    io,
    path::Path,
    time::{Duration, SystemTime},
};
use tribes_engine::disk;
use wasm_bindgen::prelude::*;

/// Where the files are for the engine.
const GAME: &str = "game";
const USER: &str = "user";

#[wasm_bindgen]
extern "C" {
    /// A file that can be read at once, such as a `FileSystemSyncAccessHandle`.
    pub type Handle;
    #[wasm_bindgen(method, catch)]
    fn read(this: &Handle, bytes: &mut [u8], offset: f64) -> Result<f64, JsValue>;
    #[wasm_bindgen(js_namespace = console)]
    fn error(text: &str);
}

struct Remote {
    handle: Handle,
    size: u64,
}
// SAFETY: a worker without shared memory has only one thread.
unsafe impl Send for Remote {}
unsafe impl Sync for Remote {}
impl disk::Source for Remote {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&self, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
        // No byte beyond the end, which would only be a short read.
        if offset + bytes.len() as u64 > self.size {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        match self.handle.read(bytes, offset as f64) {
            Ok(count) if count == bytes.len() as f64 => Ok(()),
            Ok(_) => Err(io::ErrorKind::UnexpectedEof.into()),
            Err(e) => Err(io::Error::other(format!("{e:?}"))),
        }
    }
}

fn told(e: io::Error) -> JsError {
    JsError::new(&e.to_string())
}

#[wasm_bindgen(start)]
fn start() {
    std::panic::set_hook(Box::new(|panic| error(&panic.to_string())));
}
/// Add a file of the game. `changed` is in milliseconds since 1970.
#[wasm_bindgen]
pub fn add_file(path: &str, handle: Handle, size: f64, changed: f64) {
    let size = size as u64;
    let changed = SystemTime::UNIX_EPOCH + Duration::from_millis(changed as u64);
    let path = Path::new(GAME).join(path);
    disk::add(&path, Remote { handle, size }, changed);
}

#[wasm_bindgen]
pub struct Match(Probe);
#[wasm_bindgen]
impl Match {
    #[wasm_bindgen(constructor)]
    pub fn new(mission: &str, bots: &str) -> Result<Match, JsError> {
        let probe = Probe::start(Path::new(GAME), Path::new(USER), mission, bots);
        Ok(Self(probe.map_err(told)?))
    }
    pub fn step(&mut self) -> Option<String> {
        self.0.step()
    }
    pub fn console(&self) -> String {
        self.0.console()
    }
}
