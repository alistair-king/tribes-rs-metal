//! Packets between this program and others.
use super::{login::hex, serve::Guest, to_int, Sim, TICK};
use crate::{
    engine::vm::Vm,
    network::{
        bits::{Read, Writer},
        greeting::{Greeting, Numbers, PROTOCOL},
        link::{Link, Received},
        packet::Rate,
        query::Letter,
        recording,
        wire::{Known, Record, Value},
    },
};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    hash::{BuildHasher, RandomState},
    io::{self, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    path::Path,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

/// Whether an address is on this Mac or in the same local network. `agreed` is
/// the only other one we talk to.
fn is_near(address: &SocketAddr) -> bool {
    match address.ip() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(_) => false,
    }
}

/// More than any Mac has.
const MOST_NETWORKS: usize = 16;
extern "C" {
    fn network_broadcasts(addresses: *mut u32, most: i32) -> i32;
}

/// Longer than any packet of the original.
const LONGEST: usize = 1500;
/// Milliseconds of silence before we ask for a sign of life, and how often we
/// ask. Both are Torque's.
const SILENCE: u32 = 4500;
const MOST_ASKS: u32 = 15;
/// The original divides this by packets per second.
/// How much later a packet comes that others overtake: a packet or two.
const SLOW: u32 = 40;
const SECOND: u32 = 1024;
/// Until both sides agree.
/// The original never sends packets of more than 1500 bytes.
const FILE_RATE: Rate = Rate {
    pause: TICK,
    size: 1000,
};
const FIRST_RATE: Rate = Rate {
    pause: 102,
    size: 200,
};
/// Packets read at once, so that nobody can keep us busy forever.
const MOST_AT_ONCE: usize = 512;
/// How much of the time of a round trip counts for the shown one.
const SMOOTH: f32 = 0.1;

