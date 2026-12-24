//! Controls that show part of something larger, with bars to move it.
use super::{
    super::{
        methods::{this, Row},
        Sim, ROOT,
    },
    paint::{Area, Painter, WHITE},
    shell, Rect,
};
use crate::engine::vm::Vm;

/// How thick a bar and how long a button is, without their glow.
const BAR: i32 = 16;
const GLOW: i32 = 4;
const LEAST_THUMB: i32 = 6;

/// What the player can press. The number is where the thumb was taken.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Part {
    Line(i32),
    Page(i32),
    Thumb(i32),
}
/// One bar, relative to the scroll control.
struct Bar {
    axis: usize,
    /// Both buttons and the track between them.
    rect: Rect,
    /// Start and length of the thumb, if there is something to scroll.
    thumb: Option<[i32; 2]>,
}
struct Plan {
    /// Where the content goes.
    view: Rect,
    bars: Vec<Bar>,
}

impl Vm<Sim> {
    fn is_scroll(&self, id: u32) -> bool {
        self.host.is_a(id, "GuiScrollCtrl")
    }
    fn content_of(&self, scroll: u32) -> Option<u32> {
        let mut members = self.members(scroll).into_iter();
        members.find(|id| self.host.is_a(*id, "GuiScrollContentCtrl"))
    }
    /// The scroll control around a control, if there is one.
    fn scroll_of(&self, id: u32) -> Option<u32> {
        let content = self.holder(id)?;
        let inside = self.host.is_a(content, "GuiScrollContentCtrl");
        self.holder(content)
            .filter(|id| inside && self.is_scroll(*id))
    }
    /// Things put into a scroll control go into its content.
    pub(super) fn wrap_content(&mut self, id: u32, scroll: u32) {
        if !self.is_scroll(scroll) || self.host.is_a(id, "GuiScrollContentCtrl") {
            return;
        }
        let content = self.content_of(scroll).unwrap_or_else(|| {
            let content = self.add_built_in("GuiScrollContentCtrl", "");
            self.host.add_member(ROOT, content);
            self.host.add_member(scroll, content);
            content
        });
        self.host.add_member(content, id);
    }
    /// The box around everything inside.
    fn scrolled_box(&self, scroll: u32) -> Rect {
        let content = self.content_of(scroll);
        let members = content.map(|id| self.members(id)).unwrap_or_default();
        let controls = members
            .into_iter()
            .filter(|id| self.host.is_a(*id, "GuiControl"));
        let boxes = controls.map(|id| self.host.rect(id));
        let whole = boxes.reduce(|a, b| {
            let at = std::array::from_fn(|i| a.at[i].min(b.at[i]));
            let end = |i: usize| a.end()[i].max(b.end()[i]);
            Rect {
                at,
                size: std::array::from_fn(|i| end(i) - at[i]),
            }
        });
        whole.unwrap_or_default()
    }
    fn scroll_plan(&self, scroll: u32) -> Plan {
        let size = self.host.rect(scroll).size;
        let border = if self.host.is_a(scroll, "ShellScrollCtrl") {
            GLOW
        } else {
            1
        };
        let margin = self.host.ints::<2>(scroll, "childMargin");
        let inside = self.scrolled_box(scroll);
        let rule = |name| self.host.text(scroll, name);
        let rules = [rule("hScrollBar"), rule("vScrollBar")];
        let mut on = rules
            .clone()
            .map(|rule| rule.eq_ignore_ascii_case("alwaysOn"));
        let dynamic = rules.map(|rule| rule.eq_ignore_ascii_case("dynamic"));
        // A bar takes room from the other axis, which may then need one too.
        for _ in 0..2 {
            for axis in 0..2 {
                let room = size[axis] - 2 * border - BAR * i32::from(on[1 - axis]);
                on[axis] |= dynamic[axis] && inside.size[axis] > room;
            }
        }
        let room = |axis: usize| size[axis] - 2 * border - BAR * i32::from(on[1 - axis]);
        let view = Rect {
            at: margin.map(|n| n + border),
            size: std::array::from_fn(|i| (room(i) - 2 * margin[i]).max(0)),
        };
        let bar = |axis: usize| {
            let mut rect = Rect::default();
            rect.at[axis] = border;
            rect.at[1 - axis] = size[1 - axis] - border - BAR;
            rect.size[axis] = room(axis);
            rect.size[1 - axis] = BAR;
            let (whole, seen) = (inside.size[axis], view.size[axis]);
            let track = rect.size[axis] - 2 * BAR;
            let thumb = (whole > seen && track > LEAST_THUMB).then(|| {
                let fixed = &*rule("constantThumbHeight") == "1";
                let long = if fixed { 0 } else { track * seen / whole };
                let long = long.max(LEAST_THUMB);
                let part = -inside.at[axis] as f32 / (whole - seen) as f32;
                let start = (track - long) as f32 * part.clamp(0., 1.);
                [border + BAR + start as i32, long]
            });
            Bar { axis, rect, thumb }
        };
        let bars = (0..2).filter(|axis| on[*axis]).map(bar).collect();
        Plan { view, bars }
    }
    /// Fit the content and keep it from leaving a gap.
    pub(super) fn settle(&mut self, scroll: u32) {
        let Some(content) = self.content_of(scroll) else {
            return;
        };
        let view = self.scroll_plan(scroll).view;
        if self.host.rect(content) != view {
            self.resize(content, view.at, view.size);
        }
        let inside = self.scrolled_box(scroll);
        let shift = std::array::from_fn(|i| {
            let gap = view.size[i] - inside.end()[i];
            if inside.at[i] > 0 {
                -inside.at[i]
            } else {
                gap.min(-inside.at[i]).max(0)
            }
        });
        self.shift(scroll, shift);
    }
    fn shift(&mut self, scroll: u32, by: [i32; 2]) {
        let content = self.content_of(scroll).filter(|_| by != [0, 0]);
        for id in content.map(|id| self.members(id)).unwrap_or_default() {
            let at = self.host.rect(id).moved(by).at;
            self.host.set(id, "position", &super::layout::print(at));
        }
    }
    /// A control inside a scroll control changed its size.
    pub(super) fn settle_around(&mut self, id: u32) {
        if self.is_scroll(id) {
            self.settle(id);
        } else if let Some(scroll) = self.scroll_of(id) {
            self.settle(scroll);
        }
    }
    /// The part of the canvas in which a control scrolls.
    pub(super) fn view_of(&self, id: u32) -> Option<Rect> {
        self.scroll_of(id)
            .map(|scroll| self.scroll_plan(scroll).view)
    }
    /// Scroll until a box of the control is in view.
    pub(super) fn reveal(&mut self, id: u32, rect: Rect) {
        let Some(scroll) = self.scroll_of(id) else {
            return;
        };
        let view = self.scroll_plan(scroll).view.size;
        let rect = rect.moved(self.host.rect(id).at);
        let by = std::array::from_fn(|i| {
            let past = rect.end()[i] - view[i];
            if past > 0 {
                -past.min(rect.at[i])
            } else {
                (-rect.at[i]).max(0)
            }
        });
        self.shift(scroll, by);
        self.settle(scroll);
    }
    pub(super) fn is_at_bottom(&self, id: u32) -> bool {
        let Some(scroll) = self.scroll_of(id) else {
            return false;
        };
        self.scrolled_box(scroll).end()[1] <= self.scroll_plan(scroll).view.size[1]
    }
    pub(super) fn show_bottom(&mut self, id: u32) {
        let size = self.host.rect(id).size;
        self.reveal(id, Rect::new(0, size[1], 1, 0));
    }

