//! Client HUD modes. The offline player has no vehicle, vote or action-map stack.
use super::{Definitions, Fields, Native, Program, Val};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(crate) struct Display {
    mode: Program,
    toggle: Program,
}
#[derive(Default, Debug, Clone)]
pub(crate) struct Visibility {
    controls: BTreeMap<String, bool>,
    menu: bool,
    pack: bool,
    maps: Vec<String>,
}
impl Visibility {
    pub fn backpack(&mut self, pack: bool, visible: bool) {
        self.pack = pack;
        self.controls
            .insert("backpackframe".into(), visible && !self.menu);
    }
    pub fn menu_open(&self) -> bool {
        self.menu
    }
    pub fn visible(&self, name: &str) -> bool {
        self.controls.get(name).copied().unwrap_or(true)
    }
}
const PLAY: u32 = 1;
impl Native for Visibility {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "bitmap" | "frame" | "movemap" | "passengerkeys" | "observerblockmap"
            | "observermap" | "pickteammap" | "halftimemap" | "controlactionmap" => {
                Ok(Val::Text(key.into()))
            }
            k if k.starts_with("$controlobjectreticle[") => Ok(Val::Empty),
            "backpackframe" | "votehud" => Ok(Val::Object(2)),
            // Named vehicle controls are absent in on-foot mode.
            key if key.starts_with('v') || matches!(key, "bombardierhud" | "turreteerhud") => {
                Ok(Val::Text(key.into()))
            }
            _ => Err(format!("unknown HUD symbol {key}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Val::Object(2), "pack") => Ok(Val::Num(u8::from(self.pack).into())),
            (Val::Object(2), "voting") => Ok(Val::Empty),
            _ => Err(format!("unsupported display field {obj:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "detag", [v]) => Ok(v.clone()),
            (None, "canvas.getcontent", []) => Ok(Object(PLAY)),
            (None, "isobject", [Object(PLAY)]) => Ok(Num(1.)),
            (None, "isobject", [Text(key)]) if key == "movemap" => Ok(Num(1.)),
            (None, "movemap.pop", []) => {
                self.maps.retain(|m| m != "movemap");
                Ok(Empty)
            }
            (None, "controlactionmap.push", []) => {
                self.maps.push("controlactionmap".into());
                Ok(Empty)
            }
            (None, "movemap.push", []) => {
                self.maps.push("movemap".into());
                Ok(Empty)
            }
            (None, "isobject", [Text(_)]) => Ok(Num(0.)),
            (Some(PLAY), "getname", []) => Ok(Text("PlayGui".into())),
            (None, "canvas.updatecursorstate", []) => Ok(Empty),
            (None, key, [v]) if key.ends_with(".setvisible") => {
                self.controls
                    .insert(key.trim_end_matches(".setvisible").into(), v.truth());
                Ok(Empty)
            }
            _ => Err(format!(
                "unsupported HUD display call {id:?}.{name} {args:?}"
            )),
        }
    }
}
impl Display {
    pub fn read(defs: &Definitions) -> Result<Self, String> {
        let this = Self {
            mode: Program::objects(
                defs,
                "ClientCmdSetHudMode",
                &[("PlayGui", PLAY, "GameTSCtrl")],
            )?,
            toggle: Program::load(defs, "ClientCmdTogglePlayHuds")?,
        };
        this.enter("Standard")?;
        Ok(this)
    }
    pub fn enter(&self, mode: &str) -> Result<Visibility, String> {
        self.enter_args(&[Val::Text(mode.into())])
    }
    pub fn enter_args(&self, args: &[Val]) -> Result<Visibility, String> {
        let mut state = Visibility::default();
        let mut fields = Fields::default();
        fields.global("$LaunchMode", Val::Empty);
        fields.put(PLAY, "hidecursor", Val::Num(1.));
        self.mode.forward(&mut state, &mut fields, args)?;
        Ok(state)
    }
    pub fn menu(&self, state: &mut Visibility, open: bool) -> Result<(), String> {
        if open == state.menu {
            return Ok(());
        }
        let mut next = state.clone();
        self.toggle.run(
            &mut next,
            &mut Fields::default(),
            &[Val::Num(u8::from(!open).into())],
        )?;
        next.menu = open;
        *state = next;
        Ok(())
    }
}
