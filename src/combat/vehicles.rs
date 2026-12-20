//! Stationary mission vehicles. Use the authored rotation and DTS bounds
//! for projectile contacts, independently of the render mesh.
use super::{vehicle::Vehicle, Combat, UP, V};
use crate::{shape::rotate, Terrain};

pub(super) struct Body {
    pub center: V,
    pub state: Vehicle,
    half: V,
    rotation: [f32; 4],
}

fn rotated(q: [f32; 4], V(x, y, z): V) -> V {
    let [x, y, z] = rotate(q, [x, y, z]);
    V(x, y, z)
}
impl Body {
    fn local(&self, v: V) -> V {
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
                    rotation: s.rotation,
                })
            })
            .collect();
    }
    pub(super) fn step_vehicles(&mut self, elapsed: u32) -> Result<(), String> {
        for body in &mut self.tracking.vehicles {
            let V(x, y, z) = body.local(UP);
            let height = body.half.dot(V(x.abs(), y.abs(), z.abs()));
            let coverage = self.water.coverage(body.center, height);
            let hits = body
                .state
                .step(&self.settings, self.water.kind, coverage, elapsed)?;
            if !hits.is_empty() {
                return Err("vehicle liquid damage requires a damage receiver".into());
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
        c.input(true);
        c.tick(0.008, &world, eye, &mut V::default(), aim);
        c.input(false);
        assert_eq!(c.tracking.guidance[0], Some(Lock::Object(target)));
        for _ in 0..220 {
            c.tick(0.008, &world, eye, &mut V::default(), aim);
        }
        assert!(c.shots[0].is_none());
        c.water.z = center.2 + 1.;
        c.tick(0.008, &world, eye, &mut V::default(), aim);
        assert_eq!(c.tracking.vehicles[1].state.heat(), 0.);
        assert_eq!(c.tracking.locked, None);
        c.water = water;
        for _ in 0..100 {
            c.tick(0.008, &world, eye, &mut V::default(), aim);
        }
        assert_eq!(c.tracking.locked, Some(Lock::Object(target)));
        assert!(!c.callback_error);
    }
}
