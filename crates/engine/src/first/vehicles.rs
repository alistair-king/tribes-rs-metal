//! Vehicles: how they fly, what they run into, and who sits in them. Follows
//! the original program, see `docs/original-executable.md`. What happens to
//! those who get on or off is up to `vehicle.cs`.
use super::{
    base,
    collision::{along, dot, minus, Contact, Form},
    functions::{id_text, text_of, FAILED},
    moving::{form, put},
    player::{Move, TICK},
    ray, shots,
    space::look_of,
    world::{self, World},
};
use crate::{
    matrix::{self, Rotation, Transform, Vector},
    vm::{number::to_int, Native, Vm},
};

/// Of the speed or the turn that is wanted, what one tick adds to it.
const TURN: f32 = 0.25;
/// Turning gets harder with the speed, but not below this part.
const LEAST_TURN: f32 = 0.33;
/// Metres per second in each tick, to the side and up.
const SIDE: f32 = 0.25;
const UP: f32 = 1.25;
/// Radians that it can really turn in each tick.
const FOLLOW: f32 = 0.0125;
/// It leans to the side that it slides to, in radians.
const LEAN: f32 = std::f32::consts::PI / 32.;
/// Of its lean to the side, what it turns in each tick.
const BANKING: f32 = 1. / 15.;
/// Metres above the ground at which slow ones stay, and how far down they
/// look for something to land on.
const HOVER: f32 = 2.;
const LOOK_DOWN: f32 = 5.;
/// The fastest way down, in parts of the fastest way up, and the height below
/// which it gets slower.
const DOWN: f32 = 1.75;
const LOW: f32 = 4.;
/// Metres in each look for something in the way.
const STEP: f32 = 0.3;
/// Parts of the highest speed below which others, and itself, aren't hurt.
const RAMS: f32 = 0.25;
const CRASHES: f32 = 1. / 3.;
/// Damage without a kind.
const NO_KIND: i32 = -1;
/// Jumping off: metres per second backwards and up.
const JUMP: f32 = 40.;
/// Seconds of its own way that a shot starts ahead.
const AHEAD: f32 = 0.096;

/// The seats for whoever gets off, and for the pilot. Others follow.
const EXIT: i32 = 0;
const PILOT: i32 = 1;

#[derive(Default)]
pub(super) struct Flight {
    /// Metres per second: forward, as wanted, to the right and up.
    speed: f32,
    wanted: f32,
    side: f32,
    up: f32,
    /// It lies on something.
    rests: bool,
    /// Radians up and to the side that it turns to.
    aims: [f32; 2],
    /// The highest place it can fly to.
    ceiling: Option<f32>,
    /// The next time it can fire, and how often it has.
    next: f64,
    pub shots: usize,
    passengers: i32,
}
/// What another server says about a vehicle.
pub(super) struct Told {
    /// Of the way from the slowest to the fastest, as it is and as wanted.
    pub speed: Option<f32>,
    pub wanted: Option<f32>,
    pub side: Option<f32>,
    pub up: Option<f32>,
    pub rests: Option<bool>,
    pub shots: Option<u32>,
}
/// The other side of `tell`.
pub(super) fn say(world: &World, data: u32, flight: &Flight) -> Told {
    let [least, most] = ["minSpeed", "maxSpeed"].map(|field| world.number(data, field));
    let part = |speed: f32| Some((speed - least) / (most - least).max(f32::MIN_POSITIVE));
    Told {
        speed: part(flight.speed),
        wanted: part(flight.wanted),
        side: Some(flight.side),
        up: Some(flight.up),
        rests: Some(flight.rests),
        shots: Some(flight.shots as u32),
    }
}
pub(super) fn tell(vm: &mut Vm<World>, id: u32, told: &Told) {
    let Some(data) = vm.host.data(id) else { return };
    let [least, most] = ["minSpeed", "maxSpeed"].map(|field| vm.host.number(data, field));
    let Some(base) = vm.host.base_mut(id) else {
        return;
    };
    let flight = base.flight.get_or_insert_default();
    let speed = |part: f32| least + (most - least) * part;
    flight.speed = told.speed.map_or(flight.speed, speed);
    flight.wanted = told.wanted.map_or(flight.wanted, speed);
    flight.side = told.side.unwrap_or(flight.side);
    flight.up = told.up.unwrap_or(flight.up);
    flight.rests = told.rests.unwrap_or(flight.rests);
    flight.shots = told.shots.map_or(flight.shots, |shots| shots as usize);
}
impl Flight {
    pub fn pushes(&self) -> bool {
        self.wanted != 0.
    }
}

