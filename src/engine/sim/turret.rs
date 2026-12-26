//! Turrets: how they wake up, turn towards a target and change barrels. Which
//! target they pick is up to `selectTarget` in the scripts.
use super::{
    input::Move,
    methods::{add_rows, id_or_none, this, truth, Row},
    space::center,
    Sim,
};
use crate::{
    collision::V,
    engine::{
        boot::TICK,
        matrix::{self, Vector},
        vm::{number::to_float, random, Objects, Vm},
    },
};

/// Original engine time in a tick, in seconds.
const SECONDS: f32 = 0.032;
/// Degrees that a barrel turns for each radian of a player's view.
const HAND_SPEED: f32 = 40.;
const BLOCKING: [&str; 3] = ["Terrain", "Interior", "Vehicle"];
/// How far a turret without any skill misses, as a share of the distance.
const MISS: f32 = 0.02;
const LEAST_MISS: f32 = 0.004;
/// Steps a second when looking for the time a falling shot needs.
const LOB_STEPS: f32 = 32.;

#[derive(Clone, Copy, Default, PartialEq)]
enum Stage {
    #[default]
    Off,
    Rising,
    Sinking,
    Ready,
    Swapping,
}
pub(super) struct Turret {
    stage: Stage,
    /// How far it has unfolded, from 0 to 1.
    risen: f32,
    /// Degrees around the main axis, and away from it.
    turn: f32,
    tilt: f32,
    skill: f32,
    target: Option<u32>,
    /// Milliseconds without a target, and since the last look for one.
    idle: u32,
    thought: u32,
    auto: bool,
    capacitor: f32,
    refill: f32,
    /// Who brings another barrel.
    engineer: Option<u32>,
}
impl Default for Turret {
    fn default() -> Self {
        Self {
            stage: Stage::Off,
            risen: 0.,
            turn: 0.,
            tilt: 90.,
            skill: 1.,
            target: None,
            idle: 0,
            thought: 0,
            auto: true,
            capacitor: 0.,
            refill: 0.,
            engineer: None,
        }
    }
}
/// How far to turn in this tick, in degrees, and whether to fire.
#[derive(Default)]
struct Order {
    turn: f32,
    tilt: f32,
    fire: bool,
}
impl Order {
    fn by_hand(input: &Move) -> Self {
        Self {
            turn: input.yaw * HAND_SPEED,
            tilt: input.pitch * HAND_SPEED,
            fire: input.triggers[0],
        }
    }
}

fn minus(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Vector, b: Vector) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn length(v: Vector) -> f32 {
    dot(v, v).sqrt()
}

