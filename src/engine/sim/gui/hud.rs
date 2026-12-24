//! The play HUD: gauges, clock, compass, score window and crosshair.
use super::{
    super::{
        connection::CLIENT,
        methods::{this, Row},
        Sim,
    },
    look::Color,
    paint::{Area, Painter},
    Rect,
};
use crate::engine::vm::{number::to_float, Objects, Vm};

/// Lines in the score window.
#[derive(Default)]
pub(super) struct Score {
    /// Pixels from the left.
    columns: Vec<i32>,
    across: bool,
}

/// How much of a control shows, up to 255.
pub(super) fn opacity(vm: &Vm<Sim>, id: u32) -> u8 {
    (vm.field_number(id, "opacity") * 255.) as u8
}
fn float_color(vm: &Vm<Sim>, id: u32, name: &str) -> Color {
    let color = vm.host.floats::<4>(id, name);
    color.map(|n| (n * 255. + 0.5) as u8)
}

impl Vm<Sim> {
    /// What the gauges are about: a player, or what the player sits in.
    fn gauged(&self) -> Option<u32> {
        let control = self.host.control(self.host.find(CLIENT)?)?;
        let seat = self.host.mount(control).map(|(host, _)| host);
        let seat = seat.filter(|id| self.host.is_a(*id, "Vehicle"));
        let object = seat.unwrap_or_else(|| self.host.viewpoint(control));
        Some(object).filter(|id| !self.host.is_a(*id, "Camera"))
    }
}

/// Pictures that stay in the middle of what holds them, and marks that cover it.
pub(super) fn follow_parent(vm: &mut Vm<Sim>, id: u32) {
    if vm.host.is_a(id, "HudNavDisplay") {
        let size = vm.holder(id).map(|holder| vm.host.rect(holder).size);
        if let Some(size) = size.filter(|size| vm.host.rect(id).size != *size) {
            vm.resize(id, [0, 0], size);
        }
        return;
    }
    if !vm.host.is_a(id, "HudBitmapCtrl") || &*vm.host.text(id, "autoCenter") != "1" {
        return;
    }
    let Some(holder) = vm.holder(id) else { return };
    let mut size = vm.host.rect(id).size;
    if &*vm.host.text(id, "autoResize") == "1" {
        let image = vm.image(&vm.host.text(id, "bitmap"));
        size = image.map_or(size, |image| image.size);
    }
    let whole = vm.host.rect(holder).size;
    let at = std::array::from_fn(|i| whole[i] / 2 - (size[i] + 1) / 2);
    if vm.host.rect(id) != (Rect { at, size }) {
        vm.resize(id, at, size);
    }
}

pub(super) fn frame(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let alpha = opacity(vm, area.id);
    let colors = ["fillColor", "frameColor"].map(|name| float_color(vm, area.id, name));
    let [[r, g, b, _], edge] = colors;
    p.fill(area.rect, [r, g, b, alpha]);
    p.outline(area.rect, [edge[0], edge[1], edge[2], alpha]);
}
fn picture(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area, color: Color) {
    let image = vm.image(&vm.host.text(area.id, "bitmap"));
    if let Some(image) = image {
        let sides = ["flipHorizontal", "flipVertical"];
        let sides = sides.map(|name| &*vm.host.text(area.id, name) == "1");
        p.flip(&image, area.rect, color, sides);
    }
}
pub(super) fn bitmap(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    if vm.host.text(area.id, "bitmap").is_empty() {
        return frame(p, vm, area);
    }
    let alpha = opacity(vm, area.id);
    picture(p, vm, area, [255, 255, 255, alpha]);
}
pub(super) fn crosshair(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    if vm.gauged().is_some() && !vm.host.text(area.id, "bitmap").is_empty() {
        bitmap(p, vm, area);
    }
}
pub(super) fn pulsing(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let id = area.id;
    if vm.gauged().is_none() {
        return;
    }
    let [r, g, b, _] = vm.color(id, "color");
    let [rate] = vm.host.ints::<1>(id, "pulseRate");
    let mut part = 1.;
    if &*vm.host.text(id, "pulse") == "1" && rate > 1 {
        let now = vm.host.screen.clock as i32 % rate;
        part = 1. - (now as f32 / (rate / 2) as f32 - 1.).abs();
    }
    let alpha = (vm.field_number(id, "opacity") * part.max(0.) * 255.) as u8;
    let image = vm.image(&vm.host.text(id, "bitmap"));
    if let Some(image) = image {
        p.image(&image, area.rect.at, [r, g, b, alpha]);
    }
}

/// Health below these shares of the whole changes the colour of the bar.
const HURT: f32 = 0.6;
const DYING: f32 = 0.25;

