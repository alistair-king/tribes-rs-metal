//! Keep one ELF projectile alive between the image's entry and exit callbacks.
use super::{Combat, Weapon, World, FIRE, V};
use crate::{
    fire::{FireContext, Input},
    settings::elf::{Contact, Rules},
};

const SLOT: usize = Weapon::Elf as usize;
impl Combat {
    pub(crate) fn beam_audio(&self, eye: V, right: V) -> ([u32; 2], [[f32; 2]; 2]) {
        let mut voices = [0; 2];
        let mut mix = [[0.; 2]; 2];
        for (segment, sounds) in &self.turret_beams {
            for (i, &voice) in sounds.iter().enumerate() {
                if voice == 0 {
                    continue;
                }
                let k = if i == 0 { 4 } else { 0 };
                let d = V(segment[k], segment[k + 1], segment[k + 2]) - eye;
                let gain = self.settings.sounds[voice as usize - 1].gain(d.length());
                if gain > mix[i][0] {
                    voices[i] = voice;
                    mix[i] = [gain, super::stereo_pan(d, right)];
                }
            }
        }
        (voices, mix)
    }
    pub(crate) fn turret_elf_hit(&mut self, id: u32, peer: Option<usize>, hit: super::Hit) {
        let health = |c: &Combat| peer.map_or(c.status.health, |i| 1. - c.range.damage_fraction(i));
        let before = health(self);
        if let Some(i) = peer {
            self.range.hit(&self.settings.damage, i, hit, self.time_ms)
        } else {
            self.armour_hit(hit, None);
        }
        if health(self) < before {
            self.turret_hits
                .push((id, peer, self.settings.damage.armour.kinds[hit.slot]));
        }
    }
    fn elf_contact(&mut self, rules: &Rules, i: usize, event: Contact) -> Result<(), String> {
        let team = self.range.team(Some(i));
        let (power, position, destroyed) = self.range.power(i);
        let out = self
            .elf
            .contact(rules, power, position, destroyed, team, event)?;
        if out.shield {
            self.range.shield_flash(i)
        }
        if let Some(hit) = out.hit {
            self.range.hit(&self.settings.damage, i, hit, self.time_ms)
        }
        Ok(())
    }
    fn release_elf(&mut self, rules: &Rules) -> Result<(), String> {
        if let Some(i) = self.elf.target {
            self.elf_contact(rules, i, Contact::Release)?;
            self.elf.target = None;
        }
        self.elf
            .end(rules, self.settings.callbacks[SLOT].delete_last())
    }
    pub(crate) fn stop_elf(&mut self) {
        if self.elf.active {
            if let Some(rules) = self.settings.elf.clone() {
                if let Err(err) = self.release_elf(&rules) {
                    eprintln!("ELF teardown: {err}");
                    if let Some(i) = self.elf.target {
                        self.range.power(i).0.restore_rate();
                    }
                }
            }
        }
        if self.status.weapon == Weapon::Elf {
            self.image = self.settings.graphs[SLOT].start(true);
        }
        self.elf = Default::default();
    }
    pub(super) fn step_elf(
        &mut self,
        world: &World,
        dt: f32,
        eye: V,
        aim: V,
        down: bool,
    ) -> Result<(), String> {
        let rules = self.settings.elf.clone().ok_or("missing ELF rules")?;
        let graphs = self.settings.graphs.clone();
        let graph = &graphs[SLOT];
        let fire = graph.fire_slot()?;
        let minimum = self.settings.callbacks[SLOT].minimum();
        let mut cursor = self.image;
        cursor.wet = self.water.submerged(eye);
        let delta = aim * self.settings.elf_tracer.length;
        let hit = if self.elf.active || down {
            self.sweep(world, eye, delta, None, None)
        } else {
            None
        };
        let target = hit.as_ref().and_then(|c| c.target);
        let mut entered = false;
        let mut energy = self.energy;
        let after = graph.advance_energy(&mut cursor, dt, energy, minimum, down, |slot| {
            if slot == fire {
                let mut ctx = FireContext {
                    side: self.range.side,
                    has_target: target.is_some(),
                    max_energy: self.settings.tuning.armour.capacity,
                    has_energy_pack: self.recharge.mounted(),
                    ..Default::default()
                };
                let input = Input {
                    origin: eye,
                    aim,
                    ammo: 0,
                    seed: self.seed,
                    time_ms: self.time_ms,
                    previous: false,
                    cloaked: self.cloak == Some(0),
                    energy,
                };
                let shot = self.settings.callbacks[SLOT]
                    .invoke_with(input, &mut ctx)?
                    .ok_or("ELF shot rejected")?;
                self.elf.start(&rules, self.range.team(None));
                if let Some(name) = ctx.sound {
                    self.elf.one_shot = rules.sound(&name)?;
                }
                if let Some(delay) = shot.recloak.events.remaining() {
                    self.recloak = shot.recloak;
                    self.cloak = Some(delay);
                }
                energy = shot.energy;
                entered = true;
            } else if slot == rules.end.slot {
                self.release_elf(&rules)?;
            }
            Ok(down)
        })?;
        self.energy =
            (after + energy - self.energy).clamp(0., self.settings.tuning.armour.capacity);
        self.image = cursor;
        if entered {
            self.status.events |= FIRE;
        }
        if !self.elf.active {
            return Ok(());
        }
        if let Some(i) = self.elf.target {
            if self.range.power(i).2 {
                self.elf_contact(&rules, i, Contact::Check)?;
                return Ok(());
            }
            if target != Some(i) {
                self.elf_contact(&rules, i, Contact::Release)?;
                self.elf.target = None;
            } else {
                self.elf_contact(&rules, i, Contact::Elapsed((dt * 1000.).round() as u32))?;
            }
        }
        if let Some(i) = target {
            if self.elf.target.is_none() {
                self.elf_contact(&rules, i, Contact::Acquire)?;
                self.elf.target = Some(i);
            }
            let end = hit.unwrap().point;
            self.elf.segment = [end.0, end.1, end.2, 1., eye.0, eye.1, eye.2, 3.];
        } else {
            self.elf.segment = [0.; 8];
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{collision::UP, Inventory, INSTALLER};
    #[test]
    #[ignore = "requires the local base game installer"]
    fn elf_held_beam_and_release() {
        let (_, s) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
        let mut c = Combat::new(Default::default(), s);
        let mut w = World::empty();
        w.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        assert!(c
            .range
            .place(&w, &c.settings.damage, V(0., 12., 10.), UP * -1., 0));
        let aim = V(0., 1., 0.);
        c.select(Weapon::Elf);
        let run = |c: &mut Combat, aim, down, n| {
            for _ in 0..n {
                c.input(down);
                c.tick(0.008, &w, UP, &mut V::default(), aim);
                assert!(!c.callback_error);
            }
        };
        run(&mut c, aim, false, 70);
        assert_eq!(c.weapon_hud.icon(), Some(39));
        assert_eq!(c.weapon_hud.reticle, Some(40));
        c.water = crate::combat::Water {
            x: -1.,
            y: -1.,
            z: 2.,
            width: 20.,
            height: 20.,
            ..Default::default()
        };
        run(&mut c, aim, true, 1);
        assert!(!c.elf.active);
        c.water = Default::default();
        run(&mut c, aim, false, 70);
        let initial = c.energy;
        let power = *c.range.power(0).0;
        run(&mut c, aim, true, 100);
        assert_eq!(c.elf.target, Some(0));
        assert!(c.elf.active && c.elf.hit_sound() > 0 && c.state_sound() > 0);
        assert!((c.energy - initial + 4.).abs() < 0.001);
        assert!(c.range.power(0).0.level < power.level);
        assert!((c.range.power(0).0.rate - power.rate + 1.).abs() < 0.001);
        run(&mut c, UP, true, 1);
        assert_eq!(c.elf.target, None);
        assert!(c.elf.active && c.elf.hit_sound() == 0);
        assert!((c.range.power(0).0.rate - power.rate).abs() < 0.001);
        run(&mut c, aim, true, 400);
        assert_eq!(c.range.power(0).0.level, 0.);
        assert_eq!(c.range.damage_level(&c.settings.damage, 0), Some(0.));
        run(&mut c, aim, false, 1);
        assert!(!c.elf.active);
        assert!(c.elf.hit_sound() == 0);
        run(&mut c, aim, true, 1);
        c.select(Weapon::Disc);
        run(&mut c, aim, true, 1);
        assert_eq!(c.status.weapon, Weapon::Disc);
        assert!(!c.elf.active);
        assert!((c.range.power(0).0.rate - power.rate).abs() < 0.001);
        c.select(Weapon::Elf);
        run(&mut c, aim, false, 70);
        c.energy = 3.01;
        run(&mut c, aim, true, 1);
        assert!(c.energy < 3. && !c.elf.active);
        c.energy = initial;
        run(&mut c, aim, true, 2);
        assert_eq!(c.elf.target, Some(0));
        let mut covered = World::empty();
        covered.insert(V(-5., 5., -5.), V(5., 5., -5.), V(0., 5., 5.));
        c.input(true);
        c.tick(0.008, &covered, UP, &mut V::default(), aim);
        assert!(c.elf.active && c.elf.target.is_none());
        assert_eq!(c.elf.remaining(), None);
        c.input(true);
        c.tick(0.008, &w, V(0., -20., 1.), &mut V::default(), aim);
        assert!(c.elf.target.is_none());
        run(&mut c, aim, true, 1);
        assert_eq!(c.elf.target, Some(0));
        for _ in 0..12 {
            if c.range.power(0).2 {
                break;
            }
            c.range.bullet(&c.settings.damage, 0);
        }
        assert!(c.range.power(0).2);
        run(&mut c, aim, true, 1);
        assert!(!c.elf.active && c.elf.target.is_none() && c.elf.hit_sound() == 0);
        assert_eq!(c.elf.remaining(), None);
        run(&mut c, aim, false, 1);
        c.range.reset();
        run(&mut c, aim, true, 1);
        assert_eq!(c.elf.target, Some(0));
        c.clear_targets();
        assert!(c.range.place_on_team(
            &w,
            &c.settings.damage,
            V(0., 12., 10.),
            UP * -1.,
            0,
            c.range.team(None)
        ));
        run(&mut c, aim, false, 70);
        run(&mut c, aim, true, 100);
        assert_eq!(c.elf.target, Some(0));
        assert_eq!(c.range.power(0).0.rate, power.rate);
        assert_eq!(c.range.power(0).0.level, power.level);
        c.damage(10.);
        assert!(!c.elf.active && c.elf.hit_sound() == 0);
        assert!((c.range.power(0).0.rate - power.rate).abs() < 0.001);
    }
}
