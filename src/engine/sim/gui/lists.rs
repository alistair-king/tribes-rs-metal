//! Lists of rows, plain or with columns that have a header to sort by.
use super::{
    super::{
        methods::{this, Row as Call},
        Sim,
    },
    art::Font,
    browser,
    layout::int,
    look::Color,
    paint::{Area, Painter, WHITE},
    shell, Rect,
};
use crate::engine::vm::{number::to_float, Value, Vm};
use std::{cmp::Ordering, collections::HashMap, rc::Rc};

/// Text starts this far right of the start of its column.
const INDENT: i32 = 4;

pub(super) struct Row {
    pub id: i32,
    /// Fields with tabs between them.
    pub text: Rc<str>,
    pub active: bool,
    pub style: i32,
    /// Rows with a lower one come first, whatever the order is.
    pub rank: u8,
}
struct Column {
    key: i32,
    name: Rc<str>,
    width: i32,
    /// `numeric`, `center`, `right`, `icon` and so on.
    flags: Rc<str>,
}
#[derive(Clone)]
struct Style {
    font: Option<Rc<Font>>,
    /// Normal, highlighted and selected.
    colors: [Color; 3],
}
/// Which column decides the order.
#[derive(Clone, Copy)]
struct Order {
    key: i32,
    rising: bool,
}
impl Default for Order {
    fn default() -> Self {
        Self {
            key: 0,
            rising: true,
        }
    }
}
#[derive(Default)]
pub(super) struct List {
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
    columns: Vec<Column>,
    styles: HashMap<i32, Style>,
    first: Order,
    second: Order,
    /// Each column shows the field that its key says. Otherwise they show the
    /// fields in turn.
    keyed: bool,
}

/// What a press on a list hit.
pub(super) enum Spot {
    Header(i32),
    Cell { row: usize, column: usize },
}

pub(super) fn field(text: &str, i: usize) -> &str {
    text.split('\t').nth(i).unwrap_or_default()
}
fn compare(a: &str, b: &str, numbers: bool) -> Ordering {
    if numbers {
        return to_float(a).total_cmp(&to_float(b));
    }
    a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
}
impl List {
    fn by_id(&self, id: &str) -> Option<usize> {
        self.rows.iter().position(|row| row.id == int(id))
    }
    fn at(&mut self, i: &str) -> Option<&mut Row> {
        self.rows.get_mut(usize::try_from(int(i)).ok()?)
    }
    /// Sort without losing the selection.
    fn sort_by(&mut self, order: impl Fn(&Row, &Row) -> Ordering) {
        let chosen = self.selected.map(|i| self.rows[i].id);
        self.rows.sort_by(order);
        self.selected = self.rows.iter().position(|row| Some(row.id) == chosen);
    }
    pub fn sort(&mut self) {
        let numeric = |key| {
            let column = self.columns.iter().find(|column| column.key == key);
            column.is_some_and(|column| column.flags.contains("numeric"))
        };
        let orders = [self.first, self.second].map(|order| (order, numeric(order.key)));
        self.sort_by(|a, b| {
            let mut result = a.rank.cmp(&b.rank);
            for (order, numbers) in orders {
                let i = order.key.max(0) as usize;
                let one = compare(field(&a.text, i), field(&b.text, i), numbers);
                result = result.then(if order.rising { one } else { one.reverse() });
            }
            result
        });
    }
    fn remove(&mut self, i: Option<usize>) {
        if let Some(i) = i.filter(|i| *i < self.rows.len()) {
            self.rows.remove(i);
            let kept = self.selected.filter(|s| *s != i);
            self.selected = kept.map(|s| if s > i { s - 1 } else { s });
        }
    }
}

