//! What a player sees in front of the mission: gauges, chat, menus of the
//! server, the crosshair and what it points at, and the scores.
use super::{
    art::{Font, Sprite},
    markup::{self, Piece},
    paint::{end, Painter, FORMATTED},
    Rect,
};
use crate::{
    first::{chat, command, local::Aim, ray, sensors, world::World},
    matrix::{self, Vector},
    vm::to_bytes,
};
use std::rc::Rc;

/// The palette for see-through panels, and their colour in it.
const CLEAR: i32 = 1976;
const PANEL: u32 = 254;
/// Colours of the usual palette.
const GREEN: u32 = 0xfc;
const DARK_GREEN: u32 = 0xf8;
const RED: u32 = 0xf3;
const YELLOW: u32 = 0xf2;
const JET: u32 = 0xe7;
const FRAME: u32 = 0xfb;
const CHOSEN: u32 = 0xf1;
/// A gauge this close to the edge of the screen touches it.
const SNAP: i32 = 8;
/// Pixels of a full bar.
const BAR: i32 = 85;
/// Pixels around the text of the chat.
const CHAT_EDGE: i32 = 6;
const CHAT_WIDTH: i32 = 370;
/// Fonts by the kind of a message.
const KINDS: [&str; 5] = [
    "if_w_10b.pft",
    "sf_red_10b.pft",
    "sf_yellow_10b.pft",
    "if_g_10b.pft",
    "sf_red_10b.pft",
];
const SMALL: &str = "if_g_8.pft";
/// Heights of the lines that the mouse can choose.
pub(super) const MENU_LINE: i32 = 13;
const SCORE_LINE: i32 = 15;
/// An order that leads no further than this has no direction.
const ARRIVED: f32 = 2.;
/// The highest number that gauges show.
const MOST: i32 = 999;

/// Lines of the compass around its middle.
const COMPASS: [&[[i32; 2]]; 9] = [
    &[[-2, -18], [-2, -24], [2, -18], [2, -24]],
    &[[18, 2], [18, -2], [24, -2], [24, 2]],
    &[[21, -2], [21, 2]],
    &[[-24, 4], [-18, 2], [-24, 0], [-18, -2], [-24, -4]],
    &[
        [2, 20],
        [1, 19],
        [-1, 19],
        [-2, 20],
        [-2, 21],
        [-1, 22],
        [1, 22],
        [2, 23],
        [2, 24],
        [1, 25],
        [-1, 25],
        [-2, 24],
    ],
    &[[15, -14], [19, -18]],
    &[[15, 14], [19, 18]],
    &[[-14, 14], [-18, 18]],
    &[[-14, -14], [-18, -18]],
];

