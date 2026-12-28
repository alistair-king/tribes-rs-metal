//! Playing on a server: joining it, sending what the player does, and leaving.
//! What the server says goes the same way as a recording.
use super::{Mirror, Source, MOST_MOVES};
use crate::{
    matrix::Vector,
    network::{
        greeting::{Greeting, Numbers, PROTOCOL},
        recording::Block,
        wire::{Record, Value},
    },
    sim::{
        connection::SERVER,
        methods::{add_rows, truth, Row},
        net::{Bad, Line, Peer, Wishes},
        serve::open_port,
        Sim,
    },
    vm::{Level, Objects, Vm},
};
use std::{net::SocketAddr, rc::Rc};

/// Milliseconds between two tries, and how many there are. Both are Torque's.
const PATIENCE: u32 = 2500;
const TRIES: u32 = 4;
/// Moves in one packet.
const MOST_SENT: usize = 30;
/// From a server in one tick. An honest one sends about one.
const MOST_PACKETS: usize = 64;
const DEFAULT_PORT: u16 = 28000;

/// A server that hasn't let us in yet.
pub(in crate::sim) struct Joining {
    address: SocketAddr,
    password: String,
    args: Vec<String>,
    numbers: Numbers,
    /// The server has answered once.
    known: bool,
    tries: u32,
    due: u32,
}
/// The server of a running game.
pub(super) struct Online {
    pub peer: Peer<()>,
    /// Packets to read in the next tick.
    pub inbox: Vec<Vec<u8>>,
    /// The server has gone, for this reason.
    pub over: Option<Rc<str>>,
    /// Scripts know that the player has something to steer.
    pub steers: bool,
    /// When the server last asked for a sum over our files.
    pub summed: Option<u32>,
}

/// `IP:127.0.0.1:28000`, with or without the start and the port.
pub(in crate::sim) fn address(text: &str) -> Option<SocketAddr> {
    let text = text.trim();
    let text = match text.get(..3) {
        Some(start) if start.eq_ignore_ascii_case("ip:") => &text[3..],
        _ => text,
    };
    let known = text.parse().ok();
    known.or_else(|| Some((text.parse::<std::net::IpAddr>().ok()?, DEFAULT_PORT).into()))
}

/// What scripts tell the server, or change about the connection.
pub(in crate::sim) enum Outgoing {
    /// With the texts of those arguments that are tags.
    Command(Vec<Rc<str>>, Vec<Option<String>>),
    Event(Record),
    Wishes(Wishes),
    Bad(Bad),
}

