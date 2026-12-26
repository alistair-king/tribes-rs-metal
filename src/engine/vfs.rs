//! Layered game files. Scripts see one tree of case-insensitive paths, and a
//! file in a later layer hides the same path in earlier ones.
//!
//! From lowest to highest: `base`, then each mod from last to first in the mod
//! path. Within one mod the original install comes before the user's folder.
//! Within one folder come its `.vl2` archives by name, then its loose files.
//! Torque also loads archives first "so that local files override".
use crate::{archive, invalid};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub const BASE: &str = "base";

/// Replace a file at once, so that a failure leaves the old one as it was.
pub fn save(file: &Path, bytes: &[u8]) -> io::Result<()> {
    // Where the file is a link, what it points to changes.
    let file = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let name = file.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let new = file.with_file_name(format!(
        ".{}.{}.new",
        name.to_string_lossy(),
        std::process::id()
    ));
    let write = || {
        let mut out = fs::File::create(&new)?;
        out.write_all(bytes)?;
        out.sync_all()?;
        fs::rename(&new, &file)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&new);
    })
}

#[derive(Clone)]
enum Source {
    Loose(PathBuf),
    Packed(Arc<fs::File>, archive::Entry),
}
/// One file, which another thread can read.
pub struct File(Source);
impl File {
    pub fn read(&self) -> io::Result<Vec<u8>> {
        match &self.0 {
            Source::Loose(path) => fs::read(path),
            Source::Packed(file, entry) => entry.read(file),
        }
    }
}
#[derive(Clone)]
struct Item {
    /// Original spelling. Scripts build names such as CTFGame from it.
    name: String,
    source: Source,
}

#[derive(Clone)]
pub struct Vfs {
    game: PathBuf,
    user: PathBuf,
    mods: Vec<String>,
    items: BTreeMap<String, Item>,
    found: std::vec::IntoIter<String>,
    /// Files from elsewhere, with their names here.
    lent: Vec<(String, PathBuf)>,
    /// Archives and folders that could not be read. The rest stay usable.
    pub problems: Vec<String>,
}

impl Vfs {
    /// `game` is a GameData folder and is never written to. `user` has the same
    /// layout. It holds installed mods and everything scripts write.
    pub fn open(game: &Path, user: &Path) -> io::Result<Self> {
        let mut vfs = Self {
            game: game.into(),
            user: user.into(),
            mods: vec![],
            items: BTreeMap::new(),
            found: vec![].into_iter(),
            lent: vec![],
            problems: vec![],
        };
        vfs.set_mods(BASE)?;
        Ok(vfs)
    }
    /// Torque's setModPaths: names separated by `;`, highest priority first.
    /// `base` is always included. An unknown mod changes nothing.
    pub fn set_mods(&mut self, paths: &str) -> io::Result<()> {
        let mut mods = Vec::<String>::new();
        for name in paths.split(';').map(str::trim).chain([BASE]) {
            if name.is_empty() || mods.iter().any(|m| m.eq_ignore_ascii_case(name)) {
                continue;
            }
            let folder = [&self.user, &self.game]
                .into_iter()
                .find_map(|root| folder(root, name))
                .ok_or_else(|| invalid(&format!("unknown mod {name:?}")))?;
            mods.push(folder.file_name().unwrap().to_string_lossy().into_owned());
        }
        self.mods = mods;
        self.refresh();
        Ok(())
    }
    /// Torque's getModPaths.
    pub fn mods(&self) -> String {
        self.mods.join(";")
    }
    /// Rebuild the index after files changed on disk.
    pub fn refresh(&mut self) {
        self.items.clear();
        self.problems.clear();
        for name in self.mods.clone().iter().rev() {
            for root in [self.game.clone(), self.user.clone()] {
                if let Some(path) = folder(&root, name) {
                    self.mount(&path);
                }
            }
        }
        for (name, path) in self.lent.clone() {
            self.insert(name, Source::Loose(path));
        }
    }
    /// Make a file from anywhere readable under a name.
    pub fn lend(&mut self, name: String, path: &Path) {
        self.lent.push((name.clone(), path.into()));
        self.insert(name, Source::Loose(path.into()));
    }
    fn mount(&mut self, folder: &Path) {
        let mut loose = Vec::new();
        if let Err(e) = walk(folder, folder, &mut loose) {
            self.problems.push(format!("{}: {e}", folder.display()));
        }
        let mut archives: Vec<_> = loose
            .iter()
            .filter(|(name, _)| !name.contains('/') && has_extension(name, "vl2"))
            .collect();
        archives.sort_by_key(|(name, _)| name.to_ascii_lowercase());
        for (_, path) in archives {
            if let Err(e) = self.mount_archive(path) {
                self.problems.push(format!("{}: {e}", path.display()));
            }
        }
        for (name, path) in loose {
            self.insert(name, Source::Loose(path));
        }
    }
    fn mount_archive(&mut self, path: &Path) -> io::Result<()> {
        let file = Arc::new(fs::File::open(path)?);
        for entry in archive::directory(&file)? {
            if !entry.name.ends_with('/') {
                self.insert(entry.name.clone(), Source::Packed(file.clone(), entry));
            }
        }
        Ok(())
    }
    fn insert(&mut self, name: String, source: Source) {
        self.items
            .insert(name.to_ascii_lowercase(), Item { name, source });
    }

