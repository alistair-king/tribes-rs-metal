//! Hunters and CTF cloth uses alpha for material data. ImageIO can discard even the
//! straight RGB of the base image because every alpha byte is zero.
use super::*;

// The shipped skins are non-interlaced RGBA8 with unfiltered scanlines.
pub(super) fn cloth(png: &[u8]) -> io::Result<Vec<u8>> {
    let bad = || invalid("invalid flag cloth PNG");
    let word = |p: &[u8]| u32::from_be_bytes(p[..4].try_into().unwrap()) as usize;
    let mut chunks = png.strip_prefix(b"\x89PNG\r\n\x1a\n").ok_or_else(bad)?;
    let mut data = Vec::new();
    let mut size = None;
    loop {
        if chunks.len() < 12 || word(chunks) > chunks.len() - 12 {
            return Err(bad());
        }
        let end = 8 + word(chunks);
        if crate::archive::checksum(&chunks[4..end]) as usize != word(&chunks[end..]) {
            return Err(bad());
        }
        let body = &chunks[8..end];
        match &chunks[4..8] {
            b"IHDR" if body.len() == 13 && body[8..] == [8, 6, 0, 0, 0] => {
                size = Some((word(body), word(&body[4..])))
            }
            b"IDAT" => data.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        chunks = &chunks[end + 4..];
    }
    let (w, h) = size.ok_or_else(bad)?;
    if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) || data.len() < 6 {
        return Err(bad());
    }
    let stride = w * 4 + 1;
    let (raw, n) = crate::archive::inflate(&data[2..], stride * h)?;
    if n + 6 != data.len()
        || raw.len() != stride * h
        || raw.chunks_exact(stride).any(|row| row[0] != 0)
    {
        return Err(bad());
    }
    let mut tile = Vec::with_capacity(256 * 256 * 4);
    for y in 0..256 {
        let row = (2 * y + 1) * h / 512 * stride + 1;
        for x in 0..256 {
            let i = row + (2 * x + 1) * w / 512 * 4;
            tile.extend_from_slice(&raw[i..i + 3]);
            tile.push(255);
        }
    }
    Ok(tile)
}

impl Inventory {
    pub(crate) fn bind_flag_skins(
        &self,
        mesh: &mut Mesh,
        start: usize,
        skins: &[String],
    ) -> io::Result<()> {
        let base = mesh
            .names
            .iter()
            .position(|s| s == "skins/base.hflag")
            .ok_or_else(|| invalid("missing Hunters cloth"))?;
        if base + 1 != mesh.names.len() || mesh.names.len() + skins.len() > 256 {
            return Err(invalid("Hunters cloth layer range"));
        }
        let tile = cloth(self.asset("textures/skins/base.hflag.png")?)?;
        mesh.tiles[base * tile.len()..].copy_from_slice(&tile);
        for skin in skins {
            let name = format!("skins/{skin}.hflag");
            mesh.tiles
                .extend(cloth(self.asset(&format!("textures/{name}.png"))?)?);
            mesh.names.push(name);
        }
        for v in &mut mesh.vertices[start..] {
            if v[3] == base as f32 {
                v[3] += 7. / 8.;
            }
        }
        Ok(())
    }
}
