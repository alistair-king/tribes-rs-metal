//! Run the supplied debrief message handlers before replacing the offline mission.
mod audio;
mod confirm;
pub(in crate::script) mod shell;
use super::*;
use crate::script::{
    ctf::{
        hud::panel::pair,
        score::{
            expand,
            panel::{field_base, field_tiles, Style, HEIGHT, WIDTH},
        },
    },
    lex,
    mission::{field, object_bodies},
};
use std::collections::BTreeMap;
const DIALOG: u32 = 19;
const ENTRY: u32 = 20;
const RESULT: u32 = 1;
const ROWS: u32 = 2;
const CANVAS: u32 = 3;
const GUI: u32 = 4;
const LOADING: u32 = 5;
const PANE: u32 = 8;
const SCROLL: u32 = 9;
const ACTIONS: u32 = 10;
const CHAT: u32 = 11;
const HISTORY: u32 = 12;
const CHAT_SCROLL: u32 = 13;
const MOVE: u32 = 14;
const PROGRESS: u32 = 15;
const PROGRESS_TEXT: u32 = 16;
#[derive(Default)]
struct Controls {
    handlers: BTreeMap<String, String>,
    result: String,
    rows: String,
    content: Option<u32>,
    pane: Rect,
    scroll: Rect,
    bar: crate::script::scroll::Bar,
    movement: BTreeMap<String, String>,
    bindings: BTreeMap<String, String>,
    map_exists: bool,
    active: bool,
    attached: bool,
    bottom: bool,
    loading: BTreeMap<u32, Val>,
    dialog: bool,
    draft: String,
    sent: Option<String>,
}
impl Native for Controls {
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if !class.text()?.eq_ignore_ascii_case("ActionMap")
            || fields.get("__name") != Some(&Object(ACTIONS))
        {
            return Err(format!("unknown debrief object {class:?} {fields:?}"));
        }
        self.map_exists = true;
        Ok(Object(ACTIONS))
    }
    fn lookup(&self, name: &str) -> Result<Val, String> {
        Ok(Text(name.into()))
    }
    fn call(&mut self, id: Option<u32>, key: &str, args: &[Val]) -> Result<Val, String> {
        match (id, key, args) {
            (None, "addmessagecallback", [Text(tag), Text(handler)]) => {
                self.handlers.insert(tag.to_lowercase(), handler.clone());
            }
            (None, "detag", [v]) => return Ok(v.clone()),
            (Some(RESULT), "gettext", []) => return Ok(Text(self.result.clone())),
            (Some(ROWS), "gettext", []) => return Ok(Text(self.rows.clone())),
            (Some(RESULT), "settext", [v]) => self.result = v.text()?,
            (Some(ROWS), "settext", [v]) => self.rows = v.text()?,
            (Some(CANVAS), "pushdialog", [Object(DIALOG)]) => self.dialog = true,
            (Some(CANVAS), "popdialog", [Object(DIALOG)]) => self.dialog = false,
            (Some(ENTRY), "setvalue", [v]) => self.draft = v.text()?,
            (Some(ENTRY), "getvalue", []) => return Ok(Text(self.draft.clone())),
            (None, "commandtoserver", [Text(name), Text(text)])
                if name.eq_ignore_ascii_case("MessageSent") =>
            {
                self.sent = Some(text.clone())
            }
            (Some(CANVAS), "setcontent", [Object(page)]) => self.content = Some(*page),
            (Some(6 | 7), "clearall", []) => {}
            (None, "isobject", [Object(ACTIONS)]) => return Ok(Num(self.map_exists as u8 as f32)),
            (None, "isobject", [Text(_)]) => return Ok(Num(0.)),
            (Some(MOVE), "pop", []) => {}
            (Some(MOVE), "getbinding", [Text(name)]) => {
                return Ok(Text(
                    self.movement
                        .get(&name.to_lowercase())
                        .cloned()
                        .unwrap_or_default(),
                ))
            }
            (Some(ACTIONS), "bind", [Text(device), Text(key), Text(callback)]) => {
                self.bindings
                    .insert(format!("{device}\t{key}"), callback.clone());
            }
            (Some(ACTIONS), "bindcmd", [Text(device), Text(key), _, Text(release)]) => {
                self.bindings
                    .insert(format!("{device}\t{key}"), release.clone());
            }
            (Some(ACTIONS), "copybind", [Object(MOVE), Text(callback)]) => {
                if let Some(binding) = self.movement.get(&callback.to_lowercase()) {
                    self.bindings.insert(binding.clone(), callback.clone());
                }
            }
            (Some(ACTIONS), "push", []) => self.active = true,
            (Some(ACTIONS), "pop", []) => self.active = false,
            (Some(ACTIONS), "delete", []) => {
                self.map_exists = false;
                self.bindings.clear();
            }
            (Some(CHAT), "attach", [Object(HISTORY)]) => self.attached = true,
            (Some(CHAT_SCROLL), "scrolltobottom", []) => self.bottom = true,
            (Some(id @ (PROGRESS | PROGRESS_TEXT | 17 | 18)), "setvalue", [v]) => {
                self.loading.insert(id, v.clone());
            }

            (Some(PANE), "getextent", []) => {
                return Ok(Text(format!("{} {}", self.pane[2], self.pane[3])))
            }
            (Some(SCROLL), "getextent", []) => {
                return Ok(Text(format!("{} {}", self.scroll[2], self.scroll[3])))
            }
            (Some(SCROLL), "getposition", []) => {
                return Ok(Text(format!("{} {}", self.scroll[0], self.scroll[1])))
            }
            (Some(SCROLL), "resize", [x, y, w, h]) => {
                let [x, y, w, h] = [
                    x.number()? as usize,
                    y.number()? as usize,
                    w.number()? as usize,
                    h.number()? as usize,
                ];
                if x.saturating_add(w) > self.pane[2] || y.saturating_add(h) > self.pane[3] {
                    return Err("invalid result scroll bounds".into());
                }
                self.scroll = [x, y, w, h];
            }
            _ => return Err(format!("unsupported debrief control {id:?}.{key} {args:?}")),
        }
        Ok(Empty)
    }
}
pub(super) struct Debrief {
    programs: BTreeMap<String, Program>,
    toggle: Program,
    open: Program,
    escape: Program,
    submit: Program,
    resume: Program,
    resize: Program,
    wake: Program,
    sleep: Program,
    controls: Controls,
    fields: Fields,
    layout: Layout,
    feedback: audio::Feedback,
    under: Vec<u8>,
    pub pixels: Option<Vec<u8>>,
}
impl Debrief {
    pub fn read(inv: &Inventory) -> Result<Self, String> {
        let mut defs = Definitions::default();
        defs.selected_callbacks(
            &String::from_utf8_lossy(&inv.resources["scripts/debriefgui.cs"]),
            &[
                "handleGameOverMessage",
                "handleClearDebriefMessage",
                "handleDebriefResultMessage",
                "handleDebriefLineMessage",
                "debriefContinue",
                "toggleDebriefChat",
                "DB_ChatDlg::onWake",
                "DB_ChatEntry::onEscape",
                "DB_ChatEntry::sendChat",
                "DebriefResultText::onResize",
                "DebriefGui::onWake",
                "DebriefGui::onSleep",
            ],
        )?;
        defs.selected_callbacks(
            &String::from_utf8_lossy(&inv.resources["console_end.cs"]),
            &["checkGotLoadInfo"],
        )?;
        let mut controls = Controls::default();
        let defaults = String::from_utf8_lossy(&inv.resources["scripts/controldefaults.cs"]);
        for row in lex(&defaults)?.windows(10) {
            if row[..4] == ["moveMap", ".", "bind", "("]
                && row[5] == ","
                && row[7] == ","
                && row[9] == ")"
            {
                controls.movement.insert(
                    row[8].to_lowercase(),
                    format!("{}\t{}", row[4], row[6].trim_matches('"')),
                );
            }
        }
        let mut fields = Fields::default();
        defs.register_messages(&mut controls, &mut fields)?;
        let link = |name| {
            Program::objects(
                &defs,
                name,
                &[
                    ("DebriefResultText", RESULT, "GuiMLTextCtrl"),
                    ("DB_ResultPane", PANE, "ShellFieldCtrl"),
                    ("DB_ResultScroll", SCROLL, "ShellScrollCtrl"),
                    ("moveMap", MOVE, "ActionMap"),
                    ("debriefMap", ACTIONS, "ActionMap"),
                    ("DB_ChatDlg", DIALOG, "GuiControl"),
                    ("DB_ChatEntry", ENTRY, "ShellTextEditCtrl"),
                    ("DB_ChatVector", CHAT, "GuiMessageVectorCtrl"),
                    ("HudMessageVector", HISTORY, "MessageVector"),
                    ("DB_ChatScroll", CHAT_SCROLL, "ShellScrollCtrl"),
                    ("DB_LoadingProgress", PROGRESS, "GuiProgressCtrl"),
                    ("DB_LoadingProgressTxt", PROGRESS_TEXT, "GuiTextCtrl"),
                    ("LoadingProgress", 17, "GuiProgressCtrl"),
                    ("LoadingProgressTxt", 18, "GuiTextCtrl"),
                    ("DebriefText", ROWS, "GuiMLTextCtrl"),
                    ("Canvas", CANVAS, "GuiCanvas"),
                    ("DebriefGui", GUI, "GuiChunkedBitmapCtrl"),
                    ("LoadingGui", LOADING, "GuiControl"),
                    ("weaponsHud", 6, "GuiControl"),
                    ("inventoryHud", 7, "GuiControl"),
                ],
            )
        };
        let mut programs = BTreeMap::new();
        for (tag, name) in &controls.handlers {
            programs.insert(tag.clone(), link(name)?);
        }
        // The local replay already has the mission in memory.
        fields.put(LOADING, "gotLoadInfo", Num(1.));
        Ok(Self {
            programs,
            toggle: link("toggleDebriefChat")?,
            open: link("DB_ChatDlg::onWake")?,
            escape: link("DB_ChatEntry::onEscape")?,
            submit: link("DB_ChatEntry::sendChat")?,
            resume: link("debriefContinue")?,
            resize: link("DebriefResultText::onResize")?,
            wake: link("DebriefGui::onWake")?,
            sleep: link("DebriefGui::onSleep")?,
            layout: Layout::read(inv, &mut controls)?,
            feedback: audio::Feedback::read(inv)?,
            under: Vec::new(),
            controls,
            fields,
            pixels: None,
        })
    }
    pub fn show(&mut self, messages: &[Vec<Val>]) -> Result<(), String> {
        self.controls.bar.first = 0;
        for packet in messages {
            let Some(Text(tag)) = packet.first() else {
                continue;
            };
            let Some(program) = self.programs.get(&tag.to_lowercase()) else {
                continue;
            };
            let mut args = packet[..packet.len().min(2)].to_vec();
            if let Some(template) = packet.get(2) {
                args.push(expand(template, &packet[3..])?);
            }
            program.run(&mut self.controls, &mut self.fields, &args)?;
        }
        if self.controls.content != Some(GUI) {
            return Err("missing Hunters debrief".into());
        }
        if self.pixels.is_none() {
            self.wake
                .run(&mut self.controls, &mut self.fields, &[Object(GUI)])?;
        }
        self.redraw()?;
        Ok(())
    }
    #[cfg(test)]
    pub fn text(&self) -> (&str, &str) {
        (&self.controls.result, &self.controls.rows)
    }
    pub fn chat_attached(&self) -> bool {
        !self.layout.confirm.active()
            && self.controls.attached
            && self.controls.bottom
            && self.controls.active
    }
    pub fn button(&self) -> Option<[u32; 4]> {
        self.pixels
            .as_ref()
            .map(|_| self.layout.button.rect.map(|n| n as u32))
    }
    pub fn scroll(&mut self, [x, y]: [usize; 2], rows: isize) -> Result<(), String> {
        if self.layout.confirm.active() {
            return Ok(());
        }
        let [sx, sy, w, h] = self.controls.scroll;
        let left = self.controls.pane[0] + sx;
        let top = self.controls.pane[1] + sy;
        if self.pixels.is_some() && (left..left + w).contains(&x) && (top..top + h).contains(&y) {
            self.controls.bar.first = self
                .controls
                .bar
                .first
                .saturating_add_signed(rows.saturating_neg());
            self.redraw()?;
        }
        Ok(())
    }
    pub fn closed_match(&self) -> bool {
        self.layout.confirm.closed_match()
    }
    pub fn pointer(&mut self, p: [usize; 2], drag: bool) -> Result<(), String> {
        if self.pixels.is_some() && !self.layout.confirm.active() {
            if let Some(first) = self.controls.bar.pointer(p, drag) {
                self.controls.bar.first = first;
                self.redraw()?;
            }
        }
        Ok(())
    }
    fn hit(&self, p: [usize; 2]) -> Option<audio::Button> {
        use audio::Button::*;
        self.pixels.as_ref()?;
        if self.layout.confirm.active() {
            return self
                .layout
                .confirm
                .click(p)
                .map(|yes| if yes { Yes } else { No });
        }
        if confirm::contains(self.layout.leave.rect, p) {
            Some(Leave)
        } else if confirm::contains(self.layout.button.rect, p) {
            Some(Resume)
        } else {
            None
        }
    }
    fn redraw(&mut self) -> Result<(), String> {
        self.pixels = Some(
            self.layout
                .draw(&mut self.controls, &self.resize, &mut self.fields)?,
        );
        self.under.clear();
        self.highlight();
        Ok(())
    }
    fn highlight(&mut self) {
        let (Some(button), Some(pixels)) = (self.feedback.hover, self.pixels.as_mut()) else {
            return;
        };
        let art = self.layout.art(button);
        let [x, y, w, h] = art.rect;
        for row in 0..h {
            let at = 4 * ((y + row) * WIDTH + x);
            let dst = &mut pixels[at..at + 4 * w];
            self.under.extend_from_slice(dst);
            let src = &art.glow[row * 4 * w..(row + 1) * 4 * w];
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.as_chunks::<4>().0)
            {
                over(d, s);
            }
        }
    }
    fn clear_hover(&mut self) {
        if let (Some(old), Some(pixels)) = (self.feedback.hover, self.pixels.as_mut()) {
            let [x, y, w, _] = self.layout.art(old).rect;
            for (row, src) in self.under.chunks_exact(4 * w).enumerate() {
                let at = 4 * ((y + row) * WIDTH + x);
                pixels[at..at + 4 * w].copy_from_slice(src);
            }
        }
        self.under.clear();
        self.feedback.hover(None);
    }
    pub fn hover(&mut self, p: [usize; 2]) {
        let next = self.hit(p);
        if next != self.feedback.hover {
            self.clear_hover();
            self.feedback.hover(next);
            self.highlight();
        }
    }
    pub fn sound(&mut self) -> Option<(&[u8], f32)> {
        self.feedback.take()
    }
    pub fn click(&mut self, p: [usize; 2]) -> Result<bool, String> {
        self.clear_hover();
        self.feedback.down(self.hit(p));
        if self.layout.confirm.active() {
            if let Some(yes) = self.layout.confirm.click(p) {
                self.answer(yes)?;
            }
        } else if confirm::contains(self.layout.leave.rect, p) {
            if let Some(pixels) = &mut self.pixels {
                self.layout.confirm.open(pixels)?;
            }
        } else if confirm::contains(self.layout.button.rect, p) {
            return Ok(true);
        }
        Ok(false)
    }
    fn answer(&mut self, yes: bool) -> Result<(), String> {
        self.clear_hover();
        self.layout.confirm.answer(yes)?;
        self.redraw()?;
        Ok(())
    }
    pub fn key(&mut self, key: &str) -> Result<Option<String>, String> {
        if self.pixels.is_none() || !self.controls.active {
            return Ok(None);
        }
        if self.layout.confirm.active() {
            match key {
                "\r" | "\n" => self.answer(true)?,
                "\u{1b}" => self.answer(false)?,
                _ => {}
            }
            return Ok(None);
        }
        if !self.controls.dialog {
            let binding = format!("keyboard\t{}", key.to_lowercase());
            if !self
                .controls
                .bindings
                .get(&binding)
                .is_some_and(|s| s.eq_ignore_ascii_case("toggleDebriefChat"))
            {
                return Ok(None);
            }
            self.toggle.run(&mut self.controls, &mut self.fields, &[])?;
            if self.controls.dialog {
                self.open
                    .run(&mut self.controls, &mut self.fields, &[Object(DIALOG)])?;
            }
        } else {
            match key {
                "\u{1b}" => {
                    self.escape
                        .run(&mut self.controls, &mut self.fields, &[Object(ENTRY)])?;
                }
                "\r" | "\n" => {
                    self.submit
                        .run(&mut self.controls, &mut self.fields, &[Object(ENTRY)])?;
                }
                "\u{7f}" | "\u{8}" => {
                    self.controls.draft.pop();
                }
                _ => {
                    let draft = &mut self.controls.draft;
                    let remaining = self
                        .layout
                        .entry
                        .limit
                        .saturating_sub(draft.chars().count());
                    draft.extend(key.chars().filter(|c| !c.is_control()).take(remaining));
                }
            }
        }
        self.redraw()?;
        Ok(self.controls.sent.take())
    }
    pub fn editing(&self) -> bool {
        self.controls.dialog || self.layout.confirm.active()
    }
    pub fn proceed(&mut self) -> Result<(), String> {
        if self.controls.dialog {
            self.key("\u{1b}")?;
        }
        if self.pixels.is_some() {
            self.resume.run(&mut self.controls, &mut self.fields, &[])?;
            if self.controls.content == Some(LOADING) {
                self.sleep
                    .run(&mut self.controls, &mut self.fields, &[Object(GUI)])?;
                self.clear_hover();
                self.controls.attached = false;
                self.controls.bottom = false;
                self.pixels = None;
            }
        }
        Ok(())
    }
}
type Rect = [usize; 4];
struct LoadingBar {
    bounds: Rect,
    label: Rect,
    style: Style,
    justify: String,
    border: Option<[u8; 3]>,
    fill: [u8; 4],
}
impl LoadingBar {
    fn draw(&self, pixels: &mut [u8], values: &BTreeMap<u32, Val>) -> Result<(), String> {
        let [x, y, w, h] = self.bounds;
        let fraction = values
            .get(&PROGRESS)
            .ok_or("missing loading value")?
            .number()?
            .clamp(0., 1.);
        let filled = (fraction * w as f32).round() as usize;
        let fill = premultiply(self.fill);
        for row in 0..h {
            for column in 0..w {
                let at = 4 * ((y + row) * WIDTH + x + column);
                if let Some([r, g, b]) = self
                    .border
                    .filter(|_| row == 0 || row + 1 == h || column == 0 || column + 1 == w)
                {
                    pixels[at..at + 4].copy_from_slice(&[r, g, b, 255]);
                } else if column < filled {
                    over(&mut pixels[at..at + 4], &fill);
                }
            }
        }
        let text = values
            .get(&PROGRESS_TEXT)
            .ok_or("missing loading label")?
            .text()?;
        self.style.draw(
            pixels,
            self.label,
            &format!("<just:{}>{text}", self.justify),
        )
    }
}
fn components<const N: usize>(text: &str) -> Result<[u8; N], String> {
    text.split_whitespace()
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "invalid control colour")?
        .try_into()
        .map_err(|_| "invalid colour component count".into())
}
struct Entry {
    limit: usize,
    bounds: Rect,
    style: Style,
    offset: [usize; 2],
    background: Vec<u8>,
    cursor: [u8; 3],
}
impl Entry {
    fn draw(&self, pixels: &mut [u8], mut text: &str) {
        let [x, y, w, h] = self.bounds;
        for (row, source) in self.background.chunks_exact(4 * w).enumerate() {
            let at = 4 * ((y + row) * WIDTH + x);
            for (dst, src) in pixels[at..at + 4 * w]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(source.as_chunks::<4>().0)
            {
                over(dst, src);
            }
        }
        let [dx, dy] = self.offset;
        let width = w - 2 * dx;
        let font = &self.style.face;
        while font.advance_width(text) >= width {
            let Some(c) = text.chars().next() else { break };
            text = &text[c.len_utf8()..];
        }
        let height = self.style.size as usize;
        let top = y + dy + (h - height) / 2;
        font.draw(
            pixels,
            WIDTH,
            [x + dx, top, width, height],
            text,
            self.style.color,
            0,
        );
        let left = x + dx + font.advance_width(text);
        for row in top..top + height {
            let at = 4 * (row * WIDTH + left);
            pixels[at..at + 3].copy_from_slice(&self.cursor);
            pixels[at + 3] = 255;
        }
    }
}
struct Layout {
    confirm: confirm::Confirm,
    leave: ButtonArt,
    scrollbar: crate::script::scroll::Skin,
    entry: Entry,
    loading: LoadingBar,
    base: Vec<u8>,
    headline: (Rect, Style),
    table: (Rect, Style),
    spacing: usize,
    headline_spacing: usize,
    margins: [usize; 2],
    button: ButtonArt,
}
pub(in crate::script) fn bounds(tokens: &[&str], parent: Rect) -> Result<Rect, String> {
    let [x, y] = pair(field(tokens, "position")?)?;
    let [w, h] = pair(field(tokens, "extent")?)?;
    let (x, y) = (parent[0] + x, parent[1] + y);
    if x + w > WIDTH || y + h > HEIGHT || w == 0 || h == 0 {
        return Err("invalid shell bounds".into());
    }
    Ok([x, y, w, h])
}
impl Layout {
    fn art(&self, button: audio::Button) -> &ButtonArt {
        use audio::Button::*;
        match button {
            Leave => &self.leave,
            Resume => &self.button,
            Yes => &self.confirm.yes,
            No => &self.confirm.no,
        }
    }
    fn read(inv: &Inventory, controls: &mut Controls) -> Result<Self, String> {
        let files = &inv.resources;
        let src = String::from_utf8_lossy(&files["gui/debriefgui.gui"]);
        let gui = lex(&src)?;
        let src = String::from_utf8_lossy(&files["gui/guiprofiles.cs"]);
        let styles = lex(&src)?;
        let child = |class: &str, name: &str| -> Result<&[&str], String> {
            let i = gui
                .windows(6)
                .position(|w| w[..3] == ["new", class, "("] && w[3] == name && w[4..] == [")", "{"])
                .ok_or_else(|| format!("missing {name}"))?;
            Ok(&gui[i + 5..])
        };
        let parent = object_bodies(&gui, "GuiControl")?
            .into_iter()
            .find(|t| t.contains(&"DB_ResultPane"))
            .ok_or("missing result parent")?;
        let pane = bounds(
            child("ShellFieldCtrl", "DB_ResultPane")?,
            bounds(parent, [0; 4])?,
        )?;
        let mut base = vec![0; WIDTH * HEIGHT * 4];
        let mut backdrop = shell::background(files, child("GuiChunkedBitmapCtrl", "DebriefGui")?)?;
        shell::pane(
            files,
            &styles,
            child("ShellPaneCtrl", "DB_Pane")?,
            &mut backdrop,
        )?;
        field_tiles(files, &gui, &styles, "DB_ResultPane", pane, &mut base)?;
        let chat = child("ShellScrollCtrl", "DB_ChatScroll")?;
        field_base(
            files,
            field(chat, "fieldBase")?,
            bounds(chat, [0; 4])?,
            &mut base,
        )?;
        let title = child("GuiMLTextCtrl", "DebriefResultText")?;
        let scroll = child("ShellScrollCtrl", "DB_ResultScroll")?;
        let content = object_bodies(scroll, "GuiScrollContentCtrl")?
            .into_iter()
            .next()
            .ok_or("missing result scroll content")?;
        controls.pane = pane;
        controls.scroll = bounds(scroll, [0; 4])?;
        let origin = bounds(content, [0; 4])?;
        let margins = [
            controls.scroll[2].saturating_sub(origin[2]),
            controls.scroll[3].saturating_sub(origin[3]),
        ];
        let rows = child("GuiMLTextCtrl", "DebriefText")?;
        let style = |t: &[&str]| Style::read(files, &styles, field(t, "profile")?);
        let edit = child("ShellTextEditCtrl", "DB_ChatEntry")?;
        if field(edit, "altCommand")? != "DB_ChatEntry.sendChat();"
            || field(edit, "escapeCommand")? != "DB_ChatEntry.onEscape();"
        {
            return Err("unsupported debrief edit commands".into());
        }
        let edit_profile = crate::settings::equipment::gui_fields(
            &styles,
            "GuiControlProfile",
            field(edit, "profile")?,
        )?;
        let rect = bounds(edit, [0; 4])?;
        let [_, _, w, h] = rect;
        let offset = pair(edit_profile("textOffset")?)?;
        let font = style(edit)?;
        if offset[0] >= w / 2
            || offset[1] + font.size as usize > h
            || offset[1] > (h - font.size as usize) / 2
        {
            return Err("invalid chat edit geometry".into());
        }
        let bitmap = format!("textures/{}.png", edit_profile("bitmap")?);
        let mut background = vec![0; 4 * w * h];
        draw_strip(
            files.get(&bitmap).ok_or("missing edit bitmap")?,
            &mut background,
            [0, 0, w, h],
            w,
            36,
            0,
        )?;
        let cursor = edit_profile("cursorColor")?;
        let cursor = styles
            .windows(4)
            .find(|t| t[0] == cursor && t[1] == "=")
            .map(|t| t[2].trim_matches('"'))
            .unwrap_or(cursor);
        let entry = Entry {
            bounds: rect,
            offset,
            style: font,
            background,
            limit: field(edit, "maxLength")?
                .parse()
                .map_err(|_| "bad edit limit")?,
            cursor: components(cursor)?,
        };
        let progress = child("GuiProgressCtrl", "DB_LoadingProgress")?;
        let label = child("GuiTextCtrl", "DB_LoadingProgressTxt")?;
        let bar = bounds(progress, [0; 4])?;
        let profile = crate::settings::equipment::gui_fields(
            &styles,
            "GuiControlProfile",
            field(progress, "profile")?,
        )?;
        let text_profile = crate::settings::equipment::gui_fields(
            &styles,
            "GuiControlProfile",
            field(label, "profile")?,
        )?;
        let loading = LoadingBar {
            bounds: bar,
            label: bounds(label, bar)?,
            style: style(label)?,
            justify: text_profile("justify")?.into(),
            border: if matches!(profile("border")?, "true" | "1") {
                Some(components(profile("borderColor")?)?)
            } else {
                None
            },
            fill: components(profile("fillColor")?)?,
        };
        let buttons = object_bodies(&gui, "ShellBitmapButton")?;
        let button = |name: &str| {
            buttons
                .iter()
                .find(|t| field(t, "command") == Ok(name))
                .copied()
                .ok_or_else(|| format!("missing button {name}"))
        };
        let leave = draw_button(
            files,
            &styles,
            button("debriefDisconnect();")?,
            [0; 4],
            &mut base,
        )?;
        let next = button("debriefContinue();")?;
        if field(next, "accelerator")? != "escape" {
            return Err("unexpected continue binding".into());
        }
        let rect = draw_button(files, &styles, next, [0; 4], &mut base)?;
        for (out, src) in backdrop
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(base.as_chunks::<4>().0)
        {
            over(out, src);
        }
        Ok(Self {
            base: backdrop,
            scrollbar: crate::script::scroll::Skin::read(inv, &gui, &styles, "DB_ResultScroll")?,
            confirm: confirm::Confirm::read(inv, &styles)?,
            leave,
            entry,
            loading,
            button: rect,
            headline: (bounds(title, pane)?, style(title)?),
            table: (bounds(rows, origin)?, style(rows)?),
            margins,
            headline_spacing: field(title, "lineSpacing")?
                .parse()
                .map_err(|_| "invalid headline spacing")?,
            spacing: field(rows, "lineSpacing")?
                .parse()
                .map_err(|_| "invalid debrief spacing")?,
        })
    }
    fn draw(
        &self,
        state: &mut Controls,
        resize: &Program,
        fields: &mut Fields,
    ) -> Result<Vec<u8>, String> {
        let mut pixels = self.base.clone();
        self.loading.draw(&mut pixels, &state.loading)?;
        if state.dialog {
            self.entry.draw(&mut pixels, &state.draft);
        }
        let mut area = self.headline.0;
        for (i, line) in state.result.lines().enumerate() {
            let style = if i == 0 {
                &self.headline.1
            } else {
                area[3] = self.table.0[3];
                &self.table.1
            };
            for row in style.wrap(line, area[2])? {
                if area[1] + area[3] > state.pane[1] + state.pane[3] {
                    return Ok(pixels);
                }
                style.draw(&mut pixels, area, &row)?;
                area[1] += area[3] + self.headline_spacing;
            }
        }
        let height = area[1].saturating_sub(self.headline.0[1] + self.headline_spacing);
        resize.run(
            state,
            fields,
            &[Object(RESULT), Num(area[2] as f32), Num(height as f32)],
        )?;
        let [sx, sy, sw, sh] = state.scroll;
        let [x, y, w, h] = self.table.0;
        let x = state.pane[0] + sx + x;
        area[1] = state.pane[1] + sy + y;
        let bottom = area[1] + sh.saturating_sub(self.margins[1]);
        let width = w.min(sw.saturating_sub(self.margins[0]));
        let visible = (bottom - area[1] + self.spacing) / (h + self.spacing);
        let bar_width = crate::script::scroll::WIDTH;
        state.bar.update(
            [
                x + width.saturating_sub(bar_width),
                area[1],
                bottom - area[1],
            ],
            visible,
            state.rows.lines().count(),
            state.bar.first,
        );
        let width = width.saturating_sub(self.scrollbar.width(state.bar));
        self.scrollbar.draw(state.bar, &mut pixels, WIDTH, [0, 0]);
        for line in state.rows.lines().skip(state.bar.first) {
            if area[1] + h > bottom {
                break;
            }
            self.table
                .1
                .draw(&mut pixels, [x, area[1], width, h], line)?;
            area[1] += h + self.spacing;
        }
        Ok(pixels)
    }
}
struct ButtonArt {
    rect: Rect,
    glow: Vec<u8>,
}
fn draw_button(
    files: &BTreeMap<String, Vec<u8>>,
    styles: &[&str],
    button: &[&str],
    parent: Rect,
    pixels: &mut [u8],
) -> Result<ButtonArt, String> {
    let name = field(button, "profile")?;
    let profile = crate::settings::equipment::gui_fields(styles, "GuiControlProfile", name)?;
    let key = format!("textures/{}.png", profile("bitmap")?);
    let rect = bounds(button, parent)?;
    draw_strip(
        files.get(&key).ok_or("missing button bitmap")?,
        pixels,
        rect,
        WIDTH,
        54,
        0,
    )?;
    let [x, y, w, h] = rect;
    let [dx, dy] = pair(profile("textOffset")?)?;
    Style::read(files, styles, name)?.draw(
        pixels,
        [x + dx, y + dy, w.saturating_sub(dx), h.saturating_sub(dy)],
        &format!("<just:{}>{}", profile("justify")?, field(button, "text")?),
    )?;
    let mut glow = vec![0; 4 * w * h];
    draw_strip(&files[&key], &mut glow, [0, 0, w, h], w, 54, 18)?;
    let font = Style::read(files, styles, name)?;
    font.face.draw(
        &mut glow,
        w,
        [dx, dy, w.saturating_sub(dx), h.saturating_sub(dy)],
        field(button, "text")?,
        components(profile("fontColorHL")?)?,
        1,
    );
    Ok(ButtonArt { rect, glow })
}
// ImageIO supplies premultiplied pixels. The transparent margins of a
// button or entry must preserve any frame or adjacent control underneath.
fn premultiply(mut color: [u8; 4]) -> [u8; 4] {
    let alpha = u16::from(color[3]);
    for v in &mut color[..3] {
        *v = ((u16::from(*v) * alpha + 127) / 255) as u8;
    }
    color
}
pub(in crate::script) fn over(dst: &mut [u8], src: &[u8]) {
    let fade = 255 - u16::from(src[3]);
    for (out, &value) in dst.iter_mut().zip(src) {
        *out = value.saturating_add(((u16::from(*out) * fade + 127) / 255) as u8);
    }
}
// Both shell atlases stack the left, middle and right slices vertically.
fn draw_strip(
    png: &[u8],
    base: &mut [u8],
    [x, y, w, h]: Rect,
    stride: usize,
    atlas_width: usize,
    column: usize,
) -> Result<(), String> {
    let mut atlas = vec![0; atlas_width * 123 * 4];
    if unsafe {
        crate::script::ctf::hud::panel::decode_rgba(
            png.as_ptr(),
            png.len(),
            atlas.as_mut_ptr(),
            atlas_width,
            123,
            atlas_width * 4,
        )
    } != 1
    {
        return Err("bad shell button".into());
    }
    for row in 0..h {
        for col in 0..w {
            let (piece, u) = if col < 18 {
                (0, col)
            } else if w - col <= 18 {
                (2, 18 - (w - col))
            } else {
                (1, col % 18)
            };
            let offset = 4 * ((41 * piece + row * 40 / h) * atlas_width + column + u);
            let dst = 4 * ((y + row) * stride + x + col);
            over(&mut base[dst..dst + 4], &atlas[offset..offset + 4]);
        }
    }
    Ok(())
}

