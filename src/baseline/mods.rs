//! The mods in tests/mods, and why each one fails on the current loader.
use super::*;
use crate::script::Definitions;

/// What goes wrong when a stock file is made to run the mod's scripts, which
/// skips the first problem: nothing ever executes a mod's own files.
enum Gap {
    /// Loading stops with this message.
    Rejected(&'static str),
    /// It loads, but the package never overrides this function.
    PackageIgnored(&'static str, &'static str),
    /// It loads, but only as text. No engine feature can reach this definition.
    Unreachable(&'static str),
}
use Gap::*;

const MODS: [(&str, Gap); 7] = [
    (
        "tweak",
        Rejected("missing or ambiguous datablock discprojectile"),
    ),
    (
        "timer",
        PackageIgnored("defaultgame::missionloaddone", "modPulse"),
    ),
    ("railgun", Unreachable("railgunimage")),
    ("shotgun", PackageIgnored("discimage::onfire", "%shot")),
    ("newmode", Unreachable("arenagame::onclientkilled")),
    (
        "vehicle",
        Rejected("unsupported vehicle explosion mortar_explosion.dts"),
    ),
    ("hud", Unreachable("modcountkill")),
];

fn folder(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/mods")
        .join(name)
}
fn overlay(name: &str, files: &mut Files) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, files: &mut Files, added: &mut Vec<String>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(root, &path, files, added);
            } else {
                let key = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_ascii_lowercase();
                files.insert(key.clone(), std::fs::read(&path).unwrap());
                added.push(key);
            }
        }
    }
    let root = folder(name);
    let mut added = Vec::new();
    walk(&root, &root, files, &mut added);
    assert!(!added.is_empty(), "empty mod {name}");
    added
}

#[test]
#[ignore = "requires the local installer"]
fn mods_fail_for_the_documented_reasons() {
    let (inv, base) = scripts();
    for (name, gap) in MODS {
        // Installed as a player would install it.
        let mut files = base.clone();
        let added = overlay(name, &mut files);
        let defs = Definitions::load(&files).unwrap();
        assert!(
            !defs
                .order
                .iter()
                .any(|f| added.contains(&f.to_ascii_lowercase())),
            "{name} now executes: update its entry"
        );

        let mut forced = base.clone();
        let host = forced.get_mut("scripts/vehicles/vehicle.cs").unwrap();
        for key in &added {
            host.push(b'\n');
            host.extend(&files[key]);
        }
        let result = Settings::from_scripts(&inv, &forced).map(|_| ());
        if let Rejected(reason) = gap {
            assert_eq!(result, Err(reason.into()), "{name}");
            continue;
        }
        assert_eq!(result, Ok(()), "{name}");
        let defs = Definitions::load(&forced).unwrap();
        match gap {
            PackageIgnored(function, marker) => assert!(
                !defs
                    .functions
                    .get(function)
                    .is_some_and(|body| body.iter().any(|token| token == marker)),
                "{name} now overrides {function}: update its entry"
            ),
            Unreachable(symbol) => assert!(
                defs.functions.contains_key(symbol) || defs.survey.blocks.contains_key(symbol),
                "{name}"
            ),
            Rejected(_) => unreachable!(),
        }
    }
}

#[test]
#[ignore = "requires the local installer"]
fn packed_mods_can_be_read_but_not_mounted() {
    let archive = std::env::temp_dir().join(format!("railgun-{}.vl2", std::process::id()));
    let status = std::process::Command::new("/usr/bin/zip")
        .args(["-q", "-r"])
        .arg(&archive)
        .arg("scripts")
        .current_dir(folder("railgun"))
        .status()
        .unwrap();
    assert!(status.success());
    let data = std::fs::read(&archive).unwrap();
    let mounted = Inventory::load(&archive);
    std::fs::remove_file(&archive).unwrap();

    let mut names = Vec::new();
    crate::archive::visit(&data, &mut (1 << 20), |name, _| {
        names.push(name);
        Ok(())
    })
    .unwrap();
    assert!(
        names.contains(&"scripts/weapons/railgun.cs".into()),
        "{names:?}"
    );
    // Inventory only accepts the original installer.
    assert_eq!(mounted.err().unwrap().to_string(), "invalid installer size");
}
