//! The objects that another server shows.
use super::*;
use crate::{
    first::{
        effects::{self, UP},
        inventory::{self, Mounted},
        moving::{self, Route},
        net::facts::{BULLET_SPEED, NO_TEAM, SCENERY, SPEED, STEEPEST, THINGS, YAW},
        sensors, shots,
        space::Stance,
        turrets, vehicles, weapons,
        world::{Base, State, Thread, RECHARGE},
    },
    network::wire::{data_class, Record, Value},
};
use std::f32::consts::TAU;

impl Mirror {
    pub(super) fn begin(&mut self, vm: &mut Vm<World>, index: u32, record: &Record) {
        self.end(vm, index);
        let id = if record.class == "SimLight" {
            // The files of the buildings have all the light.
            return;
        } else if SCENERY.contains(&record.class) {
            scenery(vm, record)
        } else if THINGS.contains(&record.class) {
            let base = Base {
                team: -1,
                is_active: true,
                ..Base::default()
            };
            vm.host.put_object(record.class, "", Some(base), None)
        } else {
            match self.shot(vm, record) {
                Some(id) => id,
                None => return,
            }
        };
        if record.class == "SimTerrain" {
            // Its files may only come later.
            self.is_ready = false;
        }
        vm.host.is_changed = true;
        self.ids.insert(index, id);
        self.update(vm, index, record, true);
    }
    pub(super) fn end(&mut self, vm: &mut Vm<World>, index: u32) {
        if let Some(id) = self.ids.remove(&index) {
            world::delete(vm, id);
        }
    }
    pub(super) fn update(&mut self, vm: &mut Vm<World>, index: u32, record: &Record, is_new: bool) {
        let Some(id) = self.ids.get(&index).copied() else {
            return;
        };
        if vm.host.base(id).is_none() {
            return;
        }
        if record.flag("gone") {
            // It blew up, and nothing stays.
            blow_up(vm, id);
            return self.end(vm, index);
        }
        self.game(vm, id, record);
        self.shape(vm, id, record, is_new);
        match record.class {
            "Player" => self.player(vm, id, record, is_new),
            "Item" | "Mine" => item(&mut vm.host, id, record),
            "Turret" => {
                let limits = turrets::limits(vm, id);
                let told = turrets::Told {
                    turned: ["yaw", "pitch"].map(|name| record.float(name)),
                    fired: record.int("shot").map(|n| n as u32),
                    phase: record.int("state").map(|n| n as u32),
                    beams: record.flag("firing"),
                };
                let base = vm.host.base_mut(id).unwrap();
                base.barrel.get_or_insert_default().tell(&told, limits);
            }
            "Moveable" => self.lift(vm, id, record),
            "Flier" => self.vehicle(vm, id, record, is_new),
            _ if !is_new => self.shot_update(vm, id, record),
            _ => (),
        }
    }
    /// Its team, and who has it.
    fn game(&self, vm: &mut Vm<World>, id: u32, record: &Record) {
        let Some(team) = record.int("team") else {
            return;
        };
        let client = |name| record.int(name).map_or(0, |n| n as u32 + CLIENTS);
        let (owner, control) = (client("owner"), client("control"));
        let base = vm.host.base_mut(id).unwrap();
        base.team = if team == i64::from(NO_TEAM) {
            -1
        } else {
            team as i32
        };
        base.owner = owner;
        if control != self.own {
            base.control = control;
        }
        if owner != 0 && record.class == "Player" {
            client::known(&mut vm.host, owner).owned = Some(id);
        }
    }
    fn shape(&mut self, vm: &mut Vm<World>, id: u32, record: &Record, is_new: bool) {
        if let Some(number) = record.int("datablock") {
            let name = data::name(&data_class(record.class), number);
            let data = vm.host.find_data(&name);
            let most = data.map_or(0., |data| vm.host.number(data, "maxEnergy"));
            let base = vm.host.base_mut(id).unwrap();
            base.data = data;
            if is_new {
                base.energy = most;
            }
            vm.host.is_changed = true;
        }
        if let Some(mark) = record.int("mapName").map(|n| n as usize) {
            let marks = &mut vm.host.server.marks;
            marks.resize(marks.len().max(mark + 1), None);
            marks[mark] = Some(id);
            if let Some(name) = self.names.get(&mark) {
                vm.host.base_mut(id).unwrap().map_name = name.clone();
            }
        }
        threads(&mut vm.host, id, record);
        let base = vm.host.base_mut(id).unwrap();
        if ["StaticShape", "Sensor", "Turret", "Moveable"].contains(&record.class) {
            if let Some(position) = record.place("position") {
                base.position = position;
                base.rotation = record.place("rotation").unwrap_or_default();
                vm.host.is_changed = true;
            }
        }
        let base = vm.host.base_mut(id).unwrap();
        if let Some(works) = record.int("works") {
            let state = match (works, record.int("disabled")) {
                (1.., _) => State::Enabled,
                (_, Some(1..)) => State::Disabled,
                _ => State::Destroyed,
            };
            base.damage = record.float("damage").unwrap_or(0.);
            let is_other = std::mem::replace(&mut base.state, state) != state;
            if state == State::Destroyed && is_other && !is_new {
                blow_up(vm, id);
            }
        }
        if let Some(active) = record.int("active") {
            let base = vm.host.base_mut(id).unwrap();
            base.is_active = active != 0;
        }
    }

