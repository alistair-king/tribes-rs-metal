use super::{invalid, ENTRY_LIMIT};
use std::{ffi::c_void, io};

extern "C" {
    fn inflate_one(
        src: *const u8,
        len: u32,
        limit: u32,
        allow_prefix: i32,
        output: *mut *mut u8,
        written: *mut u32,
        consumed: *mut u32,
    ) -> i32;
    fn free(ptr: *mut c_void);
    fn crc32(seed: u64, src: *const u8, len: u32) -> u64;
}

pub fn checksum(bytes: &[u8]) -> u32 {
    // macOS arm64 uses 64-bit unsigned long for zlib's CRC.
    unsafe { crc32(0, bytes.as_ptr(), bytes.len().try_into().unwrap()) as u32 }
}

pub fn inflate(input: &[u8], limit: usize) -> io::Result<(Vec<u8>, usize)> {
    let (bytes, consumed, _) = inflate_stream(input, limit, false)?;
    Ok((bytes, consumed))
}

/// A recorder may have stopped before writing the final DEFLATE block.
/// Return the available bytes and whether the stream was cut short.
pub(crate) fn inflate_recording(input: &[u8], limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let (bytes, consumed, truncated) = inflate_stream(input, limit, true)?;
    if consumed != input.len() {
        return Err(invalid("unexpected data after recording"));
    }
    Ok((bytes, truncated))
}

fn inflate_stream(
    input: &[u8],
    limit: usize,
    allow_prefix: bool,
) -> io::Result<(Vec<u8>, usize, bool)> {
    let mut output = std::ptr::null_mut();
    let (mut written, mut consumed) = (0, 0);
    let len = u32::try_from(input.len()).map_err(|_| invalid("input too large"))?;
    let cap = u32::try_from(limit)
        .ok()
        .filter(|&n| n < u32::MAX)
        .ok_or_else(|| invalid("invalid limit"))?;
    // inflate_one allocates and initializes exactly the reported output range
    // on completion or permitted EOF. On failure output remains null.
    unsafe {
        let status = inflate_one(
            input.as_ptr(),
            len,
            cap,
            allow_prefix.into(),
            &mut output,
            &mut written,
            &mut consumed,
        );
        if output.is_null() {
            return Err(invalid("invalid, truncated or oversized DEFLATE stream"));
        }
        let bytes = std::slice::from_raw_parts(output, written as usize).to_vec();
        free(output.cast());
        Ok((bytes, consumed as usize, status != 1))
    }
}

// Single-disk ZIP32, stored or deflated. All offsets are widened to usize
// before arithmetic on the 64-bit target.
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

pub fn visit(
    data: &[u8],
    budget: &mut usize,
    mut accept: impl FnMut(String, Vec<u8>) -> io::Result<()>,
) -> io::Result<()> {
    let end = (data.len().saturating_sub(65557)..data.len().saturating_sub(21))
        .rev()
        .find(|&i| {
            data[i..].starts_with(b"PK\x05\x06")
                && short(data, i + 20).ok() == Some(data.len() - i - 22)
        })
        .ok_or_else(|| invalid("missing ZIP directory"))?;
    let count = short(data, end + 10)?;
    let start = long(data, end + 16)?;
    if long(data, end + 4)? != 0
        || short(data, end + 8)? != count
        || start + long(data, end + 12)? != end
    {
        return Err(invalid("invalid ZIP directory bounds"));
    }
    let files = &data[..start];
    let mut dir = &data[start..end];
    for _ in 0..count {
        if !dir.starts_with(b"PK\x01\x02") || short(dir, 8)? & 1 != 0 || short(dir, 34)? != 0 {
            return Err(invalid("unsupported ZIP entry"));
        }
        let method = short(dir, 10)?;
        let crc = long(dir, 16)?;
        let packed = long(dir, 20)?;
        let size = long(dir, 24)?;
        if size > ENTRY_LIMIT.min(*budget) {
            return Err(invalid("entry exceeds size limit"));
        }
        let raw = slice(dir, 46, short(dir, 28)?)?;
        let name = String::from_utf8_lossy(raw)
            .replace('\\', "/")
            .to_ascii_lowercase();
        if name.is_empty()
            || name.starts_with('/')
            || name.contains([':', '\0'])
            || name.split('/').any(|p| p == "..")
        {
            return Err(invalid("unsafe resource path"));
        }
        let local = files
            .get(long(dir, 42)?..)
            .ok_or_else(|| invalid("bad ZIP offset"))?;
        if !local.starts_with(b"PK\x03\x04")
            || short(local, 6)? != short(dir, 8)?
            || short(local, 8)? != method
            || slice(local, 30, short(local, 26)?)? != raw
        {
            return Err(invalid("ZIP local header mismatch"));
        }
        let payload = slice(local, 30 + raw.len() + short(local, 28)?, packed)?;
        let bytes = match method {
            0 if packed == size => payload.to_vec(),
            8 => {
                let (out, n) = inflate(payload, size)?;
                if n != packed {
                    return Err(invalid("ZIP compressed length mismatch"));
                }
                out
            }
            _ => return Err(invalid("unsupported ZIP compression or size")),
        };
        if bytes.len() != size || checksum(&bytes) as usize != crc {
            return Err(invalid("ZIP entry checksum or length mismatch"));
        }
        *budget -= size;
        accept(name, bytes)?;
        let next = 46 + raw.len() + short(dir, 30)? + short(dir, 32)?;
        dir = dir
            .get(next..)
            .ok_or_else(|| invalid("bad ZIP record length"))?;
    }
    if !dir.is_empty() {
        return Err(invalid("ZIP entry count mismatch"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(name: &[u8]) -> Vec<u8> {
        let mut local = vec![0; 30];
        local[..4].copy_from_slice(b"PK\x03\x04");
        local[4] = 20;
        local[14..18].copy_from_slice(&checksum(b"abc").to_le_bytes());
        local[18] = 3;
        local[22] = 3;
        local[26] = name.len() as u8;
        let mut dir = vec![0; 46];
        dir[..4].copy_from_slice(b"PK\x01\x02");
        dir[6..32].copy_from_slice(&local[4..30]);
        dir.extend(name);
        local.extend(name);
        local.extend(b"abc");
        let mut end = vec![0; 22];
        end[..4].copy_from_slice(b"PK\x05\x06");
        end[8] = 1;
        end[10] = 1;
        end[12] = dir.len() as u8;
        end[16] = local.len() as u8;
        [local, dir, end].concat()
    }

    #[test]
    fn validates_directory_payload_and_budget() {
        let mut zip = stored(b"Test.mis");
        let mut budget = 3;
        visit(&zip, &mut budget, |name, bytes| {
            assert_eq!(name, "test.mis");
            assert_eq!(bytes, b"abc");
            Ok(())
        })
        .unwrap();
        assert_eq!(budget, 0);
        assert!(visit(&zip, &mut budget, |_, _| Ok(())).is_err());
        for n in 0..zip.len() {
            assert!(visit(&zip[..n], &mut 3, |_, _| Ok(())).is_err());
        }
        zip[38] ^= 1;
        assert!(visit(&zip, &mut 3, |_, _| Ok(())).is_err());
    }

    #[test]
    fn rejects_unsafe_paths() {
        for name in ["../map", "maps\\..\\map", "/map", "C:/map"] {
            assert!(visit(&stored(name.as_bytes()), &mut 3, |_, _| Ok(())).is_err());
        }
    }
}
