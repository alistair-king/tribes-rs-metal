//! A row of tabs that scripts fill, and the frame below such a row.
use super::{
    super::{
        methods::{this, Row},
        Sim,
    },
    layout::int,
    look::Color,
    paint::{Area, Painter, GREY, WHITE},
    shell, Rect,
};
use crate::engine::vm::Vm;
use std::rc::Rc;

struct Tab {
    id: i32,
    text: Rc<str>,
    set: i32,
    active: bool,
}
/// Pictures and text colours for some of the tabs.
struct Set {
    id: i32,
    bitmap: Rc<str>,
    /// Normal, highlighted and selected.
    colors: [Color; 3],
}
#[derive(Default)]
pub(super) struct Tabs {
    tabs: Vec<Tab>,
    sets: Vec<Set>,
    selected: Option<usize>,
    /// For a frame: which of its two colours it has.
    pub other: bool,
}

impl Vm<Sim> {
    fn tab_row(&mut self, id: u32) -> &mut Tabs {
        self.host.screen.tabs.entry(id).or_default()
    }
    /// Boxes of the tabs from the top left corner of the control.
    fn tab_boxes(&mut self, id: u32) -> Vec<Rect> {
        let count = self.tab_row(id).tabs.len() as i32;
        let [glow] = self.host.ints::<1>(id, "glowOffset");
        let [space] = self.host.ints::<1>(id, "tabSpacing");
        let [most] = self.host.ints::<1>(id, "maxTabWidth");
        let [whole, tall] = self.host.rect(id).size;
        if count == 0 {
            return Vec::new();
        }
        let room = whole - 2 * glow - (count - 1) * space;
        let mut wide = room / count;
        if &*self.host.text(id, "stretchToFit") != "1" {
            wide = wide.min(most);
        }
        let bitmap = self.look(id).base.clone();
        let parts = self.parts(&bitmap, 3, 3);
        let tall = parts.map_or(tall, |parts| parts[0].size[1]) - 2 * glow;
        let boxes = (0..count).map(|i| Rect::new(glow + i * (wide + space), glow, wide, tall));
        boxes.collect()
    }
    pub(super) fn tab_at(&mut self, id: u32, at: [i32; 2]) -> Option<usize> {
        let boxes = self.tab_boxes(id);
        let found = boxes.iter().position(|rect| rect.holds(at));
        found.filter(|i| self.tab_row(id).tabs[*i].active)
    }
    pub(super) fn select_tab(&mut self, id: u32, i: Option<usize>) {
        let row = self.tab_row(id);
        let Some((i, tab)) = i.and_then(|i| Some((i, row.tabs.get(i)?))) else {
            return;
        };
        let args = [tab.id.to_string().into(), tab.text.clone()];
        if tab.active && row.selected != Some(i) {
            row.selected = Some(i);
            self.notify(id, "onSelect", &args);
            if self.host.get(id).is_some() {
                self.command(id, "command");
            }
        }
    }
    fn tab_by_id(&mut self, a: &[Rc<str>]) -> Option<usize> {
        let mut tabs = self.tab_row(this(a)).tabs.iter();
        tabs.position(|tab| tab.id == int(&a[1]))
    }
    fn remove_tab(&mut self, id: u32, i: Option<usize>) {
        let row = self.tab_row(id);
        let Some(i) = i.filter(|i| *i < row.tabs.len()) else {
            return;
        };
        row.tabs.remove(i);
        let before = row.selected;
        row.selected = before
            .filter(|s| *s != i)
            .map(|s| if s > i { s - 1 } else { s });
        if before == Some(i) {
            let next = i.min(row.tabs.len().max(1) - 1);
            self.select_tab(id, Some(next));
        }
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, look) = (area.id, area.look.clone());
    let [glow] = vm.host.ints::<1>(id, "glowOffset");
    let boxes = vm.tab_boxes(id);
    let pointer = vm.pointer_in(area);
    let row = vm.tab_row(id);
    let selected = row.selected;
    let tabs: Vec<_> = row
        .tabs
        .iter()
        .map(|tab| {
            let set = row.sets.iter().find(|set| set.id == tab.set);
            let set = set.map(|set| (set.bitmap.clone(), set.colors));
            (tab.text.clone(), tab.active, set)
        })
        .collect();
    // The selected tab covers its neighbours.
    let mut order: Vec<_> = (0..tabs.len()).collect();
    order.sort_by_key(|i| Some(*i) == selected);
    for i in order {
        let (text, active, set) = &tabs[i];
        let over = *active && pointer.is_some_and(|at| boxes[i].holds(at));
        let state = match (selected == Some(i), over) {
            (true, _) => 1,
            (false, true) => 2,
            (false, false) => 0,
        };
        let normal = [look.colors[0], look.colors[1], look.colors[3]];
        let (bitmap, colors) = set.clone().unwrap_or((look.base.clone(), normal));
        let place = boxes[i].moved(area.rect.at);
        if let Some(parts) = vm.parts(&bitmap, 3, 3) {
            let row = |i: usize| &*parts[3 * i + state];
            let tint = if *active { WHITE } else { GREY };
            shell::three(p, [row(0), row(1), row(2)], place.inset(-glow), tint);
        }
        let color = match (active, state) {
            (false, _) => look.colors[2],
            (true, 1) => colors[2],
            (true, 2) => colors[1],
            (true, _) => colors[0],
        };
        let push = i32::from(state == 1);
        let tab = Area {
            id,
            rect: place.moved([push, push]),
            look: look.clone(),
        };
        let edge = look.offset[0];
        let space = place.size[0] - 2 * edge;
        shell::write(p, &tab, text, [edge, space, place.size[1]], color);
    }
}

