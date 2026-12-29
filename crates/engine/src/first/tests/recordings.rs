//! The recordings that come with the first game.
use super::*;
use crate::first::recording::{Block, Link, Recording};
use crate::network::wire::Value;

fn recordings() -> Vec<(usize, Recording)> {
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
