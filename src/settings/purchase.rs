//! Offline inventory host. The two stock purchase scripts share a staged
//! player inventory. Only supported weapon and pack slots reach combat.
use super::{equipment::WeaponEvent, Data, Definitions, Loadout, Pack, Value, Weapon};
use crate::combat::WeaponTable;
use crate::script::{
    lex,
    runtime::{Fields, Native, Program, Val},
};
use std::{collections::BTreeMap, sync::Arc};
const CLIENT: u32 = 1;
const PLAYER: u32 = 2;
const PREVIOUS: u32 = 3;
const ARMOUR: u32 = 4;
const CLASSES: [&str; 3] = ["light", "medium", "heavy"];
pub(crate) const PACKS: [(&str, Pack); 12] = [
    ("ammopack", Pack::Ammo),
    ("energypack", Pack::Energy),
    ("repairpack", Pack::Repair),
    ("shieldpack", Pack::Shield),
    ("cloakingpack", Pack::Cloak),
    ("sensorjammerpack", Pack::Jammer),
    ("motionsensordeployable", Pack::Motion),
    ("pulsesensordeployable", Pack::Pulse),
    ("inventorydeployable", Pack::Inventory),
    ("satchelcharge", Pack::Satchel),
    ("turretoutdoordeployable", Pack::Landspike),
    ("turretindoordeployable", Pack::SpiderClamp),
];