pub(super) struct Net {
    socket: Option<UdpSocket>,
    /// Held back to look like a slow network, by the time to send them.
    late: BTreeMap<(u32, u32), (SocketAddr, Vec<u8>)>,
    held: u32,
    /// When the last of them arrives at each address.
    last: BTreeMap<SocketAddr, u32>,
    /// Decides which packets get lost on purpose.
    dice: u32,
    secret: RandomState,
    /// The player agreed to this server outside the local network.
    pub agreed: Option<SocketAddr>,
    /// Servers of the list. We only ask these about themselves.
    pub listed: HashSet<SocketAddr>,
    /// Where to write down all packets, to study a connection later.
    log: Option<File>,
    /// Others may join.
    pub open: bool,
    /// The server is between two missions.
    pub cycling: bool,
    /// Players elsewhere, by their connection objects.
    pub guests: BTreeMap<u32, Guest>,
    /// Turns bits of arriving packets around, for tests.
    #[cfg(test)]
    pub noise: Option<u32>,
}
impl Default for Net {
    fn default() -> Self {
        Self {
            socket: None,
            late: BTreeMap::new(),
            held: 0,
            last: BTreeMap::new(),
            dice: 1,
            secret: RandomState::new(),
            agreed: None,
            listed: HashSet::new(),
            log: None,
            open: false,
            cycling: false,
            guests: BTreeMap::new(),
            #[cfg(test)]
            noise: None,
        }
    }
}
impl Net {
    pub fn may_talk(&self, to: &SocketAddr) -> bool {
        is_near(to) || self.agreed == Some(*to)
    }
    pub fn may_ask(&self, to: &SocketAddr) -> bool {
        self.may_talk(to) || self.listed.contains(to)
    }
    pub fn bind(&mut self, address: Ipv4Addr, port: u16) -> io::Result<()> {
        // The old one has to go first, as it may have the same port.
        self.socket = None;
        let socket = UdpSocket::bind((address, port))?;
        socket.set_nonblocking(true)?;
        socket.set_broadcast(true)?;
        self.socket = Some(socket);
        Ok(())
    }
    pub fn address(&self) -> Option<SocketAddr> {
        self.socket.as_ref()?.local_addr().ok()
    }
    /// Whatever arrived since the last time.
    pub fn take(&mut self) -> Vec<(SocketAddr, Vec<u8>)> {
        let mut packets = Vec::new();
        let mut buffer = [0; LONGEST];
        for _ in 0..MOST_AT_ONCE {
            let Some(socket) = &self.socket else { break };
            match socket.recv_from(&mut buffer) {
                Ok((size, from))
                    if self.may_talk(&from)
                        || self.may_ask(&from)
                            && matches!(Letter::read(&buffer[..size]), Ok(Some(_))) =>
                {
                    packets.push((from, buffer[..size].to_vec()));
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                // Someone's port is closed. That comes up as a timeout.
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
                Err(_) => break,
            }
        }
        #[cfg(test)]
        for (_, bytes) in &mut packets {
            self.disturb(bytes);
        }
        for (from, bytes) in &packets {
            self.note_packet("from", from, bytes);
        }
        packets
    }
    #[cfg(test)]
    fn disturb(&mut self, bytes: &mut [u8]) {
        use crate::engine::vm::random;
        let Some(dice) = self.noise.as_mut().filter(|_| !bytes.is_empty()) else {
            return;
        };
        // Mostly one bit, or the rest of the packet makes no sense either.
        for _ in 0..[0, 0, 0, 1, 1, 1, 1, 3][(random(dice) >> 8) as usize % 8] {
            let bit = random(dice) as usize % (bytes.len() * 8);
            bytes[bit / 8] ^= 1 << (bit % 8);
        }
    }
    /// A packet may get lost, so whether it left doesn't matter either.
    pub fn send(&self, to: SocketAddr, bytes: &[u8]) {
        if let Some(socket) = self.socket.as_ref().filter(|_| self.may_talk(&to)) {
            let _ = socket.send_to(bytes, to);
            self.note_packet("to", &to, bytes);
        }
    }
    fn note_packet(&self, way: &str, other: &SocketAddr, bytes: &[u8]) {
        if self.log.is_some() {
            self.note(&format!("{way} {other} {}", hex(bytes)));
        }
    }
    /// Add a line to the log. A full disk is no reason to stop the game.
    pub fn note(&self, text: &str) {
        let Some(mut log) = self.log.as_ref() else {
            return;
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.unwrap_or_default().as_millis();
        let _ = log.write_all(format!("{now} {text}\n").as_bytes());
    }
    /// Ask a server about itself.
    pub fn ask(&self, to: SocketAddr, bytes: &[u8]) {
        if let Some(socket) = self.socket.as_ref().filter(|_| self.may_ask(&to)) {
            let _ = socket.send_to(bytes, to);
        }
    }
    /// To every program in the local networks that listens at this port.
    pub fn send_around(&self, port: u16, bytes: &[u8]) {
        let Some(socket) = &self.socket else { return };
        let mut all = [0; MOST_NETWORKS];
        if self.address().is_some_and(|own| !own.ip().is_loopback()) {
            // SAFETY: the call writes no more numbers than there is room for.
            unsafe { network_broadcasts(all.as_mut_ptr(), MOST_NETWORKS as i32) };
        }
        let networks = all.iter().filter(|address| **address != 0);
        let networks = networks.map(|address| (Ipv4Addr::from(*address), port).into());
        let sent = networks.filter(|to| is_near(to) && socket.send_to(bytes, *to).is_ok());
        if sent.count() == 0 {
            // Without a network there may still be another copy on this Mac.
            let _ = socket.send_to(bytes, (Ipv4Addr::LOCALHOST, port));
        }
    }
    pub fn greet(&self, to: SocketAddr, greeting: &Greeting) {
        self.send(to, &greeting.write());
    }
    /// Send through the network that a script asked for.
    fn send_badly(&mut self, now: u32, to: SocketAddr, bytes: Vec<u8>, bad: Bad) {
        if self.chance() < bad.loss {
            return;
        }
        if bad.twice > 0. && self.chance() < bad.twice {
            self.send_later(now, to, bytes.clone(), bad);
        }
        self.send_later(now, to, bytes, bad);
    }
    fn send_later(&mut self, now: u32, to: SocketAddr, bytes: Vec<u8>, bad: Bad) {
        let mut due = now + bad.delay;
        if bad.jitter > 0 {
            due += (self.chance() * bad.jitter as f32) as u32;
        }
        if bad.slow > 0. && self.chance() < bad.slow {
            due += SLOW;
        } else if bad.jitter > 0 {
            let last = self.last.entry(to).or_default();
            due = due.max(*last);
            *last = due;
        }
        if due == now {
            return self.send(to, &bytes);
        }
        self.held += 1;
        self.late.insert((due, self.held), (to, bytes));
    }
    /// From 0 to 1.
    fn chance(&mut self) -> f32 {
        self.dice = (u64::from(self.dice) * 48271 % 0x7fff_ffff) as u32;
        self.dice as f32 / 0x7fff_ffff as f32
    }
    pub fn send_late(&mut self, now: u32) {
        while let Some(first) = self.late.first_entry() {
            if first.key().0 > now {
                break;
            }
            let (to, bytes) = first.remove();
            self.send(to, &bytes);
        }
    }
    /// A number that nobody else can guess.
    pub fn secret(&self, about: impl std::hash::Hash) -> u32 {
        self.secret.hash_one(about) as u32
    }
}

impl Vm<Sim> {
    /// Write all packets to a new file. They hold what others say in the chat.
    pub fn log_packets(&mut self, file: &Path) -> io::Result<()> {
        self.host.net.log = Some(File::create_new(file)?);
        Ok(())
    }
}

/// What `setSimulatedNetParams` asks for.
#[derive(Clone, Copy, Default)]
pub(super) struct Bad {
    /// The part of the packets that get lost.
    pub loss: f32,
    /// Milliseconds.
    pub delay: u32,
    /// Up to this many more. Those behind a slow packet wait for it, so they
    /// arrive in bunches.
    pub jitter: u32,
    /// The part of the packets that others overtake.
    pub slow: f32,
    /// The part of the packets that arrive twice.
    pub twice: f32,
}

/// What a player's program asks for in `$pref::Net`.
#[derive(Clone, Copy)]
pub(super) struct Wishes {
    /// Milliseconds between two packets to a server.
    pub to_server: u32,
    /// The most that may come from a server.
    pub most: Rate,
}
impl Wishes {
    /// The limits are the original's.
    pub fn new(vm: &Vm<Sim>) -> Self {
        let wish = |name: &str, low, high| {
            to_int(&vm.global(&format!("pref::Net::{name}"))).clamp(low, high)
        };
        Self {
            to_server: SECOND / wish("PacketRateToServer", 8, 32),
            most: Rate {
                pause: SECOND / wish("PacketRateToClient", 1, 32),
                size: wish("PacketSize", 200, 450),
            },
        }
    }
}
/// What we want to know again about a packet we sent.
pub(super) struct Trip<P> {
    sent: u32,
    /// Which of the rates it announced.
    rates: [bool; 2],
    pub more: P,
}

/// One program at the other end. `P` is what the link remembers about packets.
pub(super) struct Peer<P> {
    pub link: Link<Trip<P>>,
    pub address: SocketAddr,
    pub numbers: Numbers,
    pub bad: Bad,
    /// When we last heard from it, and how often we asked since then.
    heard: u32,
    asks: u32,
    /// Milliseconds for the way there and back, and the part that gets lost.
    pub trip: f32,
    pub lost: f32,
    wishes: Wishes,
    /// How we send. The other side sets this, within our own limits.
    rate: Rate,
    /// If the other side has to hear of our rate and of our limits.
    news: [bool; 2],
    /// It is a server, so the pause is up to us.
    serves: bool,
    sent: u32,
}
/// What scripts may ask about a connection.
#[derive(Clone, Copy)]
pub(super) struct Line {
    pub address: SocketAddr,
    /// Milliseconds there and back.
    pub trip: u32,
    /// How much gets lost, in percent.
    pub lost: u32,
}
impl<P> Peer<P> {
    pub fn line(&self) -> Line {
        Line {
            address: self.address,
            trip: self.trip as u32,
            lost: (self.lost * 100.) as u32,
        }
    }
    pub fn new(address: SocketAddr, numbers: Numbers, reads: &'static str, vm: &Vm<Sim>) -> Self {
        let now = vm.host.time;
        let wheels = [0; 2].map(|_| recording::wheels(vm.files.clone()));
        Self {
            link: Link::new(PROTOCOL, numbers.odd(), reads, wheels),
            address,
            numbers,
            bad: Bad::default(),
            heard: now,
            asks: 0,
            trip: 0.,
            lost: 0.,
            wishes: Wishes::new(vm),
            rate: FIRST_RATE,
            news: [false, true],
            serves: reads == "packet",
            sent: 0,
        }
    }
    /// No program at all, but a file. It gets a packet in every tick.
    pub fn file(vm: &Vm<Sim>) -> Self {
        let nowhere = SocketAddr::from(([0; 4], 0));
        let numbers = Numbers {
            server: 0,
            client: 0,
        };
        Self {
            rate: FILE_RATE,
            news: [false; 2],
            ..Self::new(nowhere, numbers, "client", vm)
        }
    }
    pub fn receive(&mut self, net: &mut Net, now: u32, bytes: &[u8]) -> Read<Received<Trip<P>>> {
        let received = self.link.receive(bytes)?;
        (self.heard, self.asks) = (now, 0);
        for fate in &received.fates {
            let lost = if fate.arrived { 0. } else { 1. };
            self.lost += (lost - self.lost) * SMOOTH;
            if fate.arrived {
                let trip = (now - fate.rest.sent) as f32;
                self.trip += (trip - self.trip) * SMOOTH;
            } else {
                for (news, had) in self.news.iter_mut().zip(fate.rest.rates) {
                    *news |= had;
                }
            }
        }
        if let Some(packet) = &received.packet {
            self.agree(packet.rates);
        }
        if received.asked {
            let answer = self.link.sign(true);
            net.send_badly(now, self.address, answer, self.bad);
        }
        Ok(received)
    }
    /// Ask for a sign of life after a while. False if there was none for long.
    pub fn is_alive(&mut self, net: &mut Net, now: u32) -> bool {
        if now - self.heard > SILENCE * (self.asks + 1) {
            self.asks += 1;
            let question = self.link.sign(false);
            net.send_badly(now, self.address, question, self.bad);
        }
        self.asks <= MOST_ASKS
    }
    fn agree(&mut self, [theirs, most]: [Option<Rate>; 2]) {
        self.rate = theirs.unwrap_or(self.rate);
        let Some(most) = most else { return };
        let own = self.wishes.most;
        let both = Rate {
            pause: most.pause.max(own.pause),
            size: most.size.min(own.size),
        };
        if both != self.rate {
            self.rate = both;
            self.news[0] = true;
        }
    }
    /// The player moved a slider.
    pub fn set_wishes(&mut self, wishes: Wishes) {
        self.news[1] |= wishes.most != self.wishes.most;
        self.wishes = wishes;
    }
    fn pause(&self) -> u32 {
        match self.serves {
            true => self.wishes.to_server,
            false => self.rate.pause,
        }
    }
    /// Bytes in a packet.
    pub fn size(&self) -> usize {
        self.rate.size as usize
    }
    /// Whether it is time for another packet.
    pub fn is_due(&self, now: u32) -> bool {
        !self.link.is_full() && now >= self.sent + self.pause()
    }
    /// The next packet, which is due now.
    pub fn packet(
        &mut self,
        now: u32,
        view: &Record,
        more: impl FnOnce(&mut Writer, &mut Known) -> Read<P>,
    ) -> Read<Vec<u8>> {
        // Keep to the rhythm, even if it is no multiple of a tick.
        let pause = self.pause();
        self.sent = (self.sent + pause).clamp(now.saturating_sub(pause), now);
        let news = std::mem::take(&mut self.news);
        let rates = [
            news[0].then_some(self.rate),
            news[1].then_some(self.wishes.most),
        ];
        self.link.send(self.size(), rates, view, |bits, known| {
            Ok(Trip {
                sent: now,
                rates: news,
                more: more(bits, known)?,
            })
        })
    }
    pub fn send(&self, net: &mut Net, now: u32, packet: Vec<u8>) {
        net.send_badly(now, self.address, packet, self.bad);
    }
    pub fn leave(&self, net: &Net, why: &str) {
        let greeting = Greeting::Leave {
            numbers: self.numbers,
            why: why.into(),
        };
        // This one isn't sent again, so make it likely that one arrives.
        (0..3).for_each(|_| net.greet(self.address, &greeting));
    }
    /// A command for the scripts on the other side. The first argument is its
    /// name. Those that are tags come with their texts.
    pub fn command(&mut self, args: &[Rc<str>], texts: &[Option<String>]) {
        let mut fields = vec![("count", Value::Number(args.len() as f64))];
        for (arg, text) in args.iter().zip(texts) {
            let number = arg.parse::<i32>().ok();
            let number = number.filter(|n| *n > i32::MIN && n.to_string() == **arg);
            fields.push((
                "arg",
                match (text, number) {
                    (Some(text), _) => self.link.tag(text),
                    (None, Some(n)) => Value::Number(n.into()),
                    (None, None) => Value::Text(arg.to_string()),
                },
            ));
        }
        self.link.post(Record {
            class: "RemoteCommandEvent",
            fields,
        });
    }
}
