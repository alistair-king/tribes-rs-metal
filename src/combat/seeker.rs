//! Offline native targeting. The image and projectile callbacks decide when
//! a launch occurs and which target the new projectile receives.
use super::{Combat, Weapon, World, UP, V};
use crate::{
    fire::{Lock, Target},
    settings::{Flight, TerrainAvoidance},
    targets::LIMIT,
};

#[derive(Default)]
pub(crate) struct Tracking {
    pub audio: super::tones::Audio,
    pub simulate_jets: bool,
    pub flares: super::flare::Flares,
    pub trails: [crate::trail::Smoke; 3],
    pub(super) vehicle_smoke: [Vec<[f32; 12]>; 2],
    pub(super) vehicle_fields: crate::script::runtime::Fields,
    pub(super) vehicles: Vec<super::vehicles::Body>,
    heat: [f32; LIMIT],
    local_heat: f32,
    pub(super) local_center: V,
    pub(super) turret: [Option<Launch>; 32],
    candidate: Option<Lock>,
    time: f32,
    pub locked: Option<Lock>,
    pub beacon: Option<V>,
    pub guidance: [Option<Lock>; 32],
}
#[derive(Clone, Copy)]
pub(super) struct Launch {
    pub id: u32,
    pub team: u8,
    pub life: f32,
    pub heat: f32,
    pub flight: Flight,
}
impl Tracking {
    pub(crate) fn target_heat(&self, peer: Option<usize>) -> f32 {
        peer.map_or(self.local_heat, |i| {
            self.heat.get(i).copied().unwrap_or_default()
        })
    }
    pub(crate) fn reset_local_heat(&mut self) {
        self.local_heat = 0.;
    }
    pub(crate) fn local_jets(&mut self, rate: f32, dt: f32) {
        self.local_heat = (self.local_heat + rate * dt).clamp(0., 1.);
    }
    pub fn searching(&self) -> bool {
        self.candidate.is_some()
    }
    pub fn clear_lock(&mut self) {
        self.candidate = None;
        self.time = 0.;
        self.locked = None;
    }
    pub fn clear_targets(&mut self) {
        self.heat.fill(0.);
        self.flares = Default::default();
        self.clear_lock();
        for target in &mut self.guidance {
            if matches!(target, Some(Lock::Object(_) | Lock::Flare { .. })) {
                *target = None;
            }
        }
    }
    fn acquire(&mut self, target: Option<Lock>, dt: f32, delay: f32) {
        if self.candidate != target {
            self.clear_lock();
            self.candidate = target;
        }
        if target.is_some() {
            self.time += dt;
            if self.time >= delay {
                self.locked = target;
            }
        }
    }
}
impl Combat {
    pub(crate) fn warnings_for(&self, target: Target) -> (bool, bool) {
        let lock = Some(Lock::Object(target));
        (
            self.tracking.locked == lock,
            self.shots
                .iter()
                .zip(self.tracking.guidance.iter())
                .any(|(shot, guidance)| {
                    shot.is_some_and(|s| s.weapon == Weapon::Missile) && *guidance == lock
                }),
        )
    }
    pub(super) fn track_missiles(&mut self, world: &World, eye: V, aim: V, dt: f32) {
        let Some(r) = self.settings.seeker.as_deref() else {
            return;
        };
        for i in self.range.live_ids() {
            let (armour, _, _) = self.range.shooter(i).unwrap();
            let profile = self.settings.damage.profiles[armour];
            let rate = if self.tracking.simulate_jets || self.range.jetting(i) {
                profile.heat_up
            } else {
                -profile.heat_down
            };
            self.tracking.heat[i] = (self.tracking.heat[i] + rate * dt).clamp(0., 1.);
        }
        if self.unarmed
            || self.status.weapon != Weapon::Missile
            || self.status.health <= 0.
            || self.water.submerged(eye)
            || self.in_station
        {
            self.tracking.clear_lock();
            return;
        }
        let mut best = None;
        let mut score = r.cosine;
        let mut consider = |target, p: V| {
            let delta = p - eye;
            let d = delta.length();
            if d < r.near || d > r.far {
                return;
            }
            let dot = aim.dot(delta) / d;
            if dot < score {
                return;
            }
            let hit = self.sweep(world, eye, delta, None, None);
            let visible = match target {
                Lock::Flare { .. } => false,
                Lock::Object(id) => hit.is_some_and(|h| h.seek_target() == Some(id)),
                Lock::Position(_) => hit.is_none_or(|h| {
                    // A surface beacon's own hull can intercept a shallow
                    // sightline well before its origin. Other hulls still block it.
                    matches!(h.item, Some(crate::targets::DamageableItem::Beacon(i)) if self.beacons.objects[i].body.point==p)
                        || (h.point-p).length()<0.05
                }),
            };
            if visible {
                best = Some(target);
                score = dot;
            }
        };
        for (i, p, _) in self.range.live_boxes() {
            if r.meets_heat(self.tracking.heat[i]) {
                consider(Lock::Object(Target::Armour(i)), p);
            }
        }
        for (i, v) in self.tracking.vehicles.iter().enumerate() {
            if v.state.meets_seek_heat(&self.settings) {
                consider(Lock::Object(Target::Vehicle(i)), v.center);
            }
        }
        for b in &self.beacons.objects {
            if !b.marker && b.body.intact() && b.body.team == self.range.team(None) {
                let p = b.body.point;
                consider(Lock::Position(p), p)
            }
        }
        if let Some(p) = self.tracking.beacon {
            consider(Lock::Position(p), p);
        }
        self.tracking.acquire(best, dt, r.time);
    }
    pub(crate) fn turret_missile(
        &mut self,
        id: u32,
        team: u8,
        shot: crate::fire::Fired,
        lock: Option<Lock>,
        barrel: &crate::settings::turret::Barrel,
    ) {
        let Some(slot) = self.shots.iter().position(Option::is_none) else {
            return;
        };
        let Some(r) = &self.settings.seeker else {
            return;
        };
        let Some(flight) = barrel.flight else { return };
        self.tracking.turret[slot] = Some(Launch {
            id,
            team,
            life: barrel.bolt.life,
            heat: barrel.seek.as_ref().map_or(0., |s| s.min_heat),
            flight,
        });
        self.tracking.guidance[slot] = lock;
        self.tracers[slot] = Default::default();
        self.shots[slot] = Some(super::Shot {
            owner: Some(super::Hit::turret_owner(team)),
            weapon: Weapon::Missile,
            life: barrel.bolt.life,
            position: shot.origin,
            velocity: shot.direction * barrel.bolt.dry,
            reflected: false,
        });
        for (cloud, t) in self.tracking.trails.iter_mut().zip(&r.trails) {
            cloud.start(slot, t);
        }
    }
    pub(super) fn guide(
        &mut self,
        slot: usize,
        shot: &mut super::Shot,
        dt: f32,
        world: &World,
    ) -> bool {
        let Some(r) = self.settings.seeker.as_deref() else {
            return false;
        };
        let (flight, life, heat) = self.tracking.turret[slot].map_or(
            (
                r.flight,
                self.settings.tuning.guns[Weapon::Missile as usize].life,
                r.heat,
            ),
            |t| (t.flight, t.life, t.heat),
        );
        let age = life - shot.life;
        if age < flight.delay {
            return false;
        }
        let flares = &self.tracking.flares;
        if let Some(Lock::Object(original)) = self.tracking.guidance[slot] {
            if match original {
                Target::Local => self.status.health > 0.,
                Target::Armour(i) => self.range.shooter(i).is_some(),
                Target::Vehicle(i) => self.tracking.vehicles.get(i).is_some(),
            } {
                if let Some(index) = flares.divert(
                    &self.tracking.guidance,
                    &flight,
                    shot.position,
                    shot.velocity,
                ) {
                    self.tracking.guidance[slot] = Some(Lock::Flare { index, original });
                }
            }
        }
        let goal = match self.tracking.guidance[slot] {
            Some(Lock::Flare { index, .. }) => flares.position(index),
            Some(Lock::Position(p)) => Some(p),
            Some(Lock::Object(Target::Vehicle(i))) => self
                .tracking
                .vehicles
                .get(i)
                .filter(|v| v.state.meets_seek_heat(&self.settings))
                .map(|v| v.center),
            Some(Lock::Object(Target::Local)) => (self.status.health > 0.
                && self.tracking.local_heat >= heat)
                .then_some(self.tracking.local_center),
            Some(Lock::Object(Target::Armour(i))) => self
                .range
                .shooter(i)
                .filter(|_| self.tracking.heat[i] >= heat)
                .map(|_| self.range.orientation(i).0),
            None => None,
        };
        if goal.is_none() {
            self.tracking.guidance[slot] = None;
        }
        let offset = goal.map(|p| p - shot.position);
        if let Some(delta) = offset {
            if delta.length() <= flight.fuse
                && self
                    .sweep(world, shot.position, delta, None, None)
                    .is_none_or(|hit| {
                        hit.seek_target().map(Lock::Object) == self.tracking.guidance[slot]
                            || (hit.point - shot.position - delta).length() < 0.05
                    })
            {
                return true;
            }
        }
        shot.velocity = steer(world, shot.position, shot.velocity, offset, &flight, dt);
        false
    }
}
fn steer(world: &World, position: V, v: V, offset: Option<V>, rules: &Flight, dt: f32) -> V {
    let speed = v.length();
    let unit = if speed > 1e-6 { v * (1. / speed) } else { UP };
    let aim = offset
        .filter(|d| d.length() > 1e-6)
        .map_or(unit, |d| d * (1. / d.length()));
    let mut direction = turn(unit, aim, rules.turn * dt);
    if let Some(delta) = offset {
        direction = avoid_terrain(world, position, direction, delta, rules.terrain, dt);
    }
    direction * (speed + rules.acceleration * dt).min(rules.speed)
}

