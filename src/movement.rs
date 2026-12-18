// Local prototype only. Script values are from LightMaleHumanArmor in
// scripts/player.cs. Native force integration and network prediction are unknown.
use crate::{
    collision::{World, UP, V},
    settings::Settings,
    Mesh, Terrain,
};

// Four solver steps per provisional 32 ms energy interval. Neither value
// establishes a server tick. Keep display time out of the dynamics.
const STEP: f64 = 0.008;
const DT: f32 = STEP as f32;
const ENERGY_INTERVAL: f32 = 0.032;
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

pub struct Simulation {
    launcher: Option<crate::shape::launcher::Tracks>,
    world: World,
    combat: crate::combat::Combat,
    spawn: V,
    pos: V,
    last: V,
    velocity: V,
    support: Option<V>,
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
        Self::from_world(World::new(terrain, structures), settings)
    }
    fn from_world(world: World, settings: Settings) -> Self {
        let energy = settings.tuning.armour.capacity;
        Self {
            world,
            launcher: None,
            combat: crate::combat::Combat::new(Default::default(), settings),
            spawn: V::default(),
            pos: V::default(),
            last: V::default(),
            velocity: V::default(),
            support: None,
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
    pub fn projectile_audio(&self, [x, y, z]: [f32; 3]) -> [f32; 11] {
        self.combat.projectile_audio(V(x, y, z))
    }
    pub fn state_sound(&self) -> u32 {
        self.combat.state_sound()
    }
    pub fn weapon_cycle(&self) -> f32 {
        self.combat.settings.graphs[self.combat.status.weapon as usize].cycle
    }
    pub fn set_water(&mut self, env: crate::Environment) {
        self.combat.water = crate::combat::Water::from_environment(env);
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
    pub fn reset(&mut self) {
        let mut range = std::mem::take(&mut self.combat.range);
        range.reset();
        self.combat = crate::combat::Combat::new(self.combat.water, self.combat.settings.clone());
        self.combat.range = range;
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
        self.combat.input(input.fire);
        if let Some(weapon) = input.select {
            self.combat.select(weapon);
        }
        self.pending_jump |= input.jump && !self.jump_down;
        self.jump_down = input.jump;
        self.accumulator += seconds.clamp(0., 0.1);
        while self.accumulator + 1e-12 >= STEP {
            self.accumulator -= STEP;
            self.last = self.pos;
            self.step(input);
        }
        let eye = self.last + (self.pos - self.last) * (self.accumulator / STEP) as f32 + UP * EYE;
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
    fn step(&mut self, input: Input) {
        let (sin, cos) = input.yaw.sin_cos();
        let forward = V(sin, cos, 0.);
        let right = V(cos, -sin, 0.);
        let (elevation, flat) = input.pitch.sin_cos();
        self.combat.hold(input.fire);
        self.combat.tick(
            DT,
            &self.world,
            self.pos + UP * EYE,
            &mut self.velocity,
            forward * flat + UP * elevation,
        );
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
        let a = self.combat.settings.tuning.armour;
        let gravity = self.combat.settings.tuning.gravity;
        let axes = V(input.forward, input.right, 0.).limited(1.);
        let wish = forward * axes.0 + right * axes.1;
        let mut v = self.velocity;
        let jump = std::mem::take(&mut self.pending_jump);
        if let Some(n) = self.support {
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
            let thrust = lateral + UP * (1. - lateral.dot(lateral)).sqrt();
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
            self.pos = self.pos + v * (DT / steps as f32);
            let before = v;
            self.support = self.world.resolve(&mut self.pos, &mut v);
            let impact = (before - v).length();
            if airborne && self.support.is_some() && impact > 5. {
                self.combat.status.events |= crate::combat::LAND;
            }
            if impact > a.impact {
                self.combat.damage((impact - a.impact) * a.damage_scale);
            }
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
