//! What a player brings to the page: recordings, map packs, mods and settings,
//! as single files, folders or ZIP files. This decides where they belong.
use std::{collections::BTreeMap, io};
use tribes_engine::{
    archive::{self, Entry},
    disk::File,
    network::recording::Recording,
};

/// Folders of a mod or of `base`.
const INSIDE: [&str; 14] = [
    "audio",
    "fonts",
    "gui",
    "interiors",
    "lighting",
    "mapsupport",
    "missions",
    "music",
    "particles",
    "scripts",
    "shapes",
    "terrains",
    "textures",
    "voice",
];
/// A mod can bring large archives, which come out of its ZIP file at once.
const LARGEST: usize = 512 * 1024 * 1024;
const PIECE: usize = 4 * 1024 * 1024;

enum Content {
    File(File),
    Packed(File, Entry),
}
pub struct Parcel {
    /// Of the file or folder that the player chose.
    name: String,
    items: Vec<(String, Content)>,
}
#[derive(Debug, PartialEq)]
pub struct Sorted {
    /// Where each item goes. Nobody needs the others.
    pub places: Vec<Option<String>>,
    /// Folders of mods, whose older version has to go.
    pub mods: Vec<String>,
    /// For the player.
    pub summary: String,
}

impl Parcel {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            items: Vec::new(),
        }
    }
    /// A ZIP file is as good as the folder in it.
    pub fn add(&mut self, path: &str, file: File) -> io::Result<()> {
        if path == self.name && ends(path, "zip") {
            for entry in archive::directory(&file)? {
                let content = Content::Packed(file.clone(), entry.clone());
                self.items.push((entry.name, content));
            }
        } else {
            self.items.push((path.into(), Content::File(file)));
        }
        Ok(())
    }
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
    pub(crate) fn paths(&self) -> impl Iterator<Item = Vec<&str>> {
        self.items.iter().map(|(path, _)| path.split('/').collect())
    }
    /// Hand over an item in pieces.
    pub fn copy(&self, i: usize, to: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        match &self.items[i].1 {
            Content::Packed(file, entry) => to(&entry.read(file, LARGEST)?),
            Content::File(file) => {
                let size = file.size()? as usize;
                (0..size)
                    .step_by(PIECE)
                    .try_for_each(|at| to(&file.read_at(at, PIECE.min(size - at))?))
            }
        }
    }
    /// `there` are the player's files so far, such as `user/base/maps.vl2`.
    pub fn sort(&self, there: &[String]) -> io::Result<Sorted> {
        let paths: Vec<_> = self.paths().collect();
        let mut names = Names::new(there);
        let mut places = vec![None; paths.len()];
        let mut mods = Vec::new();
        let [mut recordings, mut maps] = [(); 2].map(|()| Vec::new());

        let title = stem(&self.name);
        let homes = homes(title, &paths);
        for (i, path) in paths.iter().enumerate().filter(|(_, path)| !is_junk(path)) {
            let file = path[path.len() - 1];
            let name = clean(file);
            if ends(file, "rec") {
                self.check(i, |file| Recording::opening(file).map(drop))?;
                places[i] = Some(names.new_one("user/base/recordings", &name));
                recordings.push(name);
                continue;
            }
            let Some(home) = homes.iter().find(|home| path.starts_with(home)) else {
                continue;
            };
            let rest = &path[home.len()..];
            if is_base(title, home, &paths) {
                if rest.len() == 1 && ends(file, "vl2") {
                    self.check(i, |file| archive::directory(file).map(drop))?;
                    places[i] = Some(names.spelled(&format!("user/base/{name}")));
                    maps.push(name);
                }
                continue;
            }
            if ends(file, "vl2") {
                self.check(i, |file| archive::directory(file).map(drop))?;
            }
            let name = home.last().map_or(title, |name| name);
            let folder = names.spelled(&format!("user/{}", clean(name)));
            let place = format!("{folder}/{}", rest.join("/"));
            // The player's own settings stay.
            if !rest[0].eq_ignore_ascii_case("prefs") || !names.has(&place) {
                places[i] = Some(names.spelled(&place));
            }
            if !mods.contains(&folder) {
                mods.push(folder);
            }
        }
        let mut summary = Vec::new();
        for (what, all) in [("recording", &recordings), ("map pack", &maps)] {
            match &all[..] {
                [] => {}
                [one] => summary.push(format!("the {what} {}", stem(one))),
                more => summary.push(format!("{} {what}s", more.len())),
            }
        }
        summary.extend(mods.iter().map(|path| format!("the mod {}", &path[5..])));
        if summary.is_empty() {
            for (place, path) in places.iter_mut().zip(&paths) {
                *place = setting(path).map(|path| names.spelled(&path));
            }
            if places.iter().all(Option::is_none) {
                let text = if homes.is_empty() {
                    "there is no recording, map pack, mod or settings in it"
                } else {
                    "base is the game itself, so a mod needs another name"
                };
                return Err(io::Error::other(format!("{}: {text}", self.name)));
            }
            summary.push("the settings".into());
        }
        Ok(Sorted {
            places,
            mods,
            summary: format!("Added {}.", summary.join(", ")),
        })
    }
    /// Those in a ZIP file have a checksum instead.
    pub(crate) fn check(&self, i: usize, read: impl Fn(&File) -> io::Result<()>) -> io::Result<()> {
        let (path, content) = &self.items[i];
        match content {
            Content::File(file) => read(file).map_err(|e| io::Error::other(format!("{path}: {e}"))),
            Content::Packed(..) => Ok(()),
        }
    }
}

