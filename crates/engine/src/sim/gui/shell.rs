//! The green and blue controls of the menus, made from pictures.
use super::{
    super::Sim,
    art::Image,
    look::Look,
    paint::{Area, Painter, GREY, WHITE},
    Rect,
};
use crate::vm::Vm;
use std::rc::Rc;

/// Columns of the button pictures.
const NORMAL: usize = 0;
const DOWN: usize = 1;
const OVER: usize = 2;

type Nine = [Option<Rc<Image>>; 9];
const NINE: [&str; 9] = ["TL", "TM", "TR", "ML", "MM", "MR", "BL", "BM", "BR"];

impl Vm<Sim> {
    /// The smallest size that the pictures of a control allow. `None` for a
    /// side that they do not decide.
    pub(super) fn least_size(&mut self, id: u32, look: &Look) -> Option<[Option<i32>; 2]> {
        let is = |vm: &Self, class| vm.host.is_a(id, class);
        let base = &look.base;
        if is(self, "ShellBitmapButton") {
            let parts = self.parts(&look.bitmap, 3, 3)?;
            let [left, height] = parts[0].size;
            let right = if self.is_simple(id) {
                0
            } else {
                parts[6].size[0]
            };
            return Some([Some(left + right), Some(height)]);
        }
        if is(self, "ShellToggleButton") || is(self, "ShellRadioButton") {
            let parts = self.parts(&look.bitmap, 1, 5)?;
            let [left, height] = parts[0].size;
            return Some([Some(left + parts[3].size[0]), Some(height)]);
        }
        if is(self, "ShellTabButton") {
            let parts = self.parts(&look.bitmap, 3, 3)?;
            let [left, height] = parts[0].size;
            return Some([Some(left + parts[6].size[0]), Some(height)]);
        }
        if is(self, "ShellPaneCtrl") {
            let tab = self.parts(&format!("{base}_titletab"), 1, 2)?;
            let end = self.image(&format!("{base}_frame_end"))?;
            let edge = self.image(&format!("{base}_frame_edge"))?;
            let width = 2 * (end.size[0] + tab[0].size[0]);
            return Some([Some(width), Some(tab[1].size[1] + edge.size[1] + 50)]);
        }
        if is(self, "ShellFieldCtrl") {
            let [left, _, right, _, _, _, bottom, ..] = self.nine(base);
            let width = left.as_ref()?.size[0] + right?.size[0];
            return Some([Some(width), Some(bottom?.size[1] + 10)]);
        }
        None
    }
    fn is_simple(&self, id: u32) -> bool {
        &*self.host.text(id, "simpleStyle") == "1"
    }
    /// The nine pictures of a frame.
    pub(super) fn nine(&mut self, base: &str) -> Nine {
        NINE.map(|end| self.image(&format!("{base}_{end}").to_ascii_lowercase()))
    }
}

/// Corners as they are, edges stretched. A low frame loses its middle.
pub(super) fn nine(p: &mut Painter, pictures: &Nine, rect: Rect) {
    let [Some(tl), Some(tm), Some(tr), Some(ml), Some(mm), Some(mr), Some(bl), Some(bm), Some(br)] =
        pictures
    else {
        return;
    };
    let ([x, y], [width, height]) = (rect.at, rect.size);
    let top = tl.size[1].min(height - bl.size[1]);
    let rows = [
        (y, top, [tl, tm, tr]),
        (y + top, height - top - bl.size[1], [ml, mm, mr]),
        (y + height - bl.size[1], bl.size[1], [bl, bm, br]),
    ];
    for (y, height, [left, middle, right]) in rows {
        let ends = [left.size[0], right.size[0]];
        let wide = width - ends[0] - ends[1];
        p.stretch(left, Rect::new(x, y, ends[0], height), WHITE);
        p.stretch(middle, Rect::new(x + ends[0], y, wide, height), WHITE);
        p.stretch(
            right,
            Rect::new(x + width - ends[1], y, ends[1], height),
            WHITE,
        );
    }
}
pub(super) fn frame(p: &mut Painter, vm: &mut Vm<Sim>, base: &str, rect: Rect) {
    if !base.is_empty() {
        let pictures = vm.nine(base);
        nine(p, &pictures, rect);
    }
}
pub(super) fn field(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    frame(p, vm, &area.look.base, area.rect);
}

