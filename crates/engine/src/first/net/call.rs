//! The connection of this player to another server.
use super::{
    letter::{self, Letter},
    line::{Line, News, Silence},
    link::{self, Link, Packet, Post},
    packet::{self, Wish, Wishes, MOST_WISHES},
    port::Port,
    Pace,
};
use crate::{
    first::{player::Move, world::World},
    network::{
        bits::Writer,
        wire::{Known, FIRST},
    },
    vm::Vm,
};
use std::{
    collections::VecDeque,
    hash::{BuildHasher, RandomState},
    io,
    net::{Ipv4Addr, SocketAddr},
    rc::Rc,
};

pub struct Call {
    port: Port,
    to: SocketAddr,
    line: Line,
    link: Link,
    post: Post,
    /// What the server knows, as far as our messages need it.
    known: Known,
    pace: Pace,
    /// The number of the next move.
    count: u32,
    wishes: Vec<Wish>,
    /// Numbers of the items to use, one with each move.
    items: VecDeque<u8>,
}
/// What the server says.
pub enum Said {
    /// We are in, with this number.
    Welcome(u32),
    Refused(String),
    Packet(Packet),
    /// It is over, and why.
    Dropped(String),
    Silent,
}
/// A number that nobody else can guess.
fn key() -> u32 {
    RandomState::new().hash_one(0) as u32
}
impl Call {
    /// Whoever calls this has to make sure that `to` may be reached.
    pub fn begin(vm: &Vm<World>, to: SocketAddr) -> io::Result<Self> {
        let own = if to.ip().is_loopback() {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        let mut port = Port::open(own, 0)?;
        port.log = vm.host.net.log.clone();
        port.trust(to);
        let text = |name: &str| vm.global(name).to_string();
        let person = ["Name", "Gender", "Voice", "SkinBase"];
        let person = person.map(|name| text(&format!("PCFG::{name}")));
        let letter = Letter::new(text("Server::JoinPassword"), person);
        let (line, packet) = Line::ask(key(), &letter.write(), vm.host.net.time);
        port.send(to, &packet);
        Ok(Self {
            port,
            to,
            line,
            link: Link::default(),
            post: Post::default(),
            known: Known {
                protocol: FIRST,
                ..Known::default()
            },
            pace: Pace::new(vm),
            count: 0,
            wishes: Vec::new(),
            items: VecDeque::new(),
        })
    }
    /// All that the server said since the last tick.
    pub fn listen(&mut self, now: u32) -> Vec<Said> {
        let mut said = Vec::new();
        for (from, bytes) in self.port.take() {
            if from != self.to {
                continue;
            }
            let arrival = self.line.receive(&bytes, now);
            for (packet, arrived) in arrival.fates {
                self.post.settle(packet, arrived);
                self.pace.settle(packet, arrived);
            }
            if let Some(answer) = arrival.answer {
                self.port.send(self.to, &answer);
            }
            said.extend(arrival.news.and_then(|news| match news {
                News::Welcome(data) => Some(self.enter(&data)),
                News::Refused(why) => Some(Said::Refused(letter::read_reason(&why))),
                News::Left(why) => Some(Said::Dropped(letter::read_reason(&why))),
                News::Joined => None,
                News::Data(bytes) => Some(match self.link.receive(&bytes) {
                    Ok(packet) => {
                        self.pace.take(packet.rates);
                        Said::Packet(packet)
                    }
                    Err(e) => Said::Dropped(format!("Invalid packet: {e}")),
                }),
            }));
        }
        match self.line.wait(now) {
            Ok(Some(packet)) => self.port.send(self.to, &packet),
            Ok(None) => {}
            Err(Silence) if said.is_empty() => said.push(Said::Silent),
            Err(Silence) => {}
        }
        said
    }
    /// The server lets us in, and says how it speaks.
    fn enter(&mut self, welcome: &[u8]) -> Said {
        match letter::read_welcome(welcome) {
            Ok((client, is_1_40)) => {
                self.known.is_1_40 = is_1_40;
                self.link.known.is_1_40 = is_1_40;
                Said::Welcome(client)
            }
            Err(e) => Said::Dropped(e),
        }
    }
    /// Run a function of the server.
    pub fn ask(&mut self, name: &str, args: &[Rc<str>]) {
        let item = args.first().and_then(|item| item.parse().ok());
        match item.filter(|_| name.eq_ignore_ascii_case("useItem")) {
            Some(item) => self.items.push_back(item),
            None => self.post.push(link::remote(name, args)),
        }
    }
    /// The server gets all moves until it says that it knows them.
    pub fn go(&mut self, wish: Move) {
        self.wishes.push((wish, self.items.pop_front()));
        self.count += 1;
    }
    /// Too many moves are on their way to add another one.
    pub fn is_full(&self) -> bool {
        self.wishes.len() >= MOST_WISHES
    }
    /// The server did all moves before this one.
    pub fn done(&mut self, count: u32) {
        let first = self.count - self.wishes.len() as u32;
        let done = count.saturating_sub(first) as usize;
        self.wishes.drain(..done.min(self.wishes.len()));
    }
    /// Send what there is to say. `wide` is how much the player sees, and
    /// `is_outside` whether they look from behind.
    pub fn speak(&mut self, now: u32, wide: f32, is_outside: bool) {
        if !self.line.is_open() || self.line.is_full() || !self.pace.is_due(now) {
            return;
        }
        let bits = &mut Writer::default();
        let (rates, tells) = self.pace.put();
        packet::write_rates(bits, &rates);
        let most = self.pace.rate.size as usize * 8;
        let (events, _) = self.post.fill(bits, &mut self.known, most);
        bits.flag(true);
        let wishes = Wishes {
            wide,
            is_outside,
            first: self.count - self.wishes.len() as u32,
            moves: self.wishes.clone(),
        };
        wishes.write(bits, self.known.is_1_40);
        // Only a server has objects.
        bits.flag(false);
        if let Some((packet, bytes)) = self.line.send(&bits.bytes, now) {
            self.port.send(self.to, &bytes);
            self.post.sent(packet, events);
            self.pace.sent(packet, tells);
        }
    }
    pub fn leave(&mut self, now: u32) {
        let packet = self.line.leave(&letter::write_reason(""), now);
        self.port.send(self.to, &packet);
    }
}
