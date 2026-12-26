//! Draws the interface. Each class has a function here or in its own module.
use super::{
    super::Sim,
    art::{Font, Image},
    beacons, chat, edit, hud, lists, log,
    look::{Color, Look},
    map, markers, meters, popup, rich, scroll, shell, slots, tabs, tree, views, Rect,
};
use crate::engine::{
    draw::{mode, Blend, Draw, Feed, Vertex},
    matrix::Vector,
    vm::{number::to_float, to_bytes, Vm},
};
use std::{collections::HashMap, rc::Rc};

pub const WHITE: Color = [255; 4];
/// Tint of a control that does not react.
pub const GREY: Color = [128, 128, 128, 255];
/// Behind numbers that must be readable on anything.
const SHADE: Color = [0, 0, 0, 160];
/// Characters that choose a colour, in the order of the colours.
const CODES: [u8; 10] = [2, 3, 4, 5, 6, 7, 8, 11, 12, 14];
const RESET: u8 = 15;
const PUSH: u8 = 16;
const POP: u8 = 17;

/// Pictures that the renderer already has, by the id of their `Image`.
#[derive(Default)]
pub struct Loaded(HashMap<u32, u32>);

/// Positions by object.
pub type Places = HashMap<u32, Vector>;

/// What a control shows of the world.
#[derive(Clone, Copy)]
pub enum Scenery {
    /// The mission from above, as this command map has it.
    Map(u32),
    /// What the player sees.
    Player,
    /// The model in this control.
    Model(u32),
}
/// A place on the screen for it, which something else fills afterwards.
pub struct Window {
    pub scenery: Scenery,
    /// Left, top, width and height in pixels of the window.
    pub area: [f32; 4],
    /// Left, top, right and bottom.
    pub clip: [f32; 4],
    /// The draws before it.
    pub after: usize,
}
pub struct Painter<'a> {
    windows: Vec<Window>,
    feed: &'a mut Feed,
    loaded: &'a mut Loaded,
    /// Pixels of the window for one of the canvas.
    scale: f32,
    /// Where moving things are drawn, between two ticks.
    places: &'a Places,
    pub clip: Rect,
}
/// The colour that codes in a text change.
pub struct Pen {
    first: Color,
    now: Color,
    kept: Color,
}
impl Pen {
    pub fn new(color: Color) -> Self {
        Self {
            first: color,
            now: color,
            kept: color,
        }
    }
    /// Whether this is a code for a colour.
    fn takes(&mut self, code: u8, colors: &[Color]) -> bool {
        match code {
            RESET => self.now = self.first,
            PUSH => self.kept = self.now,
            POP => self.now = self.kept,
            _ => {
                let i = CODES.iter().position(|c| *c == code);
                if let Some([r, g, b, _]) = i.and_then(|i| colors.get(i)) {
                    self.now = [*r, *g, *b, self.first[3]];
                }
                return i.is_some();
            }
        }
        true
    }
    /// Text that is out of sight still changes the colour.
    pub fn pass(&mut self, codes: &[u8], colors: &[Color]) {
        for code in codes {
            self.takes(*code, colors);
        }
    }
}
/// A control that is being drawn.
pub struct Area {
    pub id: u32,
    pub rect: Rect,
    pub look: Rc<Look>,
}
type Paint = fn(&mut Painter, &mut Vm<Sim>, &Area);

