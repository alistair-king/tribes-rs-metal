//! Menus that open below a control: choices and the launch menu.
use super::layout::int;
use super::{
    super::{
        methods::{this, Row},
        Sim,
    },
    look::Color,
    paint::{Area, Painter, GREY, WHITE},
    shell, Rect,
};
use crate::engine::vm::Vm;
use std::{collections::HashMap, rc::Rc};

/// Room between the control and its list, and around the list.
const GAP: i32 = 2;
const EDGE: i32 = 4;

#[derive(Clone)]
struct Entry {
    text: Rc<str>,
    id: i32,
    scheme: i32,
    separator: bool,
}
#[derive(Default)]
pub(super) struct Menu {
    entries: Vec<Entry>,
    selected: Option<usize>,
    /// Text colours: normal, highlighted and selected.
    schemes: HashMap<i32, [Color; 3]>,
    /// A choice does not change the text on the control.
    keeps_text: bool,
}
/// The list that is open.
pub(super) struct Open {
    pub id: u32,
    rect: Rect,
    row: i32,
    /// The first row that shows.
    first: usize,
    over: Option<usize>,
}
impl Open {
    fn rows(&self) -> usize {
        ((self.rect.size[1] - 2 * EDGE) / self.row.max(1)).max(1) as usize
    }
    fn at(&self, at: [i32; 2]) -> Option<usize> {
        let inside = self.rect.inset(EDGE);
        let row = (at[1] - inside.at[1]) / self.row.max(1);
        inside.holds(at).then(|| self.first + row as usize)
    }
}

impl Vm<Sim> {
    pub(super) fn is_popup(&self, id: u32) -> bool {
        self.host.is_a(id, "GuiPopUpMenuCtrl") || self.host.is_a(id, "ShellLaunchMenu")
    }
    fn menu(&mut self, id: u32) -> &mut Menu {
        self.host.screen.menus.entry(id).or_default()
    }
    pub(super) fn open_menu(&mut self, id: u32) {
        let Some(font) = self.look(id).font.clone() else {
            return;
        };
        let entries = self.menu(id).entries.clone();
        if entries.is_empty() || !self.host.screen.is_active(id) {
            return;
        }
        let place = self.placed(id);
        let canvas = self.host.screen.size;
        let row = font.height + 2;
        let widths = entries.iter().map(|entry| font.width(&entry.text));
        let wide = widths.max().unwrap_or(0) + 2 * EDGE + 8;
        let wide = wide.max(place.size[0]);
        let whole = entries.len() as i32 * row + 2 * EDGE;
        let [most] = self.host.ints::<1>(id, "maxPopupHeight");
        let tall = if most > 0 {
            whole.min(most.max(row + 2 * EDGE))
        } else {
            whole
        };
        // Above the control if there is no room below.
        let below = place.end()[1] + GAP;
        let above = place.at[1] - GAP - tall;
        let top = if below + tall <= canvas[1] || above < 0 {
            below
        } else {
            above
        };
        let tall = tall.min(canvas[1] - top);
        let left = place.at[0].min(canvas[0] - wide).max(0);
        let selected = self.menu(id).selected;
        let mut open = Open {
            id,
            rect: Rect::new(left, top, wide, tall),
            row,
            first: 0,
            over: selected,
        };
        let last = entries.len().saturating_sub(open.rows());
        open.first = selected.unwrap_or(0).min(last);
        self.host.screen.open = Some(open);
    }
    /// Close the list. Without a choice the script learns that too.
    fn close_menu(&mut self, choice: Option<usize>) {
        let Some(open) = self.host.screen.open.take() else {
            return;
        };
        let id = open.id;
        let menu = self.menu(id);
        let entry = choice.and_then(|i| menu.entries.get(i).cloned());
        let entry = entry.filter(|entry| !entry.separator);
        menu.selected = choice.filter(|_| entry.is_some()).or(menu.selected);
        let keeps = menu.keeps_text || self.host.is_a(id, "ShellLaunchMenu");
        match entry {
            Some(entry) => {
                if !keeps {
                    self.host.screen.control(id).text = entry.text.clone();
                }
                let variable = self.host.text(id, "variable");
                if !variable.is_empty() {
                    self.set_global(variable.trim_start_matches('$'), entry.id);
                }
                let args = [entry.id.to_string().into(), entry.text];
                self.notify(id, "onSelect", &args);
            }
            None => {
                self.notify(id, "onCancel", &[]);
            }
        }
        if self.host.get(id).is_some() {
            self.command(id, "command");
        }
    }
    /// While a list is open it gets every click. False if none is.
    pub(super) fn press_menu(&mut self, at: [i32; 2], down: bool) -> bool {
        let Some(open) = &self.host.screen.open else {
            return false;
        };
        let (choice, inside) = (open.at(at), open.rect.holds(at));
        let count = self
            .host
            .screen
            .menus
            .get(&open.id)
            .map_or(0, |m| m.entries.len());
        let choice = choice.filter(|i| *i < count);
        if down && !inside || !down && choice.is_some() {
            self.close_menu(choice);
        }
        true
    }
    pub(super) fn point_menu(&mut self, at: [i32; 2]) {
        if let Some(open) = &mut self.host.screen.open {
            open.over = open.at(at).or(open.over);
        }
    }
    pub(super) fn wheel_menu(&mut self, notches: i32) -> bool {
        let Some(open) = &mut self.host.screen.open else {
            return false;
        };
        let menu = self.host.screen.menus.get(&open.id);
        let last = menu.map_or(0, |m| m.entries.len().saturating_sub(open.rows()));
        let first = open.first as i32 - notches;
        open.first = first.clamp(0, last as i32) as usize;
        true
    }
    pub(super) fn menu_key(&mut self, action: &str) -> bool {
        let Some(open) = &mut self.host.screen.open else {
            return false;
        };
        let menu = self.host.screen.menus.get(&open.id);
        let count = menu.map_or(0, |menu| menu.entries.len());
        let over = open.over;
        match action {
            "up" => open.over = Some(over.map_or(0, |i| i.saturating_sub(1))),
            "down" => open.over = Some(over.map_or(0, |i| (i + 1).min(count.max(1) - 1))),
            "return" => return self.finish_menu(over),
            "escape" => return self.finish_menu(None),
            // Scripts may have a key for each entry.
            _ => return false,
        }
        if let Some(over) = open.over {
            open.first = open
                .first
                .clamp((over + 1).saturating_sub(open.rows()), over);
        }
        true
    }
    fn finish_menu(&mut self, choice: Option<usize>) -> bool {
        self.close_menu(choice);
        true
    }
    pub(super) fn menu_text(&mut self, id: u32, choice: i32) -> Option<Rc<str>> {
        let mut entries = self.menu(id).entries.iter();
        let found = entries.find(|entry| entry.id == choice);
        found.map(|entry| entry.text.clone())
    }
}

