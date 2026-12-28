//! Pictures of the first game. They have one byte for each pixel, and a mission
//! chooses the file with the colours.
use crate::{draw::Picture, invalid};
use std::{collections::HashMap, io};

/// Colours of one palette, with how opaque they are.
type Colors = [[u8; 4]; 256];
/// Before the palettes: a tag, four numbers and which colours may be matched.
const HEAD: usize = 52;
/// After the colours come the number of the palette and its kind.
const RECORD: usize = 256 * 4 + 8;
const LARGEST: usize = 4096;

/// The palette of most things. It also has the colour of the haze.
const MAIN: i32 = -1;

pub struct Palettes {
    colors: HashMap<i32, Colors>,
    /// What things far away turn into.
    pub haze: [u8; 3],
}
impl Palettes {
    pub fn read(bytes: &[u8]) -> io::Result<Self> {
        let bad = || invalid("not a file of palettes");
        if !bytes.starts_with(b"PL98") {
            return Err(bad());
        }
        let count = number(bytes, 4).ok_or_else(bad)? as usize;
        let records = bytes.get(HEAD..).ok_or_else(bad)?.as_chunks::<RECORD>().0;
        let records = records.get(..count).ok_or_else(bad)?;
        // What follows is for graphics cards with 256 colours.
        let palette = |record: &[u8; RECORD]| {
            let colors = record.as_chunks().0.first_chunk().copied();
            Some((number(record, 1024)? as i32, colors?))
        };
        let colors: HashMap<_, _> = records
            .iter()
            .map(palette)
            .collect::<Option<_>>()
            .ok_or_else(bad)?;
        let haze = number(bytes, 16).ok_or_else(bad)? as usize;
        let haze = colors.get(&MAIN).and_then(|main| main.get(haze));
        let [r, g, b, _] = haze.copied().unwrap_or_default();
        Ok(Self {
            colors,
            haze: [r, g, b],
        })
    }
    /// A colour of one of the palettes, with how opaque it is.
    pub fn color_in(&self, palette: i32, number: u8) -> Option<[u8; 4]> {
        let colors = self.colors.get(&palette)?;
        Some(colors[usize::from(number)])
    }
    /// A colour of the main palette, as screens name them.
    pub fn color(&self, number: u8) -> [u8; 4] {
        let main = self.colors.get(&MAIN);
        let [r, g, b, _] = main.map_or([0; 4], |main| main[usize::from(number)]);
        [r, g, b, 255]
    }
}