/// The parts of energy and of health that are left, if the player has a body.
pub(in crate::first) fn levels(world: &World) -> Option<[f32; 2]> {
    let id = world.local.body(world)?;
    let base = world.base(id)?;
    let data = base.data?;
    let energy = base.energy / world.number(data, "maxEnergy").max(1.);
    let health = 1. - base.damage / world.max_damage(data).max(f32::MIN_POSITIVE);
    Some([energy, health].map(|part| part.clamp(0., 1.)))
}
/// Metres from here to where an order wants the player.
pub(in crate::first) fn way(world: &World) -> Option<[f32; 2]> {
    let client = world.server.client_by_id(world.local.client()?)?;
    let order = client.order.as_ref().filter(|order| order.icon != -1)?;
    let to = command::place(world, order.point.map(|n| n as f32));
    let at = world.place(client.owned?).position;
    Some([0, 1].map(|i| to[i] - at[i]))
}
/// One row of the list of weapons.
#[derive(Debug, PartialEq)]
pub(in crate::first) struct Weapon {
    pub icon: String,
    pub is_current: bool,
    /// Nothing for weapons without ammunition.
    pub ammo: Option<i32>,
}
pub(in crate::first) fn weapons(world: &World) -> Vec<Weapon> {
    let gear = world.local.body(world).and_then(|id| world.base(id));
    let Some(gear) = gear.map(|base| &base.gear) else {
        return Vec::new();
    };
    let row = |item: u32| {
        let icon = world.text(item, "hudIcon");
        let is_shown = gear.count(item) > 0 && world.flag(item, "showWeaponBar");
        if icon.is_empty() || !is_shown {
            return None;
        }
        let mounted = gear.mounted.iter().flatten().find(|it| it.item == item);
        let only_active = world.flag(item, "hiliteOnActive");
        let image = world.find_data(world.text(item, "imageType"));
        let ammo = image.map(|image| world.text(image, "ammoType"));
        let ammo = ammo.and_then(|name| world.find_data(name));
        Some(Weapon {
            icon: icon.to_owned(),
            is_current: mounted.is_some_and(|it| !only_active || it.is_triggered),
            ammo: ammo.map(|ammo| gear.count(ammo)),
        })
    };
    world.all_data("ItemData").filter_map(row).collect()
}
/// `h:mm:ss.t` of the time that is left or that went by.
pub(in crate::first) fn clock(seconds: f64) -> String {
    let tenths = (seconds.abs() * 10.) as u64;
    let [hours, minutes, whole] = [tenths / 36_000, tenths / 600 % 60, tenths / 10 % 60];
    format!("{hours:02}:{minutes:02}:{whole:02}.{}", tenths % 10)
}
/// What the crosshair is on.
#[derive(Debug, PartialEq)]
pub(in crate::first) struct Target {
    pub object: u32,
    pub name: Rc<str>,
    pub health: f32,
}
/// A mark over a player, as a direction from the camera.
#[derive(Debug, PartialEq)]
pub(in crate::first) struct Mark {
    pub at: Vector,
    pub is_friend: bool,
}
/// Players that the team sees and whose heads are in sight get marks. What
/// is nearest to the crosshair is the target. `pixels` cover one metre ahead.
pub(in crate::first) fn targets(
    world: &World,
    aim: &Aim,
    pixels: f32,
) -> (Vec<Mark>, Option<Target>) {
    /// Half of the smallest box around a target.
    const LEAST: f32 = 8.;
    let (mut marks, mut nearest) = (Vec::new(), None);
    let Some(own) = world.local.body(world) else {
        return (marks, None);
    };
    let team = world.base(own).map_or(-1, |base| base.team);
    let is_team_game = world.all(&["TeamGroup"]).count() > 1;
    let from = aim.eye.position;
    let to_eye = |at: Vector| {
        let away = std::array::from_fn(|i| at[i] - from[i]);
        matrix::apply(matrix::transpose(aim.eye.rotation), away)
    };
    let is_in_sight = |id: u32, at: Vector| {
        let hit = ray::cast(world, from, at, own);
        hit.is_none_or(|hit| hit.object == id)
    };
    for id in world.objects_with_base() {
        let Some(base) = world.base(id).filter(|_| id != own) else {
            continue;
        };
        let is_player = world.is_a(id, "Player");
        let is_hidden = world.flag(id, "hidden") || base.gear.is_dead() || base.data.is_none();
        let is_known = if is_player {
            base.seen_by & sensors::bit(team) != 0
        } else {
            base.team == team && !world.is_item(id)
        };
        if is_hidden || !is_known {
            continue;
        }
        let bounds = world.bounds(id);
        let mut at: Vector = std::array::from_fn(|i| (bounds[0][i] + bounds[1][i]) * 0.5);
        if is_player {
            /// Metres from the eyes to the mark.
            const ABOVE: f32 = 0.65;
            let feet = world.place(id);
            let body = base.body.as_ref();
            at = body.map_or(at, |body| body.eye(feet, 0.).position);
            at[2] += ABOVE;
        }
        let [x, y, z] = to_eye(at);
        if y <= 0. {
            continue;
        }
        let half = std::array::from_fn::<f32, 3, _>(|i| (bounds[1][i] - bounds[0][i]) * 0.5);
        let half = half.iter().fold(0f32, |most, n| most.max(*n)) / y * pixels;
        let is_under = [x, z]
            .iter()
            .all(|n| (n / y * pixels).abs() <= half.max(LEAST));
        if !(is_player || is_under) || !is_in_sight(id, at) {
            continue;
        }
        if is_player {
            marks.push(Mark {
                at: [x, y, z],
                is_friend: is_team_game && base.team == team,
            });
        }
        if is_under && nearest.is_none_or(|(_, far)| y < far) {
            nearest = Some((id, y));
        }
    }
    let target = nearest.map(|(id, _)| {
        let base = world.base(id).unwrap();
        let owner = world
            .server
            .client_by_id(base.owner)
            .filter(|_| world.is_a(id, "Player"));
        let most = base.data.map_or(1., |data| world.max_damage(data));
        let described = || {
            let data = base.data.map_or("", |data| world.text(data, "description"));
            if base.map_name.is_empty() {
                data.into()
            } else {
                base.map_name.clone()
            }
        };
        Target {
            object: id,
            name: owner.map_or_else(described, |client| client.person.name.clone()),
            health: (1. - base.damage / most.max(f32::MIN_POSITIVE)).clamp(0., 1.),
        }
    });
    (marks, target)
}