/// The edge of a page of tabs: a bright line that fades away from the row.
pub(super) fn paint_frame(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let upright = &*vm.host.text(area.id, "isVertical") == "1";
    let base = area.look.base.clone();
    // The colour of the selected tab, which may be of the other kind.
    let other = if vm.tab_row(area.id).other { "a" } else { "" };
    let grad = vm.image(&format!("{base}grad{other}"));
    let edge = vm.image(&format!("{base}gradedge{other}"));
    let (Some(grad), Some(edge)) = (grad, edge) else {
        return;
    };
    let [x, y] = area.rect.at;
    let [width, height] = area.rect.size;
    if upright {
        // Along the left side, with both ends fading to the right.
        let thick = grad.size[1];
        let long = grad.size[0].min(width);
        p.stretch(&grad, Rect::new(x, y, long, thick), WHITE);
        let bottom = Rect::new(x, y + height - thick, long, thick);
        p.flip(&grad, bottom, WHITE, [false, true]);
        let side = Rect::new(x, y + thick, edge.size[0], height - 2 * thick);
        p.stretch(&edge, side, WHITE);
    } else {
        let thick = grad.size[0];
        let long = grad.size[1].min(height);
        p.stretch(&grad, Rect::new(x, y, thick, long), WHITE);
        let right = Rect::new(x + width - thick, y, thick, long);
        p.flip(&grad, right, WHITE, [true, false]);
        let top = Rect::new(x + thick, y, width - 2 * thick, edge.size[1]);
        p.stretch(&edge, top, WHITE);
    }
}

fn color(text: &str) -> Color {
    let mut parts = text.split_ascii_whitespace();
    std::array::from_fn(|_| parts.next().map_or(255, |n| int(n) as u8))
}
fn index(text: &str) -> Option<usize> {
    usize::try_from(int(text)).ok()
}

