//! Pictures and fonts of the interface. Their sizes decide the layout, so they
//! are here and not with the renderer.
use super::super::{scene::pictures, Sim};
use crate::{
    draw::Picture,
    picture,
    vm::{to_bytes, Vm},
};
use std::{collections::HashMap, rc::Rc};

pub struct Image {
    pub id: u32,
    pub size: [i32; 2],
    /// Four bytes a pixel.
    pub pixels: Vec<u8>,
}
#[derive(Clone, Copy, Default)]
pub struct Glyph {
    /// Corner in the font's picture.
    pub from: [i32; 2],
    pub size: [i32; 2],
    /// From the pen to the left edge, and from the top edge to the baseline.
    pub origin: [i32; 2],
    pub advance: i32,
}
pub struct Font {
    pub height: i32,
    pub baseline: i32,
    pub image: Rc<Image>,
    glyphs: Vec<Option<Glyph>>,
}
/// Spaces in a tab.
const TAB: i32 = 3;

impl Font {
    pub fn glyph(&self, code: u8) -> Option<Glyph> {
        self.glyphs[usize::from(code)]
    }
    /// How far a character moves the pen. Codes for colours have no width.
    pub fn advance(&self, code: u8) -> i32 {
        if code == b'\t' {
            return TAB * self.advance(b' ');
        }
        self.glyph(code).map_or(0, |glyph| glyph.advance)
    }
    pub fn width(&self, text: &str) -> i32 {
        to_bytes(text).iter().map(|code| self.advance(*code)).sum()
    }
    /// A text in black, on nothing.
    pub fn picture(&self, text: &str) -> Picture {
        let size = [self.width(text).max(1), self.height.max(1)];
        let mut pixels = vec![0; (size[0] * size[1]) as usize * 4];
        let mut pen = 0;
        for code in to_bytes(text) {
            let Some(glyph) = self.glyph(code) else {
                continue;
            };
            let corner = [pen + glyph.origin[0], self.baseline - glyph.origin[1]];
            for (x, y) in (0..glyph.size[1]).flat_map(|y| (0..glyph.size[0]).map(move |x| (x, y))) {
                let at = [corner[0] + x, corner[1] + y];
                if (0..2).all(|i| (0..size[i]).contains(&at[i])) {
                    let covers = self.image.pixel(glyph.from[0] + x, glyph.from[1] + y)[3];
                    let alpha = &mut pixels[(at[1] * size[0] + at[0]) as usize * 4 + 3];
                    *alpha = covers.max(*alpha);
                }
            }
            pen += glyph.advance;
        }
        Picture {
            width: size[0] as u32,
            height: size[1] as u32,
            pixels,
        }
    }
    /// A font for tests in which every letter is this wide.
    #[cfg(test)]
    pub fn even(width: i32) -> Self {
        let glyph = Glyph {
            advance: width,
            ..Glyph::default()
        };
        Self {
            height: 10,
            baseline: 8,
            image: Rc::new(Image {
                id: 0,
                size: [1, 1],
                pixels: vec![255; 4],
            }),
            glyphs: (0..256).map(|code| (code >= 32).then_some(glyph)).collect(),
        }
    }
    /// Read a `.gft` file: numbers, glyph records, a picture, and the glyph
    /// of each character code.
    pub fn read(bytes: &[u8], id: u32) -> Option<Self> {
        let word = |at: usize| {
            let bytes = bytes.get(at..at + 4)?.try_into().ok()?;
            Some(u32::from_le_bytes(bytes) as usize)
        };
        let (version, count, pages) = (word(0)?, word(12)?, word(16 + word(12)? * 9)?);
        if version != 1 || pages != 1 {
            return None;
        }
        let records = bytes.get(16..16 + count * 9)?.as_chunks::<9>().0;
        let codes = bytes.len().checked_sub(512)?;
        let mut picture = picture::read(bytes.get(20 + count * 9..codes)?).ok()?;
        // Grey levels say how much of each pixel the letter covers.
        for pixel in picture.pixels.as_chunks_mut::<4>().0 {
            *pixel = [255, 255, 255, pixel[0]];
        }
        let near = |n: u8| i32::from(n as i8);
        let glyph = |code: &[u8; 2]| {
            let [_, _, x, y, w, h, left, up, advance] =
                *records.get(usize::from(u16::from_le_bytes(*code)))?;
            Some(Glyph {
                from: [x.into(), y.into()],
                size: [w.into(), h.into()],
                origin: [near(left), near(up)],
                advance: near(advance),
            })
        };
        Some(Self {
            height: word(4)? as i32,
            baseline: word(8)? as i32,
            image: Image::new(picture, id),
            glyphs: bytes[codes..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(glyph)
                .collect(),
        })
    }
}

impl Image {
    fn new(picture: Picture, id: u32) -> Rc<Self> {
        Rc::new(Self {
            id,
            size: [picture.width as i32, picture.height as i32],
            pixels: picture.pixels,
        })
    }
    fn pixel(&self, x: i32, y: i32) -> &[u8] {
        let at = (y * self.size[0] + x) as usize * 4;
        &self.pixels[at..at + 4]
    }
    /// Parts of a picture that lines of a marker colour separate. The first
    /// marker line is as long as a column is wide. One more pixel around each
    /// part does not belong to it.
    fn cut(&self, columns: usize, rows: usize, id: &mut u32) -> Option<Vec<Rc<Self>>> {
        let [width, height] = self.size;
        let marker = |x, y| self.pixel(x, y) == self.pixel(0, 0);
        let mut parts = Vec::new();
        let mut top = 0;
        for _ in 0..rows {
            let wide = (0..width)
                .take_while(|x| top < height && marker(*x, top))
                .count() as i32;
            top += 1;
            let tall = (top..height).take_while(|y| !marker(0, *y)).count() as i32;
            if wide * columns as i32 > width || wide < 3 || tall < 3 {
                return None;
            }
            for column in 0..columns as i32 {
                let left = column * wide + 1;
                let lines = (top + 1..top + tall - 1).map(|y| {
                    let start = (y * width + left) as usize * 4;
                    &self.pixels[start..start + (wide as usize - 2) * 4]
                });
                *id += 1;
                parts.push(Rc::new(Self {
                    id: *id,
                    size: [wide - 2, tall - 2],
                    pixels: lines.collect::<Vec<_>>().concat(),
                }));
            }
            top += tall;
        }
        Some(parts)
    }
}

type Parts = Rc<Vec<Rc<Image>>>;
#[derive(Default)]
pub struct Art {
    images: HashMap<Rc<str>, Option<Rc<Image>>>,
    parts: HashMap<(Rc<str>, usize, usize), Option<Parts>>,
    fonts: HashMap<(Rc<str>, i32), Option<Rc<Font>>>,
    last: u32,
}

impl Vm<Sim> {
    pub(super) fn image(&mut self, name: &str) -> Option<Rc<Image>> {
        if name.is_empty() {
            return None;
        }
        if let Some(image) = self.host.screen.art.images.get(name) {
            return image.clone();
        }
        let picture = pictures::path(self, name, false).and_then(|path| {
            let picture = self.files.read(&path).and_then(|b| picture::read(&b));
            picture.map_err(|e| self.unusable(&path, e)).ok()
        });
        let art = &mut self.host.screen.art;
        art.last += 1;
        let image = picture.map(|picture| Image::new(picture, art.last));
        art.images.insert(name.into(), image.clone());
        image
    }
    /// The parts of a picture, row by row.
    pub(super) fn parts(&mut self, name: &str, columns: usize, rows: usize) -> Option<Parts> {
        let key = (name.into(), columns, rows);
        if let Some(parts) = self.host.screen.art.parts.get(&key) {
            return parts.clone();
        }
        let image = self.image(name);
        let art = &mut self.host.screen.art;
        let parts = image.and_then(|image| image.cut(columns, rows, &mut art.last));
        let parts = parts.map(Rc::new);
        art.parts.insert(key, parts.clone());
        parts
    }
    /// A font by name and height. The original asks Windows for a font that
    /// no file has. Here the nearest height, or another font, replaces it.
    pub(super) fn font(&mut self, name: &str, height: i32) -> Option<Rc<Font>> {
        let key = (Rc::from(name.to_ascii_lowercase()), height);
        if let Some(font) = self.host.screen.art.fonts.get(&key) {
            return font.clone();
        }
        let families = [&key.0, "univers", "arial"];
        let nearest = families.into_iter().find_map(|family| {
            let mut heights: Vec<_> = (4..64).collect();
            heights.sort_by_key(|other: &i32| (other - height).abs());
            let mut paths = heights.iter().map(|h| format!("fonts/{family}_{h}.gft"));
            paths.find(|path| self.files.is_file(path))
        });
        let bytes = nearest.and_then(|path| self.files.read(&path).ok());
        let art = &mut self.host.screen.art;
        art.last += 1;
        let font = bytes
            .and_then(|bytes| Font::read(&bytes, art.last))
            .map(Rc::new);
        art.fonts.insert(key, font.clone());
        font
    }
}
