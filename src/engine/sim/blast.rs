//! Moments that players see and hear: explosions, splashes, broken things and
//! spent shells. Damage is up to scripts, so nothing here changes the game.
use super::{sound::Place, Sim, TICK};
use crate::engine::{
    matrix::{self, Transform, Vector},
    vm::{Objects, Vm},
};
use std::rc::Rc;

/// Milliseconds after which nobody will draw it any more.
const KEEP: u32 = 8 * TICK;
/// Explosions can start others, but not without end.
const DEPTH: usize = 3;
const PARTS: usize = 5;

#[derive(Clone)]
pub struct Blast {
    /// Counts up, so that each is drawn once.
    pub number: u32,
    /// Its class says what happens: ExplosionData, SplashData, DecalData,
    /// ParticleEmitterData for dust, DebrisData for a single piece, or the
    /// datablock of a shape that breaks.
    pub data: u32,
    pub at: Transform,
    pub normal: Vector,
    pub velocity: Vector,
    pub skin: Option<Rc<str>>,
    pub dust: Option<Dust>,
    /// Milliseconds of game time.
    time: u32,
}
/// What a foot throws up: how much, how far from it, and a colour with its
/// opacity at the start and at the end.
#[derive(Clone, Copy)]
pub struct Dust {
    pub count: u32,
    pub radius: f32,
    pub color: [f32; 5],
}
#[derive(Default)]
pub(super) struct Blasts {
    pub recent: Vec<Blast>,
    count: u32,
    seed: u32,
}
impl Blasts {
    /// Four numbers from 0 to 1.
    pub fn dice(&mut self) -> [f32; 4] {
        std::array::from_fn(|_| {
            self.seed = self
                .seed
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            (self.seed >> 16) as f32 / 65_536.
        })
    }
}

fn still(position: Vector) -> Transform {
    Transform {
        position,
        rotation: matrix::IDENTITY,
    }
}

impl Vm<Sim> {
    pub(super) fn show(&mut self, data: u32, at: Transform, normal: Vector, velocity: Vector) {
        let time = self.host.time;
        let blasts = &mut self.host.blasts;
        blasts.count += 1;
        blasts.recent.push(Blast {
            number: blasts.count,
            data,
            at,
            normal,
            velocity,
            skin: None,
            dust: None,
            time,
        });
    }
    /// A flat mark on a surface. `up` is where its top points.
    pub(super) fn stamp(&mut self, decal: u32, at: Vector, normal: Vector, up: Vector) {
        self.show(decal, still(at), normal, up);
    }
    /// Dust of a foot, from an emitter.
    pub(super) fn dust(&mut self, emitter: u32, at: Vector, dust: Dust) {
        self.show(emitter, still(at), [0., 0., 1.], [0.; 3]);
        if let Some(blast) = self.host.blasts.recent.last_mut() {
            blast.dust = Some(dust);
        }
    }
    /// The explosion that suits the place, dry or under water.
    fn explode_there(&mut self, data: u32, at: Vector, normal: Vector) {
        let wet = self.host.liquid(at, 0.01).is_some();
        let wet = wet.then(|| self.host.reference(data, "underwaterExplosion"));
        let explosion = wet.flatten().or(self.host.reference(data, "explosion"));
        self.explosion(explosion, still(at), normal, 0);
    }
    /// The end of a projectile.
    pub(super) fn blast(&mut self, id: u32, at: Vector, normal: Vector) {
        if let Some(data) = self.host.reference(id, "dataBlock") {
            self.explode_there(data, at, normal);
        }
    }
    /// The end of a building, a vehicle or a body.
    pub(super) fn blow_up(&mut self, id: u32) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let up = [0., 0., 1.];
        let middle = super::space::center(self.world_box(id));
        self.explode_there(data, middle, up);
        if self.host.reference(data, "debris").is_some() {
            let place = self.host.transform(id);
            let velocity = super::space::array(self.host.shape(id).body.velocity);
            self.show(data, place, up, velocity);
            let skin = self.host.targets.skin(id);
            let skin = skin.and_then(|tag| self.expand_tag(&tag, &[]));
            if let Some(blast) = self.host.blasts.recent.last_mut() {
                blast.skin = skin.map(|skin| skin.as_str().into());
            }
        }
    }
    pub(super) fn explosion(
        &mut self,
        data: Option<u32>,
        at: Transform,
        normal: Vector,
        depth: usize,
    ) {
        let Some(data) = data.filter(|_| depth < DEPTH) else {
            return;
        };
        self.sound_of(data, "soundProfile", Place::At(at.position));
        self.show(data, at, normal, [0.; 3]);
        for i in 0..PARTS {
            let part = self.host.text_at(data, "subexplosion", &i.to_string());
            let part = self.host.find(&part);
            self.explosion(part, at, normal, depth + 1);
        }
    }
    /// Something goes through the surface of a liquid.
    pub(super) fn splash_at(&mut self, data: u32, at: Vector) {
        if let Some(splash) = self.host.reference(data, "splash") {
            self.show(splash, still(at), [0., 0., 1.], [0.; 3]);
        }
    }
    pub(super) fn forget_blasts(&mut self) {
        let now = self.host.time;
        let recent = &mut self.host.blasts.recent;
        recent.retain(|blast| blast.time + KEEP > now);
    }
}
