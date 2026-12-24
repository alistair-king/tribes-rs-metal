//! Cosmetic trail and impact particles, independent of weapon RNG.
use crate::{
    collision::{World, UP, V},
    settings::{BulletImpact, Burst, LandGrenade, PlayerWater, Trail, WaterEntry},
};

const LIMIT: usize = 2048;
#[derive(Clone)]
pub(crate) struct Puff {
    position: V,
    velocity: V,
    age: f32,
    life: f32,
    spin: f32,
    incoming: bool,
}
#[derive(Default, Clone)]
pub(crate) struct Smoke {
    particles: Vec<Puff>,
    render: Vec<[f32; 12]>,
    remaining: [f32; 32],
    seed: u32,
}

#[derive(Default)]
pub(crate) struct Splash {
    pub bubbles: Smoke,
    mist: Smoke,
    bubble_time: [f32; 32],
    droplets: Smoke,
    rings: Vec<(V, f32)>,
    render: Vec<[f32; 12]>,
}

// No decal lifetime in the base scripts. Bound both residence and draw cost.
const MARK_LIMIT: usize = 128;
const MARK_LIFE: f32 = 15.;
#[derive(Default)]
pub(crate) struct BulletHits {
    smoke: Smoke,
    sparks: Smoke,
    marks: Vec<[f32; 12]>,
}

impl BulletHits {
    pub fn impact(&mut self, c: &BulletImpact, point: V, normal: V, fixed: bool) {
        self.smoke.burst(&c.smoke, point, normal);
        self.sparks.burst(&c.sparks, point, normal);
        if !fixed || c.decals.is_empty() {
            return;
        }
        let index = (self.smoke.random(0., 1.) * c.decals.len() as f32) as usize;
        let [width, height] = c.decals[index].size;
        let (s, cos) = self.smoke.random(0., std::f32::consts::TAU).sin_cos();
        if self.marks.len() == MARK_LIMIT {
            self.marks.remove(0);
        }
        let V(x, y, z) = point;
        let V(nx, ny, nz) = normal;
        self.marks.push([
            x,
            y,
            z,
            MARK_LIFE,
            nx,
            ny,
            nz,
            index as f32,
            width,
            height,
            s,
            cos,
        ]);
    }
    pub fn age(&mut self, dt: f32) {
        self.smoke.age(dt);
        self.sparks.age(dt);
        self.marks.retain_mut(|mark| {
            mark[3] -= dt;
            mark[3] > 0.
        });
    }
    pub fn frame(
        &mut self,
        c: &BulletImpact,
        water: crate::combat::Water,
        wet: bool,
    ) -> [&[[f32; 12]]; 3] {
        let particles = |cloud: &mut Smoke, burst: &Burst| {
            cloud.burst_frame(burst);
            cloud
                .render
                .retain(|p| water.submerged(V(p[0], p[1], p[2])) == wet);
        };
        particles(&mut self.smoke, &c.smoke);
        particles(&mut self.sparks, &c.sparks);
        [&self.marks, &self.smoke.render, &self.sparks.render]
    }
}

// GrenadeDebris has an emitter but no mesh. These paths never participate
// in hit detection, damage or the gameplay random stream.
struct Piece {
    position: V,
    velocity: V,
    life: f32,
    bounces: u8,
}

#[derive(Default)]
pub(crate) struct LandBlast {
    bursts: [Smoke; 3],
    trails: Smoke,
    pieces: [Option<Piece>; 32],
}

impl LandBlast {
    pub fn spawn(&mut self, config: &LandGrenade, origin: V, normal: V) {
        for (cloud, burst) in self.bursts.iter_mut().zip(&config.bursts) {
            cloud.burst(burst, origin, normal);
        }
        let d = &config.debris;
        let side = Smoke::side(normal);
        for (slot, piece) in self
            .pieces
            .iter_mut()
            .enumerate()
            .filter(|(_, p)| p.is_none())
            .take(d.count)
        {
            let direction = self.trails.direction(d.theta, normal, side);
            *piece = Some(Piece {
                position: origin + normal * 0.002,
                velocity: direction * self.trails.random(d.speed - d.spread, d.speed + d.spread),
                life: self.trails.random(d.life - d.variance, d.life + d.variance),
                bounces: d.bounces,
            });
            self.trails.start(slot, &d.trail);
        }
    }

