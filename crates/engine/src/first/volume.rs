//! Volumes: many files in one, behind each other and not packed.
use crate::{disk::File, invalid};
use std::io;

/// A volume starts with this and the place of its list.
const HEAD: usize = 8;
/// Bytes of one file in the list: a number, its name, place and size, and how
/// it is packed.
const RECORD: usize = 17;
/// The largest of the game has 24 kB of names and 26 kB of records.
const LIST_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Original spelling, without a folder.
    pub name: String,
    pub at: usize,
    pub size: usize,
}
/// A tag, and how many bytes belong to it.
fn chunk(file: &File, at: usize, tag: &[u8; 4], limit: usize) -> io::Result<usize> {
    let head = file.read_at(at, 8)?;
    if head[..4] != *tag {
        return Err(invalid("unexpected part in a volume"));
    }
    // The highest bit asks for padding.
    let size = word(&head, 4) & 0x7fff_ffff;
    let fits = (size <= limit).then_some(size);
    fits.ok_or_else(|| invalid("a part of a volume is too large"))
}
fn word(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}
/// List a volume, reading only its directory.
pub fn directory(file: &File) -> io::Result<Vec<Entry>> {
    let total = file.size()? as usize;
    let head = file.read_at(0, HEAD)?;
    if head[..4] != *b"PVOL" {
        return Err(invalid("not a volume"));
    }
    let at = word(&head, 4);
    let size = chunk(file, at, b"vols", LIST_LIMIT)?;
    let names = file.read_at(at + 8, size)?;
    let at = at + 8 + size.next_multiple_of(2);
    let size = chunk(file, at, b"voli", LIST_LIMIT)?;
    let records = file.read_at(at + 8, size)?;
    let entry = |record: &[u8; RECORD]| {
        let [name, at, size] = [4, 8, 12].map(|i| word(record, i));
        let name = names.get(name..).unwrap_or_default();
        let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
        let name = String::from_utf8_lossy(name);
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
        if record[16] != 0 {
            return Err(invalid(&format!("{name} is packed, which is unknown")));
        }
        // Each file has a head of its own.
        let at = at + HEAD;
        if name.is_empty() || at + size > total {
            return Err(invalid("bad file in a volume"));
        }
        Ok(Entry {
            name: name.to_owned(),
            at,
            size,
        })
    };
    records.as_chunks::<RECORD>().0.iter().map(entry).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A volume of these files.
    pub(crate) fn store(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = b"PVOL\0\0\0\0".to_vec();
        let (mut names, mut records) = (Vec::new(), Vec::new());
        for (name, body) in files {
            let size = body.len() as u32;
            for n in [0, names.len() as u32, out.len() as u32, size] {
                records.extend(n.to_le_bytes());
            }
            records.push(0);
            names.extend(name.bytes().chain([0]));
            out.extend(b"VBLK".iter().copied().chain(size.to_le_bytes()));
            out.extend(*body);
        }
        let start = out.len() as u32;
        out[4..8].copy_from_slice(&start.to_le_bytes());
        for (tag, body) in [(b"vols", names), (b"voli", records)] {
            out.extend(tag);
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(&body);
            if body.len() % 2 == 1 {
                out.push(0);
            }
        }
        out
    }
    #[test]
    fn files_of_a_volume_are_found() {
        let path = std::env::temp_dir().join(format!("tribes-volume-{}", std::process::id()));
        let read = |bytes: &[u8]| {
            std::fs::write(&path, bytes).unwrap();
            directory(&File::open(&path).unwrap())
        };
        let bytes = store(&[("One.cs", b"abc"), ("dir\\two.bmp", b"defg")]);
        let entries = read(&bytes).unwrap();
        let names: Vec<_> = entries.iter().map(|entry| &*entry.name).collect();
        assert_eq!(names, ["One.cs", "two.bmp"]);
        let [one, two] = &entries[..] else { panic!() };
        assert_eq!(&bytes[one.at..one.at + one.size], b"abc");
        assert_eq!(&bytes[two.at..two.at + two.size], b"defg");
        for end in 0..bytes.len() - 1 {
            assert!(read(&bytes[..end]).is_err(), "{end}");
        }
        std::fs::remove_file(path).unwrap();
    }
}
