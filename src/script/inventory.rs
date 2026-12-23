//! InventoryScreen client. GUI callbacks submit favourite strings to the
//! same server-side validation and purchase scripts used by stations.
use super::{
    runtime::{Fields, Native, Program, Val, Val::*},
    Definitions,
};
use crate::{
    settings::{
        purchase::{Client, Purchases},
        Settings,
    },
    Inventory,
};
use std::{collections::BTreeMap, sync::Arc};
const SCREEN: u32 = 1;
const ROOT: u32 = 2;
const LIST: u32 = 3;
const HUD_MAP: u32 = 500;
const SOUND_NAMES: [&str; 5] = [
    "hudinventoryactivatesound",
    "hudinventoryhumsound",
    "hudinventorydeactivatesound",
    "sbuttonover",
    "sbuttondown",
];
pub struct Sound<'a> {
    pub bytes: &'a [u8],
    pub volume: f32,
    pub looping: bool,
}
pub fn sounds(inv: &Inventory) -> Result<Vec<Sound<'_>>, String> {
    use super::Value;
    let mut defs = Definitions::default();
    defs.client_audio(&inv.resources["scripts/clientaudio.cs"])?;
    SOUND_NAMES
        .iter()
        .map(|name| {
            let Value::Text(file) = defs.survey.field(name, "filename")? else {
                return Err("missing sound".into());
            };
            let Value::Text(desc) = defs.survey.field(name, "description")? else {
                return Err("missing description".into());
            };
            let Value::Number(volume) = defs.survey.field(desc, "volume")? else {
                return Err("missing volume".into());
            };
            let looping = match defs.survey.field(desc, "isLooping")? {
                Value::Number(v) => *v != 0.,
                Value::Symbol(s) => s.eq_ignore_ascii_case("true"),
                _ => return Err("invalid GUI loop".into()),
            };
            Ok(Sound {
                bytes: inv
                    .asset(&format!("audio/{file}").to_ascii_lowercase())
                    .map_err(|e| e.to_string())?,
                volume: *volume as f32,
                looping,
            })
        })
        .collect()
}
const TAG: &str = "inventoryScreen";
type Rect = [usize; 4];
#[derive(Default)]
struct Control {
    class: String,
    props: BTreeMap<String, Val>,
    text: String,
    choices: Vec<(usize, String)>,
    selected: bool,
    replace: bool,
    active: bool,
}
#[derive(Default)]
struct Host {
    controls: BTreeMap<u32, Control>,
    sent: Option<String>,
    closed: bool,
    export: bool,
    map: bool,
    audio: u32,
}
impl Native for Host {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "hudmap" => Ok(Object(HUD_MAP)),
            "keyboard" | "escape" | "movemap" | "togglescorescreen" | "togglecommandermap" => {
                Ok(Text(key.into()))
            }
            k if SOUND_NAMES.contains(&k) => Ok(Text(k.into())),
            s if s.starts_with("$hudhandle[") => Ok(Empty),
            "inv_menu" | "inv_listmenu" | "invalid" => Ok(Text(key.into())),
            s if s.starts_with("$pref::favnames[") => Ok(Empty),
            _ => Err(format!("inventory lookup {key}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        if let Object(id) = obj {
            return Ok(self
                .controls
                .get(id)
                .and_then(|c| c.props.get(key))
                .cloned()
                .unwrap_or(Empty));
        }
        Err(format!("inventory field {obj:?}.{key}"))
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if class.text()?.eq_ignore_ascii_case("ActionMap") {
            self.map = true;
            return Ok(Object(HUD_MAP));
        }
        let id = LIST + self.controls.len() as u32;
        let text = fields.get("text").unwrap_or(&Empty).text()?;
        let props = fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        self.controls.insert(
            id,
            Control {
                class: class.text()?.to_lowercase(),
                props,
                text,
                ..Default::default()
            },
        );
        Ok(Object(id))
    }
    fn call(&mut self, id: Option<u32>, key: &str, args: &[Val]) -> Result<Val, String> {
        match (id, key, args) {
            (None, "alxplay", [Text(sound), ..]) => {
                let i = SOUND_NAMES
                    .iter()
                    .position(|n| n == sound)
                    .ok_or("unknown inventory sound")?;
                self.audio |= 1 << i;
                return Ok(Num(i as f32));
            }
            (None, "alxstop", [Num(handle)]) if (0. ..5.).contains(handle) => {
                self.audio |= 1 << (8 + *handle as u32)
            }
            (None, "isobject", [Object(HUD_MAP)]) => return Ok(Num(self.map as u8 as f32)),
            (Some(HUD_MAP), "delete", []) => self.map = false,
            (Some(HUD_MAP), "pop" | "push" | "blockbind" | "bindcmd", _) => {}
            (Some(ROOT), "add", [Object(_)]) => {}
            (None, "isobject", [Object(_)]) => return Ok(Num(1.)),
            (None, "commandtoserver", [Text(cmd), line])
                if cmd.eq_ignore_ascii_case("setclientfav") =>
            {
                self.sent = Some(line.text()?)
            }
            (None, "togglecursorhuds", [_]) => self.closed = true,
            (None, "echo", _) => {}
            (None, "export", [_, _, _]) => self.export = true,
            (Some(id), _, _) => {
                let c = self
                    .controls
                    .get_mut(&id)
                    .ok_or_else(|| format!("unknown inventory control {id}.{key}"))?;
                match (key, args) {
                    ("setvalue", [val]) if c.class == "shelltabbutton" => c.selected = val.truth(),
                    ("setvalue" | "settext", [val]) => c.text = val.text()?,
                    ("getvalue", []) => return Ok(Text(c.text.clone())),
                    ("replacetext", [val]) => c.replace = val.truth(),
                    ("setactive", [val]) => c.active = val.truth(),
                    ("clear", []) => c.choices.clear(),
                    ("add", [line, i]) => c.choices.push((i.number()? as usize, line.text()?)),
                    _ => return Err(format!("inventory control {id}.{key} {args:?}")),
                }
            }
            _ => return Err(format!("inventory call {key} {args:?}")),
        }
        Ok(Empty)
    }
}
struct Dialog {
    programs: BTreeMap<&'static str, Program>,
    fields: Fields,
    host: Host,
    shop: Arc<Purchases>,
    client: Option<Arc<Client>>,
    order: String,
    fixed: usize,
    team: u8,
}
impl Dialog {
    fn new(inv: &Inventory, settings: &Settings) -> Result<Self, String> {
        let mut defs = Definitions::default();
        let calls = [
            "InventoryScreen::loadHud",
            "InventoryScreen::setupHud",
            "InventoryScreen::addLine",
            "InventoryScreen::onTabSelect",
            "InventoryScreen::onDone",
            "saveFavorite",
            "INV_Menu::onSelect",
            "INV_ListMenu::onSelect",
            "GuiTextCtrl::hudSetValue",
            "GuiPopUpMenuCtrl::hudSetValue",
            "InventoryScreen::onWake",
            "InventoryScreen::onSleep",
        ];
        defs.callbacks(&String::from_utf8_lossy(
            &inv.resources["scripts/inventoryhud.cs"],
        ))?;
        defs.selected_callbacks(
            &String::from_utf8_lossy(&inv.resources["scripts/hud.cs"]),
            &calls[6..],
        )?;
        let objects = [
            ("InventoryScreen", SCREEN, "InventoryScreen"),
            ("hudMap", HUD_MAP, "ActionMap"),
            ("INV_Root", ROOT, "ShellFieldCtrl"),
            ("INV_ListMenu", LIST, "INV_ListMenu"),
        ];
        let mut programs = BTreeMap::new();
        for name in calls {
            programs.insert(
                name,
                Program::objects(&defs, name, &objects).map_err(|e| format!("{name}: {e}"))?,
            );
        }
        let shop = settings
            .purchases
            .clone()
            .ok_or("missing purchase scripts")?;
        let mut fields = Fields::default();
        for i in shop.favourites() {
            fields.global(
                &format!("$pref::FavNames[{}]", i - 1),
                Text(settings.loadouts[i].name.clone()),
            );
            fields.global(
                &format!("$pref::Favorite[{}]", i - 1),
                Text(shop.line(i).into()),
            );
        }
        let mut dialog = Self {
            programs,
            fields,
            host: Host::default(),
            shop,
            client: None,
            order: String::new(),
            fixed: 0,
            team: 1,
        };
        dialog.fields.global("$pref::FavCurrentList", Num(0.));
        dialog.fields.global("$pref::FavCurrentSelect", Num(0.));
        for name in &calls[..2] {
            dialog.run(name, &[Object(SCREEN), Text(TAG.into())])?;
        }
        dialog.fixed = dialog.host.controls.len();
        dialog.select(dialog.shop.initial)?;
        Ok(dialog)
    }
    fn run(&mut self, name: &str, args: &[Val]) -> Result<(), String> {
        self.programs[name]
            .run(&mut self.host, &mut self.fields, args)
            .map_err(|e| format!("{name}: {e}"))?;
        Ok(())
    }
    fn select(&mut self, index: usize) -> Result<(), String> {
        self.run(
            "InventoryScreen::onTabSelect",
            &[Object(SCREEN), Num((index - 1) as f32)],
        )?;
        self.submit()
    }
    fn control(&self, key: &str) -> Result<u32, String> {
        match self.fields.get(SCREEN, key) {
            Some(Object(id)) => Ok(*id),
            _ => Err(format!("missing inventory {key}")),
        }
    }
    fn submit(&mut self) -> Result<(), String> {
        let line = self.host.sent.take().ok_or("missing setClientFav")?;
        let index = self
            .fields
            .global_value("$pref::FavCurrentSelect")
            .ok_or("no selection")?
            .number()? as usize
            + 1;
        let client = self
            .shop
            .validate_line(index, &line, self.client.as_deref(), self.team)?;
        self.host
            .controls
            .retain(|id, _| *id < LIST + self.fixed as u32);
        for (&i, choices) in &client.rows {
            let (label, kind) = &client.labels[&i];
            self.run(
                "InventoryScreen::addLine",
                &[
                    Object(SCREEN),
                    Text(TAG.into()),
                    Num(i as f32),
                    Text(kind.clone()),
                    Num(client.rows.len() as f32),
                ],
            )?;
            let left = self.control(&format!("data[{i},0]"))?;
            let right = self.control(&format!("data[{i},1]"))?;
            self.run(
                "GuiTextCtrl::hudSetValue",
                &[Object(left), Text(label.clone())],
            )?;
            self.run(
                "GuiPopUpMenuCtrl::hudSetValue",
                &[Object(right), Text(choices.clone()), Empty],
            )?;
        }
        self.order = line;
        self.client = Some(client);
        Ok(())
    }
}
#[test]
#[ignore = "local installer"]
fn inventory_screen() -> Result<(), String> {
    let (inv, settings) =
        Inventory::load_game(std::path::Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let mut d = Dialog::new(&inv, &settings)?;
    let mut s = Screen::new(&inv, &settings, false)?;
    // Verify the original inventory dialog sends both turret selections
    // through onSelect and buyFavorites for an Assault player.
    for (label, pack) in [
        ("Landspike Turret", crate::settings::Pack::Landspike),
        ("Spider Clamp Turret", crate::settings::Pack::SpiderClamp),
    ] {
        let mut menu = Screen::new(&inv, &settings, false)?;
        menu.input(Input::Open(4, 1))?;
        let (id, index) = menu
            .dialog
            .host
            .controls
            .iter()
            .find_map(|(&id, c)| {
                c.choices
                    .iter()
                    .position(|(_, s)| s == label)
                    .map(|index| (id, index))
            })
            .ok_or_else(|| format!("missing {label}"))?;
        menu.choose(id, index)?;
        let receipt = menu
            .dialog
            .shop
            .run(&menu.client(), false, 1, 1., false, None)?;
        assert_eq!(receipt.pack, Some(pack));
    }
    let path = std::env::temp_dir().join(format!("tribes-inventory-{}.tsv", std::process::id()));
    assert!(!s.preferences(path.clone(), 1)?);
    assert!(sounds(&inv)?[1].looping);
    s.input(Input::Open(1, 1))?;
    assert_eq!(s.take_audio(), 3);
    let first = s.pixels().to_vec();
    assert_eq!(first.len(), 640 * 480 * 4);
    let pixel = |x: usize, y: usize| &first.as_chunks::<4>().0[y * 640 + x];
    // The transparent title corner, coloured centre and frame caps use
    // separate atlas regions. Only the selected favourite joins the gradient.
    assert_eq!(pixel(61, 12)[3], 0);
    assert!(pixel(170, 24)[1] > 120);
    assert!(pixel(275, 77)[1] > pixel(275, 107)[1] + 60);
    // The translucent corners overlay different pane opacities.
    assert_eq!(&pixel(285, 58)[..3], &pixel(285, 388)[..3]);
    assert!(pixel(281, 57)[1] < pixel(290, 57)[1]);
    // Immediately past the favourite tabs the edge must stay straight.
    for y in 65..382 {
        assert_eq!(pixel(284, y), pixel(284, 381));
    }
    s.input(Input::Click([425, 85]))?;
    assert!(s.pixels() != first);
    assert!(!s.input(Input::Escape)?);
    assert!(s.popup.is_none());
    s.input(Input::Click([425, 85]))?;
    s.input(Input::Click([430, 116]))?;
    assert!(s.input(Input::Accept)?);
    let mut temporary = Screen::new(&inv, &settings, false)?;
    assert!(temporary.preferences(path.clone(), 1)?);
    assert_eq!(
        temporary.client().rows[&0].split('\t').next(),
        Some("Assault")
    );
    temporary.input(Input::Open(1, 1))?;
    temporary.input(Input::Move(1))?;
    temporary.input(Input::Move(-1))?;
    assert_eq!(
        temporary.client().rows[&0].split('\t').next(),
        Some("Scout")
    );
    assert_eq!(s.take_audio() & 0xff04, 0x204);
    s.input(Input::Open(1, 1))?;
    assert_eq!(s.client().rows[&0].split('\t').next(), Some("Assault"));
    s.input(Input::Click([340, 360]))?;
    s.input(Input::Key('!'))?;
    s.input(Input::Accept)?;
    s.input(Input::Click([135, 108]))?;
    assert_eq!(s.index(), 2);
    s.input(Input::Click([135, 78]))?;
    assert_eq!(s.index(), 1);
    assert_eq!(s.client().rows[&0].split('\t').next(), Some("Assault"));
    assert_eq!(
        s.dialog.host.controls[&s.dialog.control("staticdata[1,1]")?].text,
        "SCOUT SNIPER!"
    );
    let mut reload = Screen::new(&inv, &settings, false)?;
    assert!(reload.preferences(path.clone(), 1)?);

    assert_eq!(reload.client().rows[&0].split('\t').next(), Some("Assault"));
    assert_eq!(
        reload.dialog.host.controls[&reload.dialog.control("staticdata[1,1]")?].text,
        "SCOUT SNIPER!"
    );
    s.input(Input::Click([152, 378]))?;
    s.input(Input::Click([160, 407]))?;
    s.input(Input::Click([134, 78]))?;
    assert_eq!(s.index(), 11);
    assert!(s.input(Input::Accept)?);
    let mut second_page = Screen::new(&inv, &settings, false)?;
    assert!(second_page.preferences(path.clone(), 2)?);
    assert_eq!(second_page.index(), 11);
    assert_eq!(second_page.dialog.order, s.dialog.order);
    let saved = std::fs::read_to_string(&path).unwrap();
    let mut paired = Screen::new(&inv, &settings, true)?;
    assert!(!paired.preferences(path.clone(), 1)?);
    paired.input(Input::Open(1, 1))?;
    paired.input(Input::Click([425, 85]))?;
    assert!(paired.popup.is_none());
    paired.input(Input::Move(1))?;
    assert_eq!(paired.index(), 2);
    assert!(paired.input(Input::Escape)?);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
    // Older files contain only the numbered presets.
    std::fs::write(&path, saved.lines().skip(1).collect::<Vec<_>>().join("\n")).unwrap();
    let mut legacy = Screen::new(&inv, &settings, false)?;
    assert!(legacy.preferences(path.clone(), 1)?);
    assert_eq!(legacy.client().rows[&0].split('\t').next(), Some("Assault"));
    std::fs::remove_file(path).unwrap();
    for i in d.shop.favourites() {
        d.select(i)?;
        assert_eq!(d.client.as_ref().unwrap().index, i);
    }
    Ok(())
}

mod art;
mod prefs;
use art::{contains, Art};
const ROW: usize = 18;
pub enum Input {
    Open(usize, u8),
    Dismiss,
    Hover([usize; 2]),
    Click([usize; 2]),
    Move(isize),
    Scroll(isize),
    Key(char),
    Accept,
    Escape,
}
pub struct Screen {
    dialog: Dialog,
    art: Art,
    pixels: Vec<u8>,
    revision: u64,
    hover: Option<u32>,
    popup: Option<u32>,
    highlight: Option<usize>,
    offset: usize,
    editing: bool,
    paired: bool,
    prefs: Option<std::path::PathBuf>,
}
impl Screen {
    pub fn new(inv: &Inventory, settings: &Settings, paired: bool) -> Result<Self, String> {
        let dialog = Dialog::new(inv, settings)?;
        let art = Art::read(inv)?;
        let mut s = Self {
            dialog,
            art,
            pixels: vec![],
            revision: 0,
            hover: None,
            popup: None,
            highlight: None,
            offset: 0,
            editing: false,
            paired,
            prefs: None,
        };
        s.redraw()?;
        Ok(s)
    }
    fn redraw(&mut self) -> Result<(), String> {
        self.pixels = self.art.draw(self)?;
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn take_audio(&mut self) -> u32 {
        std::mem::take(&mut self.dialog.host.audio)
    }
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
    pub fn index(&self) -> usize {
        self.dialog.client.as_ref().unwrap().index
    }
    pub(crate) fn client(&self) -> Arc<Client> {
        self.dialog.client.clone().unwrap()
    }
    fn list(&self) -> Result<Option<(&Control, Rect)>, String> {
        let Some(id) = self.popup else {
            return Ok(None);
        };
        let c = &self.dialog.host.controls[&id];
        let [x, y, w, h] = self.art.rect(c)?;
        let rows = c
            .choices
            .len()
            .min(c.props["maxpopupheight"].number()? as usize / ROW);
        let height = 8 + rows * ROW;
        let top = if y + h + height > 480 {
            y.saturating_sub(height - 6)
        } else {
            y + h - 6
        };
        Ok(Some((c, [x + 6, top, w - 12, height])))
    }
    fn point(&mut self, p: [usize; 2]) -> Result<(), String> {
        self.hover = None;
        self.highlight = None;
        if let Some((_, [x, y, w, h])) = self.list()? {
            if contains([x + 4, y + 4, w - 8, h - 8], p) {
                self.highlight = Some(self.offset + (p[1] - y - 4) / ROW);
            }
        } else if contains(self.art.done, p) {
            self.hover = Some(0);
        } else {
            for (&id, c) in &self.dialog.host.controls {
                if c.class == "guitextctrl"
                    || (self.paired && id != LIST && c.class != "shelltabbutton")
                {
                    continue;
                }
                let [x, y, w, h] = self.art.rect(c)?;
                if contains([x + 4, y + 4, w - 8, h - 8], p) {
                    self.hover = Some(id);
                    break;
                }
            }
        }
        Ok(())
    }
    fn choose(&mut self, id: u32, i: usize) -> Result<(), String> {
        let d = &mut self.dialog;
        let (n, text) = d.host.controls[&id].choices[i].clone();
        if id == LIST {
            d.run(
                "INV_ListMenu::onSelect",
                &[Object(id), Num(n as f32), Text(text), Num(1.)],
            )?;
        } else if d.host.controls[&id].replace {
            d.host.controls.get_mut(&id).unwrap().text = text.clone();
            d.run(
                "INV_Menu::onSelect",
                &[Object(id), Num(n as f32), Text(text)],
            )?;
            d.submit()?;
        }
        Ok(())
    }
    fn save(&mut self) -> Result<(), String> {
        let id = self.dialog.control("staticdata[1,1]")?;
        if self.dialog.host.controls[&id].text.trim().is_empty() {
            self.editing = true;
            return Ok(());
        }
        self.dialog.run("saveFavorite", &[])?;
        if std::mem::take(&mut self.dialog.host.export) {
            self.export()?;
        }
        self.editing = false;
        Ok(())
    }
    fn close(&mut self) -> Result<(), String> {
        self.dialog
            .run("InventoryScreen::onDone", &[Object(SCREEN)])?;
        // A read-only preferences directory must not trap the player in the menu.
        if self.dialog.host.closed {
            if let Err(e) = self.export() {
                eprintln!("Inventory preferences: {e}");
            }
        }
        Ok(())
    }
    fn click(&mut self, p: [usize; 2]) -> Result<(), String> {
        self.point(p)?;
        if let Some(id) = self.popup.take() {
            if let Some(i) = self.highlight.take() {
                self.choose(id, i)?;
            }
            return Ok(());
        }
        self.editing = false;
        let Some(id) = self.hover else { return Ok(()) };
        if id == 0 {
            return self.close();
        }
        let d = &mut self.dialog;
        let c = &d.host.controls[&id];
        match c.class.as_str() {
            "shelltabbutton" => {
                let command = d
                    .fields
                    .get(id, "command")
                    .or_else(|| c.props.get("command"))
                    .ok_or("missing tab command")?
                    .text()?;
                let i = command
                    .split_once('(')
                    .and_then(|(_, v)| v.split_once(')'))
                    .and_then(|(n, _)| n.parse::<usize>().ok())
                    .ok_or("invalid tab command")?;
                if d.shop.favourites().contains(&(i + 1)) {
                    d.select(i + 1)?;
                }
            }
            "shellpopupmenu"
                if (id == LIST || (!self.paired && c.active)) && !c.choices.is_empty() =>
            {
                self.popup = Some(id);
                self.offset = 0;
            }
            "shelltexteditctrl" if !self.paired => self.editing = true,
            "shellbitmapbutton" if !self.paired => self.save()?,
            _ => {}
        }
        Ok(())
    }
    pub fn input(&mut self, event: Input) -> Result<bool, String> {
        use Input::*;
        match event {
            Dismiss => self.dialog.host.closed = true,
            Open(index, team) => {
                self.dialog.host.closed = false;
                self.dialog
                    .run("InventoryScreen::onWake", &[Object(SCREEN)])?;
                let changed_team = self.dialog.team != team;
                self.dialog.team = team;
                self.popup = None;
                self.editing = false;
                self.highlight = None;
                self.hover = None;
                let i = if self.dialog.shop.favourites().contains(&index) {
                    index
                } else {
                    self.dialog.shop.initial
                };
                if self.index() != i || self.paired || changed_team {
                    self.dialog.select(i)?;
                }
            }
            Hover(p) => {
                let old = (self.hover, self.highlight);
                self.point(p)?;
                if self.hover.is_some() && self.hover != old.0 {
                    self.dialog.host.audio |= 1 << 3;
                }
                if old == (self.hover, self.highlight) {
                    return Ok(false);
                }
            }
            Click(p) => {
                self.click(p)?;
                if self.hover.is_some() {
                    self.dialog.host.audio |= 1 << 4;
                }
            }
            Move(n) | Scroll(n) if self.popup.is_some() => {
                let (c, [_, _, _, h]) = self.list()?.unwrap();
                let visible = (h - 8) / ROW;
                let i = self
                    .highlight
                    .map_or(self.offset, |i| i.saturating_add_signed(n))
                    .min(c.choices.len() - 1);
                self.offset = self.offset.min(i).max((i + 1).saturating_sub(visible));
                self.highlight = Some(i);
            }
            Move(n) => {
                let count = self.dialog.shop.favourites().len();
                self.dialog.select(
                    1 + (self.index() as isize - 1 + n).rem_euclid(count as isize) as usize,
                )?;
            }
            Key(ch) if self.editing => {
                let id = self.dialog.control("staticdata[1,1]")?;
                let c = self.dialog.host.controls.get_mut(&id).unwrap();
                if ch == '\x7f' || ch == '\x08' {
                    c.text.pop();
                } else if ch.is_ascii()
                    && !ch.is_control()
                    && c.text.len() < c.props["maxlength"].number()? as usize
                {
                    c.text.push(ch);
                }
            }
            Escape if self.popup.is_some() => self.popup = None,
            Accept if self.popup.is_some() => {
                let id = self.popup.take().unwrap();
                if let Some(i) = self.highlight.take() {
                    self.choose(id, i)?;
                }
            }
            Accept if self.editing => self.save()?,
            Escape | Accept => self.close()?,
            _ => return Ok(false),
        }
        if self.dialog.host.closed && self.dialog.host.map {
            self.dialog.run("InventoryScreen::onSleep", &[])?;
        }
        self.redraw()?;
        Ok(self.dialog.host.closed)
    }
}