impl Vm<Sim> {
    pub(super) fn is_list(&self, id: u32) -> bool {
        self.host.is_a(id, "GuiTextListCtrl") || self.is_fancy(id)
    }
    fn is_fancy(&self, id: u32) -> bool {
        self.host.is_a(id, "ShellFancyArray")
    }
    pub(super) fn list(&mut self, id: u32) -> &mut List {
        self.host.screen.lists.entry(id).or_default()
    }
    /// Height of one row.
    fn cell(&mut self, id: u32) -> i32 {
        if self.is_fancy(id) {
            return self.host.ints::<1>(id, "rowHeight")[0].max(1);
        }
        self.look(id).height() + 2
    }
    /// Height of the names of the columns.
    fn header(&mut self, id: u32) -> i32 {
        if !self.is_fancy(id) {
            return 0;
        }
        let bitmap = self.host.text(id, "headerBitmap");
        let parts = self.parts(&bitmap, 3, 3);
        let [glow] = self.host.ints::<1>(id, "glowOffset");
        parts.map_or(0, |parts| parts[0].size[1] - 2 * glow)
    }
    /// The scroll control beside a list with a header.
    fn scroller(&self, id: u32) -> Option<u32> {
        let holder = self.holder(id).filter(|_| self.is_fancy(id))?;
        let mut members = self.members(holder).into_iter();
        members.find(|id| self.host.is_a(*id, "VirtualScrollCtrl"))
    }
    /// Its content is an empty control as large as all rows.
    fn stand_in(&self, scroller: u32) -> Option<u32> {
        let content = self.members(scroller).into_iter().next()?;
        self.members(content).into_iter().next()
    }
    /// The list, and the scroll control behind it, fill what holds them.
    pub(super) fn arrange_list(&mut self, id: u32) {
        const HEADER: i32 = 16;
        const BARS: [i32; 2] = [20, 21];
        if !self.host.is_a(id, "ShellFancyArrayScrollCtrl") {
            return;
        }
        let [w, h] = self.host.rect(id).size;
        for child in self.members(id) {
            if self.host.is_a(child, "VirtualScrollCtrl") {
                self.resize(child, [0, HEADER], [w, h - HEADER]);
            } else if self.is_fancy(child) {
                self.resize(child, [0, 0], [w - BARS[0], h - BARS[1]]);
            }
        }
    }
    /// How far the rows have moved.
    fn moved_rows(&self, id: u32) -> [i32; 2] {
        let stand_in = self.scroller(id).and_then(|s| self.stand_in(s));
        stand_in.map_or([0, 0], |id| self.host.rect(id).at)
    }
    /// The control or its scroll bars follow the number of rows.
    pub(super) fn fit_list(&mut self, id: u32) {
        let (cell, count) = (self.cell(id), self.list(id).rows.len() as i32);
        if self.is_fancy(id) {
            let wide = self.list(id).columns.iter().map(|c| c.width).sum();
            let scroller = self.scroller(id);
            if let Some(body) = scroller.and_then(|s| self.stand_in(s)) {
                let at = self.host.rect(body).at;
                self.resize(body, at, [wide, count * cell]);
            }
            return;
        }
        let rect = self.host.rect(id);
        let mut wide = rect.size[0];
        if &*self.host.text(id, "fitParentWidth") == "1" {
            let view = self.view_of(id).map(|view| view.size[0]);
            wide = view.unwrap_or(wide);
        } else if let Some(font) = self.look(id).font.clone() {
            let rows = self.list(id).rows.iter();
            wide = rows
                .map(|row| font.width(&row.text) + 2 * INDENT)
                .max()
                .unwrap_or(0);
        }
        self.resize(id, rect.at, [wide, count * cell]);
    }
    fn reveal_row(&mut self, id: u32, row: usize) {
        let cell = self.cell(id);
        let rect = Rect::new(0, row as i32 * cell, 1, cell);
        match self.scroller(id).and_then(|s| self.stand_in(s)) {
            Some(body) => self.reveal(body, rect),
            None => self.reveal(id, rect),
        }
    }
    /// Choose a row. Scripts hear about it.
    pub(super) fn select_row(&mut self, id: u32, row: Option<usize>) {
        let list = self.list(id);
        let row = row.filter(|i| list.rows.get(*i).is_some_and(|row| row.active));
        let Some(i) = row else { return };
        list.selected = Some(i);
        let args = [
            list.rows[i].id.to_string().into(),
            list.rows[i].text.clone(),
        ];
        self.reveal_row(id, i);
        match self.shown_server(id) {
            Some(address) => self.notify(id, "onSelect", &[address]),
            None => self.notify(id, "onSelect", &args),
        };
        if self.host.get(id).is_some() {
            self.command(id, "command");
        }
    }
    pub(super) fn list_spot(&mut self, id: u32, at: [i32; 2]) -> Option<Spot> {
        let (header, cell) = (self.header(id), self.cell(id));
        let [dx, dy] = self.moved_rows(id);
        let mut left = dx;
        let mut column = 0;
        let list = self.list(id);
        for (i, one) in list.columns.iter().enumerate() {
            if (left..left + one.width).contains(&at[0]) {
                if at[1] < header {
                    return Some(Spot::Header(one.key));
                }
                column = i;
            }
            left += one.width;
        }
        let down = at[1] - header - dy;
        let row = usize::try_from(down.div_euclid(cell)).ok()?;
        (at[1] >= header && row < list.rows.len()).then_some(Spot::Cell { row, column })
    }
    pub(super) fn press_list(&mut self, id: u32, at: [i32; 2], button: u32, twice: bool) {
        match self.list_spot(id, at) {
            Some(Spot::Header(key)) if button == 0 => {
                if &*self.host.text(id, "headerSort") != "1" {
                    return;
                }
                let order = &mut self.list(id).first;
                order.rising = order.key != key || !order.rising;
                order.key = key;
                let rising = order.rising;
                self.list(id).sort();
                let args = [key.to_string(), i32::from(rising).to_string()];
                self.notify(id, "onSetSortKey", &args.map(Rc::from));
            }
            Some(Spot::Cell { row, column }) if button == 1 => {
                let place = super::layout::print(self.host.screen.mouse.at);
                let args = [column.to_string(), row.to_string(), place];
                self.notify(id, "onRightMouseDown", &args.map(Rc::from));
            }
            Some(Spot::Cell { row, column }) if button == 0 => {
                if &*self.host.text(id, "noSelect") == "1" {
                    return;
                }
                let key = self.list(id).columns.get(column).map(|column| column.key);
                self.select_row(id, Some(row));
                if key == Some(browser::FAVORITE) {
                    self.toggle_favorite(id);
                }
                if twice && self.host.get(id).is_some() {
                    self.command(id, "altCommand");
                    self.notify(id, "onDoubleClick", &[]);
                }
            }
            _ => {}
        }
    }
    /// A key for the list that has the focus.
    pub(super) fn list_key(&mut self, id: u32, action: &str) -> bool {
        let list = self.list(id);
        let (count, now) = (list.rows.len(), list.selected);
        match action {
            "up" => self.select_row(id, now.map(|i| i.saturating_sub(1)).or(Some(0))),
            "down" => {
                let next = now.map_or(0, |i| (i + 1).min(count.max(1) - 1));
                self.select_row(id, Some(next));
            }
            "return" if now.is_some() => self.command(id, "altCommand"),
            "delete" => {
                if let Some(row) = now.map(|i| list.rows[i].id) {
                    self.notify(id, "onDeleteKey", &[row.to_string().into()]);
                }
            }
            _ => return false,
        }
        true
    }
}

