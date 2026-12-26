//! The server's side of connections: who may join, what players send, and
//! what goes out to them.
use super::{
    super::{
        connection,
        goals::Kind,
        input::Move,
        methods::{add_rows, this, truth, Row},
        net::{Bad, Peer, Wishes},
        Sim,
    },
    guest::{Asked, Ghosting, Guest, MOST_STEPS},
};
use crate::{
    engine::{
        matrix::Vector,
        vfs::BASE,
        vm::{
            number::{to_float, to_int},
            Level, Objects, Vm,
        },
    },
    network::{
        greeting::{Greeting, Numbers, PROTOCOL},
        query::Letter,
        recording,
        wire::{Record, Value},
    },
};
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    rc::Rc,
};

/// The original listens here unless scripts say otherwise.
const PORT: u16 = 28000;
/// Moves that wait for their turn.
const MOST_WAITING: usize = 32;
/// Milliseconds that someone with other files can stay at most.
const MOST_PATIENCE: u32 = 120_000;
const CYCLING: &str = "Server is cycling missions.  Please try to connect in a moment.";
const TIMED_OUT: &str = "TimedOut";
const LEFT: &str = "Left the game";

/// Moves of players elsewhere, by the object that carries them out. An object
/// without any stands still until its player is heard of again.
pub(in crate::engine::sim) type Steps = HashMap<u32, Vec<Move>>;

impl Vm<Sim> {
    /// Everything that arrived since the last tick.
    pub(in crate::engine::sim) fn listen(&mut self) {
        self.host.net.send_late(self.host.time);
        for (from, bytes) in self.host.net.take() {
            if let Ok(Some(letter)) = Letter::read(&bytes) {
                self.queried(from, letter);
                continue;
            }
            match Greeting::read(&bytes) {
                Ok(Some(greeting)) => self.greeted(from, greeting),
                Ok(None) => {
                    if let Some(id) = self.guest_at(from) {
                        self.hear_guest(id, &bytes);
                    } else {
                        self.hear_server(from, bytes);
                    }
                }
                // Anyone can send anything here.
                Err(_) => {}
            }
        }
    }
    fn guest_at(&self, address: SocketAddr) -> Option<u32> {
        let mut guests = self.host.net.guests.iter();
        guests
            .find(|(_, guest)| guest.peer.address == address)
            .map(|(id, _)| *id)
    }
    fn greeted(&mut self, from: SocketAddr, greeting: Greeting) {
        match greeting {
            Greeting::Ask {
                protocol,
                client,
                password,
            } if self.host.net.open => {
                let why = if protocol < PROTOCOL {
                    Some("CHR_PROTOCOL")
                } else if protocol > PROTOCOL {
                    Some("CHR_PROTOCOL_SERVER")
                } else if password != *self.global("Host::Password") {
                    Some("PASSWORD")
                } else if self.host.net.cycling {
                    Some(CYCLING)
                } else {
                    None
                };
                let server = self.host.net.secret((from, client));
                let answer = match why {
                    Some(why) => Greeting::Refuse {
                        client,
                        why: why.into(),
                    },
                    None => {
                        let old = self.guest_at(from);
                        if let Some(guest) = old.and_then(|id| self.host.net.guests.get_mut(&id)) {
                            guest.again = Some(client);
                        }
                        Greeting::Answer {
                            protocol: PROTOCOL,
                            numbers: Numbers { server, client },
                        }
                    }
                };
                self.host.net.greet(from, &answer);
            }
            Greeting::Join {
                numbers,
                protocol,
                args,
            } if self.host.net.open => {
                self.welcome(from, numbers, protocol, &args);
            }
            Greeting::Leave { numbers, .. } if self.guest_at(from).is_some() => {
                let id = self.guest_at(from).expect("a guest");
                if self.host.net.guests[&id].peer.numbers == numbers {
                    self.dismiss(id, LEFT, false);
                }
            }
            greeting => self.answered(from, greeting),
        }
    }
    fn welcome(&mut self, from: SocketAddr, numbers: Numbers, protocol: u32, args: &[String]) {
        let accept = |id| Greeting::Accept {
            numbers,
            protocol: PROTOCOL,
            id,
        };
        let old = self.guest_at(from);
        if let Some(id) = old {
            let guest = &self.host.net.guests[&id];
            if guest.peer.numbers == numbers {
                // Our answer got lost.
                return self.host.net.greet(from, &accept(id));
            }
            // It is late, from before the player joined, unless the player has
            // asked again since.
            if guest.again != Some(numbers.client) {
                return;
            }
        }
        // Whoever knows this number can receive packets at its address.
        let known = numbers.server == self.host.net.secret((from, numbers.client));
        let count = to_int(&self.global("HostGamePlayerCount")) as i32;
        let count = count - i32::from(old.is_some());
        let most = to_int(&self.global("Host::MaxPlayers")) as i32;
        let why = if !known || protocol != PROTOCOL {
            Some("CR_INVALID_CONNECT_PACKET")
        } else if count >= most {
            Some("CR_SERVERFULL")
        } else {
            None
        };
        if let Some(why) = why {
            let reject = Greeting::Reject {
                numbers,
                why: why.into(),
            };
            return self.host.net.greet(from, &reject);
        }
        if let Some(id) = old {
            self.dismiss(id, LEFT, false);
        }
        let class = self.host.classes.find("GameConnection").expect("a class");
        let id = self.host.insert(class, "", false);
        self.register_object(id);
        let peer = Peer::new(from, numbers, "client", self);
        let mut guest = Guest::new(peer);
        guest.seen.wheels = Some(recording::wheels(self.files.clone()));
        self.host.net.guests.insert(id, guest);
        let group = self.host.find("ClientGroup").expect("a built-in group");
        self.host.add_member(group, id);
        self.host.net.greet(from, &accept(id));
        let args: Vec<Rc<str>> = args.iter().map(|arg| arg.as_str().into()).collect();
        self.notify(id, "onConnect", &args);
    }
    /// A player is gone, or has to go.
    fn dismiss(&mut self, id: u32, why: &str, tell: bool) {
        if let Some(guest) = self.host.net.guests.get_mut(&id) {
            guest.farewell = tell.then(|| why.into());
            guest.why = why.into();
        }
        self.delete(id);
    }
    /// The connection object of a player goes.
    pub(in crate::engine::sim) fn lose_guest(&mut self, id: u32) {
        let Some(guest) = self.host.net.guests.get(&id) else {
            return;
        };
        let why = guest.why.clone();
        self.notify(id, "onDrop", &[why]);
        if let Some(guest) = self.host.net.guests.remove(&id) {
            if let Some(why) = guest.farewell {
                guest.peer.leave(&self.host.net, &why);
            }
        }
    }

