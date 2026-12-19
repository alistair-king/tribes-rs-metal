// Local prototype only. Script values are from LightMaleHumanArmor in
// scripts/player.cs. Native force integration and network prediction are unknown.
use crate::{
    collision::{World, UP, V},
    settings::{ground::Surface, Settings},
    Mesh, Terrain,
};

// Four solver steps per provisional 32 ms energy interval. Neither value
// establishes a server tick. Keep display time out of the dynamics.
const STEP: f64 = 0.008;
const DT: f32 = STEP as f32;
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

#[derive(Default)]
struct RepairTool {
    equipped: bool,
    delay: f32,
    held: bool,
    frame: RepairFrame,
    open: f32,
    spin: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct RepairFrame {
    // Positive IDs are one-based generators, -1 is the player, 0 is idle.
    pub target: i32,
    pub distance: f32,
    pub fraction: f32,
}

pub struct Simulation {
    repair: RepairTool,
    launcher: Option<crate::shape::launcher::Tracks>,
    world: World,
    rooms: Vec<ListenerRoom>,
    ambient_paths: Vec<String>,
    rain: Option<(u32, f32)>,
    emitters: Vec<crate::environment::emitter::Emitter>,
    emitter_frames: Vec<crate::EmitterFrame>,
    outside_gain: f32,
    combat: crate::combat::Combat,
    spawn: V,
    pos: V,
    last: V,
    velocity: V,
    support: Option<(V, Surface)>,
    ground_audio: GroundAudio,
    wake: crate::trail::PlayerWake,
    liquid_density: f32,
    viscosity: f32,
    energy: f32,
    accumulator: f64,
    jump_down: bool,
    pending_jump: bool,
    jetting: bool,
    exhausted: bool,
}

impl Simulation {
    /// Build before appending non-solid foliage to the render mesh.
    pub fn new(terrain: &Terrain, structures: &Mesh, settings: Settings) -> Self {
        let mut sim = Self::from_world(World::new(terrain, structures, &settings.ground), settings);
        sim.emitters = terrain.emitters.clone();
        sim.emitter_frames
            .resize(sim.emitters.len(), Default::default());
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
        if let (Some(mission), Some(rain)) = (&terrain.rain, &settings.rain) {
            sim.ambient_paths.push(rain.path.clone());
            sim.rain = Some((
                sim.ambient_paths.len() as u32,
                rain.volume * mission.fraction,
            ));
        }
        sim
    }

    pub fn emitter_paths(&self) -> impl Iterator<Item = &str> {
        self.emitters.iter().map(|source| source.path.as_str())
    }
    pub fn emitter_frames(&self) -> &[crate::EmitterFrame] {
        &self.emitter_frames
    }
    pub fn ambient_paths(&self) -> &[String] {
        &self.ambient_paths
    }

