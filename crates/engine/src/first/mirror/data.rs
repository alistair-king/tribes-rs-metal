//! Data blocks of another server. They get the fields that scripts would have
//! given them, and names from their class and number, as nobody sends the real
//! ones.
use crate::{
    first::{sounds::VOICE, world::Fields},
    matrix,
    network::wire::{Record, Value},
};
use std::rc::Rc;

/// Words with such a small whole number would be tiny as fractions.
const WHOLE: u32 = 1 << 23;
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

pub(super) fn name(class: &str, number: i64) -> String {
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
        "explosionId" | "explosionTag" => "ExplosionData",
        "damageSkinData" => "DamageSkinData",
        "imageType" if class != "DebrisData" => "ItemImageData",
        "ammoType" => "ItemData",
        "soundId" | "sequenceSound" | "animSound" | "rFootSounds" | "lFootSounds" => "SoundData",
        _ if field.starts_with("sfx") || field.ends_with("Sound") => "SoundData",
        _ => return None,
    })
}
fn text(value: &Value) -> String {
    match value {
        Value::Text(text) => text.to_string(),
        Value::Number(n) => matrix::print(&[*n as f32]),
        Value::Word(n) if (*n as i32).unsigned_abs() < WHOLE => (*n as i32).to_string(),
        Value::Word(n) => matrix::print(&[f32::from_bits(*n)]),
        _ => String::new(),
    }
}
/// All values with the same name, in one field.
pub(super) fn fields(record: &Record) -> Fields {
    let mut fields = Fields::new();
    let mut put = |name: &str, value: String| {
        fields.insert(name.to_ascii_lowercase(), Rc::from(value));
    };
    let all = |name| record.all(name).map(text).collect::<Vec<_>>();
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
            "sequence" | "anim" | "slot" | "colors" | "textures" => (),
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
            _ => put(name, texts.join("\t")),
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
    let numbers = |name| record.all(name).map(text).map(|n| n.parse().unwrap_or(-1));
    let sounds = numbers("animSound").map(|n| name("SoundData", n));
    let rows = record.all("anim").map(text).zip(sounds);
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
