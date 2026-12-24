//! What moves vehicles that fly or float.
use super::{array, v, Around, Rigid, Vehicle};
use crate::{
    collision::{UP, V},
    engine::{
        matrix::{self, Vector},
        sim::Sim,
        vm::{Objects, Vm},
    },
};

/// How far below its height a flyer still feels the ground.
const FEELS: f32 = 10.;
const LEGS: usize = 2;
/// The fastest that a leg's damper works with.
const MOST_DAMPED: f32 = 0.7;

fn unit(a: V) -> V {
    a * (1. / a.length().max(1e-9))
}

impl Vm<Sim> {
    /// The share of thrust left at this height, from 1 to 0.
    fn ceiling(&self, height: f32) -> f32 {
        let Some(area) = self.host.find("MissionArea") else {
            return 1.;
        };
        let top = self.host.number(area, "flightCeiling");
        let fade = self.host.number(area, "flightCeilingRange");
        if height <= top {
            1.
        } else if fade == 0. {
            0.
        } else {
            (1. - (height - top) / (top + fade)).max(0.)
        }
    }

    pub(super) fn soar(
        &mut self,
        id: u32,
        data: u32,
        vehicle: &Vehicle,
        rigid: &mut Rigid,
        around: &Around,
    ) {
        let thin = self.ceiling(rigid.position.2);
        let [right, ahead, up] = rigid.axes();
        let height = self.height(id, data, vehicle, rigid);
        let n = |name| self.host.number(data, name);
        let velocity = rigid.velocity;
        let speed = velocity.length();
        let (jet, push) = (n("jetForce"), n("maneuveringForce"));
        let [mut side, mut along] = vehicle.axes;
        if thin != 1. && !(ahead.2 <= 0. && along > 0.) {
            (side, along) = (0., 0.);
        }
        let jets = vehicle.jets && thin == 1.;

        let weight = around.mass * around.gravity;
        let mut force = UP * -weight - velocity * n("minDrag");
        let mut torque = rigid.spin * -n("rotationalDrag");
        let automatic = n("maxAutoSpeed");
        if speed < automatic {
            let slow = 1. - speed / automatic;
            torque = torque - right * (n("autoAngularForce") * slow * ahead.2);
            let hold = n("autoLinearForce") * slow;
            force = force - ahead * (hold * ahead.dot(velocity));
            force = force - right * (hold * right.dot(velocity));
        }
        let lift = if height <= 0. {
            weight - height * jet
        } else {
            weight - weight * height.min(1.) * 0.1
        };
        force = force + up * lift;
        let slip = right.dot(velocity);
        force = force - right * (speed * slip * n("horizontalSurfaceForce"));
        force = force - up * (speed * up.dot(velocity) * n("verticalSurfaceForce"));
        let fast = speed >= n("maxForwardSpeed");
        if jets {
            force = force
                + if along > 0. {
                    ahead * if fast { 0. } else { jet * thin }
                } else if along < 0. {
                    ahead * -(jet * thin)
                } else {
                    up * (jet * n("vertThrustMultiple") * thin)
                };
        }
        if !fast {
            force = force + ahead * (along * push * thin);
        }
        force = force + right * (side * push * thin);

        let most = n("maxSteerinAngle").max(0.01);
        let [turn, tilt] = vehicle.steering.map(|a| a / most * (a / most).abs());
        torque = torque - (right * tilt + up * turn) * n("steeringForce");
        let level = right.2 * n("autoAngularForce") - n("rollForce") * slip;
        torque = torque + ahead * (turn * n("steeringRollForce") + level);
        force = force + around.force + UP * (around.lift * around.gravity);
        force = force - velocity * around.drag;
        rigid.force = force * (1. / around.mass);
        rigid.torque = torque * (1. / around.mass);
    }
    /// How far it is above the height it floats at, in tenths of a metre and
    /// at most 1. Negative below it.
    fn height(&mut self, id: u32, data: u32, vehicle: &Vehicle, rigid: &Rigid) -> f32 {
        let name = if vehicle.fresh {
            "createHoverHeight"
        } else {
            "hoverHeight"
        };
        let height = self.host.number(data, name);
        let V(x, y, z) = rigid.position;
        let mask = self.types(&[
            "Terrain",
            "Interior",
            "Water",
            "StaticShape",
            "StaticTS",
            "ForceField",
            "Vehicle",
            "Player",
        ]);
        let crew = self.host.crew(id);
        let ground = self.cast([x, y, z], [x, y, z - height - FEELS], mask, &crew);
        let far = ground.map_or(height + FEELS, |hit| z - hit.point[2]);
        (far - height) * 0.1
    }

