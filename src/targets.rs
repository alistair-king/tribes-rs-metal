//! Offline practice targets. Armour animation is visual only.
use crate::{
    collision::{World, UP, V},
    combat::Weapon,
    shape::armour::{Motion, Playback},
};

pub(crate) const LIMIT: usize = 12;

impl Profile {
    // Express the contact in the standing player box. A contact at the
    // centre has no incoming quadrant, so leave it unset for the script.
    pub(crate) fn location(&self, delta: V, aim: V, box_height: f32) -> String {
        let height = delta.2 / box_height;
        let vertical = if height >= self.head {
            "head"
        } else if height >= self.torso {
            "torso"
        } else {
            "legs"
        };
        let front = delta.0 * aim.0 + delta.1 * aim.1;
        let right = delta.0 * aim.1 - delta.1 * aim.0;
        if front.abs() + right.abs() < 0.0001 {
            return vertical.into();
        }
        let depth = if front >= 0. { "front" } else { "back" };
        let side = if right >= 0. { "right" } else { "left" };
        format!("{vertical} {depth}_{side}")
    }
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Profile {
    pub size: V,
    pub head: f32,
    pub torso: f32,
    pub mass: f32,
    pub heat_up: f32,
    pub heat_down: f32,
    pub braking: f32,
    pub movement: Option<crate::settings::Armour>,
    pub gravity: f32,
    pub capacity: f32,
    pub recharge: f32,
    pub ammo: u32,
    pub health: f32,
    pub scale: [f32; crate::settings::shield::EXPLOSION],
    pub explosion: f32,
    pub ground: Option<f32>,
    pub crash: Option<f32>,
    pub lava: Option<f32>,
    pub shrike: Option<f32>,
    pub sentry: Option<f32>,
    pub aa: Option<f32>,
    pub turret_plasma: Option<f32>,
    pub turret_missile: Option<f32>,
    pub turret_elf: Option<f32>,
    pub landspike: Option<f32>,
    pub spider: Option<f32>,
    pub mine: f32,
    pub satchel: f32,
}

#[derive(Debug)]
pub(crate) struct Damage {
    pub armour: crate::combat::armour::Scripts,
    pub profiles: [Profile; 3],
    pub bullet: f32,
    pub blaster: f32,
    pub projectiles:
        [Option<crate::combat::radius::Projectile>; crate::settings::shield::EXPLOSION],
}
impl Damage {
    #[cfg(test)]
    pub fn fixture() -> Self {
        Self {
            armour: crate::combat::armour::Scripts::fixture(),
            profiles: [Profile {
                ammo: 10,
                size: V(1., 1., 2.),
                health: 1.,
                scale: [1.; 10],
                capacity: 60.,
                recharge: 0.256,
                head: 0.83,
                torso: 0.5,
                mass: 90.,
                heat_up: 1.,
                heat_down: 1.,
                braking: 55.2,
                movement: None,
                gravity: 20.,
                explosion: 1.,
                ground: Some(1.),
                crash: None,
                lava: None,
                shrike: None,
                sentry: None,
                aa: None,
                turret_plasma: None,
                turret_missile: None,
                turret_elf: None,
                landspike: None,
                spider: None,
                mine: 1.,
                satchel: 1.,
            }; 3],
            bullet: 0.25,
            blaster: 0.15,
            projectiles: std::array::from_fn(|i| {
                (i != 1).then(crate::combat::radius::Projectile::fixture)
            }),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Turn {
    hips: f32,
    yaw: f32,
    pitch: f32,
    weight: f32,
}

fn angle_delta(from: f32, to: f32) -> f32 {
    let delta = to - from;
    delta.sin().atan2(delta.cos())
}

impl Turn {
    fn start([c, s]: [f32; 2]) -> Self {
        let hips = s.atan2(c);
        Self {
            hips,
            yaw: hips,
            pitch: 0.,
            weight: 0.,
        }
    }
    fn follow(self, yaw: f32, pitch: f32, velocity: V, dt: f32) -> Self {
        use std::f32::consts::PI;
        // Keep the feet along the lane. At a reversal use the backpedal
        // clip instead of spinning the pelvis through half a turn.
        let mut feet = self.hips;
        if velocity.0.hypot(velocity.1) > 0.001 {
            feet = (-velocity.0).atan2(velocity.1);
            if angle_delta(self.hips, feet).abs() > PI * 0.5 {
                feet += PI;
            }
        }
        // Offline limits. Hips only have to turn as far as needed to put
        // the desired heading inside the upper body's range of motion.
        let limit = 70f32.to_radians();
        let goal = yaw - angle_delta(feet, yaw).clamp(-limit, limit);
        let hip_step = 220f32.to_radians() * dt;
        let aim_step = 320f32.to_radians() * dt;
        let hips = self.hips + angle_delta(self.hips, goal).clamp(-hip_step, hip_step);
        let desired = self.yaw + angle_delta(self.yaw, yaw).clamp(-aim_step, aim_step);
        Self {
            hips,
            yaw: hips + angle_delta(hips, desired).clamp(-limit, limit),
            pitch: self.pitch + (pitch - self.pitch).clamp(-aim_step, aim_step),
            weight: (self.weight + dt / 0.20).min(1.),
        }
    }
}

#[derive(Debug)]
struct FireFlash {
    weapon: Weapon,
    angle: f32,
    elapsed: f32,
}
#[derive(Debug)]
struct Target {
    // Scripted aim point and current visible repair contact, in world space.
    repair: Option<(V, Option<V>)>,
    death: Option<(f32, Option<usize>)>,
    local_hit: Option<f32>,
    death_point: Option<V>,
    team: u8,
    center: V,
    half: V,
    range_armour: usize,
    armour: usize,
    bought: Option<(Weapon, u32)>,
    pack: Option<crate::settings::Pack>,
    power: crate::settings::elf::Power,
    fraction: f32,
    flash: f32,
    muzzle: V,
    fire_flash: Option<FireFlash>,
    facing: [f32; 2],
    turn: Option<Turn>,
    pose: crate::TargetPose,
    velocity: V,
    recoil: V,
    braking: f32,
    movement: Option<crate::settings::Armour>,
    lift: f32,
    jetting: bool,
    air: Playback,
    burn: f32,
    release: f32,
    gravity: f32,
    home: V,
    goal: Option<(V, f32)>,
    lane: V,
    direction: f32,
    distance: f32,
    pause: f32,
    moving: bool,
}
impl Target {
    fn sample(&mut self, rig: &crate::shape::armour::AimRig, turn: Turn, seconds: f32) -> V {
        let (s, c) = turn.hips.sin_cos();
        let v = self.velocity;
        let local = [c * v.0 + s * v.1, -s * v.0 + c * v.1];
        let travel = if self.moving { self.distance } else { seconds };
        let phase = (self.home.0 * 0.317 + self.home.1 * 0.593).rem_euclid(1.);
        let look = [turn.pitch, angle_delta(turn.hips, turn.yaw), turn.weight];
        let tip = if self.air.motion != Motion::Idle {
            rig.sample_motion(self.air, look, &mut self.pose)
        } else {
            rig.sample(travel, local, phase, look, &mut self.pose)
        };
        let [x, y, z] = if self.repair.is_some() {
            rig.player_tip(&self.pose, 4)
        } else {
            match self.bought {
                Some((weapon, _)) => rig.player_tip(&self.pose, weapon.model_slot()),
                None => tip,
            }
        };
        self.muzzle = self.center + V(c * x - s * y, s * x + c * y, z - self.half.2);
        self.muzzle
    }
    fn rewind(&mut self) {
        self.air = Default::default();
        self.burn = 0.;
        self.release = 0.;
        self.jetting = false;
        self.lift = 0.;
        self.goal = None;
        self.turn = None;
        self.fire_flash = None;
        self.direction = 1.;
        self.recoil = V::default();
        self.center = self.home;
        self.distance = 0.;
        self.pause = 0.;
        self.velocity = V::default();
        self.pose.count = 0;
        self.moving = false;
        self.facing = [self.lane.0, self.lane.1];
    }
    // Offline steering predicts a landing from the armour impulse, followed by
    // a short vertical burn and a ballistic arc. Live contacts still resolve every step.
    fn jump_towards(
        &mut self,
        world: &World,
        goal: V,
        a: crate::settings::Armour,
        speed: f32,
        dt: f32,
    ) {
        const BURST: f32 = 0.12;
        let feet = self.center - UP * self.half.2;
        if a.jump > 0.
            && world
                .cast_normal(feet + UP * 0.15, UP * (-0.15 - self.half.0))
                .is_some_and(|(_, normal)| normal.2 >= a.jump_angle.to_radians().cos())
        {
            self.lift = if self.power.level >= a.min_jet {
                let rise = (goal.2 - feet.2).max(0.);
                let mut time = BURST;
                if rise > 2. {
                    // Allow sustained climbs between decks. Actual thrust stops at
                    // the armour's minimum jet energy in update_power.
                    while time < 2.
                        && (a.jump + a.jet * time).powi(2) / (2. * self.gravity)
                            - 0.5 * a.jet * time * time
                            < rise + 2.
                    {
                        time += dt.max(0.001);
                    }
                }
                time
            } else {
                0.
            };
            let v = a.jump + a.jet * self.lift;
            let flight = if self.lift > BURST {
                (v + (v * v
                    - self.gravity * (2. * (goal.2 - feet.2) + a.jet * self.lift * self.lift))
                    .max(0.)
                    .sqrt())
                    / self.gravity
            } else {
                2. * v / self.gravity
            };
            let horizontal = V(goal.0 - feet.0, goal.1 - feet.1, 0.);
            self.recoil = UP * a.jump + horizontal.limited(speed * flight) * (1. / flight);
        }
    }
    fn animate_flight(&mut self, dt: f32, rig: &crate::shape::armour::AimRig) {
        if self.jetting {
            if self.release > 0. {
                self.burn = 0.;
            }
            self.burn += dt;
            self.release = 0.;
        } else if self.burn > 0. {
            self.release += dt;
        }
        let motion = if self.jetting {
            Motion::Jet
        } else if self.recoil.2 > 0. {
            Motion::Jump
        } else if self.recoil.2 < 0. {
            Motion::Fall
        } else if matches!(self.air.motion, Motion::Jump | Motion::Jet | Motion::Fall)
            || (self.air.motion == Motion::Land && self.air.seconds < rig.landing_duration())
        {
            Motion::Land
        } else {
            Motion::Idle
        };
        if self.air.motion != motion {
            self.air.motion = motion;
            self.air.seconds = 0.;
        }
        self.air.seconds += dt;
    }
    // Preserve the tracking pass's empty-pose sentinel until rendering.
    fn display_pose(&self, rig: &crate::shape::armour::AimRig) -> crate::TargetPose {
        if self.pose.count > 0 {
            self.pose
        } else {
            rig.player_pose(self.air, 0., 0.)
        }
    }
    fn update_power(&mut self, dt: f32) {
        self.jetting = false;
        if let Some(a) = self.movement.filter(|a| {
            self.lift > 0.
                && self.goal.is_some()
                && self.power.level >= a.min_jet
                && self.fraction > 0.
        }) {
            let burst = self.lift.min(dt);
            self.recoil = self.recoil + UP * (a.jet * burst);
            self.power.level =
                (self.power.level - a.drain * burst / crate::movement::ENERGY_INTERVAL).max(0.);
            self.lift -= burst;
            self.jetting = true;
        } else {
            self.lift = 0.;
            self.power.tick(dt);
        }
    }
    fn step(&mut self, world: &World, dt: f32, speed: f32) {
        self.flash = (self.flash - dt * 6.).max(0.);
        if let Some(flash) = &mut self.fire_flash {
            flash.elapsed += dt;
            if flash.weapon.muzzle_flash(flash.elapsed) == 0. {
                self.fire_flash = None;
            }
        }
        self.velocity = V::default();
        self.pose.count = 0;
        self.moving = false;
        if self.fraction <= 0. {
            return;
        }
        // Resume the practice lane after recovering from an external impulse.
        if self.recoil != V::default() {
            self.recoil = self.recoil - UP * (self.gravity * dt);
            let up = UP * self.half.2;
            let mut feet = self.center - up;
            let steps = (self.recoil.length() * dt / 0.2).ceil().clamp(1., 64.) as usize;
            for _ in 0..steps {
                feet = feet + self.recoil * (dt / steps as f32);
                if world.resolve(&mut feet, &mut self.recoil).is_some() {
                    self.recoil =
                        self.recoil - self.recoil.limited(self.braking * dt / steps as f32);
                }
            }
            self.velocity = self.recoil;
            self.center = feet + up;
            return;
        }
        if speed == 0. {
            return;
        }
        if self.pause > 0. {
            self.pause = (self.pause - dt).max(0.);
            return;
        }
        let (forward, stride) = if let Some((point, tolerance)) = self.goal {
            let offset = point - self.center;
            let horizontal = V(offset.0, offset.1, 0.);
            let distance = horizontal.length();
            if distance <= tolerance.max(0.001) {
                return;
            }
            (horizontal * (1. / distance), (speed * dt).min(distance))
        } else {
            (self.lane * self.direction, speed * dt)
        };
        let delta = forward * stride;
        let step = self.center + delta;
        // Follow a short lane across the sight line. Test ahead at shin,
        // torso and head height, then find walkable support at the new foot.
        let from = step - UP * (self.half.2 - 0.18);
        let ground = world.cast_normal(from, UP * -0.36);
        let jump_ahead = self.goal.zip(self.movement).is_some_and(|((goal, _), a)| {
            let d = goal - self.center;
            if d.2 > 6. {
                return true;
            }
            let reach = (a.jump * speed / self.gravity).min(d.0.hypot(d.1));
            world
                .cast(self.center - UP * (self.half.2 - 0.7), forward * reach)
                .is_some()
        });
        let clear = !jump_ahead
            && (self.goal.is_some() || (step - self.home).dot(forward) <= 8.)
            && [0., self.half.2 - 0.10, 0.25 - self.half.2]
                .iter()
                .all(|&z| {
                    world
                        .cast(self.center + UP * z, delta + forward * self.half.0)
                        .is_none()
                });
        if let Some((foot, _)) = ground.filter(|(_, n)| clear && n.2 >= 0.75) {
            let next = foot + UP * self.half.2;
            self.velocity = (next - self.center) * (1. / dt);
            self.center = next;
            self.facing = [forward.1, -forward.0];
            self.distance += stride;
            self.moving = true;
        } else {
            if let Some(((goal, _), a)) = self.goal.zip(self.movement) {
                self.jump_towards(world, goal, a, speed, dt);
            } else {
                self.direction = -self.direction;
            }
            self.pause = 0.3;
        }
    }
}
// Clip the entire movement segment against the three axis slabs.
pub(crate) fn intersect(center: V, half: V, origin: V, delta: V) -> Option<(f32, V)> {
    let p = origin - center;
    let mut enter = 0f32;
    let mut leave = 1f32;
    let mut normal = UP;
    for (x, v, h, axis) in [
        (p.0, delta.0, half.0, V(1., 0., 0.)),
        (p.1, delta.1, half.1, V(0., 1., 0.)),
        (p.2, delta.2, half.2, UP),
    ] {
        if v.abs() < 1e-8 {
            if x.abs() > h {
                return None;
            }
            continue;
        }
        let a = (-h - x) / v;
        let b = (h - x) / v;
        if a.min(b) > enter {
            enter = a.min(b);
            normal = axis * -v.signum();
        }
        leave = leave.min(a.max(b));
        if enter > leave {
            return None;
        }
    }
    Some((enter, normal))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TargetFrame {
    // xyz center and health fraction, xyz half extents and armour, flash.
    pub instances: [[f32; 12]; LIMIT],
    pub count: u32,
    pub placed: u32,
    pub last_class: u32,
    pub last_damage: f32,
    pub last_health: f32,
    pub mode: u32,
    pub return_fire: u32,
    pub motion_sensors: u32,
    pub disarmed: u32,
    pub friendly: u32,
    pub packs: [u32; LIMIT],
    pub weapons: [u32; LIMIT],
    pub shot_volume: [f32; crate::combat::REPORTS],
    pub travel: [f32; LIMIT],
    pub poses: [crate::TargetPose; LIMIT],
    pub muzzles: [crate::combat::Effect; LIMIT],
    pub jets: [crate::movement::JetFrames; LIMIT],
    pub repairs: [[f32; 8]; LIMIT],
}

impl TargetFrame {
    // Presentation only. A dead player stays out of every live hit test.
    pub(crate) fn fallen(&mut self, feet: V, forward: V, profile: usize, pose: crate::TargetPose) {
        let i = self.count as usize;
        if i >= LIMIT {
            return;
        }
        self.instances[i] = [
            feet.0,
            feet.1,
            feet.2,
            0.,
            0.,
            0.,
            0.,
            profile as f32,
            0.,
            forward.1,
            -forward.0,
            0.,
        ];
        self.poses[i] = pose;
        self.disarmed |= 1 << i;
        self.count += 1;
    }
}

#[derive(Default, Debug, Copy, Clone, PartialEq)]
pub(crate) enum AimTarget {
    #[default]
    Local,
    Peer(usize),
    Mine(u32),
    Hold,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Objectives {
    #[default]
    Flags,
    Defence,
    Match,
}
#[derive(Default)]
pub(crate) struct Range {
    pub side: crate::movement::CtfTeam,
    targets: Vec<Target>,
    pub human: Option<String>,
    // Deliver hits to the other player's armour callbacks after both fire.
    pub incoming: Vec<crate::combat::Hit>,
    pub impulse: V,
    last: Option<(usize, f32)>,
    mode: u32,
    pub armed: bool,
    pub disarmed: [bool; LIMIT],
    pub aim_targets: [AimTarget; LIMIT],
    pub whiteout: [f32; LIMIT],
    pub motion_sensors: bool,
    pub rigs: Option<std::sync::Arc<[crate::shape::armour::AimRig; 3]>>,
    pub shot_volume: [f32; crate::combat::REPORTS],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DamageableItem {
    Beacon(usize),
    Mine(usize),
    Satchel,
}

impl Contact {
    pub(crate) fn seek_target(&self) -> Option<crate::fire::Target> {
        use crate::fire::Target;
        self.target
            .map(Target::Armour)
            .or_else(|| self.vehicle.map(Target::Vehicle))
    }
}
pub(crate) struct Contact {
    pub fixture: Option<usize>,
    pub vehicle: Option<usize>,
    pub sensor: Option<(usize, usize)>,
    pub camera: Option<usize>,
    pub item: Option<DamageableItem>,
    pub generator: u8,
    pub point: V,
    pub normal: V,
    pub target: Option<usize>,
    pub player: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Actor {
    pub armour: usize,
    pub half: V,
    pub velocity: V,
    pub team: u8,
    pub center: V,
    pub death: Option<(f32, Option<usize>)>,
}
// Validate a short terrain/interior transfer against the current collision mesh.
// The probe owns its energy and contacts and cannot change any live actor.
pub(crate) fn can_cross(world: &World, damage: &Damage, armour: usize, from: V, to: V) -> bool {
    let mut probe = Range {
        mode: 3,
        ..Default::default()
    };
    if !probe.place_on_team(world, damage, from + UP * 5., UP * (-1.), armour, 2) {
        return false;
    }
    if (probe.targets[0].center.2 - probe.targets[0].half.2 - from.2).abs() > 1. {
        return false;
    }
    probe.follow_goals(|_| Some((to, 0.2)));
    for _ in 0..540 {
        probe.tick(world, crate::movement::DT);
        let t = &probe.targets[0];
        let d = t.center - UP * t.half.2 - to;
        if d.0.hypot(d.1) < 0.4 && d.2.abs() < 0.5 {
            return true;
        }
    }
    false
}
impl Range {
    // None is the local player. Out-of-range sources represent a removed opponent.
    pub fn team(&self, id: Option<usize>) -> u8 {
        id.map_or(self.side as u8, |i| {
            self.targets.get(i).map_or(self.side.opponent(), |t| t.team)
        })
    }
    #[cfg(test)]
    pub fn place(&mut self, world: &World, damage: &Damage, eye: V, aim: V, armour: usize) -> bool {
        self.place_on_team(world, damage, eye, aim, armour, self.side.opponent())
    }
    pub fn place_on_team(
        &mut self,
        world: &World,
        damage: &Damage,
        eye: V,
        aim: V,
        armour: usize,
        team: u8,
    ) -> bool {
        let Some(profile) = damage.profiles.get(armour) else {
            return false;
        };
        let Some((feet, n)) = world.cast_normal(eye, aim * 180.) else {
            return false;
        };
        let half = profile.size * 0.5;
        let center = feet + UP * half.2;
        if n.2 < 0.75
            || (center - eye).length() < 3.
            || self.targets.len() >= LIMIT
            || world.cast(feet + UP * 0.02, UP * profile.size.2).is_some()
            || self.targets.iter().any(|t| {
                let d = t.center - center;
                let h = t.half + half;
                d.0.abs() < h.0 && d.1.abs() < h.1 && d.2.abs() < h.2
            })
        {
            return false;
        }
        // DTS characters look along local +Y. Turn toward the placement eye.
        let yaw = aim.0.atan2(-aim.1);
        self.insert(*profile, armour, center, yaw, team);
        true
    }
    /// A mission spawn is already a feet transform. Unlike range placement
    /// it has no camera ray or minimum camera distance.
    pub(crate) fn join_bot(&mut self, profile: Profile, feet: V, yaw: f32, team: u8) {
        self.spawn_bot(0, profile, feet, yaw, team)
            .expect("single bot slot");
    }
    // Keep indices stable. Projectiles and other runners refer to these slots.
    pub(crate) fn spawn_bot(
        &mut self,
        slot: usize,
        profile: Profile,
        feet: V,
        yaw: f32,
        team: u8,
    ) -> Result<(), String> {
        if slot >= LIMIT || slot > self.targets.len() || self.human.is_some() {
            return Err(format!("invalid runner slot {slot}"));
        }
        if self
            .targets
            .get(slot)
            .is_some_and(|actor| actor.death.is_none())
        {
            return Err(format!("runner slot {slot} still alive"));
        }
        let actor = Self::new_target(profile, 0, feet + UP * (profile.size.2 * 0.5), -yaw, team);
        if slot == self.targets.len() {
            self.targets.push(actor);
        } else {
            self.targets[slot] = actor;
        }
        self.whiteout[slot] = 0.;
        self.disarmed[slot] = false;
        self.aim_targets[slot] = AimTarget::Hold;
        if self.last.is_some_and(|(index, _)| index == slot) {
            self.last = None;
        }
        Ok(())
    }
    pub(crate) fn join_human(
        &mut self,
        name: String,
        profile: Profile,
        feet: V,
        yaw: f32,
        team: u8,
    ) {
        debug_assert!(self.targets.is_empty());
        self.human = Some(name);
        self.insert(profile, 0, feet + UP * (profile.size.2 * 0.5), -yaw, team);
    }
    pub(crate) fn human_pose(
        &mut self,
        feet: V,
        velocity: V,
        yaw: f32,
        jetting: bool,
        player: &crate::combat::Combat,
    ) {
        let t = &mut self.targets[0];
        t.armour = player.player_profile;
        t.half = player.player_size() * 0.5;
        t.fraction = player.status.health / player.settings.tuning.armour.health;
        t.death = player
            .death_score()
            .map(|(kind, owner)| (kind, crate::combat::Hit::other_perspective(owner)));
        t.center = feet + UP * t.half.2;
        t.velocity = velocity;
        t.facing = [yaw.cos(), -yaw.sin()];
        t.jetting = jetting;
    }
    fn insert(&mut self, profile: Profile, armour: usize, center: V, yaw: f32, team: u8) {
        self.targets
            .push(Self::new_target(profile, armour, center, yaw, team));
        self.last = None;
    }
    fn new_target(profile: Profile, armour: usize, center: V, yaw: f32, team: u8) -> Target {
        let half = profile.size * 0.5;
        Target {
            bought: None,
            pack: None,
            death: None,
            local_hit: None,
            death_point: None,
            team,
            facing: [yaw.cos(), yaw.sin()],
            turn: None,
            pose: Default::default(),
            velocity: V::default(),
            recoil: V::default(),
            braking: profile.braking,
            movement: profile.movement,
            lift: 0.,
            jetting: false,
            air: Default::default(),
            burn: 0.,
            release: 0.,
            gravity: profile.gravity,
            home: center,
            goal: None,
            lane: V(yaw.cos(), yaw.sin(), 0.),
            direction: 1.,
            distance: 0.,
            pause: 0.,
            moving: false,
            center,
            half,
            range_armour: armour,
            armour,
            power: crate::settings::elf::Power::new(profile.capacity, profile.recharge),
            fraction: 1.,
            flash: 0.,
            repair: None,
            muzzle: V::default(),
            fire_flash: None,
        }
    }
    pub fn reset(&mut self) {
        self.disarmed.fill(false);
        self.aim_targets.fill(AimTarget::Local);
        self.whiteout.fill(0.);
        self.shot_volume = [0.; crate::combat::REPORTS];
        for t in &mut self.targets {
            t.repair = None;
            t.rewind();
            t.power.reset();
            t.fraction = 1.;
            t.death = None;
            t.death_point = None;
            t.local_hit = None;
            t.flash = 0.;
        }
        self.last = None;
    }
    #[cfg(test)]
    pub fn frame(&self) -> TargetFrame {
        self.render(None)
    }
    pub fn render(&self, jets: Option<&[crate::settings::jet::Jet; 3]>) -> TargetFrame {
        let mut frame = TargetFrame {
            placed: self.targets.len() as u32,
            mode: self.mode,
            return_fire: self.armed as u32,
            motion_sensors: self.motion_sensors.into(),
            shot_volume: self.shot_volume,
            travel: [-1.; LIMIT],
            ..Default::default()
        };
        for (id, t) in self
            .targets
            .iter()
            .enumerate()
            .filter(|(_, t)| t.fraction > 0.)
        {
            if t.team == self.team(None) {
                frame.friendly |= 1 << frame.count;
            }
            frame.weapons[frame.count as usize] = t
                .bought
                .map_or(0, |(weapon, _)| weapon.model_slot() as u32 + 1);
            frame.packs[frame.count as usize] = t.pack.map_or(0, |kind| kind as u32 + 1);
            if self.disarmed[id] {
                frame.disarmed |= 1 << frame.count;
            }
            let V(x, y, z) = t.center;
            let V(w, d, h) = t.half;
            let facing = if let Some(turn) = t.turn.filter(|_| t.pose.count > 0) {
                [turn.hips.cos(), turn.hips.sin()]
            } else {
                t.facing
            };
            frame.instances[frame.count as usize] = [
                x,
                y,
                z,
                t.fraction,
                w,
                d,
                h,
                t.armour as f32,
                t.flash,
                facing[0],
                facing[1],
                // Keep the per-target phase constant as the target moves.
                (t.home.0 * 0.317 + t.home.1 * 0.593).rem_euclid(1.),
            ];
            let slot = frame.count as usize;
            frame.poses[slot] = t.pose;
            if let Some((_, contact)) = t.repair {
                frame.weapons[slot] = 5;
                if let Some(V(x, y, z)) = contact.filter(|_| t.pose.count != 0) {
                    let V(a, b, c) = t.muzzle;
                    frame.repairs[slot] = [a, b, c, 1., x, y, z, (V(x, y, z) - t.muzzle).length()];
                }
            }
            if let Some(rigs) = &self.rigs {
                let rig = &rigs[t.armour];
                if t.air.motion != Motion::Idle {
                    frame.poses[slot] = t.display_pose(rig);
                }
                if let Some(jets) = jets.filter(|_| t.burn > 0.) {
                    let j = &jets[t.armour];
                    if t.release < j.release_duration() {
                        let pose = if frame.poses[slot].count == 0 {
                            t.display_pose(rig)
                        } else {
                            frame.poses[slot]
                        };
                        frame.jets[slot] = crate::movement::Exhaust {
                            feet: t.center - UP * t.half.2,
                            velocity: t.velocity,
                            facing,
                            jet_time: t.burn,
                            jet_release: t.release,
                        }
                        .draw(j, rig, &pose);
                    }
                }
            }
            if let Some(flash) = &t.fire_flash {
                let V(x, y, z) = t.muzzle;
                frame.muzzles[frame.count as usize] = [
                    x,
                    y,
                    z,
                    flash.weapon.muzzle_flash(flash.elapsed),
                    flash.weapon as u32 as f32,
                    flash.angle,
                    0.,
                    4.,
                ];
            }
            if t.moving {
                frame.travel[frame.count as usize] = t.distance;
            }
            frame.count += 1;
        }
        if let Some((i, damage)) = self.last {
            let t = &self.targets[i];
            frame.last_class = t.armour as u32 + 1;
            frame.last_damage = damage;
            frame.last_health = t.fraction;
        }
        frame
    }
    #[cfg(test)]
    pub fn cycle_motion(&mut self) {
        self.cycle_practice(false);
    }
    pub(crate) fn start_match(&mut self) {
        self.mode = 5;
    }
    pub(crate) fn objectives(&self) -> bool {
        self.mode >= 3
    }
    pub(crate) fn objective_mode(&self) -> Objectives {
        match self.mode {
            4 => Objectives::Defence,
            5 => Objectives::Match,
            _ => Objectives::Flags,
        }
    }
    /// Test a planned jump with the same collision and energy updates as a runner.
    pub(crate) fn landing(
        world: &World,
        profile: Profile,
        feet: V,
        velocity: V,
        burn: f32,
        energy: f32,
        seconds: f32,
    ) -> Option<V> {
        let mut probe = Self {
            mode: 3,
            ..Default::default()
        };
        probe.join_bot(profile, feet, 0., 0);
        probe.follow_goals(|_| Some((feet, 0.)));
        if !probe.start_jump(0, velocity, burn, energy) {
            return None;
        }
        for _ in 0..(seconds / crate::movement::DT).ceil() as usize {
            probe.tick(world, crate::movement::DT);
            if probe.at_rest(0) {
                return Some(probe.targets[0].center);
            }
        }
        None
    }
    pub(crate) fn start_jump(&mut self, index: usize, velocity: V, burn: f32, energy: f32) -> bool {
        let t = &mut self.targets[index];
        if t.recoil != V::default() || t.power.level < energy {
            return false;
        }
        t.recoil = velocity;
        t.lift = burn;
        true
    }
    pub(crate) fn at_rest(&self, index: usize) -> bool {
        self.targets[index].recoil == V::default()
    }
    pub(crate) fn runner_goal(&mut self, index: usize, goal: Option<(V, f32)>) {
        if self.mode >= 3 {
            self.targets[index].goal = goal;
        }
    }
    pub fn follow_goals(&mut self, mut goal: impl FnMut(usize) -> Option<(V, f32)>) {
        if self.mode < 3 {
            return;
        }
        for (i, t) in self.targets.iter_mut().enumerate() {
            t.goal = goal(i);
        }
    }
    pub fn cycle_practice(&mut self, ctf: bool) {
        self.mode = if self.mode >= if ctf { 5 } else { 2 } {
            0
        } else {
            self.mode + 1
        };
        if self.mode == 0 {
            for t in &mut self.targets {
                t.goal = None;
                t.air = Default::default();
                t.burn = 0.;
                t.pause = 0.;
                t.moving = false;
                t.facing = [t.lane.0, t.lane.1];
            }
        }
    }
    pub fn tick(&mut self, world: &World, dt: f32) {
        if self.human.is_some() {
            return;
        }
        let speed = [0., 2.5, 7.][self.mode.min(2) as usize];
        for t in &mut self.targets {
            if self.armed && self.rigs.is_some() && t.turn.is_none() {
                t.turn = Some(Turn::start(t.facing));
            }
            t.update_power(dt);
            t.step(
                world,
                dt,
                if self.mode >= 3 && t.goal.is_none() {
                    0.
                } else {
                    speed
                },
            );
            if self.mode >= 3 && t.fraction > 0. {
                if let Some(rigs) = &self.rigs {
                    t.animate_flight(dt, &rigs[t.armour]);
                }
            }
        }
    }
    // The first pass estimates the muzzle without advancing the turn.
    // Only commit the refined pose once per simulation tick.
    pub fn track(
        &mut self,
        i: usize,
        offset: V,
        seconds: f32,
        dt: f32,
        commit: bool,
    ) -> Option<(V, bool)> {
        let t = &mut self.targets[i];
        let len = offset.0.hypot(offset.1);
        if len < 0.001 {
            return None;
        }
        let rig = &self.rigs.as_ref()?[t.armour];
        let yaw = (-offset.0).atan2(offset.1);
        let pitch = offset.2.atan2(len);
        let turn = t
            .turn
            .unwrap_or_else(|| Turn::start(t.facing))
            .follow(yaw, pitch, t.velocity, dt);
        let tip = t.sample(rig, turn, seconds);
        if commit {
            t.turn = Some(turn);
        } else {
            t.pose.count = 0;
        }
        let aligned = turn.weight >= 1.
            && angle_delta(turn.yaw, yaw).abs() < 0.04
            && (turn.pitch - pitch).abs() < 0.04;
        Some((tip, aligned))
    }
    // Lost sight or exhausted ammunition. Relax the previous pose without
    // tracking the player through cover or snapping back to the lane.
    pub fn finish_tracking(&mut self, dt: f32, seconds: f32) {
        let Some(rigs) = &self.rigs else { return };
        for t in &mut self.targets {
            let Some(mut turn) = t.turn else { continue };
            if t.pose.count > 0 || t.fraction <= 0. {
                continue;
            }
            let desired = t.facing[1].atan2(t.facing[0]);
            let step = 220f32.to_radians() * dt;
            let delta = angle_delta(turn.hips, desired);
            turn.hips += delta.clamp(-step, step);
            turn.weight = (turn.weight - dt / 0.20).max(0.);
            if turn.weight == 0. && delta.abs() <= step {
                t.turn = None;
                continue;
            }
            t.turn = Some(turn);
            t.sample(&rigs[t.armour], turn, seconds);
        }
    }
    pub fn fired(&mut self, i: usize, weapon: Weapon, origin: V, angle: f32) {
        let t = &mut self.targets[i];
        t.muzzle = origin;
        t.fire_flash = (weapon.muzzle_flash(0.) > 0.).then_some(FireFlash {
            weapon,
            angle,
            elapsed: 0.,
        });
    }
    pub fn clear_flashes(&mut self) {
        for t in &mut self.targets {
            t.fire_flash = None;
        }
    }
    pub fn flag_pose(
        &self,
        index: usize,
        mount: &crate::script::mission::FlagMount,
    ) -> Option<[f32; 8]> {
        let t = self.targets.get(index)?;
        let rig = &self.rigs.as_ref()?[t.armour];
        let mut view = crate::movement::ChaseView::default();
        let V(x, y, z) = t.center;
        view.body[..3].copy_from_slice(&[x, y, z - t.half.2]);
        let facing = if let Some(turn) = t.turn.filter(|_| t.pose.count > 0) {
            [turn.hips.cos(), turn.hips.sin()]
        } else {
            t.facing
        };
        view.body[9..11].copy_from_slice(&facing);
        view.pose = t.display_pose(rig);
        mount.pose(rig, &view)
    }
    pub fn roster(&self) -> impl ExactSizeIterator<Item = Actor> + '_ {
        self.targets.iter().map(|t| Actor {
            armour: t.armour,
            half: t.half,
            velocity: t.velocity,
            team: t.team,
            center: t.center,
            death: t.death,
        })
    }
    pub fn live_ids(&self) -> impl Iterator<Item = usize> + '_ {
        self.targets
            .iter()
            .enumerate()
            .filter_map(|(i, t)| (t.fraction > 0.).then_some(i))
    }
    pub fn eye_direction(&self, i: usize) -> V {
        let t = &self.targets[i];
        let turn = t.turn.unwrap_or_else(|| Turn::start(t.facing));
        let (s, c) = turn.yaw.sin_cos();
        let (z, h) = turn.pitch.sin_cos();
        V(-s * h, c * h, z)
    }
    pub fn shooter(&self, i: usize) -> Option<(usize, V, V)> {
        let t = self.targets.get(i)?;
        (t.fraction > 0.).then_some((t.armour, t.center + UP * (0.35 * t.half.2), t.velocity))
    }
    #[cfg(test)]
    fn cast(&self, world: &World, origin: V, delta: V) -> Option<Contact> {
        self.sweep(world, origin, delta, None, None)
    }
    pub fn sweep(
        &self,
        world: &World,
        origin: V,
        delta: V,
        owner: Option<usize>,
        player: Option<(V, V)>,
    ) -> Option<Contact> {
        self.sweep_masked(world, origin, delta, owner, player, u32::MAX)
    }
    pub fn sweep_masked(
        &self,
        world: &World,
        origin: V,
        delta: V,
        owner: Option<usize>,
        player: Option<(V, V)>,
        mask: u32,
    ) -> Option<Contact> {
        let mut hit =
            world
                .cast_combat(origin, delta, mask)
                .map(|(point, normal, generator, fixture)| Contact {
                    vehicle: None,
                    sensor: None,
                    fixture,
                    camera: None,
                    item: None,
                    generator,
                    point,
                    normal,
                    target: None,
                    player: false,
                });
        if mask & crate::collision::PLAYER_MASK == 0 {
            return hit;
        }
        let mut nearest = hit
            .as_ref()
            .map_or(f32::INFINITY, |h| (h.point - origin).length());
        for (i, t) in self.targets.iter().enumerate() {
            if t.fraction <= 0. || owner == Some(i) {
                continue;
            }
            if let Some((time, normal)) = intersect(t.center, t.half, origin, delta) {
                let distance = time * delta.length();
                if distance < nearest {
                    nearest = distance;
                    hit = Some(Contact {
                        vehicle: None,
                        sensor: None,
                        fixture: None,
                        camera: None,
                        item: None,
                        generator: 0,
                        point: origin + delta * time,
                        normal,
                        target: Some(i),
                        player: false,
                    });
                }
            }
        }
        if let Some((center, half)) = player {
            if let Some((time, normal)) = intersect(center, half, origin, delta) {
                if time * delta.length() < nearest {
                    return Some(Contact {
                        vehicle: None,
                        sensor: None,
                        fixture: None,
                        camera: None,
                        item: None,
                        generator: 0,
                        point: origin + delta * time,
                        normal,
                        target: None,
                        player: true,
                    });
                }
            }
        }
        hit
    }
    pub fn hit(&mut self, damage: &Damage, i: usize, hit: crate::combat::Hit, time: u32) {
        let t = &self.targets[i];
        if t.fraction <= 0. {
            return;
        }
        if self.human.is_some() {
            self.incoming.push(hit);
            return;
        }
        if let Err(e) = self.apply_damage(damage, i, hit, time, damage.armour.kinds[hit.slot]) {
            eprintln!("practice damage: {e}");
        }
    }
    pub(crate) fn environment_damage(
        &mut self,
        damage: &Damage,
        i: usize,
        amount: f32,
        kind: f32,
        time: u32,
    ) -> Result<(), String> {
        let hit = crate::combat::Hit {
            slot: crate::settings::shield::GROUND,
            owner: Some(i),
            amount,
            point: self.targets[i].center,
            momentum: V::default(),
        };
        self.apply_damage(damage, i, hit, time, kind)
    }
    fn apply_damage(
        &mut self,
        damage: &Damage,
        i: usize,
        hit: crate::combat::Hit,
        time: u32,
        kind: f32,
    ) -> Result<(), String> {
        let t = &self.targets[i];
        if t.fraction <= 0. {
            return Ok(());
        }
        let health = damage.profiles[t.armour].health;
        let amount =
            damage.practice_hit(self, i, t.armour, t.fraction * health, hit, (time, kind))?;
        if amount > 0. {
            let t = &mut self.targets[i];
            if hit.owner.is_none() {
                t.local_hit = Some(kind);
            }
            t.fraction = (t.fraction - amount / health).max(0.);
            if t.fraction == 0. {
                t.death = Some((kind, hit.owner));
                t.death_point = Some(hit.point);
            }
            t.flash = 1.;
            self.last = Some((i, amount));
        }
        Ok(())
    }
    pub(crate) fn facing(&self, index: usize) -> V {
        let [cos, sin] = self.targets[index].facing;
        V(sin, cos, 0.)
    }
    pub(crate) fn take_local_hit(&mut self, index: usize) -> Option<f32> {
        self.targets.get_mut(index)?.local_hit.take()
    }
    pub fn damage_level(&self, d: &Damage, i: usize) -> Option<f32> {
        let t = self.targets.get(i)?;
        (t.fraction > 0.).then_some((1. - t.fraction) * d.profiles[t.armour].health)
    }
    pub fn repair(&mut self, d: &Damage, i: usize, amount: f32) -> Option<f32> {
        let t = self.targets.get_mut(i)?;
        if t.fraction <= 0. || t.fraction >= 1. {
            return None;
        }
        t.fraction = (t.fraction + amount / d.profiles[t.armour].health).min(1.);
        Some(t.fraction)
    }
    pub fn jetting(&self, i: usize) -> bool {
        self.targets[i].jetting
    }
    pub(crate) fn damage_fraction(&self, i: usize) -> f32 {
        1. - self.targets[i].fraction
    }
    pub(crate) fn change_weapon(&mut self, i: usize, weapon: (Weapon, u32)) {
        self.targets[i].bought = Some(weapon);
        self.targets[i].fire_flash = None;
    }
    pub(crate) fn repair_pose(&mut self, i: usize, pose: Option<(V, Option<V>)>) {
        self.targets[i].repair = pose;
    }
    pub(crate) fn track_repairs(&mut self, dt: f32, seconds: f32) {
        for i in 0..self.targets.len() {
            let t = &self.targets[i];
            if let Some((point, _)) = t.repair.filter(|_| t.fraction > 0.) {
                let offset = point - t.center;
                if let Some((tip, _)) = self.track(i, offset, seconds, dt, false) {
                    self.track(i, point - tip, seconds, dt, true);
                }
            }
        }
    }
    pub(crate) fn repair_power(&self, i: usize) -> Option<f32> {
        let t = self.targets.get(i)?;
        (t.pack == Some(crate::settings::Pack::Repair) && t.death.is_none())
            .then_some(t.power.level)
    }
    pub(crate) fn drain_repair(&mut self, i: usize, cost: f32) {
        let power = &mut self.targets[i].power;
        power.level = (power.level - cost).max(0.);
    }
    pub fn energy_fraction(&self, i: usize) -> f32 {
        self.targets[i].power.fraction()
    }
    pub fn shield_flash(&mut self, i: usize) {
        self.targets[i].flash = 1.;
    }
    pub(crate) fn equipment(&self, i: usize) -> (Weapon, Option<u32>) {
        let t = &self.targets[i];
        t.bought
            .map_or((crate::combat::TARGET_WEAPONS[t.armour], None), |(w, n)| {
                (w, Some(n))
            })
    }
    pub(crate) fn restore_range_kits(&mut self, settings: &crate::settings::Settings) {
        for i in 0..self.targets.len() {
            self.equip_runner(i, self.targets[i].range_armour, None, None, settings)
                .expect("placed target has a valid armour profile and no pack");
        }
    }
    pub(crate) fn equip_runner(
        &mut self,
        i: usize,
        armor: usize,
        bought: Option<(Weapon, u32)>,
        pack: Option<crate::settings::Pack>,
        settings: &crate::settings::Settings,
    ) -> Result<(), String> {
        let t = self.targets.get_mut(i).ok_or("absent practice client")?;
        let profile = settings
            .damage
            .profiles
            .get(armor)
            .ok_or("bad practice armour")?;
        let mut recharge = crate::settings::energy::Recharge::new(profile.recharge);
        if pack == Some(crate::settings::Pack::Energy) {
            recharge.change(
                settings
                    .energy_pack
                    .as_ref()
                    .ok_or("missing energy pack script")?,
                true,
                profile.recharge,
                t.power.level,
            )?;
        }
        t.bought = bought;
        t.repair = None;
        t.pack = pack;
        let level = t.power.level.min(profile.capacity);
        t.power = crate::settings::elf::Power::new(profile.capacity, recharge.rate);
        t.power.level = level;
        if armor != t.armour {
            let half = profile.size * 0.5;
            t.center = t.center + UP * (half.2 - t.half.2);
            t.home = t.home + UP * (half.2 - t.half.2);
            t.half = half;
            t.armour = armor;
            t.braking = profile.braking;
            t.movement = profile.movement;
            t.gravity = profile.gravity;
            t.pose.count = 0;
        }
        Ok(())
    }
    pub fn power(&mut self, i: usize) -> (&mut crate::settings::elf::Power, V, bool) {
        let t = &mut self.targets[i];
        (&mut t.power, t.center, t.fraction <= 0.)
    }
    pub fn apply_impulse(&mut self, damage: &Damage, i: usize, impulse: V) {
        if self.human.is_some() {
            self.impulse = self.impulse + impulse;
            return;
        }
        let t = &mut self.targets[i];
        t.recoil = t.recoil + impulse * (1. / damage.profiles[t.armour].mass);
    }
    pub fn orientation(&self, i: usize) -> (V, V) {
        let t = &self.targets[i];
        let [c, s] = t
            .turn
            .filter(|_| t.pose.count > 0)
            .map_or(t.facing, |turn| [turn.hips.cos(), turn.hips.sin()]);
        (t.center, V(-s, c, 0.))
    }
    pub(crate) fn death_location(&self, damage: &Damage, i: usize) -> String {
        let t = &self.targets[i];
        let Some(point) = t.death_point else {
            return String::new();
        };
        let (center, aim) = self.orientation(i);
        damage.profiles[t.armour].location(point - center + UP * t.half.2, aim, 2. * t.half.2)
    }
    pub fn head_hit(&self, damage: &Damage, index: usize, point: V) -> bool {
        let t = &self.targets[index];
        point.2 >= t.center.2 + t.half.2 * (2. * damage.profiles[t.armour].head - 1.)
    }
    pub fn live_boxes(&self) -> impl Iterator<Item = (usize, V, V)> + '_ {
        self.targets
            .iter()
            .enumerate()
            .filter(|(_, t)| t.fraction > 0.)
            .map(|(i, t)| (i, t.center, t.half))
    }
    #[cfg(test)]
    pub fn bullet(&mut self, damage: &Damage, i: usize) {
        self.hit(
            damage,
            i,
            crate::combat::Hit {
                slot: Weapon::Chain as usize,
                owner: None,
                amount: damage.bullet,
                point: self.targets[i].center,
                momentum: V::default(),
            },
            0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twist_leads_hips_and_reversing_does_not_flip_the_body() {
        use std::f32::consts::{FRAC_PI_2, PI};
        let mut turn = Turn::start([1., 0.]);
        for _ in 0..60 {
            let next = turn.follow(FRAC_PI_2, 0., V(0., 7., 0.), 0.008);
            assert!((next.hips - turn.hips).abs() <= 0.031);
            assert!((next.yaw - turn.yaw).abs() <= 0.045);
            turn = next;
        }
        assert!((turn.yaw - FRAC_PI_2).abs() < 0.001);
        assert!((turn.hips.to_degrees() - 20.).abs() < 0.001);
        let reverse = turn.follow(FRAC_PI_2, 0., V(0., -7., 0.), 0.008);
        assert!((reverse.hips - turn.hips).abs() < 0.001);
        let wrapped = Turn::start([-1., 0.]).follow(-PI + 0.02, 0., V::default(), 0.008);
        assert!((wrapped.yaw - PI - 0.02).abs() < 0.001);
    }

    fn floor() -> World {
        let mut w = World::empty();
        w.insert(V(-40., -10., 0.), V(40., -10., 0.), V(0., 50., 0.));
        w
    }
    fn place(range: &mut Range, w: &World, d: &Damage, y: f32, kind: usize) -> bool {
        range.place(w, d, V(0., y, 8.), UP * -1., kind)
    }

    #[test]
    fn respawning_a_runner_preserves_other_slots() {
        let mut r = Range::default();
        let damage = Damage::fixture();
        let profile = damage.profiles[0];
        let spawn = |r: &mut Range, i, y, team| r.spawn_bot(i, profile, V(0., y, 0.), 0., team);
        assert!(spawn(&mut r, 1, 8., 3).is_err());
        spawn(&mut r, 0, 5., 2).unwrap();
        spawn(&mut r, 1, 8., 3).unwrap();
        r.start_match();
        let goal = Some((V(4., 2., 0.), 1.));
        r.runner_goal(1, goal);
        r.runner_goal(0, Some((V(2., 4., 0.), 0.5)));
        r.aim_targets[1] = AimTarget::Peer(0);
        r.whiteout[1] = 0.25;
        let other = r.targets[1].center;
        assert!(spawn(&mut r, 0, 10., 2).is_err());
        r.targets[0].death = Some((1., Some(1)));
        r.whiteout[0] = 0.5;
        r.aim_targets[0] = AimTarget::Peer(1);
        spawn(&mut r, 0, 10., 2).unwrap();
        assert_eq!(r.live_ids().collect::<Vec<_>>(), [0, 1]);
        assert_eq!(r.targets[0].goal, None);
        assert_eq!(r.aim_targets[0], AimTarget::Hold);
        assert_eq!(r.whiteout[0], 0.);
        assert_eq!(r.targets[1].center, other);
        assert_eq!(r.targets[1].goal, goal);
        assert_eq!(r.aim_targets[1], AimTarget::Peer(0));
        assert_eq!(r.whiteout[1], 0.25);
        assert_eq!(r.team(Some(1)), 3);
    }

    #[test]
    fn placement_preserves_teams_through_range_reset() {
        let mut r = Range::default();
        let d = Damage::fixture();
        let world = floor();
        assert!(place(&mut r, &world, &d, 5., 0));
        assert!(r.place_on_team(&world, &d, V(0., 10., 8.), UP * -1., 0, r.team(None)));
        r.reset();
        assert_eq!(r.team(Some(1)), r.team(None));
        assert_ne!(r.team(Some(0)), r.team(None));
        assert_eq!(r.frame().friendly, 2);
        r.targets[0].fraction = 0.;
        assert_eq!(r.frame().friendly, 1);
    }

    #[test]
    fn movement_updates_shot_contacts_and_resets_to_home() {
        let w = floor();
        let mut r = Range::default();
        assert!(place(&mut r, &w, &Damage::fixture(), 5., 0));
        let home = r.targets[0].center;
        let phase = r.frame().instances[0][11];
        r.tick(&w, 0.008);
        assert_eq!(r.frame().travel[0], -1.);
        for distance in [1., 3.8] {
            r.cycle_motion();
            for _ in 0..50 {
                r.tick(&w, 0.008);
            }
            assert_eq!(r.frame().instances[0][11], phase);
            assert!((r.frame().travel[0] - distance).abs() < 0.001);
            assert!((r.targets[0].center.0.abs() - distance).abs() < 0.001);
        }
        let x = r.targets[0].center.0;
        let ray = V(0., 10., 0.);
        assert!(r.cast(&w, UP, ray).is_none());
        assert_eq!(r.cast(&w, V(x, 0., 1.), ray).unwrap().target, Some(0));
        r.cycle_motion();
        r.tick(&w, 0.008);
        assert_eq!(r.frame().travel[0], -1.);
        assert_eq!(r.targets[0].center.0, x);
        r.reset();
        assert_eq!(r.targets[0].center, home);
    }

    #[test]
    fn practice_objective_runs_beyond_lane_and_stops_at_destination_or_wall() {
        for wall in [true, false] {
            let mut w = floor();
            let mut range = Range::default();
            assert!(place(&mut range, &w, &Damage::fixture(), 5., 0));
            for _ in 0..3 {
                range.cycle_practice(true);
            }
            if wall {
                w.insert(V(-5., 10., 0.), V(5., 10., 0.), V(0., 10., 6.));
            }
            range.follow_goals(|_| Some((V(0., 20., 0.), 0.25)));
            for _ in 0..400 {
                range.tick(&w, 0.008);
            }
            let t = &range.targets[0];
            assert!(!t.moving);
            if wall {
                assert!((9.0..10.).contains(&t.center.1));
            } else {
                assert!((19.75..=20.).contains(&t.center.1));
            }
            range.cycle_practice(true);
            assert_eq!(range.objective_mode(), Objectives::Defence);
            range.cycle_practice(true);
            assert_eq!(range.objective_mode(), Objectives::Match);
            range.cycle_practice(true);
            assert_eq!(range.mode, 0);
            assert!(range.targets[0].goal.is_none());
        }
    }
    #[test]
    fn runners_pause_and_reverse_at_lane_ends_walls_and_gaps() {
        for (y, limit, wall) in [(5., 8., false), (5., 1.5, true), (47., 2., false)] {
            let mut w = floor();
            let mut r = Range::default();
            assert!(place(&mut r, &w, &Damage::fixture(), y, 0));
            if wall {
                let x = r.targets[0].lane.0 * 2.;
                w.insert(V(x, 0., 0.), V(x, 10., 0.), V(x, 5., 5.));
            }
            r.cycle_motion();
            r.cycle_motion();
            for _ in 0..150 {
                r.tick(&w, 0.008);
                if r.targets[0].pause > 0. {
                    break;
                }
            }
            let edge = r.targets[0].center.0.abs();
            assert!((edge - limit).abs() < 0.06);
            assert_eq!(r.frame().travel[0], -1.);
            for _ in 0..50 {
                r.tick(&w, 0.008);
            }
            assert!(r.targets[0].center.0.abs() < edge);
            assert!(r.frame().travel[0] > edge);
        }
    }

    #[test]
    fn nearest_alive_box_blocks_a_swept_shot() {
        let w = floor();
        let d = Damage::fixture();
        let mut r = Range::default();
        assert!(place(&mut r, &w, &d, 10., 0));
        assert!(place(&mut r, &w, &d, 5., 1));
        assert!(!place(&mut r, &w, &d, 5., 2));
        assert!(r.cast(&w, V(1., 0., 1.), V(0., 20., 0.)).is_none());
        let ray = V(0., 20., 0.);
        let hit = r.cast(&w, UP, ray).unwrap();
        assert_eq!(hit.target, Some(1));
        assert_eq!(hit.normal, V(0., -1., 0.));
        assert!((hit.point.1 - 4.5).abs() < 0.001);
        for _ in 0..4 {
            r.bullet(&d, 1);
        }
        assert_eq!(r.frame().count, 1);
        assert_eq!(r.cast(&w, UP, ray).unwrap().target, Some(0));
        r.reset();
        assert_eq!(r.frame().count, 2);
        assert_eq!(r.frame().last_class, 0);
    }

    #[test]
    fn wall_blocks_bullet_and_blast_and_radius_excludes_far_target() {
        let mut w = floor();
        let d = Damage::fixture();
        let mut r = Range::default();
        for y in [4., 8., 24.] {
            assert!(place(&mut r, &w, &d, y, 0));
        }
        w.insert(V(-4., 6., 0.), V(4., 6., 0.), V(0., 6., 5.));
        assert!(r
            .cast(&w, V(0., 5., 1.), V(0., 5., 0.))
            .unwrap()
            .target
            .is_none());
        let mut c = crate::combat::Combat::default();
        c.range = r;
        c.test_blast(
            &w,
            Weapon::Disc,
            UP,
            crate::settings::Blast {
                radius: 10.,
                damage: 0.25,
                kick: 0.,
            },
        );
        let r = c.range;
        assert_eq!(
            r.frame().instances[..3]
                .iter()
                .map(|b| b[3])
                .collect::<Vec<_>>(),
            [0.75, 1., 1.]
        );
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn armour_and_projectile_blast_callbacks() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let d = &settings.damage;
        assert_eq!(d.bullet, 0.0825);
        assert_eq!(d.profiles.map(|p| p.health), [0.66, 1.1, 1.32]);
        assert_eq!(
            d.profiles.map(|p| p.scale),
            [
                [1., 1.2, 1.2, 1.3, 1., 1.3, 1.12, 0.75, 1., 1.],
                [0.8, 1., 1., 1., 0.65, 1., 1.1, 0.75, 1., 0.8],
                [0.6, 0.6, 0.8, 0.7, 0.4, 0.7, 0.67, 0.75, 1., 0.6]
            ]
        );
        assert_eq!(d.profiles[2].size, V(1.63, 1.63, 2.6));
        let w = floor();
        for kind in 0..3 {
            let mut r = Range::default();
            assert!(place(&mut r, &w, d, 10., kind));
            r.bullet(d, 0);
            assert!(r.take_local_hit(0).is_some());
            assert!(r.take_local_hit(0).is_none());
            assert_eq!(r.frame().last_damage, 0.0825 * d.profiles[kind].scale[1]);
            for (weapon, blast) in [
                (Weapon::Disc, settings.tuning.disc),
                (Weapon::Grenade, settings.tuning.grenade),
                (Weapon::Mortar, settings.tuning.mortar),
                (Weapon::Plasma, settings.tuning.plasma),
            ] {
                r.reset();
                let offset = d.profiles[kind].size.1 * 0.5 + blast.radius * 0.5;
                let mut c = crate::combat::Combat::new(Default::default(), settings.clone());
                c.range = r;
                c.test_blast(&w, weapon, V(0., 10. - offset, 1.), blast);
                r = c.range;
                let expected = 0.56 * blast.damage * d.profiles[kind].scale[weapon as usize];
                assert!((r.frame().last_damage - expected).abs() < 1e-5);
            }
        }
    }
}
