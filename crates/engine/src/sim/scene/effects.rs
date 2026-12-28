//! Everything that only decorates the game: particles, explosions, pieces that
//! fly about and rings that spread. It runs with the pictures, not with the
//! ticks, and never changes what happens.
use super::{cross, shapes, unit, Scene, Sight};
use crate::{
    matrix::{Transform, Vector},
    sim::Sim,
    vm::Vm,
};
use std::collections::HashMap;

mod debris;
mod explosions;
mod particles;
mod rings;
mod sources;

pub(in super::super) use particles::tilt;
pub(super) use particles::Sprite;
use particles::{draw_sprites, Flow, Path};

/// A longer picture than this only moves things so far, in seconds.
const LONGEST: f32 = 0.25;

/// Dice that leave the scripts' alone.
pub(super) struct Dice(u32);
impl Default for Dice {
    fn default() -> Self {
        Self(1)
    }
}
impl Dice {
    pub fn new(start: u32) -> Self {
        Self(start % 0x7fff_fffe + 1)
    }
    /// From 0 to 1.
    pub fn part(&mut self) -> f32 {
        self.0 = (u64::from(self.0) * 48271 % 0x7fff_ffff) as u32;
        self.0 as f32 / 0x7fff_ffff as f32
    }
    /// Around a value, with the most it differs by.
    pub fn near(&mut self, [value, most]: [f32; 2]) -> f32 {
        value + most * (self.part() * 2. - 1.)
    }
    pub fn below(&mut self, count: usize) -> usize {
        ((self.part() * count as f32) as usize).min(count.saturating_sub(1))
    }
}
fn add(a: Vector, b: Vector, part: f32) -> Vector {
    std::array::from_fn(|i| a[i] + b[i] * part)
}
fn dot(a: Vector, b: Vector) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn length(v: Vector) -> f32 {
    dot(v, v).sqrt()
}

#[derive(Default)]
pub(super) struct Effects {
    dice: Dice,
    particles: particles::Particles,
    /// Emitters of things that are in the game, with the place they were at.
    flows: HashMap<(u32, u32), (Flow, Vector)>,
    /// Emitters on their own, which throw upwards.
    loose: Vec<(Flow, Vector)>,
    explosions: Vec<explosions::Explosion>,
    rings: Vec<rings::Ring>,
    pieces: Vec<debris::Piece>,
    shakes: Vec<explosions::Shake>,
    /// The last event of the simulation that was looked at.
    seen: u32,
}
impl Effects {
    #[cfg(test)]
    pub fn counts(&self) -> [usize; 4] {
        let particles = self.particles.count();
        [
            particles,
            self.explosions.len(),
            self.rings.len(),
            self.pieces.len(),
        ]
    }
}

impl Scene {
    /// Move everything on and draw it. This comes after the solid things.
    pub(super) fn effects(&mut self, vm: &mut Vm<Sim>, sight: &Sight, viewer: u32) {
        let mut fx = std::mem::take(&mut self.effects);
        let seconds = self.passed.min(LONGEST * vm.pace().max(1.) as f32);
        let wind = vm.first_of("Sky");
        let wind = wind.map_or([0.; 3], |sky| vm.host.floats(sky, "windVelocity"));

        // Their datablocks go when a recording or a server does.
        let is_known = |data: u32| vm.host.get(data).is_some();
        fx.explosions.retain(|explosion| is_known(explosion.data));
        fx.pieces.retain(|piece| is_known(piece.data));

        fx.particles.gravity = vm.host.space.light_gravity();
        fx.particles.step(seconds, wind);
        self.sources(vm, &mut fx, seconds, wind);
        for blast in vm.host.blasts.recent.clone() {
            if blast.number > fx.seen {
                fx.seen = blast.number;
                if vm.host.get(blast.data).is_some() {
                    self.begin(vm, &mut fx, &blast);
                }
            }
        }
        if let Some((_, speed)) = vm.host.jolt.take().filter(|(id, _)| *id == viewer) {
            fx.jolt(vm, viewer, speed);
        }
        self.explosions(vm, &mut fx, sight, seconds, wind);
        for (flow, at) in &mut fx.loose {
            let path = Path {
                from: *at,
                to: *at,
                axis: [0., 0., 1.],
                velocity: [0.; 3],
            };
            fx.particles.flow(flow, path, seconds, wind, &mut fx.dice);
        }
        fx.loose.retain(|(flow, _)| !flow.is_over());
        self.pieces(vm, &mut fx, sight, seconds, wind);
        self.rings(vm, &mut fx, sight, seconds);

        self.shots(vm, sight);
        let sprites = fx.particles.draw(sight.eye, sight.far);
        self.sprites(vm, sprites);
        self.effects = fx;
    }
    pub(super) fn sprites(&mut self, vm: &mut Vm<Sim>, sprites: Vec<Sprite>) {
        let load = |sprite: Sprite| {
            let texture = self.picture(vm, &sprite.texture);
            (sprite, texture)
        };
        let sprites: Vec<_> = sprites.into_iter().map(load).collect();
        draw_sprites(&mut self.feed, &sprites);
    }
    /// How explosions nearby move the view.
    pub(super) fn shake(&mut self, eye: Transform) -> Transform {
        let shakes = &mut self.effects.shakes;
        shakes.retain_mut(|shake| shake.pass(self.passed));
        shakes.iter().fold(eye, |eye, shake| eye.then(shake.now()))
    }
}