/// The nearest class that has a row draws a control.
const PAINTERS: &[(&str, Paint)] = &[
    ("GuiControl", |p, _, area| p.back(area)),
    ("GuiTextCtrl", text),
    ("GuiButtonCtrl", button),
    ("GuiBitmapCtrl", bitmap),
    ("GuiChunkedBitmapCtrl", bitmap),
    ("GuiConsoleVariableCtrl", hud::expression),
    ("GameTSCtrl", beacons::paint),
    ("GuiDashBoardCtrl", |_, _, _| {}),
    ("HudCtrl", hud::frame),
    ("HudBitmapCtrl", hud::bitmap),
    ("HudPulsingBitmap", hud::pulsing),
    ("HudCrosshair", hud::crosshair),
    ("HudBarBaseCtrl", hud::bar),
    ("HudClock", hud::clock),
    ("HudNavDisplay", markers::paint),
    ("HudCompass", hud::compass),
    ("HudScoreCtrl", hud::score),
    ("HudZoom", hud::zoom),
    ("HudHelpTag", hud::help_tag),
    ("HudWeaponInvBase", slots::paint),
    ("ShellBitmapButton", shell::button),
    ("ShellToggleButton", shell::toggle),
    ("ShellRadioButton", shell::toggle),
    ("ShellPaneCtrl", shell::pane),
    ("ShellFieldCtrl", shell::field),
    ("ShellTabButton", shell::tab),
    ("ShellDlgFrame", shell::pane),
    ("ShellWindowCtrl", shell::pane),
    ("ShellScrollCtrl", scroll::paint),
    ("GuiScrollCtrl", scroll::paint),
    ("ShellTabGroupCtrl", tabs::paint),
    ("ShellTabFrame", tabs::paint_frame),
    ("GuiMLTextCtrl", rich::paint),
    ("GuiConsole", log::paint),
    ("GuiMessageVectorCtrl", chat::paint),
    ("GuiTextEditCtrl", edit::paint),
    ("GuiTextListCtrl", lists::paint),
    ("ShellFancyArray", lists::paint),
    ("GuiPopUpMenuCtrl", popup::paint),
    ("ShellLaunchMenu", popup::paint),
    ("GuiSliderCtrl", meters::slider),
    ("GuiProgressCtrl", meters::progress),
    ("GuiVoteCtrl", meters::vote),
    ("HudHorzCtrl", meters::strip),
    ("HudFancyCtrl", shell::field),
    ("GuiCommanderMap", map::paint),
    ("GuiCommanderTree", tree::paint),
    ("GuiCommanderTV", views::television),
    ("GuiCommanderMapButton", views::button),
    ("GuiCommanderMapCheckbox", views::button),
    ("GuiPlayerView", views::model),
];

/// Draw everything on the canvas.
pub(in super::super) fn paint(
    vm: &mut Vm<Sim>,
    feed: &mut Feed,
    loaded: &mut Loaded,
    scale: f32,
    places: &Places,
) -> Vec<Window> {
    let clip = Rect {
        at: [0, 0],
        size: vm.host.screen.size,
    };
    let mut painter = Painter {
        windows: Vec::new(),
        feed,
        loaded,
        scale,
        places,
        clip,
    };
    for root in vm.host.screen.roots() {
        painter.control(vm, root, [0, 0]);
    }
    popup::paint_open(&mut painter, vm);
    painter.diagnostics(vm);
    painter.windows
}

