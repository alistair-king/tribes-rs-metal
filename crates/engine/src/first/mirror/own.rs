//! The player who recorded: what the server says about them alone, and what
//! they did since then.
use super::*;
use crate::{
    first::{
        net::facts::NOTHING,
        observer::{self, View},
        player::Move,
        space::Stance,
    },
    network::wire::{datablock_class, Record, Value, FIRST},
};
use std::collections::VecDeque;

const MAP: i64 = 2;
const INVENTORY: i64 = 4;

/// What the player did that the server doesn't know yet.
#[derive(Default)]
pub(super) struct Moves {
    waiting: VecDeque<Move>,
    /// How many it knows.
    pub known: u32,
    /// The object that they move.
    pub control: Option<u32>,
}
impl Moves {
    /// The body that the player steers.
    pub fn steered(&self, world: &World) -> Option<u32> {
        self.control.filter(|id| world.is_a(*id, "Player"))
    }
}

impl Mirror {
    /// What the player did in the next tick.
    pub(super) fn go(&mut self, vm: &mut Vm<World>, wish: Move) {
        self.moves.waiting.push_back(wish);
        if self.is_ready {
            self.step(vm, wish);
        }
    }
    fn step(&self, vm: &mut Vm<World>, wish: Move) {
        let body = self.client(&mut vm.host).owned;
        let control = self.moves.control;
        for id in [body, control].into_iter().flatten() {
            if let Some(base) = vm.host.base_mut(id) {
                base.wish = wish;
            }
        }
        let Some(id) = control else { return };
        match &*vm.host.class(id) {
            "Player" => guess(vm, id),
            "Flier" => vehicles::guess(vm, id),
            "ObserverCamera" => observer::tick(vm),
            _ => (),
        }
    }
    /// Keep the camera at what it looks at, which has moved.
    pub(super) fn follow(&self, vm: &mut Vm<World>) {
        let camera = self.client(&mut vm.host).camera;
        if let Some(base) = camera.and_then(|id| vm.host.base_mut(id)) {
            base.wish = Move::default();
            observer::tick(vm);
        }
    }
    pub(super) fn view(&mut self, vm: &mut Vm<World>, record: &Record) {
        // An original server says -1 before the first move.
        let known = record.int("acknowledged").unwrap_or(0) as u32;
        let known = if known == u32::MAX { 0 } else { known };
        while self.moves.known < known && self.moves.waiting.pop_front().is_some() {
            self.moves.known += 1;
        }
        if let Some(mode) = record.int("mode").filter(|mode| *mode != 0) {
            self.client(&mut vm.host).screen = mode as i32;
        }
        self.client(&mut vm.host).shows_scores = record.flag("showsScores");

        for (part, changed) in record.all("part").zip(record.all("changed")) {
            if let (Value::Number(part), Value::Word(changed)) = (part, changed) {
                self.seen[*part as usize] ^= changed;
            }
        }
        if record.int("mode") == Some(MAP) {
            // The places of eight at a time, without those that nobody sees.
            let mapped = self.mapped.get_or_insert(self.seen);
            let from = record.int("from").unwrap_or(0) as usize;
            let bit = |place: usize| (place / 32 % 8, 1 << (place % 32));
            for place in from..from + 8 {
                let (word, bit) = bit(place);
                mapped[word] &= !bit;
            }
            for place in record.all("target").filter_map(number) {
                let (word, bit) = bit(place as usize);
                mapped[word] |= bit;
            }
            self.recognize(&mut vm.host, record);
        } else if record.int("mode").is_some_and(|mode| mode != 0) {
            self.mapped = None;
        }
        if record.int("mode") == Some(INVENTORY) {
            self.shop(&mut vm.host, record);
        }
        self.count(&mut vm.host, record);
        // Without this part, nothing changed for the player.
        let Some(index) = record.int("control") else {
            return;
        };
        let id = self.ids.get(&(index as u32)).copied();
        self.steer(vm, id.filter(|_| index as u32 != NOTHING));
        let body = self.client(&mut vm.host).owned;
        if let Some(base) = body.and_then(|id| vm.host.base_mut(id)) {
            base.gear.flash = record.float("damageFlash").unwrap_or(0.);
        }
        let Some((id, Value::Record(state))) = self.moves.control.zip(record.get("state")) else {
            return;
        };
        self.set(vm, id, state);
        if self.is_ready {
            for wish in self.moves.waiting.clone() {
                self.step(vm, wish);
            }
        }
    }
    /// Only stations and the like say which number they have on the map. The
    /// others are what stands at the place with this data block.
    fn recognize(&self, world: &mut World, record: &Record) {
        const NEAR: u32 = 2;

        let all = |name| record.all(name).filter_map(number).map(|n| n as i64);
        let places = all("target").zip(all("x")).zip(all("y"));
        let kinds = all("type").zip(all("data"));
        for (((place, x), y), (kind, data)) in places.zip(kinds) {
            let Some(mark) = (place as usize).checked_sub(MARKS) else {
                continue;
            };
            let class = datablock_class(FIRST, kind as u32).unwrap_or_default();
            let data = world.find_data(&data::name(class, data));
            let is_it = |id: &u32| {
                let base = world
                    .base(*id)
                    .filter(|base| data.is_some() && base.data == data);
                base.is_some_and(|base| {
                    let [own_x, own_y, _] = base.position;
                    let own = command::steps(world, [own_x, own_y]);
                    own[0].abs_diff(x as i32).max(own[1].abs_diff(y as i32)) <= NEAR
                })
            };
            let found = self.ids.values().copied().find(is_it);
            let marks = &mut world.server.marks;
            marks.resize(marks.len().max(mark + 1), None);
            if let Some(id) = found {
                marks[mark] = found;
                if let Some((name, base)) = self.names.get(&mark).zip(world.base_mut(id)) {
                    base.map_name = name.clone();
                }
            }
        }
    }
    /// The player steers something else now.
    fn steer(&mut self, vm: &mut Vm<World>, id: Option<u32>) {
        let world = &mut vm.host;
        let old = std::mem::replace(&mut self.moves.control, id);
        let is_camera = id.is_some_and(|id| world.is_a(id, "ObserverCamera"));
        let own = self.own;
        let client = self.client(world);
        client.control = id;
        client.camera = id.filter(|_| is_camera);
        if old != id {
            for (id, by) in [(old, 0), (id, own)] {
                if let Some(base) = id.and_then(|id| world.base_mut(id)) {
                    base.control = by;
                }
            }
        }
    }
    fn set(&mut self, vm: &mut Vm<World>, id: u32, state: &Record) {
        self.glides.remove(&id);
        let place = |name| state.place(name).unwrap_or_default();
        let number = |name| state.float(name).unwrap_or(0.);
        match state.class {
            "control.Player" => {
                let Some(base) = vm.host.base(id) else { return };
                let stance = Stance {
                    position: state.place("position").unwrap_or(base.position),
                    velocity: state.place("velocity").unwrap_or(base.velocity),
                    turned: [number("turn"), number("pitch")],
                    has_contact: state.flag("contact"),
                    air_ticks: state.int("ticks").unwrap_or(0) as u32,
                    energy: number("energy"),
                };
                space::stand(vm, id, &stance);
            }
            "control.ObserverCamera" => {
                let mode = state.int("mode").unwrap_or(0);
                let target = state.int("target").map_or(NOTHING, |n| n as u32);
                let [far, near, most] = place("orbit");
                let target = self.ids.get(&target).copied();
                let view = match mode {
                    3.. => View::Orbit {
                        target,
                        middle: place("position"),
                        far,
                        limits: [near, most],
                    },
                    _ => View::Free {
                        moves: mode == 2,
                        turns: mode != 0,
                    },
                };
                self.client(&mut vm.host).view = view;
                if let Some(base) = vm.host.base_mut(id) {
                    base.position = state.place("position").unwrap_or(base.position);
                    base.rotation = place("rotation");
                }
            }
            "control.Flier" => {
                let told = vehicles::Told {
                    speed: state.float("speed"),
                    wanted: state.float("wantedSpeed"),
                    side: state.float("roll"),
                    up: state.float("lift"),
                    rests: Some(state.flag("landed")),
                    shots: None,
                };
                if let Some(base) = vm.host.base_mut(id) {
                    (base.position, base.rotation) = (place("position"), place("rotation"));
                    base.damage = number("damage");
                }
                vehicles::tell(vm, id, &told);
            }
            "control.Turret" => {
                if let Some(base) = vm.host.base_mut(id) {
                    let barrel = base.barrel.get_or_insert_default();
                    barrel.turned = [number("yaw"), number("pitch")];
                }
            }
            _ => (),
        }
    }
    /// What the player carries.
    fn count(&mut self, world: &mut World, record: &Record) {
        if record.flag("clearItems") {
            self.counts.clear();
        }
        let numbers = |name| record.all(name).filter_map(number);
        for (item, change) in numbers("item").zip(numbers("change")) {
            if let Some(item) = world.all_data("ItemData").nth(item as usize) {
                *self.counts.entry(item).or_default() += change as i32;
            }
        }
        let body = self.client(world).owned;
        if let Some(base) = body.and_then(|id| world.base_mut(id)) {
            base.gear.counts.clone_from(&self.counts);
        }
    }
    /// What a station sells, and what the player can afford.
    fn shop(&self, world: &mut World, record: &Record) {
        let items: Vec<_> = world.all_data("ItemData").collect();
        let groups = record.all("items").filter_map(number);
        let lists = record.all("shopping").zip(record.all("buying"));
        for (group, (sells, buys)) in groups.zip(lists) {
            let client = self.client(world);
            let of_group = items.iter().skip(group as usize * 32).take(32);
            for (bit, item) in of_group.enumerate() {
                let lists = [(&mut client.shopping, sells), (&mut client.buying, buys)];
                for (list, value) in lists {
                    let bits = if let Value::Word(bits) = value {
                        *bits
                    } else {
                        0
                    };
                    if bits >> bit & 1 != 0 {
                        list.insert(*item);
                    } else {
                        list.remove(item);
                    }
                }
            }
        }
    }
}
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => Some(*n),
        _ => None,
    }
}