    /// A packet from a player.
    fn hear_guest(&mut self, id: u32, bytes: &[u8]) {
        let now = self.host.time;
        let net = &mut self.host.net;
        let mut guest = net.guests.remove(&id).expect("a guest");
        let received = guest.peer.receive(net, now, bytes);
        let mut loaded = false;
        let mut events = Vec::new();
        match received {
            Ok(received) => {
                for fate in received.fates {
                    loaded |= fate.events.iter().any(is_last);
                    guest.settle(fate.arrived, &fate.events, fate.rest.more);
                }
                if let Some(packet) = received.packet {
                    guest.receive_moves(&packet.view);
                    events = packet.events;
                }
            }
            Err(reason) => self.print(Level::Warning, format!("A player's packet: {reason}")),
        }
        let loading = guest.loading.take_if(|_| loaded);
        self.host.net.guests.insert(id, guest);
        if let Some(sequence) = loading {
            self.ask_for_sum(id, sequence);
        }
        for event in events {
            // A command may have thrown the player out.
            if self.host.net.guests.contains_key(&id) {
                self.guest_event(id, &event);
            }
        }
    }
    /// Has the player the same files? It only goes on with an answer.
    fn ask_for_sum(&mut self, id: u32, sequence: Rc<str>) {
        let seed = self.host.net.secret((id, self.host.time, "files"));
        let textures = truth(&self.global("Host::CRCTextures"));
        self.post(
            id,
            "CRCChallengeEvent",
            vec![
                ("seed", Value::Word(seed)),
                ("unused", Value::Word(0)),
                ("sequence", Value::Word(to_int(&sequence))),
                ("textures", Value::Number(f64::from(u8::from(textures)))),
            ],
        );
        let guest = self.host.net.guests.get_mut(&id).expect("a guest");
        guest.asked = Some(Asked {
            seed,
            textures,
            sequence,
        });
    }
    /// Someone with other files may go on, but not for long. That is how the
    /// original does it (`0x6a2e60`).
    fn check_sum(&mut self, id: u32, event: &Record) {
        let word = |name| event.get(name).map_or(0, super::super::mirror::tag);
        let guest = self.host.net.guests.get_mut(&id).expect("a guest");
        let sequence = word("sequence");
        let asked = guest.asked.take_if(|a| to_int(&a.sequence) == sequence);
        let Some(asked) = asked else {
            return;
        };
        let datablocks = self.host.numbered_datablocks().into_iter();
        let datablocks: Vec<_> = datablocks.map(|(_, id)| id).collect();
        let own = self.shapes_sum(asked.seed, asked.textures, &datablocks);
        if (word("crc"), word("size")) != (own.crc, own.size) {
            let expires = self.host.time + self.next_random() % MOST_PATIENCE;
            let guest = self.host.net.guests.get_mut(&id).expect("a guest");
            guest.expires.get_or_insert(expires);
            self.print(
                Level::Warning,
                "A player has other files and will be dropped.".into(),
            );
        }
        self.notify(id, "dataBlocksDone", &[asked.sequence]);
    }
    fn guest_event(&mut self, id: u32, event: &Record) {
        let guest = self.host.net.guests.get_mut(&id).expect("a guest");
        match event.class {
            "NetStringEvent" => {
                let text = event.text("text").unwrap_or("").into();
                let index = event.get("index").map_or(0, super::super::mirror::tag);
                guest.texts.insert(index, text);
            }
            "GhostingMessageEvent" => {
                let sequence = event.int("sequence") == Some(guest.sequence.into());
                if event.int("message") == Some(1)
                    && sequence
                    && guest.ghosting == Ghosting::Starting
                {
                    guest.ghosting = Ghosting::On;
                }
            }
            "CRCChallengeResponseEvent" => self.check_sum(id, event),
            "RemoteCommandEvent" => {
                let texts = guest.texts.clone();
                self.receive_command(&texts, event, Some(id));
            }
            "SetServerTargetEvent" => {
                let target = event.int("target").map_or(-1, |n| n as i32);
                let mut position = [0.; 3];
                for (n, value) in position.iter_mut().zip(event.all("position")) {
                    if let Value::Word(bits) = value {
                        *n = f32::from_bits(*bits);
                    }
                }
                connection::connection(self, id).aim = connection::Aim { target, position };
            }
            _ => {}
        }
    }
    /// What players elsewhere do in this tick.
    pub(in crate::engine::sim) fn guest_steps(&mut self) -> Steps {
        let mut steps = Steps::new();
        let ids: Vec<_> = self.host.net.guests.keys().copied().collect();
        for id in ids {
            let guest = self.host.net.guests.get_mut(&id).expect("a guest");
            guest.credit = (guest.credit + 1).min(MOST_STEPS);
            let count = guest.moves.len().min(guest.credit as usize);
            guest.credit -= count as u32;
            let moves: Vec<_> = guest.moves.drain(..count).collect();
            let Some(object) = self.host.control(id) else {
                continue;
            };
            let steered = self.host.steered(object);
            for object in [Some(object), steered].into_iter().flatten() {
                steps.entry(object).or_default();
            }
            for step in moves {
                let mut each = HashMap::from([(object, step)]);
                self.pass_on(object, &mut each);
                for (object, step) in each {
                    steps.entry(object).or_default().push(step);
                }
            }
        }
        steps
    }
    /// The packets of this tick.
    pub(in crate::engine::sim) fn tell_guests(&mut self) {
        let now = self.host.time;
        let ids: Vec<_> = self.host.net.guests.keys().copied().collect();
        for id in ids {
            let mut guest = self.host.net.guests.remove(&id).expect("a guest");
            let mut net = std::mem::take(&mut self.host.net);
            let alive = guest.peer.is_alive(&mut net, now);
            let expired = guest.expires.is_some_and(|end| now >= end);
            guest.tell_news(self, id);
            let result = guest.packets(self, id).map(|packets| {
                for packet in packets {
                    guest.peer.send(&mut net, now, packet);
                }
            });
            self.host.net = net;
            self.host.net.guests.insert(id, guest);
            if let Err(reason) = &result {
                self.print(Level::Error, format!("A packet for a player: {reason}"));
            }
            if !alive || result.is_err() {
                self.dismiss(id, TIMED_OUT, true);
            } else if expired {
                self.dismiss(id, "", true);
            }
        }
    }
    /// Tell a player about all datablocks that it doesn't know as they are now.
    pub(super) fn teach(&mut self, guest: &mut Guest) {
        let numbered = self.host.numbered_datablocks();
        for (_, id) in &numbered {
            let file = self.host.text(*id, "shapeFile");
            // The numbers of sequences are in the shapes.
            if self.host.is_a(*id, "ShapeBaseImageData") {
                self.model(&file);
            }
            if truth(&self.host.text(*id, "computeCRC")) {
                self.file_sum(&format!("shapes/{file}"));
            }
        }
        let numbers: HashMap<_, _> = numbered.iter().map(|(number, id)| (*id, *number)).collect();
        let news = numbered.into_iter().filter_map(|(number, id)| {
            let record = self.host.describe_datablock(id, &numbers).record(|_| true);
            let known = guest.described.get(&number) == Some(&record);
            (!known).then_some((number, record))
        });
        let news: Vec<_> = news.collect();
        let count = news.len();
        let number = |n: u32| Value::Number(n.into());
        for (i, (object, data)) in news.into_iter().enumerate() {
            guest.described.insert(object, data.clone());
            let class = super::datablock_number(data.class);
            guest.peer.link.post(Record {
                class: DATA,
                fields: vec![
                    ("object", number(object)),
                    ("class", number(class)),
                    ("index", number(i as u32)),
                    ("total", number(count as u32)),
                    ("data", Value::Record(Box::new(data))),
                ],
            });
        }
        if count == 0 {
            guest.peer.link.post(Record {
                class: DATA,
                fields: Vec::new(),
            });
        }
        guest.seen.datablocks = numbers;
    }
    /// Run something with a player elsewhere. None for anyone else.
    pub(in crate::engine::sim) fn guest(&mut self, id: u32) -> Option<&mut Guest> {
        self.host.net.guests.get_mut(&id)
    }
    /// Whoever hears of what a player is told: the player if it is elsewhere, or
    /// a recording of the one who is here.
    pub(in crate::engine::sim) fn hearer(&mut self, id: u32) -> Option<&mut Guest> {
        match self.host.net.guests.get_mut(&id) {
            Some(guest) => Some(guest),
            None => self.host.recorder.as_mut()?.guest_of(id),
        }
    }
    /// The same with the rest of the game at hand.
    fn with_hearer(&mut self, id: u32, run: impl FnOnce(&mut Self, &mut Guest)) {
        if let Some(mut guest) = self.host.net.guests.remove(&id) {
            run(self, &mut guest);
            self.host.net.guests.insert(id, guest);
        } else if let Some(mut recorder) = self.host.recorder.take() {
            if let Some(guest) = recorder.guest_of(id) {
                run(self, guest);
            }
            self.host.recorder = Some(recorder);
        }
    }
    /// Send an event to a player elsewhere. False for anyone else.
    pub(in crate::engine::sim) fn post(
        &mut self,
        id: u32,
        class: &'static str,
        fields: Vec<(&'static str, Value)>,
    ) -> bool {
        if let Some(guest) = self.hearer(id) {
            guest.peer.link.post(Record { class, fields });
        }
        self.host.net.guests.contains_key(&id)
    }
    pub(in crate::engine::sim) fn post_goal(
        &mut self,
        id: u32,
        kind: Kind,
        target: i32,
        position: Vector,
    ) -> bool {
        let mut fields = Vec::new();
        if target >= 0 {
            fields.push(("target", Value::Number(target.into())));
        }
        fields.extend(position.map(|n| ("position", Value::Word(n.to_bits()))));
        fields.push((
            "assigned",
            Value::Number(f64::from(u8::from(kind == Kind::Assigned))),
        ));
        self.post(id, "TargetToEvent", fields)
    }
}
const DATA: &str = "SimDataBlockEvent";
/// The last of the datablocks, or a message that there are none.
fn is_last(event: &Record) -> bool {
    let part = |name| event.int(name).unwrap_or(0);
    event.class == DATA && (event.fields.is_empty() || part("index") + 1 == part("total"))
}

impl Guest {
    fn receive_moves(&mut self, view: &Record) {
        let first = view.int("first").unwrap_or(0) as u32;
        for (number, value) in (first..).zip(view.all("move")) {
            // Players send moves again until they hear that we have them.
            if number != self.next_move || self.moves.len() >= MOST_WAITING {
                continue;
            }
            if let Value::Move(step) = value {
                self.moves.push_back(super::super::mirror::input(*step));
                self.next_move += 1;
            }
        }
    }
}

pub(in crate::engine::sim) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
/// Listen where `$Host::BindAddress` says, or everywhere.
pub(in crate::engine::sim) fn open_port(vm: &mut Vm<Sim>, port: u16) -> bool {
    let wish = vm.global("Host::BindAddress");
    let address = match wish.parse() {
        // Tests stay on this Mac.
        _ if cfg!(test) => Ipv4Addr::LOCALHOST,
        Ok(address) => address,
        Err(_) => Ipv4Addr::UNSPECIFIED,
    };
    let result = vm.host.net.bind(address, port);
    if let Err(reason) = &result {
        vm.print(Level::Error, format!("Port {port} can't be used: {reason}"));
    }
    result.is_ok()
}
const CALLS: &[Row] = &[
    ("", "setNetPort", |vm, a| {
        let port = to_int(&a[0]) as u16;
        open_port(vm, port).into()
    }),
    // The original starts a second program right away, in a window with a
    // console. Ours takes the place of the game in the terminal, so that Ctrl+C
    // reaches it. The original also forgets the mod.
    ("", "launchDedicatedServer", |vm, a| {
        let [kind, mission, bots] = [&a[0], &a[1], &a[2]];
        let mut options = vec!["-nologin", "-dedicated"];
        if !a.get(3).is_some_and(|pure| truth(pure)) {
            options.push("-nonpure");
        }
        let bots = to_int(bots).to_string();
        options.extend(["-mission", mission, kind, "-bot", &bots]);
        // The boot script skips what follows a mod, so that comes last.
        let mods = vm.files.mods();
        if mods != BASE {
            options.extend(["-mod", &mods]);
        }
        vm.host.successor = Some(options.into_iter().map(String::from).collect());
        true.into()
    }),
    ("", "allowConnections", |vm, a| {
        vm.host.net.open = truth(&a[0]);
        if vm.host.net.open && vm.host.net.address().is_none() {
            let port = to_int(&vm.global("Host::Port")) as u16;
            open_port(vm, if port == 0 { PORT } else { port });
        }
        ().into()
    }),
    ("", "disableCyclingConnections", |vm, a| {
        vm.host.net.cycling = truth(&a[0]);
        ().into()
    }),
    ("NetConnection", "getPing", |vm, a| {
        vm.host.line(this(a)).map_or(0, |line| line.trip).into()
    }),
    ("NetConnection", "getPacketLoss", |vm, a| {
        vm.host.line(this(a)).map_or(0, |line| line.lost).into()
    }),
    // The part that gets lost, and milliseconds on the way.
    ("NetConnection", "setSimulatedNetParams", |vm, a| {
        let bad = Bad {
            loss: to_float(&a[1]) as f32,
            delay: to_int(&a[2]),
            ..Bad::default()
        };
        if let Some(guest) = vm.guest(this(a)) {
            guest.peer.bad = bad;
        } else {
            vm.set_bad(this(a), bad);
        }
        ().into()
    }),
    ("NetConnection", "checkMaxRate", |vm, a| {
        let wishes = Wishes::new(vm);
        if let Some(guest) = vm.guest(this(a)) {
            guest.peer.set_wishes(wishes);
        } else {
            vm.wish(this(a), wishes);
        }
        ().into()
    }),
    // Nothing here follows the paths that a mission may have.
    ("NetConnection", "transmitPaths", |_, _| ().into()),
    ("NetConnection", "clearPaths", |vm, a| {
        let none = vec![("clear", Value::Number(1.)), ("paths", Value::Word(0))];
        vm.post(this(a), "PathManagerEvent", none);
        ().into()
    }),
    ("GameConnection", "setMissionCRC", |vm, a| {
        let crc = Value::Word(to_int(&a[1]));
        vm.post(this(a), "SetMissionCRCEvent", vec![("crc", crc)]);
        ().into()
    }),
    ("GameConnection", "activateGhosting", |vm, a| {
        let id = this(a);
        vm.with_hearer(id, |vm, guest| guest.begin_ghosting(vm, id));
        connection::connection(vm, id).ghosting = true;
        ().into()
    }),
    ("GameConnection", "resetGhosting", |vm, a| {
        if let Some(guest) = vm.hearer(this(a)) {
            guest.sequence += 1;
            guest.ghosting = Ghosting::Off;
            guest.seen.forget_ghosts();
            guest.ghost_message(2, 0);
        }
        connection::connection(vm, this(a)).ghosting = false;
        ().into()
    }),
    ("GameConnection", "transmitDataBlocks", |vm, a| {
        let id = this(a);
        vm.with_hearer(id, |vm, guest| vm.teach(guest));
        if let Some(guest) = vm.guest(id) {
            guest.loading = Some(a[1].clone());
        } else {
            // One program shares its datablocks, so this takes no time.
            connection::send(vm, id, "dataBlocksDone", vec![a[1].clone()], true);
        }
        ().into()
    }),
    ("", "sendTargetsToClient", |vm, a| {
        let id = vm.host.find(&a[0]).unwrap_or(0);
        if let Some(guest) = vm.hearer(id) {
            guest.news.send_targets();
        }
        ().into()
    }),
    ("NetObject", "scopeToClient", |vm, a| {
        let id = vm.host.find(&a[1]).unwrap_or(0);
        if let Some(guest) = vm.hearer(id) {
            guest.seen.scoped.insert(this(a));
        }
        ().into()
    }),
    ("NetObject", "clearScopeToClient", |vm, a| {
        let id = vm.host.find(&a[1]).unwrap_or(0);
        if let Some(guest) = vm.hearer(id) {
            guest.seen.scoped.remove(&this(a));
        }
        ().into()
    }),
    ("NetObject", "setScopeAlways", |vm, a| {
        vm.host.always_scoped.insert(this(a));
        ().into()
    }),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::vfs::Vfs;

    /// Only a new attempt that is valid takes the place of a player.
    #[test]
    fn late_requests_do_not_end_a_game() {
        let folder = std::env::temp_dir().join(format!("tribes-again-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("base")).unwrap();
        let mut vm = Vm::new(Sim::default(), Vfs::open(&folder, &folder).unwrap());
        vm.start_sim();
        vm.host.net.open = true;
        vm.eval_text(
            "$Host::MaxPlayers = 1; $HostGamePlayerCount = 0;
             function GameConnection::onConnect(%c) { $HostGamePlayerCount++; }
             function GameConnection::onDrop(%c) { $HostGamePlayerCount--; }",
        );
        let from = SocketAddr::from(([127, 0, 0, 1], 9));
        let ask = |vm: &mut Vm<Sim>, client| {
            let password = String::new();
            vm.greeted(
                from,
                Greeting::Ask {
                    protocol: PROTOCOL,
                    client,
                    password,
                },
            );
        };
        let join = |vm: &mut Vm<Sim>, client, protocol, wrong| {
            let server = vm.host.net.secret((from, client)) ^ wrong;
            let numbers = Numbers { server, client };
            let args = Vec::new();
            vm.greeted(
                from,
                Greeting::Join {
                    numbers,
                    protocol,
                    args,
                },
            );
            vm.guest_at(from)
        };
        ask(&mut vm, 1);
        ask(&mut vm, 2);
        let player = join(&mut vm, 2, PROTOCOL, 0);
        assert!(player.is_some());
        // Twice the same, the late one of the first attempt, and a made-up one.
        assert_eq!(join(&mut vm, 2, PROTOCOL, 0), player);
        assert_eq!(join(&mut vm, 1, PROTOCOL, 0), player);
        assert_eq!(join(&mut vm, 3, PROTOCOL, 1), player);
        // The player's program started again. A bad request changes nothing.
        ask(&mut vm, 4);
        assert_eq!(join(&mut vm, 4, PROTOCOL, 1), player);
        assert_eq!(join(&mut vm, 4, PROTOCOL - 1, 0), player);
        let second = join(&mut vm, 4, PROTOCOL, 0);
        assert!(second.is_some() && second != player);
        assert_eq!(vm.host.net.guests.len(), 1);
        assert_eq!(&*vm.global("HostGamePlayerCount"), "1");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
