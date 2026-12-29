//! Unpack the original installer once, into the folder layout it would have
//! created. The rest of the engine only ever sees that GameData folder.
use crate::{
    archive::{self, checksum},
    disk::File,
    invalid,
};
use flate2::{Decompress, FlushDecompress, Status};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

const PREFIX: &[u8] = b"%MAINDIR%\\Tribes2\\GameData\\";
/// The same for the last patch of the first game, which the same program made.
const PATCH_PREFIX: &[u8] = b"%MAINDIR%\\";
const PATCH_OFFSET: usize = 15661;
const MIB: usize = 1024 * 1024;
/// Where the first compressed stream starts.
const OFFSET: usize = 15017;
const STREAM_LIMIT: usize = 160 * MIB;
/// Read at once.
const PIECE: usize = MIB;
const INSTALLER_LIMIT: usize = 640 * MIB;

/// Return the unpacked GameData folder inside `cache`, creating it if needed.
/// The folder only appears once complete, so an interrupted run is retried.
pub fn game_data(installer: &Path, cache: &Path) -> io::Result<PathBuf> {
    let size = fs::metadata(installer)?.len();
    let target = cache.join(format!("GameData-{size}"));
    // Within one process, the others wait and then find it done.
    static UNPACKING: Mutex<()> = Mutex::new(());
    let _guard = UNPACKING.lock().unwrap_or_else(PoisonError::into_inner);
    if target.is_dir() {
        return Ok(target);
    }
    let staging = cache.join(format!("unpacking-{}", std::process::id()));
    fs::create_dir_all(&staging)?;
    let result = unpack(installer, &staging).and_then(|()| {
        // Another process may have finished first. Its copy is identical.
        fs::rename(&staging, &target).or_else(|e| if target.is_dir() { Ok(()) } else { Err(e) })
    });
    if staging.is_dir() {
        fs::remove_dir_all(&staging)?;
    }
    result.map(|()| target)
}

fn unpack(installer: &Path, dest: &Path) -> io::Result<()> {
    for files in Unpacker::open(installer)? {
        let (names, data) = files?;
        for name in names {
            let path = dest.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, &data)?;
        }
    }
    Ok(())
}

/// Files that are the same, by their names in GameData, and what is in them.
pub type Files = (Vec<String>, Vec<u8>);
enum Installer {
    File(File),
    /// It came out of an archive.
    Held(Vec<u8>),
}
impl Installer {
    fn size(&self) -> io::Result<u64> {
        match self {
            Self::File(file) => file.size(),
            Self::Held(bytes) => Ok(bytes.len() as u64),
        }
    }
    fn read_at(&self, at: usize, len: usize) -> io::Result<Vec<u8>> {
        match self {
            Self::File(file) => file.read_at(at, len),
            Self::Held(bytes) => Ok(bytes[at..at + len].to_vec()),
        }
    }
}
/// Takes the installer apart, one file after the other. A mistake is the last
/// item, and without one the game is complete.
pub struct Unpacker {
    installer: Installer,
    /// How many bytes are done, and how many there are.
    pub done: usize,
    pub size: usize,
    prefix: &'static [u8],
    names: HashMap<u32, Vec<String>>,
    index: usize,
}
impl Unpacker {
    pub fn open(installer: &Path) -> io::Result<Self> {
        Self::open_at(Installer::File(File::open(installer)?), OFFSET, PREFIX)
    }
    /// The patch to version 1.11 of the first game.
    pub fn open_patch(patch: Vec<u8>) -> io::Result<Self> {
        Self::open_at(Installer::Held(patch), PATCH_OFFSET, PATCH_PREFIX)
    }
    fn open_at(installer: Installer, offset: usize, prefix: &'static [u8]) -> io::Result<Self> {
        let size = installer.size()?;
        if size <= offset as u64 || size > INSTALLER_LIMIT as u64 {
            return Err(invalid("invalid installer size"));
        }
        Ok(Self {
            installer,
            done: offset,
            size: size as usize,
            prefix,
            names: HashMap::new(),
            index: 0,
        })
    }
    /// One DEFLATE stream, with the checksum of what it holds behind it.
    fn stream(&mut self) -> io::Result<(Vec<u8>, u32)> {
        let bad = || invalid("invalid, truncated or oversized DEFLATE stream");
        let mut stream = Decompress::new(false);
        let mut data = Vec::with_capacity(PIECE);
        let mut end = false;
        while !end {
            let at = self.done + stream.total_in() as usize;
            let piece = self.installer.read_at(at, PIECE.min(self.size - at))?;
            let before = (stream.total_in(), data.len());
            let status = stream.decompress_vec(&piece, &mut data, FlushDecompress::None);
            end = status.map_err(|_| bad())? == Status::StreamEnd;
            if data.len() > STREAM_LIMIT {
                return Err(bad());
            }
            if data.len() == data.capacity() {
                data.reserve(data.len());
            } else if !end && before == (stream.total_in(), data.len()) {
                return Err(bad());
            }
        }
        self.done += stream.total_in() as usize;
        let sum = checksum(&data);
        // Some have a zero before it.
        let tail = self
            .installer
            .read_at(self.done, 5.min(self.size - self.done))?;
        let gap = match &tail[..] {
            tail if tail.starts_with(&sum.to_le_bytes()) => 0,
            [0, tail @ ..] if tail.starts_with(&sum.to_le_bytes()) => 1,
            _ => return Err(invalid("missing or incorrect stream CRC")),
        };
        self.done += gap + 4;
        Ok((data, sum))
    }
    fn step(&mut self) -> io::Result<Option<Files>> {
        while self.done < self.size {
            let (data, sum) = self.stream()?;
            // The second stream is the setup script. It names all later files.
            if self.index == 1 {
                self.names = file_names(&data, self.prefix);
            }
            self.index += 1;
            if let Some(names) = self.names.remove(&sum) {
                return Ok(Some((names, data)));
            }
        }
        if self.names.is_empty() && self.index > 1 {
            return Ok(None);
        }
        Err(invalid(&format!(
            "incomplete or unsupported installer, {} files missing",
            self.names.len()
        )))
    }
}
impl Iterator for Unpacker {
    type Item = io::Result<Files>;
    fn next(&mut self) -> Option<Self::Item> {
        let step = self.step().transpose();
        if matches!(step, Some(Err(_))) {
            // Nothing follows a mistake, so the end isn't one either.
            (self.done, self.index) = (self.size, 2);
            self.names.clear();
        }
        step
    }
}

