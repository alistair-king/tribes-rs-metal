//! What messages say about an object. The layouts in `wire.txt` ask for values
//! by name, and the answers come from the state of the game.
use super::super::{lock::beacon_kind, lock::Aim, shape::Health, shape::Shape, Sim};
use crate::{
    engine::{
        matrix::{quaternion, Transform, Vector},
        vm::Vm,
    },
    network::{
        greeting::PROTOCOL,
        wire::{self, Ask, Built, Unit, Value},
        Move, Sample,
    },
};
use std::{
    collections::HashMap,
    f32::consts::{PI, TAU},
};

/// Items in the air and missiles are described again after this many
/// milliseconds. In between, clients let them fly on.
const ITEM_TIME: u32 = 128;
const SEEKER_TICKS: u32 = 4;
/// The numbers of the states of a player.
const MOVES: u32 = 1;
const RECOVERS: u32 = 2;
/// A box has these edges, each with the two faces next to it and its ends.
const EDGES: [[u32; 4]; 12] = [
    [0, 1, 0, 1],
    [0, 4, 1, 5],
    [0, 3, 5, 3],
    [0, 2, 3, 0],
    [3, 2, 3, 6],
    [2, 5, 6, 2],
    [2, 1, 2, 0],
    [4, 1, 1, 4],
    [1, 5, 4, 2],
    [4, 5, 4, 7],
    [3, 4, 5, 7],
    [3, 5, 7, 6],
];

/// How one player gets to know an object.
pub(in crate::engine::sim) struct Teller<'a> {
    pub vm: &'a Vm<Sim>,
    /// The numbers that this player knows objects by.
    pub ghosts: &'a HashMap<u32, u32>,
    pub datablocks: &'a HashMap<u32, u32>,
    /// The player steers the object and gets its state in another way.
    pub steers: bool,
    pub new: bool,
    /// How many wheels a model has.
    pub wheels: Option<&'a wire::Wheels>,
}

pub(super) fn number(n: impl Into<f64>) -> Option<Value> {
    Some(Value::Number(n.into()))
}
pub(super) fn flag(on: bool) -> Option<Value> {
    number(u32::from(on))
}
pub(super) fn word(n: f32) -> Option<Value> {
    Some(Value::Word(n.to_bits()))
}
fn length(v: Vector) -> f32 {
    v.iter().map(|n| n * n).sum::<f32>().sqrt()
}
/// The 16 numbers of a matrix, row by row.
fn matrix(place: Transform, nth: usize) -> f32 {
    let (row, column) = (nth / 4, nth % 4);
    match (row, column) {
        (3, 3) => 1.,
        (3, _) => 0.,
        (_, 3) => place.position[row],
        _ => place.rotation[row][column],
    }
}
fn pose(place: Transform) -> Value {
    let [x, y, z] = place.position;
    let [a, b, c, d] = quaternion(place.rotation);
    Value::Pose([x, y, z, a, b, c, d])
}
/// A move as it is sent.
pub(in crate::engine::sim) fn packed(step: &super::super::input::Move) -> Move {
    let sample = Sample {
        axes: step.axes,
        rotation: [step.yaw, step.pitch, 0.],
        free_look: step.free_look,
        triggers: step.triggers,
    };
    sample.quantize().expect("finite numbers")
}

