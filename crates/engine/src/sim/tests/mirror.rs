//! Recordings of real matches, played without a window. Set
//! `TRIBES_RECORDINGS` to a folder with `.rec` files.
use super::{
    bases::is_true,
    interface::{click, key as press, number},
    scene::shoot,
    *,
};
use crate::{
    network::{
        packet::Change,
        recording::{self, Block, Recording},
        wire,
    },
    sim::scene::Scene,
};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
};

/// Recordings to play at once.
const THREADS: usize = 6;

pub(super) fn recordings() -> Vec<PathBuf> {
    let Some(folder) = std::env::var_os("TRIBES_RECORDINGS") else {
        println!("skipped: TRIBES_RECORDINGS isn't set");
        return Vec::new();
    };
    let files = std::fs::read_dir(folder).unwrap();
    let files = files.map(|file| file.unwrap().path());
    let is_one = |file: &PathBuf| file.extension().is_some_and(|end| end == "rec");
    let mut files: Vec<_> = files.filter(is_one).collect();
    files.sort();
    files
}
pub(super) fn viewer(user: &Folder) -> Vm<Sim> {
    let warrior = "$pref::Player0 = \"Test\\tHuman Male\\tbeagle\\tMale1\\t1\";
        $pref::Player::Count = 1; $pref::Player::Current = 0;";
    visitor(user, warrior)
}
fn visitor(user: &Folder, warrior: &str) -> Vm<Sim> {
    let prefs = user.0.join("user/base/prefs");
    std::fs::create_dir_all(&prefs).unwrap();
    let text = format!("$pref::AcceptedEULA = true; $pref::SkipIntro = true; {warrior}");
    std::fs::write(prefs.join("clientPrefs.cs"), text).unwrap();
    boot::boot(
        &tribes_mac::Mac,
        &installed(),
        &user.0.join("user"),
        &["-nologin"],
    )
    .unwrap()
}
/// Which objects there should be after some time, going by the messages alone.
fn listed(file: &Path, milliseconds: u32) -> BTreeMap<u32, String> {
    let recording = Recording::open(file).unwrap();
    let wheels = recording::wheels(Vfs::open(&installed(), Path::new("none")).unwrap());
    let (mut link, start) = recording.start(wheels).unwrap();
    let mut objects = BTreeMap::new();
    let mut numbers: Vec<_> = start.all("index").collect();
    let first: Vec<_> = start.all("object").collect();
    let numbers = numbers.split_off(numbers.len() - first.len());
    for (number, object) in numbers.into_iter().zip(first) {
        if let (wire::Value::Number(n), wire::Value::Record(object)) = (number, object) {
            objects.insert(*n as u32, object.class.to_string());
        }
    }
    for block in recording.blocks() {
        let (time, block) = block.unwrap();
        if time >= milliseconds {
            break;
        }
        let Block::Packet(bytes) = block else {
            continue;
        };
        let Some(packet) = link.receive(bytes).unwrap() else {
            continue;
        };
        for (number, change) in packet.objects {
            match change {
                Change::New(object) => {
                    objects.insert(number, object.class.to_string());
                }
                Change::Update(_) => {}
                Change::Delete => {
                    objects.remove(&number);
                }
            }
        }
    }
    objects
}