    fn player(&mut self, vm: &mut Vm<World>, id: u32, record: &Record, is_new: bool) {
        let base = vm.host.base_mut(id).unwrap();
        if let Some(dead) = record.int("dead") {
            if dead != 0 && !base.gear.is_dead {
                base.gear.is_dead = true;
                base.gear.is_gone = record.flag("blown");
                base.damage = 1.;
                if let Some(number) = record.int("deathAnimation") {
                    base.gear.animation = (number as i32, base.gear.animation.1 + 1);
                }
            } else if dead == 0 {
                base.damage = record.float("damage").unwrap_or(0.);
            }
        }
        if let Some(number) = record.int("animation") {
            base.gear.animation = (number as i32, base.gear.animation.1 + 1);
        }
        if let Some(rate) = record.float("rechargeRate") {
            vm.host.set_native(id, RECHARGE, rate.to_string().into());
        }
        if self.moves.steered(&vm.host) != Some(id) {
            self.stand(vm, id, record, is_new);
        }
        let seat = record.int("mountPoint").unwrap_or(0) as i32;
        if let Some(mount) = record.int("mount") {
            let vehicle = self.ids.get(&(mount as u32)).copied();
            vehicles::mount(vm, id, vehicle.map(|vehicle| (vehicle, seat)));
        } else if record.has("mounts") {
            vehicles::mount(vm, id, None);
        }
        hold(vm, id, record);
    }
    /// Where another player is and what they do.
    fn stand(&mut self, vm: &mut Vm<World>, id: u32, record: &Record, is_new: bool) {
        let Some(position) = record.place("position") else {
            return;
        };
        let seen = self.settle(&mut vm.host, id);
        let base = vm.host.base_mut(id).unwrap();
        let data = base.data;
        if record.has("ticks") {
            base.wish = wish(record);
        }
        let old = base.energy;
        let most = data.map_or(0., |data| vm.host.number(data, "maxEnergy"));
        let speed = record.float("speed").unwrap_or(0.) * SPEED;
        let stance = Stance {
            position,
            velocity: record
                .place("direction")
                .unwrap_or_default()
                .map(|n| n * speed),
            turned: [
                record.float("yaw").unwrap_or(0.) * YAW,
                record.float("pitch").unwrap_or(0.) * STEEPEST,
            ],
            has_contact: record.flag("contact"),
            air_ticks: record.int("ticks").unwrap_or(0) as u32,
            energy: record.float("energy").map_or(old, |part| part * most),
        };
        space::stand(vm, id, &stance);
        if !is_new {
            self.glide(&mut vm.host, id, seen);
        }
    }
    fn lift(&mut self, vm: &mut Vm<World>, id: u32, record: &Record) {
        if let Some(path) = record.int("path") {
            let data = vm.host.data(id);
            let speed = data.map_or(1., |data| vm.host.number_or(data, "speed", 1.));
            let points = self.paths.get(&path).filter(|points| !points.is_empty());
            let route = points.map(|points| Route::new(points.clone(), speed).into());
            vm.host.base_mut(id).unwrap().route = route;
        }
        let told = moving::Told {
            last: record.int("last").map(|n| n as usize),
            time: record.float("time").unwrap_or(0.),
            going: record.int("target").map(|target| {
                let going = record.int("going").unwrap_or(0) as u32;
                (record.flag("blocked"), target as usize, going)
            }),
        };
        if let Some(route) = &mut vm.host.base_mut(id).unwrap().route {
            route.tell(&told);
            // Without this, one that stands still would never get there.
            moving::settle(vm, id, true);
        }
    }
    fn vehicle(&mut self, vm: &mut Vm<World>, id: u32, record: &Record, is_new: bool) {
        let base = vm.host.base_mut(id).unwrap();
        if let Some(damage) = record.float("vehicleDamage") {
            base.damage = damage;
        }
        if self.moves.control == Some(id) {
            return;
        }
        if record.has("ticks") {
            base.wish = wish(record);
            base.wish.turn[0] = record.float("turn").unwrap_or(0.);
        }
        let told = vehicles::Told {
            speed: record.float("speed").or(record.float("thrust")),
            wanted: record.float("wantedSpeed"),
            side: None,
            up: None,
            rests: record.int("state").map(|state| state != 2),
            shots: record.int("shot").map(|n| n as u32),
        };
        vehicles::tell(vm, id, &told);
        if let Some(position) = record.place("vehiclePosition") {
            let seen = self.settle(&mut vm.host, id);
            let base = vm.host.base_mut(id).unwrap();
            base.position = position;
            base.rotation = record.place("vehicleRotation").unwrap_or_default();
            if !is_new {
                self.glide(&mut vm.host, id, seen);
            }
        }
    }

