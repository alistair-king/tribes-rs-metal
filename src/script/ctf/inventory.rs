//! Bridge mission inventory objects to the same pads and power grid as the player.
use super::*;
#[derive(Clone, Default)]
pub(super) struct Pad {
    pub trigger: V,
    pub powered: bool,
    pub disabled: bool,
}
impl Host {
    pub(super) fn sync_stations(
        &mut self,
        stations: &crate::station::Stations,
        config: &crate::station::Config,
    ) {
        for (&id, pad) in &mut self.stations {
            if let Some((trigger, powered, disabled)) =
                stations.ai_pad(config, self.models[&id].position)
            {
                *pad = Pad {
                    trigger,
                    powered,
                    disabled,
                };
            }
        }
    }
}

pub(super) const SIZES: [&str; 3] = ["Light", "Medium", "Heavy"];
pub(super) const SUIT: u32 = 10;
pub(super) const AMMO: u32 = 13;

pub(super) fn init(defs: &Definitions, f: &mut Fields) -> Result<(), String> {
    Program::load(defs, "ctfInventoryHud")?.run(&mut EquipmentTable, f, &[])?;
    equipment_table(defs, f)?;
    armor_limits(defs, f)
}
pub(in crate::script) struct EquipmentTable;
impl Native for EquipmentTable {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        if name.starts_with('$') {
            return Err(format!("unexpected AI equipment variable {name}"));
        }
        Ok(Text(name.into()))
    }
}

pub(in crate::script) fn equipment_table(defs: &Definitions, f: &mut Fields) -> Result<(), String> {
    Program::objects(defs, "ctfEquipment", &[])?.run_with_budget(
        &mut EquipmentTable,
        f,
        &[],
        40000,
    )?;
    Ok(())
}
fn armor_limits(defs: &Definitions, f: &mut Fields) -> Result<(), String> {
    for (i, armor) in [
        "LightMaleHumanArmor",
        "MediumMaleHumanArmor",
        "HeavyMaleHumanArmor",
        "AmmoPack",
    ]
    .into_iter()
    .enumerate()
    {
        let mut current = Some(armor.to_ascii_lowercase());
        let mut seen = std::collections::BTreeSet::new();
        while let Some(name) = current {
            if !seen.insert(name.clone()) {
                return Err(format!("cyclic AI inventory datablock {name}"));
            }
            let block = defs
                .survey
                .blocks
                .get(&name)
                .and_then(|v| v.first())
                .ok_or_else(|| format!("missing AI inventory datablock {name}"))?;
            for (key, val) in &block.fields {
                let id = SUIT + i as u32;
                if key.starts_with("max[") && f.get(id, key).is_none() {
                    if let super::super::Value::Number(n) = val {
                        f.put(id, key, Num(*n as f32));
                        if id == SUIT {
                            f.put(ARMOUR, key, Num(*n as f32));
                        }
                    }
                }
            }
            current = block.parent.as_ref().map(|n| n.to_ascii_lowercase());
        }
    }
    Ok(())
}

pub(super) fn pack(fields: &Fields, body: u32) -> Option<crate::settings::Pack> {
    let Text(item) = fields.get(body, "selectedPack")? else {
        return None;
    };
    crate::settings::purchase::PACKS
        .into_iter()
        .find_map(|(name, pack)| name.eq_ignore_ascii_case(item).then_some(pack))
}

pub(super) const SLOTS: [(&str, &str); 2] = [
    ("selectedWeapon", "$WeaponSlot"),
    ("selectedPack", "$BackpackSlot"),
];
pub(super) fn mount_key(fields: &Fields, slot: &Val) -> Option<&'static str> {
    SLOTS
        .into_iter()
        .find_map(|(key, name)| (fields.global_value(name) == Some(slot)).then_some(key))
}