#[test]
fn commands_reach_the_client_scripts() {
    let (mut vm, _user) = machine("commands");
    vm.eval_text(
        "function clientCmdTell(%a, %b, %c) { $told = detag(%a) @ \"|\" @ %b @ \"|\" @ %c; }",
    );
    let texts = [(5, "Tell"), (9, "%1 has %2 left")];
    let texts = texts.map(|(n, text)| (n, text.into())).into();
    let arg = |value| ("arg", value);
    let text = |text: &str| wire::Value::Text(text.into());
    let event = wire::Record {
        class: "RemoteCommandEvent",
        fields: vec![
            arg(wire::Value::Tag(5)),
            arg(wire::Value::Tag(9)),
            arg(text("a player")),
            arg(wire::Value::Number(3.)),
        ],
    };
    vm.receive_command(&texts, &event, None);
    assert_eq!(&*vm.global("told"), "a player has 3 left|a player|3");
}
/// As servers send what `DefaultGame::missionLoadDone` sets for team 1.
#[test]
fn enemies_are_red() {
    let (mut vm, _user) = machine("colours");
    let ask = |vm: &mut Vm<Sim>, of| vm.eval_text(&format!("return getSensorGroupColor(1, {of});"));
    let send = |vm: &mut Vm<Sim>, of: i32, color| {
        let of = ("of", wire::Value::Number(of.into()));
        let fields = vec![("group", wire::Value::Number(1.)), of, ("color", color)];
        let class = "SensorGroupColorEvent";
        vm.receive_colors(&wire::Record { class, fields });
    };
    assert_eq!(&*ask(&mut vm, 2), "255 0 0 255");
    send(&mut vm, 1, wire::Value::Color([0, 255, 0, 255]));
    send(&mut vm, 2, wire::Value::Color([255; 4]));
    assert_eq!(&*ask(&mut vm, 1), "0 255 0 255");
    assert_eq!(&*ask(&mut vm, 2), "255 255 255 255");
    send(&mut vm, 2, wire::Value::None);
    assert_eq!(&*ask(&mut vm, 2), "255 0 0 255");
}
#[test]
fn the_ground_has_all_its_holes() {
    let (mut vm, _user) = machine("holes");
    vm.eval_text("$ground = new TerrainBlock();");
    let id = vm.global("ground").parse().unwrap();
    for (runs, text) in [(&[223146, 747683, 5][..], "223146 747683 5"), (&[], "")] {
        let mut fields = vec![("runs", wire::Value::Word(runs.len() as u32))];
        fields.extend(runs.iter().map(|n| ("emptySquares", wire::Value::Word(*n))));
        let class = "TerrainBlock";
        let known = Default::default();
        vm.host.fill(id, &wire::Record { class, fields }, &known);
        assert_eq!(&*vm.host.text(id, "emptySquares"), text);
    }
}
#[test]
fn a_received_shot_flies_and_ends_where_the_server_says() {
    let (mut vm, _user) = machine("shot");
    vm.eval_text(
        "datablock LinearProjectileData(Disc) { dryVelocity = 100; lifetimeMS = 5000; };
        $shot = new LinearProjectile() { dataBlock = Disc; };",
    );
    let id = vm.global("shot").parse().unwrap();
    vm.host.mirrored = true;
    let send = |vm: &mut Vm<Sim>, places: &[(&'static str, [f32; 3])], new| {
        let places = places.iter();
        let mut fields: Vec<_> = places
            .map(|(n, at)| (*n, wire::Value::Place(*at)))
            .collect();
        fields.push(("ticks", wire::Value::Number(10.)));
        let class = "LinearProjectile";
        vm.receive_shot(id, &wire::Record { class, fields }, &BTreeMap::new(), new);
    };
    let start = [("position", [0., 0., 50.]), ("direction", [0., 1., 0.])];
    send(&mut vm, &start, true);
    // It is already 320 ms old, and a tick takes it on by 3.2 m.
    assert!((vm.host.position(id)[1] - 32.).abs() < 0.01);
    vm.tick_projectile(id);
    assert!((vm.host.position(id)[1] - 35.2).abs() < 0.01);
    assert!(vm.host.shots[&id].is_flying());
    let end = [("endPoint", [0., 40., 50.]), ("endNormal", [0., -1., 0.])];
    send(&mut vm, &end, false);
    assert_eq!(vm.host.position(id), [0., 40., 50.]);
    assert!(!vm.host.shots[&id].is_flying());
    // Only the server takes it away.
    for _ in 0..500 {
        vm.tick_projectile(id);
    }
    assert!(vm.host.get(id).is_some());
}
/// Servers with the Classic scripts set gravity to -26.9.
#[test]
fn grenades_fall_with_the_gravity_of_the_server() {
    let (mut vm, _user) = machine("grenade-gravity");
    vm.eval_text(
        "datablock GrenadeProjectileData(Shell) { gravityMod = 1.1; lifetimeMS = 9000; };
        $shot = new GrenadeProjectile() { dataBlock = Shell; };",
    );
    let id = vm.global("shot").parse().unwrap();
    vm.host.mirrored = true;
    for (gravity, fall) in [(-20., 10.791), (-26.9, 14.514)] {
        vm.eval_text(&format!("setGravity({gravity});"));
        let fields = vec![
            ("position", wire::Value::Place([0., 0., 500.])),
            ("velocity", wire::Value::Place([50., 0., 0.])),
        ];
        let class = "GrenadeProjectile";
        vm.receive_shot(id, &wire::Record { class, fields }, &BTreeMap::new(), true);
        for _ in 0..50 {
            vm.tick_projectile(id);
        }
        // Speed changes before the place does in every tick.
        let time = 50. * 0.032;
        let low = 500. - fall * time * (time + 0.032) / 2.;
        let [x, _, z] = vm.host.position(id);
        assert!(
            (x - 80.).abs() < 0.01 && (z - low).abs() < 0.01,
            "{x} {z} {low}"
        );
    }
}
#[test]
#[ignore = "requires recordings and the local installer"]
fn recorded_objects_come_and_go_as_listed() {
    let seconds = std::env::var("TRIBES_RECORDING_SECONDS");
    let time = seconds.map_or(60, |n| n.parse::<u32>().unwrap()) * 1000;
    let files = recordings();
    let next = AtomicUsize::new(0);
    // Half of the corrections of each recording are below this.
    let halves = Mutex::new(Vec::new());
    // The same for nine tenths of the messages without a correction.
    let strayed = Mutex::new(Vec::new());
    let play = || {
        while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            let i = files.iter().position(|other| other == file).unwrap();
            let user = folder(&format!("recording{i}"));
            let mut vm = viewer(&user);
            vm.watch(file);
            boot::run(&mut vm, time);
            let shown = vm.mirrored_objects().into_iter();
            let shown: BTreeMap<_, _> = shown.map(|(n, class)| (n, class.to_string())).collect();
            let listed = listed(file, time.div_ceil(boot::TICK) * boot::TICK);
            let report = vm.mirror_report().unwrap();
            let mut off = report.off.clone();
            off.sort_by(f32::total_cmp);
            let at = |part: f32| off.get((off.len() as f32 * part) as usize);
            println!(
                "{i}: {} packets, {} unread {:?}, {} objects, {} corrections: half {:?}, \
                 90% {:?}, most {:?}",
                report.packets,
                report.unread,
                report.fault,
                shown.len(),
                off.len(),
                at(0.5),
                at(0.9),
                off.last(),
            );
            assert_eq!(report.unread, 0, "recording {i}");
            assert_eq!(shown, listed, "recording {i}");
            // Without the terrain of its mission a player falls for ever.
            let mut lines = vm.console.iter();
            if !lines.any(|(_, line)| line.contains("Could not use terrains/")) {
                halves.lock().unwrap().extend(at(0.5));
                let mut far = report.strayed.clone();
                far.sort_by(f32::total_cmp);
                let most = far.get(far.len() * 9 / 10);
                strayed.lock().unwrap().extend(most.copied());
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(play);
        }
    });
    let mut halves = halves.into_inner().unwrap();
    halves.sort_by(f32::total_cmp);
    // Servers only correct a player that something unforeseen happened to, so
    // some remain. The usual one must be nothing.
    if let Some(last) = halves.last() {
        assert!(
            *last < 0.2 && halves[halves.len() / 2] < 0.001,
            "{halves:?}"
        );
    }
    // Players walk where they did on the server, on the same ground. One old
    // recording doesn't say that its gravity was different.
    let mut strayed = strayed.into_inner().unwrap();
    strayed.sort_by(f32::total_cmp);
    if let Some(last) = strayed.last() {
        assert!(
            *last < 0.1 && strayed[strayed.len() * 3 / 4] < 0.001,
            "{strayed:?}"
        );
    }
}

