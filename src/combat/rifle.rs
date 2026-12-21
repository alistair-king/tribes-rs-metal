//! Instant ray query and the native objects used by SniperProjectileData.
use super::{Combat, Hit, Weapon, World, V};
use crate::{
    fire::FireContext,
    script::{
        runtime::{Fields, Native, Program, Val},
        Definitions,
    },
    settings::StateSound,
};
const DATA: u32 = 1;
const SHOT: u32 = 2;
const TARGET: u32 = 3;
const BLOCK: u32 = 4;
const CLIENT: u32 = 5;
const SOURCE: u32 = 6;

#[derive(Debug)]
pub(crate) struct Rules {
    collision: Program,
    damage: f32,
    kind: f32,
    multiplier: f32,
    fade: f32,
    sounds: [(String, u32); 2],
}
impl Rules {
    pub fn load(
        defs: &Definitions,
        name: &str,
        sounds: &mut Vec<StateSound>,
        damage: f32,
        kind: f32,
        multiplier: f32,
        fade: f32,
    ) -> Result<Self, String> {
        let mut bind = |name: &str| -> Result<_, String> {
            sounds.push(StateSound::read(defs, name, super::FIRE, Weapon::Rifle)?);
            Ok((name.to_ascii_lowercase(), sounds.len() as u32))
        };
        Ok(Self {
            collision: Program::datablock(defs, DATA, name, "onCollision")?,
            damage,
            kind,
            multiplier,
            fade,
            sounds: [
                bind("SniperRifleFireSound")?,
                bind("SniperRifleDryFireSound")?,
            ],
        })
    }
    fn collide(
        &self,
        factor: f32,
        head: Option<bool>,
        point: V,
        normal: V,
    ) -> Result<Option<Hit>, String> {
        let mut fields = Fields::default();
        fields.put(DATA, "directdamage", Val::Num(self.damage));
        fields.put(DATA, "directdamagetype", Val::Num(self.kind));
        fields.put(DATA, "rifleheadmultiplier", Val::Num(self.multiplier));
        fields.put(SHOT, "damagefactor", Val::Num(factor));
        fields.put(SHOT, "sourceobject", Val::Object(SOURCE));
        let mut host = Contact {
            head,
            hit: None,
            kind: self.kind,
        };
        self.collision.run(
            &mut host,
            &mut fields,
            &[
                Val::Object(DATA),
                Val::Object(SHOT),
                Val::Object(TARGET),
                Val::Num(1.),
                Val::Vector(point),
                Val::Vector(normal),
            ],
        )?;
        Ok(host.hit)
    }
}
struct Contact {
    head: Option<bool>,
    hit: Option<Hit>,
    kind: f32,
}
impl Native for Contact {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        Ok(match (id, name, args) {
            (Some(TARGET), "getdatablock", []) => Object(BLOCK),
            (Some(BLOCK), "getclassname", []) => Text(
                if self.head.is_some() {
                    "PlayerData"
                } else {
                    "StaticShapeData"
                }
                .into(),
            ),
            (Some(TARGET), "getdamagelocation", [Vector(_)]) => Text(
                if self.head == Some(true) {
                    "head"
                } else {
                    "torso"
                }
                .into(),
            ),
            (Some(TARGET), "getownerclient", []) => Object(CLIENT),
            (Some(TARGET), "damage", [Object(SOURCE), Vector(point), Num(amount), Num(kind)])
                if *kind == self.kind
                    && amount.is_finite()
                    && *amount >= 0.
                    && self.hit.is_none() =>
            {
                self.hit = Some(Hit {
                    slot: Weapon::Rifle as usize,
                    owner: None,
                    point: *point,
                    amount: *amount,
                    momentum: V::default(),
                });
                Empty
            }
            _ => return Err(format!("unsupported rifle contact {name} {args:?}")),
        })
    }
}

