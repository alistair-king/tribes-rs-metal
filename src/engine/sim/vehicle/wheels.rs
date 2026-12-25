//! Vehicles on wheels: springs, tyres, the engine and the brakes.
use super::{v, Around, Rigid, Vehicle, STEP};
use crate::{
    collision::{Block, UP, V},
    engine::{model::Model, sim::Sim, vm::Vm},
};

/// Two wheels whose places along the body differ by less are a pair.
const PAIRED: f32 = 0.5;
/// Slower than this, a wheel stands still.
const STILL: f32 = 0.02;
const SOLID: [&str; 7] = [
    "Terrain",
    "Interior",
    "StaticShape",
    "StaticTS",
    "ForceField",
    "Vehicle",
    "Player",
];

pub(super) struct Wheel {
    /// In the names of its sequences.
    pub number: usize,
    /// Where it touches the ground with its spring pressed together, and the
    /// way from there to where it hangs free.
    rest: V,
    spring: V,
    /// The wheel on the other side.
    pair: Option<usize>,
    steers: bool,
    /// From 0, pressed together, to 1.
    pub extension: f32,
    /// Where it touches the ground, and the normal there.
    ground: Option<(V, V)>,
    /// Radians a second, and part of a turn.
    speed: f32,
    pub turned: f32,
    /// How far the tyre is bent along and across.
    along: f32,
    across: f32,
}

impl Wheel {
    pub(super) fn state(&self) -> [f32; 3] {
        [self.speed, self.along, self.across]
    }
    pub(super) fn contact(&self) -> Option<crate::engine::matrix::Vector> {
        self.ground.map(|(V(x, y, z), _)| [x, y, z])
    }
}

/// The wheels a model has nodes and sequences for.
fn find(model: &Model) -> Vec<Wheel> {
    let mut wheels: Vec<Wheel> = Vec::new();
    for (number, node, spring) in model.wheels() {
        let at = |part: f32| v(model.pose(&[(spring, part)]).nodes[node].position);
        let (free, pressed) = (at(0.), at(1.));
        let this = wheels.len();
        let mut near = wheels.iter();
        let pair = near.position(|other| (other.rest.1 - pressed.1).abs() < PAIRED);
        let (rest, spring) = match pair {
            // Both sides are made exactly alike.
            Some(other) => {
                wheels[other].pair = Some(this);
                let V(x, y, z) = wheels[other].rest;
                (V(-x, y, z), wheels[other].spring)
            }
            None => (pressed, V(0., 0., free.2 - pressed.2)),
        };
        wheels.push(Wheel {
            number,
            rest,
            spring,
            pair,
            steers: model.find_sequence(&format!("turn{number}")).is_some(),
            extension: 1.,
            ground: None,
            speed: 0.,
            turned: 0.,
            along: 0.,
            across: 0.,
        });
    }
    wheels
}

fn unit(a: V) -> V {
    a * (1. / a.length().max(1e-9))
}

impl Vm<Sim> {
    fn wheels_of(&mut self, id: u32) -> Vec<Wheel> {
        let vehicle = self.host.vehicles.get_mut(&id);
        let known = vehicle.and_then(|vehicle| vehicle.wheels.take());
        known.unwrap_or_else(|| self.shape_model(id).map_or(Vec::new(), |m| find(&m)))
    }
    pub(in crate::engine::sim) fn receive_wheels(&mut self, id: u32, states: &[[f32; 3]]) {
        let mut wheels = self.wheels_of(id);
        for (wheel, state) in wheels.iter_mut().zip(states) {
            [wheel.speed, wheel.along, wheel.across] = *state;
        }
        self.host.vehicles.entry(id).or_default().wheels = Some(wheels);
    }
    pub(super) fn roll(
        &mut self,
        id: u32,
        data: u32,
        vehicle: &mut Vehicle,
        rigid: &mut Rigid,
        around: &Around,
    ) {
        let model = self.shape_model(id);
        let known = vehicle.wheels.take();
        let mut wheels = known.unwrap_or_else(|| model.map_or(Vec::new(), |m| find(&m)));
        let radius = self.host.number(data, "tireRadius");
        let [_, throttle] = vehicle.axes;
        let mut rolling = wheels.iter().map(|w| w.speed).sum::<f32>() * radius;
        if rolling.abs() < STILL {
            rolling = 0.;
        }
        let against = throttle * rolling < 0.;
        // Braking lasts until it stands.
        vehicle.brakes = against;
        self.extend(id, radius, &mut wheels, rigid);
        self.drive(data, vehicle, &mut wheels, rigid, around);
        vehicle.wheels = Some(wheels);
    }

    /// Let the wheels down to the ground.
    fn extend(&mut self, id: u32, radius: f32, wheels: &mut [Wheel], rigid: &Rigid) {
        let mask = self.types(&SOLID);
        let crew = self.host.crew(id);
        let sides = rigid.axes();
        for wheel in wheels {
            let rest = rigid.point(wheel.rest);
            let spring = rigid.point(wheel.spring) - rigid.position;
            let tyre = Block {
                center: rest - spring + sides[2] * radius,
                half: V(radius * 0.5, radius, radius),
                sides,
            };
            let hit = self.with_world(|_, world| world.sweep_block(tyre, spring * 2., mask, &crew));
            if let Some((part, normal, _)) = hit {
                wheel.extension = ((part - 0.5) * 2.).max(0.);
                wheel.ground = Some((rest + spring * wheel.extension, normal));
                continue;
            }
            // The ground may be further up than a pressed spring allows.
            let top = rest + sides[2] * radius;
            let array = |V(x, y, z): V| [x, y, z];
            let hit = self.cast(array(top), array(rest), mask, &crew);
            wheel.extension = if hit.is_some() { 0. } else { 1. };
            wheel.ground = hit.map(|hit| (v(hit.point), v(hit.normal)));
        }
    }

