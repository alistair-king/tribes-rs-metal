//! The players elsewhere who are on the server in this program.
use super::{
    letter::{self, Letter},
    line::{Line, News, Silence},
    link::{self, Order, Post},
    news,
    packet::{self, Request, Wish},
    port::{self, Port},
    search,
    seen::{Now, Seen},
    Heard, Pace, REMAINS, TICK_MS,
};
use crate::{
    first::{
        client::{self, Person},
        player::Move,
        turrets,
        world::{World, MANAGER},
    },
    network::{
        bits::Writer,
        wire::{self, Known, FIRST},
    },
    vm::{number::to_int, Level, Vm},
};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    net::SocketAddr,
};

/// A server has room for so many players if it doesn't say another number.
const USUAL_PLAYERS: i32 = 32;
const MOST_PLAYERS: i32 = 127;
/// So many moves may wait. If there are more, two take place at once.
const MOST_WAITING: usize = 6;
/// Packets for one player in a tick while a mission is on its way.
const BURST: usize = 4;

pub struct Host {
    port: Port,
    guests: BTreeMap<SocketAddr, Guest>,
}
struct Guest {
    client: u32,
    line: Line,
    order: Order,
    post: Post,
    /// What we know, and what the player's program knows, as far as messages
    /// need it.
    known: [Known; 2],
    pace: Pace,
    news: news::News,
    seen: Seen,
    /// The mission that the player knows.
    missions: u32,
    wishes: VecDeque<Wish>,
    /// How many moves came, and how many of them took place.
    came: u32,
    done: u32,
    /// The fire button is down.
    fires: bool,
}
impl Guest {
    fn new(vm: &Vm<World>, client: u32, line: Line, is_1_40: bool) -> Self {
        let known = [(); 2].map(|_| Known {
            protocol: FIRST,
            is_1_40,
            ..Known::default()
        });
        Self {
            client,
            line,
            order: Order::default(),
            post: Post::default(),
            known,
            pace: Pace::new(vm),
            news: news::News::default(),
            seen: Seen::default(),
            missions: vm.host.server.missions,
            wishes: VecDeque::new(),
            came: 0,
            done: 0,
            fires: false,
        }
    }
}

/// Let others join, if they can reach this program.
pub(in crate::first) fn open(vm: &mut Vm<World>, port: &str) {
    let Some(address) = super::own_address(vm) else {
        return;
    };
    let port = vm.host.net.port.unwrap_or(to_int(port) as u16);
    match Port::open(address, port) {
        Ok(port) => {
            let guests = BTreeMap::new();
            vm.host.net.host = Some(Host { port, guests });
        }
        // A browser has no such ports.
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
        Err(e) => {
            let text = format!("Others can't join: no port {port} ({e}).");
            vm.print(Level::Warning, text);
        }
    }
}
/// Read what the players sent, and do what they want.
pub(in crate::first) fn listen(vm: &mut Vm<World>) {
    vm.host.net.pass_time();
    let Some(mut host) = vm.host.net.host.take() else {
        return;
    };
    let now = vm.host.net.time;
    for (from, bytes) in host.port.take() {
        if let Some(answer) = search::answer(vm, &bytes) {
            host.port.send(from, &answer);
        } else {
            host.take(vm, from, &bytes, now);
        }
    }
    let mut gone = Vec::new();
    for (address, guest) in &mut host.guests {
        match guest.line.wait(now) {
            Ok(Some(packet)) => host.port.send(*address, &packet),
            Ok(None) => {}
            Err(Silence) => gone.push(*address),
        }
        guest.act(vm);
    }
    for address in gone {
        let guest = host.guests.remove(&address).unwrap();
        client::leave(vm, guest.client);
    }
    vm.host.net.host = Some(host);
}
/// Tell the players what they don't know yet.
pub(in crate::first) fn speak(vm: &mut Vm<World>) {
    let Some(mut host) = vm.host.net.host.take() else {
        return;
    };
    let now = vm.host.net.time;
    let heard = std::mem::take(&mut vm.host.net.heard);
    vm.host.net.hits.clear();
    vm.host.clear_remains(REMAINS);
    host.guests.retain(|address, guest| {
        if vm.host.server.client_by_id(guest.client).is_none() {
            let reason = vm.host.net.farewells.remove(&guest.client);
            let reason = letter::write_reason(&reason.unwrap_or_default());
            host.port.send(*address, &guest.line.leave(&reason, now));
            return false;
        }
        guest.prepare(vm, &heard);
        true
    });
    let turrets: Vec<_> = vm.host.all(&["Turret"]).collect();
    let limits = turrets.into_iter().filter(|_| !host.guests.is_empty());
    let limits = limits.map(|id| (id, turrets::limits(vm, id))).collect();
    let world = &vm.host;
    let state = Now {
        world,
        limits,
        tick: now / TICK_MS,
    };
    let mut mistakes = Vec::new();
    for (address, guest) in &mut host.guests {
        let count = if guest.seen.is_loading() { BURST } else { 1 };
        for i in 0..count {
            let Some(packet) = guest.speak(&state, now, i > 0, &mut mistakes) else {
                break;
            };
            host.port.send(*address, &packet);
        }
    }
    for mistake in mistakes {
        vm.print(
            Level::Warning,
            format!("A message can't be sent: {mistake}"),
        );
    }
    vm.host.net.host = Some(host);
}
/// The server is over.
pub(in crate::first) fn close(world: &mut World) {
    let now = world.net.time;
    let Some(mut host) = world.net.host.take() else {
        return;
    };
    for (address, guest) in &mut host.guests {
        let packet = guest.line.leave(&letter::write_reason(""), now);
        host.port.send(*address, &packet);
    }
}

