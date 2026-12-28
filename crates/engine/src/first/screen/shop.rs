//! The page of a station: what the player has, what the station sells, and the
//! model of what is selected.
use super::{
    call_if_there, find, functions,
    lists::LINE,
    paint::{end, Painter, Scenery},
    Rect,
};
use crate::{
    first::{functions::text_of, inventory, world::World},
    vm::{Native, Vm},
};
use std::{collections::BTreeSet, rc::Rc};

pub(super) const HAS: &str = "FearGuiInventory";
pub(super) const SELLS: &str = "FearGuiPurchase";
pub(super) const VIEW: &str = "FearGui::ShapeView";
/// Pixels from the left to the name and to the number of an item.
const NAME: i32 = 15;
const NUMBER: i32 = 158;
const WIDTH: i32 = 300;
/// Fonts by their numbers: usual, under the mouse and selected.
const FONTS: [u32; 3] = [150_114, 150_124, 150_164];
const BLACK: u32 = 0;
const FRAME: u32 = 240;
/// What the model shows without an item.
const LOGO: &str = "logo.dts";
/// Angles that a model starts with, up and around.
const START: [f32; 2] = [-0.25, 2.3616];
/// Around in a second, and for each pixel of the mouse.
const TURN: f32 = 0.1 / 0.033;
const DRAG: f32 = 0.01;
/// Metres for each pixel of the mouse.
const ZOOM: f32 = 0.025;

type Row = (&'static str, usize, usize, Native<World>);

/// A shape on a page that turns.
#[derive(Clone)]
pub(in crate::first) struct Model {
    pub file: String,
    pub turned: [f32; 2],
    /// Metres that the player came closer or went away.
    pub away: f32,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            file: LOGO.into(),
            turned: START,
            away: 0.,
        }
    }
}

/// The price or the count of an item, if the list has it.
fn number(world: &World, class: &str, item: u32) -> Option<i32> {
    let client = world.server.client_by_id(world.local.client()?)?;
    if class == SELLS {
        let is_sold = client.buying.contains(&item);
        return is_sold.then(|| world.number(item, "price") as i32);
    }
    let gear = &world.base(client.owned?)?.gear;
    Some(gear.count(item)).filter(|count| *count > 0)
}
/// Items stand below headings, whose first letter only says in which order.
fn rows(world: &World, class: &str) -> Vec<(Rc<str>, i32)> {
    let mut groups: Vec<(&str, Vec<_>)> = Vec::new();
    for (i, item) in world.all_data("ItemData").enumerate() {
        if !world.flag(item, "showInventory") || number(world, class, item).is_none() {
            continue;
        }
        let heading = world.text(item, "heading");
        let known = groups.iter().position(|(known, _)| *known == heading);
        let place = known.unwrap_or_else(|| {
            groups.push((heading, Vec::new()));
            groups.len() - 1
        });
        let row = (world.text(item, "description").into(), i as i32);
        groups[place].1.push(row);
    }
    groups.sort_by_key(|(heading, _)| heading.chars().next());
    let mut rows = Vec::new();
    for (heading, items) in groups {
        let mut letters = heading.chars();
        letters.next();
        rows.push((letters.as_str().into(), -1));
        rows.extend(items);
    }
    rows
}
/// Take over what there is now. The selection stays with its item.
pub(super) fn tick(world: &mut World, id: u32, seconds: f64) {
    let class = world.screens.at(id).class;
    if class == VIEW {
        let is_held = world.screens.held == Some(id);
        let model = world.screens.models.entry(id).or_default();
        if !is_held {
            model.turned[1] += TURN * seconds as f32;
        }
        return;
    }
    let rows = rows(world, class);
    let list = &mut world.screens.at_mut(id).list;
    let selected = list.id();
    list.lines.clear();
    for (text, number) in &rows {
        list.add(text, *number);
    }
    let same = list.lines.iter().position(|line| line.id == selected);
    list.selected = same.filter(|_| selected >= 0);
    let high = list.high.unwrap_or(LINE);
    let size = [WIDTH, high * rows.len() as i32];
    world.screens.at_mut(id).rect.size = size;
}
/// The row of a list at a place in the window.
pub(super) fn row_at(world: &World, id: u32, at: [i32; 2]) -> Option<usize> {
    let list = &world.screens.at(id).list;
    let down = usize::try_from(at[1] - world.area(id).at[1]).ok()?;
    let row = down / list.high.unwrap_or(LINE) as usize;
    (row < list.lines.len()).then_some(row)
}
pub(super) fn pressed(vm: &mut Vm<World>, id: u32) {
    let row = row_at(&vm.host, id, vm.host.screens.pointer);
    let list = &mut vm.host.screens.at_mut(id).list;
    let Some(row) = row.filter(|row| list.lines[*row].id >= 0) else {
        return;
    };
    list.selected = Some(row);
    let number = list.lines[row].id;
    let is_double = vm.host.screens.is_double(id, number as u32);
    let name = vm.host.name(id);
    let value = [functions::value(vm, id)];
    call_if_there(vm, &name, "onSelect", &value);
    if is_double {
        call_if_there(vm, &name, "onDoubleClick", &value);
    }
}
/// The mouse turns the model, or brings it closer.
pub(super) fn drag(world: &mut World, id: u32, by: [i32; 2], is_right: bool) {
    let model = world.screens.models.entry(id).or_default();
    let [x, y] = by.map(|n| n as f32);
    if is_right {
        model.away += y * ZOOM;
    } else {
        model.turned[0] += y * DRAG;
        model.turned[1] += x * DRAG;
    }
}

