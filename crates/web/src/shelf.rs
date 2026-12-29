//! What a player has brought or made: recordings, map packs, mods and settings.
use crate::parcel::stem;
use std::{io, path::Path};
use tribes_engine::{
    archive,
    disk::{self, File, Kind},
    network::recording::{self, Recording},
    vfs::{Vfs, BASE},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort {
    Recording,
    Maps,
    Mod,
    /// Only the first Tribes has these apart from mods.
    Script,
}
#[derive(Debug)]
pub struct Thing {
    pub sort: Sort,
    pub name: String,
    pub path: String,
    pub size: u64,
    pub about: String,
    /// It can be watched or played.
    pub works: bool,
    /// It can be removed. What came with the game stays.
    pub own: bool,
}

pub fn list(game: &Path, user: &Path) -> io::Result<Vec<Thing>> {
    let files = Vfs::open(game, user)?;
    let mut things = Vec::new();
    for folder in names(user, Kind::Folder) {
        let folder = user.join(folder).join("recordings");
        for name in names(&folder, Kind::File) {
            if name.to_lowercase().ends_with(".rec") {
                things.push(tape(&folder.join(&name), &name, &files)?);
            }
        }
    }
    for name in names(&user.join(BASE), Kind::File) {
        if name.to_lowercase().ends_with(".vl2") {
            things.push(maps(&user.join(BASE).join(&name), &name)?);
        }
    }
    let mut mods = Vec::<Thing>::new();
    for (root, own) in [(game, false), (user, true)] {
        for name in names(root, Kind::Folder) {
            let path = root.join(&name);
            let size = size(&path, true)?;
            // Playing a mod of the game leaves only settings here.
            if name.eq_ignore_ascii_case(BASE) || size == 0 {
                continue;
            }
            let known = mods
                .iter_mut()
                .find(|known| known.name.eq_ignore_ascii_case(&name));
            if let Some(known) = known {
                known.path = shown(&path);
                (known.size, known.own) = (size, true);
                known.about = "came with the game, with changes of yours".into();
                continue;
            }
            mods.push(Thing {
                sort: Sort::Mod,
                name,
                path: shown(&path),
                size,
                about: if own { "" } else { "came with the game" }.into(),
                works: true,
                own,
            });
        }
    }
    things.append(&mut mods);
    Ok(things)
}
/// Names in a folder, in the order of the alphabet. A missing one is empty.
pub(crate) fn names(folder: &Path, kind: Kind) -> Vec<String> {
    let found = disk::list(folder).unwrap_or_default().into_iter();
    let mut names: Vec<_> = found
        .filter(|found| found.kind == kind)
        .map(|found| found.name)
        .collect();
    names.sort_by_key(|name| stem(name).to_lowercase());
    names
}
pub(crate) fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
/// Bytes in a folder. Those of a mod are without what playing it wrote.
pub(crate) fn size(folder: &Path, of_mod: bool) -> io::Result<u64> {
    let mut sum = 0;
    for name in names(folder, Kind::File) {
        sum += File::open(&folder.join(name))?.size()?;
    }
    for name in names(folder, Kind::Folder) {
        let written = ["prefs", "recordings"].map(|own| name.eq_ignore_ascii_case(own));
        if !of_mod || !written.contains(&true) {
            sum += size(&folder.join(name), false)?;
        }
    }
    Ok(sum)
}
fn tape(path: &Path, name: &str, files: &Vfs) -> io::Result<Thing> {
    let file = File::open(path)?;
    let opening = Recording::opening(&file).and_then(|tape| {
        let wheels = recording::wheels(files.clone());
        let (_, start) = tape.start(wheels).map_err(io::Error::other)?;
        Ok((
            tape.length_ms / 1000,
            start.text("mission").map(String::from),
        ))
    });
    let (about, works) = match opening {
        Ok((seconds, mission)) => {
            let length = format!("{}:{:02}", seconds / 60, seconds % 60);
            let has = |mission: &String| files.is_file(&format!("missions/{mission}.mis"));
            match &mission {
                Some(mission) if has(mission) => (format!("{length}, {mission}"), true),
                Some(mission) => (format!("{length}, needs the map {mission}"), false),
                None => (length, true),
            }
        }
        Err(e) => (e.to_string(), false),
    };
    Ok(Thing {
        sort: Sort::Recording,
        name: name[..name.len() - 4].into(),
        path: shown(path),
        size: file.size()?,
        about,
        works,
        own: true,
    })
}
fn maps(path: &Path, name: &str) -> io::Result<Thing> {
    let file = File::open(path)?;
    let (about, works) = match archive::directory(&file) {
        Ok(entries) => {
            let is_mission = |name: &str| {
                let name = name.to_lowercase();
                name.starts_with("missions/") && name.ends_with(".mis")
            };
            match entries.iter().filter(|e| is_mission(&e.name)).count() {
                1 => ("1 map".into(), true),
                count => (format!("{count} maps"), true),
            }
        }
        Err(e) => (e.to_string(), false),
    };
    Ok(Thing {
        sort: Sort::Maps,
        name: name[..name.len() - 4].into(),
        path: shown(path),
        size: file.size()?,
        about,
        works,
        own: true,
    })
}

/// All settings in one ZIP file, which also fits into `user` on a Mac.
pub fn settings(user: &Path) -> io::Result<Vec<u8>> {
    let mut files = Vec::new();
    for name in names(user, Kind::Folder) {
        let folder = format!("{name}/prefs");
        for file in names(&user.join(&folder), Kind::File) {
            let path = format!("{folder}/{file}");
            files.push((path.clone(), disk::read(&user.join(path))?));
        }
    }
    let files: Vec<_> = files
        .iter()
        .map(|(path, data)| (&**path, &**data))
        .collect();
    Ok(archive::store(&files))
}