impl Host {
    /// A client is a player elsewhere.
    pub fn has(&self, client: u32) -> bool {
        self.guests.values().any(|guest| guest.client == client)
    }
    #[cfg(test)]
    pub fn address(&self) -> Option<SocketAddr> {
        self.port.address()
    }
    #[cfg(test)]
    pub fn is_1_40(&self, client: u32) -> bool {
        let mut guests = self.guests.values();
        guests.any(|guest| guest.client == client && guest.known.iter().all(|k| k.is_1_40))
    }
    /// The objects that a client knows, with their numbers.
    #[cfg(test)]
    pub fn known(&self, client: u32) -> Vec<(u32, u32)> {
        let mut guests = self.guests.values();
        let guest = guests.find(|guest| guest.client == client);
        guest.map_or(Vec::new(), |guest| guest.seen.known().collect())
    }
    fn take(&mut self, vm: &mut Vm<World>, from: SocketAddr, bytes: &[u8], now: u32) {
        let is_new = |guest: &Guest| guest.line.is_replaced_by(bytes);
        if self.guests.get(&from).is_some_and(is_new) {
            let guest = self.guests.remove(&from).unwrap();
            client::leave(vm, guest.client);
        }
        let Some(guest) = self.guests.get_mut(&from) else {
            return self.meet(vm, from, bytes, now);
        };
        let arrival = guest.line.receive(bytes, now);
        for (packet, arrived) in arrival.fates {
            guest.settle(packet, arrived);
        }
        if let Some(answer) = arrival.answer {
            self.port.send(from, &answer);
        }
        let is_fine = match arrival.news {
            Some(News::Data(bytes)) => guest.read(vm, &bytes),
            Some(News::Left(_)) => false,
            _ => true,
        };
        if !is_fine {
            let mut guest = self.guests.remove(&from).unwrap();
            let packet = guest
                .line
                .leave(&letter::write_reason("Invalid packet."), now);
            self.port.send(from, &packet);
            client::leave(vm, guest.client);
        }
    }
    /// Someone new.
    fn meet(&mut self, vm: &mut Vm<World>, from: SocketAddr, bytes: &[u8], now: u32) {
        let Some((mut line, letter)) = Line::asked(bytes, now) else {
            return;
        };
        let Ok(letter) = Letter::read(&letter) else {
            return;
        };
        if let Some(mistake) = mistake(vm, &letter) {
            let packet = line.refuse(&letter::write_reason(mistake), now);
            return self.port.send(from, &packet);
        }
        let is_1_40 = letter.is_1_40();
        let person = Person {
            name: free_name(&vm.host, letter.name),
            is_female: !letter.gender.eq_ignore_ascii_case("male"),
            voice: letter.voice.into(),
        };
        let client = client::arrive(vm, person, &port::print(from));
        let packet = line.welcome(&letter::write_welcome(client, MANAGER, is_1_40), now);
        self.port.send(from, &packet);
        let guest = Guest::new(vm, client, line, is_1_40);
        self.guests.insert(from, guest);
    }
}
/// Why someone may not join.
fn mistake(vm: &Vm<World>, letter: &Letter) -> Option<&'static str> {
    let password = vm.global("Server::Password");
    let most = vm.global("Server::MaxPlayers");
    let most = if most.is_empty() {
        USUAL_PLAYERS
    } else {
        to_int(&most) as i32
    };
    let count = vm.host.server.clients.len() as i32;
    letter
        .mistake()
        .or(if !password.is_empty() && letter.password != *password {
            Some("Wrong password.")
        } else if count >= most.min(MOST_PLAYERS) {
            Some("Server is full.")
        } else {
            None
        })
}
/// Two players can't have the same name.
fn free_name(world: &World, name: String) -> std::rc::Rc<str> {
    let is_free = |name: &str| {
        let mut others = world.server.clients.iter();
        !others.any(|client| *client.person.name == *name)
    };
    let more = (1..).map(|i| format!("{name}.{i}"));
    let mut names = std::iter::once(name.clone()).chain(more);
    names.find(|name| is_free(name)).unwrap().into()
}

