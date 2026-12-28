//! What the engine lets players hear without a script: it compares things with
//! what they were like one tick ago.
use super::{keep, play, start, stop, Part, Place};
use crate::{
    first::{
        inventory::SLOTS,
        shots,
        weapons::Phase,
        world::{World, SHAPES},
    },
    vm::Vm,
};
use std::collections::HashMap;

/// What was heard of an object already.
#[derive(Clone, Default)]
struct Known {
    /// The weapon in each place, what it did, and how often it fired.
    weapons: [(u32, Phase, u32); SLOTS],
    threads: [Option<String>; 3],
    motion: Motion,
    opens: Option<bool>,
    fired: u32,
    aim: [f32; 2],
    damage: f32,
}
/// What a lift or a door does.
#[derive(Clone, Copy, Default, PartialEq)]
pub(in crate::first) enum Motion {
    #[default]
    Rests,
    Runs,
    Blocked,
}
#[derive(Default)]
pub(super) struct Watch(HashMap<u32, Known>);

pub(super) fn tick(vm: &mut Vm<World>) {
    let mut watch = std::mem::take(&mut vm.host.sounds.watch);
    let mut now = HashMap::new();
    let ids: Vec<_> = vm.host.objects_with_base().collect();
    for id in ids {
        let old = watch.0.remove(&id);
        let Some(data) = vm.host.data(id) else {
            continue;
        };
        let known = follow(vm, id, data, old);
        now.insert(id, known);
    }
    vm.host.sounds.watch.0 = now;
}
fn follow(vm: &mut Vm<World>, id: u32, data: u32, old: Option<Known>) -> Known {
    let is_new = old.is_none();
    let mut known = old.unwrap_or_default();
    let sound = |vm: &Vm<World>, field: &str| vm.host.find_data(vm.host.text(data, field));
    let class = vm.host.class(id);
    if SHAPES.iter().any(|shape| class.eq_ignore_ascii_case(shape)) {
        threads(vm, id, data, &mut known);
    }
    match &*class {
        "Player" => {
            let base = vm.host.base(id).unwrap();
            let body = base.body.as_ref();
            let jets = body.is_some_and(|body| body.player.is_jetting);
            let jets = jets && !base.gear.is_dead() && !base.gear.is_mounted();
            let jet = sound(vm, "jetSound").filter(|_| jets);
            keep(vm, id, Part::Move, jet);
            for (slot, known) in known.weapons.iter_mut().enumerate() {
                weapon(vm, id, slot, known);
            }
        }
        "Moveable" => {
            let base = vm.host.base(id).unwrap();
            let motion = base.route.as_ref().map(|route| route.motion());
            let motion = motion.unwrap_or_default();
            let was = std::mem::replace(&mut known.motion, motion);
            let end = match (was, motion) {
                (Motion::Rests, Motion::Runs | Motion::Blocked) => Some("sfxStart"),
                (Motion::Runs | Motion::Blocked, Motion::Rests) => Some("sfxStop"),
                _ => None,
            };
            if let Some(end) = end {
                play(vm, sound(vm, end), Place::With(id));
            }
            let during = match motion {
                Motion::Rests => None,
                Motion::Runs => sound(vm, "sfxRun"),
                Motion::Blocked => sound(vm, "sfxBlocked"),
            };
            if was != motion {
                start(vm, id, Part::Move, during);
            }
        }
        "Flier" => {
            keep(vm, id, Part::Hum, sound(vm, "idleSound"));
            let base = vm.host.base(id).unwrap();
            let flight = base.flight.as_ref();
            let pushes = base.control != 0 && flight.is_some_and(|flight| flight.pushes());
            let fired = flight.map_or(0, |flight| flight.shots as u32);
            let damage = base.damage;
            keep(
                vm,
                id,
                Part::Move,
                sound(vm, "moveSound").filter(|_| pushes),
            );
            if damage > known.damage && !is_new {
                play(vm, sound(vm, "damageSound"), Place::With(id));
            }
            if fired > known.fired {
                play(vm, sound(vm, "fireSound"), Place::With(id));
            }
            (known.damage, known.fired) = (damage, fired);
        }
        "Turret" => turret(vm, id, data, &mut known),
        "StaticShape" if is_new => start(vm, id, Part::Hum, sound(vm, "sfxAmbient")),
        class if is_new && shots::CLASSES.contains(&class) => {
            start(vm, id, Part::Hum, sound(vm, "soundId"));
        }
        _ => {}
    }
    known
}
/// Some animations of shapes have a sound of their own.
fn threads(vm: &mut Vm<World>, id: u32, data: u32, known: &mut Known) {
    for slot in 0..known.threads.len() {
        let thread = &vm.host.base(id).unwrap().threads[slot];
        let name = (thread.is_playing).then(|| thread.sequence.to_ascii_lowercase());
        // One that ended by itself may still be heard.
        let is_gone = thread.sequence.is_empty();
        if is_gone {
            stop(&mut vm.host, id, Part::Thread(slot));
        }
        let old = std::mem::replace(&mut known.threads[slot], name.clone());
        let Some(name) = name.filter(|name| old.as_ref() != Some(name)) else {
            continue;
        };
        let rows = (0..16).map(|i| vm.host.text(data, &format!("sequenceSound{i}")));
        let mut rows = rows.filter_map(|row| row.split_once('\t'));
        let row = rows.find(|(sequence, _)| sequence.eq_ignore_ascii_case(&name));
        let sound = row.and_then(|(_, sound)| vm.host.find_data(sound));
        start(vm, id, Part::Thread(slot), sound);
    }
}
fn weapon(vm: &mut Vm<World>, id: u32, slot: usize, known: &mut (u32, Phase, u32)) {
    let base = vm.host.base(id).unwrap();
    let mounted = base.gear.mounted[slot].as_ref();
    let now = mounted.map_or((0, Phase::Idle, 0), |m| (m.item, m.phase, m.fired));
    if std::mem::replace(known, now) == now {
        return;
    }
    let part = Part::Weapon(slot);
    let sounds = &vm.host.sounds;
    let voice = sounds.parts.get(&(id, part));
    // What repeats ends with what the weapon does, anything else goes on.
    let voice = voice.and_then(|voice| sounds.voices.get(voice));
    if voice.is_some_and(|voice| voice.manner.repeats) {
        stop(&mut vm.host, id, part);
    }
    let field = match now.1 {
        Phase::Activate => "sfxActivate",
        Phase::Fire => "sfxFire",
        Phase::Ready => "sfxReady",
        Phase::Reload => "sfxReload",
        Phase::SpinUp => "sfxSpinUp",
        Phase::SpinDown => "sfxSpinDown",
        Phase::NoAmmo | Phase::Idle => return,
    };
    let image = vm.host.find_data(vm.host.text(now.0, "imageType"));
    let sound = image.and_then(|image| vm.host.find_data(vm.host.text(image, field)));
    if let Some(voice) = play(vm, sound, Place::With(id)) {
        vm.host.sounds.parts.insert((id, part), voice);
    }
}
fn turret(vm: &mut Vm<World>, id: u32, data: u32, known: &mut Known) {
    let sound = |vm: &Vm<World>, field: &str| vm.host.find_data(vm.host.text(data, field));
    let Some(barrel) = &vm.host.base(id).unwrap().barrel else {
        return;
    };
    let (opens, fired, aim, beams) = (barrel.opens(), barrel.fired, barrel.turned, barrel.beams());
    if opens.is_some() && opens != std::mem::replace(&mut known.opens, opens) {
        let field = match opens {
            Some(true) => "activationSound",
            _ => "deactivateSound",
        };
        play(vm, sound(vm, field), Place::With(id));
    }
    if vm.host.flag(data, "isSustained") {
        let shoots = sound(vm, "fireSound").filter(|_| beams);
        keep(vm, id, Part::Weapon(0), shoots);
    } else if std::mem::replace(&mut known.fired, fired) != fired {
        play(vm, sound(vm, "fireSound"), Place::With(id));
    }
    let turns = std::mem::replace(&mut known.aim, aim) != aim;
    keep(vm, id, Part::Move, sound(vm, "whirSound").filter(|_| turns));
}
