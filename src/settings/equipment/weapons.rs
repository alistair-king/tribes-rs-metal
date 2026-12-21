//! Execute the weapon HUD setup, mount and inventory callbacks. The overlay
//! consumes their bitmap and text writes independently of simulation ammo.
use super::{Definitions, Fields, Native, Program, Val, CLIENT, PLAYER};
use crate::combat::WeaponTable;
mod hand;
use crate::settings::Data;
use std::collections::BTreeMap;

const IMAGE: u32 = 20;
const GAME: u32 = 21;
const POWER_UP: u32 = 22;
const POWER_DOWN: u32 = 23;
const ITEM: u32 = 26;
const AMMO: u32 = ITEM + crate::combat::Weapon::ALL.len() as u32;

// Preserve the order of the station's native requests until the exchange commits.
#[derive(Debug, Clone, Copy)]
pub(crate) enum WeaponEvent {
    Clear,
    Item(usize, u32),
    Ammo(usize, u32),
}
#[derive(Debug)]
enum ListOp {
    Add(u32, i32),
    Ammo(u32, i32),
    Remove(u32),
    Clear,
}
#[derive(Debug)]
pub(crate) struct Weapons {
    pub hand: hand::Hand,
    layout: WeaponPanel,
    icons: BTreeMap<u32, u32>,
    slot: f32,
    bitmaps: BTreeMap<u32, String>,
    clear: Program,
    clear_client: Program,
    item_client: Program,
    count: Program,
    slot_ammo: Program,
    fields: Fields,
    images: Vec<Image>,
    active: Program,
    activate: Program,
    repair: Program,
    remove: Program,
}
#[derive(Debug)]
struct Image {
    item: String,
    ammo: String,
    arm_thread: Val,
    delete_last: Val,
    mount: Program,
    unmount: Program,
    inventory: Option<Program>,
    acquired: Program,
}
#[derive(Default, Clone, Debug)]
pub(crate) struct WeaponHud {
    pub reticle: Option<u32>,
    pub frame: Option<bool>,
    active: Option<(u32, u32)>,
    pub text: String,
    slots: Vec<u32>,
    counts: BTreeMap<u32, i32>,
}

impl WeaponHud {
    pub fn icon(&self) -> Option<u32> {
        let (slot, icon) = self.active?;
        self.slots.contains(&slot).then_some(icon)
    }
    pub fn list(&self) -> impl Iterator<Item = (u32, i32)> + '_ {
        self.slots.iter().map(|&slot| (slot, self.counts[&slot]))
    }
    fn apply(&mut self, op: ListOp) {
        match op {
            ListOp::Clear => {
                self.slots.clear();
                self.counts.clear();
            }
            ListOp::Add(slot, amount) => {
                if !self.slots.contains(&slot) {
                    self.slots.push(slot);
                }
                self.counts.insert(slot, amount);
            }
            ListOp::Ammo(slot, amount) => {
                self.counts.insert(slot, amount);
            }
            ListOp::Remove(slot) => {
                self.slots.retain(|&s| s != slot);
                self.counts.remove(&slot);
            }
        }
    }
}

