//! Project the default equip and committed station inventory onto HudInventory.
//! The practice arsenal and mounted weapon remain independently selectable.
use super::*;
use crate::settings::pack_transfer::Stock;
const DATA: u32 = 40;
#[derive(Debug)]
pub(crate) struct Hand {
    equip: Program,
    capacity: Program,
    limits: BTreeMap<String, u32>,
    icons: BTreeMap<u32, u32>,
    empty: WeaponPanel,
    slots: Vec<u32>,
    names: Vec<String>,
    fields: Fields,
    change: Program,
    amount: Program,
    clear: Program,
    item: Program,
}
#[derive(Default)]
struct Host {
    panel: WeaponPanel,
    icons: BTreeMap<u32, u32>,
    background: Option<u32>,
    slots: Vec<u32>,
    items: BTreeMap<String, u32>,
    current: String,
    frame: Option<bool>,
    clear_icon: bool,
    commands: Vec<(String, Vec<Val>)>,
}
impl Host {
    fn finish(mut self) -> WeaponPanel {
        self.slots.sort_unstable();
        let rows = std::mem::take(&mut self.panel.rows);
        self.panel.count = self.slots.len() as u32;
        for (row, slot) in self.panel.rows.iter_mut().zip(self.slots) {
            *row = rows[slot as usize];
        }
        self.panel
    }
}
impl Native for Host {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        if key == "backpackframe" {
            return Ok(Val::Object(10));
        }
        if !key.starts_with(['$', '%']) {
            Ok(Val::Text(key.into()))
        } else {
            Err(format!("unbound inventory HUD field {key}"))
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "commandtoclient", [Object(CLIENT), Text(cmd), rest @ ..]) => self
                .commands
                .push((cmd.to_ascii_lowercase(), rest.to_vec())),
            (Some(PLAYER), "setinventory", [item, amount]) => {
                self.items
                    .insert(item.text()?.to_ascii_lowercase(), amount.number()? as u32);
            }
            (Some(PLAYER), "use", [_]) => {}
            (Some(PLAYER), "getclassname", []) => return Ok(Text("Player".into())),
            (Some(DATA), "getname", []) => return Ok(Text(self.current.clone())),
            (None, "inventoryhud.setinventorybitmap", [Num(slot), Text(path)]) => {
                self.icons.insert(
                    *slot as u32,
                    Weapons::asset(path, "hud_")?.ok_or("missing inventory icon")?,
                );
            }
            (None, "inventoryhud.setbackgroundbitmap", [Text(path)]) => {
                self.background = Weapons::asset(path, "hud_")?
            }
            (None, "inventoryhud.addinventory", [Num(slot), Num(n)]) => {
                let slot = *slot as u32;
                if !self.slots.contains(&slot) {
                    self.slots.push(slot);
                    let row = self
                        .panel
                        .rows
                        .get_mut(slot as usize)
                        .ok_or("unsupported inventory slot")?;
                    row.icon = *self
                        .icons
                        .get(&slot)
                        .ok_or("inventory slot without bitmap")?;
                    row.ammo = *n as i32;
                }
            }
            (None, "inventoryhud.clearall", []) => self.slots.clear(),
            (None, "inventoryhud.removeinventory", [Num(slot)]) => {
                self.slots.retain(|&s| s != *slot as u32)
            }
            (None, "backpackicon.setbitmap", [Text(v)]) if v.is_empty() => self.clear_icon = true,
            (None, "backpackframe.setvisible", [v]) => self.frame = Some(v.truth()),
            (None, "backpacktext.setvalue", [Text(v)]) if v.is_empty() => {}
            (None, "backpacktext.setvisible", [v]) if !v.truth() => {}
            (None, "inventoryhud.setamount", [Num(slot), Num(n)]) => {
                let row = self
                    .panel
                    .rows
                    .get_mut(*slot as usize)
                    .ok_or("unknown inventory counter")?;
                row.ammo = *n as i32;
            }
            _ => {
                return Err(format!(
                    "unsupported inventory HUD call {id:?}.{name} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}
impl Hand {
    pub fn read(
        defs: &Definitions,
        gui: &[&str],
        globals: &Fields,
        setup: &[(String, Vec<Val>)],
    ) -> Result<Self, String> {
        let mut fields = globals.clone();
        fields.put(PLAYER, "client", Val::Object(CLIENT));
        fields.put(CLIENT, "player", Val::Object(PLAYER));
        let mut host = Host::default();
        let bitmap = Program::load(defs, "clientCmdSetInventoryHudBitmap")?;
        let background = Program::load(defs, "clientCmdSetInventoryHudBackGroundBmp")?;
        for (name, args) in setup {
            let program = match name.as_str() {
                "setinventoryhudbitmap" => &bitmap,
                "setinventoryhudbackgroundbmp" => &background,
                _ => continue,
            };
            program.forward(&mut host, &mut fields, args)?;
        }
        host.panel =
            WeaponPanel::layout(gui, [host.background; 3], "HudInventory", "inventoryHud")?;
        let equip = Program::objects(
            defs,
            "DefaultGame::equip",
            &[("", CLIENT, "GameConnection")],
        )?;
        let item = Program::load(defs, "clientCmdSetInventoryHudItem")?;
        let count = fields
            .global_value("$InventoryHudCount")
            .ok_or("missing inventory HUD count")?
            .number()?;
        if !(0.0..=256.).contains(&count) || count.fract() != 0. {
            return Err("invalid inventory HUD count".into());
        }
        let names = (0..count as usize)
            .map(|i| {
                fields
                    .global_value(&format!("$InventoryHudData[{i},itemDataName]"))
                    .ok_or("missing inventory HUD item")?
                    .text()
                    .map(|s| s.to_ascii_lowercase())
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut limits = BTreeMap::new();
        for name in &names {
            let key = format!("max[{name}]");
            if defs
                .survey
                .optional_field("LightMaleHumanArmor", &key)?
                .is_some()
            {
                limits.insert(
                    name.clone(),
                    Data(defs, "LightMaleHumanArmor").number(&key, 0., 65535.)? as u32,
                );
            }
        }
        let mut result = Self {
            slots: Vec::new(),
            names,
            equip,
            limits,
            icons: host.icons,
            capacity: Program::load(defs, "Player::maxInventory")?,
            empty: host.panel,
            fields,
            change: Program::objects(
                defs,
                "HandInventory::onInventory",
                &[("", CLIENT, "GameConnection")],
            )?,
            item,
            clear: Program::load(defs, "clientCmdSetInventoryHudClearAll")?,
            amount: Program::load(defs, "clientCmdSetInventoryHudAmount")?,
        };
        let (mut initial, stock) = result.equipped()?;
        // Keep the sparse slot IDs until the display rows are packed for AppKit.
        initial.slots.sort_unstable();
        result.slots = initial.slots.clone();
        result.empty = initial.panel;
        result.populate(initial, &stock.items)?;
        Ok(result)
    }
    fn equipped(&self) -> Result<(Host, Stock), String> {
        let mut host = Host {
            panel: self.empty,
            icons: self.icons.clone(),
            ..Default::default()
        };
        let mut fields = self.fields.clone();
        self.equip.run(
            &mut host,
            &mut fields,
            &[Val::Object(GAME), Val::Object(PLAYER)],
        )?;
        for (name, args) in std::mem::take(&mut host.commands) {
            match name.as_str() {
                "setinventoryhuditem" => self.item.forward(&mut host, &mut fields, &args)?,
                "setbackpackhuditem" => {} // The subsequent kit selection owns the pack.
                _ => return Err(format!("unexpected equip command {name}")),
            }
        }
        let mut items = self.counts(&host.items);
        for (name, amount) in &mut items {
            if *amount > 0 {
                let base = *self
                    .limits
                    .get(name)
                    .ok_or_else(|| format!("missing capacity for {name}"))?;
                *amount = (*amount).min(crate::settings::ammo::limit(
                    &self.capacity,
                    name,
                    base,
                    0,
                    false,
                )?);
            }
        }
        Ok((host, Stock { items, mine: None }))
    }
    pub fn spawn(&self) -> Result<(Stock, WeaponPanel), String> {
        let (host, stock) = self.equipped()?;
        let panel = self.populate(host, &stock.items)?;
        Ok((stock, panel))
    }
    pub fn globals(&self) -> Fields {
        self.fields.globals_only()
    }
    pub fn death_commands(
        &self,
        commands: &[(String, Vec<Val>)],
        panel: &mut WeaponPanel,
        visibility: &mut crate::settings::equipment::Visibility,
        icon: &mut u32,
    ) -> Result<(), String> {
        let mut host = Host {
            panel: self.empty,
            icons: self.icons.clone(),
            slots: self.slots.clone(),
            ..Default::default()
        };
        for (&slot, row) in host.slots.iter().zip(panel.rows) {
            host.panel.rows[slot as usize] = row;
        }
        let mut fields = self.fields.clone();
        for (cmd, args) in commands {
            let program = match cmd.as_str() {
                "setinventoryhudclearall" => &self.clear,
                "setinventoryhuditem" => &self.item,
                "setinventoryhudamount" => &self.amount,
                _ => continue,
            };
            program.forward(&mut host, &mut fields, args)?;
        }
        if let Some(visible) = host.frame {
            visibility.backpack(fields.get(10, "pack").is_some_and(Val::truth), visible)
        }
        if host.clear_icon {
            *icon = 0
        }
        *panel = host.finish();
        Ok(())
    }
    pub fn counts(&self, items: &BTreeMap<String, u32>) -> BTreeMap<String, u32> {
        self.names
            .iter()
            .map(|name| (name.clone(), items.get(name).copied().unwrap_or_default()))
            .collect()
    }
    pub fn purchase(&self, items: &BTreeMap<String, u32>) -> Result<WeaponPanel, String> {
        let host = Host {
            panel: self.empty,
            slots: self.slots.clone(),
            ..Default::default()
        };
        self.populate(host, items)
    }
    fn populate(
        &self,
        mut host: Host,
        items: &BTreeMap<String, u32>,
    ) -> Result<WeaponPanel, String> {
        let mut fields = self.fields.clone();
        for name in &self.names {
            let Some(&n) = items.get(name) else { continue };
            if n == 0 {
                continue;
            }
            host.current = name.clone();
            self.change.run(
                &mut host,
                &mut fields,
                &[Val::Object(DATA), Val::Object(PLAYER), Val::Num(n as f32)],
            )?;
        }
        for (name, args) in std::mem::take(&mut host.commands) {
            if name != "setinventoryhudamount" {
                return Err(format!("unexpected hand item command {name}"));
            }
            self.amount.forward(&mut host, &mut fields, &args)?;
        }
        Ok(host.finish())
    }
}