/// A cell of one line. It never leaves its column.
struct Cell<'a> {
    font: &'a Font,
    rect: Rect,
    text: &'a str,
    color: Color,
    colors: &'a [Color],
    flags: &'a str,
}
fn write(p: &mut Painter, cell: Cell) {
    let clip = p.clip;
    p.clip = clip.within(cell.rect);
    let inside = cell.rect.size[0] - 2 * INDENT;
    let room = (inside - cell.font.width(cell.text)).max(0);
    let shift = match cell.flags {
        flags if flags.contains("center") => room / 2,
        flags if flags.contains("right") => room,
        _ => 0,
    };
    let down = (cell.rect.size[1] - cell.font.height) / 2;
    let at = [cell.rect.at[0] + INDENT + shift, cell.rect.at[1] + down];
    p.text(cell.font, at, cell.text, cell.color, cell.colors);
    p.clip = clip;
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, look) = (area.id, area.look.clone());
    let (fancy, header, cell) = (vm.is_fancy(id), vm.header(id), vm.cell(id));
    let [dx, dy] = vm.moved_rows(id);
    let pointer = vm.pointer_in(area);
    let spot = pointer.and_then(|at| vm.list_spot(id, at));
    let clip = p.clip;
    let mut bars = String::new();
    let mut colored = true;
    if fancy {
        let base = vm.host.text(id, "fieldBase");
        let mut field = area.rect;
        field.at[1] += header;
        field.size[1] -= header;
        shell::frame(p, vm, &base, field);
        p.clip = clip.within(field);
        bars = vm.host.text(id, "barBase").to_string();
        colored =
            !vm.host.is_a(id, "ShellFancyTextList") || &*vm.host.text(id, "allowColorChars") == "1";
    } else if vm.host.is_a(id, "ShellTextList") {
        bars = look.base.to_string();
    } else {
        p.back(area);
    }
    let bars = ["rol", "act"].map(|end| vm.image(&format!("{bars}_{end}")));
    let offsets: Vec<i32> = vm
        .host
        .text(id, "columns")
        .split_ascii_whitespace()
        .map(int)
        .collect();
    let codes = if colored { &look.colors[..] } else { &[] };
    let whole = [area.rect.at[0] + dx, area.rect.at[1] + header + dy];
    // Only the rows that show.
    let first = ((p.clip.at[1] - whole[1]) / cell).max(0) as usize;
    let count = (p.clip.size[1] / cell + 2).max(0) as usize;
    let list = vm.list(id);
    let sorted = list.first;
    let mut icons: Vec<(Rect, Rc<str>)> = Vec::new();
    for (i, row) in list.rows.iter().enumerate().skip(first).take(count) {
        let y = whole[1] + i as i32 * cell;
        let mut place = Rect::new(area.rect.at[0], y, area.rect.size[0], cell);
        let on = list.selected == Some(i);
        let over = matches!(&spot, Some(Spot::Cell { row, .. }) if *row == i);
        let style = list.styles.get(&row.style);
        let normal = [look.colors[0], look.colors[1], look.colors[3]];
        let colors = style.map_or(normal, |style| style.colors);
        let color = match (row.active, on, over) {
            (false, ..) => look.colors[2],
            (_, true, _) => colors[2],
            (_, _, true) => colors[1],
            _ => colors[0],
        };
        for (bar, show) in bars.iter().zip([over && row.active, on]) {
            match bar {
                Some(bar) if show => p.stretch(bar, place, WHITE),
                None if show && on => p.fill(place, look.fill[1]),
                _ => {}
            }
        }
        let font = style
            .and_then(|style| style.font.as_ref())
            .or(look.font.as_ref());
        let Some(font) = font else { continue };
        let mut one = |rect, text, flags| {
            write(
                p,
                Cell {
                    font,
                    rect,
                    text,
                    color,
                    colors: codes,
                    flags,
                },
            );
        };
        if fancy {
            place.at[0] = whole[0];
            for (i, column) in list.columns.iter().enumerate() {
                let i = if list.keyed { column.key as usize } else { i };
                let text = field(&row.text, i);
                place.size[0] = column.width;
                if column.flags.contains("icon") {
                    icons.extend(text.split(':').map(|name| (place, Rc::from(name))));
                } else {
                    one(place, text, &column.flags);
                }
                place.at[0] += column.width;
            }
            continue;
        }
        for (i, text) in row.text.split('\t').enumerate() {
            let Some(start) = offsets.get(i).copied().or((i == 0).then_some(0)) else {
                break;
            };
            if start < 0 {
                continue;
            }
            let end = offsets.get(i + 1).filter(|end| **end > start);
            let wide = end.map_or(area.rect.size[0], |end| *end) - start;
            one(Rect::new(area.rect.at[0] + start, y, wide, cell), text, "");
        }
    }
    for (mut place, group) in icons.chunk_by(|a, b| a.0 == b.0).map(|g| (g[0].0, g)) {
        for (_, name) in group {
            if let Some(image) = vm
                .image(&format!("gui/{name}"))
                .filter(|_| !name.is_empty())
            {
                let [x, y] = place.at;
                let down = (cell - image.size[1]) / 2;
                p.image(&image, [x + 2, y + down], WHITE);
                place.at[0] += image.size[0];
            }
        }
    }
    p.clip = clip;
    if fancy {
        paint_header(p, vm, area, header, &spot, sorted);
    }
}