/// A row of the scores: its columns with their places, whether it is a
/// heading, and the client that it is about.
#[derive(Debug, PartialEq)]
pub(in crate::first) struct Row {
    pub columns: Vec<(i32, String)>,
    pub is_heading: bool,
    pub client: Option<u32>,
}
pub(in crate::first) fn scores(world: &World, team_name: impl Fn(i32) -> Rc<str>) -> Vec<Row> {
    let server = &world.server;
    // After a tab, a heading has the place of the next column as a letter.
    let heading = |text: &str| {
        let letters = to_bytes(text);
        let mut columns = vec![(0, Vec::new())];
        let mut letters = letters.iter();
        while let Some(letter) = letters.next() {
            match letter {
                b'\t' => {
                    let at = letters.next().map_or(0, |at| i32::from(*at));
                    columns.push((at, Vec::new()));
                }
                letter => columns.last_mut().unwrap().1.push(*letter),
            }
        }
        let text = |(at, letters): (i32, Vec<u8>)| (at, crate::vm::from_bytes(&letters));
        columns.into_iter().map(text).collect::<Vec<_>>()
    };
    let row = |heading: &[(i32, String)], text: String, client| Row {
        columns: text
            .split('\t')
            .zip(heading.iter().map(|(at, _)| *at))
            .map(|(text, at)| (at, text.to_owned()))
            .collect(),
        is_heading: false,
        client,
    };
    let mut rows = Vec::new();
    let [clients_heading, teams_heading] = [0, 1].map(|i| server.headings[i].clone());
    if !teams_heading.is_empty() {
        let heading = heading(&teams_heading);
        let mut teams: Vec<_> = server.scores.iter().collect();
        teams.sort_by_key(|(_, (_, order))| std::cmp::Reverse(*order));
        let teams = teams
            .into_iter()
            .map(|(team, (text, _))| row(&heading, text.replace("%t", &team_name(*team)), None));
        let teams: Vec<_> = teams.collect();
        rows.push(Row {
            columns: heading,
            is_heading: true,
            client: None,
        });
        rows.extend(teams);
    }
    let heading = heading(&clients_heading);
    let mut clients: Vec<_> = server.clients.iter().collect();
    clients.sort_by_key(|client| std::cmp::Reverse(client.score.1));
    let clients = clients.into_iter().map(|client| {
        // Everybody is on this computer, so nothing takes long or gets lost.
        let text = client.score.0.replace("%n", &client.person.name);
        let text = text.replace("%t", &team_name(client.team));
        row(
            &heading,
            text.replace("%p", "0").replace("%l", "0"),
            Some(client.id),
        )
    });
    let clients: Vec<_> = clients.collect();
    rows.push(Row {
        columns: heading,
        is_heading: true,
        client: None,
    });
    rows.extend(clients);
    rows
}
/// The client in the row at a place in the list.
pub(super) fn client_at(world: &World, y: i32) -> Option<u32> {
    let rows = scores(world, |_| "".into());
    rows.get(usize::try_from(y / SCORE_LINE).ok()?)?.client
}
/// The key of the entry at a place in the menu of the server.
pub(super) fn entry_at(world: &World, y: i32) -> Option<char> {
    let menu = &world.local.chat.menus[&chat::open(world)?];
    let line = usize::try_from(y / MENU_LINE).ok()?.checked_sub(1)?;
    Some(menu.entries().get(line)?.key)
}

/// Break a text where words end.
fn wrap<'a>(font: &Font, text: &'a [u8], width: i32) -> Vec<&'a [u8]> {
    let mut lines = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut wide = 0;
        let fits = |letter: &&u8| {
            wide += font.step(**letter);
            wide <= width
        };
        let most = rest.iter().take_while(fits).count().max(1);
        let space = rest[..most].iter().rposition(|letter| *letter == b' ');
        let used = match space {
            Some(space) if most < rest.len() && space > 0 => space + 1,
            _ => most,
        };
        let (line, after) = rest.split_at(used);
        lines.push(line);
        rest = after;
    }
    lines
}

