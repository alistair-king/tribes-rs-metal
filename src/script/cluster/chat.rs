//! The visible tail of ChatDlg's message vector, in logical GUI coordinates.
use super::*;
use crate::script::ctf::score::panel::{field_tiles, Style, HEIGHT, WIDTH};
use std::collections::VecDeque;
pub(crate) struct Chat {
    origin: [usize; 2],
    parent: usize,
    canvas: usize,
    field: [usize; 2],
    scroll: Rect,
    base: Vec<u8>,
    pixels: Vec<u8>,
    style: Style,
    line: usize,
    indent: usize,
    colors: Vec<[u8; 3]>,
    messages: VecDeque<(String, usize)>,
    width: usize,
}
impl Chat {
    pub fn read(inv: &crate::Inventory) -> Result<Self, String> {
        let source = |path| {
            inv.asset(path)
                .map(String::from_utf8_lossy)
                .map_err(|e| e.to_string())
        };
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
            base,
            pixels: vec![],
            style,
            line,
            indent,
            colors,
            messages: VecDeque::new(),
            width: 0,
        })
    }
    pub fn push(&mut self, text: &str, color: usize) {
        if text.is_empty() {
            return;
        }
        // Retain enough messages to reflow even when every message fits one row.
        if self.messages.len() >= self.scroll[3] / self.line {
            self.messages.pop_front();
        }
        self.messages.push_back((text.to_string(), color));
        self.width = 0;
    }
    pub fn draw(&mut self, screen: u32) -> ([u32; 4], &[u8]) {
        let [w, h] = self.field;
        let width = ((screen as usize * self.parent / self.canvas).saturating_sub(self.parent - w))
            .clamp(32, 4096);
        if width != self.width {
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
            let rows = sh / self.line;
            let mut lines = VecDeque::new();
            for (text, color) in &self.messages {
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
                        if lines.len() == rows {
                            lines.pop_front();
                        }
                        lines.push_back((indent, &rest[..end], *tint));
                        rest = rest[end..].trim_start();
                        indent = self.indent;
                    }
                }
            }
            for (row, (indent, text, color)) in lines.into_iter().enumerate() {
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
        let [x, y] = self.origin;
        ([x, y, width, h].map(|v| v as u32), &self.pixels)
    }
}
#[test]
#[ignore = "local installer"]
fn playgui_chat() {
    let inv = crate::Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
    let mut chat = Chat::read(&inv).unwrap();
    let (rect, empty) = chat.draw(640);
    assert_eq!(rect, [8, 8, 256, 72]);
    let empty = empty.to_vec();
    assert_eq!(chat.colors[2], [219, 200, 128]);
    chat.push("Flag returned", 2);
    let one = chat.draw(640).1.to_vec();
    assert_ne!(empty, one);
    chat.push("Round over", 0);
    let two = chat.draw(640).1.to_vec();
    assert_ne!(two, one);
    assert_eq!(two[..256 * 20 * 4], one[..256 * 20 * 4]);
    assert_eq!(chat.draw(1440).0, [8, 8, 631, 72]);
    assert_eq!(chat.draw(640).1, two);
    for _ in 0..5 {
        chat.push("New message", 0);
    }
    assert_eq!(chat.messages.len(), 4);
    chat.push(&"W".repeat(1000), 2);
    chat.draw(320);
}
