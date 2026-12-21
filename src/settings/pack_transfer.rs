//! Script-controlled throws and pickups for all carried packs.
//! Stage the item's physics requests and inventory fields until script return.
pub(crate) mod weapon;
use super::{ammo::bonus, pack::ITEMS, Data, Definitions, Pack, Weapon};
use crate::combat::WeaponTable;
use crate::{
    collision::V,
    script::runtime::{as_vector, Fields, Native, Program, Val},
};

use std::collections::BTreeMap;
pub(crate) type Contents = BTreeMap<String, i32>;
#[derive(Debug, Default, Clone)]
pub(crate) struct Stock {
    pub items: BTreeMap<String, u32>,
    pub mine: Option<String>,
}
const PLAYER: u32 = 1;
const GAME: u32 = 4;
const ARMOUR: u32 = 3;
// Contiguous IDs correspond to ITEMS, starting with AmmoPack.
const PACK: u32 = 32;
// The player and the loose item share the same inventory API. Keep the
// signed pack fields because the script distinguishes -1 from fresh stock.
const DROP: u32 = 5;
const CLIENT: u32 = 6;
const IMAGE: u32 = 7;

#[derive(Default, Clone, Copy)]
pub(crate) struct Contact {
    pub fixed: bool,
    pub profile: usize,
    pub feet: V,
    pub occupied: bool,
    pub charge: bool,
    pub mounted: bool,
    pub sensors: u32,
}
pub(crate) struct Pickup {
    pub stock: Stock,
    pub messages: Vec<Vec<Val>>,
    pub sensors: u32,
    pub play_sound: bool,
}
#[derive(Debug, Default)]
struct PackData {
    pickup_name: String,
    limits: [f32; 3],
    large: bool,
    sensors: f32,
}
#[derive(Debug)]
pub(crate) struct Transfer {
    throw: Program,
    slot: f32,
    collision: Program,
    packs: [PackData; ITEMS.len()],
    resources: Vec<String>,
    bonus: WeaponTable<u32>,
    extra: BTreeMap<String, ([u32; 3], u32)>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ThrowInput {
    pub seed: u32,
    pub feet: V,
    pub size: V,
    pub aim: V,
    pub velocity: V,
    pub sensors: u32,
}
#[derive(Default)]
struct Inventory<'a> {
    weapon: Option<Weapon>,
    input: ThrowInput,
    data: u32,
    contact: Contact,
    messages: Vec<Vec<Val>>,
    deleted: bool,
    respawn: bool,
    equipped: bool,
    slot: f32,
    yaw: Option<f32>,
    registered: bool,
    play_sound: bool,
    throw_sound: bool,
    position: Option<V>,
    impulse: V,
    timeout: bool,
    resources: &'a [String],
    fade: Option<(f32, f32)>,
    delete: Option<f32>,
}
const RESOURCE: u32 = 64;
impl Inventory<'_> {
    fn collected(&self) -> bool {
        if self.contact.fixed {
            self.respawn
        } else {
            self.deleted
        }
    }
}
impl Native for Inventory<'_> {
    fn create(
        &mut self,
        class: Val,
        mut fields: std::collections::BTreeMap<&str, Val>,
    ) -> Result<Val, String> {
        if class != Val::Text("item".into())
            || self.yaw.is_some()
            || fields.remove("datablock") != Some(Val::Object(self.data))
        {
            return Err("expected one loose item for the mounted pack".into());
        }
        let rotation = fields
            .remove("rotation")
            .ok_or("missing pack rotation")?
            .text()?;
        let mut words = rotation.split_whitespace();
        if !words.by_ref().take(3).eq(["0", "0", "1"]) || !fields.is_empty() {
            return Err("unsupported pack initializer".into());
        }
        let angle = words
            .next()
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|a| a.is_finite())
            .ok_or("invalid pack rotation")?;
        if words.next().is_some() {
            return Err("invalid pack rotation".into());
        }
        self.yaw = Some(angle.to_radians());
        Ok(Val::Object(DROP))
    }
    fn named_receiver(&self, name: &str) -> Option<u32> {
        if self
            .weapon
            .is_some_and(|w| name.eq_ignore_ascii_case(w.item()))
        {
            return Some(self.data);
        }
        self.resources
            .iter()
            .position(|r| r.eq_ignore_ascii_case(name))
            .map(|i| RESOURCE + i as u32)
    }
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "beacon" | "grenade" => Ok(Val::Text(key.into())),
            "ammopack" => Ok(Val::Object(PACK)),
            "$testcheats" => Ok(Val::Num(0.)),
            "mine" | "armor" | "itemthrowsound" | "pack" | "weapon" | "itempickupsound" => {
                Ok(Val::Text(key.into()))
            }
            "$currentmissiontype" => Ok(Val::Text("CTF".into())),
            k if k.starts_with("$ammoincrement[") => Ok(Val::Empty),
            k if k.starts_with("$invbanlist[") => Ok(Val::Empty),
            _ => Err(format!("unknown ammunition variable {key}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Val::Object(id), "notimeout") if *id == self.data => Ok(Val::Num(0.)),
            (Val::Text(_), "classname") => Ok(Val::Text("Ammo".into())),
            (Val::Object(PLAYER), "station") => Ok(Val::Empty),
            (Val::Object(PLAYER), k) if k.starts_with("weaponslot[") => Ok(Val::Empty),
            (Val::Object(PLAYER | DROP), k) if k.starts_with("inv[") => Ok(Val::Num(0.)),
            (Val::Object(ARMOUR | PACK), k) if k.starts_with("max[") => Ok(Val::Num(0.)),
            _ => Err(format!("unknown ammo field {obj:?}.{key}")),
        }
    }
    fn call_method(
        &mut self,
        id: u32,
        name: &str,
        args: &[Val],
        fields: &mut Fields,
    ) -> Result<Val, String> {
        use Val::*;
        if id == DROP && matches!(name, "getinventory" | "setinventory") {
            let Some(Text(item)) = args.first() else {
                return Err("missing ammo name".into());
            };
            let key = format!("inv[{item}]");
            let count = fields.get(id, &key).map_or(Ok(0.), Val::number)?;
            if name == "getinventory" {
                return Ok(Num(count));
            }
            let [_, Num(value)] = args else {
                return Err("missing ammo count".into());
            };
            if !value.is_finite() || value.fract() != 0. || !(0.0..=65535.).contains(value) {
                return Err(format!("invalid {item} amount"));
            }
            fields.put(id, &key, Num(*value));
            return Ok(Num(*value));
        }
        self.call(Some(id), name, args)
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (Some(CLIENT), "getcontrolobject", []) => return Ok(Object(PLAYER)),
            (None, "getrandom", []) => {
                self.input.seed = self
                    .input
                    .seed
                    .wrapping_mul(1664525)
                    .wrapping_add(1013904223);
                return Ok(Num(self.input.seed as f32 / u32::MAX as f32));
            }
            (None, "missioncleanup.add", [Object(DROP)])
                if self.yaw.is_some() && !self.registered =>
            {
                self.registered = true
            }
            (None, "isobject", [v]) => {
                return Ok(Num(u8::from(match v {
                    Object(id) => *id == self.data || *id == PACK,
                    Text(key) => self.named_receiver(key).is_some(),
                    _ => false,
                }) as f32))
            }
            (Some(id), "getname", []) if id >= RESOURCE => {
                return self
                    .resources
                    .get((id - RESOURCE) as usize)
                    .cloned()
                    .map(Text)
                    .ok_or("invalid ammo object".into())
            }
            (Some(id), "oninventory", _) if id == ARMOUR || id >= RESOURCE => {}
            (Some(PLAYER), "getdatablock", []) => return Ok(Object(ARMOUR)),
            (Some(PLAYER), "getclassname", []) => return Ok(Text("Player".into())),
            (Some(PLAYER), "getstate", []) => return Ok(Text("Move".into())),
            (Some(PLAYER), "geteyevector", []) => return Ok(Vector(self.input.aim)),
            (Some(PLAYER), "getvelocity", []) => return Ok(Vector(self.input.velocity)),
            (Some(PLAYER), "getworldbox", []) => {
                let V(x, y, z) = self.input.feet;
                let V(w, d, h) = self.input.size;
                return Ok(Text(format!(
                    "{} {} {z} {} {} {}",
                    x - w * 0.5,
                    y - d * 0.5,
                    x + w * 0.5,
                    y + d * 0.5,
                    z + h
                )));
            }
            (Some(DROP), "getdatablock", []) => return Ok(Object(self.data)),
            (Some(DROP), "settransform", [v]) => self.position = Some(as_vector(v)?),
            (Some(DROP), "applyimpulse", [at, impulse]) => {
                as_vector(at)?;
                self.impulse = self.impulse + as_vector(impulse)?;
            }
            (Some(DROP), "setcollisiontimeout", [Object(PLAYER)]) => self.timeout = true,
            (Some(PLAYER | DROP), "gettransform", []) => {
                let V(x, y, z) = if id == Some(DROP) {
                    self.position.ok_or("unplaced drop")?
                } else {
                    self.input.feet
                };
                return Ok(Text(format!("{x} {y} {z} 0 0 1 0")));
            }
            (None, "aithrowobject", [Object(DROP)])
            | (Some(CLIENT), "updatesensorpacktext", [_]) => {}
            (Some(PLAYER), "getmountedimage", [Num(slot)]) => {
                return Ok(
                    if *slot == self.slot && (self.contact.occupied || self.equipped) {
                        Object(IMAGE)
                    } else {
                        Num(0.)
                    },
                )
            }
            (Some(PLAYER), "unmountimage", [Num(slot)]) if *slot == self.slot && self.equipped => {
                self.equipped = false
            }
            (Some(PLAYER), "ismounted", []) => {
                return Ok(Num(u8::from(self.contact.mounted) as f32))
            }
            (Some(DROP), "isstatic", []) => return Ok(Num(self.contact.fixed as u8 as f32)),
            (Some(DROP), "respawn", []) if self.contact.fixed => self.respawn = true,
            (Some(PLAYER), "getobjectmount", []) => return Ok(Num(0.)),
            (Some(DROP), "delete", []) => self.deleted = true,
            (Some(PLAYER), "mountimage", [Object(IMAGE), _]) => self.equipped = true,
            (Some(id), "onpickup", _) if id == self.data => {} // Optional datablock hook.
            (None, "messageclient", [Object(CLIENT), Text(_), ..]) => {
                self.messages.push(args.to_vec())
            }
            (Some(CLIENT), "play3d", [Text(sound), _])
                if sound.eq_ignore_ascii_case("ItemPickupSound") =>
            {
                self.play_sound = true
            }
            (Some(PLAYER), "getmountslot", [image]) => {
                return Ok(Num(if self.equipped && *image == Object(IMAGE) {
                    self.slot
                } else {
                    -1.
                }))
            }
            (Some(id), "getname", []) if id == self.data && self.weapon.is_some() => {
                return Ok(Text(self.weapon.unwrap().item().into()))
            }
            (Some(id), "oninventory", _) if id == self.data && self.weapon.is_some() => {} // HUD exchange follows commit.
            (Some(id), "getname", []) if id == PACK || id == self.data => {
                return Ok(Text(ITEMS[(id - PACK) as usize].into()))
            }
            (Some(CLIENT), "play3d", [Text(sound), _])
                if sound.eq_ignore_ascii_case("ItemThrowSound") =>
            {
                self.throw_sound = true
            }
            (Some(CLIENT), "setbackpackhuditem", _) => {}
            (None, "clientgroup.getcount", []) => return Ok(Num(1.)),
            (None, "clientgroup.getobject", [Num(0.)]) => return Ok(Object(CLIENT)),
            (Some(DROP), "startfade", [Num(duration), Num(delay), Num(1.)]) => {
                self.fade = Some((*duration, *delay))
            }
            (Some(DROP), "schedule", [Num(ms), Text(method)])
                if method.eq_ignore_ascii_case("delete") =>
            {
                self.delete = Some(*ms)
            }
            _ => return Err(format!("unsupported pack call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
pub(crate) struct Thrown {
    pub stock: Stock,
    pub contents: Contents,
    pub play_sound: bool,
    pub remaining_sensors: u32,
    pub seed: u32,
    pub yaw: f32,
    pub position: V,
    pub impulse: V,
    pub timeout: bool,
    pub sensors: u32,
    pub ammo: WeaponTable<i32>,
    pub life: f32,
    pub fade: f32,
}
impl Transfer {
    pub fn large(&self, kind: Pack) -> bool {
        self.packs[kind as usize].large
    }
    pub(super) fn read(defs: &Definitions) -> Result<Self, String> {
        let mut resources = std::array::from_fn(|_| String::new());
        let mut quantities = [0; Weapon::ALL.len()];
        for weapon in Weapon::ALL {
            let i = weapon as usize;
            let image = weapon.image();
            let Some(key) = Data(defs, image).ammunition()? else {
                continue;
            };
            resources[i] = key.to_string();
            quantities[i] = bonus(&Data(defs, "AmmoPack"), key)?;
        }
        let mut scripts = Self::link(defs, resources, quantities)?;
        // The pack script iterates ammo and grenade tables and addresses Mine directly.

        for item in scripts.resources.iter().skip(Weapon::ALL.len()) {
            let key = format!("max[{item}]");
            let mut limits = [0; 3];
            for (n, block) in limits.iter_mut().zip([
                "LightMaleHumanArmor",
                "MediumMaleHumanArmor",
                "HeavyMaleHumanArmor",
            ]) {
                if defs.survey.optional_field(block, &key)?.is_some() {
                    *n = Data(defs, block).number(&key, 0., 65535.)? as u32;
                }
            }
            let extra = if defs.survey.optional_field("AmmoPack", &key)?.is_some() {
                bonus(&Data(defs, "AmmoPack"), item)?
            } else {
                0
            };
            scripts
                .extra
                .insert(item.to_ascii_lowercase(), (limits, extra));
        }
        for (pack, item) in scripts.packs.iter_mut().zip(ITEMS) {
            pack.pickup_name = Data(defs, item).text("pickUpName")?.into();
            for (limit, armour) in pack.limits.iter_mut().zip([
                "LightMaleHumanArmor",
                "MediumMaleHumanArmor",
                "HeavyMaleHumanArmor",
            ]) {
                let key = format!("max[{item}]");
                if defs.survey.optional_field(armour, &key)?.is_some() {
                    *limit = Data(defs, armour).number(&key, 0., 1.)? as f32;
                }
            }
            let image = Data(defs, item)
                .symbol("image")
                .or_else(|_| Data(defs, item).text("image"))?;
            if defs.survey.optional_field(image, "isLarge")?.is_some() {
                pack.large = Data(defs, image).flag("isLarge")? != 0;
            }
            if defs.survey.optional_field(item, "maxSensors")?.is_some() {
                pack.sensors = Data(defs, item).number("maxSensors", 0., 255.)? as f32;
            }
        }
        Ok(scripts)
    }
    fn link(
        defs: &Definitions,
        resources: WeaponTable<String>,
        bonus: WeaponTable<u32>,
    ) -> Result<Self, String> {
        // Inventory loops also visit ammo that the offline player cannot
        // carry. Resolve these names with zero capacity.
        let mut resources = resources.to_vec();
        for (key, value) in &defs.globals {
            if !key.starts_with("$ammoitem[") && !key.starts_with("$grenammotype[") {
                continue;
            }
            if let super::Value::Symbol(name) | super::Value::Text(name) = value {
                if !resources.iter().any(|r| r.eq_ignore_ascii_case(name)) {
                    resources.push(name.clone());
                }
            }
        }
        if !resources.iter().any(|r| r.eq_ignore_ascii_case("Mine")) {
            resources.push("Mine".into());
        }
        let mut classes = vec![(DROP, "Item"), (PLAYER, "Player")];
        classes.extend((0..resources.len() as u32).map(|i| (RESOURCE + i, "AmmoItem")));
        let blocks = ITEMS
            .iter()
            .enumerate()
            .map(|(i, &name)| (PACK + i as u32, name))
            .collect::<Vec<_>>();

        Ok(Self {
            throw: Program::scene(defs, "serverCmdThrowPack", &blocks, &classes)?,
            slot: super::pack::backpack_slot(defs)?,
            collision: Program::scene_deferred(
                defs,
                "Pack::onCollision",
                &blocks,
                &classes,
                &[".respawn"],
            )?,
            packs: std::array::from_fn(|_| PackData::default()),
            resources,
            extra: Default::default(),
            bonus,
        })
    }
    fn fields(
        &self,
        kit: &super::Loadout,
        ammo: WeaponTable<u32>,
        contents: WeaponTable<i32>,
    ) -> Fields {
        use Val::*;
        let mut f = Fields::default();
        f.put(PLAYER, "client", Object(CLIENT));
        f.put(PLAYER, "inv[AmmoPack]", Num(0.));
        f.put(PLAYER, "thrownChargeId", Num(0.));
        f.put(PLAYER, "throwAmmoPack", Num(0.));
        f.put(ARMOUR, "className", Text("Armor".into()));

        // The client favourite is supplied for live pack transfers below.
        f.put(CLIENT, "mineIndex", Text("0".into()));
        f.put(CLIENT, "favorites[0]", Text("EMPTY".into()));
        for (i, r) in self.resources.iter().take(Weapon::ALL.len()).enumerate() {
            if r.is_empty() {
                continue;
            }
            let key = format!("inv[{r}]");
            f.put(PLAYER, &key, Num(ammo[i] as f32));
            f.put(DROP, &key, Num(contents[i] as f32));
            let max = format!("max[{r}]");
            f.put(ARMOUR, &max, Num(kit.base_ammo[i] as f32));
            f.put(
                PACK,
                &max,
                Num(if kit.packed_limit[i] > 0 {
                    self.bonus[i] as f32
                } else {
                    0.
                }),
            );
        }
        f
    }
    fn counts(&self, fields: &Fields, id: u32) -> Result<WeaponTable<i32>, String> {
        let mut out = [0; Weapon::ALL.len()];
        for (i, r) in self.resources.iter().take(Weapon::ALL.len()).enumerate() {
            if r.is_empty() {
                continue;
            }
            let n = fields
                .get(id, &format!("inv[{r}]"))
                .ok_or("missing ammunition")?
                .number()?;
            if n.fract() != 0. || !(-1.0..=65535.).contains(&n) || (id == PLAYER && n < 0.) {
                return Err(format!("invalid {r} count"));
            }
            out[i] = n as i32;
        }
        Ok(out)
    }
    // Validate the result even when a script writes inv[] directly.
    fn player_counts(
        &self,
        fields: &Fields,
        limits: WeaponTable<u32>,
    ) -> Result<WeaponTable<u32>, String> {
        let counts = self.counts(fields, PLAYER)?.map(|v| v as u32);
        if counts.iter().zip(limits).any(|(&n, max)| n > max) {
            return Err("ammo transfer exceeds capacity".into());
        }
        Ok(counts)
    }
    fn bind_stock(&self, f: &mut Fields, profile: usize, stock: &Stock, drop: &Contents) {
        if let Some(mine) = &stock.mine {
            f.put(CLIENT, "favorites[0]", Val::Text(mine.clone()));
        }
        for (item, (limits, bonus)) in &self.extra {
            if !stock.items.contains_key(item) {
                continue;
            }
            let key = format!("inv[{item}]");
            f.put(PLAYER, &key, Val::Num(stock.items[item] as f32));
            f.put(
                DROP,
                &key,
                Val::Num(drop.get(item).copied().unwrap_or_default() as f32),
            );
            let max = format!("max[{item}]");
            f.put(ARMOUR, &max, Val::Num(limits[profile] as f32));
            f.put(PACK, &max, Val::Num(*bonus as f32));
        }
    }
    fn read_stock(
        &self,
        f: &Fields,
        profile: usize,
        stock: &Stock,
        packed: bool,
    ) -> Result<(Stock, Contents), String> {
        let mut next = stock.clone();
        let mut contents = Contents::new();
        for (item, (limits, bonus)) in &self.extra {
            let Some(count) = next.items.get_mut(item) else {
                continue;
            };
            let key = format!("inv[{item}]");
            let n = f
                .get(PLAYER, &key)
                .ok_or("missing player inventory")?
                .number()?;
            let left = f
                .get(DROP, &key)
                .ok_or("missing pack inventory")?
                .number()?;
            let max = limits[profile] + if packed { *bonus } else { 0 };
            if n.fract() != 0.
                || !(0.0..=max as f32).contains(&n)
                || left.fract() != 0.
                || !(-1.0..=65535.).contains(&left)
            {
                return Err(format!(
                    "invalid transfer of {item}: {n}/{max}, pack {left}"
                ));
            }
            *count = n as u32;
            contents.insert(item.clone(), left as i32);
        }
        Ok((next, contents))
    }
    #[cfg(test)]
    pub fn throw(
        &self,
        kind: Pack,
        input: ThrowInput,
        kit: &super::Loadout,
        ammo: &mut WeaponTable<u32>,
    ) -> Result<Thrown, String> {
        self.throw_stock(kind, input, kit, ammo, &Stock::default())
    }
    pub fn throw_stock(
        &self,
        kind: Pack,
        input: ThrowInput,
        kit: &super::Loadout,
        ammo: &mut WeaponTable<u32>,
        stock: &Stock,
    ) -> Result<Thrown, String> {
        use Val::*;
        let mut fields = self.fields(kit, *ammo, [0; Weapon::ALL.len()]);
        self.bind_stock(&mut fields, kit.profile, stock, &Contents::new());
        fields.put(PLAYER, "deploySensors", Num(input.sensors as f32));
        let data = PACK + kind as u32;
        let inv = format!("inv[{}]", ITEMS[kind as usize]);
        fields.put(PLAYER, &inv, Num(1.));
        fields.put(data, "image", Object(IMAGE));
        fields.put(data, "className", Text("Pack".into()));
        fields.put(IMAGE, "item", Object(data));
        let mut host = Inventory {
            resources: &self.resources,
            input,
            data,
            equipped: true,
            slot: self.slot,
            ..Default::default()
        };
        self.throw
            .run(&mut host, &mut fields, &[Object(CLIENT), Empty])?;
        if !host.registered
            || host.deleted
            || host.equipped
            || fields.get(PLAYER, &inv) != Some(&Num(0.))
        {
            return Err("incomplete pack throw".into());
        }
        let yaw = host.yaw.ok_or("missing loose pack")?;
        let remaining_sensors = fields
            .get(PLAYER, "deploySensors")
            .ok_or("missing player sensor count")?
            .number()?;
        if remaining_sensors.fract() != 0. || !(0.0..=255.).contains(&remaining_sensors) {
            return Err("invalid remaining sensor charges".into());
        }
        let sensors = if kind.sensor().is_some() {
            let count = fields
                .get(DROP, "sensors")
                .ok_or("missing dropped charges")?
                .number()?;
            if count.fract() != 0. || !(0.0..=255.).contains(&count) {
                return Err("invalid sensor charges".into());
            }
            count as u32
        } else {
            input.sensors
        };
        let (fade, delay) = host.fade.ok_or("missing pack fade")?;
        let life = host.delete.ok_or("missing pack expiry")?;
        if !(1.0..=600000.).contains(&life) || !(1.0..=life).contains(&fade) || delay != life - fade
        {
            return Err("invalid pack schedule".into());
        }
        let contents = self.counts(&fields, DROP)?;
        let position = host.position.ok_or("missing throw transform")?;
        if !position.length().is_finite() || !host.impulse.length().is_finite() {
            return Err("invalid throw transform or impulse".into());
        }
        let (stock, extra) = self.read_stock(&fields, kit.profile, stock, false)?;
        if kind == Pack::Ammo {
            *ammo = self.player_counts(&fields, kit.base_ammo)?;
        }
        Ok(Thrown {
            stock,
            contents: extra,
            play_sound: host.throw_sound,
            remaining_sensors: remaining_sensors as u32,
            yaw,
            seed: host.input.seed,
            position,
            impulse: host.impulse,
            timeout: host.timeout,
            sensors,
            ammo: contents,
            life: life * 0.001,
            fade: fade * 0.001,
        })
    }
    // Only publish the transfer after the collision script consumes the world item.
    #[cfg(test)]
    pub fn pickup(
        &self,
        kind: Pack,
        contact: Contact,
        kit: &super::Loadout,
        ammo: &mut WeaponTable<u32>,
        contents: WeaponTable<i32>,
    ) -> Result<Option<Pickup>, String> {
        self.pickup_stock(
            kind,
            contact,
            kit,
            ammo,
            contents,
            (&Stock::default(), &Contents::new()),
        )
    }
    pub fn pickup_stock(
        &self,
        kind: Pack,
        contact: Contact,
        kit: &super::Loadout,
        ammo: &mut WeaponTable<u32>,
        contents: WeaponTable<i32>,
        extra: (&Stock, &Contents),
    ) -> Result<Option<Pickup>, String> {
        use Val::*;
        let data = PACK + kind as u32;
        let item = ITEMS[kind as usize];
        let pack = &self.packs[kind as usize];
        let mut fields = self.fields(kit, *ammo, contents);
        fields.put(PLAYER, "thrownChargeId", Num(contact.charge as u8 as f32));
        self.bind_stock(&mut fields, kit.profile, extra.0, extra.1);
        fields.put(PLAYER, "deploySensors", Num(0.));
        fields.put(
            ARMOUR,
            &format!("max[{item}]"),
            Num(pack.limits[contact.profile]),
        );
        fields.put(data, "className", Text("Pack".into()));
        fields.put(data, "image", Object(IMAGE));
        fields.put(data, "maxSensors", Num(pack.sensors));
        fields.put(data, "pickupName", Text(pack.pickup_name.clone()));
        fields.put(IMAGE, "isLarge", Num(u8::from(pack.large) as f32));
        fields.put(DROP, "sensors", Num(contact.sensors as f32));
        let mut host = Inventory {
            resources: &self.resources,
            data,
            contact,
            slot: self.slot,
            input: ThrowInput {
                feet: contact.feet,
                ..Default::default()
            },
            ..Default::default()
        };
        self.collision.run(
            &mut host,
            &mut fields,
            &[Object(data), Object(DROP), Object(PLAYER)],
        )?;
        if !host.collected() {
            return Ok(None);
        }
        if !host.equipped
            || fields
                .get(PLAYER, &format!("inv[{item}]"))
                .map_or(Ok(0.), Val::number)?
                != 1.
        {
            return Err("incomplete pack pickup".into());
        }
        let charges = fields
            .get(PLAYER, "deploySensors")
            .ok_or("missing sensor inventory")?
            .number()?;
        if charges.fract() != 0. || !(0.0..=255.).contains(&charges) {
            return Err("invalid picked up sensor charges".into());
        }
        *ammo = self.player_counts(&fields, kit.packed_limit)?;
        Ok(Some(Pickup {
            stock: self
                .read_stock(&fields, kit.profile, extra.0, kind == Pack::Ammo)?
                .0,
            messages: host.messages,
            sensors: charges as u32,
            play_sound: host.play_sound,
        }))
    }
    #[cfg(test)]
    fn pickup_ammo(
        &self,
        kit: &super::Loadout,
        ammo: &mut WeaponTable<u32>,
        contents: WeaponTable<i32>,
    ) -> Result<(), String> {
        self.pickup(Pack::Ammo, Contact::default(), kit, ammo, contents)?
            .ok_or("ammo pickup refused")?;
        Ok(())
    }
}

#[cfg(test)]
impl Transfer {
    pub(crate) fn fixture() -> Self {
        let mut defs = Definitions::default();
        defs.globals
            .insert("$backpackslot".into(), super::Value::Number(0.));
        for name in ITEMS {
            defs.survey
                .add(
                    "fixture",
                    format!("datablock ItemData({name}) {{ }};").as_bytes(),
                )
                .unwrap();
        }
        let resources = ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K"].map(String::from);
        for (i, key) in resources.iter().enumerate() {
            defs.globals
                .insert(format!("$round[{i}]"), super::Value::Text(key.clone()));
        }
        defs.callbacks(
            r#"
            function Pack::onCollision(%data,%drop,%p){
                if(%p.isMounted() || %p.getMountedImage(0)) return;
                %name=%data.getName();
                if(!%p.getDatablock().max[%name]) return;
                %p.inv[%name]=1;
                %p.mountImage(%data.image,0);
                %data.onPickup(%drop,%p,1);
                %p.client.play3D(ItemPickupSound,%p.getTransform());
                %drop.delete();
            }
            function MotionSensorDeployable::onPickup(%data,%drop,%p,%amount){%p.deploySensors=%drop.sensors;}
            function PulseSensorDeployable::onPickup(%data,%drop,%p,%amount){%p.deploySensors=%drop.sensors;}
            function serverCmdThrowPack(%client,%arg){
                %p=%client.getControlObject();
                %image=%p.getMountedImage(0);
                %data=%image.item;
                %item=new Item(){dataBlock=%data; rotation="0 0 1 0";};
                MissionCleanup.add(%item);
                %p.throwObject(%item);
                %p.inv[%data.getName()]=0;
                %p.unmountImage(0);
            }
            function ShapeBase::throwObject(%player,%drop){
                %at=getBoxCenter(%player.getWorldBox());
                %drop.setTransform(%at);
                %eye=%player.getEyeVector();
                %angle=vectorDot("0 0 1",%eye);
                if(%angle<0) %angle=-%angle;
                %lift=1-%angle;
                %v=vectorAdd(vectorScale(%eye,20),vectorScale("0 0 8",%lift));
                %drop.applyImpulse(%at,vectorAdd(%v,%player.getVelocity()));
                %drop.setCollisionTimeout(%player);
                %data=%drop.getDatablock();
                %data.onThrow(%drop,%player);
            }
            function ItemData::onThrow(%data,%drop,%p){
                %drop.startFade(1000,2000,true);
                %drop.schedule(3000,"delete");
            }
            function MotionSensorDeployable::onThrow(%data,%drop,%p){
                %drop.sensors=%p.deploySensors;
                %p.deploySensors=0;
                ItemData::onThrow(%data,%drop,%p);
            }
            function ShapeBase::getInventory(%p,%key){return %p.inv[%key];}
            function ShapeBase::setInventory(%p,%key,%n){%p.inv[%key]=%n;}
            function ShapeBase::incInventory(%p,%key,%n){%p.inv[%key]+=%n;}
            function AmmoPack::onThrow(%data,%drop,%p){
                for(%i=0;%i<4;%i++){
                    %key=$round[%i];
                    %limit=%p.getDatablock().max[%key];
                    %extra=%p.getInventory(%key)-%limit;
                    if(%extra>0){
                        %drop.setInventory(%key,%extra);
                        %p.setInventory(%key,%limit);
                    }else %drop.inv[%key]=-1;
                }
                %drop.startFade(1000,2000,true);
                %drop.schedule(3000,"delete");
            }
            function AmmoPack::onInventory(%data,%p,%n){}
            function AmmoPack::onPickup(%data,%drop,%p,%n){
                for(%i=0;%i<4;%i++){
                    %key=$round[%i];
                    if(%drop.inv[%key]>0) %p.incInventory(%key,%drop.getInventory(%key));
                }
            }
        "#,
        )
        .unwrap();
        let mut scripts =
            Self::link(&defs, resources, [15, 150, 15, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
        for pack in &mut scripts.packs {
            pack.limits = [1.; 3];
        }
        scripts.packs[Pack::Cloak as usize].limits[0] = 0.;
        scripts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the local base game installer"]
    fn incomplete_throw_command_rolls_back_the_ammo_transfer() {
        let mut files = std::collections::BTreeMap::new();
        let inv = crate::Inventory::scan(
            std::path::Path::new(crate::INSTALLER),
            &mut |path, bytes| {
                files.insert(path.to_string(), bytes.to_vec());
            },
        )
        .unwrap();
        let settings = crate::settings::Settings::from_scripts(&inv, &files).unwrap();
        let kit = &settings.loadouts[8];
        let source = String::from_utf8(files["scripts/inventory.cs"].clone()).unwrap();
        for (before, after) in [
            ("%client.getControlObject().throwPack();", "return;"),
            ("MissionCleanup.add(%item);", ""),
            (
                "%this.decInventory(%data,1);",
                "%this.decInventory(%data,0);",
            ),
            ("dataBlock = %data;", "dataBlock = 0;"),
            (
                "%this.client.setBackpackHudItem(%image.item, 0);",
                "%this.unsupported();",
            ),
        ] {
            let changed = source.replace(before, after);
            assert_ne!(source, changed);
            let mut defs = Definitions::load(&files).unwrap();
            defs.callbacks(&changed).unwrap();
            let scripts = Transfer::read(&defs).unwrap();
            let original = [14, 0, 0, 19, 0, 0, 0, 0, 0, 0, 0];
            let mut ammo = original;
            assert!(
                scripts
                    .throw(Pack::Ammo, ThrowInput::default(), kit, &mut ammo)
                    .is_err(),
                "{before}"
            );
            assert_eq!(ammo, original);
        }
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn collision_dispatches_player_limits_mount_and_pickup_hooks() {
        let mut files = std::collections::BTreeMap::new();
        let inv = crate::Inventory::scan(
            std::path::Path::new(crate::INSTALLER),
            &mut |path, bytes| {
                files.insert(path.to_string(), bytes.to_vec());
            },
        )
        .unwrap();
        let settings = crate::settings::Settings::from_scripts(&inv, &files).unwrap();
        let kit = &settings.loadouts[8];
        let stock = &settings.toss.as_ref().unwrap().scripts;
        let pick = |scripts: &Transfer, kind: Pack, contact: Contact| {
            let mut ammo = kit.base_ammo;
            let result = scripts
                .pickup(kind, contact, kit, &mut ammo, [-1; 11])
                .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            assert_eq!(ammo, kit.base_ammo);
            result.map(|pickup| {
                assert!(pickup.play_sound);
                assert_eq!(pickup.messages.len(), 1);
                let notice = settings
                    .equipment
                    .as_ref()
                    .unwrap()
                    .client_notice(&pickup.messages)
                    .unwrap();
                let expected = [
                    "an ammo pack",
                    "an energy pack",
                    "a repair pack",
                    "a shield pack",
                    "a cloaking pack",
                    "a sensor jammer pack",
                    "a motion sensor pack",
                    "a pulse sensor pack",
                    "an inventory pack",
                ];
                assert_eq!(
                    notice.line,
                    format!("You picked up {}.", expected[kind as usize])
                );
                // The normal pickup sound comes from serverPlay3D, independently.
                assert!(notice.sound.is_none());
                pickup.sensors
            })
        };
        for kind in [
            Pack::Ammo,
            Pack::Energy,
            Pack::Repair,
            Pack::Shield,
            Pack::Cloak,
            Pack::Jammer,
            Pack::Motion,
            Pack::Pulse,
            Pack::Inventory,
        ] {
            let mut accepted = false;
            for profile in 0..3 {
                let contact = Contact {
                    profile,
                    sensors: 1,
                    ..Default::default()
                };
                assert_eq!(
                    pick(
                        stock,
                        kind,
                        Contact {
                            occupied: true,
                            ..contact
                        }
                    ),
                    None
                );
                assert_eq!(
                    pick(
                        stock,
                        kind,
                        Contact {
                            mounted: true,
                            ..contact
                        }
                    ),
                    None
                );
                let result = pick(stock, kind, contact);
                if result.is_some() {
                    accepted = true;
                    assert_eq!(result, Some(u32::from(kind.sensor().is_some())));
                }
                if kind == Pack::Inventory {
                    assert_eq!(result.is_some(), profile != 0);
                }
            }
            assert!(accepted, "{kind:?}");
        }
        let path = "scripts/inventory.cs";
        let source = String::from_utf8(files[path].clone()).unwrap();
        let mut defs = Definitions::load(&files).unwrap();
        defs.callbacks(
            &source.replace("%delta = %this.incInventory(%data,%amount);", "%delta = 0;"),
        )
        .unwrap();
        let edited = Transfer::read(&defs).unwrap();
        assert_eq!(pick(stock, Pack::Energy, Contact::default()), Some(0));
        assert_eq!(pick(&edited, Pack::Energy, Contact::default()), None);

        // The name and message template come from separate script files.
        for (path, before, after) in [
            (
                "scripts/packs/energypack.cs",
                "an energy pack",
                "a spare battery",
            ),
            ("scripts/item.cs", "You picked up %1.", "Collected %1!"),
        ] {
            let bytes = files.get_mut(path).unwrap();
            let text = String::from_utf8(bytes.clone()).unwrap();
            assert!(text.contains(before));
            *bytes = text.replace(before, after).into_bytes();
        }
        let mut defs = Definitions::load(&files).unwrap();
        defs.callbacks(&source).unwrap();
        let edited = Transfer::read(&defs).unwrap();
        let mut ammo = kit.base_ammo;
        let picked = edited
            .pickup(Pack::Energy, Contact::default(), kit, &mut ammo, [-1; 11])
            .unwrap()
            .unwrap();
        let notice = settings
            .equipment
            .as_ref()
            .unwrap()
            .client_notice(&picked.messages)
            .unwrap();
        assert_eq!(notice.line, "Collected a spare battery!");
        assert!(picked.play_sound);
        assert!(notice.sound.is_none());
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn throw_object_controls_placement_impulse_and_callback_dispatch() {
        let mut files = std::collections::BTreeMap::new();
        let inv = crate::Inventory::scan(
            std::path::Path::new(crate::INSTALLER),
            &mut |path, bytes| {
                files.insert(path.to_string(), bytes.to_vec());
            },
        )
        .unwrap();
        let settings = crate::settings::Settings::from_scripts(&inv, &files).unwrap();
        let kit = &settings.loadouts[8];
        let stock = &settings.toss.as_ref().unwrap().scripts;
        let input = ThrowInput {
            seed: 12345,
            feet: V(-5., 9., 7.),
            size: V(1., 1., 3.),
            aim: V(0., 0.8, -0.6),
            velocity: V(4., 1., -1.),
            sensors: 2,
        };
        for kind in [
            Pack::Ammo,
            Pack::Energy,
            Pack::Repair,
            Pack::Shield,
            Pack::Cloak,
            Pack::Jammer,
            Pack::Motion,
            Pack::Pulse,
            Pack::Inventory,
        ] {
            let mut ammo = kit.ammo;
            let drop = stock
                .throw(kind, input, kit, &mut ammo)
                .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            assert!(drop.play_sound, "{kind:?}");
            assert!((0.0..=std::f32::consts::TAU).contains(&drop.yaw));
            assert_ne!(drop.seed, input.seed);
            assert_eq!(drop.position, V(-5., 9., 8.5));
            assert!((drop.impulse - V(4., 17., -9.8)).length() < 1e-5);
            assert!(drop.timeout);
            assert!((drop.life - 30.).abs() < 1e-5 && (drop.fade - 1.).abs() < 1e-5);
            if kind.sensor().is_some() {
                assert_eq!(drop.sensors, 2);
                assert_eq!(drop.remaining_sensors, 0);
            }
            if kind != Pack::Ammo {
                assert_eq!(ammo, kit.ammo);
            }
        }
        let mut defs = Definitions::load(&files).unwrap();
        let source = files["scripts/inventory.cs"]
            .iter()
            .copied()
            .map(char::from)
            .collect::<String>();
        let edited = source
            .replace("(getRandom() * 360)", "(45+45)")
            .replace("vectorScale(%eye, 20)", "vectorScale(%eye, 5 + 5)")
            .replace(
                "getBoxCenter(%this.getWorldBox())",
                r#"vectorAdd(getBoxCenter(%this.getWorldBox()), "2 0 0")"#,
            )
            .replace("%obj.setCollisionTimeout(%this);", "")
            .replace(
                "%data.onThrow(%obj,%this);",
                r#"%data.onThrow(%obj,%this); %obj.applyImpulse(%pos,"0 0 2");"#,
            );
        defs.callbacks(&edited).unwrap();
        let scripts = Transfer::read(&defs).unwrap();
        let mut ammo = kit.ammo;
        let drop = scripts.throw(Pack::Energy, input, kit, &mut ammo).unwrap();
        assert_eq!(drop.seed, input.seed);
        assert!((drop.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!(!drop.timeout);
        assert_eq!(drop.position, V(-3., 9., 8.5));
        assert!((drop.impulse - V(4., 9., -1.8)).length() < 1e-5);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn stock_and_edited_ammo_pack_transfers() {
        let mut files = std::collections::BTreeMap::new();
        let inv = crate::Inventory::scan(
            std::path::Path::new(crate::INSTALLER),
            &mut |path, bytes| {
                files.insert(path.to_string(), bytes.to_vec());
            },
        )
        .unwrap();
        let settings = crate::settings::Settings::from_scripts(&inv, &files).unwrap();
        let kit = &settings.loadouts[8];
        let stock = &settings.toss.as_ref().unwrap().scripts;
        let mut ammo = [14, 0, 0, 19, 0, 0, 0, 0, 0, 0, 0];
        let drop = stock
            .throw(Pack::Ammo, ThrowInput::default(), kit, &mut ammo)
            .unwrap();
        assert_eq!(ammo, [14, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(drop.ammo, [-1, -1, -1, 9, -1, 0, 0, 0, 0, -1, 0]);
        ammo[3] -= 2;
        stock.pickup_ammo(kit, &mut ammo, drop.ammo).unwrap();
        assert_eq!(ammo, [14, 0, 0, 17, 0, 0, 0, 0, 0, 0, 0]);
        // Zero requests the datablock allocation. -1 leaves the slot alone.
        stock
            .pickup_ammo(kit, &mut ammo, [0, -1, -1, 9, -1, 0, 0, 0, 0, 0, 0])
            .unwrap();
        assert_eq!(ammo, [29, 0, 0, 20, 0, 0, 0, 0, 0, 4, 0]);

        let path = "scripts/packs/ammopack.cs";
        let source = String::from_utf8(files[path].clone()).unwrap();
        let mut link = |script: String, change_inventory: bool| {
            files.insert(path.into(), script.into_bytes());
            let mut defs = Definitions::load(&files).unwrap();
            let inventory = files["scripts/inventory.cs"]
                .iter()
                .copied()
                .map(char::from)
                .collect::<String>();
            let inventory = if change_inventory {
                inventory.replace(
                    "%this.setInventory(%data,%cv + %amount);",
                    "%this.setInventory(%data,%cv + 1);",
                )
            } else {
                inventory
            };
            defs.callbacks(&inventory).unwrap();
            Transfer::read(&defs).unwrap()
        };
        let one = link(source.clone(), true);
        let mut ammo = [14, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0];
        one.pickup_ammo(kit, &mut ammo, drop.ammo).unwrap();
        assert_eq!(ammo, [14, 0, 0, 11, 0, 0, 0, 0, 0, 0, 0]);
        let edited = link(
            source
                .replace("%pAmmo - %pMax", "%pAmmo - %pMax - 1")
                .replace(
                    "%player.incInventory(%ammo,%amount);",
                    "%player.incInventory(%ammo,%amount - 2);",
                ),
            false,
        );
        let original = [14, 0, 0, 19, 0, 0, 0, 0, 0, 0, 0];
        let mut ammo = original;
        let drop = edited
            .throw(Pack::Ammo, ThrowInput::default(), kit, &mut ammo)
            .unwrap();
        assert_eq!(drop.ammo[3], 8);
        edited.pickup_ammo(kit, &mut ammo, drop.ammo).unwrap();
        assert_eq!(ammo, [14, 0, 0, 16, 0, 0, 0, 0, 0, 0, 0]);

        let broken = link(
            source
                .replace(
                    "%pack.schedulePop();",
                    "%pack.schedulePop(); %player.unsupported();",
                )
                .replace(
                    "%pack.setInventory(%ammo,0);",
                    "%pack.setInventory(%ammo,0); %player.unsupported();",
                ),
            false,
        );
        let mut ammo = original;
        assert!(broken
            .throw(Pack::Ammo, ThrowInput::default(), kit, &mut ammo)
            .is_err());
        assert_eq!(ammo, original);
        assert!(broken.pickup_ammo(kit, &mut ammo, drop.ammo).is_err());
        assert_eq!(ammo, original);
    }
}
