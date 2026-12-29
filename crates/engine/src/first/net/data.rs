//! Data blocks on their way to another program. There they get the fields that
//! scripts would have given them, and names from their class and number, as
//! nobody sends the real ones.
use crate::{
    first::{
        functions::number,
        net::models,
        sounds::VOICE,
        world::{is_true, Fields, World},
    },
    matrix,
    network::wire::{self, Ask, List, Record, Value, FIRST},
};
use std::rc::Rc;

/// Bits in `flags` of sounds.
const LOOPS: i64 = 2;
const HAS_PLACE: i64 = 32;
/// Classes of what weapons fire, by the numbers in messages.
const SHOTS: [(i64, &str); 8] = [
    (14, "BulletData"),
    (15, "GrenadeData"),
    (16, "RocketData"),
    (17, "LaserData"),
    (24, "TargetLaserData"),
    (25, "SeekingMissileData"),
    (28, "LightningData"),
    (29, "RepairEffectData"),
];

pub(in crate::first) fn name(class: &str, number: i64) -> String {
    match (class, number) {
        (_, ..0) => String::new(),
        // The program takes the first one for voices.
        ("SoundProfileData", 0) => VOICE.into(),
        _ => format!("{class} {number}"),
    }
}
/// The class of the data block whose number a field has.
fn class_of(class: &str, field: &str) -> Option<&'static str> {
    Some(match field {
        "profile" => "SoundProfileData",
        "explosionId" | "explosionTag" | "spawnedExplosionID" => "ExplosionData",
        "debrisId" => "DebrisData",
        "damageSkinData" => "DamageSkinData",
        "imageType" if class != "DebrisData" => "ItemImageData",
        "ammoType" => "ItemData",
        "soundId" | "sequenceSound" | "animSound" | "rFootSounds" | "lFootSounds" => "SoundData",
        _ if field.starts_with("sfx") || field.ends_with("Sound") => "SoundData",
        _ => return None,
    })
}
fn text(name: &str, value: &Value) -> String {
    match value {
        Value::Text(text) => text.to_string(),
        Value::Number(n) => matrix::print(&[*n as f32]),
        Value::Word(n) if WHOLE_FIELDS.contains(&name) => (*n as i32).to_string(),
        Value::Word(n) => matrix::print(&[f32::from_bits(*n)]),
        _ => String::new(),
    }
}
/// All values with the same name, in one field.
pub(in crate::first) fn fields(record: &Record) -> Fields {
    let mut fields = Fields::new();
    let mut put = |name: &str, value: String| {
        fields.insert(name.to_ascii_lowercase(), Rc::from(value));
    };
    let all = |name| {
        let values = record.all(name).map(|value| text(name, value));
        values.collect::<Vec<_>>()
    };
    let mut done = Vec::new();
    for (name, _) in &record.fields {
        if done.contains(name) {
            continue;
        }
        done.push(*name);
        let texts = match class_of(record.class, name) {
            None => all(name),
            Some(class) => {
                let numbers = all(name).into_iter();
                let numbers = numbers.map(|n| n.parse().unwrap_or(-1));
                numbers.map(|n| self::name(class, n)).collect()
            }
        };
        match *name {
            "sequence" | "anim" | "slot" | "colors" | "textures" | "checksum" | "unnamed" => (),
            "bmpName" => {
                for (i, text) in texts.into_iter().enumerate() {
                    put(&format!("{name}{i}"), text);
                }
            }
            _ if name.starts_with("anim") && record.class == "PlayerData" => (),
            "sequenceSound" => {
                let slots = all("slot").into_iter().zip(all("sequence"));
                for ((slot, sequence), sound) in slots.zip(texts) {
                    put(&format!("{name}{slot}"), format!("{sequence}\t{sound}"));
                }
            }
            "flags" => {
                let flags = record.int(name).unwrap_or(0);
                let known = [(HAS_PLACE, "SFX_IS_HARDWARE_3D"), (LOOPS, "SFX_IS_LOOPING")];
                let known = known.iter().filter(|(bit, _)| flags & bit != 0);
                let known: Vec<_> = known.map(|(_, name)| *name).collect();
                put(name, known.join("\t"));
            }
            "projectileType" => {
                let kind: i64 = texts[0].parse().unwrap_or(-1);
                let class = SHOTS.iter().find(|(number, _)| *number == kind);
                let number = texts[1].parse().unwrap_or(-1);
                put(
                    name,
                    class.map_or(String::new(), |c| self::name(c.1, number)),
                );
            }
            // The speed comes, not how far that would be.
            "maxLevelFlightDist" => {
                let speed = record.float(name).unwrap_or(0.);
                put(name, matrix::print(&[speed * speed / 20.]));
            }
            _ => {
                let text = texts.join("\t");
                let (text, marks) = models::unmarked(&text);
                for (name, is_on) in marks {
                    if is_on {
                        put(name, "true".into());
                    }
                }
                put(name, text.into());
            }
        }
    }
    let colors = all("colors");
    for (i, color) in colors.chunks(3).enumerate() {
        put(&format!("colors{i}"), color.join(" "));
    }
    for (i, texture) in all("textures").into_iter().enumerate() {
        put(&format!("textures{i}"), texture);
    }
    if record.class == "PlayerData" {
        animations(record, put);
    }
    fields
}
/// The rows of animations, each as scripts write it.
fn animations(record: &Record, mut put: impl FnMut(&str, String)) {
    let texts = |name| record.all(name).map(move |value| text(name, value));
    let numbers = |name| texts(name).map(|n| n.parse().unwrap_or(-1));
    let sounds = numbers("animSound").map(|n| name("SoundData", n));
    let rows = texts("anim").zip(sounds);
    let rows = rows.zip(numbers("animForward")).zip(numbers("animView"));
    let rows = rows.zip(numbers("animPriority")).enumerate();
    for (i, ((((sequence, sound), forward), view), priority)) in rows {
        let way = if forward == 0 { -1 } else { 1 };
        let views: Vec<_> = (0..4)
            .map(|bit| {
                if view >> bit & 1 != 0 {
                    "true"
                } else {
                    "false"
                }
            })
            .collect();
        let views = views.join("\t");
        let row = format!("{sequence}\t{sound}\t{way}\t{views}\t{priority}");
        put(&format!("animdata{i}"), row);
    }
}