    pub fn has_rooms(&self) -> bool {
        !self.rooms.is_empty()
    }
    fn from_world(world: World, settings: Settings) -> Self {
        let energy = settings.tuning.armour.capacity;
        Self {
            world,
            rooms: Vec::new(),
            ambient_paths: Vec::new(),
            rain: None,
            emitters: Vec::new(),
            emitter_frames: Vec::new(),
            outside_gain: 0.,
            launcher: None,
            repair: Default::default(),
            combat: crate::combat::Combat::new(Default::default(), settings),
            spawn: V::default(),
            pos: V::default(),
            last: V::default(),
            velocity: V::default(),
            support: None,
            ground_audio: Default::default(),
            wake: Default::default(),
            liquid_density: 0.,
            viscosity: 0.,
            energy,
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
    pub fn launcher_poses(&self) -> [[[f32; 8]; 3]; 13] {
        self.launcher
            .as_ref()
            .map_or([crate::shape::launcher::REST; 13], |a| {
                self.combat.launcher_poses(a)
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
    pub fn tracers(&self) -> [[f32; 8]; 32] {
        self.combat.tracers.map(|t| t.0)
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
        let Some(entries) = &self.combat.settings.water_entry else {
            return [&[]; 4];
        };
        self.combat.splash[weapon as usize].frame(&entries[weapon as usize], self.combat.water)
    }
    pub fn player_splash(&mut self) -> [&[[f32; 12]]; 4] {
        let Some(config) = self.combat.settings.player_water.as_ref() else {
            return [&[]; 4];
        };
        self.wake.frame(config, self.combat.water)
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
    pub fn projectile_audio(&self, eye: [f32; 3]) -> [f32; 11] {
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
    pub fn weapon_cycle(&self) -> f32 {
        self.combat.settings.graphs[self.combat.status.weapon as usize].cycle
    }
    pub fn set_water(&mut self, env: crate::Environment) {
        self.combat.water = crate::combat::Water::from_environment(env);
        self.liquid_density = env.tile[2];
        self.viscosity = env.tile[3];
    }
    /// Place the player on the nearest surface below the free camera.
    pub fn place(&mut self, eye: [f32; 3]) -> bool {
        let [x, y, z] = eye;
        if x.abs() > 1023. || y.abs() > 1023. {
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
    pub fn place_target(&mut self, yaw: f32, pitch: f32, armour: usize) -> bool {
        if self.combat.status.health <= 0. {
            return false;
        }
        let (s, c) = yaw.sin_cos();
        let (z, h) = pitch.sin_cos();
        self.combat.range.place(
            &self.world,
            &self.combat.settings.damage,
            self.pos + UP * EYE,
            V(s * h, c * h, z),
            armour,
        )
    }
    pub fn cycle_target_motion(&mut self) {
        self.combat.range.cycle_motion();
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
        self.combat.clear_targets();
    }
    pub fn targets(&self) -> crate::TargetFrame {
        self.combat.range.frame()
    }
    pub fn equip_repair(&mut self) {
        if self.combat.status.health <= 0. || self.repair.equipped {
            return;
        }
        if let Some(r) = &self.combat.settings.repair {
            self.repair = RepairTool {
                equipped: true,
                delay: r.activate,
                ..Default::default()
            };
        }
    }
    pub fn repair_frame(&self) -> Option<RepairFrame> {
        self.repair.equipped.then_some(self.repair.frame)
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
    fn apply_repair(&mut self, fire: bool, aim: V) {
        let tool = &mut self.repair;
        tool.frame = RepairFrame::default();
        if !tool.equipped {
            return;
        }
        let Some(r) = &self.combat.settings.repair else {
            return;
        };
        tool.delay = (tool.delay - DT).max(0.);
        if !fire || self.energy <= r.cutoff {
            if tool.held {
                tool.delay = r.release;
            }
            tool.held = false;
            return;
        }
        if tool.delay > 0. {
            return;
        }
        tool.held = true;
        let eye = self.pos + UP * EYE;
        let hit = self
            .combat
            .range
            .sweep(&self.world, eye, aim * r.range, None, None);
        if let Some(h) = hit.as_ref().filter(|h| h.generator != 0) {
            if let Some(g) = &self.combat.settings.generator {
                if let Some(fraction) =
                    self.combat
                        .generators
                        .repair(g, h.generator, r.object * DT / ENERGY_INTERVAL)
                {
                    tool.frame = RepairFrame {
                        target: h.generator.trailing_zeros() as i32 + 1,
                        distance: (h.point - eye).length(),
                        fraction,
                    };
                }
            }
        } else if hit.is_none_or(|h| h.target.is_none()) {
            let max = self.combat.settings.tuning.armour.health;
            let health = &mut self.combat.status.health;
            if *health < max {
                *health = (*health + r.player * DT / ENERGY_INTERVAL).min(max);
                tool.frame = RepairFrame {
                    target: -1,
                    distance: 0.,
                    fraction: *health / max,
                };
            }
        }
        let drain = if tool.frame.target != 0 {
            r.drain
        } else {
            r.scan
        };
        self.energy = (self.energy - drain * DT).max(0.);
    }
    pub fn restore_generators(&mut self) {
        self.world.destroyed = 0;
        self.combat.generators = Default::default();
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
    pub fn reset(&mut self) {
        self.repair = Default::default();
        let fragments = std::mem::take(&mut self.combat.fragments);
        let generators = self.combat.generators;
        let mut range = std::mem::take(&mut self.combat.range);
        range.reset();
        self.combat = crate::combat::Combat::new(self.combat.water, self.combat.settings.clone());
        self.combat.fragments = fragments;
        self.combat.generators = generators;
        self.combat.range = range;
        self.ground_audio = Default::default();
        self.wake = Default::default();
        self.pos = self.spawn - UP * 0.001;
        self.velocity = V::default();
        self.support = self.world.resolve(&mut self.pos, &mut self.velocity);
        self.last = self.pos;
        self.energy = self.combat.settings.tuning.armour.capacity;
        self.accumulator = 0.;
        self.jump_down = false;
        self.pending_jump = false;
        self.jetting = false;
        self.exhausted = false;
    }
    pub fn advance(&mut self, seconds: f64, input: Input) -> State {
        self.ground_audio.landing = 0;
        self.ground_audio.splash = 0;
        if input.select.is_some() {
            self.repair = Default::default();
        }
        self.combat.input(input.fire && !self.repair.equipped);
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
            self.step(input);
            self.update_listener();
        }
        let eye = self.last + (self.pos - self.last) * (self.accumulator / STEP) as f32 + UP * EYE;
        let (sin, cos) = input.yaw.sin_cos();
        for (source, frame) in self.emitters.iter_mut().zip(&mut self.emitter_frames) {
            *frame = source.advance(elapsed, eye, V(cos, -sin, 0.), self.outside_gain);
        }
        let V(x, y, z) = self.velocity;
        State {
            eye: [eye.0, eye.1, eye.2],
            combat: self.combat.status,
            velocity: [x, y, z],
            energy: self.energy,
            grounded: self.support.is_some(),
            jetting: self.jetting,
        }
    }
    fn update_listener(&mut self) {
        // Keep the loop phase through brief surface crossings. Only the
        // listener's head matters, even if the feet are already wading.
        let change = DT / 0.12;
        let eye = self.pos + UP * EYE;
        let submerged = self.combat.water.submerged(eye);
        let room = if submerged || self.combat.status.health <= 0. {
            None
        } else {
            self.rooms
                .iter()
                .find(|room| room.bounds.contains([eye.0, eye.1, eye.2]))
        };
        let outside = if room.is_none() && !submerged && self.combat.status.health > 0. {
            1.
        } else {
            0.
        };
        self.outside_gain += (outside - self.outside_gain).clamp(-DT / 0.3, DT / 0.3);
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
        if self.combat.status.health <= 0. {
            audio.ambient_gain = 0.;
        }
        let step = DT / 0.3;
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
        if self.combat.status.health <= 0. {
            *gain = 0.;
        } else if submerged {
            *gain = (*gain + change).min(1.);
        } else {
            *gain = (*gain - change).max(0.);
        }
    }
    fn step(&mut self, input: Input) {
        if let Some(config) = &self.combat.settings.player_water {
            self.wake.age(config, DT);
        }
        let (sin, cos) = input.yaw.sin_cos();
        let forward = V(sin, cos, 0.);
        let right = V(cos, -sin, 0.);
        let (elevation, flat) = input.pitch.sin_cos();
        self.combat.hold(input.fire && !self.repair.equipped);
        self.combat.tick(
            DT,
            &self.world,
            self.pos + UP * EYE,
            &mut self.velocity,
            forward * flat + UP * elevation,
        );
        if self.combat.status.health > 0. {
            self.repair_step(input.fire, forward * flat + UP * elevation);
        } else {
            self.repair = Default::default();
        }
        self.world.destroyed = self.combat.generators.destroyed;
        if self.combat.status.health <= 0. {
            self.jetting = false;
            self.combat.status.respawn -= DT;
            if self.combat.status.respawn <= 0. {
                // Leave time to reposition after a lethal volley.
                self.combat.range.armed = false;
                self.reset();
            }
            return;
        }
        let mut a = self.combat.settings.tuning.armour;
        let mut gravity = self.combat.settings.tuning.gravity;
        let mut v = self.velocity;
        let mut vertical = 1.;
        // Approximate immersion from feet to eye. Apply fluid resistance
        // before traction so a grounded player can still reach walking speed.
        let coverage = (self.combat.water.depth(self.pos) / EYE).min(1.);
        if coverage > 0. {
            let wet = a.underwater;
            let blend = |dry: f32, submerged: f32| dry + coverage * (submerged - dry);
            a.forward = blend(a.forward, wet.forward);
            a.backward = blend(a.backward, wet.backward);
            a.side = blend(a.side, wet.side);
            a.jet = blend(a.jet, wet.jet);
            a.drain = blend(a.drain, wet.drain);
            vertical = blend(1., wet.vertical);
            gravity *= 1. - coverage * self.liquid_density / wet.density;
            v = v * (-coverage * self.viscosity * wet.drag * DT).exp();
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
        self.jetting = input.jet && !self.exhausted && self.energy >= a.min_jet;
        if self.jetting {
            // Reserve lift when taking off. At 80% horizontal thrust from
            // rest the remaining vertical component cannot overcome gravity.
            let tilt = if v.2 < 2. { a.tilt.min(0.5) } else { a.tilt };
            let lateral = wish * (tilt * (1. - v.dot(wish) / a.jet_speed).clamp(0., 1.));
            let thrust = lateral + UP * (vertical * (1. - lateral.dot(lateral)).sqrt());
            v = v + thrust * (a.jet * DT);
            self.energy = (self.energy - a.drain * DT / ENERGY_INTERVAL).max(0.);
            if self.energy < a.min_jet {
                self.exhausted = true;
            }
        } else {
            self.energy = (self.energy + a.recharge * DT / ENERGY_INTERVAL).min(a.capacity);
        }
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
            let was_wet = self.combat.water.submerged(self.pos);
            self.pos = self.pos + v * (DT / steps as f32);
            let before = v;
            self.support = self.world.resolve(&mut self.pos, &mut v);
            let impact = (before - v).length();
            let wet = self.combat.water.submerged(self.pos);
            if was_wet != wet {
                let cue = self.combat.settings.ground.crossing(was_wet, wet, before.2);
                if cue != 0 {
                    self.ground_audio.splash = cue;
                }
            }
            if let Some((_, surface)) = self.support.filter(|_| airborne && impact > 5.) {
                self.combat.status.events |= crate::combat::LAND;
                if !wet {
                    self.ground_audio.landing = surface as u32 + 1;
                }
            }
            if impact > a.impact {
                self.combat.damage((impact - a.impact) * a.damage_scale);
            }
        }
        if let Some(config) = &self.combat.settings.player_water {
            self.wake
                .travel(config, self.combat.water, self.last, self.pos, DT);
        }
        self.velocity = v;
        if self.pos.2 < -100. || self.pos.0.abs() > 1023. || self.pos.1.abs() > 1023. {
            self.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            file: String::new(),
            textures: Default::default(),
            sounds: Default::default(),
            beam: [0.; 4],
            range: 5.,
            object: 0.01,
            player: 0.002,
            cutoff: 3.1,
            activate: 0.25,
            drain: 9.,
            scan: 3.,
            release: 0.2,
        });
        s.combat.damage(0.25);
        let before = s.combat.status.health;
        let ammo = s.combat.status.ammo;
        s.equip_repair();
        let fire = Input {
            fire: true,
            ..Default::default()
        };
        run(&mut s, 30, fire);
        assert_eq!(s.combat.status.health, before);
        s.energy = 0.;
        run(&mut s, 10, fire);
        assert_eq!(s.combat.status.health, before);
        s.energy = 30.;
        run(&mut s, 10, fire);
        let after = s.combat.status.health;
        assert!(after > before && s.energy < 30.);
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
        assert!((s.energy - 59.4).abs() < 0.001);
        assert!(s.velocity.2 > 1.2);
        run(&mut s, 100, jet);
        assert!(s.pos.2 > 5.);
        let energy = s.energy;
        run(&mut s, 4, jet);
        assert!((energy - s.energy - 0.8).abs() < 0.001);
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
        assert!(s.pos.2 > 3. && (s.energy - 35.).abs() < 0.01);
        run(&mut s, 180, jet);
        assert!(s.exhausted && !s.jetting);
        run(&mut s, 1000, Input::default());
        assert_eq!(s.energy, s.max_energy());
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
            (s.pos, s.velocity, s.energy)
        };
        assert_eq!(trace(60), trace(200));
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
}
