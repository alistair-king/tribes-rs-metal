// Local prototype only. Script values are from LightMaleHumanArmor in
// scripts/player.cs. Native force integration and network prediction are unknown.
pub use crate::settings::equipment::{BackpackPanel, WeaponPanel};
mod human;
mod packs;
mod replay;
pub use human::HumanMatch;
pub(crate) use packs::Drop as LooseItem;
pub(crate) mod repair;
mod vehicle;
use crate::{
    collision::{World, UP, V},
    script::Faults,
    settings::{ground::Surface, Settings},
    shape::armour::{blend, Motion, Playback},
    station::Service,
    Mesh, Terrain,
};
pub use packs::DeployError;

// Four solver steps per provisional 32 ms energy interval. Neither value
// establishes a server tick. Keep display time out of the dynamics.
const STEP: f64 = 0.008;
pub(crate) const DT: f32 = STEP as f32;
pub(crate) const ENERGY_INTERVAL: f32 = 0.032;
pub(crate) const EYE: f32 = 1.95;

#[derive(Default, Clone, Copy)]
pub struct Input {
    pub yaw: f32,
    pub pitch: f32,
    pub fire: bool,
    pub select: Option<crate::combat::Weapon>,
    pub forward: f32,
    pub right: f32,
    pub jump: bool,
    pub jet: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct State {
    pub eye: [f32; 3],
    pub combat: crate::combat::Status,
    pub velocity: [f32; 3],
    pub energy: f32,
    pub grounded: bool,
    pub jetting: bool,
}

#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub struct GroundAudio {
    pub steps: u32,   // zero-based left/right pair
    pub landing: u32, // one-based triggers, zero for silence
    pub splash: u32,
    pub rooms: [f32; 2],   // stone room, auditorium
    pub immersion: f32,    // head below water, with a short transition
    pub ambient_slot: u32, // one-based map clip, zero is silent
    pub ambient_gain: f32,
    pub breath: f32, // local loop gain, zero stops playback
}

struct ListenerRoom {
    bounds: crate::interior::Room,
    effects: [f32; 2],
    ambient: Option<(u32, f32)>,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CtfTeam {
    #[default]
    One = 1,
    Two = 2,
}
impl CtfTeam {
    pub(crate) fn opponent(self) -> u8 {
        match self {
            Self::One => 2,
            Self::Two => 1,
        }
    }
}

#[derive(Default)]
struct RepairTool {
    session: repair::Session,

    held: bool,
    frame: RepairFrame,
    open: f32,
    spin: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct RepairFrame {
    // 1..8 generators, 9 motion sensor, 10 pulse sensor, 11 practice, -1 self, 0 idle.
    pub target: i32,
    pub distance: f32,
    pub fraction: f32,
}

#[repr(C)]
#[derive(Default)]
pub struct ChaseView {
    pub camera: [f32; 3],
    pub reticle_drop: f32,
    pub tilt: f32,
    pub beam: [[f32; 4]; 2],
    pub body: [f32; 12],
    pub pose: crate::TargetPose,
    /// Two animated nozzle frames. Layout matches JetDraw in terrain.metal.
    pub jets: [[[f32; 4]; 11]; 2],
}

pub(crate) type JetFrames = [[[f32; 4]; 11]; 2];
#[derive(Debug, Default)]
pub(crate) struct Exhaust {
    pub feet: V,
    pub velocity: V,
    pub facing: [f32; 2],
    pub jet_time: f32,
    pub jet_release: f32,
}
impl Exhaust {
    pub fn draw(
        &self,
        j: &crate::settings::jet::Jet,
        rig: &crate::shape::armour::AimRig,
        pose: &crate::TargetPose,
    ) -> JetFrames {
        if self.jet_time <= 0. || self.jet_release >= j.release_duration() {
            return Default::default();
        }
        let V(vx, vy, vz) = self.velocity;
        let V(x, y, z) = self.feet;
        let [c, neg_s] = self.facing;
        let s = -neg_s;
        let mut jets = JetFrames::default();
        for (i, slot) in rig.nozzles.iter().enumerate() {
            let Some(slot) = slot else { continue };
            let bone = pose.bones[*slot];
            let [a, b, d] = crate::shape::rotate(bone[..4].try_into().unwrap(), [0., 1., 0.]);
            let origin = V(
                x + c * bone[4] + s * bone[5],
                y - s * bone[4] + c * bone[5],
                z + bone[6],
            );
            let axis = V(c * a + s * b, -s * a + c * b, d);
            let jet = &mut jets[i];
            jet[0] = [origin.0, origin.1, origin.2, (j.life / j.period).ceil()];
            jet[1] = [axis.0, axis.1, axis.2, self.jet_time + self.jet_release];
            jet[2] = [vx, vy, vz, self.jet_release];
            jet[3] = [j.period, j.life, j.sizes[0], j.sizes[1]];
            jet[4] = j.spray;
            jet[5..7].copy_from_slice(&j.colors);
            if let Some(effect) = &j.plume {
                let heat = ((self.jet_time / effect.rise).min(1.) - self.jet_release / effect.fall)
                    .max(0.);
                jet[7] = effect.shape;
                jet[8..10].copy_from_slice(&effect.colors);
                // Apply the authored rearward clearance in player space.
                jet[10] = [heat, -s * effect.offset, -c * effect.offset, 0.];
            }
            jet[10][3] = i as f32;
        }

        jets
    }
}

#[derive(Default)]
struct Body {
    pos: V,
    velocity: V,
    support: Option<(V, Surface)>,
    pending_jump: bool,
    jetting: bool,
    exhausted: bool,
}
fn station_position(
    world: &World,
    origin: V,
    lift: f32,
    velocity: &mut V,
) -> (V, Option<(V, Surface)>) {
    // The script centres above the pad. Settle on its collision
    // surface before locking movement, even for airborne entries.
    let center = origin + UP * lift;
    let mut feet = world.cast(center, origin - center).unwrap_or(origin) - UP * 0.001;
    let support = world.resolve(&mut feet, velocity);
    // Keep the exact scripted XY even on the bevelled centre cap.
    (V(origin.0, origin.1, feet.2), support)
}
impl Body {
    fn step(
        &mut self,
        world: &World,
        combat: &mut crate::combat::Combat,
        input: Input,
        (liquid_density, viscosity): (f32, f32),
        audio: &mut GroundAudio,
    ) {
        let (sin, cos) = input.yaw.sin_cos();
        let forward = V(sin, cos, 0.);
        let right = V(cos, -sin, 0.);
        let mut a = combat.settings.tuning.armour;
        let mut gravity = combat.settings.tuning.gravity;
        let mut v = self.velocity;
        let mut vertical = 1.;
        // Approximate immersion from feet to eye. Apply fluid resistance
        // before traction so a grounded player can still reach walking speed.
        let coverage = (combat.water.depth(self.pos) / combat.eye_height()).min(1.);
        if coverage > 0. {
            let wet = a.underwater;
            let blend = |dry: f32, submerged: f32| dry + coverage * (submerged - dry);
            a.forward = blend(a.forward, wet.forward);
            a.backward = blend(a.backward, wet.backward);
            a.side = blend(a.side, wet.side);
            a.jet = blend(a.jet, wet.jet);
            a.drain = blend(a.drain, wet.drain);
            vertical = blend(1., wet.vertical);
            gravity *= 1. - coverage * liquid_density / wet.density;
            v = v * (-coverage * viscosity * wet.drag * DT).exp();
        }
        let axes = V(input.forward, input.right, 0.).limited(1.);
        let wish = forward * axes.0 + right * axes.1;
        let jump = std::mem::take(&mut self.pending_jump);
        if let Some((n, _)) = self.support {
            if jump && n.2 >= a.jump_angle.to_radians().cos() {
                v = v + UP * a.jump;
            } else if !input.jump && n.2 >= a.run_angle.to_radians().cos() {
                let speed = if axes.0 >= 0. { a.forward } else { a.backward };
                let target = forward * (speed * axes.0) + right * (a.side * axes.1);
                let tangent = target.planar(n);
                let goal = tangent * (target.length() / tangent.length().max(0.001));
                v = v + (goal - v).limited(a.run * DT);
                // Ground traction cancels gravity along a walkable face.
                v = v + UP.planar(n) * (gravity * DT);
            }
        }
        v = v - UP * (gravity * DT);
        if !input.jet {
            self.exhausted = false;
        }
        self.jetting = input.jet && !self.exhausted && combat.energy >= a.min_jet;
        if self.jetting {
            // Reserve lift when taking off. At 80% horizontal thrust from
            // rest the remaining vertical component cannot overcome gravity.
            let tilt = if v.2 < 2. { a.tilt.min(0.5) } else { a.tilt };
            let lateral = wish * (tilt * (1. - v.dot(wish) / a.jet_speed).clamp(0., 1.));
            let thrust = lateral + UP * (vertical * (1. - lateral.dot(lateral)).sqrt());
            v = v + thrust * (a.jet * DT);
            combat.energy = (combat.energy - a.drain * DT / ENERGY_INTERVAL).max(0.);
            if combat.energy < a.min_jet {
                self.exhausted = true;
            }
        } else {
            combat.energy =
                (combat.energy + combat.recharge.rate * DT / ENERGY_INTERVAL).min(a.capacity);
        }
        combat.energy =
            (combat.energy + combat.elf_modifier * DT / ENERGY_INTERVAL).clamp(0., a.capacity);
        combat.advance_pack(DT, None);
        let horizontal = V(v.0, v.1, 0.);
        let speed = horizontal.length();
        let max = (speed - (speed - a.horiz_resist).max(0.) * a.horiz_factor * DT).min(a.horiz_max);
        v = horizontal.limited(max)
            + UP * (v.2 - (v.2 - a.up_resist).max(0.) * a.up_factor * DT).clamp(-100., a.up_max);
        // Bound travel between contacts even during high-speed dives.
        let steps = (v.length() * DT / 0.2).ceil().max(1.) as usize;
        let airborne = self.support.is_none();
        self.support = None;
        for _ in 0..steps {
            let was_wet = combat.water.submerged(self.pos);
            self.pos = self.pos + v * (DT / steps as f32);
            let before = v;
            self.support = world.resolve(&mut self.pos, &mut v);
            let impact = (before - v).length();
            let wet = combat.water.submerged(self.pos);
            if was_wet != wet {
                let cue = combat.settings.ground.crossing(was_wet, wet, before.2);
                if cue != 0 {
                    audio.splash = cue;
                }
            }
            if let Some((_, surface)) = self.support.filter(|_| airborne && impact > 5.) {
                combat.status.events |= crate::combat::LAND;
                if !wet {
                    audio.landing = surface as u32 + 1;
                }
            }
            if impact > a.impact {
                combat.ground_impact(self.pos, before - v, impact - a.impact);
            }
        }

        self.velocity = v;
    }
}

#[derive(Default)]
struct ObserverInput {
    buttons: u8,
    consumed_buttons: u8,
}
impl ObserverInput {
    // Torque camera trigger indices for fire, jump and jet. Capture transitions
    // at input rate so a tap between simulation ticks reaches the observer.
    fn update(&mut self, combat: &mut crate::combat::Combat, input: &mut Input) {
        let buttons =
            u8::from(input.fire) | (u8::from(input.jump) << 2) | (u8::from(input.jet) << 3);
        let changed = self.buttons ^ buttons;
        self.buttons = buttons;
        if combat.status.health <= 0. {
            for index in [0, 2, 3] {
                let bit = 1 << index;
                if changed & bit != 0 {
                    if let Err(e) = combat.observer_trigger(index, buttons & bit != 0) {
                        eprintln!("observer trigger: {e}")
                    }
                }
            }
            self.consumed_buttons = buttons;
        }
        self.consumed_buttons &= buttons;
        input.fire &= self.consumed_buttons & 1 == 0;
        input.jump &= self.consumed_buttons & 4 == 0;
        input.jet &= self.consumed_buttons & 8 == 0;
    }
}

#[derive(Default)]
struct Animation {
    facing: f32,
    playback: Playback,
    previous_pose: Playback,
    aim_weight: f32,
    unsupported_time: f32,
    jet_time: f32,
    jet_release: f32,
}
struct AnimationState {
    velocity: V,
    supported: bool,
    jetting: bool,
    station: bool,
    repair: bool,
    takeoff: bool,
    landing: bool,
}
impl Animation {
    fn pose(&self, rig: &crate::shape::armour::AimRig, pitch: f32) -> crate::TargetPose {
        let mut pose = rig.player_pose(self.playback, pitch, self.aim_weight);
        let t = (self.playback.seconds / 0.1).min(1.);
        if t < 1. && self.previous_pose.motion != self.playback.motion {
            let from = rig.player_pose(self.previous_pose, pitch, self.aim_weight);
            for (i, bone) in pose.bones[..pose.count as usize].iter_mut().enumerate() {
                *bone = blend(from.bones[i], *bone, t * t * (3. - 2. * t));
            }
        }
        pose
    }
    fn advance(&mut self, combat: &crate::combat::Combat, input: Input, state: AnimationState) {
        if combat.status.health <= 0. {
            return;
        }
        self.facing = input.yaw;
        let AnimationState {
            takeoff, landing, ..
        } = state;
        let v = state.velocity;
        let speed = v.0.hypot(v.1);
        let active = self.playback.motion;
        if state.jetting {
            if self.jet_release > 0. {
                self.jet_time = 0.;
            }
            self.jet_time += DT;
            self.jet_release = 0.;
        } else if self.jet_time > 0. {
            self.jet_release += DT;
            if let Some(jets) = &combat.settings.jets {
                let j = &jets[combat.player_profile];
                if self.jet_release >= j.release_duration() {
                    self.jet_time = 0.;
                }
            }
        }
        // Small terrain changes briefly break contact at running speed.
        // Keep the stride clock going without changing physical support.
        self.unsupported_time = if !state.supported {
            self.unsupported_time + DT
        } else {
            0.
        };
        let motion = if state.station && speed == 0. && state.supported {
            Motion::Idle
        } else if state.jetting {
            Motion::Jet
        } else if !state.supported {
            if takeoff && v.2 > 0. {
                if speed > 0.3 {
                    Motion::Jump
                } else {
                    Motion::StandJump
                }
            } else if (matches!(active, Motion::Jump | Motion::StandJump) && v.2 > 0.)
                || (matches!(active, Motion::Run | Motion::Ski) && self.unsupported_time < 0.1)
            {
                active
            } else {
                Motion::Fall
            }
        } else if input.jump && speed > 0.3 {
            Motion::Ski
        } else if landing
            || (active == Motion::Land
                && combat.range.rigs.as_ref().is_some_and(|r| {
                    self.playback.seconds < r[combat.player_profile].landing_duration()
                }))
        {
            Motion::Land
        } else if speed > 0.3 {
            Motion::Run
        } else {
            Motion::Idle
        };
        if motion != active {
            self.previous_pose = self.playback;
            self.playback = Playback {
                motion,
                ..Default::default()
            };
        }
        self.playback.seconds += DT;
        if motion == Motion::Run {
            let (s, c) = input.yaw.sin_cos();
            self.playback.velocity = [c * v.0 - s * v.1, s * v.0 + c * v.1];
            if let Some(rigs) = &combat.range.rigs {
                rigs[combat.player_profile].advance_stride(&mut self.playback, DT);
            }
        }
        let target = if input.fire || state.repair { 1. } else { 0. };
        self.aim_weight += (target - self.aim_weight).clamp(-DT * 5., DT * 12.);
    }
}
#[derive(Debug)]
pub struct BeaconFrame {
    pub point: [f32; 3],
    pub normal: [f32; 3],
    pub age: u64,
    pub friendly: bool,
    pub marker: bool,
}

pub struct Simulation {
    cluster: Option<crate::script::cluster::Cluster>,
    aim: Option<crate::script::cluster::aim::Aim>,
    chat: Option<crate::script::cluster::chat::Chat>,
    ctf: Option<crate::script::ctf::Live>,
    spawn_armour: crate::settings::Armour,
    direct_ctf: bool,
    paired_flags: Option<[[f32; 8]; 2]>,
    hunters: Option<crate::script::hunters::Live>,
    tr2: Option<crate::script::tr2::Live>,
    nexus_rigs: Vec<crate::shape::nexus::Rig>,
    deployment_tracks: Vec<(usize, Option<u32>, crate::shape::deploy::Track)>,
    animation: Animation,
    stations: crate::station::Stations,
    pack_seed: u32,
    preview: crate::settings::equipment::Preview,
    pending_deploy: Option<crate::settings::Pack>,
    deploy_requested: bool,
    throw_sound: bool,
    drop_serial: u32,
    dropped: Vec<packs::Drop>,
    loose: Vec<packs::Drop<crate::combat::Weapon>>,
    picked_up_pack: bool,
    pickup_notice: crate::settings::equipment::Notice,
    repair: RepairTool,
    observer: ObserverInput,
    wait_for_release: bool,
    launcher: Option<crate::shape::launcher::Tracks>,
    sensor_clips: Option<[crate::shape::sensor::Clip; 11]>,
    cockpit: vehicle::Cockpit,
    world: World,
    rooms: Vec<ListenerRoom>,
    ambient_paths: Vec<String>,
    rain: Option<(u32, f32)>,
    emitters: Vec<crate::environment::emitter::Emitter>,
    emitter_frames: Vec<crate::EmitterFrame>,
    outside_gain: f32,
    combat: crate::combat::Combat,
    spawn: V,
    spawn_yaw: Option<f32>,
    pos: V,
    last: V,
    velocity: V,
    support: Option<(V, Surface)>,
    ground_audio: GroundAudio,
    wake: crate::trail::PlayerWake,
    liquid_density: f32,
    viscosity: f32,
    accumulator: f64,
    jump_down: bool,
    pending_jump: bool,
    jetting: bool,

