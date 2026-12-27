//! What messages say about the objects in the world, and how those move until
//! the next message.
use super::{input, record, tag, Mirror};
use crate::{
    collision::V,
    engine::{
        matrix::{self, Transform, Vector},
        sim::{
            animation::Played, camera::Orbit, image::Seen, input as player_input, lock,
            shape::Health, sound::Part, targets::Described, vehicle::Driven, Sim,
        },
        vm::Vm,
    },
    movement::{Body, GETTING_UP},
    network::{
        wire::{Record, Value},
        Move,
    },
};
use std::{collections::HashMap, f32::consts::TAU};

/// The original stops guessing where a player goes after this many ticks.
const GUESSES: u32 = 30;
const SECONDS: f32 = 0.032;
/// The number of the state after a hard landing.
const RECOVERS: u32 = 2;

/// Metres that don't matter, and those that no mistake in speed explains.
const STRAYS: f32 = 0.001;
const TELEPORTS: f32 = 5.;

/// What a move led to.
pub(super) struct Led {
    number: u32,
    place: Vector,
    /// Whether the jets of a vehicle were on.
    jets: bool,
    /// Only of players on foot.
    stood: Option<Stood>,
}
#[derive(Clone)]
struct Stood {
    body: Body,
    energy: f32,
    /// Pitch, yaw and head.
    turn: [f32; 3],
}

#[derive(Default)]
pub(super) struct Motion {
    step: player_input::Move,
    /// Ticks since the last message.
    age: u32,
}

/// Fields that mean something else in messages than in scripts.
const OWN: [&str; 6] = [
    "rotation",
    "position",
    "datablock",
    "target",
    "team",
    "stationObject",
];

fn words<const N: usize>(record: &Record, name: &str) -> Option<[f32; N]> {
    let mut values = record.all(name);
    let mut out = [0.; N];
    for n in &mut out {
        let Value::Word(bits) = values.next()? else {
            return None;
        };
        *n = f32::from_bits(*bits);
    }
    Some(out)
}
fn float(value: &Value) -> Option<f32> {
    match value {
        Value::Word(bits) => Some(f32::from_bits(*bits)),
        _ => None,
    }
}
fn placed([x, y, z, a, b, c, d]: [f32; 7]) -> Transform {
    Transform {
        position: [x, y, z],
        rotation: matrix::from_quaternion([a, b, c, d]),
    }
}
/// Where a message puts something that has a fixed place.
fn place(record: &Record) -> Option<Transform> {
    for name in ["place", "position"] {
        if let Some(Value::Pose(pose)) = record.get(name) {
            return Some(placed(*pose));
        }
    }
    if let Some(m) = words::<16>(record, "matrix") {
        return Some(Transform {
            position: [m[3], m[7], m[11]],
            rotation: [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]],
        });
    }
    None
}