/// The control that opens the list.
pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, look, rect) = (area.id, &area.look, area.rect);
    let active = vm.host.screen.is_active(id);
    let (over, _) = vm.pointed(id);
    let open = vm
        .host
        .screen
        .open
        .as_ref()
        .is_some_and(|open| open.id == id);
    let state = match (open, active && over) {
        (true, _) => 1,
        (false, true) => 2,
        (false, false) => 0,
    };
    let color = match (active, open, over) {
        (false, ..) => look.colors[2],
        (_, false, true) => look.colors[1],
        _ => look.colors[0],
    };
    let shell = vm.host.is_a(id, "ShellPopupMenu");
    let plain = &*vm.host.text(id, "noButtonStyle") == "1";
    let picture = vm.host.text(id, "buttonBitmap");
    let mut ends = [EDGE, EDGE];
    if shell && !plain {
        if let Some(parts) = vm.parts(&picture, 3, 3) {
            let row = |i: usize| &*parts[3 * i + state];
            let tint = if active { WHITE } else { GREY };
            shell::three(p, [row(0), row(1), row(2)], rect, tint);
            ends = [row(0).size[0], row(2).size[0]];
        }
    } else if !shell {
        p.back(area);
    }
    let space = rect.size[0] - ends[0] - ends[1];
    let text = vm.host.screen.shown(id);
    shell::write(p, area, &text, [ends[0], space, rect.size[1]], color);
}
/// The open list, above everything else.
pub(super) fn paint_open(p: &mut Painter, vm: &mut Vm<Sim>) {
    let Some(open) = &vm.host.screen.open else {
        return;
    };
    let (id, rect, row, first, over) = (open.id, open.rect, open.row, open.first, open.over);
    let rows = open.rows();
    let look = vm.look(id);
    let Some(font) = look.font.clone() else {
        return;
    };
    let launch = vm.host.is_a(id, "ShellLaunchMenu");
    let base = if launch {
        "gui/hud_new_window"
    } else {
        "gui/shll_pulldown"
    };
    let commands = vm.host.is_a(id, "GuiCommanderMapPopupMenu");
    if commands {
        let name = vm.host.text(id, "backdropBitmapName");
        if let Some(image) = vm.image(&name) {
            p.stretch(&image, rect, WHITE);
        }
        p.outline(rect, look.edge[0]);
    } else {
        let frame = vm.nine(base);
        shell::nine(p, &frame, rect);
    }
    let lit = vm.color(id, "entryHilightColor");
    let bars = ["rolloverBarBitmap", "selectedBarBitmap"].map(|name| {
        let name = vm.host.text(id, name);
        vm.image(&name)
    });
    let line = vm.host.text(id, "separatorBitmap");
    let line = vm.image(&line);
    let menu = vm.menu(id);
    let (entries, selected) = (menu.entries.clone(), menu.selected);
    let schemes = menu.schemes.clone();
    let inside = rect.inset(EDGE);
    let clip = p.clip;
    p.clip = clip.within(inside);
    for (i, entry) in entries.iter().enumerate().skip(first).take(rows) {
        let y = inside.at[1] + (i - first) as i32 * row;
        let place = Rect::new(inside.at[0], y, inside.size[0], row);
        if entry.separator {
            if let Some(line) = &line {
                let y = y + (row - line.size[1]) / 2;
                p.stretch(
                    line,
                    Rect::new(place.at[0], y, place.size[0], line.size[1]),
                    WHITE,
                );
            }
            continue;
        }
        let state = match () {
            _ if over == Some(i) => 1,
            _ if selected == Some(i) && !launch => 2,
            _ => 0,
        };
        if let Some(bar) = bars.get(state - 1).and_then(Option::as_ref) {
            p.stretch(bar, place, WHITE);
        } else if state > 0 {
            p.fill(place, if commands { lit } else { look.fill[1] });
        }
        let scheme = schemes.get(&entry.scheme);
        let normal = [look.colors[0], look.colors[1], look.colors[3]];
        let color = scheme.unwrap_or(&normal)[state];
        let left = look
            .start(place.size[0] - 8, font.width(&entry.text))
            .max(0);
        let at = [place.at[0] + 4 + left, y + (row - font.height) / 2];
        p.text(&font, at, &entry.text, color, &look.colors);
    }
    p.clip = clip;
}

