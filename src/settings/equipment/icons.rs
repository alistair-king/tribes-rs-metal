//! Backpack HUD commands from hud.cs. Keep image identifiers tied to the
//! preloaded viewer assets, never open a path supplied by a live callback.
use super::{Definitions, Fields, Native, Program, Val, CLIENT};
use crate::settings::{pack::ITEMS, Pack};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(crate) struct Icons {
    pub layout: BackpackPanel,
    globals: Fields,
    select: Program,
    clear: Program,
    commands: BTreeMap<String, Program>,
}

#[derive(Default)]
struct Hud {
    selection: Option<(String, Vec<Val>)>,
    bitmap: Option<String>,
    visible: Option<bool>,
    frame: bool,
}
impl Native for Hud {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "itemdataname" | "bitmapname" => Ok(Val::Text(key.into())),
            "backpackframe" => Ok(Val::Object(10)),
            _ => Err(format!("unknown backpack HUD symbol {key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "commandtoclient", [Object(CLIENT), Text(command), rest @ ..]) => {
                self.selection = Some((command.clone(), rest.to_vec()));
            }
            (None, "backpackicon.setbitmap", [Text(path)]) => self.bitmap = Some(path.clone()),
            (None, "backpackicon.setvisible", [value]) => self.visible = Some(value.truth()),
            (None, "backpackframe.setvisible", [v]) => self.frame = v.truth(),
            (None, "backpacktext.setvisible" | "backpacktext.setvalue", [_]) => {}
            _ => return Err(format!("unsupported backpack HUD call {name} {args:?}")),
        }
        Ok(Empty)
    }
}
impl Icons {
    pub fn read(defs: &Definitions, gui: &[&str]) -> Result<Self, String> {
        let mut globals = Fields::default();
        Program::load(defs, "__backpackHudGlobals")?.run(&mut Hud::default(), &mut globals, &[])?;
        let mut commands = BTreeMap::new();
        for name in defs.functions.keys() {
            if let Some(cmd) = name.strip_prefix("clientcmdset") {
                if cmd == "satchelarmed"
                    || cmd == "backpackhuditem"
                    || cmd.ends_with("iconon")
                    || cmd.ends_with("iconoff")
                {
                    commands.insert(format!("set{cmd}"), Program::load(defs, name)?);
                }
            }
        }
        Ok(Self {
            layout: BackpackPanel::read(gui)?,
            globals,
            clear: Program::load(defs, "GameConnection::clearBackpackIcon")?,
            select: Program::load(defs, "GameConnection::setBackpackHudItem")?,
            commands,
        })
    }
    pub fn select(
        &self,
        pack: Option<Pack>,
        visibility: &mut super::Visibility,
    ) -> Result<u32, String> {
        self.select_name(pack.map(|kind| ITEMS[kind as usize]), visibility)
    }
    pub(crate) fn select_name(
        &self,
        pack: Option<&str>,
        visibility: &mut super::Visibility,
    ) -> Result<u32, String> {
        let mut host = Hud::default();
        let client = Val::Object(CLIENT);
        let mut fields = self.globals.clone();
        if let Some(kind) = pack {
            self.select.run(
                &mut host,
                &mut fields,
                &[client, Val::Text(kind.into()), Val::Num(1.)],
            )?;
        } else {
            self.clear.run(&mut host, &mut fields, &[client])?;
        }
        let (command, args) = host
            .selection
            .ok_or_else(|| format!("no HUD item for {pack:?}"))?;
        self.apply(&command, &args, Some(visibility))
    }
    pub fn dispatch(&self, command: &str, args: &[Val]) -> Result<u32, String> {
        self.apply(command, args, None)
    }
    fn apply(
        &self,
        command: &str,
        args: &[Val],
        visibility: Option<&mut super::Visibility>,
    ) -> Result<u32, String> {
        let code = self
            .commands
            .get(&command.to_ascii_lowercase())
            .ok_or_else(|| format!("unsupported pack HUD command {command}"))?;
        let mut host = Hud::default();
        let mut fields = self.globals.clone();
        code.run(&mut host, &mut fields, args)?;
        if let Some(state) = visibility {
            state.backpack(fields.get(10, "pack").is_some_and(Val::truth), host.frame);
        }
        let path = host
            .bitmap
            .ok_or_else(|| format!("no bitmap in {command}"))?;
        if path.is_empty() || host.visible == Some(false) {
            return Ok(0);
        }
        let key = format!("textures/{path}.png");
        crate::PLAYER_PATHS[..crate::PLAYER_IMAGES]
            .iter()
            .position(|asset| {
                (asset.starts_with("textures/gui/hud_new_pack")
                    || asset.starts_with("textures/gui/hud_satchel_"))
                    && asset.eq_ignore_ascii_case(&key)
            })
            .map(|index| index as u32)
            .ok_or_else(|| format!("unavailable pack HUD bitmap {path}"))
    }
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct BackpackPanel {
    pub margin: [f32; 2],
    pub extent: [f32; 2],
    pub icon: [f32; 2],
    pub icon_size: [f32; 2],
    pub text: [f32; 2],
    pub text_size: [f32; 2],
    pub background: u32,
    pub count: u32,
}
impl BackpackPanel {
    fn read(gui: &[&str]) -> Result<Self, String> {
        let root = super::gui_fields(gui, "GameTSCtrl", "PlayGui")?;
        let frame = super::gui_fields(gui, "GuiBitmapCtrl", "backpackFrame")?;
        let icon = super::gui_fields(gui, "GuiBitmapCtrl", "backpackIcon")?;
        let text = super::gui_fields(gui, "GuiTextCtrl", "backpackText")?;
        let pair =
            |s: &str| crate::interior::vector::<2>(s).map_err(|_| "invalid pack coordinates");
        let screen = pair(root("extent")?)?;
        let pos = pair(frame("position")?)?;
        let extent = pair(frame("extent")?)?;
        if frame("horizSizing")? != "left" || frame("vertSizing")? != "top" {
            return Err("unsupported backpack alignment".into());
        }
        Ok(Self {
            margin: std::array::from_fn(|i| screen[i] - pos[i] - extent[i]),
            extent,
            icon: pair(icon("position")?)?,
            icon_size: pair(icon("extent")?)?,
            text: pair(text("position")?)?,
            text_size: pair(text("extent")?)?,
            count: 0,
            background: super::weapons::Weapons::asset(frame("bitmap")?, "hud_")?
                .ok_or("missing backpack background")?,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the local base game installer"]
    fn backpack_table_selects_all_carried_icons_and_clears() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let icons = &settings.equipment.as_ref().unwrap().icons;
        let mut visibility = crate::settings::equipment::Visibility::default();
        for (pack, suffix) in [
            (Pack::Ammo, "ammo"),
            (Pack::Energy, "energy"),
            (Pack::Repair, "repair"),
            (Pack::Shield, "shield"),
            (Pack::Cloak, "cloak"),
            (Pack::Jammer, "sensjam"),
            (Pack::Motion, "motionsens"),
            (Pack::Pulse, "radar"),
            (Pack::Inventory, "inventory"),
            (Pack::Satchel, "satchel"),
            (Pack::Landspike, "turretout"),
            (Pack::SpiderClamp, "turretin"),
        ] {
            let icon = icons.select(Some(pack), &mut visibility).unwrap();
            assert!(visibility.visible("backpackframe"));
            let path = crate::PLAYER_PATHS[icon as usize];
            assert_eq!(path, format!("textures/gui/hud_new_pack{suffix}.png"));
            assert!(inv.asset(path).unwrap().starts_with(b"\x89PNG"));
        }
        assert_eq!(icons.select(None, &mut visibility).unwrap(), 0);
        assert!(!visibility.visible("backpackframe"));
        let display = &settings.equipment.as_ref().unwrap().display;
        display.menu(&mut visibility, true).unwrap();
        display.menu(&mut visibility, false).unwrap();
        assert!(!visibility.visible("backpackframe"));
    }
}