impl Vm<Sim> {
    pub(super) fn receive_object(
        &mut self,
        mirror: &mut Mirror,
        number: u32,
        object: &Record,
        new: bool,
    ) {
        let id = if new {
            self.drop_object(mirror, number);
            let Some(class) = self.host.classes.find(object.class) else {
                return;
            };
            let id = self.host.insert(class, "", false);
            mirror.ghosts.insert(number, id);
            id
        } else {
            let Some(id) = mirror.ghosts.get(&number).copied() else {
                return;
            };
            id
        };
        if let Some(data) = object.int("datablock") {
            if let Some(data) = mirror.datablocks.get(&(data as u32)) {
                self.host.set(id, "dataBlock", &data.to_string());
            }
        }
        let mut plain = object.clone();
        let own = |name: &str| OWN.iter().any(|own| own.eq_ignore_ascii_case(name));
        plain.fields.retain(|(name, _)| !own(name));
        self.host.fill(id, &plain, &mirror.datablocks);
        if new && !self.register_object(id) {
            mirror.ghosts.remove(&number);
            return;
        }
        if self.host.is_a(id, "Projectile") {
            self.receive_shot(id, object, &mirror.ghosts, new);
        } else if let Some(target) = object.int("target") {
            self.host.targets.belongs(target as usize, id);
            if let Some(object) = self.host.objects.get_mut(&id) {
                object.target = target as i32;
            }
        }
        if new && object.class == "TerrainBlock" {
            // It always lies around the middle of the world.
            let half = self.host.number(id, "squareSize") * 128.;
            self.host.set_position(id, [-half, -half, 0.]);
        }
        if let Some(place) = place(object) {
            self.host.set_transform(id, place);
        }
        if let Some(active) = object.int("active") {
            self.receive_zone(id, object);
            self.host.set_idle(id, active == 0);
        }
        if let Some(state) = object
            .int("state")
            .filter(|_| object.class == "ForceFieldBare")
        {
            let time = object.int("stateTime").unwrap_or(0);
            self.host.receive_gate(id, state as u32, time as u32);
        }
        if let (Some(turn), Some(tilt)) = (object.float("aimZ"), object.float("aimX")) {
            self.host.receive_parts(id, [turn, tilt]);
        }
        if self.host.is_a(id, "ShapeBase") {
            self.receive_shape(mirror, number, id, object, new);
        }
        if self.host.is_a(id, "Player") {
            self.receive_player(mirror, id, object);
        } else if self.host.is_a(id, "Vehicle") {
            self.receive_vehicle(mirror, id, object);
        } else if self.host.is_a(id, "Item") {
            self.receive_item(id, object);
        } else if self.host.is_a(id, "InteriorInstance") && object.get("alarm").is_some() {
            self.host.set_alarm(id, object.flag("alarm"));
        } else if self.host.is_a(id, "StationFXPersonal") || self.host.is_a(id, "StationFXVehicle")
        {
            let station = object.int("stationObject").map(|number| number as u32);
            if let Some(station) = station.and_then(|number| mirror.ghosts.get(&number)) {
                self.host.set(id, "stationObject", &station.to_string());
            }
        } else if self.host.is_a(id, "BeaconObject") {
            let kind = object.int("beaconType");
            if let Some(kind) = kind.and_then(|kind| lock::BEACONS.get(kind as usize)) {
                self.host.set(id, "beaconType", kind);
            }
        } else if self.host.is_a(id, "Camera") {
            if let Some(position) = object.place("position") {
                let turn = ["pitch", "yaw"].map(|name| object.float(name).unwrap_or(0.));
                self.turn_camera(id, position, turn);
            }
        }
    }
    /// The corners of a zone. The first comes before the three next to it.
    fn receive_zone(&mut self, id: u32, object: &Record) {
        let parts = ["point.x", "point.y", "point.z"];
        let [x, y, z] = parts.map(|name| object.all(name).filter_map(float).collect::<Vec<_>>());
        if x.len() < 4 || y.len() < 4 || z.len() < 4 {
            return;
        }
        let corner = |i: usize| [x[i], y[i], z[i]];
        let edges = (1..4).flat_map(|i| (0..3).map(move |k| corner(i)[k] - corner(0)[k]));
        let numbers: Vec<_> = corner(0).into_iter().chain(edges).collect();
        self.host.set(id, "polyhedron", &matrix::print(&numbers));
        self.host.moved(id);
    }
    pub(super) fn drop_object(&mut self, mirror: &mut Mirror, number: u32) {
        if let Some(id) = mirror.ghosts.remove(&number) {
            mirror.motions.remove(&id);
            self.delete(id);
        }
        mirror.seats.remove(&number);
    }

