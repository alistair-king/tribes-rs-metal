//! What a player has brought or made for the first Tribes: recordings, scripts,
//! maps and settings. See `parcel` and `shelf` for Tribes 2.
use crate::{
    parcel::{clean, ends, is_junk, stem, Names, Parcel, Sorted},
    shelf::{names, shown, size, Sort, Thing},
};
use std::{io, path::Path};
use tribes_engine::{
    archive,
    disk::{self, File, Kind},
    first::recording::Recording,
};

const RECORDINGS: &str = "user/recordings";
/// Scripts of the player.
const CONFIG: &str = "user/config";
/// What scripts write goes into the folder of the game.
const WRITTEN: &str = "user/base/config";
const MISSIONS: &str = "user/base/missions";
/// Scripts of the game write these.
const SETTINGS: [&str; 7] = [
    "banlist.cs",
    "clientprefs.cs",
    "config.cs",
    "ircservers.cs",
    "play.gui",
    "players.cs",
    "serverprefs.cs",
];
/// A map has one file of each. The last one holds its light, or its ground.
const MAP: [&str; 4] = ["mis", "dsc", "ted", "vol"];

fn is_setting(name: &str) -> bool {
    SETTINGS.contains(&&*name.to_lowercase())
}
/// Where an item goes. `has_scripts` says that the whole parcel is a pack of
/// scripts, so all of its files belong together.
fn place(path: &[&str], has_scripts: bool, names: &mut Names) -> Option<String> {
    let file = clean(path[path.len() - 1]);
    if ends(&file, "rec") {
        return Some(names.new_one(RECORDINGS, &file));
    }
    let folders = &path[..path.len() - 1];
    let is = |at: usize, name: &str| folders[at].eq_ignore_ascii_case(name);
    let place = if let Some(at) = (0..folders.len()).find(|at| is(*at, "config")) {
        let rest = path[at + 1..].join("/");
        let is_written = is_setting(&rest) || at > 0 && is(at - 1, "base");
        format!("{}/{rest}", if is_written { WRITTEN } else { CONFIG })
    } else if is_setting(&file) && folders.is_empty() {
        format!("{WRITTEN}/{file}")
    } else if MAP.iter().any(|end| ends(&file, end)) {
        format!("{MISSIONS}/{file}")
    } else if has_scripts {
        format!("{CONFIG}/{}", path.join("/"))
    } else {
        return None;
    };
    Some(names.spelled(&place))
}
/// `there` are the player's files so far.
pub fn sort(parcel: &Parcel, there: &[String]) -> io::Result<Sorted> {
    let paths: Vec<Vec<&str>> = parcel.paths().collect();
    let has_scripts = paths.iter().any(|path| {
        let is_script = ends(path[path.len() - 1], "cs");
        is_script && !is_junk(path)
    });
    let mut names = Names::new(there);
    let mut places = vec![None; paths.len()];
    let [mut recordings, mut maps, mut scripts] = [(); 3].map(|()| Vec::<String>::new());
    let mut has_settings = false;
    for (i, path) in paths.iter().enumerate().filter(|(_, path)| !is_junk(path)) {
        let Some(place) = place(path, has_scripts, &mut names) else {
            continue;
        };
        let file = path[path.len() - 1];
        if place.starts_with(RECORDINGS) {
            let read = |file: &File| Recording::parse(whole(file)?).map(drop);
            parcel.check(i, read)?;
            recordings.push(stem(file).into());
        } else if place.starts_with(MISSIONS) {
            if ends(file, "mis") {
                maps.push(stem(file).into());
            }
        } else if place.starts_with(WRITTEN) {
            has_settings = true;
        } else {
            let rest = &place[CONFIG.len() + 1..];
            let top = rest.split('/').next().unwrap_or(rest);
            if !scripts.iter().any(|known| known == top) {
                scripts.push(top.into());
            }
        }
        places[i] = Some(place);
    }
    let mut summary = Vec::new();
    for (what, all) in [
        ("recording", &recordings),
        ("map", &maps),
        ("script", &scripts),
    ] {
        match &all[..] {
            [] => {}
            [one] => summary.push(format!("the {what} {one}")),
            more => summary.push(format!("{} {what}s", more.len())),
        }
    }
    if has_settings {
        summary.push("the settings".into());
    }
    if summary.is_empty() {
        let text = "there is no recording, script, map or settings in it";
        return Err(io::Error::other(format!("{}: {text}", parcel.name())));
    }
    Ok(Sorted {
        places,
        mods: Vec::new(),
        summary: format!("Added {}.", summary.join(", ")),
    })
}
fn whole(file: &File) -> io::Result<Vec<u8>> {
    file.read_at(0, file.size()? as usize)
}

