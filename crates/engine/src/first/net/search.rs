//! Looking for servers in the local network. The questions and answers don't
//! need a connection.
use super::{letter, masters::Masters, port, port::Port};
use crate::{
    first::{client, world::World},
    network::bits::{Read, Reader, Writer},
    vm::{number::to_int, to_bytes, Vm},
};
use std::{
    cmp::Reverse,
    collections::VecDeque,
    io,
    net::{Ipv4Addr, SocketAddr},
};

/// All these packets begin with it. In those of a connection, the first bit is 1.
const MARK: u8 = 0x10;
/// Kinds of packets.
pub const CALL: u8 = 3;
const ECHO: u8 = 4;
const ASK: u8 = 7;
const TELL: u8 = 8;
/// Mark, kind, two bytes, the number of the question and two more bytes.
pub const HEAD: usize = 8;
/// An answer that comes from a game.
const GAME: u8 = 0xf0;
/// The original says this instead of the most players.
const MOST_PLAYERS: u8 = 0x20;
const LONGEST_NAME: usize = 29;
/// Bytes of a description.
const LONGEST: usize = 0x5d4;
/// More servers are not shown.
const MOST: usize = 256;
const UNKNOWN: &str = "N/A";

/// Begins a line of the description that is a heading, one for a team, or one
/// for a player.
pub const TEAMS: &str = "01";
pub const TEAM: &str = "00";
const PLAYERS: &str = "11";
pub const PLAYER: &str = "10";

/// What a question or an answer looks like. The number is that of the question.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Call,
    Ask,
}
impl Step {
    /// So many wait for an answer at the same time, as in the original. The others
    /// have to wait for their turn.
    fn most(self) -> usize {
        match self {
            Self::Call => 20,
            Self::Ask => 10,
        }
    }
    fn kind(self) -> u8 {
        match self {
            Self::Call => CALL,
            Self::Ask => ASK,
        }
    }
    /// How long to wait for the answer, in milliseconds.
    fn patience(self) -> u32 {
        match self {
            Self::Call => 1500,
            Self::Ask => 2000,
        }
    }
}
/// A question is asked again this often.
const RETRIES: u32 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    Known,
    /// It is there, and has to tell more.
    Asked,
    Called,
    #[default]
    Unknown,
    Silent,
}
/// What the list shows of a server.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Server {
    pub address: String,
    pub name: String,
    pub release: String,
    pub mission: String,
    pub kind: String,
    pub mods: String,
    pub info: String,
    pub players: u8,
    pub most: u8,
    pub is_dedicated: bool,
    pub has_password: bool,
    pub speed: i32,
    /// Milliseconds there and back.
    pub ping: Option<u32>,
    /// Headings, teams and players, each after two letters that say which.
    pub lines: Vec<String>,
    pub state: State,
    /// The player asked for this one.
    pub is_kept: bool,
    pub is_favorite: bool,
    pub is_hidden: bool,
}
impl Server {
    /// Somebody plays there whose name has this in it.
    pub fn has(&self, name: &str) -> bool {
        let mut players = self.lines.iter().filter(|line| line.starts_with(PLAYER));
        !name.is_empty() && players.any(|line| line.to_lowercase().contains(name))
    }
}
/// A question without an answer yet.
struct Open {
    to: SocketAddr,
    step: Step,
    number: u16,
    /// When it was asked last, and how often.
    since: u32,
    tries: u32,
}
#[derive(Default)]
pub struct Search {
    port: Option<Port>,
    pub servers: Vec<Server>,
    /// The address of the one that the player selected.
    pub chosen: Option<String>,
    /// The list has what the last program saved.
    pub has_saved: bool,
    open: Vec<Open>,
    /// Questions for later.
    waiting: VecDeque<(SocketAddr, Step)>,
    pub masters: Masters,
    number: u16,
}