fn show(vm: &mut Vm<World>, control: &str, file: String) -> bool {
    let id = find(vm, control);
    let id = id.filter(|id| vm.host.screens.at(*id).is(VIEW));
    if let Some(id) = id {
        let file = if file.is_empty() { LOGO.into() } else { file };
        let model = Model {
            file,
            ..Model::default()
        };
        vm.host.screens.models.insert(id, model);
    }
    id.is_some()
}
pub(super) const MODEL: &[Row] = &[
    ("setShape", 2, 2, |vm, a| {
        text_of(show(vm, &a[0], a[1].to_ascii_lowercase()))
    }),
    ("setItem", 2, 2, |vm, a| {
        let shape = inventory::item(vm, &a[1]).map(|item| vm.host.text(item, "shapeFile"));
        let shape = shape.filter(|shape| !shape.is_empty());
        let file = shape.map_or(String::new(), |shape| {
            format!("{}.dts", shape.to_ascii_lowercase())
        });
        text_of(show(vm, &a[0], file))
    }),
];
pub(super) const INVENTORY: &[Row] = &[
    ("setFavorites", 1, 1, |vm, a| {
        let numbers = a[0].split_whitespace();
        let numbers: BTreeSet<_> = numbers.filter_map(|n| n.parse().ok()).collect();
        vm.host.screens.favorites = numbers;
        text_of(true)
    }),
    // The numbers of all items in a list.
    ("getVisibleSet", 1, 1, |vm, a| {
        let list = find(vm, &a[0]).map(|id| &vm.host.screens.at(id).list);
        let lines = list.into_iter().flat_map(|list| &list.lines);
        let numbers = lines.map(|line| line.id).filter(|id| *id >= 0);
        let text: String = numbers.map(|id| format!("{id} ")).collect();
        text.into()
    }),
];

impl Painter<'_> {
    pub(super) fn model(&mut self, id: u32, area: Rect) {
        let model = self.vm.host.screens.models.get(&id).cloned();
        self.window(area, Scenery::Model(model.unwrap_or_default()));
    }
    pub(super) fn items(&mut self, id: u32, class: &str, area: Rect) {
        let fonts = FONTS.map(|number| self.font_numbered(number));
        let [Some(usual), Some(over), Some(chosen)] = fonts else {
            return;
        };
        let high = usual.height + 6;
        let world = &mut self.vm.host;
        world.screens.at_mut(id).list.high = Some(high);
        let pointed = row_at(world, id, world.screens.pointer);
        let pointed = pointed.filter(|_| world.screens.over == Some(id));
        let list = &world.screens.at(id).list;
        let selected = list.selected;
        let lines = list.lines.iter().map(|line| (line.text.clone(), line.id));
        for (i, (text, item)) in lines.collect::<Vec<_>>().into_iter().enumerate() {
            let [x, y] = [area.at[0], area.at[1] + i as i32 * high];
            let row = Rect {
                at: [x, y],
                size: [area.size[0], high],
            };
            if item < 0 {
                self.frame([x - 1, y], end(row), FRAME);
                self.text(Some(&chosen), [x + 2, y + 3], &text);
                continue;
            }
            self.fill(row, BLACK);
            let world = &self.vm.host;
            let data = world.all_data("ItemData").nth(item as usize);
            let number = data.and_then(|data| number(world, class, data));
            let font = match () {
                _ if selected == Some(i) => &chosen,
                _ if pointed == Some(i) => &over,
                _ => &usual,
            };
            if world.screens.favorites.contains(&(item as u32)) {
                if let Some(mark) = self.cut_out("I_Favorite.bmp") {
                    let down = (high - mark.size[1]) / 2;
                    self.sprite(mark, [x + 3, y + down]);
                }
            }
            self.text(Some(font), [x + NAME, y + 3], &text);
            let number = number.unwrap_or(0).to_string();
            self.text(Some(font), [x + NUMBER, y + 3], &number);
        }
    }
}
/// Where a list has an item.
#[cfg(test)]
pub(in crate::first) fn row_of(world: &World, id: u32, item: &str) -> Option<usize> {
    let number = world
        .all_data("ItemData")
        .position(|id| &*world.name(id) == item)? as i32;
    let lines = &world.screens.at(id).list.lines;
    lines.iter().position(|line| line.id == number)
}