// ItemData subclasses share the callback tables but retain the original object ID.
const CLASSES: [&str; 4] = ["Weapon", "Ammo", "Pack", "HandInventory"];
const FIRST_CLASS: u32 = 9002;
pub(super) fn class(name: &str) -> Option<u32> {
    CLASSES
        .iter()
        .position(|n| n.eq_ignore_ascii_case(name))
        .map(|i| i as u32 + FIRST_CLASS)
}
pub(super) fn link(
    defs: &Definitions,
    name: &str,
    extra: &[(&str, u32, &str)],
) -> Result<Program, String> {
    let mut classes = vec![
        ("", PLAYER, "ShapeBase"),
        ("Game", GAME, "CTFGame DefaultGame"),
    ];
    classes.extend(
        CLASSES
            .iter()
            .enumerate()
            .map(|(i, name)| ("", FIRST_CLASS + i as u32, *name)),
    );
    classes.extend_from_slice(extra);
    Program::objects(defs, name, &classes)
}
const FIRST_ITEM: u32 = 20000;
#[derive(Clone, Default)]
pub(in crate::script) struct Items {
    names: Vec<String>,
    fields: BTreeMap<(String, String), Val>,
}
impl Items {
    pub fn load(defs: &Definitions, f: &mut Fields) -> Result<Self, String> {
        use crate::script::Value;
        let mut items = Self::default();
        let Some(Value::Number(slot)) = defs.globals.get("$weaponslot") else {
            return Err("missing weapon slot".into());
        };
        f.global("$WeaponSlot", Num(*slot as f32));
        f.global(
            "$BackpackSlot",
            Num(crate::settings::pack::backpack_slot(defs)?),
        );
        for (name, blocks) in &defs.survey.blocks {
            if !blocks.iter().any(|b| {
                matches!(
                    b.class.to_ascii_lowercase().as_str(),
                    "itemdata" | "shapebaseimagedata"
                )
            }) {
                continue;
            }
            items.names.push(name.clone());
            for key in ["classname", "image", "ammo", "item"] {
                if let Some(Value::Text(v) | Value::Symbol(v)) =
                    defs.survey.optional_field(name, key)?
                {
                    items
                        .fields
                        .insert((name.clone(), key.into()), Text(v.clone()));
                }
            }
        }
        if FIRST_ITEM + items.names.len() as u32 >= ai::FIRST {
            return Err("too many inventory items".into());
        }
        Ok(items)
    }
    pub fn weapon(
        &self,
        fields: &Fields,
        body: u32,
    ) -> Result<Option<(crate::combat::Weapon, u32)>, String> {
        let Some(Text(item)) = fields.get(body, "selectedWeapon") else {
            return Ok(None);
        };
        let Some(weapon) = crate::combat::Weapon::from_item(item) else {
            return Ok(None);
        };
        let Text(image) = self.field(item, "image") else {
            return Err(format!("missing weapon image for {item}"));
        };
        let rounds = match self.field(&image, "ammo") {
            Text(ammo) => fields
                .get(body, &format!("inv[{ammo}]"))
                .unwrap_or(&Empty)
                .number()? as u32,
            _ => 0,
        };
        Ok(Some((weapon, rounds)))
    }
    pub fn image(&self, item: &Val) -> Option<Val> {
        let Text(name) = item else { return None };
        let Text(image) = self.field(name, "image") else {
            return None;
        };
        self.id(&image).map(Object)
    }
    pub fn name(&self, id: u32) -> Option<&str> {
        self.names
            .get(id.checked_sub(FIRST_ITEM)? as usize)
            .map(String::as_str)
    }
    pub fn id(&self, name: &str) -> Option<u32> {
        self.names
            .binary_search(&name.to_ascii_lowercase())
            .ok()
            .map(|i| FIRST_ITEM + i as u32)
    }
    pub fn field(&self, item: &str, key: &str) -> Val {
        self.fields
            .get(&(item.to_ascii_lowercase(), key.into()))
            .cloned()
            .unwrap_or(Empty)
    }
}

