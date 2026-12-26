//! Vehicles: steering, jets, what they bump into and how they take damage from
//! it. The rules come from the original's `Vehicle` and its three subclasses,
//! and every number from the scripts' datablocks.
mod forces;
mod rigid;
mod wheels;

use super::{
    contact::Liquid,
    input::Move,
    methods::{add_rows, this, truth, Row},
    sound::Place,
    space::{array, center, cube, v, Bounds},
    Sim,
};
use crate::{
    collision::{add_edges, Block, Contact, World, V},
    engine::{
        matrix::{self, Rotation, Transform, Vector},
        vm::Vm,
    },
    network::wire::Record,
};
use rigid::{Rigid, TOUCH};
use wheels::Wheel;

/// The original moves vehicles by this many seconds in a tick of 32 ms.
const STEP: f32 = 1. / 32.;
/// Contacts this close count when it bounces.
const REACH: f32 = 0.0875;
/// Closer than this, a step was too long.
const TOO_CLOSE: f32 = 0.01;
const SHORTEST_STEP: f32 = 0.0001;
/// How often a vehicle can shove players aside in a tick.
const MOST_SHOVES: usize = 8;
const MOST_SLIDES: usize = 3;
/// Shoved players move this much faster than the vehicle.
const SHOVE: f32 = 1.1;
/// Leaning further over than this destroys it at once.
const UPSIDE_DOWN: f32 = -0.25;
/// Higher than any terrain.
const SKY: f32 = 10_000.;
const SOLID: [&str; 6] = [
    "Terrain",
    "Interior",
    "StaticShape",
    "StaticTS",
    "ForceField",
    "Vehicle",
];

#[derive(Default)]
pub(super) struct Vehicle {
    frozen: bool,
    spin: V,
    /// Its place as others see it, and its exact rotation. The angle that is
    /// kept for scripts is not precise enough to go on turning from.
    exact: Option<(Transform, Rotation)>,
    /// How far the wheel is turned to the right and pushed forward.
    steering: [f32; 2],
    /// Right and forward.
    axes: [f32; 2],
    jets: bool,
    /// Just made on a pad, so it floats lower.
    fresh: bool,
    /// Ticks on its side.
    stuck: i32,
    brakes: bool,
    wheels: Option<Vec<Wheel>>,
}
/// What a pilot and the others need to know about a vehicle.
#[derive(Clone, Copy, Default)]
pub(super) struct Driven {
    pub steering: [f32; 2],
    pub axes: [f32; 2],
    pub jets: bool,
    pub brakes: bool,
    pub frozen: bool,
    pub turn: Rotation,
    pub spin: Vector,
}
/// What surrounds a vehicle in this tick.
struct Around {
    /// Downwards.
    gravity: f32,
    mass: f32,
    force: V,
    /// The share of the velocity that liquid takes away each second.
    drag: f32,
    /// The share of the weight that liquid carries.
    lift: f32,
}
/// Something that can move and that a vehicle can bump into.
struct Other {
    id: u32,
    player: bool,
    middle: V,
    triangles: Vec<[V; 3]>,
}
/// Whatever happened while it moved.
#[derive(Default)]
struct Crash {
    touched: bool,
    /// Objects it met, with the speed if that is known already.
    met: Vec<(u32, Option<f32>)>,
}

