//! The list of servers in the menu for joining a game.
use super::{
    super::{
        browse::{Server, State},
        methods::{this, Row as Call},
        mirror, Sim,
    },
    lists::{field, Row},
};
use crate::{engine::vm::Vm, network::query::Info};
use std::rc::Rc;

/// Keys of columns, from `$BrowserColumnName`.
const STATUS: i32 = 1;
pub(super) const FAVORITE: i32 = 2;
const PING: i32 = 3;
const PLAYERS: i32 = 7;
const SPEED: i32 = 8;
const ADDRESS: usize = 9;
const VERSION: i32 = 10;

/// How a column shows what is in it.
pub(super) fn flags(key: i32) -> &'static str {
    match key {
        STATUS | FAVORITE => "icon",
        PING | PLAYERS | SPEED | VERSION => "numeric",
        _ => "",
    }
}
fn rules(info: &Info) -> &str {
    match &*info.rules {
        // Someone changed the original's scripts without giving them a name.
        "base" if info.flags & Info::PURE == 0 => "variant",
        rules => rules,
    }
}
fn icons(server: &Server) -> String {
    let name = |name| format!("shll_icon_{name}");
    match server.state {
        State::New => name("notqueried"),
        State::Querying | State::Updating => name("querying"),
        State::TimedOut => name("timedout"),
        State::Responded => {
            let icons = [
                (Info::PASSWORD, "passworded"),
                (Info::DEDICATED, "dedicated"),
                (Info::TOURNAMENT, "tourney"),
                (Info::LINUX, "penguin"),
            ];
            let icons = icons.iter().filter(|icon| server.info.flags & icon.0 != 0);
            icons.map(|icon| name(icon.1)).collect::<Vec<_>>().join(":")
        }
    }
}
/// One field for each key.
fn row(id: usize, server: &Server) -> Row {
    let info = &server.info;
    let answered = matches!(server.state, State::Responded | State::Updating);
    let known = |text: String| match answered && !text.is_empty() {
        true => text,
        false => "--".into(),
    };
    let fields = [
        server.name.to_string(),
        icons(server),
        if server.favorite {
            "shll_icon_favorite".into()
        } else {
            String::new()
        },
        known(server.ping.to_string()),
        known(info.kind.clone()),
        known(info.mission.clone()),
        known(rules(info).to_string()),
        known(format!(
            "{}/{} ({})",
            info.players, info.most_players, info.bots
        )),
        known(match info.speed {
            0 => String::new(),
            speed => format!("{speed} MHz"),
        }),
        server.address.to_string(),
        known(server.version.to_string()),
        known(
            if info.flags & Info::FAR_VIEW != 0 {
                "DISTANCE"
            } else {
                "SPEED"
            }
            .into(),
        ),
    ];
    Row {
        id: id as i32,
        text: fields.map(|text| text.replace('\t', " ")).join("\t").into(),
        active: true,
        style: 0,
        rank: match server.state {
            State::Responded | State::Updating => 0,
            State::New | State::Querying => 1,
            State::TimedOut => 2,
        },
    }
}
/// The lines of the window about a server.
fn about(server: &Server) -> String {
    let info = &server.info;
    let has = |flag| info.flags & flag != 0;
    let mut flags = String::from(if has(Info::FAR_VIEW) {
        "High Visibility"
    } else {
        "High Frame Rate"
    });
    let more = [
        (Info::DEDICATED, "; Dedicated"),
        (Info::PASSWORD, "; Passworded"),
        (Info::TOURNAMENT, "; Tournament Mode"),
        (Info::LINUX, "; Linux"),
        (Info::NO_ALIASES, "; No Aliases"),
    ];
    let more = more.iter().filter(|(flag, _)| has(*flag));
    more.for_each(|(_, text)| flags += text);
    flags += if has(Info::TEAM_DAMAGE) {
        "; Team Damage On"
    } else {
        "; Team Damage Off"
    };
    [
        &*server.name,
        &server.address.to_string(),
        rules(info),
        &flags,
        &info.kind,
        &info.mission,
        &info.about,
    ]
    .join("\n")
}

