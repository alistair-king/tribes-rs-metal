//! Lifts and doors: how they follow their path, and what they do to those who
//! stand on it. Follows the original program, see
//! `docs/original-executable.md`.
use super::{
    collision::{along, dot, minus, Contact, Form, Size},
    functions::{id_text, number, text_of, truth},
    player::TICK,
    sounds::Motion,
    world::{self, State, World},
};
use crate::{
    matrix::{self, Vector},
    vm::{Native, Value, Vm},
};
use std::rc::Rc;

/// The waypoint for those who are to go on until the end.
const NONE: usize = 15;
/// How far things are pushed at once, in metres.
const STEP: f32 = 0.3;
/// What is this close above a lift stands on it.
const NEAR: f32 = 0.1;
/// What a lift takes along.
const LOOSE: [&str; 4] = ["Player", "Item", "Mine", "Flier"];

/// The way of a lift or a door.
pub(super) struct Route {
    /// Position and angles of each waypoint.
    points: Vec<[Vector; 2]>,
    /// In metres a second.
    speed: f32,
    going: Going,
    /// The last waypoint, and the seconds since then.
    last: usize,
    time: f32,
    /// Where it stops.
    target: usize,
    is_blocked: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Going {
    Forward,
    Backward,
    Stop,
}
/// What another server says about a lift or a door.
pub(super) struct Told {
    pub last: Option<usize>,
    pub time: f32,
    /// Whether it is blocked, the target, and 1 for forward or 2 for backward.
    pub going: Option<(bool, usize, u32)>,
}
impl Route {
    pub(super) fn new(points: Vec<[Vector; 2]>, speed: f32) -> Self {
        Self {
            points,
            speed,
            going: Going::Stop,
            last: 0,
            time: 0.,
            target: NONE,
            is_blocked: false,
        }
    }
    pub(super) fn tell(&mut self, told: &Told) {
        if let Some(last) = told.last {
            (self.last, self.time) = (last.min(self.end()), told.time);
        }
        if let Some((is_blocked, target, going)) = told.going {
            (self.is_blocked, self.target) = (is_blocked, target);
            self.going = match going {
                1 => Going::Forward,
                2 => Going::Backward,
                _ => Going::Stop,
            };
        }
    }
    /// The other side of `tell`.
    pub(super) fn say(&self) -> Told {
        let going = match self.going {
            Going::Forward => 1,
            Going::Backward => 2,
            Going::Stop => 3,
        };
        Told {
            last: Some(self.last),
            time: self.time,
            going: Some((self.is_blocked, self.target, going)),
        }
    }
    pub(super) fn points(&self) -> &[[Vector; 2]] {
        &self.points
    }
    pub(super) fn motion(&self) -> Motion {
        match self.going {
            Going::Stop => Motion::Rests,
            _ if self.is_blocked => Motion::Blocked,
            _ => Motion::Runs,
        }
    }
    /// How position and angles change until the next waypoint.
    fn change(&self) -> [Vector; 2] {
        let next = self.points.get(self.last + 1).unwrap_or(&self.points[0]);
        std::array::from_fn(|i| minus(next[i], self.points[self.last][i]))
    }
    /// Seconds until the next waypoint.
    fn length(&self) -> f32 {
        let [way, _] = self.change();
        let length = dot(way, way).sqrt() / self.speed;
        if length == 0. {
            1.
        } else {
            length
        }
    }
    fn end(&self) -> usize {
        self.points.len() - 1
    }
    fn go(&mut self, going: Going) {
        if self.last >= self.end() {
            self.last = self.end();
            self.time = 0.;
        }
        let is_over = match going {
            Going::Forward => self.last == self.end(),
            Going::Backward => self.last == 0 && self.time == 0.,
            Going::Stop => true,
        };
        self.going = if is_over { Going::Stop } else { going };
    }
}

/// What a data block says about it, which is yes if it says nothing.
fn may(world: &World, id: u32, field: &str) -> bool {
    let text = world.data(id).map_or("", |data| world.text(data, field));
    text.is_empty() || truth(text)
}
fn route<'a>(vm: &'a mut Vm<World>, text: &str) -> Option<&'a mut Route> {
    let id = vm.host.object(text)?;
    vm.host.base_mut(id)?.route.as_deref_mut()
}
/// Things only start and stop for scripts while they work.
fn order(vm: &mut Vm<World>, text: &str, going: Going) -> Value {
    let id = vm.host.object(text);
    let base = id.and_then(|id| vm.host.base_mut(id));
    let works = |base: &&mut world::Base| base.is_active && base.state == State::Enabled;
    let route = base.filter(works).and_then(|base| base.route.as_mut());
    if let Some(route) = route {
        route.target = NONE;
        route.go(going);
    }
    text_of(id.is_some_and(|id| vm.host.is_a(id, "Moveable")))
}
/// It loses its power to move.
pub(super) fn stop(world: &mut World, id: u32) {
    let route = world.base_mut(id).and_then(|base| base.route.as_mut());
    if let Some(route) = route {
        route.go(Going::Stop);
    }
}

