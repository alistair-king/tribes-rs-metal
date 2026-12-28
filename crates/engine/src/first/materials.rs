//! Lists of materials (`.dml`), for the ground, the sky, buildings and shapes.
use super::stored;
use crate::{invalid, model::Material};
use std::io;

const KIND: u32 = 15;
const COLOR: u32 = 2;
const PICTURE: u32 = 3;
/// Light has no effect on it.
const UNSHADED: u32 = 0x100;

/// What each material is made of, by the numbers that armors use for the
/// sounds of steps. Old lists don't say it.
pub(super) fn kinds(bytes: &[u8]) -> io::Result<Vec<usize>> {
    let (record, records, _) = records(bytes)?;
    let kind = |record: &[u8]| match record.get(48..52) {
        Some(kind) => u32::from_le_bytes(kind.try_into().unwrap()) as usize,
        None => 0,
    };
    Ok(records.chunks_exact(record).map(kind).collect())
}
/// The list, and what follows it.
pub(crate) fn read(bytes: &[u8]) -> io::Result<(Vec<Material>, &[u8])> {
    let (record, records, rest) = records(bytes)?;
    let material = |record: &[u8]| {
        let kind = u32::from_le_bytes(record[..4].try_into().unwrap());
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
/// The size of each record, all of them, and what follows.
fn records(bytes: &[u8]) -> io::Result<(usize, &[u8], &[u8])> {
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
    Ok((record, records, rest))
}
