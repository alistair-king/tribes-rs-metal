//! The recordings that come with the first game.
use super::screen::{click, failures, hold, load, menu, named, pages, wait};
use super::*;
use crate::first::net::{link::Link, packet::Body};
use crate::first::recording::{Block, Recording};
use crate::network::wire::Value;
use crate::{
    draw::Game,
    first::{collision::minus, local, observer::View, program::Program},
    matrix::{self, Vector},
};
use std::f32::consts::{PI, TAU};

pub(super) fn recordings() -> Vec<(usize, Recording)> {
    let folder = installed().join("Recordings");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|file| file.extension().is_some_and(|end| end == "rec"))
        .collect();
    files.sort();
    let open = files.iter().map(|file| Recording::open(file).unwrap());
    open.enumerate().collect()
}

/// Every packet is understood to its last bit.
#[test]
#[ignore = "requires the first game"]
fn all_packets_are_read() {
    let (mut wrong, mut all) = (0, 0);
    for (number, recording) in recordings() {
        assert!(!recording.cut);
        let mut link = Link::default();
        let mut packets = 0;
        for (time, block) in recording.blocks() {
            let Block::Packet(bytes) = block else {
                continue;
            };
            packets += 1;
            if let Err(reason) = link.receive(bytes) {
                println!("recording {number}: packet {packets} at {time}: {reason}");
                wrong += 1;
                break;
            }
        }
        println!(
            "OUT {number}: {packets} packets, {} ms",
            recording.length_ms
        );
        all += packets;
    }
    assert_eq!((wrong, all), (0, 39_065));
}

/// What we write of every packet is read again as the same. Most have the same
/// bits, too. The others differ in what a record doesn't hold, such as groups
/// that are marked as there but are empty.
#[test]
#[ignore = "requires the first game"]
fn all_packets_are_written_again() {
    let (mut same, mut all) = (0, 0);
    for (number, recording) in recordings() {
        let [mut first, mut ours, mut again] = [0; 3].map(|_| Link::default().known);
        for (time, block) in recording.blocks() {
            let Block::Packet(bytes) = block else {
                continue;
            };
            let body = Body::read(bytes, &mut first).unwrap();
            let written = body.write(&mut ours);
            let written = written.unwrap_or_else(|e| panic!("{number} at {time}: {e}"));
            let read = Body::read(&written, &mut again);
            let read = read.unwrap_or_else(|e| panic!("{number} at {time}: {e}"));
            differs(&body, &read, &format!("{number} at {time}"));
            all += 1;
            let end = bytes.len() - 1;
            same += usize::from(written.len() == bytes.len() && written[..end] == bytes[..end]);
        }
    }
    println!("OUT {same} of {all} have the same bits");
    assert!(same * 100 > all * 85);
}
fn differs(a: &Body, b: &Body, place: &str) {
    if a == b {
        return;
    }
    let [a, b] = [a, b].map(|body| format!("{body:#?}"));
    let mut lines = a.lines().zip(b.lines()).enumerate();
    let (line, (a, b)) = lines.find(|(_, (a, b))| a != b).unwrap();
    panic!("{place}, line {line}: {a} became {b}");
}

/// The servers in the recordings ran nearly the same scripts as ours, so the
/// values of the datablocks agree.
#[test]
#[ignore = "requires the first game"]
fn datablocks_hold_the_values_of_the_scripts() {
    let vm = begin("Raindance");
    let world = &vm.host;
    // Datablocks are sent as their numbers among those of their class.
    let number = |own: &str| -> f32 {
        if own.eq_ignore_ascii_case("true") {
            return 1.;
        }
        let Some(data) = world.find_data(own) else {
            return own.trim().parse().unwrap_or(0.);
        };
        let class = world.class(data);
        let place = world.all_data(&class).position(|other| other == data);
        place.unwrap() as f32
    };
    let mut same = 0;
    let mut differ = Vec::new();
    let (_, recording) = recordings().swap_remove(0);
    let mut link = Link::default();
    for (_, block) in recording.blocks() {
        let Block::Packet(packet) = block else {
            continue;
        };
        for event in link.receive(packet).unwrap().events {
            let Some(Value::Record(data)) = event.get("data") else {
                continue;
            };
            let index = event.int("index").unwrap() as usize;
            let Some(ours) = world.all_data(data.class).nth(index) else {
                continue; // from a later version
            };
            for (at, (name, value)) in data.fields.iter().enumerate() {
                let before = data.fields[..at].iter().filter(|field| field.0 == *name);
                let own = world.text(ours, name).split('\t').nth(before.count());
                let Some(own) = own.filter(|own| !own.is_empty()) else {
                    continue;
                };
                let own_number = number(own);
                let close =
                    |sent: f32| (sent - own_number).abs() <= 0.1_f32.min(own_number.abs() * 0.02);
                let agrees = match value {
                    Value::Number(n) => close(*n as f32),
                    // Whole numbers and others look alike.
                    Value::Word(n) => close(f32::from_bits(*n)) || close(*n as i32 as f32),
                    Value::Text(text) => text.eq_ignore_ascii_case(own),
                    _ => false,
                };
                if agrees {
                    same += 1;
                } else {
                    differ.push(format!("{}.{name}: {value:?}, not {own}", data.class));
                }
            }
        }
    }
    // Those are from other versions of the scripts, or no plain values.
    const OTHERS: [&str; 11] = [
        "SoundProfileData.flags",
        "PlayerData.boxNormalHeight",
        "StaticShapeData.mapFilter",
        "ItemData.",
        "ItemImageData.projectileType",
        "FlierData.description",
        "BulletData.totalTime",
        "BulletData.liveTime",
        "GrenadeData.maxLevelFlightDist",
        "TurretData.projectileType",
        "DebrisData.explodeOnRest",
    ];
    differ.retain(|differs| !OTHERS.iter().any(|other| differs.starts_with(other)));
    assert_eq!(differ, [""; 0]);
    assert!(same > 2600, "only {same} values agree");
}

