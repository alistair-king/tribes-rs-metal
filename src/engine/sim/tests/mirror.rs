//! Recordings of real matches, played without a window. Set
//! `TRIBES_RECORDINGS` to a folder with `.rec` files.
use super::{scene::shoot, *};
use crate::{
    engine::sim::scene::Scene,
    network::{
        packet::Change,
        recording::{self, Block, Recording},
        wire,
    },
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

fn recordings() -> Vec<PathBuf> {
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
fn viewer(user: &Folder) -> Vm<Sim> {
    let prefs = user.0.join("user/base/prefs");
    std::fs::create_dir_all(&prefs).unwrap();
    let text = "$pref::AcceptedEULA = true; $pref::SkipIntro = true;";
    std::fs::write(prefs.join("clientPrefs.cs"), text).unwrap();
    boot::boot(&installed(), &user.0.join("user"), &["-nologin"]).unwrap()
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
#[ignore = "requires recordings and the local installer"]
fn recorded_objects_come_and_go_as_listed() {
    let seconds = std::env::var("TRIBES_RECORDING_SECONDS");
    let time = seconds.map_or(60, |n| n.parse::<u32>().unwrap()) * 1000;
    let files = recordings();
    let next = AtomicUsize::new(0);
    // Half of the corrections of each recording are below this.
    let halves = Mutex::new(Vec::new());
    let play = || {
        while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            let i = files.iter().position(|other| other == file).unwrap();
            let user = folder(&format!("recording{i}"));
            let mut vm = viewer(&user);
            vm.play_recording(file).unwrap();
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
            halves.lock().unwrap().extend(at(0.5));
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
}

#[test]
#[ignore = "requires recordings and the local installer"]
fn a_recording_is_visible() {
    let Some(file) = recordings().into_iter().next() else {
        return;
    };
    let user = folder("recording-visible");
    let mut vm = viewer(&user);
    vm.play_recording(&file).unwrap();
    vm.eval_text("Canvas.setContent(PlayGui);");
    let mut scene = Scene::default();
    for i in 1..=6 {
        boot::run(&mut vm, 10_000);
        shoot(&mut scene, &mut vm, 1., &format!("recording-{i}"));
    }
}
