//! Pictures of the game: PNG, JPEG and BMP. Alpha doesn't always say how
//! opaque a pixel is, so colour stays as the file has it, whatever its alpha.
use super::draw::Picture;
use crate::invalid;
use png::{ColorType, Transformations};
use std::io::{self, Cursor};
use zune_jpeg::{
    zune_core::{colorspace::ColorSpace, options::DecoderOptions},
    JpegDecoder,
};

/// Larger than any picture of the game, in each direction.
const MOST: usize = 4096;

pub fn read(bytes: &[u8]) -> io::Result<Picture> {
    let picture = match bytes {
        [0x89, b'P', b'N', b'G', ..] => png(bytes)?,
        [0xff, 0xd8, ..] => jpeg(bytes)?,
        [b'B', b'M', ..] => bmp(bytes).ok_or_else(|| invalid("not a usable BMP"))?,
        _ => return Err(invalid("not a usable picture")),
    };
    Ok(picture)
}
fn checked(width: usize, height: usize) -> io::Result<[usize; 2]> {
    let fits = [width, height].iter().all(|n| (1..=MOST).contains(n));
    let size = fits.then_some([width, height]);
    size.ok_or_else(|| invalid("a picture of an unusual size"))
}
fn picture([width, height]: [usize; 2], pixels: Vec<u8>) -> Picture {
    Picture {
        width: width as u32,
        height: height as u32,
        pixels,
    }
}
fn png(bytes: &[u8]) -> io::Result<Picture> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(Transformations::normalize_to_color8() | Transformations::ALPHA);
    let mut reader = decoder.read_info()?;
    let info = reader.info();
    let size = checked(info.width as usize, info.height as usize)?;
    let mut pixels = vec![0; size[0] * size[1] * 4];
    let frame = reader.next_frame(&mut pixels)?;
    if frame.color_type == ColorType::GrayscaleAlpha {
        let grey = pixels[..size[0] * size[1] * 2].as_chunks().0;
        pixels = grey.iter().flat_map(|&[n, a]| [n, n, n, a]).collect();
    }
    Ok(picture(size, pixels))
}
fn jpeg(bytes: &[u8]) -> io::Result<Picture> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(Cursor::new(bytes), options);
    let broken = |e: zune_jpeg::errors::DecodeErrors| invalid(&e.to_string());
    decoder.decode_headers().map_err(broken)?;
    let (width, height) = decoder.dimensions().unwrap_or_default();
    let size = checked(width, height)?;
    Ok(picture(size, decoder.decode().map_err(broken)?))
}
/// The game only has the plainest kind: 24 bits, not packed, bottom row first.
fn bmp(bytes: &[u8]) -> Option<Picture> {
    let number = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let [start, width, height, bits, packing] = [10, 18, 22, 28, 30].map(number);
    if bits? >> 16 != 0 || bits? & 0xffff != 24 || packing? != 0 {
        return None;
    }
    let size = checked(width? as usize, height? as usize).ok()?;
    let row = (size[0] * 3).next_multiple_of(4);
    let rows = bytes.get(start? as usize..)?.get(..row * size[1])?;
    let dots = rows.chunks_exact(row).rev();
    let dots = dots.flat_map(|row| row[..size[0] * 3].as_chunks().0);
    Some(picture(
        size,
        dots.flat_map(|&[b, g, r]| [r, g, b, 255]).collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{install, vfs::Vfs};
    use std::path::Path;

    /// On 27 December 2026 these were compared with what macOS reads. Colour
    /// was the same in all but eight PNG files, which are grey and which macOS
    /// made lighter. JPEG files differed by 0.6 of 255 on average.
    #[test]
    #[ignore = "requires the local installer"]
    fn all_pictures_of_the_game_are_readable() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let game = install::game_data(Path::new(crate::INSTALLER), &root.join("cache")).unwrap();
        let mut files = Vfs::open(&game, &std::env::temp_dir().join("no-such-player")).unwrap();
        for (pattern, least) in [("*.png", 2700), ("*.jpg", 80), ("*.bmp", 15)] {
            let mut count = 0;
            let mut next = files.find_first(pattern);
            while let Some(name) = next {
                next = files.find_next();
                let picture = read(&files.read(&name).unwrap());
                let picture = picture.unwrap_or_else(|e| panic!("{name}: {e}"));
                let size = picture.width as usize * picture.height as usize * 4;
                assert_eq!(picture.pixels.len(), size, "{name}");
                count += 1;
            }
            assert!(count >= least, "{count} {pattern}");
        }
        // Red cloth, although alpha is 0 everywhere.
        let flag = read(&files.read("textures/skins/base.hflag.png").unwrap()).unwrap();
        let dots = flag.pixels.as_chunks::<4>().0;
        let red: usize = dots.iter().map(|dot| usize::from(dot[0])).sum();
        assert!(red / dots.len() > 100 && dots.iter().all(|dot| dot[3] == 0));
    }
    #[test]
    fn rows_of_a_bmp_come_from_below() {
        let mut bytes = b"BM".to_vec();
        for n in [0u32, 0, 54, 40, 1, 2, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
            bytes.extend(n.to_le_bytes());
        }
        bytes.extend([1, 2, 3, 0, 4, 5, 6, 0]);
        let picture = read(&bytes).unwrap();
        assert_eq!((picture.width, picture.height), (1, 2));
        assert_eq!(picture.pixels, [6, 5, 4, 255, 3, 2, 1, 255]);
        for end in 0..bytes.len() {
            assert!(read(&bytes[..end]).is_err());
        }
        bytes[18..22].fill(255);
        assert!(read(&bytes).is_err(), "far too wide");
    }
}