type Row = (&'static str, usize, usize, Native<World>);

pub(super) const TABLE: &[Row] = &[
    ("canMount", 2, 2, |vm, a| {
        let base = vehicle(vm, &a[0]).and_then(|id| vm.host.base(id));
        text_of(base.is_some_and(|base| base.control == 0))
    }),
    ("canRide", 2, 2, |vm, a| {
        let Some(id) = vehicle(vm, &a[0]) else {
            return "False".into();
        };
        let seats = (PILOT + 1..).take_while(|seat| node(vm, id, *seat).is_some());
        let seats = seats.count() as i32;
        text_of(passengers(&vm.host, id) < seats)
    }),
    ("getMountPoint", 2, 2, |vm, a| {
        let Some(id) = vehicle(vm, &a[0]) else {
            return FAILED.into();
        };
        let at = seat(vm, id, to_int(&a[1]) as i32);
        matrix::print(&at.position).into()
    }),
    ("nextPassengerPoint", 1, 1, |vm, a| {
        let id = vehicle(vm, &a[0]);
        id.map_or(-1, |id| passengers(&vm.host, id) + 2).into()
    }),
    ("incPassengers", 1, 1, |vm, a| count(vm, &a[0], 1)),
    ("decPassengers", 1, 1, |vm, a| count(vm, &a[0], -1)),
];
fn vehicle(vm: &Vm<World>, text: &str) -> Option<u32> {
    let id = vm.host.object(text);
    id.filter(|id| vm.host.is_a(*id, "Flier"))
}
fn passengers(world: &World, id: u32) -> i32 {
    let flight = world.base(id).and_then(|base| base.flight.as_ref());
    flight.map_or(0, |flight| flight.passengers)
}
fn count(vm: &mut Vm<World>, text: &str, more: i32) -> crate::vm::Value {
    let id = vehicle(vm, text);
    if let Some(base) = id.and_then(|id| vm.host.base_mut(id)) {
        let flight = base.flight.get_or_insert_default();
        flight.passengers = (flight.passengers + more).max(0);
    }
    text_of(id.is_some())
}

/// Where a seat is in the shape of a vehicle.
fn node(vm: &mut Vm<World>, id: u32, seat: i32) -> Option<Transform> {
    let data = vm.host.data(id)?;
    let look = look_of(vm, data);
    match seat {
        ..=EXIT => look.nodes.get("dummy exit").copied(),
        PILOT => look.nodes.get("dummy pilot").copied(),
        _ => {
            let name = format!("dummy passenger{}", seat - 1);
            look.nodes.get(&name).copied()
        }
    }
}
/// Where a seat is on the mission.
fn seat(vm: &mut Vm<World>, id: u32, seat: i32) -> Transform {
    let place = vm.host.place(id);
    node(vm, id, seat).map_or(place, |own| place.then(own))
}
/// Sit down in a vehicle, or leave it.
pub(super) fn mount(vm: &mut Vm<World>, player: u32, place: Option<(u32, i32)>) {
    let at = place.map(|(id, _)| vm.host.place(id).rotation);
    let Some(base) = vm.host.base_mut(player) else {
        return;
    };
    base.gear.mount = place;
    if let (Some((_, seat)), Some(at)) = (place, at) {
        let own = matrix::multiply(
            matrix::transpose(at),
            matrix::from_euler([0., 0., base.rotation[2]]),
        );
        if let Some(body) = &mut base.body {
            body.player.turned[0] = if seat > PILOT { euler(own)[2] } else { 0. };
        }
        carry(vm, player);
    }
}
/// Take a player along to where the seat is now.
fn carry(vm: &mut Vm<World>, player: u32) {
    let mount = vm.host.base(player).and_then(|base| base.gear.mount);
    let Some((id, place)) = mount else {
        return;
    };
    if vm.host.base(id).is_none() {
        vm.host.base_mut(player).unwrap().gear.mount = None;
        return;
    }
    let at = seat(vm, id, place);
    let base = vm.host.base_mut(player).unwrap();
    let turned = base.body.as_ref().map_or(0., |body| body.player.turned[0]);
    let own = matrix::from_euler([0., 0., turned]);
    base.position = at.position;
    base.rotation = euler(matrix::multiply(at.rotation, own));
    base.velocity = [0.; 3];
}
/// Put everyone who rides into their seats.
pub(super) fn carry_all(vm: &mut Vm<World>) {
    for id in vm.host.all(&["Player"]).collect::<Vec<_>>() {
        carry(vm, id);
    }
}
/// The angles around the axes, as `matrix::from_euler` takes them.
pub(super) fn euler(turned: Rotation) -> Vector {
    let [x, y, z] =
        [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|axis| matrix::apply(turned, axis));
    [
        y[2].clamp(-1., 1.).asin(),
        (-x[2]).atan2(z[2]),
        (-y[0]).atan2(y[1]),
    ]
}

/// Whether there is room for an object at a place.
pub(super) fn fits(vm: &Vm<World>, id: u32, at: Vector) -> bool {
    let world = &vm.host;
    let Some((solids, base)) = world.solids.as_ref().zip(world.base(id)) else {
        return true;
    };
    let (feet, size) = form(world, id);
    let feet = matrix::add(feet, minus(at, base.position));
    let around = base.gear.mount.map(|(vehicle, _)| vehicle);
    let mut near = solids.near(feet, [0.; 3], size);
    near.keep(|thing| thing.object != id && Some(thing.object) != around);
    near.touch(feet).is_empty()
}

/// All vehicles move on. Returns who touched whom.
pub(super) fn tick(vm: &mut Vm<World>) -> Vec<(u32, u32)> {
    let mut touched = Vec::new();
    for id in vm.host.all(&["Flier"]).collect::<Vec<_>>() {
        // The scripts can delete it at any time.
        let Some(data) = vm.host.data(id) else {
            continue;
        };
        if is_guessed(&vm.host, id) {
            continue;
        }
        fly(vm, id, data, &mut touched);
    }
    let is_mirror = vm.host.is_mirror;
    for id in vm.host.all(&["Player"]).collect::<Vec<_>>() {
        let Some(base) = vm.host.base_mut(id) else {
            continue;
        };
        let Some((vehicle, _)) = base.gear.mount else {
            continue;
        };
        let wish = base.wish;
        let is_awake = base.control != 0 && !base.gear.is_dead();
        if let Some(body) = base.body.as_mut().filter(|_| is_awake && !is_mirror) {
            body.look(wish.turn);
        }
        carry(vm, id);
        if is_awake && wish.jump {
            let up = matrix::apply(vm.host.place(id).rotation, [0., 0., 1.]);
            let args = [id_text(id), matrix::print(&up).into()];
            world::callback(vm, vehicle, "passengerJump", &args);
        }
    }
    touched
}

/// In a recording, the moves of the player already moved it.
fn is_guessed(world: &World, id: u32) -> bool {
    let control = world.base(id).map_or(0, |base| base.control);
    world.is_mirror && world.local.client() == Some(control)
}
/// One tick of a vehicle.
fn fly(vm: &mut Vm<World>, id: u32, data: u32, touched: &mut Vec<(u32, u32)>) {
    let base = vm.host.base_mut(id).unwrap();
    let mut flight = base.flight.take().unwrap_or_default();
    let is_steered = base.control != 0;
    if !is_steered {
        base.wish = Move::default();
    }
    let (wish, passengers) = (base.wish, flight.passengers);
    let pilot = Pilot {
        id,
        data,
        wish,
        is_steered,
    };
    pilot.fly(vm, &mut flight, touched);
    if let Some(base) = vm.host.base_mut(id) {
        // A script can only have changed this number.
        if let Some(changed) = base.flight.take() {
            flight.passengers = changed.passengers + passengers;
        }
        base.flight = Some(flight);
    }
}
/// Guess what a vehicle does in a tick, until the server says it.
pub(super) fn guess(vm: &mut Vm<World>, id: u32) {
    if let Some(data) = vm.host.data(id) {
        fly(vm, id, data, &mut Vec::new());
    }
}
/// What stays the same for a vehicle during a tick.
struct Pilot {
    id: u32,
    data: u32,
    wish: Move,
    is_steered: bool,
}
impl Pilot {
    fn number(&self, vm: &Vm<World>, field: &str) -> f32 {
        vm.host.number(self.data, field)
    }

    fn fly(&self, vm: &mut Vm<World>, flight: &mut Flight, touched: &mut Vec<(u32, u32)>) {
        let [most, least, rise] =
            ["maxSpeed", "minSpeed", "maxVertical"].map(|field| self.number(vm, field));
        let [side, ahead] = self.wish.way;
        let base = vm.host.base(self.id).unwrap();
        let [mut pitch, mut bank, mut yaw] = base.rotation;
        let lean = |flight: &Flight| flight.side / (rise * 0.5).max(f32::MIN_POSITIVE) * LEAN;
        bank -= lean(flight);

        let hold = (1. - flight.speed / most).max(LEAST_TURN);
        let [left, mut up] = self.wish.turn.map(|n| n * hold * TURN);
        if self.wish.fire {
            self.fire(vm, flight);
        }
        if self.wish.jump {
            let way = [0., flight.speed * 0.5 - JUMP, JUMP];
            let way = matrix::apply(vm.host.place(self.id).rotation, way);
            world::callback(vm, self.id, "jump", &[matrix::print(&way).into()]);
        }
        // A script can delete it.
        if vm.host.base(self.id).is_none() {
            return;
        }
        flight.wanted = if ahead < 0. {
            flight.rests &= least == 0.;
            least
        } else if ahead > 0. {
            most
        } else {
            0.
        };
        if self.wish.jet {
            flight.up = (flight.up + UP).min(rise);
            flight.rests = false;
        }
        if side != 0. && !flight.rests {
            let more = SIDE * side.signum();
            flight.side = (flight.side + more).clamp(-rise * 0.5, rise * 0.5);
        } else {
            flight.side -= flight.side.clamp(-SIDE, SIDE);
        }
        if !self.is_steered {
            flight.wanted = 0.;
            flight.aims = [0.; 2];
        }
        flight.wanted = flight.wanted.clamp(least, most);
        self.speed_up(vm, flight);

        let height = vm.host.base(self.id).unwrap().position[2];
        let is_high = height > self.ceiling(vm, flight);
        if is_high {
            up = up.min(0.);
        }
        if !flight.rests || flight.speed != 0. {
            pitch += up;
            bank -= left * 0.5;
        }
        let [steepest, leans] = ["maxPitch", "maxBank"].map(|field| self.number(vm, field));
        for (angle, most) in [(&mut pitch, steepest), (&mut bank, leans)] {
            *angle -= (*angle - angle.clamp(-most, most)) * 0.5;
        }
        yaw -= bank * BANKING;
        bank += lean(flight);
        if self.is_steered {
            flight.aims = [pitch, bank];
        }
        if flight.rests && flight.speed == 0. {
            flight.aims = [0.; 2];
        }
        if is_high {
            flight.aims[0] = 0.;
        }
        pitch += (flight.aims[0] - pitch).clamp(-FOLLOW, FOLLOW);
        bank += (flight.aims[1] - bank).clamp(-FOLLOW, FOLLOW);
        vm.host.base_mut(self.id).unwrap().rotation = [pitch, bank, yaw];

        let velocity = self.velocity(vm, flight, is_high);
        self.go(vm, flight, velocity, touched);
    }
    /// Forward speed goes to the wanted one.
    fn speed_up(&self, vm: &Vm<World>, flight: &mut Flight) {
        let faster = self.number(vm, "accel");
        if flight.speed > flight.wanted {
            let brakes = !self.is_steered || self.wish.way[1] < 0.;
            let less = faster * if brakes { 1.5 } else { 0.5 };
            flight.speed = (flight.speed - less).max(flight.wanted);
        } else {
            flight.speed = (flight.speed + faster).min(flight.wanted);
        }
    }
    fn ceiling(&self, vm: &Vm<World>, flight: &mut Flight) -> f32 {
        *flight.ceiling.get_or_insert_with(|| {
            let Some(solids) = &vm.host.solids else {
                return f32::MAX;
            };
            let heights = solids.ground.heights.iter().copied();
            let low = heights.clone().fold(f32::MAX, f32::min);
            let high = heights.fold(f32::MIN, f32::max);
            high - low * 0.5 + self.number(vm, "maxAlt")
        })
    }

    /// How it flies in this tick. It may land first.
    fn velocity(&self, vm: &mut Vm<World>, flight: &mut Flight, is_high: bool) -> Vector {
        let [most, rise, lift] =
            ["maxSpeed", "maxVertical", "lift"].map(|field| self.number(vm, field));
        let ground = self.land(vm, flight, most);
        flight.up -= lift;
        if !flight.rests && flight.speed != 0. {
            flight.up -= flight.up * flight.speed / most;
            flight.up = flight.up.min(rise);
        } else if flight.rests {
            flight.up = flight.up.max(0.);
        }
        let base = vm.host.base(self.id).unwrap();
        let height = base.position[2] - ground;
        let part = if height < LOW { height / LOW } else { 1. };
        flight.up = flight.up.max(-DOWN * rise * part);
        if is_high {
            flight.up = 0.;
        }
        if base.damage >= vm.host.max_damage(self.data) {
            return [0.; 3];
        }
        let own = [flight.side, flight.speed, flight.up];
        matrix::apply(vm.host.place(self.id).rotation, own)
    }
    /// Look for the ground below, and stay on it if it is too low. Returns the
    /// height of the ground.
    fn land(&self, vm: &mut Vm<World>, flight: &mut Flight, most: f32) -> f32 {
        let at = vm.host.base(self.id).unwrap().position;
        let solids = vm.host.solids.as_ref();
        let ground = solids.and_then(|solids| solids.ground([at[0], at[1]]));
        let mut ground = ground.map_or(f32::MIN, |(height, _)| height);
        let below = matrix::add(at, [0., 0., -LOOK_DOWN]);
        if let Some(hit) = ray::cast_to(&vm.host, at, below, self.id, &[]) {
            ground = ground.max(at[2] - LOOK_DOWN * hit.part);
        }
        let is_whole = vm.host.base(self.id).unwrap().damage < vm.host.max_damage(self.data);
        if is_whole && (!self.is_steered || flight.speed <= most / 3.) {
            ground += HOVER;
        }
        if at[2] <= ground && flight.speed == 0. {
            flight.rests = true;
            let base = vm.host.base_mut(self.id).unwrap();
            base.position[2] = ground;
            if !self.is_steered {
                base.rotation = [0., 0., base.rotation[2]];
            }
        } else if at[2] > ground {
            flight.rests = false;
        }
        ground
    }

    /// Move until something is in the way.
    fn go(
        &self,
        vm: &mut Vm<World>,
        flight: &mut Flight,
        velocity: Vector,
        touched: &mut Vec<(u32, u32)>,
    ) {
        let world = &mut vm.host;
        world.base_mut(self.id).unwrap().velocity = velocity;
        let way = velocity.map(|n| n * TICK);
        let players = world.all(&["Player"]);
        let players = players.filter(|id| {
            let base = world.base(*id).unwrap();
            !base.gear.is_mounted() && !base.gear.is_dead()
        });
        let players: Vec<_> = players.collect();
        let meets = |world: &World, player: &u32| {
            let [a, b] = [self.id, *player].map(|id| world.bounds(id));
            (0..3).all(|i| a[0][i] <= b[1][i] && a[1][i] >= b[0][i])
        };
        let close = players.iter().map(|player| meets(world, player));
        let close: Vec<_> = close.collect();
        let (feet, size) = form(world, self.id);
        let mut hits: Vec<(Contact, bool)> = Vec::new();
        let mut part = 1.;
        if let Some(solids) = &world.solids {
            let mut near = solids.near(matrix::add(feet, way), way, size);
            near.keep(|thing| thing.object != self.id);
            let count = (dot(way, way).sqrt() / STEP).ceil();
            for i in 1..=count as usize {
                let contacts = near.touch(along(feet, way, i as f32 / count)).into_iter();
                let stops = |contact: &Contact| {
                    contact.distance >= 0. && dot(contact.normal, velocity) < 0.
                };
                let is_building = |id| {
                    let thing = solids.things.iter().find(|thing| thing.object == id);
                    thing.is_none_or(|thing| matches!(&*thing.form, Form::Walls(_)))
                };
                let found = contacts.filter(stops);
                hits.extend(found.map(|contact| (contact, is_building(contact.object))));
                if !hits.is_empty() {
                    part = (i - 1) as f32 / count;
                    break;
                }
            }
        }
        let base = world.base(self.id).unwrap();
        let place = [along(base.position, way, part), base.rotation];
        put(vm, self.id, place);

        let mut met: Vec<u32> = Vec::new();
        for (contact, _) in hits.iter().filter(|(_, is_building)| !is_building) {
            if !met.contains(&contact.object) {
                met.push(contact.object);
            }
        }
        for (player, was_close) in players.iter().zip(close) {
            if meets(&vm.host, player) {
                touched.push((self.id, *player));
                if !was_close {
                    met.push(*player);
                }
            }
        }
        for object in met {
            self.ram(vm, flight, object, velocity);
        }
        let mut normal = [0.; 3];
        for (contact, _) in hits.iter().filter(|(_, is_building)| *is_building) {
            normal = matrix::add(normal, contact.normal);
        }
        if normal != [0.; 3] && vm.host.base(self.id).is_some() {
            self.crash(vm, flight, normal, velocity);
        }
    }
    /// Run into something that isn't ground or a building.
    fn ram(&self, vm: &mut Vm<World>, flight: &mut Flight, object: u32, velocity: Vector) {
        let most = self.number(vm, "maxSpeed");
        let Some(other) = vm.host.base(object) else {
            return;
        };
        let away = minus(velocity, other.velocity);
        if !vm.host.is_a(object, "Player") {
            (flight.speed, flight.wanted, flight.up) = (0., 0., 0.);
        }
        let speed = dot(away, away).sqrt().min(most);
        if speed < most * RAMS {
            return;
        }
        let Some(base) = vm.host.base(self.id) else {
            return;
        };
        let (place, by) = (base.position, base.control);
        let is_whole = base.damage < vm.host.max_damage(self.data);
        let value = speed / most * self.number(vm, "ramDamage");
        let kind = self.number(vm, "ramDamageType") as i32;
        let how = [velocity, [0.; 3]];
        if is_whole {
            base::hurt(vm, object, kind, value, place, how, by);
        }
        if vm.host.base(self.id).is_some() {
            base::hurt(vm, self.id, NO_KIND, value * 0.5, place, how, by);
        }
    }
    /// Run into the ground or a building: slide along, or stop.
    fn crash(&self, vm: &mut Vm<World>, flight: &mut Flight, normal: Vector, velocity: Vector) {
        let size = |v: Vector| dot(v, v).sqrt();
        let most = self.number(vm, "maxSpeed");
        let speed = size(velocity).min(most);
        if speed == 0. {
            return;
        }
        let normal = normal.map(|n| n / size(normal).max(f32::MIN_POSITIVE));
        let ahead = velocity.map(|n| n / size(velocity));
        let into = dot(ahead, normal);
        if into >= 0. {
            return;
        }
        if into > -0.25 && flight.speed > most * RAMS {
            let way = along(ahead, normal, -into * 2.);
            let base = vm.host.base_mut(self.id).unwrap();
            let [pitch, bank, _] = base.rotation;
            let [left, up] = super::sensors::angles(way);
            base.rotation = [pitch + (up - pitch) * 2. / 3., bank, left];
            flight.aims[0] = base.rotation[0];
            flight.speed *= 0.8;
            flight.wanted *= 0.8;
        } else {
            (flight.speed, flight.wanted) = (0., 0.);
        }
        if speed < most * CRASHES {
            return;
        }
        let whole = vm.host.max_damage(self.data) * self.number(vm, "groundDamageScale");
        let value = whole * speed / most * (0.125 - into.max(-1.));
        let base = vm.host.base(self.id).unwrap();
        let (place, by) = (base.position, base.control);
        base::hurt(vm, self.id, NO_KIND, value, place, [velocity, [0.; 3]], by);
    }

    fn fire(&self, vm: &mut Vm<World>, flight: &mut Flight) {
        if vm.host.is_mirror {
            return;
        }
        let shot = vm.host.find_data(vm.host.text(self.data, "projectileType"));
        let Some(shot) = shot else {
            world::callback(vm, self.id, "onFire", &[]);
            return;
        };
        let now = vm.host.server.time;
        if now < flight.next {
            return;
        }
        let look = look_of(vm, self.data);
        let muzzle = |i: usize| look.nodes.get(&format!("dummy muzzle{i}"));
        // One after the other.
        let count = (1..).take_while(|i| muzzle(*i).is_some()).count();
        let own = match count {
            0 => look.nodes.get("dummy muzzle"),
            _ => muzzle(flight.shots % count + 1),
        };
        let place = vm.host.place(self.id);
        let mut at = own.map_or(place, |own| place.then(*own));
        at.position = along(at.position, vm.host.base(self.id).unwrap().velocity, AHEAD);
        shots::fire(vm, shot, self.id, at, [1., 0.]);
        flight.next = now + f64::from(self.number(vm, "reloadDelay"));
        flight.shots += 1;
    }
}
