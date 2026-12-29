//! What messages say about the things of a mission. The layouts in `wire.txt`
//! ask for values by name, and the answers come from the state of the match.
//! `mirror/objects.rs` reads them again.
use super::data;
use crate::{
    first::{
        observer::View,
        ray, shots, vehicles, weapons,
        world::{Base, State, World, MANAGER, RECHARGE},
    },
    matrix::Vector,
    network::wire::{self, Ask, Built, Record, Unit, Value, FIRST},
};
use std::{collections::HashMap, f32::consts::TAU};

/// How far up a player can look, in radians.
pub const STEEPEST: f32 = 1.535_889_7;
/// Metres per second and radians for one step of what players send.
pub const SPEED: f32 = 1. / 512.;
pub const YAW: f32 = TAU / 511.;
/// The same for bullets.
pub const BULLET_SPEED: f32 = 1. / 16.;
/// The team of nobody.
pub const NO_TEAM: i32 = 15;
/// The number of nothing.
pub const NOTHING: u32 = 1023;
/// Smaller numbers of targets are players, the others are marks.
pub const PLAYERS: u32 = 128;
/// What a mission has from the start. Players know it all the time.
pub const SCENERY: [&str; 11] = [
    "SimVolume",
    "SimPalette",
    "SimTerrain",
    "SimLight",
    "Sky",
    "StarField",
    "Planet",
    "Snowfall",
    "MissionCenterPos",
    "InteriorShape",
    "Marker",
];
/// What has a data block and stands or moves around.
pub const THINGS: [&str; 9] = [
    "ObserverCamera",
    "StaticShape",
    "Sensor",
    "Turret",
    "Moveable",
    "Item",
    "Mine",
    "Flier",
    "Player",
];
/// Ticks between two messages about something that is on its way, and about
/// beams.
const FLYING: u32 = 4;
const POINTING: u32 = 2;
/// The most milliseconds that bullets can tell.
const LONGEST: f32 = 32767.;
/// The state of an animation that waits.
const WAITS: u32 = 1;

/// How one player gets to know an object.
pub struct Teller<'a> {
    pub world: &'a World,
    /// The numbers that this player knows objects by.
    pub numbers: &'a HashMap<u32, u32>,
    pub client: u32,
    /// How far turrets can look down and up.
    pub limits: &'a HashMap<u32, [f32; 2]>,
    pub tick: u32,
    pub new: bool,
}

fn number(n: impl Into<f64>) -> Option<Value> {
    Some(Value::Number(n.into()))
}
fn flag(on: bool) -> Option<Value> {
    number(u32::from(on))
}
fn word(n: f32) -> Option<Value> {
    Some(Value::Word(n.to_bits()))
}
fn length(v: Vector) -> f32 {
    v.iter().map(|n| n * n).sum::<f32>().sqrt()
}
fn unit(v: Vector) -> Vector {
    v.map(|n| n / length(v).max(f32::MIN_POSITIVE))
}
/// The name of a class as the layouts write it.
pub fn class_of(class: &str) -> Option<&'static str> {
    let all = SCENERY.iter().chain(&THINGS).chain(&shots::CLASSES);
    let found = all.copied().find(|known| known.eq_ignore_ascii_case(class));
    match found {
        Some("Rocket") => Some("RocketDumb"),
        None if class == "LaserProjectile" => Some("LaserProjectile"),
        // Nothing in a match needs them.
        Some("Marker") => None,
        found => found,
    }
}