/// Two ends and a stretched middle.
pub(super) fn three(
    p: &mut Painter,
    [left, middle, right]: [&Image; 3],
    rect: Rect,
    color: [u8; 4],
) {
    let ([x, y], [width, _]) = (rect.at, rect.size);
    let ends = [left.size[0], right.size[0]];
    p.image(left, rect.at, color);
    let wide = Rect::new(x + ends[0], y, width - ends[0] - ends[1], middle.size[1]);
    p.stretch(middle, wide, color);
    p.image(right, [x + width - ends[1], y], color);
}

pub(super) fn button(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, look) = (area.id, &area.look);
    let active = vm.host.screen.is_active(id);
    let (over, down) = vm.pointed(id);
    let state = match (active, down, over || vm.host.screen.focus == Some(id)) {
        (false, ..) | (true, false, false) => NORMAL,
        (true, true, _) => DOWN,
        (true, false, true) => OVER,
    };
    let tint = if active { WHITE } else { GREY };
    if let Some(parts) = vm.parts(&look.bitmap, 3, 3) {
        if vm.is_simple(id) {
            p.image(&parts[state], area.rect.at, tint);
        } else {
            let row = |i: usize| &*parts[3 * i + state];
            three(p, [row(0), row(1), row(2)], area.rect, tint);
        }
    }
    let text = vm.button_text(id);
    let Some(font) = look.font.clone().filter(|_| !text.is_empty()) else {
        return;
    };
    let color = match (active, state) {
        (false, _) => 2,
        (true, DOWN) => 3,
        (true, _) if over => 1,
        (true, _) => 0,
    };
    let left = match look.justify {
        super::look::Justify::Left => look.offset[0],
        _ => look.start(area.rect.size[0], font.width(&text)),
    };
    let push = i32::from(state == DOWN);
    let at = [
        area.rect.at[0] + left + push,
        area.rect.at[1] + look.offset[1] + push,
    ];
    p.text(&font, at, &text, look.colors[color], &[]);
}

/// A box that is on or off, with its text beside it.
pub(super) fn toggle(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, look, rect) = (area.id, &area.look, area.rect);
    let Some(parts) = vm.parts(&look.bitmap, 1, 5) else {
        return;
    };
    let active = vm.host.screen.is_active(id);
    let (over, _) = vm.pointed(id);
    let tint = if active { WHITE } else { GREY };
    let state = &parts[usize::from(vm.host.screen.is_on(id))];
    three(p, [state, &parts[2], &parts[3]], rect, tint);
    if active && (over || vm.host.screen.focus == Some(id)) {
        p.image(&parts[4], rect.at, WHITE);
    }
    let color = match (active, over) {
        (false, _) => 2,
        (true, true) => 1,
        (true, false) => 0,
    };
    let space = rect.size[0] - state.size[0] - parts[3].size[0];
    label(p, vm, area, [state.size[0], space, parts[2].size[1]], color);
}
/// Text between the ends of a control: left edge, width and height.
pub(super) fn label(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area, space: [i32; 3], color: usize) {
    let text = vm.host.screen.shown(area.id);
    write(p, area, &text, space, area.look.colors[color]);
}
pub(super) fn write(
    p: &mut Painter,
    area: &Area,
    text: &str,
    [left, space, height]: [i32; 3],
    color: [u8; 4],
) {
    let Some(font) = area.look.font.clone().filter(|_| !text.is_empty()) else {
        return;
    };
    let ([x, y], clip) = (area.rect.at, p.clip);
    p.clip = clip.within(Rect::new(x + left, y, space, height));
    let start = area.look.start(space, font.width(text)).max(0);
    let at = [x + left + start, y + (height - font.height) / 2];
    p.text(&font, at, text, color, &[]);
    p.clip = clip;
}