    fn drive(
        &self,
        data: u32,
        vehicle: &Vehicle,
        wheels: &mut [Wheel],
        rigid: &mut Rigid,
        around: &Around,
    ) {
        let n = |name| self.host.number(data, name);
        let [right, ahead, up] = rigid.axes();
        let light = 1. / around.mass;
        let radius = n("tireRadius").max(0.01);
        let fastest = n("maxWheelSpeed") / radius;
        // What an engine or a brake has to turn, for each wheel.
        let inertia = around.mass / wheels.len().max(1) as f32;
        let touching = wheels.iter().filter(|w| w.ground.is_some()).count();
        let load = around.mass * -self.host.space.gravity * n("staticLoadScale");
        let load = load / touching.max(1) as f32;

        let [_, throttle] = vehicle.axes;
        let torque = n("engineTorque");
        let (mut engine, mut brake) = (0., 0.);
        if vehicle.brakes {
            brake = throttle.abs() * n("breakTorque");
        } else if throttle == 0. {
            brake = torque;
        } else {
            engine = torque * throttle;
            if throttle > 0. && vehicle.jets {
                engine += torque;
            }
        }
        let brake = brake / inertia * STEP;

        let [turn, _] = vehicle.steering;
        let (sin, cos) = (-turn * turn.abs()).sin_cos();
        let stiff = |name| n(name);
        let (spring, damper) = (stiff("springForce"), stiff("springDamping"));
        let sway = n("antiSwayForce");
        let lateral = [
            "tireLateralForce",
            "tireLateralDamping",
            "tireLateralRelaxation",
        ]
        .map(n);
        let forward = [
            "tireLongitudinalForce",
            "tireLongitudinalDamping",
            "tireLogitudinalRelaxation",
        ]
        .map(n);

        let mut total =
            V(0., 0., self.host.space.gravity) - rigid.velocity * (n("minDrag") * light);
        let mut twist = rigid.spin * -(n("antiRockForce") * light);
        if vehicle.jets {
            total = total + ahead * (n("jetForce") * light);
        }
        let down: Vec<_> = wheels
            .iter()
            .map(|w| w.ground.map(|_| w.extension))
            .collect();
        for wheel in wheels.iter_mut() {
            let quick = wheel.speed.abs();
            let Some((point, normal)) = wheel.ground else {
                wheel.along -= quick * forward[2] * wheel.along * STEP;
                wheel.across -= quick * lateral[2] * wheel.across * STEP;
                continue;
            };
            let r = rigid.point(wheel.rest) - rigid.position;
            let sinking = (up.dot(rigid.velocity_at(r)) * -damper).max(0.);
            let other = wheel.pair.and_then(|pair| down[pair]);
            let level = other.map_or(0., |other| ((other - wheel.extension) * sway).max(0.));
            let press = (1. - wheel.extension) * spring + sinking + level;
            let mut push = up * (press / (0.8 * around.mass));

            let axle = if wheel.steers {
                right * cos + ahead * sin
            } else {
                right
            };
            let along = unit(normal.cross(axle));
            let across = unit(along.cross(normal));
            let velocity = rigid.velocity_at(point - rigid.position);
            let bend =
                wheel.speed * radius - along.dot(velocity) - quick * forward[2] * wheel.along;
            wheel.along += bend * STEP;
            let mut drive = forward[1] * bend + forward[0] * wheel.along;
            let bend = across.dot(velocity) - quick * lateral[2] * wheel.across;
            wheel.across += bend * STEP;
            let mut hold = -(lateral[1] * bend + lateral[0] * wheel.across);
            if normal.2 > 0. {
                let pull = drive.hypot(hold);
                // `tireFriction` has no effect in the original either.
                if pull > load {
                    let share = load / pull;
                    drive *= share;
                    hold *= share;
                    wheel.along *= share;
                    wheel.across *= share;
                }
            } else {
                (drive, hold) = (0., 0.);
            }
            push = push + (along * drive + across * hold) * light;
            total = total + push;
            twist = twist + r.cross(push);

            let left = (1. - quick / fastest.max(0.01)).max(0.);
            wheel.speed += (left * engine - drive * radius) / inertia * STEP;
            wheel.speed = if wheel.speed.abs() < brake {
                0.
            } else {
                wheel.speed - brake * wheel.speed.signum()
            };
            let turns = wheel.speed * STEP / std::f32::consts::TAU;
            wheel.turned = (wheel.turned + turns).rem_euclid(1.);
        }
        total = total + around.force * light + UP * (around.lift * around.gravity);
        rigid.force = total - rigid.velocity * around.drag;
        rigid.torque = twist - rigid.spin * around.drag;
    }
}
