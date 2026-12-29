//! Pictures, lists of pictures and fonts of the screens, with the colours of
//! the palette that the screen names.
use crate::{
    draw::{Feed, Picture},
    first::palette::{self, Palettes},
    invalid,
    vfs::Vfs,
    vm::to_bytes,
};
use std::{collections::HashMap, io, path::Path, rc::Rc};

/// Between a letter and the bytes of a font file.
const TABLE: usize = 60;
/// Bytes for each letter.
const GLYPH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub texture: u32,
    pub size: [i32; 2],
}
#[derive(Clone, Copy)]
pub struct Glyph {
    pub page: usize,
    pub at: [i32; 2],
    pub size: [i32; 2],
    /// Pixels below the top of the line.
    pub down: i32,
}
pub struct Font {
    pub height: i32,
    spacing: i32,
    glyphs: Vec<Option<Glyph>>,
    first: usize,
    pub pages: Vec<Sprite>,
}
impl Font {
    pub fn glyph(&self, letter: u8) -> Option<Glyph> {
        let place = usize::from(letter).checked_sub(self.first)?;
        *self.glyphs.get(place)?
    }
    /// How far the next letter is.
    pub fn step(&self, letter: u8) -> i32 {
        self.glyph(letter)
            .map_or(0, |glyph| glyph.size[0] + self.spacing)
    }
    pub fn width(&self, text: &str) -> i32 {
        self.width_of(&to_bytes(text))
    }
    pub fn width_of(&self, letters: &[u8]) -> i32 {
        letters.iter().map(|letter| self.step(*letter)).sum()
    }
}

/// What is behind the menu, for a page that opens before the game does.
pub fn background(game: &Path, user: &Path) -> io::Result<Picture> {
    let mut files = Vfs::open(game, user)?;
    files.mount_volume("Shell.vol")?;
    let palettes = Palettes::read(&files.read(super::paint::PALETTE)?)?;
    Ok(palette::picture(&files.read("DarkLogo.bmp")?, &palettes)?.0)
}