    /// Something that a weapon fires. Lasers are over at once.
    fn shot(&self, vm: &mut Vm<World>, record: &Record) -> Option<u32> {
        let name = data::name(&data_class(record.class), record.int("datablock")?);
        let data = vm.host.find_data(&name)?;
        let by = self.numbered(record.int("shooter")).unwrap_or(0);
        let place = |name| record.place(name);
        if record.class == "LaserProjectile" {
            let from = place("position").or_else(|| Some(weapons::end_of(vm, by)?.position));
            let ends = [from?, place("end")?];
            effects::beam(&mut vm.host, data, by, ends, record.flag("hit"));
            return None;
        }
        let start = place("position");
        let start = start.or_else(|| Some(vm.host.base(by)?.position));
        let start = start.unwrap_or_default();
        let velocity = if let Some(end) = place("end") {
            minus(end, start)
        } else if let Some(way) = place("direction") {
            let speed = record.float("speed").unwrap_or(0.) * BULLET_SPEED;
            way.map(|n| n * speed)
        } else {
            place("velocity").unwrap_or([0., 1., 0.])
        };
        let id = shots::put(vm, data, by, start, velocity)?;
        self.reach(&mut vm.host, id, record);
        Some(id)
    }
    fn numbered(&self, number: Option<i64>) -> Option<u32> {
        self.ids.get(&(number? as u32)).copied()
    }
    /// What a beam reaches now.
    fn reach(&self, world: &mut World, id: u32, record: &Record) {
        if ["Lightning", "RepairEffect"].contains(&record.class) {
            let target = self.numbered(record.int("target"));
            let offset = record.place("offset").unwrap_or_default();
            shots::reach(world, id, target.map(|target| (target, offset)));
        }
    }
    fn shot_update(&mut self, vm: &mut Vm<World>, id: u32, record: &Record) {
        self.reach(&mut vm.host, id, record);
        let base = vm.host.base_mut(id).unwrap();
        let old = base.position;
        let position = record.place("position");
        if record.flag("explodes") {
            let at = match (position, record.float("at"), &base.shot) {
                (Some(position), ..) => position,
                (_, Some(ms), Some(shot)) => {
                    let way = base.velocity.map(|n| n * ms * 0.001);
                    matrix::add(shot.at.position, way)
                }
                _ => old,
            };
            let facing = record.place("normal").unwrap_or(UP);
            let data = base.data.take();
            base.shot = None;
            let number = record.int("explosion");
            let name = number.map(|number| data::name("ExplosionData", number));
            match (name.filter(|name| vm.host.find_data(name).is_some()), data) {
                (Some(name), _) => effects::explosion(vm, &name, at, facing, 1),
                (None, Some(data)) => shots::show(vm, data, at, facing),
                _ => (),
            }
            return;
        }
        let speed = |v: Vector| v.iter().map(|n| n * n).sum::<f32>().sqrt();
        if let Some(position) = position {
            base.position = position;
        }
        if let Some(velocity) = record.place("velocity") {
            base.velocity = velocity;
        } else if let Some(way) = record.place("direction") {
            let fast = speed(base.velocity);
            base.velocity = way.map(|n| n * fast);
        } else if let Some(position) = position.filter(|_| record.class == "SeekingMissile") {
            // It goes on as it came here.
            let way = minus(position, old);
            let part = speed(base.velocity) / speed(way).max(f32::MIN_POSITIVE);
            if speed(way) > 0.1 {
                base.velocity = way.map(|n| n * part);
            }
        }
    }
}

