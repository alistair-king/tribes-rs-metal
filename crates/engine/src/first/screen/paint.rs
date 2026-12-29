//! Drawing the controls as the original does, pixel by pixel.
use super::{
    art::{Art, Font, Sprite},
    input,
    lists::{self, EDGE, LINE},
    map, markup, server_info, servers,
    settings::{self, ITEM, KEY},
    shop, Rect, BUTTON, MASTERS,
};
use crate::{
    draw::{mode, Blend, Draw, Feed, Vertex},
    first::{keys, local::Aim, world::World},
    vm::{to_bytes, Vm},
};
use std::rc::Rc;

pub(super) const PALETTE: &str = "Shell.ppl";
/// Colours of frames, from the outside in. The second row is for controls that
/// can't be used.
const FRAME: [[u32; 4]; 2] = [[240, 239, 238, 237], [236, 235, 234, 233]];
const SCROLL_FRAME: [[u32; 4]; 2] = [[240, 239, 238, 241], [236, 235, 234, 236]];
/// Behind dialogs, behind the selected line of a list and behind others.
const DIALOG: u32 = 244;
const CHOSEN: u32 = 254;
const OVER_LINE: u32 = 240;
const USUAL_LINE: u32 = 241;
/// Between the outer and the inner line of a scroll box.
const INNER: u32 = 244;
/// Fonts by the numbers that the program has for them.
const SHADOW: u32 = 150_173;
const TITLE: [u32; 2] = [150_121, 150_131];
const COMBO: [u32; 2] = [150_114, 150_134];
const COMBO_SHADOW: u32 = 150_172;
const LIST: [&str; 3] = [
    "sf_orange214_10.pft",
    "sf_white_10.pft",
    "sf_grey100_10b.pft",
];
const POPUP: [&str; 3] = ["sf_orange214_10.pft", "sf_white_10.pft", "sf_black_10.pft"];
pub(super) const FORMATTED: [&str; 3] = [
    "sf_orange214_10.pft",
    "sf_orange255_10.pft",
    "sf_white_9b.pft",
];
/// The pictures around a page.
const BORDER: u32 = 170_018;
const SLIDER: &str = "ShellSliderCtrl.pba";
const METER: &str = "sf_white_10.pft";
const WHITE: [u8; 4] = [255; 4];

pub(super) struct Painter<'a> {
    pub vm: &'a mut Vm<World>,
    pub art: &'a mut Art,
    pub feed: &'a mut Feed,
    /// Pixels of the window for each one of the screen.
    scale: f32,
    pub clip: Rect,
    /// A dialog hides the page that is being drawn.
    is_behind: bool,
    /// Where the player looks at the mission from.
    pub aim: Option<Aim>,
    windows: Vec<Window>,
}
/// A part of a page that shows something of the mission or a shape.
pub(in crate::first) struct Window {
    /// So many draws are behind it.
    pub after: usize,
    /// Left, top, width and height, and what shows of it, in pixels.
    pub area: [f32; 4],
    pub clip: [f32; 4],
    pub scenery: Scenery,
}
pub(in crate::first) enum Scenery {
    /// From above, between two corners.
    Map([[f32; 2]; 2]),
    Model(shop::Model),
    /// What the player sees.
    Camera,
}

/// Draw the page and its dialogs. The system draws the pointer.
pub(in crate::first) fn draw(
    vm: &mut Vm<World>,
    art: &mut Art,
    feed: &mut Feed,
    scale: f32,
    aim: Option<Aim>,
) -> Vec<Window> {
    let pages = vm.host.screens.open.clone();
    let clip = Rect {
        at: [0; 2],
        size: vm.host.screens.size,
    };
    let palette = pages.iter().flat_map(|page| vm.host.family(*page));
    let mut palette = palette.map(|id| vm.host.screens.at(id).number("palette"));
    let palette = palette.find(|number| *number != 0);
    let palette = palette.and_then(|number| vm.numbered_text(number).cloned());
    // In a match the mission has the colours.
    let has_world = super::shows_world(&vm.host);
    let mission = vm.host.all(&["SimPalette"]).next();
    let mission = mission.filter(|_| super::needs_world(&vm.host));
    let mission = mission.map(|id| vm.host.text(id, "fileName").into());
    let palette = mission.or(palette).unwrap_or_else(|| PALETTE.into());
    art.set_palette(&vm.files, feed, &palette);
    let mut painter = Painter {
        vm,
        art,
        feed,
        scale,
        clip,
        is_behind: false,
        aim,
        windows: Vec::new(),
    };
    for (i, page) in pages.iter().enumerate() {
        // The scores are above the mission, not instead of it.
        painter.is_behind = i + 1 < pages.len() && !(i == 0 && has_world);
        painter.control(*page);
    }
    painter.unfolded();
    painter.diagnostics();
    painter.windows
}