#[cfg(test)]
pub(super) fn check_cycle(
    defs: &Definitions,
    mut host: Host,
    mut fields: Fields,
) -> Result<(), String> {
    let link = |name| link(defs, name, &[]);
    fields.put(BODY, "client", Object(PEER));
    let set = link("ShapeBase::setInventory")?;
    let cycle = link("ShapeBase::cycleWeapon")?;
    let clear = link("ShapeBase::clearInventory")?;
    let get = link("ShapeBase::getInventory")?;
    set.forward(
        &mut host,
        &mut fields,
        &[Object(BODY), Text("AmmoPack".into()), Num(1.)],
    )?;
    assert_eq!(pack(&fields, BODY), Some(crate::settings::Pack::Ammo));
    assert_eq!(
        get.run(&mut host, &mut fields, &[Object(BODY), Object(AMMO)])?,
        Some(Num(1.))
    );
    let selected = |f: &Fields| f.get(BODY, "selectedWeapon").cloned();
    for _ in 0..2 {
        clear.run(&mut host, &mut fields, &[Object(BODY)])?;
        assert!(!matches!(selected(&fields), Some(Text(_))));
        assert!(!fields.get(BODY, "inv[AmmoPack]").is_some_and(Val::truth));
        assert_eq!(pack(&fields, BODY), None);
        for item in ["Disc", "TargetingLaser", "Chaingun", "ChaingunAmmo"] {
            set.forward(
                &mut host,
                &mut fields,
                &[Object(BODY), Text(item.into()), Num(999.)],
            )?;
        }
        assert_eq!(fields.get(BODY, "weaponSlotCount"), Some(&Num(3.)));
        assert_eq!(fields.get(BODY, "inv[disc]"), Some(&Num(1.)));
        cycle.forward(&mut host, &mut fields, &[Object(BODY)])?;
        assert_eq!(selected(&fields), Some(Text("chaingun".into())));
        set.forward(
            &mut host,
            &mut fields,
            &[Object(BODY), Text("DiscAmmo".into()), Num(1.)],
        )?;
        cycle.forward(&mut host, &mut fields, &[Object(BODY), Text("prev".into())])?;
        assert_eq!(selected(&fields), Some(Text("disc".into())));
        let slot = fields.global_value("$WeaponSlot").unwrap().text()?;
        for amount in [0., 1.] {
            set.forward(
                &mut host,
                &mut fields,
                &[Object(BODY), Text("DiscAmmo".into()), Num(amount)],
            )?;
            assert_eq!(
                fields
                    .get(BODY, &format!("imageAmmo[{slot}]"))
                    .map(Val::truth),
                Some(amount > 0.)
            );
        }
        cycle.forward(&mut host, &mut fields, &[Object(BODY)])?;
        assert_eq!(selected(&fields), Some(Text("chaingun".into())));
    }
    let choose = link("AIChooseEngageWeapon")?;
    for body in [PLAYER, BODY] {
        fields.put(body, "getTransform", Text("0 0 0".into()));
        fields.put(body, "getEnergyPercent", Num(1.));
        fields.put(body, "getDamagePercent", Num(0.));
    }
    for (distance, speed, item, projectile) in [
        (10., 0., "chaingun", "ChaingunBullet"),
        (20., 0., "disc", "DiscProjectile"),
        (20., 20., "chaingun", "ChaingunBullet"),
        (100., 20., "disc", "DiscProjectile"),
        (10., 0., "chaingun", "ChaingunBullet"),
    ] {
        host.velocity = V(speed, 0., 0.);
        choose.run(
            &mut host,
            &mut fields,
            &[
                Object(PEER),
                Object(CLIENT),
                Num(distance),
                Text("true".into()),
                Text("outdoors".into()),
            ],
        )?;
        assert_eq!(selected(&fields), Some(Text(item.into())));
        assert_eq!(
            fields.get(PEER, "weaponProjectile"),
            Some(&Text(projectile.into()))
        );
    }
    // Replace only the permission callback in a private test program.
    let mut denied = Definitions::default();
    denied.functions.clone_from(&defs.functions);
    denied.functions.remove("defaultgame::weapononuse");
    denied.callbacks("function DefaultGame::WeaponOnUse(%game,%data,%obj) { return false; }")?;
    let blocked = super::inventory::link(&denied, "ShapeBase::use", &[])?;
    blocked.run(&mut host, &mut fields, &[Object(BODY), Text("Disc".into())])?;
    assert_eq!(selected(&fields), Some(Text("chaingun".into())));
    link("ShapeBase::use")?.run(&mut host, &mut fields, &[Object(BODY), Text("Disc".into())])?;
    assert_eq!(selected(&fields), Some(Text("disc".into())));
    Ok(())
}