fn paint_header(
    p: &mut Painter,
    vm: &mut Vm<Sim>,
    area: &Area,
    height: i32,
    spot: &Option<Spot>,
    sorted: Order,
) {
    let id = area.id;
    let names = ["headerBitmap", "sortArrowBitmap"].map(|name| vm.host.text(id, name));
    let (parts, arrow) = (vm.parts(&names[0], 3, 3), vm.image(&names[1]));
    let face = vm.host.text(id, "headerFontType");
    let [size] = vm.host.ints::<1>(id, "headerFontSize");
    let font = if face.is_empty() {
        area.look.font.clone()
    } else {
        vm.font(&face, size)
    };
    let colors = ["headerFontColor", "headerFontColorHL"].map(|name| vm.color(id, name));
    let [glow] = vm.host.ints::<1>(id, "glowOffset");
    let (Some(parts), Some(font)) = (parts, font) else {
        return;
    };
    let mut left = area.rect.at[0] + vm.moved_rows(id)[0];
    let end = area.rect.end()[0];
    let pictures: Vec<Rc<str>> = vm
        .list(id)
        .columns
        .iter()
        .map(|column| match column.flags.contains("headericon") {
            true => column.name.clone(),
            false => "".into(),
        })
        .collect();
    let pictures: Vec<_> = pictures
        .iter()
        .map(|name| {
            vm.image(&format!("gui/{name}"))
                .filter(|_| !name.is_empty())
        })
        .collect();
    let columns = &vm.list(id).columns;
    for (i, column) in columns.iter().enumerate() {
        let mut wide = column.width;
        if i + 1 == columns.len() {
            // The last one reaches the edge.
            wide = wide.max(end - left);
        }
        let place = Rect::new(left, area.rect.at[1], wide, height);
        let over = matches!(spot, Some(Spot::Header(key)) if *key == column.key);
        let state = if over { 2 } else { 0 };
        let row = |i: usize| &*parts[3 * i + state];
        shell::three(p, [row(0), row(1), row(2)], place.inset(-glow), WHITE);
        let color = colors[usize::from(over)];
        if column.flags.contains("headericon") {
            if let Some(image) = &pictures[i] {
                let spare = [0, 1].map(|i| (place.size[i] - image.size[i]) / 2);
                p.image(image, place.moved(spare).at, WHITE);
            }
            left += wide;
            continue;
        }
        write(
            p,
            Cell {
                font: &font,
                rect: place,
                text: &column.name,
                color,
                colors: &[],
                flags: &column.flags,
            },
        );
        if let Some(arrow) = arrow.as_ref().filter(|_| sorted.key == column.key) {
            let at = [
                place.end()[0] - arrow.size[0] - INDENT,
                place.at[1] + (height - arrow.size[1]) / 2,
            ];
            let rect = Rect {
                at,
                size: arrow.size,
            };
            p.flip(arrow, rect, WHITE, [false, !sorted.rising]);
        }
        left += wide;
    }
}