/// A question of any kind. The number of a packet is for lists of masters.
pub fn question(kind: u8, packet: u8, number: u16) -> Vec<u8> {
    let mut bytes = head(kind, 0, number, [0; 2]);
    bytes[2] = packet;
    bytes
}
fn head(kind: u8, extra: u8, number: u16, rest: [u8; 2]) -> Vec<u8> {
    let [low, high] = number.to_le_bytes();
    vec![MARK, kind, 0xff, extra, low, high, rest[0], rest[1]]
}
fn is_ours(bytes: &[u8]) -> bool {
    bytes.len() >= HEAD && bytes[0] == MARK
}
pub fn number(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[4], bytes[5]])
}

/// What a server in this program answers. None if this is something else.
pub(super) fn answer(vm: &Vm<World>, bytes: &[u8]) -> Option<Vec<u8>> {
    if !is_ours(bytes) {
        return None;
    }
    let number = number(bytes);
    match bytes[1] {
        CALL => {
            let count = vm.host.server.clients.len() as u8;
            let mut answer = head(ECHO, GAME, number, [MOST_PLAYERS, count]);
            answer.extend((letter::VERSION as u16).to_le_bytes());
            let mut name = to_bytes(&vm.global("Server::HostName"));
            name.truncate(LONGEST_NAME);
            name.resize(LONGEST_NAME + 1, 0);
            answer.extend(name);
            Some(answer)
        }
        ASK => {
            let mut answer = head(TELL, 0, number, [0; 2]);
            answer.extend(describe(vm));
            Some(answer)
        }
        _ => None,
    }
}
fn describe(vm: &Vm<World>) -> Vec<u8> {
    let or_none = |name: &str| {
        let text = vm.global(name).to_string();
        if text.is_empty() {
            UNKNOWN.into()
        } else {
            text
        }
    };
    let is_on = |name: &str| u32::from(vm.global(name).eq_ignore_ascii_case("true"));
    let mut bits = Writer::default();
    bits.int(letter::VERSION, 16);
    bits.text(letter::GAME);
    bits.text(letter::RELEASE);
    bits.text(&or_none("Server::HostName"));
    bits.int(vm.host.server.clients.len() as u32, 8);
    bits.int(to_int(&vm.global("Server::MaxPlayers")) & 0xff, 8);
    bits.text(&or_none("missionName"));
    let dedicated = is_on("dedicated") | u32::from(&*vm.global("dedicated") == "1");
    bits.int(dedicated, 8);
    bits.int(u32::from(!vm.global("Server::Password").is_empty()), 8);
    let speed = vm.global("CPU::estimatedSpeed");
    bits.int(
        if speed.is_empty() {
            u32::MAX
        } else {
            to_int(&speed)
        },
        32,
    );
    for name in ["modList", "Game::MissionType", "Server::Info"] {
        bits.text(&vm.global(name));
    }
    let [people, teams] = &vm.host.server.headings;
    bits.text(teams);
    bits.text(people);
    for line in lines(vm) {
        let end = bits.pos;
        bits.text(&line);
        if bits.bytes.len() > LONGEST - HEAD {
            bits.back_to(end);
            break;
        }
    }
    bits.bytes
}
/// The scores, the best first.
fn lines(vm: &Vm<World>) -> Vec<String> {
    let server = &vm.host.server;
    let team = |team: i32| client::team_name(vm, team);
    let [people, teams] = &server.headings;
    let mut lines = Vec::new();
    if !teams.is_empty() {
        lines.push(format!("{TEAMS}{teams}"));
        let mut all: Vec<_> = server.scores.iter().collect();
        all.sort_by_key(|(_, (_, order))| Reverse(*order));
        let all = all.into_iter();
        lines.extend(all.map(|(number, (text, _))| {
            let text = text.replace("%t", &team(*number));
            format!("{TEAM}{text}")
        }));
        lines.push(TEAM.into());
    }
    lines.push(format!("{PLAYERS}{people}"));
    let mut all: Vec<_> = server.clients.iter().collect();
    all.sort_by_key(|client| Reverse(client.score.1));
    lines.extend(all.into_iter().map(|client| {
        let text = client.score.0.replace("%n", &client.person.name);
        let text = text.replace("%t", &team(client.team));
        let text = text.replace("%p", "0").replace("%l", "0");
        format!("{PLAYER}{text}")
    }));
    lines
}
/// What a server says about itself. None if its game is another one.
fn read(bytes: &[u8], server: &mut Server) -> Read<bool> {
    let bits = &mut Reader::new(bytes);
    if bits.int(16)? != letter::VERSION || bits.text()? != letter::GAME {
        return Ok(false);
    }
    server.release = bits.text()?;
    server.name = bits.text()?;
    server.players = bits.int(8)? as u8;
    server.most = bits.int(8)? as u8;
    server.mission = bits.text()?;
    server.is_dedicated = bits.int(8)? != 0;
    server.has_password = bits.int(8)? != 0;
    server.speed = bits.int(32)? as i32;
    server.mods = bits.text()?;
    server.kind = bits.text()?;
    server.info = bits.text()?;
    server.lines.clear();
    // The headings come again as lines.
    let _ = [bits.text()?, bits.text()?];
    // Eight bits can be left over at the end, but no line is that short.
    while bits.left() > 8 {
        server.lines.push(bits.text()?);
    }
    Ok(true)
}

