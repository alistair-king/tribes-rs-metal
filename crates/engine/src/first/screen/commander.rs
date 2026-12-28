//! Drawing the page of the commander: the map with everything on it, the
//! lists beside it, the menu with orders and the page of the objectives.
use super::{
    art::Sprite,
    gauges::MENU_LINE,
    lists,
    map::{self, Kind, Mark, Plan},
    markup,
    paint::{end, Painter, Scenery, FORMATTED},
    Rect,
};
use crate::{first::functions::truth, vm::to_bytes};

/// The pictures around the page, the player on the map, what orders look like
/// and the lines between the players of a squad.
const FRAME: u32 = 170_012;
const PLAYER: u32 = 170_017;
const ORDERS: &str = "CmdIconsCtrl.pba";
const SQUADS: u32 = 170_013;
/// Around the logo at the top, and the hole for the button that closes the
/// page.
const TOP: i32 = 224;
const GAP: i32 = 44;
const WHITE: u32 = 0xff;
const YELLOW: u32 = 0xf2;
const PANEL: u32 = 0xf7;
const PANEL_LINE: u32 = 0xf8;
const CHOSEN: u32 = 0xfc;
/// Pixels of the panel's corners that are cut off.
const CUT: f32 = 9.;
/// Pixels around something that is selected.
const AROUND: i32 = 6;
/// The name of something shows if the mouse is so near.
const NAMED: f32 = 8.;
const MARK_FONT: &str = "if_small.pft";
const SMALL_FONT: &str = "sf_white_6.pft";
const CIRCLE: usize = 32;
/// This filter shows something always.
const ALWAYS: u32 = 0x80;
/// Fonts of the lists: usual, muted and out of order.
const LINES: [u32; 3] = [150_151, 150_154, 150_152];
const MENU_FONTS: [&str; 2] = ["sf_Orange255_10.pft", "sf_white_10.pft"];
/// For an angle up to the first number: a picture of the player, and whether
/// it is mirrored across and down.
const TURNS: [(f32, usize, bool, bool); 12] = [
    (12., 0, false, false),
    (32., 1, false, false),
    (52., 2, false, false),
    (76., 3, false, false),
    (96., 2, false, true),
    (116., 1, false, true),
    (140., 0, false, true),
    (160., 1, true, true),
    (180., 2, true, true),
    (204., 3, true, false),
    (224., 2, true, false),
    (244., 1, true, false),
];
const OBJECTIVES: std::ops::Range<i32> = 0..32;