pub(super) const TABLE: &[(&str, usize, usize, Native<World>)] = &[
    ("moveToWaypoint", 2, 2, |vm, a| {
        let to = number(&a[1]) as i32;
        let route = route(vm, &a[0]);
        let Some(route) = route.filter(|route| (0..=route.end() as i32).contains(&to)) else {
            return "False".into();
        };
        route.target = to as usize;
        route.go(if route.target > route.last {
            Going::Forward
        } else if route.target < route.last || route.time > 0. {
            Going::Backward
        } else {
            Going::Stop
        });
        "True".into()
    }),
    ("setWaypoint", 2, 2, |vm, a| {
        let to = number(&a[1]) as usize;
        let route = route(vm, &a[0]);
        let is_there = route.is_some();
        if let Some(route) = route {
            route.last = if to > route.end() { 0 } else { to };
            route.time = 0.;
        }
        text_of(is_there)
    }),
    ("getPosition", 1, 1, |vm, a| {
        let place = |route: &mut Route| route.last as f32 + route.time / route.length();
        route(vm, &a[0]).map_or(0., place).into()
    }),
    ("getWaypointCount", 1, 1, |vm, a| {
        route(vm, &a[0])
            .map_or(0, |route| route.points.len())
            .into()
    }),
    ("getState", 1, 1, |vm, a| {
        match route(vm, &a[0]).map(|route| route.going) {
            None => "Undefined",
            Some(Going::Forward) => "MoveForward",
            Some(Going::Backward) => "MoveBackward",
            Some(Going::Stop) => "Stop",
        }
        .into()
    }),
    ("moveForward", 1, 1, |vm, a| {
        order(vm, &a[0], Going::Forward)
    }),
    ("moveBackward", 1, 1, |vm, a| {
        order(vm, &a[0], Going::Backward)
    }),
    ("stop", 1, 1, |vm, a| order(vm, &a[0], Going::Stop)),
];

