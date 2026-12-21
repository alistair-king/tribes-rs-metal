//! A TargetProjectile follows the current muzzle while the image owns it.
use super::{Combat, Weapon, World, FIRE, V};
use crate::fire::{FireContext, Input};

const SLOT: usize = Weapon::Targeter as usize;

#[derive(Default)]
pub(crate) struct Designator {
    active: bool,
    team: Option<u32>,
    pub beacon: Option<(u32, V)>,
    pub segment: [f32; 8],
}
impl Designator {
    fn update(&mut self, eye: V, delta: V, contact: Option<V>, publish: bool) {
        self.beacon = if publish {
            self.team.zip(contact)
        } else {
            None
        };
        let end = contact.unwrap_or(eye + delta);
        self.segment = [end.0, end.1, end.2, 1., eye.0, eye.1, eye.2, 5.];
    }
}
impl Combat {
    fn release_targeter(&mut self) -> Result<(), String> {
        let end = self
            .settings
            .target_end
            .as_ref()
            .ok_or("missing laser exit")?;
        end.run(
            &mut self.designator.active,
            self.settings.callbacks[SLOT].delete_last(),
        )?;
        self.designator = Default::default();
        Ok(())
    }
    pub(crate) fn stop_targeter(&mut self) {
        if self.designator.active {
            if let Err(e) = self.release_targeter() {
                eprintln!("laser teardown: {e}");
                self.designator = Default::default();
            }
        }
        if self.status.weapon == Weapon::Targeter {
            self.image = self.settings.graphs[SLOT].start(true);
        }
    }
    pub(super) fn step_targeter(
        &mut self,
        world: &World,
        dt: f32,
        eye: V,
        aim: V,
        down: bool,
    ) -> Result<(), String> {
        let graphs = self.settings.graphs.clone();
        let graph = &graphs[SLOT];
        let fire = graph.fire_slot()?;
        let end = self
            .settings
            .target_end
            .as_ref()
            .ok_or("missing laser exit")?
            .slot;
        let minimum = self.settings.callbacks[SLOT].minimum();
        let mut cursor = self.image;
        let mut energy = self.energy;
        let after = graph.advance_energy(&mut cursor, dt, energy, minimum, down, |slot| {
            if slot == fire {
                let mut ctx = FireContext {
                    side: self.range.side,
                    max_energy: self.settings.tuning.armour.capacity,
                    has_energy_pack: self.recharge.mounted(),
                    ..Default::default()
                };
                let shot = self.settings.callbacks[SLOT]
                    .invoke_with(
                        Input {
                            origin: eye,
                            aim,
                            ammo: 0,
                            seed: self.seed,
                            time_ms: self.time_ms,
                            previous: self.designator.active,
                            cloaked: self.cloak == Some(0),
                            energy,
                        },
                        &mut ctx,
                    )?
                    .ok_or("target projectile rejected")?;
                self.designator.active = true;
                self.designator.team = ctx.target_team;
                if let Some(delay) = shot.recloak.events.remaining() {
                    self.recloak = shot.recloak;
                    self.cloak = Some(delay);
                }
                energy = shot.energy;
                self.seed = shot.seed;
                self.status.events |= FIRE;
            } else if slot == end {
                self.release_targeter()?;
            }
            Ok(down)
        })?;
        self.energy =
            (after + energy - self.energy).clamp(0., self.settings.tuning.armour.capacity);
        self.image = cursor;
        if self.designator.active {
            let delta = aim * self.settings.target_tracer.length;
            let contact = self.sweep(world, eye, delta, None, None).map(|c| c.point);
            self.designator
                .update(eye, delta, contact, self.settings.target_beacon);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{collision::UP, Inventory, INSTALLER};
    #[test]
    fn only_a_team_contact_can_publish_a_beacon() {
        let mut d = Designator::default();
        let delta = V(0., 9., 0.);
        let point = V(0., 3., 1.);
        d.update(UP, delta, Some(point), true);
        assert_eq!(d.beacon, None);
        d.team = Some(2);
        d.update(UP, delta, Some(point), false);
        assert_eq!(d.beacon, None);
        d.update(UP, delta, Some(point), true);
        assert_eq!(d.beacon, Some((2, point)));
        d.update(UP, delta, None, true);
        assert_eq!(d.beacon, None);
        assert_eq!(d.segment[..3], [0., 9., 1.]);
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn targeting_laser_tracks_cover_and_cleans_up() {
        let (_, settings) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
        let mut c = Combat::new(Default::default(), settings);
        c.range.side = crate::movement::CtfTeam::Two;
        let mut w = World::empty();
        w.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        assert!(c
            .range
            .place(&w, &c.settings.damage, V(0., 12., 10.), UP * -1., 0));
        let aim = V(0., 1., 0.);
        let run = |c: &mut Combat, w: &World, dir, down, n| {
            for _ in 0..n {
                c.input(down);
                c.tick(0.008, w, UP, &mut V::default(), dir);
                assert!(!c.callback_error);
            }
        };
        c.select(Weapon::Targeter);
        run(&mut c, &w, aim, false, 70);
        assert_eq!(c.weapon_hud.icon(), Some(43));
        assert_eq!(c.weapon_hud.reticle, Some(44));
        let initial = c.energy;
        run(&mut c, &w, aim, true, 100);
        let (team, point) = c.designator.beacon.unwrap();
        assert_eq!(team, 2);
        assert!((point.1 - 11.4).abs() < 0.01);
        assert!((c.energy - initial + 2.4).abs() < 0.001);
        assert_eq!(c.range.damage_level(&c.settings.damage, 0), Some(0.));
        assert!(c.settings.sounds[c.state_sound() as usize - 1].looping);
        run(&mut c, &w, UP, true, 1);
        assert_eq!(c.designator.beacon, None);
        assert_eq!(c.designator.segment[2], 1001.);
        w.insert(V(-5., 4., -5.), V(5., 4., -5.), V(0., 4., 5.));
        run(&mut c, &w, aim, true, 1);
        assert!((c.designator.beacon.unwrap().1 .1 - 4.).abs() < 0.001);
        run(&mut c, &w, aim, false, 1);
        assert_eq!(c.designator.beacon, None);
        assert_eq!(c.designator.segment, [0.; 8]);
        assert_eq!(c.state_sound(), 0);
        c.energy = 3.01;
        run(&mut c, &w, aim, true, 1);
        assert!(c.energy < 3. && !c.designator.active);
        c.energy = initial;
        run(&mut c, &w, aim, true, 1);
        assert!(c.designator.active);
        c.select(Weapon::Disc);
        run(&mut c, &w, aim, true, 1);
        assert_eq!(c.status.weapon, Weapon::Disc);
        assert!(!c.designator.active && c.designator.beacon.is_none());
        c.queued_loadout = 1;
        c.resupply();
        assert!(c.carries(Weapon::Targeter));
        c.select(Weapon::Targeter);
        run(&mut c, &w, aim, true, 70);
        assert!(c.designator.beacon.is_some());
        c.resupply();
        assert!(!c.designator.active && c.designator.beacon.is_none());
    }
}
