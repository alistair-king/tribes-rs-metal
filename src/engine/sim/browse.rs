//! Finding servers in the local network, and telling others about our own.
use super::{
    methods::{add_rows, Row},
    mirror,
    serve::open_port,
    to_int, Sim,
};
use crate::{
    engine::vm::Vm,
    network::query::{Info, Letter, Query, VERSION},
};
use std::{net::SocketAddr, rc::Rc};

/// Milliseconds until we ask again, and how often we ask. Like the numbers of
/// servers asked at once, these are the original's.
const PATIENCE: u32 = 800;
const TRIES: u32 = 4;
const PINGS_AT_ONCE: usize = 10;
const ASKS_AT_ONCE: usize = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum State {
    #[default]
    New,
    Querying,
    /// Like `Querying`, but we know what it said before.
    Updating,
    Responded,
    TimedOut,
}
pub(super) struct Server {
    pub address: SocketAddr,
    pub name: Rc<str>,
    pub favorite: bool,
    pub state: State,
    /// Milliseconds.
    pub ping: u32,
    pub version: u32,
    pub info: Info,
}
/// A question without an answer so far.
struct Wait {
    address: SocketAddr,
    query: Query,
    key: u32,
    /// How often we asked, and the last time.
    tries: u32,
    sent: u32,
}
/// What the list of servers shows.
#[derive(Default)]
pub(super) struct Browse {
    pub servers: Vec<Server>,
    waits: Vec<Wait>,
    /// Until then, answers to a call to the whole network count.
    calls_until: u32,
    /// The search waits for the list of servers on the Internet.
    pub listing: bool,
    /// The search goes on.
    active: bool,
    /// Something changed since scripts last heard.
    news: bool,
}

impl Browse {
    pub fn at(&mut self, address: SocketAddr) -> Option<&mut Server> {
        let mut servers = self.servers.iter_mut();
        servers.find(|server| server.address == address)
    }
    fn add(&mut self, address: SocketAddr) -> &mut Server {
        self.news = true;
        let known = self.servers.iter().position(|s| s.address == address);
        let i = known.unwrap_or_else(|| {
            self.servers.push(Server {
                address,
                name: "".into(),
                favorite: false,
                state: State::New,
                ping: 0,
                version: 0,
                info: Info::default(),
            });
            self.servers.len() - 1
        });
        &mut self.servers[i]
    }
    /// Take the question that this is the answer to.
    fn answered(&mut self, from: SocketAddr, key: u32, query: &Query) -> Option<Wait> {
        let mut waits = self.waits.iter();
        let i = waits.position(|w| w.address == from && w.key == key && w.query == *query)?;
        (self.waits[i].tries > 0).then(|| self.waits.remove(i))
    }
    fn stop(&mut self) {
        for wait in std::mem::take(&mut self.waits) {
            if let Some(server) = self.at(wait.address) {
                server.state = match server.state {
                    State::Updating => State::Responded,
                    State::Querying => State::New,
                    state => state,
                };
            }
        }
        self.calls_until = 0;
        self.listing = false;
        self.news = true;
    }
    pub fn changed(&mut self) {
        self.news = true;
    }
}