/// Play one from the page of the original. `look` sees every tick.
fn play(program: &mut Program, number: usize, mut look: impl FnMut(&mut Program)) {
    let (_, recording) = recordings().swap_remove(number);
    load(program, "Recordings");
    let choose = format!(
        "Control::setValue(RecordingsTextList, $Recording[{number}]); RecordingsGui::verify();"
    );
    program.vm.eval_text(&choose);
    let earlier = program.warnings().len();
    wait(program, 0.1);
    let button = named(program, "RecordingsPlayDemo");
    click(program, button);
    assert_eq!(pages(program), ["loadinggui"]);

    let length = recording.length_ms as usize;
    let mut ticks = 0;
    while pages(program) != ["recordingsgui"] {
        program.advance(0.032);
        ticks += 1;
        // The display belongs to it.
        if ticks % 60 == 0 {
            program.frame(0., [960., 600.]);
        }
        look(program);
        assert!(ticks * 32 < length + 200);
    }
    assert!(ticks * 32 + 200 > length);
    // Nothing of the match is left.
    let world = &program.vm.host;
    assert!(world.all(&["Player", "SimTerrain"]).next().is_none());
    assert!(!world.is_mirror && world.local.client().is_none());
    let mut failures = failures(program, earlier);
    // The scripts ask for a control and a voice that the game doesn't have.
    let known = ["invalid control EnergyDisplayText.", "play acknow:"];
    failures.retain(|line| !known.iter().any(|known| line.contains(known)));
    assert_eq!(failures, [""; 0]);
}
#[test]
#[ignore = "requires the first game"]
fn all_recordings_play_to_their_end() {
    std::thread::scope(|scope| {
        for first in 0..5 {
            scope.spawn(move || {
                let (mut program, user) = menu();
                for number in (first..15).step_by(5) {
                    play(&mut program, number, |_| ());
                }
                let _ = std::fs::remove_dir_all(user);
            });
        }
    });
}
/// What the player did gives the same places as on the server. Otherwise its
/// messages would move the player elsewhere all the time.
#[test]
#[ignore = "requires the first game"]
fn the_player_of_a_recording_goes_smoothly() {
    let (mut program, user) = menu();
    let mut last = None;
    let [mut ticks, mut jumps, mut armed] = [0; 3];
    play(&mut program, 12, |program| {
        let world = &program.vm.host;
        let client = world.local.client();
        let client = client.and_then(|id| world.server.client_by_id(id));
        let body = client
            .filter(|c| c.control == c.owned)
            .and_then(|c| c.owned);
        let base = body.and_then(|id| world.base(id));
        let Some(base) = base.filter(|base| !base.gear.is_dead()) else {
            last = None;
            return;
        };
        if let Some((position, velocity)) = last {
            let way = matrix::add(base.velocity, velocity).map(|n: f32| n * 0.016);
            let off = minus(minus(base.position, position), way);
            ticks += 1;
            jumps += i32::from(off.iter().any(|n| n.abs() > 0.1));
        }
        last = Some((base.position, base.velocity));
        let held = base.gear.mounted[0].as_ref().map(|held| held.item);
        let image = held.and_then(|item| world.find_data(world.text(item, "imageType")));
        armed += i32::from(image.is_some_and(|id| world.flag(id, "firstPerson")));
    });
    println!("{jumps} jumps and {armed} times armed in {ticks} ticks");
    assert!(ticks > 3500);
    assert!(jumps * 100 < ticks, "{jumps} jumps in {ticks} ticks");
    assert!(armed * 10 > ticks * 8);
    let _ = std::fs::remove_dir_all(user);
}
/// Escape ends it like a match, and the next one can begin.
#[test]
#[ignore = "requires the first game"]
fn escape_ends_a_recording() {
    let (mut program, user) = menu();
    load(&mut program, "Recordings");
    program.vm.eval_text(
        r#"Control::setValue(RecordingsTextList, $Recording[2]); RecordingsGui::PlayDemo();"#,
    );
    wait(&mut program, 20.);
    assert_eq!(pages(&program), ["playgui"]);
    let earlier = program.warnings().len();
    hold(&mut program, "escape", 0.1);
    wait(&mut program, 1.);
    assert_eq!(pages(&program), ["recordingsgui"]);
    assert_eq!(failures(&program, earlier), [""; 0]);
    play(&mut program, 2, |_| ());
    let _ = std::fs::remove_dir_all(user);
}
/// The view turns in every frame, not only in every step of 32 ms.
#[test]
#[ignore = "requires the first game"]
fn the_view_of_a_recording_turns_smoothly() {
    let (mut program, user) = menu();
    load(&mut program, "Recordings");
    program.vm.eval_text(
        r#"Control::setValue(RecordingsTextList, $Recording[12]); RecordingsGui::PlayDemo();"#,
    );
    let mut shown = Vec::new();
    for _ in 0..120 * 60 {
        program.frame(1. / 120., [960., 600.]);
        let world = &program.vm.host;
        if let Some((_, [left, _])) = local::direction(world) {
            shown.push(left + world.local.turned()[0]);
        }
    }
    let turn = |a: f32, b: f32| (b - a + PI).rem_euclid(TAU) - PI;
    let turns: Vec<_> = shown.windows(2).map(|two| turn(two[0], two[1])).collect();
    let jerks = turns.windows(2).map(|two| (two[1] - two[0]).abs());
    let mut jerks: Vec<_> = jerks.map(f32::to_degrees).collect();
    jerks.sort_by(f32::total_cmp);
    let most = jerks[jerks.len() * 95 / 100];
    assert!(turns.iter().any(|turn| turn.abs() > 0.01));
    assert!(most < 1., "{most} degrees from frame to frame");
    let _ = std::fs::remove_dir_all(user);
}
/// Someone who watches another player or rides in a vehicle isn't shaken.
#[test]
#[ignore = "requires the first game"]
fn others_in_a_recording_move_smoothly() {
    for (number, most) in [(7, 0.15), (5, 0.15)] {
        let (mut program, user) = menu();
        let mut places = Vec::new();
        play(&mut program, number, |program| {
            let world = &program.vm.host;
            let client = world.local.client();
            let client = client.and_then(|id| world.server.client_by_id(id));
            let id = client.and_then(|client| match client.view {
                View::Orbit { target, .. } if client.camera.is_some() => target,
                _ => client.owned,
            });
            let base = id.and_then(|id| Some((id, world.base(id)?)));
            let own = client.and_then(|client| client.owned);
            let base = base.filter(|(id, base)| Some(*id) != own || base.gear.is_mounted());
            places.push(base.map(|(_, base)| base.position));
        });
        let size = |way: Vector| way.iter().map(|n| n * n).sum::<f32>().sqrt();
        let mut shakes = Vec::new();
        for three in places.windows(3) {
            let [Some(a), Some(b), Some(c)] = three else {
                continue;
            };
            let (first, then) = (minus(*b, *a), minus(*c, *b));
            // Those who stand still can't shake, and cuts are no movement.
            if size(first) > 0.1 && size(first) < 5. && size(then) < 5. {
                shakes.push(size(minus(then, first)) / size(first));
            }
        }
        shakes.sort_by(f32::total_cmp);
        let shake = shakes[shakes.len() * 3 / 4];
        println!("{number}: {shake} of the speed, {} ticks", shakes.len());
        assert!(shakes.len() > 500);
        assert!(shake < most, "{number}: {shake} of the speed");
        let _ = std::fs::remove_dir_all(user);
    }
}
/// A page starts one by its name, and its graphics card may forget everything.
#[test]
#[ignore = "requires the first game"]
fn a_recording_starts_by_name_and_is_drawn_again() {
    let (mut program, user) = menu();
    let files = std::fs::read_dir(installed().join("Recordings")).unwrap();
    let mut files = files.map(|file| file.unwrap().path());
    let file = files.find(|file| file.extension().is_some_and(|end| end == "rec"));
    program.watch(file.unwrap().file_stem().unwrap().to_str().unwrap());
    program.advance(20.);
    assert_eq!(pages(&program), ["playgui"]);
    let [before, after] = ["before", "after"].map(|name| {
        let picture = shoot(&mut program, &format!("forgotten-{name}"));
        program.reload();
        picture
    });
    let differ = before.pixels.iter().zip(&after.pixels);
    let differ = differ.filter(|(a, b)| a.abs_diff(**b) > 8).count();
    assert!(differ < before.pixels.len() / 100, "{differ} differ");
    // The menu has its pictures again, too.
    program.vm.eval_text("startMainMenuScreen();");
    let menu = shoot(&mut program, "forgotten-menu");
    let bright = menu.pixels.iter().filter(|n| **n > 40).count();
    assert!(bright > menu.pixels.len() / 3);
    let _ = std::fs::remove_dir_all(user);
}
