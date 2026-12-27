//! A tree of files for a browser. The page adds what it has before the game
//! starts, and asks for the `changes` afterwards to keep them. As on most Macs,
//! `A.cs` and `a.cs` are the same file, which keeps its first spelling.
use super::{Found, Kind};
use crate::clock;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

/// Bytes that stay outside until someone reads them, such as a large archive.
pub trait Source: Send + Sync {
    fn size(&self) -> u64;
    /// Fill all of `bytes`, or fail.
    fn read_at(&self, offset: u64, bytes: &mut [u8]) -> io::Result<()>;
}
impl Source for Vec<u8> {
    fn size(&self) -> u64 {
        self.len() as u64
    }
    fn read_at(&self, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
        let rest = usize::try_from(offset).ok().and_then(|at| self.get(at..));
        let part = rest.and_then(|rest| rest.get(..bytes.len()));
        bytes.copy_from_slice(part.ok_or(ErrorKind::UnexpectedEof)?);
        Ok(())
    }
}

/// A path in lower case.
type Key = PathBuf;
fn key(path: &Path) -> Key {
    path.to_string_lossy().to_lowercase().into()
}
struct Node {
    path: PathBuf,
    file: File,
    changed: SystemTime,
}
struct Tree {
    files: BTreeMap<Key, Node>,
    folders: BTreeMap<Key, PathBuf>,
    /// Paths of files that were written or removed.
    changed: BTreeSet<PathBuf>,
}
static TREE: Mutex<Tree> = Mutex::new(Tree {
    files: BTreeMap::new(),
    folders: BTreeMap::new(),
    changed: BTreeSet::new(),
});
fn tree() -> MutexGuard<'static, Tree> {
    TREE.lock().unwrap_or_else(PoisonError::into_inner)
}
impl Tree {
    /// Add a folder and all above it. The result is how it is spelled.
    fn add_folder(&mut self, path: &Path) -> PathBuf {
        let path = match (path.parent(), path.file_name()) {
            (Some(above), Some(name)) => self.add_folder(above).join(name),
            _ => path.into(),
        };
        self.folders.entry(key(&path)).or_insert(path).clone()
    }
    /// Put a file into a folder that is there.
    fn put(&mut self, path: &Path, file: File, changed: SystemTime) -> io::Result<PathBuf> {
        let folder = path
            .parent()
            .and_then(|above| self.folders.get(&key(above)));
        let (Some(folder), Some(name)) = (folder, path.file_name()) else {
            return Err(ErrorKind::NotFound.into());
        };
        let own = key(path);
        if self.folders.contains_key(&own) {
            return Err(ErrorKind::IsADirectory.into());
        }
        let path = match self.files.get(&own) {
            Some(node) => node.path.clone(),
            None => folder.join(name),
        };
        let node = Node {
            path: path.clone(),
            file,
            changed,
        };
        self.files.insert(own, node);
        Ok(path)
    }
    fn write(&mut self, path: &Path, bytes: Vec<u8>) -> io::Result<()> {
        let path = self.put(path, File(Arc::new(bytes)), now())?;
        self.changed.insert(path);
        Ok(())
    }
    fn remove(&mut self, path: &Path) -> io::Result<File> {
        let node = self.files.remove(&key(path)).ok_or(ErrorKind::NotFound)?;
        self.changed.insert(node.path);
        Ok(node.file)
    }
}
fn now() -> SystemTime {
    let since = clock::SystemTime::now().duration_since(clock::UNIX_EPOCH);
    SystemTime::UNIX_EPOCH + since.unwrap_or(Duration::ZERO)
}

/// Put a file in place, which doesn't count as a change.
pub fn add(path: &Path, source: impl Source + 'static, changed: SystemTime) {
    let mut tree = tree();
    if let Some(folder) = path.parent() {
        tree.add_folder(folder);
    }
    // This only fails for a name that a folder has.
    let _ = tree.put(path, File(Arc::new(source)), changed);
}
/// Forget all files, and which of them have changed.
pub fn clear() {
    let mut tree = tree();
    tree.files.clear();
    tree.folders.clear();
    tree.changed.clear();
}
/// Every file that was written since the last call, or `None` if it is gone.
pub fn changes() -> Vec<(PathBuf, Option<File>)> {
    let mut tree = tree();
    let changed = std::mem::take(&mut tree.changed);
    let file = |path: &PathBuf| Some(tree.files.get(&key(path))?.file.clone());
    let changed = changed.into_iter().map(|path| (file(&path), path));
    changed.map(|(file, path)| (path, file)).collect()
}

#[derive(Clone)]
pub struct File(Arc<dyn Source>);
impl File {
    pub fn open(path: &Path) -> io::Result<Self> {
        let tree = tree();
        let node = tree.files.get(&key(path)).ok_or(ErrorKind::NotFound)?;
        Ok(node.file.clone())
    }
    pub fn size(&self) -> io::Result<u64> {
        Ok(self.0.size())
    }
    pub fn read_at(&self, offset: usize, len: usize) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; len];
        self.0.read_at(offset as u64, &mut bytes)?;
        Ok(bytes)
    }
}

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    file.read_at(0, file.size()? as usize)
}
pub fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    tree().write(path, bytes.to_vec())
}
pub fn append_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let before = match read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
        before => before?,
    };
    tree().write(path, [&before, bytes].concat())
}
pub fn remove(path: &Path) -> io::Result<()> {
    tree().remove(path).map(drop)
}
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let bytes = read(from)?;
    let mut tree = tree();
    let old = tree.remove(from)?;
    tree.write(to, bytes).or_else(|e| {
        tree.put(from, old, now())?;
        Err(e)
    })
}
pub fn make_folder(path: &Path) -> io::Result<()> {
    tree().add_folder(path);
    Ok(())
}
pub fn list(folder: &Path) -> io::Result<Vec<Found>> {
    let tree = tree();
    let folder = key(folder);
    if !tree.folders.contains_key(&folder) {
        return Err(ErrorKind::NotFound.into());
    }
    let files = tree.files.iter();
    let files = files.map(|(key, node)| (key, &node.path, Kind::File));
    let folders = tree.folders.iter();
    let folders = folders.map(|(key, path)| (key, path, Kind::Folder));
    let inside = files
        .chain(folders)
        .filter(|(key, ..)| key.parent() == Some(&folder));
    let found = inside.filter_map(|(_, path, kind)| {
        let name = path.file_name()?.to_string_lossy().into_owned();
        Some(Found { name, kind })
    });
    Ok(found.collect())
}
pub fn changed(path: &Path) -> Option<SystemTime> {
    tree().files.get(&key(path)).map(|node| node.changed)
}
pub fn is_folder(path: &Path) -> bool {
    tree().folders.contains_key(&key(path))
}
pub fn exists(path: &Path) -> bool {
    let tree = tree();
    tree.folders.contains_key(&key(path)) || tree.files.contains_key(&key(path))
}
/// There are none here.
pub fn is_link(_path: &Path) -> bool {
    false
}
