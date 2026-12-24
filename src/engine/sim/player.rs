//! Players on foot. The scripts' armour values drive the shared solver.
use super::{
    input::Move,
    methods::{add_rows, this, truth, Row},
    shape::Health,
    Sim,
};
use crate::{
    collision::V,
    engine::{matrix, vm::Vm},
    movement::body::{Medium, Push},
    settings::{Armour, Underwater},
};
use std::f32::consts::TAU;

/// Movement steps in one tick.
const STEPS: usize = 4;
const JUMP: usize = 2;
const JET: usize = 3;

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Sim {
    /// Forces become accelerations here, as the solver has no masses.
    fn armour(&self, data: u32) -> Armour {
        let n = |name| self.number(data, name);
        let mass = n("mass").max(0.01);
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
    /// The liquid around something of this height.
    fn medium(&self, V(x, y, z): V, height: f32) -> Medium {
        for &id in &self.space.placed {
            if !self.is_a(id, "WaterBlock") {
                continue;
            }
            let [left, front, bottom] = self.position(id);
            let [width, length, depth] = self.floats(id, "scale");
            let top = bottom + depth;
            let within =
                (left..=left + width).contains(&x) && (front..=front + length).contains(&y);
            if within && (bottom..top).contains(&z) {
                return Medium {
                    coverage: ((top - z) / height.max(0.01)).min(1.),
                    density: self.number(id, "density"),
                    viscosity: self.number(id, "viscosity"),
                };
            }
        }
        Medium::default()
    }
}

impl Vm<Sim> {
    pub(super) fn tick_player(&mut self, id: u32, input: Move) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let armour = self.host.armour(data);
        let [width, length, height] = self.host.floats(data, "boundingBox");
        let gravity = -self.host.space.gravity;
        let low = self.host.number(data, "minLookAngle");
        let high = self.host.number(data, "maxLookAngle");
        // Scripts may have moved or turned the player since the last tick.
        let place = self.host.transform(id);
        let [x, y, z] = place.position;
        let ahead = super::space::forward(place.rotation);

        let shape = self.host.shape(id);
        shape.body.pos = V(x, y, z);
        shape.yaw = ahead[0].atan2(ahead[1]);
        let mut push = Push::default();
        if shape.health == Health::Enabled {
            shape.yaw = (shape.yaw + input.yaw).rem_euclid(TAU);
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

        let yaw = shape.yaw;
        let mut body = std::mem::take(&mut shape.body);
        let mut energy = shape.energy;
        self.with_world(|vm, world| {
            world.role_size = Some(V(width, length, height));
            for _ in 0..STEPS {
                let medium = vm.host.medium(body.pos, height);
                // The shape's own tick recharges, even during jetting.
                body.accelerate(armour, gravity, medium, push, 0., &mut energy);
                body.travel(&armour, world, |_, _, _| {});
            }
        });
        let V(x, y, z) = body.pos;
        let shape = self.host.shape(id);
        (shape.body, shape.energy) = (body, energy);
        self.host.set_transform(
            id,
            matrix::Transform {
                position: [x, y, z],
                rotation: matrix::rotation([0., 0., 1.], yaw),
            },
        );
    }
}

const CALLS: &[Row] = &[
    ("Player", "getState", |vm, a| {
        let alive = vm.host.shape(this(a)).health == Health::Enabled;
        if alive { "Move" } else { "Dead" }.into()
    }),
    ("Player", "disableMove", |vm, a| {
        vm.host.shape(this(a)).move_disabled = truth(&a[1]);
        ().into()
    }),
];
