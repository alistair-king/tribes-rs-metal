//! The files of a Mac or Linux.
use super::{Found, Kind};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{FileExt, OpenOptionsExt},
    path::Path,
    sync::Arc,
    time::SystemTime,
};

/// An open file, which several threads can read.
#[derive(Clone)]
pub struct File(Arc<fs::File>);
impl File {
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self(Arc::new(fs::File::open(path)?)))
    }
    pub fn size(&self) -> io::Result<u64> {
        Ok(self.0.metadata()?.len())
    }
    pub fn read_at(&self, offset: usize, len: usize) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; len];
        self.0.read_exact_at(&mut bytes, offset as u64)?;
        Ok(bytes)
    }
}

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    fs::read(path)
}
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
/// Add to the end of a file. A new one is only for the player.
pub fn append_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    let mut out = options.append(true).create(true).mode(0o600).open(path)?;
    out.write_all(bytes)?;
    out.sync_all()
}
pub fn remove(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}
/// With all folders above it.
pub fn make_folder(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}
pub fn list(folder: &Path) -> io::Result<Vec<Found>> {
    let found = fs::read_dir(folder)?.map(|entry| {
        let entry = entry?;
        let kind = entry.file_type()?;
        Ok(Found {
            name: entry.file_name().to_string_lossy().into_owned(),
            kind: if kind.is_dir() {
                Kind::Folder
            } else if kind.is_file() {
                Kind::File
            } else {
                Kind::Other
            },
        })
    });
    found.collect()
}
pub fn changed(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}
/// Links count as what they point to.
pub fn is_folder(path: &Path) -> bool {
    path.is_dir()
}
pub fn exists(path: &Path) -> bool {
    path.exists()
}
pub fn is_link(path: &Path) -> bool {
    path.is_symlink()
}