impl Teller<'_> {
    pub fn describe(&self, id: u32, class: &'static str) -> Built {
        wire::build(
            FIRST,
            class,
            self.new,
            &|ask| match SCENERY.contains(&class) {
                true => self.scenery(id, class, ask),
                false => self.thing(id, class, ask),
            },
        )
    }
    /// What never changes.
    fn scenery(&self, id: u32, class: &str, ask: &Ask) -> Option<Value> {
        let place = self.world.base(id);
        match ask.name {
            "team" => self.team(place.map_or(-1, |base| base.team)),
            "owner" | "control" | "hidden" => None,
            "position" | "rotation" if class == "InteriorShape" && !self.new => None,
            "position" | "rotation" => match place {
                Some(base) => {
                    let of = [base.position, base.rotation];
                    word(of[usize::from(ask.name == "rotation")][ask.nth % 3])
                }
                None => data::answer(self.world, id, class, ask),
            },
            // The files have the light that is usual.
            "shapes" | "lights" => Some(Value::Word(0)),
            "fileName" if class == "InteriorShape" && !self.new => None,
            _ => data::answer(self.world, id, class, ask),
        }
    }
    fn team(&self, team: i32) -> Option<Value> {
        number(match team {
            0..NO_TEAM => team,
            _ => NO_TEAM,
        })
    }
    fn number_of(&self, id: Option<u32>) -> Option<Value> {
        self.numbers.get(&id?).and_then(|n| number(*n))
    }
    fn thing(&self, id: u32, class: &str, ask: &Ask) -> Option<Value> {
        let (base, is_gone) = self.world.told_base(id)?;
        let nth = ask.nth % 3;
        let is_own = base.control == self.client && !self.new;
        match ask.name {
            "team" => return self.team(base.team),
            "owner" | "control" => {
                let client = match ask.name {
                    "owner" => base.owner,
                    _ => base.control,
                };
                return client.checked_sub(MANAGER).and_then(number);
            }
            "gone" => return flag(is_gone),
            "datablock" => {
                let is_shot = base.shot.is_some();
                let data = base.data.filter(|_| self.new || !is_shot);
                return data::place(self.world, data?).and_then(number);
            }
            "sequence" => return self.thread(base, ask.slot, |row, _| Some(row)),
            "state" if ask.layout == "ShapeBase" => {
                let state = |_, thread: &crate::first::world::Thread| {
                    Some(if thread.is_playing { 0 } else { WAITS })
                };
                return self.thread(base, ask.slot, state);
            }
            "isForward" => {
                return self.thread(base, ask.slot, |_, t| Some(u32::from(!t.is_backward)))
            }
            "atEnd" => {
                return self.thread(base, ask.slot, |_, thread| {
                    let end = if thread.is_backward { 0. } else { 1. };
                    Some(u32::from(thread.position == end))
                })
            }
            _ => {}
        }
        if let Some(shot) = &base.shot {
            return self.shot(base, shot, class, ask);
        }
        match (ask.layout, ask.name) {
            ("StaticBase", "position" | "rotation") => {
                let stays = ["StaticShape", "Sensor", "Turret"].contains(&class);
                let stays = stays || class == "Moveable" && base.route.is_none();
                let of = [base.position, base.rotation];
                stays.then(|| Value::Word(of[usize::from(ask.name == "rotation")][nth].to_bits()))
            }
            ("StaticBase", "works") => flag(base.state == State::Enabled),
            ("StaticBase", "disabled") => flag(base.state == State::Disabled),
            ("StaticBase", "active") => flag(base.is_active),
            (_, "damage" | "vehicleDamage") => number(self.damage(base)),
            ("StaticShape", "mapName") => {
                let mut marks = self.world.server.marks.iter();
                let mark = marks.position(|mark| *mark == Some(id));
                mark.and_then(|mark| number(mark as u32))
            }
            ("turret", name) => {
                let limits = self.limits.get(&id).copied().unwrap_or([0., 1.]);
                let barrel = base.barrel.as_ref();
                let told = barrel.map(|barrel| barrel.say(limits)).unwrap_or_default();
                match name {
                    "yaw" => number(told.turned[0]?),
                    "pitch" => number(told.turned[1]?),
                    "shot" => number(told.fired? % 4),
                    "state" => number(told.phase?),
                    _ => flag(told.beams),
                }
            }
            ("Item", name) => self.item(id, base, name, nth),
            ("Moveable", name) => {
                let route = base.route.as_ref()?;
                let told = route.say();
                let (is_blocked, target, going) = told.going?;
                match name {
                    "path" => number(paths(self.world).position(|other| other == id)? as u32),
                    "last" => number(told.last? as u32),
                    "time" => word(told.time),
                    "blocked" => flag(is_blocked),
                    "target" => number(target as u32),
                    _ => number(going),
                }
            }
            ("vehicle", "vehicleRotation" | "vehiclePosition") if !is_own => {
                let of = [base.position, base.rotation];
                word(of[usize::from(ask.name == "vehicleRotation")][nth])
            }
            ("vehicle" | "move", name) if class == "Flier" => {
                let flight = base.flight.as_ref()?;
                let told = vehicles::say(self.world, base.data?, flight);
                match name {
                    "speed" | "thrust" => number(told.speed?.clamp(0., 1.)),
                    "wantedSpeed" => number(told.wanted?.clamp(0., 1.)),
                    "shot" => number(told.shots? % 4),
                    "state" => number(if told.rests? { 0 } else { 2 }),
                    "turn" => word(base.wish.turn[0]),
                    "ticks" => number(0),
                    _ if base.control == 0 => None,
                    _ => moves(base, name),
                }
            }
            ("Player" | "move", name) => self.player(id, base, name, ask, is_own),
            _ => None,
        }
    }
    /// Of all that it can take.
    fn damage(&self, base: &Base) -> f32 {
        let most = base.data.map_or(1., |data| self.world.max_damage(data));
        (base.damage / most.max(f32::MIN_POSITIVE)).clamp(0., 1.)
    }
    /// Something about an animation. Those that the data block doesn't name
    /// have no number.
    fn thread(
        &self,
        base: &Base,
        slot: usize,
        what: impl Fn(u32, &crate::first::world::Thread) -> Option<u32>,
    ) -> Option<Value> {
        const ROWS: u32 = 16;
        let (thread, data) = (base.threads.get(slot)?, base.data?);
        let is_it = |row: &u32| {
            let row = self.world.text(data, &format!("sequenceSound{row}"));
            let name = row.split('\t').next().unwrap_or_default();
            !name.is_empty() && name.eq_ignore_ascii_case(&thread.sequence)
        };
        let row = (0..ROWS).find(is_it)?;
        number(what(row, thread)?)
    }
    fn item(&self, id: u32, base: &Base, name: &str, nth: usize) -> Option<Value> {
        let turns = self.world.flag(id, "rotates");
        match name {
            "rotates" => flag(turns),
            "collides" => flag(false),
            "thrownBy" => self.number_of(base.thrown.map(|thrown| thrown.0)),
            // It turns by itself.
            "turn" if turns => number(0),
            "turn" => number((base.rotation[2] / TAU).rem_euclid(1.)),
            "itemPosition" => word(base.position[nth]),
            "rests" => flag(base.is_resting),
            "velocity" => word(base.velocity[nth]),
            _ => None,
        }
    }
    fn player(&self, id: u32, base: &Base, name: &str, ask: &Ask, is_own: bool) -> Option<Value> {
        let gear = &base.gear;
        let body = base.body.as_ref().map(|body| &body.player);
        let mounted = gear.mounted.get(ask.slot).and_then(Option::as_ref);
        // An empty hand is only worth telling if there was something before.
        let there = mounted.is_some() || !self.new;
        let vehicle = gear.mount.filter(|(id, _)| self.numbers.contains_key(id));
        match name {
            "crouched" | "crouching" => flag(body.is_some_and(|body| body.is_crouching)),
            "mounts" => flag(vehicle.is_some()),
            "mount" => self.number_of(vehicle.map(|(id, _)| id)),
            "mountPoint" => number(vehicle?.1),
            "dead" => flag(gear.is_dead),
            "blown" => flag(gear.is_gone),
            "deathAnimation" => number(gear.animation.0.max(0)),
            // The server says more about oneself.
            "pitch" if is_own => None,
            "pitch" => number(base.body.as_ref().map_or(0., |body| body.pitch()) / STEEPEST),
            "position" => word(base.position[ask.nth % 3]),
            "speed" => {
                let speed = (length(base.velocity) / SPEED).round();
                (speed > 0.).then_some(Value::Number(speed.into()))
            }
            "direction" => Some(Value::Place(unit(base.velocity))),
            "contact" => flag(body.is_some_and(|body| body.has_contact)),
            "yaw" => number((base.rotation[2].rem_euclid(TAU) / YAW).round()),
            "energy" => {
                let most = base
                    .data
                    .map_or(1., |data| self.world.number(data, "maxEnergy"));
                number((base.energy / most.max(f32::MIN_POSITIVE)).clamp(0., 1.))
            }
            "ticks" => number(body.map_or(0, |body| body.air_ticks).min(15)),
            "jumped" => flag(false),
            "animation" => (gear.animation.1 > 0 && gear.animation.0 >= 0)
                .then(|| Value::Number(gear.animation.0.into())),
            "rechargeRate" => word(self.world.number(id, RECHARGE)),
            "usesMap" => {
                let client = self.world.server.client_by_id(base.owner);
                flag(client.is_some_and(|client| client.screen == MAP))
            }
            "item" if there => {
                let item = mounted.and_then(|mounted| data::place(self.world, mounted.item));
                number(item.map_or(-1, |item| item as i32))
            }
            "trigger" => flag(mounted?.is_triggered),
            "ammo" => flag(weapons::is_loaded(self.world, id, ask.slot)),
            "fireCount" => number(mounted.map_or(0, |mounted| mounted.fired) % 8),
            name if !gear.is_dead => moves(base, name),
            "forward" | "back" | "left" | "right" | "jet" | "jump" | "crouch" => number(0),
            _ => None,
        }
    }
    fn shot(&self, base: &Base, shot: &shots::Shot, class: &str, ask: &Ask) -> Option<Value> {
        let nth = ask.nth % 3;
        let is_laser = class == "LaserProjectile";
        match ask.name {
            "fresh" => flag(self.new),
            "explodes" => flag(shot.end.is_some() && !is_laser),
            "shooter" => self.number_of(Some(shot.by)),
            // The milliseconds of its flight tell where it ended.
            "at" => {
                let end = shot.end?[0];
                let way = std::array::from_fn(|i| end[i] - shot.at.position[i]);
                let seconds = length(way) / length(base.velocity).max(f32::MIN_POSITIVE);
                number((seconds * 1000.).round().min(LONGEST))
            }
            "normal" => Some(Value::Place(shot.end?[1])),
            "explosion" => {
                let data = base.data?;
                let name = match self.world.text(data, "explosionTag") {
                    "" => self.world.text(data, "explosionId"),
                    tag => tag,
                };
                data::place(self.world, self.world.find_data(name)?).and_then(number)
            }
            "inAir" => flag(false),
            "trail" => flag(true),
            "position" if ask.layout.starts_with("explode.") => word(shot.end?[0][nth]),
            "position" if is_laser => match self.numbers.contains_key(&shot.by) {
                true => None,
                false => word(shot.at.position[nth]),
            },
            "position" if class == "Bullet" => word(shot.at.position[nth]),
            "position" if class == "RocketDumb" && !self.new => None,
            "position" => word(shot.end.map_or(base.position, |end| end[0])[nth]),
            "velocity" => word(base.velocity[nth]),
            "time" => number(0),
            "direction" if class == "Bullet" => Some(Value::Place(unit(base.velocity))),
            "speed" => number((length(base.velocity) / BULLET_SPEED).round()),
            "bounce" => {
                let tells = shot.turns > 0 || shot.end.is_some();
                tells.then(|| Value::Number((shot.turns % 16).into()))
            }
            "end" if is_laser => word(shot.end?[0][nth]),
            "end" => word(self.pointed(shot).0[nth]),
            "hit" if is_laser => flag(base.is_active),
            "hit" => flag(self.pointed(shot).1),
            "energy" => number(1),
            "client" => number(base.credit.saturating_sub(MANAGER)),
            "reaches" => flag(self.reached(shot).is_some()),
            "target" => self.reached(shot).map(|(n, _)| Value::Number(n.into())),
            "offset" => word(self.reached(shot)?.1[nth]),
            _ => None,
        }
    }
    /// Where the beam of a targeting laser ends, and whether it hits anything.
    fn pointed(&self, shot: &shots::Shot) -> (Vector, bool) {
        let far = self.world.all(&["SimTerrain"]).next();
        let far = far.map_or(0., |land| self.world.number(land, "visibleDistance"));
        let to = shot.at.point([0., far, 0.]);
        match ray::cast(self.world, shot.at.position, to, shot.by) {
            Some(hit) => (shot.at.point([0., far * hit.part, 0.]), true),
            None => (to, false),
        }
    }
    /// The number of what a beam holds, and the place on it.
    fn reached(&self, shot: &shots::Shot) -> Option<(u32, Vector)> {
        let (id, offset) = match shot.kind {
            shots::Kind::Lightning { target, .. } => target?,
            shots::Kind::Repair { target, .. } => (target??, [0.; 3]),
            _ => return None,
        };
        Some((*self.numbers.get(&id)?, offset))
    }

    /// Some things change all the time, but players can follow them without
    /// being told. They only need a message when this number changes.
    pub fn stamp(&self, id: u32, class: &str, unit: &Unit) -> Option<u32> {
        let (base, _) = self.world.told_base(id)?;
        let first = unit.fields.first()?.0;
        let moves = length(base.velocity) > 0. || base.wish != Default::default();
        match (class, first) {
            ("Player", "pitch") | ("Flier", "vehicleRotation") => moves.then_some(self.tick),
            ("Player", "animation") => Some(base.gear.animation.1),
            ("Item" | "Mine", "itemPosition" | "velocity") if !base.is_resting => {
                Some(self.tick / FLYING)
            }
            ("Moveable", "last") => {
                let told = base.route.as_ref()?.say();
                let (is_blocked, target, going) = told.going?;
                let runs = going < 3 && !is_blocked;
                runs.then(|| told.last.unwrap_or(0) as u32 * 1000 + target as u32 * 10 + going)
            }
            ("Grenade", "fresh" | "position" | "velocity") => {
                let shot = base.shot.as_ref()?;
                Some(shot.turns * 2 + u32::from(shot.end.is_some()))
            }
            ("SeekingMissile", "position") => Some(self.tick / FLYING),
            ("TargetLaser", "fresh") => Some(self.tick / POINTING),
            _ => None,
        }
    }

    /// The exact state of what the player steers.
    pub fn control(&self, id: u32) -> Option<Record> {
        let class = class_of(&self.world.class(id))?;
        let class = wire::control_layout(FIRST, class)?;
        let base = self.world.base(id)?;
        let built = wire::build(FIRST, class, false, &|ask| self.exact(base, class, ask));
        Some(built.record(|_| true))
    }
    fn exact(&self, base: &Base, class: &str, ask: &Ask) -> Option<Value> {
        let nth = ask.nth % 3;
        let body = base.body.as_ref().map(|body| &body.player);
        let flight = base.flight.as_ref();
        let flight = flight.map(|flight| vehicles::say(self.world, base.data.unwrap_or(0), flight));
        let camera = || {
            let client = self.world.server.client_by_id(self.client)?;
            Some(client.view)
        };
        match (class, ask.name) {
            (_, "image" | "firing") => number(0),
            ("control.Player", "turn") => word(base.rotation[2]),
            ("control.Player", "pitch") => word(body?.turned[1]),
            ("control.Player", "contact") => flag(body?.has_contact),
            ("control.Player", "jetting") => flag(body?.is_jetting),
            ("control.Player", "recharge") => number(1),
            ("control.Player", "ticks") => number(body?.air_ticks.min(15)),
            ("control.Player" | "control.Turret", "energy") => word(base.energy),
            ("control.Turret", name) => {
                let barrel = base.barrel.as_ref()?;
                match name {
                    "yaw" => word(barrel.turned[0]),
                    "pitch" => word(barrel.turned[1]),
                    "shot" => number(barrel.fired % 4),
                    _ => number(0),
                }
            }
            ("control.ObserverCamera", "mode" | "target" | "orbit") => {
                let (mode, target, orbit) = self.view(camera()?);
                match ask.name {
                    "mode" => number(mode),
                    "target" => number(target),
                    _ => word(orbit[nth]),
                }
            }
            ("control.ObserverCamera", "position") => match camera()? {
                View::Orbit { middle, .. } => word(middle[nth]),
                View::Free { .. } => word(base.position[nth]),
            },
            (_, "position") => word(base.position[nth]),
            (_, "rotation") => word(base.rotation[nth]),
            (_, "velocity") => word(base.velocity[nth]),
            (_, "damage") => number(self.damage(base)),
            (_, "speed") => number(flight?.speed?.clamp(0., 1.)),
            (_, "wantedSpeed") => number(flight?.wanted?.clamp(0., 1.)),
            (_, "energy") => number(1),
            (_, "shot") => number(flight?.shots? % 4),
            (_, "state") => number(if flight?.rests? { 0 } else { 2 }),
            (_, "roll") => word(flight?.side?),
            (_, "lift") => word(flight?.up?),
            (_, "landed") => flag(flight?.rests?),
            _ => None,
        }
    }
    /// How a camera moves: a number, what it looks at, and how far it is, with
    /// the limits.
    fn view(&self, view: View) -> (u32, u32, Vector) {
        match view {
            View::Free { moves: true, .. } => (2, 0, [0.; 3]),
            View::Free { turns, .. } => (u32::from(turns), 0, [0.; 3]),
            View::Orbit {
                target,
                far,
                limits: [near, most],
                ..
            } => {
                let known = target.and_then(|id| self.numbers.get(&id));
                let mode = if known.is_some() { 3 } else { 4 };
                (mode, known.copied().unwrap_or(0), [far, near, most])
            }
        }
    }
}
/// The number of the page with the map.
const MAP: i32 = 2;
/// What the keys want.
fn moves(base: &Base, name: &str) -> Option<Value> {
    let [right, ahead] = base.wish.way;
    match name {
        "forward" => number(ahead.max(0.)),
        "back" => number((-ahead).max(0.)),
        "left" => number((-right).max(0.)),
        "right" => number(right.max(0.)),
        "jet" => flag(base.wish.jet),
        "jump" => flag(base.wish.jump),
        "crouch" => flag(base.wish.crouch),
        _ => None,
    }
}
/// The lifts and doors that have a way. Their place is the number of the way.
pub fn paths(world: &World) -> impl Iterator<Item = u32> + '_ {
    let all = world.all(&["Moveable"]);
    all.filter(|id| world.base(*id).is_some_and(|base| base.route.is_some()))
}