fn color(text: &str) -> Color {
    let mut parts = text.split_ascii_whitespace();
    std::array::from_fn(|_| parts.next().map_or(255, |n| int(n) as u8))
}
fn add(vm: &mut Vm<Sim>, a: &[Rc<str>], separator: bool) {
    let number = |i: usize| a.get(i).map_or(0, |n| int(n));
    vm.menu(this(a)).entries.push(Entry {
        text: a.get(1).cloned().unwrap_or_default(),
        id: number(2),
        scheme: number(3),
        separator,
    });
}
fn clear(vm: &mut Vm<Sim>, id: u32) {
    let menu = vm.menu(id);
    menu.entries.clear();
    menu.selected = None;
}

pub(super) const CALLS: &[Row] = &[
    ("GuiPopUpMenuCtrl", "add", |vm, a| {
        add(vm, a, false);
        ().into()
    }),
    ("GuiPopUpMenuCtrl", "clear", |vm, a| {
        clear(vm, this(a));
        vm.host.screen.control(this(a)).text = "".into();
        ().into()
    }),
    ("GuiPopUpMenuCtrl", "addScheme", |vm, a| {
        let colors = [2, 3, 4].map(|i| a.get(i).map_or(WHITE, |text| color(text)));
        vm.menu(this(a)).schemes.insert(int(&a[1]), colors);
        ().into()
    }),
    ("GuiPopUpMenuCtrl", "getText", |vm, a| {
        vm.host.screen.shown(this(a)).into()
    }),
    ("GuiPopUpMenuCtrl", "getSelected", |vm, a| {
        let menu = vm.menu(this(a));
        let entry = menu.selected.and_then(|i| menu.entries.get(i));
        entry.map_or(0, |entry| entry.id).into()
    }),
    ("GuiPopUpMenuCtrl", "setSelected", |vm, a| {
        let (id, choice) = (this(a), int(&a[1]));
        let menu = vm.menu(id);
        menu.selected = menu.entries.iter().position(|entry| entry.id == choice);
        let text = vm.menu_text(id, choice);
        vm.host.screen.control(id).text = text.unwrap_or_default();
        ().into()
    }),
    ("GuiPopUpMenuCtrl", "getTextById", |vm, a| {
        vm.menu_text(this(a), int(&a[1])).unwrap_or_default().into()
    }),
    ("GuiPopUpMenuCtrl", "findText", |vm, a| {
        let mut entries = vm.menu(this(a)).entries.iter();
        let found = entries.position(|entry| entry.text == a[1]);
        found.map_or(-1, |i| i as i32).into()
    }),
    ("GuiPopUpMenuCtrl", "size", |vm, a| {
        vm.menu(this(a)).entries.len().into()
    }),
    ("GuiPopUpMenuCtrl", "sort", |vm, a| {
        let menu = vm.menu(this(a));
        let chosen = menu.selected.map(|i| menu.entries[i].id);
        menu.entries
            .sort_by_key(|entry| entry.text.to_ascii_lowercase());
        menu.selected = menu.entries.iter().position(|e| Some(e.id) == chosen);
        ().into()
    }),
    ("GuiPopUpMenuCtrl", "replaceText", |vm, a| {
        vm.menu(this(a)).keeps_text = !super::truth(&a[1]);
        ().into()
    }),
    ("GuiPopUpMenuCtrl", "forceOnAction", |vm, a| {
        vm.open_menu(this(a));
        ().into()
    }),
    ("GuiPopUpMenuCtrl", "forceClose", |vm, a| {
        let open = vm.host.screen.open.as_ref();
        if open.is_some_and(|open| open.id == this(a)) {
            vm.host.screen.open = None;
        }
        ().into()
    }),
    // Unlike the other menus, this one takes the number first.
    ("ShellLaunchMenu", "add", |vm, a| {
        let mut a = a.to_vec();
        a.resize(3, "".into());
        a.swap(1, 2);
        add(vm, &a, false);
        ().into()
    }),
    ("ShellLaunchMenu", "addSeparator", |vm, a| {
        add(vm, &a[..1], true);
        ().into()
    }),
    ("ShellLaunchMenu", "clear", |vm, a| {
        clear(vm, this(a));
        ().into()
    }),
];