    pub fn is_file(&self, path: &str) -> bool {
        normalize(path).is_ok_and(|key| self.items.contains_key(&key.to_ascii_lowercase()))
    }
    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        normalize(path)?;
        self.file(path).ok_or(io::ErrorKind::NotFound)?.read()
    }
    pub fn file(&self, path: &str) -> Option<File> {
        let key = normalize(path).ok()?.to_ascii_lowercase();
        Some(File(self.items.get(&key)?.source.clone()))
    }
    /// Where the player's own files are.
    pub fn user_root(&self) -> &Path {
        &self.user
    }
    /// The boot script and card profiles beside the mod folders.
    pub fn read_root(&self, name: &str) -> io::Result<Vec<u8>> {
        if name.contains(['/', '\\']) || !archive::is_safe(name) {
            return Err(invalid("unsafe root file name"));
        }
        fs::read(self.game.join(name))
    }

    /// Torque's findFirstFile. `*` also matches folder separators.
    pub fn find_first(&mut self, pattern: &str) -> Option<String> {
        let found: Vec<_> = self.search(pattern).map(String::from).collect();
        self.found = found.into_iter();
        self.find_next()
    }
    /// Torque's getFileCount. Leaves the latest search alone.
    pub fn count(&self, pattern: &str) -> usize {
        self.search(pattern).count()
    }
    fn search(&self, pattern: &str) -> impl Iterator<Item = &str> {
        let pattern = pattern.replace('\\', "/").to_ascii_lowercase();
        self.items
            .iter()
            .filter(move |(key, _)| matches(&pattern, key))
            .map(|(_, item)| &*item.name)
    }
    /// Continue the latest search. Torque keeps a single search as well.
    pub fn find_next(&mut self) -> Option<String> {
        self.found.next()
    }

    /// Save a script's file in the user's copy of the first mod.
    pub fn write(&mut self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let name = normalize(path)?;
        let target = self.user_path(&name)?;
        fs::create_dir_all(target.parent().unwrap())?;
        save(&target, bytes)?;
        // This is the highest layer, so the new file always wins.
        self.insert(name, Source::Loose(target));
        Ok(())
    }
    /// Delete a file the user or a script saved. Original files are left alone,
    /// and any copy in a lower layer becomes visible again.
    pub fn remove(&mut self, path: &str) -> io::Result<()> {
        fs::remove_file(self.user_path(&normalize(path)?)?)?;
        self.refresh();
        Ok(())
    }
    pub fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let [from, to] = [from, to].map(|path| self.user_path(&normalize(path)?));
        let (from, to) = (from?, to?);
        if to.exists() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(from, to)?;
        self.refresh();
        Ok(())
    }
    /// When a file that is not in an archive was changed.
    pub fn changed(&self, path: &str) -> Option<std::time::SystemTime> {
        let key = normalize(path).ok()?.to_ascii_lowercase();
        match &self.items.get(&key)?.source {
            Source::Loose(path) => fs::metadata(path).ok()?.modified().ok(),
            Source::Packed(..) => None,
        }
    }
    pub fn is_writable(&self, path: &str) -> bool {
        normalize(path).is_ok_and(|name| self.user_path(&name).is_ok())
    }
    fn user_path(&self, name: &str) -> io::Result<PathBuf> {
        let first = &self.mods[0];
        let mut path = folder(&self.user, first).unwrap_or_else(|| self.user.join(first));
        for part in name.split('/') {
            path.push(part);
            // A link could lead outside the user's folder.
            if path.is_symlink() {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        if path.is_dir() {
            return Err(invalid("path is a folder"));
        }
        Ok(path)
    }
}

fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}
/// Accept either slash and redundant separators. Refuse to leave the tree.
fn normalize(path: &str) -> io::Result<String> {
    let path = path.replace('\\', "/");
    if !archive::is_safe(&path) {
        return Err(invalid(&format!("unsafe path {path:?}")));
    }
    let parts: Vec<_> = path
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.is_empty() {
        return Err(invalid("empty path"));
    }
    Ok(parts.join("/"))
}
/// Find a mod folder without relying on the file system ignoring case.
fn folder(root: &Path, name: &str) -> Option<PathBuf> {
    if name.starts_with('.') || name.contains(['/', '\\', ':']) {
        return None;
    }
    fs::read_dir(root)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name) && e.path().is_dir())
        .map(|e| e.path())
}
/// Collect loose files, skipping hidden files and links.
fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let kind = entry.file_type()?;
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            walk(root, &path, out)?;
        } else if kind.is_file() {
            let name = path.strip_prefix(root).unwrap().to_string_lossy();
            out.push((name.into_owned(), path));
        }
    }
    Ok(())
}
/// `*` matches any run of characters and `?` matches one.
pub(super) fn matches(pattern: &str, text: &str) -> bool {
    let (pattern, text) = (pattern.as_bytes(), text.as_bytes());
    let (mut p, mut t) = (0, 0);
    let mut retry = None;
    while t < text.len() {
        match pattern.get(p) {
            Some(b'*') => {
                retry = Some((p + 1, t + 1));
                p += 1;
            }
            Some(&c) if c == b'?' || c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => {
                let Some((after, next)) = retry else {
                    return false;
                };
                (p, t) = (after, next);
                retry = Some((after, next + 1));
            }
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

#[cfg(test)]
mod tests;
