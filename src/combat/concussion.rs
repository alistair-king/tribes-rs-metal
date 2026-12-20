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
    Program::objects_with_deferred(
        defs,
        "Armor::applyConcussion",
        &[("Game", 4, "DMGame DefaultGame"), ("", PLAYER, "ShapeBase")],
        &[
            ".use",
            ".throwpack",
            ".throwitem",
            ".getinventory",
            ".decinventory",
            ".setweaponshuditem",
        ],
    )
}
struct Inventory<'a> {
    weapons: &'a [Weapon],
    mounted: Option<Weapon>,
    seed: u32,
    lost: Option<Weapon>,
    thrown: Option<Weapon>,
    pack: bool,
}
impl Inventory<'_> {
    fn item(&self) -> Result<u32, String> {
        Ok(ITEM + self.mounted.ok_or("no concussion image")? as u32)
    }
}
impl Native for Inventory<'_> {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            k if k.starts_with("$ammoincrement[") => Ok(Val::Empty),
            _ => Err(format!("unknown concussion global {key}")),
        }
    }
    fn field(&self, object: &Val, key: &str) -> Result<Val, String> {
        match (object, key) {
            (Val::Object(IMAGE), "item") => Ok(Val::Object(self.item()?)),
            _ => Err(format!("unknown concussion field {object:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "getrandom", []) => {
                self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                return Ok(Num((self.seed >> 8) as f32 / 16777216.));
            }
            (Some(PLAYER), "getinventory", [Text(item)]) => {
                return Ok(Num(u8::from(
                    Weapon::from_item(item).is_some_and(|w| self.weapons.contains(&w)),
                ) as f32))
            }
            (Some(PLAYER), "use", [Text(item)]) => {
                self.mounted = Some(
                    Weapon::from_item(item)
                        .filter(|w| self.weapons.contains(w))
                        .ok_or("invalid concussion selection")?,
                )
            }
            (Some(PLAYER), "getmountedimage", [Num(0.)]) => {
                return Ok(if self.mounted.is_some() {
                    Object(IMAGE)
                } else {
                    Empty
                });
            }
            (None, "isobject", [Empty]) => return Ok(Num(0.)),
            (None, "isobject", [Object(i)]) if *i == self.item()? => return Ok(Num(1.)),
            (Some(i), "getname", []) if i == self.item()? => {
                return Ok(Text(self.mounted.unwrap().item().into()))
            }
            (Some(PLAYER), "getinventory", [Object(i)]) if *i == self.item()? => {
                return Ok(Num(1.))
            }
            (Some(PLAYER), "throwitem", [Object(i)]) if *i == self.item()? => {
                self.thrown = self.mounted
            }
            (Some(PLAYER), "decinventory", [Object(i), Num(1.)]) if *i == self.item()? => {
                self.lost = self.mounted
            }
            (Some(CLIENT), "setweaponshuditem", [Object(i), Num(0.), Num(0.)])
                if *i == self.item()? => {}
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
            (self.weapons.as_slice(), Some(self.status.weapon))
        };
        let mut inv = Inventory {
            weapons,
            mounted,
            seed: self.seed,
            lost: None,
            thrown: None,
            pack: false,
        };
        let mut fields = Fields::default();
        fields.put(PLAYER, "client", Object(CLIENT));
        for w in weapons {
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
        if let Some(w) = inv
            .thrown
            .filter(|w| Some(*w) == inv.lost && (index.is_some() || weapons.len() > 1))
        {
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
            if inv.lost.is_some() {
                self.range.disarmed[i] = true;
                self.gunners[i] = None;
            }
        } else {
            self.grenades.drop_pack |= inv.pack;
            if let Some(lost) = inv.lost {
                if let Some(next) = self.weapons.iter().copied().find(|w| *w != lost) {
                    self.weapons.retain(|&w| w != lost);
                    if self.pending == Some(lost) {
                        self.pending = None;
                    }
                    if self.status.weapon == lost {
                        self.mount_weapon(next);
                    }
                    self.exchange_weapon_hud(None);
                }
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
        lost: None,
        thrown: None,
        pack: false,
    };
    let program = Program::test(
        r#"(%p){%p.use("Chaingun");%i=%p.getMountedImage(0);%p.throwItem(%i.item);%p.decInventory(%i.item,1);%p.throwPack();}"#,
    );
    program
        .run(&mut inv, &mut Fields::default(), &[Object(PLAYER)])
        .unwrap();
    assert_eq!(inv.lost, Some(Weapon::Chain));
    assert_eq!(inv.thrown, inv.lost);
    assert!(inv.pack);
    assert!(inv
        .call(Some(PLAYER), "use", &[Text("Mortar".into())])
        .is_err());
}
