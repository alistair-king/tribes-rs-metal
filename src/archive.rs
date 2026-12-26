//! Compressed streams and `.vl2` archives, which are ZIP files.
use crate::invalid;
use std::{ffi::c_void, io, os::unix::fs::FileExt};

/// No file of the game comes near this size.
const ENTRY_LIMIT: usize = 32 * 1024 * 1024;

extern "C" {
    fn inflate_one(
        src: *const u8,
        len: u32,
        limit: u32,
        cut: bool,
        output: *mut *mut u8,
        written: *mut u32,
        consumed: *mut u32,
    ) -> i32;
    fn deflate_one(src: *const u8, len: u32, output: *mut *mut u8, written: *mut u32) -> i32;
    fn free(ptr: *mut c_void);
    fn crc32(seed: u64, src: *const u8, len: u32) -> u64;
    fn crc32_combine(first: u64, second: u64, len: i64) -> u64;
}

pub fn checksum(bytes: &[u8]) -> u32 {
    // macOS arm64 uses 64-bit unsigned long for zlib's CRC.
    unsafe { crc32(0, bytes.as_ptr(), bytes.len().try_into().unwrap()) as u32 }
}

/// What the original calls the CRC of a file. It leaves out the last step of
/// the usual one.
pub fn sum(bytes: &[u8]) -> u32 {
    !checksum(bytes)
}
/// Go on from a sum over a file of this size.
pub fn join_sums(before: u32, next: u32, size: u32) -> u32 {
    unsafe { !crc32_combine((!before).into(), (!next).into(), size.into()) as u32 }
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
    let mut output = std::ptr::null_mut();
    let (mut written, mut consumed) = (0, 0);
    let len = u32::try_from(input.len()).map_err(|_| invalid("input too large"))?;
    let cap = u32::try_from(limit)
        .ok()
        .filter(|&n| n < u32::MAX)
        .ok_or_else(|| invalid("invalid limit"))?;
    // inflate_one allocates and initializes exactly the reported output range
    // on completion. On failure output remains null.
    unsafe {
        let status = inflate_one(
            input.as_ptr(),
            len,
            cap,
            cut,
            &mut output,
            &mut written,
            &mut consumed,
        );
        if output.is_null() {
            return Err(invalid("invalid, truncated or oversized DEFLATE stream"));
        }
        let bytes = std::slice::from_raw_parts(output, written as usize).to_vec();
        free(output.cast());
        Ok((bytes, consumed as usize, status == 1))
    }
}

/// Pack everything into one DEFLATE stream.
pub fn deflate(input: &[u8]) -> io::Result<Vec<u8>> {
    let len = u32::try_from(input.len()).map_err(|_| invalid("input too large"))?;
    let (mut output, mut written) = (std::ptr::null_mut(), 0);
    // As above: exactly the reported range, or null.
    unsafe {
        deflate_one(input.as_ptr(), len, &mut output, &mut written);
        if output.is_null() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let bytes = std::slice::from_raw_parts(output, written as usize).to_vec();
        free(output.cast());
        Ok(bytes)
    }
}

// End record plus the longest possible comment.
const TAIL: usize = 22 + 65535;

// Single-disk ZIP32, stored or deflated. All offsets are widened to usize
// before arithmetic on the 64-bit target.
fn read_at(file: &std::fs::File, offset: usize, len: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; len];
    file.read_exact_at(&mut bytes, offset as u64)?;
    Ok(bytes)
}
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
pub(crate) struct Entry {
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
    /// Read one file without loading the archive.
    pub fn read(&self, file: &std::fs::File) -> io::Result<Vec<u8>> {
        if self.size > ENTRY_LIMIT || self.packed > ENTRY_LIMIT {
            return Err(invalid("entry exceeds size limit"));
        }
        let header = read_at(file, self.offset, 30)?;
        let len = 30 + short(&header, 26)? + short(&header, 28)? + self.packed;
        self.unpack(&read_at(file, self.offset, len)?)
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
pub(crate) fn directory(file: &std::fs::File) -> io::Result<Vec<Entry>> {
    let total = file.metadata()?.len() as usize;
    let tail = total.min(TAIL);
    let (start, len, count) = locate(&read_at(file, total - tail, tail)?, total)?;
    parse(&read_at(file, start, len)?, count)
}

/// Build an uncompressed archive for tests.
#[cfg(test)]
pub(crate) fn store(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, body) in files {
        let size = (body.len() as u32).to_le_bytes();
        let mut header = [0; 26];
        header[0] = 20;
        header[10..14].copy_from_slice(&checksum(body).to_le_bytes());
        header[14..18].copy_from_slice(&size);
        header[18..22].copy_from_slice(&size);
        header[22] = name.len() as u8;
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
    out.extend([files.len() as u8, 0, files.len() as u8, 0]);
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
