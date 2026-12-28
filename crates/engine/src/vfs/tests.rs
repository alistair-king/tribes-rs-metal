use super::*;
use std::fs;

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("tribes-vfs-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn put(&self, path: &str, bytes: &[u8]) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    fn open(&self) -> Vfs {
        Vfs::open(&self.0.join("game"), &self.0.join("user")).unwrap()
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn text(vfs: &Vfs, path: &str) -> String {
    String::from_utf8(vfs.read(path).unwrap()).unwrap()
}
fn find(vfs: &mut Vfs, pattern: &str) -> Vec<String> {
    let mut found: Vec<_> = vfs.find_first(pattern).into_iter().collect();
    while let Some(name) = vfs.find_next() {
        found.push(name);
    }
    found
}

#[test]
fn each_layer_hides_the_ones_below() {
    let dir = Folder::new("layers");
    let zip = |body: &[u8]| archive::store(&[("Scripts\\A.cs", body), ("only.cs", body)]);
    dir.put("game/base/scripts.vl2", &zip(b"1"));
    let mut vfs = dir.open();
    assert_eq!(text(&vfs, "scripts/a.cs"), "1");
    for (path, bytes, expected) in [
        ("game/base/ZZ_patch.vl2", zip(b"2"), "2"),
        ("game/base/scripts/a.cs", b"3".to_vec(), "3"),
        ("user/base/extra.vl2", zip(b"4"), "4"),
        ("user/base/scripts/a.cs", b"5".to_vec(), "5"),
    ] {
        dir.put(path, &bytes);
        vfs.refresh();
        assert_eq!(text(&vfs, "SCRIPTS\\a.CS"), expected, "{path}");
    }
    for (path, bytes, expected) in [
        ("game/Low/scripts/a.cs", b"6".to_vec(), "6"),
        ("game/High/scripts/a.cs", b"7".to_vec(), "7"),
        ("user/high/pack.VL2", zip(b"8"), "8"),
    ] {
        dir.put(path, &bytes);
        let mods = if path.contains("Low") {
            "low"
        } else {
            "HIGH;low"
        };
        vfs.set_mods(mods).unwrap();
        assert_eq!(text(&vfs, "scripts/a.cs"), expected, "{path}");
    }
    assert!(vfs.mods().eq_ignore_ascii_case("high;low;base"));
    vfs.set_mods("base").unwrap();
    assert_eq!(text(&vfs, "scripts/a.cs"), "5");
    assert!(vfs.problems.is_empty());
}

#[test]
fn searches_cover_all_layers_and_keep_the_original_spelling() {
    let dir = Folder::new("search");
    let zip = archive::store(&[("scripts/CTFGame.cs", b""), ("scripts/weapons/x.cs", b"")]);
    dir.put("game/base/scripts.vl2", &zip);
    dir.put("user/Arena/scripts/ArenaGame.cs", b"");
    let mut vfs = dir.open();
    assert_eq!(find(&mut vfs, "scripts/*Game.cs"), ["scripts/CTFGame.cs"]);
    vfs.set_mods("arena").unwrap();
    assert_eq!(
        find(&mut vfs, "SCRIPTS/*game.cs"),
        ["scripts/ArenaGame.cs", "scripts/CTFGame.cs"]
    );
    assert_eq!(find(&mut vfs, "*.cs").len(), 3);
    assert_eq!(find(&mut vfs, "*/?.cs"), ["scripts/weapons/x.cs"]);
    assert!(find(&mut vfs, "missing*").is_empty());
    assert_eq!(vfs.find_next(), None);
}

#[test]
fn wildcards_backtrack() {
    for (pattern, text, expected) in [
        ("*", "", true),
        ("a*b*c", "axxbxxbc", true),
        ("a*b*c", "axxbxxb", false),
        ("*aab", "aaab", true),
        ("a?c", "abc", true),
        ("a?c", "ac", false),
        ("abc", "abcd", false),
        ("", "a", false),
    ] {
        let result = matches(pattern, text);
        assert_eq!(result, expected, "{pattern} {text}");
    }
}

#[test]
fn scripts_cannot_leave_their_folder() {
    let dir = Folder::new("escape");
    dir.put("game/base/a.cs", b"original");
    dir.put("secret.txt", b"secret");
    dir.put("user/base/real.cs", b"");
    let link = dir.0.join("user/base/link");
    std::os::unix::fs::symlink(&dir.0, &link).unwrap();
    let mut vfs = dir.open();
    for path in [
        "../secret.txt",
        "..\\secret.txt",
        "a/../../secret.txt",
        "/etc/hosts",
        "\\etc\\hosts",
        "C:/a.cs",
        "link/secret.txt",
        "",
        "/",
        ".",
    ] {
        assert!(vfs.read(path).is_err(), "read {path}");
        assert!(!vfs.is_file(path), "is_file {path}");
        assert!(!vfs.is_writable(path), "is_writable {path}");
        assert!(vfs.write(path, b"x").is_err(), "write {path}");
        assert!(vfs.remove(path).is_err(), "remove {path}");
    }
    for name in ["..", ".", "../user", "missing", "base/x"] {
        assert!(vfs.set_mods(name).is_err(), "{name}");
    }
    assert_eq!(vfs.mods(), "base");
    assert!(vfs.read_root("../secret.txt").is_err());
    assert_eq!(fs::read(dir.0.join("secret.txt")).unwrap(), b"secret");
}

#[test]
fn writes_go_to_the_first_mod_and_never_touch_the_game() {
    let dir = Folder::new("write");
    dir.put("game/base/prefs/a.cs", b"original");
    dir.put("game/Classic/x.cs", b"");
    let mut vfs = dir.open();
    vfs.write("prefs/a.cs", b"mine").unwrap();
    assert_eq!(text(&vfs, "prefs/A.cs"), "mine");
    vfs.set_mods("classic").unwrap();
    vfs.write("prefs/New.cs", b"classic").unwrap();
    assert!(dir.0.join("user/Classic/prefs/New.cs").is_file());
    assert_eq!(find(&mut vfs, "prefs/n*"), ["prefs/New.cs"]);
    // Only the first mod's own file can be removed.
    assert!(vfs.remove("prefs/a.cs").is_err());
    vfs.set_mods("base").unwrap();
    assert!(!vfs.is_file("prefs/new.cs"));
    vfs.remove("prefs/a.cs").unwrap();
    assert_eq!(text(&vfs, "prefs/a.cs"), "original");
    assert!(vfs.remove("prefs/a.cs").is_err());
    let original = fs::read(dir.0.join("game/base/prefs/a.cs")).unwrap();
    assert_eq!(original, b"original");
}

#[test]
fn a_damaged_archive_is_reported_and_skipped() {
    let dir = Folder::new("damaged");
    dir.put("game/base/good.vl2", &archive::store(&[("a.cs", b"a")]));
    dir.put("user/base/bad.vl2", b"not an archive");
    let mut corrupt = archive::store(&[("b.cs", b"b")]);
    corrupt[34] ^= 1;
    dir.put("user/base/corrupt.vl2", &corrupt);
    let vfs = dir.open();
    assert_eq!(text(&vfs, "a.cs"), "a");
    assert_eq!(vfs.problems.len(), 1, "{:?}", vfs.problems);
    assert!(vfs.problems[0].contains("bad.vl2"));
    assert!(vfs.read("b.cs").is_err());
}

#[test]
#[ignore = "requires the local installer"]
fn installed_game_and_real_mods() {
    let root = Path::new(crate::ROOT);
    let installer = root.join(crate::INSTALLER);
    let game = crate::install::game_data(&installer, &root.join("cache")).unwrap();
    let mut vfs = Vfs::open(&game, &root.join("tests/mods")).unwrap();
    assert!(vfs.problems.is_empty(), "{:?}", vfs.problems);
    let boot = vfs.read_root("console_start.cs").unwrap();
    assert!(boot.windows(16).any(|w| w == b"Tribes 2 startup"));

    let stock = vfs.read("scripts/server.cs").unwrap();
    let modes = find(&mut vfs, "scripts/*Game.cs");
    assert!(modes.contains(&"scripts/CTFGame.cs".into()), "{modes:?}");

    // Classic is a complete mod that the original installer already contains.
    vfs.set_mods("classic").unwrap();
    assert_eq!(vfs.mods(), "Classic;base");
    assert_ne!(vfs.read("scripts/server.cs").unwrap(), stock);
    assert!(vfs.is_file("scripts/supportClassic.cs"));
    assert!(vfs.is_file("missions/katabatic.mis"));

    vfs.set_mods("newmode;railgun").unwrap();
    assert_eq!(vfs.read("scripts/server.cs").unwrap(), stock);
    assert!(vfs.is_file("scripts/weapons/railgun.cs"));
    let with_mod = find(&mut vfs, "scripts/*Game.cs");
    assert_eq!(with_mod.len(), modes.len() + 1);
    assert!(with_mod.contains(&"scripts/ArenaGame.cs".into()));
}

/// The first game has no paths, and its volumes count from when they are mounted.
#[test]
fn files_of_the_first_game_have_bare_names() {
    use crate::first::volume::tests::store;
    let dir = Folder::new("first");
    let volume = store(&[("GUI.cs", b"volume"), ("Main.gui", b"m")]);
    let other = store(&[("gui.cs", b"other"), ("only.cs", b"o")]);
    dir.put("game/base/scripts.vol", &volume);
    dir.put("game/base/missions/Other.vol", &other);
    dir.put("game/base/missions/One.mis", b"one");
    dir.put("game/config/keys.cs", b"keys");
    let mut vfs = dir.open();
    assert!(vfs.is_first());
    assert_eq!(vfs.read("One.mis").unwrap(), b"one");
    assert_eq!(vfs.read("missions\\one.mis").unwrap(), b"one");
    assert_eq!(vfs.read("KEYS.cs").unwrap(), b"keys");
    assert!(!vfs.is_file("gui.cs"));
    vfs.mount_volume("scripts.vol").unwrap();
    vfs.mount_volume("other.vol").unwrap();
    assert_eq!(vfs.read("gui\\main.gui").unwrap(), b"m");
    assert_eq!(vfs.read("gui.cs").unwrap(), b"volume");
    assert_eq!(vfs.count("*.gui"), 1);
    vfs.unmount_volume("scripts.vol");
    assert_eq!(vfs.read("gui.cs").unwrap(), b"other");
    dir.put("user/base/gui.cs", b"mine");
    vfs.refresh();
    assert_eq!(vfs.read("gui.cs").unwrap(), b"mine");
    assert!(vfs.mount_volume("none.vol").is_err());
}