pub(super) fn bar(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let id = area.id;
    let is = |class| vm.host.is_a(id, class);
    let kinds = ["HudDamage", "HudEnergy", "HudHeat", "HudCapacitor"];
    let kind = kinds.into_iter().find(|class| is(class));
    let mut color = float_color(vm, id, "fillColor");
    let mut blinks = false;
    let mut value = vm.field_number(id, "value");
    if let Some(kind) = kind {
        let Some(object) = vm.gauged() else { return };
        let share = |now: f32, most: &str| now / vm.host.data_number(object, most).max(0.01);
        let shape = vm.host.shapes.get(&object);
        let (damage, energy) = shape.map_or((0., 0.), |s| (s.damage, s.energy));
        value = match kind {
            "HudDamage" => 1. - share(damage, "maxDamage"),
            "HudHeat" => vm.host.heat(object),
            "HudCapacitor" => {
                let level = vm.host.capacitor(object).unwrap_or(0.);
                share(level, "maxCapacitorEnergy")
            }
            _ => share(energy, "maxEnergy"),
        };
        if kind == "HudDamage" {
            blinks = value > 0. && value <= DYING;
            if blinks {
                color = [255, 0, 0, 255];
            } else if value < HURT {
                color = [255, 178, 0, 255];
            }
        }
        if kind == "HudHeat" {
            blinks = value > vm.field_number(id, "heatWarning");
        }
    }
    let [x, y, width, height] = vm.host.ints(id, "subRegion");
    let mut size = [width, height];
    let long = usize::from(&*vm.host.text(id, "verticalFill") == "1");
    size[long] = (size[long] as f32 * value.clamp(0., 1.)) as i32;
    if size[long] == 1 {
        size[long] = 2;
    }
    color[3] = opacity(vm, id);
    let [rate] = vm.host.ints::<1>(id, "pulseRate");
    if blinks && rate > 1 {
        let now = vm.host.screen.clock as i32 % rate;
        let part = 1. - (now as f32 / (rate / 2) as f32 - 1.).abs();
        // The original turns the sign of a byte around.
        color[3] = ((f32::from(color[3]) * part) as u8).wrapping_neg();
    }
    let at = [area.rect.at[0] + x, area.rect.at[1] + y];
    p.fill(Rect { at, size }, color);
}

pub(super) fn clock(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let end = vm.host.screen.clocks.get(&area.id).copied().unwrap_or(0);
    let left = end - i64::from(vm.host.time);
    let time = left.abs();
    let (minutes, seconds) = (time / 60_000 % 60, time / 1000 % 60);
    let text = if minutes == 0 && left > 0 {
        format!("{seconds:02}.{:02}", time / 10 % 100)
    } else {
        format!("{minutes:02}:{seconds:02}")
    };
    let Some(font) = area.look.font.clone() else {
        return;
    };
    let [x, y, width, height] = vm.host.ints(area.id, "subRegion");
    let at = [
        area.rect.at[0] + x + ((width - font.width(&text)) / 2).max(0),
        area.rect.at[1] + y + ((height - (font.height - 2)) / 2).max(0),
    ];
    let [r, g, b, _] = area.look.colors[0];
    p.text(&font, at, &text, [r, g, b, opacity(vm, area.id)], &[]);
}

/// Letters for the four directions as seen from the middle, and marks between
/// them. They have the size and distance of the original's.
const COMPASS: [&[[f32; 2]]; 9] = [
    &[[-2., -28.], [-2., -34.], [2., -28.], [2., -34.]],
    &[[34., -3.], [28., -3.], [28., 3.], [34., 3.]],
    &[[31., -3.], [31., 1.]],
    &[
        [2., 28.],
        [-2., 28.],
        [-2., 31.],
        [2., 31.],
        [2., 34.],
        [-2., 34.],
    ],
    &[
        [-34., 3.],
        [-28., 1.5],
        [-32., 0.],
        [-28., -1.5],
        [-34., -3.],
    ],
    &[[24., -24.], [28., -28.]],
    &[[24., 24.], [28., 28.]],
    &[[-24., 24.], [-28., 28.]],
    &[[-24., -24.], [-28., -28.]],
];
const COMPASS_CENTER: [f32; 2] = [40.5, 38.5];

pub(super) fn compass(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let control = vm.host.find(CLIENT).and_then(|id| vm.host.control(id));
    let Some(control) = control else { return };
    let viewer = vm.host.viewpoint(control);
    let ahead = super::super::space::forward(vm.eye(viewer).rotation);
    let (sin, cos) = (-ahead[0]).atan2(ahead[1]).sin_cos();
    let turn = |[x, y]: [f32; 2]| {
        [
            area.rect.at[0] as f32 + COMPASS_CENTER[0] + x * cos - y * sin,
            area.rect.at[1] as f32 + COMPASS_CENTER[1] + x * sin + y * cos,
        ]
    };
    let pairs = COMPASS.iter().flat_map(|path| path.windows(2));
    let lines: Vec<_> = pairs.map(|pair| [turn(pair[0]), turn(pair[1])]).collect();
    let [r, g, b, _] = vm.color(area.id, "textColor");
    p.lines(&lines, [r, g, b, 255]);
}

