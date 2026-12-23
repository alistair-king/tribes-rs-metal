//! One script-managed client log shared by ChatDlg and DebriefGui.
mod editor;
mod size;
use super::*;
use crate::script::ctf::score::panel::{field_tiles, Style, HEIGHT, WIDTH};
use crate::script::scroll;
use crate::script::{
    runtime::{Fields, Native, Program, Val, Val::*},
    Definitions,
};
use std::collections::VecDeque;

// Keep profile colour changes out of the measured text. Offsets refer
// to visible UTF-8 bytes, so a wrap never consumes a colour change.
#[derive(Debug, PartialEq)]
struct Message {
    text: String,
    colors: Vec<(usize, usize)>,
}
impl Message {
    fn parse(raw: &str, initial: usize) -> Self {
        let mut text = String::with_capacity(raw.len());
        let mut colors = vec![(0, initial)];
        let mut chars = raw.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let [b'c', digit @ b'0'..=b'9', ..] = chars.as_str().as_bytes() {
                    let index = (digit - b'0') as usize;
                    chars.next();
                    chars.next();
                    if colors.last().unwrap().0 == text.len() {
                        colors.pop();
                    }
                    if colors.last().is_none_or(|&(_, n)| n != index) {
                        colors.push((text.len(), index));
                    }
                    continue;
                }
            }
            text.push(c);
        }
        Self { text, colors }
    }
    fn runs(&self, start: usize, end: usize) -> impl Iterator<Item = (&str, usize)> {
        let first = self.colors.partition_point(|&(offset, _)| offset <= start) - 1;
        self.colors[first..]
            .iter()
            .enumerate()
            .take_while(move |(_, (offset, _))| *offset < end)
            .map(move |(i, &(offset, color))| {
                let stop = self
                    .colors
                    .get(first + i + 1)
                    .map_or(end, |&(next, _)| next.min(end));
                (&self.text[offset.max(start)..stop], color)
            })
    }
}
#[test]
fn chat_colour_runs() {
    let msg = Message::parse(r"\c3ab \c4\c2éfg\c?\c1", 0);
    assert_eq!(msg.text, r"ab éfg\c?");
    assert_eq!(msg.runs(1, 6).collect::<Vec<_>>(), [("b ", 3), ("éf", 2)]);
    assert_eq!(
        msg.runs(6, msg.text.len()).collect::<Vec<_>>(),
        [(r"g\c?", 2)]
    );
}