impl Painter<'_> {
    fn is_wanted(&self, setting: &str) -> bool {
        truth(&self.vm.global(&format!("pref::{setting}")))
    }
    /// A list of pictures with holes, by its number.
    fn holed(&mut self, number: u32) -> std::rc::Rc<[Sprite]> {
        match self.vm.numbered_text(number).cloned() {
            Some(name) => self.art.cut_out_list(&self.vm.files, self.feed, &name),
            None => Default::default(),
        }
    }
    /// The metal around the page, above what is on it.
    pub(super) fn page_frame(&mut self, area: Rect) {
        let parts = self.holed(FRAME);
        if parts.len() < 15 {
            return;
        }
        let [w, h] = area.size;
        let size = |i: usize| parts[i].size;
        let (up, down, right) = (size(8)[1], size(6)[1], size(8)[0]);
        let foot = h - size(3)[1];
        let far = w - right - GAP - size(9)[0];
        let mut put = |part: usize, x: i32, y: i32, size: [i32; 2]| {
            let at = [area.at[0] + x, area.at[1] + y];
            self.stretch(parts[part], Rect { at, size });
        };
        put(0, 0, 0, size(0));
        put(1, 0, size(0)[1], size(1));
        let y = size(0)[1] + size(1)[1];
        let low = h - size(2)[1];
        put(12, 0, y, [size(12)[0], low - y]);
        put(2, 0, low, size(2));
        let x = size(2)[0];
        put(3, x, foot, size(3));
        put(4, x + size(3)[0], foot, size(4));
        let from = x + size(3)[0] + size(4)[0];
        let to = w - size(6)[0] - size(5)[0];
        put(13, from, foot, [to - from, size(13)[1]]);
        put(5, to, foot, size(5));
        put(6, w - size(6)[0], h - down, size(6));
        put(10, TOP, 0, size(10));
        let from = TOP + size(10)[0];
        put(11, from, 0, [far - from, size(11)[1]]);
        put(9, far, 0, size(9));
        put(8, w - right, 0, size(8));
        let low = h - down - size(7)[1];
        put(14, w - size(14)[0], up, [size(14)[0], low - up]);
        put(7, w - size(7)[0], low, size(7));
    }
    /// The panel beside the map. The original gives it these five corners.
    pub(super) fn panel_with_corners(&mut self, area: Rect) {
        let [left, top] = area.at.map(|n| n as f32);
        let [right, bottom] = end(area).map(|n| n as f32);
        let corners = [
            [left + CUT, top],
            [right, top],
            [right, bottom],
            [left + CUT, bottom],
            [left, bottom - CUT],
        ];
        let color = self.art.color(PANEL);
        self.shape(&corners, color);
        for (i, from) in corners.iter().enumerate() {
            self.stroke(*from, corners[(i + 1) % corners.len()], PANEL_LINE);
        }
    }

    pub(super) fn map(&mut self) {
        let Some(plan) = map::plan(&self.vm.host) else {
            return;
        };
        self.window(plan.area, Scenery::Map(plan.corners()));
        let marks = map::marks(&self.vm.host);
        let filter = self.vm.global("pref::mapFilter");
        let filter = crate::vm::number::to_int(&filter) | ALWAYS;
        if self.is_wanted("mapSensorRange") {
            self.ranges(plan, &marks);
        }
        self.targets(plan);
        let (players, things): (Vec<_>, Vec<_>) =
            marks.iter().partition(|mark| mark.kind == Kind::Player);
        let own = self.vm.host.local.client();
        let shows = |world: &crate::first::world::World, mark: &Mark| {
            world.number(mark.data, "mapFilter") as u32 & filter != 0
        };
        for mark in &things {
            if shows(&self.vm.host, mark) {
                self.mark(plan, mark);
                self.selection(plan, mark);
            }
        }
        for mark in &things {
            if shows(&self.vm.host, mark) {
                self.mark_name(plan, mark);
            }
        }
        for mark in &players {
            if Some(mark.id) != own && shows(&self.vm.host, mark) {
                self.mark(plan, mark);
                self.selection(plan, mark);
            }
            if mark.is_own {
                self.order(plan, mark);
            }
        }
        for mark in &players {
            if Some(mark.id) != own && shows(&self.vm.host, mark) {
                self.mark_name(plan, mark);
            }
        }
        if let Some(mark) = players.iter().find(|mark| Some(mark.id) == own) {
            self.own_mark(plan, mark);
        }
        if let Some(corner) = self.vm.host.screens.map.corner {
            let at = self.vm.host.screens.pointer;
            let [low, high] = [i32::min, i32::max].map(|of| [0, 1].map(|i| of(corner[i], at[i])));
            self.frame(low, high, WHITE);
        }
    }
    /// How far the sensors of the own team reach.
    fn ranges(&mut self, plan: Plan, marks: &[Mark]) {
        for mark in marks {
            let is_sensor = matches!(mark.kind, Kind::Sensor | Kind::Turret);
            if !is_sensor || !mark.is_own || !mark.works {
                continue;
            }
            let far = self.vm.host.number(mark.data, "range") * plan.pixels;
            let [x, y] = plan.to_window(mark.at);
            let point = |i: usize| {
                let (sin, cos) = (i as f32 / CIRCLE as f32 * std::f32::consts::TAU).sin_cos();
                [x + cos * far, y + sin * far]
            };
            for i in 0..CIRCLE {
                self.stroke(point(i), point(i + 1), YELLOW);
            }
        }
    }
    /// The beacons of the own team that mark something.
    fn targets(&mut self, plan: Plan) {
        let world = &self.vm.host;
        let team = world
            .local
            .client()
            .and_then(|id| world.server.client_by_id(id));
        let Some(team) = team.map(|client| client.team) else {
            return;
        };
        let marked = |id: &u32| {
            let base = world.base(*id);
            base.is_some_and(|base| base.is_target && base.team == team)
        };
        let places = world
            .objects_with_base()
            .filter(marked)
            .map(|id| world.place(id).position);
        for [x, y, _] in places.collect::<Vec<_>>() {
            let at = plan.to_window([x, y]).map(|n| n as i32);
            self.centred("M_X_Target.bmp", at);
        }
    }
    fn mark(&mut self, plan: Plan, mark: &Mark) {
        let icon = self.vm.host.text(mark.data, "mapIcon").to_owned();
        if !icon.is_empty() {
            let color = if mark.is_own { "green" } else { "red" };
            let at = plan.to_window(mark.at).map(|n| n as i32);
            self.centred(&format!("{icon}_{color}.bmp"), at);
        }
    }
    fn selection(&mut self, plan: Plan, mark: &Mark) {
        if self.vm.host.screens.map.selected.contains(&mark.id) {
            let at = plan.to_window(mark.at).map(|n| n as i32);
            let ends = [-AROUND, AROUND].map(|by| at.map(|n| n + by));
            self.frame(ends[0], ends[1], WHITE);
        }
    }
    fn mark_name(&mut self, plan: Plan, mark: &Mark) {
        let [x, y] = plan.to_window(mark.at);
        let screens = &self.vm.host.screens;
        let [dx, dy] = screens.pointer.map(|n| n as f32);
        let is_near = (dx - x).abs() < NAMED && (dy - y).abs() < NAMED;
        if is_near || screens.map.selected.contains(&mark.id) || self.is_wanted("mapNames") {
            let font = self.font(MARK_FONT).or_else(|| self.font(SMALL_FONT));
            self.text(font.as_ref(), [x as i32 + 4, y as i32 - 4], &mark.name);
        }
    }
    /// A line from a player to where the order leads.
    fn order(&mut self, plan: Plan, mark: &Mark) {
        let world = &self.vm.host;
        let client = world.server.client_by_id(mark.id);
        let Some(order) = client.and_then(|client| client.order.as_ref()) else {
            return;
        };
        let place = crate::first::command::place(world, order.point.map(|n| n as f32));
        let color = if order.is_accepted { WHITE } else { YELLOW };
        let icon = usize::try_from(order.icon - 1).ok();
        let to = plan.to_window(place);
        self.stroke(plan.to_window(mark.at), to, color);
        let icons = self.art.cut_out_list(&self.vm.files, self.feed, ORDERS);
        if let Some(icon) = icon.and_then(|icon| icons.get(icon)) {
            let at = [0, 1].map(|i| to[i] as i32 - icon.size[i] / 2);
            self.sprite(*icon, at);
        }
    }
    /// An arrow that points where the player looks.
    fn own_mark(&mut self, plan: Plan, mark: &Mark) {
        let world = &self.vm.host;
        let body = world.server.client_by_id(mark.id).and_then(|it| it.owned);
        let turned = body.and_then(|id| world.base(id));
        let turned = turned.map_or(0., |base| base.rotation[2]) / std::f32::consts::TAU;
        let angle = (1. - turned).rem_euclid(1.) * 256.;
        let turn = TURNS.iter().find(|(most, ..)| angle <= *most);
        let (_, picture, across, down) = *turn.unwrap_or(&TURNS[0]);
        let is_chosen = world.screens.map.selected.contains(&mark.id);
        let pictures = self.holed(PLAYER);
        let Some(picture) = pictures.get(picture + if is_chosen { 4 } else { 0 }) else {
            return;
        };
        let at = plan.to_window(mark.at);
        let at = [0, 1].map(|i| at[i] as i32 - picture.size[i] / 2);
        let side = |is_mirrored| if is_mirrored { [1., 0.] } else { [0., 1.] };
        let rect = Rect {
            at,
            size: picture.size,
        };
        self.quad(rect, picture.texture, [side(across), side(down)], [255; 4]);
    }

    /// Players, or what can be controlled, or other things of the team.
    pub(super) fn command_list(&mut self, id: u32, class: &str, area: Rect) {
        let fonts = LINES.map(|number| self.font_numbered(number));
        let [Some(usual), Some(muted), Some(broken)] = fonts else {
            return;
        };
        let high = usual.height + 2;
        self.vm.host.screens.at_mut(id).list.high = Some(high);
        let squads = self.holed(SQUADS);
        let own = self.vm.host.local.client();
        let lines = map::lines(&self.vm.host, class);
        for (i, (mark, depth)) in lines.iter().enumerate() {
            let harm = ["Low", "Med", "High"][mark.harm];
            let harm = self.picture(&format!("CMD_Damage{harm}.bmp"));
            let world = &self.vm.host;
            let client = world.server.client_by_id(mark.id);
            let is_player = mark.kind == Kind::Player;
            let order = client.and_then(|client| client.order.as_ref());
            let state = match order.map(|order| order.is_accepted) {
                _ if !is_player && mark.works => "ItemActive",
                _ if !is_player => "ItemInactive",
                None => "OrderNone",
                Some(false) => "OrderPending",
                Some(true) => "OrderAck",
            };
            let is_muted = own
                .and_then(|own| world.server.client_by_id(own))
                .is_some_and(|own| own.fields.contains_key(&format!("muted{}", mark.id)));
            let is_chosen = world.screens.map.selected.contains(&mark.id);
            let state = self.picture(&format!("CMD_{state}.bmp"));
            let [mut x, y] = [area.at[0] + 2, area.at[1] + i as i32 * high];
            let icons = [harm, state].into_iter().flatten().collect::<Vec<_>>();
            let wide: i32 = icons.iter().map(|icon| icon.size[0] + 1).sum();
            if is_chosen {
                let at = [x + wide, y];
                let size = [area.size[0] - wide - 2, high];
                self.fill(Rect { at, size }, CHOSEN);
            }
            for icon in icons {
                self.sprite(icon, [x, y + 1]);
                x += icon.size[0] + 1;
            }
            x += 2;
            if is_player && squads.len() >= 12 {
                let step = squads[11].size[0];
                let next = lines[i + 1..].iter().map(|(_, depth)| *depth);
                let has_squad = next.clone().next().is_some_and(|other| other > *depth);
                // Whether another one of the same squad follows.
                let goes_on =
                    |depth: i32| next.clone().find(|other| *other <= depth) == Some(depth);
                for above in (0..*depth).filter(|above| goes_on(*above)) {
                    self.sprite(squads[11], [x + above * step, y]);
                }
                let place = match (i, goes_on(*depth)) {
                    (0, true) => 1,
                    (0, false) => 0,
                    (_, false) => 2,
                    (_, true) => 3,
                };
                let first = if has_squad { 3 } else { -1 };
                if let Some(line) = usize::try_from(first + place)
                    .ok()
                    .and_then(|i| squads.get(i))
                {
                    self.sprite(*line, [x + depth * step, y]);
                }
                x += (depth + 1) * step;
            }
            let font = match () {
                _ if !mark.works => &broken,
                _ if is_muted => &muted,
                _ => &usual,
            };
            self.text(Some(font), [x, y], &mark.name);
        }
    }
    /// The menu with the orders, which keys and the mouse choose from.
    pub(super) fn command_menu(&mut self, id: u32, area: Rect) {
        let world = &self.vm.host;
        let menu = world.object("CommandChatMenu");
        let menu = menu.and_then(|menu| world.local.chat.menus.get(&menu));
        let menu = menu.filter(|menu| menu.is_open());
        let (title, entries) = match menu {
            None => ("Menu inactive".to_owned(), Vec::new()),
            Some(menu) => {
                let title = menu.title().unwrap_or_else(|| "Root Menu:".into());
                let entries = menu.entries().iter();
                let entries = entries.map(|entry| format!("{}: {}", entry.key, entry.text));
                (title, entries.collect())
            }
        };
        let is_over = world.screens.over == Some(id);
        let pointed = (world.screens.pointer[1] - area.at[1]) / MENU_LINE;
        let fonts = MENU_FONTS.map(|name| self.font(name));
        let at = |line: i32| [area.at[0] + 3, area.at[1] + 1 + line * MENU_LINE];
        self.text(fonts[0].as_ref(), at(0), &title);
        for (i, entry) in entries.iter().enumerate() {
            let line = i as i32 + 1;
            let font = &fonts[usize::from(is_over && pointed == line)];
            self.text(font.as_ref(), at(line), entry);
        }
    }
    pub(super) fn current_command(&mut self, id: u32, area: Rect) {
        let text = self.vm.host.screens.at(id).text.clone();
        let font = self.font(MENU_FONTS[1]);
        self.text(font.as_ref(), area.at, &text);
    }
    /// Lines that the scripts wrote for the team of the player.
    pub(super) fn objectives(&mut self, id: u32, area: Rect) {
        let world = &self.vm.host;
        let client = world.local.client();
        let client = client.and_then(|id| world.server.client_by_id(id));
        let lines = client.and_then(|client| world.server.objectives.get(&client.team));
        let lines = lines.into_iter().flat_map(|lines| lines.range(OBJECTIVES));
        let lines: Vec<_> = lines.map(|(_, line)| line.clone()).collect();
        let width = match lists::around(world, id).and_then(|id| lists::scroll(world, id)) {
            Some(scroll) => scroll.view.size[0],
            None => area.size[0],
        };
        let fonts = FORMATTED.iter().filter_map(|name| self.font(name));
        let fonts: Vec<_> = fonts.collect();
        let mut down = 0;
        for line in lines {
            let text = markup::fill_in(&line, |name| self.vm.global(name));
            let size = |name: &str| self.picture(name).map_or([0; 2], |picture| picture.size);
            let (pieces, height) = markup::lay_out(&to_bytes(&text), width, &fonts, size);
            self.pieces(pieces, [area.at[0], area.at[1] + down]);
            down += height;
        }
        self.vm.host.screens.at_mut(id).rect.size[1] = down + 4;
    }
}