pub(super) struct Engagement {
    choose: Program,
    object: Program,
    pub(super) set: Program,
}
impl Engagement {
    pub fn new(defs: &Definitions) -> Result<Self, String> {
        Ok(Self {
            choose: link(defs, "AIChooseEngageWeapon", &[])?,
            object: link(defs, "AIChooseObjectWeapon", &[])?,
            set: link(defs, "ShapeBase::setInventory", &[])?,
        })
    }
    pub fn observe(
        &self,
        h: &mut Host,
        f: &mut Fields,
        c: &crate::combat::Combat,
    ) -> Result<(), String> {
        let armor = &c.settings.tuning.armour;
        f.put(PLAYER, "getEnergyPercent", Num(c.energy / armor.capacity));
        f.put(
            PLAYER,
            "getDamagePercent",
            Num(1. - c.status.health / armor.health),
        );
        f.put(
            PLAYER,
            "getTransform",
            crate::script::runtime::vector_text(h.center - V(0., 0., c.player_size().2 * 0.5)),
        );
        // A shooter's target may appear later in the roster.
        for (i, peer) in h.actors.iter().enumerate() {
            let actor = peer.state;
            let body = BODY + i as u32;
            f.put(body, "getEnergyPercent", Num(c.range.energy_fraction(i)));
            f.put(body, "getDamagePercent", Num(c.range.damage_fraction(i)));
            f.put(
                body,
                "getTransform",
                crate::script::runtime::vector_text(actor.center - V(0., 0., actor.half.2)),
            );
        }
        for i in 0..h.actors.len() {
            let actor = h.actors[i].state;
            if actor.death.is_some() || c.range.disarmed[i] || h.actors[i].purchased {
                continue;
            }
            let (gun, Some(_)) = c.range.equipment(i) else {
                continue;
            };
            let body = BODY + i as u32;
            if let (Some(rounds), Text(ammo)) =
                (c.runner_ammo(i), h.items.field(gun.image(), "ammo"))
            {
                if f.get(body, &format!("inv[{ammo}]")) != Some(&Num(rounds as f32)) {
                    self.set
                        .forward(h, f, &[Object(body), Text(ammo), Num(rounds as f32)])?;
                }
            }
        }
        Ok(())
    }
    pub fn update(
        &self,
        h: &mut Host,
        f: &mut Fields,
        c: &crate::combat::Combat,
        ms: u32,
    ) -> Result<(), String> {
        // Practice return fire uses the scripted target. The cadence
        // and availability of jet energy are offline engine approximations.
        if !c.range.armed || h.dead || h.actors.is_empty() {
            return Ok(());
        }
        h.ai.engagement_ms = h.ai.engagement_ms.saturating_add(ms);
        if h.ai.engagement_ms < ai::POLL_MS {
            return Ok(());
        }
        h.ai.engagement_ms %= ai::POLL_MS;
        for i in 0..h.actors.len() {
            let actor = h.actors[i].state;
            if actor.death.is_some() || c.range.disarmed[i] || h.actors[i].purchased {
                continue;
            }
            let (gun, Some(_)) = c.range.equipment(i) else {
                continue;
            };
            let body = BODY + i as u32;
            let (target, position) = match h.ai.aim(PEER + i as u32, f) {
                crate::targets::AimTarget::Mine(serial) => {
                    let id = ai::MINE + serial;
                    (id, h.ai.mines[&id])
                }
                crate::targets::AimTarget::Hold => continue,
                crate::targets::AimTarget::Local if actor.team as u32 != h.team => {
                    (CLIENT, h.center)
                }
                crate::targets::AimTarget::Peer(j) => {
                    let Some(other) = h.actors.get(j) else {
                        continue;
                    };
                    if other.state.team == actor.team || other.state.death.is_some() {
                        continue;
                    }
                    (PEER + j as u32, other.state.center)
                }
                _ => continue,
            };
            // AIChooseEngageWeapon currently tests water when choosing a gun.
            let environment = if c.water.submerged(actor.center) {
                "water"
            } else {
                "outdoors"
            };
            let distance = (actor.center - position).length();
            let mut args = vec![Object(PEER + i as u32), Object(target), Num(distance)];
            let choose = if h.ai.mines.contains_key(&target) {
                args.push(Text("Destroy".into()));
                &self.object
            } else {
                &self.choose
            };
            args.extend([
                Text((!c.range.jetting(i)).to_string()),
                Text(environment.into()),
            ]);
            choose.run(h, f, &args)?;
            h.actors[i].switched = h
                .items
                .weapon(f, body)?
                .is_some_and(|(next, _)| next != gun);
        }
        Ok(())
    }
}
