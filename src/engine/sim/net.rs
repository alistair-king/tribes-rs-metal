//! Packets between this program and others.
use super::serve::Guest;
use crate::{
    engine::vfs::Vfs,
    network::{
        bits::{Read, Writer},
        greeting::{Greeting, Numbers, PROTOCOL},
        link::{Link, Received},
        recording,
        wire::{Known, Record, Value},
    },
};
use std::{
    collections::BTreeMap,
    hash::{BuildHasher, RandomState},
    io,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    rc::Rc,
};

/// Longer than any packet of the original.
const LONGEST: usize = 1500;
/// Milliseconds of silence before we ask for a sign of life, and how often we
/// ask. Both are Torque's.
const SILENCE: u32 = 4500;
const MOST_ASKS: u32 = 15;
/// How much of the time of a round trip counts for the shown one.
const SMOOTH: f32 = 0.1;

pub(super) struct Net {
    socket: Option<UdpSocket>,
    /// Held back to look like a slow network, by the time to send them.
    late: BTreeMap<(u32, u32), (SocketAddr, Vec<u8>)>,
    held: u32,
    /// Decides which packets get lost on purpose.
    dice: u32,
    secret: RandomState,
    /// Others may join.
    pub open: bool,
    /// The server is between two missions.
    pub cycling: bool,
    /// Players elsewhere, by their connection objects.
    pub guests: BTreeMap<u32, Guest>,
}
impl Default for Net {
    fn default() -> Self {
        Self {
            socket: None,
            late: BTreeMap::new(),
            held: 0,
            dice: 1,
            secret: RandomState::new(),
            open: false,
            cycling: false,
            guests: BTreeMap::new(),
        }
    }
}
impl Net {
    pub fn bind(&mut self, address: Ipv4Addr, port: u16) -> io::Result<()> {
        // The old one has to go first, as it may have the same port.
        self.socket = None;
        let socket = UdpSocket::bind((address, port))?;
        socket.set_nonblocking(true)?;
        self.socket = Some(socket);
        Ok(())
    }
    pub fn address(&self) -> Option<SocketAddr> {
        self.socket.as_ref()?.local_addr().ok()
    }
    /// Whatever arrived since the last time.
    pub fn take(&self) -> Vec<(SocketAddr, Vec<u8>)> {
        let mut packets = Vec::new();
        let mut buffer = [0; LONGEST];
        while let Some(socket) = &self.socket {
            match socket.recv_from(&mut buffer) {
                Ok((size, from)) => packets.push((from, buffer[..size].to_vec())),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                // Someone's port is closed. That comes up as a timeout.
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
                Err(_) => break,
            }
        }
        packets
    }
    /// A packet may get lost, so whether it left doesn't matter either.
    pub fn send(&self, to: SocketAddr, bytes: &[u8]) {
        if let Some(socket) = &self.socket {
            let _ = socket.send_to(bytes, to);
        }
    }
    pub fn greet(&self, to: SocketAddr, greeting: &Greeting) {
        self.send(to, &greeting.write());
    }
    /// Send through the network that a script asked for.
    fn send_badly(&mut self, now: u32, to: SocketAddr, bytes: Vec<u8>, bad: Bad) {
        self.dice = (u64::from(self.dice) * 48271 % 0x7fff_ffff) as u32;
        if (self.dice as f32) < bad.loss * 0x7fff_ffff as f32 {
            return;
        }
        if bad.delay == 0 {
            return self.send(to, &bytes);
        }
        self.held += 1;
        self.late.insert((now + bad.delay, self.held), (to, bytes));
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

/// What `setSimulatedNetParams` asks for.
#[derive(Clone, Copy, Default)]
pub(super) struct Bad {
    /// The part of the packets that get lost.
    pub loss: f32,
    /// Milliseconds.
    pub delay: u32,
}

/// One program at the other end. `P` is what the link remembers about packets.
pub(super) struct Peer<P> {
    pub link: Link<(u32, P)>,
    pub address: SocketAddr,
    pub numbers: Numbers,
    pub bad: Bad,
    /// When we last heard from it, and how often we asked since then.
    heard: u32,
    asks: u32,
    /// Milliseconds for the way there and back, and the part that gets lost.
    pub trip: f32,
    pub lost: f32,
    /// How often we send, in milliseconds, and how much at a time.
    pub pause: u32,
    pub size: usize,
    sent: u32,
}
impl<P> Peer<P> {
    pub fn new(
        address: SocketAddr,
        numbers: Numbers,
        reads: &'static str,
        files: &Vfs,
        now: u32,
    ) -> Self {
        let wheels = [0; 2].map(|_| recording::wheels(files.clone()));
        Self {
            link: Link::new(PROTOCOL, numbers.odd(), reads, wheels),
            address,
            numbers,
            bad: Bad::default(),
            heard: now,
            asks: 0,
            trip: 0.,
            lost: 0.,
            pause: 32,
            size: 450,
            sent: 0,
        }
    }
    pub fn receive(&mut self, net: &mut Net, now: u32, bytes: &[u8]) -> Read<Received<(u32, P)>> {
        let received = self.link.receive(bytes)?;
        (self.heard, self.asks) = (now, 0);
        for fate in &received.fates {
            let lost = if fate.arrived { 0. } else { 1. };
            self.lost += (lost - self.lost) * SMOOTH;
            if fate.arrived {
                let trip = (now - fate.rest.0) as f32;
                self.trip += (trip - self.trip) * SMOOTH;
            }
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
    /// Whether it is time for another packet.
    pub fn is_due(&self, now: u32) -> bool {
        !self.link.is_full() && now >= self.sent + self.pause
    }
    pub fn send(
        &mut self,
        net: &mut Net,
        now: u32,
        rates: [Option<u32>; 2],
        view: &Record,
        more: impl FnOnce(&mut Writer, &mut Known) -> Read<P>,
    ) -> Read<()> {
        // Keep to the rhythm, even if it is no multiple of a tick.
        self.sent = (self.sent + self.pause).clamp(now.saturating_sub(self.pause), now);
        let bytes = self.link.send(self.size, rates, view, |bits, known| {
            Ok((now, more(bits, known)?))
        })?;
        net.send_badly(now, self.address, bytes, self.bad);
        Ok(())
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