/// Fields of 32 bits that hold whole numbers.
const WHOLE_FIELDS: [&str; 27] = [
    "ammoType",
    "animationSequence",
    "bulletHoleIndex",
    "collisionMask",
    "debrisId",
    "driverPose",
    "expRandCycle",
    "explosionTag",
    "footPrints",
    "imageType",
    "knockMask",
    "lightType",
    "mountPoint",
    "numSegments",
    "ownerGraceMS",
    "price",
    "projectileType",
    "range",
    "segmentDivisions",
    "soundId",
    "spawnedDebrisMask",
    "spawnedExplosionID",
    "trailType",
    "type",
    "updateTime",
    "weaponType",
    "dopplerVelocity",
];
/// What the original sends for fields that a script leaves out, by the layout
/// that they are in. Seen in the recordings. All others are 0 or empty.
const USUAL: [(&str, &str, &str); 43] = [
    ("BulletData", "bulletHoleIndex", "-1"),
    ("BulletData", "tracerLength", "10"),
    ("DebrisData", "collisionMask", "6"),
    ("ExplosionData", "timeScale", "1"),
    ("GameBaseData", "description", "Shape"),
    ("GameBaseData", "mapFilter", "-1"),
    ("ItemData", "density", "1"),
    ("ItemData", "drag", "1"),
    ("ItemData", "elasticity", "0.2"),
    ("ItemData", "friction", "1"),
    ("ItemData", "heading", "z----"),
    ("ItemData", "lightColor", "1"),
    ("ItemData", "lightRadius", "3"),
    ("ItemData", "lightTime", "1.5"),
    ("ItemData", "mass", "1"),
    ("ItemImageData", "activateTime", "0.5"),
    ("ItemImageData", "fireTime", "0.2"),
    ("ItemImageData", "firstPerson", "1"),
    ("ItemImageData", "lightColor", "1"),
    ("ItemImageData", "lightRadius", "3"),
    ("ItemImageData", "lightTime", "1.5"),
    ("ItemImageData", "maxEnergy", "10"),
    ("ItemImageData", "minEnergy", "2"),
    ("ItemImageData", "reloadTime", "1"),
    ("ItemImageData", "spinDownTime", "2"),
    ("ItemImageData", "spinUpTime", "2"),
    ("ItemImageData", "weaponType", "-1"),
    ("LightningData", "numSegments", "2"),
    ("MoveableData", "blockBackward", "1"),
    ("MoveableData", "blockForward", "1"),
    ("MoveableData", "displace", "1"),
    ("ProjectileData", "liveTime", "10000"),
    ("ProjectileData", "mass", "1"),
    ("ProjectileData", "ownerGraceMS", "1000"),
    ("ProjectileData", "totalTime", "10000"),
    ("RocketData", "trailLength", "10"),
    ("RocketData", "trailWidth", "0.3"),
    ("RocketData", "isVisible", "1"),
    ("SeekingMissileData", "isVisible", "1"),
    ("SensorData", "pinger", "1"),
    ("ShapeBaseData", "unnamed", "-1"),
    ("TurretData", "FOV", "-1"),
    ("TurretData", "gunRange", "-1"),
];
/// Fields with other names in messages.
const RENAMED: [(&str, &str); 5] = [
    ("maxLevelFlightDist", "muzzleVelocity"),
    ("projSpecialTime", "tracerPercentage"),
    ("projSpecialTime", "smokeDist"),
    ("liveTime", "beamTime"),
    ("soundId", "hitSoundId"),
];
/// A text of a script as a layout wants it.
pub(in crate::first) fn value(text: &str, kind: char, is_whole: bool) -> Value {
    let number = || match text {
        _ if is_true(text) && number(text) == 0. => 1.,
        _ => number(text),
    };
    match kind {
        'S' => Value::Text(text.to_owned()),
        'w' if is_whole => Value::Word(number() as i32 as u32),
        'w' => Value::Word(number().to_bits()),
        _ => Value::Number(number().into()),
    }
}
/// The number of a data block among those of its class.
pub(in crate::first) fn place(world: &World, id: u32) -> Option<u32> {
    let class = world.class(id);
    let place = world.all_data(&class).position(|other| other == id);
    place.map(|place| place as u32)
}
/// What a message says about a data block, or about a thing of a mission that
/// never changes.
pub(in crate::first) fn record(world: &World, id: u32, class: &'static str) -> Record {
    wire::build(FIRST, class, true, &|ask| answer(world, id, class, ask)).record(|_| true)
}
pub(in crate::first) fn answer(world: &World, id: u32, class: &str, ask: &Ask) -> Option<Value> {
    let part = |text: &str, nth: usize| text.split('\t').nth(nth).unwrap_or("").to_owned();
    let as_asked = |text: &str| Some(value(text, ask.kind, WHOLE_FIELDS.contains(&ask.name)));
    let named = |name: &str| {
        let data = world.find_data(name).and_then(|id| place(world, id));
        as_asked(&data.map_or(-1, |place| place as i32).to_string())
    };
    let row = |name: &str, slot: usize| world.text(id, &format!("{name}{slot}")).to_owned();
    match ask.name {
        "sequence" => {
            let name = part(&row("sequenceSound", ask.slot), 0);
            (!name.is_empty()).then_some(Value::Text(name))
        }
        "sequenceSound" => named(&part(&row("sequenceSound", ask.slot), 1)),
        "bmpName" => as_asked(&row(ask.name, ask.nth)),
        "colors" => {
            let color = row(ask.name, ask.nth / 3);
            as_asked(color.split_whitespace().nth(ask.nth % 3).unwrap_or(""))
        }
        "anim" | "animSound" | "animForward" | "animView" | "animPriority" => {
            let row = row("animData", ask.slot);
            match ask.name {
                "anim" => as_asked(&part(&row, 0)),
                "animSound" => {
                    let sound = part(&row, 1);
                    world.find_data(&sound).and_then(|_| named(&sound))
                }
                "animForward" => {
                    let is_forward = number(&part(&row, 2)) >= 0.;
                    Some(Value::Number(f64::from(u8::from(is_forward))))
                }
                "animView" => {
                    let bits = (0..4).filter(|bit| is_true(&part(&row, 3 + bit)));
                    Some(Value::Number(bits.map(|bit| 1 << bit).sum::<u32>().into()))
                }
                _ => as_asked(&part(&row, 7)),
            }
        }
        "flags" => {
            let flags = world.text(id, ask.name).to_ascii_uppercase();
            let known = [("SFX_IS_HARDWARE_3D", HAS_PLACE), ("SFX_IS_LOOPING", LOOPS)];
            let known = known.iter().filter(|(name, _)| flags.contains(name));
            let bits: i64 = known.map(|(_, bit)| bit).sum();
            Some(Value::Number(bits as f64))
        }
        "projectileType" => {
            let shot = world.find_data(world.text(id, ask.name));
            let shot = shot.and_then(|shot| {
                let class = world.class(shot);
                let kind = wire::known_class(List::Datablocks, FIRST, &class)?.0;
                Some([kind, place(world, shot)?])
            });
            Some(Value::Word(shot.map_or(u32::MAX, |shot| shot[ask.nth])))
        }
        "maxLevelFlightDist" if !world.text(id, ask.name).is_empty() => {
            let speed = (world.number(id, ask.name) * 20.).sqrt();
            Some(Value::Word(speed.to_bits()))
        }
        "checksum" => models::sum(world, id).map(Value::Word),
        "textures" => as_asked(&row(ask.name, ask.slot)),
        name => {
            // Scripts put numbers after each other with spaces or tabs.
            let text = world.text(id, name);
            let mut text = match ask.kind {
                'S' => part(text, ask.nth),
                _ => text
                    .split_whitespace()
                    .nth(ask.nth)
                    .unwrap_or("")
                    .to_owned(),
            };
            if text.is_empty() {
                let others = RENAMED.iter().filter(|row| row.0 == name);
                let mut others = others.map(|row| world.text(id, row.1));
                let usual = || {
                    let layouts = [ask.layout, class];
                    let mut rows = USUAL.iter().filter(|row| row.1 == name);
                    rows.find(|row| layouts.contains(&row.0))
                };
                let other = others.find(|text| !text.is_empty());
                let other = other.or_else(|| usual().map(|row| row.2));
                text = other.unwrap_or("").to_owned();
            }
            match class_of(class, name) {
                // The original means none here, but says the first one.
                Some(_) if text.is_empty() && name == "explosionTag" => Some(Value::Word(0)),
                Some(_) => named(&text),
                None if text.is_empty() && ask.optional => None,
                None => as_asked(&models::mark(world, id, (ask.layout, name), text)),
            }
        }
    }
}