#[test]
#[ignore = "requires the local installer"]
fn watching_needs_no_warrior() {
    let user = folder("no-warrior");
    let mut vm = visitor(&user, "");
    assert!(is_true(&mut vm, "NewWarriorDlg.isAwake()"));
    vm.watch(Path::new("none.rec"));
    assert!(!is_true(&mut vm, "NewWarriorDlg.isAwake()"));
}
#[test]
#[ignore = "requires recordings and the local installer"]
fn a_recording_is_visible() {
    let Some(file) = recordings().into_iter().next() else {
        return;
    };
    let user = folder("recording-visible");
    let mut vm = viewer(&user);
    vm.watch(&file);
    let mut scene = Scene::default();
    for i in 1..=6 {
        boot::run(&mut vm, 10_000);
        shoot(&mut scene, &mut vm, 1., &format!("recording-{i}"));
    }
}
/// The last score of each team that the server sent, by the messages alone.
fn last_scores(recording: &Recording) -> BTreeMap<String, String> {
    let wheels = recording::wheels(Vfs::open(&installed(), Path::new("none")).unwrap());
    let (mut link, start) = recording.start(wheels).unwrap();
    let mut texts = BTreeMap::new();
    let numbered = recording.protocol == 48;
    let mut numbers = start.all("index");
    for (i, text) in start.all("string").enumerate() {
        let number = match numbers.next() {
            Some(wire::Value::Tag(n)) if numbered => *n,
            _ => i as u32,
        };
        if let wire::Value::Text(text) = text {
            texts.insert(number, text.clone());
        }
    }
    let mut scores = BTreeMap::new();
    for block in recording.blocks() {
        let Block::Packet(bytes) = block.unwrap().1 else {
            continue;
        };
        for event in link.receive(bytes).unwrap().iter().flat_map(|p| &p.events) {
            if let Some(number) = event.int("index") {
                let text = event.text("text").unwrap_or_default();
                texts.insert(number as u32, text.into());
            }
            let words = event.all("arg").map(|value| match value {
                wire::Value::Text(text) => text.clone(),
                wire::Value::Number(n) => n.to_string(),
                wire::Value::Tag(n) => texts.get(n).cloned().unwrap_or_default(),
                _ => String::new(),
            });
            let words: Vec<_> = words.collect();
            if let [_, kind, _, team, score, ..] = &words[..] {
                if kind == "MsgTeamScoreIs" {
                    scores.insert(team.clone(), score.clone());
                }
            }
        }
    }
    scores
}

