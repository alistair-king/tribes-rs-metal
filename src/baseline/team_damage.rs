use super::*;
use crate::{
    collision::{World, UP, V},
    combat::{Combat, Hit, Weapon},
};

/// Health the local player loses to a teammate's bullet and to their disc.
fn friendly(settings: &Settings) -> [f32; 2] {
    let mut floor = World::empty();
    floor.insert(V(-50., -50., 0.), V(50., -50., 0.), V(0., 50., 0.));
    [false, true].map(|blast| {
        let mut c = Combat::new(Default::default(), settings.clone());
        assert!(c.range.place_on_team(
            &floor,
            &c.settings.damage,
            V(0., 20., 5.),
            UP * -1.,
            0,
            c.range.team(None)
        ));
        let before = c.status.health;
        if blast {
            c.teammate_blast(&floor, V(0., 0., 0.2), UP * c.eye_height());
        } else {
            c.armour_hit(
                Hit {
                    slot: Weapon::Chain as usize,
                    amount: 0.2,
                    owner: Some(0),
                    point: UP,
                    momentum: V::default(),
                },
                None,
            );
        }
        assert!(!c.callback_error);
        before - c.status.health
    })
}

#[test]
#[ignore = "requires the local installer"]
fn blast_and_direct_hits_follow_the_host_preference() {
    let (inv, mut files) = scripts();
    let path = "scripts/serverdefaults.cs";
    let stock = String::from_utf8_lossy(&files[path]).into_owned();
    let off = Settings::from_scripts(&inv, &files).unwrap();
    assert_eq!(friendly(&off), [0., 0.]);
    let changed = stock.replace("$Host::TeamDamageOn = 0;", "$Host::TeamDamageOn = 1;");
    assert_ne!(stock, changed);
    files.insert(path.into(), changed.into_bytes());
    let on = Settings::from_scripts(&inv, &files).unwrap();
    let [bullet, disc] = friendly(&on);
    assert!(bullet > 0.1 && disc > 0.1, "{bullet} {disc}");
}

#[test]
#[ignore = "requires the local installer"]
fn friendly_flash_and_concussion_run_with_team_damage_off() {
    let (_, settings) = game();
    let mut floor = World::empty();
    floor.insert(V(-50., -50., 0.), V(50., -50., 0.), V(0., 50., 0.));
    let mut c = Combat::new(Default::default(), settings);
    assert!(c.range.place_on_team(
        &floor,
        &c.settings.damage,
        V(0., 5., 10.),
        UP * -1.,
        0,
        c.range.team(None)
    ));
    let cfg = c.settings.grenade.clone().unwrap();
    let eye = V(0., 30., 2.);
    let at = V(0., 6., 1.);
    c.flash_blast(&floor, eye, UP, at, &cfg).unwrap();
    assert!(c.range.whiteout[0] > 0.);
    c.hand_blast(&floor, eye, &mut V::default(), at, &cfg.concussion)
        .unwrap();
    assert!(!c.callback_error);
}