#[derive(Default, Debug)]
pub(super) struct Order(String);
impl Order {
    pub fn new(pairs: &[[&str; 2]]) -> Self {
        Self(pairs.as_flattened().join("\t"))
    }
}
#[derive(Debug, Clone, Default)]
pub(crate) struct Client {
    pub index: usize,
    fields: Fields,
    pub(crate) labels: BTreeMap<usize, (String, String)>,
    pub(crate) rows: BTreeMap<usize, String>,
}
#[derive(Debug)]
pub(crate) struct Purchases {
    names: BTreeMap<String, String>,
    capacity: Program,
    select: Program,
    pub(crate) initial: usize,
    counts: Program,
    validate: Program,
    base: Program,
    field: Program,
    orders: Vec<Order>,
    caps: [BTreeMap<String, u32>; 3],
    health: [f32; 3],
    slots: [[f32; 3]; 3],
    resources: WeaponTable<String>,
    bonus: BTreeMap<String, u32>,
}
#[derive(Debug)]
pub(crate) struct Receipt {
    pub items: BTreeMap<String, u32>,
    pub mine: Option<String>,
    pub weapon_events: Vec<WeaponEvent>,
    pub profile: usize,
    pub health: f32,
    pub ammo: WeaponTable<u32>,
    pub pack: Option<Pack>,
    pub weapons: Vec<Weapon>,
}
struct Host<'a> {
    shop: &'a Purchases,
    profile: usize,
    damage: f32,
    previous: Option<Pack>,
    items: BTreeMap<String, u32>,
    cleared: bool,
    weapon_events: Vec<WeaponEvent>,
    labels: BTreeMap<usize, (String, String)>,
    rows: BTreeMap<usize, String>,
}
impl Purchases {
    pub(super) fn read(
        defs: &mut Definitions,
        files: &BTreeMap<String, Vec<u8>>,
        orders: Vec<Order>,
        kits: &[Loadout],
    ) -> Result<Self, String> {
        let source = files[super::favourites::CLIENT[1]]
            .iter()
            .copied()
            .map(char::from)
            .collect::<String>();
        defs.callbacks(&source)?;
        let mut menu = Menu::default();
        let mut fields = Fields::default();
        for (i, (order, kit)) in orders.iter().zip(kits).skip(1).enumerate() {
            menu.labels.push(order.0.clone());
            fields.global(&format!("$pref::Favorite[{i}]"), Val::Text(order.0.clone()));
            fields.global(
                &format!("$pref::FavNames[{i}]"),
                Val::Text(kit.name.clone()),
            );
        }
        for key in ["$pref::FavCurrentSelect", "$pref::FavCurrentList"] {
            fields.global(key, Val::Empty);
        }
        Program::load(defs, "setUpFavPrefs")?.run(&mut menu, &mut fields, &[])?;
        let selected = fields
            .global_value("$pref::FavCurrentSelect")
            .ok_or("missing startup favourite")?
            .clone();
        Program::load(defs, "loadFavorite")?.run(
            &mut menu,
            &mut fields,
            &[selected, Val::Num(0.)],
        )?;
        let initial = menu.selected.ok_or("invalid startup favourite")?;
        let tokens = lex(&source)?;
        // The station grants these directly, outside the favourite picker.
        let mut items = vec![
            "beacon".to_string(),
            "repairkit".to_string(),
            "targetinglaser".to_string(),
        ];
        let mut names = BTreeMap::new();
        for w in tokens.windows(7) {
            if matches!(
                w[0].to_ascii_lowercase().as_str(),
                "$invarmor" | "$invweapon" | "$invpack" | "$invgrenade" | "$invmine"
            ) && w[1] == "["
                && w[2].parse::<usize>().is_ok()
                && w[3..5] == ["]", "="]
                && w[5].starts_with('"')
                && w[6] == ";"
            {
                defs.globals.insert(
                    format!("{}[{}]", w[0].to_lowercase(), w[2]),
                    Value::Text(w[5].trim_matches('"').into()),
                );
            }

            if w[0].eq_ignore_ascii_case("$NameToInv")
                && w[1] == "["
                && w[3..5] == ["]", "="]
                && w[2].starts_with('"')
                && w[5].starts_with('"')
                && w[6] == ";"
            {
                let item = w[5].trim_matches('"').to_string();
                items.push(item.to_lowercase());
                names.insert(w[2].trim_matches('"').to_lowercase(), item.clone());
                defs.globals.insert(
                    format!("$nametoinv[{}]", w[2].trim_matches('"').to_lowercase()),
                    Value::Text(item),
                );
            }
        }
        for w in tokens.windows(9) {
            if w[0].eq_ignore_ascii_case("$InvBanList")
                && w[1] == "["
                && w[3] == ","
                && w[5..7] == ["]", "="]
                && w[8] == ";"
                && matches!(w[7], "0" | "1")
            {
                defs.globals.insert(
                    format!("$invbanlist[{},{}]", w[2], w[4].trim_matches('"')).to_lowercase(),
                    Value::Number(if w[7] == "1" { 1. } else { 0. }),
                );
            }
        }
        let mut resources = std::array::from_fn(|_| String::new());
        for weapon in Weapon::ALL {
            let i = weapon as usize;
            let Some(resource) = Data(defs, weapon.image()).ammunition()? else {
                continue;
            };
            resources[i] = resource.to_lowercase();
            items.push(resources[i].clone());
        }
        let limits = |block: &str| -> Result<_, String> {
            let mut map = BTreeMap::new();
            for key in &items {
                let field = format!("max[{key}]");
                if let Some(Value::Number(n)) = defs.survey.optional_field(block, &field)? {
                    if !(0. ..=65535.).contains(n) || n.fract() != 0. {
                        return Err(format!("invalid capacity {block}.{field}"));
                    }
                    map.insert(key.clone(), *n as u32);
                }
            }
            Ok(map)
        };
        let mut health = [0.; 3];
        let mut slots = [[0.; 3]; 3];
        let mut caps = std::array::from_fn(|_| BTreeMap::new());
        for (i, class) in CLASSES.iter().enumerate() {
            let name = format!("{class}MaleHumanArmor");
            caps[i] = limits(&name)?;
            health[i] = Data(defs, &name).positive("maxDamage")?;
            for (slot, field) in slots[i]
                .iter_mut()
                .zip(["maxWeapons", "maxGrenades", "maxMines"])
            {
                *slot = Data(defs, &name).number(field, 0., 32.)? as f32;
            }
        }
        Ok(Self {
            initial,
            names,
            counts: Program::load(defs, "createInvBanCount")?,
            validate: Program::load(defs, "serverCmdSetClientFav")?,
            capacity: Program::load(defs, "Player::maxInventory")?,
            select: Program::load(defs, "InventoryScreen::onTabSelect")?,
            base: Program::load(defs, "buyFavorites")?,
            field: Program::load(defs, "buyDeployableFavorites")?,
            orders,
            caps,
            health,
            slots,
            resources,
            bonus: limits("AmmoPack")?,
        })
    }
    /// A mounted weapon identifies the suit only when exactly one
    /// armour datablock grants inventory capacity for that item.
    pub(crate) fn exclusive_armour(&self, weapon: Weapon) -> Option<usize> {
        let key = weapon.item().to_ascii_lowercase();
        let mut allowed = self
            .caps
            .iter()
            .enumerate()
            .filter(|(_, caps)| caps.get(&key).is_some_and(|&n| n > 0));
        let (class, _) = allowed.next()?;
        allowed.next().is_none().then_some(class)
    }

