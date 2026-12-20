//! Isolated Team Rabbit 2 callback checks, without changing the active match.
mod mission;
mod spawn;
pub(crate) use spawn::Live;
pub(super) fn armour_module(name: &str) -> bool {
    matches!(
        name,
        "scripts/tr2light_male.cs" | "scripts/tr2medium_male.cs" | "scripts/tr2heavy_male.cs"
    )
}
use super::Definitions;
use crate::{
    collision::V,
    fire::{Binding, Deconstruct, Input},
    image_state::Graph,
    Inventory,
};
use std::{collections::BTreeMap, path::Path};

pub(super) fn item_module(path: &str) -> bool {
    (path.starts_with("scripts/weapons/tr2") || path.starts_with("scripts/packs/tr2"))
        && path.ends_with(".cs")
}
pub(crate) fn selected(name: &str) -> bool {
    Definitions::selected(name)
        || item_module(name)
        || armour_module(name)
        || matches!(
            name,
            "scripts/tr2packages.cs"
                | "scripts/tr2items.cs"
                | "scripts/tr2game.cs"
                | "scripts/tr2roles.cs"
                | "scripts/tr2observerqueue.cs"
                | "scripts/tr2physics.cs"
                | "scripts/hud.cs"
        )
}
pub(crate) fn is_mission(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(&bytes[..bytes.len().min(500)])
        .lines()
        .any(|line| {
            line.split_once('=').is_some_and(|(key, types)| {
                key.trim_start_matches('/')
                    .trim()
                    .eq_ignore_ascii_case("MissionTypes")
                    && types
                        .split_whitespace()
                        .any(|t| t.eq_ignore_ascii_case("TR2"))
            })
        })
}
fn files(path: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    Ok(Inventory::load(path)
        .map_err(|e| e.to_string())?
        .resources
        .into_iter()
        .filter(|(name, bytes)| selected(name) || name.ends_with(".mis") && is_mission(bytes))
        .collect())
}
pub(crate) struct Preview {
    pub eye: [f32; 3],
    pub yaw: f32,
    pub fixtures: Vec<crate::Shape>,
    pub flag: crate::Shape,
    pub live: Live,
}
pub(crate) fn preview(
    files: &BTreeMap<String, Vec<u8>>,
    mission: &[u8],
) -> Result<Preview, String> {
    let defs = load(files)?;
    let (host, fields) = spawn::run(
        &defs,
        1,
        5000,
        None,
        false,
        None,
        Some(mission::Scene::read(mission, 1)?),
    )?;
    let V(x, y, z) = host.position;
    Ok(Preview {
        eye: [x, y, z + crate::movement::EYE],
        yaw: host.yaw,
        fixtures: mission::fixtures(&defs, mission)?,
        flag: host
            .scene
            .as_ref()
            .ok_or("missing mission")?
            .home_flag(&defs, &fields)?,
        live: Live::new(&defs, host, fields)?,
    })
}
fn load(files: &BTreeMap<String, Vec<u8>>) -> Result<Definitions, String> {
    let mut defs = Definitions::load(files)?;
    defs.visit("scripts/tr2game.cs", files)?;
    for path in ["scripts/defaultgame.cs", "scripts/tr2packages.cs"] {
        let text: String = files
            .get(path)
            .ok_or_else(|| format!("missing {path}"))?
            .iter()
            .copied()
            .map(char::from)
            .collect();
        if path == "scripts/defaultgame.cs" {
            defs.selected_callbacks(
                &text,
                &[
                    "DefaultGame::activatePackages",
                    "DefaultGame::deactivatePackages",
                ],
            )?;
        }
        defs.packages.collect(&text)?;
    }
    spawn::link(&mut defs, files)?;
    defs.select_packages("TR2Game", "DefaultGame::activatePackages")?;
    Ok(defs)
}
#[derive(Debug, PartialEq)]
pub struct Shot {
    pub image: &'static str,
    pub initial: u32,
    pub ammo: Option<u32>,
    pub energy: f32,
}