fn color(text: &str) -> Color {
    let mut parts = text.split_ascii_whitespace();
    std::array::from_fn(|_| parts.next().map_or(255, |n| int(n) as u8))
}
fn add_row(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    let id = this(a);
    let list = vm.list(id);
    let at = a.get(3).and_then(|at| usize::try_from(int(at)).ok());
    let at = at.unwrap_or(usize::MAX).min(list.rows.len());
    let row = Row {
        id: a.get(1).map_or(0, |id| int(id)),
        text: a.get(2).cloned().unwrap_or_default(),
        active: true,
        style: 0,
        rank: 0,
    };
    list.rows.insert(at, row);
    list.selected = list.selected.map(|s| if s >= at { s + 1 } else { s });
    vm.fit_list(id);
    (at as i32).into()
}
fn set_row(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    let list = vm.list(this(a));
    match list.by_id(&a[1]) {
        Some(i) => list.rows[i].text = a[2].clone(),
        None => return add_row(vm, a),
    }
    ().into()
}
fn number(i: Option<usize>) -> Value {
    i.map_or(-1, |i| i as i32).into()
}
fn index(text: &str) -> Option<usize> {
    usize::try_from(int(text)).ok()
}
fn add_style(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    let style = Style {
        font: vm.font(&a[2], int(&a[3])),
        colors: [4, 5, 6].map(|i| a.get(i).map_or(WHITE, |text| color(text))),
    };
    vm.list(this(a)).styles.insert(int(&a[1]), style);
    true.into()
}

