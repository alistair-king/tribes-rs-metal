//! Mission and player bindings for individual Hunters.
use super::*;
use crate::script::controls::weapon::WeaponKeys;
use crate::script::ctf::nav::{Graph, Route};
use crate::{
    combat::{Combat, Weapon},
    Shape,
};
use std::collections::BTreeMap;

pub struct Live {
    game: Match,
    keys: WeaponKeys,
    next_think: f32,
    graph: Option<Graph>,
    route: Route,
    ammo: [Option<String>; Weapon::ALL.len()],
}
impl Live {
    pub(crate) fn load(
        inv: &Inventory,
        mission: &[u8],
        t: &crate::Terrain,
    ) -> Result<(Self, Vec<Shape>), String> {
        use crate::script::{
            mission::{enabled, field, object_bodies},
            Value,
        };
        let scene = Scene::read(mission)?;
        let mut game = Match::start(inv, &scene)?;
        let pool = crate::script::ctf::spawn::Spawns::hunters(&game.defs, &inv.resources, mission)?;
        let defs = Definitions::load(&inv.resources)?;
        let ammo = Weapon::ALL.map(|w| match defs.survey.field(w.image(), "ammo") {
            Ok(Value::Text(name) | Value::Symbol(name)) => Some(name.to_lowercase()),
            _ => None,
        });
        let source = String::from_utf8_lossy(mission);
        let tokens = crate::script::lex(&source)?;
        let terrain = field(&tokens, "terrainFile")?.to_lowercase();
        let path = format!("terrains/{}.nav", terrain.trim_end_matches(".ter"));
        let graph = inv
            .resources
            .get(&path)
            .map(|data| Graph::read(data, t.spacing, &t.heights))
            .transpose()?;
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
        game.world.pool = Some(pool);
        let keys = WeaponKeys::new(&game.defs)?;
        Ok((
            Self {
                game,
                next_think: 0.,
                graph,
                route: Route::default(),
                ammo,
                keys,
            },
            shapes,
        ))
    }
    pub(crate) fn spawn(&mut self, client: u32) -> Result<(V, f32), String> {
        let team = self.game.number(client, "team")? as u32;
        self.game
            .world
            .pool
            .as_mut()
            .ok_or("missing spawns")?
            .pick(team)
    }
    pub(crate) fn local_spawn(&mut self) -> Result<(V, f32), String> {
        self.spawn(CLIENT)
    }
    pub(crate) fn join_bot(
        &mut self,
        c: &mut Combat,
        world: &crate::collision::World,
        feet: V,
    ) -> Result<(), String> {
        use crate::collision::UP;
        let team = self.game.world.bot_team;
        for _ in 0..32 {
            let (point, yaw) = self.spawn(BOT)?;
            if (point - feet).length() < 3. {
                continue;
            }
            let profile = c.settings.damage.profiles[0];
            let Some((base, normal)) = world.cast_normal(point + UP, UP * (-3.)) else {
                continue;
            };
            if normal.2 >= 0.75 && world.cast(base + UP * 0.02, UP * profile.size.2).is_none() {
                c.range.join_bot(profile, base, yaw, team);
                let weapon = Weapon::from_item(&self.game.world.bot_weapon)
                    .ok_or("unrecognized bot weapon")?;
                let count = |item: &str| {
                    self.game
                        .fields
                        .get(BOT_BODY, &format!("inv[{item}]"))
                        .and_then(|v| v.number().ok())
                        .unwrap_or_default() as u32
                };
                let rounds = self.ammo[weapon as usize].as_deref().map_or(0, count);
                let pack = crate::settings::purchase::PACKS
                    .into_iter()
                    .find_map(|(name, kind)| (count(name) > 0).then_some(kind));
                c.range
                    .equip_runner(0, 0, Some((weapon, rounds)), pack, &c.settings)?;
                c.range.start_match();
                c.range.armed = true;
                c.range.aim_targets[0] = crate::targets::AimTarget::Hold;
                self.game.world.hidden_ms = Some(f32::MAX);
                return Ok(());
            }
        }
        Err("no clear Hunters bot spawn".into())
    }
    pub(crate) fn step(
        &mut self,
        c: &mut Combat,
        world: &crate::collision::World,
        feet: V,
    ) -> Result<(), String> {
        let g = &mut self.game;
        let dt = crate::movement::DT * 1000.;
        g.world.now += dt;
        let Some(actor) = c.range.roster().next() else {
            return Ok(());
        };
        if actor.death.is_some() {
            return Ok(());
        }
        if g.world.now >= self.next_think {
            // Provisional polling cadence, shared with the existing offline AI.
            let interval = crate::script::ctf::POLL_MS as f32;
            self.next_think = g.world.now + interval;
            let center = feet + crate::collision::UP * (c.player_size().2 * 0.5);
            for (id, p) in [(PLAYER, center), (BOT_BODY, actor.center)] {
                g.world.positions.insert(id, p);
                g.fields.put(id, "position", Vector(p));
            }
            g.world.dead = c.status.health <= 0.;
            g.world.damage = [
                1. - c.status.health / c.settings.tuning.armour.health,
                c.range.damage_fraction(0),
            ];
            g.world.hidden_ms =
                if c.concealed() || world.cast(actor.center, center - actor.center).is_some() {
                    Some(g.world.hidden_ms.unwrap_or_default() + interval)
                } else {
                    None
                };
            g.decide()?;
            let engage = g.world.enemy == Some(CLIENT) && !g.world.dead;

            c.range.aim_targets[0] = if engage {
                crate::targets::AimTarget::Local
            } else {
                crate::targets::AimTarget::Hold
            };
        }
        let goal = g.world.destination.map(|p| {
            let goal = (p, g.world.tolerance);
            self.graph.as_ref().map_or(goal, |graph| {
                self.route
                    .steer(graph, actor, goal, world, &c.settings.damage)
            })
        });
        c.range.follow_goals(|_| goal);
        Ok(())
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
    assert_eq!(sim.targets().count, 1, "{name}");
    assert_eq!(sim.targets().friendly, 0, "{name}");
    assert_eq!(sim.targets().return_fire, 1, "{name}");
    let start = sim.targets().instances[0];
    let mut fired = false;
    for _ in 0..50 {
        sim.advance(0.032, Default::default());
        fired |=
            sim.targets().shot_volume.iter().any(|&v| v > 0.) || sim.targets().muzzles[0][3] > 0.;
    }
    assert_eq!(sim.targets().return_fire, 1, "{name}");
    let end = sim.targets().instances[0];
    assert!(
        fired || start[..3] != end[..3],
        "{name}: no patrol or attack"
    );
    Ok(())
}