    fn receive_shape(
        &mut self,
        mirror: &mut Mirror,
        number: u32,
        id: u32,
        object: &Record,
        new: bool,
    ) {
        if let Some(damage) = object.float("damage") {
            let most = self.host.data_number(id, "maxDamage");
            let states = [Health::Enabled, Health::Disabled, Health::Destroyed];
            let state = object.int("damageState").unwrap_or(0) as usize;
            let shape = self.host.shape(id);
            shape.damage = damage * most;
            let before = std::mem::replace(
                &mut shape.health,
                states.get(state).copied().unwrap_or_default(),
            );
            let broke = shape.health == Health::Destroyed && before != Health::Destroyed;
            if broke && !new && object.flag("blowApart") {
                self.blow_up(id);
            }
        }
        let mut slot = 0;
        let mut image: Option<Seen> = None;
        let mut thread: Option<Played> = None;
        let known = |value| mirror.datablocks.get(&tag(value)).copied();
        for (name, value) in &object.fields {
            let on = tag(value) != 0;
            match *name {
                "slot" => slot = tag(value) as usize,
                "sound.playing" if !on => self.set_sound(id, Part::Slot(slot), None),
                "sound" => self.set_sound(id, Part::Slot(slot), known(value)),
                "thread.sequence" => {
                    thread = Some(Played {
                        sequence: tag(value) as usize,
                        ..Played::default()
                    });
                }
                "thread.state" => {
                    if let Some(thread) = &mut thread {
                        thread.state = tag(value);
                    }
                }
                "thread.forward" => {
                    if let Some(thread) = &mut thread {
                        thread.forward = on;
                    }
                }
                "thread.atEnd" => {
                    if let Some(mut thread) = thread.take() {
                        thread.at_end = on;
                        self.host.shape(id).animation.receive(slot, thread);
                    }
                }
                "image" => {
                    let data = match value {
                        Value::None => None,
                        value => known(value),
                    };
                    image = Some(Seen {
                        data,
                        ..Seen::default()
                    });
                }
                "image.skin" => {
                    if let Some(image) = &mut image {
                        image.skin = match value {
                            Value::Tag(n) => mirror.texts.get(n).cloned(),
                            Value::Text(text) => Some(text.as_str().into()),
                            _ => None,
                        };
                    }
                }
                "image.triggerDown" | "image.loaded" | "image.ammo" | "image.target"
                | "image.wet" => {
                    if let Some(image) = &mut image {
                        image.flags.push(on);
                    }
                }
                "image.fireCount" => {
                    if let Some(mut image) = image.take() {
                        image.fire_count = tag(value);
                        self.receive_image(id, slot, image, new);
                    }
                }
                _ => {}
            }
        }
        if object.get("cloaked").is_some() {
            self.host.shape(id).cloaked = object.flag("cloaked");
            let fade = if object.flag("fading") {
                let time = object.float("fadeTime").unwrap_or(0.);
                Some((object.flag("fadeOut"), time))
            } else {
                (!object.flag("visible")).then_some((true, 0.))
            };
            self.host.shape(id).animation.receive_fade(fade);
        }
        if let Some(normal) = object.place("shield").filter(|_| !new) {
            let power = object.float("shieldPower").unwrap_or(1.);
            self.host.shape(id).shield.hit(normal, power);
        }
        if object.get("mounted").is_some() {
            let seat = object.int("mount").zip(object.int("mountNode"));
            let seat = seat.map(|(mount, node)| (mount as u32, node as u32));
            mirror.seats.insert(number, seat);
        }
    }

