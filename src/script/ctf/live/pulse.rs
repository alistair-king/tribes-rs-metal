//! Fixed pulse sensors share the detector rules used by deployable packs.
use super::*;
use crate::{
    collision::World,
    combat::Detection,
    settings::{pack::Sensor, StateSound},
};
pub(super) struct Pulse {
    pub shape: crate::Shape,
    pub faces: Vec<[V; 3]>,
    pub hum: String,
    pub sound: StateSound,
    pub profile: String,
    team: u32,
    center: V,
    detector: Sensor,
}
impl Pulse {
    pub fn read(
        inv: &crate::Inventory,
        defs: &Definitions,
        team: u32,
        mut shape: crate::Shape,
    ) -> Result<Self, String> {
        use crate::script::Value;
        let field = |key| match defs.survey.field(&shape.file, key)? {
            Value::Text(s) | Value::Symbol(s) => Ok(s.clone()),
            _ => Err(format!("invalid sensor field {key}")),
        };
        let hum = field("humSound")?;
        let sound = StateSound::read(defs, &hum, 0, crate::combat::Weapon::Disc)?;
        if !sound.looping || !inv.resources.contains_key(&sound.path) {
            return Err(format!("invalid sensor loop {}", sound.path));
        }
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