    /// What the player pressed, relative to the scroll control.
    pub(super) fn grab(&self, scroll: u32, at: [i32; 2]) -> Option<(usize, Part)> {
        self.scroll_plan(scroll).bars.into_iter().find_map(|bar| {
            if !bar.rect.holds(at) {
                return None;
            }
            let (place, axis) = (at[bar.axis], bar.axis);
            let [start, long] = bar.thumb?;
            let part = match place {
                _ if place < bar.rect.at[axis] + BAR => Part::Line(-1),
                _ if place >= bar.rect.end()[axis] - BAR => Part::Line(1),
                _ if place < start => Part::Page(-1),
                _ if place >= start + long => Part::Page(1),
                _ => Part::Thumb(place - start),
            };
            Some((axis, part))
        })
    }
    /// Move by a line or a page.
    pub(super) fn scroll_step(&mut self, scroll: u32, axis: usize, part: Part) {
        let [line] = self.host.ints::<1>(scroll, "defaultLineHeight");
        let line = line.max(1);
        let far = match part {
            Part::Line(n) => n * line,
            Part::Page(n) => n * (self.scroll_plan(scroll).view.size[axis] - line).max(line),
            Part::Thumb(_) => return,
        };
        self.scroll_by(scroll, axis, far);
    }
    fn scroll_by(&mut self, scroll: u32, axis: usize, far: i32) {
        let (inside, view) = (self.scrolled_box(scroll), self.scroll_plan(scroll).view);
        let most = (inside.size[axis] - view.size[axis]).max(0);
        let now = -inside.at[axis];
        let mut by = [0; 2];
        by[axis] = now - (now + far).clamp(0, most);
        self.shift(scroll, by);
    }
    /// The thumb follows the pointer.
    pub(super) fn drag_thumb(&mut self, scroll: u32, axis: usize, taken: i32, at: i32) {
        let plan = self.scroll_plan(scroll);
        let bar = plan.bars.into_iter().find(|bar| bar.axis == axis);
        let Some((rect, [_, long])) = bar.and_then(|bar| Some((bar.rect, bar.thumb?))) else {
            return;
        };
        let room = (rect.size[axis] - 2 * BAR - long).max(1);
        let place = (at - taken - rect.at[axis] - BAR).clamp(0, room);
        let inside = self.scrolled_box(scroll);
        let most = inside.size[axis] - plan.view.size[axis];
        self.scroll_by(scroll, axis, place * most / room + inside.at[axis]);
    }
    /// Turn the wheel over a control. False if nothing there scrolls.
    pub(super) fn wheel(&mut self, over: u32, notches: i32) -> bool {
        let mut id = Some(over);
        while let Some(now) = id {
            if self.is_scroll(now) {
                self.scroll_step(now, 1, Part::Line(-notches));
                return true;
            }
            id = self.holder(now);
        }
        false
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let plan = vm.scroll_plan(area.id);
    if vm.host.is_a(area.id, "ShellScrollCtrl") {
        let mut field = area.rect.inset(GLOW);
        for bar in &plan.bars {
            field.size[1 - bar.axis] -= BAR;
        }
        let base = vm.host.text(area.id, "fieldBase");
        shell::frame(p, vm, &base, field);
    }
    let base = area.look.bitmap.clone();
    let [over, held] = vm.scroll_parts(area.id);
    for bar in plan.bars {
        let axis = bar.axis;
        let side = ["horz", "vert"][axis];
        let mut parts =
            |name: &str, columns, rows| vm.parts(&format!("{base}_{side}{name}"), columns, rows);
        let all = (
            parts("field", 2, 3),
            parts("buttons", 4, 2),
            parts("bar", 4, 3),
        );
        let (Some(field), Some(buttons), Some(thumb)) = all else {
            continue;
        };
        let state = |part: Part| {
            let same = |other: Option<(usize, Part)>| match other {
                Some((i, Part::Thumb(_))) => i == axis && matches!(part, Part::Thumb(_)),
                other => other == Some((axis, part)),
            };
            match () {
                _ if bar.thumb.is_none() => 3,
                _ if same(held) => 1,
                _ if same(over) && held.is_none() => 2,
                _ => 0,
            }
        };
        let rect = bar.rect.moved(area.rect.at);
        // Pieces of a picture that follow each other along the bar.
        let along = |from: i32, long: i32| {
            let mut piece = rect;
            piece.at[axis] += from;
            piece.size[axis] = long;
            piece
        };
        let track = rect.size[axis] - 2 * BAR;
        let ends = [0, 2].map(|row: usize| field[row * 2].size[axis]);
        for (row, from, long) in [
            (0, 0, ends[0]),
            (1, ends[0], track - ends[0] - ends[1]),
            (2, track - ends[1], ends[1]),
        ] {
            let column = usize::from(bar.thumb.is_none());
            p.stretch(&field[row * 2 + column], along(BAR + from, long), WHITE);
        }
        let mut button = |row: usize, from: i32, part| {
            let place = along(from, BAR).inset(-GLOW);
            p.stretch(&buttons[row * 4 + state(part)], place, WHITE);
        };
        button(0, 0, Part::Line(-1));
        button(1, rect.size[axis] - BAR, Part::Line(1));
        if let Some([start, long]) = bar.thumb {
            let column = state(Part::Thumb(0));
            let ends = [0, 2].map(|row: usize| thumb[row * 4].size[axis]);
            let (from, long) = (start - bar.rect.at[axis] - GLOW, long + 2 * GLOW);
            for (row, from, long) in [
                (0, from, ends[0]),
                (1, from + ends[0], long - ends[0] - ends[1]),
                (2, from + long - ends[1], ends[1]),
            ] {
                let mut place = along(from, long);
                place.at[1 - axis] -= GLOW;
                place.size[1 - axis] += 2 * GLOW;
                p.stretch(&thumb[row * 4 + column], place, WHITE);
            }
        }
    }
}

pub(super) const CALLS: &[Row] = &[
    ("GuiScrollCtrl", "scrollToTop", |vm, a| {
        let id = this(a);
        let up = vm.scrolled_box(id).at[1];
        vm.shift(id, [0, -up]);
        ().into()
    }),
    ("GuiScrollCtrl", "scrollToBottom", |vm, a| {
        let id = this(a);
        let far = vm.scrolled_box(id).size[1];
        vm.scroll_by(id, 1, far);
        ().into()
    }),
];