    fn receive_player(&mut self, mirror: &mut Mirror, id: u32, object: &Record) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        if let Some(action) = object.int("action") {
            let manner = ["actionHold", "actionFsp"].map(|name| object.flag(name));
            let at = if object.flag("actionAtEnd") {
                1.
            } else {
                object.float("actionPosition").unwrap_or(0.).max(0.)
            };
            self.receive_action(id, action as usize, manner, at);
        }
        let arm = object.int("armAction").map(|arm| arm as usize);
        if arm.is_some() || object.int("datablock").is_some() {
            self.receive_arm(id, arm);
        }
        if let Some(energy) = object.float("energy") {
            self.host.shape(id).energy = energy * self.host.number(data, "maxEnergy");
        }
        let Some(position) = object.place("position") else {
            return;
        };
        let part = |name| object.float(name).unwrap_or(0.);
        let speed = part("speed");
        let ahead = object.place("heading").unwrap_or_default();
        let look = self.host.number(data, "maxLookAngle");
        let free = self.host.number(data, "maxFreelookAngle");
        let yaw = part("rotation") * TAU;
        let shape = self.host.shape(id);
        shape.body.velocity = V(ahead[0] * speed, ahead[1] * speed, ahead[2] * speed);
        shape.body.support = None;
        if let Some(state) = object.int("state") {
            let left = object.int("recover").unwrap_or(0) as u32;
            // Messages do not say how much of it is getting up.
            let up = shape.body.recover.map_or(left * GETTING_UP, |(_, up)| up);
            shape.body.recover = (state as u32 == RECOVERS).then_some((left, up));
        }
        (shape.pitch, shape.head) = (part("headX") * look, part("headZ") * free);
        shape.yaw = yaw;
        let step = object.all("move").find_map(|value| match value {
            Value::Move(step) => Some(input(*step)),
            _ => None,
        });
        mirror.motions.insert(
            id,
            Motion {
                step: step.unwrap_or_default(),
                age: 0,
            },
        );
        self.host.set_transform(
            id,
            Transform {
                position,
                rotation: matrix::rotation([0., 0., 1.], yaw),
            },
        );
    }
    fn receive_vehicle(&mut self, mirror: &mut Mirror, id: u32, object: &Record) {
        if let Some(energy) = object.float("energy") {
            let most = self.host.data_number(id, "maxEnergy");
            self.host.shape(id).energy = energy * most;
        }
        // One's own program knows better: this is older than the last moves.
        if !object.flag("controlled") {
            self.host
                .receive_steering(id, object.flag("jetting"), object);
        }
        let turn = words::<4>(object, "rotation");
        if let (Some(position), Some(turn)) = (object.place("position"), turn) {
            let [x, y, z] = words::<3>(object, "velocity").unwrap_or_default();
            self.host.shape(id).body.velocity = V(x, y, z);
            let spin = words::<3>(object, "angularMomentum");
            self.host.receive_spin(id, spin.unwrap_or_default());
            mirror.motions.insert(id, Motion::default());
            let rotation = matrix::from_quaternion(turn);
            self.host
                .set_transform(id, Transform { position, rotation });
        }
    }
    fn receive_item(&mut self, id: u32, object: &Record) {
        if object.fields.iter().any(|(name, _)| *name == "upright") {
            // Only the turn around the upright axis is sent for most of them.
            let turn = object.float("turn").unwrap_or(0.);
            let rotation = matrix::rotation([0., 0., 1.], turn * TAU);
            let position = self.host.position(id);
            self.host
                .set_transform(id, Transform { position, rotation });
        }
        if let Some(position) = words::<3>(object, "position") {
            let [x, y, z] = words::<3>(object, "velocity").unwrap_or_default();
            let shape = self.host.shape(id);
            shape.body.velocity = V(x, y, z);
            shape.item.resting = object.flag("atRest");
            self.host.set_position(id, position);
        }
    }
    fn turn_camera(&mut self, id: u32, position: Vector, [pitch, yaw]: [f32; 2]) {
        let shape = self.host.shape(id);
        (shape.pitch, shape.yaw) = (pitch, yaw);
        let rotation = matrix::multiply(
            matrix::rotation([0., 0., 1.], yaw),
            matrix::rotation([1., 0., 0.], pitch),
        );
        self.host
            .set_transform(id, Transform { position, rotation });
    }

    /// What the player steers, and how it really stood after the last move that
    /// the server knew.
    pub(super) fn receive_control(
        &mut self,
        mirror: &mut Mirror,
        number: Option<u32>,
        state: Option<&Record>,
        seen: Option<u32>,
    ) {
        let id = number.and_then(|number| mirror.ghosts.get(&number).copied());
        if id != self.host.control(mirror.server) {
            // Where the last one went says nothing about this one.
            mirror.led.clear();
        }
        let link = super::super::connection::connection(self, mirror.server);
        link.steer(id);
        let (Some(id), Some(state)) = (id, state) else {
            return;
        };
        let predicted = seen.and_then(|seen| {
            let led = mirror.led.iter().rev();
            let mut led = led.filter(|led| led.number + 1 == seen);
            led.next().map(|led| (led.place, led.jets))
        });
        self.correct(mirror, id, state);
        // Servers don't tell this one, and jets that are on need less energy.
        let vehicle = self.host.steered(id);
        if let (Some(vehicle), Some((_, jets))) = (vehicle, predicted) {
            self.host.set_jets(vehicle, jets);
        }
        // A camera that circles someone is off whenever that one moves.
        if let Some((at, _)) = predicted.filter(|_| self.host.is_a(id, "Player")) {
            let real = self.host.position(id);
            let off = (0..3).map(|i| (at[i] - real[i]).powi(2)).sum::<f32>();
            mirror.report.off.push(off.sqrt());
        }
        let Some(seen) = seen else { return };
        self.move_again(mirror, id, seen);
    }
    /// Do again what the server hadn't seen.
    fn move_again(&mut self, mirror: &mut Mirror, id: u32, seen: u32) {
        mirror.checked = seen;
        mirror.moves.retain(|(number, _)| *number >= seen);
        mirror.led.clear();
        for (number, step) in mirror.moves.clone() {
            self.step_control(mirror, step, true);
            let led = self.led_to(id, number);
            mirror.led.push_back(led);
        }
    }
    pub(super) fn led_to(&mut self, id: u32, number: u32) -> Led {
        let vehicle = self.host.steered(id);
        let jets = vehicle.is_some_and(|vehicle| self.host.driven(vehicle).jets);
        let walks =
            self.host.is_a(id, "Player") && self.host.mount(id).is_none() && self.host.is_alive(id);
        let place = self.host.position(id);
        let shape = self.host.shape(id);
        let stood = walks.then(|| Stood {
            body: shape.body.clone(),
            energy: shape.energy,
            turn: [shape.pitch, shape.yaw, shape.head],
        });
        Led {
            number,
            place,
            jets,
            stood,
        }
    }
    /// Servers only correct what the program of that time got wrong. They tell
    /// the player's place in all other messages, so go there if ours differs.
    pub(super) fn keep_on_path(&mut self, mirror: &mut Mirror, seen: u32, real: Vector) {
        let Some(id) = self.host.control(mirror.server) else {
            return;
        };
        let mut led = mirror.led.iter();
        let Some(led) = led.find(|led| led.number + 1 == seen) else {
            return;
        };
        let Some(stood) = &led.stood else { return };
        let off = V(
            real[0] - led.place[0],
            real[1] - led.place[1],
            real[2] - led.place[2],
        );
        let far = off.length();
        mirror.report.strayed.push(far);
        if far < STRAYS {
            mirror.checked = seen;
            return;
        }
        let Stood {
            mut body,
            energy,
            turn,
        } = stood.clone();
        // It got this far off since the last message.
        let time = seen.saturating_sub(mirror.checked).max(1) as f32 * SECONDS;
        if far < TELEPORTS {
            body.velocity = body.velocity + off * (1. / time);
        }
        let shape = self.host.shape(id);
        (shape.body, shape.energy) = (body, energy);
        [shape.pitch, shape.yaw, shape.head] = turn;
        let rotation = matrix::rotation([0., 0., 1.], turn[1]);
        self.host.set_transform(
            id,
            Transform {
                position: real,
                rotation,
            },
        );
        self.move_again(mirror, id, seen);
    }
    fn correct(&mut self, mirror: &mut Mirror, id: u32, state: &Record) {
        if let Some(energy) = state.float("energy") {
            self.host.shape(id).energy = energy;
        }
        if let Some(recharge) = state.float("recharge") {
            self.host.shape(id).set_recharge(recharge);
        }
        let position = state.place("position");
        if self.host.is_a(id, "Player") {
            let steered = state.int("controlObject").map(|n| n as u32);
            let steered = steered.and_then(|n| mirror.ghosts.get(&n).copied());
            let shape = self.host.shape(id);
            shape.control = steered;
            shape.move_disabled = state.flag("disableMove");
            shape.pitch = state.float("headX").unwrap_or(0.);
            shape.head = state.float("headZ").unwrap_or(0.);
            let yaw = state.float("rotation").unwrap_or(0.);
            shape.yaw = yaw;
            let count = |name| state.int(name).unwrap_or(0) as u32;
            let body = &mut shape.body;
            let rising = body.recover.map_or(0, |(_, up)| up);
            body.recover = (count("state") == RECOVERS).then(|| (count("recover"), rising));
            body.jump_wait = count("jumpDelay");
            if let Some([x, y, z]) = words::<3>(state, "velocity") {
                body.velocity = V(x, y, z);
                body.since_ground = count("jumpSurfaceLastContact");
            }
            let position = position.unwrap_or_else(|| self.host.position(id));
            self.host.set_transform(
                id,
                Transform {
                    position,
                    rotation: matrix::rotation([0., 0., 1.], yaw),
                },
            );
            if let (Some(other), Some(state)) = (steered, state.all("state").find_map(record)) {
                self.correct(mirror, other, state);
            }
        } else if self.host.is_a(id, "Camera") {
            let turn = ["pitch", "yaw"].map(|name| state.float(name).unwrap_or(0.));
            let position = position.unwrap_or_else(|| self.host.position(id));
            let around = state.int("orbitObject").map(|n| n as u32);
            let around = around.and_then(|n| mirror.ghosts.get(&n).copied());
            let orbit = words::<3>(state, "orbit").map(|[near, far, _]| Orbit {
                target: around,
                point: state.place("orbitPoint").unwrap_or(position),
                distance: far - near,
            });
            self.host.shape(id).orbit = orbit;
            self.turn_camera(id, position, turn);
            if orbit.is_some() && mirror.sends_centers() {
                let place = self.host.transform(id);
                let position = self.orbiting(id, place.rotation);
                self.host.set_position(id, position);
            }
        } else if self.host.is_a(id, "Vehicle") {
            self.correct_vehicle(id, state);
        } else if self.host.is_a(id, "Turret") {
            if let Some([_, turn, tilt]) = words::<3>(state, "rotation") {
                self.host.receive_aim(id, [turn, tilt]);
            }
        }
    }
    fn correct_vehicle(&mut self, id: u32, state: &Record) {
        let (Some(position), Some(turn)) = (state.place("position"), words::<4>(state, "rotation"))
        else {
            return;
        };
        let turn = matrix::from_quaternion(turn);
        let [x, y, z] = words::<3>(state, "velocity").unwrap_or_default();
        self.host.shape(id).body.velocity = V(x, y, z);
        self.host.set_transform(
            id,
            Transform {
                position,
                rotation: turn,
            },
        );
        let driven = Driven {
            steering: words::<2>(state, "steering").unwrap_or_default(),
            brakes: state.flag("braking"),
            frozen: state.flag("frozen"),
            turn,
            spin: words::<3>(state, "angularMomentum").unwrap_or_default(),
            ..Driven::default()
        };
        self.host.receive_driven(id, driven);
        if self.host.is_a(id, "WheeledVehicle") {
            let wheels = state.all("wheel").filter_map(|value| match value {
                Value::Word(word) => Some(f32::from_bits(*word)),
                _ => None,
            });
            let wheels: Vec<_> = wheels.collect();
            self.receive_wheels(id, wheels.as_chunks().0);
        }
        self.carry(id);
    }

    /// One move of the recorded player. Moves that are done again after a
    /// correction change nothing but the place.
    pub(super) fn step_control(&mut self, mirror: &mut Mirror, step: Move, again: bool) {
        let Some(id) = self.host.control(mirror.server) else {
            return;
        };
        let mut steps = HashMap::from([(id, input(step))]);
        self.pass_on(id, &mut steps);
        let step = steps.remove(&id).unwrap_or_default();
        for (other, step) in steps {
            if self.host.is_a(other, "Vehicle") {
                self.host.refill(other);
                self.drive_vehicle(other, Some(&step));
            } else if self.host.is_a(other, "Turret") {
                self.steer_turret(other, &step);
            }
        }
        if self.host.is_a(id, "Player") {
            if again {
                self.walk_again(id, step);
            } else {
                self.host.refill(id);
                self.tick_player(id, step);
            }
        } else if self.host.is_a(id, "Camera") {
            self.tick_camera(id, step);
        }
    }
    /// Seats whose vehicle has arrived by now.
    pub(super) fn take_seats(&mut self, mirror: &mut Mirror) {
        for (rider, seat) in std::mem::take(&mut mirror.seats) {
            let Some(id) = mirror.ghosts.get(&rider).copied() else {
                continue;
            };
            match seat {
                None => self.unmount(id),
                Some((mount, node)) => match mirror.ghosts.get(&mount).copied() {
                    Some(mount) => self.mount_object(mount, id, node),
                    None => {
                        mirror.seats.insert(rider, seat);
                    }
                },
            }
        }
    }
    pub(super) fn move_ghosts(&mut self, mirror: &mut Mirror) {
        let control = self.host.control(mirror.server);
        let steered = control.and_then(|id| self.host.steered(id));
        for id in self.host.active() {
            if self.host.is_a(id, "Projectile") {
                self.tick_projectile(id);
                continue;
            }
            if self.host.get(id).is_none() || !self.host.is_a(id, "ShapeBase") {
                continue;
            }
            self.tick_animation(id);
            self.tick_images(id);
            if Some(id) == control || Some(id) == steered && self.host.is_a(id, "Vehicle") {
                continue;
            }
            if self.host.is_a(id, "Player") {
                let motion = mirror.motions.entry(id).or_default();
                motion.age += 1;
                if motion.age <= GUESSES || self.host.mount(id).is_some() {
                    let step = motion.step;
                    self.tick_player(id, step);
                }
            } else if self.host.mount(id).is_some() {
                self.follow(id);
            } else if self.host.is_a(id, "Item") {
                self.tick_item(id);
            } else if let Some(motion) = mirror.motions.get_mut(&id) {
                // The first tick after a message shows what it said.
                motion.age += 1;
                if !(2..=GUESSES).contains(&motion.age) {
                    continue;
                }
                if self.host.is_a(id, "Vehicle") {
                    self.host.coast(id);
                } else {
                    let V(x, y, z) = self.host.shape(id).body.velocity * SECONDS;
                    let place = matrix::add(self.host.position(id), [x, y, z]);
                    self.host.set_position(id, place);
                }
            }
        }
    }

    pub(super) fn read_targets(&mut self, mirror: &mut Mirror, start: &Record) {
        // The first 32 belong to teams, the others to objects.
        let mut number = None;
        let mut found = Record {
            class: "TargetInfoEvent",
            fields: Vec::new(),
        };
        for (name, value) in &start.fields {
            let own = match *name {
                "slot" => {
                    self.describe_target(mirror, number.take(), &found);
                    found.fields.clear();
                    number = Some(tag(value) as usize);
                    continue;
                }
                name => name.strip_prefix("target."),
            };
            if let (Some(own), Some(n)) = (own, &mut number) {
                if found.fields.is_empty() {
                    *n += 32;
                }
                found.fields.push((own, value.clone()));
            } else if number.is_some() {
                found.fields.push((name, value.clone()));
            }
            if *name == "link" {
                break;
            }
        }
        self.describe_target(mirror, number, &found);
    }
    pub(super) fn receive_target(&mut self, mirror: &mut Mirror, event: &Record) {
        let number = event.int("target").map(|n| n as usize);
        self.describe_target(mirror, number, event);
    }
    fn describe_target(&mut self, mirror: &mut Mirror, number: Option<usize>, record: &Record) {
        let Some(number) = number else { return };
        let mut text = |name: &str| {
            let text = match record.get(name)? {
                Value::Text(text) => text.as_str().into(),
                value => mirror.texts.get(&tag(value))?.clone(),
            };
            Some(self.mark(&text))
        };
        let [name, skin, voice, kind] = ["name", "skin", "voice", "type"].map(&mut text);
        let known = &mirror.datablocks;
        let datablock = record.int("datablock").and_then(|n| known.get(&(n as u32)));
        self.host.targets.describe(
            number,
            Described {
                name,
                skin,
                voice,
                kind,
                pitch: record.float("voicePitch"),
                datablock: datablock.map(|id| id.to_string().into()),
                group: record.int("sensorGroup").map(|n| n as u32),
                render: record.int("render").map(|n| n as u32),
                visible: record.int("visibleTo").map(|n| n as u32),
                friendly: record.int("friendTo").map(|n| n as u32),
            },
        );
    }
}