impl Search {
    pub fn is_busy(&self) -> bool {
        !self.open.is_empty() || !self.waiting.is_empty() || self.masters.is_busy()
    }
    /// Forget everybody but the favorites, and ask all who can hear it.
    /// The masters know others.
    pub fn begin(
        &mut self,
        own: Ipv4Addr,
        port: u16,
        mut masters: Vec<String>,
        now: u32,
    ) -> io::Result<()> {
        if self.port.is_none() {
            self.port = Some(Port::open(own, 0)?);
        }
        self.open.clear();
        self.waiting.clear();
        if own.is_loopback() {
            // Nothing leaves this Mac, not even a question about a name.
            let is_here = |to: SocketAddr| to.ip().is_loopback();
            masters.retain(|name| name.parse().is_ok_and(is_here));
        }
        self.masters.begin(masters, now);
        self.servers
            .retain(|server| server.is_favorite || server.is_hidden);
        let known = self.servers.iter().filter(|server| !server.is_hidden);
        let known: Vec<_> = known.map(|server| server.address.clone()).collect();
        for address in known {
            self.call(&address, now);
        }
        self.number = self.number.wrapping_add(1);
        if let Some(socket) = self.port.as_ref().filter(|_| !own.is_loopback()) {
            socket.shout(port, &head(CALL, 0, self.number, [0; 2]));
        }
        // A server in this Mac may keep to itself.
        self.ask((Ipv4Addr::LOCALHOST, port).into(), Step::Call, now);
        // The list may still be fresh.
        self.add(self.masters.listed.clone(), now);
        Ok(())
    }
    /// Ask one server whether it is there.
    pub fn call(&mut self, address: &str, now: u32) {
        let Some(to) = port::parse(address) else {
            return;
        };
        self.ask(to, Step::Call, now);
    }
    /// Servers that a master knows.
    fn add(&mut self, servers: Vec<SocketAddr>, now: u32) {
        for to in servers {
            let address = port::print(to);
            let known = self.servers.iter().find(|server| server.address == address);
            let is_known = known.is_some();
            let is_hidden = known.is_some_and(|server| server.is_hidden);
            if is_hidden || !is_known && self.servers.len() >= MOST {
                continue;
            }
            if let Some(port) = &mut self.port {
                port.trust(to);
            }
            self.ask(to, Step::Call, now);
        }
    }
    fn ask(&mut self, to: SocketAddr, step: Step, now: u32) {
        self.open.retain(|open| open.to != to);
        self.waiting.retain(|(waiting, _)| *waiting != to);
        self.server(to).state = match step {
            Step::Call => State::Called,
            Step::Ask => State::Asked,
        };
        let count = self.open.iter().filter(|open| open.step == step).count();
        if count >= step.most() {
            self.waiting.push_back((to, step));
            return;
        }
        self.number = self.number.wrapping_add(1);
        let open = Open {
            to,
            step,
            number: self.number,
            since: now,
            tries: 0,
        };
        self.send(&open);
        self.open.push(open);
    }
    fn send(&self, open: &Open) {
        if let Some(port) = &self.port {
            port.send(open.to, &head(open.step.kind(), 0, open.number, [0; 2]));
        }
    }
    /// The entry of a server, which may be new.
    fn server(&mut self, at: SocketAddr) -> &mut Server {
        let address = port::print(at);
        let known = self
            .servers
            .iter()
            .position(|server| server.address == address);
        let place = known.unwrap_or_else(|| {
            self.servers.push(Server {
                address,
                ..Server::default()
            });
            self.servers.len() - 1
        });
        &mut self.servers[place]
    }
    /// Read what the servers answered. True if something changed.
    pub fn listen(&mut self, now: u32) -> bool {
        let Some(port) = &mut self.port else {
            return false;
        };
        let was_busy = self.masters.is_busy();
        self.masters.step(port, now);
        let mut changed = false;
        for (from, bytes) in port.take() {
            if !is_ours(&bytes) {
                continue;
            }
            let new = self.masters.hear(from, &bytes, now);
            changed |= !new.is_empty() || self.hear(from, &bytes, now);
            self.add(new, now);
        }
        changed |= was_busy && !self.masters.is_busy();
        for mut open in std::mem::take(&mut self.open) {
            if now - open.since < open.step.patience() {
                self.open.push(open);
            } else if open.tries < RETRIES {
                open.tries += 1;
                open.since = now;
                self.send(&open);
                self.open.push(open);
            } else {
                self.give_up(open.to);
                changed = true;
            }
        }
        // Those that still have no room wait again.
        for (to, step) in std::mem::take(&mut self.waiting) {
            self.ask(to, step, now);
        }
        changed
    }
    /// Only servers that the player keeps stay in the list without an answer.
    fn give_up(&mut self, at: SocketAddr) {
        let address = port::print(at);
        self.server(at).state = State::Silent;
        self.servers.retain(|server| {
            server.address != address || server.is_kept || server.is_favorite || server.is_hidden
        });
    }
    fn hear(&mut self, from: SocketAddr, bytes: &[u8], now: u32) -> bool {
        let open = self.open.iter().position(|open| open.to == from);
        let data = &bytes[HEAD..];
        match (bytes[1], open) {
            // An answer to the call for all. One for this server alone tells how
            // long it takes.
            (ECHO, None) => {
                let address = port::print(from);
                let is_known = self.servers.iter().any(|server| server.address == address);
                // This Mac was asked already, under another address.
                let is_own = Port::open_at(from.ip()).is_ok();
                if is_known || is_own || self.servers.len() >= MOST {
                    return false;
                }
                self.ask(from, Step::Call, now);
            }
            (ECHO, Some(place)) => {
                let open = &self.open[place];
                if !matches!(open.step, Step::Call) || open.number != number(bytes) {
                    return false;
                }
                let ping = now - open.since;
                let is_same =
                    bytes[3] == GAME && data.starts_with(&(letter::VERSION as u16).to_le_bytes());
                self.server(from).ping = Some(ping);
                if is_same {
                    self.ask(from, Step::Ask, now);
                } else {
                    self.open.remove(place);
                    self.server(from).state = State::Silent;
                }
            }
            (TELL, Some(place)) if matches!(self.open[place].step, Step::Ask) => {
                self.open.remove(place);
                let server = self.server(from);
                server.state = match read(data, server) {
                    Ok(true) => State::Known,
                    _ => State::Silent,
                };
            }
            _ => return false,
        }
        true
    }
}