/// `user` is the folder of the player.
pub fn list(user: &Path) -> io::Result<Vec<Thing>> {
    let mut things = Vec::new();
    let mut add = |sort, path: &Path, name: &str, size, about: String, works| {
        things.push(Thing {
            sort,
            name: name.into(),
            path: shown(path),
            size,
            about,
            works,
            own: true,
        });
    };
    let folder = user.join("recordings");
    for name in names(&folder, Kind::File) {
        if !ends(&name, "rec") {
            continue;
        }
        let path = folder.join(&name);
        let bytes = disk::read(&path)?;
        let size = bytes.len() as u64;
        let (about, works) = match Recording::parse(bytes) {
            Ok(recording) => {
                let seconds = recording.length_ms / 1000;
                (format!("{}:{:02}", seconds / 60, seconds % 60), true)
            }
            Err(e) => (e.to_string(), false),
        };
        add(Sort::Recording, &path, stem(&name), size, about, works);
    }
    let folder = user.join("base/missions");
    let files = names(&folder, Kind::File);
    for name in files.iter().filter(|name| ends(name, "mis")) {
        let is_part = |file: &&String| stem(file).eq_ignore_ascii_case(stem(name));
        let parts: Vec<_> = files.iter().filter(is_part).collect();
        let sizes = parts
            .iter()
            .map(|file| File::open(&folder.join(file))?.size());
        let size = sizes.sum::<io::Result<u64>>()?;
        // The menu lists maps by their descriptions.
        let works = parts.iter().any(|file| ends(file, "dsc"));
        let about = if works {
            ""
        } else {
            "its .dsc file is missing"
        };
        let path = folder.join(name);
        add(Sort::Maps, &path, stem(name), size, about.into(), works);
    }
    let folder = user.join("config");
    for name in names(&folder, Kind::Folder) {
        let path = folder.join(&name);
        let size = size(&path, false)?;
        // A browser keeps folders that have become empty.
        if size > 0 {
            add(Sort::Script, &path, &name, size, "a folder".into(), true);
        }
    }
    for name in names(&folder, Kind::File) {
        let path = folder.join(&name);
        let size = File::open(&path)?.size()?;
        add(Sort::Script, &path, &name, size, String::new(), true);
    }
    Ok(things)
}