/// How a picture mixes with what is behind it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Solid,
    /// Has holes.
    Cut,
    Translucent,
    Additive,
    Subtractive,
}
impl Kind {
    fn of(flags: u32) -> Self {
        match flags {
            _ if flags & 32 != 0 => Self::Subtractive,
            _ if flags & 16 != 0 => Self::Additive,
            _ if flags & 4 != 0 => Self::Translucent,
            _ if flags & 1 != 0 => Self::Cut,
            _ => Self::Solid,
        }
    }
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}
/// A picture with the colours of its palette. Smaller copies are left out.
pub fn picture(bytes: &[u8], palettes: &Palettes) -> io::Result<(Picture, Kind)> {
    let dots = dots(bytes)?;
    let colors = palettes.colors.get(&dots.palette);
    let missing = || invalid(&format!("palette {} is missing", dots.palette));
    let colors = colors.ok_or_else(missing)?;
    let kind = Kind::of(dots.flags);
    let color = |dot: &u8| {
        let mut color = colors[usize::from(*dot)];
        if !matches!(kind, Kind::Cut | Kind::Translucent) {
            color[3] = 255;
        }
        color
    };
    let [width, height] = dots.size;
    let picture = Picture {
        width,
        height,
        pixels: dots.rows.iter().flat_map(color).collect(),
    };
    Ok((picture, kind))
}
/// A picture of the display in a match, with holes where its number is 0.
pub fn cut_out(bytes: &[u8], palettes: &Palettes) -> io::Result<Picture> {
    let holes = dots(bytes)?.rows;
    let (mut picture, _) = picture(bytes, palettes)?;
    let pixels = picture.pixels.as_chunks_mut::<4>().0;
    for (pixel, dot) in pixels.iter_mut().zip(holes) {
        pixel[3] = if dot == 0 { 0 } else { 255 };
    }
    Ok(picture)
}
/// A picture before it has colours.
pub(super) struct Dots {
    pub size: [u32; 2],
    /// One byte for each pixel.
    pub rows: Vec<u8>,
    flags: u32,
    palette: i32,
}
pub(super) fn dots(bytes: &[u8]) -> io::Result<Dots> {
    let bad = || invalid("not a picture of the first game");
    if !bytes.starts_with(b"PBMP") {
        return Err(bad());
    }
    let (mut head, mut dots, mut palette) = (None, None, None);
    let mut at = 8;
    while let Some(tag) = bytes.get(at..at + 4) {
        let size = number(bytes, at + 4).ok_or_else(bad)? as usize;
        let body = bytes[at + 8..].get(..size).ok_or_else(bad)?;
        match tag {
            b"head" => head = Some(body),
            b"data" => dots = Some(body),
            b"PiDX" => palette = number(body, 0),
            _ => {}
        }
        at += 8 + size;
    }
    let (head, dots) = head.zip(dots).ok_or_else(bad)?;
    let part = |i: usize| number(head, i * 4).ok_or_else(bad);
    let [width, height, bits, flags] = [part(1)?, part(2)?, part(3)?, part(4)?];
    let [across, down] = [width, height].map(|n| n as usize);
    if bits != 8 || !(1..=LARGEST).contains(&across) || !(1..=LARGEST).contains(&down) {
        return Err(bad());
    }
    let row = across.next_multiple_of(4);
    let dots = dots.get(..row * down).ok_or_else(bad)?;
    let rows = dots.chunks_exact(row).flat_map(|row| &row[..across]);
    Ok(Dots {
        size: [width, height],
        rows: rows.copied().collect(),
        flags,
        // No file of palettes has a number 0.
        palette: palette.map_or(MAIN, |n| if n == 0 { MAIN } else { n as i32 }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_come_from_the_named_palette() {
        let mut file = b"PL98".to_vec();
        file.extend([2u32, 0, 1, 0].iter().flat_map(|n| n.to_le_bytes()));
        file.extend([255; 32]);
        for name in [7u32, 9] {
            let color = |n: u32| [n as u8, name as u8, 3, n as u8 / 2];
            file.extend((0..256).flat_map(color));
            file.extend(name.to_le_bytes().into_iter().chain([1, 0, 0, 0]));
        }
        let palettes = Palettes::read(&file).unwrap();
        assert!(Palettes::read(&file[..file.len() - 1]).is_err());
        // Rows are filled up to four bytes.
        let make = |palette: u32, flags: u32| {
            let part = |tag: &[u8], body: &[u8]| {
                let size = (body.len() as u32).to_le_bytes();
                [tag, &size, body].concat()
            };
            let head: Vec<_> = [3u32, 3, 2, 8, flags].map(u32::to_le_bytes).concat();
            let rows = part(b"data", &[10, 20, 30, 0, 40, 50, 60, 0]);
            let palette = part(b"PiDX", &palette.to_le_bytes());
            part(b"PBMP", &[part(b"head", &head), rows, palette].concat())
        };
        let (found, kind) = picture(&make(9, 9), &palettes).unwrap();
        assert_eq!((found.width, found.height, kind), (3, 2, Kind::Cut));
        assert_eq!(found.pixels[4..12], [20, 9, 3, 10, 30, 9, 3, 15]);
        let (found, kind) = picture(&make(7, 8), &palettes).unwrap();
        assert_eq!(
            (&found.pixels[12..16], kind),
            (&[40, 7, 3, 255][..], Kind::Solid)
        );
        assert!(picture(&make(8, 8), &palettes).is_err());
        let whole = make(7, 8);
        for end in 0..whole.len() - 12 {
            assert!(picture(&whole[..end], &palettes).is_err(), "{end}");
        }
    }
}