    pub fn tick(&mut self, config: &LandGrenade, world: &World, gravity: f32, dt: f32) {
        for cloud in &mut self.bursts {
            cloud.age(dt);
        }
        self.trails.age(dt);
        let d = &config.debris;
        for (slot, piece) in self.pieces.iter_mut().enumerate() {
            let Some(p) = piece else { continue };
            let mut left = dt.min(p.life);
            p.life -= left;
            p.velocity.2 -= gravity * left;
            while left > 0. {
                let delta = p.velocity * left;
                let hit = world.cast_normal(p.position, delta);
                let end = hit.map_or(p.position + delta, |(point, _)| point);
                let elapsed = if hit.is_some() {
                    left * ((end - p.position).length() / delta.length()).min(1.)
                } else {
                    left
                };
                if elapsed > 0. {
                    self.trails
                        .emit(&d.trail, slot, p.position, end, elapsed, false);
                }
                p.position = end;
                let Some((_, normal)) = hit else { break };
                if p.bounces == 0 {
                    // No secondary explosion is linked to this debris definition.
                    p.life = 0.;
                    break;
                }
                p.bounces -= 1;
                p.velocity = p.velocity.planar(normal) * (1. - d.friction)
                    - normal * (p.velocity.dot(normal) * d.elasticity);
                p.position = p.position + normal * 0.002;
                left -= elapsed;
            }
            if p.life <= 0. {
                *piece = None;
            }
        }
    }

    pub fn frame(&mut self, config: &LandGrenade) -> [&[[f32; 12]]; 4] {
        let [dust, smoke, sparks] = &mut self.bursts;
        [
            dust.burst_frame(&config.bursts[0]),
            smoke.burst_frame(&config.bursts[1]),
            self.trails
                .instances(&config.debris.trail, config.debris.drag, false),
            sparks.burst_frame(&config.bursts[2]),
        ]
    }
}

#[derive(Default)]
pub(crate) struct PlayerWake {
    splash: Splash,
    moving: [Smoke; 3],
}

impl PlayerWake {
    pub fn age(&mut self, c: &PlayerWater, dt: f32) {
        self.splash.age(dt, &c.entry);
        for particles in &mut self.moving {
            particles.age(dt);
        }
    }

    pub fn travel(
        &mut self,
        c: &PlayerWater,
        water: crate::combat::Water,
        from: V,
        to: V,
        dt: f32,
    ) {
        let depth = water.depth(to);
        if depth <= 0. {
            return;
        }
        let delta = to - from;
        let speed = delta.length() / dt;
        if !water.submerged(from) && speed >= c.minimum && -delta.2 >= delta.length() * c.min_cosine
        {
            if let Some(hit) = water.crossing(from, delta) {
                self.splash.enter(&c.entry, hit, 0);
            }
        }
        if speed <= c.epsilon {
            return;
        }
        // Interpret splashFreqMod as milliseconds of emission per unit of
        // travel, capped at the authored rate so fast skiing stays bounded.
        let rate = (speed * c.frequency).min(1.);
        if depth >= crate::movement::EYE {
            let start = from + UP * (crate::movement::EYE * 0.5);
            self.moving[2].stream(
                &c.wake[2].particles,
                0,
                [start, start + delta],
                dt,
                false,
                Some(rate),
            );
        } else {
            let z = to.2 + depth;
            let path = [V(from.0, from.1, z), V(to.0, to.1, z)];
            for (particles, config) in self.moving[..2].iter_mut().zip(&c.wake) {
                particles.stream(&config.particles, 0, path, dt, false, Some(rate));
            }
        }
    }

    pub fn frame(&mut self, c: &PlayerWater, water: crate::combat::Water) -> [&[[f32; 12]]; 4] {
        let [drops, foam, bubbles] = &mut self.moving;
        self.splash.frame(&c.entry, water);
        // Entry and movement share texture layers and draw calls.
        self.splash
            .droplets
            .render
            .extend_from_slice(drops.burst_frame(&c.wake[0]));
        self.splash
            .mist
            .render
            .extend_from_slice(foam.burst_frame(&c.wake[1]));
        [
            bubbles.wet_frame(&c.wake[2], water),
            &self.splash.droplets.render,
            &self.splash.render,
            &self.splash.mist.render,
        ]
    }
}

impl Splash {
    pub fn age(&mut self, dt: f32, config: &WaterEntry) {
        self.bubbles.age(dt);
        self.droplets.age(dt);
        self.mist.age(dt);
        self.rings.retain_mut(|(_, age)| {
            *age += dt;
            *age < config.life
        });
    }