/// Folders that are a mod, or laid out like one: `scripts` is in them, or an
/// archive.
fn homes<'a>(title: &str, paths: &[Vec<&'a str>]) -> Vec<Vec<&'a str>> {
    let mut homes: Vec<Vec<&str>> = Vec::new();
    for path in paths.iter().filter(|path| !is_junk(path)) {
        let depth = (0..path.len()).find(|&n| match &path[n..] {
            [file] => ends(file, "vl2"),
            [folder, ..] => is_inside(folder),
            [] => false,
        });
        homes.extend(depth.map(|n| path[..n].to_vec()));
    }
    homes.sort_by_key(Vec::len);
    homes.dedup();
    let mut outer: Vec<Vec<&str>> = Vec::new();
    for home in homes {
        // The top can hold only archives, next to folders with mods.
        let above = |other: &Vec<&str>| {
            home.starts_with(other) && !(other.is_empty() && is_base(title, other, paths))
        };
        if !outer.contains(&home) && !outer.iter().any(above) {
            outer.push(home);
        }
    }
    // The innermost counts.
    outer.reverse();
    outer
}
/// What lies there belongs to the game itself. `title` is the name of what has
/// no folder.
fn is_base(title: &str, home: &[&str], paths: &[Vec<&str>]) -> bool {
    let is_mod = |path: &Vec<&str>| path.len() > 1 && is_inside(path[0]);
    let name = home.last().map_or(title, |name| name);
    clean(name).eq_ignore_ascii_case("base") || home.is_empty() && !paths.iter().any(is_mod)
}
fn is_inside(folder: &str) -> bool {
    INSIDE.iter().any(|name| name.eq_ignore_ascii_case(folder))
}
/// Folders themselves, and what a Mac adds.
pub(crate) fn is_junk(path: &[&str]) -> bool {
    path.iter()
        .any(|part| part.is_empty() || part.starts_with('.') || *part == "__MACOSX")
}
/// `base/prefs/clientPrefs.cs`, wherever it is.
fn setting(path: &[&str]) -> Option<String> {
    let at = path
        .iter()
        .position(|part| part.eq_ignore_ascii_case("prefs"))?;
    if is_junk(path) || at + 1 == path.len() || !ends(path[path.len() - 1], "cs") {
        return None;
    }
    let owner = at.checked_sub(1).map_or("base", |above| path[above]);
    Some(format!("user/{}/{}", clean(owner), path[at..].join("/")))
}

pub(crate) fn ends(name: &str, extension: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, end)| end.eq_ignore_ascii_case(extension))
}
pub fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}
/// A name that scripts and every file system take. Scripts know one byte for
/// each character.
pub(crate) fn clean(name: &str) -> String {
    let good = |c: char| !c.is_control() && c <= 'ÿ' && !r#"/\:*?"<>|;%"#.contains(c);
    let name = name.chars().map(|c| if good(c) { c } else { '_' });
    let name = name.collect::<String>();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() { "unnamed" } else { name }.into()
}

/// Names that exist, by their lower case. The game doesn't care about it, but
/// the storage of a browser does.
pub(crate) struct Names(BTreeMap<String, String>);
impl Names {
    pub fn new(there: &[String]) -> Self {
        let mut names = Self(BTreeMap::new());
        for path in there {
            names.spelled(path);
        }
        names
    }
    fn has(&self, path: &str) -> bool {
        self.0.contains_key(&path.to_lowercase())
    }
    /// The path as it was first written, and so for each folder in it.
    pub fn spelled(&mut self, path: &str) -> String {
        let (above, name) = match path.rsplit_once('/') {
            Some((above, name)) => (self.spelled(above) + "/", name),
            None => (String::new(), path),
        };
        let path = above + name;
        self.0.entry(path.to_lowercase()).or_insert(path).clone()
    }
    /// Never a name that is taken.
    pub fn new_one(&mut self, folder: &str, name: &str) -> String {
        let (stem, end) = name.rsplit_once('.').unwrap_or((name, ""));
        let more = (2..).map(|n| format!("{folder}/{stem} ({n}).{end}"));
        let mut all = std::iter::once(format!("{folder}/{name}")).chain(more);
        let free = all.find(|path| !self.has(path)).expect("a free name");
        self.spelled(&free)
    }
}

#[cfg(test)]
mod tests;
