//! One script-managed client log shared by ChatDlg and DebriefGui.
use super::*;
use crate::script::ctf::score::panel::{field_tiles, Style, HEIGHT, WIDTH};
use crate::script::scroll;
use crate::script::{
    runtime::{Fields, Native, Program, Val, Val::*},
    Definitions,
};
use std::collections::VecDeque;

#[derive(Default)]
struct History {
    lines: VecDeque<(String, usize)>,
    color: usize,
}
impl Native for History {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "chatpagedown.isvisible", []) => Ok(Num(0.)),
            (None, "chatpagedown.setvisible", [v]) if !v.truth() => Ok(Empty),
            (None, "hudmessagevector.getnumlines", []) => Ok(Num(self.lines.len() as f32)),
            (None, "hudmessagevector.getlinetag", [Num(0.)]) => Ok(Num(0.)),
            (None, "hudmessagevector.popfrontline", []) => {
                self.lines.pop_front();
                Ok(Empty)
            }
            (None, "hudmessagevector.pushbackline", [Text(text), _]) => {
                self.lines.push_back((text.clone(), self.color));
                Ok(Empty)
            }
            _ => Err(format!("unsupported chat call {id:?} {name} {args:?}")),
        }
    }
}

pub(crate) struct Chat {
    origin: [usize; 2],
    parent: usize,
    canvas: usize,
    field: [usize; 2],
    scroll: Rect,
    debrief: Rect,
    showing_results: bool,
    from_bottom: usize,
    bar: scroll::Bar,
    skin: scroll::Skin,
    wrapped: usize,
    base: Vec<u8>,
    pixels: Vec<u8>,
    style: Style,
    line: usize,
    indent: usize,
    colors: Vec<[u8; 3]>,
    history: History,
    fields: Fields,
    append: Program,
    width: usize,
}
impl Chat {
    pub fn read(inv: &crate::Inventory) -> Result<Self, String> {
        let source = |path| {
            inv.asset(path)
                .map(String::from_utf8_lossy)
                .map_err(|e| e.to_string())
        };
        let mut defs = Definitions::default();
        defs.table_assignments(&source("scripts/clientdefaults.cs")?, "ChatDefaults", |k| {
            k.eq_ignore_ascii_case("$pref::HudMessageLogSize")
        })?;
        defs.selected_callbacks(&source("scripts/client.cs")?, &["addMessageHudLine"])?;
        let mut history = History::default();
        let mut fields = Fields::default();
        fields.global("$LastHudTarget", Num(0.));
        Program::load(&defs, "ChatDefaults")?.run(&mut history, &mut fields, &[])?;
        let append = Program::load(&defs, "addMessageHudLine")?;
        let gui = source("gui/chatdlg.gui")?;
        let gui = crate::script::lex(&gui)?;
        let profiles = source("gui/guiprofiles.cs")?;
        let profiles = crate::script::lex(&profiles)?;
        let root = gui_fields(&gui, "GuiControl", "MainChatHud")?;
        let canvas = pair(root("extent")?)?[0];
        let parent = gui_fields(&gui, "GuiNoMouseCtrl", "")?;
        let parent_width = pair(parent("extent")?)?[0];
        let field = gui_fields(&gui, "ShellFieldCtrl", "OuterChatHud")?;
        let origin = pair(field("position")?)?;
        let [w, h] = pair(field("extent")?)?;
        if canvas == 0
            || parent_width < w
            || parent("horizSizing")? != "relative"
            || field("horizSizing")? != "width"
            || h > 256
        {
            return Err("invalid chat layout".into());
        }
        let scroll = gui_fields(&gui, "GuiScrollCtrl", "ChatScrollHud")?;
        let scroll = within(scroll("position")?, scroll("extent")?, [w, h])?;
        let control = gui_fields(&gui, "GuiMessageVectorCtrl", "ChatHud")?;
        let number = |s: &str| {
            s.parse::<usize>()
                .map_err(|_| format!("bad chat value {s}"))
        };
        let indent = number(control("lineContinuedIndex")?)?;
        let max = number(control("maxColorIndex")?)?;
        let profile = control("profile")?;
        let style = Style::read(&inv.resources, &profiles, profile)?;
        let line = number(control("lineSpacing")?)?
            .checked_add(style.size as usize)
            .ok_or("invalid chat line height")?;
        if line == 0 || line > scroll[3] || indent >= scroll[2] || max > 9 {
            return Err("invalid chat text dimensions".into());
        }
        let mut colors = vec![style.color];
        let start = profiles
            .iter()
            .position(|v| v.trim_matches('"') == profile)
            .ok_or("chat profile")?;
        let body = &profiles[start..];
        let body = &body[..body.iter().position(|s| *s == "}").ok_or("chat colors")?];
        for i in 1..=max {
            let key = i.to_string();
            let row = body
                .windows(7)
                .find(|r| r[..2] == ["fontColors", "["] && r[2] == key && r[3..5] == ["]", "="])
                .ok_or("chat palette")?;
            colors.push(rgb(row[5].trim_matches('"'))?);
        }
        let results = source("gui/debriefgui.gui")?;
        let results = crate::script::lex(&results)?;
        let scroller = gui_fields(&results, "ShellScrollCtrl", "DB_ChatScroll")?;
        let [sx, sy, sw, sh] = within(scroller("position")?, scroller("extent")?, [WIDTH, HEIGHT])?;
        let content = crate::script::mission::object_bodies(&results, "GuiScrollContentCtrl")?
            .into_iter()
            .find(|t| t.contains(&"DB_ChatVector"))
            .ok_or("missing debrief chat content")?;
        use crate::script::mission::field as property;
        let [cx, cy, cw, ch] = within(
            property(content, "position")?,
            property(content, "extent")?,
            [sw, sh],
        )?;
        let vector = gui_fields(&results, "GuiMessageVectorCtrl", "DB_ChatVector")?;
        let [x, y, vw, vh] = within(vector("position")?, vector("extent")?, [cw, ch])?;
        if vector("profile")? != profile
            || number(vector("lineContinuedIndex")?)? != indent
            || number(vector("lineSpacing")?)? + style.size as usize != line
            || number(vector("maxColorIndex")?)? != max
            || vh < line
            || vw <= indent
        {
            return Err("incompatible chat vector layout".into());
        }
        let debrief = [sx + cx + x, sy + cy + y, vw, vh];
        let mut reference = vec![0; WIDTH * HEIGHT * 4];
        field_tiles(
            &inv.resources,
            &gui,
            &profiles,
            "OuterChatHud",
            [0, 0, w, h],
            &mut reference,
        )?;
        let base = reference
            .as_chunks::<{ 4 * WIDTH }>()
            .0
            .iter()
            .take(h)
            .flat_map(|row| row[..4 * w].iter().copied())
            .collect();
        Ok(Self {
            origin,
            parent: parent_width,
            canvas,
            field: [w, h],
            scroll,
            debrief,
            showing_results: false,
            from_bottom: 0,
            bar: Default::default(),
            skin: scroll::Skin::read(inv, &results, &profiles, "DB_ChatScroll")?,
            wrapped: 0,
            base,
            pixels: vec![],
            style,
            line,
            indent,
            colors,
            history,
            fields,
            append,
            width: 0,
        })
    }
    pub fn push(&mut self, text: &str, color: usize) -> Result<(), String> {
        if text.is_empty() {
            return Ok(());
        }
        self.history.color = color;
        self.append
            .run(&mut self.history, &mut self.fields, &[Text(text.into())])?;
        self.showing_results = false;
        self.from_bottom = 0;
        self.width = 0;
        Ok(())
    }
    pub fn draw(&mut self, screen: u32) -> ([u32; 4], &[u8]) {
        let [w, h] = self.field;
        let width = ((screen as usize * self.parent / self.canvas).saturating_sub(self.parent - w))
            .clamp(32, 4096);
        if width != self.width || self.showing_results {
            self.showing_results = false;
            self.from_bottom = 0;
            self.width = width;
            self.pixels.resize(width * h * 4, 0);
            for y in 0..h {
                for x in 0..width {
                    let col = if x < 8 {
                        x
                    } else if x >= width - 8 {
                        w - (width - x)
                    } else {
                        8 + (x - 8) * (w - 16) / (width - 16)
                    };
                    let src = (y * w + col) * 4;
                    let dst = (y * width + x) * 4;
                    self.pixels[dst..dst + 4].copy_from_slice(&self.base[src..src + 4]);
                }
            }
            let [x, y, sw, sh] = self.scroll;
            let available = width.saturating_sub(w - sw);
            self.draw_text(width, [x, y, available, sh]);
        }
        let [x, y] = self.origin;
        ([x, y, width, h].map(|v| v as u32), &self.pixels)
    }
    pub fn scroll_results(&mut self, [px, py]: [usize; 2], rows: isize) {
        let [x, y, w, h] = self.debrief;
        if (x..x + w).contains(&px) && (y..y + h).contains(&py) {
            self.width = 0;
            self.from_bottom = self.from_bottom.saturating_add_signed(rows);
            self.showing_results = false;
        }
    }
    pub fn pointer(&mut self, p: [usize; 2], drag: bool) {
        if let Some(first) = self.bar.pointer(p, drag) {
            self.from_bottom = self.bar.total.saturating_sub(self.bar.visible + first);
            self.showing_results = false;
            self.width = 0;
        }
    }
    pub fn draw_results(&mut self) -> ([u32; 4], &[u8]) {
        let [x, y, w, h] = self.debrief;
        let stride = w + scroll::WIDTH;
        if !self.showing_results {
            self.pixels.clear();
            self.pixels.resize(stride * h * 4, 0);
            self.draw_text(stride, [0, 0, w, h]);
            let rows = h / self.line;
            self.bar.update(
                [x + w, y, h],
                rows,
                self.wrapped,
                self.wrapped.saturating_sub(rows + self.from_bottom),
            );
            self.skin.draw(self.bar, &mut self.pixels, stride, [x, y]);
            self.showing_results = true;
        }
        ([x, y, stride, h].map(|v| v as u32), &self.pixels)
    }
    fn draw_text(&mut self, width: usize, [x, y, available, sh]: Rect) {
        let rows = sh / self.line;
        self.wrapped = 0;
        let mut lines = VecDeque::new();
        for (text, color) in &self.history.lines {
            let tint = self.colors.get(*color).unwrap_or(&self.colors[0]);
            for paragraph in text.lines() {
                let mut rest = paragraph;
                let mut indent = 0;
                while !rest.is_empty() {
                    let mut end = 0;
                    let mut space = None;
                    let mut used = indent;
                    for (at, c) in rest.char_indices() {
                        used += self.style.face.advance_width(&rest[at..at + c.len_utf8()]);
                        if c == ' ' && at > 0 {
                            space = Some(at);
                        }
                        if used > available && end > 0 {
                            end = space.unwrap_or(end);
                            break;
                        }
                        end = at + c.len_utf8();
                    }
                    if lines.len() == rows.saturating_add(self.from_bottom) {
                        lines.pop_front();
                    }
                    self.wrapped += 1;
                    lines.push_back((indent, &rest[..end], *tint));
                    rest = rest[end..].trim_start();
                    indent = self.indent;
                }
            }
        }
        self.from_bottom = lines.len().saturating_sub(rows);
        for (row, (indent, text, color)) in lines.into_iter().take(rows).enumerate() {
            self.style.face.draw(
                &mut self.pixels,
                width,
                [
                    x + indent,
                    y + row * self.line,
                    available.saturating_sub(indent),
                    self.line,
                ],
                text,
                color,
                0,
            );
        }
    }
}
#[test]
#[ignore = "local installer"]
fn playgui_chat() {
    let mut inv = crate::Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
    let mut chat = Chat::read(&inv).unwrap();
    let (rect, empty) = chat.draw(640);
    assert_eq!(rect, [8, 8, 256, 72]);
    let empty = empty.to_vec();
    assert_eq!(chat.colors[2], [219, 200, 128]);
    chat.push("Flag returned", 2).unwrap();
    let one = chat.draw(640).1.to_vec();
    assert_ne!(empty, one);
    chat.push("Round over", 0).unwrap();
    let two = chat.draw(640).1.to_vec();
    assert_ne!(two, one);
    assert_eq!(two[..256 * 20 * 4], one[..256 * 20 * 4]);
    assert_eq!(chat.draw(1440).0, [8, 8, 631, 72]);
    assert_eq!(chat.draw(640).1, two);
    for _ in 0..5 {
        chat.push("New message", 0).unwrap();
    }
    assert_eq!(chat.history.lines.len(), 7);
    let in_game = chat.draw(640).1.to_vec();
    let (bounds, results) = chat.draw_results();
    assert_eq!(bounds, [57, 25, 237, 170]);
    assert!(results
        .as_chunks::<{ 4 * 237 }>()
        .0
        .iter()
        .skip(80)
        .any(|line| line[..4 * 221].iter().any(|v| *v != 0)));
    assert_eq!(chat.draw(640).1, in_game);
    for i in 0..50 {
        chat.push(&format!("message {i}"), 0).unwrap();
    }
    assert_eq!(chat.history.lines.len(), 40);
    assert_eq!(chat.history.lines.front().unwrap().0, "message 10");
    let bottom = chat.draw_results().1.to_vec();
    chat.pointer([284, 29], false);
    assert_ne!(chat.draw_results().1, bottom);
    chat.pointer([284, 190], false);
    assert_eq!(chat.draw_results().1, bottom);
    chat.pointer([282, 173], false);
    chat.pointer([282, 34], true);
    assert_ne!(chat.draw_results().1, bottom);
    chat.scroll_results([58, 26], -100);
    chat.scroll_results([0, 0], 1);
    assert_eq!(chat.draw_results().1, bottom);
    chat.scroll_results([58, 26], 100);
    let top = chat.draw_results().1.to_vec();
    assert_ne!(top, bottom);
    chat.scroll_results([58, 26], 1);
    assert_eq!(chat.draw_results().1, top);
    chat.scroll_results([58, 26], -100);
    assert_eq!(chat.draw_results().1, bottom);
    chat.push(&"W".repeat(1000), 2).unwrap();
    chat.draw(320);
    let defaults = inv.resources.get_mut("scripts/clientdefaults.cs").unwrap();
    defaults.extend_from_slice(b"\n$pref::HudMessageLogSize = 2;\n");
    let mut short = Chat::read(&inv).unwrap();
    for text in ["one", "two", "three"] {
        short.push(text, 0).unwrap();
    }
    assert_eq!(short.history.lines.len(), 2);
    assert_eq!(short.history.lines.front().unwrap().0, "two");
}