#[test]
#[ignore = "local installer"]
fn hunters_debrief_resize() -> Result<(), String> {
    let mut inv = Inventory::load(Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let mut report = Debrief::read(&inv)?;
    let message = |tag: &str, text: &str| vec![Text(tag.into()), Empty, Text(text.into())];
    let mut entries = vec![
        vec![Text("MsgGameOver".into()), Empty],
        vec![Text("MsgClearDebrief".into()), Empty],
        message("MsgDebriefResult", "Winner"),
    ];
    report.show(&entries)?;
    assert_eq!(report.controls.scroll, [2, 30, 276, 360]);
    assert!(report.chat_attached());
    let at = |x: usize, y: usize| 4 * (y * WIDTH + x);
    let original = report.pixels.clone().unwrap();
    assert_eq!(&original[at(67, 423)..at(68, 423)], &[78, 88, 120, 255]);
    assert_eq!(
        report.controls.loading[&PROGRESS_TEXT].text()?,
        "LOADING MISSION"
    );
    assert_eq!(original[at(68, 424) + 3], 255);
    let source = &inv.resources["scripts/debriefgui.cs"];
    let changed_source = String::from_utf8_lossy(source)
        .replace(
            "DB_LoadingProgress.setValue( 0 )",
            "DB_LoadingProgress.setValue( 0.5 )",
        )
        .replace("LOADING MISSION", "Second")
        .into_bytes();
    let modified = inv
        .resources
        .insert("scripts/debriefgui.cs".into(), changed_source)
        .unwrap();
    let mut variant = Debrief::read(&inv)?;
    inv.resources
        .insert("scripts/debriefgui.cs".into(), modified);
    variant.show(&entries)?;
    let changed = variant.pixels.as_ref().unwrap();
    let mut filled = original[at(68, 424)..at(69, 424)].to_vec();
    over(&mut filled, &[17, 60, 64, 100]);
    assert_eq!(&changed[at(68, 424)..at(69, 424)], filled);
    assert_eq!(
        &changed[at(365, 424)..at(366, 424)],
        &original[at(365, 424)..at(366, 424)]
    );
    let label_pixels = |image: &[u8]| {
        (426..445)
            .map(|row| {
                image[at(67, row)..at(367, row)]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| **p == [169, 215, 250, 255])
                    .count()
            })
            .sum::<usize>()
    };
    assert!(label_pixels(changed) > 0);
    assert!(label_pixels(&original) > label_pixels(changed));
    assert_eq!(variant.controls.loading[&PROGRESS_TEXT].text()?, "Second");
    assert_eq!(report.controls.bindings["keyboard\tu"], "toggledebriefchat");
    report.key("x")?;
    assert!(!report.editing());
    report.key("U")?;
    assert!(report.editing());
    let open = report.pixels.clone();
    report.key("tést")?;
    assert_ne!(report.pixels, open);
    report.key("\u{7f}")?;
    assert_eq!(report.key("\r")?, Some("tés".into()));
    assert!(!report.editing());
    report.key("u")?;
    report.key(&"x".repeat(130))?;
    assert_eq!(report.key("\r")?.unwrap(), "x".repeat(120));
    let defaults = inv.resources.get_mut("scripts/controldefaults.cs").unwrap();
    defaults.extend_from_slice(b"\nmoveMap.bind(keyboard, i, toggleMessageHud);\n");
    let mut rebound = Debrief::read(&inv)?;
    rebound.show(&entries)?;
    rebound.key("u")?;
    assert!(!rebound.editing());
    rebound.key("i")?;
    assert!(rebound.editing());
    assert_eq!(
        report.controls.bindings["keyboard\tescape"],
        "debriefContinue();"
    );
    entries.push(message("MsgDebriefResult", "Second line"));
    report.show(&entries)?;
    assert_eq!(report.controls.scroll, [2, 50, 276, 340]);
    let before = report.pixels.clone().unwrap();
    for i in 0..32 {
        entries.push(message("MsgDebriefAddLine", &format!("Player {i}")));
    }
    report.show(&entries)?;
    let after = report.pixels.as_ref().unwrap();
    assert_ne!(&before, after);
    let bottom = 4 * WIDTH * (report.controls.pane[1] + report.controls.pane[3]);
    assert_eq!(&before[bottom..], &after[bottom..]);
    let original = after.clone();
    let bar = report.controls.bar;
    report.pointer([bar.x, bar.y + bar.height - 2], false)?;
    assert_eq!(report.controls.bar.first, 1);
    report.pointer([bar.x, bar.y + 1], false)?;
    assert_eq!(report.controls.bar.first, 0);
    report.scroll([0, 0], -1)?;
    assert_eq!(report.controls.bar.first, 0);
    let [x, y, _, _] = report.controls.pane;
    report.scroll([x + 10, y + 60], -100)?;
    let last = report.controls.bar.first;
    assert!(last > 0 && last < 32);
    assert_ne!(report.pixels.as_ref().unwrap(), &original);
    report.scroll([x + 10, y + 60], -1)?;
    assert_eq!(report.controls.bar.first, last);
    report.scroll([x + 10, y + 60], 100)?;
    assert_eq!(report.pixels.as_ref().unwrap(), &original);
    let script = inv.resources.get_mut("scripts/debriefgui.cs").unwrap();
    *script = String::from_utf8_lossy(script)
        .replace("%height + 2, %w, %h", "%height + 1, %w, %h")
        .into_bytes();
    let mut changed = Debrief::read(&inv)?;
    changed.show(&entries)?;
    assert_eq!(changed.controls.scroll, [2, 49, 276, 340]);
    assert_ne!(changed.pixels, report.pixels);
    let snapshot = report.pixels.clone();
    report.hover([400, 430]);
    let lit = report.pixels.clone();
    assert_ne!(lit, snapshot);
    let (clip, volume) = report.sound().unwrap();
    assert_eq!(clip, &inv.resources["audio/gui/buttonover.wav"]);
    assert_eq!(volume, 1.);
    report.hover([401, 430]);
    assert_eq!(lit, report.pixels);
    assert!(report.sound().is_none());
    report.click([400, 430])?;
    assert_ne!(report.pixels, snapshot);
    assert_eq!(
        report.sound().unwrap().0,
        &inv.resources["audio/gui/buttondown.wav"]
    );
    report.hover([520, 430]);
    assert!(report.sound().is_none());
    report.hover([356, 306]);
    assert!(report.sound().is_some());
    assert!(!report.chat_attached());
    // A transparent button corner must retain the panel under it.
    let image = &report.layout.confirm.panel;
    assert_eq!(
        &image[at(199, 290)..at(200, 290)],
        &image[at(199, 288)..at(200, 288)]
    );
    report.key("\u{1b}")?;
    assert!(!report.closed_match());
    assert_eq!(report.pixels, snapshot);
    report.click([400, 430])?;
    report.click([360, 306])?;
    assert!(!report.closed_match());
    assert_eq!(report.pixels, snapshot);
    report.click([400, 430])?;
    report.click([227, 306])?;
    assert!(report.closed_match());
    report.proceed()?;
    assert!(!report.chat_attached());
    assert!(report.controls.bindings.is_empty());
    Ok(())
}