/// Calls of lists with text.
macro_rules! rows {
    ($class:literal) => {
        [
            ($class, "addRow", add_row),
            ($class, "setRowById", set_row),
            ($class, "clear", |vm, a| {
                let list = vm.list(this(a));
                list.rows.clear();
                list.selected = None;
                vm.fit_list(this(a));
                ().into()
            }),
            ($class, "clearSelection", |vm, a| {
                vm.list(this(a)).selected = None;
                ().into()
            }),
            ($class, "removeRow", |vm, a| {
                vm.list(this(a)).remove(index(&a[1]));
                vm.fit_list(this(a));
                ().into()
            }),
            ($class, "removeRowById", |vm, a| {
                let list = vm.list(this(a));
                let row = list.by_id(&a[1]);
                list.remove(row);
                vm.fit_list(this(a));
                ().into()
            }),
            ($class, "getSelectedId", |vm, a| {
                let list = vm.list(this(a));
                list.selected.map_or(-1, |i| list.rows[i].id).into()
            }),
            ($class, "setSelectedById", |vm, a| {
                let row = vm.list(this(a)).by_id(&a[1]);
                vm.select_row(this(a), row);
                ().into()
            }),
            ($class, "getRowId", |vm, a| {
                vm.list(this(a)).at(&a[1]).map_or(-1, |row| row.id).into()
            }),
            ($class, "getRowNumById", |vm, a| {
                number(vm.list(this(a)).by_id(&a[1]))
            }),
            ($class, "getRowText", |vm, a| {
                let row = vm.list(this(a)).at(&a[1]);
                row.map(|row| row.text.clone()).unwrap_or_default().into()
            }),
            ($class, "getRowTextById", |vm, a| {
                let list = vm.list(this(a));
                let text = list.by_id(&a[1]).map(|i| list.rows[i].text.clone());
                text.unwrap_or_default().into()
            }),
            ($class, "findTextIndex", |vm, a| {
                let mut rows = vm.list(this(a)).rows.iter();
                number(rows.position(|row| row.text == a[1]))
            }),
        ]
    };
}
/// Calls of everything that has rows.
macro_rules! places {
    ($class:literal) => {
        [
            ($class, "rowCount", |vm, a| {
                vm.list(this(a)).rows.len().into()
            }),
            ($class, "scrollVisible", |vm, a| {
                if let Some(row) = index(&a[1]) {
                    vm.reveal_row(this(a), row);
                }
                ().into()
            }),
            ($class, "setSelectedRow", |vm, a| {
                vm.select_row(this(a), index(&a[1]));
                ().into()
            }),
        ]
    };
}
/// Calls of lists whose rows can have a style.
macro_rules! styles {
    ($class:literal) => {
        [
            ($class, "setRowStyle", |vm, a| {
                if let Some(row) = vm.list(this(a)).at(&a[1]) {
                    row.style = int(&a[2]);
                }
                ().into()
            }),
            ($class, "setRowStyleById", |vm, a| {
                let list = vm.list(this(a));
                if let Some(i) = list.by_id(&a[1]) {
                    list.rows[i].style = int(&a[2]);
                }
                ().into()
            }),
            ($class, "getRowStyle", |vm, a| {
                vm.list(this(a))
                    .at(&a[1])
                    .map_or(-1, |row| row.style)
                    .into()
            }),
            ($class, "getRowStyleById", |vm, a| {
                let list = vm.list(this(a));
                let row = list.by_id(&a[1]);
                row.map_or(-1, |i| list.rows[i].style).into()
            }),
            ($class, "addStyle", add_style),
        ]
    };
}
/// A setting of the order, such as `setSortColumn` and `getSortColumnKey`.
macro_rules! order {
    ($order:ident, $column:literal, $rising:literal) => {
        [
            ("ShellFancyArray", concat!("set", $column), |vm, a| {
                vm.list(this(a)).$order.key = int(&a[1]);
                ().into()
            }),
            (
                "ShellFancyArray",
                concat!("get", $column, "Key"),
                |vm, a| vm.list(this(a)).$order.key.into(),
            ),
            ("ShellFancyArray", concat!("set", $rising), |vm, a| {
                vm.list(this(a)).$order.rising = super::truth(&a[1]);
                ().into()
            }),
            ("ShellFancyArray", concat!("get", $rising), |vm, a| {
                vm.list(this(a)).$order.rising.into()
            }),
        ]
    };
}
pub(super) const ROWS: [[Call; 13]; 2] = [rows!("GuiTextListCtrl"), rows!("ShellFancyTextList")];
pub(super) const PLACES: [[Call; 3]; 2] = [places!("GuiTextListCtrl"), places!("ShellFancyArray")];
pub(super) const STYLES: [[Call; 5]; 2] = [
    styles!("ShellChatMemberList"),
    styles!("ShellFancyTextList"),
];
pub(super) const ORDERS: [[Call; 4]; 2] = [
    order!(first, "SortColumn", "SortIncreasing"),
    order!(second, "SecondarySortColumn", "SecondarySortIncreasing"),
];

