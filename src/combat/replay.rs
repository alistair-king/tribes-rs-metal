//! Reconstruct local effects from recorded mounts and trigger input.
//! Keep this isolated from the recorded camera and actors.
mod scene;
use super::{Combat, Effect, Weapon, World, FIRE, V};
use crate::{
    network::{recording::Mount, MOVE_MS},
    shape::launcher::{Pose, Tracks},
};
pub use scene::EquipmentFrame;
pub(crate) use scene::Scene;

#[repr(C)]
pub struct WeaponFrame {
    pub pose: Pose,
    pub effects: [Effect; 40],
    pub cooldown: f32,
    pub flash: f32,
    pub sound: u32,
    pub switch_sound: u32,
    pub switch_event: u32,
    pub next_shot: u32,
    pub slot: u32,
    pub tracers: [[f32; 8]; 33],
    pub mortar: [f32; 2],
    pub repair: [f32; 3],
    pub gain: [f32; 18],
    pub pan: [f32; 18],
}

struct Key {
    smoke: Box<[crate::trail::Puff]>,
    reticle: Option<(u32, Option<bool>)>,
    equipment: EquipmentFrame,
    station: Option<Box<crate::network::recording::StationFrame>>,
    switch_sound: u32,
    audio: Vec<(usize, f32, f32)>,
    mortar: [f32; 2],
    weapon: Weapon,
    repair: Option<[f32; 3]>,
    beams: Vec<(u32, V)>,
    tracers: Vec<(usize, Effect)>,
    pose: Pose,
    effects: Vec<(usize, Effect)>,
    cooldown: f32,
    shot: Option<usize>,
    sound: u32,
    next_shot: u32,
}

#[derive(Default)]
pub(crate) struct Track(Vec<Key>);

const STEP: f32 = MOVE_MS as f32 / 1000.;

