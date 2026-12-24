//! Players on foot. The scripts' armour values drive the shared solver.
use super::{
    input::Move,
    methods::{add_rows, this, truth, Row},
    shape::Health,
    space::{v, Bounds},
    Sim,
};
use crate::{
    collision::{Block, V},
    engine::{
        boot::TICK,
        matrix::{self, Vector},
        vm::{Objects, Vm},
    },
    movement::body::{Body, Push},
    settings::{ground::Surface, Armour, Underwater},
};
use std::{collections::HashMap, f32::consts::TAU};

/// Movement steps in one tick.
const STEPS: usize = 4;
/// How close counts as touching.
const TOUCH: f32 = 0.02;
/// Farther than anything moves in a tick.
const NEAR: f32 = 20.;
/// Triggers that also work the image in the slot of the same number.
const FIRE: std::ops::Range<usize> = 0..2;
const JUMP: usize = 2;
const JET: usize = 3;

/// What a rider cannot step into.
const DISMOUNT: [&str; 8] = [
    "Terrain",
    "Interior",
    "Water",
    "ForceField",
    "StaticShape",
    "Player",
    "Vehicle",
    "StaticTS",
];

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Sim {
    /// Forces become accelerations here, as the solver has no masses.
    fn armour(&self, id: u32, data: u32) -> Armour {
        let n = |name| self.number(data, name);
        let mass = self.mass(id).max(0.01);
        Armour {
            repair_rate: n("repairRate"),
            underwater: Underwater {
                density: n("density").max(0.01),
                drag: n("drag"),
                forward: n("maxUnderwaterForwardSpeed"),
                backward: n("maxUnderwaterBackwardSpeed"),
                side: n("maxUnderwaterSideSpeed"),
                jet: n("underwaterJetForce") / mass,
                vertical: n("underwaterVertJetFactor"),
                drain: n("underwaterJetEnergyDrain"),
            },
            camera_distance: n("cameraMaxDist"),
            mass,
            health: n("maxDamage"),
            capacity: n("maxEnergy"),
            recharge: 0.,
            drain: n("jetEnergyDrain"),
            min_jet: n("minJetEnergy"),
            forward: n("maxForwardSpeed"),
            backward: n("maxBackwardSpeed"),
            side: n("maxSideSpeed"),
            run: n("runForce") / mass,
            jump: n("jumpForce") / mass,
            jet: n("jetForce") / mass,
            tilt: n("maxJetHorizontalPercentage"),
            jet_speed: n("maxJetForwardSpeed").max(0.01),
            run_angle: n("runSurfaceAngle"),
            jump_angle: n("jumpSurfaceAngle"),
            horiz_max: n("horizMaxSpeed"),
            horiz_resist: n("horizResistSpeed"),
            horiz_factor: n("horizResistFactor"),
            up_max: n("upMaxSpeed"),
            up_resist: n("upResistSpeed"),
            up_factor: n("upResistFactor"),
            impact: n("minImpactSpeed"),
            // Scripts work out the damage themselves.
            damage_scale: 0.,
        }
    }
}

