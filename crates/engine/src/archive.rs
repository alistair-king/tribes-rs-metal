//! Compressed streams and `.vl2` archives, which are ZIP files.
use crate::{disk::File, invalid};
use crc32fast::Hasher;
use flate2::{write::DeflateEncoder, Compression, Decompress, FlushDecompress, Status};
use std::io::{self, Write};

/// No file of the game comes near this size.
pub(crate) const ENTRY_LIMIT: usize = 32 * 1024 * 1024;

/// Room for the start of what comes out of a stream.
const FIRST_ROOM: usize = 65536;

pub fn checksum(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

/// What the original calls the CRC of a file. It leaves out the last step of
/// the usual one.
pub fn sum(bytes: &[u8]) -> u32 {
    !checksum(bytes)
}
/// Go on from a sum over a file of this size.
pub fn join_sums(before: u32, next: u32, size: u32) -> u32 {
    let mut sum = Hasher::new_with_initial(!before);
    sum.combine(&Hasher::new_with_initial_len(!next, size.into()));
    !sum.finalize()
}

/// Unpack one DEFLATE stream. The result includes how many bytes it took.
pub fn inflate(input: &[u8], limit: usize) -> io::Result<(Vec<u8>, usize)> {
    let (bytes, used, _) = unpack(input, limit, false)?;
    Ok((bytes, used))
}
/// The same for a stream that may have been cut off. Says if it was.
pub fn inflate_cut(input: &[u8], limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let (bytes, _, whole) = unpack(input, limit, true)?;
    Ok((bytes, !whole))
}
fn unpack(input: &[u8], limit: usize, cut: bool) -> io::Result<(Vec<u8>, usize, bool)> {
    let bad = || invalid("invalid, truncated or oversized DEFLATE stream");
    let mut stream = Decompress::new(false);
    let mut output = Vec::with_capacity(FIRST_ROOM.min(limit.saturating_add(1)));
    loop {
        let rest = &input[stream.total_in() as usize..];
        let status = stream.decompress_vec(rest, &mut output, FlushDecompress::None);
        if output.len() > limit {
            return Err(bad());
        }
        match status.map_err(|_| bad())? {
            Status::StreamEnd => return Ok((output, stream.total_in() as usize, true)),
            _ if output.len() == output.capacity() => output.reserve(output.len().max(1)),
            Status::BufError if cut => return Ok((output, stream.total_in() as usize, false)),
            Status::BufError => return Err(bad()),
            Status::Ok => {}
        }
    }
}

/// Pack everything into one DEFLATE stream.
pub fn deflate(input: &[u8]) -> io::Result<Vec<u8>> {
    let mut packed = DeflateEncoder::new(Vec::new(), Compression::default());
    packed.write_all(input)?;
    packed.finish()
}

// End record plus the longest possible comment.
const TAIL: usize = 22 + 65535;

// Single-disk ZIP32, stored or deflated. All offsets are widened to usize
// before arithmetic.
fn slice(b: &[u8], offset: usize, len: usize) -> io::Result<&[u8]> {
    b.get(offset..offset + len)
        .ok_or_else(|| invalid("truncated ZIP record"))
}
fn short(b: &[u8], i: usize) -> io::Result<usize> {
    Ok(u16::from_le_bytes(slice(b, i, 2)?.try_into().unwrap()) as usize)
}
fn long(b: &[u8], i: usize) -> io::Result<usize> {
    Ok(u32::from_le_bytes(slice(b, i, 4)?.try_into().unwrap()) as usize)
}

/// Relative, inside its own tree, and free of drive letters.
pub(crate) fn is_safe(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with(['/', '\\'])
        && !path.contains([':', '\0'])
        && path.split(['/', '\\']).all(|part| part != "..")
}

#[derive(Clone)]
pub struct Entry {
    /// Original spelling with forward slashes.
    pub name: String,
    raw: Vec<u8>,
    flags: usize,
    method: usize,
    crc: usize,
    packed: usize,
    size: usize,
    offset: usize,
}
impl Entry {
    /// `local` starts at the local header and may run past the payload.
    fn unpack(&self, local: &[u8]) -> io::Result<Vec<u8>> {
        if !local.starts_with(b"PK\x03\x04")
            || short(local, 6)? != self.flags
            || short(local, 8)? != self.method
            || slice(local, 30, short(local, 26)?)? != self.raw
        {
            return Err(invalid("ZIP local header mismatch"));
        }
        let start = 30 + self.raw.len() + short(local, 28)?;
        let payload = slice(local, start, self.packed)?;
        let bytes = match self.method {
            0 if self.packed == self.size => payload.to_vec(),
            8 => {
                let (out, n) = inflate(payload, self.size)?;
                if n != self.packed {
                    return Err(invalid("ZIP compressed length mismatch"));
                }
                out
            }
            _ => return Err(invalid("unsupported ZIP compression or size")),
        };
        if bytes.len() != self.size || checksum(&bytes) as usize != self.crc {
            return Err(invalid("ZIP entry checksum or length mismatch"));
        }
        Ok(bytes)
    }
    /// Its bytes in the archive.
    pub fn packed(&self) -> usize {
        self.packed
    }
    /// Read one file, which may have so many bytes, without loading the archive.
    pub fn read(&self, file: &File, limit: usize) -> io::Result<Vec<u8>> {
        if self.size > limit || self.packed > limit {
            return Err(invalid("entry exceeds size limit"));
        }
        let header = file.read_at(self.offset, 30)?;
        let len = 30 + short(&header, 26)? + short(&header, 28)? + self.packed;
        self.unpack(&file.read_at(self.offset, len)?)
    }
}

/// Locate the central directory in the last bytes of an archive that is
/// `total` bytes long. Returns its offset, length and entry count.
fn locate(tail: &[u8], total: usize) -> io::Result<(usize, usize, usize)> {
    let at = (tail.len().saturating_sub(TAIL)..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| {
            tail[i..].starts_with(b"PK\x05\x06")
                && short(tail, i + 20).ok() == Some(tail.len() - i - 22)
        })
        .ok_or_else(|| invalid("missing ZIP directory"))?;
    let count = short(tail, at + 10)?;
    let len = long(tail, at + 12)?;
    let start = long(tail, at + 16)?;
    if long(tail, at + 4)? != 0
        || short(tail, at + 8)? != count
        || start + len != total - tail.len() + at
    {
        return Err(invalid("invalid ZIP directory bounds"));
    }
    Ok((start, len, count))
}
fn parse(mut dir: &[u8], count: usize) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for _ in 0..count {
        if !dir.starts_with(b"PK\x01\x02") || short(dir, 8)? & 1 != 0 || short(dir, 34)? != 0 {
            return Err(invalid("unsupported ZIP entry"));
        }
        let raw = slice(dir, 46, short(dir, 28)?)?;
        let name = String::from_utf8_lossy(raw).replace('\\', "/");
        if !is_safe(&name) {
            return Err(invalid("unsafe resource path"));
        }
        entries.push(Entry {
            name,
            raw: raw.to_vec(),
            flags: short(dir, 8)?,
            method: short(dir, 10)?,
            crc: long(dir, 16)?,
            packed: long(dir, 20)?,
            size: long(dir, 24)?,
            offset: long(dir, 42)?,
        });
        let next = 46 + raw.len() + short(dir, 30)? + short(dir, 32)?;
        dir = dir
            .get(next..)
            .ok_or_else(|| invalid("bad ZIP record length"))?;
    }
    if !dir.is_empty() {
        return Err(invalid("ZIP entry count mismatch"));
    }
    Ok(entries)
}