/// From the list to the last second, with the buttons and keys of the screen.
/// Set `TRIBES_WHOLE_RECORDINGS` to play all of each one.
#[test]
#[ignore = "requires recordings and the local installer"]
fn the_recordings_screen_plays_to_the_end() {
    let whole = std::env::var_os("TRIBES_WHOLE_RECORDINGS").is_some();
    let files = recordings();
    let next = AtomicUsize::new(0);
    let play = || {
        while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            let i = files.iter().position(|other| other == file).unwrap();
            let user = folder(&format!("recordings-screen{i}"));
            let mut bytes = std::fs::read(file).unwrap();
            if !whole {
                bytes.truncate(1 << 19);
            }
            let folder = user.0.join("user/base/recordings");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("mine.rec"), &bytes).unwrap();
            let mut vm = viewer(&user);
            vm.eval_text("Canvas.setContent(LaunchGui); Canvas.pushDialog(RecordingsDlg);");
            let row = "getField(RecordingsDlgList.getRowTextById(0), 0)";
            assert_eq!(&*vm.eval_text(&format!("return {row};")), "mine");
            shoot(&mut Scene::default(), &mut vm, 1., "recordings-screen");
            let start = number(&mut vm, "PR_StartDemoBtn.getId()");
            click(&mut vm, start, None);
            assert!(is_true(&mut vm, "isPlayingDemo()"), "recording {i}");
            assert!(!is_true(&mut vm, "Canvas.isCursorOn()"));
            let mut scene = Scene::default();
            scene.draw(&mut vm, 1., [1280., 800.], 0.);
            assert!(!scene.feed.capture_mouse, "recording {i}");
            press(&mut vm, "numpadadd");
            assert_eq!(&*vm.eval_text("return $timeScale;"), "2");
            press(&mut vm, "space");
            assert_eq!(&*vm.eval_text("return $timeScale;"), "0");
            press(&mut vm, "space");
            // Look at the HUD right after each score. The end of the mission may
            // clear it in the same tick.
            vm.eval_text(
                "function look(%type, %text, %team, %score) {
                    $shown[%team] = objectiveHud.teamScore[%team].getValue();
                    if ($shown[%team] != %score) $wrong = $wrong SPC %team SPC %score;
                }
                addMessageCallback('MsgTeamScoreIs', look);",
            );
            while is_true(&mut vm, "isPlayingDemo()") {
                boot::run(&mut vm, 1000);
            }
            assert_eq!(&*vm.global("wrong"), "", "recording {i}");
            let sent = last_scores(&Recording::parse(&bytes).unwrap());
            println!("{i}: {sent:?}");
            for (team, score) in sent {
                let shown = vm.global(&format!("shown{team}"));
                assert_eq!(*shown, score, "recording {i}, team {team}");
            }
            assert!(is_true(&mut vm, "RecordingsDlg.isAwake()"));
            assert!(vm.mirrored_objects().is_empty());
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(play);
        }
    });
}

