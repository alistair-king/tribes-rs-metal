//! Isolated Team Rabbit 2 callback checks, without changing the active match.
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
fn files(path: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    Inventory::scan(path, &mut |name, data| {
        if Definitions::selected(name)
            || item_module(name)
            || matches!(name, "scripts/tr2packages.cs" | "scripts/tr2items.cs")
        {
            files.insert(name.into(), data.to_vec());
        }
    })
    .map_err(|e| e.to_string())?;
    Ok(files)
}
fn load(files: &BTreeMap<String, Vec<u8>>) -> Result<Definitions, String> {
    let mut defs = Definitions::load(files)?;
    defs.visit("scripts/tr2items.cs", files)?;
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
    defs.select_packages("TR2Game", "DefaultGame::activatePackages")?;
    Ok(defs)
}
#[derive(Debug, PartialEq)]
pub struct Shot {
    pub image: &'static str,
    pub ammo: Option<u32>,
    pub energy: f32,
}

pub fn exercise(path: &Path) -> Result<Vec<Shot>, String> {
    fire(&load(&files(path)?)?)
}
fn fire(defs: &Definitions) -> Result<Vec<Shot>, String> {
    let mut report = Vec::new();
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
                            ammo: 3,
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
                binding.available(3, energy),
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
        [2, 2, 2, 2]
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
        [1, 1, 1, 1]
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