fn blow_up(vm: &mut Vm<World>, id: u32) {
    let middle = sensors::middle(&vm.host, id);
    if let Some(data) = vm.host.data(id) {
        shots::show(vm, data, middle, UP);
    }
}
/// What a mission has from the start and what never changes.
fn scenery(vm: &mut Vm<World>, record: &Record) -> u32 {
    let id = vm.host.put_object(record.class, "", None, None);
    for (name, value) in data::fields(record) {
        vm.host.set_native(id, &name, value);
    }
    if record.class == "SimVolume" {
        let file = record.text("fileName").unwrap_or_default();
        if let Err(e) = vm.files.mount_volume(file) {
            vm.print(Level::Warning, format!("{file}: {e}"));
        }
    }
    id
}
fn wish(record: &Record) -> crate::first::player::Move {
    let part = |name| record.float(name).unwrap_or(0.);
    crate::first::player::Move {
        way: [part("right") - part("left"), part("forward") - part("back")],
        turn: [0.; 2],
        jet: record.flag("jet"),
        jump: record.flag("jump"),
        crouch: record.flag("crouch"),
        fire: false,
    }
}
/// The animations of a shape. They have numbers in its data block.
fn threads(world: &mut World, id: u32, record: &Record) {
    let numbers = |name| record.all(name).filter_map(number);
    let rows = numbers("slot").zip(numbers("sequence"));
    let rows = rows.zip(numbers("state")).zip(numbers("isForward"));
    let rows = rows.zip(numbers("atEnd"));
    let data = world.data(id);
    for ((((slot, sequence), state), forward), at_end) in rows {
        let row = data.map_or("", |data| {
            world.text(data, &format!("sequenceSound{sequence}"))
        });
        let name: Rc<str> = row.split('\t').next().unwrap_or_default().into();
        let base = world.base_mut(id).unwrap();
        let Some(thread) = base.threads.get_mut(slot as usize) else {
            continue;
        };
        let is_backward = forward == 0;
        let is_same = thread.sequence == name && thread.is_backward == is_backward;
        let end = if is_backward { 0. } else { 1. };
        let position = match at_end != 0 {
            true => end,
            false if is_same => thread.position,
            false => 1. - end,
        };
        *thread = Thread {
            sequence: name,
            is_playing: state == PLAYS,
            is_backward,
            position,
        };
    }
}
/// The state of an animation that goes on.
const PLAYS: i64 = 0;
fn number(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => Some(*n as i64),
        _ => None,
    }
}
/// What a player holds.
fn hold(vm: &mut Vm<World>, id: u32, record: &Record) {
    let numbers = |name| record.all(name).filter_map(number);
    // The slots of animations come first.
    let threads = record.all("sequence").count();
    let rows = numbers("slot").skip(threads).zip(numbers("item"));
    let rows = rows.zip(numbers("trigger")).zip(numbers("ammo"));
    for ((((slot, item), on), loaded), fired) in rows.zip(numbers("fireCount")) {
        let slot = slot as usize;
        let item = vm.host.find_data(&data::name("ItemData", item));
        let base = vm.host.base_mut(id).unwrap();
        let old = base.gear.mounted[slot].as_ref().map(|mounted| mounted.item);
        if old != item {
            base.gear.mounted[slot] = item.map(|item| Mounted {
                item,
                is_loaded: loaded != 0,
                fired: fired as u32,
                ..Mounted::default()
            });
            inventory::weigh(&mut vm.host, id);
            if item.is_some() {
                weapons::begin(vm, id, slot);
            }
        }
        weapons::tell_state(vm, id, slot, [on != 0, loaded != 0], fired as u32);
    }
}
fn item(world: &mut World, id: u32, record: &Record) {
    if record.has("rotates") {
        let turns = if record.flag("rotates") {
            "True"
        } else {
            "False"
        };
        world.set_native(id, "rotates", turns.into());
    }
    let base = world.base_mut(id).unwrap();
    if let Some(position) = record.place("itemPosition") {
        base.position = position;
    }
    if let Some(turn) = record.float("turn") {
        base.rotation = [0., 0., turn * TAU];
    }
    base.is_resting = record.flag("rests");
    if base.is_resting {
        base.velocity = [0.; 3];
    } else if let Some(velocity) = record.place("velocity") {
        base.velocity = velocity;
    }
}
