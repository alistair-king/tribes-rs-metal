//! Stage the equipment operations requested by Armor::applyConcussion.
use super::{Combat, Weapon, TARGET_WEAPONS};
use crate::script::{
    runtime::{Fields, Native, Program, Val},
    Definitions,
};
const PLAYER: u32 = 2;
const CLIENT: u32 = 3;
const IMAGE: u32 = 6;
const ITEM: u32 = 100;
pub(super) fn link(defs: &Definitions) -> Result<Program, String> {
    Program::named_scene(
        defs,
        "Armor::applyConcussion",
        &Weapon::ALL.map(|w| (ITEM + w as u32, w.item())),
        &[(PLAYER, "Player")],
        &[("Game", 4, "DMGame DefaultGame")],
        &[
            ".throwpack",
            ".throwitem",
            ".getinventory",
            ".setweaponshuditem",
        ],
    )
}
struct Inventory<'a> {
    weapons: &'a [Weapon],
    mounted: Option<Weapon>,
    seed: u32,

    thrown: Option<Weapon>,
    pack: bool,
}
impl Inventory<'_> {
    fn item(&self) -> Result<u32, String> {
        Ok(ITEM + self.mounted.or(self.thrown).ok_or("no concussion image")? as u32)
    }
}
impl Native for Inventory<'_> {
    fn named_receiver(&self, name: &str) -> Option<u32> {
        Weapon::from_item(name)
            .filter(|w| self.weapons.contains(w))
            .map(|w| ITEM + w as u32)
    }
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "armor" | "beacon" | "grenade" => Ok(Val::Text(key.into())),
            k if k.starts_with("$ammoincrement[") => Ok(Val::Empty),
            _ => Err(format!("unknown concussion global {key}")),
        }
    }
    fn field(&self, object: &Val, key: &str) -> Result<Val, String> {
        match (object, key) {
            (Val::Object(PLAYER), "station") => Ok(Val::Empty),
            (Val::Object(1), "classname") => Ok(Val::Text("Armor".into())),
            (Val::Object(IMAGE), "item") => Ok(Val::Object(self.item()?)),
            _ => Err(format!("unknown concussion field {object:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "getrandom", []) => {
                return Ok(crate::script::runtime::random_unit(&mut self.seed));
            }
            (Some(PLAYER), "getinventory", [Text(item)]) => {
                return Ok(Num(u8::from(
                    Weapon::from_item(item).is_some_and(|w| self.weapons.contains(&w)),
                ) as f32))
            }
            (Some(PLAYER), "getobjectmount" | "ismounted", []) => return Ok(Num(0.)),
            (Some(PLAYER), "getdatablock", []) => return Ok(Object(1)),
            (Some(PLAYER), "getstate", []) => return Ok(Text("Move".into())),
            (Some(PLAYER), "mountimage", [Object(i), Num(0.)]) => {
                self.mounted = Some(
                    self.weapons
                        .iter()
                        .copied()
                        .find(|w| IMAGE + *w as u32 == *i)
                        .ok_or("invalid concussion selection")?,
                );
            }
            (Some(PLAYER), "getmountslot", [Object(i)]) => {
                return Ok(Num(
                    if self.mounted.is_some_and(|w| IMAGE + w as u32 == *i) {
                        0.
                    } else {
                        -1.
                    },
                ))
            }
            (Some(PLAYER), "unmountimage", [Num(0.)]) => self.mounted = None,
            (Some(1), "oninventory", [Object(_), Num(0.)]) => {}
            (Some(CLIENT), "setweaponshuditem", [Text(_), Num(0.), Num(1.)]) => {}
            (Some(PLAYER), "getmountedimage", [Num(0.)]) => {
                return Ok(if self.mounted.is_some() {
                    Object(IMAGE)
                } else {
                    Empty
                });
            }
            (None, "isobject", [Empty]) => return Ok(Num(0.)),
            (None, "isobject", [Object(i)]) if *i == self.item()? => return Ok(Num(1.)),
            (Some(i), "getname", []) if i >= ITEM => {
                return Ok(Text(
                    self.weapons
                        .iter()
                        .find(|w| ITEM + **w as u32 == i)
                        .ok_or("unknown item")?
                        .item()
                        .into(),
                ))
            }
            (Some(PLAYER), "getinventory", [Object(i)]) if *i == self.item()? => {
                return Ok(Num(1.))
            }
            (Some(PLAYER), "throwitem", [Object(i)]) if *i == self.item()? => {
                self.thrown = self.mounted
            }
            (Some(CLIENT), "setweaponshuditem", [Empty, Num(0.), Num(0.)])
                if self.mounted.is_none() => {}
            (Some(CLIENT), "setweaponshuditem", [Object(i), Num(0.), Num(0.)])
                if self.thrown.is_some_and(|w| ITEM + w as u32 == *i) => {}
            (Some(PLAYER), "throwpack", []) => self.pack = true,
            _ => {
                return Err(format!(
                    "unsupported concussion call {id:?}.{name} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}
impl Combat {
    pub(super) fn concuss(
        &mut self,
        index: Option<usize>,
        dist: f32,
        radius: f32,
        own: bool,
    ) -> Result<(), String> {
        use Val::*;
        let scripts = self
            .settings
            .hand_key
            .as_ref()
            .ok_or("missing concussion program")?;
        let gun = index
            .filter(|&i| !self.range.disarmed[i])
            .and_then(|i| self.range.shooter(i))
            .map(|(kind, _, _)| TARGET_WEAPONS[kind]);
        let (weapons, mounted) = if index.is_some() {
            (gun.as_slice(), gun)
        } else {
            (
                self.weapons.as_slice(),
                (!self.unarmed).then_some(self.status.weapon),
            )
        };
        let mut inv = Inventory {
            weapons,
            mounted,
            seed: self.seed,

            thrown: None,
            pack: false,
        };
        let mut fields = Fields::default();
        fields.put(PLAYER, "client", Object(CLIENT));
        fields.put(PLAYER, "weaponSlotCount", Num(weapons.len() as f32));
        fields.put(
            PLAYER,
            "weaponCount",
            Num(weapons.iter().filter(|&&w| w != Weapon::Targeter).count() as f32),
        );
        for (i, w) in weapons.iter().enumerate() {
            fields.put(PLAYER, &format!("weaponSlot[{i}]"), Text(w.item().into()));
            fields.put(ITEM + *w as u32, "className", Text("Weapon".into()));
            fields.put(ITEM + *w as u32, "image", Object(IMAGE + *w as u32));
            fields.put(
                PLAYER,
                &format!("inv[{}]", w.item().to_ascii_lowercase()),
                Num(1.),
            );
        }
        scripts.concussion.run(
            &mut inv,
            &mut fields,
            &[
                Object(1),
                Num(dist),
                Num(radius),
                Object(if own { PLAYER } else { 5 }),
                Object(PLAYER),
            ],
        )?;
        let mut order = vec![];
        if let Some(w) = inv.thrown {
            let n = fields
                .get(PLAYER, "weaponSlotCount")
                .ok_or("missing weapon count")?
                .number()?;
            if n + 1. != weapons.len() as f32
                || fields
                    .get(PLAYER, &format!("inv[{}]", w.item()))
                    .is_none_or(Val::truth)
            {
                return Err("invalid weapon decrement".into());
            }
            for i in 0..n as usize {
                let name = fields
                    .get(PLAYER, &format!("weaponSlot[{i}]"))
                    .ok_or("missing slot")?
                    .text()?;
                let item = Weapon::from_item(&name).ok_or("unknown weapon")?;
                if item == w || !weapons.contains(&item) || order.contains(&item) {
                    return Err("invalid remaining weapon".into());
                }
                order.push(item);
            }

            let mut input = self.grenades.throw_input;
            if let Some(i) = index {
                let (profile, _, velocity) = self.range.shooter(i).ok_or("missing thrower")?;
                input.size = self.settings.damage.profiles[profile].size;
                input.feet =
                    self.range.orientation(i).0 - crate::collision::UP * (input.size.2 * 0.5);
                input.velocity = velocity;
                input.aim = self.range.eye_direction(i);
            }
            input.seed = inv.seed;
            let rules = self
                .settings
                .toss
                .as_ref()
                .and_then(|t| t.weapons.as_ref())
                .ok_or("missing weapon throw scripts")?;
            let mut launch = rules.launch(w, input)?;
            inv.seed = launch.seed;
            // The collision timeout only applies to the original thrower.
            launch.timeout &= index.is_none();
            self.grenades.loose.push((w, launch));
        }
        self.seed = inv.seed;
        if let Some(i) = index {
            if inv.thrown.is_some() {
                self.range.disarmed[i] = true;
                self.gunners[i] = None;
            }
        } else {
            self.grenades.drop_pack |= inv.pack;
            if inv.thrown.is_some() {
                let equipped = inv.mounted;
                self.weapons = order;
                self.pending = None;
                self.stop_elf();
                self.stop_targeter();
                if let Some(next) = equipped {
                    self.mount_weapon(next);
                } else {
                    self.unarmed = true;
                    self.release_trigger();
                    self.tracking.clear_lock();
                    if self.image.spin > 0. {
                        self.status.events |= super::SPIN_DOWN;
                    }
                    self.image.spin = 0.;
                    self.status.ammo = 0;
                    self.status.cooldown = 0.;
                    self.sync_weapon_hud(false);
                }
                self.exchange_weapon_hud(None);
            }
        }
        Ok(())
    }
}

#[test]
fn equipment_selection_is_staged_and_rejects_missing_items() {
    use Val::*;
    let mut inv = Inventory {
        weapons: &[Weapon::Chain, Weapon::Disc],
        mounted: Some(Weapon::Disc),
        seed: 1,
        thrown: None,
        pack: false,
    };
    let mount = |w: Weapon| [Object(IMAGE + w as u32), Num(0.)];
    inv.call(Some(PLAYER), "mountimage", &mount(Weapon::Chain))
        .unwrap();
    assert_eq!(inv.mounted, Some(Weapon::Chain));
    assert!(inv
        .call(Some(PLAYER), "mountimage", &mount(Weapon::Mortar))
        .is_err());
    assert_eq!(inv.mounted, Some(Weapon::Chain));
}