    exhausted: bool,
}

#[cfg(test)]
impl Simulation {
    pub(crate) fn combat(&self) -> &crate::combat::Combat {
        &self.combat
    }
    pub(crate) fn motion(&self) -> (V, V) {
        (self.pos, self.velocity)
    }
    pub(crate) fn ctf_live(&mut self) -> &mut crate::script::ctf::Live {
        self.ctf.as_mut().expect("CTF was removed")
    }
    pub(crate) fn hunters_live(&mut self) -> &mut crate::script::hunters::Live {
        self.hunters.as_mut().expect("Hunters was removed")
    }
    pub(crate) fn tr2_live(&mut self) -> &mut crate::script::tr2::Live {
        self.tr2.as_mut().expect("TR2 was removed")
    }
    /// Stand on a flag for one tick and return the HUD line.
    pub(crate) fn touch(&mut self, at: V) -> String {
        self.pos = at;
        self.ctf_tick();
        self.take_hud_notice().0
    }
    pub(crate) fn arm(&mut self, weapon: crate::combat::Weapon) {
        self.combat.arm(weapon);
    }
}

impl Simulation {
    pub fn append_vehicle_scene(
        &mut self,
        inv: &crate::Inventory,
        mesh: &mut Mesh,
        terrain: &Terrain,
    ) -> std::io::Result<()> {
        inv.append_shapes(mesh, &terrain.visuals)?;
        let mut stationary = Vec::new();
        let mut objects = Vec::new();
        let mut shapes = Vec::new();
        for (i, shape) in inv
            .vehicle_shapes(terrain, self.settings())?
            .into_iter()
            .enumerate()
        {
            if let Some(mounts) = self.combat.mounted_shapes(i) {
                shapes.push(shape);
                let root = objects.len();
                objects.push((i, None, None));
                for ((id, slot), shape) in mounts.objects.iter().copied().zip(&mounts.shapes) {
                    shapes.push(shape.clone());
                    objects.push((i, Some(id), Some((root, slot))));
                }
            } else {
                stationary.push((i, shape));
            }
        }
        let mut tracks = inv.append_deployments(mesh, &shapes)?;
        for (index, (_, _, parent)) in objects.iter().enumerate() {
            if let Some((root, slot)) = parent {
                let node = *tracks[*root]
                    .mounts
                    .get(slot)
                    .ok_or_else(|| crate::invalid("missing deployment mount"))?;
                tracks[index].parent = Some(node);
            }
        }
        let mut next = tracks.last().map_or(0, |t| t.end());
        for (i, shape) in stationary {
            let start = mesh.vertices.len();
            let guns = self.combat.mounted_guns(i, &shape)?;
            inv.append_shapes(mesh, std::iter::once(&shape).chain(&guns))?;
            let track = crate::shape::deploy::Track::stationary(next)?;
            for v in &mut mesh.vertices[start..] {
                v[7] = (2 + next) as f32;
            }
            next = track.end();
            tracks.push(track);
            objects.push((i, None, None));
        }
        if let Some(ctf) = &mut self.ctf {
            if let Some(config) = &self.combat.settings.station {
                inv.append_station_wrecks(mesh, &terrain.stations, &config.file)?;
            }
            next = ctf.bind_stands(inv, mesh, next)?;
            for (flag, skin) in ctf.models() {
                crate::shape::deploy::Track::stationary(next)?;
                let start = mesh.vertices.len();
                inv.append_flag(mesh, flag, skin)?;
                for v in &mut mesh.vertices[start..] {
                    v[7] = (next + 2) as f32;
                }
                next += 1;
            }
        }
        self.nexus_rigs.clear();
        for (component, shape) in &terrain.nexus {
            let rig = inv.bind_nexus(mesh, *component, shape, next)?;
            next = rig.end();
            self.nexus_rigs.push(rig);
        }
        if let Some(flag) = &terrain.flag {
            if terrain.pickups.len() > 256 {
                return Err(crate::invalid("too many stationary pickups"));
            }
            for (i, pickup) in terrain.pickups.iter().enumerate() {
                let start = mesh.vertices.len();
                inv.append_shapes(mesh, [pickup])?;
                for v in &mut mesh.vertices[start..] {
                    // Static visibility tags are separate from the rigid joint range.
                    v[7] = (128 + i) as f32;
                }
            }
            // The existing articulated mesh buffer also handles a rigid item.
            crate::shape::deploy::Track::stationary(next)?;
            let start = mesh.vertices.len();
            inv.append_shapes(mesh, [flag])?;
            if terrain.tr2.is_none() {
                inv.bind_flag_skins(mesh, start, &terrain.flag_skins)?;
            }
            let end = mesh.vertices.len();
            let count = if terrain.tr2.is_some() {
                1
            } else {
                crate::script::hunters::FLAG_SLOTS.min(120 - next)
            };
            for slot in 0..count {
                if slot != 0 {
                    mesh.vertices.extend_from_within(start..end);
                }
                let index = start + slot * (end - start);
                for v in &mut mesh.vertices[index..] {
                    v[7] = (next + slot + 2) as f32;
                }
            }
        }
        self.deployment_tracks = objects
            .into_iter()
            .zip(tracks)
            .map(|((i, id, _), track)| (i, id, track))
            .collect();
        Ok(())
    }
    pub fn nexus_layers(&self) -> [u32; 4] {
        self.hunters
            .as_ref()
            .and_then(|mode| {
                self.nexus_rigs
                    .iter()
                    .find_map(|rig| rig.image_layers(mode.nexus_time()))
            })
            .unwrap_or_default()
    }
    pub fn pickup_visibility(&self) -> [u32; 8] {
        self.hunters
            .as_ref()
            .map_or([0; 8], |mode| mode.pickup_visibility())
    }
    pub fn deployment_pose(&self, out: &mut [[f32; 8]; 120]) -> usize {
        self.scene_pose(out, &ChaseView::default())
    }
    pub fn scene_pose(&self, out: &mut [[f32; 8]; 120], view: &ChaseView) -> usize {
        let mut count = 0;
        for (i, id, track) in &self.deployment_tracks {
            let (ms, hidden, _) = self.combat.vehicle_motion(*i, *id);
            let cockpit = self.cockpit.mounted.as_ref().is_some_and(|r| r.index == *i);
            track.sample(ms, hidden || cockpit, out);
            if let Some((q, V(x, y, z))) = self.combat.flight_rotation(*i) {
                let key = &mut out[track.end() - 1];
                key[..4].copy_from_slice(&q);
                key[4..7].copy_from_slice(&[x, y, z]);
            }
            count = track.end();
        }
        // Apply script teleports after resolving joints. Unmounted devices
        // retain their last pose when the vehicle moves out of play.
        for (i, id, track) in &self.deployment_tracks {
            let (_, _, shift) = self.combat.vehicle_motion(*i, *id);
            if shift != V::default() {
                track.translate(out, shift);
            }
        }
        if let Some(ctf) = &self.ctf {
            let rig = self
                .combat
                .range
                .rigs
                .as_ref()
                .map(|r| &r[self.combat.player_profile]);
            count = ctf.stand_poses(out, count);
            for (i, default) in ctf.poses(&self.combat.range, rig, view).enumerate() {
                let pose = self
                    .paired_flags
                    .as_ref()
                    .and_then(|poses| poses.get(i))
                    .copied()
                    .unwrap_or(default);
                if let Some(key) = out.get_mut(count) {
                    *key = pose;
                    count += 1;
                }
            }
        }
        if let Some(mode) = &self.hunters {
            for rig in &self.nexus_rigs {
                mode.animate_nexus(rig, out);
                count = rig.end();
            }
            count += mode.flag_poses(&mut out[count..], &self.combat, view);
        }
        if let Some(live) = &self.tr2 {
            if let Some(key) = out.get_mut(count) {
                *key = self
                    .combat
                    .range
                    .rigs
                    .as_ref()
                    .and_then(|rigs| live.carried_pose(&rigs[self.combat.player_profile], view))
                    .unwrap_or_else(|| live.flag_pose());
                count += 1;
            }
        }
        count
    }
    pub fn vehicle_attachments(&self) -> impl Iterator<Item = &crate::Shape> {
        self.combat.attachments()
    }
    pub fn settings(&self) -> &Settings {
        &self.combat.settings
    }
    /// Build before appending non-solid foliage to the render mesh.
    pub fn new(terrain: &Terrain, structures: &Mesh, settings: Settings) -> Self {
        let mut sim = Self::from_world(World::new(terrain, structures, &settings.ground), settings);
        sim.tr2 = terrain.tr2.clone();
        sim.ctf = terrain.ctf.clone();
        if let Some(live) = &sim.ctf {
            live.install_turrets(&mut sim.combat);
            live.install_stations(&mut sim.combat, &mut sim.world, &terrain.stations);
            live.install_fixture_collision(&mut sim.world);
        }
        sim.cockpit.bodies = terrain
            .vehicles
            .iter()
            .map(|v| v.transform.clone())
            .collect();
        if let Err(e) = sim
            .combat
            .load_vehicles(terrain)
            .and_then(|_| sim.combat.deploy_vehicles(&sim.world, 0))
        {
            sim.combat.callback_error = true;
            eprintln!("Vehicle onAdd failed {e}");
        }
        sim.stations = crate::station::Stations::new(
            terrain,
            structures,
            sim.combat.settings.station.as_ref(),
        );
        sim.sync_station_power();
        sim.emitters = terrain.emitters.clone();
        sim.emitter_frames.resize(
            sim.emitters.len() + sim.ctf.iter().flat_map(|c| c.scene_paths()).count(),
            Default::default(),
        );
        let settings = &sim.combat.settings;
        for room in &structures.rooms {
            let effects = room
                .environment
                .as_deref()
                .and_then(|name| settings.indoor_effect(name));
            let ambient = room
                .profile
                .as_ref()
                .and_then(|name| settings.base_loops.get(name))
                .map(|(path, volume)| {
                    let paths = &mut sim.ambient_paths;
                    let index = paths.iter().position(|s| s == path).unwrap_or_else(|| {
                        paths.push(path.clone());
                        paths.len() - 1
                    });
                    ((index + 1) as u32, *volume)
                });
            if effects.is_some() || ambient.is_some() {
                sim.rooms.push(ListenerRoom {
                    bounds: room.clone(),
                    effects: effects.unwrap_or_default(),
                    ambient,
                });
            }
        }
        if let Some(mission) = &terrain.rain {
            if let Some((path, volume)) = settings
                .precipitation
                .get(&mission.block)
                .and_then(|data| data.audio.as_ref())
            {
                sim.ambient_paths.push(path.clone());
                sim.rain = Some((sim.ambient_paths.len() as u32, volume * mission.fraction));
            }
        }
        sim
    }

    pub fn emitter_paths(&self) -> impl Iterator<Item = &str> {
        self.emitters.iter().map(|source| source.path.as_str())
    }
    pub fn emitter_frames(&self) -> &[crate::EmitterFrame] {
        &self.emitter_frames[..self.emitters.len()]
    }
    /// Native audio appends powered devices after the mission AudioEmitter records.
    pub fn scene_emitter_paths(&self) -> impl Iterator<Item = &str> {
        self.emitter_paths()
            .chain(self.ctf.iter().flat_map(|c| c.scene_paths()))
    }
    pub fn scene_emitter_frames(&self) -> &[crate::EmitterFrame] {
        &self.emitter_frames
    }
    pub fn ambient_paths(&self) -> &[String] {
        &self.ambient_paths
    }