pub(super) const CALLS: &[Call] = &[
    ("GuiTextListCtrl", "setRowActive", |vm, a| {
        // The first number is an id, unlike in the other calls.
        let list = vm.list(this(a));
        if let Some(i) = list.by_id(&a[1]) {
            list.rows[i].active = super::truth(&a[2]);
        }
        ().into()
    }),
    ("GuiTextListCtrl", "isRowActive", |vm, a| {
        let list = vm.list(this(a));
        let row = list.by_id(&a[1]);
        row.is_some_and(|i| list.rows[i].active).into()
    }),
    ("GuiTextListCtrl", "sort", |vm, a| {
        let i = int(&a[1]).max(0) as usize;
        let rising = a.get(2).is_none_or(|up| super::truth(up));
        vm.list(this(a)).sort_by(|a, b| {
            let order = compare(field(&a.text, i), field(&b.text, i), false);
            if rising {
                order
            } else {
                order.reverse()
            }
        });
        ().into()
    }),
    ("GuiTextListCtrl", "sortNumerical", |vm, a| {
        let i = int(&a[1]).max(0) as usize;
        let rising = a.get(2).is_none_or(|up| super::truth(up));
        vm.list(this(a)).sort_by(|a, b| {
            let order = compare(field(&a.text, i), field(&b.text, i), true);
            if rising {
                order
            } else {
                order.reverse()
            }
        });
        ().into()
    }),
    ("ShellFancyTextList", "sort", |vm, a| {
        vm.list(this(a)).sort();
        ().into()
    }),
    ("ShellFancyArray", "clearList", |vm, a| {
        let list = vm.list(this(a));
        list.rows.clear();
        list.selected = None;
        vm.fit_list(this(a));
        ().into()
    }),
    ("ShellFancyArray", "clearColumns", |vm, a| {
        vm.list(this(a)).columns.clear();
        ().into()
    }),
    ("ShellFancyArray", "addColumn", |vm, a| {
        let number = |i: usize| a.get(i).map_or(0, |n| int(n));
        let (least, most) = (number(4), number(5).max(1));
        let keyed = vm.is_browser(this(a));
        let flags = match a.get(6) {
            None if keyed => browser::flags(number(1)).into(),
            flags => flags.cloned().unwrap_or_default(),
        };
        vm.list(this(a)).keyed = keyed;
        let column = Column {
            key: number(1),
            name: a[2].clone(),
            width: number(3).clamp(least.min(most), most),
            flags,
        };
        vm.list(this(a)).columns.push(column);
        vm.fit_list(this(a));
        ().into()
    }),
    ("ShellFancyArray", "getNumColumns", |vm, a| {
        vm.list(this(a)).columns.len().into()
    }),
    ("ShellFancyArray", "getColumnKey", |vm, a| {
        let column = index(&a[1]).and_then(|i| vm.list(this(a)).columns.get(i));
        column.map_or(-1, |column| column.key).into()
    }),
    ("ShellFancyArray", "getColumnWidth", |vm, a| {
        let column = index(&a[1]).and_then(|i| vm.list(this(a)).columns.get(i));
        column.map_or(0, |column| column.width).into()
    }),
    ("ShellFancyArray", "getSelectedRow", |vm, a| {
        number(vm.list(this(a)).selected)
    }),
    ("ShellFancyArray", "addRow", |vm, a| {
        add_row(vm, a);
        ().into()
    }),
    ("ShellFancyArray", "forceUpdate", |vm, a| {
        vm.fit_list(this(a));
        ().into()
    }),
];
