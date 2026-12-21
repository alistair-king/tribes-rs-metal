//! Offline generator shields and power loss, following staticShape.cs.
mod damage;
#[cfg(test)]
use crate::combat::Weapon;
use crate::settings::static_damage::Change;
use crate::{
    collision::V,
    combat::Hit,
    settings::{Blast, Generator, Settings},
};

#[derive(Clone, Copy, Default)]
struct State {
    last_team: Option<u8>,
    last_client: Option<crate::settings::static_damage::Attacker>,
    spent: f32,
    damage: f32,
    pending: Option<Blast>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Bank {
    states: [State; 8],
    pub teams: [Option<u32>; 8],
    disabled: u8,
    pub destroyed: u8,
    pub gain: f32,
    pub origin: Option<V>,
    recent: u8,
    timer: f32,
}

impl Bank {
    pub(crate) fn reverse_players(&mut self) {
        for state in &mut self.states {
            state.last_client = state.last_client.map(|a| a.other_perspective());
        }
    }

    // One four-bit Damage sequence frame per generator. Only hull damage
    // contributes, even when the shield is exhausted or power is forced off.
    pub fn damage_frames(&self, g: Option<&Generator>) -> u32 {
        let Some(g) = g else { return 0 };
        self.states
            .iter()
            .enumerate()
            .fold(0, |frames, (i, state)| {
                let frame = (10. * state.damage / g.maximum).round().clamp(0., 10.) as u32;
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
    #[cfg(test)]
    pub(crate) fn hit(
        &mut self,
        settings: &Settings,
        bit: u8,
        center: V,
        weapon: Weapon,
        amount: f32,
    ) {
        self.receive(
            settings,
            bit,
            center,
            Hit {
                slot: weapon as usize,
                amount,
                point: center,
                owner: None,
                momentum: V::default(),
            },
            1,
            0,
        );
    }
    pub fn receive(
        &mut self,
        settings: &Settings,
        bit: u8,
        center: V,
        hit: Hit,
        team: u8,
        time: u32,
    ) {
        let Some(g) = &settings.generator else { return };
        if !bit.is_power_of_two() {
            return;
        }
        if self.destroyed & bit != 0 {
            self.recent = bit;
            self.timer = 2.;
            return;
        }
        if let Err(e) = self.change(g, bit, center, Change::TeamHit(hit, team), time) {
            eprintln!("generator hit: {e}");
        }
    }
    pub fn last_team(&self, bit: u8) -> Option<u8> {
        self.states[bit.trailing_zeros() as usize].last_team
    }
    pub fn last_client(&self, bit: u8) -> Option<crate::settings::static_damage::Attacker> {
        self.states[bit.trailing_zeros() as usize].last_client
    }
    pub fn damage_level(&self, bit: u8) -> f32 {
        self.states[bit.trailing_zeros() as usize].damage
    }
    pub fn take_blast(&mut self, bit: u8) -> Option<Blast> {
        self.states[bit.trailing_zeros() as usize].pending.take()
    }
    pub fn repair(&mut self, g: &Generator, bit: u8, center: V, amount: f32) -> Option<f32> {
        if !bit.is_power_of_two() {
            return None;
        }
        let state = self.states[bit.trailing_zeros() as usize];
        if state.damage <= 0. {
            return None;
        }
        self.change(g, bit, center, Change::Repair(amount), 0)
            .map_err(|e| eprintln!("generator repair: {e}"))
            .ok()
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
    use crate::collision::World;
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
            maximum: 1.5,
            explosion_type: 1.,
            radius_explosion: crate::script::runtime::Program::test("(){}").into(),
            rules: crate::settings::static_damage::Rules::fixture(true),
            file: String::new(),
            energy: 10.,
            recharge: 1.,
            disabled: 1.,
            hum: crate::settings::StateSound {
                looping: true,
                ..sound.clone()
            },
            sound,
        });
        s
    }
    #[test]
    fn recharge_overflow_and_independent_shutdown() {
        let s = settings();
        let mut b = Bank::default();
        b.hit(&s, 1, V::default(), Weapon::Chain, 1.);
        assert_eq!(b.damage_frames(s.generator.as_ref()), 0);
        assert_eq!(b.status(s.generator.as_ref()), (0, [1., 0.5, 1.]));
        b.tick(s.generator.as_ref(), crate::movement::ENERGY_INTERVAL);
        assert_eq!(b.status(s.generator.as_ref()).1[1], 0.6);
        b.hit(&s, 2, V::default(), Weapon::Mortar, 2.);
        assert_eq!(b.status(s.generator.as_ref()), (0, [2., 0., 0.5]));
        b.hit(&s, 2, V::default(), Weapon::Chain, 0.5);
        b.tick(s.generator.as_ref(), 3.);
        assert_eq!(b.disabled, 2);
        assert_eq!(b.states[1].spent, 10.);
        assert_eq!(b.states[0].spent, 0.);
    }
    #[test]
    fn shutdown_precedes_destruction_and_damage_is_capped() {
        let s = settings();
        let mut b = Bank::default();
        b.hit(&s, 1, V::default(), Weapon::Disc, 3.);
        assert_eq!((b.disabled, b.destroyed), (1, 0));
        b.hit(&s, 1, V::default(), Weapon::Chain, 0.5);
        assert_eq!((b.disabled, b.destroyed), (1, 1));
        b.hit(&s, 1, V::default(), Weapon::Disc, 3.);
        assert_eq!(b.states[0].damage, 1.5);
        b.hit(&s, 2, V::default(), Weapon::Disc, 4.);
        assert_eq!((b.disabled, b.destroyed), (3, 3));
    }
    #[test]
    fn repair_rebuilds_before_repowering_and_does_not_refill_shield() {
        let s = settings();
        let g = s.generator.as_ref().unwrap();
        let mut b = Bank::default();
        b.hit(&s, 1, V::default(), Weapon::Disc, 4.);
        b.hit(&s, 2, V::default(), Weapon::Disc, 4.);
        assert_eq!(b.damage_frames(Some(g)), 0xaa);
        b.repair(g, 1, V::default(), 0.5);
        assert_eq!(b.damage_frames(Some(g)), 0xa7);
        assert_eq!((b.destroyed, b.disabled), (2, 3));
        b.repair(g, 1, V::default(), 0.1);
        assert_eq!((b.destroyed, b.disabled), (2, 2));
        assert_eq!(b.states[0].spent, g.energy);
        b.tick(Some(g), crate::movement::ENERGY_INTERVAL);
        assert!(b.states[0].spent < g.energy);
        assert_eq!(b.repair(g, 1, V::default(), 10.), Some(1.));
        assert_eq!(b.repair(g, 1, V::default(), 0.1), None);
        assert_eq!(b.damage_frames(Some(g)), 0xa0);
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn generator_callback_controls_repair_and_secondary_damage() {
        use crate::script::{Definitions, Value};
        let mut files = std::collections::BTreeMap::new();
        crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |path, bytes| {
            if Definitions::selected(path) {
                files.insert(path.to_owned(), bytes.to_vec());
            }
        })
        .unwrap();
        let path = "scripts/staticshape.cs";
        let source = String::from_utf8(files[path].clone()).unwrap();
        let mut load = |script: &str| {
            files.insert(path.to_owned(), script.as_bytes().to_vec());
            let defs = Definitions::load(&files).unwrap();
            let mut settings = settings();
            let g = settings.generator.as_mut().unwrap();

            let Value::Number(kind) = defs.globals["$damagetype::explosion"] else {
                panic!()
            };
            g.explosion_type = kind as f32;
            g.rules = crate::settings::static_damage::Rules::fixture_with_callback(
                &defs,
                g.explosion_type,
            );
            settings
        };
        let center = V(1., 2., 3.);
        let stock = load(&source);
        let mut b = Bank::default();
        b.hit(&stock, 1, center, Weapon::Disc, 4.);
        assert_eq!(
            b.take_blast(1),
            Some(Blast {
                radius: 7.,
                damage: 1.,
                kick: 10.
            })
        );
        b.hit(&stock, 1, center, Weapon::Disc, 4.);
        assert_eq!(b.take_blast(1), None);

        let edited = load(
            &source
                .replace(
                    "%damage >= %this.disabledLevel",
                    "%damage > %this.disabledLevel",
                )
                .replace("if(%this.expDmgRadius)", "if(false)"),
        );
        let mut b = Bank::default();
        b.hit(&edited, 1, center, Weapon::Disc, 3.);
        assert_eq!(b.disabled, 0);
        b.hit(&edited, 1, center, Weapon::Disc, 1.);
        assert_eq!(b.destroyed, 1);
        assert_eq!(b.take_blast(1), None);
        b.repair(edited.generator.as_ref().unwrap(), 1, center, 0.5);
        assert_eq!((b.disabled, b.destroyed), (0, 0));

        let scaled = load(&source.replace("%this.expImpulse,", "%this.expImpulse * 2,"));
        let mut b = Bank::default();
        b.hit(&scaled, 1, center, Weapon::Disc, 4.);
        assert_eq!(b.take_blast(1).unwrap().kick, 20.);

        let broken = load(&source.replace(
            "%obj.setDamageLevel(%this.maxDamage);",
            "%obj.unavailable();",
        ));
        let mut b = Bank::default();
        b.hit(&broken, 1, center, Weapon::Disc, 4.);
        assert_eq!(
            (
                b.disabled,
                b.destroyed,
                b.states[0].damage,
                b.states[0].spent
            ),
            (0, 0, 0., 0.)
        );
        assert_eq!(b.take_blast(1), None);
    }
    #[test]
    fn wall_blocks_generator_blast() {
        let s = settings();
        let mut c = crate::combat::Combat::new(Default::default(), s);
        let mut w = World::empty();
        w.generators.push((1, V(0., 3., 0.), V(1., 1., 1.)));
        w.insert(V(-2., 1., -2.), V(2., 1., -2.), V(0., 1., 2.));
        let blast = Blast {
            radius: 5.,
            damage: 4.,
            kick: 0.,
        };
        c.test_blast(&w, Weapon::Disc, V::default(), blast);
        assert_eq!(c.generators.recent, 0);
        c.test_blast(&w, Weapon::Disc, V(0., 1.9, 0.), blast);
        assert_eq!(c.generators.disabled, 1);
    }
}
