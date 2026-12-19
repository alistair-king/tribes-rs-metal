//! Offline generator shields and power loss, following staticShape.cs.
//! The first transition to Destroyed emits a single secondary blast.
use crate::{
    collision::{World, V},
    combat::Weapon,
    settings::{Blast, Generator, Settings},
};

#[derive(Clone, Copy, Default)]
struct State {
    spent: f32,
    damage: f32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Bank {
    states: [State; 8],
    disabled: u8,
    pub destroyed: u8,
    pub gain: f32,
    pub origin: Option<V>,
    recent: u8,
    timer: f32,
}

impl Bank {
    // One four-bit Damage sequence frame per generator. Only hull damage
    // contributes, even when the shield is exhausted or power is forced off.
    pub fn damage_frames(&self, g: Option<&Generator>) -> u32 {
        let Some(g) = g else { return 0 };
        self.states
            .iter()
            .enumerate()
            .fold(0, |frames, (i, state)| {
                let frame = (10. * state.damage / g.destroyed).round().clamp(0., 10.) as u32;
                frames | (frame << (i * 4))
            })
    }

    pub fn tick(&mut self, config: Option<&Generator>, dt: f32) {
        self.timer = (self.timer - dt).max(0.);
        let Some(g) = config else { return };
        for (i, state) in self.states.iter_mut().enumerate() {
            if self.disabled & (1 << i) == 0 {
                state.spent =
                    (state.spent - g.recharge * dt / crate::movement::ENERGY_INTERVAL).max(0.);
            }
        }
    }
    pub fn hit(&mut self, settings: &Settings, bit: u8, weapon: Weapon, amount: f32) {
        let Some(g) = &settings.generator else { return };
        if !bit.is_power_of_two() || amount <= 0. {
            return;
        }
        self.recent = bit;
        self.timer = 2.;
        if self.destroyed & bit != 0 {
            return;
        }
        let state = &mut self.states[bit.trailing_zeros() as usize];
        let i = weapon as usize;
        let cost = g.cost * g.shield[i];
        let absorbed = amount.min((g.energy - state.spent) / cost);
        state.spent = (state.spent + absorbed * cost).min(g.energy);
        state.damage += (amount - absorbed) * g.hull[i];
        if state.damage >= g.disabled {
            self.disabled |= bit;
            state.spent = g.energy;
        }
        if state.damage >= g.destroyed {
            state.damage = g.destroyed;
            self.destroyed |= bit;
        }
    }
    pub fn blast(
        &mut self,
        world: &World,
        settings: &Settings,
        weapon: Weapon,
        point: V,
        blast: Blast,
    ) {
        for &(bit, center, half) in &world.generators {
            let d = center - point;
            let distance = V(
                (d.0.abs() - half.0).max(0.),
                (d.1.abs() - half.1).max(0.),
                (d.2.abs() - half.2).max(0.),
            )
            .length();
            // The generator's own triangles can be the first hit on this ray.
            if distance > blast.radius
                || world
                    .cast_tagged(point, d)
                    .is_some_and(|(_, _, id)| id != bit)
            {
                continue;
            }
            if let Some(amount) = settings.damage.amount(distance, blast.radius, blast.damage) {
                self.hit(settings, bit, weapon, amount);
            }
        }
    }
    pub fn repair(&mut self, g: &Generator, bit: u8, amount: f32) -> Option<f32> {
        if !bit.is_power_of_two() {
            return None;
        }
        let state = &mut self.states[bit.trailing_zeros() as usize];
        if state.damage <= 0. {
            return None;
        }
        state.damage = (state.damage - amount).max(0.);
        if state.damage < g.destroyed {
            self.destroyed &= !bit;
        }
        if state.damage < g.disabled {
            self.disabled &= !bit;
        }
        self.recent = bit;
        self.timer = 2.;
        Some(1. - state.damage / g.destroyed)
    }
    pub fn status(&self, config: Option<&Generator>) -> (u32, [f32; 3]) {
        let mut info = [0.; 3];
        if let Some(g) = config.filter(|_| self.timer > 0. && self.recent != 0) {
            let i = self.recent.trailing_zeros();
            let state = self.states[i as usize];
            info = [
                (i + 1) as f32,
                1. - state.spent / g.energy,
                (1. - state.damage / g.disabled).max(0.),
            ];
        }
        (self.disabled.into(), info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn settings() -> Settings {
        let mut s = crate::settings::baseline();
        let sound = crate::settings::StateSound {
            path: String::new(),
            volume: 1.,
            near: 1.,
            far: 100.,
            event: 0,
            weapon: Weapon::Disc,
            looping: false,
        };
        s.generator = Some(Generator {
            file: String::new(),
            energy: 10.,
            cost: 5.,
            recharge: 1.,
            disabled: 1.,
            destroyed: 1.5,
            blast: Blast {
                radius: 10.,
                damage: 0.5,
                kick: 1500.,
            },
            hum: crate::settings::StateSound {
                looping: true,
                ..sound.clone()
            },
            sound,
            shield: [1., 1., 1., 2.],
            hull: [1., 1., 1., 0.5],
        });
        s
    }
    #[test]
    fn recharge_overflow_and_independent_shutdown() {
        let s = settings();
        let mut b = Bank::default();
        b.hit(&s, 1, Weapon::Chain, 1.);
        assert_eq!(b.damage_frames(s.generator.as_ref()), 0);
        assert_eq!(b.status(s.generator.as_ref()), (0, [1., 0.5, 1.]));
        b.tick(s.generator.as_ref(), crate::movement::ENERGY_INTERVAL);
        assert_eq!(b.status(s.generator.as_ref()).1[1], 0.6);
        b.hit(&s, 2, Weapon::Mortar, 2.);
        assert_eq!(b.status(s.generator.as_ref()), (0, [2., 0., 0.5]));
        b.hit(&s, 2, Weapon::Chain, 0.5);
        b.tick(s.generator.as_ref(), 3.);
        assert_eq!(b.disabled, 2);
        assert_eq!(b.states[1].spent, 10.);
        assert_eq!(b.states[0].spent, 0.);
    }
    #[test]
    fn shutdown_precedes_destruction_and_damage_is_capped() {
        let s = settings();
        let mut b = Bank::default();
        b.hit(&s, 1, Weapon::Disc, 3.);
        assert_eq!((b.disabled, b.destroyed), (1, 0));
        b.hit(&s, 1, Weapon::Chain, 0.5);
        assert_eq!((b.disabled, b.destroyed), (1, 1));
        b.hit(&s, 1, Weapon::Disc, 3.);
        assert_eq!(b.states[0].damage, 1.5);
        b.hit(&s, 2, Weapon::Disc, 4.);
        assert_eq!((b.disabled, b.destroyed), (3, 3));
    }
    #[test]
    fn repair_rebuilds_before_repowering_and_does_not_refill_shield() {
        let s = settings();
        let g = s.generator.as_ref().unwrap();
        let mut b = Bank::default();
        b.hit(&s, 1, Weapon::Disc, 4.);
        b.hit(&s, 2, Weapon::Disc, 4.);
        assert_eq!(b.damage_frames(Some(g)), 0xaa);
        b.repair(g, 1, 0.5);
        assert_eq!(b.damage_frames(Some(g)), 0xa7);
        assert_eq!((b.destroyed, b.disabled), (2, 3));
        b.repair(g, 1, 0.1);
        assert_eq!((b.destroyed, b.disabled), (2, 2));
        assert_eq!(b.states[0].spent, g.energy);
        b.tick(Some(g), crate::movement::ENERGY_INTERVAL);
        assert!(b.states[0].spent < g.energy);
        assert_eq!(b.repair(g, 1, 10.), Some(1.));
        assert_eq!(b.repair(g, 1, 0.1), None);
        assert_eq!(b.damage_frames(Some(g)), 0xa0);
    }
    #[test]
    fn wall_blocks_generator_blast() {
        let s = settings();
        let mut b = Bank::default();
        let mut w = World::empty();
        w.generators.push((1, V(0., 3., 0.), V(1., 1., 1.)));
        w.insert(V(-2., 1., -2.), V(2., 1., -2.), V(0., 1., 2.));
        let blast = Blast {
            radius: 5.,
            damage: 4.,
            kick: 0.,
        };
        b.blast(&w, &s, Weapon::Disc, V::default(), blast);
        assert_eq!(b.recent, 0);
        b.blast(&w, &s, Weapon::Disc, V(0., 1.9, 0.), blast);
        assert_eq!(b.disabled, 1);
    }
}
