//! Station-issued packs. Every thrown ammunition pack has explicit contents,
//! so zero here means the script's exhausted (-1), never uninitialised stock.
use super::{Simulation, DT, UP, V};
use crate::settings::{Pack, SensorKind};

pub(super) struct Drop {
    kind: Pack,
    pos: V,
    velocity: V,
    ammo: [u32; 4],
    sensors: u32,
    age: f32,
    resting: bool,
}

// The throw position follows the bottom centre of the upright mesh. A
// centre ray alone slips through grating and off the edges of station pads.
fn contact(world: &crate::collision::World, pos: V, delta: V) -> Option<(V, V)> {
    let mut hit = world.cast_normal(pos, delta);
    if delta.2 < 0. {
        const R: f32 = 0.14;
        for offset in [V(R, 0., 0.), V(-R, 0., 0.), V(0., R, 0.), V(0., -R, 0.)] {
            let Some((point, normal)) = world.cast_normal(pos + offset, delta) else {
                continue;
            };
            if normal.2 > 0.6 && hit.is_none_or(|(p, _)| point.2 > p.2) {
                hit = Some((point - offset, normal));
            }
        }
    }
    hit
}

fn unload(ammo: &mut [u32; 4], base: [u32; 4]) -> [u32; 4] {
    std::array::from_fn(|i| {
        let extra = ammo[i].saturating_sub(base[i]);
        ammo[i] -= extra;
        extra
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum DeployError {
    Unavailable,
    Limit,
    OutOfReach,
    Obstructed,
}

impl Simulation {
    pub fn sensor_charges(&self) -> u32 {
        if self.worn_pack() == Some(Pack::Inventory) {
            1
        } else {
            self.combat.sensor_charges
        }
    }

    // Once a network has been deployed, losing the last sensor must not
    // silently restore the practice gunners’ built-in motion detection.
    pub fn deployed_network(&self) -> bool {
        self.combat.deployed_network
    }

    pub fn sensor_ping(&self) -> bool {
        let c = &self.combat;
        if !c.range.motion_sensors || c.status.health <= 0. {
            return false;
        }
        let center = self.pos + UP * (c.settings.damage.profiles[c.player_profile].size.2 * 0.5);
        c.sensor_contact(
            &self.world,
            center,
            self.velocity.length(),
            c.cloak == Some(0),
            c.jamming,
        )
        .ping
    }

    pub fn set_sensor_animation(&mut self, packs: &crate::shape::armour::Packs) {
        self.sensor_clips = Some(packs.clips.clone());
    }
    pub fn sensors(&self, kind: SensorKind) -> impl ExactSizeIterator<Item = [f32; 12]> + '_ {
        let clip = self
            .sensor_clips
            .as_ref()
            .map(|clips| &clips[kind as usize]);
        self.combat.sensors[kind as usize].iter().map(move |s| {
            let (p, n) = (s.point, s.normal);
            let [a, b, t, light] = clip.map_or([0.; 4], |c| c.sample(s.age));
            let opacity = s
                .delete_in
                .map_or(1., |ms| ms as f32 / s.hull.delete_ms as f32);
            let flash = ((s.recent - 1.88) / 0.12).clamp(0., 1.);
            [
                p.0,
                p.1,
                p.2,
                opacity,
                n.0,
                n.1,
                n.2,
                flash,
                a,
                b,
                t,
                if s.enabled() { light } else { -1. },
            ]
        })
    }

    pub fn sensor_status(&self, yaw: f32, pitch: f32) -> [f32; 3] {
        let c = &self.combat;
        if c.sensors.iter().all(Vec::is_empty) {
            return [0.; 3];
        }
        let (s, co) = yaw.sin_cos();
        let (z, h) = pitch.sin_cos();
        let aimed = c
            .sweep(
                &self.world,
                self.pos + UP * super::EYE,
                V(s * h, co * h, z) * 180.,
                None,
                None,
            )
            .and_then(|hit| hit.sensor);
        let current = aimed.map(|(k, i)| (k, &c.sensors[k][i])).or_else(|| {
            c.sensors
                .iter()
                .enumerate()
                .flat_map(|(k, group)| group.iter().map(move |sensor| (k, sensor)))
                .filter(|(_, s)| s.recent > 0.)
                .max_by(|(_, a), (_, b)| a.recent.total_cmp(&b.recent))
        });
        current.map_or([0.; 3], |(k, s)| {
            [
                (k + 1) as f32,
                s.fraction(),
                if s.enabled() { 1. } else { 0. },
            ]
        })
    }

    pub fn sensor_contacts(&self) -> usize {
        let c = &self.combat;
        if c.range.motion_sensors || c.sensors.iter().all(Vec::is_empty) {
            return 0;
        }
        (0..crate::targets::LIMIT)
            .filter_map(|i| c.range.shooter(i))
            .filter(|&(_, pos, v)| {
                c.sensor_contact(&self.world, pos, v.length(), false, false)
                    .detected
            })
            .count()
    }

    pub fn field_active(&self) -> bool {
        self.stations.field_index.is_some()
    }
    pub fn field_stations(&self) -> impl ExactSizeIterator<Item = [f32; 12]> + '_ {
        self.stations.placed.iter().enumerate().map(|(i, p)| {
            let V(x, y, z) = p.center;
            let V(s, c, _) = p.forward;
            let active = (self.stations.field_index == Some(i)).then_some(self.stations.elapsed);
            let [a, b, t, l] = self
                .sensor_clips
                .as_ref()
                .map_or([0.; 4], |clips| clips[2].field_sample(p.age_ms, active));
            [x, y, z, 1., s, c, 0., 0., a, b, t, l]
        })
    }

    pub fn deploy_station(&mut self, yaw: f32, pitch: f32) -> Result<(), DeployError> {
        let c = &mut self.combat;
        let Some(f) = c.settings.station.as_ref().and_then(|s| s.field.as_ref()) else {
            return Err(DeployError::Unavailable);
        };
        if c.worn_pack != Some(Pack::Inventory)
            || c.status.health <= 0.
            || self.stations.occupied()
            || !f.allowed[c.player_profile]
        {
            return Err(DeployError::Unavailable);
        }
        if self.stations.placed.len() >= f.limit {
            return Err(DeployError::Limit);
        }
        let (s, co) = yaw.sin_cos();
        let (z, h) = pitch.sin_cos();
        let eye = self.pos + UP * super::EYE;
        let forward = V(s, co, 0.);
        let Some((point, n, 0)) = self
            .world
            .cast_tagged(eye, (forward * h + UP * z) * f.reach)
        else {
            return Err(DeployError::OutOfReach);
        };
        let clearance = f.clearance[usize::from(n.2 < 0.999)];
        let delta = point - self.pos;
        if n.2.clamp(-1., 1.).acos().to_degrees() > f.slope
            || delta.0.hypot(delta.1) < clearance
            || self
                .stations
                .placed
                .iter()
                .any(|p| (p.center - point).length() < f.spacing)
            || c.sensors
                .iter()
                .flatten()
                .any(|p| p.intact() && (p.point - point).length() < clearance)
            || c.sweep(&self.world, eye, (point - eye) * 0.999, None, None)
                .is_some()
            || self.world.cast(point + UP * 0.1, UP * 2.).is_some()
        {
            return Err(DeployError::Obstructed);
        }
        self.stations.placed.push(crate::station::Placed {
            center: point,
            forward,
            age_ms: 0,
        });
        c.worn_pack = None;
        Ok(())
    }

    pub fn deploy_sensor(&mut self, yaw: f32, pitch: f32) -> Result<(), DeployError> {
        let c = &mut self.combat;
        let kind = c
            .worn_pack
            .and_then(Pack::sensor)
            .ok_or(DeployError::Unavailable)? as usize;
        let Some(config) = c.settings.sensor_packs[kind].as_ref() else {
            return Err(DeployError::Unavailable);
        };
        if !config.allowed[c.player_profile]
            || c.sensor_charges == 0
            || c.status.health <= 0.
            || self.stations.occupied()
        {
            return Err(DeployError::Unavailable);
        }
        if c.sensors[kind].iter().filter(|s| s.intact()).count() >= config.limit
            || c.sensors[kind].len() >= 32
        {
            return Err(DeployError::Limit);
        }
        let (s, co) = yaw.sin_cos();
        let (z, h) = pitch.sin_cos();
        let eye = self.pos + UP * super::EYE;
        let aim = V(s * h, co * h, z);
        let Some((point, normal, 0)) = self.world.cast_tagged(eye, aim * config.reach) else {
            return Err(DeployError::OutOfReach);
        };
        if normal.2.clamp(-1., 1.).acos().to_degrees() > config.slope {
            return Err(DeployError::Obstructed);
        }
        let profile = c.settings.damage.profiles[c.player_profile].size;
        let offset = point - self.pos;
        let near_player = offset.0.hypot(offset.1) < profile.0 * 0.5 + config.clearance
            && (-config.clearance..profile.2 + config.clearance).contains(&offset.2);
        if near_player
            || c.sensors
                .iter()
                .flatten()
                .any(|s| s.intact() && (s.point - point).length() < config.clearance)
            || c.sweep(&self.world, eye, (point - eye) * 0.999, None, None)
                .is_some()
        {
            return Err(DeployError::Obstructed);
        }
        c.sensors[kind].push(crate::combat::sensors::Sensor::new(
            point,
            normal,
            config.hull,
        ));
        c.deployed_network = true;
        c.sensor_charges -= 1;
        if c.sensor_charges == 0 {
            c.worn_pack = None;
        }
        Ok(())
    }

    pub fn wearing_ammo_pack(&self) -> bool {
        self.worn_pack() == Some(Pack::Ammo)
    }

    pub fn worn_pack(&self) -> Option<Pack> {
        self.combat.worn_pack
    }

    pub fn picked_up_pack(&self) -> bool {
        self.picked_up_pack
    }

    pub fn throw_pack(&mut self, yaw: f32, pitch: f32) -> bool {
        let c = &mut self.combat;
        let Some(t) = c.settings.toss.as_ref() else {
            return false;
        };
        let Some(kind) = c.worn_pack else {
            return false;
        };
        let physics = t.physics[kind as usize];
        if c.status.health <= 0. || self.stations.occupied() || self.dropped.len() >= 16 {
            return false;
        }
        let kit = if c.field_order {
            &c.settings.field_orders[c.player_profile][c.active_loadout]
        } else {
            &c.settings.loadouts[c.active_loadout]
        };
        let (sin, cos) = yaw.sin_cos();
        let (up, flat) = pitch.sin_cos();
        let aim = V(sin * flat, cos * flat, up);
        let height = c.settings.damage.profiles[c.player_profile].size.2;
        self.dropped.push(Drop {
            kind,
            pos: self.pos + UP * (height * 0.5),
            velocity: (aim * t.speed + UP * (t.lift * (1. - up.abs())) + self.velocity)
                * (1. / physics.mass),
            sensors: std::mem::take(&mut c.sensor_charges),
            ammo: match kind {
                Pack::Ammo => unload(&mut c.ammo, kit.base_ammo),
                Pack::Energy
                | Pack::Repair
                | Pack::Shield
                | Pack::Cloak
                | Pack::Jammer
                | Pack::Motion
                | Pack::Inventory
                | Pack::Pulse => [0; 4],
            },
            age: 0.,
            resting: false,
        });
        c.worn_pack = None;
        c.shield_active = false;
        c.cloak = None;
        c.jamming = false;
        c.status.ammo = c.ammo[c.status.weapon as usize];
        self.stow_repair();
        true
    }

    pub fn dropped_packs(&self) -> impl Iterator<Item = (Pack, [f32; 4])> + '_ {
        self.dropped.iter().map(|p| {
            let t = self.combat.settings.toss.as_ref().unwrap();
            (
                p.kind,
                [
                    p.pos.0,
                    p.pos.1,
                    p.pos.2,
                    ((t.life - p.age) / t.fade).clamp(0., 1.),
                ],
            )
        })
    }

    pub(super) fn step_packs(&mut self) {
        if self.dropped.is_empty() {
            return;
        }
        let c = &mut self.combat;
        let t = c.settings.toss.as_ref().unwrap();
        let kit = if c.field_order {
            &c.settings.field_orders[c.player_profile][c.active_loadout]
        } else {
            &c.settings.loadouts[c.active_loadout]
        };
        let size = c.settings.damage.profiles[c.player_profile].size;
        let center = self.pos + UP * (size.2 * 0.5);
        let occupied = !c.active_repair && !kit.pack_file.is_empty() && kit.pack.is_none();
        self.dropped.retain_mut(|p| {
            let physics = t.physics[p.kind as usize];
            p.age += DT;
            if p.age >= t.life || p.pos.2 < -100. {
                return false;
            }
            if !p.resting {
                p.velocity.2 -= c.settings.tuning.gravity * DT;
                let delta = p.velocity * DT;
                if let Some((point, n)) = contact(&self.world, p.pos, delta) {
                    p.pos = point + n * 0.01;
                    let normal = p.velocity.dot(n);
                    let slide = p.velocity.planar(n);
                    let speed = slide.length();
                    let friction = (physics.friction * normal.abs() / speed.max(0.001)).min(1.);
                    p.velocity = slide * (1. - friction) - n * (normal * physics.bounce);
                    p.resting = n.2 > 0.6 && p.velocity.length() < 0.4;
                } else {
                    p.pos = p.pos + delta
                }
            }
            // Approximate the native collision timeout, then check the player's
            // box and line of sight so packs cannot be grabbed through walls.
            let d = p.pos - center;
            if p.age < 0.5
                || (p.kind == Pack::Inventory
                    && !c
                        .settings
                        .station
                        .as_ref()
                        .and_then(|s| s.field.as_ref())
                        .is_some_and(|f| f.allowed[c.player_profile]))
                || p.kind.sensor().is_some_and(|kind| {
                    !c.settings.sensor_packs[kind as usize]
                        .as_ref()
                        .is_some_and(|cfg| cfg.allowed[c.player_profile])
                })
                || (p.kind == Pack::Jammer && !kit.allows_jammer)
                || (p.kind == Pack::Cloak && !kit.allows_cloak)
                || (p.kind == Pack::Repair && !kit.allows_repair)
                || occupied
                || c.worn_pack.is_some()
                || self.stations.occupied()
                || d.0.hypot(d.1) > size.0 * 0.5 + physics.radius
                || d.2.abs() > size.2 * 0.5 + physics.radius
                || self.world.cast(center, d).is_some()
            {
                return true;
            }
            if p.kind == Pack::Ammo {
                for (i, n) in c.ammo.iter_mut().enumerate() {
                    *n = (*n + p.ammo[i]).min(kit.packed_limit[i]);
                }
                c.status.ammo = c.ammo[c.status.weapon as usize];
            }
            c.sensor_charges = p.sensors;
            c.worn_pack = Some(p.kind);
            self.picked_up_pack = true;
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        collision::World,
        combat::Weapon,
        settings::{
            pack::{Physics, Toss},
            Loadout,
        },
    };
    fn equipped() -> Simulation {
        let mut settings = crate::settings::baseline();
        settings.toss = Some(Toss {
            sound: String::new(),
            pickup_sound: String::new(),
            speed: 20.,
            lift: 8.,
            physics: [Physics {
                mass: 1.,
                bounce: 0.2,
                friction: 0.6,
                radius: 0.5,
            }; Pack::Inventory as usize + 1],
            life: 3.,
            fade: 1.,
        });
        settings.loadouts = std::sync::Arc::new(vec![Loadout {
            name: String::new(),
            class: String::new(),
            omitted: String::new(),
            pack_name: String::new(),
            pack_file: String::new(),
            armour: settings.tuning.armour,
            profile: 0,
            first: Weapon::Disc,
            pack: Some(Pack::Ammo),
            energy_rate: 0.406,
            allows_repair: true,
            allows_cloak: false,
            allows_jammer: true,
            packed_limit: [30, 250, 25, 0],
            base_ammo: [15, 100, 10, 0],
            ammo: [30, 250, 25, 0],
        }]);
        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        let mut sim = Simulation::from_world(world, settings);
        sim.combat.resupply();
        sim
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn field_station_deployment_and_armour_preserving_service() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let field = settings.station.as_ref().unwrap().field.as_ref().unwrap();
        assert_eq!((field.limit, field.spacing, field.slope), (5, 20., 30.));
        assert_eq!(field.allowed, [false, true, true]);
        let deployer = settings
            .loadouts()
            .iter()
            .position(|k| k.pack == Some(Pack::Inventory) && k.profile == 1)
            .unwrap();
        let heavy = settings
            .loadouts()
            .iter()
            .position(|k| k.profile == 2 && k.ammo[3] > 0 && k.pack != Some(Pack::Inventory))
            .unwrap();
        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        let mut sim = Simulation::from_world(world, settings);
        assert!(sim.queue_loadout(deployer));
        sim.combat.resupply();
        assert_eq!(sim.deploy_station(0., 0.), Err(DeployError::OutOfReach));
        assert_eq!(sim.deploy_station(0., -1.56), Err(DeployError::Obstructed));
        assert_eq!(sim.worn_pack(), Some(Pack::Inventory));
        let yaw = std::f32::consts::FRAC_PI_2;
        sim.deploy_station(yaw, -0.55).unwrap();
        assert_eq!(sim.worn_pack(), None);
        sim.combat.resupply();
        assert_eq!(sim.deploy_station(0., -0.55), Err(DeployError::Obstructed));
        assert_eq!(sim.worn_pack(), Some(Pack::Inventory));
        sim.combat.supply(true);
        assert_eq!(sim.worn_pack(), Some(Pack::Inventory));
        assert!(sim.throw_pack(-yaw, 0.));
        let center = sim.stations.placed[0].center;
        sim.pos = center - V(1., 0., 0.);
        sim.set_station_outage(255);
        sim.combat.ammo = [0; 4];
        sim.combat.status.health = 0.9;
        let tick = |s: &mut Simulation, n| {
            for _ in 0..n {
                s.step(Default::default());
            }
        };
        tick(&mut sim, 170);
        assert!(!sim.stations.occupied());
        tick(&mut sim, 16);
        assert!(sim.field_active());
        assert_eq!(sim.combat.ammo, sim.combat.settings.loadouts[deployer].ammo);
        assert_eq!(sim.worn_pack(), None);
        assert!(sim.combat.status.health > 0.9);
        assert!((sim.pos.0 - center.0 + 1.).abs() < 0.01);
        tick(&mut sim, 210);
        assert_eq!(sim.station_status().0, 4);
        assert!(sim.queue_loadout(heavy));
        tick(&mut sim, 10);
        assert_eq!(sim.combat.active_loadout, deployer);
        sim.pos = V::default();
        tick(&mut sim, 2);
        assert!(!sim.field_active());
        sim.pos = center - V(1., 0., 0.);
        tick(&mut sim, 10);
        assert_eq!(sim.combat.active_loadout, heavy);
        assert_eq!(sim.combat.player_profile, 1);
        assert!(!sim.combat.carries(crate::combat::Weapon::Mortar));
        sim.combat.resupply();
        assert_eq!(sim.combat.player_profile, 2);
        assert!(sim.combat.carries(crate::combat::Weapon::Mortar));
        sim.clear_targets();
        assert_eq!(sim.field_stations().len(), 0);
        assert!(!sim.stations.occupied());
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn disabled_sensor_recovers_with_repair_and_destroyed_sensor_expires() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (kind, pack, delay) in [
            (SensorKind::Motion, Pack::Motion, 500),
            (SensorKind::Pulse, Pack::Pulse, 300),
        ] {
            let mut world = World::empty();
            world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
            let mut sim = Simulation::from_world(world, settings.clone());
            let k = kind as usize;
            let index = settings
                .loadouts()
                .iter()
                .position(|kit| kit.pack == Some(pack))
                .unwrap();
            assert!(sim.queue_loadout(index));
            sim.combat.resupply();
            sim.deploy_sensor(0., -0.5).unwrap();
            let s = &mut sim.combat.sensors[k][0];
            assert_eq!(s.hull.delete_ms, delay);
            assert_eq!(s.hull.scale, [1.15, 1., 1.2, 2., 1.]);
            let aim = s.point + UP * (s.hull.center.2 - super::super::EYE);
            let aim = aim * (1. / aim.length());
            let contact = |sim: &Simulation| {
                sim.combat
                    .sensor_contact(&sim.world, UP, 3., false, false)
                    .detected
            };
            assert!(contact(&sim));
            let disc = sim.combat.settings.tuning.disc.damage;
            sim.combat.sensors[k][0].hit(Weapon::Disc as usize, disc);
            assert!(!contact(&sim));
            assert!(sim.queue_loadout(0));
            sim.combat.resupply();
            sim.equip_repair();
            let mut beam = false;
            for _ in 0..900 {
                sim.repair_step(true, aim);
                beam |= sim.repair_frame().unwrap().target == 9 + k as i32;
                if contact(&sim) {
                    break;
                }
            }
            assert!(beam && contact(&sim));
            let s = &mut sim.combat.sensors[k][0];
            assert!(s.damage > 0.);
            s.hit(Weapon::Disc as usize, disc);
            assert!(!s.intact());
            assert!(s.repair(1.).is_none());
            for i in 1..=delay.div_ceil(8) {
                sim.combat
                    .tick(0.008, &sim.world, UP, &mut V::default(), UP);
                assert_eq!(sim.combat.sensors[k].len(), 1);
                assert_eq!(
                    sim.combat.sensors[k][0].delete_in,
                    Some(delay - (i - 1) * 8)
                );
                assert!(!contact(&sim));
            }
            sim.combat
                .tick(0.008, &sim.world, UP, &mut V::default(), UP);
            assert!(sim.combat.sensors[k].is_empty());
            assert_eq!(
                sim.combat
                    .status
                    .effects
                    .iter()
                    .filter(|e| e[7] == 7.)
                    .count(),
                1
            );
        }
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn early_warning_and_motion_packs_share_contacts_but_not_placement_rules() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let pulse = settings
            .loadouts()
            .iter()
            .position(|kit| kit.name == "EARLY WARNING")
            .unwrap();
        assert_eq!(settings.loadouts()[pulse].pack, Some(Pack::Pulse));
        let motion = settings
            .loadouts()
            .iter()
            .position(|kit| kit.pack == Some(Pack::Motion))
            .unwrap();
        let cfg = settings.sensor_packs[SensorKind::Pulse as usize]
            .as_ref()
            .unwrap();
        assert_eq!((cfg.charges, cfg.limit, cfg.slope), (2, 15, 40.));
        assert!(cfg.detector.detects(150., 0., false, false));
        assert!(!cfg.detector.detects(150.01, 0., false, false));
        assert!(!cfg.detector.detects(20., 3., true, false));
        assert!(!cfg.detector.detects(20., 3., false, true));

        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        world.insert(V(-5., -3., 0.), V(5., -3., 0.), V(0., -3., 6.));
        let mut sim = Simulation::from_world(world, settings);
        assert!(sim.queue_loadout(pulse));
        sim.combat.resupply();
        let back = std::f32::consts::PI;
        assert_eq!(sim.deploy_sensor(back, 0.), Err(DeployError::Obstructed));
        assert_eq!(sim.sensor_charges(), 2);
        sim.deploy_sensor(0., -0.7).unwrap();
        sim.deploy_sensor(1., -0.7).unwrap();
        assert_eq!(sim.worn_pack(), None);
        assert!(sim.place_target(0., -0.15, 0));
        assert_eq!(sim.sensor_contacts(), 1);
        assert!(sim.queue_loadout(motion));
        sim.combat.resupply();
        assert_eq!(sim.deploy_sensor(0., -0.7), Err(DeployError::Obstructed));
        sim.deploy_sensor(back, 0.).unwrap();
        sim.cycle_target_motion();
        sim.advance(0.1, Default::default());
        assert_eq!(sim.sensor_contacts(), 1);
        assert!(!sim.sensor_ping());
        sim.toggle_motion_sensors();
        assert!(sim.sensor_ping());
        assert_eq!(sim.sensor_contacts(), 0);
        let contact = |speed, cloaked, jammed| {
            sim.combat
                .sensor_contact(&sim.world, UP, speed, cloaked, jammed)
        };
        let both = contact(3., false, false);
        assert!(both.detected && both.ping);
        let motion_only = contact(3., true, false);
        assert!(motion_only.detected && !motion_only.ping);
        assert!(!contact(0., true, false).detected);
        assert!(!contact(3., false, true).detected);
        sim.clear_targets();
        assert!(!sim.sensor_ping());
        assert_eq!(sim.sensors(SensorKind::Pulse).len(), 0);
    }

    #[test]
    fn motion_pack_preserves_charges_and_checks_surface_and_limit() {
        let mut sim = equipped();
        sim.combat.settings.sensor_packs[SensorKind::Motion as usize] =
            Some(crate::settings::pack::SensorPack {
                power_delay_ms: 0,
                detector: crate::settings::pack::Sensor::fixture(),
                hull: crate::settings::sensor::Hull {
                    disabled: 0.4,
                    destroyed: 0.6,
                    ..Default::default()
                },
                shape: String::new(),
                sound: String::new(),
                charges: 2,
                limit: 2,
                reach: 5.,
                clearance: 0.5,
                slope: 360.,
                allowed: [true; 3],
            });
        std::sync::Arc::make_mut(&mut sim.combat.settings.loadouts)[0].pack = Some(Pack::Motion);
        sim.combat.resupply();
        assert_eq!(sim.deploy_sensor(0., 0.), Err(DeployError::OutOfReach));
        assert_eq!(sim.deploy_sensor(0., -1.56), Err(DeployError::Obstructed));
        assert_eq!(sim.sensor_charges(), 2);
        sim.deploy_sensor(0., -0.7).unwrap();
        assert_eq!(sim.deploy_sensor(0., -0.7), Err(DeployError::Obstructed));
        assert!(sim.throw_pack(0., -1.56));
        assert_eq!(sim.sensor_charges(), 0);
        for _ in 0..100 {
            sim.step_packs();
        }
        assert_eq!(sim.worn_pack(), Some(Pack::Motion));
        assert_eq!(sim.sensor_charges(), 1);
        sim.world
            .insert(V(-5., 3., 0.), V(5., 3., 0.), V(0., 3., 6.));
        sim.deploy_sensor(0., 0.).unwrap();
        assert_eq!(sim.worn_pack(), None);
        let wall = sim.sensors(SensorKind::Motion).nth(1).unwrap();
        assert!((wall[1] - 3.).abs() < 0.001 && wall[5] < -0.99);
        sim.combat.resupply();
        assert_eq!(sim.deploy_sensor(1., -0.7), Err(DeployError::Limit));
        assert_eq!(sim.sensor_charges(), 2);
        sim.clear_targets();
        assert_eq!(sim.sensors(SensorKind::Motion).len(), 0);
    }

    #[test]
    fn restricted_armour_leaves_a_cloak_pack_in_the_world() {
        let mut sim = equipped();
        sim.combat.worn_pack = Some(Pack::Cloak);
        sim.combat.cloak = Some(200);
        assert!(sim.throw_pack(0., -1.55));
        assert_eq!(sim.cloak_status(), (false, false));
        for _ in 0..90 {
            sim.step_packs();
        }
        assert_eq!(sim.dropped.len(), 1);
        assert_eq!(sim.worn_pack(), None);
        std::sync::Arc::make_mut(&mut sim.combat.settings.loadouts)[0].allows_cloak = true;
        sim.step_packs();
        assert_eq!(sim.worn_pack(), Some(Pack::Cloak));
        assert_eq!(sim.cloak_status(), (false, false));
    }

    #[test]
    fn pack_footprint_catches_a_ledge_but_clears_open_space() {
        let mut world = World::empty();
        world.insert(V(-2., 0., 0.), V(2., 0., 0.), V(0., 2., 0.));
        let start = V(0., -0.05, 1.);
        let fall = V(0., 0., -2.);
        assert!(world.cast(start, fall).is_none());
        let (point, normal) = contact(&world, start, fall).unwrap();
        assert!((point - V(0., start.1, 0.)).length() < 0.0001);
        assert_eq!(normal, UP);
        assert!(contact(&world, V(0., -0.5, 1.), fall).is_none());
    }

    #[test]
    fn pickup_requires_a_free_slot_and_does_not_change_the_station_order() {
        let mut sim = equipped();
        let kits = std::sync::Arc::make_mut(&mut sim.combat.settings.loadouts);
        let mut energy = kits[0].clone();
        energy.pack = Some(Pack::Energy);
        energy.ammo = energy.base_ammo;
        kits.push(energy);
        let down = -std::f32::consts::FRAC_PI_2;
        assert!(sim.throw_pack(0., down));
        assert!(sim.queue_loadout(1));
        sim.combat.resupply();
        for _ in 0..80 {
            sim.step_packs();
        }
        assert_eq!(sim.worn_pack(), Some(Pack::Energy));
        assert_eq!(sim.dropped.len(), 1);
        assert!(sim.throw_pack(0., down));
        sim.step_packs();
        assert_eq!(sim.worn_pack(), Some(Pack::Ammo));
        assert_eq!(sim.combat.ammo, [30, 250, 25, 0]);
        assert_eq!(sim.loadout_indices(), (1, 1));
        for _ in 0..80 {
            sim.step_packs();
        }
        assert!(sim.throw_pack(0., 0.));
        sim.step_packs();
        assert_eq!(sim.worn_pack(), Some(Pack::Energy));
        assert_eq!(sim.combat.ammo, [15, 100, 10, 0]);
        assert!(sim.throw_pack(0., 0.));
        sim.combat.resupply();
        assert_eq!(sim.worn_pack(), Some(Pack::Energy));
        assert_eq!(sim.combat.ammo, [15, 100, 10, 0]);
    }

    #[test]
    fn pickup_only_returns_surplus_and_never_refills_exhausted_types() {
        let mut sim = equipped();
        sim.combat.ammo = [14, 117, 0, 0];
        assert!(sim.throw_pack(0., -std::f32::consts::FRAC_PI_2));
        assert_eq!(sim.combat.ammo, [14, 100, 0, 0]);
        sim.combat.ammo[1] -= 3;
        for _ in 0..80 {
            sim.step_packs();
        }
        assert!(sim.wearing_ammo_pack());
        assert_eq!(sim.combat.ammo, [14, 114, 0, 0]);
        sim.combat.ammo = [0; 4];
        assert!(sim.throw_pack(0., -std::f32::consts::FRAC_PI_2));
        for _ in 0..80 {
            sim.step_packs();
        }
        assert!(sim.wearing_ammo_pack());
        assert_eq!(sim.combat.ammo, [0; 4]);
    }

    #[test]
    fn throw_inherits_motion_lands_fades_and_expires() {
        let mut sim = equipped();
        sim.velocity = V(1., 2., 3.);
        assert!(sim.throw_pack(0., 0.));
        assert_eq!(sim.dropped[0].velocity, V(1., 22., 11.));
        for _ in 0..310 {
            sim.step_packs();
        }
        let (_, [_, y, z, alpha]) = sim.dropped_packs().next().unwrap();
        assert!(y > 20. && z.abs() < 0.05 && (0.50..0.55).contains(&alpha));
        for _ in 0..70 {
            sim.step_packs();
        }
        assert!(sim.dropped.is_empty());
        assert!(!sim.wearing_ammo_pack());
        sim.combat.resupply();
        assert!(sim.wearing_ammo_pack());
        assert_eq!(sim.combat.ammo, [30, 250, 25, 0]);
    }
}
