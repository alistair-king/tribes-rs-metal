//! Offline flying-vehicle translation. See docs/flight-evidence.md.
use super::{rotated, Body, Combat, Condition, UP, V};
use crate::{collision::World, settings::vehicle::flight::Flight};

#[derive(Default, Clone, Copy)]
pub(crate) struct Controls {
    pub right: f32,
    pub forward: f32,
    pub jet: bool,
    pub look: [f32; 2],
}

#[derive(Default)]
pub(super) struct Motion {
    active: bool,
    pub(super) crash: Option<(u32, V)>,
    jetting: bool,
    pub(super) velocity: V,
    pub(super) offset: V,
    anchor: V,
    base: [f32; 4],
    steering: [f32; 2],
    omega: V,
}

impl Motion {
    fn turn(&mut self, config: Flight, look: [f32; 2], local: V, up: V, dt: f32) -> [f32; 4] {
        let speed = local.length();
        let slow = (1. - speed / config.automatic).max(0.);
        let damping = if slow > 0. {
            config
                .input_damping
                .powf(dt / crate::movement::ENERGY_INTERVAL)
        } else {
            1.
        };
        for (angle, delta) in self.steering.iter_mut().zip(look) {
            *angle = (*angle + delta).clamp(-config.angle, config.angle) * damping;
        }
        let [yaw, pitch] = self.steering.map(|v| {
            let t = v / config.angle;
            t * t.abs()
        });
        // Torque in the local right, forward, up basis. Dampen pitch at low
        // speed and bank into turns. World up expressed locally gives the tilt.
        let torque = V(
            pitch * config.steering - up.1 * slow * config.level,
            yaw * config.bank + up.0 * config.level - local.0 * config.roll,
            -yaw * config.steering,
        ) - self.omega * config.rotational_drag;
        self.omega = self.omega + torque * (dt / config.mass);
        let speed = self.omega.length();
        if speed < 1e-7 {
            return [0., 0., 0., 1.];
        }
        let (s, c) = (-0.5 * dt * speed).sin_cos();
        let V(x, y, z) = self.omega * (s / speed);
        [x, y, z, c]
    }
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
    pub(super) fn translate(&mut self, world: &World, delta: V, center: V) -> Option<V> {
        // Sweep hull corners and centre. Leave tangential velocity for sliding.
        let length = delta.length();
        if length < 1e-8 {
            return None;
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
        let before = self.motion.velocity;
        if let Some(n) = normal {
            self.motion.velocity = self.motion.velocity.planar(n);
            distance = (distance - 0.002).max(0.);
        }
        self.motion.offset = self.motion.offset + delta * (distance / length);
        self.origin = self.motion.anchor + self.motion.offset;
        self.center = self.origin + rotated(self.rotation, center);
        normal.map(|_| before - self.motion.velocity)
    }
}
impl Combat {
    pub(crate) fn flight_step(
        &mut self,
        world: &World,
        input: Option<(usize, Controls)>,
        dt: f32,
    ) -> Result<(), String> {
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
            if input.is_none_or(|(id, _)| id != index) {
                body.motion.steering = [0.; 2];
            }
            let input = input
                .filter(|(id, _)| *id == index)
                .map(|(_, u)| u)
                .unwrap_or_default();
            if !body.motion.active {
                if input.forward == 0. && input.right == 0. && !input.jet && input.look == [0.; 2] {
                    continue;
                }
                body.motion.anchor = body.origin;
                body.motion.base = body.rotation;
                body.motion.active = true;
            }
            let config = pilot.flight;
            body.motion
                .jets(config, input.jet, &mut body.damage.energy, dt);
            let local = body.local(body.motion.velocity);
            let up = body.local(UP);
            let turn = body.motion.turn(config, input.look, local, up, dt);
            if turn != [0., 0., 0., 1.] {
                body.rotation = crate::shape::armour::compose_rotation(body.rotation, turn)
                    .expect("unit flight rotation");
                body.center = body.origin + rotated(body.rotation, model.center);
            }
            let mut force = config.force(local, input, body.motion.jetting);
            let gravity = self.settings.tuning.gravity;
            force.2 += config.lift(world, body.origin, gravity);
            let acceleration = rotated(body.rotation, force) * (1. / config.mass) - UP * gravity;
            body.motion.velocity = body.motion.velocity + acceleration * dt;
            if let Some(delta) = body.translate(world, body.motion.velocity * dt, model.center) {
                let speed = delta.length();
                if let Some(&(_, voice)) = pilot
                    .crash
                    .iter()
                    .find(|(threshold, _)| speed >= *threshold)
                {
                    body.motion.crash = Some((voice, body.origin));
                }
                body.previous = body.damage.condition;
                body.damage = body.rules.update(
                    body.damage,
                    body.center,
                    None,
                    crate::settings::static_damage::Change::Impact {
                        origin: body.origin,
                        delta,
                    },
                    self.time_ms,
                )?;
                body.state
                    .set_destroyed(body.damage.condition == Condition::Destroyed);
            }
        }
        Ok(())
    }
    pub(crate) fn flight_audio(&self, eye: V, right: V) -> ([u32; 2], [[f32; 2]; 2]) {
        let mut voices = [0; 2];
        let mut mix = [[0.; 2]; 2];
        let Some(pilot) = self
            .settings
            .vehicles
            .get("scoutflyer")
            .and_then(|v| v.lifecycle.pilot.as_ref())
        else {
            return (voices, mix);
        };
        voices = pilot.loops;
        for body in self.tracking.vehicles.iter().filter(|b| {
            b.model == "scoutflyer" && !b.deleted() && b.damage.condition != Condition::Destroyed
        }) {
            let d = body.origin - eye;
            for (i, channel) in mix.iter_mut().enumerate() {
                if i == 1 && !body.motion.jetting {
                    continue;
                }
                let gain = self.settings.sounds[voices[i] as usize - 1].gain(d.length());
                if gain > channel[0] {
                    *channel = [gain, crate::combat::stereo_pan(d, right)];
                }
            }
        }
        (voices, mix)
    }
    pub(crate) fn flight_status(&self, i: usize) -> Option<(f32, f32)> {
        let body = self.tracking.vehicles.get(i)?;
        Some((
            body.motion.velocity.length(),
            body.damage.energy / body.instance.maximum,
        ))
    }
    pub(crate) fn flight_pose(&self, i: usize) -> Option<(V, [f32; 4])> {
        let body = self.tracking.vehicles.get(i)?;
        body.motion.active.then_some((body.origin, body.rotation))
    }
    pub(crate) fn flight_rotation(&self, i: usize) -> Option<([f32; 4], V)> {
        let body = self.tracking.vehicles.get(i)?;
        if !body.motion.active || body.motion.base == body.rotation {
            return None;
        }
        let [x, y, z, w] = body.motion.base;
        let q = crate::shape::armour::compose_rotation(body.rotation, [-x, -y, -z, w]).ok()?;
        let pivot = body.motion.anchor;
        Some((q, pivot - rotated(q, pivot)))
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
            angle: 1.,
            steering: 20.,
            bank: 10.,
            level: 4.,
            input_damping: 0.5,
            rotational_drag: 3.,
            roll: 1.,
        }
    }
    #[test]
    fn steering_clamps_damps_and_banks() {
        let mut m = Motion::default();
        let config = config();
        let dt = crate::movement::ENERGY_INTERVAL;
        let q = m.turn(config, [3., 1.], V::default(), UP, dt);
        assert_eq!(m.steering, [0.5, 0.5]);
        let f = rotated(q, V(0., 1., 0.));
        assert!(f.0 > 0. && f.2 > 0.);
        assert!(rotated(q, V(1., 0., 0.)).2 < 0.);
        m.turn(config, [0.; 2], V(0., config.automatic, 0.), UP, dt);
        assert_eq!(m.steering, [0.5, 0.5]);
        m.turn(config, [-0.5, -0.5], V::default(), UP, dt);
        assert_eq!(m.steering, [0., 0.]);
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
                    look: [0.; 2],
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
