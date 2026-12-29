//! The start page, dressed with pictures from the player's own copy.
use crate::{is_first, worker::told, GAME, USER};
use std::path::Path;
use tribes_engine::{first::screen, welcome};
use wasm_bindgen::prelude::*;

/// Pictures with four bytes a pixel.
#[wasm_bindgen(getter_with_clone)]
pub struct Welcome {
    pub background: Vec<u8>,
    pub background_width: u32,
    /// Empty if the game has no letters for it.
    pub title: Vec<u8>,
    pub title_width: u32,
}
#[wasm_bindgen]
pub fn welcome(title: &str) -> Result<Welcome, JsError> {
    if is_first() {
        let background = screen::background(Path::new(GAME), Path::new(USER)).map_err(told)?;
        return Ok(Welcome {
            background: background.pixels,
            background_width: background.width,
            title: Vec::new(),
            title_width: 0,
        });
    }
    let seen = welcome::Welcome::read(Path::new(GAME), Path::new(USER), title);
    let welcome::Welcome { background, title } = seen.map_err(told)?;
    Ok(Welcome {
        background: background.pixels,
        background_width: background.width,
        title: title.pixels,
        title_width: title.width,
    })
}
