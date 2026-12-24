//! Run the existing fixed-equipment and station callbacks on the recorded
//! path. A life change resets the shooter, never the equipment timeline.
use super::{Combat, World, STEP, V};
use crate::{network::recording::StationFrame, script::ctf::Live, station::Stations};
use std::sync::Arc;

pub struct GridFrame {
    pub joints: [u8; 120],
    pub pads: Vec<u8>,
    stages: Vec<u8>,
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
    pub recording: Option<&'a crate::network::recording::Recording>,
    pub side: Option<crate::movement::CtfTeam>,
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
            recording: None,
            side: None,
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
            let changed_stage = self.grid.as_ref().is_none_or(|grid| {
                grid.stages
                    .iter()
                    .copied()
                    .ne(combat.fixtures.iter().map(|f| f.damage_frame()))
            });
            if changed_stage || self.disabled != disabled || changed {
                let mut joints = [0; 120];
                if let Err(e) = stations.sync_power(combat) {
                    eprintln!("Replay equipment power failed {e}");
                }
                if let Some(live) = &mut self.live {
                    if changed || changed_stage {
                        if let Err(e) = live.fixture_callbacks(combat) {
                            eprintln!("Replay equipment damage failed {e}");
                        }
                    }
                    live.update_power(stations);
                    live.stand_poses(&mut self.poses, 0);
                    live.damage_joints(combat, &mut joints);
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
                let mut pads = vec![0; n * 16];
                combat.pad_damage(&mut pads);
                self.grid = Some(Arc::new(GridFrame {
                    joints,
                    pads,
                    stages: combat.fixtures.iter().map(|f| f.damage_frame()).collect(),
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

#[test]
#[ignore = "requires the local installer"]
fn fixture_marks_follow_partial_hits_destruction_and_rewind() {
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let map = inv.terrain("archipelago").unwrap();
    let mut mesh = inv.interiors(&map.instances).unwrap();
    inv.append_shapes(&mut mesh, &map.fixtures).unwrap();
    inv.append_stations(&mut mesh, &map, &settings).unwrap();
    let mut grid = Stations::new(&map, &mesh, settings.station.as_ref());
    let mut live = map.ctf.clone().unwrap();
    let mut c = Combat::new(Default::default(), settings);
    let mut world = World::empty();
    live.install_turrets(&mut c);
    live.install_stations(&mut c, &mut world, &map.stations);
    live.bind_stands(&inv, &mut mesh, 0).unwrap();
    let mut scene = Scene::new(&mut world);
    scene.live = Some(Box::new(live));
    scene.stations = Some(&mut grid);
    let clean = scene.capture(&mut c).grid.unwrap();
    assert!(clean.joints.iter().chain(&clean.pads).all(|&v| v == 0));
    for i in [
        c.fixtures.iter().position(|f| f.turret()).unwrap(),
        c.fixtures.iter().position(|f| f.sensor()).unwrap(),
        c.fixtures
            .iter()
            .position(|f| f.station().is_some())
            .unwrap(),
    ] {
        let pad = c.fixtures[i].station();
        let hit = crate::combat::Hit {
            slot: crate::combat::Weapon::Disc as usize,
            owner: (c.fixtures[i].team == 1).then_some(0),
            amount: 0.05,
            point: c.fixtures[i].center,
            momentum: V::default(),
        };
        for _ in 0..200 {
            c.hit_fixture(i, hit);
            if c.fixtures[i].damage_frame() >= 5 {
                break;
            }
        }
        let stage = c.fixtures[i].damage_frame();
        assert!((5..10).contains(&stage));
        let partial = scene.capture(&mut c).grid.unwrap();
        let visible = |v: &&[f32; 12]| {
            if v[11] * 16. > stage as f32 {
                return false;
            }
            if let Some(pad) = pad {
                v[7] < 0. && ((-v[7] as usize) >> 11) == pad + 1
            } else {
                v[7] >= 2. && v[7].fract() == 0. && partial.joints[v[7] as usize - 2] == stage
            }
        };
        assert!(mesh.generator_marks.iter().filter(visible).count() >= 3);
        for _ in 0..200 {
            c.hit_fixture(i, hit);
            if !c.fixtures[i].intact() {
                break;
            }
        }
        assert!(!c.fixtures[i].intact(), "fixture {i}");

        let destroyed = scene.capture(&mut c).grid.unwrap();
        if let Some(pad) = pad {
            assert_eq!(partial.pads[pad / 2] >> (pad % 2 * 4) & 15, stage);
            assert_ne!(
                destroyed.lights[destroyed.lights.len() / 2 + pad / 32] & (1 << (pad % 32)),
                0
            );
        } else {
            let j = partial.joints.iter().position(|&v| v == stage).unwrap();
            assert_eq!(destroyed.poses[j][7], 2., "fixture {i}, joint {j}");
            assert_ne!(partial.poses[j][7], 2.);
            assert_eq!(clean.joints[j], 0);
        }
    }
}