impl Painter<'_> {
    /// What the menu of the system switched on.
    fn diagnostics(&mut self) {
        let meter = &self.vm.host.screens.meter;
        let rate = (meter.shows_rate).then(|| format!("{:.0} FPS", meter.rate));
        let rows = meter.table.clone();
        let Some(font) = self
            .font(METER)
            .filter(|_| rate.is_some() || !rows.is_empty())
        else {
            return;
        };
        let line = font.height + 3;
        let [wide, _] = self.clip.size;
        if let Some(text) = rate {
            let size = [font.width(&text) + 8, line];
            // Below the compass, and the chat has the middle.
            let at = [wide - size[0] - 4, 100 - line - 2];
            self.shade(Rect { at, size });
            self.text(Some(&font), [at[0] + 4, at[1] + 1], &text);
        }
        // The numbers end at the second and third of these.
        let ends = [4, 144, 200];
        let size = [ends[2] + 4, line * rows.len() as i32];
        let [left, top] = [wide - size[0] - 4, 100];
        self.shade(Rect {
            at: [left, top],
            size,
        });
        for (row, y) in rows.iter().zip((top + 1..).step_by(line as usize)) {
            for (i, text) in row.iter().enumerate() {
                let start = if i == 0 { 0 } else { font.width(text) };
                self.text(Some(&font), [left + ends[i] - start, y], text);
            }
        }
    }
    fn shade(&mut self, rect: Rect) {
        self.quad(rect, 0, [[0.; 2]; 2], [0, 0, 0, 160]);
    }
    pub(super) fn window(&mut self, area: Rect, scenery: Scenery) {
        let scaled = |rect: Rect| {
            let [x, y] = rect.at;
            let [w, h] = rect.size;
            [x, y, w, h].map(|n| n as f32 * self.scale)
        };
        let clip = self.clip.both(area);
        if clip.size.contains(&0) {
            return;
        }
        let [x, y, w, h] = scaled(clip);
        self.windows.push(Window {
            after: self.feed.draws.len(),
            area: scaled(area),
            clip: [x, y, x + w, y + h],
            scenery,
        });
    }
    pub(super) fn quad(&mut self, rect: Rect, texture: u32, [u, v]: [[f32; 2]; 2], color: [u8; 4]) {
        let clip = self.clip;
        if rect.both(clip).size.contains(&0) {
            return;
        }
        let scaled = |n: i32| n as f32 * self.scale;
        let end = |i: usize| rect.at[i] + rect.size[i];
        let corner = |x: i32, y: i32, uv| Vertex {
            position: [scaled(x), scaled(y), 0.],
            uv,
            color,
            ..Vertex::default()
        };
        let [left, top] = rect.at;
        let [a, b] = [
            corner(left, top, [u[0], v[0]]),
            corner(end(0), top, [u[1], v[0]]),
        ];
        let [c, d] = [
            corner(end(0), end(1), [u[1], v[1]]),
            corner(left, end(1), [u[0], v[1]]),
        ];
        let [x, y] = clip.at;
        let draw = Draw {
            mode: mode::SCREEN | mode::CLAMPED,
            blend: Blend::Alpha,
            texture,
            clip: [x, y, x + clip.size[0], y + clip.size[1]].map(scaled),
            ..Draw::default()
        };
        self.feed.draw_now(&[a, b, c, a, c, d], draw);
    }
    /// A see-through shape without holes or corners that go inwards.
    pub(super) fn shape(&mut self, points: &[[f32; 2]], color: [u8; 4]) {
        let vertex = |at: [f32; 2]| Vertex {
            position: [at[0] * self.scale, at[1] * self.scale, 0.],
            color,
            ..Vertex::default()
        };
        let sides = points.windows(2).skip(1);
        let sides = sides.flat_map(|side| [points[0], side[0], side[1]].map(vertex));
        let vertices: Vec<_> = sides.collect();
        let [x, y] = self.clip.at;
        let clip = [x, y, x + self.clip.size[0], y + self.clip.size[1]];
        let draw = Draw {
            mode: mode::SCREEN | mode::TWO_SIDED,
            blend: Blend::Alpha,
            clip: clip.map(|n| n as f32 * self.scale),
            ..Draw::default()
        };
        self.feed.draw_now(&vertices, draw);
    }
    /// A line one pixel wide between any two places.
    pub(super) fn stroke(&mut self, from: [f32; 2], to: [f32; 2], color: u32) {
        let way = [to[0] - from[0], to[1] - from[1]];
        let long = way[0].hypot(way[1]).max(f32::MIN_POSITIVE);
        let [x, y] = way.map(|n| n / long * 0.5);
        // Both ends count, as with pixels.
        let from = [from[0] + 0.5 - x, from[1] + 0.5 - y];
        let to = [to[0] + 0.5 + x, to[1] + 0.5 + y];
        let corners = [
            [from[0] - y, from[1] + x],
            [to[0] - y, to[1] + x],
            [to[0] + y, to[1] - x],
            [from[0] + y, from[1] - x],
        ];
        let color = self.art.color(color);
        self.shape(&corners, color);
    }
    pub(super) fn fill(&mut self, rect: Rect, color: u32) {
        let color = self.art.color(color);
        self.quad(rect, 0, [[0.; 2]; 2], color);
    }
    /// A line of pixels, with both ends.
    pub(super) fn line(&mut self, from: [i32; 2], to: [i32; 2], color: u32) {
        let size = [0, 1].map(|i| to[i] - from[i] + 1);
        self.fill(Rect { at: from, size }, color);
    }
    pub(super) fn frame(&mut self, from: [i32; 2], to: [i32; 2], color: u32) {
        let ([left, top], [right, bottom]) = (from, to);
        self.line(from, [right, top], color);
        self.line([left, bottom], to, color);
        self.line([left, top + 1], [left, bottom - 1], color);
        self.line([right, top + 1], [right, bottom - 1], color);
    }
    pub(super) fn stretch(&mut self, sprite: Sprite, rect: Rect) {
        self.quad(rect, sprite.texture, [[0., 1.]; 2], WHITE);
    }
    pub(super) fn sprite(&mut self, sprite: Sprite, at: [i32; 2]) {
        let size = sprite.size;
        self.stretch(sprite, Rect { at, size });
    }
    pub(super) fn mirrored(&mut self, sprite: Sprite, at: [i32; 2]) {
        let size = sprite.size;
        let sides = [[1., 0.], [0., 1.]];
        self.quad(Rect { at, size }, sprite.texture, sides, WHITE);
    }
    pub(super) fn picture(&mut self, name: &str) -> Option<Sprite> {
        self.art.picture(&self.vm.files, self.feed, name)
    }
    pub(super) fn list(&mut self, number: u32) -> Rc<[Sprite]> {
        match self.vm.numbered_text(number).cloned() {
            Some(name) => self.art.list(&self.vm.files, self.feed, &name),
            None => Rc::default(),
        }
    }
    pub(super) fn font(&mut self, name: &str) -> Option<Rc<Font>> {
        self.art.font(&self.vm.files, self.feed, name)
    }
    pub(super) fn font_numbered(&mut self, number: u32) -> Option<Rc<Font>> {
        let name = self.vm.numbered_text(number).cloned()?;
        self.font(&name)
    }
    pub(super) fn letters(&mut self, font: &Font, [mut x, y]: [i32; 2], letters: &[u8]) {
        for letter in letters {
            if let Some(glyph) = font.glyph(*letter) {
                let page = font.pages[glyph.page];
                let part = |i: usize| {
                    let from = glyph.at[i] as f32;
                    let whole = page.size[i] as f32;
                    [from / whole, (from + glyph.size[i] as f32) / whole]
                };
                let rect = Rect {
                    at: [x, y + glyph.down],
                    size: glyph.size,
                };
                self.quad(rect, page.texture, [part(0), part(1)], WHITE);
            }
            x += font.step(*letter);
        }
    }
    pub(super) fn text(&mut self, font: Option<&Rc<Font>>, at: [i32; 2], text: &str) {
        if let Some(font) = font {
            self.letters(font, at, &to_bytes(text));
        }
    }

    fn control(&mut self, id: u32) {
        let control = self.vm.host.screens.at(id);
        if !control.is_visible {
            return;
        }
        let area = self.vm.host.area(id);
        let around = self.clip;
        self.clip = around.both(area);
        // Gauges find their own places.
        let is_gauge = control.fields.contains_key("downPart") || control.class == "CenterPrint";
        // A text gets its height when it is first drawn.
        let grows = control.is_formatted() && area.size[1] == 0;
        if self.clip.size.contains(&0) && !is_gauge && !grows && control.class != super::SAY {
            self.clip = around;
            return;
        }
        let (opaque, fill) = (control.number("opaque"), control.number("fill"));
        let (border, color) = (control.number("border"), control.number("borderColor"));
        let class = control.class;
        // These draw their own background.
        let has_own = class.ends_with("ShellBorder")
            || class == "FearGui::FGCommandPanel"
            || map::LISTS.contains(&class);
        if opaque != 0 && !has_own {
            self.fill(area, fill);
        }
        if border != 0 {
            self.frame(area.at, end(area), color);
        }
        if !self.display(id, class, area) {
            self.look(id, class, area);
        }
        let scroll = lists::scroll(&self.vm.host, id);
        if let Some(scroll) = &scroll {
            self.scroll_bar(id, scroll);
            self.clip = self.clip.both(scroll.view);
        }
        for member in self.vm.host.members(Some(id)).to_vec() {
            self.control(member);
        }
        if class == map::PAGE {
            self.page_frame(area);
        }
        self.clip = around;
    }
    /// What the class of a control adds.
    fn look(&mut self, id: u32, class: &str, area: Rect) {
        let control = self.vm.host.screens.at(id);
        match class {
            map::PAGE | map::CAMERA => self.fill(area, 0),
            map::MAP => self.map(),
            map::MENU => self.command_menu(id, area),
            map::PLAYERS | map::TURRETS | map::ITEMS => self.command_list(id, class, area),
            shop::HAS | shop::SELLS => self.items(id, class, area),
            shop::VIEW => self.model(id, area),
            "SimGui::TSControl" if self.is_camera(id) => self.window(area, Scenery::Camera),
            "FearGui::FGCommandPanel" => self.panel_with_corners(area),
            "FearGui::FGCurrentCommand" => self.current_command(id, area),
            "FearGui::FGHCommandObjectivePage" => self.objectives(id, area),
            BUTTON => self.button(id, area),
            "FearGui::MMShellBorder" | "FearGui::FGShellBorder" => self.border(id, area),
            "SimGui::BitmapCtrl" | "FearGui::FGBitmapCtrl" => self.bitmap(id, area),
            "SimGui::AnimateBMA" => self.animation(id, area),
            "FearGui::FGDlgBox" => self.dialog(area),
            "FearGui::FearGuiBox" => self.box_frame(area, FRAME, true),
            "FearGui::FearGuiScrollCtrl" if control.number("border") != 0 => {
                self.scroll_frame(area);
            }
            "SimGui::ProgressCtrl" => self.progress(id, area),
            "SimGui::SimpleText" | "FearGui::FGSimpleText" => {
                self.simple_text(id, area, class.contains("FG"));
            }
            KEY => self.key(id, area),
            ITEM => self.item(id, area),
            MASTERS => self.masters(id, area),
            servers::SERVERS => self.servers(id, area),
            server_info::INFO => self.server_info(id, area),
            _ if control.is_formatted() => self.formatted(id, area),
            _ if control.is_text_list() => self.text_list(id, area),
            _ if control.is_combo() => self.combo(id, area),
            _ if control.is_edit() => self.edit(id, area),
            _ if control.is_slider() => self.slider(id, area),
            _ => {}
        }
    }
    fn is_camera(&self, id: u32) -> bool {
        let world = &self.vm.host;
        let around = world.group(id).and_then(|id| world.screens.get(id));
        around.is_some_and(|around| around.is(map::CAMERA))
    }
    fn is_usable(&self, id: u32) -> bool {
        self.vm.host.screens.at(id).is_active && !self.is_behind
    }
    pub(super) fn is_over(&self, id: u32) -> bool {
        let screens = &self.vm.host.screens;
        screens.over == Some(id) && screens.held.is_none_or(|held| held == id)
    }
    fn button(&mut self, id: u32, area: Rect) {
        let control = self.vm.host.screens.at(id);
        let name = match control.field("pictures") {
            "" => {
                let text = self.vm.numbered_text(control.number("picturesTag"));
                text.cloned().unwrap_or_default()
            }
            name => name.into(),
        };
        let is_on = control.is_on;
        let is_radio = control.number("group") != 0 && control.number("isCheck") != 0;
        let usable = control.is_active;
        let is_over = self.is_over(id) && usable && !self.is_behind;
        let states: &[&str] = if self.is_behind {
            if is_on {
                &["BO", "BD", "NA", "DF"]
            } else {
                &["BD", "NA", "DF"]
            }
        } else if !usable && !is_on {
            &["NA", "BD", "DF"]
        } else if is_radio && is_on && !is_over {
            &["DF"]
        } else if is_on || is_over {
            &["ON", "DF"]
        } else {
            &["DF"]
        };
        let mut states = states.iter();
        let picture = states.find_map(|state| self.picture(&format!("{name}_{state}.bmp")));
        if let Some(picture) = picture {
            self.sprite(picture, area.at);
        }
        if is_radio && is_on {
            let check = if usable { "ON" } else { "NA" };
            if let Some(check) = self.picture(&format!("RAD_CheckX_{check}.bmp")) {
                self.sprite(check, [area.at[0] + 1, area.at[1]]);
            }
        }
    }
    fn border(&mut self, id: u32, area: Rect) {
        let control = self.vm.host.screens.at(id);
        let fill = control.number("fill");
        let is_menu = control.class.contains("::MM");
        let bitmap = control.field("bitmap").to_owned();
        match self.picture(&bitmap) {
            Some(picture) => self.stretch(picture, area),
            None => self.fill(area, fill),
        }
        let parts = self.list(BORDER);
        let [w, h] = area.size;
        if parts.len() < 15 || w < 512 || h < 384 || is_menu && bitmap.is_empty() {
            return;
        }
        let size = |i: usize| parts[i].size;
        let mut put = |part: usize, x: i32, y: i32| {
            self.sprite(parts[part], [area.at[0] + x, area.at[1] + y]);
        };
        let top = 224;
        let (inner, gap) = (top + size(9)[0], 44);
        let right = w - size(13)[0];
        let far = right - gap - size(10)[0];
        put(9, top, 0);
        put(10, far, 0);
        put(13, right, 0);
        put(14, w - size(14)[0], size(13)[1]);
        put(3, w - size(3)[0], h - size(3)[1]);
        put(11, 0, 0);
        put(12, 0, size(11)[1]);
        put(0, 0, h - size(0)[1]);
        put(1, size(0)[0], h - size(1)[1]);
        put(4, w - size(3)[0] - size(4)[0], h - size(4)[1]);
        let mut fit = |part: usize, x: i32, y: i32, size: [i32; 2]| {
            let at = [area.at[0] + x, area.at[1] + y];
            self.stretch(parts[part], Rect { at, size });
        };
        fit(8, inner, 0, [far - inner, size(8)[1]]);
        let y = size(13)[1] + size(14)[1];
        fit(7, w - size(7)[0], y, [size(7)[0], h - y - size(3)[1]]);
        let y = size(11)[1] + size(12)[1];
        fit(6, 0, y, [size(6)[0], h - y - size(0)[1]]);
        let x = size(0)[0] + size(1)[0];
        let wide = w - x - size(4)[0] - size(3)[0];
        fit(5, x, h - size(5)[1], [wide, size(5)[1]]);
    }
    fn bitmap(&mut self, id: u32, area: Rect) {
        let number = self.vm.host.screens.at(id).number("bitmap");
        let name = self.vm.numbered_text(number).cloned();
        if let Some(picture) = name.and_then(|name| self.picture(&name)) {
            self.sprite(picture, area.at);
        }
    }
    fn animation(&mut self, id: u32, area: Rect) {
        let control = self.vm.host.screens.at(id);
        let (number, age) = (control.number("pictures"), control.age);
        let delay = f64::from(f32::from_bits(control.number("delay"))).max(0.01);
        let (is_once, pause) = (control.number("isOnce") != 0, control.number("pause"));
        let pictures = self.list(number);
        if pictures.is_empty() {
            return;
        }
        let last = pictures.len() - 1;
        let step = (age / delay) as usize;
        let step = if is_once {
            step
        } else {
            step % (pictures.len() + pause as usize)
        };
        self.sprite(pictures[step.min(last)], area.at);
    }
    fn dialog(&mut self, area: Rect) {
        self.fill(area, DIALOG);
        let mut part = |name: &str| self.picture(&format!("DLG_{name}.bmp"));
        let parts = [
            part("TopLeft"),
            part("TopEdge"),
            part("LeftEdge"),
            part("BottomLeft"),
            part("BottomEdge"),
        ];
        let [Some(corner), Some(top), Some(side), Some(lower), Some(bottom)] = parts else {
            return;
        };
        let [left, up] = area.at;
        let [right, down] = [left + area.size[0], up + area.size[1]];
        let foot = down - lower.size[1];
        for x in (left + corner.size[0]..right - corner.size[0]).step_by(top.size[0] as usize) {
            self.sprite(top, [x, up]);
        }
        for y in (up + corner.size[1]..foot).step_by(side.size[1] as usize) {
            self.sprite(side, [left, y]);
            self.mirrored(side, [right - side.size[0], y]);
        }
        for x in (left + lower.size[0]..right - lower.size[0]).step_by(bottom.size[0] as usize) {
            self.sprite(bottom, [x, down - bottom.size[1]]);
        }
        self.sprite(corner, area.at);
        self.mirrored(corner, [right - corner.size[0], up]);
        self.sprite(lower, [left, foot]);
        self.mirrored(lower, [right - lower.size[0], foot]);
    }
    /// The green frame of boxes: two lines that leave the corners open.
    fn box_frame(&mut self, area: Rect, colors: [[u32; 4]; 2], has_inner: bool) {
        let [second, outer, dot, inner] = colors[usize::from(self.is_behind)];
        let ([left, top], [right, bottom]) = (area.at, end(area));
        for (y, color) in [(top, outer), (bottom, outer)] {
            self.line([left + 4, y], [right - 4, y], color);
        }
        for (x, color) in [(left, outer), (right, outer)] {
            self.line([x, top + 4], [x, bottom - 4], color);
        }
        for y in [top + 1, bottom - 1] {
            self.line([left + 3, y], [right - 3, y], second);
        }
        for x in [left + 1, right - 1] {
            self.line([x, top + 3], [x, bottom - 3], second);
        }
        for x in [left + 3, right - 3] {
            for y in [top + 1, bottom - 1] {
                self.line([x, y], [x, y], dot);
            }
        }
        for x in [left + 1, right - 1] {
            for y in [top + 3, bottom - 3] {
                self.line([x, y], [x, y], dot);
            }
        }
        if has_inner {
            self.frame([left + 3, top + 3], [right - 3, bottom - 3], inner);
        }
    }
    fn scroll_frame(&mut self, area: Rect) {
        let [_, _, first, second] = SCROLL_FRAME[usize::from(self.is_behind)];
        self.box_frame(area, SCROLL_FRAME, false);
        for (inset, color) in [(3, first), (4, second), (5, INNER)] {
            let to = end(area).map(|n| n - inset);
            self.frame(area.at.map(|n| n + inset), to, color);
        }
    }
    fn scroll_bar(&mut self, id: u32, scroll: &lists::Scroll) {
        let Some(bar) = scroll.bar else {
            return;
        };
        let pictures = self.list(self.vm.host.screens.at(id).number("pictures"));
        if pictures.len() < 0x1f {
            return;
        }
        let thumb = lists::thumb(&self.vm.host, scroll, bar);
        let is_held = self.vm.host.screens.held == Some(id);
        let is_off = thumb.is_none() || self.is_behind;
        let [up, track, down] = if is_off { [0, 0x15, 3] } else { [2, 0x17, 5] };
        let [x, y] = bar.at;
        let foot = y + bar.size[1] - pictures[down].size[1];
        let from = y + pictures[up].size[1];
        self.sprite(pictures[up], bar.at);
        let size = [pictures[track].size[0], foot - from];
        self.stretch(
            pictures[track],
            Rect {
                at: [x, from],
                size,
            },
        );
        self.sprite(pictures[down], [x, foot]);
        if let Some(thumb) = thumb.filter(|_| !is_off) {
            let [head, middle, tail] = if is_held {
                [0x1e, 0x1c, 0x1d]
            } else {
                [0x11, 0xf, 0x10]
            };
            let [head, middle, tail] = [head, middle, tail].map(|i| pictures[i]);
            let long = thumb.size[1] - head.size[1] - tail.size[1];
            self.sprite(head, thumb.at);
            let at = [x, thumb.at[1] + head.size[1]];
            let size = [middle.size[0], long];
            self.stretch(middle, Rect { at, size });
            self.sprite(tail, [x, at[1] + long]);
        }
    }
    fn progress(&mut self, id: u32, area: Rect) {
        let control = self.vm.host.screens.at(id);
        let [start, whole] = ["start", "end"].map(|field| control.number(field) as i32 as f32);
        let (fill, border) = (control.number("fill"), control.number("borderColor"));
        let part = control.position / (whole - start).max(1.);
        let wide = (area.size[0] as f32 * part.clamp(0., 1.)) as i32;
        let size = [wide, area.size[1]];
        self.fill(Rect { at: area.at, size }, fill);
        self.frame(area.at, end(area), border);
    }
    fn simple_text(&mut self, id: u32, area: Rect, has_shadow: bool) {
        let control = self.vm.host.screens.at(id);
        let (text, align) = (control.text.clone(), control.number("align"));
        let down = control.number("down") as i32;
        let font = if self.is_behind {
            "fontDisabled"
        } else {
            "font"
        };
        let font = control.number(font);
        let Some(font) = self.font_numbered(font) else {
            return;
        };
        let width = font.width(&text);
        settings::follow(&mut self.vm.host, id);
        let area = Rect {
            at: self.vm.host.area(id).at,
            ..area
        };
        if align == 0 {
            // Files hold the width of the text they were saved with.
            let known = &mut self.vm.host.screens.at_mut(id).rect.size[0];
            *known = width.max(*known);
        }
        let room = area.size[0] - width;
        let x = area.at[0]
            + match align {
                1 => room,
                2 => room / 2,
                _ => 0,
            };
        let y = area.at[1] + down;
        if has_shadow {
            let shadow = self.font_numbered(SHADOW);
            self.text(shadow.as_ref(), [x, y + 1], &text);
            self.text(Some(&font), [x + 1, y], &text);
        } else {
            self.text(Some(&font), [x, y], &text);
        }
    }
    /// A text with a black one behind it.
    fn shaded(&mut self, font: &Rc<Font>, shadow: &str, [x, y]: [i32; 2], text: &str) {
        let shadow = self.font(shadow);
        self.text(shadow.as_ref(), [x - 1, y + 1], text);
        self.text(Some(font), [x, y], text);
    }
    /// What a button for a key does, and below it the key.
    fn key(&mut self, id: u32, area: Rect) {
        const SHADOW: &str = "sf_black_9b.pft";
        let control = self.vm.host.screens.at(id);
        let title = control.text.clone();
        let key = keys::key_of(&self.vm.host, &settings::wanted(control));
        let usable = self.is_usable(id);
        let waits = self.vm.host.screens.waiting == Some(id);
        let state = match usable {
            false => "NA",
            true if waits || self.is_over(id) => "ON",
            true => "DF",
        };
        let picture = self.picture(&format!("CFG_Controls_{state}.BMP"));
        let [title_font, key_font] = match (usable, &key) {
            (true, Some(_)) => ["sf_white_9b.pft", "sf_yellow200_9b.pft"],
            _ => ["sf_grey100_9b.pft"; 2],
        };
        let fonts = [title_font, key_font].map(|name| self.font(name));
        let (Some(picture), [Some(title_font), Some(key_font)]) = (picture, fonts) else {
            return;
        };
        let middle = |wide: i32| area.at[0] + (area.size[0] - wide) / 2;
        let (y, high) = (area.at[1], title_font.height);
        self.sprite(picture, [middle(picture.size[0]), y + high - 1]);
        let x = middle(title_font.width(&title) + 1);
        self.shaded(&title_font, SHADOW, [x, y], &title);
        let Some(key) = key else { return };
        let (pictures, name) = key.label();
        let pictures = pictures.into_iter();
        let pictures: Vec<_> = pictures.filter_map(|name| self.picture(name)).collect();
        let beside: i32 = pictures.iter().map(|picture| picture.size[0] + 2).sum();
        let mut x = middle(beside + key_font.width(&name) + 1);
        let y = y + high + 1;
        for picture in pictures {
            if usable {
                self.sprite(picture, [x, y + 4]);
            }
            x += picture.size[0] + 2;
        }
        self.shaded(&key_font, SHADOW, [x, y], &name);
    }
    /// A line of the menu at the left. Those inside of another stand further
    /// to the right.
    fn item(&mut self, id: u32, area: Rect) {
        let control = self.vm.host.screens.at(id);
        let (text, is_on) = (control.text.clone(), control.is_on);
        let world = &self.vm.host;
        let is_heading = !world.members(Some(id)).is_empty();
        let around = world.groups(id);
        let around = around.filter(|id| world.screens.get(*id).is_some_and(|c| c.is(ITEM)));
        let depth = around.count() as i32 + 1;
        let font = match () {
            _ if self.is_behind => "sf_grey100_10b.pft",
            _ if is_heading => "sf_orange255_10.pft",
            _ if is_on => "sf_white_10.pft",
            _ => "sf_orange214_10.pft",
        };
        let picture = self.picture("MNU_Expand_DF.BMP");
        let (Some(font), Some(picture)) = (self.font(font), picture) else {
            return;
        };
        let [wide, high] = picture.size;
        let at = [
            area.at[0] + depth * wide,
            area.at[1] + (high - font.height) / 2 - 2,
        ];
        self.shaded(&font, "sf_black_10.pft", at, &text);
    }
    /// Names on the left, addresses beside them.
    fn masters(&mut self, id: u32, area: Rect) {
        let list = &self.vm.host.screens.at(id).list;
        let selected = list.selected;
        let lines: Vec<_> = list.lines.iter().map(|line| line.text.clone()).collect();
        let fonts = LIST.map(|name| self.font(name));
        let names = lines.iter().filter_map(|line| line.split('\t').next());
        let widths = names.filter_map(|name| Some(fonts[0].as_ref()?.width(name)));
        let names = widths.max().unwrap_or(0) + 10;
        for (i, text) in lines.iter().enumerate() {
            let [x, y] = [area.at[0], area.at[1] + i as i32 * LINE];
            let is_on = selected == Some(i);
            if is_on {
                let size = [area.size[0], LINE];
                self.fill(Rect { at: [x, y], size }, CHOSEN);
            }
            let font = fonts[usize::from(is_on)].as_ref();
            let mut x = x + 10;
            for part in text.split('\t') {
                self.text(font, [x, y], part);
                x += names;
            }
        }
    }
    fn formatted(&mut self, id: u32, area: Rect) {
        let text = self.vm.host.screens.at(id).text.clone();
        let text = markup::fill_in(&text, |name| self.vm.global(name));
        let fonts: Vec<_> = FORMATTED
            .iter()
            .filter_map(|name| self.font(name))
            .collect();
        let size = |name: &str| self.picture(name).map_or([0; 2], |picture| picture.size);
        let (pieces, height) = markup::lay_out(&to_bytes(&text), area.size[0], &fonts, size);
        let is_scrolled = lists::around(&self.vm.host, id).is_some();
        let size = &mut self.vm.host.screens.at_mut(id).rect.size;
        let least = if is_scrolled { 0 } else { size[1] };
        size[1] = height.max(least);
        self.pieces(pieces, area.at);
    }
    fn text_list(&mut self, id: u32, area: Rect) {
        let usable = self.is_usable(id);
        let list = &self.vm.host.screens.at(id).list;
        let selected = list.selected;
        let lines: Vec<_> = list.lines.iter().map(|line| line.text.clone()).collect();
        let [usual, chosen, off] = LIST.map(|name| self.font(name));
        for (i, text) in lines.iter().enumerate() {
            let y = area.at[1] + i as i32 * LINE;
            let font = if selected == Some(i) && usable {
                let size = [area.size[0], LINE];
                self.fill(
                    Rect {
                        at: [area.at[0], y],
                        size,
                    },
                    CHOSEN,
                );
                &chosen
            } else if usable {
                &usual
            } else {
                &off
            };
            self.text(font.as_ref(), [area.at[0] + 10, y], text);
        }
    }
    fn combo(&mut self, id: u32, area: Rect) {
        let off = usize::from(!self.is_usable(id));
        let colors = FRAME[off];
        let ([left, top], [right, _]) = (area.at, end(area));
        self.line([left + 4, top], [right - 4, top], colors[1]);
        self.line([left + 3, top + 1], [right - 3, top + 1], colors[0]);
        for x in [left + 3, right - 3] {
            self.line([x, top + 1], [x, top + 1], colors[2]);
        }
        self.lower_frame(area, colors);
        let control = self.vm.host.screens.at(id);
        let (title, text) = (control.field("title").to_owned(), control.text.clone());
        let mut x = left + 9;
        if !title.is_empty() {
            let [shadow, font] = [SHADOW, TITLE[off]].map(|font| self.font_numbered(font));
            self.text(shadow.as_ref(), [x + 1, top + 1], &title);
            self.text(font.as_ref(), [x + 2, top], &title);
            x += font.map_or(0, |font| font.width(&title)) + 6;
        }
        let is_over = self.is_over(id) || self.vm.host.screens.unfolded == Some(id);
        let state = match off {
            0 if is_over => "ON",
            0 => "DF",
            _ => "NA",
        };
        let mut end_of_text = right;
        if let Some(arrow) = self.picture(&format!("POP_Arrow_{state}.bmp")) {
            end_of_text = right - 6 - arrow.size[0];
            self.sprite(arrow, [end_of_text, top + 2]);
        }
        let around = self.clip;
        let size = [end_of_text - left, area.size[1]];
        self.clip = around.both(Rect { at: area.at, size });
        let [shadow, font] = [COMBO_SHADOW, COMBO[off]].map(|font| self.font_numbered(font));
        self.text(shadow.as_ref(), [x, top + 2], &text);
        self.text(font.as_ref(), [x + 1, top + 1], &text);
        self.clip = around;
    }
    fn lower_frame(&mut self, area: Rect, colors: [u32; 4]) {
        let (left, [right, bottom]) = (area.at[0], end(area));
        self.line([left + 3, bottom - 1], [right - 3, bottom - 1], colors[0]);
        self.line([left + 4, bottom], [right - 4, bottom], colors[1]);
        for x in [left + 3, right - 3] {
            self.line([x, bottom - 1], [x, bottom - 1], colors[2]);
        }
    }
    fn edit(&mut self, id: u32, area: Rect) {
        let usable = self.is_usable(id);
        self.lower_frame(area, FRAME[usize::from(!usable)]);
        let screens = &self.vm.host.screens;
        let control = screens.at(id);
        let has_focus = screens.focus == Some(id) && usable;
        let letters = to_bytes(&control.text);
        let [from, to] = input::selection(control, letters.len());
        let cursor = control.chosen[1].min(letters.len());
        // It is there for half a second, and gone for the next.
        let shows_cursor = has_focus && control.age % 1. < 0.5;
        let number = control.number(if usable { "font" } else { "fontDisabled" });
        let Some(font) = self.font_numbered(number) else {
            return;
        };
        let around = self.clip;
        let inner = Rect {
            at: [area.at[0] + 6, area.at[1]],
            size: [area.size[0] - 12, area.size[1] - 3],
        };
        self.clip = around.both(inner);
        // The end with the cursor stays in sight.
        let before = font.width_of(&letters[..cursor]);
        let hidden = (before + 6 - inner.size[0]).max(0) * i32::from(has_focus);
        let x = inner.at[0] + 3 - hidden;
        let y = inner.at[1] + (inner.size[1] - font.height) / 2;
        if has_focus && from < to {
            let left = x + font.width_of(&letters[..from]);
            let size = [font.width_of(&letters[from..to]), font.height + 2];
            self.fill(
                Rect {
                    at: [left, y],
                    size,
                },
                USUAL_LINE,
            );
        }
        self.letters(&font, [x, y], &letters);
        if shows_cursor {
            let x = x + before;
            self.line([x, y], [x, y + font.height], FRAME[0][0]);
        }
        self.clip = around;
    }
    fn slider(&mut self, id: u32, area: Rect) {
        let off = !self.is_usable(id);
        let control = self.vm.host.screens.at(id);
        let [start, range] = control.ends();
        let part = (control.position - start) / if range == 0. { 1. } else { range };
        let pictures = self.art.list(&self.vm.files, self.feed, SLIDER);
        if pictures.len() < 14 {
            return;
        }
        let [left, track, right] = if off { [0, 9, 3] } else { [2, 11, 5] };
        let [left, track, right] = [left, track, right].map(|i| pictures[i]);
        let long = area.size[0] - left.size[0] - right.size[0];
        self.sprite(left, area.at);
        let from = area.at[0] + left.size[0];
        let size = [long, track.size[1]];
        self.stretch(
            track,
            Rect {
                at: [from, area.at[1]],
                size,
            },
        );
        self.sprite(right, [from + long, area.at[1]]);
        if !off {
            let thumb = pictures[7];
            let x = (long - thumb.size[0]) as f32 * part.clamp(0., 1.);
            self.sprite(thumb, [from + x as i32, area.at[1]]);
        }
    }
    /// The open list of a combo box, above everything else.
    fn unfolded(&mut self) {
        let Some(id) = self.vm.host.screens.unfolded else {
            return;
        };
        let rect = lists::unfolded(&self.vm.host, id);
        let control = self.vm.host.screens.at(id);
        let (scrolled, selected) = (control.scrolled, control.list.selected);
        let lines = control.list.lines.iter().map(|line| line.text.clone());
        let lines: Vec<_> = lines.collect();
        let over = lists::line_at(&self.vm.host, id, self.vm.host.screens.pointer);
        self.fill(rect, USUAL_LINE);
        self.frame(rect.at, end(rect), FRAME[0][0]);
        let around = self.clip;
        let inner = Rect {
            at: rect.at.map(|n| n + EDGE),
            size: rect.size.map(|n| n - 2 * EDGE),
        };
        self.clip = around.both(inner);
        let [usual, chosen, shadow] = POPUP.map(|name| self.font(name));
        for (i, text) in lines.iter().enumerate() {
            let [x, y] = [inner.at[0], inner.at[1] + i as i32 * LINE - scrolled];
            if over == Some(i) {
                let size = [inner.size[0], LINE];
                self.fill(Rect { at: [x, y], size }, OVER_LINE);
            }
            let font = if selected == Some(i) { &chosen } else { &usual };
            self.text(shadow.as_ref(), [x + 15 - EDGE, y - 1], text);
            self.text(font.as_ref(), [x + 16 - EDGE, y - 2], text);
        }
        self.clip = around;
    }
}
/// The last pixel of a box.
pub(super) fn end(rect: Rect) -> [i32; 2] {
    [0, 1].map(|i| rect.at[i] + rect.size[i] - 1)
}
