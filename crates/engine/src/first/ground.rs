//! The ground of a mission: heights, one picture for each square, and light.
use super::lzh;
use crate::invalid;
use std::io;

/// Most blocks have 256 squares along each side. Some missions of the last patch
/// have fewer.
const EDGES: [usize; 3] = [64, 128, 256];

/// What covers one square.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Square {
    /// Number in the list of materials.
    pub material: u8,
    flags: u8,
}
impl Square {
    const TURNED: u8 = 1;
    const FLIPPED_X: u8 = 2;
    const FLIPPED_Y: u8 = 4;
    /// Three bits that count how large a hole is.
    const HOLE: u8 = 7 << 3;

    pub fn is_hole(self) -> bool {
        self.flags & Self::HOLE != 0
    }
    /// The place in the picture for a place in the square. Found by matching
    /// the edges of neighbours: with this rule they are the same everywhere.
    pub fn uv(self, [x, y]: [f32; 2]) -> [f32; 2] {
        let has = |flag| self.flags & flag != 0;
        let turned = has(Self::TURNED);
        let [u, v] = if turned { [y, x] } else { [x, y] };
        [
            if has(Self::FLIPPED_X) != turned {
                1. - u
            } else {
                u
            },
            if has(Self::FLIPPED_Y) { v } else { 1. - v },
        ]
    }
}
/// Rows go from south to north, and each from west to east. The game repeats
/// this block in both directions.
pub struct Ground {
    /// Squares along each side.
    pub edge: usize,
    /// The file with the pictures.
    pub materials: String,
    /// Metres along a square.
    pub square: f32,
    pub heights: Vec<f32>,
    pub squares: Vec<Square>,
    /// Red, green and blue at each corner.
    pub light: Vec<[u8; 3]>,
}

impl Ground {
    /// Corners along each side.
    pub fn corners(&self) -> usize {
        self.edge + 1
    }
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let parts = self.0.split_at_checked(n);
        let (a, b) = parts.ok_or_else(|| invalid("the ground ends too early"))?;
        self.0 = b;
        Ok(a)
    }
    fn int(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn expect(&mut self, what: &str, value: u32) -> io::Result<()> {
        let found = self.int()?;
        let same = (found == value).then_some(());
        same.ok_or_else(|| invalid(&format!("{what} of the ground is {found}, not {value}")))
    }
    /// A packed part with its size when unpacked.
    fn packed(&mut self, what: &str, size: usize) -> io::Result<Vec<u8>> {
        self.expect(what, size as u32)?;
        let (bytes, used) = lzh::unpack(self.0, size)?;
        // The packing program always wrote one byte more.
        self.take(used + 1)?;
        Ok(bytes)
    }
}
/// The list says which block is where, how large it is and what covers it. All
/// of the game's lists repeat a single block.
pub fn read(list: &[u8], block: &[u8]) -> io::Result<Ground> {
    let mut r = Reader(list);
    if r.take(4)? != b"GFIL" {
        return Err(invalid("not a list of ground"));
    }
    r.int()?; // bytes that follow
    r.expect("the version of the list", 1)?;
    let n = r.int()? as usize;
    let materials = String::from_utf8_lossy(r.take(n)?).to_ascii_lowercase();
    r.int()?;
    let details = r.int()?;
    let scale = r.int()?;
    let edge = 1usize.checked_shl(details.wrapping_sub(1)).unwrap_or(0);
    if !EDGES.contains(&edge) || scale > 8 {
        return Err(invalid("ground of an unusual size"));
    }
    let corners = edge + 1;
    let mut r = Reader(block);
    if r.take(4)? != b"GBLK" {
        return Err(invalid("not a block of ground"));
    }
    r.int()?;
    r.expect("the version", 5)?;
    r.take(20)?; // a name and the number of details
    r.expect("the scale of light", 0)?;
    r.take(8)?; // the lowest and the highest place
    for _ in 0..2 {
        r.expect("the size", edge as u32)?;
    }
    let heights = r.packed("the size of heights", corners * corners * 4)?;
    let squares = r.packed("the size of materials", edge * edge * 2)?;
    for _ in 0..11 {
        // Marks for the editor.
        let size = r.take(2)?;
        r.take(u16::from_le_bytes([size[0], size[1]]).into())?;
    }
    let light = r.packed("the size of light", corners * corners * 2)?;
    let heights: Vec<_> = heights
        .as_chunks()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect();
    if !heights.iter().all(|height| height.is_finite()) {
        return Err(invalid("the ground has a bad height"));
    }
    let square = |&[flags, material]: &[u8; 2]| Square { material, flags };
    Ok(Ground {
        edge,
        materials,
        square: (1 << scale) as f32,
        heights,
        squares: squares.as_chunks().0.iter().map(square).collect(),
        light: light
            .as_chunks()
            .0
            .iter()
            .copied()
            .map(light_color)
            .collect(),
    })
}
/// Four bits for each of blue, green and red, and for how bright they are
/// together. Missions with a coloured sun show which is which.
pub(crate) fn light_color(bytes: [u8; 2]) -> [u8; 3] {
    let n = u16::from_le_bytes(bytes);
    [8, 4, 0].map(|shift| (n >> shift & 15) as u8 * 17)
}
