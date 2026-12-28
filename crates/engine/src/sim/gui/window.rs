//! Windows that the player can close, move by the title and resize at the
//! edges, such as the one about a server.
use super::{
    super::Sim,
    paint::{Area, Painter, WHITE},
    Rect,
};
use crate::vm::Vm;

const CLASS: &str = "ShellWindowCtrl";
/// The close button reacts this far inside its picture.
const INSET: i32 = 4;
/// So close to the edge a press resizes.
const EDGE: i32 = 4;
/// Columns of the close button's picture.
const NORMAL: usize = 0;
const DOWN: usize = 1;
const OVER: usize = 2;

#[derive(Clone, Copy, PartialEq)]
enum Hold {
    Close,
    Title,
    /// The right edge, the lower one or both.
    Edges([bool; 2]),
}
/// What the pointer does with a window.
#[derive(Clone, Copy)]
pub(super) struct Grip {
    hold: Hold,
    /// Where the pointer and the window were.
    from: [i32; 2],
    rect: Rect,
}

impl Vm<Sim> {
    pub(super) fn is_window(&self, id: u32) -> bool {
        self.host.is_a(id, CLASS)
    }
    fn window_picture(&self, id: u32, end: &str) -> String {
        format!("{}_{end}", self.host.text(id, "frameBase"))
    }
    fn title_height(&mut self, id: u32) -> i32 {
        let tab = self.parts(&self.window_picture(id, "titletab"), 1, 2);
        tab.map_or(0, |tab| tab[0].size[1])
    }
    /// The picture of the close button, from the corner of the window.
    fn close_button(&mut self, id: u32) -> Option<Rect> {
        if !self.host.is_on(id, "canClose") {
            return None;
        }
        let parts = self.parts(&self.window_picture(id, "close"), 3, 1)?;
        let [width, height] = parts[0].size;
        let x = self.host.rect(id).size[0] - width;
        let y = (self.title_height(id) - height) / 2;
        Some(Rect::new(x, y, width, height))
    }
    fn is_on_close(&mut self, id: u32) -> bool {
        let at = self.inside_of(id);
        let button = self.close_button(id);
        button.is_some_and(|button| button.inset(INSET).holds(at))
    }
    /// The close button makes a sound when the pointer reaches it.
    pub(super) fn point_window(&mut self) {
        let over = self.host.screen.pointed_control();
        let over = over.filter(|id| self.is_window(*id) && self.is_on_close(*id));
        let before = std::mem::replace(&mut self.host.screen.mouse.closes, over);
        if let Some(id) = over.filter(|_| before != over) {
            self.button_sound(id, "soundButtonOver");
        }
    }
    pub(super) fn press_window(&mut self, id: u32, at: [i32; 2]) {
        let rect = self.host.rect(id);
        let hold = if self.is_on_close(id) {
            self.button_sound(id, "soundButtonDown");
            Some(Hold::Close)
        } else if at[1] < self.title_height(id) {
            self.host.is_on(id, "canMove").then_some(Hold::Title)
        } else {
            let corner = self.image(&self.window_picture(id, "corner"));
            let corner = corner.map_or([0; 2], |corner| corner.size);
            let is_near = |i: usize, by: i32| at[i] > rect.size[i] - by;
            let edges = if is_near(0, corner[0]) && is_near(1, corner[1]) {
                [true; 2]
            } else {
                [0, 1].map(|i| is_near(i, EDGE))
            };
            edges.contains(&true).then_some(Hold::Edges(edges))
        };
        let from = self.host.screen.mouse.at;
        self.host.screen.mouse.grip = hold.map(|hold| Grip { hold, from, rect });
    }
    pub(super) fn drag_window(&mut self, id: u32) {
        let (Some(grip), Some(holder)) = (self.host.screen.mouse.grip, self.holder(id)) else {
            return;
        };
        let (Rect { mut at, mut size }, now) = (grip.rect, self.host.screen.mouse.at);
        let room = self.host.rect(holder).size;
        let least = self.host.ints::<2>(id, "minExtent");
        for i in 0..2 {
            let way = now[i] - grip.from[i];
            match grip.hold {
                Hold::Title => at[i] = (at[i] + way).min(room[i] - size[i]).max(0),
                Hold::Edges(edges) if edges[i] => {
                    size[i] = (size[i] + way).min(room[i]).max(least[i]);
                }
                _ => {}
            }
        }
        if grip.hold != Hold::Close && self.host.rect(id) != (Rect { at, size }) {
            self.resize(id, at, size);
        }
    }
    pub(super) fn release_window(&mut self, id: u32) {
        let grip = self.host.screen.mouse.grip.take();
        if grip.is_some_and(|grip| grip.hold == Hold::Close) && self.is_on_close(id) {
            self.command(id, "closeCommand");
        }
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, look) = (area.id, &area.look);
    let ([x, y], [width, height]) = (area.rect.at, area.rect.size);
    let mut top = 0;
    if let Some(tab) = vm.parts(&vm.window_picture(id, "titletab"), 1, 2) {
        let [wide, tall] = tab[0].size;
        let room = width - 2 * wide;
        p.image(&tab[0], [x, y], WHITE);
        p.stretch(&tab[1], Rect::new(x + wide, y, room, tall), WHITE);
        let right = Rect::new(x + width - wide, y, wide, tall);
        p.flip(&tab[0], right, WHITE, [true, false]);
        let text = vm.host.screen.shown(id);
        if let Some(font) = look.font.clone() {
            let clip = p.clip;
            p.clip = clip.within(Rect::new(x + wide, y, room, tall));
            let start = ((room - font.width(&text)) / 2).max(0);
            let at = [x + wide + start, y + (tall - font.height) / 2];
            p.text(&font, at, &text, look.colors[0], &[]);
            p.clip = clip;
        }
        top = tall;
    }
    if let (Some(button), Some(parts)) = (
        vm.close_button(id),
        vm.parts(&vm.window_picture(id, "close"), 3, 1),
    ) {
        let mouse = &vm.host.screen.mouse;
        let held = mouse.grip.is_some_and(|grip| grip.hold == Hold::Close);
        let state = match (mouse.closes == Some(id), held) {
            (true, true) => DOWN,
            (true, false) => OVER,
            _ => NORMAL,
        };
        p.image(&parts[state], button.moved([x, y]).at, WHITE);
    }
    let [border] = vm.host.ints(id, "borderWidth");
    let field = Rect::new(
        x + border,
        y + top,
        width - 2 * border,
        height - top - border,
    );
    let [fill, grade] =
        ["fieldfill", "fieldgrade"].map(|end| vm.image(&format!("{}_{end}", look.base)));
    if let (Some(fill), Some(grade)) = (fill, grade) {
        super::shell::field_of(p, [&fill, &grade], field);
    }
    let corner = vm.image(&vm.window_picture(id, "corner"));
    let [w, h] = corner.as_ref().map_or([0; 2], |corner| corner.size);
    let color = look.edge[0];
    let side = height - top;
    p.fill(Rect::new(x, y + top, border, side), color);
    let right = x + width - border;
    p.fill(Rect::new(right, y + top, border, side - h), color);
    let low = y + height - border;
    p.fill(
        Rect::new(x + border, low, width - border - w, border),
        color,
    );
    if let Some(corner) = corner {
        p.image(&corner, [x + width - w, y + height - h], WHITE);
    }
}