pub struct ThrowReport {
    pub initial: u32,
    pub equipped: String,
    pub ammo: u32,
    pub velocity: [f32; 3],
    pub fuse_ms: u32,
}
fn hand_grenade(defs: &Definitions) -> Result<ThrowReport, String> {
    use crate::{
        combat::{
            flare::{HandUse, OWNER},
            hand::Kind,
        },
        script::runtime::{Fields, Val},
    };
    let (program, mass) = crate::settings::hand_use(defs, "TR2Grenade")?;
    let mut fields = Fields::default();
    fields.put(OWNER, "team", Val::Num(1.));
    fields.put(OWNER, "throwStrength", Val::Num(1.));
    let (equipment, _) = spawn::run(defs, 1, 5000, None, false, None, None)?;
    let input = HandUse {
        center: V(0., 0., 1.),
        half: V(0.5, 0.5, 1.),
        velocity: V(5., 0., 0.),
        aim: V(0., 1., 0.),
        now: 5000,
        available: *equipment
            .items
            .get("tr2grenade")
            .ok_or("TR2 spawn missing grenades")?,
        kind: Kind::Standard,
    };
    let initial = input.available;
    let launch = input
        .run(&program, mass, &mut fields)?
        .ok_or("TR2 grenade was not thrown")?;
    if launch.sound != Some(launch.position) {
        return Err("TR2 throw sound missing".into());
    }
    let V(x, y, z) = launch.velocity;
    Ok(ThrowReport {
        initial,
        equipped: equipment.mounted.ok_or("missing TR2 starting weapon")?,
        ammo: launch.available,
        velocity: [x, y, z],
        fuse_ms: launch.fuse_ms,
    })
}
pub fn exercise(path: &Path) -> Result<Vec<Shot>, String> {
    fire(&load(&files(path)?)?)
}
pub struct Check {
    pub shots: Vec<Shot>,
    pub grenade: ThrowReport,
    pub missions: usize,
}
pub fn check(path: &Path) -> Result<Check, String> {
    let source = files(path)?;
    let defs = load(&source)?;
    let mut missions = 0;
    for (name, bytes) in source.iter().filter(|(key, _)| key.ends_with(".mis")) {
        mission::exercise(&defs, bytes).map_err(|e| format!("{name}: {e}"))?;
        missions += 1;
    }
    if missions == 0 {
        return Err("missing TR2 missions".into());
    }
    Ok(Check {
        shots: fire(&defs)?,
        grenade: hand_grenade(&defs)?,
        missions,
    })
}
fn fire(defs: &Definitions) -> Result<Vec<Shot>, String> {
    let mut report = Vec::new();
    let (mut gold, mut fields) = spawn::run(defs, 1, 5000, None, false, None, None)?;
    let roles = spawn::Roles::read(defs, &mut gold, &mut fields, 1)?;
    roles.update(&mut gold, &mut fields, V::default(), 5000)?;
    let (silver, _) = spawn::run(defs, 2, 5000, None, false, None, None)?;
    for (image, kind) in [
        ("TR2DiscImage", "LinearProjectile"),
        ("TR2GrenadeLauncherImage", "GrenadeProjectile"),
        ("TR2ChaingunImage", "TracerProjectile"),
        ("TR2MortarImage", "GrenadeProjectile"),
        ("TR2GoldTargetingLaserImage", "TargetProjectile"),
        ("TR2SilverTargetingLaserImage", "TargetProjectile"),
        ("TR2ShockLanceImage", "ShockLanceProjectile"),
    ] {
        let held = kind == "TargetProjectile";
        let graph = if held {
            Graph::sustained(&defs.survey, image, |_, _| Ok(0))?
        } else {
            Graph::read(&defs.survey, image, |_, _| Ok(0))?
        };
        let fire = graph.fire_slot()?;
        let binding = Binding::load(defs, image, fire, kind)?;
        let item = image.strip_suffix("Image").unwrap().to_ascii_lowercase();
        let equipment = [&gold, &silver]
            .into_iter()
            .find(|inv| inv.items.get(&item).is_some_and(|n| *n > 0))
            .ok_or_else(|| format!("TR2 did not issue {item}"))?;
        let initial = if binding.uses_energy() {
            0
        } else {
            let super::Value::Symbol(ammo) = defs.survey.field(image, "ammo")? else {
                return Err(format!("missing ammo for {image}"));
            };
            *equipment
                .items
                .get(&ammo.to_ascii_lowercase())
                .ok_or_else(|| format!("missing issued {ammo}"))?
        };
        let end = if held {
            Some(Deconstruct::read(defs, &graph)?)
        } else {
            None
        };
        let mut cursor = graph.start(false);
        let mut shot = None;
        let mut active = false;
        let mut energy = 100.;
        for tick in 0..500 {
            let down = shot.is_none();
            let mut enter = |slot| {
                if slot == fire && down {
                    let result = binding
                        .invoke(Input {
                            origin: V::default(),
                            aim: V(0., 1., 0.),
                            ammo: initial,
                            seed: 1,
                            time_ms: tick * 8,
                            previous: false,
                            cloaked: false,
                            energy,
                        })?
                        .ok_or("missing TR2 projectile")?;
                    active = held;
                    shot = Some(result);
                } else if let Some(exit) = end.as_ref().filter(|e| e.slot == slot && active) {
                    exit.run(&mut active, binding.delete_last())?;
                } else {
                    return Err(format!("unexpected {image} callback {slot}"));
                }
                Ok(down)
            };
            if held {
                energy = graph.advance_energy(
                    &mut cursor,
                    0.008,
                    energy,
                    binding.minimum(),
                    down,
                    enter,
                )?;
            } else if graph.advance(
                &mut cursor,
                0.008,
                binding.available(initial, energy),
                down,
                false,
            ) & crate::combat::FIRE
                != 0
            {
                enter(graph.current_script(cursor).ok_or("missing fire script")?)?;
            }
            if shot.is_some() && !active {
                break;
            }
        }
        if active {
            return Err(format!("{image} did not release"));
        }
        let shot = shot.ok_or_else(|| format!("{image} did not fire"))?;
        report.push(Shot {
            initial,
            image,
            ammo: (!binding.uses_energy()).then_some(shot.ammo),
            energy: shot.energy,
        });
    }
    Ok(report)
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_packages_change_live_callbacks_and_unload() {
    let mut files = files(Path::new(crate::INSTALLER)).unwrap();
    let base = load(&files).unwrap();
    let stock = fire(&base).unwrap();
    assert_eq!(stock.len(), 7);
    assert_eq!(
        stock.iter().filter_map(|p| p.ammo).collect::<Vec<_>>(),
        [14, 9, 99, 98]
    );
    assert_eq!(stock.last().unwrap().energy, 100.);
    let text = files.get_mut("scripts/tr2packages.cs").unwrap();
    let cost = b"%obj.decInventory(%data.ammo,1";
    let i = text.windows(cost.len()).position(|w| w == cost).unwrap();
    text[i + cost.len() - 1] = b'2';
    let mut changed = load(&files).unwrap();
    assert_eq!(
        fire(&changed)
            .unwrap()
            .iter()
            .filter_map(|p| p.ammo)
            .collect::<Vec<_>>(),
        [13, 8, 98, 97]
    );
    changed
        .select_packages("TR2Game", "DefaultGame::deactivatePackages")
        .unwrap();
    assert_eq!(
        changed.functions["shapebaseimagedata::onfire"],
        Definitions::load(&files).unwrap().functions["shapebaseimagedata::onfire"]
    );
    assert!(!changed.functions.contains_key("tr2shocklanceimage::onfire"));
    assert_eq!(fire(&base).unwrap(), stock);
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_friendly_lance_stops_before_impulse() {
    use crate::{
        collision::{World, UP},
        combat::Combat,
        fire::FireContext,
    };
    let mut files = files(Path::new(crate::INSTALLER)).unwrap();
    let mut world = World::empty();
    world.insert(V(-20., -20., 0.), V(20., -20., 0.), V(0., 20., 0.));
    let fire = |defs: &Definitions, team| {
        let mut combat = Combat::default();
        assert!(combat.range.place_on_team(
            &world,
            &combat.settings.damage,
            V(0., 5., 6.),
            UP * -1.,
            0,
            team
        ));
        let image = "TR2ShockLanceImage";
        let graph = Graph::read(&defs.survey, image, |_, _| Ok(0)).unwrap();
        let binding = Binding::load(
            defs,
            image,
            graph.fire_slot().unwrap(),
            "ShockLanceProjectile",
        )
        .unwrap();
        let mut ctx = FireContext {
            scene: Some((&combat, &world)),
            ..Default::default()
        };
        let shot = binding
            .invoke_with(
                Input {
                    origin: UP,
                    aim: V(0., 1., 0.),
                    ammo: 0,
                    seed: 1,
                    time_ms: 0,
                    previous: false,
                    cloaked: false,
                    energy: 100.,
                },
                &mut ctx,
            )
            .unwrap();
        assert_eq!(ctx.contact.as_ref().and_then(|hit| hit.target), Some(0));
        let energy = shot
            .as_ref()
            .map(|s| s.energy)
            .or_else(|| ctx.early_return.map(|s| s.0))
            .unwrap();
        (
            shot.is_some(),
            ctx.impulse.length(),
            ctx.damage,
            ctx.sound,
            energy,
        )
    };
    let defs = load(&files).unwrap();
    assert_eq!(fire(&defs, 1), (false, 0., None, None, 85.));
    let enemy = fire(&defs, 2);
    assert!(enemy.0 && enemy.1 > 0. && enemy.2.unwrap() > 0. && enemy.3.is_some());
    let text = files.get_mut("scripts/tr2packages.cs").unwrap();
    let guard = b"if (%obj.team == %hitobj.team)";
    let start = text.windows(guard.len()).position(|s| s == guard).unwrap();
    text.splice(start..start + guard.len(), b"if (false)".iter().copied());
    assert_eq!(fire(&load(&files).unwrap(), 1), enemy);
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_throw_uses_package_velocity_and_item_schedule() {
    let mut files = files(Path::new(crate::INSTALLER)).unwrap();
    let stock = hand_grenade(&load(&files).unwrap()).unwrap();
    assert_eq!((stock.initial, stock.ammo, stock.fuse_ms), (5, 4, 2000));
    for (actual, impulse) in stock.velocity.into_iter().zip([2., 20., 4.]) {
        assert!((actual - impulse / 0.35).abs() < 0.001);
    }
    let replace = |bytes: &mut Vec<u8>, from: &[u8], to: &[u8]| {
        let i = bytes.windows(from.len()).position(|x| x == from).unwrap();
        bytes.splice(i..i + from.len(), to.iter().copied());
    };
    replace(
        files.get_mut("scripts/tr2packages.cs").unwrap(),
        b"%obj.getVelocity(), 0.4",
        b"%obj.getVelocity(), 0.8",
    );
    let changed = hand_grenade(&load(&files).unwrap()).unwrap();
    assert_eq!(
        changed.velocity,
        [stock.velocity[0] * 2., stock.velocity[1], stock.velocity[2]]
    );
    assert_eq!(changed.fuse_ms, stock.fuse_ms);
    replace(
        files.get_mut("scripts/weapons/tr2grenade.cs").unwrap(),
        b"schedule(2000,",
        b"schedule(825,",
    );
    let fuse = hand_grenade(&load(&files).unwrap()).unwrap();
    assert_eq!(fuse.velocity, changed.velocity);
    assert_eq!(fuse.fuse_ms, 825);
}