/// The time a shot of this speed needs to meet something moving steadily.
fn meeting(way: Vector, velocity: Vector, speed: f32) -> Option<f32> {
    let a = dot(velocity, velocity) - speed * speed;
    let b = 2. * dot(way, velocity);
    let root = (b * b - 4. * a * dot(way, way)).sqrt();
    let times = [(-b - root) / (2. * a), (-b + root) / (2. * a)];
    times.into_iter().find(|time| *time > 0.)
}
/// The same for a shot that falls. This is the flatter of the two ways.
fn lob(way: Vector, velocity: Vector, speed: f32, fall: f32) -> Option<f32> {
    let short = |time: f32| {
        let mut far: Vector = std::array::from_fn(|i| way[i] + velocity[i] * time);
        far[2] += fall * 0.5 * time * time;
        length(far) > speed * time
    };
    let longest = 2. * (speed + length(velocity)) / fall.max(0.01) + 1.;
    let steps = (longest.min(60.) * LOB_STEPS) as u32;
    let first = (1..=steps).find(|step| !short(*step as f32 / LOB_STEPS))? as f32;
    let (mut low, mut high) = ((first - 1.) / LOB_STEPS, first / LOB_STEPS);
    for _ in 0..16 {
        let middle = (low + high) * 0.5;
        if short(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    Some(high)
}

/// Turn and tilt that point along a direction in the turret's own space.
fn angles([x, y, z]: Vector, axis: &str) -> [f32; 2] {
    let degrees = |up: f32, a: f32, b: f32| up.atan2(a.hypot(b)).to_degrees();
    match axis {
        "yaxis" | "revyaxis" => [(-x).atan2(z).to_degrees(), 90. - degrees(y, x, z)],
        "revzaxis" => [360. - x.atan2(y).to_degrees(), 90. + degrees(z, x, y)],
        _ => [x.atan2(y).to_degrees(), 90. - degrees(z, x, y)],
    }
}
/// The other way round.
fn direction(turn: f32, tilt: f32, axis: &str) -> Vector {
    let (sin, cos) = turn.to_radians().sin_cos();
    let (out, along) = tilt.to_radians().sin_cos();
    match axis {
        "yaxis" => [-sin * out, along, cos * out],
        // As in the original, this does not match `angles`.
        "revyaxis" => [sin * out, -along, -cos * out],
        "revzaxis" => [-sin * out, cos * out, -along],
        _ => [sin * out, cos * out, along],
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Sim {
    fn turret(&mut self, id: u32) -> &mut Turret {
        self.turrets.entry(id).or_default()
    }
    pub(super) fn capacitor(&self, id: u32) -> Option<f32> {
        self.turrets.get(&id).map(|turret| turret.capacitor)
    }
    fn set_capacitor(&mut self, id: u32, level: f32) {
        let most = self.data_number(id, "maxCapacitorEnergy");
        self.turret(id).capacitor = level.min(most).max(0.);
    }
    fn axis(&self, id: u32) -> String {
        let data = self.reference(id, "dataBlock");
        let axis = data.map(|data| self.text(data, "primaryAxis"));
        axis.unwrap_or_default().to_ascii_lowercase()
    }
    /// Where the barrel points.
    pub(super) fn barrel(&self, id: u32) -> Option<Vector> {
        let turret = self.turrets.get(&id)?;
        let way = direction(turret.turn, turret.tilt, &self.axis(id));
        Some(matrix::apply(self.transform(id).rotation, way))
    }
    /// Sequences that show how a turret stands, and how far each one is.
    pub(super) fn turret_pose(&self, id: u32) -> Vec<(&'static str, f32)> {
        let Some(turret) = self.turrets.get(&id) else {
            return Vec::new();
        };
        let mut pose = Vec::new();
        if turret.risen > 0. {
            pose.push(("activate", turret.risen));
        }
        if turret.risen >= 1. {
            pose.push(("elevate", turret.tilt / 180.));
            pose.push(("turn", turret.turn / 360.));
        }
        pose
    }
    /// How far it has turned and tilted, in degrees.
    pub(super) fn turret_aim(&self, id: u32) -> [f32; 2] {
        let turret = self.turrets.get(&id);
        turret.map_or_else(|| [0., self.rest(id)], |t| [t.turn, t.tilt])
    }
    /// The same as parts of the whole way, as in most messages.
    pub(super) fn turret_parts(&self, id: u32) -> [f32; 2] {
        let [turn, tilt] = self.turret_aim(id);
        let [low, high] = self.tilts(id);
        let part = (tilt - low) / (high - low).max(f32::EPSILON);
        [(turn / 360.).rem_euclid(1.), part.clamp(0., 1.)]
    }
    pub(super) fn receive_parts(&mut self, id: u32, [turn, tilt]: [f32; 2]) {
        let [low, high] = self.tilts(id);
        self.receive_aim(id, [turn * 360., low + tilt * (high - low)]);
    }
    fn tilts(&self, id: u32) -> [f32; 2] {
        ["thetaMin", "thetaMax"].map(|name| self.data_number(id, name))
    }
    pub(super) fn receive_aim(&mut self, id: u32, [turn, tilt]: [f32; 2]) {
        let turret = self.turret(id);
        (turret.turn, turret.tilt) = (turn, tilt);
        // It only turns once it has unfolded.
        turret.risen = 1.;
    }
    /// The tilt of a turret at rest.
    fn rest(&self, id: u32) -> f32 {
        let rest = self.data_number(id, "thetaNull");
        if rest == -1. {
            90.
        } else {
            rest
        }
    }
}

impl Vm<Sim> {
    fn barrel_number(&mut self, id: u32, name: &str) -> f32 {
        let barrel = self.host.mounted(id, 0);
        barrel.map_or(0., |barrel| self.host.number(barrel, name))
    }
    /// A new turret gets the barrel it was built with.
    pub(super) fn first_barrel(&mut self, id: u32) {
        let barrel = self.host.text(id, "initialBarrel");
        if !barrel.is_empty() {
            self.call_method(id, "mountImage", &[barrel, "0".into(), "0".into()]);
        }
    }

    pub(super) fn tick_turret(&mut self, id: u32, input: Option<&Move>) {
        if self.host.is_hidden(id) || self.host.data_is_on(id, "neverUpdateControl") {
            return;
        }
        let turret = self.host.turret(id);
        let level = turret.capacitor + turret.refill;
        self.host.set_capacitor(id, level);
        if !self.host.is_alive(id) {
            let turret = self.host.turret(id);
            (turret.target, turret.engineer) = (None, None);
            self.fire(id, false);
            return;
        }
        self.plan(id, input);
        if input.is_none() && self.host.mounted(id, 0).is_some() {
            self.think(id);
        }
        // A callback may have deleted it.
        if self.host.get(id).is_none() {
            return;
        }
        let mut order = Order::default();
        match self.host.turret(id).stage {
            Stage::Off => {
                let tilt = self.host.rest(id);
                let turret = self.host.turret(id);
                (turret.risen, turret.turn, turret.tilt) = (0., 0., tilt);
            }
            Stage::Rising => self.rise(id),
            Stage::Sinking => self.sink(id),
            Stage::Ready => {
                order = match input {
                    Some(input) => Order::by_hand(input),
                    None => self.take_aim(id),
                };
                self.turn_barrel(id, &order);
            }
            Stage::Swapping => {
                if self.host.turret(id).engineer.is_none() {
                    self.host.turret(id).stage = Stage::Sinking;
                } else {
                    self.sink(id);
                    if self.host.turret(id).stage == Stage::Off {
                        self.swap(id);
                    }
                }
            }
        }
        if self.host.get(id).is_some() {
            let ready = self.host.turret(id).stage == Stage::Ready;
            self.fire(id, ready && order.fire);
        }
    }
    fn fire(&mut self, id: u32, down: bool) {
        for slot in 0..2 {
            self.pull_trigger(id, slot, down);
        }
    }
    /// Decide whether to unfold or to fold up.
    fn plan(&mut self, id: u32, input: Option<&Move>) {
        let patience = self.barrel_number(id, "deactivateDelayMS") as u32;
        let armed = self.host.mounted(id, 0).is_some();
        let Sim {
            turrets, objects, ..
        } = &mut self.host;
        let turret = turrets.entry(id).or_default();
        turret.target = turret.target.filter(|t| objects.contains_key(t));
        let up = if turret.risen >= 1. {
            Stage::Ready
        } else {
            Stage::Rising
        };
        if input.is_some() || !armed {
            turret.target = None;
        }
        turret.stage = match turret.stage {
            Stage::Off if input.is_some() => Stage::Rising,
            Stage::Rising | Stage::Sinking if input.is_some() => up,
            stage if input.is_some() => stage,
            Stage::Off | Stage::Sinking if !armed => turret.stage,
            _ if !armed => Stage::Sinking,
            Stage::Off if turret.target.is_some() => Stage::Rising,
            Stage::Sinking if turret.target.is_some() => up,
            Stage::Ready if turret.target.is_none() && turret.idle > patience => Stage::Sinking,
            stage => stage,
        };
    }
    /// Look for a target now and then.
    fn think(&mut self, id: u32) {
        let pause = self.barrel_number(id, "thinkTimeMS") as u32;
        let turret = self.host.turret(id);
        if !turret.auto {
            return;
        }
        turret.thought += TICK;
        if turret.thought < pause {
            return;
        }
        turret.thought = 0;
        let target = turret.target;
        if !target.is_some_and(|target| self.is_valid_target(id, target)) {
            self.host.turret(id).target = None;
            self.notify_data(id, "selectTarget", &[]);
        }
        if self.host.get(id).is_none() {
            return;
        }
        let turret = self.host.turret(id);
        if turret.target.is_some() && turret.stage != Stage::Swapping {
            turret.stage = if turret.risen >= 1. {
                Stage::Ready
            } else {
                Stage::Rising
            };
        }
    }
    fn is_valid_target(&mut self, id: u32, target: u32) -> bool {
        let shape = self.host.is_a(target, "ShapeBase");
        if !shape || self.host.shape(target).cloaked {
            return false;
        }
        let Some(barrel) = self.host.mounted(id, 0) else {
            return false;
        };
        let n = |vm: &Self, name| vm.host.number(barrel, name);
        let is_on = |vm: &Self, name| vm.host.is_on(barrel, name);
        if is_on(self, "isSeeker") && self.host.heat(target) < n(self, "minSeekHeat") {
            return false;
        }
        let middle = center(self.world_box(target));
        let far = length(minus(middle, self.host.position(id)));
        let nearest = n(self, "minTargetingDistance");
        if is_on(self, "dontFireInsideDamageRadius") && far <= n(self, "damageRadius")
            || nearest != 0. && far <= nearest
        {
            return false;
        }
        if !self.host.targets.shows(id, target) || self.host.targets.allied(id, target) {
            return false;
        }
        let muzzle = self.muzzle(id, 0).position;
        let reach = n(self, "attackRadius");
        length(minus(middle, muzzle)) <= reach && !self.is_covered(muzzle, middle, id, target)
    }
    fn is_covered(&mut self, from: Vector, to: Vector, id: u32, target: u32) -> bool {
        let mask = self.types(&BLOCKING);
        let mount = self.host.mount(id).map(|(mount, _)| mount);
        let exempt: Vec<_> = [id, target].into_iter().chain(mount).collect();
        self.cast(from, to, mask, &exempt).is_some()
    }

    fn rise(&mut self, id: u32) {
        self.load_image(id, 0, true);
        let time = self.barrel_number(id, "activationMS").max(1.);
        let turret = self.host.turret(id);
        turret.risen += TICK as f32 / time;
        if turret.risen >= 1. {
            (turret.risen, turret.stage) = (1., Stage::Ready);
        }
    }
    /// Turn back to the front first, then fold up.
    fn sink(&mut self, id: u32) {
        let [turn, tilt] = self.speeds(id);
        let rest = self.host.rest(id);
        let turret = self.host.turret(id);
        if turret.turn != 0. || turret.tilt != rest {
            if turret.turn >= 180. {
                turret.turn += turn;
            } else if turret.turn > 0. {
                turret.turn = (turret.turn - turn).max(0.);
            }
            if turret.turn >= 360. {
                turret.turn = 0.;
            }
            turret.tilt += (rest - turret.tilt).clamp(-tilt, tilt);
            // Without a barrel nothing turns it back.
            if turn > 0. && tilt > 0. {
                return;
            }
        }
        self.load_image(id, 0, false);
        let time = self.barrel_number(id, "activationMS");
        // A turret without a barrel takes a second.
        let time = if time > 0. { time } else { 1000. };
        let turret = self.host.turret(id);
        turret.risen -= TICK as f32 / time;
        if turret.risen <= 0. {
            (turret.risen, turret.stage) = (0., Stage::Off);
        }
    }
    /// Degrees a barrel can turn in a tick.
    fn speeds(&mut self, id: u32) -> [f32; 2] {
        ["degPerSecTheta", "degPerSecPhi"].map(|name| self.barrel_number(id, name) * SECONDS)
    }
    /// What its gunner's own program shows before the server knows.
    pub(super) fn steer_turret(&mut self, id: u32, input: &Move) {
        self.turn_barrel(id, &Order::by_hand(input));
    }
    fn turn_barrel(&mut self, id: u32, order: &Order) {
        let [turn, tilt] = self.speeds(id);
        let [low, high] = self.host.tilts(id);
        let turret = self.host.turret(id);
        turret.turn = (turret.turn + order.turn.clamp(-turn, turn)).rem_euclid(360.);
        turret.tilt = (turret.tilt + order.tilt.clamp(-tilt, tilt))
            .min(high)
            .max(low);
    }

    /// Follow the target, ahead of its movement.
    fn take_aim(&mut self, id: u32) -> Order {
        let Some(target) = self.host.turret(id).target else {
            self.host.turret(id).idle += TICK;
            return Order::default();
        };
        let from = self.muzzle(id, 0).position;
        let mut point = center(self.world_box(target));
        let skill = self.host.turret(id).skill;
        if skill < 1. {
            point = self.miss(from, point, skill);
        }
        if self.is_covered(from, point, id, target) {
            let turret = self.host.turret(id);
            (turret.target, turret.idle) = (None, 0);
            return Order::default();
        }
        let V(x, y, z) = self.host.shape(target).body.velocity;
        let ahead = self.lead(id, minus(point, from), [x, y, z]);
        let way = ahead.unwrap_or(minus(point, from));
        let own = matrix::transpose(self.host.transform(id).rotation);
        let [turn, tilt] = angles(matrix::apply(own, way), &self.host.axis(id));
        let turret = self.host.turret(id);
        let order = Order {
            // The shorter way round.
            turn: (turn - turret.turn + 180.).rem_euclid(360.) - 180.,
            tilt: tilt - turret.tilt,
            fire: false,
        };
        let close = |vm: &mut Self, off: f32, name| off.abs() < vm.barrel_number(id, name);
        let fire = ahead.is_some()
            && close(self, order.turn, "yawVariance")
            && close(self, order.tilt, "pitchVariance");
        Order { fire, ..order }
    }
    /// A point beside the target. Better turrets come closer.
    fn miss(&mut self, from: Vector, point: Vector, skill: f32) -> Vector {
        let way = minus(point, from);
        let far = length(way);
        let flat = way[0].hypot(way[1]);
        if flat == 0. {
            return point;
        }
        let right = [way[1] / flat, -way[0] / flat, 0.];
        let up = [
            right[1] * way[2] / far,
            -right[0] * way[2] / far,
            (right[0] * way[1] - right[1] * way[0]) / far,
        ];
        let most = far * ((1. - skill) * MISS + LEAST_MISS);
        // Turrets have their own dice, so that they leave the scripts' alone.
        let dice = &mut self.host.dice;
        let mut off = || most * (random(dice) as f32 / 2f32.powi(30) - 1.);
        let (a, b) = (off(), off());
        std::array::from_fn(|i| point[i] + right[i] * a + up[i] * b)
    }
    /// Where to point so that a shot meets the target, if it can.
    fn lead(&mut self, id: u32, way: Vector, velocity: Vector) -> Option<Vector> {
        let barrel = self.host.mounted(id, 0)?;
        let shot = self.host.find(&self.host.text(barrel, "projectile"))?;
        self.lead_shot(shot, way, velocity)
    }
    /// The same for a shot of a known kind.
    pub(super) fn lead_shot(&self, shot: u32, way: Vector, velocity: Vector) -> Option<Vector> {
        let n = |name| self.host.number(shot, name);
        let is = |class| self.host.is_a(shot, class);
        let life = n("lifetimeMS") * 0.001;
        let after = |time: f32| std::array::from_fn(|i| way[i] / time + velocity[i]);
        if is("LinearProjectileData") {
            let time = meeting(way, velocity, n("dryVelocity"))?;
            return (time <= life).then(|| after(time));
        }
        if is("EnergyProjectileData") {
            let time = meeting(way, velocity, n("muzzleVelocity"))?;
            return (time <= life).then(|| after(time));
        }
        if is("GrenadeProjectileData") {
            let fall = 0.4905 * 20. * n("gravityMod");
            let time = lob(way, velocity, n("muzzleVelocity"), fall)?;
            let mut aim: Vector = after(time);
            aim[2] += fall * 0.5 * time;
            return Some(aim);
        }
        let reach = if is("SeekerProjectileData") {
            let there: Vector = std::array::from_fn(|i| way[i] + velocity[i] * life);
            return (length(there) < life * n("maxVelocity")).then_some(way);
        } else if is("SniperProjectileData") || is("TargetProjectileData") {
            n("maxRifleRange")
        } else {
            n("beamRange")
        };
        (length(way) <= reach).then_some(way)
    }

    fn swap(&mut self, id: u32) {
        if let Some(engineer) = self.host.turret(id).engineer.take() {
            if self.host.get(engineer).is_some() {
                self.notify_data(id, "replaceCallback", &[engineer.to_string().into()]);
            }
        }
    }
}

fn shape(vm: &Vm<Sim>, text: &str) -> Option<u32> {
    let found = vm.host.find(text);
    found.filter(|id| vm.host.is_a(*id, "ShapeBase"))
}

const CALLS: &[Row] = &[
    ("Turret", "setSkill", |vm, a| {
        let skill = to_float(&a[1]) as f32;
        let known = (0. ..=1.).contains(&skill);
        vm.host.turret(this(a)).skill = if known { skill } else { 1. };
        ().into()
    }),
    ("Turret", "setTargetObject", |vm, a| {
        let target = shape(vm, &a[1]);
        let turret = vm.host.turret(this(a));
        (turret.target, turret.idle) = (target, 0);
        target.is_some().into()
    }),
    ("Turret", "clearTarget", |vm, a| {
        let turret = vm.host.turret(this(a));
        (turret.target, turret.idle) = (None, 0);
        ().into()
    }),
    ("Turret", "getTargetObject", |vm, a| {
        let target = vm.host.turret(this(a)).target;
        id_or_none(target.filter(|id| vm.host.get(*id).is_some()))
    }),
    ("Turret", "isValidTarget", |vm, a| {
        let target = shape(vm, &a[1]);
        let valid = target.is_some_and(|target| vm.is_valid_target(this(a), target));
        valid.into()
    }),
    ("Turret", "initiateBarrelSwap", |vm, a| {
        let Some(engineer) = vm.host.find(&a[1]).filter(|e| vm.host.is_a(*e, "Player")) else {
            return false.into();
        };
        let bare = vm.host.mounted(this(a), 0).is_none();
        let turret = vm.host.turret(this(a));
        turret.engineer = Some(engineer);
        if bare || turret.stage == Stage::Off {
            vm.swap(this(a));
        } else {
            turret.stage = Stage::Swapping;
        }
        true.into()
    }),
    ("Turret", "setAutoFire", |vm, a| {
        let auto = truth(&a[1]);
        let turret = vm.host.turret(this(a));
        turret.auto = auto;
        if !auto {
            (turret.target, turret.idle) = (None, 0);
        }
        ().into()
    }),
    ("Turret", "setCapacitorRechargeRate", |vm, a| {
        vm.host.turret(this(a)).refill = to_float(&a[1]) as f32;
        ().into()
    }),
    ("Turret", "getCapacitorLevel", |vm, a| {
        f64::from(vm.host.turret(this(a)).capacitor).into()
    }),
    ("Turret", "setCapacitorLevel", |vm, a| {
        vm.host.set_capacitor(this(a), to_float(&a[1]) as f32);
        ().into()
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barrels_point_where_they_aim() {
        for axis in ["yaxis", "zaxis", "revzaxis"] {
            for way in [[0.6f32, 0.48, 0.64], [-0.6, 0.48, -0.64], [0.1, -0.7, 0.7]] {
                let [turn, tilt] = angles(way, axis);
                let back = direction(turn, tilt, axis);
                let far = length(minus(back, way.map(|n| n / length(way))));
                assert!(far < 1e-3, "{axis} {way:?} {back:?}");
            }
        }
    }
    #[test]
    fn shots_meet_what_moves() {
        let (way, velocity) = ([100., 0., 10.], [0., 20., 0.]);
        let time = meeting(way, velocity, 50.).unwrap();
        let there: Vector = std::array::from_fn(|i| way[i] + velocity[i] * time);
        assert!((length(there) - 50. * time).abs() < 0.01);
        assert!(meeting(way, [60., 0., 0.], 50.).is_none());
        // Thrown at 45 degrees something comes down after speed² / fall.
        let time = lob([99.9, 0., 0.], [0.; 3], 31.32, 9.81).unwrap();
        assert!((time - 4.5).abs() < 0.2, "{time}");
        assert!(lob([101., 0., 0.], [0.; 3], 31.32, 9.81).is_none());
    }
}
