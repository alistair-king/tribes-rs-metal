//! Explosions, as the moments that players see and hear. Damage is up to
//! scripts, so nothing here changes the game.
use super::{sound::Place, Sim, TICK};
use crate::engine::{matrix::Vector, vm::Vm};

/// Milliseconds after which nobody will draw it any more.
const KEEP: u32 = 4 * TICK;
/// Explosions can start others, but not without end.
const DEPTH: usize = 3;

// Particles are next.
#[allow(dead_code)]
#[derive(Clone)]
pub struct Blast {
    /// ExplosionData.
    pub data: u32,
    pub at: Vector,
    pub normal: Vector,
    /// Milliseconds of game time.
    pub time: u32,
}

impl Vm<Sim> {
    /// The end of a projectile.
    pub(super) fn blast(&mut self, id: u32, at: Vector, normal: Vector) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let wet = self.host.liquid(at, 0.01).is_some();
        let wet = wet.then(|| self.host.reference(data, "underwaterExplosion"));
        let explosion = wet.flatten().or(self.host.reference(data, "explosion"));
        self.explosion(explosion, at, normal, 0);
    }
    /// The end of a building, a vehicle or a body.
    pub(super) fn blow_up(&mut self, id: u32) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let [low, high] = self.world_box(id);
        let at = std::array::from_fn(|i| (low[i] + high[i]) / 2.);
        let wet = self.host.liquid(at, 0.01).is_some();
        let wet = wet.then(|| self.host.reference(data, "underwaterExplosion"));
        let explosion = wet.flatten().or(self.host.reference(data, "explosion"));
        self.explosion(explosion, at, [0., 0., 1.], 0);
    }
    fn explosion(&mut self, data: Option<u32>, at: Vector, normal: Vector, depth: usize) {
        let Some(data) = data.filter(|_| depth < DEPTH) else {
            return;
        };
        self.sound_of(data, "soundProfile", Place::At(at));
        let time = self.host.time;
        self.host.blasts.push(Blast {
            data,
            at,
            normal,
            time,
        });
        for i in 0..5 {
            let field = self.host.text_at(data, "subexplosion", &i.to_string());
            let sub = crate::engine::vm::Objects::find(&self.host, &field);
            self.explosion(sub, at, normal, depth + 1);
        }
    }
    pub(super) fn forget_blasts(&mut self) {
        let now = self.host.time;
        self.host.blasts.retain(|blast| blast.time + KEEP > now);
    }
}