// After steering toward the target, the stock seeker probes the terrain
// ahead and underneath. A clear final approach suppresses the extra turn.
fn avoid_terrain(
    world: &World,
    position: V,
    direction: V,
    delta: V,
    rules: TerrainAvoidance,
    dt: f32,
) -> V {
    if rules.scan <= 0. || rules.turn <= 0. {
        return direction;
    }
    let crosses = |ray| {
        world
            .cast_masked(position, ray, 0, crate::collision::TERRAIN)
            .is_some()
    };
    if delta.length() < rules.radius && !crosses(delta) {
        return direction;
    }
    let down = UP * (-rules.clearance);
    if crosses(direction * rules.scan + down) || crosses(down) {
        turn(direction, UP, rules.turn * dt)
    } else {
        direction
    }
}
fn turn(unit: V, aim: V, limit: f32) -> V {
    let angle = unit.dot(aim).clamp(-1., 1.).acos();
    if angle <= limit {
        return aim;
    }
    let mut tangent = aim.planar(unit);
    if tangent.length() < 1e-5 {
        tangent = if unit.2.abs() < 0.9 {
            UP
        } else {
            V(1., 0., 0.)
        }
        .planar(unit);
    }
    unit * limit.cos() + tangent * (limit.sin() / tangent.length())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Inventory, INSTALLER};
    const FORWARD: V = V(0., 1., 0.);
    const DT: f32 = 0.008;
    const SLOT: usize = Weapon::Missile as usize;
    #[test]
    fn terrain_probes_respect_clear_final_approach_and_ignore_interiors() {
        let mut world = World::empty();
        let rules = TerrainAvoidance {
            turn: 2.,
            scan: 20.,
            clearance: 8.,
            radius: 50.,
        };
        let probe = |w: &World, z, dir, distance| {
            avoid_terrain(w, UP * z, dir, FORWARD * distance, rules, DT)
        };
        let (a, b, c) = (V(-50., -50., 0.), V(50., -50., 0.), V(0., 100., 0.));
        world.insert(a, b, c);
        assert_eq!(probe(&world, 4., FORWARD, 60.), FORWARD);
        let mut world = World::empty();
        world.insert_terrain(a, b, c);
        assert_eq!(probe(&world, 10., FORWARD, 60.), FORWARD);
        assert_eq!(probe(&world, 4., FORWARD, 40.), FORWARD);
        let climb = probe(&world, 4., FORWARD, 60.);
        assert!((climb.2 - (rules.turn * DT).sin()).abs() < 1e-6);
        // The diagonal ray misses while climbing. Only the vertical probe hits.
        let climbing = V(0., 0.8, 0.6);
        assert!(probe(&world, 4., climbing, 60.).2 > climbing.2);
        world.insert_terrain(V(-10., 15., 0.), V(10., 15., 0.), V(0., 15., 20.));
        assert_eq!(probe(&world, 4., FORWARD, 40.), climb);
        assert_eq!(probe(&world, 10., FORWARD, 40.), climb);
    }
    #[test]
    fn lock_requires_uninterrupted_tracking_and_steering_is_bounded() {
        let mut t = Tracking::default();
        t.acquire(Some(Lock::Object(Target::Armour(1))), 0.4, 0.5);
        t.acquire(Some(Lock::Object(Target::Armour(2))), 0.4, 0.5);
        assert_eq!(t.locked, None);
        t.acquire(Some(Lock::Object(Target::Armour(2))), 0.11, 0.5);
        assert_eq!(t.locked, Some(Lock::Object(Target::Armour(2))));
        t.acquire(None, 0.01, 0.5);
        assert_eq!(t.locked, None);
        for target in [UP, FORWARD * -1., V(1., 0., 0.)] {
            let v = turn(FORWARD, target, 0.2);
            assert!((v.length() - 1.).abs() < 1e-5);
            assert!((FORWARD.dot(v) - 0.2_f32.cos()).abs() < 1e-5);
        }
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn stock_missile_lock_wet_fire_and_guidance() {
        let (_, s) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
        let mut w = World::empty();
        w.insert(V(-200., -200., 0.), V(200., -200., 0.), V(0., 200., 0.));
        let setup = || {
            let mut c = Combat::new(Default::default(), s.clone());
            assert_eq!(c.ammo[SLOT], 8);
            c.select(Weapon::Missile);
            c
        };
        let run = |c: &mut Combat, w: &World, aim, down, n| {
            for _ in 0..n {
                c.input(down);
                c.tick(DT, w, UP, &mut V::default(), aim);
                assert!(!c.callback_error);
            }
        };
        // Only a runner actually burning energy should heat up without the manual override.
        let mut runner = setup();
        let mut obstacle = World::empty();
        obstacle.insert(V(-50., -50., 0.), V(50., -50., 0.), V(0., 50., 0.));
        obstacle.insert(V(-5., 7., 0.), V(5., 7., 0.), V(0., 7., 2.));
        for x in [0., 10.] {
            assert!(runner.range.place(
                &obstacle,
                &runner.settings.damage,
                V(x, 5., 10.),
                UP * (-1.),
                0
            ));
        }
        for _ in 0..3 {
            runner.range.cycle_practice(true);
        }
        runner
            .range
            .follow_goals(|i| (i == 0).then_some((V(0., 15., 0.), 0.2)));
        run(&mut runner, &obstacle, FORWARD, false, 6);
        assert!(runner.range.jetting(0) && runner.tracking.heat[0] > 0.);
        assert_eq!(runner.tracking.heat[1], 0.);
        runner.range.cycle_practice(true);
        run(&mut runner, &obstacle, FORWARD, false, 90);
        assert!(!runner.range.jetting(0));
        assert_eq!(runner.tracking.heat[0], 0.);
        let mut c = setup();
        assert!(c
            .range
            .place(&w, &c.settings.damage, V(0., 65., 10.), UP * -1., 0));
        run(&mut c, &w, FORWARD, false, 70);
        assert_eq!(c.weapon_hud.icon(), Some(45));
        assert_eq!(c.weapon_hud.reticle, Some(46));
        run(&mut c, &w, FORWARD, true, 1);
        assert_eq!(c.ammo[SLOT], 8);
        assert!(c.shots.iter().all(Option::is_none));
        c.tracking.simulate_jets = true;
        run(&mut c, &w, FORWARD, false, 260);
        assert!(!c.tracking.searching());
        assert_eq!(c.tracking.audio.mask, 0);
        run(&mut c, &w, FORWARD, false, 50);
        assert!(c.tracking.searching() && c.tracking.locked.is_none());
        assert_eq!(c.tracking.audio.mask, 1);
        run(&mut c, &w, FORWARD, false, 20);
        assert_eq!(c.tracking.locked, Some(Lock::Object(Target::Armour(0))));
        assert_eq!(c.tracking.audio.mask, 2);
        // The incoming missile and our own weapon use independent handles.
        c.incoming_warnings(false, true).unwrap();
        assert_eq!(c.tracking.audio.mask, 10);
        c.incoming_warnings(false, false).unwrap();
        assert_eq!(c.tracking.audio.mask, 2);
        assert_eq!(c.warnings_for(Target::Armour(0)), (true, false));
        run(&mut c, &w, UP, false, 1);
        assert_eq!(c.tracking.locked, None);
        assert_eq!(c.tracking.audio.mask, 0);
        run(&mut c, &w, FORWARD, false, 65);
        run(&mut c, &w, FORWARD, true, 1);
        assert_eq!(c.ammo[SLOT], 7);
        assert_eq!(
            c.tracking.guidance[0],
            Some(Lock::Object(Target::Armour(0)))
        );
        c.range.cycle_motion();
        run(&mut c, &w, UP, false, 100);
        let missile = c.shots[0].unwrap();
        for (cloud, config) in c
            .tracking
            .trails
            .iter_mut()
            .zip(&c.settings.seeker.as_ref().unwrap().trails)
        {
            assert!(!cloud.frame(config).is_empty());
        }
        assert!(missile.velocity.0.abs() > 0.01 && missile.velocity.length() > 10.);
        assert!(c.spatial_audio(missile.position, 0.).gain[6] > 0.);
        run(&mut c, &w, UP, false, 150);
        assert!(c.shots[0].is_none());
        assert_ne!(c.range.damage_level(&c.settings.damage, 0), Some(0.));
        let mut diverted = setup();
        assert!(diverted
            .range
            .place(&w, &s.damage, V(0., 65., 10.), UP * -1., 0));
        diverted.tracking.simulate_jets = true;
        run(&mut diverted, &w, FORWARD, false, 340);
        run(&mut diverted, &w, FORWARD, true, 1);
        assert_eq!(
            diverted.tracking.guidance[0],
            Some(Lock::Object(Target::Armour(0)))
        );
        assert!(diverted.warnings_for(Target::Armour(0)).1);
        diverted.throw_target_flare().unwrap();
        diverted.range.cycle_motion();
        run(&mut diverted, &w, UP, false, 100);
        assert_eq!(diverted.warnings_for(Target::Armour(0)), (false, false));
        assert_eq!(
            diverted.tracking.guidance[0],
            Some(Lock::Flare {
                index: 0,
                original: Target::Armour(0)
            })
        );
        assert!(diverted.shots[0].unwrap().velocity.2 > 0.);
        run(&mut diverted, &w, UP, false, 150);
        assert!(diverted.shots[0].is_none());
        assert_eq!(diverted.range.damage_level(&s.damage, 0), Some(0.));
        // Detonation consumes the chosen flare. A fresh one with no
        // intercepting missile survives until its script deletes it.
        assert!(diverted.tracking.flares.position(0).is_none());
        diverted.tracking.locked = Some(Lock::Object(Target::Armour(0)));
        diverted.throw_target_flare().unwrap();
        run(&mut diverted, &w, UP, false, 749);
        assert!(diverted.tracking.flares.position(0).is_some());
        run(&mut diverted, &w, UP, false, 1);
        assert!(diverted.tracking.flares.position(0).is_none());
        diverted.tracking.locked = Some(Lock::Object(Target::Armour(0)));
        for _ in 0..5 {
            diverted.throw_target_flare().unwrap();
        }
        assert!(diverted.tracking.flares.position(2).is_some());
        assert!(diverted.tracking.flares.position(3).is_none());
        diverted.clear_targets();
        assert!(diverted.tracking.flares.position(0).is_none());
        let mut c = setup();
        c.tracking.beacon = Some(V(0., 30., 1.));
        run(&mut c, &w, FORWARD, false, 70);
        assert!(!c.tracking.searching());
        c.tracking.beacon = Some(V(0., 410., 1.));
        run(&mut c, &w, FORWARD, false, 70);
        assert!(!c.tracking.searching());
        c.tracking.beacon = Some(V(0., 65., 1.));
        run(&mut c, &w, FORWARD, false, 70);
        assert_eq!(c.tracking.audio.mask, 2);
        c.select(Weapon::Disc);
        run(&mut c, &w, FORWARD, false, 1);
        assert_eq!(c.tracking.audio.mask, 0);
        let mut c = setup();
        c.tracking.beacon = Some(V(0., 65., 1.));
        run(&mut c, &w, FORWARD, false, 70);
        run(&mut c, &w, FORWARD, true, 1);
        assert_eq!(c.tracking.guidance[0], Some(Lock::Position(V(0., 65., 1.))));
        w.insert(V(-10., 20., -5.), V(10., 20., -5.), V(0., 20., 10.));
        run(&mut c, &w, FORWARD, false, 1);
        assert!(!c.tracking.searching());
        let mut c = setup();
        c.water = crate::combat::Water {
            x: -5.,
            y: -5.,
            z: 3.,
            width: 20.,
            height: 20.,
            ..Default::default()
        };
        run(&mut c, &w, FORWARD, false, 70);
        run(&mut c, &w, FORWARD, true, 1);
        assert_eq!(c.ammo[SLOT], 7);
        assert_eq!(c.tracking.guidance[0], None);
        assert!(c.shots[0].is_some());
    }
}