impl Vm<Sim> {
    pub(in crate::sim) fn connect(&mut self, a: &[Rc<str>]) -> bool {
        let Some(address) = address(&a[0]) else {
            self.print(Level::Error, format!("{}: not an address", a[0]));
            return false;
        };
        if self.host.mirrored || self.host.find(SERVER).is_some() {
            return false;
        }
        if !self.may_join(address, a) {
            return false;
        }
        if self.host.net.address().is_none() && !open_port(self, 0) {
            return false;
        }
        // Whatever waits was for a connection that never came about.
        self.host.outbox.clear();
        self.host.login.start_over();
        let class = self.host.classes.find("GameConnection").expect("a class");
        let server = self.host.insert(class, SERVER, false);
        self.register_object(server);
        if let Some(group) = self.host.find("ClientConnectionGroup") {
            self.host.add_member(group, server);
        }
        let client = self.host.net.secret((address, self.host.time, "client"));
        self.host.joining = Some(Joining {
            address,
            password: a.get(1).map(|text| text.to_string()).unwrap_or_default(),
            args: a.iter().skip(2).map(|text| text.to_string()).collect(),
            numbers: Numbers { server: 0, client },
            known: false,
            tries: 0,
            due: self.host.time,
        });
        true
    }
    /// Tell the server that the player goes. Otherwise it would wait for more
    /// packets for a while, with the player still standing there.
    pub fn hang_up(&mut self) {
        let is_there = self.host.mirrored || self.host.joining.is_some();
        if let Some(server) = self.host.find(SERVER).filter(|_| is_there) {
            self.delete(server);
        }
    }
    /// A connection goes before the server let us in. It may be about to.
    pub(in crate::sim) fn stop_asking(&mut self, id: u32) {
        if self.host.find(SERVER) != Some(id) {
            return;
        }
        if let Some(joining) = self.host.joining.take().filter(|joining| joining.known) {
            self.host.net.leave(joining.address, joining.numbers, "");
        }
    }
    /// Ask again if there was no answer.
    pub(in crate::sim) fn tick_joining(&mut self) {
        let now = self.host.time;
        let Some(joining) = &mut self.host.joining else {
            return;
        };
        if self.host.net.address().is_none() || now < joining.due {
            return;
        }
        if joining.tries == TRIES {
            return self.stop_joining("onConnectRequestTimedOut", None);
        }
        joining.tries += 1;
        joining.due = now + PATIENCE;
        let greeting = joining.greeting();
        let address = joining.address;
        self.host.net.greet(address, &greeting);
    }
    fn stop_joining(&mut self, call: &str, why: Option<&str>) {
        self.host.joining = None;
        if let Some(server) = self.host.find(SERVER) {
            self.delete(server);
        }
        let args: Vec<_> = why.into_iter().map(|why| why.into()).collect();
        self.call(call, &args);
    }
    /// The server says something about the connection.
    pub(in crate::sim) fn answered(&mut self, from: SocketAddr, greeting: Greeting) {
        if let Greeting::Leave { numbers, why } = &greeting {
            let online = self.host.mirror.as_mut().and_then(|m| m.source.online());
            if let Some(online) = online {
                if online.peer.address == from && online.peer.numbers == *numbers {
                    online.over = Some(why.as_str().into());
                }
            }
            return;
        }
        let joining = self.host.joining.as_mut();
        let Some(joining) = joining.filter(|joining| joining.address == from) else {
            return;
        };
        let own = joining.numbers;
        match greeting {
            Greeting::Answer { numbers, .. } if numbers.client == own.client && !joining.known => {
                joining.known = true;
                joining.numbers = numbers;
                (joining.tries, joining.due) = (0, 0);
                self.tick_joining();
            }
            Greeting::Refuse { client, why } if client == own.client => {
                self.stop_joining("onChallengeRequestRejected", Some(&why));
            }
            Greeting::Reject { numbers, why } if numbers == own => {
                self.stop_joining("onConnectRequestRejected", Some(&why));
            }
            Greeting::Accept { numbers, .. } if numbers == own && joining.known => {
                self.host.joining = None;
                self.enter_server(from, numbers);
            }
            _ => {}
        }
    }
    fn enter_server(&mut self, address: SocketAddr, numbers: Numbers) {
        let Some(server) = self.host.find(SERVER) else {
            return;
        };
        let peer = Peer::new(address, numbers, "packet", self);
        self.host.line = Some(peer.line());
        self.host.mirrored = true;
        self.host.targets.clear();
        let online = Online {
            peer,
            inbox: Vec::new(),
            over: None,
            steers: false,
            summed: None,
        };
        let mirror = Mirror::new(Source::Online(Box::new(online)), server);
        self.host.mirror = Some(Box::new(mirror));
        self.begin_trust();
        self.call("ServerConnectionAccepted", &[]);
    }
    /// A packet that isn't from a player.
    pub(in crate::sim) fn hear_server(&mut self, from: SocketAddr, bytes: Vec<u8>) {
        let online = self.host.mirror.as_mut().and_then(|m| m.source.online());
        if let Some(online) = online.filter(|online| online.peer.address == from) {
            if online.inbox.len() < MOST_PACKETS {
                online.inbox.push(bytes);
            }
        }
    }

    /// Read what the server sent, and carry out the player's next move.
    pub(super) fn tick_online(&mut self, mirror: &mut Mirror) {
        let now = self.host.time;
        let Source::Online(online) = &mut mirror.source else {
            return;
        };
        if !online.peer.is_alive(&mut self.host.net, now) && online.over.is_none() {
            mirror.report.over = true;
            return self.lost("onConnectionToServerTimedOut", None);
        }
        for bytes in std::mem::take(&mut online.inbox) {
            let Source::Online(online) = &mut mirror.source else {
                return;
            };
            if self.host.stops {
                return;
            }
            let received = online.peer.receive(&mut self.host.net, now, &bytes);
            self.host.line = Some(online.peer.line());
            self.record(Block::Packet(&bytes));
            self.record_view();
            mirror.report.packets += 1;
            match received {
                Ok(received) => {
                    if let Some(packet) = received.packet {
                        self.receive(mirror, &packet);
                    }
                }
                Err(reason) => {
                    self.host.net.note(&format!("unread {reason}"));
                    if mirror.report.unread == 0 {
                        let text = format!("The server sent something unknown: {reason}");
                        self.print(Level::Error, text);
                    }
                    mirror.report.unread += 1;
                    mirror.report.fault.get_or_insert(reason);
                }
            }
        }
        let Source::Online(online) = &mut mirror.source else {
            return;
        };
        if online.over.is_none() {
            online.over = self.is_flooded(online.peer.link.backlog());
        }
        if let Some(why) = online.over.take() {
            mirror.report.over = true;
            return self.lost("onConnectionToServerLost", Some(why));
        }
        let steers = self.host.control(mirror.server).is_some();
        let steered = std::mem::replace(&mut online.steers, steers);
        if steers && !steered {
            self.notify(mirror.server, "initialControlSet", &[]);
        }
        self.tick_login();
        // Without an answer, more moves would only pile up.
        if mirror.moves.len() < MOST_SENT {
            let step = self.next_move();
            self.own_move(mirror, crate::sim::serve::packed(&step));
        }
    }
    fn lost(&mut self, call: &str, why: Option<Rc<str>>) {
        let reason = why.as_deref().unwrap_or("no reason");
        self.host.net.note(&format!("over {call} {reason}"));
        self.call(call, &why.into_iter().collect::<Vec<_>>());
    }
    pub(super) fn send_moves(&mut self, mirror: &mut Mirror) {
        let now = self.host.time;
        let first_person = truth(&self.global("firstPerson"));
        let Source::Online(online) = &mut mirror.source else {
            return;
        };
        let more = online.peer.link.backlog() > 0;
        if online.peer.link.is_full() || !(more || online.peer.is_due(now)) {
            return;
        }
        let first = mirror.moves.front().map_or(mirror.next_move, |(n, _)| *n);
        let moves = mirror.moves.iter().take(MOST_SENT);
        let mut fields = vec![
            (
                "firstPerson",
                Value::Number(f64::from(u8::from(first_person))),
            ),
            ("cameraValue", Value::Word(0)),
            ("first", Value::Word(first)),
            ("count", Value::Number(moves.len() as f64)),
        ];
        fields.extend(moves.map(|(_, step)| ("move", Value::Move(*step))));
        let view = Record {
            class: "client",
            fields,
        };
        match online.peer.packet(now, &view, |_, _| Ok(())) {
            Ok(packet) => {
                online.peer.send(&mut self.host.net, now, packet);
                self.record(Block::Sent);
            }
            Err(reason) => {
                mirror.report.fault.get_or_insert(reason);
            }
        }
    }

