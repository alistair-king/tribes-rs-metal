//! Mission and player bindings for individual Hunters.
use super::*;
use crate::script::controls::weapon::WeaponKeys;
use crate::{
    combat::{Combat, Weapon},
    Shape,
};
use std::collections::BTreeMap;

pub struct Live {
    game: Match,
    keys: WeaponKeys,
    pool: crate::script::ctf::spawn::Spawns,
    ammo: [Option<String>; Weapon::ALL.len()],
}
impl Live {
    pub(crate) fn load(inv: &Inventory, mission: &[u8]) -> Result<(Self, Vec<Shape>), String> {
        use crate::script::{
            mission::{enabled, field, object_bodies},
            Value,
        };
        let scene = Scene::read(mission)?;
        let game = Match::start(inv, &scene)?;
        let pool = crate::script::ctf::spawn::Spawns::hunters(&game.defs, &inv.resources, mission)?;
        let defs = Definitions::load(&inv.resources)?;
        let ammo = Weapon::ALL.map(|w| match defs.survey.field(w.image(), "ammo") {
            Ok(Value::Text(name) | Value::Symbol(name)) => Some(name.to_lowercase()),
            _ => None,
        });
        let source = String::from_utf8_lossy(mission);
        let tokens = crate::script::lex(&source)?;
        let mut shapes = vec![];
        for class in ["Item", "StaticShape"] {
            for body in object_bodies(&tokens, class)? {
                if !enabled(body, "Hunters") {
                    continue;
                }
                let name = field(body, "dataBlock")?;
                if !matches!(
                    name.to_ascii_lowercase().as_str(),
                    "nexus" | "nexusbase" | "nexuscap"
                ) {
                    continue;
                }
                let Value::Text(file) = defs.survey.field(name, "shapeFile")? else {
                    return Err(format!("missing Nexus model {name}"));
                };
                shapes.push(Shape {
                    file: file.to_ascii_lowercase(),
                    position: crate::interior::vector(field(body, "position")?)
                        .map_err(|e| e.to_string())?,
                    rotation: crate::shape::mission_rotation(field(body, "rotation")?)
                        .map_err(|e| e.to_string())?,
                    scale: crate::interior::vector(field(body, "scale")?)
                        .map_err(|e| e.to_string())?,
                });
            }
        }
        let keys = WeaponKeys::new(&game.defs)?;
        Ok((
            Self {
                game,
                pool,
                ammo,
                keys,
            },
            shapes,
        ))
    }
    pub(crate) fn spawn(&mut self, client: u32) -> Result<(V, f32), String> {
        self.pool.pick(self.game.number(client, "team")? as u32)
    }
    pub(crate) fn local_spawn(&mut self) -> Result<(V, f32), String> {
        self.spawn(CLIENT)
    }
    pub(crate) fn weapon_input(&mut self, c: &Combat, key: u32) -> Result<Option<Weapon>, String> {
        if c.status.health <= 0. {
            return Ok(None);
        }
        let Some((command, value)) = self.keys.request(key)? else {
            return Ok(None);
        };
        let name = match command.as_str() {
            "use" => return Ok(Weapon::from_item(&value.text()?).filter(|w| c.carries(*w))),
            "selectweaponslot" => "serverCmdSelectWeaponSlot",
            "cycleweapon" => "serverCmdCycleWeapon",
            _ => return Err(format!("unknown weapon control {command}")),
        };
        let g = &mut self.game;
        for w in Weapon::ALL {
            if let Some(item) = &self.ammo[w as usize] {
                g.fields.put(
                    PLAYER,
                    &format!("inv[{item}]"),
                    Num(c.ammo[w as usize] as f32),
                );
            }
        }
        g.world.mounted = if c.unarmed {
            None
        } else {
            g.world.items.id(c.status.weapon.image())
        };
        let spawn = std::mem::take(&mut g.world.selected);
        let result = g.run(name, &[Object(CLIENT), value]);
        let requested = std::mem::replace(&mut g.world.selected, spawn);
        result?;
        Ok(Weapon::from_item(&requested).filter(|w| c.carries(*w)))
    }
    pub(crate) fn equip(&self, c: &mut Combat) -> Result<(), String> {
        let w = &self.game.world;
        let count = |item: &str| {
            self.game
                .fields
                .get(PLAYER, &format!("inv[{item}]"))
                .and_then(|v| v.number().ok())
                .unwrap_or_default() as u32
        };
        let mut weapons = vec![];
        for i in 0..self.game.number(PLAYER, "weaponSlotCount")? as usize {
            let item = self
                .game
                .fields
                .get(PLAYER, &format!("weaponSlot[{i}]"))
                .ok_or("missing slot")?
                .text()?;
            weapons.push(
                Weapon::from_item(&item).ok_or_else(|| format!("unrecognized weapon {item}"))?,
            );
        }
        let selected = Weapon::from_item(&w.selected).ok_or("missing Hunters weapon")?;
        let ammo = std::array::from_fn(|i| self.ammo[i].as_deref().map_or(0, count));
        let hand = &c
            .settings
            .equipment
            .as_ref()
            .ok_or("missing HUD")?
            .weapons
            .hand;
        let mut items = hand.counts(&BTreeMap::new());
        for (item, n) in &mut items {
            *n = count(item);
        }
        c.inventory_panel = hand.purchase(&items)?;
        c.stock.items = items;
        c.role_weapons(weapons, ammo, selected);
        c.worn_pack = crate::settings::purchase::PACKS
            .into_iter()
            .find_map(|(item, pack)| (count(item) > 0).then_some(pack));
        c.mount_energy_pack();
        c.sync_weapon_hud(true);
        Ok(())
    }
}

#[test]
#[ignore = "local installer"]
fn hunters_desktop() -> Result<(), String> {
    let (inv, settings) =
        Inventory::load_game(std::path::Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let mut failures = vec![];
    for name in scenes(&inv)?.keys() {
        if let Err(error) = desktop_map(&inv, settings.clone(), name) {
            failures.push(format!("{name}: {error}"));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
    Ok(())
}
#[cfg(test)]
fn desktop_map(
    inv: &Inventory,
    settings: crate::settings::Settings,
    name: &str,
) -> Result<(), String> {
    let (t, sky, mode) = inv.hunters(name).map_err(|e| e.to_string())?;
    inv.tiles(&t.materials).map_err(|e| e.to_string())?;
    assert!(t.ctf.is_none() && t.tr2.is_none());
    assert!(t.fixtures.len() >= 3, "{name}");
    let mut mesh = inv.interiors(&t.instances).map_err(|e| e.to_string())?;
    inv.append_shapes(&mut mesh, &t.fixtures)
        .map_err(|e| e.to_string())?;
    let mut sim = crate::movement::Simulation::new(&t, &mesh, settings);
    sim.set_mission_water(&sky);
    sim.start_hunters(mode)?;
    let state = sim.advance(0.032, Default::default());
    assert!(state.eye.iter().all(|f| f.is_finite()));
    assert_eq!(state.combat.weapon, Weapon::Disc);
    assert_eq!(state.combat.ammo, 15);
    assert_eq!(sim.ctf_weapon_key(1)?, Some(Weapon::Blaster));
    assert_eq!(sim.ctf_weapon_key(2)?, Some(Weapon::Chain));
    assert_eq!(sim.ctf_weapon_key(11)?, Some(Weapon::Targeter));
    assert_eq!(sim.ctf_weapon_key(24)?, Some(Weapon::Chain));
    assert_eq!(sim.ctf_weapon_key(25)?, Some(Weapon::Blaster));
    assert!(state.combat.health > 0.);
    Ok(())
}