/// How one tick went.
pub(super) struct Trip {
    data: u32,
    /// The velocity that contacts took away.
    lost: V,
    crash: Crash,
    /// How much of it is under water, and in what.
    depth: f32,
    liquid: Option<Liquid>,
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Sim {
    /// Mass, spin and place of a vehicle.
    fn rigid(&self, id: u32, data: u32) -> Rigid {
        let place = self.transform(id);
        let shape = self.shapes.get(&id);
        let exact = self.vehicles.get(&id).and_then(|v| v.exact);
        let exact = exact.filter(|(seen, _)| seen.rotation == place.rotation);
        Rigid {
            position: v(place.position),
            turn: exact.map_or(place.rotation, |(_, exact)| exact),
            velocity: shape.map_or(V::default(), |s| s.body.velocity),
            spin: self.vehicles.get(&id).map_or(V::default(), |v| v.spin),
            force: V::default(),
            torque: V::default(),
            bounce: self.number(data, "bodyRestitution"),
            friction: self.number(data, "bodyFriction"),
        }
    }
    /// How a server says that a vehicle is steered.
    pub(super) fn receive_steering(&mut self, id: u32, jets: bool, message: &Record) {
        let vehicle = self.vehicles.entry(id).or_default();
        vehicle.jets = jets;
        if let Some(turn) = message.float("steeringYaw") {
            vehicle.steering = [turn, message.float("steeringPitch").unwrap_or(0.)];
        }
    }
    pub(super) fn receive_spin(&mut self, id: u32, spin: Vector) {
        self.vehicles.entry(id).or_default().spin = v(spin);
    }
    /// Go on moving and turning as before, until the next message.
    pub(super) fn coast(&mut self, id: u32) {
        let Some(data) = self.reference(id, "dataBlock") else {
            return;
        };
        let mut rigid = self.rigid(id, data);
        rigid.advance(STEP);
        let place = Transform {
            position: array(rigid.position),
            rotation: rigid.turn,
        };
        self.set_transform(id, place);
    }
    pub(super) fn set_jets(&mut self, id: u32, on: bool) {
        self.vehicles.entry(id).or_default().jets = on;
    }
    /// The exact state, from which the pilot's own program goes on.
    pub(super) fn receive_driven(&mut self, id: u32, driven: Driven) {
        let place = self.transform(id);
        let vehicle = self.vehicles.entry(id).or_default();
        vehicle.steering = driven.steering;
        vehicle.brakes = driven.brakes;
        vehicle.frozen = driven.frozen;
        vehicle.spin = v(driven.spin);
        vehicle.exact = Some((place, driven.turn));
    }
    /// How fast each wheel turns, and how far its tyre is bent along and across.
    pub(super) fn wheel_state(&self, id: u32) -> Vec<[f32; 3]> {
        let wheels = self.vehicles.get(&id).and_then(|v| v.wheels.as_ref());
        wheels.into_iter().flatten().map(Wheel::state).collect()
    }
    /// Its state for messages.
    pub(super) fn driven(&self, id: u32) -> Driven {
        let place = self.transform(id);
        let Some(vehicle) = self.vehicles.get(&id) else {
            return Driven {
                turn: place.rotation,
                ..Driven::default()
            };
        };
        let exact = vehicle.exact.filter(|(seen, _)| *seen == place);
        Driven {
            steering: vehicle.steering,
            axes: vehicle.axes,
            jets: vehicle.jets,
            brakes: vehicle.brakes,
            frozen: vehicle.frozen,
            turn: exact.map_or(place.rotation, |(_, turn)| turn),
            spin: array(vehicle.spin),
        }
    }
    /// A push away from the middle also turns a vehicle.
    pub(super) fn spin_vehicle(&mut self, id: u32, at: V, push: V) {
        let r = at - v(self.position(id));
        if self.is_a(id, "Vehicle") {
            let vehicle = self.vehicles.entry(id).or_default();
            vehicle.spin = vehicle.spin + r.cross(push);
        }
    }
    /// Itself and everything that rides on it.
    pub(super) fn crew(&self, id: u32) -> Vec<u32> {
        let mut all = vec![id];
        let mut next = 0;
        while let Some(id) = all.get(next) {
            all.extend(self.shapes.get(id).into_iter().flat_map(|s| &s.riders));
            next += 1;
        }
        all
    }
    /// Everything on the vehicle or other object that carries this one.
    pub(super) fn ship(&self, mut id: u32) -> Vec<u32> {
        while let Some((mount, _)) = self.mount(id) {
            id = mount;
        }
        self.crew(id)
    }
    /// How far a pilot has moved the controls: turn, then tilt.
    pub(super) fn steering(&self, id: u32) -> [f32; 2] {
        let vehicle = self.vehicles.get(&id);
        vehicle.map_or([0.; 2], |vehicle| vehicle.steering)
    }
    /// Sequences that show the wheels, and how far each one is.
    pub(super) fn wheel_pose(&self, id: u32) -> Vec<(String, f32)> {
        let Some(vehicle) = self.vehicles.get(&id) else {
            return Vec::new();
        };
        let most = self.data_number(id, "maxSteerinAngle").max(0.01);
        let [turn, _] = vehicle.steering;
        let wheels = vehicle.wheels.iter().flatten();
        let pose = wheels.flat_map(|wheel| {
            let steer = 0.5 - turn * turn.abs() / most * 0.5;
            [
                (format!("spring{}", wheel.number), 1. - wheel.extension),
                (format!("turn{}", wheel.number), steer),
                (format!("wheel{}", wheel.number), wheel.turned),
            ]
        });
        pose.collect()
    }
}

/// What the engine and the wheels of a vehicle are doing.
pub(super) struct Works {
    pub jets: bool,
    pub axes: [f32; 2],
    /// It has wheels.
    pub lands: bool,
    /// Where its wheels touch the ground.
    pub touching: Vec<Vector>,
}
impl Sim {
    pub(super) fn vehicle_works(&self, id: u32) -> Option<Works> {
        let vehicle = self.vehicles.get(&id).filter(|_| self.is_alive(id))?;
        let wheels = vehicle.wheels.iter().flatten();
        Some(Works {
            jets: vehicle.jets,
            axes: vehicle.axes,
            lands: vehicle
                .wheels
                .as_ref()
                .is_some_and(|wheels| !wheels.is_empty()),
            touching: wheels.filter_map(Wheel::contact).collect(),
        })
    }
}

impl Vm<Sim> {
    pub(super) fn tick_vehicle(&mut self, id: u32, input: Option<&Move>) {
        let frozen = self.host.vehicles.entry(id).or_default().frozen;
        for slot in 0..2 {
            if !frozen && self.host.get(id).is_some() && self.host.is_alive(id) {
                self.pull_trigger(id, slot, input.is_some_and(|i| i.triggers[slot]));
            }
        }
        if self.host.get(id).is_none() {
            return;
        }
        let Some(trip) = self.drive_vehicle(id, input) else {
            return;
        };
        self.crash(id, trip.data, trip.lost, trip.crash);
        if self.host.get(id).is_none() {
            return;
        }
        let (depth, liquid) = (trip.depth, trip.liquid);
        let was_wet = self.host.shape(id).liquid.is_some();
        if was_wet != liquid.is_some() {
            self.host.shape(id).heat = if was_wet { 1. } else { 0. };
        }
        self.wet(id, liquid);
        let slides = self.host.is_a(id, "WheeledVehicle");
        if slides && depth > 0.5 && self.host.get(id).is_some() {
            self.wreck(id, "Water");
        }
    }
    /// Move without any consequences. The pilot's own program does that too.
    pub(super) fn drive_vehicle(&mut self, id: u32, input: Option<&Move>) -> Option<Trip> {
        let data = self.host.reference(id, "dataBlock")?;
        if self.host.vehicles.entry(id).or_default().frozen {
            self.carry(id);
            return None;
        }
        self.steer_vehicle(id, data, input);
        let bounds = self.world_box(id);
        let [x, y, _] = center(bounds);
        let height = bounds[1][2] - bounds[0][2];
        let liquid = self.host.liquid([x, y, bounds[0][2]], height);
        let depth = liquid.as_ref().map_or(0., |l| l.medium.coverage);
        let zones = self.zones(bounds, [0.; 3]);
        let wet = if depth > 0.1 { depth } else { 0. };
        let around = Around {
            gravity: -self.host.space.gravity * zones.gravity,
            mass: self.host.mass(id).max(0.01),
            force: v(zones.force),
            drag: self.host.number(data, "drag") * 15. * wet,
            lift: wet / self.host.number(data, "density").max(0.01),
        };

        let mut rigid = self.host.rigid(id, data);
        let mut vehicle = self.host.vehicles.remove(&id).unwrap_or_default();
        let slides = self.host.is_a(id, "WheeledVehicle");
        if slides {
            self.roll(id, data, &mut vehicle, &mut rigid, &around);
        } else if self.host.is_a(id, "HoverVehicle") {
            self.hover(id, data, &vehicle, &mut rigid, &around);
        } else {
            self.soar(id, data, &vehicle, &mut rigid, &around);
        }
        let before = rigid.velocity;
        let crash = self.move_vehicle(id, &mut rigid);
        let place = Transform {
            position: array(rigid.position),
            rotation: rigid.turn,
        };
        vehicle.spin = rigid.spin;
        self.host.shape(id).body.velocity = rigid.velocity;
        self.host.set_transform(id, place);
        vehicle.exact = Some((self.host.transform(id), rigid.turn));
        self.host.vehicles.insert(id, vehicle);
        self.carry(id);
        Some(Trip {
            data,
            lost: before - rigid.velocity,
            crash,
            depth,
            liquid,
        })
    }

