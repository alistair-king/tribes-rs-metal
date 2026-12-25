//! The exact state of what a player steers. The player's own program goes on
//! from there, so it needs more than others see.
use super::{
    super::{lock::Aim, space::array},
    objects::{flag, number, word, Teller},
};
use crate::{
    engine::matrix::quaternion,
    network::{
        greeting::PROTOCOL,
        wire::{self, Ask, Record, Value},
    },
};

/// The numbers of what a camera does.
const FLIES: u32 = 2;
const CIRCLES_OBJECT: u32 = 3;
const CIRCLES_POINT: u32 = 4;
/// The numbers of what a player does.
const MOVES: u32 = 1;
const RECOVERS: u32 = 2;
const WHEEL_PARTS: usize = 3;

impl Teller<'_> {
    pub fn control(&self, id: u32) -> Record {
        let class = wire::known_class(wire::List::Objects, PROTOCOL, &self.vm.host.class(id).name);
        let class = class.expect("a class that is sent").1;
        let class = wire::control_layout(class).unwrap_or("control.ShapeBase");
        let built = wire::build(PROTOCOL, class, false, &|ask| self.exact(id, ask));
        built.record(|_| true)
    }
    fn exact(&self, id: u32, ask: &Ask) -> Option<Value> {
        let sim = &self.vm.host;
        let shape = sim.shapes.get(&id)?;
        let body = &shape.body;
        let place = sim.transform(id);
        let velocity = array(body.velocity);
        let steered = sim.steered(id).filter(|id| self.ghosts.contains_key(id));
        match ask.name {
            "energy" => word(shape.energy),
            "recharge" => word(shape.recharge),
            "disableMove" => flag(shape.move_disabled),
            "position" if ask.optional && shape.mount.is_some() => None,
            "position" => Some(Value::Place(match shape.orbit {
                Some(orbit) => orbit.point,
                None => place.position,
            })),
            _ => match ask.layout {
                "control.Player" => match ask.name {
                    "state" if steered.is_some() && ask.kind == 'r' => {
                        Some(Value::Record(Box::new(self.control(steered?))))
                    }
                    "state" => number(match body.recover {
                        Some(_) => RECOVERS,
                        None => MOVES,
                    }),
                    "recover" => number(body.recover?.0.min(127)),
                    "jumpDelay" => number(Some(body.jump_wait).filter(|n| *n > 0)?.min(127)),
                    "velocity" => word(velocity[ask.nth]),
                    "jumpSurfaceLastContact" => number(body.since_ground.min(15)),
                    "headX" => word(shape.pitch),
                    "headZ" => word(shape.head),
                    "rotation" => word(shape.yaw),
                    "controlObject" => number(*self.ghosts.get(&steered?)?),
                    "pilot" => flag(steered.is_some() && shape.mount.is_some()),
                    _ => None,
                },
                "control.Camera" => {
                    let target = shape.orbit.and_then(|orbit| orbit.target);
                    let target = target.and_then(|id| self.ghosts.get(&id));
                    match ask.name {
                        "pitch" => word(shape.pitch),
                        "yaw" => word(shape.yaw),
                        "mode" => number(match (shape.orbit, target) {
                            (None, _) => FLIES,
                            (_, Some(_)) => CIRCLES_OBJECT,
                            _ => CIRCLES_POINT,
                        }),
                        // The nearest, the furthest and the current distance.
                        "orbit" if ask.nth == 0 => word(0.),
                        "orbit" => word(shape.orbit?.distance),
                        "orbitOwn" => flag(false),
                        "orbitObject" => number(*target?),
                        "orbitPoint" => Some(Value::Place(shape.orbit?.point)),
                        _ => None,
                    }
                }
                "control.Vehicle" | "control.WheeledVehicle" => {
                    let driven = sim.driven(id);
                    let mass = sim.data_number(id, "mass").max(0.01);
                    match ask.name {
                        "steering" => word(driven.steering[ask.nth]),
                        "rotation" => word(quaternion(driven.turn)[ask.nth]),
                        "linearMomentum" => word(velocity[ask.nth] * mass),
                        // Its inertia is always 1.
                        "angularMomentum" => word(driven.spin[ask.nth]),
                        "frozen" => flag(driven.frozen),
                        "braking" => flag(driven.brakes),
                        "wheel" if ask.nth < self.wheels(id) * WHEEL_PARTS => {
                            let wheels = sim.wheel_state(id);
                            let wheel = wheels.get(ask.nth / WHEEL_PARTS);
                            word(wheel.map_or(0., |wheel| wheel[ask.nth % WHEEL_PARTS]))
                        }
                        _ => None,
                    }
                }
                "control.Turret" => {
                    let [turn, tilt] = sim.turret_aim(id);
                    match (ask.name, ask.nth) {
                        ("rotation", 1) => word(turn),
                        ("rotation", 2) => word(tilt),
                        ("rotation", _) => word(0.),
                        _ => None,
                    }
                }
                _ => None,
            },
        }
    }
    fn wheels(&self, id: u32) -> usize {
        let sim = &self.vm.host;
        let shape = sim.reference(id, "dataBlock");
        let shape = shape.map(|data| sim.text(data, "shapeFile"));
        let count = shape.and_then(|shape| self.wheels.as_ref()?(&shape));
        count.unwrap_or(0)
    }
    /// What the player's weapon is locked on to.
    pub fn locked(&self, id: u32) -> Vec<(&'static str, Value)> {
        let aim = self.vm.host.shapes.get(&id).map(|shape| shape.lock.aim);
        let mut fields = vec![("tracking", Value::Number(0.))];
        match aim {
            Some(Aim::Object(target)) => {
                let Some(target) = self.ghosts.get(&target) else {
                    return Vec::new();
                };
                fields.push(("lock", Value::Number(1.)));
                fields.push(("lockObject", Value::Number((*target).into())));
            }
            Some(Aim::Point(point)) => {
                fields.push(("lock", Value::Number(2.)));
                fields.extend(point.map(|n| ("lockPoint", Value::Word(n.to_bits()))));
            }
            _ => return Vec::new(),
        }
        fields
    }
}
