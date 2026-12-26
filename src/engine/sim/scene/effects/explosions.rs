//! ExplosionData: a shape that plays once, bursts of particles, pieces, a ring
//! and a jolt for whoever is close.
use super::{
    add, debris,
    particles::{keyed, sides, tilt},
    rings, unit, Dice, Effects, Flow, Path, Scene, Sight,
};
use crate::engine::{
    matrix::{self, Transform, Vector},
    sim::{blast::Blast, Sim},
    vm::{Objects, Vm},
};
use std::f32::consts::{PI, TAU};

const EMITTERS: usize = 4;
const SIZES: usize = 4;
/// Degrees that the view turns for each metre it moves.
const TURN: f32 = 10.;
const FADE: f32 = 10.;

pub(super) struct Explosion {
    pub(super) data: u32,
    at: Vector,
    normal: Vector,
    /// Around the line to the viewer, so that no two look the same.
    turn: f32,
    /// Seconds. Below zero it has not started.
    age: f32,
    life: f32,
    begun: bool,
    flows: Vec<Flow>,
}

/// A jolt of the view. The numbers in here come from the original's code.
pub(super) struct Shake {
    frequency: Vector,
    amount: Vector,
    start: Vector,
    fade: f32,
    age: f32,
    life: f32,
}
impl Shake {
    pub fn pass(&mut self, seconds: f32) -> bool {
        self.age += seconds;
        self.age < self.life
    }
    pub fn now(&self) -> Transform {
        let fade = 1. / (1. + self.fade * self.age / self.life).powi(2);
        let by: Vector = std::array::from_fn(|i| {
            let wave = (self.start[i] + self.age) * self.frequency[i] * TAU;
            wave.sin() * self.amount[i] * fade
        });
        let turn = by.map(|n| n * TURN * PI / 180.);
        let mut place = Transform {
            position: by,
            rotation: matrix::IDENTITY,
        };
        for axis in 0..3 {
            let mut around = [0.; 3];
            around[axis] = 1.;
            let step = Transform {
                position: [0.; 3],
                rotation: matrix::rotation(around, turn[axis]),
            };
            place = place.then(step);
        }
        place
    }
}

impl Effects {
    /// Someone lands hard.
    pub fn jolt(&mut self, vm: &Vm<Sim>, id: u32, speed: f32) {
        let Some(data) = vm.host.reference(id, "dataBlock") else {
            return;
        };
        let n = |name| vm.host.number(data, name);
        let hard = (speed - n("groundImpactMinSpeed")) / n("minImpactSpeed").max(0.01);
        let amount: Vector = vm.host.floats(data, "groundImpactShakeAmp");
        self.shakes.push(Shake {
            frequency: vm.host.floats(data, "groundImpactShakeFreq"),
            amount: amount.map(|n| n * hard),
            start: start(&mut self.dice),
            fade: n("groundImpactShakeFalloff"),
            age: 0.,
            life: n("groundImpactShakeDuration").max(0.01),
        });
    }
}

impl Scene {
    pub(super) fn begin(&mut self, vm: &mut Vm<Sim>, fx: &mut Effects, blast: &Blast) {
        let data = blast.data;
        // Scripts may have deleted the datablock.
        if vm.host.get(data).is_none() {
            return;
        }
        let n = |vm: &Vm<Sim>, name| vm.host.number(data, name);
        if vm.host.is_a(data, "SplashData") {
            return self.splash(vm, fx, data, blast.at.position);
        }
        if vm.host.is_a(data, "DebrisData") {
            let piece = debris::Piece::new(vm, data, blast.at, blast.velocity, &mut fx.dice);
            fx.pieces.push(piece);
            return;
        }
        if vm.host.is_a(data, "DecalData") {
            return self.decals.add(vm, blast, self.clock);
        }
        if let Some(dust) = blast.dust {
            if let Some(jet) = fx.particles.jet(vm, data) {
                let how = (dust.radius, dust.count);
                let jet = jet.tinted(dust.color);
                let at = blast.at.position;
                fx.particles
                    .burst(&jet, at, blast.normal, how, &mut fx.dice);
            }
            return;
        }
        if vm.host.is_a(data, "ShapeBaseData") {
            return self.break_up(vm, fx, blast);
        }
        if !vm.host.is_a(data, "ExplosionData") {
            return;
        }
        let delay = fx.dice.near([n(vm, "delayMS"), n(vm, "delayVariance")]);
        let mut at = blast.at.position;
        let offset = n(vm, "offset");
        if offset > 0. {
            let way = tilt(blast.normal, fx.dice.part() * PI, fx.dice.part() * TAU);
            at = add(at, way, offset);
        }
        let mut life = fx
            .dice
            .near([n(vm, "lifetimeMS"), n(vm, "lifetimeVariance")])
            / 1000.;
        // A shape stays for as long as it moves.
        let file = vm.host.text(data, "explosionShape");
        if let Some(parts) = self.parts(vm, &file).filter(|_| !file.is_empty()) {
            let sequence = parts.model.find_sequence("ambient").unwrap_or(0);
            if let Some(sequence) = parts.model.sequences.get(sequence) {
                life = sequence.duration / n(vm, "playSpeed").max(0.01);
            }
        }
        fx.explosions.push(Explosion {
            data,
            at,
            normal: unit(blast.normal),
            turn: fx.dice.part() * TAU,
            age: -delay.max(0.) / 1000.,
            life,
            begun: false,
            flows: Vec::new(),
        });
    }