    /// What the pilot does. Without one, nothing is pressed.
    fn steer_vehicle(&mut self, id: u32, data: u32, input: Option<&Move>) {
        let n = |name| self.host.number(data, name);
        let most = n("maxSteerinAngle");
        let (least, drain) = (n("minJetEnergy"), n("jetEnergyDrain"));
        let damping = (n("maxAutoSpeed"), n("autoInputDamping"));
        let still = self.host.is_on(id, "disableMove");
        let flies = self.host.is_a(id, "FlyingVehicle");
        let shape = self.host.shape(id);
        let (speed, mut energy) = (shape.body.velocity.length(), shape.energy);
        let vehicle = self.host.vehicles.entry(id).or_default();
        let [right, ahead, _] = input.map_or([0.; 3], |i| i.axes);
        vehicle.axes = if still { [0.; 2] } else { [right, ahead] };
        vehicle.steering = input.map_or([0.; 2], |input| {
            let [turn, tilt] = vehicle.steering;
            [turn + input.yaw, tilt + input.pitch].map(|a| a.min(most).max(-most))
        });
        if flies && speed < damping.0 {
            vehicle.steering = vehicle.steering.map(|a| a * damping.1);
        }
        let held = input.is_some_and(|i| i.triggers[3]);
        vehicle.jets = held && (vehicle.jets || energy >= least);
        if vehicle.jets {
            energy -= drain;
            if energy < 0. {
                (energy, vehicle.jets) = (0., false);
            }
            self.host.set_energy(id, energy);
        }
    }

