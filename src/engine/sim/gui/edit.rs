//! Boxes in which the player types.
use super::{
    super::{
        methods::{this, Row},
        Sim,
    },
    art::Font,
    layout::int,
    look::Color,
    paint::{Area, Painter, GREY, WHITE},
    shell, Rect,
};
use crate::engine::vm::{from_bytes, to_bytes, Vm};
use std::rc::Rc;

/// Room left of the text, and how long the cursor stays on or off.
const MARGIN: i32 = 3;
const BLINK: u32 = 500;

#[derive(Default)]
pub(super) struct Edit {
    /// Places count characters.
    cursor: usize,
    /// Where the selection began.
    anchor: Option<usize>,
    /// How far the text has moved to the left.
    shift: i32,
    history: Vec<Rc<str>>,
    /// The entry of the history that shows.
    entry: Option<usize>,
    /// Changed since the player pressed return.
    dirty: bool,
}
impl Edit {
    fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor.filter(|anchor| *anchor != self.cursor)?;
        Some((anchor.min(self.cursor), anchor.max(self.cursor)))
    }
}

impl Vm<Sim> {
    pub(super) fn is_edit(&self, id: u32) -> bool {
        self.host.is_a(id, "GuiTextEditCtrl")
    }
    fn edit(&mut self, id: u32) -> &mut Edit {
        self.host.screen.edits.entry(id).or_default()
    }
    /// A script or the history chose another text.
    pub(super) fn set_edit(&mut self, id: u32, text: &str) {
        let count = to_bytes(text).len();
        self.host.screen.control(id).text = text.into();
        let edit = self.edit(id);
        edit.cursor = count;
        edit.anchor = None;
    }
    /// Put codes where the selection or the cursor is.
    fn type_in(&mut self, id: u32, codes: &[u8]) {
        let mut text = to_bytes(&self.host.screen.shown(id));
        let count = text.len();
        let edit = self.edit(id);
        edit.cursor = edit.cursor.min(count);
        let (from, to) = edit.selection().unwrap_or((edit.cursor, edit.cursor));
        text.splice(from..to.min(count), codes.iter().copied());
        edit.cursor = from + codes.len();
        edit.anchor = None;
        edit.dirty = true;
        self.host.screen.control(id).text = from_bytes(&text).into();
        self.write_variable(id);
        self.command(id, "command");
    }
    /// A character from the keyboard. False if nobody types.
    pub fn typed(&mut self, code: char) -> bool {
        let Some(id) = self.host.screen.focus.filter(|id| self.is_edit(*id)) else {
            return false;
        };
        let codes = to_bytes(&code.to_string());
        let shown = self.host.screen.shown(id);
        let number = code.is_ascii_digit() || code == '-' && shown.is_empty();
        let allowed = !self.look(id).numbers_only || number;
        if !code.is_control() && allowed {
            self.type_in(id, &codes);
        } else if !code.is_control() {
            self.command(id, "deniedSound");
        }
        true
    }
    /// A key for the box that has the focus. False if the game may have it.
    pub(super) fn edit_key(&mut self, id: u32, action: &str) -> bool {
        let count = to_bytes(&self.host.screen.shown(id)).len();
        let edit = self.edit(id);
        let cursor = edit.cursor.min(count);
        let mark = |edit: &mut Edit, to| {
            edit.anchor.get_or_insert(cursor);
            edit.cursor = to;
        };
        let go = |edit: &mut Edit, to| {
            edit.anchor = None;
            edit.cursor = to;
        };
        match action {
            "left" => go(edit, cursor.saturating_sub(1)),
            "right" => go(edit, (cursor + 1).min(count)),
            "home" => go(edit, 0),
            "end" => go(edit, count),
            "shift left" => mark(edit, cursor.saturating_sub(1)),
            "shift right" => mark(edit, (cursor + 1).min(count)),
            "shift home" => mark(edit, 0),
            "shift end" => mark(edit, count),
            "backspace" | "shift backspace" => {
                if edit.selection().is_none() {
                    mark(edit, cursor.saturating_sub(1));
                }
                self.type_in(id, &[]);
            }
            "delete" => {
                if edit.selection().is_none() {
                    mark(edit, (cursor + 1).min(count));
                }
                self.type_in(id, &[]);
            }
            "ctrl c" | "ctrl x" | "cmd c" | "cmd x" => {
                if let Some((from, to)) = edit.selection() {
                    let text = to_bytes(&self.host.screen.shown(id));
                    self.host.screen.clipboard = text[from..to].to_vec();
                    if action.ends_with('x') {
                        self.type_in(id, &[]);
                    }
                }
            }
            "ctrl v" | "cmd v" => {
                let codes = self.host.screen.clipboard.clone();
                self.type_in(id, &codes);
            }
            "ctrl a" | "cmd a" => {
                edit.anchor = Some(0);
                edit.cursor = count;
            }
            "ctrl u" => {
                go(edit, 0);
                mark(edit, count);
                self.type_in(id, &[]);
            }
            "up" | "down" => self.browse(id, action == "up"),
            "return" | "enter" | "numpadenter" => {
                self.remember(id);
                self.command(id, "altCommand");
                if self.look(id).return_tab {
                    self.next_control(false);
                }
            }
            "escape" if !self.host.text(id, "escapeCommand").is_empty() => {
                self.command(id, "escapeCommand");
            }
            "tab" if &*self.host.text(id, "tabComplete") == "1" => {
                self.notify(id, "onTabComplete", &["0".into()]);
            }
            // Letters arrive a second time as text.
            _ => {
                let plain = action.strip_prefix("shift ").unwrap_or(action);
                let named = ["space", "minus", "equals", "comma", "period", "slash"];
                let named = named.contains(&plain) || plain.starts_with("numpad");
                let marks = [
                    "lbracket",
                    "rbracket",
                    "backslash",
                    "semicolon",
                    "apostrophe",
                    "tilde",
                ];
                return plain.len() == 1 || named || marks.contains(&plain);
            }
        }
        true
    }
    /// Keep what was typed for the up key.
    fn remember(&mut self, id: u32) {
        let [most] = self.host.ints::<1>(id, "historySize");
        let text = self.host.screen.shown(id);
        let edit = self.edit(id);
        edit.dirty = false;
        edit.entry = None;
        if most > 0 && !text.is_empty() && edit.history.last() != Some(&text) {
            edit.history.push(text);
            let extra = edit.history.len().saturating_sub(most as usize);
            edit.history.drain(..extra);
        }
    }
    fn browse(&mut self, id: u32, back: bool) {
        let edit = self.edit(id);
        let count = edit.history.len();
        let now = edit.entry.unwrap_or(count);
        let next = if back {
            now.saturating_sub(1)
        } else {
            (now + 1).min(count)
        };
        if count == 0 {
            return;
        }
        edit.entry = Some(next);
        let text = edit.history.get(next).cloned().unwrap_or_default();
        self.set_edit(id, &text);
    }
    /// The player is done with a box.
    pub(super) fn leave_edit(&mut self, id: u32) {
        self.command(id, "validate");
    }
    /// What the box shows. Passwords stay secret.
    fn visible_text(&self, id: u32) -> Vec<u8> {
        let mut text = to_bytes(&self.host.screen.shown(id));
        if &*self.host.text(id, "password") == "1" {
            text.fill(b'*');
        }
        text
    }
    /// Where the text begins, from the left edge of the control.
    fn text_left(&mut self, id: u32) -> i32 {
        let left = if self.host.is_a(id, "ShellTextEditCtrl") {
            self.look(id).offset[0]
        } else {
            MARGIN
        };
        left - self.edit(id).shift
    }
    /// The pointer pressed the box, or moves while it is held.
    pub(super) fn point_edit(&mut self, id: u32, x: i32, press: bool) {
        let Some(font) = self.look(id).font.clone() else {
            return;
        };
        let mut left = self.text_left(id);
        let text = self.visible_text(id);
        let mut place = 0;
        for code in &text {
            let wide = font.advance(*code);
            if x < left + wide / 2 {
                break;
            }
            left += wide;
            place += 1;
        }
        let edit = self.edit(id);
        if press {
            edit.anchor = Some(place);
        }
        edit.cursor = place;
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, look) = (area.id, &area.look);
    let active = vm.host.screen.is_active(id);
    let focus = active && vm.host.screen.focus == Some(id);
    let mut inside = area.rect.inset(MARGIN - 1);
    if vm.host.is_a(id, "ShellTextEditCtrl") {
        let Some(parts) = vm.parts(&look.bitmap, 2, 3) else {
            return;
        };
        let row = |i: usize| &*parts[2 * i + usize::from(focus)];
        let tint = if active { WHITE } else { GREY };
        shell::three(p, [row(0), row(1), row(2)], area.rect, tint);
        inside = area.rect;
        inside.at[0] += look.offset[0];
        inside.size[0] -= 2 * look.offset[0];
    } else {
        p.back(area);
    }
    let Some(font) = look.font.clone() else {
        return;
    };
    let text = vm.visible_text(id);
    let advance = |codes: &[u8]| -> i32 { codes.iter().map(|c| font.advance(*c)).sum() };
    let clock = vm.host.screen.clock;
    let edit = vm.edit(id);
    let cursor = edit.cursor.min(text.len());
    let selection = edit.selection().filter(|_| focus);
    // Keep the cursor in view.
    let place = advance(&text[..cursor]);
    let room = inside.size[0] - 1;
    let most = (advance(&text) - room).max(0);
    edit.shift = if focus {
        edit.shift
            .clamp((place - room).max(0), place.max(0))
            .min(most)
    } else {
        0
    };
    let left = inside.at[0] - edit.shift;
    let top = area.rect.at[1] + (area.rect.size[1] - font.height) / 2;
    let clip = p.clip;
    p.clip = clip.within(inside);
    let color = if active {
        look.colors[0]
    } else {
        look.colors[2]
    };
    write(p, &font, [left, top], &text, color);
    if let Some((from, to)) = selection {
        let to = to.min(text.len());
        let from = from.min(to);
        let start = left + advance(&text[..from]);
        let wide = advance(&text[from..to]);
        p.fill(Rect::new(start, top, wide, font.height), look.fill[1]);
        write(p, &font, [start, top], &text[from..to], look.colors[1]);
    }
    if focus && (clock / BLINK).is_multiple_of(2) {
        p.fill(Rect::new(left + place, top, 1, font.height), look.cursor);
    }
    p.clip = clip;
}
fn write(p: &mut Painter, font: &Font, at: [i32; 2], codes: &[u8], color: Color) {
    p.codes(font, at, codes, &mut super::paint::Pen::new(color), &[]);
}

pub(super) const CALLS: &[Row] = &[
    ("GuiTextEditCtrl", "getCursorPos", |vm, a| {
        vm.edit(this(a)).cursor.into()
    }),
    ("GuiTextEditCtrl", "setCursorPos", |vm, a| {
        let count = to_bytes(&vm.host.screen.shown(this(a))).len();
        let edit = vm.edit(this(a));
        edit.cursor = (int(&a[1]).max(0) as usize).min(count);
        edit.anchor = None;
        ().into()
    }),
    ("GuiTextEditCtrl", "selectAll", |vm, a| {
        let count = to_bytes(&vm.host.screen.shown(this(a))).len();
        let edit = vm.edit(this(a));
        edit.anchor = Some(0);
        edit.cursor = count;
        ().into()
    }),
];