    pub fn start(&mut self, config: &WaterEntry, slot: usize) {
        if let Some(t) = &config.bubbles {
            self.bubbles.start(slot, t);
            self.bubble_time[slot] = config.bubble_time.unwrap_or(f32::INFINITY);
        }
    }

    pub fn enter(&mut self, config: &WaterEntry, point: V, slot: usize) {
        self.start(config, slot);
        if let Some(mist) = &config.mist {
            self.mist.burst(mist, point, UP);
        }
        self.droplets.burst(&config.droplets, point, UP);
        let mut delay = 0.;
        while delay < config.duration - 1e-6 && self.rings.len() < LIMIT {
            self.rings.push((point, -delay));
            delay += config.interval;
        }
    }

    pub fn submerged(
        &mut self,
        config: &WaterEntry,
        slot: usize,
        from: V,
        to: V,
        dt: f32,
        incoming: bool,
    ) {
        let Some(t) = &config.bubbles else {
            return;
        };
        // Treat bubbleEmitTime as a duration in seconds from each entry.
        let time = dt.min(self.bubble_time[slot]);
        if time > 0. {
            self.bubbles.emit(
                t,
                slot,
                from,
                from + (to - from) * (time / dt),
                time,
                incoming,
            );
            self.bubble_time[slot] -= time;
        }
    }

    pub fn frame(&mut self, c: &WaterEntry, water: crate::combat::Water) -> [&[[f32; 12]]; 4] {
        if let Some(t) = &c.bubbles {
            self.bubbles.frame(t);
        }
        self.render.clear();
        let (sin, cos) = c.angle.sin_cos();
        for &(V(x, y, z), age) in &self.rings {
            if age < 0. {
                continue;
            }
            let u = age / c.life;
            let i = c.times[1..].partition_point(|&time| time <= u).min(2);
            let f = (u - c.times[i]) / (c.times[i + 1] - c.times[i]);
            let [r, g, b, a] =
                std::array::from_fn(|k| c.colors[i][k] * (1. - f) + c.colors[i + 1][k] * f);
            // Approximate the spray as an expanding skirt above the surface.
            let distance = (c.speed * age + 0.5 * c.acceleration * age * age).max(0.);
            self.render.push([
                x,
                y,
                z,
                c.radius + cos * distance,
                r,
                g,
                b,
                a,
                sin * distance,
                c.wrap,
                c.segments as f32,
                0.,
            ]);
        }
        [
            self.bubbles.clip_water(water),
            self.droplets.burst_frame(&c.droplets),
            &self.render,
            match &c.mist {
                Some(b) => self.mist.burst_frame(b),
                None => {
                    self.mist.render.clear();
                    &[]
                }
            },
        ]
    }
}

