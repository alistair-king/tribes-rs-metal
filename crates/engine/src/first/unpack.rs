//! Takes the folder of the game out of a ZIP file, once. Unlike the installer
//! of Tribes 2, it holds the game's files as they are.
use crate::{
    archive::{self, Entry},
    disk,
    install::{self, Files},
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
    for files in Unpacker::open(zip)? {
        let (names, data) = files?;
        for name in names {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, &data)?;
        }
    }
    Ok(())
}
/// Takes the ZIP file apart, one file after the other. Those of the patch come
/// last and take the place of older ones. A mistake is the last item.
pub struct Unpacker {
    zip: disk::File,
    files: std::vec::IntoIter<(String, Entry)>,
    patch: Option<Entry>,
    patching: Option<install::Unpacker>,
    /// How many bytes are done, and how many there are.
    pub done: usize,
    pub size: usize,
}
impl Unpacker {
    pub fn open(zip: &Path) -> io::Result<Self> {
        let zip = disk::File::open(zip)?;
        let entries = archive::directory(&zip)?;
        let is_patch = |entry: &&Entry| entry.name.to_ascii_lowercase().ends_with(PATCH);
        let patch = entries.iter().find(is_patch).cloned();
        let files = inside(&entries)?.into_iter();
        let files: Vec<_> = files
            .map(|(name, entry)| (name.to_owned(), entry.clone()))
            .collect();
        let all = files.iter().map(|(_, entry)| entry).chain(&patch);
        Ok(Self {
            done: 0,
            size: all.map(Entry::packed).sum(),
            zip,
            files: files.into_iter(),
            patch,
            patching: None,
        })
    }
    fn step(&mut self) -> io::Result<Option<Files>> {
        if let Some((name, entry)) = self.files.next() {
            self.done += entry.packed();
            return Ok(Some((vec![name], entry.read(&self.zip, FILE_LIMIT)?)));
        }
        if let Some(entry) = self.patch.take() {
            let patch = entry.read(&self.zip, FILE_LIMIT)?;
            self.patching = Some(install::Unpacker::open_patch(patch)?);
        }
        let files = self.patching.as_mut().and_then(Iterator::next);
        if files.is_none() {
            self.done = self.size;
        }
        files.transpose()
    }
}
impl Iterator for Unpacker {
    type Item = io::Result<Files>;
    fn next(&mut self) -> Option<Self::Item> {
        let step = self.step().transpose();
        if matches!(step, Some(Err(_))) {
            self.files = Vec::new().into_iter();
            (self.patch, self.patching) = (None, None);
        }
        step
    }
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
    #[test]
    #[ignore = "requires the first game"]
    fn everything_comes_out_one_by_one() {
        let root = Path::new(crate::ROOT);
        let zip = root.join(crate::first::ARCHIVE);
        let folder = game_data(&zip, &root.join("cache")).unwrap();
        let mut files = std::collections::BTreeMap::new();
        let mut unpacker = Unpacker::open(&zip).unwrap();
        let mut before = 0;
        while let Some(step) = unpacker.next() {
            let (names, data) = step.unwrap();
            // Like the disk of a Mac, a later one takes the place of an older one.
            files.extend(names.into_iter().map(|n| (n.to_lowercase(), data.clone())));
            assert!((before..=unpacker.size).contains(&unpacker.done));
            before = unpacker.done;
        }
        assert_eq!(unpacker.done, unpacker.size);
        assert!(files.len() > 300, "{}", files.len());
        for (name, data) in files {
            assert!(fs::read(folder.join(&name)).unwrap() == data, "{name}");
        }
    }
}