    fn go_off(&mut self, vm: &mut Vm<Sim>, fx: &mut Effects, one: &mut Explosion, sight: &Sight) {
        let data = one.data;
        let n = |vm: &Vm<Sim>, name| vm.host.number(data, name);
        if let Some(emitter) = vm.host.reference(data, "particleEmitter") {
            if let Some(jet) = fx.particles.jet(vm, emitter) {
                let how = (n(vm, "particleRadius"), n(vm, "particleDensity") as u32);
                fx.particles
                    .burst(&jet, one.at, one.normal, how, &mut fx.dice);
            }
        }
        for i in 0..EMITTERS {
            let emitter = vm
                .host
                .find(&vm.host.text_at(data, "emitter", &i.to_string()));
            if let Some(jet) = emitter.and_then(|id| fx.particles.jet(vm, id)) {
                one.flows.push(Flow::new(jet, &mut fx.dice));
            }
        }
        if let Some(wave) = vm.host.reference(data, "shockwave") {
            fx.rings
                .push(rings::Ring::wave(vm, wave, one.at, one.normal));
        }
        if let Some(debris) = vm.host.reference(data, "debris") {
            let count = fx
                .dice
                .near([n(vm, "debrisNum"), n(vm, "debrisNumVariance")]);
            for _ in 0..(count.round() as usize).min(100) {
                let mut between = |low, high| {
                    let (low, high) = (n(vm, low), n(vm, high));
                    (low + (high - low) * fx.dice.part()).to_radians()
                };
                let theta = between("debrisThetaMin", "debrisThetaMax");
                let phi = between("debrisPhiMin", "debrisPhiMax");
                let speed = [n(vm, "debrisVelocity"), n(vm, "debrisVelocityVariance")];
                let speed = fx.dice.near(speed);
                let velocity = tilt(one.normal, theta, phi).map(|n| n * speed);
                let place = Transform {
                    position: add(one.at, one.normal, 0.1),
                    rotation: matrix::IDENTITY,
                };
                let piece = debris::Piece::new(vm, debris, place, velocity, &mut fx.dice);
                fx.pieces.push(piece);
            }
        }
        if vm.host.is_on(data, "shakeCamera") {
            let radius = n(vm, "camShakeRadius");
            let away = super::length(add(one.at, sight.eye.position, -1.));
            if away < radius {
                let near = 1. / (1. + FADE * away / radius).powi(2);
                let amount: Vector = vm.host.floats(data, "camShakeAmp");
                fx.shakes.push(Shake {
                    frequency: vm.host.floats(data, "camShakeFreq"),
                    amount: amount.map(|n| n * near),
                    start: start(&mut fx.dice),
                    fade: n(vm, "camShakeFalloff"),
                    age: 0.,
                    life: n(vm, "camShakeDuration").max(0.01),
                });
            }
        }
    }
    pub(super) fn explosions(
        &mut self,
        vm: &mut Vm<Sim>,
        fx: &mut Effects,
        sight: &Sight,
        seconds: f32,
        wind: Vector,
    ) {
        let mut all = std::mem::take(&mut fx.explosions);
        for one in &mut all {
            one.age += seconds;
            if one.age < 0. {
                continue;
            }
            if !one.begun {
                one.begun = true;
                self.go_off(vm, fx, one, sight);
            }
            let path = Path {
                from: one.at,
                to: one.at,
                axis: one.normal,
                velocity: [0.; 3],
            };
            for flow in &mut one.flows {
                fx.particles.flow(flow, path, seconds, wind, &mut fx.dice);
            }
            self.explosion_shape(vm, one, sight);
        }
        // Emitters have a life of their own, but none goes on forever.
        all.retain(|one| {
            let throws = one
                .flows
                .iter()
                .any(|flow| flow.is_timed() && !flow.is_over());
            !one.begun || one.age < one.life || throws
        });
        fx.explosions = all;
    }
    fn explosion_shape(&mut self, vm: &mut Vm<Sim>, one: &Explosion, sight: &Sight) {
        let file = vm.host.text(one.data, "explosionShape");
        if file.is_empty() || one.age >= one.life || vm.host.get(one.data).is_none() {
            return;
        }
        let part = one.age / one.life.max(1e-3);
        let sizes: [(f32, Vector); SIZES] = std::array::from_fn(|i| {
            let time = keyed(vm, one.data, "times", i, if i == 0 { 0. } else { 1. });
            let text = vm.host.text_at(one.data, "sizes", &i.to_string());
            let size = if text.is_empty() {
                [1.; 3]
            } else {
                matrix::numbers(&text)
            };
            (time, size)
        });
        let next = sizes[1..].iter().position(|(time, _)| *time >= part);
        let next = next.unwrap_or(SIZES - 2);
        let ((from, a), (to, b)) = (sizes[next], sizes[next + 1]);
        let mix = ((part - from) / (to - from).max(1e-6)).clamp(0., 1.);
        let scale: Vector = vm.host.floats(one.data, "explosionScale");
        let scale = std::array::from_fn(|i| scale[i] * (a[i] + (b[i] - a[i]) * mix));

        let rotation = if vm.host.is_on(one.data, "faceViewer") {
            // The shape's front is its Y axis.
            let front = unit(add(sight.eye.position, one.at, -1.));
            let (x, z) = sides(front);
            let (sin, cos) = one.turn.sin_cos();
            let right = std::array::from_fn(|i| x[i] * cos + z[i] * sin);
            matrix::transpose([right, front, super::cross(right, front)])
        } else {
            let (x, y) = sides(one.normal);
            matrix::transpose([x, y, one.normal])
        };
        let place = Transform {
            position: one.at,
            rotation,
        };
        self.playing(vm, &file, place, scale, part, sight);
    }
}
/// Somewhere in the first second of each wave.
fn start(dice: &mut Dice) -> Vector {
    std::array::from_fn(|i| if i == 0 { 0. } else { dice.part() })
}
