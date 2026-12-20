//! Offline flying-vehicle translation. See docs/flight-evidence.md.
use super::{rotated, Body, Combat, Condition, UP, V};
use crate::{collision::World, settings::vehicle::flight::Flight};

#[derive(Default, Clone, Copy)]
pub(crate) struct Controls {
    pub right: f32,
    pub forward: f32,
    pub jet: bool,
}

#[derive(Default)]
pub(super) struct Motion {
    active: bool,
    jetting: bool,
    pub(super) velocity: V,
    pub(super) offset: V,
    anchor: V,
}

impl Motion {
    fn jets(&mut self, config: Flight, held: bool, energy: &mut f32, dt: f32) {
        self.jetting = held && (self.jetting || *energy >= config.threshold);
        if self.jetting {
            *energy -= config.drain * dt / crate::movement::ENERGY_INTERVAL;
            if *energy < 0. {
                *energy = 0.;
                self.jetting = false;
            }
        }
    }
}
impl Flight {
    // Local +Y points forward. Reverse boost and lateral thrust are
    // independent of the forward speed gate.
    fn force(self, vel: V, input: Controls, jetting: bool) -> V {
        let speed = vel.length();
        let slow = self.damping * (1. - speed / self.automatic).max(0.);
        let mut f = V(
            input.right * self.thrust - vel.0 * (slow + self.sideways * speed),
            -vel.1 * slow,
            -vel.2 * self.vertical * speed,
        ) - vel * self.drag;
        if speed < self.limit {
            f.1 += input.forward * self.thrust;
        }
        if jetting {
            if input.forward == 0. {
                f.2 += self.jet * self.boost;
            } else if input.forward < 0. {
                f.1 -= self.jet;
            } else if speed < self.limit {
                f.1 += self.jet;
            }
        }
        f
    }
    fn lift(self, world: &World, origin: V, gravity: f32) -> f32 {
        let weight = self.mass * gravity;
        let error = world
            .cast(origin, UP * (-self.hover - 10.))
            .map_or(1., |hit| (origin.2 - hit.2 - self.hover) * 0.1);
        if error < 0. {
            weight - error * self.jet
        } else {
            weight * (1. - 0.1 * error)
        }
    }
}

impl Body {
    pub(super) fn translate(&mut self, world: &World, delta: V, center: V) {
        // Sweep hull corners and centre. Leave tangential velocity for sliding.
        let length = delta.length();
        if length < 1e-8 {
            return;
        }
        let mut distance = length;
        let mut normal = None;
        for i in 0..9 {
            let sign = |bit| if i & bit == 0 { -1. } else { 1. };
            let V(x, y, z) = self.half;
            let corner = if i == 8 {
                V::default()
            } else {
                rotated(self.rotation, V(x * sign(1), y * sign(2), z * sign(4)))
            };
            let from = self.center + corner;
            if let Some((p, n)) = world.cast_normal(from, delta) {
                let d = (p - from).length();
                if d <= distance && n.dot(delta) < 0. {
                    distance = d;
                    normal = Some(n);
                }
            }
        }
        if let Some(n) = normal {
            self.motion.velocity = self.motion.velocity.planar(n);
            distance = (distance - 0.002).max(0.);
        }
        self.motion.offset = self.motion.offset + delta * (distance / length);
        self.origin = self.motion.anchor + self.motion.offset;
        self.center = self.origin + rotated(self.rotation, center);
    }
}
impl Combat {
    pub(crate) fn flight_step(&mut self, world: &World, input: Option<(usize, Controls)>, dt: f32) {
        for (index, body) in self.tracking.vehicles.iter_mut().enumerate() {
            let model = &self.settings.vehicles[&body.model];
            let Some(pilot) = &model.lifecycle.pilot else {
                continue;
            };
            if body.damage.condition != Condition::Enabled
                || body.instance.immobilized
                || body.deleted()
            {
                continue;
            }
            let input = input
                .filter(|(id, _)| *id == index)
                .map(|(_, u)| u)
                .unwrap_or_default();
            if !body.motion.active {
                if input.forward == 0. && input.right == 0. && !input.jet {
                    continue;
                }
                body.motion.anchor = body.origin;
                body.motion.active = true;
            }
            let config = pilot.flight;
            body.motion
                .jets(config, input.jet, &mut body.damage.energy, dt);
            let local = body.local(body.motion.velocity);
            let mut force = config.force(local, input, body.motion.jetting);
            let gravity = self.settings.tuning.gravity;
            force.2 += config.lift(world, body.origin, gravity);
            let acceleration = rotated(body.rotation, force) * (1. / config.mass) - UP * gravity;
            body.motion.velocity = body.motion.velocity + acceleration * dt;
            body.translate(world, body.motion.velocity * dt, model.center);
        }
    }
    pub(crate) fn flight_status(&self, i: usize) -> Option<(f32, f32)> {
        let body = self.tracking.vehicles.get(i)?;
        Some((
            body.motion.velocity.length(),
            body.damage.energy / body.instance.maximum,
        ))
    }
    pub(crate) fn flight_position(&self, i: usize) -> Option<V> {
        let body = self.tracking.vehicles.get(i)?;
        body.motion.active.then_some(body.origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Flight {
        Flight {
            mass: 10.,
            drag: 1.,
            automatic: 4.,
            damping: 2.,
            sideways: 0.,
            vertical: 0.,
            thrust: 30.,
            limit: 10.,
            jet: 15.,
            boost: 2.,
            threshold: 10.,
            drain: 4.,
            hover: 3.,
        }
    }
    #[test]
    fn boost_threshold_only_gates_start() {
        let mut m = Motion::default();
        let mut energy = 10.;
        let dt = crate::movement::ENERGY_INTERVAL;
        for (held, left, active) in [
            (true, 6., true),
            (true, 2., true),
            (false, 2., false),
            (true, 2., false),
        ] {
            m.jets(config(), held, &mut energy, dt);
            assert_eq!((energy, m.jetting), (left, active));
        }
    }
    #[test]
    fn boost_axis_and_forward_speed_gate() {
        let flight = config();
        let force = |forward, speed| {
            flight.force(
                V(0., speed, 0.),
                Controls {
                    forward,
                    right: 1.,
                    jet: true,
                },
                true,
            )
        };
        assert_eq!(force(0., 0.), V(30., 0., 30.));
        assert_eq!(force(1., 0.), V(30., 45., 0.));
        assert_eq!(force(-1., 0.), V(30., -45., 0.));
        assert_eq!(force(1., 10.), V(30., -10., 0.));
        assert_eq!(force(-1., 10.), V(30., -25., 0.));
    }
    #[test]
    fn hover_height_balances_gravity() {
        let mut w = World::empty();
        w.insert(V(-10., -10., 0.), V(10., -10., 0.), V(0., 10., 0.));
        let lift = |height| config().lift(&w, UP * height, 10.);
        assert_eq!(lift(3.), 100.);
        assert!(lift(2.) > 100. && lift(4.) < 100.);
        assert_eq!(lift(14.), 90.);
    }
}
