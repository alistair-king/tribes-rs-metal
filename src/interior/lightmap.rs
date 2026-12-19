// DIF 44, first detail. PNGs are embedded without length prefixes.
use super::{at, floats, invalid, short, Point, Reader};
use std::io;

const EDGE: usize = 256;
const BYTES: usize = EDGE * EDGE * 4;

extern "C" {
    fn decode_rgba(
        bytes: *const u8,
        size: usize,
        pixels: *mut u8,
        width: usize,
        height: usize,
        stride: usize,
    ) -> i32;
}

#[derive(Default)]
pub(super) struct Maps<'a> {
    alarm: &'a [[u8; 1]],
    indices: &'a [[u8; 1]],
    images: Vec<Image<'a>>,
}

struct Image<'a> {
    png: &'a [u8],
    size: [usize; 2],
    layer: Option<usize>,
}

impl<'a> Image<'a> {
    fn read(r: &mut Reader<'a>) -> io::Result<Self> {
        let start = r.0;
        if r.take(8)? != b"\x89PNG\r\n\x1a\n" {
            return Err(invalid("missing DIF lightmap PNG"));
        }
        let be = |b: &[u8]| u32::from_be_bytes(b[..4].try_into().unwrap()) as usize;
        let mut size = None;
        loop {
            let len = be(r.take(4)?);
            if len > 1024 * 1024 {
                return Err(invalid("oversized DIF PNG chunk"));
            }
            let chunk = r.take(4 + len)?;
            if crate::checksum(chunk) as usize != be(r.take(4)?) {
                return Err(invalid("DIF PNG checksum mismatch"));
            }
            match &chunk[..4] {
                b"IHDR" if size.is_none() && len == 13 => {
                    let dims = [be(&chunk[4..]), be(&chunk[8..])];
                    if dims.iter().any(|&d| d == 0 || d > EDGE) || chunk[12..14] != [8, 2] {
                        return Err(invalid("unsupported DIF lightmap format"));
                    }
                    size = Some(dims);
                }
                b"IEND" if len == 0 => break,
                b"IHDR" | b"IEND" => return Err(invalid("invalid DIF PNG chunk")),
                _ if size.is_none() => return Err(invalid("missing DIF PNG header")),
                _ => {}
            }
        }
        Ok(Self {
            png: &start[..start.len() - r.0.len()],
            size: size.ok_or_else(|| invalid("empty DIF PNG"))?,
            layer: None,
        })
    }

    fn decode(&mut self, pixels: &mut Vec<u8>) -> io::Result<()> {
        if self.layer.is_some() {
            return Ok(());
        }
        let offset = pixels.len();
        if offset >= 128 * BYTES {
            return Err(invalid("DIF lightmap budget exceeded"));
        }
        pixels.resize(offset + BYTES, 0);
        // Native resolution in a padded layer prevents filtering across charts.
        let ok = unsafe {
            decode_rgba(
                self.png.as_ptr(),
                self.png.len(),
                pixels[offset..].as_mut_ptr(),
                self.size[0],
                self.size[1],
                EDGE * 4,
            )
        };
        if ok != 1 {
            return Err(invalid("DIF lightmap decode failed"));
        }
        self.layer = Some(offset / BYTES);
        Ok(())
    }
}

impl<'a> Maps<'a> {
    pub fn read(r: &mut Reader<'a>, count: usize) -> io::Result<Self> {
        let indices = r.records::<1>()?;
        let alarm = r.records::<1>()?;
        if indices.len() != count || alarm.len() != count {
            return Err(invalid("DIF lightmap count mismatch"));
        }
        r.records::<8>()?; // null surfaces
        let n = r.count()?;
        if n > 256 {
            return Err(invalid("excessive DIF lightmaps"));
        }
        let mut images = Vec::with_capacity(n);
        for _ in 0..n {
            images.push(Image::read(r)?);
            r.take(1)?; // per-image flag
        }
        Ok(Self {
            alarm,
            indices,
            images,
        })
    }
    pub fn decode(&mut self, pixels: &mut Vec<u8>, powered: bool) -> io::Result<()> {
        for &[id] in self
            .indices
            .iter()
            .chain(self.alarm.iter().filter(|&&[id]| powered && id != 255))
        {
            self.images
                .get_mut(id as usize)
                .ok_or_else(|| invalid("bad DIF lightmap index"))?
                .decode(pixels)?;
        }
        Ok(())
    }
    pub fn chart(&self, face: &[u8; 38], index: usize, sources: u8) -> io::Result<Chart> {
        let image = at(&self.images, at(self.indices, index)?[0] as usize)?;
        let layer = image
            .layer
            .ok_or_else(|| invalid("missing DIF lightmap layer"))?;
        let mut chart = Chart::read(face, image.size, layer)?;
        let [alarm] = *at(self.alarm, index)?;
        if sources != 0 && alarm != 255 {
            let alt = at(&self.images, alarm as usize)?;
            if alt.size != image.size {
                return Err(invalid("inconsistent DIF alarm dimensions"));
            }
            let alt_layer = alt
                .layer
                .ok_or_else(|| invalid("missing DIF alarm layer"))?;
            // Three bytes fit exactly in the magnitude of an f32. The sign
            // still distinguishes sunlight. Both texture IDs are one-based.
            let bits = (layer + 1) | ((alt_layer + 1) << 8) | ((sources as usize) << 16);
            chart.signed_layer = (bits as f32).copysign(chart.signed_layer);
        }
        Ok(chart)
    }
}

