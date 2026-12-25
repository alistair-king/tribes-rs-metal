//! The list beside the command map: targets by category.
use super::{
    super::{
        methods::{this, truth, Row as Call},
        Sim,
    },
    layout::int,
    look::Color,
    paint::{Area, Painter, WHITE},
    Rect,
};
use crate::engine::vm::{Objects, Vm};
use std::rc::Rc;

/// What a category lists.
#[derive(Clone, Copy, PartialEq)]
enum Holds {
    /// Players, after a row that stands for nobody.
    Clients,
    Targets,
    Waypoints,
}
#[derive(Clone)]
struct Category {
    name: Rc<str>,
    text: Rc<str>,
    holds: Holds,
    open: bool,
    /// When that last changed.
    turned: u32,
}
/// A type of target that belongs to a category.
struct Type {
    category: usize,
    kind: Rc<str>,
    control: bool,
    icon: Rc<str>,
    color: Color,
}
#[derive(Default)]
pub(in super::super) struct Tree {
    categories: Vec<Category>,
    types: Vec<Type>,
}
#[derive(Clone)]
struct Row {
    /// None for the row that stands for nobody.
    number: Option<u32>,
    text: Rc<str>,
    icon: Rc<str>,
    color: Color,
    control: bool,
}
/// What is at a place in the tree.
enum Spot {
    Header(usize),
    Row(Row, [i32; 2]),
}