#[test]
#[ignore = "local game"]
fn guidance_trace() {
    let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    Combat::check_guidance_trace(&s, false);
}

#[cfg(test)]
impl Combat {
    pub(crate) fn check_guidance_trace(s: &crate::settings::Settings, narrow: bool) {
        use super::Shot;
        let mut c = Combat::new(Default::default(), s.clone());
        let mut floor = World::empty();
        floor.insert_terrain(V(-500., -500., 0.), V(500., -500., 0.), V(0., 500., 0.));
        let rules = &s.seeker.as_deref().unwrap().flight;
        let mut p = UP * 4.;
        let mut velocity = V(0., 60., 0.);
        let goal = V(0., 220., 4.);
        let mut peak = p.2;
        for tick in 1..=500 {
            let delta = goal - p;
            if delta.length() <= rules.fuse {
                break;
            }
            velocity = steer(&floor, p, velocity, Some(delta), rules, 0.008);
            p = p + velocity * 0.008;
            peak = peak.max(p.2);
            assert!(p.2 > 0.);
            if tick % 50 == 0 {
                println!("terrain t={}ms p={p:?} v={velocity:?}", tick * 8);
            }
        }
        println!("scan={} peak={peak} end={p:?}", rules.terrain.scan);
        assert!((goal - p).length() <= rules.fuse);
        if narrow {
            assert_eq!(peak, 4.);
        } else {
            assert!(peak > rules.terrain.clearance);
        }
        let mut world = World::empty();
        world.insert(V(-200., -200., 0.), V(200., -200., 0.), V(0., 200., 0.));
        assert!(c
            .range
            .place(&world, &s.damage, V(0., 80., 10.), UP * (-1.), 0));
        let forward = V(0., 1., 0.);
        c.select(Weapon::Missile);
        c.tracking.simulate_jets = true;
        for _ in 0..340 {
            c.tick(0.008, &world, UP, &mut V::default(), forward);
        }
        assert_eq!(c.tracking.locked, Some(Lock::Object(Target::Armour(0))));
        let shot = Shot {
            owner: None,
            weapon: Weapon::Missile,
            position: UP,
            velocity: forward * 60.,
            life: 0.75,
            reflected: false,
        };
        let beacon = V(0., 70., 1.);
        c.tracking.guidance[..5].copy_from_slice(&[
            Some(Lock::Object(Target::Armour(0))),
            Some(Lock::Object(Target::Armour(0))),
            Some(Lock::Object(Target::Armour(0))),
            Some(Lock::Position(beacon)),
            None,
        ]);
        // A wall breaks launcher lock, but the server flare search only
        // tests range, direction and whether a flare is already claimed.
        world.insert(V(-20., 10., -10.), V(20., 10., -10.), V(0., 10., 30.));
        c.track_missiles(&world, UP, forward, 0.008);
        assert_eq!(c.tracking.locked, None);
        c.tracking.flares.place_test_flare(0, V(0., 60., 1.), 800);
        c.tracking.flares.place_test_flare(1, V(8., 25., 1.), 8);
        for i in 0..5 {
            let mut missile = shot;
            assert!(!c.guide(i, &mut missile, 0.008, &world));
            println!(
                "narrow={narrow} slot={i} goal={:?} velocity={:?}",
                c.tracking.guidance[i], missile.velocity
            );
        }
        let flare = |index| {
            Some(Lock::Flare {
                index,
                original: Target::Armour(0),
            })
        };
        assert_eq!(c.tracking.guidance[0], flare(if narrow { 0 } else { 1 }));
        assert_eq!(
            c.tracking.guidance[1],
            if narrow {
                Some(Lock::Object(Target::Armour(0)))
            } else {
                flare(0)
            }
        );
        assert_eq!(
            c.tracking.guidance[2],
            Some(Lock::Object(Target::Armour(0)))
        );
        assert_eq!(c.tracking.guidance[3], Some(Lock::Position(beacon)));
        assert_eq!(c.tracking.guidance[4], None);
        c.step_flares(&world, 0.008, 8);
        assert_eq!(
            c.tracking.guidance[0],
            if narrow {
                flare(0)
            } else {
                Some(Lock::Object(Target::Armour(0)))
            }
        );
        assert_eq!(c.tracking.flares.position(1), None);
        c.tracking.flares.place_test_flare(1, V(40., 1., 1.), 50);
        let mut missile = shot;
        c.guide(0, &mut missile, 0.008, &world);
        assert_ne!(c.tracking.guidance[0], flare(1));
        c.clear_targets();
        assert_eq!(c.tracking.guidance[0], None);
        assert_eq!(c.tracking.guidance[3], Some(Lock::Position(beacon)));
    }
}