#[derive(Default)]
pub(crate) struct Beam {
    pub sound: u32,
    pub segment: [f32; 8],
    duration: f32,
    intensity: f32,
    remaining: f32,
}
impl Beam {
    pub fn age(&mut self, dt: f32) {
        if self.remaining > 0. {
            self.remaining = (self.remaining - dt).max(0.);
            self.segment[3] = self.intensity * self.remaining / self.duration;
        }
    }
}
impl Combat {
    pub(super) fn fire_lance(&mut self, world: &World, eye: V, aim: V) -> Result<bool, String> {
        let slot = Weapon::Lance as usize;
        let mut ctx = FireContext {
            side: self.range.side,
            scene: Some((self, world)),
            ..Default::default()
        };
        let Some(shot) = self.settings.callbacks[slot].invoke_with(
            crate::fire::Input {
                origin: eye,
                aim,
                ammo: 0,
                seed: self.seed,
                time_ms: self.time_ms,
                previous: false,
                cloaked: self.cloak == Some(0),
                energy: self.energy,
            },
            &mut ctx,
        )?
        else {
            // TR2 can stop a friendly hit after charging the shooter.
            if let Some((energy, recloak)) = ctx.early_return {
                self.energy = energy.min(self.settings.tuning.armour.capacity);
                if let Some(delay) = recloak.events.remaining() {
                    self.recloak = recloak;
                    self.cloak = Some(delay);
                }
            }
            return Ok(false);
        };
        let sound = match ctx.sound.as_deref() {
            Some("shocklancemisssound") => self.settings.lance_sounds[0],
            Some("shocklancehitsound") => self.settings.lance_sounds[1],
            None => 0,
            _ => return Err("unknown lance sound".into()),
        };
        let end = ctx.contact.as_ref().map_or(
            shot.origin + shot.direction * self.settings.lance_tracer.length,
            |c| c.point,
        );
        let duration = self.settings.lance_duration;
        let FireContext {
            contact,
            damage,
            impulse,
            ..
        } = ctx;
        self.energy = shot.energy.min(self.settings.tuning.armour.capacity);
        self.seed = shot.seed;
        if let Some(delay) = shot.recloak.events.remaining() {
            self.recloak = shot.recloak;
            self.cloak = Some(delay);
        }
        self.beam = Beam {
            sound,
            duration,
            remaining: duration,
            intensity: 1.,
            segment: [
                end.0,
                end.1,
                end.2,
                1.,
                shot.origin.0,
                shot.origin.1,
                shot.origin.2,
                4.,
            ],
        };
        if let Some(i) = contact.as_ref().and_then(|c| c.target) {
            self.range.apply_impulse(&self.settings.damage, i, impulse);
        }
        if let (Some(c), Some(amount)) = (contact, damage) {
            self.direct_hit(
                world,
                &c,
                Hit {
                    slot,
                    owner: None,
                    point: c.point,
                    amount,
                    momentum: impulse,
                },
            );
        }
        Ok(true)
    }
    pub(super) fn fire_rifle(&mut self, world: &World, eye: V, aim: V) -> Result<bool, String> {
        let rules = self.settings.rifle.as_ref().ok_or("missing rifle rules")?;
        let mut ctx = FireContext {
            side: self.range.side,
            max_energy: self.settings.tuning.armour.capacity,
            has_energy_pack: self.recharge.mounted(),
            ..Default::default()
        };
        let shot = self.settings.callbacks[Weapon::Rifle as usize].invoke_with(
            crate::fire::Input {
                origin: eye,
                aim,
                ammo: 0,
                seed: self.seed,
                time_ms: self.time_ms,
                previous: self.beam.remaining > 0.,
                cloaked: self.cloak == Some(0),
                energy: self.energy,
            },
            &mut ctx,
        )?;
        let sound = ctx
            .sound
            .map(|name| {
                rules
                    .sounds
                    .iter()
                    .find(|s| s.0 == name)
                    .map(|s| s.1)
                    .ok_or_else(|| format!("unknown rifle sound {name}"))
            })
            .transpose()?
            .unwrap_or(0);
        let Some(shot) = shot else {
            self.beam.sound = sound;
            return Ok(false);
        };
        let factor = shot.damage_factor.ok_or("missing rifle damageFactor")?;
        let intensity = shot
            .energy_percentage
            .ok_or("missing rifle energy percentage")?;
        let delta = shot.direction * self.settings.rifle_tracer.length;
        let contact = self.sweep(world, shot.origin, delta, None, None);
        let end = contact.as_ref().map_or(shot.origin + delta, |c| c.point);
        let damage = if let Some(c) = &contact {
            let head = c
                .target
                .map(|i| self.range.head_hit(&self.settings.damage, i, c.point));
            rules.collide(factor, head, c.point, c.normal)?
        } else {
            None
        };
        if let (Some(entries), Some(point)) = (
            &self.settings.water_entry,
            self.water.crossing(shot.origin, end - shot.origin),
        ) {
            let i = Weapon::Rifle as usize;
            self.splash[i].enter(&entries[i], point, 0);
        }
        self.energy = shot.energy.min(ctx.max_energy);
        self.seed = shot.seed;
        self.beam = Beam {
            sound,
            duration: rules.fade,
            remaining: rules.fade,
            intensity,
            segment: [
                end.0,
                end.1,
                end.2,
                intensity,
                shot.origin.0,
                shot.origin.1,
                shot.origin.2,
                2.,
            ],
        };
        if let Some(c) = contact {
            if let Some(hit) = damage {
                self.direct_hit(world, &c, hit);
            }
            self.impact_sound(Weapon::Rifle, false, end, eye);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{collision::UP, combat::FIRE, Inventory, INSTALLER};
    #[test]
    fn beam_fades_without_changing_its_endpoint() {
        let mut beam = Beam {
            duration: 2.,
            remaining: 2.,
            intensity: 0.6,
            segment: [1., 2., 3., 0.6, 4., 5., 6., 2.],
            sound: 0,
        };
        beam.age(0.5);
        assert!((beam.segment[3] - 0.45).abs() < 1e-6);
        beam.age(2.);
        assert_eq!(beam.segment, [1., 2., 3., 0., 4., 5., 6., 2.]);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn original_lance_casts_and_uses_target_facing() {
        let (_, settings) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        let mut c = Combat::new(Default::default(), settings);
        let aim = V(0., 1., 0.);
        let full = c.energy;
        c.select(Weapon::Lance);
        for _ in 0..70 {
            c.input(false);
            c.tick(0.008, &world, UP, &mut V::default(), aim);
        }
        assert_eq!(c.status.weapon, Weapon::Lance);
        assert_eq!(c.weapon_hud.icon(), Some(41));
        assert_eq!(c.weapon_hud.reticle, Some(42));
        let i = Weapon::Lance as usize;
        for (energy, wet) in [(14.99, false), (15., true), (15., false)] {
            let graph = &c.settings.graphs[i];
            let mut cursor = graph.start(true);
            cursor.wet = wet;
            let events = graph.advance(
                &mut cursor,
                0.008,
                c.settings.callbacks[i].available(0, energy),
                true,
                false,
            );
            assert_eq!(events & FIRE != 0, !wet && energy >= 15.);
        }
        assert!(c.range.place(
            &world,
            &c.settings.damage,
            V(0., 0., 6.),
            V(0., 1., -1.) * std::f32::consts::FRAC_1_SQRT_2,
            0
        ));
        c.cloak = Some(0);
        c.fire_lance(&world, V(0., -9., 1.), aim).unwrap();
        assert_eq!(c.energy, full);
        assert_eq!(c.cloak, Some(500));
        assert_eq!(c.beam.sound, c.settings.lance_sounds[0]);
        assert_eq!(c.range.damage_level(&c.settings.damage, 0), Some(0.));
        c.fire_lance(&world, UP, aim).unwrap();
        assert_eq!(c.energy, full - 15.);
        assert_eq!(c.beam.sound, c.settings.lance_sounds[1]);
        assert!(
            (c.range.damage_level(&c.settings.damage, 0).unwrap()
                - 0.45 * c.settings.damage.profiles[0].scale[i])
                .abs()
                < 1e-5
        );
        let before = c.range.orientation(0).0;
        c.range.tick(&world, 0.008);
        assert!(c.range.orientation(0).0 .1 > before.1);
        c.range.reset();
        c.fire_lance(&world, V(0., 12., 1.), aim * -1.).unwrap();
        assert_eq!(c.range.damage_level(&c.settings.damage, 0), None);
        c.clear_targets();
        assert!(c.range.place_on_team(
            &world,
            &c.settings.damage,
            V(0., 6., 6.),
            UP * -1.,
            0,
            c.range.team(None)
        ));
        for (eye, dir) in [(UP, aim), (V(0., 12., 1.), aim * -1.)] {
            c.range.reset();
            c.energy = full;
            let before = c.range.orientation(0).0;
            assert!(c.fire_lance(&world, eye, dir).unwrap());
            assert_eq!(c.energy, full - 15.);
            assert_eq!(c.beam.sound, c.settings.lance_sounds[1]);
            assert_eq!(c.range.damage_level(&c.settings.damage, 0), Some(0.));
            c.range.tick(&world, 0.008);
            assert!((c.range.orientation(0).0 - before).dot(dir) > 0.);
        }
        c.range.reset();
        world.insert(V(-5., 3., -5.), V(5., 3., -5.), V(0., 3., 5.));
        c.energy = full;
        c.fire_lance(&world, UP, aim).unwrap();
        assert_eq!(c.energy, full - 15.);
        assert_eq!(c.beam.sound, c.settings.lance_sounds[0]);
        assert_eq!(c.range.damage_level(&c.settings.damage, 0), Some(0.));
        assert!((c.beam.segment[1] - 3.).abs() < 1e-5);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn original_rifle_hits_and_stops_at_cover() {
        let (_, settings) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        let mut c = Combat::new(Default::default(), settings);
        let aim = V(0., 1., 0.);
        let shot = |c: &mut Combat, w: &World, eye| c.fire_rifle(w, eye, aim).unwrap();
        let full = c.energy;
        assert!(!shot(&mut c, &world, UP));
        assert_eq!(c.energy, full);
        c.queued_loadout = 1;
        c.queued_repair = false;
        c.resupply();
        assert!(c.carries(Weapon::Rifle) && c.recharge.mounted());
        c.select(Weapon::Rifle);
        for _ in 0..70 {
            c.input(false);
            c.tick(0.008, &world, UP, &mut V::default(), aim);
        }
        assert_eq!(c.status.weapon, Weapon::Rifle);
        assert_eq!(c.weapon_hud.icon(), Some(37));
        assert_eq!(c.weapon_hud.reticle, Some(38));
        assert!(c.weapon_hud.text.is_empty());
        let i = Weapon::Rifle as usize;
        let graph = &c.settings.graphs[i];
        for (energy, wet) in [(5.99, false), (6., true), (6., false)] {
            let mut cursor = graph.start(true);
            cursor.wet = wet;
            let available = c.settings.callbacks[i].available(0, energy);
            let events = graph.advance(&mut cursor, 0.008, available, true, false);
            assert_eq!(events & FIRE != 0, !wet && energy >= 6.);
        }
        c.input(true);
        c.tick(0.008, &world, UP, &mut V::default(), aim);
        assert_ne!(c.status.events & FIRE, 0);
        assert_eq!(c.beam.segment[1], 1000.);
        assert_eq!(c.energy, 0.);
        assert!(c
            .range
            .place(&world, &c.settings.damage, V(0., 12., 10.), UP * -1., 0));
        for (z, energy, expected) in [(1., 0.5, 0.1), (1., 1., 0.4), (2.1, 1., 0.52)] {
            c.range.reset();
            c.energy = full * energy;
            assert!(shot(&mut c, &world, UP * z));
            let damage = c.range.damage_level(&c.settings.damage, 0).unwrap();
            assert!((damage - expected * 1.12).abs() < 1e-5, "{damage}");
            assert!((c.beam.segment[1] - 11.4).abs() < 0.01);
        }
        c.range.reset();
        world.insert(V(-5., 5., -5.), V(5., 5., -5.), V(0., 5., 5.));
        c.energy = full;
        assert!(shot(&mut c, &world, UP));
        assert_eq!(c.beam.segment[1], 5.);
        assert_eq!(c.range.damage_level(&c.settings.damage, 0), Some(0.));
    }
}
