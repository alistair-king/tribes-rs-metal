//! The start page, dressed with pictures from the player's own copy.
use crate::{worker::told, GAME, USER};
use std::path::Path;
use tribes_engine::welcome;
use wasm_bindgen::prelude::*;

/// Pictures with four bytes a pixel.
#[wasm_bindgen(getter_with_clone)]
pub struct Welcome {
    pub background: Vec<u8>,
    pub background_width: u32,
    pub title: Vec<u8>,
    pub title_width: u32,
}
#[wasm_bindgen]
pub fn welcome(title: &str) -> Result<Welcome, JsError> {
    let seen = welcome::Welcome::read(Path::new(GAME), Path::new(USER), title);
    let welcome::Welcome { background, title } = seen.map_err(told)?;
    Ok(Welcome {
        background: background.pixels,
        background_width: background.width,
        title: title.pixels,
        title_width: title.width,
    })
}
