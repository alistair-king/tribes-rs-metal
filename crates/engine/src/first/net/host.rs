//! The players elsewhere who are on the server in this program.
use super::{
    letter::{self, Letter},
    line::{Line, News, Silence},
    link::{self, Order, Post},
    packet::{self, Request, Wish},
    port::{self, Port},
    Pace,
};
use crate::{
    first::{
        client::{self, Person},
        player::Move,
        world::{World, MANAGER},
    },
    network::{
        bits::Writer,
        wire::{Known, FIRST},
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
    wishes: VecDeque<Wish>,
    /// How many moves came, and how many of them took place.
    came: u32,
    done: u32,
    /// The fire button is down.
    fires: bool,
}
impl Guest {
    fn new(vm: &Vm<World>, client: u32, line: Line) -> Self {
        let known = [(); 2].map(|_| Known {
            protocol: FIRST,
            ..Known::default()
        });
        Self {
            client,
            line,
            order: Order::default(),
            post: Post::default(),
            known,
            pace: Pace::new(vm),
            wishes: VecDeque::new(),
            came: 0,
            done: 0,
            fires: false,
        }
    }
}

/// Let others join, if they can reach this program.
pub(in crate::first) fn open(vm: &mut Vm<World>, port: &str) {
    let Some(address) = vm.host.net.address else {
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
        host.take(vm, from, &bytes, now);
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
    host.guests.retain(|address, guest| {
        if vm.host.server.client_by_id(guest.client).is_none() {
            let reason = vm.host.net.farewells.remove(&guest.client);
            let reason = letter::write_reason(&reason.unwrap_or_default());
            host.port.send(*address, &guest.line.leave(&reason, now));
            return false;
        }
        if let Some(packet) = guest.speak(vm, now) {
            host.port.send(*address, &packet);
        }
        true
    });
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
    #[cfg(test)]
    pub fn address(&self) -> Option<SocketAddr> {
        self.port.address()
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
        let person = Person {
            name: free_name(&vm.host, letter.name),
            is_female: !letter.gender.eq_ignore_ascii_case("male"),
            voice: letter.voice.into(),
        };
        let client = client::arrive(vm, person, &port::print(from));
        let packet = line.welcome(&letter::write_welcome(client, MANAGER), now);
        self.port.send(from, &packet);
        let guest = Guest::new(vm, client, line);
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
    fn speak(&mut self, vm: &mut Vm<World>, now: u32) -> Option<Vec<u8>> {
        let client = vm.host.server.client_mut(self.client)?;
        for call in std::mem::take(&mut client.calls) {
            self.post.push(link::remote(&call[0], &call[1..]));
        }
        if !self.line.is_open() || self.line.is_full() || !self.pace.is_due(now) {
            return None;
        }
        let bits = &mut Writer::default();
        let (rates, tells) = self.pace.put();
        packet::write_rates(bits, &rates);
        let most = self.pace.rate.size as usize * 8;
        let (events, result) = self.post.fill(bits, &mut self.known[1], most);
        if let Err(e) = result {
            vm.print(Level::Warning, format!("A message can't be sent: {e}"));
        }
        bits.flag(false);
        bits.flag(false);
        let (packet, bytes) = self.line.send(&bits.bytes, now)?;
        self.post.sent(packet, events);
        self.pace.sent(packet, tells);
        Some(bytes)
    }
}