/// A tab with three pictures for each of its states.
pub(super) fn tab(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, look) = (area.id, &area.look);
    let Some(parts) = vm.parts(&look.bitmap, 3, 3) else {
        return;
    };
    let active = vm.host.screen.is_active(id);
    let on = vm.host.screen.is_on(id);
    let (over, _) = vm.pointed(id);
    let state = match (on, active && over) {
        (true, _) => DOWN,
        (false, true) => OVER,
        (false, false) => NORMAL,
    };
    let row = |i: usize| &*parts[3 * i + state];
    let tint = if active { WHITE } else { GREY };
    three(p, [row(0), row(1), row(2)], area.rect, tint);
    let color = match (active, on, over) {
        (false, ..) => 2,
        (_, true, _) => 3,
        (_, _, true) => 1,
        _ => 0,
    };
    let push = i32::from(on);
    let moved = Area {
        id,
        rect: area.rect.moved([push, push - 1]),
        look: look.clone(),
    };
    let ends = [row(0).size[0], row(2).size[0]];
    let space = area.rect.size[0] - ends[0] - ends[1];
    label(p, vm, &moved, [ends[0], space, row(1).size[1]], color);
}

/// A window with a title on top and a frame that fades out upwards.
pub(super) fn pane(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let base = area.look.base.clone();
    let mut image = |end: &str| vm.image(&format!("{base}_{end}"));
    let pictures = ["frame_end", "frame_edge", "fieldfill", "fieldgrade"].map(&mut image);
    let [Some(end), Some(edge), Some(fill), Some(grade)] = pictures else {
        return;
    };
    let Some(tab) = vm.parts(&format!("{base}_titletab"), 1, 2) else {
        return;
    };
    let ([x, y], [width, height]) = (area.rect.at, area.rect.size);
    let bottom = y + height;
    let (corner, title) = (&tab[0], &tab[1]);
    let mut top = y;
    if &*vm.host.text(area.id, "noTitleBar") != "1" {
        let left = x + end.size[0];
        let wide = width - 2 * (end.size[0] + corner.size[0]);
        let start = left + corner.size[0];
        p.image(corner, [left, y], WHITE);
        p.stretch(title, Rect::new(start, y, wide, title.size[1]), WHITE);
        let right = Rect {
            at: [start + wide, y],
            size: corner.size,
        };
        p.flip(corner, right, WHITE, [true, false]);
        let text = vm.host.screen.shown(area.id);
        if let Some(font) = area.look.font.clone().filter(|_| !text.is_empty()) {
            let indent = ((wide - font.width(&text)) / 2).max(0);
            let at = [start + indent, y + (title.size[1] - font.height) / 2 + 1];
            p.text(&font, at, &text, area.look.colors[0], &[]);
        }
        top += title.size[1];
    }
    let middle = width - 2 * end.size[0];
    let row = |y, height| Rect::new(x + end.size[0], y, middle, height);
    let tall = bottom - edge.size[1] - top;
    field_of(p, [&fill, &grade], row(top, tall));
    p.stretch(&edge, row(bottom - edge.size[1], edge.size[1]), WHITE);
    let side = height.min(end.size[1]);
    let left = Rect::new(x, bottom - side, end.size[0], side);
    p.stretch(&end, left, WHITE);
    let right = left.moved([width - end.size[0], 0]);
    p.flip(&end, right, WHITE, [true, false]);
}
/// A gradient, a plain middle and the gradient upside down.
pub(super) fn field_of(p: &mut Painter, [fill, grade]: [&Image; 2], rect: Rect) {
    let ([x, y], [width, tall]) = (rect.at, rect.size);
    let slope = grade.size[1].min((tall + 1) / 2);
    let row = |y, height| Rect::new(x, y, width, height);
    p.stretch(grade, row(y, slope), WHITE);
    p.stretch(fill, row(y + slope, tall - 2 * slope), WHITE);
    let rest = tall - (tall - 2 * slope).max(0) - slope;
    p.flip(grade, row(y + tall - rest, rest), WHITE, [false, true]);
}