/// List an archive on disk, reading only its directory.
pub fn directory(file: &File) -> io::Result<Vec<Entry>> {
    let total = file.size()? as usize;
    let tail = total.min(TAIL);
    let (start, len, count) = locate(&file.read_at(total - tail, tail)?, total)?;
    parse(&file.read_at(start, len)?, count)
}

/// Build an uncompressed archive from names and contents.
pub fn store(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, body) in files {
        let size = (body.len() as u32).to_le_bytes();
        let mut header = [0; 26];
        header[0] = 20;
        // The first day that there is, 1 January 1980.
        header[8] = 0x21;
        header[10..14].copy_from_slice(&checksum(body).to_le_bytes());
        header[14..18].copy_from_slice(&size);
        header[18..22].copy_from_slice(&size);
        header[22..24].copy_from_slice(&(name.len() as u16).to_le_bytes());
        dir.extend(b"PK\x01\x02\0\0");
        dir.extend(header);
        dir.extend([0; 10]);
        dir.extend((out.len() as u32).to_le_bytes());
        dir.extend(name.as_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(header);
        out.extend(name.as_bytes());
        out.extend(*body);
    }
    let start = out.len() as u32;
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    let count = (files.len() as u16).to_le_bytes();
    out.extend([count, count].concat());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(name: &[u8]) -> Vec<u8> {
        store(&[(std::str::from_utf8(name).unwrap(), b"abc")])
    }

    fn list(zip: &[u8]) -> io::Result<Vec<Entry>> {
        let (start, len, count) = locate(zip, zip.len())?;
        parse(&zip[start..start + len], count)
    }

    #[test]
    fn validates_directory_and_payload() {
        let mut zip = stored(b"Test.mis");
        let entries = list(&zip).unwrap();
        let [entry] = &entries[..] else { panic!() };
        assert_eq!(entry.name, "Test.mis");
        assert_eq!(entry.unpack(&zip).unwrap(), b"abc");
        for n in 0..zip.len() {
            assert!(list(&zip[..n]).is_err());
        }
        zip[38] ^= 1;
        assert!(entry.unpack(&zip).is_err());
    }

    #[test]
    fn rejects_unsafe_paths() {
        for name in ["../map", "maps\\..\\map", "/map", "C:/map"] {
            assert!(list(&stored(name.as_bytes())).is_err());
        }
    }
}