impl Smoke {
    fn random(&mut self, lo: f32, hi: f32) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        lo + (hi - lo) * (self.seed >> 8) as f32 / 16777216.
    }
    fn period(&mut self, t: &Trail) -> f32 {
        self.random(t.period - t.jitter, t.period + t.jitter)
    }
    pub fn start(&mut self, slot: usize, t: &Trail) {
        self.remaining[slot] = self.period(t);
    }
    pub fn clear_incoming(&mut self) {
        self.particles.retain(|p| !p.incoming);
    }
    pub fn age(&mut self, dt: f32) {
        self.particles.retain_mut(|p| {
            p.age += dt;
            p.age < p.life
        });
    }
    pub fn emit(&mut self, t: &Trail, slot: usize, from: V, to: V, dt: f32, incoming: bool) {
        self.stream(t, slot, [from, to], dt, incoming, None);
    }
    // Trails follow the opposite of motion. Surface spray uses an upward
    // cone and advances the emitter clock in proportion to travel speed.
    fn stream(
        &mut self,
        t: &Trail,
        slot: usize,
        [from, to]: [V; 2],
        dt: f32,
        incoming: bool,
        up_rate: Option<f32>,
    ) {
        let rate = up_rate.unwrap_or(1.);
        let velocity = (to - from) * (1. / dt);
        let axis = if up_rate.is_none() && velocity.length() > 0.001 {
            velocity * (-1. / velocity.length())
        } else {
            UP
        };
        let side = Self::side(axis);
        let mut next = self.remaining[slot];
        while next <= dt * rate {
            if self.particles.len() >= LIMIT {
                next = dt * rate + self.period(t);
                break;
            }
            let v = self.direction(t.theta, axis, side);
            let puff = Puff {
                position: from + velocity * (next / rate) + v * t.offset,
                velocity: v * self.random(t.speed - t.spread, t.speed + t.spread)
                    + velocity * t.inherited,
                age: dt - next / rate,
                life: self.random(t.life - t.variance, t.life + t.variance),
                spin: self.random(t.spin[0], t.spin[1]),
                incoming,
            };
            self.particles.push(puff);
            next += self.period(t);
        }
        self.remaining[slot] = next - dt * rate;
    }
    fn side(axis: V) -> V {
        let side = axis.cross(if axis.2.abs() > 0.95 {
            V(1., 0., 0.)
        } else {
            UP
        });
        side * (1. / side.length())
    }
    fn direction(&mut self, theta: [f32; 2], axis: V, side: V) -> V {
        let (s, c) = self.random(theta[0], theta[1]).sin_cos();
        let (a, b) = self.random(0., std::f32::consts::TAU).sin_cos();
        axis * c + (side * a + axis.cross(side) * b) * s
    }
    // Schedule the finite emitter once. Negative ages keep future particles
    // dormant even if the impact billboard expires or its slot is reused.
    pub fn burst(&mut self, b: &Burst, origin: V, axis: V) {
        let t = &b.particles;
        let side = Self::side(axis);
        let mut delay = self.period(t);
        while delay <= b.duration + 1e-6 && self.particles.len() < LIMIT {
            let dir = self.direction(t.theta, axis, side);
            let puff = Puff {
                position: origin + dir * t.offset,
                velocity: dir * self.random(t.speed - t.spread, t.speed + t.spread),
                age: -delay,
                life: self.random(t.life - t.variance, t.life + t.variance),
                spin: self.random(t.spin[0], t.spin[1]),
                incoming: false,
            };
            self.particles.push(puff);
            delay += self.period(t);
        }
    }
    // Replay consumes each emission once. Keep the emitter clocks and RNG
    // running, then reconstruct only the particles alive at the requested time.
    pub fn take_emissions(&mut self) -> Box<[Puff]> {
        std::mem::take(&mut self.particles).into_boxed_slice()
    }
    pub fn replay<'a>(
        &mut self,
        t: &Trail,
        batches: impl Iterator<Item = (f32, &'a [Puff])>,
    ) -> &[[f32; 12]] {
        self.particles.clear();
        for (elapsed, particles) in batches {
            for p in particles {
                let age = p.age + elapsed;
                if age >= 0. && age < p.life && self.particles.len() < LIMIT {
                    self.particles.push(Puff { age, ..p.clone() });
                }
            }
        }
        self.frame(t)
    }
    pub fn frame(&mut self, t: &Trail) -> &[[f32; 12]] {
        self.instances(t, 0., false)
    }
    pub fn burst_frame(&mut self, b: &Burst) -> &[[f32; 12]] {
        self.instances(&b.particles, b.drag, b.oriented)
    }
    pub fn wet_frame(&mut self, b: &Burst, water: crate::combat::Water) -> &[[f32; 12]] {
        self.instances(&b.particles, b.drag, b.oriented);
        self.clip_water(water)
    }
    fn clip_water(&mut self, water: crate::combat::Water) -> &[[f32; 12]] {
        self.render.retain(|p| water.submerged(V(p[0], p[1], p[2])));
        &self.render
    }
    fn instances(&mut self, t: &Trail, drag: f32, oriented: bool) -> &[[f32; 12]] {
        self.render.clear();
        for p in &self.particles {
            if p.age < 0. {
                continue;
            }
            let mut travel = if drag > 0. {
                -(-drag * p.age).exp_m1() / drag
            } else {
                p.age
            };
            // Constant acceleration acts along the initial ejection direction.
            if t.along_velocity != 0. && p.velocity.length() > 1e-6 {
                let integral = if drag > 0. {
                    (p.age - travel) / drag
                } else {
                    0.5 * p.age * p.age
                };
                travel += integral * t.along_velocity / p.velocity.length();
            }
            let V(x, y, z) =
                p.position + p.velocity * travel + UP * (0.5 * t.acceleration * p.age * p.age);
            let u = p.age / p.life;
            let i = t.times[1..]
                .partition_point(|&time| time <= u)
                .min(t.times.len() - 2);
            let f = (u - t.times[i]) / (t.times[i + 1] - t.times[i]);
            let mix = |a: f32, b: f32| a + (b - a) * f;
            let [r, g, b, a] = std::array::from_fn(|k| mix(t.colors[i][k], t.colors[i + 1][k]));
            let size = mix(t.sizes[i], t.sizes[i + 1]);
            let V(dx, dy, dz) = if oriented {
                p.velocity
            } else {
                let (s, c) = (p.spin * p.age).sin_cos();
                V(c, s, 0.)
            };
            self.render.push([
                x,
                y,
                z,
                size,
                r,
                g,
                b,
                a,
                dx,
                dy,
                dz,
                if oriented { 1. } else { 0. },
            ]);
        }
        &self.render
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Trail {
        Trail {
            model: String::new(),
            texture: String::new(),
            offset: 0.,
            period: 0.012,
            jitter: 0.,
            speed: 0.,
            spread: 0.,
            theta: [0.; 2],
            spin: [0.; 2],
            life: 1.,
            variance: 0.,
            acceleration: 2.,
            inherited: 0.,
            along_velocity: 0.,
            colors: vec![[1.; 4], [0.5; 4], [0.; 4]],
            sizes: vec![0., 1., 2.],
            times: vec![0., 0.5, 1.],
        }
    }

    #[test]
    fn wake_rate_spaces_particles_along_the_path_without_slowing_velocity() {
        let mut t = config();
        t.speed = 2.;
        t.inherited = 0.5;
        for (rate, count) in [(1., 4), (0.5, 2)] {
            let mut smoke = Smoke::default();
            for i in 0..2 {
                let x = i as f32 * 0.2;
                smoke.age(0.02);
                smoke.stream(
                    &t,
                    0,
                    [V(x, 0., 0.), V(x + 0.2, 0., 0.)],
                    0.02,
                    false,
                    Some(rate),
                );
            }
            assert_eq!(smoke.particles.len(), count);
            for (i, p) in smoke.particles.iter().enumerate() {
                let time = i as f32 * t.period / rate;
                assert!((p.position.0 - time * 10.).abs() < 1e-5);
                assert!((p.age - (0.04 - time)).abs() < 1e-5);
                assert!((p.velocity - V(5., 0., 2.)).length() < 1e-5);
            }
        }
    }

    #[test]
    fn bullet_marks_are_bounded_facing_the_hit_normal_and_expire() {
        let burst = Burst {
            particles: config(),
            duration: 0.02,
            drag: 0.,
            oriented: false,
        };
        let data = BulletImpact {
            smoke: burst.clone(),
            sparks: burst,
            decals: vec![crate::settings::Decal {
                texture: "mark".into(),
                size: [0.1, 0.2],
            }],
        };
        let mut hits = BulletHits::default();
        let normal = V(0., -1., 0.);
        for i in 0..=MARK_LIMIT {
            hits.impact(&data, V(i as f32, 0., 0.), normal, true);
        }
        assert_eq!(hits.marks.len(), MARK_LIMIT);
        assert_eq!(hits.marks[0][0], 1.);
        assert_eq!(&hits.marks[0][4..10], &[0., -1., 0., 0., 0.1, 0.2]);
        hits.age(MARK_LIFE - 1.);
        assert_eq!(hits.marks[0][3], 1.);
        hits.age(1.);
        assert!(hits.marks.is_empty());
    }

    #[test]
    fn debris_rebounds_once_and_trails_stop_at_cover() {
        let config = LandGrenade {
            bursts: std::array::from_fn(|_| Burst {
                particles: config(),
                duration: 0.01,
                drag: 0.,
                oriented: false,
            }),
            debris: crate::settings::Debris {
                trail: config(),
                drag: 0.,
                count: 1,
                theta: [0.; 2],
                speed: 10.,
                spread: 0.,
                life: 1.,
                variance: 0.,
                bounces: 1,
                elasticity: 0.5,
                friction: 0.25,
            },
        };
        let mut world = World::empty();
        for z in [0., 1.] {
            world.insert(V(-4., -4., z), V(4., -4., z), V(0., 4., z));
        }
        let mut blast = LandBlast::default();
        blast.spawn(&config, UP * 0.5, UP);
        blast.tick(&config, &world, 0., 0.1);
        let piece = blast.pieces[0].as_ref().unwrap();
        assert_eq!(piece.bounces, 0);
        assert!((piece.position.2 - 0.747).abs() < 0.001);
        assert_eq!(piece.velocity.2, -5.);
        blast.tick(&config, &world, 0., 0.2);
        assert!(blast.pieces[0].is_none());
        assert!(!blast.trails.particles.is_empty());
        assert!(blast
            .trails
            .particles
            .iter()
            .all(|p| (0.0..=1.).contains(&p.position.2)));
        blast.tick(&config, &world, 0., 1.1);
        assert!(blast.frame(&config).iter().all(|p| p.is_empty()));
    }

    #[test]
    fn trail_offset_and_deceleration_follow_ejection_direction() {
        let mut t = config();
        t.offset = 0.1;
        t.speed = 2.;
        t.along_velocity = -1.;
        t.acceleration = 0.;
        let mut cloud = Smoke::default();
        cloud.start(0, &t);
        cloud.emit(&t, 0, UP, V::default(), t.period, false);
        cloud.age(0.5);
        let [p] = cloud.frame(&t) else {
            panic!("expected one particle")
        };
        assert!((p[2] - (0.1 + 1. - 0.125)).abs() < 1e-5);
    }

    #[test]
    fn rising_bubbles_disappear_at_the_surface() {
        let env = crate::Environment {
            water: [0., 0., 1., 0.6],
            extent: [8., 8., 0., 0.],
            ..Default::default()
        };
        let water = crate::combat::Water::from_environment(env);
        let b = Burst {
            particles: config(),
            duration: 0.012,
            drag: 0.,
            oriented: false,
        };
        let mut cloud = Smoke::default();
        for pos in [V(2., 2., 0.75), V(-1., 2., 0.75)] {
            cloud.burst(&b, pos, UP);
        }
        cloud.age(0.25);
        assert_eq!(cloud.wet_frame(&b, water).len(), 1);
        cloud.age(0.35);
        assert!(cloud.wet_frame(&b, water).is_empty());
        assert_eq!(cloud.burst_frame(&b).len(), 2);
    }

    #[test]
    fn burst_follows_wall_normal_and_interpolates_a_fourth_key() {
        let mut t = config();
        t.speed = 2.;
        t.offset = 3.;
        t.times = vec![0., 0.25, 0.5, 1.];
        t.colors.push([1.; 4]);
        t.sizes.push(4.);
        let b = Burst {
            particles: t,
            duration: 0.012,
            drag: 1.,
            oriented: true,
        };
        let mut cloud = Smoke::default();
        cloud.burst(&b, V::default(), V(1., 0., 0.));
        assert!(cloud.burst_frame(&b).is_empty());
        cloud.age(0.762);
        let [p] = cloud.burst_frame(&b) else {
            panic!("expected one particle")
        };
        assert!((p[0] - (3. + 2. * (1. - (-0.75f32).exp()))).abs() < 1e-5);
        assert_eq!(p[3], 3.);
        assert_eq!(p[7], 0.5);
        assert_eq!(&p[8..], &[2., 0., 0., 1.]);
        cloud.age(0.3);
        assert!(cloud.burst_frame(&b).is_empty());
    }

    #[test]
    fn spacing_crosses_ticks_and_curve_ends() {
        let mut smoke = Smoke::default();
        let t = config();
        smoke.start(0, &t);
        smoke.emit(&t, 0, V::default(), V(8., 0., 0.), 0.008, false);
        assert!(smoke.frame(&t).is_empty());
        smoke.emit(&t, 0, V(8., 0., 0.), V(16., 0., 0.), 0.008, false);
        smoke.age(0.496);
        let p = smoke.frame(&t)[0];
        for (actual, expected) in p[..8].iter().zip([12., 0., 0.25, 1., 0.5, 0.5, 0.5, 0.5]) {
            assert!((actual - expected).abs() < 0.0001);
        }
        smoke.age(0.501);
        assert!(smoke.frame(&t).is_empty());
    }

    #[test]
    fn bounded_smoke_preserves_player_trail_when_targets_stop() {
        let t = config();
        let mut smoke = Smoke::default();
        for slot in 0..32 {
            smoke.start(slot, &t);
            smoke.emit(&t, slot, V::default(), UP, 0.96, slot != 0);
        }
        assert_eq!(smoke.frame(&t).len(), LIMIT);
        smoke.clear_incoming();
        assert!((79..=80).contains(&smoke.frame(&t).len()));
    }
}