/// Scripts that a message in the recording calls know that it plays.
#[test]
#[ignore = "requires recordings and the local installer"]
fn scripts_know_the_time_of_a_recording() {
    let Some(file) = recordings().into_iter().next() else {
        return;
    };
    let user = folder("recording-time");
    let mut vm = viewer(&user);
    vm.eval_text(
        "package Listen {
            function clientCmdServerMessage(%type, %text, %a, %b, %c, %d, %e, %f, %g) {
                $calls++;
                $playing += isPlayingDemo();
                $sorted = $sorted && getDemoCurrentTime() >= $time;
                $time = getDemoCurrentTime();
                startRecord(\"recordings/never.rec\");
                $recording += isRecordingDemo();
                parent::clientCmdServerMessage(%type, %text, %a, %b, %c, %d, %e, %f, %g);
            }
            function demoPlaybackComplete() { $after = isPlayingDemo(); }
         };
         activatePackage(Listen); $sorted = true; $recording = 0;",
    );
    vm.play_recording(&std::fs::read(file).unwrap()).unwrap();
    while vm.host.mirrored && to_int(&vm.global("calls")) < 20 {
        vm.tick();
    }
    let calls = vm.global("calls");
    assert!(to_int(&calls) >= 20);
    assert_eq!(vm.global("playing"), calls);
    assert_eq!(&*vm.global("sorted"), "1");
    assert!(to_int(&vm.global("time")) > 0);
    assert_eq!(&*vm.global("recording"), "0");
    vm.eval_text("stopDemoPlayback();");
    assert_eq!(&*vm.global("after"), "0");
    let now = vm.eval_text("return isPlayingDemo() SPC getDemoCurrentTime();");
    assert_eq!(&*now, "0 0");
}

/// The names of links between datablocks are ours, so each must lead to the
/// right kind of thing. Emitters leave out what is as usual.
#[test]
#[ignore = "requires recordings and the local installer"]
fn recorded_sounds_can_be_heard() {
    let links = [
        ("AudioProfile", "description", "AudioDescription"),
        ("AudioProfile", "effect", "EffectProfile"),
        ("ShapeBaseData", "explosion", "ExplosionData"),
        ("ShapeBaseData", "underwaterExplosion", "ExplosionData"),
        ("ShapeBaseData", "debris", "DebrisData"),
    ];
    for (i, file) in recordings().iter().enumerate().take(THREADS) {
        let user = folder(&format!("recorded-sounds{i}"));
        let mut vm = viewer(&user);
        vm.watch(file);
        boot::run(&mut vm, 5000);
        let all: Vec<_> = vm.host.ids().collect();
        let mut found = [0; 5];
        for (link, (class, field, kind)) in links.iter().enumerate() {
            for id in all.iter().filter(|id| vm.host.is_a(**id, class)) {
                if let Some(to) = vm.host.reference(*id, field) {
                    assert!(vm.host.is_a(to, kind), "{class} {field} {i}");
                    found[link] += 1;
                }
            }
        }
        assert!(found[0] > 100 && found[2] > 5 && found[4] > 5, "{found:?}");
        let emitters = all.iter().filter(|id| vm.host.is_a(**id, "AudioEmitter"));
        let mut emitters = emitters.peekable();
        assert!(emitters.peek().is_some(), "recording {i}");
        for id in emitters {
            assert!(vm.host.number(*id, "volume") > 0., "recording {i}");
            assert!(vm.host.is_on(*id, "isLooping"), "recording {i}");
        }
    }
}