impl Vm<Sim> {
    pub(super) fn tick_player(&mut self, id: u32, input: Move) {
        self.pass_through(id);
        for i in FIRE {
            if self.host.get(id).is_some() && self.host.is_alive(id) {
                self.pull_trigger(id, i, input.triggers[i]);
            }
        }
        // A callback may have deleted the player.
        if self.host.get(id).is_none() {
            return;
        }
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        if let Some((mount, _)) = self.host.mount(id) {
            self.ride(id, mount, input);
            if input.triggers[JUMP] && self.host.is_alive(id) {
                self.notify_data(id, "doDismount", &[]);
            }
            if self.host.get(id).is_none() {
                return;
            }
            return self.tick_body(id, false, false);
        }
        let armour = self.host.armour(id, data);
        let [width, length, height] = self.host.floats(data, "boundingBox");
        let gravity = -self.host.space.gravity;
        let low = self.host.number(data, "minLookAngle");
        let high = self.host.number(data, "maxLookAngle");
        // Scripts may have moved or turned the player since the last tick.
        let place = self.host.transform(id);
        let [x, y, z] = place.position;
        let ahead = super::space::forward(place.rotation);
        let turned = self.look_around(id, data, &input);

        let shape = self.host.shape(id);
        shape.body.pos = V(x, y, z);
        shape.yaw = ahead[0].atan2(ahead[1]);
        let mut push = Push::default();
        if shape.health == Health::Enabled {
            let yaw = if turned { 0. } else { input.yaw };
            shape.yaw = (shape.yaw + yaw).rem_euclid(TAU);
            shape.pitch = (shape.pitch + input.pitch).min(high).max(low);
            if !shape.move_disabled {
                let [right, forward, _] = input.axes;
                push = Push {
                    yaw: shape.yaw,
                    forward,
                    right,
                    jump: input.triggers[JUMP],
                    jet: input.triggers[JET],
                };
            }
        }
        push.yaw = shape.yaw;
        // Jumping waits for a new press. The jets start again as soon as there
        // is energy, unlike in the old game.
        shape.body.pending_jump = push.jump && !shape.jump_held;
        shape.jump_held = push.jump;
        shape.body.exhausted = false;
        let jumps = shape.body.pending_jump;

        let yaw = shape.yaw;
        let mut body = std::mem::take(&mut shape.body);
        let mut energy = shape.energy;
        let obstacles = self.obstacles(id, height);
        let V(x, y, z) = body.velocity * (TICK as f32 * 0.001);
        let around = self.world_box(id);
        let zones = self.zones(around, [x, y, z]);
        let [x, y, z] = zones.force;
        let carried = V(x, y, z) * (TICK as f32 * 0.001 / STEPS as f32 / armour.mass);
        // The velocity before zones slow it down.
        let mut free = body.velocity;
        let passable = self.host.permeable(id);
        let (mut touched, mut impacts) = (Vec::new(), Vec::new());
        self.with_world(|vm, world| {
            world.role_size = Some(V(width, length, height));
            world.passable = passable;
            for _ in 0..STEPS {
                let V(x, y, z) = body.pos;
                let liquid = vm.host.liquid([x, y, z], height);
                let medium = liquid.map(|l| l.medium).unwrap_or_default();
                // The shape's own tick recharges, even during jetting.
                body.velocity = free;
                let gravity = gravity * zones.gravity;
                body.accelerate(armour, gravity, medium, push, 0., &mut energy);
                body.velocity = (body.velocity + carried) * zones.speed;
                body.travel(&armour, world, |now, _, before| {
                    let near = world.touched(now.pos, TOUCH);
                    let stopped = now.velocity - before;
                    if stopped.length() > armour.impact {
                        impacts.push((near.first().copied(), stopped));
                    }
                    touched.extend(near);
                });
                for (other, bounds) in &obstacles {
                    let before = body.velocity;
                    if push_out(&mut body, [width, length, height], *bounds) {
                        let stopped = body.velocity - before;
                        if stopped.length() > armour.impact {
                            impacts.push((Some(*other), stopped));
                        }
                        touched.push(*other);
                    }
                }
                free = if zones.speed > 0. {
                    body.velocity * (1. / zones.speed)
                } else {
                    V::default()
                };
            }
            world.passable.clear();
        });
        let V(x, y, z) = body.pos;
        let shape = self.host.shape(id);
        let jumped = jumps && !body.pending_jump && body.velocity.2 > shape.body.velocity.2;
        shape.animation.airborne = if touched.is_empty() {
            shape.animation.airborne + 1
        } else {
            0
        };
        (shape.body, shape.energy) = (body, energy);
        self.host.set_transform(
            id,
            matrix::Transform {
                position: [x, y, z],
                rotation: matrix::rotation([0., 0., 1.], yaw),
            },
        );
        self.warm(id, data, push.jet && energy > armour.min_jet);
        self.tick_body(id, push.jet && energy > armour.min_jet, jumped);
        self.report_contacts(id, touched, impacts);
        for check in [Self::check_liquid, Self::check_area] {
            if self.host.get(id).is_some() {
                check(self, id);
            }
        }
    }
    /// Jets make a player easier to lock on to.
    fn warm(&mut self, id: u32, data: u32, jets: bool) {
        let change = if jets {
            self.host.number(data, "heatIncreasePerSec")
        } else {
            -self.host.number(data, "heatDecayPerSec")
        };
        let shape = self.host.shape(id);
        shape.heat = (shape.heat + change / 32.).clamp(0., 1.);
    }
    /// Hand a player's move on to what it steers. The player keeps the jump
    /// that leaves the seat, and any look around.
    pub(super) fn pass_on(&mut self, id: u32, moves: &mut HashMap<u32, Move>) {
        let (Some(steered), Some(&input)) = (self.host.steered(id), moves.get(&id)) else {
            return;
        };
        let mut own = Move {
            free_look: input.free_look,
            ..Move::default()
        };
        let mut other = Move {
            free_look: false,
            ..input
        };
        if self.host.mount(id).is_some() {
            own.triggers[JUMP] = std::mem::take(&mut other.triggers[JUMP]);
        }
        if input.free_look {
            (own.pitch, own.yaw) = (input.pitch, input.yaw);
            (other.pitch, other.yaw) = (0., 0.);
        }
        if !self.host.is_alive(id) {
            other = Move::default();
        }
        moves.insert(id, own);
        moves.insert(steered, other);
    }
    /// A rider only looks around.
    fn ride(&mut self, id: u32, mount: u32, input: Move) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let low = self.host.number(data, "minLookAngle");
        let high = self.host.number(data, "maxLookAngle");
        let velocity = self.host.shape(mount).body.velocity;
        let steers = self.host.steered(id).is_some();
        let turned = self.look_around(id, data, &input);
        let shape = self.host.shape(id);
        shape.body.velocity = velocity;
        if shape.health == Health::Enabled {
            shape.pitch = (shape.pitch + input.pitch).min(high).max(low);
            if !turned {
                shape.yaw = (shape.yaw + input.yaw).rem_euclid(TAU);
                if steers {
                    shape.pitch *= 0.5;
                }
            }
        }
        self.follow(id);
    }
    /// Turn the head instead of the body. Pilots can do that, and anybody who
    /// is seen from outside.
    fn look_around(&mut self, id: u32, data: u32, input: &Move) -> bool {
        let pilot = self.host.mount(id).is_some_and(|(_, node)| node == 0);
        let first = self.global("firstPerson");
        let outside = self.host.controller(id).is_some() && !first.is_empty() && !truth(&first);
        let most = self.host.number(data, "maxFreelookAngle");
        let shape = self.host.shape(id);
        let looks = input.free_look && (pilot || outside);
        shape.head = if looks {
            (shape.head + input.yaw).min(most).max(-most)
        } else {
            shape.head * 0.5
        };
        looks
    }
    /// Boxes a player can bump into, close enough to matter in this tick.
    fn obstacles(&mut self, id: u32, height: f32) -> Vec<(u32, Bounds)> {
        let kinds = self.types(&["Player"]);
        let at = self.host.position(id);
        let mut found = Vec::new();
        for other in self.host.boxed(kinds) {
            if other != id {
                let bounds = self.world_box(other);
                let near =
                    |i: usize| at[i] + NEAR > bounds[0][i] && at[i] - NEAR < bounds[1][i] + height;
                if (0..3).all(near) {
                    found.push((other, bounds));
                }
            }
        }
        found
    }
    fn report_contacts(&mut self, id: u32, mut touched: Vec<u32>, impacts: Vec<(Option<u32>, V)>) {
        for (other, stopped) in impacts {
            let other = other.or(self.host.terrain()).unwrap_or(0);
            let V(x, y, z) = stopped;
            let vector = format!("{x:.6} {y:.6} {z:.6}");
            let speed = format!("{:.6}", stopped.length());
            if self.host.get(id).is_some() {
                let args = [other.to_string().into(), vector.into(), speed.into()];
                self.notify_data(id, "onImpact", &args);
            }
        }
        touched.sort_unstable();
        touched.dedup();
        for other in touched {
            let both = self.host.get(id).is_some() && self.host.get(other).is_some();
            if both && self.host.is_a(other, "ShapeBase") {
                self.contact(id, other);
            }
        }
    }
    /// Whether a rider can get from one place to another and has room there.
    fn can_dismount(&mut self, id: u32, from: Vector, to: Vector) -> bool {
        let mask = self.types(&DISMOUNT);
        let ship = self.host.ship(id);
        if self.cast(from, to, mask, &ship).is_some() {
            return false;
        }
        let [low, high] = self.object_box(id).map(|corner| matrix::add(corner, to));
        let others = self.host.boxed(mask).into_iter();
        let others: Vec<_> = others.filter(|other| !ship.contains(other)).collect();
        for other in others {
            let [a, b] = self.world_box(other);
            if (0..3).all(|i| a[i] < high[i] && b[i] > low[i]) {
                return false;
            }
        }
        let block = Block {
            center: (v(low) + v(high)) * 0.5,
            half: (v(high) - v(low)) * 0.5,
            sides: [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
        };
        self.with_world(|_, world| !world.touches_block(block, mask, &ship))
    }
    fn check_liquid(&mut self, id: u32) {
        let [_, _, height] = self.object_box(id)[1];
        let liquid = self.host.liquid(self.host.position(id), height);
        self.wet(id, liquid);
    }
}

