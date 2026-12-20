use super::{invalid, Inventory};
use std::io::{self, Cursor, Read};

extern "C" {
    fn decode_tile(bytes: *const u8, size: usize, rgba: *mut u8, edge: usize) -> i32;
}

pub struct Materials {
    pub names: Vec<String>,
    pub weights: Vec<[u8; 8]>,
    pub detail: String,
}

impl Materials {
    pub(super) fn parse(data: &[u8], detail: &str) -> io::Result<Self> {
        let mut reader = Cursor::new(data);
        reader.set_position(196609);
        let mut names = Vec::new();
        for _ in 0..8 {
            let mut len = [0];
            reader.read_exact(&mut len)?;
            let mut name = vec![0; len[0] as usize];
            reader.read_exact(&mut name)?;
            if !name.is_empty() {
                let name = String::from_utf8(name).map_err(|_| invalid("invalid material name"))?;
                names.push(name.strip_prefix("terrain.").unwrap_or(&name).to_owned());
            }
        }
        if !(1..=8).contains(&names.len()) {
            return Err(invalid("expected one to eight terrain layers"));
        }
        let mut weights = vec![[0; 8]; 65536];
        let mut plane = vec![0; 65536];
        for layer in 0..names.len() {
            reader.read_exact(&mut plane)?;
            for (pixel, &weight) in weights.iter_mut().zip(&plane) {
                pixel[layer] = weight;
            }
        }
        Ok(Self {
            names,
            weights,
            detail: detail.to_owned(),
        })
    }
}

impl Inventory {
    // One to eight RGBA8 terrain layers followed by one detail layer.
    pub fn tiles(&self, materials: &Materials) -> io::Result<Vec<u8>> {
        const TILE: usize = 256 * 256 * 4;
        let layers = materials.names.len();
        if !(1..=8).contains(&layers) {
            return Err(invalid("invalid terrain layer count"));
        }
        let mut pixels = vec![0; (layers + 1) * TILE];
        let paths = materials
            .names
            .iter()
            .map(|name| format!("textures/terrain/{name}.png"))
            .chain(std::iter::once(format!(
                "textures/{}.png",
                materials.detail
            )));
        for (path, tile) in paths.zip(pixels.as_chunks_mut::<TILE>().0) {
            self.decode_texture(&path, tile)?;
        }
        Ok(pixels)
    }
    pub(super) fn decode_texture(&self, path: &str, tile: &mut [u8]) -> io::Result<()> {
        let edge = match tile.len() {
            262144 => 256,
            1048576 => 512,
            _ => return Err(invalid("unexpected tile size")),
        };
        let data = self
            .resources
            .get(&path.to_ascii_lowercase())
            .ok_or_else(|| invalid(&format!("missing {path}")))?;
        let png = data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
            && data.len() >= 24
            && data[16..24]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|n| (1..=1024).contains(&u32::from_be_bytes(*n)));
        if !png && !sky_bitmap(data) {
            return Err(invalid(&format!("unsupported texture: {path}")));
        }
        // Synchronous ImageIO decode into exactly one size-checked RGBA tile.
        if unsafe { decode_tile(data.as_ptr(), data.len(), tile.as_mut_ptr(), edge) } != 1 {
            return Err(invalid(&format!("failed to decode {path}")));
        }
        Ok(())
    }
}

// Stock TR2 sky faces use uncompressed 512-square 24-bit Windows bitmaps.
fn sky_bitmap(data: &[u8]) -> bool {
    data.len() == 54 + 512 * 512 * 3
        && data.starts_with(b"BM")
        && data[10..34]
            == [
                54, 0, 0, 0, 40, 0, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 1, 0, 24, 0, 0, 0, 0, 0,
            ]
}