impl Teller<'_> {
    pub fn describe(&self, id: u32) -> Built {
        let class = wire::known_class(wire::List::Objects, PROTOCOL, &self.sim().class(id).name);
        let class = class.expect("a class that is sent").1;
        wire::build(PROTOCOL, class, self.new, &|ask| self.value(id, ask))
    }
    /// Some things change all the time, but clients can follow them without
    /// being told. They only need a message when this number changes.
    pub fn stamp(&self, id: u32, unit: &Unit) -> Option<u32> {
        let sim = self.sim();
        let first = unit.fields.first()?;
        let class = &*sim.class(id).name;
        match (class, first.0) {
            ("Item", "position") => {
                let rests = sim.shapes.get(&id).is_some_and(|shape| shape.item.resting);
                (!rests).then_some(sim.time / ITEM_TIME)
            }
            // The original repeats this even if nothing changed. Players guess
            // where others go, and the guess can be wrong while they stand.
            ("Player", _) if unit.fields.iter().any(|field| field.0 == "position") => {
                Some(sim.time)
            }
            ("ForceFieldBare", "state") => match first.1 {
                Value::Number(state) => Some(state as u32),
                _ => None,
            },
            (_, "action") => match unit.fields[..] {
                [(_, Value::Number(action)), (_, Value::Number(holds)), ..] => {
                    Some(action as u32 * 2 + holds as u32)
                }
                _ => None,
            },
            (_, "slot") if unit.fields.get(1)?.0 == "sound.playing" => {
                let slot = unit.key.1 as usize;
                Some(sim.shapes.get(&id)?.sounds.get(slot)?.1)
            }
            (_, "shield") => Some(sim.shapes.get(&id)?.shield.hits),
            _ if sim.is_a(id, "Projectile") => {
                let flown = sim.flown(id)?;
                match first.0 {
                    "position" if sim.is_a(id, "GrenadeProjectile") => Some(flown.turns),
                    "exploded" if flown.end.is_none() => Some(flown.ticks / SEEKER_TICKS),
                    "source" => Some(0),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn sim(&self) -> &Sim {
        &self.vm.host
    }
    fn ghost(&self, id: Option<u32>) -> Option<Value> {
        number(*self.ghosts.get(&id?)?)
    }
    fn datablock(&self, id: u32) -> Option<u32> {
        self.datablocks.get(&id).copied()
    }
    /// A value that every update has, but new objects only if it is unusual.
    fn unusual(&self, unusual: bool, value: Option<Value>) -> Option<Value> {
        if self.new && !unusual {
            None
        } else {
            value
        }
    }
    fn data_number(&self, id: u32, name: &str) -> f32 {
        self.sim().data_number(id, name).max(0.01)
    }

    fn value(&self, id: u32, ask: &Ask) -> Option<Value> {
        let sim = self.sim();
        let place = || sim.transform(id);
        match (ask.layout, ask.name) {
            ("GameBase", "datablock") => {
                return number(self.datablock(sim.reference(id, "dataBlock")?)?);
            }
            ("GameBase", "target") => {
                let target = u32::try_from(sim.objects[&id].target).ok();
                let value = target.map_or(Some(Value::None), number);
                return self.unusual(target.is_some(), value);
            }
            ("ShapeBase", _) => return self.shape(id, ask),
            ("Player", _) => return self.player(id, ask),
            ("Turret", _) => return self.turret(id, ask),
            ("Vehicle" | "FlyingVehicle" | "HoverVehicle" | "WheeledVehicle", _) => {
                return self.vehicle(id, ask);
            }
            ("Item", _) => return self.item(id, ask),
            ("PhysicalZone", _) => return self.zone(id, ask),
            _ if sim.is_a(id, "Projectile") => return self.shot(id, ask),
            _ => {}
        }
        match ask.name {
            "place" => Some(pose(place())),
            "position" if ask.kind == 'T' => Some(pose(place())),
            "matrix" => word(matrix(place(), ask.nth)),
            "skinBase" => Some(Value::Text("base".into())),
            "fogPercentage" => Some(Value::Word(u32::MAX)),
            // A sum to compare files with. Our players don't.
            "crc" => Some(Value::Word(0)),
            "alarm" => flag(sim.alarms.contains(&id)),
            "unused" | "hidden" => flag(false),
            "initial" => flag(true),
            "beaconType" => {
                let kind = beacon_kind(sim, id) as u32;
                self.unusual(kind > 0, number(kind))
            }
            "powered" => flag(sim.shapes.get(&id).is_some_and(|shape| shape.powered)),
            "controlled" => flag(self.steers),
            "pitch" => word(sim.shapes.get(&id).map_or(0., |shape| shape.pitch)),
            "yaw" => word(sim.shapes.get(&id).map_or(0., |shape| shape.yaw)),
            "stationObject" => self.ghost(sim.numbered(id, "stationObject")),
            "state" => {
                let data = sim.reference(id, "dataBlock")?;
                number(sim.gate(id, data).0)
            }
            "stateTime" => {
                let data = sim.reference(id, "dataBlock")?;
                Some(Value::Word(sim.gate(id, data).1))
            }
            "fogVolumeCount" => {
                let used = |i: &u32| {
                    let [depth, ..]: Vector = sim.floats(id, &format!("fogVolume{i}"));
                    depth > 0.
                };
                let count = (1..=3).take_while(used).count();
                Some(Value::Word(count as u32))
            }
            "colorCount" => {
                let used = |i: &u32| {
                    let [red, ..]: [f32; 4] = sim.floats(id, &format!("color{i}"));
                    red >= 0.
                };
                let count = (1..=3).take_while(used).count();
                Some(Value::Word(count as u32))
            }
            "runs" => Some(Value::Word(self.runs(id).len() as u32)),
            "emptySquares" => Some(Value::Word(*self.runs(id).get(ask.nth)?)),
            "scale" => {
                let scale: Vector = match sim.class(id).field("scale") {
                    Some(_) => sim.floats(id, "scale"),
                    None => [1.; 3],
                };
                word(scale[ask.nth % 3])
            }
            _ => sim.field_value(id, ask, &|id| self.datablock(id)),
        }
    }
    fn runs(&self, id: u32) -> Vec<u32> {
        let text = self.sim().text(id, "emptySquares");
        let runs = text.split_ascii_whitespace().map(|n| n.parse().ok());
        runs.flatten().collect()
    }

    fn shape(&self, id: u32, ask: &Ask) -> Option<Value> {
        let sim = self.sim();
        let still = Shape::default();
        let shape = sim.shapes.get(&id).unwrap_or(&still);
        let slot = ask.slot;
        let share = || shape.damage / self.data_number(id, "maxDamage");
        match ask.name {
            "damage" => {
                let hurt = shape.damage > 0. || shape.health != Health::Enabled;
                self.unusual(hurt, number(share()))
            }
            "damageState" => number(shape.health as u32),
            "blowApart" => flag(shape.blown),
            "damageDir" => Some(Value::Place([0., 0., 1.])),
            "sound.playing" => {
                let profile = shape.sounds[slot].0;
                let lasts = |id| {
                    let manner = sim.reference(id, "description");
                    manner.is_some_and(|id| sim.is_on(id, "isLooping"))
                };
                let known = profile.and_then(|id| self.datablock(id));
                self.unusual(profile.is_some_and(lasts), flag(known.is_some()))
            }
            "sound" => number(self.datablock(shape.sounds[slot].0?)?),
            "cloaked" => {
                let fading = shape.animation.fading().is_some();
                let shows = !sim.is_hidden(id) && shape.animation.opacity() > 0.;
                self.unusual(shape.cloaked || fading || !shows, flag(shape.cloaked))
            }
            "steered" => flag(sim.controller(id).is_some()),
            "fading" => flag(shape.animation.fading().is_some()),
            "fadeOut" => flag(shape.animation.fading()?.0),
            "fadeTime" => word(shape.animation.fading()?.1),
            "visible" => flag(!sim.is_hidden(id) && shape.animation.opacity() > 0.),
            "mounted" => {
                let seat = shape.mount;
                // It has to wait until this player knows the mount.
                if seat.is_some_and(|(mount, _)| !self.ghosts.contains_key(&mount)) {
                    return None;
                }
                self.unusual(seat.is_some(), flag(seat.is_some()))
            }
            "mount" => self.ghost(shape.mount.map(|(mount, _)| mount)),
            "mountNode" => number(shape.mount?.1),
            name if name.starts_with("thread.") => {
                let played = shape.animation.played(slot)?;
                match name {
                    "thread.sequence" => number(played.sequence as u32),
                    "thread.state" => number(played.state),
                    "thread.forward" => flag(played.forward),
                    _ => flag(played.at_end),
                }
            }
            name if name.starts_with("image") => {
                let Some((image, seen)) = sim.seen(id, slot) else {
                    let empty = match name {
                        "image" | "image.skin" => Some(Value::None),
                        _ => flag(false),
                    };
                    return self.unusual(false, empty);
                };
                let which = ["triggerDown", "loaded", "ammo", "wet", "target"];
                let which = which.iter().position(|own| name.ends_with(own));
                match name {
                    "image" => number(self.datablock(seen.data?)?),
                    "image.skin" => {
                        let skin = self.vm.tagged(&format!("\u{1}{}", image.skin()));
                        Some(match image.skin() {
                            0 => Value::None,
                            _ => Value::Text(skin.to_string()),
                        })
                    }
                    "image.fireCount" => number(seen.fire_count % 8),
                    "image.firing" => flag(image.is_firing()),
                    _ => flag(seen.flags[which?]),
                }
            }
            "shield" if !self.new && shape.shield.hits > 0 => {
                Some(Value::Place(shape.shield.normal))
            }
            "shieldPower" => number(shape.shield.power),
            // How jammers look isn't sent.
            _ => None,
        }
    }
    fn player(&self, id: u32, ask: &Ask) -> Option<Value> {
        let shape = self.sim().shapes.get(&id)?;
        let body = &shape.body;
        let action = shape.animation.acted();
        let velocity = super::super::space::array(body.velocity);
        let speed = length(velocity);
        match ask.name {
            "action" => number(action?.number as u32),
            "actionHold" => flag(action?.holds),
            "actionAtEnd" => flag(action?.over),
            "actionFsp" => flag(action?.bends),
            "actionPosition" => number(action?.at),
            "armAction" => number(shape.animation.arm_number()? as u32),
            "controlled" => flag(self.steers),
            "state" => number(if body.recover.is_some() {
                RECOVERS
            } else {
                MOVES
            }),
            "recover" => number(body.recover?.0.min(127)),
            "jetting" => flag(body.jetting),
            "falling" => flag(body.falling),
            "position" => Some(Value::Place(self.sim().position(id))),
            "speed" => (speed > 0.05).then(|| Value::Number(speed.into())),
            "heading" => Some(Value::Place(velocity.map(|n| n / speed))),
            "headX" => number(shape.pitch / self.data_number(id, "maxLookAngle")),
            "headZ" => number(shape.head / self.data_number(id, "maxFreelookAngle")),
            "rotation" => number((shape.yaw / TAU).rem_euclid(1.)),
            "move" => Some(Value::Move(packed(&shape.step))),
            "warp" => flag(false),
            "energy" => number(shape.energy / self.data_number(id, "maxEnergy")),
            _ => None,
        }
    }
    fn turret(&self, id: u32, ask: &Ask) -> Option<Value> {
        let sim = self.sim();
        let [turn, tilt] = sim.turret_parts(id);
        match ask.name {
            "capacitor" => {
                let most = sim.data_number(id, "maxCapacitorEnergy");
                let level = sim.capacitor(id).filter(|_| most > 0.);
                level.map(|level| Value::Number((level / most).into()))
            }
            "controlled" => flag(self.steers),
            "aimZ" => number(turn),
            "aimX" => number(tilt),
            "heat" => number(sim.heat(id)),
            _ => None,
        }
    }
    fn vehicle(&self, id: u32, ask: &Ask) -> Option<Value> {
        let sim = self.sim();
        let driven = sim.driven(id);
        let shape = sim.shapes.get(&id)?;
        let mass = sim.data_number(id, "mass").max(0.01);
        let velocity = super::super::space::array(shape.body.velocity);
        match ask.name {
            "jetting" => flag(driven.jets),
            "controlled" => flag(self.steers),
            "steeringYaw" => number((driven.steering[0] / PI).clamp(-1., 1.)),
            "steeringPitch" => number((driven.steering[1] / PI).clamp(-1., 1.)),
            "move" => Some(Value::Move(packed(&shape.step))),
            "frozen" => flag(driven.frozen),
            "position" => Some(Value::Place(sim.position(id))),
            "rotation" => word(quaternion(driven.turn)[ask.nth]),
            "linearMomentum" => word(velocity[ask.nth] * mass),
            "angularMomentum" => word(driven.spin[ask.nth] * mass),
            "energy" => number(shape.energy / self.data_number(id, "maxEnergy")),
            "braking" => flag(driven.brakes),
            // Which way it pushes: not at all, back or ahead.
            "thrust" => number(match driven.axes[1] {
                n if n > 0. => 2,
                n if n < 0. => 1,
                _ => 0,
            }),
            _ => None,
        }
    }
    fn item(&self, id: u32, ask: &Ask) -> Option<Value> {
        let sim = self.sim();
        let still = Shape::default();
        let shape = sim.shapes.get(&id).unwrap_or(&still);
        let velocity = super::super::space::array(shape.body.velocity);
        match ask.name {
            "position" => word(sim.position(id)[ask.nth]),
            "atRest" => flag(shape.item.resting),
            "velocity" => word(velocity[ask.nth]),
            "warp" => flag(false),
            "rotate" | "static" | "collideable" => flag(sim.is_on(id, ask.name)),
            // Those that turn do so on every screen by itself.
            "upright" if sim.is_on(id, "rotate") => None,
            "upright" => flag(true),
            "turn" => {
                let [x, y, _] = super::super::space::forward(sim.transform(id).rotation);
                word((x.atan2(y) / TAU).rem_euclid(1.))
            }
            "thrower" => None,
            _ => sim.field_value(id, ask, &|id| self.datablock(id)),
        }
    }
    /// A zone is a box, given by a corner and three edges.
    fn zone(&self, id: u32, ask: &Ask) -> Option<Value> {
        let sim = self.sim();
        let n: [f32; 12] = sim.floats(id, "polyhedron");
        let part = |i: usize| -> Vector { std::array::from_fn(|k| n[i * 3 + k]) };
        let sum = |parts: &[usize]| -> Vector {
            std::array::from_fn(|k| parts.iter().map(|i| part(*i)[k]).sum())
        };
        let (name, axis) = match ask.name.split_once('.') {
            Some((name, axis)) => (name, ["x", "y", "z", "w"].iter().position(|n| *n == axis)?),
            None => (ask.name, 0),
        };
        match name {
            "matrix" if self.new => word(matrix(sim.transform(id), ask.nth)),
            "matrix" => None,
            "active" => flag(!sim.is_idle(id)),
            "points" => Some(Value::Word(8)),
            "point" => {
                let all: [&[usize]; 8] = [
                    &[0],
                    &[0, 1],
                    &[0, 2],
                    &[0, 3],
                    &[0, 1, 2],
                    &[0, 1, 3],
                    &[0, 2, 3],
                    &[0, 1, 2, 3],
                ];
                word(sum(all[ask.slot])[axis])
            }
            "planes" => Some(Value::Word(6)),
            "plane" => {
                // Three faces at the corner and the three across from them.
                let (edge, far) = [
                    (2, false),
                    (3, false),
                    (1, false),
                    (3, true),
                    (1, true),
                    (2, true),
                ][ask.slot];
                let sign = if far { 1. } else { -1. };
                let way = part(edge);
                let size = length(way).max(f32::EPSILON);
                let normal = way.map(|n| n * sign / size);
                let on = if far { sum(&[0, edge]) } else { part(0) };
                let away: f32 = (0..3).map(|k| on[k] * normal[k]).sum();
                word(if axis < 3 { normal[axis] } else { -away })
            }
            "edges" => Some(Value::Word(12)),
            "edge" => Some(Value::Word(EDGES[ask.slot][ask.nth % 4])),
            "scale" => word(sim.floats::<3>(id, "scale")[ask.nth]),
            _ => sim.field_value(id, ask, &|id| self.datablock(id)),
        }
    }
    fn shot(&self, id: u32, ask: &Ask) -> Option<Value> {
        let sim = self.sim();
        let flown = sim.flown(id)?;
        let beam = sim.beam_state(id);
        let straight = sim.is_a(id, "LinearProjectile");
        let bounces = sim.is_a(id, "GrenadeProjectile");
        let seeks = sim.is_a(id, "SeekerProjectile");
        let start: Vector = match () {
            // These start where they were fired and know how long ago.
            () if straight || beam.is_some() => sim.floats(id, "initialPosition"),
            () => sim.position(id),
        };
        let vector = |v: Vector| match ask.kind {
            'w' => word(v[ask.nth % 3]),
            _ => Some(Value::Place(v)),
        };
        match ask.name {
            // Only the end of a straight shot is news.
            "position" if straight && (!self.new || flown.end.is_some()) => None,
            // The first look at a missile has no flag for its end.
            "position" if seeks && ask.optional && !self.new => None,
            "position" => vector(start),
            "endPoint" => match beam {
                Some((end, ..)) => vector(end),
                None => vector(flown.end?[0]),
            },
            "endNormal" => vector(flown.end?[1]),
            "exploded" => flag(flown.end.is_some()),
            "exhausted" | "hitWater" => flag(false),
            "hit" => flag(true),
            "direction" if seeks => {
                let size = length(flown.velocity).max(f32::EPSILON);
                vector(flown.velocity.map(|n| n / size))
            }
            "direction" => vector(sim.floats(id, "initialDirection")),
            "velocity" => vector(flown.velocity),
            "ticks" => number(flown.ticks.min(if bounces { 4095 } else { 511 })),
            "armed" => flag(flown.armed),
            "source" => self.ghost(sim.numbered(id, "sourceObject")),
            "sourceSlot" => number(super::super::to_int(&sim.text(id, "sourceSlot")) % 8),
            "fromEye" => flag(false),
            "vehicle" => self.ghost(sim.numbered(id, "vehicleObject")),
            "excessVelocity" => {
                let speed = (length(flown.drift) + 0.5).trunc();
                (speed > 0.).then(|| Value::Number(speed.min(255.).into()))
            }
            "excessDirection" => {
                let size = length(flown.drift);
                vector(flown.drift.map(|n| n / size))
            }
            "energy" => number(beam?.2),
            "aims" => flag(self.ghost(beam?.1).is_some()),
            "target" if seeks => match flown.aim {
                Aim::Object(target) => self.ghost(Some(target)),
                _ => None,
            },
            "target" => self.ghost(match beam?.1 {
                Some(target) => Some(target),
                None => sim.numbered(id, "targetObject"),
            }),
            "targetPoint" => match flown.aim {
                Aim::Point(point) => vector(point),
                _ => None,
            },
            _ => None,
        }
    }
}
