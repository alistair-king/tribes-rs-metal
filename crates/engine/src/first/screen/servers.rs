//! The list of servers on the page for joining a game.
use super::{
    lists,
    paint::{end, Painter},
    server_info, Rect,
};
use crate::{
    first::{
        functions::truth,
        net::{
            masters, own_address,
            search::{Server, State},
        },
        world::World,
    },
    vm::{
        lexer::escape,
        number::{to_float, to_int},
        to_bytes, Level, Native, Vm,
    },
};
use std::{cmp::Ordering, net::Ipv4Addr, rc::Rc};

pub(super) const SERVERS: &str = "FearGui::ServerListCtrl";
/// The servers that the player knew when the program ended last.
const FILE: &str = "GameServerList.cs";
const FOLDER: &str = "config";
const USUAL_PORT: u16 = 28001;

/// Numbers of buttons.
const JOIN: u32 = 140_006;
const REFRESH_ALL: u32 = 140_017;
const INFO: u32 = 140_018;
const REFRESH_SEEN: u32 = 140_042;

/// Height of the headings.
const HEAD: i32 = 20;
const FONTS: [&str; 3] = ["sf_orange_7.pft", "sf_white_7.pft", "sf_yellow_7.pft"];
const HEAD_FONT: &str = "sf_orange255_8.pft";
const HEAD_COLOR: u32 = 0xf4;
const LINES: u32 = 0xea;
/// Arrows at the heading that sorts, up and down.
const ARROWS: u32 = 170_007;
const UP: usize = 14;
const DOWN: usize = 12;
/// Without other settings.
const GOOD_PING: u32 = 200;
const POOR_PING: u32 = 350;

#[derive(Clone, Copy, PartialEq)]
enum Column {
    Favorite,
    Connection,
    Status,
    Name,
    Ping,
    Kind,
    Mission,
    Players,
    Speed,
    Address,
    Release,
    Mods,
}
/// Their headings are numbered texts.
const COLUMNS: [(Column, u32, i32); 12] = [
    (Column::Favorite, 0x200ed, 52),
    (Column::Connection, 0x200ec, 52),
    (Column::Status, 0x200eb, 54),
    (Column::Name, 0x200e5, 105),
    (Column::Ping, 0x200e7, 43),
    (Column::Kind, 0x200ef, 90),
    (Column::Mission, 0x200e6, 90),
    (Column::Players, 0x203d6, 59),
    (Column::Speed, 0x200e9, 33),
    (Column::Address, 0x200ea, 102),
    (Column::Release, 0x202db, 100),
    (Column::Mods, 0x200f0, 90),
];