/// Move a body out of a box by the shortest way and stop it there.
fn push_out(body: &mut Body, [width, length, height]: Vector, bounds: Bounds) -> bool {
    let V(x, y, z) = body.pos;
    let low = [x - width * 0.5, y - length * 0.5, z];
    let high = [x + width * 0.5, y + length * 0.5, z + height];
    let ways = (0..3).flat_map(|i| {
        let mut up = [0.; 3];
        up[i] = 1.;
        let [x, y, z] = up;
        let up = V(x, y, z);
        [
            (bounds[1][i] - low[i], up),
            (high[i] - bounds[0][i], up * -1.),
        ]
    });
    let (depth, normal) = ways.min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    let into = -body.velocity.dot(normal);
    // Two players at the same spot, for example at a spawn point, can leave.
    if depth <= 0. || into <= 0. {
        return false;
    }
    body.pos = body.pos + normal * depth;
    body.velocity = body.velocity + normal * into;
    if normal.2 > 0. {
        body.support = Some((normal, Surface::Soft));
    }
    true
}

/// The part of a player's box that a point belongs to.
fn part_hit(vm: &Vm<Sim>, id: u32, point: Vector) -> String {
    let Some(data) = vm.host.reference(id, "dataBlock") else {
        return String::new();
    };
    let n = |name: &str| vm.host.number(data, name);
    let [width, length, height] = vm.host.floats(data, "boundingBox");
    let [x, y, z] = vm.host.transform(id).inverse().point(point);
    if z > height * n("boxTorsoPercentage") && z > height * n("boxHeadPercentage") {
        // The original measures the depth with the width and the other way
        // round.
        let side = |at: f32, low: &str, high: &str, size: f32| {
            let edge = |name: &str| (n(name) - 0.5) * size;
            if at < edge(low) {
                0
            } else if at <= edge(high) {
                1
            } else {
                2
            }
        };
        let row = side(y, "boxHeadBackPercentage", "boxHeadFrontPercentage", width);
        let column = side(x, "boxHeadLeftPercentage", "boxHeadRightPercentage", length);
        let (row, column) = (
            ["back", "middle", "front"][row],
            ["left", "middle", "right"][column],
        );
        return format!("head {column}_{row}");
    }
    let part = if z > height * n("boxTorsoPercentage") {
        "torso"
    } else {
        "legs"
    };
    let row = if y >= 0. { "front" } else { "back" };
    let column = if x > 0. { "right" } else { "left" };
    format!("{part} {row}_{column}")
}