    pub(crate) fn favourites(&self) -> std::ops::Range<usize> {
        1..self.orders.len()
    }
    pub(crate) fn select(&self, index: usize) -> Result<usize, String> {
        // Practice and the extra motion kit are local sandbox orders.
        if index == 0 || index >= self.orders.len() {
            return Ok(index);
        }
        let mut menu = Menu::default();
        let mut fields = Fields::default();
        for (i, order) in self.orders.iter().enumerate().skip(1) {
            let line = order.0.clone();
            fields.global(
                &format!("$pref::Favorite[{}]", i - 1),
                Val::Text(line.clone()),
            );
            menu.labels.push(line);
        }
        self.select.run(
            &mut menu,
            &mut fields,
            &[Val::Object(CLIENT), Val::Num((index - 1) as f32)],
        )?;
        menu.selected.ok_or_else(|| "no favourite selected".into())
    }
    pub(crate) fn validate(
        &self,
        index: usize,
        previous: Option<&Client>,
        team: u8,
    ) -> Result<Option<Arc<Client>>, String> {
        let Some(order) = self.orders.get(index).filter(|o| !o.0.is_empty()) else {
            return Ok(None);
        };
        self.validate_line(index, &order.0, previous, team)
            .map(Some)
    }
    pub(crate) fn line(&self, index: usize) -> &str {
        &self.orders[index].0
    }
    pub(crate) fn validate_line(
        &self,
        index: usize,
        line: &str,
        previous: Option<&Client>,
        team: u8,
    ) -> Result<Arc<Client>, String> {
        let mut client = previous.cloned().unwrap_or_default();
        let mut host = Host {
            shop: self,
            profile: 0,
            previous: None,
            items: Default::default(),
            damage: 0.,
            cleared: false,
            weapon_events: Vec::new(),
            labels: client.labels,
            rows: client.rows,
        };
        let fields = &mut client.fields;
        fields.put(PLAYER, "team", Val::Num(team.into()));
        fields.put(CLIENT, "team", Val::Num(team.into()));
        if previous.is_none() {
            fields.put(CLIENT, "player", Val::Object(PLAYER));
            fields.put(CLIENT, "sex", Val::Text("Male".into()));
            fields.put(CLIENT, "race", Val::Text("Human".into()));
            self.counts.run(&mut host, fields, &[])?;
        }
        self.validate
            .run(
                &mut host,
                fields,
                &[Val::Object(CLIENT), Val::Text(line.into())],
            )
            .map_err(|e| format!("validate favourite {index}: {e}"))?;
        client.index = index;
        client.labels = host.labels;
        client.rows = host.rows;
        Ok(Arc::new(client))
    }
    pub(super) fn preview(
        &self,
        kits: &mut [Loadout],
        field: &mut [Vec<Loadout>; 3],
    ) -> Result<(), String> {
        for (i, kit) in kits.iter_mut().enumerate().take(self.orders.len()).skip(1) {
            let client = self.validate(i, None, 1)?.ok_or("missing favourite")?;
            for (is_field, order) in
                std::iter::once((false, kit)).chain(field.iter_mut().map(|v| (true, &mut v[i])))
            {
                let result = self.run(
                    &client,
                    is_field,
                    order.profile,
                    self.health[order.profile],
                    false,
                    None,
                )?;
                order.ammo = result.ammo;
                order.weapons = result.weapons;
                if !is_field {
                    order.pack = result.pack;
                }
            }
        }
        Ok(())
    }
    pub(crate) fn run(
        &self,
        client: &Client,
        field: bool,
        profile: usize,
        health: f32,
        repair: bool,
        previous: Option<Pack>,
    ) -> Result<Receipt, String> {
        let index = client.index;
        let mut fields = client.fields.clone();
        if repair {
            let slot = fields
                .get(CLIENT, "packindex")
                .ok_or("missing pack slot")?
                .text()?;
            if slot.is_empty() {
                return Err("no repair slot".into());
            }
            fields.put(
                CLIENT,
                &format!("favorites[{slot}]"),
                Val::Text("Repair Pack".into()),
            );
        }
        let mut host = Host {
            shop: self,
            profile,
            previous,
            items: Default::default(),
            cleared: false,
            weapon_events: Vec::new(),
            labels: Default::default(),
            rows: Default::default(),
            damage: (self.health[profile] - health).max(0.),
        };
        let program = if field { &self.field } else { &self.base };
        program
            .run(&mut host, &mut fields, &[Val::Object(CLIENT)])
            .map_err(|e| format!("order {index}: {e}"))?;
        if !host.cleared {
            return Err("incomplete inventory exchange".into());
        }
        let mut ammo = [0; Weapon::ALL.len()];
        let mut weapons = Vec::new();
        for slot in fields
            .get(CLIENT, "weaponindex")
            .ok_or("missing weapon slots")?
            .text()?
            .split('\t')
        {
            let Some(label) = fields.get(CLIENT, &format!("favorites[{slot}]")) else {
                continue;
            };
            let Some(item) = self.names.get(&label.text()?.to_lowercase()) else {
                continue;
            };
            let Some(weapon) = Weapon::from_item(item) else {
                continue;
            };
            if host.count(&item.to_ascii_lowercase()) > 0 && !weapons.contains(&weapon) {
                weapons.push(weapon);
                let i = weapon as usize;
                if !self.resources[i].is_empty() {
                    ammo[i] = host.count(&self.resources[i]);
                }
            }
        }
        if weapons.is_empty() {
            return Err(format!(
                "no usable weapon for order {index} on armour {}",
                host.profile
            ));
        }
        // Granted by buyFavorites independently of the selected weapon slots.
        if host.count("targetinglaser") > 0 && !weapons.contains(&Weapon::Targeter) {
            weapons.push(Weapon::Targeter);
        }
        let pack = PACKS
            .iter()
            .find(|(k, _)| host.count(k) > 0)
            .map(|(_, p)| *p);
        let health = self.health[host.profile] - host.damage;
        if !(0. ..=self.health[host.profile]).contains(&health) {
            return Err("invalid purchased health".into());
        }
        Ok(Receipt {
            mine: fields
                .get(CLIENT, "mineIndex")
                .map(Val::text)
                .transpose()?
                .and_then(|v| {
                    fields
                        .get(CLIENT, &format!("favorites[{}]", v.split('\t').next()?))
                        .and_then(|v| v.text().ok())
                }),
            items: host.items,
            weapon_events: host.weapon_events,
            profile: host.profile,
            health,
            ammo,
            pack,
            weapons,
        })
    }
}
impl Host<'_> {
    fn count(&self, key: &str) -> u32 {
        self.items.get(key).copied().unwrap_or(0)
    }
    fn limit(&self, key: &str) -> u32 {
        self.shop.caps[self.profile].get(key).copied().unwrap_or(0)
    }
}
impl Native for Host<'_> {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        Ok(match key {
            "$currentmissiontype" => Val::Text("CTF".into()),
            "game" | "ammopack" | "deployinv" | "repairkit" | "beacon" | "targetinglaser"
            | "deployedcamera" | "mine" | "pack" | "weapon" | "grenade" | "armor" | "invalid"
            | "empty" => Val::Text(key.into()),
            k if k.starts_with('%') => Val::Empty,
            k if k.starts_with("$invbanlist[")
                || k.starts_with("$teamdeployedcount[")
                || k.starts_with("$teamdeployablemin[") =>
            {
                Val::Num(0.)
            }
            k if [
                "$invweapon[",
                "$invarmor[",
                "$invpack[",
                "$invgrenade[",
                "$invmine[",
            ]
            .iter()
            .any(|p| k.starts_with(p))
                || k.starts_with("$nametoinv[")
                || k.starts_with("$teamdeployablemax[") =>
            {
                Val::Empty
            }
            _ => return Err(format!("unbound inventory variable {key}")),
        })
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        let max = key.strip_prefix("max[").and_then(|v| v.strip_suffix(']'));
        let profile = match obj {
            Val::Object(ARMOUR) => Some(self.profile),
            Val::Text(name) => CLASSES
                .iter()
                .position(|c| name.eq_ignore_ascii_case(&format!("{c}MaleHumanArmor"))),
            _ => None,
        };
        if let Some(i) = profile {
            if let Some(item) = max {
                return Ok(Val::Num(
                    self.shop.caps[i].get(item).copied().unwrap_or(0) as f32
                ));
            }
            return Ok(Val::Num(match key {
                "maxdamage" => self.shop.health[i],
                "maxweapons" => self.shop.slots[i][0],
                "maxgrenades" => self.shop.slots[i][1],
                "maxmines" => self.shop.slots[i][2],
                _ => return Err(format!("unknown armour field {key}")),
            }));
        }
        match (obj, key) {
            (Val::Object(CLIENT), "lastarmor" | "lastnumfavs") => Ok(Val::Empty),
            (Val::Object(PREVIOUS), "item") => Ok(Val::Text(
                PACKS
                    .iter()
                    .find(|(_, p)| Some(*p) == self.previous)
                    .ok_or("missing previous pack")?
                    .0
                    .into(),
            )),
            (Val::Object(CLIENT), k) if k.starts_with("favorites[") => Ok(Val::Empty),
            (Val::Text(s), "numteams") if s == "game" => Ok(Val::Num(2.)),
            (Val::Text(s), _) if s == "ammopack" && max.is_some() => Ok(Val::Num(
                self.shop.bonus.get(max.unwrap()).copied().unwrap_or(0) as f32,
            )),
            (Val::Text(s), "image") => Ok(Val::Text(format!("{}image", s.to_lowercase()))),
            (Val::Text(s), "ammo") => Ok(Weapon::ALL
                .iter()
                .position(|w| w.image().eq_ignore_ascii_case(s))
                .filter(|&i| !self.shop.resources[i].is_empty())
                .map_or(Val::Empty, |i| Val::Text(self.shop.resources[i].clone()))),
            (Val::Empty, "image" | "ammo") => Ok(Val::Empty),
            _ => Err(format!("unknown field {obj:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(PLAYER), "clearinventory", []) => {
                self.items.clear();
                self.cleared = true;
            }
            (Some(PLAYER), "getdatablock", []) => return Ok(Val::Object(ARMOUR)),
            (Some(PLAYER), "getdamagelevel", []) => return Ok(Val::Num(self.damage)),
            (Some(PLAYER), "setdamagelevel", [Val::Num(n)]) => self.damage = *n,
            (Some(PLAYER), "setarmor", [Val::Text(class)]) => {
                self.profile = CLASSES
                    .iter()
                    .position(|c| c.eq_ignore_ascii_case(class))
                    .ok_or("unsupported armour")?
            }
            (Some(PLAYER), "getmountedimage", [_]) => {
                return Ok(if self.previous.is_some() {
                    Val::Object(PREVIOUS)
                } else {
                    Val::Num(0.)
                })
            }
            (Some(PLAYER), "setinventory" | "incinventory", [item, amount]) => {
                let key = item.text()?.to_lowercase();
                let n = amount.number()?;
                if !(0. ..=65535.).contains(&n) {
                    return Err("invalid inventory amount".into());
                }
                let old = if name == "incinventory" {
                    self.count(&key)
                } else {
                    0
                };
                let limit = super::ammo::limit(
                    &self.shop.capacity,
                    &key,
                    self.limit(&key),
                    self.shop.bonus.get(&key).copied().unwrap_or(0),
                    self.count("ammopack") > 0,
                )?;
                let amount = limit.min(old + n as u32);
                if self.count(&key) != amount {
                    if let Some(weapon) = Weapon::from_item(&key) {
                        let i = weapon as usize;
                        self.weapon_events.push(WeaponEvent::Item(i, amount));
                    } else if let Some(i) = self.shop.resources.iter().position(|r| r == &key) {
                        self.weapon_events.push(WeaponEvent::Ammo(i, amount));
                    }
                }
                self.items.insert(key, amount);
            }
            (
                None,
                "messageclient",
                [Val::Object(CLIENT), Val::Text(cmd), _, _, row, label, list, kind, _, tail @ ..],
            ) if cmd.eq_ignore_ascii_case("SetLineHud") => {
                let mut choices = list.text()?;
                if let Some(rest) = tail.first() {
                    choices.push_str(&rest.text()?);
                }
                self.labels
                    .insert(row.number()? as usize, (label.text()?, kind.text()?));
                self.rows.insert(row.number()? as usize, choices);
            }
            (None, "messageclient", [Val::Object(CLIENT), Val::Text(cmd), _, _, row])
                if cmd.eq_ignore_ascii_case("RemoveLineHud") =>
            {
                self.labels.remove(&(row.number()? as usize));
                self.rows.remove(&(row.number()? as usize));
            }
            (Some(CLIENT), "setweaponshudclearall", []) => {
                self.weapon_events.push(WeaponEvent::Clear)
            }
            (Some(CLIENT), "clearbackpackicon", []) | (None, "messageclient", _) => {}
            (None, "clientgroup.getcount", []) => return Ok(Val::Num(0.)),
            _ => return Err(format!("unsupported inventory call {id:?}.{name} {args:?}")),
        }
        Ok(Val::Empty)
    }
}