    pub(super) fn hover(
        &mut self,
        id: u32,
        data: u32,
        vehicle: &Vehicle,
        rigid: &mut Rigid,
        around: &Around,
    ) {
        let [right, ahead, up] = rigid.axes();
        let velocity = rigid.velocity;
        let speed = velocity.length();
        let bounds = self.object_box(id);
        let n = |name| self.host.number(data, name);
        let [side, along] = vehicle.axes;
        let (main, strafe) = (n("mainThrustForce"), n("strafeThrustForce"));
        let drag = n("dragForce").max(0.01);
        let drive = if along > 0. {
            main
        } else {
            n("reverseThrustForce")
        };
        let mut thrust = ahead * (along * drive) + right * (side * strafe);
        if vehicle.jets {
            thrust = thrust * n("turboFactor");
        }

        // Two legs, in front and at the back, that get longer with speed.
        let fastest = (main + strafe) / drag;
        let (short, long) = (n("stabLenMin"), n("stabLenMax"));
        let length = short + speed.min(fastest) / fastest.max(0.01) * (long - short);
        let (spring, damper) = (n("stabSpringConstant"), n("stabDampingConstant"));
        let mask = self.types(&["Terrain", "Interior", "Water"]);
        let crew = self.host.crew(id);
        let middle = |i: usize| (bounds[0][i] + bounds[1][i]) * 0.5;
        let mut force = V::default();
        let (mut floating, mut airborne) = (true, true);
        let mut ground: [Option<(V, f32)>; LEGS] = [None; LEGS];
        for (leg, found) in ground.iter_mut().enumerate() {
            let foot = V(middle(0), bounds[1 - leg][1], middle(2));
            let from = rigid.point(foot);
            let to = from - up * (length * 2.);
            let mut squeezed = 0.;
            if let Some(hit) = self.cast(array(from), array(to), mask, &crew) {
                airborne = false;
                let part = (from - v(hit.point)).length() / (length * 2.).max(0.01);
                squeezed = (1. - part * 2.).max(0.) * length;
                let share = 1. - ((part - 0.5) * 2.).max(0.);
                *found = Some((v(hit.normal), share));
            }
            if self.host.liquid(array(from), 1.).is_some() {
                squeezed = length;
            }
            if squeezed != 0. {
                floating = false;
                let rising = up.dot(velocity).min(MOST_DAMPED);
                force = force + up * (squeezed * spring - rising * damper);
            }
        }
        let n = |name| self.host.number(data, name);
        let heavy = if airborne { n("floatingGravMag") } else { 1. };
        force = force - UP * (around.gravity * heavy);
        let idle = side == 0. && along == 0.;
        if idle && speed != 0. && speed < n("brakingActivationSpeed") {
            force = force - unit(velocity) * n("brakingForce");
        }

        let mut torque = rigid.spin * -n("gyroDrag");
        let (normal, strength) = match ground {
            [None, None] => (UP, n("restorativeForce")),
            [Some((normal, share)), None] | [None, Some((normal, share))] => {
                (normal, n("normalForce") * share)
            }
            [Some((a, one)), Some((b, two))] => {
                let dot = a.dot(b);
                if dot > 0.999 {
                    (a, n("normalForce") * one)
                } else {
                    let axis: Vector = array(unit(a.cross(b)));
                    let angle = dot.clamp(-1., 1.).acos() * one / (one + two).max(1e-6);
                    let between = matrix::apply(matrix::rotation(axis, angle), array(b));
                    (v(between), n("normalForce") * (one + two) * 0.5)
                }
            }
        };
        let off = up - normal;
        if off.dot(off) > 0.00001 {
            torque = torque + up.cross(normal) * strength;
        }
        let [turn, tilt] = vehicle.steering;
        torque = torque - up * (turn * n("steeringForce"));
        torque = torque + ahead * (turn * n("rollForce"));
        torque = torque - right * (tilt * n("pitchForce"));

        let share = if floating { 0.25 } else { 1. };
        let V(x, y, z) = velocity;
        force = force - V(x * share, y * share, z * n("vertFactor")) * drag;
        force = force
            + thrust
                * if floating {
                    n("floatingThrustFactor")
                } else {
                    1.
                };
        force = force + around.force + UP * (around.lift * around.gravity);
        rigid.force = force - velocity * around.drag;
        rigid.torque = torque - rigid.spin * around.drag;
    }
}