impl Vm<Sim> {
    /// Start asking one server.
    pub(super) fn ask_server(&mut self, address: SocketAddr) {
        // The list shows it as one that wasn't asked yet.
        if !self.host.net.may_ask(&address) {
            return;
        }
        if self.host.net.address().is_none() && !open_port(self, 0) {
            return;
        }
        let key = self.host.net.secret((address, self.host.time, "query"));
        let browse = &mut self.host.browse;
        browse.active = true;
        let server = browse.add(address);
        server.state = match server.state {
            State::Responded | State::Updating => State::Updating,
            _ => State::Querying,
        };
        if browse.waits.iter().all(|wait| wait.address != address) {
            browse.waits.push(Wait {
                address,
                query: Query::Ping,
                key,
                tries: 0,
                sent: 0,
            });
        }
    }
    fn favorites(&self) -> Vec<(Rc<str>, SocketAddr)> {
        let get = |name: String| self.global(&format!("pref::ServerBrowser::{name}"));
        let count = to_int(&get("FavoriteCount".into()));
        let entries = (0..count).filter_map(|i| {
            let entry = get(format!("Favorite{i}"));
            let (name, address) = entry.split_once('\t')?;
            Some((name.into(), mirror::address(address)?))
        });
        entries.collect()
    }
    /// Forget what we found and look again.
    fn search(&mut self, port: Option<u16>) {
        self.host.browse = Browse {
            active: true,
            news: true,
            ..Browse::default()
        };
        for (name, address) in self.favorites() {
            let server = self.host.browse.add(address);
            (server.name, server.favorite) = (name, true);
            self.ask_server(address);
        }
        let Some(port) = port else { return };
        if self.host.net.address().is_none() && !open_port(self, 0) {
            return;
        }
        let ping = Letter {
            flags: 0,
            key: 0,
            query: Query::Ping,
        };
        self.host
            .net
            .send_around(self.platform, port, &ping.write());
        self.host.browse.calls_until = self.host.time + PATIENCE;
    }
    pub(super) fn tick_browse(&mut self) {
        self.tick_listing();
        if !self.host.browse.active && !self.host.browse.news {
            return;
        }
        let now = self.host.time;
        let browse = &mut self.host.browse;
        let mut over = Vec::new();
        let mut open = [PINGS_AT_ONCE, ASKS_AT_ONCE];
        for wait in &mut browse.waits {
            let room = &mut open[usize::from(wait.query == Query::Ask)];
            if *room == 0 {
                continue;
            }
            *room -= 1;
            if wait.tries > 0 && now < wait.sent + PATIENCE {
                continue;
            }
            if wait.tries == TRIES {
                over.push(wait.address);
                continue;
            }
            (wait.tries, wait.sent) = (wait.tries + 1, now);
            let letter = Letter {
                flags: 0,
                key: wait.key,
                query: wait.query.clone(),
            };
            self.host.net.ask(wait.address, &letter.write());
        }
        for address in over {
            browse.waits.retain(|wait| wait.address != address);
            if let Some(server) = browse.at(address) {
                server.state = State::TimedOut;
            }
            browse.news = true;
        }
        if !browse.news && now < browse.calls_until {
            return;
        }
        let done = !browse.listing && browse.waits.is_empty() && now >= browse.calls_until;
        if browse.active && (browse.news || done) {
            browse.active = !done;
            let (text, part) = browse.progress();
            let args = [text.into(), part.to_string().into()];
            self.call("updateServerBrowserStatus", &args);
        }
        if std::mem::take(&mut self.host.browse.news) {
            self.call("updateServerBrowser", &[]);
        }
    }
    /// Someone looks for servers, or answers us.
    pub(super) fn queried(&mut self, from: SocketAddr, letter: Letter) {
        let now = self.host.time;
        let Letter { flags, key, query } = letter;
        let answer = match query {
            Query::Ping if self.is_public() => Query::Pong {
                version: VERSION,
                name: self.global("ServerName").to_string(),
            },
            Query::Ask if self.is_public() => Query::Tell(self.own_info()),
            Query::Ping | Query::Ask => return,
            Query::Pong { version, name } => {
                let browse = &mut self.host.browse;
                if let Some(mut wait) = browse.answered(from, key, &Query::Ping) {
                    let server = browse.add(from);
                    server.ping = now - wait.sent;
                    server.version = version;
                    server.name = name.into();
                    (wait.query, wait.tries) = (Query::Ask, 0);
                    browse.waits.push(wait);
                } else if now < browse.calls_until && browse.at(from).is_none() {
                    // It heard the call to everyone. Its ping comes from a
                    // question of its own.
                    self.ask_server(from);
                }
                return;
            }
            Query::Tell(info) => {
                let browse = &mut self.host.browse;
                if browse.answered(from, key, &Query::Ask).is_some() {
                    let server = browse.add(from);
                    (server.info, server.state) = (info, State::Responded);
                }
                return;
            }
        };
        let letter = Letter {
            flags,
            key,
            query: answer,
        };
        self.host.net.send(from, &letter.write());
    }
    fn is_public(&self) -> bool {
        self.host.net.open && &*self.global("HostGameType") != "SinglePlayer"
    }
    fn own_info(&mut self) -> Info {
        let on = |name: &str| super::methods::truth(&self.global(&format!("Host::{name}")));
        let count = |name| to_int(&self.global(name)).clamp(0, 255) as u8;
        let text = |name| self.global(name).to_string();
        // The last one is the original game itself.
        let mods = self.files.mods();
        let mods = mods.strip_suffix(";base").unwrap_or(&mods).to_string();
        let flags = [
            (Info::DEDICATED, on("Dedicated")),
            (Info::PASSWORD, !self.global("Host::Password").is_empty()),
            (Info::TOURNAMENT, on("TournamentMode")),
            (Info::NO_ALIASES, on("NoSmurfs")),
            (Info::TEAM_DAMAGE, on("TeamDamageOn")),
            (Info::PURE, mods == "base"),
            (Info::FAR_VIEW, on("HiVisibility")),
        ];
        let flags = flags.iter().filter(|(_, on)| *on).map(|(flag, _)| flag);
        let mut info = Info {
            rules: mods,
            kind: text("MissionTypeDisplayName"),
            mission: text("MissionDisplayName"),
            flags: flags.sum(),
            players: count("HostGamePlayerCount"),
            most_players: count("Host::MaxPlayers"),
            bots: count("HostGameBotCount"),
            // Processors of today have no fixed speed.
            speed: 0,
            about: text("Host::Info"),
            status: String::new(),
        };
        info.status = self.call("getServerStatusString", &[]).to_string();
        info
    }
}