/// All settings and scripts in one ZIP file, which also fits into `user/first`
/// on a Mac. A script can hold keys, so they belong together.
pub fn settings(user: &Path) -> io::Result<Vec<u8>> {
    let mut files = Vec::new();
    for folder in ["config", "base/config"] {
        collect(user, folder, &mut files)?;
    }
    let files: Vec<_> = files
        .iter()
        .map(|(path, data)| (&**path, &**data))
        .collect();
    Ok(archive::store(&files))
}
fn collect(user: &Path, folder: &str, files: &mut Vec<(String, Vec<u8>)>) -> io::Result<()> {
    for file in names(&user.join(folder), Kind::File) {
        let path = format!("{folder}/{file}");
        files.push((path.clone(), disk::read(&user.join(path))?));
    }
    for name in names(&user.join(folder), Kind::Folder) {
        collect(user, &format!("{folder}/{name}"), files)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn folder(name: &str) -> PathBuf {
        let folder = format!("tribes-web-first-{name}-{}", std::process::id());
        std::env::temp_dir().join(folder)
    }
    fn sorted(name: &str, paths: &[&str], there: &[&str]) -> Result<(Vec<String>, String), String> {
        let folder = folder(&format!("{}-{}", stem(name), paths.len()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("one.zip");
        let files: Vec<_> = paths.iter().map(|path| (*path, &b"x"[..])).collect();
        fs::write(&file, archive::store(&files)).unwrap();
        let mut parcel = Parcel::new(name);
        parcel.add(name, File::open(&file).unwrap()).unwrap();
        let there: Vec<_> = there.iter().map(|path| path.to_string()).collect();
        let sorted = sort(&parcel, &there).map_err(|e| e.to_string());
        fs::remove_dir_all(folder).unwrap();
        let sorted = sorted?;
        let places = sorted.places.into_iter().map(Option::unwrap_or_default);
        Ok((places.collect(), sorted.summary))
    }
    #[test]
    fn everything_finds_its_place() {
        let paths = [
            "Pack/readme.txt",
            "Pack/one.cs",
            "Pack/sub/two.cs",
            "__MACOSX/Pack/._one.cs",
        ];
        let (places, summary) = sorted("pack.zip", &paths, &[]).unwrap();
        let expected = [
            "user/config/Pack/readme.txt",
            "user/config/Pack/one.cs",
            "user/config/Pack/sub/two.cs",
            "",
        ];
        assert_eq!(places, expected);
        assert_eq!(summary, "Added the script Pack.");

        // Players of the time packed the folder of the game around it.
        let paths = [
            "Tribes/config/autoexec.cs",
            "Tribes/config/Ski/ski.cs",
            "Tribes/recordings/One.rec",
            "Tribes/base/missions/Hill.mis",
            "Tribes/base/missions/Hill.ted",
        ];
        let there = ["user/recordings/one.rec", "user/config/AutoExec.cs"];
        let (places, summary) = sorted("all.zip", &paths, &there).unwrap();
        let expected = [
            "user/config/AutoExec.cs",
            "user/config/Ski/ski.cs",
            "user/recordings/One (2).rec",
            "user/base/missions/Hill.mis",
            "user/base/missions/Hill.ted",
        ];
        assert_eq!(places, expected);
        let expected = "Added the recording One, the map Hill, 2 scripts.";
        assert_eq!(summary, expected);

        let paths = [
            "config/ClientPrefs.cs",
            "config/ski.cs",
            "base/config/Hud.cs",
        ];
        let (places, summary) = sorted("s.zip", &paths, &[]).unwrap();
        let expected = [
            "user/base/config/ClientPrefs.cs",
            "user/config/ski.cs",
            "user/base/config/Hud.cs",
        ];
        assert_eq!(places, expected);
        assert_eq!(summary, "Added the script ski.cs, the settings.");
        let refused = sorted("notes.zip", &["notes.txt", "base/x.png"], &[]);
        assert!(refused.unwrap_err().starts_with("notes.zip: there is no"));
    }
    #[test]
    fn everything_is_listed_and_the_settings_leave_together() {
        let user = folder("list");
        for (path, text) in [
            ("base/config/ClientPrefs.cs", "a"),
            ("config/autoexec.cs", "bb"),
            ("config/Ski/ski.cs", "ccc"),
            ("base/missions/Hill.mis", "dd"),
            ("base/missions/hill.dsc", "d"),
            ("base/missions/Bare.mis", "d"),
            ("recordings/bad.rec", "no"),
        ] {
            let path = user.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let things = list(&user).unwrap();
        let told: Vec<_> = things
            .iter()
            .map(|t| (t.sort, &*t.name, t.size, t.works))
            .collect();
        let expected = [
            (Sort::Recording, "bad", 2, false),
            (Sort::Maps, "Bare", 1, false),
            (Sort::Maps, "Hill", 3, true),
            (Sort::Script, "Ski", 3, true),
            (Sort::Script, "autoexec.cs", 2, true),
        ];
        assert_eq!(told, expected);
        let zip = user.join("one.zip");
        fs::write(&zip, settings(&user).unwrap()).unwrap();
        let entries = archive::directory(&File::open(&zip).unwrap()).unwrap();
        let names: Vec<_> = entries.iter().map(|entry| &*entry.name).collect();
        let expected = [
            "config/autoexec.cs",
            "config/Ski/ski.cs",
            "base/config/ClientPrefs.cs",
        ];
        assert_eq!(names, expected);
        fs::remove_dir_all(user).unwrap();
    }
}
