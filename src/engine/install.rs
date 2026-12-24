//! Unpack the original installer once, into the folder layout it would have
//! created. The rest of the engine only ever sees that GameData folder.
use crate::{archive, invalid, stream, MIB, OFFSET, STREAM_LIMIT};
use std::{
    collections::HashMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

const PREFIX: &[u8] = b"%MAINDIR%\\Tribes2\\GameData\\";
const INSTALLER_LIMIT: usize = 640 * MIB;

/// Return the unpacked GameData folder inside `cache`, creating it if needed.
/// The folder only appears once complete, so an interrupted run is retried.
pub fn game_data(installer: &Path, cache: &Path) -> io::Result<PathBuf> {
    let size = fs::metadata(installer)?.len();
    let target = cache.join(format!("GameData-{size}"));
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
    let mut bytes = Vec::new();
    fs::File::open(installer)?
        .take(INSTALLER_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() <= OFFSET || bytes.len() > INSTALLER_LIMIT {
        return Err(invalid("invalid installer size"));
    }
    let mut pos = OFFSET;
    let mut names = HashMap::new();
    let mut index = 0;
    while pos < bytes.len() {
        let (data, used) = stream(&bytes[pos..], STREAM_LIMIT)?;
        pos += used;
        // The second stream is the setup script. It names all later files.
        if index == 1 {
            names = file_names(&data);
        }
        index += 1;
        for name in names.remove(&archive::checksum(&data)).unwrap_or_default() {
            let path = dest.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, &data)?;
        }
    }
    if names.is_empty() && index > 1 {
        return Ok(());
    }
    Err(invalid(&format!(
        "incomplete or unsupported installer, {} files missing",
        names.len()
    )))
}

/// Each install record ends with the file's CRC-32 and its destination.
fn file_names(script: &[u8]) -> HashMap<u32, Vec<String>> {
    let mut names = HashMap::<u32, Vec<String>>::new();
    for at in 4..script.len().saturating_sub(PREFIX.len()) {
        let Some(rest) = script[at..].strip_prefix(PREFIX) else {
            continue;
        };
        let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
        let name = String::from_utf8_lossy(&rest[..end]).replace('\\', "/");
        if wanted(&name) {
            let crc = u32::from_le_bytes(script[at - 4..at].try_into().unwrap());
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
        let names = file_names(&script);
        assert_eq!(names.len(), 2);
        assert_eq!(names[&7], ["base/scripts.vl2", "Classic/copy.vl2"]);
        assert_eq!(names[&8], ["console_start.cs"]);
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