pub(super) struct Chart {
    axes: [usize; 2],
    scale: [f32; 2],
    shift: [f32; 2],
    bounds: [u8; 4],
    pub signed_layer: f32,
}

impl Chart {
    fn read(face: &[u8; 38], size: [usize; 2], layer: usize) -> io::Result<Self> {
        let code = short(&face[18..]);
        let axes = *at(
            &[[0, 1], [0, 2], [1, 0], [1, 2], [2, 0], [2, 1]],
            code >> 13,
        )?;
        let exponents = [(code >> 6) & 63, code & 63];
        let scale = std::array::from_fn(|i| size[i] as f32 * 2f32.powi(-(exponents[i] as i32)));
        let offsets: [f32; 2] = floats(&face[20..])?;
        let shift = std::array::from_fn(|i| offsets[i] * size[i] as f32);
        let bounds: [u8; 4] = face[34..].try_into().unwrap();
        for i in 0..2 {
            if bounds[i] as usize + bounds[i + 2] as usize > size[i] {
                return Err(invalid("bad DIF lightmap rectangle"));
            }
        }
        // Zero is reserved for DTS geometry. Negative layers receive sunlight too.
        let sign = if face[13] & 16 != 0 { -1. } else { 1. };
        Ok(Self {
            axes,
            scale,
            shift,
            bounds,
            signed_layer: sign * (layer + 1) as f32,
        })
    }

    pub fn project(&self, p: Point) -> io::Result<[f32; 2]> {
        let mut uv = [0.; 2];
        for (i, out) in uv.iter_mut().enumerate() {
            let texel = p[self.axes[i]] * self.scale[i] + self.shift[i];
            let lo = self.bounds[i] as f32;
            if !(lo + 0.499..=lo + self.bounds[i + 2] as f32 - 0.499).contains(&texel) {
                return Err(invalid("DIF vertex outside lightmap rectangle"));
            }
            *out = texel / EDGE as f32;
        }
        Ok(uv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_image_stops_at_checked_end_chunk() {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        for chunk in [
            b"IHDR\0\0\0\x40\0\0\0\x20\x08\x02\0\0\0".as_slice(),
            b"IEND",
        ] {
            bytes.extend(((chunk.len() - 4) as u32).to_be_bytes());
            bytes.extend(chunk);
            bytes.extend(crate::checksum(chunk).to_be_bytes());
        }
        for end in 0..bytes.len() {
            assert!(Image::read(&mut Reader(&bytes[..end])).is_err());
        }
        bytes.push(7);
        let mut r = Reader(&bytes);
        assert_eq!(Image::read(&mut r).unwrap().size, [64, 32]);
        assert_eq!(r.0, &[7]);
        bytes[19] ^= 1;
        assert!(Image::read(&mut Reader(&bytes)).is_err());
    }

    #[test]
    fn local_zx_chart_preserves_texel_centers_in_padded_layer() {
        let mut face = [0; 38];
        face[13] = 16;
        face[18..20].copy_from_slice(&((4u16 << 13) | (5 << 6) | 6).to_le_bytes());
        face[20..24].copy_from_slice(&0.25f32.to_le_bytes());
        face[24..28].copy_from_slice(&0.5f32.to_le_bytes());
        face[34..].copy_from_slice(&[16, 16, 4, 4]);
        let chart = Chart::read(&face, [64, 32], 2).unwrap();
        assert_eq!(chart.signed_layer, -3.);
        assert_eq!(
            chart.project([7., 100., 0.25]).unwrap(),
            [16.5 / 256., 19.5 / 256.]
        );
        assert!(chart.project([8., 100., 0.25]).is_err());
        face[35] = 29;
        assert!(Chart::read(&face, [64, 32], 2).is_err());
    }
}
