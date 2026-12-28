//! Lists of texts to choose from, on a page or under a combo box.
use super::{Control, Rect};
use crate::first::world::World;
use std::rc::Rc;

/// Height of a line, for the usual fonts of 13 pixels.
pub const LINE: i32 = 17;
/// The widest list, as wide as the screen that the pages were made for.
const WIDEST: i32 = 640;
/// An open list of a combo box is never higher.
const HIGHEST: i32 = 240;
/// Width of a scroll bar.
pub const BAR: i32 = 18;

#[derive(Default)]
pub struct List {
    pub lines: Vec<Line>,
    pub selected: Option<usize>,
    /// Height of a line, if it isn't the usual one.
    pub high: Option<i32>,
}
pub struct Line {
    pub text: Rc<str>,
    /// The number that scripts gave it.
    pub id: i32,
}
impl List {
    pub fn add(&mut self, text: &str, id: i32) {
        let text = text.into();
        self.lines.push(Line { text, id });
    }
    /// The selected line keeps its place, not its text, as in the original.
    pub fn sort(&mut self) {
        self.lines
            .sort_by_cached_key(|line| line.text.to_ascii_lowercase());
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn text(&self) -> Rc<str> {
        let line = self.selected.and_then(|i| self.lines.get(i));
        line.map_or("".into(), |line| line.text.clone())
    }
    pub fn id(&self) -> i32 {
        let line = self.selected.and_then(|i| self.lines.get(i));
        line.map_or(-1, |line| line.id)
    }
    pub fn find(&self, text: &str) -> Option<usize> {
        let mut lines = self.lines.iter();
        lines.position(|line| line.text.eq_ignore_ascii_case(text))
    }
    /// One line further or back. It goes on at the other end.
    pub fn step(&mut self, back: bool) {
        let count = self.lines.len();
        self.selected = (count > 0).then(|| match self.selected {
            None if back => count - 1,
            None => 0,
            Some(now) if back => (now + count - 1) % count,
            Some(now) => (now + 1) % count,
        });
    }
}

/// What a scroll box shows, and the part for its bar at the right.
pub(super) struct Scroll {
    /// The control that moves.
    pub content: u32,
    pub view: Rect,
    pub bar: Option<Rect>,
    /// Height of everything inside.
    pub whole: i32,
}
/// How much a scroll box has to show, and where.
pub(super) fn scroll(world: &World, id: u32) -> Option<Scroll> {
    let control = world
        .screens
        .get(id)
        .filter(|control| control.is_scroll())?;
    let content = *world.members(Some(id)).first()?;
    let inner = world.screens.get(content)?;
    let area = world.area(id);
    let inset = inner.rect.at;
    let bottom = |id: &u32| world.screens.get(*id).map_or(0, bottom);
    let whole = world.members(Some(content)).iter().map(bottom).max();
    let whole = whole.unwrap_or(0);
    let height = area.size[1] - 2 * inset[1];
    let has_bar = match control.number("downBar") {
        0 => true,
        1 => false,
        _ => whole > height,
    };
    let wide = if has_bar { BAR } else { 0 };
    let view = Rect {
        at: [0, 1].map(|i| area.at[i] + inset[i]),
        size: [area.size[0] - 2 * inset[0] - wide, height],
    };
    let bar = has_bar.then(|| Rect {
        at: [area.at[0] + area.size[0] - BAR, area.at[1]],
        size: [BAR, area.size[1]],
    });
    Some(Scroll {
        content,
        view,
        bar,
        whole,
    })
}
fn bottom(control: &Control) -> i32 {
    control.rect.at[1] + control.rect.size[1]
}
/// The part of a scroll bar that shows how far down it is, if there is more
/// than fits.
pub(super) fn thumb(world: &World, scroll: &Scroll, bar: Rect) -> Option<Rect> {
    let most = scroll.whole - scroll.view.size[1];
    if most <= 0 {
        return None;
    }
    let [wide, high] = bar.size;
    // The arrows at the ends are as high as wide.
    let way = high - 2 * wide;
    let long = (way * scroll.view.size[1] / scroll.whole)
        .max(wide)
        .min(way);
    let scrolled = world.screens.at(scroll.content).scrolled;
    let down = wide + (way - long) * scrolled / most;
    Some(Rect {
        at: [bar.at[0], bar.at[1] + down],
        size: [wide, long],
    })
}
/// Move what is in a scroll box, as far as it goes.
pub(super) fn move_to(world: &mut World, id: u32, top: i32) {
    let Some(scroll) = scroll(world, id) else {
        return;
    };
    let most = (scroll.whole - scroll.view.size[1]).max(0);
    world.screens.at_mut(scroll.content).scrolled = top.clamp(0, most);
}
/// The scroll box around a control.
pub(super) fn around(world: &World, id: u32) -> Option<u32> {
    let mut groups = std::iter::once(id).chain(world.groups(id));
    groups.find(|id| world.screens.get(*id).is_some_and(Control::is_scroll))
}
/// A list on a page is as high as its lines.
pub(super) fn fit(world: &mut World, id: u32) {
    let control = world.screens.at_mut(id);
    if control.is_text_list() {
        control.rect.size = [WIDEST, control.list.lines.len() as i32 * LINE];
    }
    if let Some(scroll) = around(world, id) {
        let content = world.members(Some(scroll)).first().copied();
        let top = content.map_or(0, |content| world.screens.at(content).scrolled);
        move_to(world, scroll, top);
    }
}
/// Move so that the selected line can be seen.
pub(super) fn reveal(world: &mut World, id: u32) {
    let Some((scroll_box, scroll)) =
        around(world, id).and_then(|around| Some((around, scroll(world, around)?)))
    else {
        return;
    };
    let Some(selected) = world.screens.at(id).list.selected else {
        return;
    };
    let line = selected as i32 * LINE;
    let now = world.screens.at(scroll.content).scrolled;
    let least = line + LINE - scroll.view.size[1];
    move_to(world, scroll_box, now.clamp(least.min(line), line));
}
/// Where the open list of a combo box is.
pub(super) fn unfolded(world: &World, combo: u32) -> Rect {
    let area = world.area(combo);
    let lines = world.screens.at(combo).list.lines.len().max(1) as i32;
    let height = (lines * LINE).min(HIGHEST / LINE * LINE) + 2 * EDGE;
    let below = area.at[1] + area.size[1];
    let screen = world.screens.size[1];
    // Above the combo box if there is no place below it.
    let top = if below + height > screen && area.at[1] >= height {
        area.at[1] - height
    } else {
        below
    };
    Rect {
        at: [area.at[0], top],
        size: [area.size[0] + 2, height],
    }
}
/// Pixels around the lines of an open list.
pub const EDGE: i32 = 3;
/// The line of an open list at a place in the window.
pub(super) fn line_at(world: &World, combo: u32, at: [i32; 2]) -> Option<usize> {
    let rect = unfolded(world, combo);
    let y = at[1] - rect.at[1] - EDGE;
    if !rect.holds(at) || y < 0 || y >= rect.size[1] - 2 * EDGE {
        return None;
    }
    let control = world.screens.at(combo);
    let line = ((y + control.scrolled) / LINE) as usize;
    (line < control.list.lines.len()).then_some(line)
}