impl Browse {
    /// What the line above the list says, and how much is done.
    fn progress(&self) -> (String, f32) {
        let left = |query| self.waits.iter().filter(|w| w.query == query).count();
        let (pings, asks) = (left(Query::Ping), left(Query::Ask));
        let count = self.servers.len().max(1) as f32;
        if pings > 0 {
            let done = (count - pings as f32) / (2. * count);
            return (format!("Pinging servers: {pings} left..."), done);
        }
        if asks > 0 {
            let done = (2. * count - asks as f32) / (2. * count);
            return (format!("Querying servers: {asks} left..."), done);
        }
        if self.listing {
            return ("Querying the master server...".into(), 0.);
        }
        if self.active {
            return ("Pinging servers...".into(), 0.1);
        }
        let mut found = self.servers.iter();
        let text = match found
            .by_ref()
            .filter(|s| s.state == State::Responded)
            .count()
        {
            0 => "No servers found.".into(),
            1 => "One server found.".into(),
            count => format!("{count} servers found."),
        };
        (text, 0.)
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
fn stop(vm: &mut Vm<Sim>, _: &[Rc<str>]) -> crate::engine::vm::Value {
    if vm.host.browse.active {
        vm.host.browse.stop();
    }
    ().into()
}
const CALLS: &[Row] = &[
    ("", "queryLanServers", |vm, a| {
        vm.search(Some(to_int(&a[0]) as u16));
        ().into()
    }),
    // The original's list has closed, and TribesNext keeps one now. Servers in
    // the local network aren't on it.
    ("", "queryMasterServer", |vm, a| {
        vm.search(Some(to_int(&a[0]) as u16));
        vm.search_list();
        ().into()
    }),
    ("", "queryFavoriteServers", |vm, _| {
        vm.search(None);
        ().into()
    }),
    ("", "querySingleServer", |vm, a| {
        if let Some(address) = mirror::address(&a[0]) {
            vm.ask_server(address);
        }
        ().into()
    }),
    ("", "pushServerAddress", |vm, a| {
        if let Some(address) = mirror::address(&a[0]) {
            vm.host.browse.add(address);
            vm.ask_server(address);
            vm.host.browse.news = true;
        }
        ().into()
    }),
    ("", "stopServerQuery", stop),
    ("", "cancelServerQuery", stop),
    ("", "isServerQueryActive", |vm, _| {
        vm.host.browse.active.into()
    }),
];
