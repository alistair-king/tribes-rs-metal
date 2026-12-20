//! Stationary mission vehicles. Use the authored rotation and DTS bounds
//! for projectile contacts, independently of the render mesh.
use super::{vehicle::Vehicle, Combat, UP, V};
use crate::{
    settings::static_damage::{Change, Condition, Rules, State},
    shape::rotate,
    Terrain,
};
use std::sync::Arc;

pub(super) struct Body {
    pub center: V,
    pub state: Vehicle,
    pub half: V,
    pub class: super::vehicle::Class,
    damage: State,
    rules: Arc<Rules>,
    rotation: [f32; 4],
}

fn rotated(q: [f32; 4], V(x, y, z): V) -> V {
    let [x, y, z] = rotate(q, [x, y, z]);
    V(x, y, z)
}
impl Body {
    pub fn hit(&mut self, hit: super::Hit, time: u32) -> Result<(), String> {
        if self.damage.condition != Condition::Destroyed && hit.amount > 0. {
            self.damage =
                self.rules
                    .update(self.damage, self.center, None, Change::Hit(hit), time)?;
            self.state
                .set_destroyed(self.damage.condition == Condition::Destroyed);
        }
        Ok(())
    }
    pub fn local(&self, v: V) -> V {
        let [x, y, z, w] = self.rotation;
        rotated([-x, -y, -z, w], v)
    }
    pub fn intersect(&self, origin: V, delta: V) -> Option<(f32, V)> {
        crate::targets::intersect(
            V::default(),
            self.half,
            self.local(origin - self.center),
            self.local(delta),
        )
        .map(|(t, n)| (t, rotated(self.rotation, n)))
    }
}
impl Combat {
    pub(crate) fn load_vehicles(&mut self, t: &Terrain) {
        self.tracking.vehicles = t
            .vehicles
            .iter()
            .filter_map(|spawn| {
                let s = &spawn.transform;
                let model = self
                    .settings
                    .vehicles
                    .get(&s.file)
                    .filter(|m| m.class == spawn.class)?;
                let [x, y, z] = s.position;
                Some(Body {
                    center: V(x, y, z) + rotated(s.rotation, model.center),
                    // Provisional dry spawn, matching the script's water exit.
                    state: Vehicle::new(model.class, 1.).ok()?,
                    half: model.half,
                    class: model.class,
                    damage: State {
                        energy: model.energy,
                        ..Default::default()
                    },
                    rules: model.rules.clone(),
                    rotation: s.rotation,
                })
            })
            .collect();
    }
    pub(super) fn hit_vehicle(&mut self, index: usize, hit: super::Hit) {
        if let Err(e) = self.tracking.vehicles[index].hit(hit, self.time_ms) {
            self.callback_error = true;
            eprintln!("Vehicle damage callback failed {e}");
        }
    }
    pub(super) fn step_vehicles(&mut self, elapsed: u32) -> Result<(), String> {
        for body in &mut self.tracking.vehicles {
            let V(x, y, z) = body.local(UP);
            let height = body.half.dot(V(x.abs(), y.abs(), z.abs()));
            let coverage = self.water.coverage(body.center, height);
            let hits = body
                .state
                .step(&self.settings, self.water.kind, coverage, elapsed)?;
            for hit in hits {
                let slot = self
                    .settings
                    .damage
                    .armour
                    .kinds
                    .iter()
                    .position(|k| *k == hit.kind)
                    .ok_or("unknown vehicle liquid damage type")?;
                let [x, y, z] = hit.point;
                body.hit(
                    super::Hit {
                        slot,
                        point: V(x, y, z),
                        owner: None,
                        amount: hit.amount,
                        momentum: V::default(),
                    },
                    self.time_ms,
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        collision::World,
        combat::{vehicle::Class, Water, Weapon},
        fire::{Lock, Target},
        Inventory, INSTALLER,
    };
    #[test]
    fn rotated_hull_respects_local_dimensions_and_world_normal() {
        let body = Body {
            center: V(0., 10., 1.),
            half: V(3., 1., 0.5),
            rotation: crate::shape::mission_rotation("1 0 0 90").unwrap(),
            state: Vehicle::new(Class::Flying, 1.).unwrap(),
            class: Class::Flying,
            rules: Rules::fixture(false),
            damage: State::default(),
        };
        let (t, n) = body.intersect(UP, V(0., 20., 0.)).unwrap();
        assert!((t - 0.475).abs() < 1e-5);
        assert!((n - V(0., -1., 0.)).length() < 1e-5);
        assert!(body.intersect(UP * 2.1, V(0., 20., 0.)).is_none());
    }
    #[test]
    #[ignore = "requires local installer"]
    fn alcatraz_mission_vehicle_lock() {
        let (inv, s) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
        assert_eq!(s.vehicles.len(), 6);
        let t = inv.terrain("alcatraz").unwrap();
        let sky = inv.sky("alcatraz").unwrap();
        let mut mesh = inv.interiors(&t.instances).unwrap();
        let world = World::new(&t, &mesh, &s.ground);
        let count = mesh.vertices.len();
        inv.append_vehicles(&mut mesh, &t, &s).unwrap();
        assert!(mesh.vertices.len() > count);
        let mut water = Water::from_environment(sky.settings);
        water.kind = sky.liquid_type;
        water.bottom = sky.liquid_bottom;
        let mut c = Combat::new(water, s);
        c.load_vehicles(&t);
        assert_eq!(c.tracking.vehicles.len(), 2);
        c.select(Weapon::Missile);
        let [x, y, z] = t.start_eye;
        let eye = V(x, y, z);
        let center = c.tracking.vehicles[1].center;
        let delta = center - eye;
        let aim = delta * (1. / delta.length());
        let target = Target::Vehicle(1);
        assert_eq!(
            c.sweep(&world, eye, delta, None, None)
                .unwrap()
                .seek_target(),
            Some(target)
        );
        assert!(c
            .ray_cast(&world, eye, delta, crate::collision::PLAYER_MASK)
            .is_none());
        for _ in 0..150 {
            c.tick(0.008, &world, eye, &mut V::default(), aim);
        }
        // The Havoc bounds dip into the authored river. The MPB stays dry.
        assert_eq!(c.tracking.vehicles[0].state.heat(), 0.);
        assert_eq!(c.tracking.vehicles[1].state.heat(), 1.);
        assert_eq!(c.tracking.locked, Some(Lock::Object(target)));
        let initial = c.tracking.vehicles[1].damage.energy;
        c.input(true);
        c.tick(0.008, &world, eye, &mut V::default(), aim);
        c.input(false);
        assert_eq!(c.tracking.guidance[0], Some(Lock::Object(target)));
        for _ in 0..220 {
            c.tick(0.008, &world, eye, &mut V::default(), aim);
        }
        assert!(c.shots[0].is_none());
        println!(
            "Initial {initial}, impact {:?}",
            c.tracking.vehicles[1].damage
        );
        assert!((c.tracking.vehicles[1].damage.energy - 400.).abs() < 0.001);
        assert_eq!(c.tracking.vehicles[1].damage.damage, 0.);
        c.water.z = center.2 + 1.;
        c.tick(0.008, &world, eye, &mut V::default(), aim);
        assert_eq!(c.tracking.vehicles[1].state.heat(), 0.);
        assert_eq!(c.tracking.locked, None);
        c.water = water;
        for _ in 0..100 {
            c.tick(0.008, &world, eye, &mut V::default(), aim);
        }
        assert_eq!(c.tracking.locked, Some(Lock::Object(target)));
        let hit = super::super::Hit {
            slot: Weapon::Missile as usize,
            owner: None,
            amount: 20.,
            point: center,
            momentum: V::default(),
        };
        for (name, model) in c.settings.vehicles.iter() {
            let result = model
                .rules
                .update(State::default(), center, None, Change::Hit(hit), 0)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(result.condition, Condition::Destroyed, "{name}");
        }
        let prior = c.tracking.vehicles[1].damage.energy;
        c.water.kind = crate::LiquidType::Lava;
        c.water.z = center.2 + 1.;
        c.step_vehicles(8).unwrap();
        assert!(c.tracking.vehicles[1].damage.energy < prior);
        c.water = water;
        c.hit_vehicle(1, hit);
        c.tick(0.008, &world, eye, &mut V::default(), aim);
        assert_eq!(c.tracking.locked, None);
        assert_eq!(
            c.tracking.vehicles[1].damage.condition,
            Condition::Destroyed
        );
        assert!(!c.callback_error);
    }
}