const CALLS: &[Row] = &[
    ("Player", "getDamageLocation", |vm, a| {
        part_hit(vm, this(a), matrix::numbers(&a[1])).into()
    }),
    ("Player", "getState", |vm, a| {
        let alive = vm.host.shape(this(a)).health == Health::Enabled;
        if alive { "Move" } else { "Dead" }.into()
    }),
    ("Player", "setControlObject", |vm, a| {
        let id = this(a);
        let found = vm.host.find(&a[1]);
        let found = found.filter(|other| vm.host.is_a(*other, "ShapeBase"));
        // Steering itself means steering nothing else.
        vm.host.shape(id).control = found.filter(|other| *other != id);
        found.is_some().into()
    }),
    ("Player", "getControlObject", |vm, a| {
        vm.host.steered(this(a)).unwrap_or(0).into()
    }),
    ("Player", "clearControlObject", |vm, a| {
        vm.host.shape(this(a)).control = None;
        ().into()
    }),
    // Only tells the client which view to use.
    ("Player", "setPilot", |_, _| ().into()),
    ("Player", "checkDismountPoint", |vm, a| {
        vm.can_dismount(this(a), matrix::numbers(&a[1]), matrix::numbers(&a[2]))
            .into()
    }),
    ("Player", "disableMove", |vm, a| {
        vm.host.shape(this(a)).move_disabled = truth(&a[1]);
        ().into()
    }),
];