impl Vm<Sim> {
    fn tree(&mut self, id: u32) -> &mut Tree {
        self.host.screen.trees.entry(id).or_default()
    }
    /// The datablocks of targets say where they belong. Scripts do that for
    /// players and waypoints.
    fn learn_types(&mut self, id: u32) {
        for target in self.host.targets.titled(self.own_team()) {
            if self.tree(id).types.iter().any(|t| t.kind == target.kind) {
                continue;
            }
            let data = target.datablock.and_then(|text| self.host.find(&text));
            let Some(data) = data.filter(|data| self.host.is_a(*data, "ShapeBaseData")) else {
                continue;
            };
            let name = self.host.text(data, "cmdCategory");
            let mut categories = self.tree(id).categories.iter();
            let category = categories.position(|c| c.name.eq_ignore_ascii_case(&name));
            let Some(category) = category else { continue };
            let entry = Type {
                category,
                kind: target.kind.clone(),
                control: self.host.is_on(data, "canControl"),
                icon: self.host.text(data, "cmdMiniIconName"),
                color: WHITE,
            };
            let tree = self.tree(id);
            tree.types.push(entry);
            let open = tree.categories[category].open;
            if let Some(map) = self.the_map() {
                self.show_type(map, &target.kind, open);
            }
        }
    }
    fn rows(&mut self, id: u32, category: usize) -> Vec<Row> {
        let holds = self.tree(id).categories[category].holds;
        let mut rows = Vec::new();
        if holds == Holds::Waypoints {
            for (_, goal) in self.host.shown_goals() {
                let kind = self.goal_type(&goal);
                rows.extend(self.row(id, category, goal.number(), &kind, goal.text));
            }
            return rows;
        }
        if holds == Holds::Clients {
            rows.push(Row {
                number: None,
                text: self.host.text(id, "clientNoneText"),
                icon: "".into(),
                color: WHITE,
                control: false,
            });
        }
        let team = self.own_team();
        for target in self.host.targets.titled(team) {
            if target.group != team && !target.everyone {
                continue;
            }
            let text = self.tagged(&target.name);
            let row = self.row(id, category, Some(target.number), &target.kind, text);
            rows.extend(row.map(|mut row| {
                let color = target
                    .object
                    .and_then(|object| self.damage_color(id, object));
                if let Some(color) = color {
                    row.color = color;
                }
                row
            }));
        }
        rows
    }
    fn row(
        &mut self,
        id: u32,
        category: usize,
        number: Option<u32>,
        kind: &str,
        text: Rc<str>,
    ) -> Option<Row> {
        let types = self.tree(id).types.iter();
        let mut types = types.filter(|t| t.category == category && &*t.kind == kind);
        types.next().map(|entry| Row {
            number,
            text,
            icon: entry.icon.clone(),
            color: entry.color,
            control: entry.control,
        })
    }
    /// `damageColors` has a colour and the most percent that it is for, again
    /// and again.
    fn damage_color(&self, id: u32, object: u32) -> Option<Color> {
        let most = self.host.data_number(object, "maxDamage");
        let shape = self.host.shapes.get(&object).filter(|_| most > 0.)?;
        let damage = (shape.damage / most * 100.).clamp(0., 100.) as i32;
        let list = self.host.text(id, "damageColors");
        let numbers: Vec<_> = list.split_ascii_whitespace().map(int).collect();
        let steps = numbers.as_chunks::<4>().0;
        let step = steps.iter().find(|step| damage <= step[3])?;
        Some([step[0] as u8, step[1] as u8, step[2] as u8, 255])
    }
    /// How high the rows of a category are now.
    fn opened(&mut self, id: u32, category: usize, rows: usize) -> i32 {
        let [height, time] =
            ["entryHeight", "categoryOpenTime"].map(|name| self.host.ints::<1>(id, name)[0]);
        let clock = self.host.screen.clock;
        let category = &self.tree(id).categories[category];
        let passed = clock.saturating_sub(category.turned) as i32;
        let part = (passed as f32 / time.max(1) as f32).min(1.);
        let part = if category.open { part } else { 1. - part };
        ((height * rows as i32) as f32 * part) as i32
    }
    fn open_category(&mut self, id: u32, category: usize, open: bool) {
        let clock = self.host.screen.clock;
        let tree = self.tree(id);
        let entry = &mut tree.categories[category];
        let changed = entry.open != open;
        if changed {
            (entry.open, entry.turned) = (open, clock);
        }
        let name = entry.name.clone();
        let types = tree.types.iter().filter(|t| t.category == category);
        let types: Vec<_> = types.map(|t| t.kind.clone()).collect();
        if let Some(map) = self.the_map() {
            for kind in types {
                self.show_type(map, &kind, open);
            }
        }
        if changed {
            let open = if open { "1" } else { "0" };
            self.notify(id, "onCategoryOpen", &[name, open.into()]);
        }
    }
    fn category(&mut self, id: u32, name: &str) -> Option<usize> {
        let mut categories = self.tree(id).categories.iter();
        categories.position(|category| category.name.eq_ignore_ascii_case(name))
    }
    fn tree_spot(&mut self, id: u32, at: [i32; 2]) -> Option<Spot> {
        let [header, height] =
            ["headerHeight", "entryHeight"].map(|name| self.host.ints::<1>(id, name)[0].max(1));
        let mut top = 0;
        for category in 0..self.tree(id).categories.len() {
            if (top..top + header).contains(&at[1]) {
                return Some(Spot::Header(category));
            }
            top += header;
            let rows = self.rows(id, category);
            let open = self.opened(id, category, rows.len());
            if (top..top + open).contains(&at[1]) {
                let i = (at[1] - top) / height;
                let row = rows.get(i as usize)?.clone();
                return Some(Spot::Row(row, [at[0], at[1] - top - i * height]));
            }
            top += open;
        }
        None
    }
    /// The target below the pointer, if that is in the tree.
    pub(super) fn over_tree(&mut self) -> Option<u32> {
        let id = self.host.screen.pointed_control()?;
        if !self.host.is_a(id, "GuiCommanderTree") {
            return None;
        }
        let at = self.inside_of(id);
        match self.tree_spot(id, at)? {
            Spot::Row(row, _) => row.number,
            Spot::Header(_) => None,
        }
    }
    pub(super) fn press_tree(&mut self, id: u32, button: u32, twice: bool, many: bool) {
        let at = self.inside_of(id);
        let (row, inside) = match self.tree_spot(id, at) {
            Some(Spot::Header(category)) => {
                if button == 0 {
                    let open = self.tree(id).categories[category].open;
                    self.open_category(id, category, !open);
                }
                return;
            }
            Some(Spot::Row(row, inside)) => (row, inside),
            None => return,
        };
        let Some(map) = self.the_map() else { return };
        let Some(number) = row.number else {
            return self.select_none(map);
        };
        if button != 0 {
            return self.command_row(map, number);
        }
        let [x, y, w, h] = self.host.ints(id, "objectControlRect");
        if row.control && Rect::new(x, y, w, h).holds(inside) {
            self.notify(id, "controlObject", &[number.to_string().into()]);
        } else if twice {
            self.follow_selected(map);
        } else {
            let known = self.map(map).selected.contains(&number);
            if !many {
                self.select_none(map);
            }
            self.select_icon(map, number, !(known && many));
        }
    }
    fn command_row(&mut self, map: u32, number: u32) {
        let at = self.host.screen.mouse.at;
        let goals = self.host.shown_goals().into_iter();
        let mut goals = goals.filter(|(_, goal)| goal.number() == Some(number));
        if let Some((id, goal)) = goals.next() {
            let kind = self.goal_type(&goal);
            return self.offer(map, id, &kind, ["-1".into(), "-1".into()], at);
        }
        if let Some(object) = self.host.targets.object(number as i32) {
            let place = self.host.position(object);
            self.command_target(map, Some(number), place, at);
        }
    }
    /// Targets in a category, for scripts.
    fn numbers(&mut self, id: u32, name: &str, selected: bool) -> Vec<u32> {
        let Some(category) = self.category(id, name) else {
            return Vec::new();
        };
        let rows = self.rows(id, category);
        let mut numbers: Vec<_> = rows.iter().filter_map(|row| row.number).collect();
        if selected {
            let map = self.the_map();
            let chosen = map.map(|map| self.map(map).selected.clone());
            let chosen = chosen.unwrap_or_default();
            numbers.retain(|number| chosen.contains(number));
        }
        numbers
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, rect) = (area.id, area.rect);
    vm.learn_types(id);
    let backdrop = vm.host.text(id, "backdropBitmapName");
    if let Some(image) = vm.image(&backdrop) {
        p.stretch(&image, rect, WHITE);
    }
    let bar = vm.host.text(id, "headerBitmapName");
    let bar = vm.image(&bar);
    let check = vm.host.text(id, "objectControlBitmapName");
    let check = vm.parts(&check, 2, 1);
    let [title, words, none] = ["header", "entry", "clientNone"].map(|kind| {
        let [size] = vm.host.ints(id, &format!("{kind}FontSize"));
        let name = vm.host.text(id, &format!("{kind}FontType"));
        vm.font(&name, size)
    });
    let [header, height] =
        ["headerHeight", "entryHeight"].map(|name| vm.host.ints::<1>(id, name)[0]);
    let [title_at, icon_at, text_at] = ["headerTextOffset", "entryIconOffset", "entryTextOffset"]
        .map(|name| vm.host.ints::<2>(id, name));
    let [cx, cy, _, _] = vm.host.ints(id, "objectControlRect");
    let [chosen, pointed] =
        ["entrySelectColor", "entryHilightColor"].map(|name| vm.color(id, name));
    let map = vm.the_map();
    let (selected, over) = match map {
        Some(map) => (vm.map(map).selected.clone(), vm.map(map).over),
        None => Default::default(),
    };
    let color = area.look.colors[0];
    let ([left, start], clip) = (rect.at, p.clip);
    let mut top = start;
    for category in 0..vm.tree(id).categories.len() {
        let place = Rect::new(left, top, rect.size[0], header);
        if let Some(bar) = &bar {
            p.stretch(bar, place, WHITE);
        }
        let name = vm.tree(id).categories[category].text.clone();
        if let Some(font) = &title {
            let at = [left + title_at[0], top + title_at[1]];
            p.text(font, at, &name, color, &area.look.colors);
        }
        top += header;
        let rows = vm.rows(id, category);
        let open = vm.opened(id, category, rows.len());
        p.clip = clip.within(Rect::new(left, top, rect.size[0], open));
        for (i, row) in rows.iter().enumerate() {
            let y = top + i as i32 * height;
            let place = Rect::new(left, y, rect.size[0], height);
            if row.number.is_some_and(|number| selected.contains(&number)) {
                p.fill(place, chosen);
            }
            if row.number.is_some() && row.number == over {
                p.fill(place, pointed);
            }
            if let Some(image) = vm.image(&row.icon) {
                p.image(&image, [left + icon_at[0], y + icon_at[1]], row.color);
            }
            let font = if row.number.is_some() { &words } else { &none };
            if let Some(font) = font {
                let at = [left + text_at[0], y + text_at[1]];
                p.text(font, at, &row.text, color, &area.look.colors);
            }
            if let Some(check) = check.as_ref().filter(|_| row.control) {
                p.image(&check[0], [left + cx, y + cy], WHITE);
            }
        }
        p.clip = clip;
        top += open;
    }
    // The scroll bar beside it has to know how much there is.
    let place = vm.host.rect(id);
    let size = [place.size[0], (top - start).max(1)];
    if place.size != size {
        vm.resize(id, place.at, size);
    }
}