pub(super) fn tick(vm: &mut Vm<World>) {
    for id in vm.host.all(&["Moveable"]).collect::<Vec<_>>() {
        let Some(base) = vm.host.base(id) else {
            continue;
        };
        if base.route.is_none() {
            let Some(points) = path(&vm.host, id) else {
                continue;
            };
            let data = vm.host.data(id);
            let speed = data.map_or(1., |data| vm.host.number_or(data, "speed", 1.));
            vm.host.base_mut(id).unwrap().route = Some(Route::new(points, speed).into());
            world::callback(vm, id, "onNewPath", &[]);
            // The scripts may have chosen another waypoint.
            settle(vm, id, true);
        }
        advance(vm, id);
    }
}
/// The first path in the group of a lift or a door.
fn path(world: &World, id: u32) -> Option<Vec<[Vector; 2]>> {
    let around = world.members(world.group(id));
    let path = around.iter().find(|id| world.is_a(**id, "SimPath"))?;
    let points = world.members(Some(*path)).iter().filter_map(|id| {
        let base = world.base(*id)?;
        Some([base.position, base.rotation])
    });
    let points: Vec<_> = points.collect();
    (!points.is_empty()).then_some(points)
}
fn advance(vm: &mut Vm<World>, id: u32) {
    let mut left = TICK;
    while left > 0. {
        let route = vm.host.base_mut(id).and_then(|base| base.route.as_mut());
        let Some(route) = route else {
            return;
        };
        let before = (route.last, route.time);
        let going = route.going;
        match going {
            Going::Stop => {
                route.is_blocked = false;
                if let Some(base) = vm.host.base_mut(id) {
                    base.velocity = [0.; 3];
                }
                return;
            }
            Going::Forward => {
                let length = route.length();
                route.time += left;
                left = (route.time - length).max(0.);
                if route.time > length {
                    route.time = 0.;
                    route.last += 1;
                }
            }
            Going::Backward => {
                route.time -= left;
                left = (-route.time).max(0.);
                if route.time <= 0. {
                    route.time = 0.;
                    if route.last > 0 {
                        route.last -= 1;
                        route.time = route.length();
                    }
                }
            }
        }
        // Where it has arrived, if it is just there.
        let arrived = match going {
            Going::Forward => (route.time == 0.).then_some(route.last),
            _ if route.time == 0. => Some(route.last),
            _ => (route.time == route.length()).then_some(route.last + 1),
        };
        let is_end = match going {
            Going::Forward => route.last == route.end(),
            _ => route.time == 0.,
        };
        if !settle(vm, id, false) {
            let route = vm.host.base_mut(id).unwrap().route.as_mut().unwrap();
            (route.last, route.time) = before;
            return;
        }
        let Some(arrived) = arrived else {
            continue;
        };
        let halt = |vm: &mut Vm<World>, goes: &dyn Fn(&Route) -> bool| {
            let route = vm.host.base_mut(id).and_then(|base| base.route.as_mut());
            if let Some(route) = route.filter(|route| goes(route)) {
                route.go(Going::Stop);
            }
        };
        // At an end it stops after the calls, and only if they didn't turn it
        // around. In between it stops before the call.
        if !is_end {
            halt(vm, &|route| route.target == arrived);
        }
        world::callback(vm, id, "onWaypoint", &[id_text(arrived as u32)]);
        if is_end {
            let name = if arrived == 0 { "onFirst" } else { "onLast" };
            world::callback(vm, id, name, &[]);
            halt(vm, &|route| route.going == going);
        }
    }
}
/// Put it where its route says, with everything that stands on it. Tells
/// whether there is room.
pub(super) fn settle(vm: &mut Vm<World>, id: u32, by_force: bool) -> bool {
    let is_pushing = may(&vm.host, id, "displace");
    let [ahead, back] = ["blockForward", "blockBackward"].map(|field| may(&vm.host, id, field));
    let Some(base) = vm.host.base_mut(id) else {
        return true;
    };
    let old = [base.position, base.rotation];
    let Some(route) = &mut base.route else {
        return true;
    };
    let part = route.time / route.length();
    let change = route.change();
    let new: [Vector; 2] =
        std::array::from_fn(|i| along(route.points[route.last][i], change[i], part));
    let (sign, can_block) = match route.going {
        Going::Forward => (1., ahead),
        Going::Backward => (-1., back),
        Going::Stop => (0., true),
    };
    let size = dot(change[0], change[0]).sqrt().max(f32::MIN_POSITIVE);
    base.velocity = change[0].map(|n| n * sign * route.speed / size);
    if new == old {
        return true;
    }
    let way = minus(new[0], old[0]);
    let loose: Vec<_> = vm
        .host
        .all(&LOOSE)
        .filter(|id| is_loose(&vm.host, *id))
        .collect();
    let is_on = |world: &World, thing, down| touches(world, thing, id, down);
    let carried: Vec<_> = loose
        .iter()
        .map(|thing| is_pushing && is_on(&vm.host, *thing, NEAR))
        .collect();
    put(vm, id, new);
    let mut moved = Vec::new();
    let mut blocker = None;
    for (thing, carried) in loose.into_iter().zip(carried) {
        let is_met = is_on(&vm.host, thing, 0.);
        if !carried && !is_met {
            continue;
        }
        let place = vm.host.base(thing).unwrap().position;
        if is_pushing && push(vm, thing, way) {
            moved.push((thing, place));
            continue;
        }
        // It can stay if there is room for it.
        if is_met && !vm.host.is_a(thing, "Item") {
            blocker = Some(thing);
            break;
        }
    }
    let is_blocked = blocker.is_some() && !by_force && can_block;
    if blocker.is_some() {
        for (thing, place) in moved {
            vm.host.base_mut(thing).unwrap().position = place;
        }
    }
    if is_blocked {
        put(vm, id, old);
    }
    if let Some(route) = vm.host.base_mut(id).and_then(|base| base.route.as_mut()) {
        route.is_blocked = is_blocked;
    }
    if let Some(thing) = blocker.filter(|_| is_pushing) {
        world::callback(vm, id, "onBlocker", &[id_text(thing)]);
    }
    !is_blocked
}
fn is_loose(world: &World, id: u32) -> bool {
    !world.base(id).is_some_and(|base| base.gear.is_mounted()) && !world.flag(id, "hidden")
}
pub(super) fn put(vm: &mut Vm<World>, id: u32, [position, rotation]: [Vector; 2]) {
    let base = vm.host.base_mut(id).unwrap();
    base.position = position;
    base.rotation = rotation;
    let place = vm.host.place(id);
    if let Some(solids) = vm.host.solids.as_mut().and_then(Rc::get_mut) {
        solids.put(id, place);
    }
}
/// The feet and the size of what a lift can take along.
pub(super) fn form(world: &World, id: u32) -> (Vector, Size) {
    let [low, high] = world.bounds(id);
    let half = |axis: usize| (high[axis] - low[axis]) * 0.5;
    let feet = [low[0] + half(0), low[1] + half(1), low[2]];
    (feet, Size([half(0), half(1), high[2] - low[2]]))
}
/// Whether something meets a lift, or would do so a little lower.
fn touches(world: &World, thing: u32, lift: u32, down: f32) -> bool {
    let Some(solids) = &world.solids else {
        return false;
    };
    let (feet, size) = form(world, thing);
    let feet = matrix::add(feet, [0., 0., -down]);
    let mut near = solids.near(feet, [0.; 3], size);
    near.keep(|thing| thing.object == lift);
    near.touch(feet)
        .iter()
        .any(|contact| contact.object == lift)
}
/// Push something as far as this, unless the ground or a building stops it.
fn push(vm: &mut Vm<World>, thing: u32, way: Vector) -> bool {
    let Some(solids) = &vm.host.solids else {
        return true;
    };
    let (feet, size) = form(&vm.host, thing);
    let mut near = solids.near(matrix::add(feet, way), way, size);
    near.keep(|thing| matches!(&*thing.form, Form::Walls(_)));
    let count = (dot(way, way).sqrt() / STEP).ceil().max(1.);
    let is_free = (1..=count as usize).all(|i| {
        let contacts = near.touch(along(feet, way, i as f32 / count));
        let stops = |contact: &Contact| contact.distance >= 0. && dot(contact.normal, way) < 0.;
        !contacts.iter().any(stops)
    });
    if is_free {
        let base = vm.host.base_mut(thing).unwrap();
        base.position = matrix::add(base.position, way);
        base.is_resting = false;
    }
    is_free
}