/// What the first recording leaves behind must not disturb the next one.
#[test]
#[ignore = "requires recordings and the local installer"]
fn one_recording_follows_another() {
    let files = recordings();
    let play = &|first: usize| {
        let user = folder(&format!("recordings-in-a-row{first}"));
        let mut vm = viewer(&user);
        let mut scene = Scene::default();
        for file in files.iter().skip(first).step_by(THREADS) {
            vm.watch(file);
            assert!(is_true(&mut vm, "isPlayingDemo()"));
            for _ in 0..300 {
                boot::run(&mut vm, 64);
                scene.draw(&mut vm, 1., [1280., 800.], 0.064);
            }
            // As the Escape key does.
            vm.eval_text("stopDemoPlayback();");
            scene.draw(&mut vm, 1., [1280., 800.], 0.064);
        }
    };
    std::thread::scope(|scope| {
        for first in 0..THREADS {
            scope.spawn(move || play(first));
        }
    });
}

/// Reading these numbers as momentum once made vehicles all but stop.
#[test]
#[ignore = "requires recordings and the local installer"]
fn recorded_vehicles_move_and_turn_as_fast_as_they_say() {
    let files = recordings();
    if files.is_empty() {
        return;
    }
    type Seen = (u32, Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>);
    let floats = |record: &wire::Record, name: &str| -> Vec<f32> {
        let words = record.all(name).filter_map(|value| match value {
            wire::Value::Word(word) => Some(f32::from_bits(*word)),
            _ => None,
        });
        words.collect()
    };
    let length = |a: &[f32]| a.iter().map(|n| n * n).sum::<f32>().sqrt();
    let (mut speeds, mut turns) = (Vec::new(), Vec::new());
    for file in files {
        let recording = Recording::open(&file).unwrap();
        let wheels = recording::wheels(Vfs::open(&installed(), Path::new("none")).unwrap());
        let (mut link, _) = recording.start(wheels).unwrap();
        let mut last: BTreeMap<u32, Seen> = BTreeMap::new();
        for block in recording.blocks() {
            let (time, Block::Packet(bytes)) = block.unwrap() else {
                continue;
            };
            let Some(packet) = link.receive(bytes).unwrap() else {
                continue;
            };
            for (number, change) in packet.objects {
                let object = match change {
                    Change::Update(object) => object,
                    _ => {
                        last.remove(&number);
                        continue;
                    }
                };
                let spin = floats(&object, "angularMomentum");
                let Some(place) = object.place("position").filter(|_| spin.len() == 3) else {
                    continue;
                };
                let velocity = floats(&object, "velocity");
                let now = (
                    time,
                    place.to_vec(),
                    floats(&object, "rotation"),
                    velocity,
                    spin,
                );
                let Some(was) = last.insert(number, now.clone()) else {
                    continue;
                };
                let passed = (time - was.0) as f32 / 1000.;
                if !(0.05..0.4).contains(&passed) {
                    continue;
                }
                let way: Vec<_> = now.1.iter().zip(&was.1).map(|(a, b)| a - b).collect();
                let dot = now.2.iter().zip(&was.2).map(|(a, b)| a * b).sum::<f32>();
                let moved = length(&way) / passed;
                let turned = 2. * dot.abs().min(1.).acos() / passed;
                if moved > 10. {
                    speeds.push(length(&now.3) / moved);
                }
                if turned > 0.3 {
                    turns.push(length(&now.4) / turned);
                }
            }
        }
    }
    for ratios in [&mut speeds, &mut turns] {
        ratios.sort_by(f32::total_cmp);
        assert!(ratios.len() > 1000, "too few vehicles in the recordings");
        let half = ratios[ratios.len() / 2];
        assert!((0.9..1.1).contains(&half), "{half}");
    }
}