    /// Whatever sits on it moves along.
    pub(super) fn carry(&mut self, id: u32) {
        for rider in self.host.crew(id).into_iter().skip(1) {
            self.follow(rider);
        }
    }

    /// Move by one tick, in steps short enough not to end inside anything.
    fn move_vehicle(&mut self, id: u32, rigid: &mut Rigid) -> Crash {
        let hull = self.body(id);
        let crew = self.host.crew(id);
        let around = self.world_box(id);
        let mut others = self.others(around, rigid.velocity, &crew);
        let mask = self.types(&SOLID);
        let find = |world: &World, others: &[Other], rigid: &Rigid| {
            let (pose, mut found) = (rigid.pose(), Vec::new());
            world.contacts(&hull, pose, REACH, mask, &crew, &mut found);
            for other in others {
                let triangles = other.triangles.iter();
                let near: Vec<_> = triangles
                    .filter_map(|t| hull.touch(pose, *t, REACH, false, Some(other.id), &mut found))
                    .collect();
                add_edges(near, &mut found);
            }
            found
        };
        let closest = |found: &[Contact]| {
            let near = found.iter().filter(|c| c.distance < TOUCH);
            near.copied()
                .min_by(|a, b| a.distance.total_cmp(&b.distance))
        };
        let mut crash = Crash::default();
        let (mut step, mut done, mut shoves) = (STEP * 0.5, 0., 0);
        self.with_world(|vm, world| {
            let mut found = find(world, &others, rigid);
            while done < STEP {
                let near = closest(&found);
                let shoved = near.and_then(|c| c.object).and_then(|hit| {
                    let other = others.iter_mut().find(|o| o.id == hit && o.player)?;
                    let speed = vm.shove(id, world, other, rigid)?;
                    Some((hit, speed))
                });
                if let Some((hit, speed)) = shoved.filter(|_| shoves < MOST_SHOVES) {
                    crash.touched = true;
                    crash.met.push((hit, Some(speed)));
                    shoves += 1;
                    found = find(world, &others, rigid);
                    continue;
                }
                let mut next = *rigid;
                if near.is_some() {
                    crash.touched |= next.collide(&found);
                    let objects = found.iter().filter(|c| c.distance < TOUCH);
                    crash
                        .met
                        .extend(objects.filter_map(|c| c.object).map(|id| (id, None)));
                    next.rest(&found, step);
                    if crash.touched {
                        (next.force, next.torque) = Default::default();
                    }
                }
                next.advance(step);
                let after = find(world, &others, &next);
                let limit = near.map_or(f32::INFINITY, |c| c.distance);
                let inside =
                    closest(&after).is_some_and(|c| c.distance < TOO_CLOSE && c.distance < limit);
                if inside {
                    step *= 0.25;
                    if step < SHORTEST_STEP {
                        (rigid.velocity, rigid.spin) = Default::default();
                        crash.touched = true;
                        break;
                    }
                    continue;
                }
                let (force, torque) = (next.force, next.torque);
                *rigid = next;
                if !crash.touched {
                    (rigid.force, rigid.torque) = (force, torque);
                }
                found = after;
                done += step;
                if step < STEP * 0.5 {
                    step *= 1.2;
                }
                step = step.min(STEP - done).max(1e-6);
            }
        });
        crash
    }
    /// Boxes near enough to matter in this tick.
    fn others(&mut self, [low, high]: Bounds, velocity: V, crew: &[u32]) -> Vec<Other> {
        let far = velocity.length() * STEP + 1.;
        let kinds = self.types(&["Player"]);
        let blocks = self.host.placed_of("VehicleBlocker");
        let mut found = Vec::new();
        for id in self.host.boxed(kinds).into_iter().chain(blocks) {
            if crew.contains(&id) || self.host.is_hidden(id) {
                continue;
            }
            let bounds = self.world_box(id);
            if !(0..3).all(|i| low[i] - far < bounds[1][i] && high[i] + far > bounds[0][i]) {
                continue;
            }
            let player = self.host.is_a(id, "Player");
            // A player's box does not turn.
            let (own, place) = if player {
                (bounds, None)
            } else {
                (self.object_box(id), Some(self.host.transform(id)))
            };
            let corner = |p: Vector| {
                let p = std::array::from_fn(|i| own[0][i] + (own[1][i] - own[0][i]) * p[i]);
                v(place.map_or(p, |place| place.point(p)))
            };
            found.push(Other {
                id,
                player: player && self.host.mount(id).is_none(),
                middle: v(center(bounds)),
                triangles: cube().iter().map(|t| t.map(corner)).collect(),
            });
        }
        found
    }
    /// Push a player out of the way. They get the velocity even if there is no
    /// room. The result is how much that changes it, or nothing if they stay.
    fn shove(&mut self, id: u32, world: &World, other: &mut Other, rigid: &Rigid) -> Option<f32> {
        let mut velocity = rigid.velocity * SHOVE;
        let way = other.middle - rigid.position;
        if way.dot(rigid.velocity) <= 0. || velocity.length() < 0.01 {
            velocity = way * (1. / way.length().max(0.01));
        }
        let body = &mut self.host.shape(other.id).body;
        let before = std::mem::replace(&mut body.velocity, velocity);

        let by = self.slide(id, world, other, velocity * (SHOVE * STEP * 0.5));
        if by.length() < 0.001 {
            return None;
        }
        let place = matrix::add(self.host.position(other.id), array(by));
        self.host.set_position(other.id, place);
        other.middle = other.middle + by;
        for corner in other.triangles.iter_mut().flatten() {
            *corner = *corner + by;
        }
        Some((before - velocity).length())
    }
    /// How far a player gets along what is in the way, the ground above all.
    fn slide(&mut self, id: u32, world: &World, other: &Other, by: V) -> V {
        let [low, high] = self.world_box(other.id).map(v);
        let mask = self.types(&SOLID);
        let (mut done, mut left) = (V::default(), by);
        for _ in 0..MOST_SLIDES {
            let block = Block {
                center: (low + high) * 0.5 + done,
                half: (high - low) * 0.5,
                sides: [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
            };
            // The vehicle itself touches the player, so it must not count.
            let Some((part, normal, _)) = world.sweep_block(block, left, mask, &[id]) else {
                return done + left;
            };
            done = done + left * part;
            left = left * (1. - part);
            left = left - normal * left.dot(normal).min(0.);
        }
        done
    }

    /// Damage and callbacks after a tick. `lost` is the velocity that went.
    fn crash(&mut self, id: u32, data: u32, lost: V, crash: Crash) {
        if !crash.touched {
            if let Some(vehicle) = self.host.vehicles.get_mut(&id) {
                vehicle.stuck = 0;
            }
        }
        let speed = lost.length();
        let [soft, hard] =
            ["softImpactSpeed", "hardImpactSpeed"].map(|name| self.host.number(data, name));
        if crash.touched && speed > soft.max(1.) {
            let hard = hard > 0. && speed > hard;
            let field = if hard {
                "hardImpactSound"
            } else {
                "softImpactSound"
            };
            self.sound_of(data, field, Place::At(self.host.position(id)));
        }
        if crash.touched && speed > self.host.number(data, "minImpactSpeed") {
            let args = [
                "0".into(),
                matrix::print(&array(lost)).into(),
                f64::from(speed).to_string().into(),
            ];
            self.notify_data(id, "onImpact", &args);
        }
        let safe = self.host.number(data, "collDamageThresholdVel");
        let scale = self.host.number(data, "collDamageMultiplier");
        let mut met = crash.met;
        // The speed of a shove counts before that of a mere touch.
        met.sort_by_key(|(other, known)| (*other, known.is_none()));
        met.dedup_by_key(|(other, _)| *other);
        for (other, known) in met {
            let both = self.host.get(id).is_some() && self.host.get(other).is_some();
            if !both || !self.host.is_a(other, "ShapeBase") || !self.contact(id, other) {
                continue;
            }
            let damage = (known.unwrap_or(speed) - safe) * scale;
            if damage > 0. && self.host.get(id).is_some() && self.host.get(other).is_some() {
                let place = matrix::print(&self.host.position(id));
                let kind = self.global("DamageType::Impact");
                let args = [
                    id.to_string().into(),
                    place.into(),
                    f64::from(damage).to_string().into(),
                    kind,
                ];
                self.notify_data(other, "damageObject", &args);
            }
        }
        if !crash.touched || self.host.get(id).is_none() {
            return;
        }
        let [.., up] = self.host.transform(id).rotation;
        let most = self.host.number(data, "stuckTimerAngle").clamp(0., 180.);
        let patience = self.host.number(data, "stuckTimerTicks").max(1.) as i32;
        let vehicle = self.host.vehicles.entry(id).or_default();
        let leaning = up[2] <= most.to_radians().cos();
        vehicle.stuck = if leaning { vehicle.stuck + 1 } else { 0 };
        if up[2] < UPSIDE_DOWN || vehicle.stuck >= patience {
            self.wreck(id, "Ground");
        }
    }
    /// More damage than anything survives.
    fn wreck(&mut self, id: u32, kind: &str) {
        let place = matrix::print(&self.host.position(id));
        let kind = self.global(&format!("DamageType::{kind}"));
        let args = ["0".into(), place.into(), "1000".into(), kind];
        self.notify_data(id, "damageObject", &args);
    }
}

impl Vm<Sim> {
    /// What the local player moves with: a body, or the vehicle it sits in.
    fn moving(&self) -> Option<u32> {
        let id = self.host.own_control()?;
        Some(self.host.mount(id).map_or(id, |(mount, _)| mount))
    }
    /// How far its lowest point is above the terrain.
    fn altitude(&mut self, id: u32) -> f32 {
        let [low, _] = self.world_box(id);
        let [x, y, _] = self.host.position(id);
        let mask = self.types(&["Terrain"]);
        let ground = self.cast([x, y, SKY], [x, y, -SKY], mask, &[]);
        low[2] - ground.map_or(0., |hit| hit.point[2])
    }
}

const CALLS: &[Row] = &[
    // Whole metres, and metres a second with one digit after the point.
    ("", "getControlObjectAltitude", |vm, _| {
        let far = vm.moving().map_or(0., |id| vm.altitude(id));
        f64::from(far.max(0.).floor()).into()
    }),
    ("", "getControlObjectSpeed", |vm, _| {
        let speed = vm.moving().map_or(0., |id| {
            let shape = vm.host.shapes.get(&id);
            shape.map_or(0., |shape| shape.body.velocity.length())
        });
        format!("{:.1}", (speed * 10.).floor() / 10.).into()
    }),
    ("Vehicle", "setFrozenState", |vm, a| {
        let vehicle = vm.host.vehicles.entry(this(a)).or_default();
        vehicle.frozen = truth(&a[1]);
        ().into()
    }),
    ("FlyingVehicle", "useCreateHeight", |vm, a| {
        let vehicle = vm.host.vehicles.entry(this(a)).or_default();
        vehicle.fresh = truth(&a[1]);
        ().into()
    }),
    // Only makes the client show an explosion, which is not drawn yet.
    ("Vehicle", "blowup", |_, _| ().into()),
];