impl Painter<'_> {
    /// Not a dialog as in the original, because the highest dialog gets the keys.
    fn diagnostics(&mut self, vm: &mut Vm<Sim>) {
        if !vm.host.shows_rate && vm.host.frame_times.is_empty() {
            return;
        }
        let Some(font) = vm.font("univers", 14) else {
            return;
        };
        let line = font.height + 4;
        if vm.host.shows_rate {
            self.rate(vm, &font);
        }
        let rows = &vm.host.frame_times;
        // The numbers end at the second and third of these.
        let ends = [4, 156, 216];
        let size = [ends[2] + 4, line * rows.len() as i32];
        // Between the compass and the weapons of the original interface.
        let at = [self.clip.size[0] - size[0] - 4, 100];
        let [left, top] = at;
        self.fill(Rect { at, size }, SHADE);
        for (row, y) in rows.iter().zip((top + 2..).step_by(line as usize)) {
            for (i, text) in row.iter().enumerate() {
                let start = if i == 0 { 0 } else { font.width(text) };
                self.text(&font, [left + ends[i] - start, y], text, WHITE, &[]);
            }
        }
    }
    fn rate(&mut self, vm: &mut Vm<Sim>, font: &Font) {
        let text = format!("{:.0} FPS", to_float(&vm.global("fps::real")));
        let size = [font.width(&text) + 8, font.height + 4];
        let at = [(self.clip.size[0] - size[0]) / 2, 2];
        self.fill(Rect { at, size }, SHADE);
        self.text(font, at.map(|n| n + 2), &text, WHITE, &[]);
    }
    fn control(&mut self, vm: &mut Vm<Sim>, id: u32, from: [i32; 2]) {
        if vm.host.get(id).is_none() || !vm.host.is_a(id, "GuiControl") {
            return;
        }
        if &*vm.host.text(id, "visible") != "1" {
            return;
        }
        vm.follow_variable(id);
        hud::follow_parent(vm, id);
        if vm.host.is_a(id, "GuiConsole") {
            vm.fit_console(id);
        }
        let rect = vm.host.rect(id).moved(from);
        let clip = self.clip;
        self.clip = clip.within(rect);
        if !self.clip.is_empty() {
            let area = Area {
                id,
                rect,
                look: vm.look(id),
            };
            let class = vm.host.class(id).name.to_ascii_lowercase();
            let row = |class: &str| {
                let mut rows = PAINTERS.iter();
                rows.find(|(name, _)| name.eq_ignore_ascii_case(class))
            };
            let paint = vm.ancestry(&class).find_map(row);
            if let Some((_, paint)) = paint {
                paint(self, vm, &area);
            }
            for child in vm.members(id) {
                self.control(vm, child, rect.at);
            }
        }
        self.clip = clip;
    }

    /// Where a place in the world is on the canvas, if it is ahead.
    pub fn project(&self, [x, y, z]: Vector) -> Option<[f32; 2]> {
        let view = &self.feed.view;
        let [a, b, c, d] = view.camera;
        let row = |i: usize| a[i] * x + b[i] * y + c[i] * z + d[i];
        let ahead = row(3);
        let place =
            |i: usize, side: f32| (side * row(i) / ahead + 1.) / 2. * view.area[i + 2] / self.scale;
        (ahead > 0.1).then(|| [place(0, 1.), place(1, -1.)])
    }
    /// The same, moved to the edge of a box if it is outside or behind.
    pub fn project_inside(&self, at: Vector, rect: Rect) -> [f32; 2] {
        let center: [f32; 2] =
            std::array::from_fn(|i| rect.at[i] as f32 + rect.size[i] as f32 / 2.);
        let half = rect.size.map(|n| n as f32 / 2.);
        let place = self.project(at);
        let way = match place {
            Some(place) => [place[0] - center[0], place[1] - center[1]],
            None => {
                let [a, b, c, d] = self.feed.view.camera;
                let row = |i: usize| a[i] * at[0] + b[i] * at[1] + c[i] * at[2] + d[i];
                // Something exactly behind waits below.
                [row(0) * half[0], (-row(1) * half[1]).max(0.) + 1e-3]
            }
        };
        let over = (way[0].abs() / half[0]).max(way[1].abs() / half[1]);
        if place.is_some() && over <= 1. {
            return [center[0] + way[0], center[1] + way[1]];
        }
        [center[0] + way[0] / over, center[1] + way[1] / over]
    }
    /// Pixels that one metre covers one metre ahead.
    pub fn focal(&self) -> f32 {
        let view = &self.feed.view;
        let [a, b, c, _] = view.camera;
        let wide = [a[0], b[0], c[0]].iter().map(|n| n * n).sum::<f32>().sqrt();
        wide * view.area[2] / 2. / self.scale
    }
    /// The middle of a box, moved to where the object is drawn.
    pub fn shown(&self, vm: &Vm<Sim>, id: u32, low: Vector, high: Vector) -> Vector {
        let now = vm.host.position(id);
        let place = self.places.get(&id).copied().unwrap_or(now);
        std::array::from_fn(|i| (low[i] + high[i]) / 2. + place[i] - now[i])
    }

    pub fn scenery(&mut self, scenery: Scenery, rect: Rect) {
        let pixels = |n: i32| n as f32 * self.scale;
        let ([x, y], [w, h]) = (rect.at.map(pixels), rect.size.map(pixels));
        let ([left, top], [right, bottom]) =
            (self.clip.at.map(pixels), self.clip.end().map(pixels));
        self.windows.push(Window {
            scenery,
            area: [x, y, w, h],
            clip: [left, top, right, bottom],
            after: self.feed.draws.len(),
        });
    }
    /// Triangles with their corners in a picture.
    pub fn mesh(&mut self, image: Option<&Image>, corners: &[([f32; 2], [f32; 2])], color: Color) {
        let texture = image.map_or(0, |image| self.texture(image));
        let corners = corners.iter().map(|([x, y], uv)| Vertex {
            position: [x * self.scale, y * self.scale, 0.],
            uv: *uv,
            color,
            ..Vertex::default()
        });
        self.quads(&corners.collect::<Vec<_>>(), texture);
    }
    /// Triangles from one place to a row of others.
    pub fn fan(&mut self, from: [f32; 2], others: &[[f32; 2]], color: Color) {
        let mut corners = Vec::new();
        for pair in others.windows(2) {
            corners.extend([from, pair[0], pair[1]].map(|at| (at, [0.; 2])));
        }
        self.mesh(None, &corners, color);
    }
    /// A picture that repeats and starts at a part of its size.
    pub fn noise(&mut self, image: &Image, rect: Rect, [u, v]: [f32; 2]) {
        let texture = self.texture(image);
        let part = |i: usize| rect.size[i] as f32 / image.size[i] as f32;
        let quad = self.quad(rect, [u, v, u + part(0), v + part(1)], WHITE);
        self.quads(&quad, texture);
        if let Some(draw) = self.feed.draws.last_mut() {
            draw.mode &= !mode::CLAMPED;
        }
    }
    fn quads(&mut self, quads: &[Vertex], texture: u32) {
        let [left, top] = self.clip.at.map(|n| n as f32 * self.scale);
        let [right, bottom] = self.clip.end().map(|n| n as f32 * self.scale);
        if self.clip.is_empty() || quads.is_empty() {
            return;
        }
        self.feed.draw_now(
            quads,
            Draw {
                mode: mode::SCREEN | mode::CLAMPED,
                blend: Blend::Alpha,
                texture,
                clip: [left, top, right, bottom],
                ..Draw::default()
            },
        );
    }
    /// Two triangles for a box with this part of a picture.
    fn quad(&self, rect: Rect, [u, v, right, bottom]: [f32; 4], color: Color) -> [Vertex; 6] {
        let ([x, y], [w, h]) = (rect.at, rect.end());
        let corner = |x: i32, y: i32, uv| Vertex {
            position: [x as f32 * self.scale, y as f32 * self.scale, 0.],
            uv,
            color,
            ..Vertex::default()
        };
        let [a, b] = [corner(x, y, [u, v]), corner(w, y, [right, v])];
        let [c, d] = [corner(w, h, [right, bottom]), corner(x, h, [u, bottom])];
        [a, b, c, a, c, d]
    }
    pub fn fill(&mut self, rect: Rect, color: Color) {
        if !rect.is_empty() {
            self.quads(&self.quad(rect, [0.; 4], color), 0);
        }
    }
    /// The outline of a box, one pixel wide.
    pub fn outline(&mut self, rect: Rect, color: Color) {
        let ([x, y], [w, h]) = (rect.at, rect.size);
        self.fill(Rect::new(x, y, w, 1), color);
        self.fill(Rect::new(x, y + h - 1, w, 1), color);
        self.fill(Rect::new(x, y + 1, 1, h - 2), color);
        self.fill(Rect::new(x + w - 1, y + 1, 1, h - 2), color);
    }
    /// Straight lines between the centres of pixels, one pixel wide.
    pub fn lines(&mut self, lines: &[[[f32; 2]; 2]], color: Color) {
        let mut quads = Vec::new();
        for [from, to] in lines {
            let along = [to[0] - from[0], to[1] - from[1]];
            let length = along[0].hypot(along[1]).max(1e-3);
            let [x, y] = along.map(|n| n / length * 0.5);
            let corner = |[cx, cy]: [f32; 2], x: f32, y: f32| Vertex {
                position: [(cx + 0.5 + x) * self.scale, (cy + 0.5 + y) * self.scale, 0.],
                color,
                ..Vertex::default()
            };
            let [a, b] = [corner(*from, y - x, -x - y), corner(*to, y + x, y - x)];
            let [c, d] = [corner(*to, x - y, x + y), corner(*from, -x - y, x - y)];
            quads.extend([a, b, c, a, c, d]);
        }
        self.quads(&quads, 0);
    }
    /// A line of any width.
    pub fn line(&mut self, [from, to]: [[f32; 2]; 2], width: f32, color: Color) {
        let along = [to[0] - from[0], to[1] - from[1]];
        let length = along[0].hypot(along[1]).max(1e-3);
        let [x, y] = [-along[1], along[0]].map(|n| n / length * width / 2.);
        let corner = |[a, b]: [f32; 2], side: f32| ([a + x * side, b + y * side], [0.; 2]);
        let [a, b] = [corner(from, -1.), corner(to, -1.)];
        let [c, d] = [corner(to, 1.), corner(from, 1.)];
        self.mesh(None, &[a, b, c, a, c, d], color);
    }
    /// A picture around a place, turned by an angle.
    pub fn turned(&mut self, image: &Image, at: [f32; 2], angle: f32, color: Color) {
        let (sin, cos) = angle.sin_cos();
        let corner = |u: f32, v: f32| {
            let x = (u - 0.5) * image.size[0] as f32;
            let y = (v - 0.5) * image.size[1] as f32;
            (
                [at[0] + x * cos - y * sin, at[1] + x * sin + y * cos],
                [u, v],
            )
        };
        let [a, b] = [corner(0., 0.), corner(1., 0.)];
        let [c, d] = [corner(1., 1.), corner(0., 1.)];
        self.mesh(Some(image), &[a, b, c, a, c, d], color);
    }
    fn texture(&mut self, image: &Image) -> u32 {
        let feed = &mut self.feed;
        *self.loaded.0.entry(image.id).or_insert_with(|| {
            feed.add_picture(crate::engine::draw::Picture {
                width: image.size[0] as u32,
                height: image.size[1] as u32,
                pixels: image.pixels.clone(),
            })
        })
    }
    pub fn stretch(&mut self, image: &Image, rect: Rect, color: Color) {
        self.flip(image, rect, color, [false; 2]);
    }
    /// Stretch a picture, mirrored from side to side or upside down.
    pub fn flip(&mut self, image: &Image, rect: Rect, color: Color, [x, y]: [bool; 2]) {
        if rect.is_empty() {
            return;
        }
        let texture = self.texture(image);
        let side = |flip| if flip { (1., 0.) } else { (0., 1.) };
        let ((left, right), (top, bottom)) = (side(x), side(y));
        self.quads(&self.quad(rect, [left, top, right, bottom], color), texture);
    }
    pub fn image(&mut self, image: &Image, at: [i32; 2], color: Color) {
        self.stretch(
            image,
            Rect {
                at,
                size: image.size,
            },
            color,
        );
    }
    /// Repeat a picture over a box.
    fn tile(&mut self, image: &Image, rect: Rect) {
        self.noise(image, rect, [0.; 2]);
    }
    /// Text from the top left corner. Codes in it choose from `colors`.
    /// Returns where it ends.
    pub fn text(
        &mut self,
        font: &Font,
        [x, y]: [i32; 2],
        text: &str,
        color: Color,
        colors: &[Color],
    ) -> i32 {
        self.codes(font, [x, y], &to_bytes(text), &mut Pen::new(color), colors)
    }
    /// The same for a part of a text. The pen goes on with the next part.
    pub fn codes(
        &mut self,
        font: &Font,
        [x, y]: [i32; 2],
        codes: &[u8],
        pen: &mut Pen,
        colors: &[Color],
    ) -> i32 {
        let texture = self.texture(&font.image);
        let [width, height] = font.image.size.map(|n| n as f32);
        let mut place = x;
        let mut quads = Vec::new();
        for code in codes {
            if pen.takes(*code, colors) {
                continue;
            }
            if let Some(glyph) = font.glyph(*code).filter(|glyph| glyph.size != [0, 0]) {
                let [left, top] = glyph.from.map(|n| n as f32);
                let [w, h] = glyph.size.map(|n| n as f32);
                let part = [
                    left / width,
                    top / height,
                    (left + w) / width,
                    (top + h) / height,
                ];
                let rect = Rect {
                    at: [place + glyph.origin[0], y + font.baseline - glyph.origin[1]],
                    size: glyph.size,
                };
                quads.extend(self.quad(rect, part, pen.now));
            }
            place += font.advance(*code);
        }
        self.quads(&quads, texture);
        place
    }
    /// The background and border that a profile asks for.
    pub fn back(&mut self, area: &Area) {
        if area.look.opaque {
            self.fill(area.rect, area.look.fill[0]);
        }
        if area.look.border {
            self.outline(area.rect, area.look.edge[0]);
        }
    }
}

