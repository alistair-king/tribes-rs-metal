//! Offline native targeting. The image and projectile callbacks decide when
//! a launch occurs and which target the new projectile receives.
use super::{Combat, Weapon, World, UP, V};
use crate::{fire::Lock, settings::Seeker, targets::LIMIT};

#[derive(Default)]
pub(crate) struct Tracking {
    pub audio: super::tones::Audio,
    pub simulate_jets: bool,
    pub flares: super::flare::Flares,
    pub trails: [crate::trail::Smoke; 3],
    heat: [f32; LIMIT],
    candidate: Option<Lock>,
    time: f32,
    pub locked: Option<Lock>,
    pub beacon: Option<V>,
    pub guidance: [Option<Lock>; 32],
}
impl Tracking {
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
            if matches!(target, Some(Lock::Object(_) | Lock::Flare(_))) {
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
    pub(super) fn track_missiles(&mut self, world: &World, eye: V, aim: V, dt: f32) {
        let Some(r) = self.settings.seeker.as_deref() else {
            return;
        };
        for i in self.range.live_ids() {
            let (armour, _, _) = self.range.shooter(i).unwrap();
            let profile = self.settings.damage.profiles[armour];
            let rate = if self.tracking.simulate_jets {
                profile.heat_up
            } else {
                -profile.heat_down
            };
            self.tracking.heat[i] = (self.tracking.heat[i] + rate * dt).clamp(0., 1.);
        }
        if self.status.weapon != Weapon::Missile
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
                Lock::Flare(_) => false,
                Lock::Object(i) => hit.is_some_and(|h| h.target == Some(i)),
                Lock::Position(_) => hit.is_none_or(|h| (h.point - p).length() < 0.05),
            };
            if visible {
                best = Some(target);
                score = dot;
            }
        };
        for (i, p, _) in self.range.live_boxes() {
            if self.tracking.heat[i] >= r.heat {
                consider(Lock::Object(i), p);
            }
        }
        if let Some(p) = self.tracking.beacon {
            consider(Lock::Position(p), p);
        }
        self.tracking.acquire(best, dt, r.time);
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
        let age = self.settings.tuning.guns[Weapon::Missile as usize].life - shot.life;
        if age < r.delay {
            return false;
        }
        let flares = &self.tracking.flares;
        let guidance = &mut self.tracking.guidance[slot];
        if matches!(guidance, Some(Lock::Object(_))) {
            if let Some(index) = flares.divert(world, &r.flare, shot.position, shot.velocity) {
                *guidance = Some(Lock::Flare(index));
            }
        }
        let goal = match *guidance {
            Some(Lock::Flare(i)) => flares.position(i),
            Some(Lock::Position(p)) => Some(p),
            Some(Lock::Object(i)) => self
                .range
                .shooter(i)
                .filter(|_| self.tracking.heat[i] >= r.heat)
                .map(|_| self.range.orientation(i).0),
            None => None,
        };
        if goal.is_none() {
            self.tracking.guidance[slot] = None;
        }
        let offset = goal.map(|p| p - shot.position);
        if let Some(delta) = offset {
            if delta.length() <= r.fuse
                && self
                    .sweep(world, shot.position, delta, None, None)
                    .is_none_or(|hit| {
                        hit.target.map(Lock::Object) == self.tracking.guidance[slot]
                            || (hit.point - shot.position - delta).length() < 0.05
                    })
            {
                return true;
            }
        }
        shot.velocity = steer(shot.velocity, offset, r, dt);
        false
    }
}
fn steer(v: V, offset: Option<V>, rules: &Seeker, dt: f32) -> V {
    let speed = v.length();
    let unit = if speed > 1e-6 { v * (1. / speed) } else { UP };
    let aim = offset
        .filter(|d| d.length() > 1e-6)
        .map_or(unit, |d| d * (1. / d.length()));
    turn(unit, aim, rules.turn * dt) * (speed + rules.acceleration * dt).min(rules.speed)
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
    fn lock_requires_uninterrupted_tracking_and_steering_is_bounded() {
        let mut t = Tracking::default();
        t.acquire(Some(Lock::Object(1)), 0.4, 0.5);
        t.acquire(Some(Lock::Object(2)), 0.4, 0.5);
        assert_eq!(t.locked, None);
        t.acquire(Some(Lock::Object(2)), 0.11, 0.5);
        assert_eq!(t.locked, Some(Lock::Object(2)));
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
        assert_eq!(c.tracking.locked, Some(Lock::Object(0)));
        assert_eq!(c.tracking.audio.mask, 2);
        run(&mut c, &w, UP, false, 1);
        assert_eq!(c.tracking.locked, None);
        assert_eq!(c.tracking.audio.mask, 0);
        run(&mut c, &w, FORWARD, false, 65);
        run(&mut c, &w, FORWARD, true, 1);
        assert_eq!(c.ammo[SLOT], 7);
        assert_eq!(c.tracking.guidance[0], Some(Lock::Object(0)));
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
        assert_eq!(diverted.tracking.guidance[0], Some(Lock::Object(0)));
        diverted.throw_target_flare().unwrap();
        diverted.range.cycle_motion();
        run(&mut diverted, &w, UP, false, 100);
        assert_eq!(diverted.tracking.guidance[0], Some(Lock::Flare(0)));
        assert!(diverted.shots[0].unwrap().velocity.2 > 0.);
        run(&mut diverted, &w, UP, false, 150);
        assert!(diverted.shots[0].is_none());
        assert_eq!(diverted.range.damage_level(&s.damage, 0), Some(0.));
        assert!(diverted.tracking.flares.position(0).is_some());
        run(&mut diverted, &w, UP, false, 499);
        assert!(diverted.tracking.flares.position(0).is_some());
        run(&mut diverted, &w, UP, false, 1);
        assert!(diverted.tracking.flares.position(0).is_none());
        diverted.tracking.locked = Some(Lock::Object(0));
        for _ in 0..5 {
            diverted.throw_target_flare().unwrap();
        }
        assert!(diverted.tracking.flares.position(3).is_some());
        assert!(diverted.tracking.flares.position(4).is_none());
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