// Headless and paired selection use loadFavorite without an open GUI.
#[derive(Default)]
struct Menu {
    labels: Vec<String>,
    selected: Option<usize>,
}
impl Native for Menu {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        if name == "$hud[inventoryscreen]" {
            Ok(Val::Empty)
        } else {
            Err(format!("unknown menu variable {name}"))
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "isobject", [Val::Empty]) => Ok(Val::Num(0.)),
            (None, "commandtoserver", [Val::Text(cmd), Val::Text(line)])
                if cmd.eq_ignore_ascii_case("setClientFav") =>
            {
                self.selected = self.labels.iter().position(|s| s == line).map(|n| n + 1);
                Ok(Val::Empty)
            }
            _ => Err(format!("unknown menu call {name}")),
        }
    }
}

#[test]
#[ignore = "requires the local base game installer"]
fn quick_pack_uses_paired_fields_and_scripted_restrictions() {
    #[derive(Default)]
    struct ClosedHud {
        sent: Vec<String>,
    }
    impl Native for ClosedHud {
        fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
            match (id, name, args) {
                (None, "isobject", [Val::Empty]) => Ok(Val::Num(0.)),
                (None, "commandtoserver", [Val::Text(cmd), Val::Text(list)])
                    if cmd.eq_ignore_ascii_case("setClientFav") =>
                {
                    self.sent.push(list.clone());
                    Ok(Val::Empty)
                }
                (None, "addmessagehudline", [Val::Text(_)]) => Ok(Val::Empty),
                _ => Err(format!("unexpected HUD call {name}")),
            }
        }
    }
    let mut source = String::new();
    crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |file, data| {
        if file == super::favourites::CLIENT[1] {
            source = data.iter().copied().map(char::from).collect();
        }
    })
    .unwrap();
    let run = |script: &str, pack: &str| {
        let mut defs = Definitions::default();
        defs.callbacks(script).unwrap();
        let code = Program::load(&defs, "addQuickPackFavorite").unwrap();
        let mut fields = Fields::default();
        fields.global("$Hud[inventoryScreen]", Val::Object(1));
        fields.put(1, "staticData[1,1]", Val::Empty);
        fields.global("$pref::FavCurrentSelect", Val::Num(2.));
        fields.global(
            "$pref::Favorite[2]",
            Val::Text("Armor\tScout\tPack\tRepair Pack\tWeapon\tSpinfusor".into()),
        );
        let mut hud = ClosedHud::default();
        code.run(&mut hud, &mut fields, &[Val::Text(pack.into()), Val::Empty])
            .unwrap();
        hud.sent
    };
    assert_eq!(
        run(&source, "Energy Pack"),
        ["Armor\tScout\tPack\tEnergy Pack\tWeapon\tSpinfusor\t"]
    );
    assert!(run(&source, "Inventory Station").is_empty());
    let edited = source.replace("Inventory Station", "Energy Pack");
    assert!(run(&edited, "Energy Pack").is_empty());
}
