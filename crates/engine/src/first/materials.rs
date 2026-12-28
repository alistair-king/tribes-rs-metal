//! Lists of materials (`.dml`), for the ground, the sky, buildings and shapes.
use super::stored;
use crate::{invalid, model::Material};
use std::io;

const KIND: u32 = 15;
const COLOR: u32 = 2;
const PICTURE: u32 = 3;
/// Light has no effect on it.
const UNSHADED: u32 = 0x100;

/// The list, and what follows it.
pub(crate) fn read(bytes: &[u8]) -> io::Result<(Vec<Material>, &[u8])> {
    let bad = || invalid("bad list of materials");
    let (version, body, rest) = stored(bytes, "TS::MaterialList")?;
    // Later versions add how things bounce and slide.
    let record = match version {
        2 => 48,
        3 => 60,
        4 => 64,
        _ => return Err(bad()),
    };
    let number = |bytes: &[u8], at: usize| {
        let bytes = bytes.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    // All lists of the game have one level of detail.
    let count = number(body, 0)
        .filter(|details| *details == 1)
        .and_then(|_| number(body, 4))
        .ok_or_else(bad)? as usize;
    let size = count.checked_mul(record).ok_or_else(bad)?;
    let records = body[8..].get(..size).ok_or_else(bad)?;
    let material = |record: &[u8]| {
        let kind = number(record, 0).unwrap_or_default();
        let name = record[16..48].split(|byte| *byte == 0).next();
        let name = String::from_utf8_lossy(name.unwrap_or_default());
        Material {
            name: match kind & KIND {
                PICTURE => name.to_ascii_lowercase(),
                _ => String::new(),
            },
            flags: if kind & UNSHADED != 0 {
                Material::GLOWS
            } else {
                0
            },
            color: (kind & KIND == COLOR).then(|| [record[12], record[13], record[14]]),
        }
    };
    let list = records.chunks_exact(record).map(material).collect();
    Ok((list, rest))
}