pub(super) const CALLS: &[Row] = &[
    // Panes keep the sizes from their file.
    ("GuiFrameSetCtrl", "frameMinExtent", |_, _| ().into()),
    ("ShellTabFrame", "setAltColor", |vm, a| {
        vm.tab_row(this(a)).other = super::truth(&a[1]);
        ().into()
    }),
    ("ShellTabGroupCtrl", "clear", |vm, a| {
        let row = vm.tab_row(this(a));
        row.tabs.clear();
        row.selected = None;
        ().into()
    }),
    ("ShellTabGroupCtrl", "addTab", |vm, a| {
        let tab = Tab {
            id: int(&a[1]),
            text: a[2].clone(),
            set: a.get(3).map_or(0, |set| int(set)),
            active: true,
        };
        let row = vm.tab_row(this(a));
        let at = a.get(4).and_then(|at| index(at)).unwrap_or(usize::MAX);
        let at = at.min(row.tabs.len());
        row.tabs.insert(at, tab);
        row.selected = row.selected.map(|s| if s >= at { s + 1 } else { s });
        ().into()
    }),
    ("ShellTabGroupCtrl", "removeTab", |vm, a| {
        let i = vm.tab_by_id(a);
        vm.remove_tab(this(a), i);
        ().into()
    }),
    ("ShellTabGroupCtrl", "removeTabByIndex", |vm, a| {
        vm.remove_tab(this(a), index(&a[1]));
        ().into()
    }),
    ("ShellTabGroupCtrl", "setTabText", |vm, a| {
        if let Some(i) = vm.tab_by_id(a) {
            vm.tab_row(this(a)).tabs[i].text = a[2].clone();
        }
        ().into()
    }),
    ("ShellTabGroupCtrl", "setTabActive", |vm, a| {
        if let Some(i) = vm.tab_by_id(a) {
            vm.tab_row(this(a)).tabs[i].active = super::truth(&a[2]);
        }
        ().into()
    }),
    ("ShellTabGroupCtrl", "isTabActive", |vm, a| {
        let i = vm.tab_by_id(a);
        i.is_some_and(|i| vm.tab_row(this(a)).tabs[i].active).into()
    }),
    ("ShellTabGroupCtrl", "getSelectedTab", |vm, a| {
        let selected = vm.tab_row(this(a)).selected;
        selected.map_or(-1, |i| i as i32).into()
    }),
    ("ShellTabGroupCtrl", "getSelectedId", |vm, a| {
        let row = vm.tab_row(this(a));
        row.selected.map_or(-1, |i| row.tabs[i].id).into()
    }),
    ("ShellTabGroupCtrl", "getSelectedText", |vm, a| {
        let row = vm.tab_row(this(a));
        let text = row.selected.map(|i| row.tabs[i].text.clone());
        text.unwrap_or_default().into()
    }),
    ("ShellTabGroupCtrl", "setSelected", |vm, a| {
        let i = vm.tab_by_id(a);
        vm.select_tab(this(a), i);
        ().into()
    }),
    ("ShellTabGroupCtrl", "setSelectedByIndex", |vm, a| {
        vm.select_tab(this(a), index(&a[1]));
        ().into()
    }),
    ("ShellTabGroupCtrl", "getTabId", |vm, a| {
        let row = vm.tab_row(this(a));
        let tab = index(&a[1]).and_then(|i| row.tabs.get(i));
        tab.map_or(-1, |tab| tab.id).into()
    }),
    ("ShellTabGroupCtrl", "getTabIndex", |vm, a| {
        vm.tab_by_id(a).map_or(-1, |i| i as i32).into()
    }),
    ("ShellTabGroupCtrl", "getTabText", |vm, a| {
        let i = vm.tab_by_id(a);
        let text = i.map(|i| vm.tab_row(this(a)).tabs[i].text.clone());
        text.unwrap_or_default().into()
    }),
    ("ShellTabGroupCtrl", "tabCount", |vm, a| {
        vm.tab_row(this(a)).tabs.len().into()
    }),
    ("ShellTabGroupCtrl", "sort", |vm, a| {
        let row = vm.tab_row(this(a));
        let chosen = row.selected.map(|i| row.tabs[i].id);
        row.tabs.sort_by_key(|tab| tab.text.to_ascii_lowercase());
        row.selected = row.tabs.iter().position(|tab| Some(tab.id) == chosen);
        ().into()
    }),
    ("ShellTabGroupCtrl", "addSet", |vm, a| {
        let set = Set {
            id: int(&a[1]),
            bitmap: a[2].clone(),
            colors: [3, 4, 5].map(|i| a.get(i).map_or(WHITE, |text| color(text))),
        };
        let row = vm.tab_row(this(a));
        row.sets.retain(|other| other.id != set.id);
        row.sets.push(set);
        true.into()
    }),
    ("ShellTabGroupCtrl", "removeSet", |vm, a| {
        let set = int(&a[1]);
        vm.tab_row(this(a)).sets.retain(|other| other.id != set);
        ().into()
    }),
    ("ShellTabGroupCtrl", "clearTabSets", |vm, a| {
        vm.tab_row(this(a)).sets.clear();
        ().into()
    }),
    ("ShellTabGroupCtrl", "getTabSet", |vm, a| {
        let i = vm.tab_by_id(a);
        i.map_or(0, |i| vm.tab_row(this(a)).tabs[i].set).into()
    }),
    ("ShellTabGroupCtrl", "getTabSetByIndex", |vm, a| {
        let row = vm.tab_row(this(a));
        let tab = index(&a[1]).and_then(|i| row.tabs.get(i));
        tab.map_or(0, |tab| tab.set).into()
    }),
];
