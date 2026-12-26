//! Sliders, progress bars and the bar that counts votes.
use super::{
    super::{
        methods::{this, Row},
        Sim,
    },
    paint::{Area, Painter, WHITE},
    shell, Rect,
};
use crate::engine::vm::{number::to_float, Vm};

/// Glow around the thumb of a slider.
const GLOW: i32 = 4;

/// Parts of all votes, from 0 to 1.
#[derive(Clone, Copy, Default)]
pub(super) struct Votes {
    yes: f32,
    no: f32,
    pass: f32,
    quorum: f32,
}

impl Vm<Sim> {
    /// Where the thumb of a slider can go, from the left edge.
    fn slider_room(&mut self, id: u32) -> [i32; 2] {
        let width = self.host.rect(id).size[0];
        let look = self.look(id);
        let labels = &*self.host.text(id, "usePlusMinus") == "1";
        let edge = if labels {
            look.text_width("HIGH") + GLOW
        } else {
            GLOW
        };
        // Room for half the thumb at both ends.
        [edge + 4, (width - 2 * (edge + 4)).max(1)]
    }
    pub(super) fn drag_slider(&mut self, id: u32, x: i32) {
        let [start, room] = self.slider_room(id);
        let part = ((x - start) as f32 / room as f32).clamp(0., 1.);
        let [low, high] = self.host.floats::<2>(id, "range");
        let mut value = low + (high - low) * part;
        let [ticks] = self.host.ints::<1>(id, "ticks");
        // Only shift makes it snap.
        if ticks > 2 && self.host.screen.many {
            let step = (high - low) / (ticks + 1) as f32;
            if step != 0. {
                value = low + ((value - low) / step).round() * step;
            }
        }
        self.move_slider(id, value);
    }
    /// The player or a script moves a slider. Its `command` waits until the
    /// player lets go. All sliders write the same variable and none reads it.
    pub(super) fn move_slider(&mut self, id: u32, value: f32) {
        let [low, high] = self.host.floats::<2>(id, "range");
        let value = value.max(low).min(high).to_string();
        self.host.set(id, "value", &value);
        self.set_global("value", value.as_str());
        let code = self.host.text(id, "altCommand");
        if !code.is_empty() {
            self.eval_text(&code);
        }
    }
    fn votes(&mut self, id: u32) -> &mut Votes {
        self.host.screen.votes.entry(id).or_default()
    }
}

pub(super) fn slider(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, look, rect) = (area.id, area.look.clone(), area.rect);
    let active = vm.host.screen.is_active(id);
    let [low, high] = vm.host.floats::<2>(id, "range");
    let value = vm.field_number(id, "value");
    let part = if high == low {
        0.
    } else {
        ((value - low) / (high - low)).clamp(0., 1.)
    };
    let [start, room] = vm.slider_room(id);
    let place = rect.at[0] + start + (room as f32 * part) as i32;
    let middle = rect.at[1] + rect.size[1] / 2;
    let line = Rect::new(rect.at[0] + start - 4, middle, room + 8, 1);
    if !vm.host.is_a(id, "ShellSliderCtrl") {
        let color = look.colors[if active { 0 } else { 2 }];
        p.fill(line, color);
        p.fill(Rect::new(place - 3, rect.at[1], 6, rect.size[1]), color);
        return;
    }
    if &*vm.host.text(id, "usePlusMinus") == "1" {
        if let Some(font) = &look.font {
            let color = look.colors[if active { 0 } else { 2 }];
            let y = middle - font.height / 2;
            p.text(font, [rect.at[0], y], "LOW", color, &[]);
            let right = rect.end()[0] - font.width("HIGH");
            p.text(font, [right, y], "HIGH", color, &[]);
        }
    }
    let field = vm.parts(&format!("{}_horzfield", look.base), 2, 3);
    let thumb = vm.parts(&format!("{}_horzbar", look.base), 4, 3);
    let (Some(field), Some(thumb)) = (field, thumb) else {
        return;
    };
    // The pictures lie on their side: the rows follow each other along it.
    let column = usize::from(!active);
    let row = |i: usize| &*field[2 * i + column];
    let tall = row(0).size[1];
    let track = Rect::new(line.at[0], middle - tall / 2, line.size[0], tall);
    shell::three(p, [row(0), row(1), row(2)], track, WHITE);
    let (over, down) = vm.pointed(id);
    let state = match (active, down, over) {
        (false, ..) => 3,
        (_, true, _) => 1,
        (_, _, true) => 2,
        _ => 0,
    };
    let (left, right) = (&thumb[state], &thumb[8 + state]);
    let wide = left.size[0] + right.size[0];
    let at = [place - wide / 2, middle - left.size[1] / 2];
    p.image(left, at, WHITE);
    p.image(right, [at[0] + left.size[0], at[1]], WHITE);
}

pub(super) fn progress(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let part = to_float(&vm.host.screen.shown(area.id)).clamp(0., 1.) as f32;
    let mut done = area.rect;
    done.size[0] = (done.size[0] as f32 * part) as i32;
    p.fill(done, area.look.fill[0]);
    if area.look.border {
        p.outline(area.rect, area.look.edge[0]);
    }
}

/// Yes grows from the left and no from the right. A decided side pulses.
pub(super) fn vote(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    const HALF: u32 = 250;
    let clock = vm.host.screen.clock % (2 * HALF);
    let pulse = (HALF.abs_diff(clock) * 255 / HALF) as u8;
    let votes = *vm.votes(area.id);
    let long = |part: f32| (area.rect.size[0] as f32 * part.clamp(0., 1.)) as i32;
    let light = |on: bool| if on { pulse } else { 255 };
    let mut no = area.rect;
    no.size[0] = long(votes.no);
    no.at[0] = area.rect.end()[0] - no.size[0];
    p.fill(no, [255, 0, 0, light(votes.no > 1. - votes.pass)]);
    let mut yes = area.rect;
    yes.size[0] = long(votes.yes);
    p.fill(yes, [0, 255, 0, light(votes.yes >= votes.pass)]);
}

/// A strip of three pictures.
pub(super) fn strip(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let base = &area.look.base;
    let parts = ["l", "m", "r"].map(|end| vm.image(&format!("{base}{end}")));
    if let [Some(left), Some(middle), Some(right)] = &parts {
        shell::three(p, [left, middle, right], area.rect, WHITE);
    }
}
macro_rules! votes {
    ($field:ident, $name:literal) => {
        [
            ("GuiVoteCtrl", concat!("set", $name), |vm, a| {
                vm.votes(this(a)).$field = to_float(&a[1]) as f32;
                ().into()
            }),
            ("GuiVoteCtrl", concat!("get", $name), |vm, a| {
                f64::from(vm.votes(this(a)).$field).into()
            }),
        ]
    };
}
pub(super) const VOTES: [[Row; 2]; 4] = [
    votes!(yes, "YesValue"),
    votes!(no, "NoValue"),
    votes!(pass, "PassValue"),
    votes!(quorum, "QuorumValue"),
];
