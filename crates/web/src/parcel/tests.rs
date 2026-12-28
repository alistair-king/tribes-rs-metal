use super::*;
use crate::shelf::{self, Sort};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let folder = format!("tribes-parcel-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
    fn put(&self, path: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn zip(paths: &[&str]) -> Vec<u8> {
    let files: Vec<_> = paths.iter().map(|path| (*path, &b"x"[..])).collect();
    archive::store(&files)
}
/// What becomes of the files in a ZIP file.
fn sort(name: &str, paths: &[&str], there: &[&str]) -> io::Result<Sorted> {
    let folder = Folder::new(&format!("{}-{}", stem(name), paths.len()));
    let file = folder.put("one.zip", &zip(paths));
    let mut parcel = Parcel::new(name);
    parcel.add(name, File::open(&file)?)?;
    let there: Vec<_> = there.iter().map(|path| path.to_string()).collect();
    parcel.sort(&there)
}
fn places(name: &str, paths: &[&str], there: &[&str]) -> (Vec<String>, String) {
    let sorted = sort(name, paths, there).unwrap();
    let places = sorted.places.into_iter();
    let places = places.map(|place| place.unwrap_or_default());
    (places.collect(), sorted.summary)
}

#[test]
fn a_mod_is_the_folder_around_its_scripts() {
    let paths = [
        "GameData/Fast/",
        "GameData/Fast/readme.txt",
        "GameData/Fast/Scripts/autoexec/a.cs",
        "GameData/Fast/scripts/b.cs",
        "GameData/Fast/extra/textures/c.png",
        "GameData/Fast/prefs/own.cs",
        "GameData/readme.txt",
        "__MACOSX/GameData/Fast/scripts/._b.cs",
        "GameData/Fast/.DS_Store",
    ];
    let expected = [
        "",
        "user/Fast/readme.txt",
        "user/Fast/Scripts/autoexec/a.cs",
        "user/Fast/Scripts/b.cs",
        "user/Fast/extra/textures/c.png",
        "user/Fast/prefs/own.cs",
        "",
        "",
        "",
    ];
    let (found, summary) = places("a.zip", &paths, &[]);
    assert_eq!(found, expected);
    assert_eq!(summary, "Added the mod Fast.");
    // Settings that are there stay, and so does the spelling.
    let (found, _) = places("a.zip", &paths, &["user/FAST/prefs/Own.cs"]);
    assert_eq!(found[3], "user/FAST/Scripts/b.cs");
    assert_eq!(found[5], "");
    // Without a folder the ZIP file gives the name.
    let (found, _) = places("My;mod.zip", &["scripts/a.cs", "more.vl2"], &[]);
    assert_eq!(found, ["user/My_mod/scripts/a.cs", "user/My_mod/more.vl2"]);
}

#[test]
fn archives_are_maps_unless_they_are_in_a_mod() {
    let paths = ["one.vl2", "GameData/base/two.VL2", "base/scripts/a.cs"];
    let (found, summary) = places("maps.zip", &paths, &["user/base/ONE.vl2"]);
    assert_eq!(found, ["user/base/ONE.vl2", "user/base/two.VL2", ""]);
    assert_eq!(summary, "Added 2 map packs.");
    let (found, _) = places("maps.zip", &["Mod/one.vl2", "two.vl2"], &[]);
    assert_eq!(found, ["user/Mod/one.vl2", "user/base/two.vl2"]);
}

/// A mod replaces its older version, and nothing may replace the player's maps.
#[test]
fn no_mod_is_called_base() {
    let there = ["user/base/MyMaps.vl2"];
    for name in ["base.zip", "Base.zip", " BASE .zip", "base..zip"] {
        let refusal = sort(name, &["scripts/a.cs"], &there).unwrap_err();
        assert!(refusal.to_string().contains("another name"), "{refusal}");
        let sorted = sort(name, &["scripts/a.cs", "More.vl2"], &there).unwrap();
        assert_eq!(sorted.places, [None, Some("user/base/More.vl2".into())]);
        assert!(sorted.mods.is_empty());
    }
    for folder in ["Base", "base ", "x/BASE."] {
        let script = format!("{folder}/scripts/a.cs");
        assert!(sort("a.zip", &[&script], &there).is_err(), "{folder}");
    }
}

#[test]
fn recordings_never_replace_others() {
    let there = ["user/base/recordings/Demo000.rec"];
    let paths = ["demo000.rec", "more/demo000.rec", "a/b.rec"];
    let (found, summary) = places("some.zip", &paths, &there);
    let expected = ["demo000 (2).rec", "demo000 (3).rec", "b.rec"];
    let expected = expected.map(|name| format!("user/base/recordings/{name}"));
    assert_eq!(found, expected);
    assert_eq!(summary, "Added 3 recordings.");
}

#[test]
fn settings_only_come_alone() {
    let own = "base/prefs/clientPrefs.cs";
    let there = ["user/base/prefs/ClientPrefs.cs"];
    let (found, summary) = places("a.zip", &[own, "Classic/prefs/b.cs"], &there);
    assert_eq!(found, [there[0], "user/Classic/prefs/b.cs"]);
    assert_eq!(summary, "Added the settings.");
    let (found, _) = places("a.zip", &[own, "Fast/scripts/a.cs"], &there);
    assert_eq!(found, ["", "user/Fast/scripts/a.cs"]);
}

#[test]
fn other_things_are_refused() {
    for (name, paths) in [("a.zip", &["readme.txt"][..]), ("b.zip", &[])] {
        let refusal = sort(name, paths, &[]).unwrap_err().to_string();
        assert!(refusal.starts_with(name), "{refusal}");
    }
    let folder = Folder::new("refused");
    let bad = folder.put("bad", b"nothing of the kind");
    for name in ["a.rec", "a.vl2", "a.txt"] {
        let mut parcel = Parcel::new(name);
        parcel.add(name, File::open(&bad).unwrap()).unwrap();
        assert!(parcel.sort(&[]).is_err(), "{name}");
    }
    let mut parcel = Parcel::new("a.zip");
    assert!(parcel.add("a.zip", File::open(&bad).unwrap()).is_err());
}

#[test]
fn the_shelf_has_what_was_brought() {
    let folder = Folder::new("shelf");
    folder.put("game/base/base.vl2", &zip(&["missions/Here.mis"]));
    folder.put("game/Classic/scripts/a.cs", b"four");
    folder.put("user/base/prefs/clientPrefs.cs", b"$pref::a = 1;");
    folder.put("user/Classic/prefs/clientPrefs.cs", b"$pref::a = 2;");
    folder.put("user/base/recordings/bad.rec", b"bad");
    folder.put(
        "user/base/Pack.vl2",
        &zip(&["missions/a.mis", "missions/b.mis"]),
    );
    folder.put("user/Fast/scripts/a.cs", b"seven..");
    let [game, user] = ["game", "user"].map(|name| folder.0.join(name));
    let things = shelf::list(&game, &user).unwrap();
    let things: Vec<_> = things
        .iter()
        .map(|t| (t.sort, &*t.name, t.works, t.own, &*t.about))
        .collect();
    assert_eq!(
        things,
        [
            (
                Sort::Recording,
                "bad",
                false,
                true,
                "not a Tribes 2 recording"
            ),
            (Sort::Maps, "Pack", true, true, "2 maps"),
            (Sort::Mod, "Classic", true, false, "came with the game"),
            (Sort::Mod, "Fast", true, true, ""),
        ]
    );

    // The settings fit into an empty folder again.
    let file = folder.put("settings.zip", &shelf::settings(&user).unwrap());
    let mut parcel = Parcel::new("s.zip");
    parcel.add("s.zip", File::open(&file).unwrap()).unwrap();
    let sorted = parcel.sort(&[]).unwrap();
    let files = [
        "user/base/prefs/clientPrefs.cs",
        "user/Classic/prefs/clientPrefs.cs",
    ];
    assert_eq!(sorted.places, files.map(|path| Some(path.to_string())));
    let mut data = Vec::<u8>::new();
    for i in 0..files.len() {
        let mut add = |part: &[u8]| {
            data.extend(part);
            Ok(())
        };
        parcel.copy(i, &mut add).unwrap();
    }
    assert_eq!(data, b"$pref::a = 1;$pref::a = 2;");
}

/// Real recordings and map packs of a player.
#[test]
#[ignore = "requires the local installer"]
fn real_recordings_say_which_map_they_need() {
    let Some(tapes) = std::env::var_os("TRIBES_RECORDINGS") else {
        return println!("skipped: TRIBES_RECORDINGS isn't set");
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let installer = root.join("original/tribes2gsi.exe");
    let game = tribes_engine::install::game_data(&installer, &root.join("cache")).unwrap();
    let user = Folder::new("real");
    fs::create_dir_all(user.0.join("base")).unwrap();
    std::os::unix::fs::symlink(tapes, user.0.join("base/recordings")).unwrap();
    let start = std::time::Instant::now();
    let things = shelf::list(&game, &user.0).unwrap();
    let tapes = things.iter().filter(|t| t.sort == Sort::Recording);
    let (good, bad): (Vec<_>, Vec<_>) = tapes.partition(|tape| tape.works);
    println!(
        "{} can be watched, {} not, {:?}",
        good.len(),
        bad.len(),
        start.elapsed()
    );
    assert!(!good.is_empty());
    assert!(bad.iter().all(|tape| tape.about.contains("needs the map")));
}