/// Each install record ends with the file's CRC-32 and its destination. If it
/// only has changes to a file, that name comes twice.
fn file_names(script: &[u8], prefix: &[u8]) -> HashMap<u32, Vec<String>> {
    let mut names = HashMap::<u32, Vec<String>>::new();
    let mut at = 4;
    while at < script.len() {
        let Some(rest) = script[at..].strip_prefix(prefix) else {
            at += 1;
            continue;
        };
        let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
        let name = String::from_utf8_lossy(&rest[..end]).replace('\\', "/");
        let crc = u32::from_le_bytes(script[at - 4..at].try_into().unwrap());
        at += prefix.len() + end;
        let again = rest[end..].strip_prefix(b"\0\0");
        if again.is_some_and(|again| again.starts_with(prefix)) {
            at += 2 + prefix.len();
        } else if wanted(&name) {
            names.entry(crc).or_default().push(name);
        }
    }
    names
}

/// Mod folders and the root scripts. Windows programs are never unpacked.
fn wanted(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    archive::is_safe(name)
        && (name.contains('/') || lower.ends_with(".cs"))
        && ![".exe", ".dll", ".bat"].iter().any(|e| lower.ends_with(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_records_name_files_by_checksum() {
        let mut script = b"junk".to_vec();
        for (crc, name) in [
            (7u32, "base\\scripts.vl2"),
            (7, "Classic\\copy.vl2"),
            (8, "console_start.cs"),
            (9, "Tribes2.exe"),
            (9, "base\\tool.dll"),
            (9, "..\\outside.cs"),
        ] {
            script.extend(crc.to_le_bytes());
            script.extend(PREFIX);
            script.extend(name.as_bytes());
            script.push(0);
        }
        let change = [PREFIX, b"base\\scripts.vl2\0"].concat();
        script.extend([&10u32.to_le_bytes()[..], &change, b"\0", &change].concat());
        let names = file_names(&script, PREFIX);
        assert_eq!(names.len(), 2);
        assert_eq!(names[&7], ["base/scripts.vl2", "Classic/copy.vl2"]);
        assert_eq!(names[&8], ["console_start.cs"]);
    }
    /// What was unpacked before must come out again, byte by byte.
    #[test]
    #[ignore = "requires the local installer"]
    fn the_installer_unpacks_to_the_same_files() {
        let root = Path::new(crate::ROOT);
        let installer = root.join(crate::INSTALLER);
        let game = game_data(&installer, &root.join("cache")).unwrap();
        let mut count = 0;
        for files in Unpacker::open(&installer).unwrap() {
            let (names, data) = files.unwrap();
            for name in names {
                assert!(fs::read(game.join(&name)).unwrap() == data, "{name}");
                count += 1;
            }
        }
        assert_eq!(count, 134);
    }
    #[test]
    fn a_broken_installer_leaves_nothing_behind() {
        let cache = std::env::temp_dir().join(format!("tribes-install-{}", std::process::id()));
        fs::create_dir_all(&cache).unwrap();
        let installer = cache.join("setup.exe");
        fs::write(&installer, vec![0xff; OFFSET + 100]).unwrap();
        assert!(game_data(&installer, &cache).is_err());
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);
        fs::remove_dir_all(&cache).unwrap();
    }
}