/// What the graphics card already has.
#[derive(Default)]
pub struct Art {
    palettes: Option<(String, Palettes)>,
    pictures: HashMap<String, Option<Sprite>>,
    /// By name, and whether they have holes.
    lists: HashMap<(String, bool), Rc<[Sprite]>>,
    fonts: HashMap<String, Option<Rc<Font>>>,
}
impl Art {
    /// Everything gets new colours if the palette is another one.
    pub fn set_palette(&mut self, files: &Vfs, feed: &mut Feed, name: &str) {
        let known = self.palettes.as_ref().is_some_and(|(now, _)| now == name);
        if known || name.is_empty() {
            return;
        }
        let palettes = files.read(name).and_then(|bytes| Palettes::read(&bytes));
        if let Ok(palettes) = palettes {
            self.unload(feed);
            *self = Self {
                palettes: Some((name.to_owned(), palettes)),
                ..Self::default()
            };
        }
    }
    /// The graphics card can forget all of it.
    fn unload(&self, feed: &mut Feed) {
        let pictures = self.pictures.values().flatten();
        let lists = self.lists.values().flat_map(|list| list.iter());
        let fonts = self.fonts.values().flatten();
        let pages = fonts.flat_map(|font| &font.pages);
        for sprite in pictures.chain(lists).chain(pages) {
            feed.drop_picture(sprite.texture);
        }
    }
    /// A colour of another palette, which may let light through.
    pub fn color_in(&self, palette: i32, number: u32) -> [u8; 4] {
        let palettes = self.palettes.as_ref();
        let color = palettes.and_then(|(_, all)| all.color_in(palette, number as u8));
        color.unwrap_or_default()
    }
    pub fn color(&self, number: u32) -> [u8; 4] {
        let palettes = self.palettes.as_ref();
        palettes.map_or([0, 0, 0, 255], |(_, palettes)| palettes.color(number as u8))
    }
    /// None if the file is missing, as with many buttons that lack a state.
    pub fn picture(&mut self, files: &Vfs, feed: &mut Feed, name: &str) -> Option<Sprite> {
        let name = name.to_ascii_lowercase();
        if let Some(known) = self.pictures.get(&name) {
            return *known;
        }
        let (_, palettes) = self.palettes.as_ref()?;
        let bytes = files.read(&name).ok();
        let sprite = bytes.and_then(|bytes| add(feed, &bytes, palettes).ok());
        self.pictures.insert(name, sprite);
        sprite
    }
    /// The same for pictures with holes.
    pub fn cut_out(&mut self, files: &Vfs, feed: &mut Feed, name: &str) -> Option<Sprite> {
        let key = format!("{} with holes", name.to_ascii_lowercase());
        if let Some(known) = self.pictures.get(&key) {
            return *known;
        }
        let (_, palettes) = self.palettes.as_ref()?;
        let bytes = files.read(name).ok();
        let picture = bytes.and_then(|bytes| palette::cut_out(&bytes, palettes).ok());
        let sprite = picture.map(|picture| sprite(feed, picture));
        self.pictures.insert(key, sprite);
        sprite
    }
    /// The pictures of a `.pba` file.
    pub fn list(&mut self, files: &Vfs, feed: &mut Feed, name: &str) -> Rc<[Sprite]> {
        self.list_with(files, feed, name, false)
    }
    /// The same for pictures with holes.
    pub fn cut_out_list(&mut self, files: &Vfs, feed: &mut Feed, name: &str) -> Rc<[Sprite]> {
        self.list_with(files, feed, name, true)
    }
    fn list_with(
        &mut self,
        files: &Vfs,
        feed: &mut Feed,
        name: &str,
        has_holes: bool,
    ) -> Rc<[Sprite]> {
        let key = (name.to_ascii_lowercase(), has_holes);
        if let Some(known) = self.lists.get(&key) {
            return known.clone();
        }
        let Some((_, palettes)) = &self.palettes else {
            return Rc::default();
        };
        let bytes = files.read(name).unwrap_or_default();
        let pictures = parts(&bytes).unwrap_or_default();
        let pictures = pictures.iter().map(|bytes| match has_holes {
            true => Ok(sprite(feed, palette::cut_out(bytes, palettes)?)),
            false => add(feed, bytes, palettes),
        });
        let list: Rc<[Sprite]> = pictures.collect::<io::Result<_>>().unwrap_or_default();
        self.lists.insert(key, list.clone());
        list
    }
    pub fn font(&mut self, files: &Vfs, feed: &mut Feed, name: &str) -> Option<Rc<Font>> {
        let name = name.to_ascii_lowercase();
        if let Some(known) = self.fonts.get(&name) {
            return known.clone();
        }
        let (_, palettes) = self.palettes.as_ref()?;
        let bytes = files.read(&name).ok();
        let font = bytes.and_then(|bytes| read_font(feed, &bytes, palettes).ok());
        let font = font.map(Rc::new);
        self.fonts.insert(name, font.clone());
        font
    }
}
fn sprite(feed: &mut Feed, picture: Picture) -> Sprite {
    Sprite {
        size: [picture.width as i32, picture.height as i32],
        texture: feed.add_picture(picture),
    }
}
fn add(feed: &mut Feed, bytes: &[u8], palettes: &Palettes) -> io::Result<Sprite> {
    Ok(sprite(feed, palette::picture(bytes, palettes)?.0))
}
/// The pictures in a list. The sizes of whole pictures are wrong in fonts, but
/// those of their parts are right.
fn parts(bytes: &[u8]) -> io::Result<Vec<&[u8]>> {
    let bad = || invalid("not a list of pictures");
    if !bytes.starts_with(b"PBMA") {
        return Err(bad());
    }
    let mut found = Vec::new();
    let mut start = None;
    let mut at = 8;
    while let Some((tag, size)) = bytes.get(at..at + 8).map(|head| head.split_at(4)) {
        if tag == b"PBMP" {
            found.extend(start.replace(at).map(|start| &bytes[start..at]));
            at += 8;
        } else {
            let size = u32::from_le_bytes(*size.first_chunk().unwrap()) as usize;
            at += size.checked_add(8).ok_or_else(bad)?;
            if at > bytes.len() {
                return Err(bad());
            }
        }
    }
    found.extend(start.map(|start| &bytes[start..at]));
    if found.is_empty() {
        return Err(bad());
    }
    Ok(found)
}
fn read_font(feed: &mut Feed, bytes: &[u8], palettes: &Palettes) -> io::Result<Font> {
    let bad = || invalid("not a font of the first game");
    if !bytes.starts_with(b"PFON") {
        return Err(bad());
    }
    let number = |i: usize| {
        let bytes = bytes.get(8 + i * 4..)?.first_chunk()?;
        Some(u32::from_le_bytes(*bytes) as i32)
    };
    let field = |i: usize| number(i).ok_or_else(bad);
    let [count, height, baseline, spacing] = [field(3)?, field(4)?, field(8)?, field(11)?];
    let first = field(12)?;
    let letters = (first & 0xffff) as usize;
    let table = bytes.get(TABLE..TABLE + letters * 2).ok_or_else(bad)?;
    let count = usize::try_from(count).map_err(|_| bad())?;
    let glyphs = bytes.get(TABLE + letters * 2..).ok_or_else(bad)?;
    let size = count.checked_mul(GLYPH).ok_or_else(bad)?;
    let (glyphs, pages) = glyphs.split_at_checked(size).ok_or_else(bad)?;
    let pages = parts(pages)?
        .iter()
        .map(|page| {
            let dots = palette::dots(page)?;
            let color = |dot: &u8| match *dot {
                0 => [0; 4],
                dot => palettes.color(dot),
            };
            let picture = Picture {
                width: dots.size[0],
                height: dots.size[1],
                pixels: dots.rows.iter().flat_map(color).collect(),
            };
            Ok(sprite(feed, picture))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let glyph = |place: &[u8; 2]| {
        let place = usize::from(u16::from_le_bytes(*place));
        let [page, x, y, w, h, offset, ..] = *glyphs.as_chunks::<GLYPH>().0.get(place)?;
        let page = usize::from(page);
        let size = [w, h].map(i32::from);
        (page < pages.len()).then_some(Glyph {
            page,
            at: [x, y].map(i32::from),
            size,
            down: baseline - size[1] + i32::from(offset as i8),
        })
    };
    Ok(Font {
        height,
        spacing,
        glyphs: table.as_chunks().0.iter().map(glyph).collect(),
        first: (first >> 16) as usize,
        pages,
    })
}
