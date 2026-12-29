//! What `www/worker.js` calls for the player's own files.
use crate::{
    first, is_first,
    parcel::{self, Sorted},
    shelf::{self, Sort},
    worker::{told, Handle, Remote},
    GAME, USER,
};
use std::{io, path::Path, time::SystemTime};
use tribes_engine::disk;
use wasm_bindgen::prelude::*;

/// See `shelf::Thing`.
#[wasm_bindgen(getter_with_clone)]
pub struct Thing {
    pub sort: String,
    pub name: String,
    pub path: String,
    pub size: f64,
    pub about: String,
    pub works: bool,
    pub own: bool,
}
#[wasm_bindgen]
pub fn things() -> Result<Vec<Thing>, JsError> {
    let things = match is_first() {
        true => first::list(Path::new(USER)),
        false => shelf::list(Path::new(GAME), Path::new(USER)),
    };
    let things = things.map_err(told)?;
    let things = things.into_iter().map(|thing| Thing {
        sort: match thing.sort {
            Sort::Recording => "recording",
            Sort::Maps => "maps",
            Sort::Mod => "mod",
            Sort::Script => "script",
        }
        .into(),
        name: thing.name,
        path: thing.path,
        size: thing.size as f64,
        about: thing.about,
        works: thing.works,
        own: thing.own,
    });
    Ok(things.collect())
}
#[wasm_bindgen]
pub fn settings() -> Result<Vec<u8>, JsError> {
    let settings = match is_first() {
        true => first::settings(Path::new(USER)),
        false => shelf::settings(Path::new(USER)),
    };
    settings.map_err(told)
}

/// A file or folder that the player chose. First `add` everything in it, then
/// `sort`, then `write` each item that has a `place`.
#[wasm_bindgen]
pub struct Parcel {
    parcel: parcel::Parcel,
    sorted: Option<Sorted>,
}
#[wasm_bindgen]
impl Parcel {
    #[wasm_bindgen(constructor)]
    pub fn new(name: &str) -> Self {
        Self {
            parcel: parcel::Parcel::new(name),
            sorted: None,
        }
    }
    pub fn add(&mut self, path: &str, handle: Handle, size: f64) -> Result<(), JsError> {
        let place = Path::new("parcel");
        disk::add(place, Remote::new(handle, size), SystemTime::UNIX_EPOCH);
        let file = disk::File::open(place).map_err(told)?;
        self.parcel.add(path, file).map_err(told)
    }
    /// The result is what the player should hear.
    pub fn sort(&mut self, there: Vec<String>) -> Result<String, JsError> {
        let sorted = match is_first() {
            true => first::sort(&self.parcel, &there),
            false => self.parcel.sort(&there),
        };
        let sorted = sorted.map_err(told)?;
        let summary = sorted.summary.clone();
        self.sorted = Some(sorted);
        Ok(summary)
    }
    /// Folders of mods, whose older version has to go.
    pub fn mods(&self) -> Vec<String> {
        let sorted = self.sorted.iter();
        sorted.flat_map(|sorted| sorted.mods.clone()).collect()
    }
    /// Where each item goes, or nothing if nobody needs it.
    pub fn places(&self) -> Vec<String> {
        let places = self.sorted.iter().flat_map(|sorted| &sorted.places);
        places.map(|p| p.clone().unwrap_or_default()).collect()
    }
    pub fn write(&self, i: usize, to: &Handle) -> Result<(), JsError> {
        let mut write = |bytes: &[u8]| {
            to.write(bytes).map_err(|e| {
                let e = e.dyn_into::<js_sys::Error>();
                io::Error::other(e.map_or("no room".into(), |e| String::from(e.message())))
            })
        };
        self.parcel.copy(i, &mut write).map_err(told)
    }
}