impl Vm<Sim> {
    pub(super) fn is_browser(&self, id: u32) -> bool {
        self.host.is_a(id, "GuiServerBrowser")
    }
    /// The address in the chosen row.
    pub(super) fn shown_server(&mut self, id: u32) -> Option<Rc<str>> {
        if !self.is_browser(id) {
            return None;
        }
        let list = self.list(id);
        let row = &list.rows[list.selected?];
        Some(format!("IP:{}", field(&row.text, ADDRESS)).into())
    }
    fn chosen_server(&mut self, id: u32) -> Option<&mut Server> {
        let address = mirror::address(&self.shown_server(id)?)?;
        self.host.browse.at(address)
    }
    fn show_servers(&mut self, id: u32) {
        let servers = self.host.browse.servers.iter().enumerate();
        let rows: Vec<_> = servers.map(|(i, server)| row(i, server)).collect();
        let chosen = self.shown_server(id);
        let list = self.list(id);
        list.rows = rows;
        list.selected = None;
        list.sort();
        list.selected = chosen.and_then(|address| {
            let mut rows = list.rows.iter();
            rows.position(|row| field(&row.text, ADDRESS) == &address[3..])
        });
        self.fit_list(id);
    }
    pub(super) fn toggle_favorite(&mut self, id: u32) {
        let Some(address) = self.shown_server(id) else {
            return;
        };
        let Some(server) = self.chosen_server(id) else {
            return;
        };
        server.favorite = !server.favorite;
        let (name, favorite) = (server.name.clone(), server.favorite);
        self.show_servers(id);
        if favorite {
            self.notify(id, "addFavorite", &[name, address]);
        } else {
            self.notify(id, "removeFavorite", &[address]);
        }
    }
    /// Choose the next server after the chosen one with this in its name.
    fn find_server(&mut self, id: u32, pattern: &str) -> bool {
        let pattern = pattern.to_lowercase();
        let list = self.list(id);
        let count = list.rows.len();
        let start = list.selected.map_or(0, |i| i + 1);
        let mut places = (0..count).map(|i| (start + i) % count);
        let found = places.find(|i| {
            let name = field(&list.rows[*i].text, 0);
            !pattern.is_empty() && name.to_lowercase().contains(&pattern)
        });
        self.select_row(id, found);
        found.is_some()
    }
}

pub(super) const CALLS: &[Call] = &[
    ("GuiServerBrowser", "sort", |vm, a| {
        vm.show_servers(this(a));
        ().into()
    }),
    ("GuiServerBrowser", "getServerStatus", |vm, a| {
        let server = vm.chosen_server(this(a));
        let status = server.map_or("invalid", |server| match server.state {
            State::New => "new",
            State::Querying => "querying",
            State::Updating => "updating",
            State::Responded => "responded",
            State::TimedOut => "timedOut",
        });
        status.into()
    }),
    ("GuiServerBrowser", "getServerInfoString", |vm, a| {
        let server = vm.chosen_server(this(a));
        server
            .map(|server| about(server))
            .unwrap_or_default()
            .into()
    }),
    ("GuiServerBrowser", "getServerContentString", |vm, a| {
        let server = vm.chosen_server(this(a));
        let status = server.map(|server| server.info.status.clone());
        status.unwrap_or_default().into()
    }),
    ("GuiServerBrowser", "selectRowByAddress", |vm, a| {
        let id = this(a);
        vm.show_servers(id);
        let wanted = mirror::address(&a[1]).map(|address| address.to_string());
        let mut rows = vm.list(id).rows.iter();
        let row = rows.position(|row| Some(field(&row.text, ADDRESS)) == wanted.as_deref());
        vm.select_row(id, row);
        ().into()
    }),
    ("GuiServerBrowser", "findServer", |vm, a| {
        let id = this(a);
        vm.host.set(id, "pattern", &a[1]);
        vm.list(id).selected = None;
        vm.find_server(id, &a[1]).into()
    }),
    ("GuiServerBrowser", "findNextServer", |vm, a| {
        let pattern = vm.host.text(this(a), "pattern");
        vm.find_server(this(a), &pattern).into()
    }),
];
