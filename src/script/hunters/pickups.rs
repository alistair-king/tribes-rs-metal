//! Mission pickups. The engine exposes contact, visibility, time and
//! repair capacity. Item and AI scripts choose the action and timing.
use super::*;
use crate::{
    combat::{Combat, Weapon},
    settings::StateSound,
    Shape,
};
pub(super) const FIRST: u32 = 2000;
pub(super) const TABLE: u32 = 31;
#[derive(Default, Clone)]
pub(super) struct Items {
    pub data: Vec<u32>,
    pub pickup: Option<V>,
    pub checking_pack: bool,
    pub bonus: std::collections::BTreeMap<String, Val>,
    pub hidden: Vec<bool>,
    pub blocked: Vec<(V, V)>,
    pub sound: Option<u32>,
}
impl Items {
    pub fn mask(&self) -> [u32; 8] {
        let mut mask = [0; 8];
        for (i, hidden) in self.hidden.iter().take(256).enumerate() {
            if *hidden {
                mask[i / 32] |= 1 << (i % 32);
            }
        }
        mask
    }
    pub fn has(&self, id: u32) -> bool {
        id >= FIRST && id - FIRST < self.hidden.len() as u32
    }
    pub fn index(&self, id: u32) -> usize {
        (id - FIRST) as usize
    }
}
pub(super) struct Pickups {
    pub models: Vec<Shape>,
    entries: Vec<Entry>,
    patch: Sound,
    pub item: Sound,
}
struct Entry {
    action: ActionKind,
    name: String,
    radius: f32,
}
enum ActionKind {
    Gear(gear::Gear),
    Patch,
    Hand,
    Ammo(Weapon),
}
pub(super) struct Sound {
    clip: Vec<u8>,
    sound: StateSound,
}
impl Pickups {
    pub fn read(
        inv: &Inventory,
        defs: &Definitions,
        g: &mut Match,
        tokens: &[&str],
        ammo: &[Option<String>],
    ) -> Result<Self, String> {
        use crate::script::{
            mission::{enabled, field, object_bodies},
            Value,
        };
        let mut models = Vec::new();
        let mut entries = Vec::new();
        for body in object_bodies(tokens, "Item")? {
            if !enabled(body, "Hunters") {
                continue;
            }
            let name = field(body, "dataBlock")?.to_ascii_lowercase();
            let weapon = Weapon::ALL
                .into_iter()
                .find(|w| ammo[*w as usize].as_ref() == Some(&name));
            let class = g
                .world
                .items
                .field(&name, "classname")
                .text()?
                .to_ascii_lowercase();
            let action = match class.as_str() {
                _ if name == "repairpatch" => ActionKind::Patch,
                "handinventory" => ActionKind::Hand,
                "ammo" => {
                    if let Some(w) = weapon {
                        ActionKind::Ammo(w)
                    } else {
                        continue;
                    }
                }
                _ => {
                    let Some(gear) = gear::Gear::resolve(&class, &name) else {
                        continue;
                    };
                    if field(body, "static")? != "1" {
                        continue;
                    }
                    ActionKind::Gear(gear)
                }
            };
            let Value::Text(file) = defs.survey.field(&name, "shapeFile")? else {
                return Err(format!("missing {name} shape"));
            };
            let Value::Number(radius) = defs.survey.field(&name, "pickupRadius")? else {
                return Err(format!("missing {name} radius"));
            };
            let Value::Text(label) = defs.survey.field(&name, "pickUpName")? else {
                return Err(format!("missing {name} label"));
            };
            let data = g
                .world
                .items
                .id(&name)
                .ok_or_else(|| format!("missing {name} data"))?;
            g.fields.put(data, "pickUpName", Text(label.clone()));
            if let Some(value) = defs.survey.optional_field(&name, "isGrenade")? {
                let flag = match value {
                    Value::Number(n) => *n != 0.,
                    Value::Symbol(s) => s.eq_ignore_ascii_case("true"),
                    _ => return Err(format!("invalid isGrenade for {name}")),
                };
                g.fields.put(data, "isGrenade", Num(flag as u8 as f32));
            }
            g.world.pickups.data.push(data);
            g.world.mission.push(FIRST + models.len() as u32);
            entries.push(Entry {
                action,
                name,
                radius: *radius as f32,
            });
            let position =
                crate::interior::vector(field(body, "position")?).map_err(|e| e.to_string())?;
            let [x, y, z] = position;
            g.world
                .positions
                .insert(FIRST + models.len() as u32, V(x, y, z));
            models.push(Shape {
                file: file.to_lowercase(),
                position,
                rotation: crate::shape::mission_rotation(field(body, "rotation")?)
                    .map_err(|e| e.to_string())?,
                scale: crate::interior::vector(field(body, "scale")?).map_err(|e| e.to_string())?,
            });
        }
        g.world.pickups.hidden = vec![false; models.len()];
        let sound = StateSound::read(defs, "RepairPatchSound", 0, crate::combat::Weapon::Disc)?;
        let clip = inv
            .message_audio
            .get(&sound.path[6..])
            .and_then(|v| v.samples())
            .ok_or("missing patch audio")?
            .to_vec();
        let patch = Sound { clip, sound };
        let sound = StateSound::read(defs, "ItemPickupSound", 0, Weapon::Disc)?;
        let clip = crate::audio::playable(inv.asset(&sound.path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
            .into_owned();
        Ok(Self {
            models,
            entries,
            patch,
            item: Sound { clip, sound },
        })
    }
}
impl Sound {
    pub fn audio(&self, offset: V, right: V) -> Option<(&[u8], [f32; 2])> {
        let gain = self.sound.gain(offset.length());
        (gain > 0.).then_some((&self.clip, [gain, crate::combat::stereo_pan(offset, right)]))
    }
}
impl Pickups {
    pub fn audio(&self, offset: V, right: V) -> Option<(&[u8], [f32; 2])> {
        self.patch.audio(offset, right)
    }
    pub fn step(
        &self,
        g: &mut Match,
        c: &mut Combat,
        actors: &[(u32, crate::targets::Actor)],
        world: &crate::collision::World,
        think: bool,
    ) -> Result<(), String> {
        let Some(&(_, first)) = actors.first() else {
            return Err("missing pickup actor".into());
        };
        g.world.avatars.get_mut(&PLAYER).unwrap().damage_level =
            (c.settings.tuning.armour.health - c.status.health).max(0.);
        for (slot, &(body, actor)) in actors.iter().enumerate() {
            g.world.avatars.get_mut(&body).unwrap().damage_level =
                c.range.damage_fraction(slot) * c.settings.damage.profiles[actor.armour].health;
        }
        if think {
            g.world.pickups.blocked.clear();
        }
        for (i, entry) in self.entries.iter().enumerate() {
            if g.world.pickups.hidden[i] {
                continue;
            }
            let id = FIRST + i as u32;
            let point = g.world.positions[&id];
            let contacts =
                std::iter::once((0, (PLAYER, first))).chain(actors.iter().copied().enumerate());
            for (slot, (body, actor)) in contacts {
                let from = g.world.positions[&body];
                let delta = point - from;
                if think
                    && body != PLAYER
                    && world.obstructed(
                        from,
                        delta,
                        crate::collision::TERRAIN | crate::collision::INTERIOR,
                    )
                {
                    g.world.pickups.blocked.push((from, point));
                }
                let human = body == PLAYER;
                if (if human {
                    g.world.dead || c.status.health <= 0.
                } else {
                    g.world.avatars[&body].dead
                }) || delta.length() > entry.radius
                    || world.cast(from, delta).is_some()
                {
                    continue;
                }
                let (callback, weapon) = match entry.action {
                    ActionKind::Patch => ("RepairPatch::onCollision", None),
                    ActionKind::Ammo(w) => ("Ammo::onCollision", Some(w)),
                    ActionKind::Hand => ("HandInventory::onCollision", None),
                    ActionKind::Gear(gear) => {
                        gear.contact(g, c, body, id, slot, actor)?;
                        if g.world.pickups.hidden[i] {
                            break;
                        }
                        continue;
                    }
                };
                let data = g.world.pickups.data[i];
                let key = format!("inv[{}]", entry.name);
                let (gun, initial) = c.range.equipment(slot);
                // HandInventory checks the whole grenade family, including ammunition spent since spawn.
                if human && matches!(entry.action, ActionKind::Hand) {
                    for (item, count) in &c.stock.items {
                        g.fields
                            .put(body, &format!("inv[{item}]"), Num(*count as f32));
                    }
                }
                let current = match weapon {
                    Some(w) if human => Some(c.ammo[w as usize]),
                    Some(w) if w == gun => c.runner_ammo(slot).or(initial),
                    _ => None,
                };
                if let Some(n) = current {
                    g.fields.put(body, &key, Num(n as f32));
                }
                if human {
                    for (item, pack) in crate::settings::purchase::PACKS {
                        g.fields.put(
                            body,
                            &format!("inv[{item}]"),
                            Num((Some(pack) == c.worn_pack) as u8 as f32),
                        );
                    }
                }
                g.world.pickups.checking_pack = true;
                let result = g.run(callback, &[Object(data), Object(id), Object(body)]);
                g.world.pickups.checking_pack = false;
                result?;
                if g.world.pickups.hidden[i] {
                    if !matches!(entry.action, ActionKind::Patch) {
                        let n = g.number(body, &key)? as u32;
                        match weapon {
                            Some(w) if human => {
                                c.ammo[w as usize] = n;
                                if !c.unarmed && c.status.weapon == w {
                                    c.status.ammo = n;
                                }
                                c.sync_hud_ammo();
                            }
                            Some(w) if gun == w => c.set_runner_ammo(slot, n),
                            None if human => {
                                let mut stock = c.stock.clone();
                                stock.items.insert(entry.name.clone(), n);
                                c.sync_stock(stock);
                            }
                            _ => {}
                        }
                    }
                    break;
                }
            }
        }
        c.queue_patch(std::mem::take(
            &mut g.world.avatars.get_mut(&PLAYER).unwrap().pending_repair,
        ));
        for (slot, &(body, actor)) in actors.iter().enumerate() {
            let avatar = g.world.avatars.get_mut(&body).unwrap();
            if avatar.dead {
                avatar.pending_repair = 0.;
            }
            if avatar.pending_repair > 0. {
                let profile = c.settings.damage.profiles[actor.armour];
                let rate = profile.movement.ok_or("missing bot armour")?.repair_rate;
                let step = avatar
                    .pending_repair
                    .min(rate * crate::movement::DT / crate::movement::ENERGY_INTERVAL);
                c.range.repair(&c.settings.damage, slot, step);
                avatar.pending_repair =
                    (avatar.pending_repair - step).min((avatar.damage_level - step).max(0.));
            }
        }
        Ok(())
    }
}
