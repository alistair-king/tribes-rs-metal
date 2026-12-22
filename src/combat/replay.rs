//! Provisional first-person presentation when the demo does not yet supply
//! mounted image IDs. Keep this isolated from the recorded camera and actors.
use super::{Combat, Effect, Weapon, World, FIRE, V};
use crate::{
    network::MOVE_MS,
    shape::launcher::{Pose, Tracks},
};

#[repr(C)]
pub struct WeaponFrame {
    pub pose: Pose,
    pub effects: [Effect; 40],
    pub cooldown: f32,
    pub flash: f32,
    pub sound: u32,
    pub next_shot: u32,
}

struct Key {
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

impl Track {
    pub(crate) fn build(
        camera: &[[f32; 7]],
        held: &[bool],
        source: &Combat,
        world: &World,
        animation: &Tracks,
        height: f32,
    ) -> Self {
        let mut keys = Vec::with_capacity(camera.len());
        let mut preview = Combat::new(source.water, source.settings.clone());
        preview.clear_targets();
        let mut shot = None;
        let mut sound = 0;
        let mut previous = None;
        for (tick, &[x, y, z, yaw, pitch, _, body]) in camera.iter().enumerate() {
            let eye = V(x, y, z + height);
            let delta = eye - previous.unwrap_or(eye);
            if body == 0. || delta.length() > 20. {
                if previous.is_some() {
                    preview = Combat::new(source.water, source.settings.clone());
                    preview.clear_targets();
                    shot = None;
                    sound = 0;
                }
                previous = None;
            }
            if body != 0. {
                let aim = V(
                    yaw.sin() * pitch.cos(),
                    yaw.cos() * pitch.cos(),
                    pitch.sin(),
                );
                let mut velocity = if previous.is_some() {
                    delta * (1. / STEP)
                } else {
                    V::default()
                };
                previous = Some(eye);
                // Inventory and damage aren't known. Don't let an invented empty
                // magazine or self-hit suppress later recorded inputs.
                preview.status.health = preview.settings.tuning.armour.health;
                preview.ammo[Weapon::Disc as usize] =
                    preview.settings.tuning.guns[Weapon::Disc as usize].ammo;
                preview.input(held.get(tick).copied().unwrap_or(false));
                preview.tick(STEP, world, eye, &mut velocity, aim);
                if preview.status.events & FIRE != 0 {
                    shot = Some(tick);
                    sound = preview.state_sound();
                }
            }
            let status = &preview.status;
            let pose = preview.launcher_poses(animation, false)[0];
            keys.push(Key {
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
        let mut next = 0;
        for (i, key) in keys.iter_mut().enumerate().rev() {
            key.next_shot = next;
            if key.shot == Some(i) {
                next = i as u32;
            }
        }
        Self(keys)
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
            .map_or(0., |s| Weapon::Disc.muzzle_flash((time - s as f32) * STEP));
        Some(WeaponFrame {
            pose: key.pose,
            effects,
            cooldown: (key.cooldown - frac * STEP).max(0.),
            flash,
            next_shot: key.next_shot,
            sound: if flash > 0. { key.sound } else { 0 },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolate_flight_without_blending_through_an_impact() {
        let key = |x, life| Key {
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
        let track = Track::build(&frames, &held, &source, &World::empty(), &animation, 1.);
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
    }
}
