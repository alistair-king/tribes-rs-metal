//! Layered game files. Scripts see one tree of case-insensitive paths, and a
//! file in a later layer hides the same path in earlier ones.
//!
//! From lowest to highest: `base`, then each mod from last to first in the mod
//! path. Within one mod the original install comes before the user's folder.
//! Within one folder come its `.vl2` archives by name, then its loose files.
//! Torque also loads archives first "so that local files override".
//!
//! The first Tribes knows files by their bare names. Its scripts mount volumes
//! one by one, and loose files hide what is in them.
use crate::{
    archive,
    disk::{self, Kind},
    first::{unpack, volume},
    invalid,
};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

pub const BASE: &str = "base";
/// Folders of the first game beside the mods, which its scripts search as well.
const SEARCHED: [&str; 2] = ["config", "recordings"];

#[derive(Clone)]
enum Source {
    Loose(PathBuf),
    Packed(disk::File, archive::Entry),
    Held(disk::File, volume::Entry),
}
/// One file, which another thread can read.
pub struct File(Source);
impl File {
    pub fn read(&self) -> io::Result<Vec<u8>> {
        match &self.0 {
            Source::Loose(path) => disk::read(path),
            Source::Packed(file, entry) => entry.read(file, archive::ENTRY_LIMIT),
            Source::Held(file, entry) => file.read_at(entry.at, entry.size),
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
    /// For the first game: the path of each loose file by its bare name.
    bare: Option<BTreeMap<String, String>>,
    /// What scripts mounted, by the names of the volumes. The first one wins.
    volumes: Vec<(String, BTreeMap<String, Item>)>,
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
            bare: unpack::is_game(game).then(BTreeMap::new),
            volumes: vec![],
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
        if self.bare.is_some() {
            self.bare = Some(BTreeMap::new());
            for name in SEARCHED {
                for root in [self.game.clone(), self.user.clone()] {
                    if let Some(path) = folder(&root, name) {
                        self.mount(&path);
                    }
                }
            }
            // Packs of scripts have folders here. Only their full paths count, or
            // their files could take the place of those of the game.
            if let Some(bare) = &mut self.bare {
                bare.retain(|_, key| !key.contains('/'));
            }
        }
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
    /// Whether this is the first Tribes.
    pub fn is_first(&self) -> bool {
        self.bare.is_some()
    }
    /// Make the files of a volume readable by their bare names. The volume can
    /// be anywhere in the tree.
    pub fn mount_volume(&mut self, name: &str) -> io::Result<()> {
        let key = bare_name(name);
        if self.volumes.iter().any(|(known, _)| *known == key) {
            return Ok(());
        }
        let item = self.item(name).ok_or(io::ErrorKind::NotFound)?;
        let Source::Loose(path) = &item.source else {
            return Err(invalid("a volume inside of another one"));
        };
        let file = disk::File::open(path)?;
        let files = volume::directory(&file)?.into_iter().map(|entry| {
            let name = entry.name.clone();
            let source = Source::Held(file.clone(), entry);
            (name.to_ascii_lowercase(), Item { name, source })
        });
        self.volumes.push((key, files.collect()));
        Ok(())
    }
    pub fn unmount_volume(&mut self, name: &str) {
        let key = bare_name(name);
        self.volumes.retain(|(known, _)| *known != key);
    }
    fn item(&self, path: &str) -> Option<&Item> {
        let key = normalize(path).ok()?.to_ascii_lowercase();
        let loose = self.items.get(&key);
        loose.or_else(|| {
            let name = bare_name(&key);
            let loose = self.bare.as_ref()?.get(&name);
            let mut volumes = self.volumes.iter();
            loose
                .and_then(|key| self.items.get(key))
                .or_else(|| volumes.find_map(|(_, files)| files.get(&name)))
        })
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
        let file = disk::File::open(path)?;
        for entry in archive::directory(&file)? {
            if !entry.name.ends_with('/') {
                self.insert(entry.name.clone(), Source::Packed(file.clone(), entry));
            }
        }
        Ok(())
    }
    fn insert(&mut self, name: String, source: Source) {
        let key = name.to_ascii_lowercase();
        if let Some(bare) = &mut self.bare {
            bare.insert(bare_name(&key), key.clone());
        }
        self.items.insert(key, Item { name, source });
    }

    pub fn is_file(&self, path: &str) -> bool {
        self.item(path).is_some()
    }
    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        normalize(path)?;
        self.file(path).ok_or(io::ErrorKind::NotFound)?.read()
    }
    pub fn file(&self, path: &str) -> Option<File> {
        Some(File(self.item(path)?.source.clone()))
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
        disk::read(&self.game.join(name))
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
        let volumes = self.volumes.iter().flat_map(|(_, files)| files);
        self.items
            .iter()
            .chain(volumes)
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
        disk::make_folder(target.parent().unwrap())?;
        disk::save(&target, bytes)?;
        // This is the highest layer, so the new file always wins.
        self.insert(name, Source::Loose(target));
        Ok(())
    }
    /// Delete a file the user or a script saved. Original files are left alone,
    /// and any copy in a lower layer becomes visible again.
    pub fn remove(&mut self, path: &str) -> io::Result<()> {
        disk::remove(&self.user_path(&normalize(path)?)?)?;
        self.refresh();
        Ok(())
    }
    pub fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let [from, to] = [from, to].map(|path| self.user_path(&normalize(path)?));
        let (from, to) = (from?, to?);
        if disk::exists(&to) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        disk::rename(&from, &to)?;
        self.refresh();
        Ok(())
    }
    /// When a file that is not in an archive was changed.
    pub fn changed(&self, path: &str) -> Option<std::time::SystemTime> {
        match &self.item(path)?.source {
            Source::Loose(path) => disk::changed(path),
            Source::Packed(..) | Source::Held(..) => None,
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
            if disk::is_link(&path) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        if disk::is_folder(&path) {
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
/// The last part of a path, as a key.
fn bare_name(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    name.to_ascii_lowercase()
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
    let mut paths = disk::list(root).ok()?.into_iter().filter_map(|found| {
        let is_it = found.name.eq_ignore_ascii_case(name);
        is_it.then(|| root.join(found.name))
    });
    // The folder can be a link.
    paths.find(|path| disk::is_folder(path))
}
/// Collect loose files, skipping hidden files and links.
fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    let mut all = disk::list(dir)?;
    all.sort_by(|a, b| a.name.cmp(&b.name));
    for found in all {
        if found.name.starts_with('.') {
            continue;
        }
        let path = dir.join(&found.name);
        match found.kind {
            Kind::Folder => walk(root, &path, out)?,
            Kind::File => {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                out.push((name.into_owned(), path));
            }
            Kind::Other => {}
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
