//! A tree of files for a browser. The page adds what it has before the game
//! starts, and asks for the `changes` afterwards to keep them.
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

#[derive(Default)]
struct Tree {
    files: BTreeMap<PathBuf, (File, SystemTime)>,
    folders: BTreeSet<PathBuf>,
    changed: BTreeSet<PathBuf>,
}
static TREE: Mutex<Tree> = Mutex::new(Tree {
    files: BTreeMap::new(),
    folders: BTreeSet::new(),
    changed: BTreeSet::new(),
});
fn tree() -> MutexGuard<'static, Tree> {
    TREE.lock().unwrap_or_else(PoisonError::into_inner)
}
impl Tree {
    fn add_folders(&mut self, path: Option<&Path>) {
        let above = path.into_iter().flat_map(Path::ancestors);
        self.folders.extend(above.map(PathBuf::from));
    }
    fn put(&mut self, path: &Path, bytes: Vec<u8>) -> io::Result<()> {
        let folder = path.parent();
        if self.folders.contains(path) || !folder.is_some_and(|f| self.folders.contains(f)) {
            return Err(ErrorKind::NotFound.into());
        }
        self.files
            .insert(path.into(), (File(Arc::new(bytes)), now()));
        self.changed.insert(path.into());
        Ok(())
    }
}
fn now() -> SystemTime {
    let since = clock::SystemTime::now().duration_since(clock::UNIX_EPOCH);
    SystemTime::UNIX_EPOCH + since.unwrap_or(Duration::ZERO)
}

/// Put a file in place, which doesn't count as a change.
pub fn add(path: &Path, source: impl Source + 'static, changed: SystemTime) {
    let mut tree = tree();
    tree.add_folders(path.parent());
    let file = File(Arc::new(source));
    tree.files.insert(path.into(), (file, changed));
}
/// Every file that was written since the last call, or `None` if it is gone.
pub fn changes() -> Vec<(PathBuf, Option<File>)> {
    let mut tree = tree();
    let changed = std::mem::take(&mut tree.changed);
    let file = |path: &PathBuf| tree.files.get(path).map(|(file, _)| file.clone());
    let changed = changed.into_iter().map(|path| (file(&path), path));
    changed.map(|(file, path)| (path, file)).collect()
}

#[derive(Clone)]
pub struct File(Arc<dyn Source>);
impl File {
    pub fn open(path: &Path) -> io::Result<Self> {
        let tree = tree();
        let (file, _) = tree.files.get(path).ok_or(ErrorKind::NotFound)?;
        Ok(file.clone())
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
    tree().put(path, bytes.to_vec())
}
pub fn append_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let before = match read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
        before => before?,
    };
    tree().put(path, [&before, bytes].concat())
}
pub fn remove(path: &Path) -> io::Result<()> {
    let mut tree = tree();
    tree.files.remove(path).ok_or(ErrorKind::NotFound)?;
    tree.changed.insert(path.into());
    Ok(())
}
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let bytes = read(from)?;
    tree().put(to, bytes)?;
    if from != to {
        remove(from)?;
    }
    Ok(())
}
pub fn make_folder(path: &Path) -> io::Result<()> {
    tree().add_folders(Some(path));
    Ok(())
}
pub fn list(folder: &Path) -> io::Result<Vec<Found>> {
    let tree = tree();
    if !tree.folders.contains(folder) {
        return Err(ErrorKind::NotFound.into());
    }
    let files = tree.files.keys().map(|path| (path, Kind::File));
    let folders = tree.folders.iter().map(|path| (path, Kind::Folder));
    let inside = files
        .chain(folders)
        .filter(|(path, _)| path.parent() == Some(folder));
    let found = inside.filter_map(|(path, kind)| {
        let name = path.file_name()?.to_string_lossy().into_owned();
        Some(Found { name, kind })
    });
    Ok(found.collect())
}
pub fn changed(path: &Path) -> Option<SystemTime> {
    tree().files.get(path).map(|(_, changed)| *changed)
}
pub fn is_folder(path: &Path) -> bool {
    tree().folders.contains(path)
}
pub fn exists(path: &Path) -> bool {
    let tree = tree();
    tree.folders.contains(path) || tree.files.contains_key(path)
}
/// There are none here.
pub fn is_link(_path: &Path) -> bool {
    false
}
