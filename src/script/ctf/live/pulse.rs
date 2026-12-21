//! Fixed pulse sensors share the detector rules used by deployable packs.
use super::*;
use crate::{
    collision::World,
    combat::Detection,
    settings::{pack::Sensor, StateSound},
};
pub(super) fn hum(
    inv: &crate::Inventory,
    defs: &Definitions,
    block: &str,
) -> Result<(String, StateSound), String> {
    let crate::script::Value::Symbol(name) = defs.survey.field(block, "humSound")? else {
        return Err(format!("missing humSound for {block}"));
    };
    let sound = StateSound::read(defs, name, 0, crate::combat::Weapon::Disc)?;
    if !sound.looping || !inv.resources.contains_key(&sound.path) {
        return Err(format!("invalid {block} loop {}", sound.path));
    }
    Ok((name.clone(), sound))
}
pub(super) struct Pulse {
    pub shape: crate::Shape,
    pub faces: Vec<[V; 3]>,
    pub hum: String,
    pub sound: StateSound,
    pub profile: String,
    pub team: u32,
    pub id: u32,
    pub capacity: f32,
    center: V,
    detector: Sensor,
}
impl Pulse {
    pub fn read(
        inv: &crate::Inventory,
        defs: &Definitions,
        id: u32,
        team: u32,
        mut shape: crate::Shape,
    ) -> Result<Self, String> {
        use crate::script::Value;
        let field = |key| match defs.survey.field(&shape.file, key)? {
            Value::Text(s) | Value::Symbol(s) => Ok(s.clone()),
            _ => Err(format!("invalid sensor field {key}")),
        };
        let Value::Number(capacity) = defs.survey.field(&shape.file, "maxEnergy")? else {
            return Err("missing sensor energy".into());
        };
        let (hum, sound) = hum(inv, defs, &shape.file)?;
        let profile = field("sensorData")?;
        let detector = Sensor::read(defs, &profile)?;
        shape.file = field("shapeFile")?.to_ascii_lowercase();
        let faces = inv
            .fixture_collision(&shape)
            .map_err(|e| format!("{} collision: {e}", shape.file))?;
        let path = format!("shapes/{}", shape.file);
        let (V(x, y, z), _) =
            crate::settings::sensor::bounds(inv.resources.get(&path).ok_or("sensor model")?)?;
        let [a, b, c] = shape.scale;
        let offset = crate::shape::rotate(shape.rotation, [a * x, b * y, c * z]);
        let [x, y, z] = std::array::from_fn(|i| shape.position[i] + offset[i]);
        Ok(Self {
            id,
            capacity: *capacity as f32,
            shape,
            faces,
            hum,
            sound,
            profile,
            team,
            center: V(x, y, z),
            detector,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Contact {
    pub team: u8,
    pub point: V,
    pub speed: f32,
    pub cloaked: bool,
    pub jammed: bool,
}

impl Pulse {
    fn detects(&self, stations: &crate::station::Stations, world: &World, target: Contact) -> bool {
        let delta = target.point - self.center;
        self.team != u32::from(target.team)
            && stations.sensor_profile(self.shape.position) == Some(&self.profile)
            && self
                .detector
                .detects(delta.length(), target.speed, target.cloaked, target.jammed)
            && world.cast(self.center, delta).is_none()
    }
    #[cfg(test)]
    pub(super) fn check(&self, stations: &crate::station::Stations, active: bool) {
        let mut world = World::empty();
        let range = match self.shape.file.as_str() {
            "sensor_pulse_medium.dts" => 175.,
            "sensor_pulse_large.dts" => 300.,
            _ => unreachable!(),
        };
        let forward = V(0., 1., 0.);
        let team = match self.team {
            1 => 2,
            2 => 1,
            _ => panic!("unexpected sensor team"),
        };
        let other = Contact {
            point: self.center + forward * (range - 0.01),
            team,
            speed: 0.,
            cloaked: false,
            jammed: false,
        };
        assert!(self.detector.pings);
        assert_eq!(self.detects(stations, &world, other), active);
        for target in [
            Contact {
                team: self.team as u8,
                ..other
            },
            Contact {
                point: self.center + forward * (range + 0.01),
                ..other
            },
            Contact {
                cloaked: true,
                ..other
            },
            Contact {
                jammed: true,
                ..other
            },
        ] {
            assert!(!self.detects(stations, &world, target));
        }
        let p = self.center + forward * 10.;
        world.insert(p + V(-1., 0., -1.), p + V(1., 0., -1.), p + V(0., 0., 1.));
        assert!(!self.detects(stations, &world, other));
        let mut hull = World::empty();
        for &face in &self.faces {
            hull.insert_body(face);
        }
        let top = hull
            .floor(self.center + V(0., 0., 20.))
            .expect("sensor hull");
        assert!(top > self.shape.position[2]);
    }
}
impl Live {
    #[cfg(test)]
    pub(crate) fn sensor_center(&self, team: u32) -> Option<V> {
        self.scripts
            .sensors
            .iter()
            .find(|s| s.team == team)
            .map(|s| s.center)
    }
    pub(crate) fn pulse_contact(
        &self,
        stations: &crate::station::Stations,
        world: &World,
        target: Contact,
    ) -> Detection {
        let mut result = Detection::default();
        for s in &self.scripts.sensors {
            if s.detects(stations, world, target) {
                result.detected = true;
                result.ping |= s.detector.pings;
            }
        }
        result
    }
}

#[test]
#[ignore = "requires local installer"]
fn pulse_damage() {
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    for map in ["titan", "raindance"] {
        let terrain = inv.terrain(map).unwrap();
        let mut c = Combat::new(Default::default(), settings.clone());
        let mut grid = crate::station::Stations::new(
            &terrain,
            &crate::Mesh::default(),
            c.settings.station.as_ref(),
        );
        let mut live = terrain.ctf.unwrap();
        live.install_turrets(&mut c);
        grid.sync_power(&c).unwrap();
        let i = c
            .fixtures
            .iter()
            .position(|t| t.sensor() && t.team == 2)
            .unwrap();
        let pos = c.fixtures[i].position;
        let other = c
            .fixtures
            .iter()
            .find(|t| t.sensor() && t.position != pos)
            .unwrap()
            .position;
        assert!(grid.sensor_ambient(pos) && grid.sensor_ambient(other));
        let world = World::empty();
        let hit = crate::combat::Hit {
            owner: None,
            slot: crate::combat::Weapon::Disc as usize,
            point: c.fixtures[i].center,
            amount: 0.1,
            momentum: V::default(),
        };
        for _ in 0..100 {
            c.hit_fixture(i, hit);
            if !c.fixtures[i].enabled() {
                break;
            }
        }
        assert!(!c.fixtures[i].enabled() && c.fixtures[i].intact());
        grid.sync_power(&c).unwrap();
        live.fire_turrets(&mut c, &world, 0.008).unwrap();
        assert!(!grid.sensor_ambient(pos) && grid.sensor_ambient(other));
        grid.charge_fixtures(&mut c, 0.032);
        assert_eq!(c.fixtures[i].state.energy, 0.);
        assert!(grid.sensor_sound(pos).is_none() && grid.sensor_profile(pos).is_none());
        c.hit_fixture(
            i,
            crate::combat::Hit {
                amount: 100.,
                ..hit
            },
        );
        assert!(!c.fixtures[i].intact());
        live.fire_turrets(&mut c, &world, 0.008).unwrap();
        assert_eq!(live.local_stat("sensorDestroys"), 1.);
        assert_eq!(c.fixtures[i].repair(10.), Some(1.));
        grid.sync_power(&c).unwrap();
        assert!(grid.sensor_ambient(pos) && grid.sensor_ambient(other));
        grid.charge_fixtures(&mut c, 0.032);
        let energy = c.fixtures[i].state.energy;
        assert!(energy > 0. && energy < c.fixtures[i].capacity);
        grid.charge_fixtures(&mut c, 100.);
        assert_eq!(c.fixtures[i].state.energy, c.fixtures[i].capacity);
        assert!(grid.sensor_sound(pos).is_some() && grid.sensor_profile(pos).is_some());
    }
}