#[derive(Default)]
struct Host<'a> {
    bitmaps: BTreeMap<u32, String>,
    active: Option<i32>,
    count: Option<String>,
    list: Vec<ListOp>,
    images: &'a [Image],
    mounted_slot: Option<f32>,
    dead: bool,
    table: bool,
    ammo: u32,
    panel: [Option<u32>; 3],
    commands: Vec<(String, Vec<Val>)>,
    bitmap: Option<String>,
    frame: Option<bool>,
}
impl Native for Host<'_> {
    fn named_receiver(&self, name: &str) -> Option<u32> {
        self.images
            .iter()
            .position(|image| !image.ammo.is_empty() && image.ammo.eq_ignore_ascii_case(name))
            .map(|i| AMMO + i as u32)
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Val::Num(0.), "ammo") => Ok(Val::Empty),
            _ => Err(format!("unbound HUD field {obj:?}.{key}")),
        }
    }
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            // Bare identifiers in the HUD tables are item names and index labels.
            name if self.table && !name.starts_with(['$', '%']) => Ok(Val::Text(name.into())),
            "look" | "itemdataname" | "bitmapname" | "reticle" | "visible" | "slot" => {
                Ok(Val::Text(key.into()))
            }
            "ammodataname" => Ok(Val::Text(key.into())),
            name if name.starts_with("$weaponshuddata[") => Ok(Val::Empty),
            name if name.starts_with("$weaponnames[") => Ok(Val::Empty),
            _ => Err(format!("unknown weapon HUD symbol {key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "commandtoclient", [Object(CLIENT), Text(cmd), rest @ ..]) => {
                self.commands
                    .push((cmd.to_ascii_lowercase(), rest.to_vec()));
            }
            (Some(n @ (POWER_UP | POWER_DOWN)), "getid", []) => return Ok(Object(n)),
            (Some(PLAYER), "getclassname", []) => return Ok(Text("Player".into())),
            (Some(PLAYER), "getmountedimage", [Num(slot)]) => {
                return Ok(if Some(*slot) == self.mounted_slot {
                    Object(IMAGE)
                } else {
                    Num(0.)
                })
            }
            (Some(PLAYER), "getstate", []) => {
                return Ok(Text(if self.dead { "Dead" } else { "Move" }.into()))
            }
            (Some(PLAYER), "getmountslot", [Empty]) => return Ok(Num(-1.)),
            (Some(n), "getid", []) if n >= AMMO => return Ok(Num(n as f32)),
            (Some(n), "getname", []) if (ITEM..AMMO).contains(&n) => {
                let image = self
                    .images
                    .get((n - ITEM) as usize)
                    .ok_or("unknown HUD weapon")?;
                return Ok(Text(image.item.clone()));
            }
            (Some(n), "getname", []) if n >= AMMO => {
                let image = self
                    .images
                    .get((n - AMMO) as usize)
                    .ok_or("unknown HUD ammo")?;
                return Ok(Text(image.ammo.clone()));
            }
            (None, "isobject", [Val::Empty]) => return Ok(Num(0.)),
            (None, "isobject", [Text(name)]) => {
                return Ok(Num(u8::from(self.named_receiver(name).is_some()).into()))
            }
            (None, "weaponshud.setbackgroundbitmap", [Text(path)]) => {
                self.panel[0] = Weapons::asset(path, "hud_")?
            }
            (None, "weaponshud.sethighlightbitmap", [Text(path)]) => {
                self.panel[1] = Weapons::asset(path, "hud_")?
            }
            (None, "weaponshud.setinfiniteammobitmap", [Text(path)]) => {
                self.panel[2] = Weapons::asset(path, "hud_")?
            }
            (None, "weaponshud.setweaponbitmap", [Num(slot), Text(path)]) => {
                self.bitmaps.insert(*slot as u32, path.clone());
            }
            (None, "weaponshud.setactiveweapon", [Num(slot)]) => self.active = Some(*slot as i32),
            (None, "weaponshud.addweapon", [Num(slot), Num(amount)]) => {
                self.list.push(ListOp::Add(*slot as u32, *amount as i32))
            }
            (None, "weaponshud.removeweapon", [Num(slot)]) => {
                self.list.push(ListOp::Remove(*slot as u32))
            }
            (None, "weaponshud.clearall", []) => self.list.push(ListOp::Clear),
            (None, "weaponshud.setammo", [Num(slot), Num(n)]) => {
                self.list.push(ListOp::Ammo(*slot as u32, *n as i32))
            }
            (None, "ammohud.setvalue", [value]) => self.count = Some(value.text()?),
            (Some(PLAYER), "getinventory", [_]) => return Ok(Num(self.ammo as f32)),
            (Some(PLAYER), "setarmthread", [_]) | (Some(PLAYER), "setimageammo", [_, _]) => {}
            (None, "reticleframehud.setvisible", [visible]) => self.frame = Some(visible.truth()),
            (None, "reticlehud.setbitmap", [path]) => self.bitmap = Some(path.text()?),
            _ => {
                return Err(format!(
                    "unsupported weapon HUD call {id:?}.{name} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}
#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct WeaponPanel {
    pub margin: [f32; 2],
    pub extent: [f32; 2],
    pub background: [f32; 2],
    pub highlight: [f32; 2],
    pub icon: [f32; 2],
    pub ammo: [f32; 2],
    pub spacing: f32,
    pub opacity: f32,
    pub textures: [u32; 3],
    pub count: u32,
    pub rows: WeaponTable<WeaponRow>,
}
#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct WeaponRow {
    pub icon: u32,
    pub ammo: i32,
    pub active: u32,
}
impl WeaponPanel {
    fn read(gui: &[&str], textures: [Option<u32>; 3]) -> Result<Self, String> {
        Self::layout(gui, textures, "HudWeapons", "weaponsHud")
    }
    fn layout(
        gui: &[&str],
        textures: [Option<u32>; 3],
        class: &str,
        name: &str,
    ) -> Result<Self, String> {
        let root = super::gui_fields(gui, "GameTSCtrl", "PlayGui")?;
        let field = super::gui_fields(gui, class, name)?;
        let pair = |text: &str| {
            crate::interior::vector::<2>(text)
                .map_err(|_| format!("invalid HUD coordinates {text}"))
        };
        let screen = pair(root("extent")?)?;
        let pos = pair(field("position")?)?;
        let extent = pair(field("extent")?)?;
        let spacing = field("backGroundSpace")?
            .parse::<f32>()
            .map_err(|_| "invalid weapon spacing")?;
        let opacity = field("opacity")?
            .parse::<f32>()
            .map_err(|_| "invalid weapon opacity")?;
        if field("horizSizing")? != "left"
            || field("vertSizing")? != "top"
            || !extent.iter().all(|v| (1.0..=4096.).contains(v))
            || !(0.0..=1.).contains(&opacity)
            || !(0.0..=4096.).contains(&spacing)
        {
            return Err("unsupported weaponsHud layout".into());
        }
        let [Some(bg), Some(hi), Some(inf)] = textures else {
            return Err("incomplete weaponsHud setup".into());
        };
        Ok(Self {
            margin: std::array::from_fn(|i| screen[i] - pos[i] - extent[i]),
            extent,
            background: pair(field("backGroundOffset")?)?,
            highlight: pair(field("highLightOffset")?)?,
            icon: pair(field("iconOffset")?)?,
            ammo: pair(field("ammoOffset")?)?,
            spacing,
            opacity: if field("visible")? == "1" {
                opacity
            } else {
                0.
            },
            textures: [bg, hi, inf],
            ..Self::default()
        })
    }
}
impl Weapons {
    pub fn panel(&self, hud: &WeaponHud) -> WeaponPanel {
        let mut panel = self.layout;
        for (row, (slot, ammo)) in panel.rows.iter_mut().zip(hud.list()) {
            *row = WeaponRow {
                icon: self.icons.get(&slot).copied().unwrap_or(u32::MAX),
                ammo,
                active: hud.active.is_some_and(|(id, _)| id == slot).into(),
            };
            panel.count += 1;
        }
        panel
    }
    pub fn read(
        defs: &Definitions,
        client: &Definitions,
        graphs: &WeaponTable<crate::image_state::Graph>,
        gui: &[&str],
    ) -> Result<Self, String> {
        let mut fields = Fields::default();
        let mut host = Host {
            table: true,
            ..Default::default()
        };
        Program::load(defs, "__weaponHudGlobals")?.run(&mut host, &mut fields, &[])?;
        Program::load(defs, "__inventoryHudGlobals")?.run(&mut host, &mut fields, &[])?;
        host.table = false;
        let setup = Program::objects(
            defs,
            "DefaultGame::setupClientHuds",
            &[
                ("", CLIENT, "GameConnection"),
                ("", GAME, "DefaultGame"),
                ("sPowerUp", POWER_UP, "AudioProfile"),
                ("sPowerDown", POWER_DOWN, "AudioProfile"),
            ],
        )?;
        setup.run(
            &mut host,
            &mut fields,
            &[Val::Object(GAME), Val::Object(CLIENT)],
        )?;
        let hand = hand::Hand::read(defs, gui, &fields, &host.commands)?;
        let bitmap = Program::load(defs, "clientCmdSetWeaponsHudBitmap")?;
        let background = Program::load(defs, "clientCmdSetWeaponsHudBackGroundBmp")?;
        let highlight = Program::load(defs, "clientCmdSetWeaponsHudHighLightBmp")?;
        let infinite = Program::load(defs, "clientCmdSetWeaponsHudInfiniteAmmoBmp")?;
        for (cmd, args) in std::mem::take(&mut host.commands) {
            // The other setup packets configure inventory panels and audio.
            let program = match cmd.as_str() {
                "setweaponshudbitmap" => &bitmap,
                "setweaponshudbackgroundbmp" => &background,
                "setweaponshudhighlightbmp" => &highlight,
                "setweaponshudinfiniteammobmp" => &infinite,
                _ => continue,
            };
            program.forward(&mut host, &mut fields, &args)?;
        }
        let mut images = Vec::new();
        for (i, graph) in graphs.iter().enumerate() {
            let image = Data(defs, &graph.name);
            let bind = |method| {
                Program::datablock_with_objects(
                    defs,
                    IMAGE,
                    &graph.name,
                    method,
                    &[("", CLIENT, "GameConnection")],
                    &[],
                )
            };
            images.push(Image {
                item: image.symbol("item")?.into(),
                ammo: image.ammunition()?.unwrap_or_default().into(),
                arm_thread: match defs.survey.optional_field(&graph.name, "armThread")? {
                    Some(crate::script::Value::Text(s) | crate::script::Value::Symbol(s)) => {
                        Val::Text(s.clone())
                    }
                    None => Val::Empty,
                    _ => return Err(format!("invalid arm thread for {}", graph.name)),
                },
                delete_last: if defs
                    .survey
                    .optional_field(&graph.name, "deleteLastProjectile")?
                    .is_some()
                {
                    Val::Num(image.flag("deleteLastProjectile")? as f32)
                } else {
                    Val::Empty
                },
                acquired: Program::datablock_with_objects(
                    defs,
                    ITEM + i as u32,
                    image.symbol("item")?,
                    "onInventory",
                    &[
                        ("", CLIENT, "GameConnection"),
                        ("Game", GAME, "DefaultGame"),
                    ],
                    &[],
                )?,
                inventory: image
                    .ammunition()?
                    .map(|ammo| {
                        Program::datablock_with_objects(
                            defs,
                            AMMO + i as u32,
                            ammo,
                            "onInventory",
                            &[("", CLIENT, "GameConnection")],
                            &[],
                        )
                    })
                    .transpose()?,
                mount: bind("onMount")?,
                unmount: bind("onUnmount")?,
            });
        }
        fields.put(PLAYER, "client", Val::Object(CLIENT));
        fields.put(CLIENT, "player", Val::Object(PLAYER));
        let slot = match defs.globals.get("$weaponslot") {
            Some(crate::script::Value::Number(n)) if n.fract() == 0. && (0.0..8.0).contains(n) => {
                *n as f32
            }
            _ => return Err("missing or invalid $WeaponSlot".into()),
        };
        Ok(Self {
            slot,
            fields,
            images,
            hand,
            layout: WeaponPanel::read(gui, host.panel)?,
            // The stock table also includes weapons outside this offline kit.
            icons: host
                .bitmaps
                .iter()
                .filter_map(|(&slot, path)| Some((slot, Self::asset(path, "hud_").ok()??)))
                .collect(),
            bitmaps: host.bitmaps,
            clear: Program::load(defs, "GameConnection::setWeaponsHudClearAll")?,
            clear_client: Program::load(defs, "clientCmdSetWeaponsHudClearAll")?,
            item_client: Program::load(defs, "clientCmdSetWeaponsHudItem")?,
            count: Program::load(defs, "clientCmdSetAmmoHudCount")?,
            slot_ammo: Program::load(defs, "clientCmdSetWeaponsHudAmmo")?,
            activate: Program::load(defs, "GameConnection::setWeaponsHudActive")?,
            active: Program::load(defs, "clientCmdSetWeaponsHudActive")?,
            repair: Program::load(defs, "clientCmdSetRepairReticle")?,
            remove: Program::load(client, "clientCmdRemoveReticle")?,
        })
    }
    pub fn exchange(
        &self,
        events: &[WeaponEvent],
        mounted: Option<crate::combat::Weapon>,
        display: &mut WeaponHud,
    ) -> Result<(), String> {
        let mut next = display.clone();
        let mut fields = self.fields.clone();
        for image in &self.images {
            if image.ammo.is_empty() {
                continue;
            }
            fields.put(PLAYER, &format!("inv[{}]", image.ammo), Val::Num(0.));
        }
        for &event in events {
            let mut host = Host {
                images: &self.images,
                ..Default::default()
            };
            match event {
                WeaponEvent::Clear => {
                    self.clear
                        .run(&mut host, &mut fields, &[Val::Object(CLIENT)])?;
                }
                WeaponEvent::Item(i, amount) => {
                    let id = ITEM + i as u32;
                    fields.put(id, "image", Val::Object(IMAGE));
                    self.images[i].acquired.run(
                        &mut host,
                        &mut fields,
                        &[
                            Val::Object(id),
                            Val::Object(PLAYER),
                            Val::Num(amount as f32),
                        ],
                    )?;
                }
                WeaponEvent::Ammo(i, amount) => {
                    fields.put(
                        PLAYER,
                        &format!("inv[{}]", self.images[i].ammo),
                        Val::Num(amount as f32),
                    );
                    self.inventory(i, amount, mounted, false, &mut next)?;
                    continue;
                }
            }
            self.deliver(host.commands, &mut next)?;
        }
        *display = next;
        Ok(())
    }
    pub fn restore_active(&self, item: Val, display: &mut WeaponHud) -> Result<(), String> {
        let mut host = Host::default();
        self.activate.forward(
            &mut host,
            &mut self.fields.clone(),
            &[Val::Object(CLIENT), item],
        )?;
        self.deliver(host.commands, display)
    }
    pub fn change(
        &self,
        weapon: crate::combat::Weapon,
        ammo: u32,
        mount: bool,
        display: &mut WeaponHud,
    ) -> Result<(), String> {
        let mut fields = self.fields.clone();
        let image = &self.images[weapon as usize];
        fields.put(PLAYER, "lastProjectile", Val::Empty);
        fields.put(IMAGE, "armThread", image.arm_thread.clone());
        fields.put(IMAGE, "deleteLastProjectile", image.delete_last.clone());
        fields.put(IMAGE, "item", Val::Text(image.item.clone()));
        fields.put(IMAGE, "ammo", Val::Text(image.ammo.clone()));
        let mut host = Host {
            mounted_slot: Some(self.slot),
            images: &self.images,
            ammo,
            ..Default::default()
        };
        let program = if mount { &image.mount } else { &image.unmount };
        program.run(
            &mut host,
            &mut fields,
            &[Val::Object(IMAGE), Val::Object(PLAYER), Val::Num(self.slot)],
        )?;
        self.deliver(host.commands, display)
    }
    pub fn inventory(
        &self,
        index: usize,
        amount: u32,
        mounted: Option<crate::combat::Weapon>,
        dead: bool,
        display: &mut WeaponHud,
    ) -> Result<(), String> {
        let mut fields = self.fields.clone();
        let data = AMMO + index as u32;
        fields.put(data, "image", Val::Empty);
        if let Some(weapon) = mounted {
            fields.put(
                IMAGE,
                "ammo",
                Val::Text(self.images[weapon as usize].ammo.clone()),
            );
        }
        let mut host = Host {
            images: &self.images,
            mounted_slot: mounted.map(|_| self.slot),
            dead,
            ..Default::default()
        };
        let Some(program) = &self.images[index].inventory else {
            return Ok(());
        };
        program.run(
            &mut host,
            &mut fields,
            &[
                Val::Object(data),
                Val::Object(PLAYER),
                Val::Num(amount as f32),
            ],
        )?;
        self.deliver(host.commands, display)
    }
    fn deliver(
        &self,
        commands: Vec<(String, Vec<Val>)>,
        display: &mut WeaponHud,
    ) -> Result<(), String> {
        let mut next = display.clone();
        for (cmd, args) in commands {
            self.dispatch(&cmd, &args, &mut next)?;
        }
        *display = next;
        Ok(())
    }
    pub fn dispatch(&self, cmd: &str, args: &[Val], display: &mut WeaponHud) -> Result<(), String> {
        let program = match cmd.to_ascii_lowercase().as_str() {
            "setweaponshuditem" => &self.item_client,
            "setweaponshudclearall" => &self.clear_client,
            "setweaponshudactive" => &self.active,
            "setrepairreticle" => &self.repair,
            "removereticle" => &self.remove,
            "setammohudcount" => &self.count,
            "setweaponshudammo" => &self.slot_ammo,
            _ => return Err(format!("unsupported weapon HUD command {cmd}")),
        };
        let mut host = Host::default();
        program.forward(&mut host, &mut self.fields.clone(), args)?;
        for op in host.list {
            display.apply(op);
        }
        if let Some(slot) = host.active {
            display.active = if slot < 0 {
                None
            } else {
                let path = self
                    .bitmaps
                    .get(&(slot as u32))
                    .ok_or_else(|| format!("no weapon HUD bitmap for slot {slot}"))?;
                Self::asset(path, "hud_")?.map(|icon| (slot as u32, icon))
            };
        }
        if host.frame.is_some() {
            display.frame = host.frame;
        }
        if let Some(path) = host.bitmap {
            display.reticle = Self::asset(&path, "ret_")?;
        }
        if let Some(text) = host.count {
            display.text = text;
        }
        Ok(())
    }
    pub(super) fn asset(path: &str, prefix: &str) -> Result<Option<u32>, String> {
        if path.is_empty() {
            return Ok(None);
        }
        let key = format!("textures/{path}.png");
        let index = crate::PLAYER_PATHS[..crate::PLAYER_IMAGES]
            .iter()
            .position(|asset| {
                asset.strip_prefix("textures/gui/").is_some_and(|s| {
                    s.starts_with(prefix) || (prefix == "ret_" && s.starts_with("hud_ret_"))
                }) && asset.eq_ignore_ascii_case(&key)
            })
            .ok_or_else(|| format!("unavailable HUD bitmap {path}"))?;
        Ok(Some(index as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::Weapon;
    #[test]
    fn weapon_panel_uses_parent_extent_and_local_offsets() {
        let source = r#"new GameTSCtrl(PlayGui) {
            extent="800 600";
            new HudWeapons(weaponsHud) {
                position="750 210"; extent="40 170"; horizSizing="left"; vertSizing="top";
                iconOffset="3 4"; ammoOffset="4 25"; backGroundOffset="1 2"; highLightOffset="2 1";
                backGroundSpace="3"; opacity="0.7"; visible="1";
            };
        };"#;
        let textures = [Some(2), Some(3), Some(4)];
        let gui = crate::script::lex(source).unwrap();
        let panel = WeaponPanel::read(&gui, textures).unwrap();
        assert_eq!(panel.margin, [10., 220.]);
        assert_eq!(panel.ammo, [4., 25.]);
        assert_eq!(panel.spacing, 3.);
        assert_eq!(panel.opacity, 0.7);
        assert!(WeaponPanel::read(&gui, [None; 3]).is_err());
        let invalid = source.replace("0.7", "NaN");
        assert!(WeaponPanel::read(&crate::script::lex(&invalid).unwrap(), textures).is_err());
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn inventory_updates_only_the_matching_counter_and_ignores_corpses() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let scripts = &settings.equipment.as_ref().unwrap().weapons;
        let mut hud = WeaponHud::default();
        scripts
            .exchange(
                &[
                    WeaponEvent::Clear,
                    WeaponEvent::Item(0, 1),
                    WeaponEvent::Ammo(0, 15),
                ],
                None,
                &mut hud,
            )
            .unwrap();
        scripts.change(Weapon::Disc, 15, true, &mut hud).unwrap();
        assert_eq!(hud.icon(), Some(5));
        assert_eq!(hud.text, "15");
        scripts
            .inventory(
                Weapon::Chain as usize,
                72,
                Some(Weapon::Disc),
                false,
                &mut hud,
            )
            .unwrap();
        assert_eq!(hud.counts.get(&2), Some(&72));
        assert_eq!(hud.text, "15");
        scripts
            .inventory(
                Weapon::Disc as usize,
                0,
                Some(Weapon::Disc),
                false,
                &mut hud,
            )
            .unwrap();
        assert_eq!(hud.text, "0");
        assert_eq!(hud.counts.get(&3), Some(&0));
        scripts
            .inventory(
                Weapon::Disc as usize,
                12,
                Some(Weapon::Disc),
                true,
                &mut hud,
            )
            .unwrap();
        assert_eq!(hud.counts.get(&3), Some(&0));
        assert_eq!(hud.text, "0");
        scripts.change(Weapon::Disc, 0, false, &mut hud).unwrap();
        assert_eq!(hud.text, "");
        assert_eq!(hud.icon(), None);
        scripts
            .inventory(Weapon::Disc as usize, 12, None, false, &mut hud)
            .unwrap();
        assert_eq!(hud.counts.get(&3), Some(&12));
        assert_eq!(hud.text, "");
        scripts.change(Weapon::Disc, 12, true, &mut hud).unwrap();
        assert_eq!(hud.text, "12");
        assert_eq!(hud.list().collect::<Vec<_>>(), [(3, 12)]);
        scripts
            .dispatch(
                "setWeaponsHudItem",
                &[Val::Num(3.), Val::Num(12.), Val::Num(0.)],
                &mut hud,
            )
            .unwrap();
        assert!(hud.list().next().is_none());
        assert_eq!(hud.icon(), None);
        scripts
            .exchange(
                &[
                    WeaponEvent::Item(0, 1),
                    WeaponEvent::Item(1, 1),
                    WeaponEvent::Item(0, 1),
                ],
                None,
                &mut hud,
            )
            .unwrap();
        assert_eq!(hud.list().collect::<Vec<_>>(), [(3, 0), (2, 0)]);
        scripts
            .exchange(&[WeaponEvent::Clear], None, &mut hud)
            .unwrap();
        assert_eq!(hud.list().count(), 0);
        assert!(hud.counts.is_empty());
    }
}