impl Guest {
    fn settle(&mut self, packet: u32, arrived: bool) {
        self.post.settle(packet, arrived);
        self.pace.settle(packet, arrived);
        self.seen.settle(packet, arrived);
    }
    /// False if it makes no sense.
    fn read(&mut self, vm: &mut Vm<World>, bytes: &[u8]) -> bool {
        let request = match Request::read(bytes, &mut self.known[0]) {
            Ok(request) => request,
            Err(e) => {
                let text = format!("Client {} sent an invalid packet: {e}", self.client);
                vm.print(Level::Warning, text);
                return false;
            }
        };
        self.pace.take(request.rates);
        for event in self.order.sort(request.events.unwrap_or_default()) {
            if let Some((name, args)) = link::called(&event) {
                client::remote(vm, self.client, &name, &args);
            }
        }
        if let Some(wishes) = request.wishes {
            // Most of them came with an earlier packet, too.
            let Some(old) = self.came.checked_sub(wishes.first) else {
                return false;
            };
            let new = wishes.moves.into_iter().skip(old as usize);
            for (wish, item) in new {
                let is_whole = wish.turn.iter().all(|n| n.is_finite());
                let wish = if is_whole { wish } else { Move::default() };
                self.wishes.push_back((wish, item));
                self.came += 1;
            }
        }
        true
    }
    /// The next move takes place. Without one, the player waits.
    fn act(&mut self, vm: &mut Vm<World>) {
        let count = if self.wishes.len() > MOST_WAITING {
            2
        } else {
            1
        };
        let waits = self.wishes.is_empty();
        for i in 0..count {
            let Some((wish, item)) = self.wishes.pop_front() else {
                break;
            };
            self.done += 1;
            if let Some(item) = item {
                let item = item.to_string().into();
                client::remote(vm, self.client, "useItem", &[item]);
            }
            if self.fires != wish.fire {
                self.fires = wish.fire;
                if client::watches(&vm.host, self.client) {
                    client::watcher_fires(vm, self.client, wish.fire);
                }
            }
            client::steer(vm, self.client, wish);
            if i + 1 < count {
                client::hurry(vm, self.client);
            }
        }
        client::hold(&mut vm.host, self.client, waits);
    }
    /// Post what is new, before the packets are written.
    fn prepare(&mut self, vm: &mut Vm<World>, heard: &[Heard]) {
        if std::mem::replace(&mut self.missions, vm.host.server.missions) != vm.host.server.missions
        {
            self.seen.end();
        }
        self.news.tell(vm, self.client, &mut self.post);
        if client::takes_objects(&mut vm.host, self.client) {
            news::paths(&vm.host, &mut self.post);
            self.seen.start();
        }
        let steered = vm.host.server.client_by_id(self.client);
        let steered = steered.and_then(|client| client.control);
        let at = steered.map_or([0.; 3], |id| vm.host.place(id).position);
        for heard in heard {
            let number = |id| self.seen.number(id);
            if let Some(event) = news::heard(&vm.host, heard, at, number) {
                self.post.mention(event);
            }
        }
    }
    /// The next packet, if one is due. In a hurry, only if there is something
    /// to say.
    fn speak(
        &mut self,
        state: &Now<'_>,
        now: u32,
        hurries: bool,
        mistakes: &mut Vec<String>,
    ) -> Option<Vec<u8>> {
        let is_due = |own: &mut Self| own.pace.is_due(now);
        let waits = self.seen.is_loading() && !self.post.is_sent();
        if !self.line.is_open() || self.line.is_full() || !(waits || !hurries && is_due(self)) {
            return None;
        }
        let client = state.world.server.client_by_id(self.client)?;
        let bits = &mut Writer::default();
        let (rates, tells) = self.pace.put();
        packet::write_rates(bits, &rates);
        let most = self.pace.rate.size as usize * 8;
        let known = &mut self.known[1];
        let (events, result) = self.post.fill(bits, known, most);
        mistakes.extend(result.err());

        let view = self.seen.view(state, client, self.done);
        let start = bits.pos;
        bits.flag(true);
        if let Err(e) = wire::write(bits, known, &view, false) {
            bits.back_to(start);
            bits.flag(false);
            mistakes.push(e);
        }
        // The lifts come as soon as the scenery is complete.
        let has_paths = !self.post.has("PathEvent");
        let result = (self.seen).write(state, client, bits, known, most, has_paths);
        mistakes.extend(result.err());
        let (packet, bytes) = self.line.send(&bits.bytes, now)?;
        self.post.sent(packet, events);
        self.pace.sent(packet, tells);
        self.seen.sent(packet);
        Some(bytes)
    }
}