    fn online(&mut self) -> Option<&mut Online> {
        self.host.mirror.as_mut()?.source.online()
    }
    /// Tell the server what the player points at.
    pub(in crate::sim) fn aim_at(&mut self, target: i32, position: Vector) {
        let mut fields = Vec::new();
        if target >= 0 {
            fields.push(("target", Value::Number(target.into())));
        }
        fields.extend(position.map(|n| ("position", Value::Word(n.to_bits()))));
        self.tell_server(Outgoing::Event(Record {
            class: "SetServerTargetEvent",
            fields,
        }));
    }
    /// A `commandToServer`. False if there is no server elsewhere.
    pub(in crate::sim) fn command_server(&mut self, args: &[Rc<str>]) -> bool {
        if !self.host.mirrored {
            return false;
        }
        let tagged = |arg: &Rc<str>| {
            arg.starts_with('\u{1}')
                .then(|| self.tagged(arg).to_string())
        };
        let texts: Vec<_> = args.iter().map(tagged).collect();
        self.tell_server(Outgoing::Command(args.to_vec(), texts));
        true
    }
    /// The mirror is in use during a tick, so this may wait for its end.
    fn tell_server(&mut self, what: Outgoing) {
        self.host.outbox.push(what);
        self.empty_outbox();
    }
    pub(super) fn empty_outbox(&mut self) {
        if self.host.mirror.is_none() {
            return;
        }
        for what in std::mem::take(&mut self.host.outbox) {
            let Some(Online { peer, .. }) = self.online() else {
                continue;
            };
            match what {
                Outgoing::Command(args, texts) => peer.command(&args, &texts),
                Outgoing::Event(event) => peer.link.post(event),
                Outgoing::Wishes(wishes) => peer.set_wishes(wishes),
                Outgoing::Bad(bad) => peer.bad = bad,
            }
        }
    }
    pub(in crate::sim) fn wish(&mut self, id: u32, wishes: Wishes) {
        if self.host.find(SERVER) == Some(id) {
            self.tell_server(Outgoing::Wishes(wishes));
        }
    }
    pub(in crate::sim) fn set_bad(&mut self, id: u32, bad: Bad) {
        if self.host.find(SERVER) == Some(id) {
            self.tell_server(Outgoing::Bad(bad));
        }
    }
}
impl Sim {
    /// The line to a player or to the server.
    pub(in crate::sim) fn line(&self, id: u32) -> Option<Line> {
        if let Some(guest) = self.net.guests.get(&id) {
            return Some(guest.peer.line());
        }
        self.line.filter(|_| self.find(SERVER) == Some(id))
    }
}
impl Joining {
    fn greeting(&self) -> Greeting {
        if self.known {
            Greeting::Join {
                numbers: self.numbers,
                protocol: PROTOCOL,
                args: self.args.clone(),
            }
        } else {
            Greeting::Ask {
                protocol: PROTOCOL,
                client: self.numbers.client,
                password: self.password.clone(),
            }
        }
    }
}

pub(in crate::sim) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
const CALLS: &[Row] = &[("", "connect", |vm, a| vm.connect(a).into())];
const _: () = assert!(MOST_SENT < MOST_MOVES);