impl Painter<'_> {
    pub(super) fn cut_out(&mut self, name: &str) -> Option<Sprite> {
        self.art.cut_out(&self.vm.files, self.feed, name)
    }
    /// Where a gauge of this size belongs.
    fn gauge(&mut self, id: u32, size: [i32; 2]) -> Rect {
        let screen = self.vm.host.screens.size;
        let control = self.vm.host.screens.at(id);
        let part = ["across", "downPart"].map(|field| f32::from_bits(control.number(field)));
        let at = [0, 1].map(|i| {
            let room = (screen[i] - size[i]).max(0);
            match (part[i] * room as f32) as i32 {
                at if at < SNAP => 0,
                at if at > room - SNAP => room,
                at => at,
            }
        });
        let rect = Rect { at, size };
        self.vm.host.screens.at_mut(id).rect = rect;
        // The place of the last picture may have been another one.
        self.clip = Rect {
            at: [0; 2],
            size: screen,
        };
        rect
    }
    fn panel(&mut self, rect: Rect) {
        let color = self.art.color_in(CLEAR, PANEL);
        self.quad(rect, 0, [[0.; 2]; 2], color);
    }
    /// A line down a side of a panel, with feet that long.
    fn bracket(&mut self, x: i32, [top, bottom]: [i32; 2], feet: i32) {
        let to = feet.signum();
        self.line([x, top], [x, bottom], DARK_GREEN);
        self.line([x + to, top], [x + to, bottom], GREEN);
        let (left, right) = ((x + to).min(x + feet), (x + to).max(x + feet));
        for y in [top, bottom] {
            self.line([left, y], [right, y], GREEN);
        }
    }
    fn bracketed(&mut self, rect: Rect, feet: i32) {
        self.panel(rect);
        let [right, bottom] = end(rect);
        self.bracket(rect.at[0], [rect.at[1], bottom], feet);
        self.bracket(right, [rect.at[1], bottom], -feet);
    }

    /// Draw a gauge, or say that the class is not one.
    pub(super) fn display(&mut self, id: u32, class: &str, area: Rect) -> bool {
        match class {
            "FearGui::HealthHud" | "FearGui::JetPackHud" => {
                self.bar(id, class == "FearGui::HealthHud");
            }
            "FearGui::ClockHud" => self.clock(id),
            "FearGui::CompassHud" => self.compass(id),
            "FearGui::FGHSensorPing" => self.ping(id),
            "FearGui::CurrentWeaponHud" => self.weapons(id),
            "FearGui::Crosshair" => self.crosshair(),
            "FearGui::FearGuiChatDisplay" => self.chat(id),
            "FearGui::FearGuiChat" => self.say(id),
            "CenterPrint" => self.center_text(),
            "FearGui::FearGuiMenu" => self.bracketed(area, 6),
            "FearGui::MenuDisplayCtrl" => self.server_menu(area),
            "FearGui::ScoreListCtrl" => self.scores(id, area),
            _ => return false,
        }
        true
    }
    /// Health or energy.
    fn bar(&mut self, id: u32, is_health: bool) {
        let Some(back) = self.picture("hudtrans.bmp") else {
            return;
        };
        let area = self.gauge(id, back.size.map(|n| n + 3));
        let [x, y] = area.at;
        let rect = Rect {
            at: [x + 1, y + 1],
            size: back.size,
        };
        let rows = if is_health { [0., 1.] } else { [1., 0.] };
        self.quad(rect, back.texture, [[0., 1.], rows], [255; 4]);
        let Some([energy, health]) = levels(&self.vm.host) else {
            return;
        };
        /// Seconds that the icon of a wounded player keeps a colour.
        const BLINK: f64 = 0.512;
        let part = if is_health { health } else { energy };
        let wide = ((part * BAR as f32) as i32).max(i32::from(is_health || part > 0.));
        let color = match wide {
            _ if !is_health => JET,
            57.. => GREEN,
            28.. => YELLOW,
            _ => RED,
        };
        let is_red = part <= 0. || self.vm.host.local.time % (2. * BLINK) >= BLINK;
        let (icon, icon_at, edge, down) = match color {
            JET => ("HJ_Icon_Green", [5, 8], "HJ_End_Green", 11),
            GREEN => ("HH_Icon_Green", [5, 3], "HH_End_Green", 10),
            YELLOW => ("HH_Icon_Green", [5, 3], "HH_End_Yellow", 10),
            _ if is_red => ("HH_Icon_Red", [5, 3], "HH_End_Red", 10),
            _ => ("HH_Icon_Green", [5, 3], "HH_End_Red", 10),
        };
        if let Some(icon) = self.cut_out(&format!("{icon}.bmp")) {
            self.sprite(icon, [x + icon_at[0], y + icon_at[1]]);
        }
        let Some(edge) = self.cut_out(&format!("{edge}.bmp")) else {
            return;
        };
        let at = [x + 37, y + down];
        let [ending, high] = edge.size;
        let around = self.clip;
        self.clip = around.both(Rect {
            at,
            size: [wide, high],
        });
        self.sprite(edge, at);
        let size = [BAR - 1 - 2 * ending, high - 1];
        self.fill(
            Rect {
                at: [at[0] + ending, at[1]],
                size,
            },
            color,
        );
        self.mirrored(edge, [at[0] + BAR - 1 - ending, at[1]]);
        self.clip = around;
    }
    fn clock(&mut self, id: u32) {
        let Some(font) = self.font("if_w_10.pft") else {
            return;
        };
        let size = [font.width("88:88:88.8") + 12, font.height + 6];
        let area = self.gauge(id, size);
        self.bracketed(area, 3);
        let text = clock(self.vm.host.local.timer);
        self.text(Some(&font), [area.at[0] + 6, area.at[1] + 3], &text);
    }
    fn compass(&mut self, id: u32) {
        let Some(back) = self.picture("Compass.bmp") else {
            return;
        };
        let area = self.gauge(id, back.size);
        self.sprite(back, area.at);
        let world = &self.vm.host;
        let steered = world.local.steered(world).and_then(|id| world.base(id));
        let (sin, cos) = steered.map_or(0., |base| base.rotation[2]).sin_cos();
        let middle = area.at.map(|n| n as f32 + 31.5);
        let turned = |[x, y]: [i32; 2]| {
            let [x, y] = [x, y].map(|n| n as f32);
            [middle[0] + x * cos - y * sin, middle[1] + x * sin + y * cos]
        };
        for line in COMPASS {
            for ends in line.windows(2) {
                self.stroke(turned(ends[0]), turned(ends[1]), GREEN);
            }
        }
        let ahead = |far: f32| [middle[0], middle[1] - far];
        self.stroke(ahead(14.), ahead(29.), RED);
        // An order leads somewhere.
        let mut far = "000".to_owned();
        if let Some([east, north]) = way(&self.vm.host) {
            let metres = east.hypot(north);
            if metres > ARRIVED {
                far = format!("{metres:.0}");
                // From straight ahead to the left.
                let angle = (-east).atan2(north) - sin.atan2(cos);
                let (sin, cos) = angle.sin_cos();
                let corner = |[x, y]: [f32; 2]| {
                    [middle[0] + x * cos + y * sin, middle[1] - x * sin + y * cos]
                };
                let color = self.art.color(GREEN);
                self.shape(&[[6., -16.], [-6., -16.], [0., -24.]].map(corner), color);
            }
        }
        if let Some(font) = self.font(SMALL) {
            let at = [
                middle[0] as i32 - font.width(&far) / 2 + 1,
                middle[1] as i32 - font.height / 2 + 3,
            ];
            self.text(Some(&font), at, &far);
        }
    }
    fn ping(&mut self, id: u32) {
        /// Seconds for one of six steps.
        const STEP: f64 = 0.1;
        let area = self.gauge(id, [32, 23]);
        let Some(back) = self.picture("ping.bmp") else {
            return;
        };
        self.sprite(back, area.at);
        let world = &self.vm.host;
        let Some(base) = world.local.body(world).and_then(|id| world.base(id)) else {
            return;
        };
        let name = if base.is_jammed {
            "HP_Supressed.bmp"
        } else if base.seen_by & !sensors::bit(base.team) != 0 {
            match (world.local.time / STEP) as u64 % 6 {
                0 => "HP_PingedLo.bmp",
                1 => "HP_PingedMed.bmp",
                _ => "HP_PingedHi.bmp",
            }
        } else {
            return;
        };
        self.centred(name, [0, 1].map(|i| area.at[i] + area.size[i] / 2));
    }
    pub(super) fn centred(&mut self, name: &str, middle: [i32; 2]) {
        if let Some(picture) = self.cut_out(name) {
            self.sprite(picture, [0, 1].map(|i| middle[i] - picture.size[i] / 2));
        }
    }
    fn weapons(&mut self, id: u32) {
        let rows = weapons(&self.vm.host);
        let Some(off) = self.cut_out("I_weapon_off.bmp") else {
            return;
        };
        let line = off.size[1] + 4;
        let area = self.gauge(id, [off.size[0] + 38, line * rows.len() as i32 + 10]);
        if rows.is_empty() {
            return;
        }
        let [x, y] = area.at;
        let foot = y + area.size[1] - 1;
        let edge = [[2, 8], [8, 2], [24, 2], [30, 8]];
        let upper = edge.map(|[dx, dy]| [x + dx, y + dy]);
        let mut lower = edge.map(|[dx, dy]| [x + dx, foot - dy]);
        lower.reverse();
        let corners: Vec<_> = upper.into_iter().chain(lower).collect();
        let color = self.art.color_in(CLEAR, PANEL);
        self.shape(
            &corners
                .iter()
                .map(|at| at.map(|n| n as f32))
                .collect::<Vec<_>>(),
            color,
        );
        for by in 0..2 {
            self.line([x + 2 + by, y + 8], [x + 2 + by, foot - 8], GREEN);
        }
        let float = |at: [i32; 2]| at.map(|n| n as f32);
        for by in 0..3 {
            self.stroke(
                float([x + 2 + by, y + 8]),
                float([x + 8 + by, y + 2]),
                GREEN,
            );
            self.stroke(
                float([x + 2 + by, foot - 8]),
                float([x + 8 + by, foot - 2]),
                GREEN,
            );
        }
        for y in [y + 2, foot - 2] {
            self.line([x + 8, y], [x + 17, y], GREEN);
        }
        let fonts = [self.font("if_dg_8.pft"), self.font(SMALL)];
        for (i, row) in rows.iter().enumerate() {
            let state = if row.is_current { "on" } else { "off" };
            let [x, y] = [x + 4, y + 7 + i as i32 * line];
            let icon = self.cut_out(&format!("I_{}_{state}.bmp", row.icon));
            self.sprite(icon.unwrap_or(off), [x, y]);
            let x = x + off.size[0] + 4;
            if let Some(shadow) = self.picture("ammoSh.bmp") {
                self.sprite(shadow, [x, y]);
            }
            let Some(font) = &fonts[usize::from(row.is_current)] else {
                continue;
            };
            let wide = font.width("888");
            match row.ammo {
                Some(count) => {
                    let text = count.clamp(0, MOST).to_string();
                    let x = x + 2 + (wide - font.width(&text)) / 2;
                    self.text(
                        Some(font),
                        [x, y + (off.size[1] - font.height) / 2 - 1],
                        &text,
                    );
                }
                None => {
                    if let Some(sign) = self.cut_out(&format!("I_Infinity_{state}.bmp")) {
                        self.sprite(sign, [x + 2, y + 6]);
                    }
                }
            }
        }
    }

    fn crosshair(&mut self) {
        let screen = self.vm.host.screens.size;
        self.clip = Rect {
            at: [0; 2],
            size: screen,
        };
        let world = &self.vm.host;
        let Some(aim) = self
            .aim
            .as_ref()
            .filter(|_| world.local.body(world).is_some())
        else {
            return;
        };
        let middle = screen.map(|n| n / 2);
        let pixels = screen[0] as f32 * 0.5 / aim.wide;
        let has_marks = !self
            .vm
            .global("pref::sensorOn")
            .eq_ignore_ascii_case("FALSE");
        let (marks, target) = targets(world, aim, pixels);
        let zoom = world.local.zoom.shown(world.local.time);
        if has_marks {
            for Mark {
                at: [x, y, z],
                is_friend,
            } in marks
            {
                let at = [
                    middle[0] as f32 + x / y * pixels,
                    middle[1] as f32 - z / y * pixels,
                ];
                let name = if is_friend {
                    "H_Friend.bmp"
                } else {
                    "H_Foe.bmp"
                };
                self.centred(name, at.map(|n| n as i32));
            }
        }
        self.centred("H_Reticle.bmp", middle);
        let Some(font) = self.font(SMALL) else {
            return;
        };
        if let Some(zoom) = zoom {
            let text = format!("ZOOM: {zoom}x");
            let wide = font.width(&text);
            let at = [middle[0] - wide / 2, middle[1] + 30];
            self.bracketed(
                Rect {
                    at: [at[0] - 6, at[1] - 3],
                    size: [wide + 12, font.height + 6],
                },
                3,
            );
            self.text(Some(&font), at, &text);
        }
        if let Some(target) = target.filter(|_| has_marks) {
            /// The bar for the health of the target.
            const SIZE: [i32; 2] = [27, 6];
            /// A shorter bar is red.
            const LITTLE: i32 = 8;
            let at = middle.map(|n| n + 16);
            self.text(Some(&font), at, &target.name);
            let at = [at[0], at[1] + font.height + 4];
            let last = [0, 1].map(|i| at[i] + SIZE[i] - 1);
            self.frame(at, last, FRAME);
            let wide = (target.health * (SIZE[0] - 2) as f32) as i32;
            let color = if wide > LITTLE { GREEN } else { RED };
            self.fill(
                Rect {
                    at: at.map(|n| n + 1),
                    size: [wide, SIZE[1] - 2],
                },
                color,
            );
        }
    }

    fn chat(&mut self, id: u32) {
        let Some(usual) = self.font(KINDS[2]) else {
            return;
        };
        let lines = self.vm.host.local.chat.lines;
        let lines = lines.unwrap_or_else(|| self.vm.host.screens.at(id).number("lines"));
        let high = usual.height;
        let area = self.gauge(id, [CHAT_WIDTH, lines as i32 * high + CHAT_EDGE]);
        if lines > 0 {
            self.bracketed(area, 4);
        }
        let chat = &self.vm.host.local.chat;
        let back = chat.back;
        let newest = chat.messages.iter().rev().skip(back).take(lines as usize);
        let newest: Vec<_> = newest.cloned().collect();
        let mut y = end(area)[1] - 4;
        let mut left = lines;
        for (kind, text) in newest {
            let name = usize::try_from(kind).ok().and_then(|kind| KINDS.get(kind));
            let Some(font) = self.font(name.unwrap_or(&KINDS[2])) else {
                continue;
            };
            let letters = to_bytes(&text);
            for line in wrap(&font, &letters, area.size[0] - 2 * CHAT_EDGE)
                .iter()
                .rev()
            {
                if left == 0 {
                    break;
                }
                (left, y) = (left - 1, y - high);
                self.letters(&font, [area.at[0] + CHAT_EDGE, y], line);
            }
        }
        if back > 0 {
            if let Some(more) = self.cut_out("HC_Down.bmp") {
                let at = [0, 1].map(|i| end(area)[i] - more.size[i] - 3);
                self.sprite(more, at);
            }
        }
        // Only the menu that the player opened. The page of the scores shows
        // the one of the server.
        let world = &self.vm.host;
        let menu = world.object("PlayChatMenu");
        let menu = menu.and_then(|id| Some((id, world.local.chat.menus.get(&id)?)));
        let Some((id, menu)) = menu.filter(|(_, menu)| menu.is_open()) else {
            return;
        };
        let lines = self.menu_lines(id, menu);
        let font = self.font(KINDS[3]);
        let mut y = end(area)[1] + 8;
        let long = lines.len() as i32 * high;
        if y + long > self.vm.host.screens.size[1] {
            y = area.at[1] - 8 - long;
        }
        for (i, line) in lines.iter().enumerate() {
            let at = [area.at[0] + CHAT_EDGE, y + i as i32 * high];
            self.text(font.as_ref(), at, line);
        }
    }
    /// The title of a menu and its entries.
    fn menu_lines(&self, id: u32, menu: &chat::Menu) -> Vec<String> {
        let title = menu.title();
        let title = title.unwrap_or_else(|| self.vm.host.text(id, "title").to_owned());
        let entries = menu.entries().iter();
        let entries = entries.map(|entry| format!("{}: {}", entry.key, entry.text));
        [title].into_iter().chain(entries).collect()
    }
    /// The line that the player types.
    fn say(&mut self, id: u32) {
        /// Pixels to the lower edge of the screen.
        const BELOW: i32 = 40;
        let is_team = self.vm.global("pref::msgChannel").parse().unwrap_or(0) > 0;
        let (start, font) = if is_team {
            ("SAY TEAM: ", KINDS[3])
        } else {
            ("SAY: ", KINDS[2])
        };
        let Some(font) = self.font(font) else {
            return;
        };
        let control = self.vm.host.screens.at(id);
        let (letters, age) = (to_bytes(&control.text), control.age);
        let cursor = control.chosen[1].min(letters.len());
        let indent = font.width(start);
        let mut lines = wrap(&font, &letters, CHAT_WIDTH - 2 * CHAT_EDGE - indent);
        // The place behind the last letter is one, too.
        lines.resize(lines.len().max(2), &[]);
        let screen = self.vm.host.screens.size;
        let high = lines.len() as i32 * font.height;
        let at = [(screen[0] - CHAT_WIDTH) / 2, screen[1] - BELOW - high];
        let area = Rect {
            at,
            size: [CHAT_WIDTH, high + CHAT_EDGE],
        };
        self.vm.host.screens.at_mut(id).rect = area;
        self.clip = Rect {
            at: [0; 2],
            size: screen,
        };
        self.bracketed(area, 4);
        let [x, y] = [at[0] + CHAT_EDGE, at[1] + 2];
        self.text(Some(&font), [x, y], start);
        let mut first = 0;
        let mut is_placed = false;
        for (i, line) in lines.iter().enumerate() {
            let [x, y] = [x + indent, y + i as i32 * font.height];
            self.letters(&font, [x, y], line);
            if !is_placed && cursor <= first + line.len() {
                is_placed = true;
                let x = x + font.width_of(&line[..cursor - first]);
                if age % 1. < 0.5 {
                    self.line([x, y], [x, y + font.height - 1], GREEN);
                }
            }
            first += line.len();
        }
    }
    fn center_text(&mut self) {
        /// Pixels beside the text and above or below it.
        const ROOM: [i32; 2] = [70, 35];
        let (text, place) = self.vm.host.local.chat.center.clone();
        if text.is_empty() || place > 2 {
            return;
        }
        let screen = self.vm.host.screens.size;
        let fonts: Vec<_> = FORMATTED
            .iter()
            .filter_map(|name| self.font(name))
            .collect();
        let size = |name: &str| self.picture(name).map_or([0; 2], |picture| picture.size);
        let wide = screen[0] - ROOM[0];
        let (pieces, high) = markup::lay_out(&to_bytes(&text), wide - 4, &fonts, size);
        let high = high + 8;
        let y = match place {
            0 => (screen[1] - high) / 2,
            1 => screen[1] - high - ROOM[1],
            _ => ROOM[1],
        };
        let area = Rect {
            at: [ROOM[0] / 2, y],
            size: [wide, high],
        };
        self.clip = Rect {
            at: [0; 2],
            size: screen,
        };
        self.bracketed(area, 4);
        self.pieces(pieces, area.at.map(|n| n + 2));
    }
    pub(super) fn pieces(&mut self, pieces: Vec<Piece>, from: [i32; 2]) {
        for piece in pieces {
            let place = |at: [i32; 2]| [0, 1].map(|i| from[i] + at[i]);
            match piece {
                Piece::Text { font, at, letters } => self.letters(&font, place(at), &letters),
                Piece::Picture { name, at } => {
                    if let Some(picture) = self.picture(&name) {
                        self.sprite(picture, place(at));
                    }
                }
            }
        }
    }

    fn server_menu(&mut self, area: Rect) {
        let world = &self.vm.host;
        let Some(id) = chat::open(world) else {
            return;
        };
        let lines = self.menu_lines(id, &world.local.chat.menus[&id]);
        let [x, y] = self.vm.host.screens.pointer;
        let is_over = |i: usize| {
            let line = [area.size[0], MENU_LINE];
            let at = [area.at[0], area.at[1] + i as i32 * MENU_LINE];
            i > 0 && Rect { at, size: line }.holds([x, y])
        };
        let fonts = [FORMATTED[1], "sf_white_10.pft"].map(|name| self.font(name));
        for (i, line) in lines.iter().enumerate() {
            let at = [area.at[0], area.at[1] + i as i32 * MENU_LINE];
            self.text(fonts[usize::from(is_over(i))].as_ref(), at, line);
        }
    }
    fn scores(&mut self, id: u32, area: Rect) {
        let vm = &*self.vm;
        let rows = scores(&vm.host, |team| crate::first::client::team_name(vm, team));
        let fonts = ["sf_yellow_10b.pft", "sf_white_10b.pft"].map(|name| self.font(name));
        let height = rows.len() as i32 * SCORE_LINE;
        self.vm.host.screens.at_mut(id).rect.size[1] = height;
        let chosen = self.vm.host.local.chosen;
        for (i, row) in rows.iter().enumerate() {
            let y = area.at[1] + i as i32 * SCORE_LINE;
            if row.client.is_some() && row.client == chosen {
                let size = [area.size[0], SCORE_LINE];
                self.fill(
                    Rect {
                        at: [area.at[0], y],
                        size,
                    },
                    CHOSEN,
                );
            }
            let font = fonts[usize::from(row.is_heading)].as_ref();
            let around = self.clip;
            for (n, (at, text)) in row.columns.iter().enumerate() {
                let next = row
                    .columns
                    .get(n + 1)
                    .map_or(area.size[0], |(next, _)| *next);
                let size = [next - at - 2, SCORE_LINE];
                self.clip = around.both(Rect {
                    at: [area.at[0] + at, y],
                    size,
                });
                self.text(font, [area.at[0] + at + 2, y + 2], text);
            }
            self.clip = around;
        }
    }
}
