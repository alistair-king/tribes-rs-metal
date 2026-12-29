//! Takes the folder of the game out of a ZIP file, once. Unlike the installer
//! of Tribes 2, it holds the game's files as they are.
use crate::{
    archive::{self, Entry},
    disk,
    install::Unpacker,
    invalid,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// Every copy of the game has this file, and Tribes 2 hasn't.
const MARK: &str = "base/scripts.vol";
/// Many copies come with the last patch, which has 26 more missions.
const PATCH: &str = "/tribes18to111.exe";
/// The largest file is a volume of 28 MB.
const FILE_LIMIT: usize = 64 * 1024 * 1024;

/// Whether this is the folder of the first game.
pub fn is_game(folder: &Path) -> bool {
    let base = disk::list(&folder.join("base")).unwrap_or_default();
    let mut names = base.iter().map(|found| &found.name);
    names.any(|name| name.eq_ignore_ascii_case("scripts.vol"))
}
/// The unpacked folder inside `cache`. It only appears once it is complete, so
/// an interrupted run is retried.
pub fn game_data(zip: &Path, cache: &Path) -> io::Result<PathBuf> {
    let target = cache.join(format!("Tribes-1.11-{}", fs::metadata(zip)?.len()));
    // Within one process, the others wait and then find it done.
    static UNPACKING: Mutex<()> = Mutex::new(());
    let _guard = UNPACKING.lock().unwrap_or_else(PoisonError::into_inner);
    if target.is_dir() {
        return Ok(target);
    }
    let staging = cache.join(format!("unpacking-first-{}", std::process::id()));
    let result = unpack(zip, &staging).and_then(|()| {
        // Another process may have finished first. Its copy is identical.
        fs::rename(&staging, &target).or_else(|e| if target.is_dir() { Ok(()) } else { Err(e) })
    });
    if staging.is_dir() {
        fs::remove_dir_all(&staging)?;
    }
    result.map(|()| target)
}
fn unpack(zip: &Path, folder: &Path) -> io::Result<()> {
    let zip = disk::File::open(zip)?;
    let entries = archive::directory(&zip)?;
    for (name, entry) in inside(&entries)? {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, entry.read(&zip, FILE_LIMIT)?)?;
    }
    let is_patch = |entry: &&Entry| entry.name.to_ascii_lowercase().ends_with(PATCH);
    let Some(entry) = entries.iter().find(is_patch) else {
        return Ok(());
    };
    let patch = folder.join(&PATCH[1..]);
    fs::write(&patch, entry.read(&zip, FILE_LIMIT)?)?;
    for files in Unpacker::open_patch(&patch)? {
        let (names, data) = files?;
        for name in names {
            fs::write(folder.join(name), &data)?;
        }
    }
    fs::remove_file(patch)
}
/// The files of the game with their names in its folder, wherever that is.
fn inside(entries: &[Entry]) -> io::Result<Vec<(&str, &Entry)>> {
    let folder = entries.iter().find_map(|entry| {
        let start = entry.name.len().checked_sub(MARK.len())?;
        let (folder, name) = entry.name.split_at_checked(start)?;
        let whole = folder.is_empty() || folder.ends_with('/');
        (whole && name.eq_ignore_ascii_case(MARK)).then_some(folder)
    });
    let folder = folder.ok_or_else(|| invalid("this ZIP file doesn't hold the first Tribes"))?;
    let files = entries.iter().filter(|entry| !entry.name.ends_with('/'));
    let files = files.filter_map(|entry| Some((entry.name.strip_prefix(folder)?, entry)));
    Ok(files.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_is_found_in_any_folder_of_a_zip() {
        let zip = std::env::temp_dir().join(format!("tribes-first-{}.zip", std::process::id()));
        let list = |files: &[(&str, &[u8])]| {
            fs::write(&zip, archive::store(files)).unwrap();
            archive::directory(&disk::File::open(&zip).unwrap()).unwrap()
        };
        for folder in ["", "Tribes/", "a/b/"] {
            let names = ["readme.txt", "base/Scripts.VOL"].map(|name| format!("{folder}{name}"));
            let entries = list(&[(&names[0], b"1"), (&names[1], b"2"), ("other/x", b"3")]);
            let found = inside(&entries).unwrap();
            let expected = ["readme.txt", "base/Scripts.VOL"];
            assert!(expected
                .iter()
                .all(|name| found.iter().any(|(n, _)| n == name)));
            assert_eq!(found.len(), if folder.is_empty() { 3 } else { 2 });
        }
        assert!(inside(&list(&[
            ("base/scripts.vl2", b""),
            ("xbase/scripts.vol", b"")
        ]))
        .is_err());
        fs::remove_file(zip).unwrap();
    }
}