pub(super) const CALLS: &[Call] = &[
    ("GuiCommanderTree", "addCategory", |vm, a| {
        let holds = match &*a[3].to_ascii_lowercase() {
            "clients" => Holds::Clients,
            "targets" => Holds::Targets,
            "waypoints" => Holds::Waypoints,
            _ => return false.into(),
        };
        if vm.category(this(a), &a[1]).is_some() {
            return false.into();
        }
        vm.tree(this(a)).categories.push(Category {
            name: a[1].clone(),
            text: a[2].clone(),
            holds,
            open: false,
            turned: 0,
        });
        true.into()
    }),
    ("GuiCommanderTree", "registerEntryType", |vm, a| {
        let Some(category) = vm.category(this(a), &a[1]) else {
            return false.into();
        };
        let mut parts = a[5].split_ascii_whitespace().map(int);
        let entry = Type {
            category,
            kind: a[2].clone(),
            control: truth(&a[3]),
            icon: a[4].clone(),
            color: std::array::from_fn(|_| parts.next().unwrap_or(255) as u8),
        };
        let tree = vm.tree(this(a));
        let known = tree.types.iter().any(|t| t.kind == entry.kind);
        if !known {
            tree.types.push(entry);
        }
        (!known).into()
    }),
    ("GuiCommanderTree", "openCategory", |vm, a| {
        let category = vm.category(this(a), &a[1]);
        if let Some(category) = category {
            vm.open_category(this(a), category, truth(&a[2]));
        }
        category.is_some().into()
    }),
    ("GuiCommanderTree", "reset", |vm, a| {
        *vm.tree(this(a)) = Tree::default();
        ().into()
    }),
    ("GuiCommanderTree", "getNumTargets", |vm, a| {
        vm.numbers(this(a), &a[1], false).len().into()
    }),
    ("GuiCommanderTree", "getTarget", |vm, a| {
        let numbers = vm.numbers(this(a), &a[1], false);
        let number = numbers.get(int(&a[2]) as usize);
        number.map_or((-1).into(), |number| (*number).into())
    }),
    ("GuiCommanderTree", "getNumSelectedTargets", |vm, a| {
        vm.numbers(this(a), &a[1], true).len().into()
    }),
    ("GuiCommanderTree", "getSelectedTarget", |vm, a| {
        let numbers = vm.numbers(this(a), &a[1], true);
        let number = numbers.get(int(&a[2]) as usize);
        number.map_or((-1).into(), |number| (*number).into())
    }),
];