type Equipment<'a> = (
    &'a [(usize, Mount)],
    &'a [(usize, Option<usize>, Option<crate::settings::Pack>)],
);
impl Track {
    pub(crate) fn build(
        camera: &[[f32; 7]],
        held: &[bool],
        equipment: Equipment,
        source: &Combat,
        mut scene: Scene,
        animation: &Tracks,
        height: f32,
    ) -> Self {
        let mut changes = equipment.0.iter().copied().peekable();
        let mut packs = equipment.1.iter().copied().peekable();
        let mut known_pack = None;
        let mut keys = Vec::with_capacity(camera.len());
        let mut preview = Combat::new(source.water, source.settings.clone());
        preview.range.side = scene.side.unwrap_or(source.range.side);
        preview.clear_targets();
        preview.fixtures = source.fixtures.clone();
        let original = scene.world.destroyed;
        scene.world.destroyed = 0;
        scene.capture(&mut preview);
        let mut shot = None;
        let mut sound = 0;
        let mut previous = None;
        let mut remote =
            std::collections::BTreeMap::<u32, (usize, crate::movement::repair::Session)>::new();
        let mut repair = None;
        let mut motion = [0f32; 2];
        for (tick, &[x, y, z, yaw, pitch, _, body]) in camera.iter().enumerate() {
            let mut switch_sound = 0;
            let eye = V(x, y, z + height * body);
            let delta = eye - previous.unwrap_or(eye);
            if body == 0. || delta.length() > 20. {
                if previous.is_some() {
                    let mut fresh = Combat::new(source.water, source.settings.clone());
                    fresh.range.side = preview.range.side;
                    fresh.generators = preview.generators;
                    fresh.fixtures = std::mem::take(&mut preview.fixtures);
                    fresh.time_ms = preview.time_ms;
                    preview = fresh;
                    preview.clear_targets();
                    shot = None;
                    sound = 0;
                }
                previous = None;
                repair = None;
            }
            while let Some(&(_, _, pack)) = packs.peek().filter(|(at, _, _)| *at <= tick) {
                known_pack = pack;
                if pack != Some(crate::settings::Pack::Repair) {
                    repair = None;
                }
                let energy = pack == Some(crate::settings::Pack::Energy);
                if preview.recharge.mounted() != energy {
                    preview.change_recharge(energy);
                }
                packs.next();
            }
            while let Some(&(_, weapon)) = changes.peek().filter(|(at, _)| *at <= tick) {
                changes.next();
                if body == 0. {
                    continue;
                }
                let Mount::Gun(weapon) = weapon else {
                    preview.release_trigger();
                    repair = Some(crate::movement::repair::Session::default());
                    motion = [0.; 2];
                    shot = None;
                    sound = 0;
                    continue;
                };
                if repair.take().is_some() || preview.status.weapon != weapon {
                    // Infer energy only for rifle users with no recorded pack.
                    if known_pack.is_none()
                        && weapon == Weapon::Rifle
                        && !preview.recharge.mounted()
                    {
                        preview.change_recharge(true);
                    }
                    preview.mount_weapon(weapon);
                    // Read Activate before advancing to Ready. The recorded
                    // mount already permits firing on this very tick.
                    let graph = &preview.settings.graphs[weapon as usize];
                    let mut activation = preview.image;
                    if graph.sound(activation) == 0 {
                        graph.advance(&mut activation, 0., true, false, false);
                    }
                    switch_sound = graph.sound(activation);
                    // A mount packet reports the equipped image. The preceding
                    // activation interval is not recoverable from this update.
                    preview.image = preview.settings.graphs[weapon as usize].start(true);
                    shot = None;
                }
            }
            if let Some(stations) = &mut scene.stations {
                stations.charge_fixtures(&mut preview, STEP);
            }
            let mut velocity = if previous.is_some() {
                delta * (1. / STEP)
            } else {
                V::default()
            };
            let station = scene.visit(&mut preview, V(x, y, z), velocity, body != 0.);
            let mut distance = 0.;
            if body != 0. {
                let aim = V(
                    yaw.sin() * pitch.cos(),
                    yaw.cos() * pitch.cos(),
                    pitch.sin(),
                );
                previous = Some(eye);
                // Inventory and damage aren't known. Don't let an invented empty
                // magazine or self-hit suppress later recorded inputs.
                preview.status.health = preview.settings.tuning.armour.health;
                let index = preview.status.weapon as usize;
                preview.ammo[index] = preview.settings.tuning.guns[index].ammo;
                preview.energy = preview.settings.tuning.armour.capacity;
                let fire = held.get(tick).copied().unwrap_or(false)
                    && !station.as_ref().is_some_and(|s| s.unarmed);
                preview.input(fire && repair.is_none());
                let armed = preview.unarmed;
                preview.unarmed |= repair.is_some();
                preview.tick(STEP, scene.world, eye, &mut velocity, aim);
                preview.unarmed = armed;
                if let Some(tool) = &mut repair {
                    let hit = tool.replay(&mut preview, scene.world, eye, aim, fire);
                    distance = hit.map_or(0., |p| (p - eye).length());
                    if fire {
                        motion[1] += STEP;
                    }
                    motion[0] =
                        (motion[0] + if distance > 0. { STEP } else { -STEP }).clamp(0., 1.);
                } else if preview.status.events & FIRE != 0 {
                    shot = Some(tick);
                    sound = if preview.beam.sound != 0 {
                        preview.beam.sound
                    } else {
                        preview.state_sound()
                    };
                }
            } else {
                preview.input(false);
                preview
                    .generators
                    .tick(preview.settings.generator.as_ref(), STEP);
            }
            let mut beams = Vec::new();
            if let Some(rec) = scene.recording {
                let side = preview.range.side;
                for ray in rec.players.repairers(tick) {
                    let (last, tool) = remote.entry(ray.id).or_default();
                    if *last == tick + 1 {
                        continue;
                    }
                    if tick.saturating_sub(*last) > crate::network::recording::PLAYER_GAP {
                        *tool = Default::default();
                    }
                    *last = tick + 1;
                    if ray.enemy {
                        use crate::movement::CtfTeam;
                        preview.range.side = match side {
                            CtfTeam::One => CtfTeam::Two,
                            CtfTeam::Two => CtfTeam::One,
                        };
                    }
                    if let Some(p) =
                        tool.replay(&mut preview, scene.world, ray.eye, ray.aim, ray.fire)
                    {
                        beams.push((ray.id, p));
                    }
                    preview.range.side = side;
                }
            }
            let mut equipment = scene.capture(&mut preview);
            let status = &preview.status;
            let pose = if repair.is_some() {
                crate::shape::launcher::REST
            } else {
                preview.launcher_poses(animation, false)[0]
            };
            let audio = preview.spatial_audio(eye, yaw);
            equipment.blast = [audio.generator_gain, audio.generator_pan];
            // Mount callbacks select the bitmap and frame. Zoom hides the
            // first-person model but keeps the aiming controls.
            let hud = &preview.weapon_hud;
            let reticle = hud
                .reticle
                .filter(|_| {
                    repair.is_none() && body != 0. && !station.as_ref().is_some_and(|s| s.unarmed)
                })
                .map(|id| (id, hud.frame));
            keys.push(Key {
                smoke: preview.mortar_smoke.take_emissions(),
                reticle,
                equipment,
                station,
                switch_sound,
                audio: audio
                    .gain
                    .into_iter()
                    .zip(audio.pan)
                    .enumerate()
                    .filter_map(|(i, (gain, pan))| {
                        (gain > 0. || pan != 0.).then_some((i, gain, pan))
                    })
                    .collect(),
                beams,
                weapon: status.weapon,
                repair: repair.as_ref().map(|_| [motion[0], motion[1], distance]),
                mortar: preview.mortar_phases(),
                tracers: preview
                    .tracers
                    .iter()
                    .map(|t| t.0)
                    .chain([preview.beam.segment])
                    .enumerate()
                    .filter(|(_, v)| v[3] > 0.)
                    .collect(),
                pose,
                cooldown: status.cooldown,
                shot,
                sound,
                next_shot: 0,
                effects: status
                    .effects
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, fx)| fx[3] != 0.)
                    .collect(),
            });
        }
        scene.world.destroyed = original;
        let mut next = 0;
        for (i, key) in keys.iter_mut().enumerate().rev() {
            key.next_shot = next;
            if key.shot == Some(i) {
                next = i as u32;
            }
        }
        Self(keys)
    }

    pub(crate) fn smoke<'a>(&self, time: f32, combat: &'a mut Combat) -> &'a [[f32; 12]] {
        let Some(t) = combat.settings.mortar_trail.as_ref() else {
            return &[];
        };
        let end = (time as usize).saturating_add(1).min(self.0.len());
        let start = end.saturating_sub(((t.life + t.variance) / STEP).ceil() as usize + 1);
        combat.mortar_smoke.replay(
            t,
            self.0[start..end]
                .iter()
                .enumerate()
                .map(|(i, k)| ((time - (start + i) as f32) * STEP, k.smoke.as_ref())),
        )
    }
    pub(crate) fn equipment(&self, tick: usize) -> Option<&EquipmentFrame> {
        self.0.get(tick).map(|k| &k.equipment)
    }
    pub(crate) fn repair_endpoint(&self, tick: usize, id: u32) -> Option<V> {
        self.0
            .get(tick)?
            .beams
            .iter()
            .find(|p| p.0 == id)
            .map(|p| p.1)
    }
    pub(crate) fn station(&self, tick: usize) -> Option<&crate::network::recording::StationFrame> {
        self.0.get(tick)?.station.as_deref()
    }

    pub(crate) fn reticle(&self, tick: usize) -> Option<(u32, Option<bool>)> {
        self.0.get(tick)?.reticle
    }

    pub(crate) fn sample(&self, time: f32) -> Option<WeaponFrame> {
        let i = time as usize;
        let key = self.0.get(i)?;
        let frac = time.fract();
        let mut effects = [[0.; 8]; 40];
        for &(slot, mut fx) in &key.effects {
            // Interpolate continuing flights only. Impacts have negative life.
            if slot < 32 {
                if let Some((_, next)) = self
                    .0
                    .get(i + 1)
                    .and_then(|k| k.effects.iter().find(|(s, _)| *s == slot))
                {
                    if next[3] <= fx[3] {
                        for axis in 0..3 {
                            fx[axis] += (next[axis] - fx[axis]) * frac;
                        }
                    }
                }
            }
            effects[slot] = fx;
        }
        let flash = key
            .shot
            .map_or(0., |s| key.weapon.muzzle_flash((time - s as f32) * STEP));
        let mut tracers = [[0.; 8]; 33];
        for &(slot, segment) in &key.tracers {
            tracers[slot] = segment;
        }
        let mut gain = [0.; 18];
        let mut pan = [0.; 18];
        for &(slot, volume, direction) in &key.audio {
            gain[slot] = volume;
            pan[slot] = direction;
        }
        let (switch_event, switch_sound) = (i.saturating_sub(2)..=i)
            .rev()
            .find_map(|j| {
                let sound = self.0[j].switch_sound;
                (sound != 0).then_some((j as u32 + 1, sound))
            })
            .unwrap_or_default();
        Some(WeaponFrame {
            switch_event,
            switch_sound,
            gain,
            pan,
            tracers,
            slot: if key.repair.is_some() {
                4
            } else {
                key.weapon.model_slot() as u32
            },
            repair: key.repair.unwrap_or_default(),
            mortar: key.mortar,
            pose: key.pose,
            effects,
            cooldown: (key.cooldown - frac * STEP).max(0.),
            flash,
            next_shot: key.next_shot,
            sound: if key.shot.is_some_and(|s| i.saturating_sub(s) < 3) {
                key.sound
            } else {
                0
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolate_flight_without_blending_through_an_impact() {
        let key = |x, life| Key {
            smoke: Box::default(),
            reticle: None,
            station: None,
            equipment: Default::default(),
            switch_sound: 0,
            audio: vec![(7, 0.4, -0.75)],
            weapon: Weapon::Disc,
            repair: None,
            beams: Vec::new(),
            mortar: [0.; 2],
            tracers: Vec::new(),
            pose: crate::shape::launcher::REST,
            effects: vec![
                (0, [x, 0., 0., life, 0., 0., 0., 0.]),
                (32, [x, 0., 0., -1., 0., 0., 0., 0.]),
            ],
            cooldown: 1.,
            shot: Some(0),
            sound: 4,
            next_shot: 0,
        };
        let track = Track(vec![key(2., 4.), key(4., 3.), key(100., 5.)]);
        let frame = track.sample(0.5).unwrap();
        assert_eq!(frame.effects[0][0], 3.);
        assert_eq!(frame.effects[32][0], 2.);
        assert_eq!(frame.sound, 4);
        assert_eq!((frame.gain[7], frame.pan[7]), (0.4, -0.75));
        assert_eq!(track.sample(1.5).unwrap().effects[0][0], 4.);
        assert!(track.sample(3.).is_none());
    }

    #[test]
    #[ignore = "requires the local installer"]
    fn recorded_hold_runs_the_installed_disc_image_and_replays_on_seek() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let animation = inv.arsenal().unwrap().animation;
        let source = Combat::new(Default::default(), settings);
        let mut frames = [[0., 0., 100., 0., 0., 110., 1.]; 100];
        frames[90][6] = 0.;
        let mut held = [true; 100];
        held[..4].fill(false);
        let track = Track::build(
            &frames,
            &held,
            (&[], &[]),
            &source,
            Scene::new(&mut World::empty()),
            &animation,
            1.,
        );
        assert_eq!(track.sample(0.).unwrap().next_shot, 4);
        let shot = track.sample(4.).unwrap();
        assert!(shot.cooldown > 0. && shot.flash > 0. && shot.sound != 0);
        assert!(shot.pose[0][7] < 0.);
        assert!(shot.effects[0][3] > 0. && shot.effects[0][5] > 0.);
        assert!(shot.next_shot > 5 && shot.next_shot < 90);
        let again = track.sample(shot.next_shot as f32).unwrap();
        assert!(again.flash > 0.);
        let observer = track.sample(90.).unwrap();
        assert_eq!(observer.flash, 0.);
        assert!(observer.effects.iter().all(|fx| fx[3] == 0.));
        assert_eq!(track.sample(4.).unwrap().effects, shot.effects);
        assert!(source.status.effects.iter().all(|fx| fx[3] == 0.));

        let disc = track.reticle(0).unwrap();
        assert_eq!(Some(disc.0), source.weapon_hud.reticle);
        assert_eq!(track.reticle(90), None);
        assert_eq!(track.reticle(100), None);
        frames[4][5] = 30.;
        let changes = [
            (3, Mount::Gun(Weapon::Rifle)),
            (25, Mount::Gun(Weapon::Lance)),
            (50, Mount::Gun(Weapon::Chain)),
            (70, Mount::Gun(Weapon::Disc)),
        ];
        let track = Track::build(
            &frames,
            &held,
            (&changes, &[]),
            &source,
            Scene::new(&mut World::empty()),
            &animation,
            1.,
        );
        let rifle = track.reticle(3).unwrap();
        assert_ne!(rifle.0, disc.0);
        assert_eq!(track.reticle(4), Some(rifle));
        assert_eq!(track.reticle(70), Some(disc));
        assert_eq!(track.reticle(2), Some(disc));
        assert_eq!(track.reticle(3), Some(rifle));
        for (at, clip) in [
            (3, "sniper_activate"),
            (50, "chaingun_activate"),
            (70, "blaster_activate"),
        ] {
            let switched = track.sample(at as f32).unwrap();
            assert_eq!(switched.switch_event, at + 1, "{clip}");
            let sound = &source.settings.sounds[switched.switch_sound as usize - 1];
            assert_eq!(sound.path, format!("audio/fx/weapons/{clip}.wav"));
            assert!(!sound.looping);
            assert_eq!(track.sample(at as f32 + 1.5).unwrap().switch_event, at + 1);
            assert_eq!(track.sample(at as f32 + 3.).unwrap().switch_sound, 0);
        }
        let rifle = track.sample(4.).unwrap();
        assert_eq!(rifle.slot, Weapon::Rifle.model_slot() as u32);
        assert!(rifle.tracers[32][3] > 0.);
        assert!(rifle.sound > 0);
        assert_eq!(
            track.sample(25.).unwrap().slot,
            Weapon::Lance.model_slot() as u32
        );
        assert_eq!(
            track.sample(50.).unwrap().slot,
            Weapon::Chain.model_slot() as u32
        );
        assert_eq!(
            track.sample(2.).unwrap().slot,
            Weapon::Disc.model_slot() as u32
        );
    }

    #[test]
    #[ignore = "requires the local installer"]
    fn repair_mount_stops_disc_fire_and_restores_the_recorded_generator() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let animation = inv.arsenal().unwrap().animation;
        let terrain = inv.terrain("archipelago").unwrap();
        let mut mesh = inv.interiors(&terrain.instances).unwrap();
        inv.append_generators(&mut mesh, &terrain, &settings)
            .unwrap();
        let mut world = World::new(&terrain, &mesh, &settings.ground);
        let source = Combat::new(Default::default(), settings);
        let [x, y, z, _] = terrain.generators[0];
        let frames = vec![[x, y - 6., z + 0.5, 0., 0., 110., 1.]; 1200];
        let mut held = vec![true; frames.len()];
        held[1100..].fill(false);
        let changes = [(400, Mount::Repair), (1150, Mount::Gun(Weapon::Disc))];
        let track = Track::build(
            &frames,
            &held,
            (&changes, &[]),
            &source,
            Scene::new(&mut world),
            &animation,
            1.,
        );
        let beam = track.sample(500.).unwrap();
        assert_eq!(beam.slot, 4);
        assert_eq!(beam.sound, 0);
        assert_eq!(beam.flash, 0.);
        assert!(beam.repair[2] > 0., "{:?}", beam.repair);
        assert!(track.0[400..1150].iter().all(|k| k.shot.is_none()));
        assert_eq!(track.sample(1120.).unwrap().repair[2], 0.);
        assert_eq!(track.sample(1150.).unwrap().slot, 0);
        assert_eq!(track.sample(500.).unwrap().repair, beam.repair);
        assert!(track.equipment(399).unwrap().damage != 0);
        assert_eq!(track.equipment(1100).unwrap().damage, 0);
    }

    #[test]
    #[ignore = "requires the local installer"]
    fn replay_projectiles_damage_equipment_across_respawns_and_seeks() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let animation = inv.arsenal().unwrap().animation;
        let source = Combat::new(Default::default(), settings);
        let mut world = World::empty();
        // A wall directly behind the generator catches the shot. Apply
        // the real projectile explosion and generator damage callbacks.
        world.generators.push((1, V(0., 20., 101.), V(2., 2., 2.)));
        world.insert(V(-10., 21., 91.), V(10., 21., 91.), V(0., 21., 111.));
        let mut frames = vec![[0., 0., 100., 0., 0., 110., 1.]; 700];
        frames[680][6] = 0.;
        let track = Track::build(
            &frames,
            &[true; 700],
            (&[], &[]),
            &source,
            Scene::new(&mut world),
            &animation,
            1.,
        );
        assert_eq!(track.equipment(0).unwrap().damage, 0);
        assert!(track.0.iter().any(|k| k.equipment.damage != 0));
        assert_eq!(track.equipment(699).unwrap().destroyed, 1);
        assert_eq!(track.equipment(680).unwrap().disabled, 1);
        assert_eq!(track.equipment(0).unwrap().destroyed, 0);
        assert!(track.0.iter().any(|k| k.equipment.blast[0] > 0.));
        assert_eq!(source.generators.destroyed, 0);
        let mut source = source;
        let mortar = Track::build(
            &frames,
            &[true; 700],
            (&[(0, Mount::Gun(Weapon::Mortar))], &[]),
            &source,
            Scene::new(&mut World::empty()),
            &animation,
            1.,
        );
        let cloud = mortar.smoke(25.5, &mut source).to_vec();
        assert!(cloud
            .iter()
            .any(|p| p[5] > p[4] && p[5] > p[6] && p[7] > 0.));
        assert!(mortar.smoke(0., &mut source).len() < cloud.len());
        assert_eq!(mortar.smoke(25.5, &mut source), cloud);
        assert!(mortar.smoke(1000., &mut source).is_empty());
        assert_eq!(world.destroyed, 0);
    }
}
