//! Player movement over the ground, by jet and through water. Its forces follow
//! the armour's script values. How they combine was tuned by feel and against
//! recordings of the original game.
use crate::collision::{World, UP, V};

/// Seconds in one step of the movement.
pub(crate) const DT: f32 = 0.008;
/// Scripts give the use of energy for this many seconds.
const ENERGY_INTERVAL: f32 = 0.032;

/// The script values of an armour under water.
#[derive(Clone, Copy)]
pub(crate) struct Underwater {
    pub density: f32,
    pub drag: f32,
    pub forward: f32,
    pub backward: f32,
    pub side: f32,
    pub jet: f32,
    pub vertical: f32,
    pub drain: f32,
}
/// The script values of an armour. Forces are divided by the mass.
#[derive(Clone, Copy)]
pub(crate) struct Armour {
    pub underwater: Underwater,
    pub mass: f32,
    pub capacity: f32,
    pub drain: f32,
    pub min_jet: f32,
    pub forward: f32,
    pub backward: f32,
    pub side: f32,
    pub run: f32,
    pub jump: f32,
    pub jet: f32,
    pub tilt: f32,
    pub jet_speed: f32,
    pub run_angle: f32,
    pub jump_angle: f32,
    pub horiz_max: f32,
    pub horiz_resist: f32,
    pub horiz_factor: f32,
    pub up_max: f32,
    pub up_resist: f32,
    pub up_factor: f32,
    pub impact: f32,
}

#[derive(Default)]
pub(crate) struct Body {
    /// Position of the feet.
    pub pos: V,
    pub velocity: V,
    /// The slope underfoot.
    pub support: Option<V>,
    pub pending_jump: bool,
    pub jetting: bool,
    /// Out of energy. The jets restart once the key is released.
    pub exhausted: bool,
}
/// What the player asks for. `forward` and `right` run from -1 to 1.
#[derive(Clone, Copy, Default)]
pub(crate) struct Push {
    pub yaw: f32,
    pub forward: f32,
    pub right: f32,
    pub jump: bool,
    pub jet: bool,
}
/// The liquid around a player. `coverage` is 0 when dry and 1 when submerged.
#[derive(Clone, Copy, Default)]
pub(crate) struct Medium {
    pub coverage: f32,
    pub density: f32,
    pub viscosity: f32,
}

impl Body {
    /// Change velocity and energy for one step of `DT`.
    pub fn accelerate(
        &mut self,
        mut a: Armour,
        mut gravity: f32,
        medium: Medium,
        push: Push,
        recharge: f32,
        energy: &mut f32,
    ) {
        let (sin, cos) = push.yaw.sin_cos();
        let forward = V(sin, cos, 0.);
        let right = V(cos, -sin, 0.);
        let mut v = self.velocity;
        let mut vertical = 1.;
        // Apply fluid resistance before traction so a grounded player can
        // still reach walking speed.
        let coverage = medium.coverage;
        if coverage > 0. {
            let wet = a.underwater;
            let blend = |dry: f32, submerged: f32| dry + coverage * (submerged - dry);
            a.forward = blend(a.forward, wet.forward);
            a.backward = blend(a.backward, wet.backward);
            a.side = blend(a.side, wet.side);
            a.jet = blend(a.jet, wet.jet);
            a.drain = blend(a.drain, wet.drain);
            vertical = blend(1., wet.vertical);
            gravity *= 1. - coverage * medium.density / wet.density;
            v = v * (-coverage * medium.viscosity * wet.drag * DT).exp();
        }
        let axes = V(push.forward, push.right, 0.).limited(1.);
        let wish = forward * axes.0 + right * axes.1;
        let jump = std::mem::take(&mut self.pending_jump);
        if let Some(n) = self.support {
            if jump && n.2 >= a.jump_angle.to_radians().cos() {
                v = v + UP * a.jump;
            } else if !push.jump && n.2 >= a.run_angle.to_radians().cos() {
                let speed = if axes.0 >= 0. { a.forward } else { a.backward };
                let target = forward * (speed * axes.0) + right * (a.side * axes.1);
                let tangent = target.planar(n);
                let goal = tangent * (target.length() / tangent.length().max(0.001));
                v = v + (goal - v).limited(a.run * DT);
                // Ground traction cancels gravity along a walkable face.
                v = v + UP.planar(n) * (gravity * DT);
            }
        }
        v = v - UP * (gravity * DT);
        if !push.jet {
            self.exhausted = false;
        }
        self.jetting = push.jet && !self.exhausted && *energy >= a.min_jet;
        if self.jetting {
            // Reserve lift when taking off. At 80% horizontal thrust from
            // rest the remaining vertical component cannot overcome gravity.
            let tilt = if v.2 < 2. { a.tilt.min(0.5) } else { a.tilt };
            let lateral = wish * (tilt * (1. - v.dot(wish) / a.jet_speed).clamp(0., 1.));
            let thrust = lateral + UP * (vertical * (1. - lateral.dot(lateral)).sqrt());
            v = v + thrust * (a.jet * DT);
            *energy = (*energy - a.drain * DT / ENERGY_INTERVAL).max(0.);
            if *energy < a.min_jet {
                self.exhausted = true;
            }
        } else {
            *energy = (*energy + recharge * DT / ENERGY_INTERVAL).min(a.capacity);
        }
        self.velocity = v;
    }

    /// Apply speed limits, then move for one step of `DT`. `contact` runs after
    /// each part of the move with the position and velocity before it.
    pub fn travel(&mut self, a: &Armour, world: &World, mut contact: impl FnMut(&Self, V, V)) {
        let v = self.velocity;
        let horizontal = V(v.0, v.1, 0.);
        let speed = horizontal.length();
        let max = (speed - (speed - a.horiz_resist).max(0.) * a.horiz_factor * DT).min(a.horiz_max);
        self.velocity = horizontal.limited(max)
            + UP * (v.2 - (v.2 - a.up_resist).max(0.) * a.up_factor * DT).clamp(-100., a.up_max);
        // Bound travel between contacts even during high-speed dives.
        let steps = (self.velocity.length() * DT / 0.2).ceil().max(1.) as usize;
        self.support = None;
        for _ in 0..steps {
            let (from, before) = (self.pos, self.velocity);
            self.pos = self.pos + self.velocity * (DT / steps as f32);
            // A later part of the step may just miss the ground of an earlier one.
            let support = world.resolve(&mut self.pos, &mut self.velocity);
            self.support = support.or(self.support);
            contact(self, from, before);
        }
    }
}
