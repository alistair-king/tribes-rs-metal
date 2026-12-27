use super::*;
use crate::engine::{boot, install, vfs::Vfs};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

mod bases;
mod bots;
mod effects;
mod interface;
mod login;
mod menu;
mod mirror;
mod modes;
mod mods;
mod net;
mod play;
mod recorder;
mod scene;
mod sound;
mod speed;
mod traces;
mod turrets;
mod vehicles;
mod weapons;

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn folder(name: &str) -> Folder {
    // Tests run side by side in one process, and names can repeat.
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let own = (std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let dir = std::env::temp_dir().join(format!("tribes-sim-{name}-{}-{}", own.0, own.1));
    std::fs::create_dir_all(dir.join("game/base/scripts")).unwrap();
    Folder(dir)
}
fn machine(name: &str) -> (Vm<Sim>, Folder) {
    let dir = folder(name);
    let files = Vfs::open(&dir.0.join("game"), &dir.0.join("user")).unwrap();
    let mut vm = Vm::new(Sim::default(), files);
    vm.platform = &crate::mac::Mac;
    vm.start_sim();
    (vm, dir)
}
/// Run each piece of code in turn and compare what it returns.
fn check(vm: &mut Vm<Sim>, table: &[(&str, &str)]) {
    for (code, expected) in table {
        let code = format!("function test() {{ {code} return \"\"; }} return test();");
        let result = vm.eval_text(&code);
        assert_eq!(&*result, *expected, "{code}\n{:?}", vm.console.back());
    }
}
fn complaints(vm: &Vm<Sim>) -> Vec<&str> {
    let lines = vm.console.iter().filter(|(level, _)| *level != Level::Info);
    lines.map(|(_, text)| &**text).collect()
}

/// The expected text came from running the original executable's own code.
#[test]
fn fields_convert_like_the_original() {
    for (kind, given, expected) in [
        (Kind::Bool, "TRUE", "1"),
        (Kind::Bool, "yes", "0"),
        (Kind::Bool, "0.5", "1"),
        (Kind::Bool, "-1", "1"),
        (Kind::Int, "3.9", "3"),
        (Kind::Int, "1e3", "1"),
        (Kind::Int, "0x10", "0"),
        (Kind::Float, "1234567", "1.23457e+06"),
        (Kind::Float, ".5", "0.5"),
        (Kind::Float, "abc", "0"),
        (Kind::Color8, "1 2 3", "1 2 3 255"),
        (Kind::Color8, "300 -1 0 0", "44 255 0 0"),
        (
            Kind::Color,
            "1 0.5 0.25",
            "1.000000 0.500000 0.250000 1.000000",
        ),
        (
            Kind::Color,
            "2 -1 0 0",
            "2.000000 -1.000000 0.000000 0.000000",
        ),
        (Kind::Int2, "1.5 2", "1 0"),
        (Kind::Int2, "5", "5 0"),
        (Kind::Fixed2, "5", "5.000000 0.000000"),
        (Kind::Float3, "1000000 2 3", "1e+06 2 3"),
        (Kind::Float3, "1.5 2", "1.5 2 0"),
        (Kind::Float3, "", "0 0 0"),
        (Kind::Int4, "1 2", "1 2 0 0"),
        (Kind::Ints, "1 2 3 4 5", "1 2 3 4 5"),
        (
            Kind::Box,
            "0 0 0 1 0 0 0 2 0 0 0 1",
            "0.0000000 0.0000000 0.0000000 1.0000000 0.0000000 0.0000000 \
             0.0000000 2.0000000 0.0000000 0.0000000 0.0000000 1.0000000",
        ),
        (Kind::Rotation, "", "1 0 0 0"),
        (Kind::Rotation, "0 0 1 90", "0 0 1 90"),
        (Kind::Rotation, "0 0 1 180", "0 0 1 180"),
        (Kind::Rotation, "1 0 0 180", "1 0 0 180"),
        (Kind::Rotation, "0 0 1 -90", "0 0 -1 90"),
        (Kind::Rotation, "0 0 1 270", "0 0 -1 90"),
        // Not unit vectors, so the original turns by another angle.
        (Kind::Rotation, "0 0 2 45", "0 0 1 99.8793"),
        (
            Kind::Rotation,
            "1 1 1 30",
            "0.57735 0.57735 0.57735 53.2678",
        ),
        (
            Kind::Rotation,
            "0.5 0 0.5 77.3492",
            "0.707107 0 0.707107 52.4463",
        ),
    ] {
        let text = kind.print(&kind.parse(given, &[]));
        // The sign of zero and the last digit depend on the processor.
        let close = |a: &str, b: &str| match (a.parse::<f64>(), b.parse::<f64>()) {
            (Ok(a), Ok(b)) => (a - b).abs() <= 1e-4 * b.abs().max(0.01),
            _ => a == b,
        };
        let same = text.split(' ').count() == expected.split(' ').count()
            && text
                .split(' ')
                .zip(expected.split(' '))
                .all(|(a, b)| close(a, b));
        assert!(same, "{kind:?} {given:?}: {text} instead of {expected}");
    }
}

#[test]
fn built_in_fields_have_the_original_defaults() {
    let (mut vm, _dir) = machine("fields");
    vm.eval_text(
        "datablock ItemData(A) { lightType = \"pulsinglight\"; custom = 7; mass = 2; };
         datablock ItemData(B : A) {};",
    );
    vm.eval_text(
        "datablock ItemData(A) { lightType = \"pulsinglight\"; custom = 7; mass = 2; };
         datablock ItemData(B) : A { mass = 3; };
         datablock StaticShapeData(C) : A {};
         datablock ShapeBaseImageData(Image) { stateName[2] = \"Fire\"; item = B; };",
    );
    check(
        &mut vm,
        &[
            (
                "return A.friction SPC A.gravityMod SPC A.lightTime;",
                "0 1 1000",
            ),
            ("return A.pickUpName;", "an item"),
            // A subclass can change an inherited default.
            ("return A.density SPC C.density;", "2 1"),
            ("return A.lightType;", "PulsingLight"),
            // A parent of another class only passes on added fields.
            (
                "return B.lightType SPC B.mass SPC B.custom;",
                "PulsingLight 3 7",
            ),
            ("return C.mass SPC C.custom;", "1 7"),
            // An array needs an index that fits. Added fields join it.
            (
                "return Image.stateName[2] @ Image.stateName @ Image.stateName[99];",
                "Fire",
            ),
            ("A.list[1, 2] = 5; return A.list1_2;", "5"),
            (
                "A.className = \"\"; return A.friction[0] @ A.friction[1];",
                "0",
            ),
            ("return A.getClassName() SPC B.getName();", "ItemData B"),
        ],
    );
    // Declaring it again keeps the ID. Another class is refused.
    let id = vm.host.find("B");
    vm.eval_text("datablock ItemData(B) { friction = 4; }; datablock TurretData(B) {};");
    assert_eq!(vm.host.find("B"), id);
    check(&mut vm, &[("return B.friction SPC B.mass;", "4 3")]);
    assert!(complaints(&vm).last().unwrap().contains("different class"));
    vm.eval_text("new Nothing(X) {}; datablock SimGroup(X) {}; new RemoteCommandEvent(X) {};");
    check(&mut vm, &[("return isObject(X);", "0")]);
    vm.eval_text("deleteDataBlocks();");
    check(
        &mut vm,
        &[("return isObject(A) + DataBlockGroup.getCount();", "0")],
    );
}

#[test]
fn groups_own_their_members() {
    let (mut vm, _dir) = machine("groups");
    vm.eval_text(
        "new SimGroup(MissionGroup) {
            new SimGroup(Teams) { new ScriptObject(team1) { tag = 1; }; };
            new SimSet(Loose);
         };
         $instantGroup = Teams;
         new ScriptObject(late) {};
         Loose.add(team1, late, late, nobody);",
    );
    check(
        &mut vm,
        &[
            ("return nameToID(\"MissionGroup/Teams/team1\") == team1.getId();", "1"),
            ("return nameToID(MissionGroup.getId() @ \"/Teams\") == Teams.getId();", "1"),
            ("return nameToID(\"MissionGroup/nobody\") SPC nameToID(\"\");", "-1 -1"),
            ("return Teams.getCount() SPC Loose.getCount();", "2 2"),
            ("return late.getGroup() == Teams.getId();", "1"),
            ("return Loose.getObject(0).tag SPC Loose.getObject(9);", "1 -1"),
            // A set only lists objects. A group takes them from their old one.
            ("Loose.remove(late); return isObject(late) SPC Loose.getCount();", "1 1"),
            ("MissionGroup.add(late); return Teams.getCount() SPC late.getGroup().getName();", "1 MissionGroup"),
            ("MissionGroup.bringToFront(late); return MissionGroup.getObject(0).getName();", "late"),
            ("Teams.delete(); return isObject(team1) SPC Loose.getCount();", "0 0"),
            // The newest of several objects with one name is found.
            ("%a = new SimSet(Twin); %b = new SimSet(Twin); %c = Twin.getId() == %b; %b.delete(); return %c SPC (Twin.getId() == %a);", "1 1"),
            ("Twin.setName(Other); return isObject(Twin) SPC isObject(Other);", "0 1"),
            ("RootGroup.delete(); return isObject(MissionGroup);", "1"),
        ],
    );
}

#[test]
fn classes_and_callbacks_follow_the_original() {
    let (mut vm, _dir) = machine("callbacks");
    vm.eval_text(
        "function Armor::onAdd(%data, %obj) { $log = $log @ \"add\" @ %obj.getId() - $first; }
         function Armor::onNewDataBlock(%data, %obj) { $log = $log @ \"new \"; }
         function Armor::onRemove(%data, %obj) { $log = $log @ \" remove \" @ isObject(%obj); }
         function GameBaseData::kind(%data) { return \"base\"; }
         function Armor::kind(%data) { return \"armor \" @ Parent::kind(%data); }
         function Light::kind(%data) { return \"light \" @ Parent::kind(%data); }
         function CTFGame::name(%game) { return \"ctf \" @ Parent::name(%game); }
         function DefaultGame::name(%game) { return \"default\"; }
         function Game::name(%game) { return \"wrong\"; }
         datablock PlayerData(Light) { className = Armor; };
         datablock PlayerData(Plain) {};
         new ScriptObject(Game) { class = CTFGame; superClass = DefaultGame; };
         $first = new Player(P) { dataBlock = Light; };
         new Camera(NoData) {};",
    );
    check(
        &mut vm,
        &[
            ("return Light.kind();", "light armor base"),
            (
                "return Plain.kind() SPC Plain.className;",
                "base PlayerData",
            ),
            // The object's name is not a namespace for a ScriptObject.
            ("return Game.name();", "ctf default"),
            (
                "return P.getDataBlock().getName() SPC P.dataBlock;",
                "Light Light",
            ),
            // Nothing in the world exists without its datablock.
            ("return isObject(NoData);", "0"),
            (
                "return P.getType() & $TypeMasks::PlayerObjectType;",
                "16384",
            ),
            (
                "P.setDataBlock(Plain); P.setDataBlock(Light); P.delete(); return isObject(P);",
                "0",
            ),
        ],
    );
    assert!(
        vm.global("log").starts_with("new add"),
        "{}",
        vm.global("log")
    );
    assert!(
        vm.global("log").ends_with("new  remove 1"),
        "{}",
        vm.global("log")
    );
    // A namespace keeps its first parent.
    vm.eval_text("new ScriptObject() { class = CTFGame; superClass = OtherGame; };");
    assert!(complaints(&vm)
        .last()
        .unwrap()
        .contains("re-link namespace"));
    check(&mut vm, &[("return Game.name();", "ctf default")]);
}

#[test]
fn transforms_use_radians() {
    let (mut vm, _dir) = machine("transforms");
    check(
        &mut vm,
        &[
            ("new TSStatic(S) { position = \"1 2 3\"; rotation = \"0 0 1 90\"; }; return S.getTransform();", "1 2 3 0 0 1 1.5708"),
            ("S.setTransform(\"4 5 6 0 0 1 3.14159265\"); return S.rotation SPC S.getPosition();", "0 0 1 180 4 5 6"),
            // Without an angle only the position changes.
            ("S.setTransform(\"7 8 9\"); return S.rotation SPC S.getPosition();", "0 0 1 180 7 8 9"),
        ],
    );
}

#[test]
fn events_run_in_order() {
    let (mut vm, _dir) = machine("events");
    vm.eval_text(
        "function note(%a, %b) { $log = $log @ %a @ %b @ getSimTime() @ \" \"; }
         function again() { note(x); if (getSimTime() < 60) schedule(20, 0, again); }
         function ScriptObject::hello(%this, %a) { note(%this.tag, %a); }
         new ScriptObject(A) { tag = m; };
         new ScriptObject(B) { tag = n; };
         schedule(30, 0, note, c);
         schedule(10, 0, \"note\", a, 1);
         schedule(10, 0, note, b);
         A.schedule(15, hello, h);
         B.schedule(15, hello, h);
         $late = B.schedule(500, hello, h);
         $gone = schedule(20, 0, note, gone);
         schedule(0, nobody, note, never);
         schedule(40, 0, again);
         cancel($gone);
         $pending = isEventPending($late) @ isEventPending($gone);
         B.delete();
         $pending = $pending @ isEventPending($late);",
    );
    vm.advance(32);
    assert_eq!(&*vm.global("log"), "a110 b10 mh15 c30 ");
    vm.advance(68);
    assert_eq!(&*vm.global("log"), "a110 b10 mh15 c30 x40 x60 ");
    assert_eq!(&*vm.global("pending"), "100");
    assert_eq!(vm.host.time, 100);
}

/// Calls that schedule themselves at once must not stop the game. What is left
/// comes later, in the same order.
#[test]
fn endless_events_leave_time_for_others() {
    let (mut vm, _dir) = machine("endless");
    vm.eval_text(
        "function again() { $n++; schedule(0, 0, again); }
         function count(%i) { $sorted = $sorted && %i == $next; $next = %i + 1; }
         function later() { $later = getSimTime(); }
         $sorted = true; $next = 0;
         again(); schedule(40, 0, later);",
    );
    vm.advance(32);
    assert_eq!(vm.host.time, 32);
    let first = to_int(&vm.global("n"));
    assert!(first > 1000, "{first}");
    for _ in 0..3 {
        vm.advance(32);
    }
    assert_eq!(vm.host.time, 128);
    assert!(to_int(&vm.global("n")) > first);
    assert!(to_int(&vm.global("later")) >= 40);
    let told = vm.console.iter();
    let told = told.filter(|(_, line)| line.contains("ran again"));
    assert_eq!(told.count(), 1);

    let (mut vm, _dir) = machine("many");
    vm.eval_text(
        "function count(%i) { $sorted = $sorted && %i == $next; $next = %i + 1; }
         $sorted = true; $next = 0;
         for ($i = 0; $i < 25000; $i++) schedule(0, 0, count, $i);",
    );
    for _ in 0..3 {
        vm.advance(32);
    }
    assert_eq!(&*vm.global("next"), "25000");
    assert_eq!(&*vm.global("sorted"), "1");
}

#[test]
fn file_objects_read_and_write() {
    let (mut vm, dir) = machine("files");
    check(
        &mut vm,
        &[
            ("%f = new FileObject(F); %f.openForWrite(\"prefs/a.txt\"); F.writeLine(\"one\"); F.writeLine(\"\"); F.writeLine(\"three\"); F.close(); return F.isEOF();", "1"),
            ("F.openForAppend(\"prefs/a.txt\"); F.writeLine(\"four\"); F.delete(); return isObject(F);", "0"),
            ("new FileObject(F); return F.openForRead(\"prefs/none.txt\") @ F.openForWrite(\"../a.txt\");", "00"),
            ("F.openForRead(\"prefs/a.txt\"); while (!F.isEOF()) %t = %t @ F.readLine() @ \",\"; return %t;", "one,,three,four,"),
        ],
    );
    assert!(dir.0.join("user/base/prefs/a.txt").is_file());
}

fn installed() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    install::game_data(Path::new(crate::INSTALLER), &root.join("cache")).unwrap()
}
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}
fn serve(user: &Folder, mission: &str, kind: &str, more: &[&str]) -> Vm<Sim> {
    // A dedicated server refuses training missions, so start those by hand.
    let training = kind == "SinglePlayer";
    let mut args = vec!["-dedicated", "-nologin", "-mission", mission, kind];
    if training {
        args = vec!["-con", "-nologin", "-con"];
    }
    args.extend(more);
    let mut vm = boot::boot(&crate::mac::Mac, &installed(), &user.0.join("user"), &args).unwrap();
    if training {
        vm.set_global("HostGameType", kind);
        vm.call("CreateServer", &[mission.into(), kind.into()]);
    }
    boot::run(&mut vm, 100);
    vm
}

/// Calls that stock scripts make and the original does not have either.
const STOCK_MISTAKES: [&str; 3] = [
    "simgroup.findnexus",
    "waterblock.getdatablock",
    "tsstatic.getdatablock",
];

/// The game modes named at the top of a mission file.
fn modes(text: &str) -> Vec<String> {
    let line = text.lines().find_map(|line| {
        let (label, modes) = line.split_once('=')?;
        label.contains("MissionTypes").then_some(modes)
    });
    let modes = line.unwrap_or_default().split_whitespace();
    modes.map(String::from).collect()
}

/// Every mission with each mode it names.
fn missions(vm: &mut Vm<Sim>) -> Vec<(String, String)> {
    let mut paths: Vec<_> = vm.files.find_first("missions/*.mis").into_iter().collect();
    while let Some(path) = vm.files.find_next() {
        paths.push(path);
    }
    let mut found = Vec::new();
    for path in paths {
        let text = crate::engine::vm::from_bytes(&vm.files.read(&path).unwrap());
        let name = Path::new(&path).file_stem().unwrap().to_str().unwrap();
        found.extend(modes(&text).into_iter().map(|mode| (name.to_owned(), mode)));
    }
    found
}

/// Load every mission in every mode it names, as a dedicated server does.
fn load_all_missions(mods: &[&str], expected: usize) {
    let dir = folder(&format!("missions{}", mods.concat()));
    let mut vm = serve(&dir, "Katabatic", "CTF", mods);
    let first = mods.last().unwrap_or(&"base");
    assert!(vm.files.mods().starts_with(first), "{}", vm.files.mods());
    let missions = missions(&mut vm);
    drop(vm);

    let next = std::sync::atomic::AtomicUsize::new(0);
    let problems = std::sync::Mutex::new(Vec::new());
    let missing = std::sync::Mutex::new(BTreeMap::<String, u32>::new());
    std::thread::scope(|scope| {
        for worker in 0..4 {
            let (next, problems, missing, missions) = (&next, &problems, &missing, &missions);
            let dir = folder(&format!("missions{}{worker}", mods.concat()));
            scope.spawn(move || loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((name, mode)) = missions.get(i) else {
                    break;
                };
                let vm = serve(&dir, name, mode, mods);
                let loaded = vm.global("CurrentMission").eq_ignore_ascii_case(name)
                    && vm.global("CurrentMissionType").eq_ignore_ascii_case(mode)
                    && &*vm.global("missionRunning") == "1"
                    && vm.host.find("MissionGroup").is_some();
                let mut unknown = vm.coverage();
                unknown.retain(|(call, _, known)| !known && !STOCK_MISTAKES.contains(call));
                if !loaded || !unknown.is_empty() {
                    let line = format!("{name} {mode}: loaded {loaded}, {unknown:?}");
                    problems.lock().unwrap().push(line);
                }
                let mut missing = missing.lock().unwrap();
                for (call, count, _) in vm.coverage() {
                    *missing.entry(call.into()).or_default() += count;
                }
            });
        }
    });
    let mut missing: Vec<_> = missing.into_inner().unwrap().into_iter().collect();
    missing.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (call, count) in missing {
        println!("{count:6} {call}");
    }
    let mut problems = problems.into_inner().unwrap();
    problems.sort();
    assert_eq!(problems, [""; 0]);
    assert_eq!(missions.len(), expected);
}
#[test]
#[ignore = "requires the local installer"]
fn every_stock_mission_loads_in_every_mode() {
    load_all_missions(&[], 133);
}
#[test]
#[ignore = "requires the local installer"]
fn every_mission_loads_with_classic() {
    load_all_missions(&["-mod", "Classic"], 133);
}

/// One object as written in a mission file.
#[derive(Debug, Default)]
struct Written {
    class: String,
    name: String,
    /// Name, index in brackets, value.
    fields: Vec<(String, String, String)>,
}
/// Mission files are regular enough to read line by line, which checks the
/// interpreter against something that shares none of its code.
fn written(text: &str) -> Vec<Written> {
    let mut found = Vec::<Written>::new();
    let mut open = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with("//") {
            continue;
        }
        if let Some((class, rest)) = line.strip_prefix("new ").and_then(|l| l.split_once('(')) {
            open.push(found.len());
            found.push(Written {
                class: class.into(),
                name: rest.split(')').next().unwrap().trim_matches('"').into(),
                fields: Vec::new(),
            });
        } else if line.starts_with('}') {
            open.pop();
        } else if let (Some((name, value)), Some(object)) = (line.split_once(" = \""), open.last())
        {
            let value = value.rsplit_once("\";").unwrap().0;
            let (name, index) = name.split_once('[').unwrap_or((name, ""));
            let (name, index) = (name.trim(), index.trim_end_matches(']'));
            let fields = &mut found[*object].fields;
            fields.retain(|(other, i, _)| !other.eq_ignore_ascii_case(name) || i != index);
            fields.push((name.into(), index.into(), value.into()));
        }
    }
    found
}
fn members(vm: &Vm<Sim>, id: u32, found: &mut Vec<u32>) {
    found.push(id);
    for id in &vm.host.get(id).unwrap().members {
        members(vm, *id, found);
    }
}
/// The same number to six digits, the same turn, or the same text.
fn equal(kind: Option<Kind>, file: &str, game: &str) -> bool {
    let numbers = |text: &str| -> Option<Vec<f32>> {
        text.split_whitespace().map(|w| w.parse().ok()).collect()
    };
    let (Some(a), Some(b)) = (numbers(file), numbers(game)) else {
        return file.eq_ignore_ascii_case(game) || kind == Some(Kind::Bool);
    };
    if let (Some(Kind::Rotation), [x, y, z, angle], [i, j, k, turn]) = (kind, &a[..], &b[..]) {
        let direction = x * i + y * j + z * k;
        let angle = if direction < 0. { -angle } else { *angle };
        let apart = (angle - turn).rem_euclid(360.);
        return apart.min(360. - apart) < 0.1;
    }
    // Some saved missions contain `nan`, or more numbers than the field holds.
    let same = |(a, b): (&f32, &f32)| a.is_nan() || (a - b).abs() <= 1e-5 * a.abs().max(0.1);
    a.is_empty() == b.is_empty() && a.iter().zip(&b).all(same)
}

#[test]
#[ignore = "requires the local installer"]
fn missions_load_exactly_as_written() {
    let dir = folder("written");
    let mut vm = serve(&dir, "Katabatic", "CTF", &["-mod", "Classic"]);
    let mut paths: Vec<_> = vm.files.find_first("missions/*.mis").into_iter().collect();
    while let Some(path) = vm.files.find_next() {
        paths.push(path);
    }
    // Scripts change some fields as objects appear. Leave those out.
    let mut quiet = String::from("package Quiet {");
    let mut scripts: Vec<_> = vm.files.find_first("scripts/*.cs").into_iter().collect();
    while let Some(path) = vm.files.find_next() {
        scripts.push(path);
    }
    let mut seen = std::collections::BTreeSet::new();
    for path in scripts {
        let text = crate::engine::vm::from_bytes(&vm.files.read(&path).unwrap());
        for line in text.to_ascii_lowercase().lines() {
            let name = line
                .strip_prefix("function ")
                .and_then(|l| l.split('(').next());
            if let Some(name) = name.filter(|n| n.trim().ends_with("::onadd")) {
                if seen.insert(name.trim().to_owned()) {
                    quiet += &format!("function {name}() {{}} ");
                }
            }
        }
    }
    vm.eval_text(&(quiet + "}; activatePackage(Quiet);"));
    let (mut objects, mut fields, mut wrong) = (0, 0, Vec::new());
    for path in &paths {
        let text = crate::engine::vm::from_bytes(&vm.files.read(path).unwrap());
        let written = written(&text);
        vm.eval_text("MissionGroup.delete(); $instantGroup = RootGroup;");
        assert!(vm.exec(path, false), "{path}");
        let mut ids = Vec::new();
        members(&vm, vm.host.find("MissionGroup").unwrap(), &mut ids);
        let mut ids = ids.into_iter().peekable();
        for expected in &written {
            let same = |id: &u32| {
                vm.host
                    .class(*id)
                    .name
                    .eq_ignore_ascii_case(&expected.class)
                    && *vm.host.get(*id).unwrap().name == *expected.name
            };
            let Some(id) = ids.next_if(same) else {
                wrong.push(format!("{path}: no {} {}", expected.class, expected.name));
                continue;
            };
            objects += 1;
            for (name, index, value) in &expected.fields {
                fields += 1;
                let key = name.to_ascii_lowercase();
                let kind = vm.host.class(id).field(&key).map(|f| f.kind);
                let found = vm.host.text_at(id, &key, index);
                if !equal(kind, value, &found) {
                    wrong.push(format!(
                        "{path}: {}.{name} {value:?} became {found:?}",
                        expected.class
                    ));
                }
            }
        }
        if ids.next().is_some() {
            wrong.push(format!("{path}: extra objects"));
        }
    }
    println!(
        "{} missions, {objects} objects, {fields} fields",
        paths.len()
    );
    assert_eq!(wrong, [""; 0]);
}

/// The two mods that need only objects, packages and timers.
#[test]
#[ignore = "requires the local installer"]
fn tweak_and_timer_mods_work() {
    let mods = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mods");
    let dir = folder("mods");
    for name in ["tweak", "timer"] {
        copy(&mods.join(name), &dir.0.join("user").join(name));
    }
    let mut vm = serve(&dir, "Katabatic", "CTF", &["-mod", "tweak"]);
    check(
        &mut vm,
        &[
            ("return DiscProjectile.dryVelocity;", "180"),
            ("return DiscProjectile.explosion;", "DiscExplosion"),
            ("return Game.getServerStatusString();", "tweaked"),
        ],
    );
    let mut vm = serve(&dir, "Katabatic", "CTF", &["-mod", "timer"]);
    check(
        &mut vm,
        &[("return Game.pulses SPC Game.class;", "0 CTFGame")],
    );
    boot::run(&mut vm, 90_000);
    check(
        &mut vm,
        &[("return Game.pulses SPC Game.lastPulse;", "1 first 2.5")],
    );
    boot::run(&mut vm, 1_100);
    check(
        &mut vm,
        &[("return Game.pulses SPC Game.lastPulse;", "3 again 0")],
    );
}
