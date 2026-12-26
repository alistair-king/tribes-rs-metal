//! Where controls are and how they follow the size of what holds them.
use super::Sim;
use crate::engine::vm::{number::to_int, Vm};

/// Left, top, width and height in pixels of the canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub at: [i32; 2],
    pub size: [i32; 2],
}
impl Rect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            at: [x, y],
            size: [width, height],
        }
    }
    pub fn end(&self) -> [i32; 2] {
        [self.at[0] + self.size[0], self.at[1] + self.size[1]]
    }
    pub fn holds(&self, [x, y]: [i32; 2]) -> bool {
        let [right, bottom] = self.end();
        (self.at[0]..right).contains(&x) && (self.at[1]..bottom).contains(&y)
    }
    /// The part that both cover, which may be empty.
    pub fn within(&self, other: Rect) -> Self {
        let at = std::array::from_fn(|i| self.at[i].max(other.at[i]));
        let end = |i: usize| self.end()[i].min(other.end()[i]);
        Self {
            at,
            size: std::array::from_fn(|i| (end(i) - at[i]).max(0)),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.size[0] <= 0 || self.size[1] <= 0
    }
    pub fn inset(&self, by: i32) -> Self {
        Self {
            at: self.at.map(|n| n + by),
            size: self.size.map(|n| n - 2 * by),
        }
    }
    pub fn moved(&self, [x, y]: [i32; 2]) -> Self {
        Self {
            at: [self.at[0] + x, self.at[1] + y],
            size: self.size,
        }
    }
}

pub(super) fn int(text: &str) -> i32 {
    to_int(text) as i32
}
pub(super) fn print([x, y]: [i32; 2]) -> String {
    format!("{x} {y}")
}

impl Sim {
    /// Whole numbers in a field. What is missing is 0.
    pub(super) fn ints<const N: usize>(&self, id: u32, name: &str) -> [i32; N] {
        let text = self.text(id, name);
        let mut words = text.split_ascii_whitespace();
        std::array::from_fn(|_| words.next().map_or(0, int))
    }
    /// Relative to what holds the control.
    pub(super) fn rect(&self, id: u32) -> Rect {
        Rect {
            at: self.ints(id, "position"),
            size: self.ints(id, "extent"),
        }
    }
}

/// One axis of a child, after its parent grew from `old` to `new`.
fn follow(rule: &str, [at, size]: [i32; 2], old: i32, new: i32) -> [i32; 2] {
    match rule {
        "center" => [(new - size) / 2, size],
        "width" | "height" => [at, size + new - old],
        "left" | "top" => [at + new - old, size],
        "relative" if old != 0 => {
            let start = at * new / old;
            [start, (at + size) * new / old - start]
        }
        _ => [at, size],
    }
}

impl Vm<Sim> {
    pub(super) fn resize(&mut self, id: u32, at: [i32; 2], size: [i32; 2]) {
        let least = self.host.ints::<2>(id, "minExtent");
        let size = std::array::from_fn(|i| size[i].max(least[i]));
        let old = self.host.rect(id).size;
        self.host.set(id, "position", &print(at));
        self.host.set(id, "extent", &print(size));
        // Controls that keep to the center move there even if nothing grew.
        for child in self.members(id) {
            if !self.host.is_a(child, "GuiControl") {
                continue;
            }
            let rect = self.host.rect(child);
            let rules = ["horizSizing", "vertSizing"].map(|name| self.host.text(child, name));
            let axis = |i: usize| follow(&rules[i], [rect.at[i], rect.size[i]], old[i], size[i]);
            let [[x, w], [y, h]] = [axis(0), axis(1)];
            if rect != Rect::new(x, y, w, h) {
                self.resize(child, [x, y], [w, h]);
            }
        }
        if old == size {
            return;
        }
        // Text tells its script about its height when it is laid out.
        if !self.host.is_a(id, "GuiMLTextCtrl") {
            self.notify(id, "onResize", &size.map(|n| n.to_string().into()));
        }
        self.settle_around(id);
        self.arrange_list(id);
    }
    pub(super) fn fill_screen(&mut self, id: u32) {
        let size = self.host.screen.size;
        self.resize(id, [0, 0], size);
    }
    /// The window has another size.
    pub(in super::super) fn resize_canvas(&mut self, size: [i32; 2]) {
        if self.host.screen.size != size {
            self.host.screen.size = size;
            for root in self.host.screen.roots() {
                self.fill_screen(root);
            }
        }
    }
    /// Where a control is on the canvas.
    pub(in super::super) fn placed(&self, id: u32) -> Rect {
        let mut rect = self.host.rect(id);
        let mut holder = self.holder(id);
        while let Some(id) = holder {
            rect = rect.moved(self.host.ints(id, "position"));
            holder = self.holder(id);
        }
        rect
    }
}

#[test]
fn children_follow_their_parent() {
    for (rule, expected) in [
        ("right", [10, 20]),
        ("width", [10, 120]),
        ("left", [110, 20]),
        ("center", [90, 20]),
        ("relative", [20, 40]),
    ] {
        assert_eq!(follow(rule, [10, 20], 100, 200), expected, "{rule}");
    }
}