    pub fn has_rooms(&self) -> bool {
        !self.rooms.is_empty()
    }
    fn from_world(world: World, settings: Settings) -> Self {
        Self {
            world,
            cockpit: Default::default(),
            rooms: Vec::new(),
            ambient_paths: Vec::new(),
            rain: None,
            emitters: Vec::new(),
            emitter_frames: Vec::new(),
            outside_gain: 0.,
            launcher: None,
            sensor_clips: None,
            stations: Default::default(),
            pack_seed: 12345,
            preview: Default::default(),
            pending_deploy: None,
            deploy_requested: false,
            throw_sound: false,
            drop_serial: 0,
            dropped: Vec::new(),
            loose: Vec::new(),
            picked_up_pack: false,
            pickup_notice: Default::default(),
            repair: Default::default(),
            observer: Default::default(),
            wait_for_release: false,
            spawn_armour: settings.tuning.armour,
            direct_ctf: false,
            paired_flags: None,
            combat: crate::combat::Combat::new(Default::default(), settings),
            spawn: V::default(),
            spawn_yaw: None,
            pos: V::default(),
            last: V::default(),
            velocity: V::default(),
            support: None,
            deployment_tracks: Vec::new(),
            nexus_rigs: Vec::new(),
            cluster: None,
            aim: None,
            chat: None,
            hunters: None,
            tr2: None,
            ctf: None,
            animation: Default::default(),
            ground_audio: Default::default(),
            wake: Default::default(),
            liquid_density: 0.,
            viscosity: 0.,
            accumulator: 0.,
            jump_down: false,
            pending_jump: false,
            jetting: false,

            exhausted: false,
        }
    }
    pub fn set_launcher_animation(&mut self, arsenal: &crate::Arsenal) {
        self.launcher = Some(arsenal.animation.clone());
    }
    /// Player first, then the visible targets in draw order.
    pub fn launcher_poses(&self, view: &ChaseView) -> [[[f32; 8]; 3]; 13] {
        self.launcher
            .as_ref()
            .map_or([crate::shape::launcher::REST; 13], |a| {
                // A wall can force first person while Tab remains toggled.
                self.combat.launcher_poses(a, view.pose.count != 0)
            })
    }
    pub fn generator_fragments(&mut self) -> &[[f32; 12]] {
        self.combat.fragments.frame()
    }
    pub fn casings(&mut self) -> &[[f32; 12]] {
        self.combat
            .settings
            .casing
            .as_ref()
            .map_or(&[], |c| self.combat.casings.frame(c))
    }
    pub fn tracers(&self) -> [[f32; 8]; 51] {
        std::array::from_fn(|i| match i {
            32 => self.combat.beam.segment,
            33 => self.combat.elf.segment,
            34 => self.combat.designator.segment,
            35.. => self.combat.turret_beams.get(i - 35).map_or_else(
                || {
                    self.combat
                        .bolt_segment(i - 35 - self.combat.turret_beams.len())
                },
                |b| b.0,
            ),
            _ => self.combat.tracers[i].0,
        })
    }
    /// Team and world-space point of the current laser beacon.
    pub fn designation(&self) -> Option<(u32, [f32; 3])> {
        self.combat
            .designator
            .beacon
            .map(|(team, V(x, y, z))| (team, [x, y, z]))
    }
    pub fn elf_target(&self) -> (u32, f32) {
        (
            self.combat.elf.hit_sound(),
            self.combat
                .elf
                .target
                .map_or(-1., |i| self.combat.range.energy_fraction(i)),
        )
    }
    /// Static marks, smoke and sparks for the selected rendering pass.
    pub fn bullet_hits(&mut self, wet: bool) -> [&[[f32; 12]]; 3] {
        let Some(c) = &self.combat.settings.bullet_impact else {
            return [&[]; 3];
        };
        self.combat.bullet_hits[usize::from(wet)].frame(c, self.combat.water, wet)
    }
    /// Ground dust, smoke, debris trails and sparks, in draw order.
    pub fn land_grenade(&mut self) -> [&[[f32; 12]]; 4] {
        let Some(config) = &self.combat.settings.land_grenade else {
            return [&[]; 4];
        };
        self.combat.land_grenade.frame(config)
    }
    /// Dust, smoke, sparks and bubbles in the script's emitter order.
    pub fn submerged_grenade(&mut self) -> [&[[f32; 12]]; 4] {
        let Some(config) = &self.combat.settings.submerged_grenade else {
            return [&[]; 4];
        };
        let water = self.combat.water;
        let [dust, smoke, sparks, bubbles] = &mut self.combat.submerged_grenade;
        [
            dust.wet_frame(&config[0], water),
            smoke.wet_frame(&config[1], water),
            sparks.wet_frame(&config[2], water),
            bubbles.wet_frame(&config[3], water),
        ]
    }
    pub fn bolt_hits(&mut self) -> [&[[f32; 12]]; 2] {
        let Some(fx) = &self.combat.settings.shrike_burst else {
            return [&[]; 2];
        };
        self.combat
            .bolt_hits
            .each_mut()
            .map(|cloud| cloud.burst_frame(fx))
    }
    pub fn vehicle_smoke(&mut self) -> [&[[f32; 12]]; 2] {
        self.combat.vehicle_smoke()
    }
    pub fn mortar_bursts(&mut self) -> [&[[f32; 12]]; 4] {
        let Some(config) = &self.combat.settings.mortar_bursts else {
            return [&[]; 4];
        };
        let [smoke, crescents, bubbles, sparks] = &mut self.combat.mortar_bursts;
        [
            smoke.burst_frame(&config[0]),
            crescents.burst_frame(&config[1]),
            bubbles.wet_frame(&config[2], self.combat.water),
            sparks.wet_frame(&config[3], self.combat.water),
        ]
    }
    /// Trail bubbles, droplets, surface rings and mist, grouped by weapon.
    pub fn splash(&mut self, weapon: crate::combat::Weapon) -> [&[[f32; 12]]; 4] {
        let Some(entry) = self
            .combat
            .settings
            .water_entry
            .as_ref()
            .and_then(|a| a.get(weapon as usize))
        else {
            return [&[]; 4];
        };
        self.combat.splash[weapon as usize].frame(entry, self.combat.water)
    }
    pub fn player_splash(&mut self) -> [&[[f32; 12]]; 4] {
        let Some(config) = self.combat.settings.player_water.as_ref() else {
            return [&[]; 4];
        };
        self.wake.frame(config, self.combat.water)
    }
    pub fn hand_grenades(&self) -> impl Iterator<Item = [f32; 8]> + '_ {
        self.combat.grenades.instances(self.combat.water)
    }
    pub fn turret_waves(&self) -> &[[f32; 4]] {
        &self.combat.turret_waves
    }
    pub fn concussion_waves(&self) -> &[[f32; 4]] {
        &self.combat.grenades.waves
    }
    pub fn hand_grenade_bursts(&mut self) -> [&[[f32; 12]]; 7] {
        let Some(cfg) = &self.combat.settings.grenade else {
            return [&[]; 7];
        };
        let [a, b, c, d, e, f, g] = &mut self.combat.grenades.clouds;
        [
            a.burst_frame(&cfg.bursts[0]),
            b.burst_frame(&cfg.bursts[1]),
            c.burst_frame(&cfg.bursts[2]),
            d.burst_frame(&cfg.bursts[3]),
            e.burst_frame(&cfg.bursts[4]),
            f.burst_frame(&cfg.bursts[5]),
            g.burst_frame(&cfg.bursts[6]),
        ]
    }
    pub fn ctf_weapon_key(&mut self, key: u32) -> Result<Option<crate::combat::Weapon>, String> {
        if let Some(mode) = &mut self.hunters {
            return mode.weapon_input(&self.combat, key);
        }
        if !self.direct_ctf {
            return Ok(None);
        }
        self.ctf
            .as_mut()
            .ok_or("missing CTF session")?
            .weapon_input(&self.combat, key)
    }
    pub fn scripted_weapon_slots(&self) -> bool {
        self.direct_ctf || self.hunters.is_some()
    }
    pub fn toggle_score(&mut self) -> Result<(), String> {
        if self.hunters.as_ref().is_some_and(|m| m.results().is_some()) {
            let mode = self.hunters.as_mut().unwrap();
            if mode.editing() {
                return mode.chat_key(&self.combat, "\u{1b}");
            }
            mode.proceed()?;
            if mode.results().is_none() {
                let mut mode = self.hunters.take().unwrap();
                mode.replay();
                self.start_hunters(mode)?;
            }
            return Ok(());
        }
        if let Some(mode) = &mut self.hunters {
            return mode.toggle_score();
        }
        if let Some(ctf) = &mut self.ctf {
            ctf.toggle_score()?;
        }
        Ok(())
    }
    pub fn objectives(&self) -> [crate::script::ctf::Objective; 4] {
        self.ctf
            .as_ref()
            .map(|l| l.objectives(self.combat.range.team(None).into()))
            .unwrap_or_default()
    }
    pub fn debrief_hover(&mut self, p: [usize; 2]) {
        if let Some(mode) = &mut self.hunters {
            mode.hover(p);
        }
    }
    pub fn debrief_sound(&mut self) -> Option<(&[u8], f32)> {
        self.hunters.as_mut()?.button_sound()
    }
    pub fn debrief_click(&mut self, p: [usize; 2]) -> Result<(), String> {
        self.debrief_pointer(p, false)
    }
    pub fn debrief_pointer(&mut self, p: [usize; 2], drag: bool) -> Result<(), String> {
        if let Some(mode) = self.hunters.as_mut().filter(|m| m.results().is_some()) {
            if mode.debrief_chat() {
                if let Some(chat) = &mut self.chat {
                    chat.pointer(p, drag);
                }
            }
            mode.pointer(p, drag)?;
            if !drag && mode.click(p)? {
                self.toggle_score()?;
            }
        }
        Ok(())
    }
    pub fn match_closed(&self) -> bool {
        self.hunters
            .as_ref()
            .is_some_and(|mode| mode.match_closed())
    }
    pub fn message_key(&mut self, key: &str) -> Result<(), String> {
        if let Some(mode) = &mut self.hunters {
            if mode.results().is_some() {
                mode.chat_key(&self.combat, key)?;
            } else if let Some(chat) = &mut self.chat {
                if !chat.chat_input().1 && key.as_bytes().eq_ignore_ascii_case(&[chat.team_key()]) {
                    return Ok(());
                }
                if let Some(text) = chat.key(key)? {
                    mode.send_chat(&self.combat, text)?;
                }
            }
        } else if self.direct_ctf {
            if let (Some(mode), Some(chat)) = (&mut self.ctf, &mut self.chat) {
                if let Some(text) = chat.key(key)? {
                    mode.send_chat(0, chat.team_message(), text)?;
                }
            }
        }
        Ok(())
    }
    pub fn scroll_debrief(&mut self, point: [usize; 2], rows: isize) -> Result<(), String> {
        if let Some(mode) = self.hunters.as_mut().filter(|m| m.results().is_some()) {
            if !mode.debrief_chat() {
                return Ok(());
            }
            mode.scroll_results(point, rows)?;
            if let Some(chat) = &mut self.chat {
                chat.scroll_results(point, rows);
            }
        }
        Ok(())
    }
    pub fn continue_button(&self) -> Option<[u32; 4]> {
        self.hunters.as_ref()?.continue_button()
    }
    pub fn score_pixels(&self) -> Option<&[u8]> {
        if let Some(mode) = &self.hunters {
            return mode.score_pixels();
        }
        self.ctf.as_ref()?.score_pixels()
    }
    pub fn load_cluster(&mut self, inv: &crate::Inventory) -> Result<(), String> {
        self.cluster = Some(crate::script::cluster::Cluster::read(inv)?);
        self.aim = Some(crate::script::cluster::aim::Aim::read(inv)?);
        self.chat = Some(crate::script::cluster::chat::Chat::read(inv)?);
        Ok(())
    }
    pub fn team_chat_key(&self) -> u8 {
        self.chat
            .as_ref()
            .filter(|_| self.direct_ctf)
            .map_or(0, |chat| chat.team_key())
    }
    pub fn chat_input(&self) -> (u8, bool) {
        if self.direct_ctf || self.hunters.as_ref().is_some_and(|m| m.results().is_none()) {
            if let Some(chat) = &self.chat {
                return chat.chat_input();
            }
        }
        (0, false)
    }
    pub fn chat_action(&mut self, index: usize) -> Result<(), String> {
        if let Some(chat) = self.chat.as_mut() {
            chat.action(index)?;
        }
        Ok(())
    }
    pub fn voice_caption(
        &mut self,
        menu: &mut crate::script::ctf::voice::VoiceMenu,
    ) -> Result<(), String> {
        if let (Some(args), Some(ui), Some(chat)) = (
            menu.take_caption(),
            self.combat.settings.equipment.as_ref(),
            self.chat.as_mut(),
        ) {
            let notice = ui.radio_notice(&args)?;
            for (line, color) in notice.rows() {
                chat.push(line, color)?;
            }
        }
        Ok(())
    }
    pub fn replay_chat(
        &mut self,
        recording: &crate::network::recording::Recording,
        tick: usize,
        width: u32,
    ) -> Option<([u32; 4], &[u8])> {
        let chat = self.chat.as_mut()?;
        chat.replay(&recording.chat, tick).ok()?;
        Some(chat.draw(width))
    }
    pub fn chat_panel(&mut self, width: u32) -> Option<([u32; 4], &[u8])> {
        if self.continue_button().is_some() {
            if !self.hunters.as_ref()?.debrief_chat() {
                return None;
            }
            return Some(self.chat.as_mut()?.draw_results());
        }
        if !self.combat.visibility.visible("outerchathud") || width == 0 {
            return None;
        }
        Some(self.chat.as_mut()?.draw(width))
    }
    pub fn replay_objectives(
        &mut self,
        recording: &crate::network::recording::Recording,
        tick: usize,
    ) -> Option<([u32; 4], &[u8])> {
        self.ctf.as_mut()?.replay_panel(
            recording.viewer_team().unwrap_or_default() as u8,
            recording.team_scores(tick)?,
        )
    }
    pub fn replay_aim(
        &mut self,
        recording: &crate::network::recording::Recording,
        tick: usize,
    ) -> Option<([u32; 4], &[u8])> {
        let (id, frame) = recording.weapon.reticle(tick)?;
        let aim = self.aim.as_mut()?;
        // Replay replenishes ammunition to simulate shots. Its count isn't recorded.
        Some((
            aim.rect,
            aim.draw(id, frame.unwrap_or(aim.frame_visible), "")?,
        ))
    }
    pub fn aim_panel(&mut self) -> Option<([u32; 4], &[u8])> {
        let id = self.reticle()?;
        let hud = &self.combat.weapon_hud;
        let text = if self.combat.visibility.visible("ammohud") {
            hud.text.as_str()
        } else {
            ""
        };
        let aim = self.aim.as_mut()?;
        Some((
            aim.rect,
            aim.draw(id, hud.frame.unwrap_or(aim.frame_visible), text)?,
        ))
    }
    pub fn cluster_panel(
        &mut self,
        yaw: f32,
        health: f32,
        energy: f32,
        ping: bool,
    ) -> Option<([u32; 4], &[u8])> {
        let c = &self.combat;
        if !c.visibility.visible("hudclusterback") {
            return None;
        }
        let panel = self.cluster.as_mut()?;
        Some((
            panel.rect,
            panel.draw(
                [health, energy, c.tracking.target_heat(None)],
                yaw,
                c.time_ms,
                ping,
                c.jamming,
            ),
        ))
    }
    pub fn clock_panel(&self) -> Option<([u32; 4], &[u8])> {
        if !self.combat.visibility.visible("clockhud") {
            return None;
        }
        if let Some(mode) = &self.hunters {
            return mode.clock_panel();
        }
        self.ctf.as_ref()?.clock_panel()
    }
    pub fn objective_panel(&self) -> Option<([u32; 4], &[u8])> {
        if !self.combat.visibility.visible("objectivehud") {
            return None;
        }
        if let Some(live) = &self.hunters {
            return Some(live.panel());
        }
        self.ctf.as_ref()?.panel(self.combat.range.team(None))
    }
    pub fn flag_gauge(&self) -> [f32; 5] {
        match (&self.tr2, &self.combat.settings.equipment) {
            (Some(live), Some(ui)) => live.flag_gauge(ui.gui_height),
            _ => [0.; 5],
        }
    }
    pub fn flag_key(&mut self, down: bool, yaw: f32, pitch: f32) -> Result<(), String> {
        if let Some(mode) = &mut self.hunters {
            return mode.flag_key(down, yaw);
        }
        let (s, c) = yaw.sin_cos();
        let (z, h) = pitch.sin_cos();
        if let Some(live) = &mut self.ctf {
            if down && self.combat.status.health > 0. {
                live.throw(
                    self.pos,
                    self.velocity,
                    V(s * h, c * h, z),
                    self.combat.player_size(),
                )?;
            }
            return Ok(());
        }
        let Some(live) = &mut self.tr2 else {
            return Ok(());
        };
        live.flag_key(
            down,
            &self.world,
            self.pos,
            self.velocity,
            V(s * h, c * h, z),
            &self.combat,
        )
    }
    pub fn request_ctf_respawn(&mut self) -> Result<(), String> {
        if let Some(mode) = &self.hunters {
            return mode.request_respawn(&mut self.combat, self.pos);
        }
        if self.direct_ctf {
            self.ctf
                .as_ref()
                .ok_or("missing CTF session")?
                .request_respawn(&mut self.combat, self.pos)?;
        }
        Ok(())
    }
    pub fn use_repair_kit(&mut self) -> Result<(), String> {
        self.combat.use_repair_kit()
    }
    pub fn grenade_key(&mut self, down: bool, yaw: f32, pitch: f32) -> Result<(), String> {
        let (s, c) = yaw.sin_cos();
        let (z, h) = pitch.sin_cos();
        self.combat
            .grenade_key(down, self.pos, V(s * h, c * h, z), self.velocity)
    }
    pub fn beacon_instances(
        &self,
        replay: Option<(&crate::network::recording::Recording, usize)>,
        out: &mut [[f32; 12]],
        hud: &mut [u32],
    ) -> u32 {
        let Some(clips) = &self.sensor_clips else {
            return 0;
        };
        let limit = out.len().min(hud.len());
        let mut count = 0;
        let mut add = |b: BeaconFrame| {
            let [x, y, z] = b.point;
            let [nx, ny, nz] = b.normal;
            let [a, j, t, l] = clips[6].sample(b.age);
            out[count] = [x, y, z, 1., nx, ny, nz, 0., a, j, t, l];
            hud[count] = if b.friendly {
                1 + u32::from(b.marker)
            } else {
                0
            };
            count += 1;
        };
        if let Some((rec, tick)) = replay {
            rec.deployed_beacons(tick).take(limit).for_each(&mut add)
        } else {
            self.combat.beacon_frames().take(limit).for_each(&mut add)
        }
        count as u32
    }
    pub fn beacon_key(&mut self, yaw: f32, pitch: f32) -> Result<(), String> {
        let (s, c) = yaw.sin_cos();
        let (z, h) = pitch.sin_cos();
        self.combat.place_beacon(
            &self.world,
            self.pos + UP * self.combat.eye_height(),
            V(s * h, c * h, z),
        )
    }
    pub fn mine_key(&mut self, down: bool, yaw: f32, pitch: f32) -> Result<(), String> {
        let (s, c) = yaw.sin_cos();
        let (z, h) = pitch.sin_cos();
        self.combat
            .hand_input(true, down, self.pos, V(s * h, c * h, z), self.velocity)
    }
    pub fn satchel_linked(&self) -> bool {
        self.combat
            .charge
            .as_ref()
            .and_then(|c| c.armed())
            .is_some()
    }
    pub fn satchel_instance(&self) -> Option<[f32; 12]> {
        let (V(x, y, z), yaw, age) = self.combat.charge.as_ref()?.pose()?;
        let [i, j, t, l] = self.sensor_clips.as_ref()?[5].sample(age);
        Some([x, y, z, 1., yaw.cos(), yaw.sin(), 0., 0., i, j, t, l])
    }
    pub fn mine_instances(&self) -> impl Iterator<Item = [f32; 12]> + '_ {
        let clip = self.sensor_clips.as_ref().map(|clips| &clips[4]);
        self.combat.grenades.mines().map(move |(V(x, y, z), age)| {
            let [i, j, t, l] = clip.map_or([0.; 4], |c| c.sample(age));
            [x, y, z, 1., 0., 0., 1., 0., i, j, t, l]
        })
    }
    pub fn camera_command(&mut self, release: bool) -> Result<(), String> {
        self.combat.camera_command(release)?;
        if self.combat.remote.index.is_some() {
            self.pending_jump = false;
            self.cancel_deployment();
            self.combat.release_trigger();
        }
        Ok(())
    }
    pub fn remote_view(
        &mut self,
        seconds: f64,
        delta: [f32; 2],
        eye: [f32; 3],
    ) -> Option<(u32, [f32; 6])> {
        let geometry = self.sensor_clips.as_ref()?[3].camera_eye?;
        self.combat
            .camera_view(seconds as f32, delta, eye, geometry)
    }
    pub fn camera_instances(&self) -> impl Iterator<Item = [f32; 12]> + '_ {
        let grenades = &self.combat.grenades;
        let clip = self.sensor_clips.as_ref().map(|clips| &clips[3]);
        let pose = move |V(x, y, z): V, V(a, b, c): V, age| {
            let [i, j, t, l] = clip.map_or([0.; 4], |c| c.sample(age));
            [x, y, z, 1., a, b, c, 0., i, j, t, l]
        };
        grenades
            .cameras
            .iter()
            .enumerate()
            .filter(move |(i, _)| Some(*i) != self.combat.remote.index)
            .map(move |(_, c)| pose(c.body.point, c.body.normal, c.body.age))
            .chain(grenades.camera_flights().map(move |p| pose(p, UP, 0)))
    }
    fn listener_right(&self, yaw: f32) -> V {
        if self.cockpit.mounted.is_some() {
            let [x, y, z] = self.pilot_right();
            V(x, y, z)
        } else {
            V(yaw.cos(), -yaw.sin(), 0.)
        }
    }
    pub fn beam_audio(&self, [x, y, z]: [f32; 3], yaw: f32) -> ([u32; 2], [[f32; 2]; 2]) {
        self.combat.beam_audio(V(x, y, z), self.listener_right(yaw))
    }
    pub fn flight_audio(&self, [x, y, z]: [f32; 3], yaw: f32) -> ([u32; 2], [[f32; 2]; 2]) {
        self.combat
            .flight_audio(V(x, y, z), self.listener_right(yaw))
    }
    pub fn bolt_audio(&self, [x, y, z]: [f32; 3], yaw: f32) -> (u32, [f32; 2]) {
        self.combat.bolt_audio(V(x, y, z), self.listener_right(yaw))
    }
    pub fn match_voices(&self) -> bool {
        self.ctf.is_some() || self.hunters.is_some()
    }
    pub fn ctf_voice(&mut self, [x, y, z]: [f32; 3], yaw: f32) -> Option<(&[u8], [f32; 2])> {
        let right = self.listener_right(yaw);
        if let Some(mode) = &mut self.hunters {
            return mode.pickup_sound(V(x, y, z), right);
        }
        self.ctf.as_mut()?.voice(V(x, y, z), right)
    }
    pub fn vehicle_audio(&mut self, [x, y, z]: [f32; 3], yaw: f32) -> ([u32; 4], [[f32; 2]; 4]) {
        self.combat
            .vehicle_audio(V(x, y, z), self.listener_right(yaw))
    }
    pub fn camera_audio(&mut self, [x, y, z]: [f32; 3], yaw: f32) -> (u32, [f32; 2]) {
        let c = &mut self.combat;
        let Some(cfg) = c.settings.grenade.as_ref() else {
            return (0, [0.; 2]);
        };
        let attach = c.grenades.attach_report.take();
        let Some((p, voice)) = c
            .grenades
            .destroy_report
            .take()
            .map(|p| (p, cfg.camera_destroy_voice))
            .or(c.grenades.mine_report.take())
            .or_else(|| attach.map(|p| (p, cfg.camera_voice)))
        else {
            return (0, [0.; 2]);
        };
        let d = p - V(x, y, z);
        let sound = &c.settings.sounds[voice as usize - 1];
        (
            voice,
            [
                sound.gain(d.length()),
                crate::combat::stereo_pan(d, V(yaw.cos(), -yaw.sin(), 0.)),
            ],
        )
    }
    pub fn damage_flash(&self) -> f32 {
        self.combat.damage_flash.clamp(0., 0.76)
    }
    pub fn whiteout_frame(&mut self, [x, y, z]: [f32; 3], yaw: f32) -> (f32, u32, [f32; 2]) {
        let c = &mut self.combat;
        let strength = c.grenades.whiteout.min(1.);
        let Some((p, cfg)) = c
            .grenades
            .flash_report
            .take()
            .zip(c.settings.grenade.as_ref())
        else {
            return (strength, 0, [0.; 2]);
        };
        let d = p - V(x, y, z);
        let sound = &c.settings.sounds[cfg.flash_voice as usize - 1];
        (
            strength,
            cfg.flash_voice,
            [
                sound.gain(d.length()),
                crate::combat::stereo_pan(d, V(yaw.cos(), -yaw.sin(), 0.)),
            ],
        )
    }
    pub fn flare_audio(&mut self, [x, y, z]: [f32; 3], yaw: f32) -> (u32, [f32; 4]) {
        (
            self.combat.settings.flare_voice,
            self.combat.flare_audio(V(x, y, z), yaw),
        )
    }
    pub fn throw_target_flare(&mut self) -> Result<(), String> {
        self.combat.throw_target_flare()
    }
    pub fn nexus_sparks(&mut self) -> [&[[f32; 12]]; 2] {
        if let Some(mode) = &mut self.hunters {
            mode.spark_frames()
        } else {
            [&[], &[]]
        }
    }
    pub fn flare_sparks(&mut self) -> &[[f32; 12]] {
        let Some(r) = self.combat.settings.seeker.as_ref() else {
            return &[];
        };
        self.combat.tracking.flares.sparks.frame(&r.flare.trail)
    }
    pub fn missile_trails(&mut self) -> [&[[f32; 12]]; 3] {
        let Some(r) = self.combat.settings.seeker.as_ref() else {
            return [&[]; 3];
        };
        let [a, b, c] = &mut self.combat.tracking.trails;
        [
            a.frame(&r.trails[0]),
            b.frame(&r.trails[1]),
            c.frame(&r.trails[2]),
        ]
    }
    pub fn recorded_mortar_smoke(
        &mut self,
        rec: &crate::network::recording::Recording,
        tick: f32,
    ) -> &[[f32; 12]] {
        rec.weapon.smoke(tick, &mut self.combat)
    }
    pub fn mortar_smoke(&mut self) -> &[[f32; 12]] {
        match &self.combat.settings.mortar_trail {
            Some(t) => self.combat.mortar_smoke.frame(t),
            None => &[],
        }
    }
    pub fn grenade_smoke(&mut self) -> &[[f32; 12]] {
        match &self.combat.settings.trail {
            Some(config) => self.combat.smoke.frame(config),
            None => &[],
        }
    }
    pub fn max_energy(&self) -> f32 {
        self.combat.settings.tuning.armour.capacity
    }
    pub fn max_health(&self) -> f32 {
        self.combat.settings.tuning.armour.health
    }
    pub fn mortar_phases(&self) -> [f32; 2] {
        self.combat.mortar_phases()
    }
    pub fn projectile_audio(&self, eye: [f32; 3]) -> [f32; 18] {
        self.spatial_audio(eye, 0.).gain
    }
    pub fn spatial_audio(&self, [x, y, z]: [f32; 3], yaw: f32) -> crate::combat::SpatialAudio {
        self.combat.spatial_audio(V(x, y, z), yaw)
    }
    /// Independent loop gain and stereo pan at each generator's intact centre.
    pub fn generator_hum(&self, [x, y, z]: [f32; 3], yaw: f32) -> [[f32; 2]; 8] {
        let mut loops = [[0.; 2]; 8];
        let Some(g) = &self.combat.settings.generator else {
            return loops;
        };
        let disabled = self.generator_status().0;
        let (sin, cos) = yaw.sin_cos();
        for &(bit, center, _) in &self.world.generators {
            if disabled & u32::from(bit) != 0 {
                continue;
            }
            let offset = center - V(x, y, z);
            loops[bit.trailing_zeros() as usize] = [
                g.hum.gain(offset.length()),
                crate::combat::stereo_pan(offset, V(cos, -sin, 0.)),
            ];
        }
        loops
    }
    pub fn ground_audio(&self) -> GroundAudio {
        let surface = self.support.map(|(_, kind)| kind).unwrap_or_default();
        let depth = self.combat.water.depth(self.pos);
        GroundAudio {
            steps: self.combat.settings.ground.step(surface, depth),
            breath: self.ground_audio.immersion * self.combat.settings.ground.breath_volume,
            ..self.ground_audio
        }
    }
    pub fn state_sound(&self) -> u32 {
        self.combat.state_sound()
    }
    pub fn unarmed(&self) -> bool {
        self.combat.unarmed && !self.repair.equipped()
    }
    pub fn weapon_cycle(&self) -> f32 {
        self.combat.settings.graphs[self.combat.status.weapon as usize].cycle
    }
    pub fn prepare_replay_weapon(
        &mut self,
        recording: &mut crate::network::recording::Recording,
        height: f32,
    ) {
        recording.prepare_packs(&self.world, &self.combat.settings, self.combat.water);
        self.prepare_turret_rounds(recording);
        if let Some(animation) = &self.launcher {
            for weapon in crate::combat::Weapon::ALL {
                recording.players.exclusive[weapon.model_slot()] = self
                    .combat
                    .settings
                    .purchases
                    .as_ref()
                    .and_then(|shop| shop.exclusive_armour(weapon));
                let ready = self.combat.settings.graphs[weapon as usize].start(true);
                recording.players.launchers[weapon.model_slot()] =
                    self.combat.weapon_pose(animation, weapon, ready, true);
            }
            for sound in self
                .combat
                .settings
                .sounds
                .iter()
                .filter(|s| s.event == crate::combat::FIRE)
            {
                recording.players.reports[sound.weapon.model_slot()] = Some(sound.clone());
            }
            recording.players.launchers[4] = crate::shape::launcher::REST;
            recording.players.rigs = self.combat.range.rigs.clone();
            recording.apply_heights(height);
            let mut poses = [[0.; 8]; 120];
            let end = self.deployment_pose(&mut poses);
            // CTF appends the team flags after all articulated fixtures.
            if let Some(ctf) = &self.ctf {
                if let (Some(first), Some(second)) = (ctf.flag_mount(0), ctf.flag_mount(1)) {
                    recording.flag_start = end.checked_sub(2);
                    recording.players.mark_flags(
                        &recording.flags,
                        recording.frames().len(),
                        [first.home.position, second.home.position],
                    );
                    recording.prepare_drops(ctf, &self.world, self.combat.settings.tuning.gravity);
                }
            }
            let mut visitor = crate::station::Visit::default();
            self.stations.exchange_visitor(&mut visitor);
            let mut scene = crate::combat::replay::Scene::new(&mut self.world);
            scene.side = recording.viewer_team();
            scene.poses = poses;
            scene.stations = Some(&mut self.stations);
            scene.live = self.ctf.clone().map(Box::new);
            scene.recording = Some(recording);
            recording.weapon = crate::combat::replay::Track::build(
                recording.frames(),
                &recording.held,
                (recording.weapon_changes(), &recording.players.gear_changes),
                &self.combat,
                scene,
                animation,
                height,
            );
            self.stations.exchange_visitor(&mut visitor);
            self.sync_station_power();
        }
    }

    pub fn set_mission_water(&mut self, sky: &crate::Sky) {
        self.set_water(sky.settings);
        self.combat.water.kind = sky.liquid_type;
        self.combat.water.bottom = sky.liquid_bottom;
    }
    pub fn set_water(&mut self, env: crate::Environment) {
        self.combat.water = crate::combat::Water::from_environment(env);
        self.liquid_density = env.tile[2];
        self.viscosity = env.tile[3];
    }
    /// Place the player on the nearest surface below the free camera.
    pub fn place(&mut self, eye: [f32; 3]) -> bool {
        let [x, y, z] = eye;
        if !eye.into_iter().all(f32::is_finite) {
            return false;
        }
        let Some(height) = self.world.floor(V(x, y, z)) else {
            return false;
        };
        self.clear_targets();
        self.spawn = V(x, y, height);
        self.reset();
        true
    }
    pub fn start_hunters(&mut self, mut mode: crate::script::hunters::Live) -> Result<(), String> {
        if self.tr2.is_some() || self.ctf.is_some() {
            return Err("other game mode already loaded".into());
        }
        self.clear_targets();
        let (pos, yaw) = mode.local_spawn()?;
        self.spawn = pos;
        self.spawn_yaw = Some(yaw);
        self.hunters = Some(mode);
        self.reset_life(false)?;
        self.hunters
            .as_mut()
            .unwrap()
            .join_bot(&mut self.combat, &self.world, self.pos)
    }
    /// Start a fresh offline two-a-side practice session on mission team drops.
    pub fn start_ctf(&mut self) -> Result<(), String> {
        self.start_ctf_on(CtfTeam::One, false)
    }
    /// Select the local side before the first mission spawn.
    pub fn start_ctf_on(&mut self, side: CtfTeam, solo: bool) -> Result<(), String> {
        let live = self.ctf.as_mut().ok_or("This mission has no CTF session")?;
        live.select_side(side as u8)?;
        self.clear_targets();
        self.combat.range.side = side;
        let (point, yaw) = self.ctf.as_mut().unwrap().respawn(&self.combat)?;
        self.spawn = point;
        self.spawn_yaw = Some(yaw);
        self.direct_ctf = true;
        self.reset_life(false)?;
        self.combat.initial_favourite()?;
        let live = self.ctf.as_mut().unwrap();
        let roster = [side as u8, side.opponent(), side.opponent()];
        for &team in if solo { &[][..] } else { &roster[..] } {
            let mut placed = false;
            for _ in 0..32 {
                let feet = live.practice_spawn(&self.combat, team)?;
                if (feet - self.pos).length() < 3. {
                    continue;
                }
                if self.combat.range.place_on_team(
                    &self.world,
                    &self.combat.settings.damage,
                    feet + UP * 4.,
                    UP * (-1.),
                    0,
                    team,
                ) {
                    placed = true;
                    break;
                }
            }
            if !placed {
                return Err(format!("No clear CTF spawn for team {team}"));
            }
        }
        live.assign_generator_teams(&mut self.combat);
        self.combat.range.start_match();
        self.combat.range.armed = !solo;
        Ok(())
    }
    pub fn place_target(&mut self, yaw: f32, pitch: f32, armour: usize) -> bool {
        self.place_practice_actor(yaw, pitch, armour, false)
    }
    pub fn place_practice_actor(
        &mut self,
        yaw: f32,
        pitch: f32,
        armour: usize,
        friendly: bool,
    ) -> bool {
        if self.combat.status.health <= 0. {
            return false;
        }
        let (s, c) = yaw.sin_cos();
        let (z, h) = pitch.sin_cos();
        let team = if friendly {
            self.combat.range.team(None)
        } else {
            self.combat.range.side.opponent()
        };
        self.combat.range.place_on_team(
            &self.world,
            &self.combat.settings.damage,
            self.pos + UP * self.combat.eye_height(),
            V(s * h, c * h, z),
            armour,
            team,
        )
    }
    pub fn toggle_target_jets(&mut self) {
        self.combat.tracking.simulate_jets = !self.combat.tracking.simulate_jets;
    }
    pub fn client_tone_mask(&self) -> u32 {
        self.combat.tracking.audio.mask
    }
    pub fn missile_status(&self) -> (bool, bool, bool) {
        let t = &self.combat.tracking;
        (t.simulate_jets, t.searching(), t.locked.is_some())
    }
    /// External team designator input. Switching away from our own laser clears it.
    pub fn set_team_designation(&mut self, beacon: Option<(u32, [f32; 3])>) {
        self.combat.tracking.beacon = beacon.and_then(|(team, [x, y, z])| {
            (team == u32::from(self.combat.range.team(None))
                && [x, y, z].iter().all(|v| v.is_finite()))
            .then_some(V(x, y, z))
        });
    }
    pub fn cycle_target_motion(&mut self) {
        let objectives = self.combat.range.objectives();
        self.combat.range.cycle_practice(self.ctf.is_some());
        // The free placement range allows testing both power banks. Joining
        // CTF objectives enables the mission team checks in damageObject.
        if !objectives && self.combat.range.objectives() {
            if let Some(live) = &self.ctf {
                live.assign_generator_teams(&mut self.combat);
            }
        }
        if objectives && !self.combat.range.objectives() {
            if let Some(live) = &mut self.ctf {
                self.combat.generators.teams.fill(None);
                live.leave_objectives(&mut self.combat);
            }
        }
    }
    /// Share only animation tracks with the offline range. No textures or GPU buffers.
    pub fn set_target_armour(&mut self, armour: &[crate::Armour; 3]) {
        self.combat.range.rigs = Some(std::sync::Arc::new(
            armour.each_ref().map(|a| a.aim.clone()),
        ));
    }
    pub fn toggle_return_fire(&mut self) {
        self.combat.toggle_return_fire();
    }
    pub fn clear_targets(&mut self) {
        if let Some(live) = &mut self.ctf {
            live.reset_beams(&mut self.combat);
        }
        self.combat.generators.teams.fill(None);
        self.combat.clear_targets();
        self.stations.clear_placed();
        self.combat.sensors.iter_mut().for_each(Vec::clear);
        self.combat.deployed_network = false;
    }
    /// Presentation only. Fire, collision and the listener stay at the player.
    pub fn chase_view(&self, state: &State, yaw: f32, pitch: f32) -> ChaseView {
        let [x, y, z] = state.eye;
        let eye = V(x, y, z);
        let (s, c) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let forward = V(s * cp, c * cp, sp);
        let up = V(-s * sp, -c * sp, cp);
        let right = V(c, -s, 0.);
        let death = self.combat.death_view();
        let pivot = if death.is_some() {
            eye + UP * (self.combat.player_size().2 * 0.5 - self.combat.eye_height())
        } else {
            eye
        };
        let max = death.map_or(
            self.combat.settings.tuning.armour.camera_distance,
            |(_, radius, _)| radius,
        );
        // Offset above the sight line so the helmet clears the reticle.
        let arm = if death.is_some() {
            forward * -1.
        } else {
            up * 0.28 - forward * 0.96
        };
        let mut distance = max;
        // Probe the camera centre and corners, leaving near-plane clearance.
        for (a, b) in [(0., 0.), (-1., -1.), (-1., 1.), (1., -1.), (1., 1.)] {
            let origin = pivot + right * (a * 0.2) + up * (b * 0.14);
            if let Some(hit) = self.world.cast(origin, arm * max) {
                distance = distance.min((hit - origin).length() - 0.2);
            }
        }
        if let Some((seq, _, elapsed)) = death {
            let profile = self.combat.player_profile;
            let Some(pose) = self
                .combat
                .range
                .rigs
                .as_ref()
                .and_then(|rigs| rigs[profile].death_pose(seq, elapsed))
            else {
                return ChaseView::default();
            };
            let (sin, cos) = self.animation.facing.sin_cos();
            let V(cx, cy, cz) = pivot + arm * distance.max(0.);
            return ChaseView {
                camera: [cx, cy, cz],
                body: [
                    x,
                    y,
                    z - self.combat.eye_height(),
                    1.,
                    0.,
                    0.,
                    0.,
                    profile as f32,
                    0.,
                    cos,
                    -sin,
                    0.,
                ],
                pose,
                ..Default::default()
            };
        }
        if (distance < 0.85 && self.combat.remote.index.is_none()) || state.combat.health <= 0. {
            return ChaseView::default();
        }
        let offset = arm * distance;
        let V(cx, cy, cz) = eye + offset;
        let profile = self.combat.player_profile;
        let mut pose = crate::TargetPose::default();
        let mut beam = [[0.; 4]; 2];
        let mut jets = [[[0.; 4]; 11]; 2];
        if let Some(rigs) = &self.combat.range.rigs {
            let rig = &rigs[profile];
            pose = self.animation.pose(rig, pitch);
            if let Some(config) = self
                .combat
                .settings
                .jets
                .as_ref()
                .filter(|_| self.animation.jet_time > 0.)
            {
                let j = &config[profile];
                jets = Exhaust {
                    feet: V(x, y, z - self.combat.eye_height()),
                    velocity: V(state.velocity[0], state.velocity[1], state.velocity[2]),
                    facing: [c, -s],
                    jet_time: self.animation.jet_time,
                    jet_release: self.animation.jet_release,
                }
                .draw(j, rig, &pose);
            }
            let slot = if self.repair.equipped() {
                4
            } else {
                state.combat.weapon.model_slot()
            };
            let [tx, ty, tz] = rigs[profile].player_tip(&pose, slot);
            let V(ex, ey, ez) = eye + forward * self.repair.frame.distance;
            beam = [
                [
                    x + c * tx + s * ty,
                    y - s * tx + c * ty,
                    z - self.combat.eye_height() + tz,
                    1.,
                ],
                [ex, ey, ez, 1.],
            ];
        }
        // Project the eye ray's first hit into the offset camera. Never steer
        // the camera as the sight crosses a foreground edge.
        let depth = self
            .combat
            .range
            .sweep(&self.world, eye, forward * 100., None, None)
            .map_or(100., |hit| (hit.point - eye).length());
        // Look slightly down from the raised camera to keep the legs in frame.
        let tilt = 0.24_f32.min((pitch + std::f32::consts::FRAC_PI_2).max(0.));
        let drop = offset.dot(up).atan2(depth - offset.dot(forward));
        ChaseView {
            tilt,
            jets,
            beam,
            camera: [cx, cy, cz],
            reticle_drop: (drop - tilt).tan(),
            body: [
                x,
                y,
                z - self.combat.eye_height(),
                1.,
                0.,
                0.,
                0.,
                profile as f32,
                -self.combat.shield_flash,
                c,
                -s,
                0.,
            ],
            pose,
        }
    }

    pub fn targets(&self) -> crate::TargetFrame {
        let mut frame = self
            .combat
            .range
            .render(self.combat.settings.jets.as_deref());
        if let Some(mode) = &self.hunters {
            mode.death_pose(&self.combat, &mut frame);
        }
        frame
    }
    pub fn take_close_inventory(&mut self) -> bool {
        std::mem::take(&mut self.combat.close_inventory)
    }
    pub fn set_hud_menu(&mut self, open: bool) -> Result<(), String> {
        if let Some(s) = &self.combat.settings.equipment {
            s.display.menu(&mut self.combat.visibility, open)?;
        }
        Ok(())
    }
    pub fn backpack_panel(&self) -> BackpackPanel {
        if !self.combat.visibility.visible("backpackframe") || self.combat.pack_icon == 0 {
            return BackpackPanel::default();
        }
        self.combat
            .settings
            .equipment
            .as_ref()
            .map(|s| BackpackPanel {
                count: if self
                    .worn_pack()
                    .and_then(crate::settings::Pack::sensor)
                    .is_some()
                {
                    self.pack_text()
                } else {
                    0
                },
                ..s.icons.layout
            })
            .unwrap_or_default()
    }
    pub fn inventory_panel(&self) -> WeaponPanel {
        if self.combat.visibility.visible("inventoryhud") {
            self.combat.inventory_panel
        } else {
            WeaponPanel::default()
        }
    }
    pub fn weapon_panel(&self) -> WeaponPanel {
        if !self.combat.visibility.visible("weaponshud") {
            return WeaponPanel::default();
        }
        self.combat
            .settings
            .equipment
            .as_ref()
            .map(|s| s.weapons.panel(&self.combat.weapon_hud))
            .unwrap_or_default()
    }
    /// Client HUD slot and ammunition, in the order requested by TorqueScript.
    pub fn weapon_list(&self) -> impl Iterator<Item = (u32, i32)> + '_ {
        self.combat.weapon_hud.list()
    }
    pub fn weapon_hud(&self) -> (Option<u32>, &str) {
        if !self.combat.visibility.visible("ammohud") {
            return (None, "");
        }
        let hud = &self.combat.weapon_hud;
        (hud.icon(), &hud.text)
    }
    pub fn reticle(&self) -> Option<u32> {
        if !self.combat.visibility.visible("retcenterhud") {
            return None;
        }
        self.combat.weapon_hud.reticle
    }
    fn sync_weapon_hud(&mut self) {
        self.combat.sync_weapon_hud(
            !self.repair.equipped() && !self.stations.unmounted() && self.cockpit.mounted.is_none(),
        );
    }
    pub fn shield_status(&self) -> (bool, f32) {
        (self.combat.shield_active(), self.combat.shield_flash)
    }
    pub fn cloak_status(&self) -> (bool, bool) {
        (self.combat.cloak.is_some(), self.combat.concealed())
    }
    pub fn jamming(&self) -> bool {
        self.combat.jamming
    }
    pub fn toggle_motion_sensors(&mut self) {
        self.combat.range.motion_sensors ^= self.combat.settings.jammer.is_some();
    }
    pub fn repair_frame(&self) -> Option<RepairFrame> {
        self.repair.equipped().then_some(self.repair.frame)
    }
    pub fn repair_motion(&self) -> [f32; 2] {
        [self.repair.open, self.repair.spin]
    }
    fn repair_step(&mut self, fire: bool, aim: V) {
        self.apply_repair(fire, aim);
        let tool = &mut self.repair;
        if tool.held {
            tool.spin += DT;
        }
        tool.open = if tool.frame.target != 0 {
            (tool.open + DT).min(1.)
        } else {
            (tool.open - DT).max(0.)
        };
    }
    fn sync_station_power(&mut self) {
        if let Err(e) = self.stations.sync_power(&self.combat) {
            eprintln!("Station power failed: {e}");
        }
    }
    pub fn restore_generators(&mut self) {
        self.world.destroyed = 0;
        let teams = self.combat.generators.teams;
        self.combat.generators = Default::default();
        self.combat.generators.teams = teams;
        self.sync_station_power();
        self.combat.fragments = Default::default();
    }
    pub fn destroyed_generators(&self) -> u32 {
        self.world.destroyed.into()
    }
    pub fn generator_damage_frames(&self) -> u32 {
        self.combat
            .generators
            .damage_frames(self.combat.settings.generator.as_ref())
    }
    pub fn generator_status(&self) -> (u32, [f32; 3]) {
        self.combat
            .generators
            .status(self.combat.settings.generator.as_ref())
    }
    pub fn queue_loadout(&mut self, index: usize) -> bool {
        self.order_loadout(index, index == 0)
    }
    pub fn inventory_team(&self) -> u8 {
        self.combat.range.team(None)
    }
    pub fn queue_inventory(&mut self, menu: &crate::script::inventory::Screen) {
        self.combat.queued_loadout = menu.index();
        self.combat.queued_repair = false;
        self.combat.queued_client = Some(menu.client());
    }
    pub fn order_loadout(&mut self, index: usize, repair: bool) -> bool {
        Self::select_order(&mut self.combat, self.direct_ctf, index, repair)
    }
    fn select_order(
        combat: &mut crate::combat::Combat,
        ctf: bool,
        index: usize,
        repair: bool,
    ) -> bool {
        if ctf && !combat.settings.favourite_indices().contains(&index) {
            return false;
        }
        let index = if let Some(shop) = &combat.settings.purchases {
            match shop.select(index) {
                Ok(index) => index,
                Err(e) => {
                    eprintln!("Favourite selection failed: {e}");
                    return false;
                }
            }
        } else {
            index
        };
        let Some(kit) = combat.settings.loadouts.get(index) else {
            return false;
        };
        if repair && (!kit.allows_repair || combat.settings.repair.is_none()) {
            return false;
        }
        if let Some(shop) = &combat.settings.purchases {
            match shop.validate(
                index,
                combat.queued_client.as_deref(),
                combat.range.team(None),
            ) {
                Ok(client) => combat.queued_client = client,
                Err(e) => {
                    eprintln!("Favourite validation failed: {e}");
                    return false;
                }
            }
        }
        combat.queued_repair = repair;
        combat.queued_loadout = index;
        true
    }
    pub fn repair_orders(&self) -> (bool, bool) {
        (self.combat.active_repair, self.combat.queued_repair)
    }
    pub fn armour_order(&self) -> usize {
        let c = &self.combat;
        if c.field_order
            || self.tr2.is_some()
            || c.settings
                .loadouts
                .get(c.active_loadout)
                .is_some_and(|kit| kit.profile != c.player_profile)
        {
            c.settings
                .loadouts
                .iter()
                .position(|kit| kit.profile == c.player_profile)
                .unwrap_or(c.active_loadout)
        } else {
            c.active_loadout
        }
    }
    pub fn loadout_indices(&self) -> (usize, usize) {
        (self.combat.active_loadout, self.combat.queued_loadout)
    }
    pub fn set_station_outage(&mut self, mask: u8) {
        self.stations.outage = mask;
    }
    pub fn station_frame(&mut self) -> (crate::station::Pose, &[[f32; 8]]) {
        self.stations.frame(self.combat.settings.station.as_ref())
    }
    pub fn interior_alarms(&self) -> &[u32] {
        self.stations.alarms()
    }
    pub fn fixture_damage(&self, joints: &mut [u8; 120], pads: &mut [u8]) {
        joints.fill(0);
        if let Some(live) = &self.ctf {
            live.damage_joints(&self.combat, joints);
        }
        self.combat.pad_damage(pads);
    }
    pub fn station_wrecks(&self, words: &mut [u32]) {
        words.fill(0);
        for body in &self.combat.fixtures {
            if let Some(i) = body.station() {
                if !body.intact() {
                    words[i / 32] |= 1 << (i % 32);
                }
            }
        }
    }
    pub fn station_lights(&self) -> &[u32] {
        self.stations.lights()
    }
    pub fn station_status(&self) -> (u32, bool) {
        (self.stations.visit.status, self.stations.visit.activated)
    }
    pub fn take_spawn_yaw(&mut self) -> Option<f32> {
        self.spawn_yaw.take()
    }
    pub fn reset(&mut self) {
        self.restart(false);
    }
    fn restart(&mut self, continuing: bool) {
        if let Err(error) = self.reset_life(continuing) {
            eprintln!("CTF spawn equipment failed {error}");
            self.combat.callback_error = true;
        }
    }
    fn reset_life(&mut self, continuing: bool) -> Result<(), String> {
        if let Some(live) = &mut self.ctf {
            live.reset_beams(&mut self.combat);
        }
        self.clear_pilot();
        self.cancel_deployment();
        self.deploy_requested = false;
        self.pickup_notice = Default::default();
        if !continuing {
            self.dropped.clear();
            self.loose.clear();
            self.stations.clear_placed();
        }
        self.stations.clear();
        self.repair = Default::default();
        let fragments = std::mem::take(&mut self.combat.fragments);
        let generators = self.combat.generators;
        self.combat.stop_elf();
        self.combat.stop_targeter();
        let mut range = std::mem::take(&mut self.combat.range);
        if !continuing {
            range.reset();
        }
        self.observer.buttons = 0;
        self.observer.consumed_buttons = 0;
        self.wait_for_release = false;
        let active_client = self.combat.active_client.take();
        let queued_client = self.combat.queued_client.take();
        let (active, queued) = self.loadout_indices();
        let (active_repair, queued_repair) = self.repair_orders();
        self.combat.unmount_energy_pack();
        let mut settings = self.combat.settings.clone();
        if self.direct_ctf {
            settings.tuning.armour = self.spawn_armour;
        }
        let mut fresh = crate::combat::Combat::new_life(
            self.combat.water,
            settings,
            self.direct_ctf || self.hunters.is_some(),
        );
        if continuing {
            fresh.retain_flight(&mut self.combat);
        }
        fresh.take_mission_vehicles(&mut self.combat);
        fresh.fixtures = std::mem::take(&mut self.combat.fixtures);
        fresh.deployed_turrets = std::mem::take(&mut self.combat.deployed_turrets);
        self.combat = fresh;
        self.combat.range = range;
        let equipment = if let Some(mode) = &self.hunters {
            mode.equip(&mut self.combat)
        } else if self.direct_ctf {
            self.ctf
                .as_mut()
                .ok_or_else(|| "missing CTF session".to_string())
                .and_then(|live| live.equip_local(&mut self.combat))
        } else {
            self.combat.queued_repair = active_repair;
            self.combat.queued_loadout = active;
            self.combat.queued_client = active_client;
            self.combat.resupply();
            Ok(())
        };
        self.combat.queued_repair = queued_repair;
        self.combat.queued_loadout = queued;
        self.combat.queued_client = queued_client;
        self.combat.fragments = fragments;
        self.combat.generators = generators;
        self.animation = Animation::default();
        self.ground_audio = Default::default();
        self.wake = Default::default();
        self.pos = self.spawn - UP * 0.001;
        self.velocity = V::default();
        self.combat.energy = self.combat.settings.tuning.armour.capacity;
        self.role_tick(0);
        self.support = self.world.resolve(&mut self.pos, &mut self.velocity);
        self.last = self.pos;
        self.accumulator = 0.;
        self.jump_down = false;
        self.pending_jump = false;
        self.jetting = false;
        self.combat.tracking.reset_local_heat();

        self.exhausted = false;
        equipment
    }
    pub fn advance(&mut self, seconds: f64, mut input: Input) -> State {
        if self.combat.remote.index.is_some() {
            input = Input {
                yaw: input.yaw,
                pitch: input.pitch,
                ..Default::default()
            };
        }
        if self.pilot_view().is_some() {
            input.select = None;
        }
        self.observer.update(&mut self.combat, &mut input);
        self.picked_up_pack = false;
        self.stations.visit.activated = false;
        self.ground_audio.landing = 0;
        self.ground_audio.splash = 0;
        if input.select.is_some_and(|w| self.combat.carries(w)) {
            self.stow_repair();
        }
        self.wait_for_release &= input.fire;
        self.combat.input(
            input.fire
                && self.pilot_view().is_none()
                && !self.repair.equipped()
                && !self.wait_for_release
                && !self.stations.unmounted(),
        );
        if let Some(weapon) = input.select {
            self.combat.select(weapon);
        }
        self.pending_jump |= input.jump && !self.jump_down;
        self.jump_down = input.jump;
        let elapsed = seconds.clamp(0., 0.1);
        self.accumulator += elapsed;
        while self.accumulator + 1e-12 >= STEP {
            self.accumulator -= STEP;
            self.last = self.pos;
            let takeoff = self.pending_jump && self.support.is_some();
            let landing = self.support.is_none() && self.velocity.2 < -5.;
            self.step(input);
            self.sync_weapon_hud();
            self.animate_player(input, takeoff, landing);
            self.update_listener();
        }
        let eye = self.last
            + (self.pos - self.last) * (self.accumulator / STEP) as f32
            + UP * self.combat.eye_height();
        let eye = self.pilot_eye().unwrap_or(eye);
        self.present_state(elapsed, eye, input.yaw)
    }
    fn advance_emitters(&mut self, elapsed: f64, eye: V, yaw: f32) {
        let (sin, cos) = yaw.sin_cos();
        for (source, frame) in self.emitters.iter_mut().zip(&mut self.emitter_frames) {
            *frame = source.advance(elapsed, eye, V(cos, -sin, 0.), self.outside_gain);
        }
        if let Some(live) = &mut self.ctf {
            live.scene_audio(
                &self.stations,
                eye,
                V(cos, -sin, 0.),
                &mut self.emitter_frames[self.emitters.len()..],
            );
        }
    }

    pub fn remote_step(
        &self,
        rec: &crate::network::recording::Recording,
        tick: usize,
        eye: [f32; 3],
        yaw: f32,
    ) -> crate::network::recording::Report {
        let mut best = crate::network::recording::Report::default();
        let settings = &self.combat.settings;
        let ground = &settings.ground;
        let (sin, cos) = yaw.sin_cos();
        for ([x, y, z], side) in rec.players.steps(tick, settings.tuning.armour.forward) {
            let feet = V(x, y, z);
            let delta = feet - V(eye[0], eye[1], eye[2]);
            let distance = delta.length();
            if !ground.footsteps.iter().any(|s| s.far > distance) {
                continue;
            }
            let Some(surface) = self.world.foot_surface(feet) else {
                continue;
            };
            let pair = ground.step(surface, self.combat.water.depth(feet));
            let slot = 2 * pair as usize + side;
            let gain = 0.24 * ground.footsteps[slot].gain(distance);
            if gain > best.gain {
                best = crate::network::recording::Report {
                    event: slot as u32 + 1,
                    gain,
                    pan: crate::combat::stereo_pan(delta, V(cos, -sin, 0.)),
                };
            }
        }
        best
    }

    /// Only advance the acoustic presentation during a recording. Never
    /// run player physics or feed camera motion into the live controls.
    pub fn replay_listener(
        &mut self,
        eye: [f32; 3],
        feet: [f32; 3],
        yaw: f32,
        elapsed: f32,
        equipment: Option<&crate::combat::replay::EquipmentFrame>,
    ) -> (GroundAudio, bool) {
        let eye = V(eye[0], eye[1], eye[2]);
        let feet = V(feet[0], feet[1], feet[2]);
        if elapsed < 0. {
            self.ground_audio = Default::default();
            self.outside_gain = 0.;
        }
        self.listener_at(eye, if elapsed < 0. { 1. } else { elapsed }, true);
        self.advance_emitters(elapsed.max(0.) as f64, eye, yaw);
        // advance_emitters refreshes the live mix each frame, including on rewind.
        if let Some(grid) = equipment.and_then(|f| f.grid.as_ref()) {
            for &i in &grid.muted {
                if let Some(frame) = self.emitter_frames.get_mut(self.emitters.len() + i) {
                    frame.volume = 0.;
                    frame.start = 0;
                }
            }
        }
        let surface = self.world.foot_surface(feet);
        let ground = &self.combat.settings.ground;
        (
            GroundAudio {
                steps: ground.step(surface.unwrap_or_default(), self.combat.water.depth(feet)),
                breath: self.ground_audio.immersion * ground.breath_volume,
                ..self.ground_audio
            },
            surface.is_some(),
        )
    }

    fn present_state(&mut self, elapsed: f64, eye: V, yaw: f32) -> State {
        self.advance_emitters(elapsed, eye, yaw);
        let V(x, y, z) = self.velocity;
        State {
            eye: [eye.0, eye.1, eye.2],
            combat: self.combat.status,
            velocity: [x, y, z],
            energy: self.combat.energy,
            grounded: self.support.is_some(),
            jetting: self.jetting,
        }
    }
    // Tick presentation independently of Tab so switching views never
    // restarts a jump or interrupts a stride.
    fn animate_player(&mut self, input: Input, takeoff: bool, landing: bool) {
        self.animation.advance(
            &self.combat,
            input,
            AnimationState {
                velocity: self.velocity,
                supported: self.support.is_some(),
                jetting: self.jetting,
                station: self.stations.occupied(),
                repair: self.repair.held,
                takeoff,
                landing,
            },
        );
    }

    fn update_listener(&mut self) {
        self.listener_at(
            self.pos + UP * self.combat.eye_height(),
            DT,
            self.combat.status.health > 0.,
        );
    }

    fn listener_at(&mut self, eye: V, dt: f32, alive: bool) {
        // Keep the loop phase through brief surface crossings. Only the
        // listener's head matters, even if the feet are already wading.
        let change = dt / 0.12;
        let submerged = self.combat.water.submerged(eye);
        let room = if submerged || !alive {
            None
        } else {
            self.rooms
                .iter()
                .find(|room| room.bounds.contains([eye.0, eye.1, eye.2]))
        };
        let outside = if room.is_none() && !submerged && alive {
            1.
        } else {
            0.
        };
        self.outside_gain += (outside - self.outside_gain).clamp(-dt / 0.3, dt / 0.3);
        let target = room.map_or([0.; 2], |room| room.effects);
        // Fade out before changing clips. Adjacent rooms sharing a profile
        // keep the same voice and loop phase.
        let audio = &mut self.ground_audio;
        let weather = self.rain.filter(|_| {
            outside > 0.
                && !self
                    .world
                    .floor(V(eye.0, eye.1, 4096.))
                    .is_some_and(|z| z > eye.2)
        });
        let (slot, volume) = room
            .and_then(|room| room.ambient)
            .or(weather)
            .unwrap_or_default();
        if !alive {
            audio.ambient_gain = 0.;
        }
        let step = dt / 0.3;
        if slot != audio.ambient_slot && audio.ambient_gain > 0. {
            audio.ambient_gain = (audio.ambient_gain - step).max(0.);
        } else {
            audio.ambient_slot = slot;
            audio.ambient_gain += (volume - audio.ambient_gain).clamp(-step, step);
        }
        for (gain, level) in self.ground_audio.rooms.iter_mut().zip(target) {
            *gain += (level - *gain).clamp(-change, change);
        }
        let gain = &mut self.ground_audio.immersion;
        if !alive {
            *gain = 0.;
        } else if submerged {
            *gain = (*gain + change).min(1.);
        } else {
            *gain = (*gain - change).max(0.);
        }
    }
    fn role_tick(&mut self, ms: u32) {
        self.role_frame(ms, V(0., 1., 0.))
    }
    fn role_frame(&mut self, ms: u32, aim: V) {
        if let Some(live) = &mut self.tr2 {
            if let Err(error) = live.tick(&mut self.combat, self.pos, ms) {
                self.combat.callback_failed("TR2 update", &error);
            }
            if let Err(error) = live.flag_step(
                &self.world,
                self.pos,
                &mut self.combat,
                ms,
                self.velocity,
                aim,
            ) {
                self.combat.callback_failed("TR2 flag", &error);
            }
            self.world.role_size = self.combat.role_size;
        }
    }
    fn ctf_tick(&mut self) {
        let suit = self.combat.settings.damage.profiles[self.combat.player_profile];
        self.combat.tracking.local_jets(
            if self.jetting {
                suit.heat_up
            } else {
                -suit.heat_down
            },
            DT,
        );
        let Some(live) = &mut self.ctf else { return };
        self.stations.charge_fixtures(&mut self.combat, DT);
        live.update_power(&self.stations);
        if self.combat.range.roster().len() > 0 {
            live.update_stations(&self.stations, &self.combat);
            live.update_drops(&self.dropped, &self.loose);
        }
        let mut faults = Faults::default();
        let ([notice, _], result) = live.tick_clients(
            &self.combat,
            &self.world,
            self.pos,
            self.velocity,
            self.cockpit.mounted.is_some(),
            (DT * 1000.).round() as u32,
        );
        faults.note(result);
        if let Some(notice) = notice {
            self.pickup_notice = notice;
        }
        faults.note(live.fire_turrets(&mut self.combat, &self.world, DT));
        if self.combat.range.objectives() && self.combat.range.human.is_none() {
            faults.note(live.pickups(
                &self.combat,
                &self.world,
                &mut self.dropped,
                &mut self.loose,
            ));
            faults.note(live.purchases(&mut self.combat));
            faults.note(live.repairs(&mut self.combat, &self.world));
        }
        self.combat
            .range
            .follow_goals(|i| live.steer(i, &self.world, &self.combat.settings.damage));
        if let Err(error) = faults.finish() {
            self.combat.callback_failed("CTF update", &error);
        }
    }
    fn step(&mut self, input: Input) {
        self.ctf_tick();
        if let Some(mode) = &mut self.hunters {
            if let Err(e) = mode.tick_chat() {
                self.combat.callback_failed("Chat timer", &e);
            }
            if mode.results().is_some() {
                if let Some(chat) = &mut self.chat {
                    if chat.chat_input().1 && chat.key("\u{1b}").is_err() {
                        self.combat.callback_error = true;
                    }
                }
                return;
            }
            if let Some(config) = self.combat.settings.station.as_ref() {
                mode.refresh_pads(&self.stations, config);
            }
            let mut faults = Faults::default();
            faults.note(mode.service_bots(&self.stations, &mut self.combat, DT));
            faults.note(mode.step(
                &mut self.combat,
                &self.world,
                self.pos,
                &mut self.velocity,
                self.stations.occupied() || self.cockpit.mounted.is_some(),
            ));
            if let Err(error) = faults.finish() {
                self.combat.callback_failed("Hunters update", &error);
            }
            if let Some((slot, kind)) = mode.take_pack_drop() {
                if let Err(error) = self.drop_bot_pack(slot, kind) {
                    eprintln!("Hunters pack drop failed {error}");
                    self.combat.callback_error = true;
                }
            } else if mode.cycle_requested() {
                return;
            }
        }
        if self.combat.status.health > 0. && self.tr2.is_some() {
            let (s, c) = input.yaw.sin_cos();
            let (z, h) = input.pitch.sin_cos();
            self.role_frame((DT * 1000.).round() as u32, V(s * h, c * h, z));
        }
        if let Some(field) = self
            .combat
            .settings
            .station
            .as_ref()
            .and_then(|s| s.field.as_ref())
        {
            for station in &mut self.stations.placed {
                station.advance(field, (DT * 1000.).round() as u64);
            }
        }
        self.combat.shield_flash = (self.combat.shield_flash - DT / 0.22).max(0.);
        if let Some(config) = &self.combat.settings.player_water {
            self.wake.age(config, DT);
        }
        let (sin, cos) = input.yaw.sin_cos();
        let forward = V(sin, cos, 0.);
        let (elevation, flat) = input.pitch.sin_cos();
        let mounted = match self.pilot_step(input) {
            Ok(value) => value,
            Err(e) => {
                eprintln!("Vehicle contact failed {e}");
                self.clear_pilot();
                false
            }
        };
        self.combat.hold(
            input.fire
                && !mounted
                && !self.repair.equipped()
                && !self.wait_for_release
                && !self.stations.unmounted(),
        );
        self.combat.in_station = self.stations.occupied();
        let already_dead = self.combat.status.health <= 0.;
        self.combat.tick(
            DT,
            &self.world,
            self.pos + UP * self.combat.eye_height(),
            &mut self.velocity,
            forward * flat + UP * elevation,
        );
        if self.combat.remote.index.is_some() && self.combat.status.health <= 0. {
            if let Err(e) = self.combat.camera_command(true) {
                eprintln!("Camera release failed {e}");
                self.combat.remote = Default::default();
            }
        }
        if mounted {
            if let Err(e) = self.eject_pilot() {
                eprintln!("Vehicle ejection failed {e}");
                self.clear_pilot();
            }
        }
        if self.cockpit.mounted.is_some() && self.combat.status.health > 0. {
            self.velocity = V::default();
            self.world.destroyed = self.combat.generators.destroyed;
            self.sync_station_power();
            self.step_loose_weapons();
            self.step_packs();
            return;
        }
        self.step_loose_weapons();
        if std::mem::take(&mut self.combat.grenades.drop_pack) {
            self.throw_pack(input.yaw, input.pitch);
        }
        if self.combat.status.health > 0. {
            self.repair_step(input.fire, forward * flat + UP * elevation);
        } else {
            self.stow_repair();
        }
        self.world.destroyed = self.combat.generators.destroyed;
        if self.combat.status.health <= 0. {
            self.cancel_deployment();
            self.sync_station_power();
            self.jetting = false;
            self.stations.clear();
            if already_dead && self.combat.advance_death((DT * 1000.).round() as u32) {
                // Pause the firing range after a lethal volley. CTF opponents
                // keep playing through team respawns.
                if !self.combat.range.objectives() {
                    self.combat.range.armed = false;
                }
                let deployed = self.combat.deployed_network;
                let sensors = std::mem::take(&mut self.combat.sensors);
                let placed = std::mem::take(&mut self.stations.placed);
                let held = self.observer.buttons;
                // P and manual reset still support practice placement. Death uses
                // the active game mode's team spawn without resetting the match.
                if let Some(live) = &mut self.ctf {
                    match live.respawn(&self.combat) {
                        Ok((point, yaw)) => {
                            self.spawn = point;
                            self.spawn_yaw = Some(yaw);
                        }
                        Err(error) => eprintln!("CTF respawn failed {error}"),
                    }
                }
                if let Some(mode) = &mut self.hunters {
                    match mode.respawn() {
                        Ok((pos, yaw)) => {
                            self.spawn = pos;
                            self.spawn_yaw = Some(yaw);
                        }
                        Err(error) => eprintln!("Hunters respawn failed {error}"),
                    }
                }
                self.restart(self.direct_ctf || self.hunters.is_some());
                self.observer.buttons = held;
                self.observer.consumed_buttons = held;
                self.stations.placed = placed;
                self.combat.sensors = sensors;
                self.combat.deployed_network = deployed;
            }
            return;
        }
        self.step_packs();
        let service = self
            .stations
            .tick(self.pos, self.velocity, &mut self.combat, DT);
        if self.worn_pack() != Some(crate::settings::Pack::Repair) {
            self.stow_repair();
        }
        if service != Service::Free {
            self.cancel_deployment();
            self.velocity = V::default();
            if matches!(service, Service::Enter { .. } | Service::EnterField(_)) {
                self.stow_repair();
                self.combat.advance_pack(0., Some(false));
            }
            if let Service::EnterField(position) = service {
                self.pos = position;
            }
            if let Service::Enter { origin, lift } = service {
                (self.pos, self.support) =
                    station_position(&self.world, origin, lift, &mut self.velocity);
                self.animation.playback = Playback::default();
                self.animation.previous_pose = Playback::default();
            }
            self.jetting = false;
            self.pending_jump = false;
            return;
        }
        self.advance_deployment(input.yaw, input.pitch);
        let mut body = Body {
            velocity: self.velocity,
            support: self.support,
            pending_jump: self.pending_jump,
            jetting: self.jetting,
            exhausted: self.exhausted,
            pos: self.pos,
        };
        body.step(
            &self.world,
            &mut self.combat,
            input,
            (self.liquid_density, self.viscosity),
            &mut self.ground_audio,
        );
        self.velocity = body.velocity;
        self.support = body.support;
        self.pending_jump = body.pending_jump;
        self.jetting = body.jetting;
        self.exhausted = body.exhausted;
        self.pos = body.pos;
        if let Some(config) = &self.combat.settings.player_water {
            self.wake
                .travel(config, self.combat.water, self.last, self.pos, DT);
        }

        if self.pos.2 < -100. || !self.pos.dot(self.pos).is_finite() {
            self.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires local installer"]
    fn standalone_ctf_chat() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let t = inv.terrain("dangerouscrossing").unwrap();
        let mesh = inv.interiors(&t.instances).unwrap();
        let mut sim = Simulation::new(&t, &mesh, settings);
        sim.load_cluster(&inv).unwrap();
        assert_eq!(sim.chat_input(), (0, false));
        assert_eq!(sim.team_chat_key(), 0);
        sim.start_ctf_on(CtfTeam::Two, true).unwrap();
        sim.advance(0.032, Default::default());
        while sim.take_hud_notice() != Default::default() {}
        for (key, text) in [
            (sim.chat_input().0, "hello"),
            (sim.team_chat_key(), "defend"),
        ] {
            assert_ne!(key, 0);
            sim.message_key(&char::from(key).to_string()).unwrap();
            assert!(sim.chat_input().1);
            sim.message_key(text).unwrap();
            sim.message_key("\r").unwrap();
            assert!(!sim.chat_input().1);
            sim.advance(0.032, Default::default());
            let line = sim.take_hud_notice().0;
            assert!(line.contains(text), "{line}");
        }
    }

    #[test]
    #[ignore = "requires local installer"]
    fn ctf_human() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for name in ["dangerouscrossing", "archipelago", "katabatic"] {
            let t = inv.terrain(name).unwrap();
            let mut mesh = inv.interiors(&t.instances).unwrap();
            inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
            inv.append_generators(&mut mesh, &t, &settings).unwrap();
            inv.append_stations(&mut mesh, &t, &settings).unwrap();
            for side in [CtfTeam::One, CtfTeam::Two] {
                let mut sim = Simulation::new(&t, &mesh, settings.clone());
                sim.start_ctf_on(side, true).unwrap();
                let team = side as u8;
                assert_eq!(sim.loadout_indices(), (0, 1));
                assert!(!sim.combat.queued_repair);
                assert!(!sim.order_loadout(0, true));
                assert!(!sim.order_loadout(sim.settings().loadouts.len() - 1, false));
                let check_kit = |sim: &Simulation| {
                    use crate::combat::Weapon::*;
                    assert_eq!(sim.combat.status.weapon, Blaster);
                    assert_eq!(sim.combat.weapons, [Blaster, Disc, Chain, Targeter]);
                    assert_eq!(sim.combat.ammo[Disc as usize], 15);
                    assert_eq!(sim.combat.ammo[Chain as usize], 100);
                    assert_eq!(sim.worn_pack(), None);
                    assert!(!sim.combat.active_repair);
                    assert_eq!(sim.combat.player_profile, 0);
                    assert_eq!(sim.combat.weapon_hud.list().count(), 4);
                };
                check_kit(&sim);
                let full = sim.combat.status.health;
                sim.use_repair_kit().unwrap();
                assert_eq!(sim.combat.stock.items["repairkit"], 1);
                sim.combat.status.health -= 0.3;
                let damaged = sim.combat.status.health;
                sim.use_repair_kit().unwrap();
                assert_eq!(sim.combat.stock.items["repairkit"], 0);
                assert_eq!(sim.combat.status.health, damaged);
                assert_eq!(sim.take_hud_notice().0, "Repair Kit Used.");
                sim.use_repair_kit().unwrap();
                for tick in 0..300 {
                    sim.combat
                        .tick(DT, &sim.world, sim.pos + UP, &mut sim.velocity, UP);
                    if tick == 3 {
                        assert!((sim.combat.status.health - damaged - 0.0033).abs() < 0.00001);
                    }
                }
                assert!((sim.combat.status.health - damaged - 0.2).abs() < 0.00001);
                sim.combat.status.health = full;
                {
                    use crate::combat::Weapon::*;
                    for (key, expected) in [
                        (1, Blaster),
                        (2, Disc),
                        (3, Chain),
                        (11, Targeter),
                        (24, Chain),
                        (25, Disc),
                    ] {
                        assert_eq!(sim.ctf_weapon_key(key).unwrap(), Some(expected), "{key}");
                    }
                    for key in 4..=6 {
                        assert_eq!(sim.ctf_weapon_key(key).unwrap(), None);
                    }
                    sim.combat.ammo[Disc as usize] = 0;
                    assert_eq!(sim.ctf_weapon_key(25).unwrap(), Some(Chain));
                    sim.combat.ammo[Disc as usize] = 15;
                    let select = sim.ctf_weapon_key(2).unwrap();
                    sim.advance(
                        0.,
                        Input {
                            select,
                            ..Default::default()
                        },
                    );
                    for _ in 0..16 {
                        sim.advance(
                            0.08,
                            Input {
                                fire: true,
                                pitch: 1.,
                                ..Default::default()
                            },
                        );
                        if sim.combat.ammo[Disc as usize] < 15 {
                            break;
                        }
                    }
                    assert_eq!(sim.combat.status.weapon, Disc);
                    assert_eq!(sim.combat.ammo[Disc as usize], 14);
                    assert_eq!(sim.ctf_weapon_key(25).unwrap(), Some(Chain));
                }
                assert_eq!(sim.combat.range.roster().len(), 0);
                assert_eq!(sim.combat.range.team(None), team);
                assert!(sim.take_spawn_yaw().unwrap().is_finite());
                sim.step(Input::default());
                let flags = sim
                    .ctf
                    .as_ref()
                    .unwrap()
                    .models()
                    .map(|(s, _)| s.position)
                    .collect::<Vec<_>>();
                for (flag, notice) in [(side.opponent(), "took"), (team, "captured")] {
                    let [x, y, z] = flags[flag as usize - 1];
                    sim.pos = V(x, y, z);
                    sim.ctf_tick();
                    let line = sim.take_hud_notice().0;
                    assert!(line.contains(notice), "{name} {side:?} {notice} {line:?}");
                }
                assert_eq!(sim.ctf.as_ref().unwrap().local_stat("flagCaps"), 1.);
                sim.toggle_score().unwrap();
                assert!(sim.score_pixels().is_some());
                sim.toggle_score().unwrap();
                let heavy = sim
                    .combat
                    .settings
                    .loadouts
                    .iter()
                    .position(|l| l.profile == 2)
                    .unwrap();
                assert!(sim.order_loadout(heavy, false));
                sim.combat.resupply();
                assert_eq!(sim.combat.player_profile, 2);
                assert!(sim.throw_pack(0., 0.));
                assert_eq!(sim.dropped_packs().count(), 1);
                sim.advance(0., Input::default());
                sim.request_ctf_respawn().unwrap();
                assert_eq!(sim.combat.status.health, 0.);
                sim.advance(0., Input::default());
                sim.request_ctf_respawn().unwrap();
                sim.step(Input::default());
                assert_eq!(sim.ctf.as_ref().unwrap().local_stat("suicides"), 1.);
                assert!(sim.combat.status.respawn > 9.9);
                sim.advance(
                    0.009,
                    Input {
                        fire: true,
                        ..Default::default()
                    },
                );
                sim.advance(0.009, Input::default());
                assert_eq!(sim.combat.status.health, 0.);
                for _ in 0..1400 {
                    if sim.combat.status.respawn <= 0. {
                        break;
                    }
                    sim.step(Input::default());
                }
                sim.advance(
                    0.009,
                    Input {
                        fire: true,
                        ..Default::default()
                    },
                );
                sim.advance(0.009, Input::default());
                assert!(sim.combat.status.health > 0. && !sim.combat.callback_error);
                check_kit(&sim);
                assert_eq!(sim.dropped_packs().count(), 1);
                assert_eq!(sim.combat.queued_loadout, heavy);
                assert_eq!(
                    sim.combat.settings.tuning.armour.mass,
                    settings.tuning.armour.mass
                );
                assert!(sim.take_spawn_yaw().unwrap().is_finite());
                assert_eq!(sim.combat.range.team(None), team);
                assert_eq!(sim.ctf.as_ref().unwrap().local_stat("flagCaps"), 1.);
                assert_eq!(sim.combat.range.roster().len(), 0);
                if name == "archipelago" {
                    for owner in [side.opponent(), team] {
                        let [x, y, z] = sim
                            .combat
                            .fixtures
                            .iter()
                            .find(|f| f.team == owner.into() && f.station().is_some())
                            .unwrap()
                            .position;
                        sim.stations
                            .tick(V(x, y, z), V::default(), &mut sim.combat, 0.008);
                        let notice = sim.take_hud_notice().0;
                        let denied = notice.contains("Wrong team");
                        assert_eq!(denied, owner != team, "{side:?} {owner} {notice}");
                        assert_eq!(
                            sim.station_status().1,
                            owner == team,
                            "{side:?} {owner} {notice}"
                        );
                    }
                }
            }
        }
    }
    #[test]
    #[ignore = "requires local installer"]
    fn ctf_live_scene() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let armour = inv.armour(&settings).unwrap();
        for name in ["titan", "raindance", "dangerouscrossing", "archipelago"]
            .into_iter()
            .chain(crate::script::ctf::NAV_MAPS.iter().copied())
        {
            let t = inv.terrain(name).unwrap();
            let mut mesh = inv.interiors(&t.instances).unwrap();
            let (pads, plants): (Vec<_>, Vec<_>) = t
                .shapes
                .iter()
                .partition(|s| s.file.starts_with("vehicle_pad"));
            inv.append_shapes(&mut mesh, pads.into_iter().chain(&t.fixtures))
                .unwrap();
            inv.append_generators(&mut mesh, &t, &settings).unwrap();
            inv.append_stations(&mut mesh, &t, &settings).unwrap();
            let sky = inv.sky(name).unwrap();
            inv.tiles(&t.materials).unwrap();
            let rain = inv.rain(&t, &settings, &mesh).unwrap();
            if matches!(name, "archipelago" | "dangerouscrossing") {
                assert_eq!(
                    t.fixtures
                        .iter()
                        .filter(|s| s.file == "ext_flagstand.dts")
                        .count(),
                    2
                );
            }
            let mut sim = Simulation::new(&t, &mesh, settings.clone());
            sim.set_target_armour(&armour);
            sim.set_mission_water(&sky);
            inv.append_shapes(&mut mesh, plants).unwrap();
            let models = t
                .ctf
                .as_ref()
                .unwrap()
                .models()
                .map(|(model, _)| model.position)
                .collect::<Vec<_>>();
            sim.append_vehicle_scene(&inv, &mut mesh, &t).unwrap();
            let mut out = [[0.; 8]; 120];
            let n = sim.deployment_pose(&mut out);
            for (_, skin) in t.ctf.as_ref().unwrap().models() {
                let layer = mesh
                    .names
                    .iter()
                    .position(|s| s == &format!("skins/{skin}.flag"))
                    .unwrap();
                let tile = &mesh.tiles[layer * 256 * 256 * 4..(layer + 1) * 256 * 256 * 4];
                assert!(
                    tile.as_chunks::<4>()
                        .0
                        .iter()
                        .any(|p| p[3] == 255 && p[..3].iter().any(|c| *c > 64)),
                    "{name} {skin}"
                );
            }
            if name == "katabatic" {
                let snow = rain.unwrap();
                assert_eq!(snow.count, 2000);
                assert_eq!(snow.params[3][3], 1.);
                assert_eq!(&snow.params[1][..3], &[0.2, 0.2, 125.]);
                assert!(snow.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 100));
                assert!(sim.rain.is_none());
            }
            let wreck_joints = mesh
                .vertices
                .iter()
                .filter(|v| v[6] == 0. && (2.0..122.).contains(&v[7]) && v[7].fract() == 0.5)
                .map(|v| v[7] as usize - 2)
                .collect::<std::collections::BTreeSet<_>>();
            assert!(
                wreck_joints.len()
                    >= sim
                        .combat
                        .fixtures
                        .iter()
                        .filter(|t| t.station().is_none())
                        .count(),
                "{name}"
            );
            let initial = out;
            for _ in 0..70 {
                sim.ctf_tick();
            }
            sim.deployment_pose(&mut out);
            let raised = out;
            sim.ctf
                .as_ref()
                .unwrap()
                .check_dishes(name, &initial, &raised, true);
            assert_eq!(
                sim.scene_emitter_paths().count(),
                sim.scene_emitter_frames().len()
            );
            sim.ctf.as_ref().unwrap().check_sensors(&sim.stations, true);
            // Archipelago's sensors have permanent feeds. Titan's use generators.
            if matches!(name, "archipelago" | "titan") {
                for outage in [u8::MAX, 0] {
                    let before = out;
                    sim.stations.outage = outage;
                    sim.stations.sync_power(&sim.combat).unwrap();
                    if name == "archipelago" {
                        assert_eq!(
                            sim.station_lights(),
                            &[if outage == 0 { 0xfff } else { 0xf0 }]
                        );
                        sim.ctf
                            .as_ref()
                            .unwrap()
                            .check_station_hum(&sim.stations, &t.stations);
                    }
                    sim.ctf
                        .as_ref()
                        .unwrap()
                        .check_sensors(&sim.stations, outage == 0 || name == "archipelago");
                    for _ in 0..32 {
                        sim.ctf_tick();
                    }
                    sim.deployment_pose(&mut out);
                    sim.ctf.as_ref().unwrap().check_dishes(
                        name,
                        &before,
                        &out,
                        outage == 0 || name == "archipelago",
                    );
                }
            }
            sim.ctf
                .as_ref()
                .unwrap()
                .check_station_hum(&sim.stations, &t.stations);
            sim.ctf.as_ref().unwrap().check_turret_aim();
            let stands = sim.ctf.as_ref().unwrap().stand_range();
            if !t.fixtures.is_empty() {
                assert_ne!(initial[stands.clone()], raised[stands.clone()]);
            }
            assert!(n >= 2);
            let [x, y, z] = models[1];
            sim.pos = V(x, y, z);
            sim.ctf_tick();
            assert!(sim.take_hud_notice().0.contains("took"), "{name}");
            sim.deployment_pose(&mut out);
            assert!(out[n - 1][7] < 0.);
            for _ in 0..70 {
                sim.ctf_tick();
            }
            sim.deployment_pose(&mut out);
            if !t.fixtures.is_empty() {
                let lowered = raised[stands.clone()]
                    .iter()
                    .zip(&out[stands.clone()])
                    .filter(|(a, b)| a[6] - b[6] > 0.35)
                    .count();
                assert_eq!(
                    lowered,
                    usize::from(matches!(
                        name,
                        "dangerouscrossing" | "katabatic" | "beggarsrun"
                    )),
                    "{name}"
                );
            }
            let profile = sim.combat.player_profile;
            let mut view = ChaseView {
                pose: armour[profile]
                    .aim
                    .player_pose(sim.animation.playback, 0., 1.),
                ..Default::default()
            };
            view.body[9] = 1.;
            view.body[..3].copy_from_slice(&[5., 10., 25.]);
            sim.scene_pose(&mut out, &view);
            let [i, j, k, w, dx, dy, dz, shown] = out[n - 1];
            assert_eq!(shown, 1.);
            let [a, b, c] = crate::shape::rotate([i, j, k, w], [x, y, z]);
            let [_, _, _, _, bx, by, bz, _] = view.pose.bones[armour[profile].aim.mounts[&2]];
            assert!((V(a + dx, b + dy, c + dz) - V(5. + bx, 10. + by, 25. + bz)).length() < 0.001);
            let [x, y, z] = models[0];
            sim.pos = V(x, y, z);
            sim.ctf_tick();
            let (line, clip) = sim.take_hud_notice();
            assert!(line.contains("captured") && clip.is_some(), "{name} {line}");
            sim.deployment_pose(&mut out);
            assert!(out[n - 1][7] > 0.);
            for _ in 0..70 {
                sim.ctf_tick();
            }
            sim.deployment_pose(&mut out);
            assert_eq!(raised[stands.clone()], out[stands], "{name}");
            for condition in [
                crate::settings::static_damage::Condition::Destroyed,
                crate::settings::static_damage::Condition::Enabled,
            ] {
                for t in &mut sim.combat.fixtures {
                    t.state.condition = condition;
                }
                sim.ctf_tick();
                sim.deployment_pose(&mut out);
                for &joint in &wreck_joints {
                    assert_eq!(
                        out[joint][7] == 2.,
                        condition == crate::settings::static_damage::Condition::Destroyed,
                        "{name} {joint}"
                    );
                }
            }
            assert!(!sim.combat.callback_error);
            let old = sim.spawn;
            sim.combat.status.health = 0.;
            sim.combat.status.respawn = 0.;
            sim.step(Input::default());
            assert_ne!(sim.spawn, old);
            assert!(sim.take_spawn_yaw().unwrap().is_finite());
            assert!(sim.combat.status.health > 0.);
            assert!((sim.pos - sim.spawn).length() < 2.);
            sim.clear_targets();
            sim.start_ctf().unwrap();
            assert_eq!(sim.combat.range.live_boxes().count(), 3);
            assert!(sim.combat.range.armed && sim.combat.range.objectives());
            assert_eq!(
                sim.combat.range.objective_mode(),
                crate::targets::Objectives::Match
            );
            for _ in 0..160 {
                sim.step(Input::default());
            }
            assert!(!sim.combat.callback_error);
            sim.combat.status.health = 0.;
            sim.combat.status.respawn = 0.;
            sim.step(Input::default());
            assert!(sim.combat.status.health > 0. && sim.combat.range.armed);
            if name == "titan" {
                let center = sim.ctf.as_ref().unwrap().sensor_center(2).unwrap();
                sim.pos = center + UP * 10.;
                assert!(sim.sensor_ping());
                sim.combat.jamming = true;
                assert!(!sim.sensor_ping());
                sim.combat.jamming = false;
                sim.stations.outage = u8::MAX;
                sim.stations.sync_power(&sim.combat).unwrap();
                assert!(!sim.sensor_ping());
            }
        }
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn tr2_live_flag() {
        let (inv, mut settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let t = inv.terrain("treasureisland").unwrap();
        t.configure_player(&inv, &mut settings).unwrap();
        let mut mesh = inv.interiors(&t.instances).unwrap();
        inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
        let mut sim = Simulation::new(&t, &mesh, settings);
        let armour = inv.armour(&sim.combat.settings).unwrap();
        sim.set_target_armour(&armour);
        let start = mesh.vertices.len();
        sim.append_vehicle_scene(&inv, &mut mesh, &t).unwrap();
        assert!(mesh.vertices.len() > start);
        assert!(mesh.vertices[start..]
            .iter()
            .all(|v| v[7] == 2. && v[6] == 0. && v[11] == 0.));
        let pose = |sim: &Simulation| {
            let mut out = [[0.; 8]; 120];
            assert_eq!(sim.deployment_pose(&mut out), 1);
            out[0]
        };
        assert!(sim.place(t.start_eye));
        let [x, y, z] = t.flag.as_ref().unwrap().position;
        sim.pos = V(x, y, z - 0.5);
        sim.role_tick(8);
        assert!(pose(&sim)[7] < 0.);
        let original = sim.combat.player_profile;
        for (profile, a) in armour.iter().enumerate() {
            sim.combat.player_profile = profile;
            for pitch in [0., 0.6] {
                let mut view = ChaseView {
                    pose: a.aim.player_pose(sim.animation.playback, pitch, 1.),
                    ..Default::default()
                };
                view.body[..3].copy_from_slice(&[5., 10., 25.]);
                view.body[10] = -1.;
                let mut out = [[0.; 8]; 120];
                assert_eq!(sim.scene_pose(&mut out, &view), 1);
                let [i, j, k, w, dx, dy, dz, shown] = out[0];
                assert_eq!(shown, 1.);
                let [px, py, pz] = crate::shape::rotate([i, j, k, w], [x, y, z]);
                let [a, b, c, d, bx, by, bz, _] = view.pose.bones[a.aim.mounts[&2]];
                let [u, v, t] = crate::shape::rotate([a, b, c, d], [0., 0., 0.1]);
                let expected = V(5. + by + v, 10. - bx - u, 25. + bz + t);
                assert!((V(px + dx, py + dy, pz + dz) - expected).length() < 0.001);
            }
        }
        sim.combat.player_profile = original;
        for _ in 0..2124 {
            sim.role_tick(8);
        }
        let before = sim.combat.status.health;
        sim.role_tick(8);
        assert!(!sim.combat.callback_error);
        assert!(
            (before - sim.combat.status.health - 0.12).abs() < 1e-5,
            "{before} to {}",
            sim.combat.status.health
        );
        sim.flag_key(true, 0., 0.35).unwrap();
        for _ in 0..313 {
            sim.role_tick(8);
        }
        assert!(sim.flag_gauge()[4] < 0.);
        sim.flag_key(false, 0., 0.35).unwrap();
        assert!(pose(&sim)[7] < 0., "expired gauge must cancel the pass");
        sim.flag_key(true, 0., 0.35).unwrap();
        for _ in 0..75 {
            sim.role_tick(8);
        }
        let gauge = sim.flag_gauge();
        assert_eq!(gauge[..4], [100., 280. / 480., 7. / 480., 1.]);
        assert!((gauge[4] - 0.51).abs() < 1e-5);
        sim.flag_key(false, 0., 0.35).unwrap();
        assert!(sim.flag_gauge()[4] < 0.);
        let release = pose(&sim);
        assert!(release[7] > 0.);
        for _ in 0..10 {
            sim.role_tick(8);
        }
        assert!(pose(&sim)[5] > release[5] + 1.);
        sim.pos.0 += 100.;
        for _ in 0..3750 {
            sim.role_tick(8);
        }
        assert!(!sim.combat.callback_error);
        assert_eq!(&pose(&sim)[4..], &[0., 0., 0., 1.]);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn tr2_live_player() {
        let (inv, mut settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let t = inv.terrain("treasureisland").unwrap();
        t.configure_player(&inv, &mut settings).unwrap();
        let rigs = inv.armour(&settings).unwrap();
        assert!((rigs[2].stride - 11.43275).abs() < 0.001);
        let mut mesh = inv.interiors(&t.instances).unwrap();
        inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
        let mut sim = Simulation::new(&t, &mesh, settings);
        sim.set_target_armour(&rigs);
        assert!(sim.place(t.start_eye));
        assert!(!sim.combat.callback_error);
        use crate::combat::Weapon;
        assert_eq!(sim.combat.settings.tuning.gravity, 43.);
        assert_eq!(
            sim.combat.settings.tuning.guns[Weapon::Disc as usize].dry,
            130.
        );
        assert_eq!(sim.combat.settings.tuning.mortar.radius, 50.);
        assert_eq!(sim.combat.settings.target_tracer.color, [0.8, 0.8, 0., 1.]);
        assert_eq!(sim.combat.status.weapon, Weapon::Disc);
        assert_eq!(sim.combat.status.ammo, 15);
        assert!(!sim.combat.carries(Weapon::Plasma));
        let fire = |sim: &mut Simulation, weapon: Weapon| {
            let before = sim.combat.ammo[weapon as usize];
            assert!(before > 0);
            sim.combat.select(weapon);
            for _ in 0..500 {
                sim.combat.input(true);
                sim.combat
                    .tick(DT, &sim.world, sim.pos + UP * 100., &mut V::default(), UP);
                assert!(!sim.combat.callback_error, "{weapon:?}");
                if sim.combat.ammo[weapon as usize] < before {
                    break;
                }
            }
            assert_eq!(sim.combat.status.weapon, weapon);
            assert_eq!(sim.combat.ammo[weapon as usize], before - 1);
        };
        for w in [Weapon::Disc, Weapon::Chain, Weapon::Grenade] {
            fire(&mut sim, w);
        }
        assert_eq!(sim.combat.ammo[Weapon::Disc as usize], 14);
        assert_eq!(sim.combat.energy, sim.max_energy());
        let goal = t
            .fixtures
            .iter()
            .filter(|s| s.file == "goal_panel.dts")
            .map(|s| V(s.position[0], s.position[1], s.position[2]))
            .min_by(|a, b| {
                (*a - sim.pos)
                    .dot(*a - sim.pos)
                    .total_cmp(&(*b - sim.pos).dot(*b - sim.pos))
            })
            .unwrap();
        sim.pos = goal;
        sim.role_tick(999);
        let before = sim.combat.status.health;
        sim.combat.damage(0.01);
        assert!(!sim.combat.callback_error);
        assert!(sim.combat.status.health < before);
        let profile = sim.combat.player_profile;
        assert_ne!(profile, 2);
        sim.role_tick(1);
        assert_eq!(
            sim.combat.player_profile, profile,
            "recent damage should defer the role change"
        );
        sim.role_tick(1000);
        assert_eq!(sim.combat.player_profile, 2);
        assert_eq!(sim.combat.player_size(), V(6.2, 6.2, 9.));
        assert_eq!(sim.world.role_size, Some(sim.combat.player_size()));
        assert!(
            (5.0..9.).contains(&sim.combat.eye_height()),
            "heavy eye {}",
            sim.combat.eye_height()
        );
        assert_eq!(sim.max_health(), 6.);
        assert_eq!(sim.max_energy(), 120.);
        assert_eq!(sim.combat.ammo[Weapon::Disc as usize], 14);
        assert!(sim.combat.carries(Weapon::Mortar));
        assert_eq!(sim.combat.ammo[Weapon::Mortar as usize], 99);
        fire(&mut sim, Weapon::Mortar);
        sim.combat.energy = 60.;
        sim.combat.status.health = 4.5;
        sim.pos = goal + V(500., 0., 0.);
        sim.role_tick(999);
        assert_eq!(sim.combat.player_profile, 2);
        sim.role_tick(1);
        assert_eq!(sim.combat.player_profile, 0);
        assert!(!sim.combat.carries(Weapon::Mortar));
        assert_eq!(sim.combat.status.weapon, Weapon::Disc);
        assert_eq!(sim.combat.status.ammo, 14);
        assert_eq!(sim.combat.player_size(), V(2.4, 2.1, 4.6));
        assert!(
            (3.0..4.6).contains(&sim.combat.eye_height()),
            "light eye {}",
            sim.combat.eye_height()
        );
        assert_eq!(sim.combat.energy, 30.);
        assert!((sim.combat.status.health / sim.max_health() - 0.75).abs() < 1e-5);
        sim.reset();
        run(&mut sim, 260, Input::default());
        assert!(!sim.combat.callback_error);
        assert!(sim.tr2.is_some());
    }

    fn ramp(slope: f32) -> Simulation {
        let mut world = World::empty();
        let a = V(-100., -100., 100. * slope);
        let b = V(100., -100., 100. * slope);
        let c = V(-100., 100., -100. * slope);
        let d = V(100., 100., -100. * slope);
        world.insert(a, b, c);
        world.insert(b, c, d);
        let mut s = Simulation::from_world(world, crate::settings::baseline());
        assert!(s.place([0., 0., 10.]));
        s
    }
    #[test]
    #[ignore = "local installer"]
    fn hunters_multiple_runners() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (name, count) in [
            ("dusttodust", 3),
            ("escalade", 4),
            ("rimehold", crate::script::hunters::MAX_BOTS),
        ] {
            let host = crate::script::hunters::HostOptions {
                bots: Some(count),
                ..Default::default()
            };
            let (terrain, sky, mode) = inv.hunters_with_options(name, host).unwrap();
            let mut mesh = inv.interiors(&terrain.instances).unwrap();
            inv.append_shapes(&mut mesh, &terrain.fixtures).unwrap();
            let mut sim = Simulation::new(&terrain, &mesh, settings.clone());
            sim.append_vehicle_scene(&inv, &mut mesh, &terrain).unwrap();
            sim.set_mission_water(&sky);
            sim.start_hunters(mode).unwrap();
            let actors: Vec<_> = sim.combat.range.roster().collect();
            assert_eq!(actors.len(), count);
            let mut moved = vec![false; count];
            for (id, a) in actors.iter().enumerate() {
                assert_ne!(a.team, sim.combat.range.team(None));
                assert!(actors[..id].iter().all(|b| b.team != a.team));
            }
            for tick in 0..1200 {
                sim.advance(0.032, Default::default());
                assert!(!sim.combat.callback_error, "{name} tick {tick}");
                assert_eq!(sim.combat.range.roster().len(), count);
                for (slot, actor) in sim.combat.range.roster().enumerate() {
                    moved[slot] |= (actor.center - actors[slot].center).length() > 2.;
                }
            }
            assert!(moved.iter().all(|v| *v), "{name} movement {moved:?}");
            for _ in 0..100 {
                sim.combat.range.bullet(&sim.combat.settings.damage, 1);
            }
            for _ in 0..75 {
                sim.advance(0.032, Default::default());
            }
            assert!(!sim.combat.callback_error, "{name} respawn");
            assert!(sim.combat.range.roster().nth(1).unwrap().death.is_none());
        }
    }
    #[test]
    #[ignore = "local installer"]
    fn pack_activation_hud() {
        use crate::settings::Pack;
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let (t, _, mode) = inv.hunters("dusttodust").unwrap();
        let mesh = inv.interiors(&t.instances).unwrap();
        let mut sim = Simulation::new(&t, &mesh, settings);
        sim.start_hunters(mode).unwrap();
        sim.load_cluster(&inv).unwrap();
        for (pack, icon) in [
            (Pack::Shield, "shield"),
            (Pack::Jammer, "sensjam"),
            (Pack::Cloak, "cloak"),
        ] {
            if let Some(order) = sim
                .settings()
                .loadouts
                .iter()
                .position(|l| l.pack == Some(pack))
            {
                assert!(sim.order_loadout(order, false));
                sim.combat.resupply();
            } else {
                sim.combat.unmount_energy_pack();
                sim.combat.worn_pack = Some(pack);
                sim.combat.mount_energy_pack();
            }
            assert_eq!(sim.worn_pack(), Some(pack));
            // Isolate the dial from changes to heat and energy during activation.
            let dial = |sim: &mut Simulation| {
                let ([_, _, width, _], pixels) = sim.cluster_panel(0., 1., 1., false).unwrap();
                pixels
                    .chunks_exact(width as usize * 4)
                    .flat_map(|row| row[row.len() - 80 * 4..].iter().copied())
                    .collect::<Vec<_>>()
            };
            let normal = dial(&mut sim);
            let idle = sim.pack_icon();
            assert_eq!(
                crate::PLAYER_PATHS[idle as usize],
                format!("textures/gui/hud_new_pack{icon}.png")
            );
            assert_eq!(sim.backpack_panel().extent, [27., 38.]);
            for active in [true, false] {
                sim.pack_key(true, 0., 0.).unwrap();
                sim.pack_key(false, 0., 0.).unwrap();
                sim.advance(0.032, Input::default());
                assert_eq!(dial(&mut sim) != normal, active && pack == Pack::Jammer);
                let suffix = if active { "_armed" } else { "" };
                assert_eq!(
                    crate::PLAYER_PATHS[sim.pack_icon() as usize],
                    format!("textures/gui/hud_new_pack{icon}{suffix}.png")
                );
                assert_eq!(sim.backpack_panel().icon_size, [25., 25.]);
                sim.set_hud_menu(true).unwrap();
                assert_eq!(sim.backpack_panel().extent, [0.; 2]);
                sim.set_hud_menu(false).unwrap();
                assert_eq!(sim.backpack_panel().extent, [27., 38.]);
            }
        }
    }
    #[test]
    #[ignore = "local installer"]
    fn hunters_station_weapon_keys() {
        use crate::combat::Weapon;
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let (t, _, mode) = inv.hunters("dusttodust").unwrap();
        let mesh = inv.interiors(&t.instances).unwrap();
        let mut sim = Simulation::new(&t, &mesh, settings);
        sim.start_hunters(mode).unwrap();
        // Change armour and the first weapon on the same tab. An index alone
        // would still issue the original Scout Sniper kit at the station.
        use crate::script::inventory::{Input as Event, Screen};
        let mut menu = Screen::new(&inv, sim.settings(), false).unwrap();
        let path =
            std::env::temp_dir().join(format!("tribes-hunters-order-{}.tsv", std::process::id()));
        menu.preferences(path.clone(), sim.inventory_team())
            .unwrap();
        menu.input(Event::Open(1, sim.inventory_team())).unwrap();
        for p in [[430, 85], [430, 128], [430, 115], [430, 140]] {
            assert!(!menu.input(Event::Click(p)).unwrap());
        }
        assert!(menu.input(Event::Click([320, 418])).unwrap());
        // Restart with no in-memory edits. A station must honour the order
        // before the inventory screen is even opened again.
        drop(menu);
        let mut restored = Screen::new(&inv, sim.settings(), false).unwrap();
        assert!(restored
            .preferences(path.clone(), sim.inventory_team())
            .unwrap());
        std::fs::remove_file(path).unwrap();
        sim.queue_inventory(&restored);
        let supply = sim.combat.prepare_supply(false).unwrap().unwrap();
        sim.combat.commit_supply(supply);
        assert_eq!(sim.combat.player_profile, 2);
        assert_eq!(sim.ctf_weapon_key(1).unwrap(), Some(Weapon::Blaster));
        assert_eq!(sim.combat.active_loadout, 1);
        assert_eq!(sim.settings().loadouts[sim.armour_order()].profile, 2);
        // Exchange the spawn kit for a heavy favourite, then shrink the list.
        for profile in [2, 0] {
            let index = sim
                .settings()
                .favourite_indices()
                .find(|&i| sim.settings().loadouts[i].profile == profile)
                .unwrap();
            assert!(sim.order_loadout(index, false));
            sim.combat.resupply();
            assert_eq!(sim.combat.player_profile, profile);
            let guns: Vec<_> = sim
                .combat
                .weapons
                .iter()
                .copied()
                .filter(|w| *w != Weapon::Targeter)
                .collect();
            for key in 1..=6 {
                assert_eq!(
                    sim.ctf_weapon_key(key).unwrap(),
                    guns.get(key as usize - 1).copied(),
                    "slot {key}"
                );
            }
            let select = sim.ctf_weapon_key(2).unwrap();
            sim.advance(
                0.,
                Input {
                    select,
                    ..Default::default()
                },
            );
            for _ in 0..30 {
                sim.advance(0.032, Input::default());
            }
            assert_eq!(sim.combat.status.weapon, guns[1]);
            assert_eq!(sim.ctf_weapon_key(24).unwrap(), Some(guns[0]));
            assert_eq!(sim.ctf_weapon_key(25).unwrap(), Some(guns[2]));
        }
    }

    #[test]
    #[ignore = "requires local installer"]
    fn hunters_station_routes() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for name in ["agentsoffortune", "fracas", "talus"] {
            let (terrain, sky, mode) = inv.hunters(name).unwrap();
            let mut mesh = inv.interiors(&terrain.instances).unwrap();
            inv.append_shapes(&mut mesh, &terrain.fixtures).unwrap();
            let mut sim = Simulation::new(&terrain, &mesh, settings.clone());
            sim.append_vehicle_scene(&inv, &mut mesh, &terrain).unwrap();
            sim.set_mission_water(&sky);
            sim.start_hunters(mode).unwrap();
            let mut jets = false;
            let mut ticks = 0;
            while ticks < 1000 {
                ticks += 1;
                sim.advance(0.032, Default::default());
                assert!(!sim.combat.callback_error, "{name}");
                jets |= sim.combat.range.jetting(0);
                if sim.hunters.as_ref().unwrap().bought_at_station() {
                    break;
                }
            }
            assert!(sim.hunters.as_ref().unwrap().bought_at_station(), "{name}");
            if name == "agentsoffortune" {
                assert!(jets);
                let station = sim.combat.range.roster().next().unwrap().center;
                let mut descended = false;
                while ticks < 1875 {
                    sim.advance(0.032, Default::default());
                    ticks += 1;
                    let delta = sim.combat.range.roster().next().unwrap().center - station;
                    descended |= delta.2 < -20. && delta.0.hypot(delta.1) > 25.;
                }
                assert!(descended, "did not leave the inventory deck");
                assert!(
                    sim.combat.range.roster().next().unwrap().center.2 > station.2 + 30.,
                    "stuck below the ridge"
                );
            } else if name == "talus" {
                // After the scripted wait, cross both lips of the lower corridor.
                while ticks < 1875 {
                    sim.advance(0.032, Default::default());
                    ticks += 1;
                }
                let end = sim.combat.range.roster().next().unwrap().center;
                assert!(end.0 < 210. && end.1 < -105., "stopped at {end:?}");
            }
            assert!(!sim.combat.callback_error, "{name}");
        }
    }
    #[test]
    #[ignore = "local installer"]
    fn hunters_live_round() {
        let (mut inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        inv.resources
            .get_mut("scripts/deathmessages.cs")
            .unwrap()
            .extend_from_slice(
                b"\n$DeathMessageSuicideCount = 1; $DeathMessageSuicide[0] = 'test %1 / %8';\n",
            );
        let (t, sky, mode) = inv.hunters("dusttodust").unwrap();
        let mut mesh = inv.interiors(&t.instances).unwrap();
        inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
        let mut sim = Simulation::new(&t, &mesh, settings);
        sim.append_vehicle_scene(&inv, &mut mesh, &t).unwrap();
        sim.set_mission_water(&sky);
        sim.set_target_armour(&inv.armour(sim.settings()).unwrap());
        sim.start_hunters(mode).unwrap();
        assert!(sim.objective_panel().is_some());
        sim.set_hud_menu(true).unwrap();
        assert!(sim.objective_panel().is_none());
        sim.set_hud_menu(false).unwrap();
        assert!(sim.objective_panel().is_some());
        assert_ne!(sim.combat.range.team(None), sim.combat.range.team(Some(0)));
        let bot_mount = |s: &Simulation| {
            let mut poses = [[0.; 8]; 120];
            let count = s.deployment_pose(&mut poses);
            poses[count - crate::script::hunters::MAX_BOTS]
        };
        let initial_clock = sim.clock_panel().unwrap().1.to_vec();
        let counters = |s: &Simulation| s.hunters.as_ref().unwrap().counters();
        let drop_pos = |s: &Simulation| {
            let mut poses = [[0.; 8]; 120];
            let count = s.deployment_pose(&mut poses);
            let p = poses[count - crate::script::hunters::FLAG_SLOTS];
            (p[7] > 0.).then_some(V(p[4], p[5], p[6]))
        };
        let touch = |s: &mut Simulation, p: V| {
            s.pos = p - UP * (s.combat.player_size().2 * 0.5);
            s.velocity = V::default();
            run(s, 1, Input::default());
            assert!(!s.combat.callback_error);
        };
        assert_eq!(counters(&sim), ("0".into(), "0".into()));
        for _ in 0..100 {
            sim.combat.range.bullet(&sim.combat.settings.damage, 0);
        }
        run(&mut sim, 1, Input::default());
        assert_eq!(counters(&sim), ("1".into(), "0".into()));
        assert!(!sim.combat.callback_error);
        assert_eq!(
            sim.dropped_packs().next().map(|p| p.0),
            Some(crate::settings::Pack::Energy)
        );
        let p = drop_pos(&sim).unwrap();
        let body = sim.targets();
        assert_eq!(body.count, 1);
        assert_ne!(body.poses[0].count, 0);
        assert_eq!(body.instances[0][3], 0.);
        assert_eq!(sim.combat.range.live_ids().count(), 0);
        let (cry, mix) = sim.ctf_voice([p.0, p.1, p.2], 0.).unwrap();
        assert!(cry.starts_with(b"RIFF") && mix[0] > 0.);
        let cry = cry.to_vec();
        assert!(sim.ctf_voice([p.0, p.1, p.2], 0.).is_none());
        touch(&mut sim, p);
        assert_eq!(counters(&sim), ("1".into(), "1".into()));
        assert!(drop_pos(&sim).is_none());
        assert_ne!(sim.targets().poses[0].bones, body.poses[0].bones);
        let (clip, mix) = sim.ctf_voice([p.0, p.1, p.2], 0.).unwrap();
        assert!(clip.starts_with(b"RIFF") && mix[0] > 0.);
        assert!(clip != cry);
        assert!(sim.ctf_voice([p.0, p.1, p.2], 0.).is_none());
        sim.flag_key(true, 0., 0.).unwrap();
        sim.flag_key(false, 0., 0.).unwrap();
        run(&mut sim, 55, Input::default());
        assert_eq!(counters(&sim), ("1".into(), "0".into()));
        let p = drop_pos(&sim).unwrap();
        touch(&mut sim, p);
        assert_eq!(counters(&sim), ("1".into(), "1".into()));
        run(&mut sim, 580, Input::default());
        assert_eq!(sim.targets().return_fire, 1);
        let nexus = sim.hunters.as_ref().unwrap().nexus();
        touch(&mut sim, nexus);
        assert_eq!(counters(&sim), ("2".into(), "0".into()));
        let mut lines = vec![];
        for _ in 0..8 {
            let (line, clip) = sim.take_hud_notice();
            if line.contains("returned 1 flag") {
                assert!(clip.is_some());
            }
            lines.push(line);
        }
        assert!(
            lines.iter().any(|s| s.contains("returned 1 flag")),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|s| s.contains("now have 1 flag")),
            "{lines:?}"
        );
        assert_ne!(initial_clock, sim.clock_panel().unwrap().1);
        sim.hunters.as_mut().unwrap().expire_for_test();
        run(&mut sim, 1, Input::default());
        let results = sim.score_pixels().unwrap();
        assert_eq!(results.len(), 640 * 480 * 4);
        assert!(results.iter().any(|v| *v != 0));
        assert_eq!(sim.continue_button(), Some([478, 417, 115, 38]));
        while sim.hunters.as_mut().unwrap().take_notice().is_some() {}
        let original = sim.score_pixels().unwrap().to_vec();
        sim.message_key("u").unwrap();
        assert_ne!(sim.score_pixels().unwrap(), original);
        sim.message_key("discard").unwrap();
        let draft = sim.score_pixels().unwrap().to_vec();
        sim.debrief_click([400, 430]).unwrap();
        assert_ne!(sim.score_pixels().unwrap(), draft);
        sim.toggle_score().unwrap();
        assert!(!sim.match_closed());
        assert_eq!(sim.score_pixels().unwrap(), draft);
        sim.toggle_score().unwrap();
        assert_eq!(sim.score_pixels().unwrap(), original);
        let say = |s: &mut Simulation, text: &str| {
            s.message_key("u").unwrap();
            s.message_key(text).unwrap();
            s.message_key("\r").unwrap();
            s.hunters.as_mut().unwrap().take_notice()
        };
        assert!(say(&mut sim, "").is_none());
        for _ in 0..4 {
            assert_eq!(say(&mut sim, "hi %2").unwrap().line, "Player: hi %2");
        }
        assert!(say(&mut sim, "too soon")
            .unwrap()
            .line
            .contains("FLOOD PROTECTION"));
        run(&mut sim, (10.0 / STEP) as usize, Input::default());
        assert_eq!(say(&mut sim, "after").unwrap().line, "Player: after");
        run(&mut sim, 2, Input::default());
        assert!(sim.score_pixels().is_some());
        sim.toggle_score().unwrap();
        assert!(sim.score_pixels().is_none());
        assert_eq!(initial_clock, sim.clock_panel().unwrap().1);
        assert_eq!(counters(&sim), ("0".into(), "0".into()));
        assert_eq!(sim.targets().return_fire, 1);
        assert!(!sim.combat.callback_error);
        sim.hunters
            .as_mut()
            .unwrap()
            .bot_return_fixture(&mut sim.combat, &sim.world);
        // The bot starts on the outer lip of the platform with four
        // loose flags nearby. Only the task scripts control its return.
        run(&mut sim, 1, Input::default());
        assert_eq!(
            sim.hunters.as_ref().unwrap().bot_result(),
            (0., 5., Some(nexus))
        );
        let mount = bot_mount(&sim);
        assert!(mount[7] > 0.);
        assert!(
            (V(mount[4], mount[5], mount[6]) - sim.combat.range.roster().next().unwrap().center)
                .length()
                < 3.
        );
        for _ in 0..24 {
            run(&mut sim, 62, Input::default());
            if sim.hunters.as_ref().unwrap().bot_result().0 > 0. {
                break;
            }
        }
        let (score, flags, _) = sim.hunters.as_ref().unwrap().bot_result();
        assert_eq!((score, flags), (10., 1.));
        assert!(bot_mount(&sim)[7] < 0.);
        sim.hunters
            .as_mut()
            .unwrap()
            .valley_fixture(&mut sim.combat, &sim.world);
        let start = sim.combat.range.roster().next().unwrap().center;
        assert!(nexus.2 - start.2 > 60.);
        let mut detour = false;
        let mut climbing = false;
        for _ in 0..60 {
            run(&mut sim, 62, Input::default());
            let actor = sim.combat.range.roster().next().unwrap();
            detour |= (actor.center.0 - nexus.0).hypot(actor.center.1 - nexus.1) > 30.;
            climbing |= sim.combat.range.jetting(0) && sim.combat.range.energy_fraction(0) < 0.5;
            if sim.hunters.as_ref().unwrap().bot_result().0 > 0. {
                break;
            }
        }
        assert!(detour && climbing);
        let (score, flags, _) = sim.hunters.as_ref().unwrap().bot_result();
        assert_eq!((score, flags), (10., 1.));
        while sim.hunters.as_mut().unwrap().take_notice().is_some() {}
        sim.request_ctf_respawn().unwrap();
        run(&mut sim, 1, Input::default());
        assert_eq!(sim.combat.status.health, 0.);
        assert!(sim.combat.status.respawn > 9.9);
        let dead = sim.advance(0., Input::default());
        let view = sim.chase_view(&dead, 0., 0.);
        assert!(view.pose.count > 0, "{:?}", sim.combat.death_view());
        let (clip, mix) = sim.ctf_voice(dead.eye, 0.).unwrap();
        assert!(clip.starts_with(b"RIFF") && mix[0] > 0.);
        let turned = sim.chase_view(&dead, 1., 0.);
        assert_ne!(view.camera, turned.camera);
        assert_eq!(view.body, turned.body);
        assert_eq!(view.pose.bones, turned.pose.bones);
        assert_eq!(sim.combat.death_view().unwrap().1, 4.5);
        let feed: Vec<_> = std::iter::from_fn(|| sim.hunters.as_mut().unwrap().take_notice())
            .map(|n| n.line)
            .collect();
        assert!(
            feed.iter().any(|s| s.contains("test Player / suicide")),
            "{feed:?}"
        );
        assert!(drop_pos(&sim).is_some());
        let trigger = Input {
            fire: true,
            ..Default::default()
        };
        run(&mut sim, 1, trigger);
        assert_eq!(sim.combat.status.health, 0.);
        let later = sim.advance(0., Input::default());
        assert_ne!(view.pose.bones, sim.chase_view(&later, 0., 0.).pose.bones);
        for _ in 0..1400 {
            if sim.combat.status.respawn <= 0. {
                break;
            }
            run(&mut sim, 1, Input::default());
        }
        run(&mut sim, 1, trigger);
        run(&mut sim, 1, Input::default());
        assert!(sim.combat.status.health > 0.);
        assert!(sim.combat.death_view().is_none());
        assert_eq!(sim.combat.status.weapon, crate::combat::Weapon::Disc);
        assert_eq!(sim.targets().count, 1);
        sim.hunters.as_mut().unwrap().camp_for_test();
        let health = sim.combat.status.health;
        let damage = sim.combat.range.damage_fraction(0);
        run(&mut sim, 1, Input::default());
        assert!(sim.combat.status.health < health);
        assert!(sim.combat.range.damage_fraction(0) > damage);
        sim.load_cluster(&inv).unwrap();
        while sim.hunters.as_mut().unwrap().take_notice().is_some() {}
        assert_eq!(sim.chat_input(), (b'u', false));
        assert!(say(&mut sim, "   ").is_none());
        assert_eq!(say(&mut sim, "  Hello  ").unwrap().line, "Player: Hello");
        assert!(!sim.combat.callback_error);
    }

    fn run(s: &mut Simulation, steps: usize, input: Input) {
        for _ in 0..steps {
            s.advance(STEP, input);
        }
    }

    fn flood(s: &mut Simulation, depth: f32, viscosity: f32) {
        s.set_water(crate::Environment {
            water: [-100., -100., depth, 1.],
            extent: [200., 200., 0., 0.],
            tile: [32., 32., 1., viscosity],
            ..Default::default()
        });
    }

    #[test]
    fn repair_requires_energy_and_release_stops_healing() {
        let mut s = ramp(0.);
        s.combat.settings.repair = Some(crate::settings::Repair {
            scripts: repair::Scripts::fixture().into(),
            pack_file: String::new(),
            file: String::new(),
            textures: Default::default(),
            sounds: Default::default(),
            beam: [0.; 4],
            range: 5.,
            object: 0.01,
            player: 0.002,
            cutoff: 3.1,
            minimum: 3.,
        });
        s.combat.damage(0.25);
        let before = s.combat.status.health;
        let ammo = s.combat.status.ammo;
        s.combat.worn_pack = Some(crate::settings::Pack::Repair);
        s.equip_repair();
        let fire = Input {
            fire: true,
            ..Default::default()
        };
        run(&mut s, 30, fire);
        assert_eq!(s.combat.status.health, before);
        s.combat.energy = 0.;
        run(&mut s, 10, fire);
        assert_eq!(s.combat.status.health, before);
        s.combat.energy = 30.;
        run(&mut s, 10, fire);
        let after = s.combat.status.health;
        assert!(after > before && s.combat.energy < 30.);
        assert_eq!(s.repair_frame().unwrap().target, -1);
        run(&mut s, 1, Input::default());
        assert_eq!(s.repair_frame().unwrap().target, 0);
        run(&mut s, 10, fire);
        assert_eq!(s.combat.status.health, after);
        assert_eq!(s.combat.status.ammo, ammo);
    }
    #[test]
    fn underwater_walking_blends_by_depth_and_recovers_on_land() {
        let mut s = ramp(0.);
        for (depth, forward, right, speed) in [
            (3., 1., 0., 11.),
            (3., -1., 0., 10.),
            (3., 0., 1., 10.),
            (EYE * 0.5, 1., 0., 13.),
            (-1., 1., 0., 15.),
        ] {
            flood(&mut s, depth, 5.);
            run(
                &mut s,
                125,
                Input {
                    forward,
                    right,
                    ..Default::default()
                },
            );
            assert!(
                (s.velocity.length() - speed).abs() < 0.01,
                "{:?}",
                s.velocity
            );
        }
    }

    #[test]
    fn breathing_follows_head_depth_and_survives_brief_surface_crossings() {
        let mut s = ramp(0.);
        std::sync::Arc::get_mut(&mut s.combat.settings.ground)
            .unwrap()
            .breath_volume = 0.5;
        flood(&mut s, EYE - 0.1, 5.);
        run(&mut s, 20, Input::default());
        assert_eq!(s.ground_audio().breath, 0.);
        flood(&mut s, EYE + 0.1, 5.);
        run(&mut s, 5, Input::default());
        let partial = s.ground_audio().breath;
        assert!(partial > 0. && partial < 0.5);
        s.advance(0., Input::default());
        assert_eq!(s.ground_audio().breath, partial);
        run(&mut s, 15, Input::default());
        assert_eq!(s.ground_audio().breath, 0.5);
        flood(&mut s, 1., 5.);
        run(&mut s, 5, Input::default());
        let fading = s.ground_audio().breath;
        assert!(fading > 0. && fading < 0.5);
        flood(&mut s, 3., 5.);
        run(&mut s, 1, Input::default());
        assert!(s.ground_audio().breath > fading);
        s.reset();
        assert_eq!(s.ground_audio().breath, 0.);
        run(&mut s, 20, Input::default());
        s.combat.damage(1.);
        run(&mut s, 1, Input::default());
        assert_eq!(s.ground_audio().breath, 0.);
    }

    #[test]
    fn underwater_jet_lifts_and_uses_wet_drain_until_clear() {
        let mut s = ramp(0.);
        flood(&mut s, 5., 5.);
        let jet = Input {
            jet: true,
            ..Default::default()
        };
        run(&mut s, 4, jet);
        assert!((s.combat.energy - 59.4).abs() < 0.001);
        assert!(s.velocity.2 > 1.2);
        run(&mut s, 100, jet);
        assert!(s.pos.2 > 5.);
        let energy = s.combat.energy;
        run(&mut s, 4, jet);
        assert!((energy - s.combat.energy - 0.8).abs() < 0.001);
    }

    #[test]
    fn submerged_armour_sinks_and_viscosity_damps_momentum() {
        let drift = |viscosity| {
            let mut s = ramp(0.);
            flood(&mut s, 30., viscosity);
            s.pos.2 = 20.;
            s.support = None;
            s.velocity = V(10., 0., 0.);
            run(&mut s, 125, Input::default());
            s.velocity
        };
        let still = drift(0.);
        assert!((still.2 + 18.).abs() < 0.001);
        let ocean = drift(5.);
        let river = drift(15.);
        assert!(0. < river.0 && river.0 < ocean.0 && ocean.0 < still.0);
        assert!(still.2 < ocean.2 && ocean.2 < river.2 && river.2 < 0.);
    }

    #[test]
    fn replay_steps_probe_recorded_feet_without_moving_the_simulation() {
        let mut s = ramp(0.);
        let start = s.pos;
        s.world.insert_surface(
            V(-5., -5., 2.),
            V(5., -5., 2.),
            V(0., 5., 2.),
            Surface::Metal,
        );
        let (audio, contact) = s.replay_listener([0., 0., 4.], [0., 0., 2.08], 0., 0.032, None);
        assert!(contact);
        assert_eq!(audio.steps, Surface::Metal as u32);
        assert!(
            !s.replay_listener([0., 0., 6.], [0., 0., 4.], 0., -1., None)
                .1
        );
        assert_eq!(s.pos, start);
    }

    #[test]
    fn landing_uses_the_supporting_triangle_and_expires_next_frame() {
        let mut s = ramp(0.);
        s.world.insert_surface(
            V(-5., -5., 2.),
            V(5., -5., 2.),
            V(0., 5., 2.),
            Surface::Metal,
        );
        s.pos = UP * 2.08;
        s.velocity = UP * -12.;
        s.support = None;
        let state = s.advance(STEP * 3., Input::default());
        assert_ne!(state.combat.events & crate::combat::LAND, 0);
        assert_eq!(s.ground_audio().steps, 2);
        assert_eq!(s.ground_audio().landing, 3);
        s.advance(STEP, Input::default());
        assert_eq!(s.ground_audio().landing, 0);
    }

    #[test]
    #[ignore = "requires local base installer"]
    fn blaster_shares_jet_energy_and_recovers_on_held_fire() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        let mut sim = Simulation::from_world(world, settings);
        assert!(sim.place([0., 0., 10.]));
        sim.advance(
            0.,
            Input {
                select: Some(crate::combat::Weapon::Blaster),
                ..Default::default()
            },
        );
        run(&mut sim, 70, Input::default());
        assert_eq!(sim.weapon_hud(), (Some(35), ""));
        assert_eq!(sim.reticle(), Some(36));
        let fire = Input {
            fire: true,
            pitch: 1.3,
            ..Default::default()
        };
        sim.combat.energy = 8.;
        let state = sim.advance(STEP, Input { jet: true, ..fire });
        assert_ne!(state.combat.events & crate::combat::FIRE, 0);
        assert!(
            (sim.combat.energy - 3.8).abs() < 0.001,
            "{}",
            sim.combat.energy
        );
        assert!(sim.tracers().iter().any(|t| t[3] > 0. && t[7] == 1.));
        sim.combat.energy = 0.;
        for _ in 0..120 {
            let before = sim.combat.energy;
            let state = sim.advance(STEP, fire);
            if state.combat.events & crate::combat::FIRE != 0 {
                assert!(before >= 4.);
                assert!((sim.combat.energy - (before - 4. + 0.064)).abs() < 0.001);
                return;
            }
        }
        panic!("held blaster did not resume after recharge");
    }

    #[test]
    #[ignore]
    fn scripted_death_clears_huds_and_releases_current_kit() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        let mut sim = Simulation::from_world(world, settings);
        assert!(sim.place([0., 0., 10.]));
        assert!(sim.queue_loadout(8));
        sim.combat.resupply();
        run(&mut sim, 1, Input::default());
        let counts = sim.inventory_panel().rows.map(|r| r.ammo);
        let guns = sim.weapon_list().collect::<Vec<_>>();
        assert!(sim.pack_icon() > 0 && !guns.is_empty() && sim.inventory_panel().count == 4);
        assert!(sim.queue_loadout(2));
        sim.set_hud_menu(true).unwrap();
        sim.combat.damage(10.);
        assert_eq!(sim.combat.status.health, 0.);
        assert_eq!(sim.combat.status.respawn, 2.);
        assert!(sim.take_close_inventory());
        assert!(!sim.take_close_inventory());
        assert_eq!(sim.inventory_panel().count, 0);
        assert_eq!(sim.weapon_list().count(), 0);
        assert_eq!(sim.weapon_hud(), (None, ""));
        assert_eq!(sim.pack_icon(), 0);
        let fire = Input {
            fire: true,
            ..Default::default()
        };
        run(&mut sim, 249, fire);
        assert_eq!(sim.combat.status.health, 0.);
        assert_eq!(sim.weapon_list().count(), 0);
        assert_eq!(sim.inventory_panel().count, 0);
        run(&mut sim, 5, fire);
        assert_eq!(sim.combat.status.respawn, 0.);
        assert_eq!(sim.combat.status.health, 0.);
        run(&mut sim, 1, Input::default());
        assert_eq!(sim.combat.status.health, 0.);
        sim.combat.observer_trigger(4, true).unwrap();
        run(&mut sim, 1, Input::default());
        assert_eq!(sim.combat.status.health, 0.);
        sim.advance(0., fire);
        run(&mut sim, 2, fire);
        assert_eq!(sim.combat.status.health, sim.max_health());
        assert_eq!(sim.loadout_indices(), (8, 2));
        assert_eq!(sim.inventory_panel().rows.map(|r| r.ammo), counts);
        assert_eq!(sim.weapon_list().collect::<Vec<_>>(), guns);
        assert!(sim.pack_icon() > 0);
        for press in [
            Input {
                jump: true,
                ..Default::default()
            },
            Input {
                jet: true,
                ..Default::default()
            },
        ] {
            sim.combat.damage(10.);
            run(&mut sim, 250, Input::default());
            assert_eq!(sim.combat.status.health, 0.);
            assert_eq!(sim.combat.status.respawn, 0.);
            run(&mut sim, 3, press);
            assert_eq!(sim.combat.status.health, sim.max_health());
            assert!(!sim.jetting && sim.velocity.2 <= 0.);
        }
    }
    #[test]
    fn manual_reset_rearms_but_respawn_stops_return_fire() {
        let mut s = ramp(0.);
        assert!(s.place_target(0., -0.12, 1));
        s.toggle_return_fire();
        run(&mut s, 135, Input::default());
        assert!(s.combat.status.health < s.max_health());
        s.reset();
        assert_eq!(s.targets().return_fire, 1);
        assert_eq!(s.combat.status.health, s.max_health());
        run(&mut s, 550, Input::default());
        assert_eq!(s.targets().return_fire, 0);
        assert_eq!(s.targets().count, 1);
        assert_eq!(s.combat.status.health, s.max_health());
    }

    #[test]
    fn two_close_blasts_kill_and_respawn() {
        let mut s = ramp(0.);
        let down = Input {
            fire: true,
            pitch: -std::f32::consts::FRAC_PI_2,
            ..Input::default()
        };
        run(&mut s, 5, down);
        assert_eq!(s.combat.status.ammo, 14);
        assert!(s.combat.status.health > 0. && s.combat.status.health < 0.33);
        assert!(s.velocity.2 > 10.);
        run(&mut s, 300, Input::default());
        run(&mut s, 5, down);
        assert_eq!(s.combat.status.health, 0.);
        assert!(s.combat.status.respawn > 2.);
        run(&mut s, 320, Input::default());
        assert_eq!(s.combat.status.ammo, 15);
        assert_eq!(s.combat.status.health, 0.66);
        assert!(s.support.is_some());
    }

    #[test]
    fn walk_brake_and_buffer_short_jump() {
        let mut s = ramp(0.);
        run(
            &mut s,
            100,
            Input {
                forward: 1.,
                ..Input::default()
            },
        );
        assert!((s.velocity.1 - 15.).abs() < 0.01);
        run(&mut s, 60, Input::default());
        assert!(s.velocity.length() < 0.01);
        s.advance(
            0.002,
            Input {
                jump: true,
                ..Input::default()
            },
        );
        s.advance(0.006, Input::default());
        assert!(s.velocity.2 > 8.);
        run(&mut s, 130, Input::default());
        assert!(s.support.is_some() && s.pos.2.abs() < 0.001);
    }

    #[test]
    fn skiing_accelerates_on_a_slope_and_coasts_on_flat() {
        let ski = Input {
            jump: true,
            ..Input::default()
        };
        let mut s = ramp(0.4);
        run(&mut s, 250, ski);
        assert!(s.velocity.1 > 10. && s.velocity.2 < 0.);
        let mut flat = ramp(0.);
        flat.velocity = V(0., 21., 0.);
        run(&mut flat, 250, ski);
        assert!((flat.velocity.1 - 21.).abs() < 0.01);
    }

    #[test]
    fn jet_lifts_depletes_and_recharges() {
        let mut s = ramp(0.);
        let jet = Input {
            jet: true,
            ..Input::default()
        };
        run(&mut s, 125, jet);
        assert!(s.pos.2 > 3. && (s.combat.energy - 35.).abs() < 0.01);
        run(&mut s, 180, jet);
        assert!(s.exhausted && !s.jetting);
        run(&mut s, 1000, Input::default());
        assert_eq!(s.combat.energy, s.max_energy());
        assert!(s.support.is_some());
    }

    #[test]
    fn forward_jet_lifts_from_rest() {
        let mut s = ramp(0.);
        run(
            &mut s,
            125,
            Input {
                forward: 1.,
                jet: true,
                ..Input::default()
            },
        );
        assert!(s.pos.2 > 0.5 && s.velocity.1 > 5. && s.support.is_none());
    }

    #[test]
    fn ceiling_stops_jet_and_is_not_ground() {
        let mut s = ramp(0.);
        s.world
            .insert(V(-10., -10., 4.), V(10., -10., 4.), V(0., 10., 4.));
        run(
            &mut s,
            200,
            Input {
                jet: true,
                ..Input::default()
            },
        );
        assert!((s.pos.2 - 1.7).abs() < 0.001);
        assert!(s.velocity.2.abs() < 0.001 && s.support.is_none());
    }

    #[test]
    fn same_trace_at_sixty_and_two_hundred_fps() {
        let trace = |hz: usize| {
            let mut s = ramp(0.);
            for i in 0..hz * 3 {
                s.advance(
                    1. / hz as f64,
                    Input {
                        forward: 1.,
                        jump: i >= hz,
                        jet: i >= hz * 2,
                        ..Input::default()
                    },
                );
            }
            (s.pos, s.velocity, s.combat.energy)
        };
        assert_eq!(trace(60), trace(200));
    }

    #[test]
    fn brief_contact_loss_preserves_stride_but_a_drop_enters_fall() {
        let mut s = ramp(0.);
        run(
            &mut s,
            40,
            Input {
                forward: 1.,
                ..Default::default()
            },
        );
        let elapsed = s.animation.playback.seconds;
        s.support = None;
        for _ in 0..8 {
            s.animate_player(Input::default(), false, false);
        }
        assert_eq!(s.animation.playback.motion, Motion::Run);
        assert!(s.animation.playback.seconds > elapsed);
        for _ in 0..8 {
            s.animate_player(Input::default(), false, false);
        }
        assert_eq!(s.animation.playback.motion, Motion::Fall);
    }

    #[test]
    fn player_animation_tracks_takeoff_fall_ski_jet_and_landing() {
        let mut s = ramp(0.);
        let jump = Input {
            jump: true,
            ..Default::default()
        };
        run(&mut s, 2, jump);
        assert_eq!(s.animation.playback.motion, Motion::StandJump);
        run(&mut s, 60, Input::default());
        assert_eq!(s.animation.playback.motion, Motion::Fall);
        for _ in 0..60 {
            run(&mut s, 1, Input::default());
            if s.support.is_some() {
                break;
            }
        }
        assert_eq!(s.animation.playback.motion, Motion::Land);
        run(
            &mut s,
            40,
            Input {
                forward: 1.,
                ..Default::default()
            },
        );
        assert_eq!(s.animation.playback.motion, Motion::Run);
        run(&mut s, 2, jump);
        assert_eq!(s.animation.playback.motion, Motion::Jump);
        run(&mut s, 115, jump);
        assert_eq!(s.animation.playback.motion, Motion::Ski);
        run(
            &mut s,
            20,
            Input {
                jet: true,
                ..Default::default()
            },
        );
        assert_eq!(s.animation.playback.motion, Motion::Jet);
        s.reset();
        assert_eq!(s.animation.playback.motion, Motion::Idle);
    }

    #[test]
    fn chase_camera_retracts_at_walls_and_returns_to_the_script_limit() {
        let mut sim = ramp(0.);
        let state = sim.advance(0., Input::default());
        let [x, y, z] = state.eye;
        let distance = |view: &ChaseView| {
            let [a, b, c] = view.camera;
            V(x - a, y - b, z - c).length()
        };
        assert!((distance(&sim.chase_view(&state, 0., 0.)) - 3.).abs() < 0.001);
        sim.world
            .insert(V(-10., -2., -2.), V(10., -2., -2.), V(0., -2., 10.));
        let view = sim.chase_view(&state, 0., 0.);
        assert!(view.camera[1] > -1.85 && view.camera[1] < -1.);
        let reverse = sim.chase_view(&state, std::f32::consts::PI, 0.);
        assert!((distance(&reverse) - 3.).abs() < 0.001);
        // A close wall in front shifts the reticle to the actual impact.
        assert!(reverse.reticle_drop > view.reticle_drop);
        sim.world
            .insert(V(-10., -0.7, -2.), V(10., -0.7, -2.), V(0., -0.7, 10.));
        assert_eq!(sim.chase_view(&state, 0., 0.).camera, [0.; 3]);
        assert_eq!(sim.advance(0., Input::default()).eye, state.eye);
    }

    #[test]
    fn chase_camera_respects_ceiling_and_custom_armour_distance() {
        let mut sim = ramp(0.);
        sim.combat.settings.tuning.armour.camera_distance = 2.;
        let state = sim.advance(0., Input::default());
        let view = sim.chase_view(&state, 0., 0.);
        assert!((view.camera[1] + 1.92).abs() < 0.001);
        sim.world
            .insert(V(-10., -10., 3.5), V(10., -10., 3.5), V(0., 10., 3.5));
        let above = sim.chase_view(&state, 0., -1.2);
        assert!(above.camera[2] > 2.9 && above.camera[2] < 3.4);
        assert!(above.reticle_drop.is_finite());
    }

    #[test]
    fn high_speed_wall_hit_preserves_slide() {
        let mut s = ramp(0.);
        s.world
            .insert(V(-10., 2., -1.), V(10., 2., -1.), V(0., 2., 8.));
        s.velocity = V(5., 65., 0.);
        run(
            &mut s,
            10,
            Input {
                jump: true,
                ..Input::default()
            },
        );
        assert!(s.pos.1 <= 1.401 && s.pos.1 > 1.39);
        assert!((s.velocity.0 - 5.).abs() < 0.05);
    }

    #[test]
    #[ignore = "local game"]
    fn concussion_releases_worn_pack() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        let mut sim = Simulation::from_world(world, settings);
        assert!(sim.queue_loadout(6));
        sim.combat.resupply();
        let pack = sim.combat.worn_pack.unwrap();
        for _ in 0..125 {
            sim.advance(STEP, Input::default());
        }
        for down in [true, false] {
            sim.grenade_key(down, 0., -1.55).unwrap();
        }
        for _ in 0..250 {
            sim.advance(STEP, Input::default());
        }
        assert!(sim.combat.worn_pack.is_none());
        assert_eq!(sim.dropped_packs().next().unwrap().0, pack);
    }
    #[test]
    #[ignore = "requires local installer"]
    fn hunters_beacon() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let (t, _, mode) = inv.hunters("dusttodust").unwrap();
        let mesh = inv.interiors(&t.instances).unwrap();
        let mut sim = Simulation::new(&t, &mesh, settings);
        sim.start_hunters(mode).unwrap();
        for _ in 0..100 {
            sim.advance(0.016, Input::default());
        }
        assert_eq!(sim.combat.stock.items["beacon"], 0);
        sim.beacon_key(0., -1.42).unwrap();
        assert_eq!(sim.combat.beacon_frames().count(), 0);
        let index = sim.settings().favourite_indices().next().unwrap();
        assert!(sim.order_loadout(index, false));
        sim.combat.resupply();
        assert!(sim.combat.stock.items["beacon"] > 0);
        sim.beacon_key(0., -1.42).unwrap();
        assert_eq!(sim.combat.beacon_frames().count(), 1);
        let b = sim.combat.beacon_frames().next().unwrap();
        assert!(b.friendly && !b.marker);
        let (_, n) = sim
            .world
            .cast_normal(sim.pos + UP * sim.combat.eye_height(), UP * (-3.))
            .unwrap();
        assert!(n.dot(V(b.normal[0], b.normal[1], b.normal[2])) > 0.99);
        sim.beacon_key(0., -1.42).unwrap();
        assert!(sim.combat.beacon_frames().next().unwrap().marker);
    }
}