/// Text at the top of its control. A newline is no line break.
fn text(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let text = vm.host.screen.shown(area.id);
    let Some(font) = area.look.font.clone().filter(|_| !text.is_empty()) else {
        return;
    };
    let ([x, y], [width, _]) = (area.rect.at, area.rect.size);
    let at = [x + area.look.start(width, font.width(&text)), y];
    p.text(&font, at, &text, area.look.colors[0], &area.look.colors);
}
fn button(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (look, id) = (&area.look, area.id);
    let active = vm.host.screen.is_active(id);
    let (over, down) = vm.pointed(id);
    let state = match (active, over || down) {
        (false, _) => 2,
        (true, true) => 1,
        (true, false) => 0,
    };
    if look.opaque {
        p.fill(area.rect, look.fill[state]);
    }
    if look.border {
        p.outline(area.rect, look.edge[state]);
    }
    let text = vm.button_text(id);
    if let Some(font) = look.font.clone().filter(|_| !text.is_empty()) {
        let [width, height] = area.rect.size;
        let push = i32::from(down);
        let at = [
            area.rect.at[0] + look.start(width, font.width(&text)) + push,
            area.rect.at[1] + (height - (font.height - 2)) / 2 - 2 + push,
        ];
        p.text(&font, at, &text, look.colors[state], &look.colors);
    }
}
fn bitmap(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let name = vm.bitmap_name(area.id);
    match vm.image(&name) {
        Some(image) if &*vm.host.text(area.id, "wrap") == "1" => p.tile(&image, area.rect),
        Some(image) => p.stretch(&image, area.rect, WHITE),
        None => p.back(area),
    }
}
