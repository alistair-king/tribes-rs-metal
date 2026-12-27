//! PNG pictures with alpha. The game keeps other things than opacity there,
//! such as how much a surface shines. macOS makes every pixel black that has
//! an alpha of 0, so those files are read here.
use super::draw::Picture;
use crate::archive::inflate;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// Eight bits for each of four colours, in the usual order of rows.
const KIND: &[u8] = &[8, 6, 0, 0, 0];
const MOST: usize = 4096;
/// Bytes of a pixel.
const PIXEL: usize = 4;
/// What zlib puts before the packed bytes.
const HEAD: usize = 2;

/// Nothing for any other kind of picture.
pub fn read(bytes: &[u8]) -> Option<Picture> {
    let mut rest = bytes.strip_prefix(SIGNATURE)?;
    let number = |at: &[u8]| Some(u32::from_be_bytes(at.get(..4)?.try_into().ok()?) as usize);
    let (mut size, mut packed) = (None, Vec::new());
    while let (Some(len), Some(name)) = (number(rest), rest.get(4..8)) {
        let content = rest.get(8..)?.get(..len)?;
        match name {
            b"IHDR" if content.get(8..)? == KIND => {
                size = Some([number(content)?, number(&content[4..])?]);
            }
            b"IHDR" => return None,
            b"IDAT" => packed.extend(content),
            b"IEND" => break,
            _ => {}
        }
        rest = rest.get(len + 12..)?;
    }
    let [width, height] = size.filter(|size| size.iter().all(|n| (1..=MOST).contains(n)))?;
    let row = width * PIXEL;
    let (rows, _) = inflate(packed.get(HEAD..)?, (row + 1) * height).ok()?;
    let mut pixels = Vec::with_capacity(row * height);
    let mut above = vec![0; row];
    for line in rows.chunks(row + 1) {
        let (filter, line) = line.split_first()?;
        let mut line = line.to_vec();
        restore(*filter, &mut line, &above)?;
        pixels.extend(&line);
        above = line;
    }
    (pixels.len() == row * height).then_some(Picture {
        width: width as u32,
        height: height as u32,
        pixels,
    })
}
/// Rows hold differences to the pixels on the left and above.
fn restore(filter: u8, line: &mut [u8], above: &[u8]) -> Option<()> {
    if line.len() != above.len() || filter > 4 {
        return None;
    }
    for i in 0..line.len() {
        let before = |row: &[u8]| i.checked_sub(PIXEL).map_or(0, |i| row[i]);
        let (left, up, corner) = (before(line), above[i], before(above));
        let guess = match filter {
            0 => 0,
            1 => left,
            2 => up,
            3 => left.midpoint(up),
            _ => nearest(left, up, corner),
        };
        line[i] = line[i].wrapping_add(guess);
    }
    Some(())
}
/// The neighbour that is nearest to `left + up - corner`.
fn nearest(left: u8, up: u8, corner: u8) -> u8 {
    let sum = i16::from(left) + i16::from(up) - i16::from(corner);
    let far = |n: &u8| (sum - i16::from(*n)).abs();
    // The first one wins if two are as near.
    [left, up, corner].into_iter().min_by_key(far).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{install, vfs::Vfs};
    use std::path::Path;

    /// macOS reads the same, except for colour where alpha is 0.
    #[test]
    #[ignore = "requires the local installer"]
    fn pictures_are_the_same_as_in_macos() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let game = install::game_data(Path::new(crate::INSTALLER), &root.join("cache")).unwrap();
        let mut files = Vfs::open(&game, &std::env::temp_dir().join("no-such-player")).unwrap();
        let (mut count, mut hidden) = (0, 0);
        let mut next = files.find_first("*.png");
        while let Some(name) = next {
            next = files.find_next();
            let bytes = files.read(&name).unwrap();
            let Some(own) = read(&bytes) else { continue };
            let system = Picture::read_with_system(&bytes).unwrap();
            assert_eq!((own.width, own.height), (system.width, system.height));
            let pairs = own.pixels.as_chunks::<4>().0.iter();
            let mut lost = false;
            for (a, b) in pairs.zip(system.pixels.as_chunks::<4>().0) {
                // Almost transparent colour has only a few steps there.
                let alpha = i32::from(a[3]);
                assert_eq!(a[3], b[3], "{name}");
                let most = if alpha == 0 { 255 } else { 255 / alpha + 1 };
                let same = (0..3).all(|i| i32::from(a[i].abs_diff(b[i])) <= most);
                assert!(same, "{name}: {a:?} {b:?}");
                lost |= alpha == 0 && a[..3].iter().any(|n| *n > 8) && b[..3] == [0; 3];
            }
            count += 1;
            hidden += usize::from(lost);
        }
        println!("{count} pictures, {hidden} with colour that macOS leaves out");
        assert!(count > 500 && hidden > 0);
    }
    #[test]
    fn broken_pictures_are_refused() {
        assert!(read(b"").is_none());
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend([0, 0, 0, 13]);
        bytes.extend(b"IHDR");
        assert!(read(&bytes).is_none());
        bytes.extend([255, 255, 255, 255, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0, 0, 0, 0]);
        assert!(read(&bytes).is_none(), "far too wide");
    }
}