#[derive(Default)]
struct History {
    lines: VecDeque<Message>,
    color: usize,
    paged: bool,
}
impl Native for History {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(size::TEXT), "resize", [_, _, _, _]) => Ok(Empty),
            (Some(size::TEXT), "getgroup", []) => Ok(Object(size::CONTENT)),
            (Some(size::CONTENT), "getgroup", []) => Ok(Object(size::SCROLL)),
            (Some(size::PAGE), "isvisible", []) => Ok(Num(self.paged as u8 as f32)),
            (Some(size::PAGE), "setvisible", [v]) => {
                self.paged = v.truth();
                Ok(Empty)
            }
            (None, "hudmessagevector.getnumlines", []) => Ok(Num(self.lines.len() as f32)),
            (None, "hudmessagevector.getlinetag", [Num(0.)]) => Ok(Num(0.)),
            (None, "hudmessagevector.popfrontline", []) => {
                self.lines.pop_front();
                Ok(Empty)
            }
            (None, "hudmessagevector.pushbackline", [Text(text), _]) => {
                self.lines.push_back(Message::parse(text, self.color));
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
    replay_end: usize,
    fields: Fields,
    append: Program,
    editor: editor::Editor,
    actions: [Program; 3],
    marker: Vec<u8>,
    marker_size: [usize; 2],
    base_height: usize,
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
                || k.eq_ignore_ascii_case("$pref::chatHudLength")
        })?;
        defs.selected_callbacks(&source("scripts/client.cs")?, &["addMessageHudLine"])?;
        let mut history = History::default();
        let mut fields = Fields::default();
        fields.global("$LastHudTarget", Num(0.));
        Program::load(&defs, "ChatDefaults")?.run(&mut history, &mut fields, &[])?;
        let append = Program::objects(&defs, "addMessageHudLine", size::OBJECTS)?;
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
        let mut scroll = within(scroll("position")?, scroll("extent")?, [w, h])?;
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
        let page = gui_fields(&gui, "GuiBitmapCtrl", "chatPageDown")?;
        let marker_size = pair(page("extent")?)?;
        let [mw, mh] = marker_size;
        if mw == 0 || mw > w || mh == 0 || mh > h {
            return Err("bad page marker size".into());
        }
        let mut marker = vec![0; 4 * mw * mh];
        let key = format!("textures/{}.png", page("bitmap")?).to_lowercase();
        let png = inv
            .resources
            .get(&key)
            .ok_or_else(|| format!("missing {key}"))?;
        if unsafe { decode_rgba(png.as_ptr(), png.len(), marker.as_mut_ptr(), mw, mh, 4 * mw) } != 1
        {
            return Err("bad page marker".into());
        }
        let actions = size::init(inv, &gui, style.size, &mut history, &mut fields)?;
        let [height, sh] = size::heights(&fields, scroll[1], line)?;
        scroll[3] = sh;
        Ok(Self {
            editor: editor::Editor::read(inv, &profiles, &mut fields)?,
            actions,
            marker,
            marker_size,
            base_height: h,
            origin,
            parent: parent_width,
            canvas,
            field: [w, height],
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
            replay_end: 0,
            fields,
            append,
            width: 0,
        })
    }
    // Rebuild history on rewind without playing past audio. The original
    // addMessageHudLine callback owns pruning and the line count.
    pub fn replay(&mut self, lines: &[(usize, String, usize)], tick: usize) -> Result<(), String> {
        let end = lines.partition_point(|(t, _, _)| *t <= tick);
        if end < self.replay_end {
            self.history = History::default();
            self.replay_end = 0;
            self.width = 0;
            self.from_bottom = 0;
        }
        if let Some(limit) = self.fields.global_value("$pref::HudMessageLogSize") {
            let keep = limit.number()? as usize;
            if keep > 0 {
                self.replay_end = self.replay_end.max(end.saturating_sub(keep));
            }
        }
        for (_, text, color) in &lines[self.replay_end..end] {
            self.push(text, *color)?;
            self.replay_end += 1;
        }
        Ok(())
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
    pub fn action(&mut self, index: usize) -> Result<(), String> {
        self.actions.get(index).ok_or("unknown chat action")?.run(
            &mut self.history,
            &mut self.fields,
            &[Num(1.)],
        )?;
        let [height, sh] = size::heights(&self.fields, self.scroll[1], self.line)?;
        self.field[1] = height;
        self.scroll[3] = sh;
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
                let row = if y < 8 {
                    y
                } else if y >= h - 8 {
                    self.base_height - (h - y)
                } else {
                    8 + (y - 8) * (self.base_height - 16) / (h - 16)
                };
                for x in 0..width {
                    let col = if x < 8 {
                        x
                    } else if x >= width - 8 {
                        w - (width - x)
                    } else {
                        8 + (x - 8) * (w - 16) / (width - 16)
                    };
                    let src = (row * w + col) * 4;
                    let dst = (y * width + x) * 4;
                    self.pixels[dst..dst + 4].copy_from_slice(&self.base[src..src + 4]);
                }
            }
            self.draw_editor(width, h);
            let [x, y, sw, sh] = self.scroll;
            let available = width.saturating_sub(w - sw);
            self.draw_text(width, [x, y, available, sh], true);
            if self.history.paged {
                if let Some([mx, my]) = self
                    .fields
                    .get(size::PAGE, "position")
                    .and_then(|v| pair(&v.text().ok()?).ok())
                {
                    let [mw, mh] = self.marker_size;
                    let mx = width.saturating_sub(w.saturating_sub(mx));
                    if mx + mw <= width && my.saturating_add(mh) <= h {
                        layer(
                            &mut self.pixels,
                            width,
                            [mx, my, mw, mh],
                            &self.marker,
                            [255; 3],
                            1.,
                        );
                    }
                }
            }
        }
        let [x, y] = self.origin;
        (
            [x, y, width, self.pixels.len() / (width * 4)].map(|v| v as u32),
            &self.pixels,
        )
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
            self.draw_text(stride, [0, 0, w, h], false);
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
    fn draw_text(&mut self, width: usize, [x, y, available, sh]: Rect, live: bool) {
        let rows = sh / self.line;
        let pinned = live && self.history.paged;
        self.wrapped = 0;
        let mut lines = VecDeque::new();
        for message in &self.history.lines {
            let mut offset = 0;
            for paragraph in message.text.split_inclusive('\n') {
                let mut rest = paragraph.trim_end_matches(['\r', '\n']);
                let end_offset = offset + rest.len();
                offset += paragraph.len();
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
                    if !pinned && lines.len() == rows.saturating_add(self.from_bottom) {
                        lines.pop_front();
                    }
                    self.wrapped += 1;
                    let start = end_offset - rest.len();
                    lines.push_back((indent, message, start, start + end));
                    rest = rest[end..].trim_start();
                    indent = self.indent;
                }
            }
        }
        let max = self.wrapped.saturating_sub(rows);
        let first = if pinned {
            let y = self
                .fields
                .get(size::TEXT, "position")
                .and_then(|v| v.text().ok())
                .and_then(|s| s.split_whitespace().nth(1)?.parse::<i32>().ok())
                .unwrap_or(0);
            (y.saturating_neg().max(0) as usize / self.line).min(max)
        } else {
            max
        };
        if live {
            self.fields.put(
                size::TEXT,
                "extent",
                Text(format!("{} {}", available, self.wrapped * self.line)),
            );
            self.fields.put(
                size::TEXT,
                "position",
                Text(format!("0 -{}", first * self.line)),
            );
        } else {
            self.from_bottom = lines.len().saturating_sub(rows);
        }
        for (row, (mut indent, message, start, end)) in lines
            .into_iter()
            .skip(if pinned { first } else { 0 })
            .take(rows)
            .enumerate()
        {
            for (text, index) in message.runs(start, end) {
                let color = *self.colors.get(index).unwrap_or(&self.colors[0]);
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
                indent += self.style.face.advance_width(text);
            }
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
    let lines = [(12, "First".into(), 3), (42, "Second".into(), 4)];
    chat.replay(&lines, 12).unwrap();
    let first = chat.draw(640).1.to_vec();
    assert_ne!(first, empty);
    chat.replay(&lines, 42).unwrap();
    chat.replay(&lines, 42).unwrap();
    assert_eq!(chat.history.lines.len(), 2);
    chat.replay(&lines, 12).unwrap();
    assert_eq!(chat.draw(640).1, first);
    chat.replay(&lines, 0).unwrap();
    assert_eq!(chat.draw(640).1, empty);
    assert_eq!(chat.chat_input(), (b'u', false));
    chat.key("u").unwrap();
    assert!(chat.chat_input().1);
    assert_eq!(chat.draw(640).0, [8, 8, 256, 97]);
    let open = chat.draw(640).1.to_vec();
    chat.key(" hello!").unwrap();
    assert_ne!(chat.draw(640).1, open);
    chat.key("\u{7f}").unwrap();
    assert_eq!(chat.key("\r").unwrap().as_deref(), Some("hello"));
    assert!(!chat.chat_input().1);
    chat.action(0).unwrap();
    chat.key("U").unwrap();
    assert_eq!(chat.draw(1440).0, [8, 8, 631, 165]);
    chat.key("discard").unwrap();
    assert!(chat.key("\u{1b}").unwrap().is_none());
    chat.action(0).unwrap();
    chat.action(0).unwrap();
    assert_eq!(chat.draw(640).1, empty);
    assert_eq!(chat.colors[2], [219, 200, 128]);
    chat.push("Flag returned", 2).unwrap();
    let one = chat.draw(640).1.to_vec();
    assert_ne!(empty, one);
    // Colour controls take no space, and the tinted prefix retains its pixels.
    let mut mixed = Chat::read(&inv).unwrap();
    mixed.push(r"Flag \c0returned", 2).unwrap();
    let marked = mixed.draw(640).1.to_vec();
    assert_ne!(one, marked);
    let split = mixed.scroll[0] + mixed.style.face.advance_width("Flag ");
    for (plain, tinted) in one
        .as_chunks::<1024>()
        .0
        .iter()
        .zip(marked.as_chunks::<1024>().0)
    {
        assert_eq!(&plain[..4 * split], &tinted[..4 * split]);
        assert!(plain
            .as_chunks::<4>()
            .0
            .iter()
            .zip(tinted.as_chunks::<4>().0)
            .all(|(a, b)| a[3] == b[3]));
    }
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
    for height in [140, 200, 72] {
        chat.action(0).unwrap();
        assert_eq!(chat.draw(640).0, [8, 8, 256, height]);
    }
    assert_eq!(chat.draw(640).1, in_game);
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
    assert_eq!(chat.history.lines.front().unwrap().text, "message 10");
    let recent = chat.draw(640).1.to_vec();
    chat.action(1).unwrap();
    let older = chat.draw(640).1.to_vec();
    assert!(chat.history.paged);
    assert_ne!(recent, older);
    chat.push("new while paged", 0).unwrap();
    assert_eq!(older, chat.draw(640).1);
    chat.action(2).unwrap();
    chat.draw(640);
    chat.action(2).unwrap();
    assert!(!chat.history.paged);
    assert_ne!(older, chat.draw(640).1);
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
    inv.resources
        .get_mut("scripts/controldefaults.cs")
        .unwrap()
        .extend_from_slice(b"\nmoveMap.bind(keyboard, i, toggleMessageHud);\n");
    let mut short = Chat::read(&inv).unwrap();
    assert_eq!(short.chat_input(), (b'i', false));
    for i in 0..6 {
        short.key("i").unwrap();
        short.key(&i.to_string().repeat(150)).unwrap();
        assert_eq!(short.key("\r").unwrap().unwrap().len(), 120);
    }
    short.key("i").unwrap();
    for _ in 0..7 {
        short.key("\u{f700}").unwrap();
    }
    assert_eq!(short.key("\r").unwrap().unwrap(), "1".repeat(120));
    short.key("i").unwrap();
    short.key("draft").unwrap();
    short.key("\u{f700}").unwrap();
    short.key("\u{f701}").unwrap();
    assert_eq!(short.key("\r").unwrap().unwrap(), "draft");
    for text in ["one", "two", "three"] {
        short.push(text, 0).unwrap();
    }
    assert_eq!(short.history.lines.len(), 2);
    assert_eq!(short.history.lines.front().unwrap().text, "two");
}