pub(super) fn score(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, rect) = (area.id, area.rect);
    let ([x, y], [width, height]) = (rect.at, rect.size);
    match vm.parts(&area.look.bitmap.clone(), 1, 3) {
        Some(parts) => {
            let ends = [parts[0].size[0], parts[2].size[0]];
            let middle = width - ends[0] - ends[1];
            p.image(&parts[0], rect.at, [255; 4]);
            let wide = Rect::new(x + ends[0], y, middle, parts[1].size[1]);
            p.stretch(&parts[1], wide, [255; 4]);
            p.image(&parts[2], [x + ends[0] + middle, y], [255; 4]);
        }
        None => frame(p, vm, area),
    }
    let Some(Score { columns, across }) = vm.host.screen.scores.get(&id) else {
        return;
    };
    let [top, bottom] = vm.host.ints::<2>(id, "verticalInset");
    let [left, right] = vm.host.ints::<2>(id, "horizontalInset");
    let edge = area.look.edge[0];
    let [r, g, b, a] = edge;
    let shade = [r, g, b].map(|n| (f32::from(n) * 0.75 + 0.5) as u8);
    for (by, color) in [(1, [shade[0], shade[1], shade[2], a]), (0, edge)] {
        if *across {
            let line = Rect::new(x + left, y + height / 2 + 1 + by, width - left - right, 1);
            p.fill(line, color);
        }
        for column in columns.iter().filter(|c| (1..width - 2).contains(*c)) {
            let line = Rect::new(x + column + by, y + top, 1, height - top - bottom);
            p.fill(line, color);
        }
    }
}

/// Corner marks around the zoomed view, or a picture.
pub(super) fn zoom(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    if !vm.host.text(area.id, "bitmap").is_empty() {
        return bitmap(p, vm, area);
    }
    let ([x, y], [w, h]) = (area.rect.at, area.rect.size);
    for (left, top) in [
        (x, y),
        (x + w - w / 4, y),
        (x, y + h - 1),
        (x + w - w / 4, y + h - 1),
    ] {
        p.fill(Rect::new(left, top, w / 4, 1), area.look.edge[0]);
    }
    for (left, top) in [
        (x, y),
        (x + w - 1, y),
        (x, y + h - h / 4),
        (x + w - 1, y + h - h / 4),
    ] {
        p.fill(Rect::new(left, top, 1, h / 4), area.look.edge[0]);
    }
}
/// A line that points from a help text to its control.
pub(super) fn help_tag(p: &mut Painter, _: &mut Vm<Sim>, area: &Area) {
    let ([x, y], [w, h]) = (area.rect.at, area.rect.size);
    let line = if w > h {
        Rect::new(x, y + h / 2, w, 1)
    } else {
        Rect::new(x + w / 2, y, 1, h)
    };
    p.fill(line, area.look.edge[0]);
}
/// The value of a piece of script, such as `$fps::real`.
pub(super) fn expression(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let code = vm.host.text(area.id, "expression");
    let Some(font) = area.look.font.clone().filter(|_| !code.is_empty()) else {
        return;
    };
    let text = vm.eval_text(&format!("return {code};"));
    p.text(&font, area.rect.at, &text, area.look.colors[0], &[]);
}

pub(super) const CALLS: &[Row] = &[
    ("HudScoreCtrl", "setSeparators", |vm, a| {
        let columns = a[1].split_ascii_whitespace().map(super::layout::int);
        let columns = columns.collect();
        vm.host.screen.scores.entry(this(a)).or_default().columns = columns;
        ().into()
    }),
    ("HudScoreCtrl", "enableHorzSeparator", |vm, a| {
        vm.host.screen.scores.entry(this(a)).or_default().across = true;
        ().into()
    }),
    ("HudScoreCtrl", "disableHorzSeparator", |vm, a| {
        vm.host.screen.scores.entry(this(a)).or_default().across = false;
        ().into()
    }),
    // Minutes to count down from. After that it counts up.
    ("hudClock", "setTime", |vm, a| {
        let length = (to_float(&a[1]) * 60_000.) as i64;
        let end = i64::from(vm.host.time) + length;
        vm.host.screen.clocks.insert(this(a), end);
        ().into()
    }),
    ("hudClock", "getTime", |vm, a| {
        let end = vm.host.screen.clocks.get(&this(a)).copied().unwrap_or(0);
        ((end - i64::from(vm.host.time)) as f64 / 60_000.).into()
    }),
];
