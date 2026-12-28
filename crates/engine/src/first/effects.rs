//! What weapons leave behind for the eyes only: explosions, smoke and the
//! beams of lasers. Follows the original program, see
//! `docs/original-executable.md`.
use super::{sounds, space, world::World};
use crate::{matrix::Vector, vm::Vm};
use std::{f32::consts::TAU, rc::Rc};

/// What faces nothing else faces the sky.
pub(super) const UP: Vector = [0., 0., 1.];
/// The most at the same time. The oldest ones go first.
const MOST: usize = 256;
/// For lasers that don't say how long they show.
const BEAM: f32 = 0.5;

pub(super) struct Effect {
    pub form: Form,
    pub at: Vector,
    pub start: f64,
    pub seconds: f32,
}
pub(super) enum Form {
    /// A shape that runs through its first sequence once.
    Shape {
        file: Rc<str>,
        /// How far it is turned around the line to the camera.
        roll: f32,
        /// Where it faces, if that isn't the camera.
        ahead: Option<Vector>,
        /// It comes towards the camera, so that nothing hides it.
        is_near: bool,
        /// Which of its variants shows, for shapes that have some.
        pick: f32,
        /// The data block that says how it shines.
        light: Option<u32>,
    },
    /// From the weapon of a player to a place.
    Beam {
        data: u32,
        by: u32,
        /// Where it begins, seen from the player.
        from: Vector,
        hits: bool,
    },
}
#[derive(Default)]
pub(super) struct Effects {
    pub all: Vec<Effect>,
    /// For what looks different each time, without a change for the scripts.
    dice: u32,
}
impl Effects {
    /// A number from 0 to 1.
    fn roll(&mut self) -> f32 {
        self.dice = self
            .dice
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.dice >> 8) as f32 / (1 << 24) as f32
    }
    fn add(&mut self, effect: Effect) {
        if self.all.len() >= MOST {
            self.all.remove(0);
        }
        self.all.push(effect);
    }
}

/// Show the explosion with this name. `cycle` is how many there are to choose
/// from, one after the other.
pub(super) fn explosion(vm: &mut Vm<World>, name: &str, at: Vector, ahead: Vector, cycle: u32) {
    let world = &mut vm.host;
    let Some(first) = world.find_data(name) else {
        return;
    };
    let more = (world.effects.roll() * cycle as f32) as u32;
    let data = first + more.min(cycle.saturating_sub(1));
    let file = format!("{}.dts", stem(world.text(data, "shapeName")));
    sounds::play_field(vm, data, "soundId", sounds::Place::At(at));
    let length = space::look(vm, &file).first;
    let world = &mut vm.host;
    let seconds = length * world.number_or(data, "timeScale", 1.);
    let turns = world.flag(data, "randomSpin");
    let faces = world.flag(data, "faceCamera");
    let is_near = world.flag(data, "shiftPosition");
    let light = world.flag(data, "hasLight").then_some(data);
    let [roll, pick] = [0; 2].map(|_| world.effects.roll());
    let effect = Effect {
        form: Form::Shape {
            file: file.into(),
            roll: if turns { roll * TAU } else { 0. },
            ahead: (!faces).then_some(ahead),
            is_near,
            pick: (2. + pick) / 3.,
            light,
        },
        at,
        start: world.server.time,
        seconds,
    };
    world.effects.add(effect);
}
pub(super) fn smoke(world: &mut World, file: &str, at: Vector, seconds: f32) {
    let roll = world.effects.roll() * TAU;
    let effect = Effect {
        form: Form::Shape {
            file: format!("{}.dts", stem(file)).into(),
            roll,
            ahead: None,
            is_near: false,
            pick: 0.,
            light: None,
        },
        at,
        start: world.server.time,
        seconds,
    };
    world.effects.add(effect);
}
pub(super) fn beam(world: &mut World, data: u32, by: u32, [from, at]: [Vector; 2], hits: bool) {
    let seconds = world.number_or(data, "beamTime", BEAM);
    let start = world.server.time;
    let from = world.place(by).inverse().point(from);
    let form = Form::Beam {
        data,
        by,
        from,
        hits,
    };
    world.effects.add(Effect {
        form,
        at,
        start,
        seconds,
    });
}
/// Forget those that are over.
pub(super) fn tick(world: &mut World) {
    let time = world.server.time;
    let is_there = |effect: &Effect| time - effect.start < f64::from(effect.seconds);
    world.effects.all.retain(is_there);
}
/// Files of shapes come with and without their ending.
pub(super) fn stem(file: &str) -> String {
    let file = file.to_ascii_lowercase();
    file.strip_suffix(".dts")
        .map_or(file.clone(), str::to_owned)
}
