//! Players on foot. The scripts' armour values drive the shared solver.
use super::{
    input::Move,
    methods::{add_rows, this, truth, Row},
    shape::Health,
    space::v,
    Sim,
};
use crate::{
    collision::{
        prism::{box_faces, Face},
        Block, V,
    },
    engine::{
        matrix::{self, Vector},
        vm::{Objects, Vm},
    },
    movement::{Armour, Around, Obstacles, Push, STEP},
};
use std::{collections::HashMap, f32::consts::TAU};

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
    fn armour(&self, id: u32, data: u32) -> Armour {
        let n = |name| self.number(data, name);
        let ticks = |name| n(name).max(0.) as u32;
        let slope = |name| n(name).to_radians().cos();
        let [width, length, height] = self.floats(data, "boundingBox");
        Armour {
            size: V(width, length, height),
            mass: self.mass(id).max(0.01),
            drag: n("drag"),
            density: n("density").max(0.01),
            step: n("maxStepHeight"),
            free_ski: self.is_on(data, "noFrictionOnSki"),
            run_force: n("runForce"),
            run_drain: n("runEnergyDrain"),
            min_run: n("minRunEnergy"),
            run_cos: slope("runSurfaceAngle"),
            speeds: [
                n("maxForwardSpeed"),
                n("maxBackwardSpeed"),
                n("maxSideSpeed"),
            ],
            wet_speeds: [
                n("maxUnderwaterForwardSpeed"),
                n("maxUnderwaterBackwardSpeed"),
                n("maxUnderwaterSideSpeed"),
            ],
            jump_force: n("jumpForce"),
            jump_drain: n("jumpEnergyDrain"),
            min_jump: n("minJumpEnergy"),
            jump_cos: slope("jumpSurfaceAngle"),
            jump_delay: ticks("jumpDelay"),
            jump_speeds: [n("minJumpSpeed"), n("maxJumpSpeed")],
            jet_force: n("jetForce"),
            wet_jet_force: n("underwaterJetForce").max(0.01),
            wet_lift: n("underwaterVertJetFactor"),
            jet_drain: n("jetEnergyDrain"),
            wet_jet_drain: n("underwaterJetEnergyDrain"),
            min_jet: n("minJetEnergy"),
            jet_speed: n("maxJetForwardSpeed").max(0.01),
            jet_share: n("maxJetHorizontalPercentage"),
            horiz: [
                n("horizResistSpeed"),
                n("horizResistFactor"),
                n("horizMaxSpeed"),
            ],
            up: [n("upResistSpeed"), n("upResistFactor"), n("upMaxSpeed")],
            impact: n("minImpactSpeed"),
            recover_delay: ticks("recoverDelay"),
            recover_scale: n("recoverRunForceScale"),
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
        if self.host.get(id).is_some() {
            self.move_player(id, input);
        }
    }
    /// The same step once more, after a server corrected an earlier one. What
    /// others see and hear of it has already happened.
    pub(super) fn walk_again(&mut self, id: u32, input: Move) {
        let animation = std::mem::take(&mut self.host.shape(id).animation);
        self.host.refill(id);
        self.move_player(id, input);
        self.host.shape(id).animation = animation;
    }
    fn move_player(&mut self, id: u32, input: Move) {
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
        let height = armour.size.2;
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
        let mut push = Push {
            held: shape.move_disabled,
            dead: shape.health != Health::Enabled,
            ..Push::default()
        };
        if !push.dead {
            let yaw = if turned { 0. } else { input.yaw };
            shape.yaw = (shape.yaw + yaw).rem_euclid(TAU);
            shape.pitch = (shape.pitch + input.pitch).min(high).max(low);
            [push.right, push.forward, _] = input.axes;
            (push.jump, push.jet) = (input.triggers[JUMP], input.triggers[JET]);
        }
        push.yaw = shape.yaw;
        shape.jump_held = push.jump;

        let yaw = shape.yaw;
        let mut body = std::mem::take(&mut shape.body);
        let mut energy = shape.energy;
        let others = self.players_near(id, height);
        let V(x, y, z) = body.velocity * STEP;
        let around = self.world_box(id);
        let zones = self.zones(around, [x, y, z]);
        let liquid = self.host.liquid(place.position, height);
        let around = Around {
            gravity: self.host.space.gravity * zones.gravity,
            force: v(zones.force),
            slow: zones.speed,
            medium: liquid.map(|l| l.medium).unwrap_or_default(),
        };
        let passable = self.host.permeable(id);
        let fixed = self.types(&["Static"]);
        let met = self.with_world(|_, world| {
            world.passable = passable;
            let obstacles = Obstacles {
                world,
                others: &others,
                fixed,
            };
            let met = body.tick(&armour, push, around, &obstacles, &mut energy);
            world.passable.clear();
            met
        });
        let V(x, y, z) = body.pos;
        let (jets, jumped) = (body.jetting, body.jumped);
        let shape = self.host.shape(id);
        shape.animation.airborne = if body.support.is_none() {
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
        self.warm(id, data, jets);
        self.tick_body(id, jets, jumped);
        self.report_contacts(id, met.touched, met.impacts);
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
    /// Players to bump into, close enough to matter in this tick.
    fn players_near(&mut self, id: u32, height: f32) -> Vec<Face> {
        let kinds = self.types(&["Player"]);
        let at = self.host.position(id);
        let mut found = Vec::new();
        for other in self.host.boxed(kinds) {
            if other != id {
                let [low, high] = self.world_box(other);
                let near = |i: usize| at[i] + NEAR > low[i] && at[i] - NEAR < high[i] + height;
                if (0..3).all(near) {
                    found.extend(box_faces(v(low), v(high), other, kinds));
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