type Row = (&'static str, usize, usize, Native<World>);

pub(super) const TABLE: &[Row] = &[
    ("rebuildServerList", 0, 0, |vm, _| {
        rebuild(vm);
        ().into()
    }),
    ("addGameServer", 5, 10, |vm, a| {
        let text = |i: usize| a.get(i).map_or(String::new(), |text| text.to_string());
        let is_on = |i: usize| a.get(i).is_some_and(|text| truth(text));
        let ping = to_int(&text(3)) as i32;
        let server = Server {
            address: text(0),
            name: text(1),
            release: text(2),
            ping: u32::try_from(ping).ok(),
            is_favorite: is_on(4),
            mods: text(5),
            mission: text(6),
            kind: text(7),
            speed: to_int(&text(8)) as i32,
            is_hidden: is_on(9),
            is_kept: true,
            ..Server::default()
        };
        let search = &mut vm.host.net.search;
        search
            .servers
            .retain(|known| known.address != server.address);
        search.servers.push(server);
        sort(vm);
        ().into()
    }),
];
pub(super) const SERVER: &[Row] = &[("ResortList", 1, 1, |vm, _| {
    sort(vm);
    ().into()
})];

fn rebuild(vm: &mut Vm<World>) {
    let port = to_int(&vm.global("Server::Port")) as u16;
    let port = if port == 0 { USUAL_PORT } else { port };
    let own = own_address(vm).unwrap_or(Ipv4Addr::LOCALHOST);
    let now = vm.host.net.time;
    let masters = if truth(&vm.global("pref::lanOnly")) {
        Vec::new()
    } else {
        let current = to_int(&vm.global("Server::CurrentMaster"));
        masters::names(&vm.global(&format!("Server::MasterAddressN{current}")))
    };
    if let Err(e) = vm.host.net.search.begin(own, port, masters, now) {
        vm.print(Level::Warning, format!("Can't look for servers ({e})."));
    }
    sort(vm);
}
/// A page with the list opens. The first time, it gets what the last program
/// saved.
pub(super) fn opened(vm: &mut Vm<World>, page: u32) {
    let family = vm.host.family(page);
    let is_list = |id: &u32| {
        vm.host
            .screens
            .get(*id)
            .is_some_and(|list| list.is(SERVERS))
    };
    if !family.iter().any(is_list) {
        return;
    }
    let is_new = !std::mem::replace(&mut vm.host.net.search.has_saved, true);
    if is_new && vm.files.is_file(&format!("{FOLDER}\\{FILE}")) {
        vm.eval_text(&format!("exec(\"{FILE}\");"));
    }
    if truth(&vm.global("pref::AutoRefresh")) {
        rebuild(vm);
    }
}
/// Hear from the servers.
pub(in crate::first) fn tick(vm: &mut Vm<World>) {
    let now = vm.host.net.time;
    let search = &mut vm.host.net.search;
    let was_busy = search.is_busy();
    if !search.listen(now) {
        return;
    }
    let is_over = was_busy && !search.is_busy();
    if let Some([name, motd]) = search.masters.said.take() {
        vm.print(Level::Info, format!("master server {name} says \"{motd}\""));
        vm.set_global("pref::MSName", name);
        vm.set_global("pref::MSMOTD", motd);
    }
    sort(vm);
    server_info::fill(vm);
    if is_over {
        let servers = &vm.host.net.search.servers;
        let players: u32 = servers.iter().map(|server| u32::from(server.players)).sum();
        let count = servers.len();
        let text = format!("Currently showing {count} servers, and {players} players.");
        vm.print(Level::Info, text);
        save(vm);
    }
}
fn save(vm: &mut Vm<World>) {
    let is_on = |is_on: bool| if is_on { "TRUE" } else { "FALSE" };
    let mut text = String::from("//\r\n// Game server list\r\n//\r\n");
    for server in &vm.host.net.search.servers {
        // These texts come from others, and this becomes a script.
        let [address, name, release, mods, mission, kind] = [
            &server.address,
            &server.name,
            &server.release,
            &server.mods,
            &server.mission,
            &server.kind,
        ]
        .map(|text| escape(text));
        let ping = server.ping.map_or(-1, i64::from);
        let [favorite, hidden] = [server.is_favorite, server.is_hidden].map(is_on);
        text += &format!(
            "addGameServer(\"{address}\", \"{name}\", \"{release}\", \"{ping}\", \"{favorite}\", \
             \"{mods}\", \"{mission}\", \"{kind}\", \"{}\", \"{hidden}\");\r\n",
            server.speed
        );
    }
    let path = format!("{FOLDER}\\{FILE}");
    if let Err(e) = vm.files.write(&path, &to_bytes(&text)) {
        vm.print(Level::Error, format!("Unable to write {path}: {e}"));
    }
}

/// Which column sorts, and whether it goes up. The second one counts where the
/// first is the same.
fn order(vm: &Vm<World>, which: &str) -> (Option<Column>, bool) {
    let column = vm.global(&format!("pref::JGSortColumn{which}"));
    let up = vm.global(&format!("pref::JGSortAscend{which}"));
    let place = column.trim().parse::<usize>().ok();
    let column = place.and_then(|place| COLUMNS.get(place));
    let is_up = up.is_empty() || to_float(&up) != 0.;
    (column.map(|(column, ..)| *column), is_up)
}
fn sort(vm: &mut Vm<World>) {
    let orders = ["", "Second"].map(|which| order(vm, which));
    let buddy = vm.global("pref::buddyList").to_lowercase();
    let servers = &mut vm.host.net.search.servers;
    servers.sort_by(|a, b| {
        let first = |server: &Server| {
            let is_first = server.is_favorite;
            (server.is_hidden, !is_first, !server.has(&buddy))
        };
        let mut order = first(a).cmp(&first(b));
        for (column, is_up) in orders {
            let next = column.map_or(Ordering::Equal, |column| compare(column, a, b));
            order = order.then(if is_up { next } else { next.reverse() });
        }
        order.then_with(|| compare(Column::Name, a, b))
    });
}
fn compare(column: Column, a: &Server, b: &Server) -> Ordering {
    let text = |get: fn(&Server) -> &str| get(a).to_lowercase().cmp(&get(b).to_lowercase());
    let state = |server: &Server| {
        (
            !server.has_password,
            !server.is_dedicated,
            server.state as u8,
        )
    };
    // Unknown ones are the slowest.
    let ping = |server: &Server| server.ping.unwrap_or(u32::MAX);
    match column {
        Column::Favorite => Ordering::Equal,
        Column::Connection | Column::Ping => ping(a).cmp(&ping(b)),
        Column::Status => state(a).cmp(&state(b)),
        Column::Name => text(|server| &server.name),
        Column::Kind => text(|server| &server.kind),
        Column::Mission => text(|server| &server.mission),
        Column::Players => (a.players, a.most).cmp(&(b.players, b.most)),
        Column::Speed => a.speed.cmp(&b.speed),
        Column::Address => text(|server| &server.address),
        Column::Release => text(|server| &server.release),
        Column::Mods => text(|server| &server.mods),
    }
}

/// The list is as high as its lines.
pub(super) fn fit(world: &mut World, id: u32) {
    let high = world.screens.at(id).list.high.unwrap_or(lists::LINE);
    let count = world.net.search.servers.len() as i32;
    let wide = COLUMNS.iter().map(|(.., wide)| wide).sum();
    world.screens.at_mut(id).rect.size = [wide, HEAD + count * high];
    let around = lists::around(world, id).and_then(|around| lists::scroll(world, around));
    if let Some(scroll) = around {
        world.screens.at_mut(scroll.content).rect.size = scroll.view.size;
    }
    lists::fit(world, id);
}
/// The headings stay at the top when the lines move.
fn head(world: &World, id: u32) -> Rect {
    let around = lists::around(world, id).and_then(|around| lists::scroll(world, around));
    let area = world.area(id);
    let top = around.map_or(area.at[1], |scroll| scroll.view.at[1]);
    Rect {
        at: [area.at[0], top],
        size: [area.size[0], HEAD],
    }
}
fn column_at(area: Rect, x: i32) -> Option<usize> {
    let mut left = area.at[0];
    COLUMNS.iter().position(|(.., wide)| {
        let is_here = (left..left + wide).contains(&x);
        left += wide;
        is_here
    })
}
fn row_at(world: &World, id: u32, at: [i32; 2]) -> Option<usize> {
    if at[1] < end(head(world, id))[1] {
        return None;
    }
    let high = world.screens.at(id).list.high?;
    let down = usize::try_from(at[1] - world.area(id).at[1] - HEAD).ok()?;
    let row = down / high as usize;
    (row < world.net.search.servers.len()).then_some(row)
}
pub(super) fn pressed(vm: &mut Vm<World>, id: u32) {
    let at = vm.host.screens.pointer;
    let head = head(&vm.host, id);
    let Some(column) = column_at(head, at[0]) else {
        return;
    };
    if head.holds(at) {
        let (old, is_up) = order(vm, "");
        let is_same = old == Some(COLUMNS[column].0);
        if let Some(old) = COLUMNS.iter().position(|(known, ..)| Some(*known) == old) {
            if !is_same {
                vm.set_global("pref::JGSortColumnSecond", old.to_string());
                vm.set_global("pref::JGSortAscendSecond", if is_up { "1" } else { "0" });
            }
        }
        vm.set_global("pref::JGSortColumn", column.to_string());
        let is_up = !is_same || !is_up;
        vm.set_global("pref::JGSortAscend", if is_up { "1" } else { "0" });
        sort(vm);
        return;
    }
    let Some(row) = row_at(&vm.host, id, at) else {
        return;
    };
    let is_double = vm.host.screens.is_double(id, row as u32);
    let now = vm.host.net.time;
    for button in [JOIN, INFO] {
        let family = vm.host.family(vm.host.root_of(id));
        for id in family {
            let control = vm.host.screens.at_mut(id);
            control.is_active |= control.number("tag") == button;
        }
    }
    let search = &mut vm.host.net.search;
    let server = &mut search.servers[row];
    let address = server.address.clone();
    search.chosen = Some(address.clone());
    if COLUMNS[column].0 == Column::Favorite {
        // Neither, favorite, hidden, and again.
        let (is_favorite, is_hidden) = (server.is_favorite, server.is_hidden);
        server.is_hidden = is_favorite;
        server.is_favorite = !is_favorite && !is_hidden;
        save(vm);
    } else if is_double {
        search.call(&address, now);
    }
    vm.set_global("Server::Address", address);
}
/// What a button of the page or the dialog does. True if that is all.
pub(super) fn message(vm: &mut Vm<World>, number: u32) -> bool {
    match number {
        REFRESH_ALL => rebuild(vm),
        REFRESH_SEEN => {
            let now = vm.host.net.time;
            let search = &mut vm.host.net.search;
            let seen = search.servers.iter().filter(|server| !server.is_hidden);
            let seen: Vec<_> = seen.map(|server| server.address.clone()).collect();
            for address in seen {
                search.call(&address, now);
            }
        }
        JOIN => {
            vm.eval_text("JoinGame();");
        }
        _ => return server_info::message(vm, number),
    }
    true
}
/// The player changed what is known of a server.
pub(super) fn changed(vm: &mut Vm<World>) {
    sort(vm);
    save(vm);
}
/// The server that the player selected.
pub(super) fn chosen(world: &World) -> Option<&Server> {
    let search = &world.net.search;
    let address = search.chosen.as_ref()?;
    search
        .servers
        .iter()
        .find(|server| server.address == *address)
}

pub(super) fn ping(server: &Server) -> String {
    server.ping.map_or("N/A".into(), |ping| ping.to_string())
}
/// What a cell shows: pictures or a text.
enum Cell {
    Pictures(Vec<&'static str>),
    Text(String),
}
fn cell(vm: &Vm<World>, column: Column, server: &Server) -> Cell {
    let text = |text: &str| Cell::Text(text.to_owned());
    let is_known = server.state == State::Known;
    match column {
        Column::Favorite => {
            let buddy = vm.global("pref::buddyList").to_lowercase();
            let pictures = [
                (server.is_hidden, "I_Timeout.bmp"),
                (server.is_favorite, "I_Favorite.bmp"),
                (server.has(&buddy), "irc_icon_spec.bmp"),
            ];
            let pictures = pictures.into_iter().filter(|(is_on, _)| *is_on);
            Cell::Pictures(pictures.map(|(_, picture)| picture).collect())
        }
        Column::Connection => {
            let limit = |name: &str, usual| match &*vm.global(&format!("pref::{name}")) {
                "" => usual,
                text => to_int(text),
            };
            let good = limit("ConnectionGoodPing", GOOD_PING);
            let poor = limit("ConnectionPoorPing", POOR_PING);
            Cell::Pictures(match server.ping {
                None => Vec::new(),
                Some(ping) if ping < good => vec!["I_PingGreen.bmp"],
                Some(ping) if ping < poor => vec!["I_PingYellow.bmp"],
                Some(_) => vec!["I_PingRed.bmp"],
            })
        }
        Column::Status => Cell::Pictures(match server.state {
            State::Known => {
                let pictures = [
                    (server.has_password, "I_Locked.bmp"),
                    (server.is_dedicated, "I_Dedicated.bmp"),
                ];
                let pictures = pictures.into_iter().filter(|(is_on, _)| *is_on);
                pictures.map(|(_, picture)| picture).collect()
            }
            State::Asked => vec!["I_Querying.bmp"],
            State::Called => vec!["I_Pinging.bmp"],
            State::Unknown => vec!["I_Unknown.bmp"],
            State::Silent => vec!["I_Timeout.bmp"],
        }),
        Column::Name => text(&server.name),
        Column::Ping => Cell::Text(ping(server)),
        Column::Kind => text(&server.kind),
        Column::Mission => text(&server.mission),
        Column::Players if is_known => text(&format!("{} / {}", server.players, server.most)),
        Column::Players => text("N/A"),
        Column::Speed if server.speed > 0 => Cell::Text(server.speed.to_string()),
        Column::Speed => text("N/A"),
        Column::Address => text(server.address.trim_start_matches("IP:")),
        Column::Release => text(&server.release),
        Column::Mods => text(&server.mods),
    }
}
impl Painter<'_> {
    pub(super) fn servers(&mut self, id: u32, area: Rect) {
        let [Some(usual), Some(chosen_font), Some(over)] = FONTS.map(|name| self.font(name)) else {
            return;
        };
        let high = usual.height + 6;
        self.vm.host.screens.at_mut(id).list.high = Some(high);
        let pointer = self.vm.host.screens.pointer;
        let pointed = row_at(&self.vm.host, id, pointer).filter(|_| self.is_over(id));
        let servers = self.vm.host.net.search.servers.clone();
        let chosen = chosen(&self.vm.host).map(|server| server.address.clone());
        for (row, server) in servers.iter().enumerate() {
            let y = area.at[1] + HEAD + row as i32 * high;
            let font = if chosen.as_ref() == Some(&server.address) {
                &chosen_font
            } else if pointed == Some(row) {
                &over
            } else {
                &usual
            };
            let mut x = area.at[0];
            for (column, _, wide) in COLUMNS {
                let rect = Rect {
                    at: [x, y],
                    size: [wide, high],
                };
                match cell(self.vm, column, server) {
                    Cell::Text(text) => self.cut(font, rect, &text),
                    Cell::Pictures(names) => {
                        let mut x = x + 5;
                        for name in names {
                            if let Some(picture) = self.picture(name) {
                                self.sprite(picture, [x, y + (high - picture.size[1]) / 2]);
                                x += picture.size[0] + 2;
                            }
                        }
                    }
                }
                x += wide;
            }
            self.line([area.at[0], y + high - 1], [x - 1, y + high - 1], LINES);
        }
        let head = head(&self.vm.host, id);
        self.fill(head, HEAD_COLOR);
        let arrows = self.list(ARROWS);
        let (sorted, is_up) = order(self.vm, "");
        let mut x = area.at[0];
        let bottom = area.at[1] + area.size[1] - 1;
        for (column, number, wide) in COLUMNS {
            let rect = Rect {
                at: [x, head.at[1]],
                size: [wide, HEAD],
            };
            if let (Some(font), Some(text)) =
                (self.font(HEAD_FONT), self.vm.numbered_text(number).cloned())
            {
                self.cut(&font, rect, &text);
            }
            let arrow = arrows.get(if is_up { UP } else { DOWN });
            if let Some(arrow) = arrow.filter(|_| sorted == Some(column)) {
                let [w, h] = arrow.size;
                self.sprite(*arrow, [x + wide - w - 2, head.at[1] + (HEAD - h) / 2]);
            }
            x += wide;
            self.line(
                [x - 1, head.at[1]],
                [x - 1, bottom.max(end(head)[1])],
                LINES,
            );
        }
        self.frame(head.at, end(head), LINES);
    }
    /// A text in the middle of the height of a cell, with dots if it is longer.
    fn cut(&mut self, font: &Rc<super::art::Font>, cell: Rect, text: &str) {
        let room = cell.size[0] - 4;
        let mut text = text.to_owned();
        if font.width(&text) > room {
            while !text.is_empty() && font.width(&format!("{text}...")) > room {
                text.pop();
            }
            text.push_str("...");
        }
        let [x, y] = cell.at;
        let down = (cell.size[1] - font.height) / 2;
        self.text(Some(font), [x + 2, y + down], &text);
    }
}
