//! Run the existing fixed-equipment and station callbacks on the recorded
//! path. A life change resets the shooter, never the equipment timeline.
use super::{Combat, World, STEP, V};
use crate::{network::recording::StationFrame, script::ctf::Live, station::Stations};
use std::sync::Arc;

pub struct GridFrame {
    pub poses: [[f32; 8]; 120],
    pub lights: Vec<u32>,
    pub alarms: Vec<u32>,
    pub(crate) muted: Vec<usize>,
}

#[derive(Default)]
pub struct EquipmentFrame {
    pub disabled: u32,
    pub destroyed: u32,
    pub damage: u32,
    pub blast: [f32; 2],
    pub grid: Option<Arc<GridFrame>>,
}

pub(crate) struct Scene<'a> {
    pub world: &'a mut World,
    pub stations: Option<&'a mut Stations>,
    pub live: Option<Box<Live>>,
    pub poses: [[f32; 8]; 120],
    grid: Option<Arc<GridFrame>>,
    disabled: u32,
    budget: usize,
}

impl<'a> Scene<'a> {
    pub fn new(world: &'a mut World) -> Self {
        Self {
            world,
            stations: None,
            live: None,
            poses: [[0.; 8]; 120],
            grid: None,
            disabled: 0,
            budget: 1_000_000,
        }
    }

    pub fn visit(
        &mut self,
        combat: &mut Combat,
        pos: V,
        velocity: V,
        body: bool,
    ) -> Option<Box<StationFrame>> {
        let stations = self.stations.as_mut()?;
        if !body {
            stations.visit = Default::default();
            return None;
        }
        let config = combat.settings.station.as_ref()?;
        if !stations.occupied() && stations.pad_contact(pos, config, 0.).is_none() {
            return None;
        }
        stations.visit.activated = false;
        // Only the recorded mount stream can select a weapon on release.
        stations.service_tick(pos, velocity, combat, STEP, None);
        let sound = stations.visit.activated;
        let unarmed = stations.unmounted();
        let (pose, fx) = stations.frame(combat.settings.station.as_ref());
        if pose[0][3] == 0. && !sound && !unarmed {
            return None;
        }
        let fx = if fx.len() <= self.budget {
            self.budget -= fx.len();
            fx.to_vec()
        } else {
            Vec::new()
        };
        Some(Box::new(StationFrame {
            pose,
            fx,
            sound,
            unarmed,
        }))
    }

    // Share a snapshot across ticks until a power or fixture transition.
    pub fn capture(&mut self, combat: &mut Combat) -> EquipmentFrame {
        let cfg = combat.settings.generator.as_ref();
        let disabled = combat.generators.status(cfg).0;
        let damage = combat.generators.damage_frames(cfg);
        self.world.destroyed = combat.generators.destroyed;
        let changed = combat
            .fixtures
            .iter()
            .any(|f| f.disabled || f.destroyed_from.is_some());
        if let Some(stations) = &mut self.stations {
            if self.grid.is_none() || self.disabled != disabled || changed {
                if let Err(e) = stations.sync_power(combat) {
                    eprintln!("Replay equipment power failed {e}");
                }
                if let Some(live) = &mut self.live {
                    if changed {
                        if let Err(e) = live.fixture_callbacks(combat) {
                            eprintln!("Replay equipment damage failed {e}");
                        }
                    }
                    live.update_power(stations);
                    live.stand_poses(&mut self.poses, 0);
                }
                let mut lights = stations.lights().to_vec();
                let n = lights.len();
                lights.resize(2 * n, 0);
                for f in &combat.fixtures {
                    if let Some(i) = f.station().filter(|_| !f.intact()) {
                        lights[n + i / 32] |= 1 << (i % 32);
                    }
                }
                self.disabled = disabled;
                self.grid = Some(Arc::new(GridFrame {
                    muted: self
                        .live
                        .iter()
                        .flat_map(|live| live.fixture_sources(stations))
                        .enumerate()
                        .filter_map(|(i, (_, _, active))| (!active).then_some(i))
                        .collect(),
                    poses: self.poses,
                    lights,
                    alarms: stations.alarms().to_vec(),
                }));
            }
        }
        EquipmentFrame {
            disabled,
            damage,
            destroyed: self.world.destroyed.into(),
            grid: self.grid.clone(),
            ..Default::default()
        }
    }
}
