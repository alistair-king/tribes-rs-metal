//! What `www/worker.js` calls.
use crate::{probe::Probe, screen::Screen, sight::Sight, speed, GAME, USER};
use std::{
    io,
    path::Path,
    time::{Duration, SystemTime},
};
use tribes_engine::{
    disk,
    first::unpack,
    install::{self, Files},
    play::Play,
};
use tribes_frame::Game;
use tribes_gpu::wgpu::web_sys::OffscreenCanvas;
use wasm_bindgen::prelude::*;

/// For looking at a mission. The page keeps nothing of it.
const VISITOR: &str = "visitor";

#[wasm_bindgen]
extern "C" {
    /// A file that can be read or written at once.
    pub type Handle;
    #[wasm_bindgen(method, catch)]
    fn read(this: &Handle, bytes: &mut [u8], offset: f64) -> Result<f64, JsValue>;
    #[wasm_bindgen(method, catch)]
    pub fn write(this: &Handle, bytes: &[u8]) -> Result<(), JsValue>;
    #[wasm_bindgen(js_namespace = console)]
    fn error(text: &str);
    #[wasm_bindgen(js_namespace = console)]
    pub fn warn(text: &str);
    #[wasm_bindgen(js_namespace = performance)]
    fn now() -> f64;
}

pub struct Remote {
    handle: Handle,
    size: u64,
}
impl Remote {
    pub fn new(handle: Handle, size: f64) -> Self {
        let size = size as u64;
        Self { handle, size }
    }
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

pub fn told(e: io::Error) -> JsError {
    JsError::new(&e.to_string())
}

#[wasm_bindgen(start)]
fn start() {
    std::panic::set_hook(Box::new(|panic| error(&panic.to_string())));
}
/// Put a file in place: `game/base/audio.vl2`, or one of the player's in
/// `user/`. `changed` is in milliseconds since 1970.
#[wasm_bindgen]
pub fn add_file(path: &str, handle: Handle, size: f64, changed: f64) {
    let changed = SystemTime::UNIX_EPOCH + Duration::from_millis(changed as u64);
    disk::add(Path::new(path), Remote::new(handle, size), changed);
}
/// Forget all files, to put them in place anew.
#[wasm_bindgen]
pub fn clear_files() {
    disk::clear();
}

/// A file that the game wrote, or deleted if it has no data.
#[wasm_bindgen(getter_with_clone)]
pub struct Change {
    pub path: String,
    pub data: Option<Vec<u8>>,
}
/// What the game wrote since the last call.
#[wasm_bindgen]
pub fn changes() -> Result<Vec<Change>, JsError> {
    let changes = disk::changes().into_iter().map(|(path, file)| {
        let data = file.map(|file| file.read_at(0, file.size()? as usize));
        Ok(Change {
            path: path.to_string_lossy().into_owned(),
            data: data.transpose()?,
        })
    });
    changes.collect::<io::Result<_>>().map_err(told)
}

enum Unpacker {
    First(unpack::Unpacker),
    Second(install::Unpacker),
}
impl Unpacker {
    fn next(&mut self) -> Option<io::Result<Files>> {
        match self {
            Self::First(unpacker) => unpacker.next(),
            Self::Second(unpacker) => unpacker.next(),
        }
    }
    /// How many bytes are done, and how many there are.
    fn state(&self) -> [usize; 2] {
        match self {
            Self::First(unpacker) => [unpacker.done, unpacker.size],
            Self::Second(unpacker) => [unpacker.done, unpacker.size],
        }
    }
}
/// Takes the installer apart, one file at a time, so that the page can open the
/// places for them in between.
#[wasm_bindgen]
pub struct Import {
    unpacker: Unpacker,
    data: Vec<u8>,
}
#[wasm_bindgen]
impl Import {
    /// `is_first` says which game it has to be.
    #[wasm_bindgen(constructor)]
    pub fn new(handle: Handle, size: f64, is_first: bool) -> Result<Import, JsError> {
        let path = Path::new("installer");
        disk::add(path, Remote::new(handle, size), SystemTime::UNIX_EPOCH);
        let unpacker = match is_first {
            true => unpack::Unpacker::open(path).map(Unpacker::First),
            false => install::Unpacker::open(path).map(Unpacker::Second),
        };
        Ok(Self {
            unpacker: unpacker.map_err(told)?,
            data: Vec::new(),
        })
    }
    /// Unpack the next file. The result is its names, or nothing at the end.
    pub fn step(&mut self) -> Result<Option<Vec<String>>, JsError> {
        // Two large ones at once would take twice the room.
        self.data = Vec::new();
        let Some(files) = self.unpacker.next() else {
            return Ok(None);
        };
        let (names, data) = files.map_err(told)?;
        self.data = data;
        Ok(Some(names))
    }
    pub fn write(&self, to: &Handle) -> Result<(), JsValue> {
        to.write(&self.data)
    }
    /// How much of the installer is done, from 0 to 1.
    pub fn part(&self) -> f64 {
        let [done, size] = self.unpacker.state();
        done as f64 / size as f64
    }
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

/// A mission on a canvas, from a fixed place.
#[wasm_bindgen]
pub struct Look {
    sight: Sight,
    screen: Screen,
}
#[wasm_bindgen]
impl Look {
    pub async fn open(canvas: OffscreenCanvas, mission: String) -> Result<Look, JsError> {
        // Without WebGPU there is no need to load anything.
        let screen = Screen::open(canvas).await.map_err(|e| JsError::new(&e))?;
        let sight = Sight::new(Path::new(GAME), Path::new(VISITOR), &mission);
        let sight = sight.map_err(told)?;
        Ok(Self { sight, screen })
    }
    /// `seconds` is the time since the last picture.
    pub fn draw(&mut self, width: u32, height: u32, seconds: f32) {
        let size = [width, height];
        self.screen.draw(self.sight.feed(size, seconds), size);
    }
    pub fn is_lost(&self) -> bool {
        self.screen.is_lost()
    }
    pub async fn restore(&mut self) -> Result<(), JsError> {
        let restored = self.screen.restore().await;
        self.sight.reload();
        restored.map_err(|e| JsError::new(&e))
    }
    pub fn lose(&self) {
        self.screen.lose();
    }
}

/// A game on a canvas, to time its pictures.
#[wasm_bindgen]
pub struct Timed {
    play: Play,
    screen: Screen,
}
#[wasm_bindgen]
impl Timed {
    /// `what` is a recording, or a mission and the number of bots.
    pub async fn open(canvas: OffscreenCanvas, what: Vec<String>) -> Result<Timed, JsError> {
        let screen = Screen::open(canvas).await.map_err(|e| JsError::new(&e))?;
        let (game, user) = (Path::new(GAME), Path::new(USER));
        let play = match &what[..] {
            [mission, bots] => speed::fight(game, user, mission, bots),
            [file] => speed::watch(game, user, Path::new(file)),
            _ => return Err(JsError::new("needs a recording, or a mission and bots")),
        };
        let play = play.map_err(told)?;
        Ok(Self { play, screen })
    }
    /// The next picture. The result is the milliseconds of the game and of
    /// handing it over.
    pub fn draw(&mut self, width: u32, height: u32) -> Vec<f64> {
        let size = [width, height];
        let start = now();
        let feed = self.play.frame(speed::SECONDS, size.map(|n| n as f32));
        let played = now();
        self.screen.draw(feed, size);
        vec![played - start, now() - played]
    }
}
