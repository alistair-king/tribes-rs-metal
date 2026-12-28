//! The client's side of a game that runs elsewhere, for now in a recording.
//! Objects appear, change and vanish because a message says so. Between
//! messages players and items move on by themselves, as in the original client.
//! No rule of the game is decided here.
mod data;
mod demo;
mod events;
mod objects;
mod online;
mod tape;

pub(super) use online::{address, Joining, Outgoing};

use super::{connection::SERVER, input, Sim, TICK};
use crate::{
    network::{
        packet::{Change, Connection, Packet},
        recording::{self, Block, Bookmark, Recording},
        wire::{Record, Value},
        Move,
    },
    vm::{Objects, Vm},
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io,
    rc::Rc,
};

/// Moves the server may still be missing.
const MOST_MOVES: usize = 512;

pub(super) struct Mirror {
    source: Source,
    /// Milliseconds of the recording that are over.
    now: u32,
    /// Its connection object.
    server: u32,
    /// Objects by their numbers in messages.
    datablocks: HashMap<u32, u32>,
    /// Datablocks can refer to later ones, so they wait for the last.
    arriving: Vec<Record>,
    ghosts: BTreeMap<u32, u32>,
    texts: HashMap<u32, Rc<str>>,
    /// The number of the player's next move, and those that a correction may
    /// not know yet.
    next_move: u32,
    moves: VecDeque<(u32, Move)>,
    /// Where each move led, to compare with what the server says.
    led: VecDeque<objects::Led>,
    /// The first move after the last one whose end the server told.
    checked: u32,
    /// The last word on how an object moves.
    motions: HashMap<u32, objects::Motion>,
    /// Who sits where, while the seat may still be unknown.
    seats: HashMap<u32, Option<(u32, u32)>>,
    /// Targets that the player's team sees, one bit for each.
    visible: [u32; 16],
    /// What the server calls its latest round of objects, and its mission.
    ghosting: u32,
    mission: u32,
    pub report: Report,
}
/// Where the messages come from.
enum Source {
    Recording {
        recording: Rc<Recording>,
        place: Bookmark,
        link: Box<Connection>,
    },
    Online(Box<online::Online>),
}
impl Source {
    fn online(&mut self) -> Option<&mut online::Online> {
        match self {
            Self::Online(online) => Some(online),
            Self::Recording { .. } => None,
        }
    }
}
pub(super) fn register(vm: &mut Vm<Sim>) {
    demo::register(vm);
    online::register(vm);
}
impl Mirror {
    fn new(source: Source, server: u32) -> Self {
        Self {
            source,
            now: 0,
            server,
            datablocks: HashMap::new(),
            arriving: Vec::new(),
            ghosts: BTreeMap::new(),
            texts: HashMap::new(),
            next_move: 0,
            moves: VecDeque::new(),
            led: VecDeque::new(),
            checked: 0,
            motions: HashMap::new(),
            seats: HashMap::new(),
            visible: [0; 16],
            ghosting: 0,
            mission: 0,
            report: Report::default(),
        }
    }
    #[cfg(test)]
    pub(super) fn ghost(&self, number: u32) -> Option<u32> {
        self.ghosts.get(&number).copied()
    }
    /// Newer servers send what a camera circles, instead of its own place.
    fn sends_centers(&self) -> bool {
        match &self.source {
            Source::Recording { recording, .. } => recording.protocol >= 51,
            Source::Online(_) => true,
        }
    }
}
/// What went on, for tests and for people who wonder.
#[derive(Default)]
pub struct Report {
    pub packets: u32,
    /// Packets that couldn't be read, with the reason of the first.
    pub unread: u32,
    pub fault: Option<String>,
    /// How far the player's own place was off at each correction.
    pub off: Vec<f32>,
    /// The same for messages without a correction, on foot.
    pub strayed: Vec<f32>,
    /// Names in messages that no field has.
    pub unknown: BTreeMap<String, u32>,
    pub over: bool,
}

impl Vm<Sim> {
    /// Show a recording instead of a game. The rest of the tick stays the same.
    pub fn play_recording(&mut self, bytes: &[u8]) -> io::Result<()> {
        let recording = Rc::new(Recording::parse(bytes)?);
        let wheels = recording::wheels(self.files.clone());
        let (link, start) = recording.start(wheels).map_err(io::Error::other)?;
        // Models may lack the sequences that this server lists for them.
        self.host.space.forget_shapes();
        let class = self.host.classes.find("GameConnection").expect("a class");
        let server = self.host.insert(class, SERVER, false);
        self.register_object(server);
        if let Some(group) = self.host.find("ClientConnectionGroup") {
            self.host.add_member(group, server);
        }
        self.host.mirrored = true;
        self.host.playing = Some(0);
        let source = Source::Recording {
            recording,
            place: Bookmark::default(),
            link: Box::new(link),
        };
        let mut mirror = Mirror::new(source, server);
        // The server hadn't seen these yet, so corrections go on from them. The
        // recording also has a number for the next one, but that can miss them.
        let first = start.int("lastMove").unwrap_or(0) as u32;
        let moves = start.all("move").filter_map(|value| match value {
            Value::Move(step) => Some(*step),
            _ => None,
        });
        mirror.moves = (first..).zip(moves).collect();
        mirror.next_move = first + mirror.moves.len() as u32;
        self.begin_mirror(&mut mirror, &start);
        self.host.mirror = Some(Box::new(mirror));
        Ok(())
    }
    pub fn mirror_report(&self) -> Option<&Report> {
        Some(&self.host.mirror.as_ref()?.report)
    }
    /// The class of every object there is now, by its number in messages.
    pub fn mirrored_objects(&self) -> BTreeMap<u32, &str> {
        let ghosts = self.host.mirror.iter().flat_map(|mirror| &mirror.ghosts);
        let alive = ghosts.filter(|(_, id)| self.host.get(**id).is_some());
        alive
            .map(|(number, id)| (*number, &*self.host.class(*id).name))
            .collect()
    }

    /// The object that messages call by this number.
    #[cfg(test)]
    pub(super) fn ghost(&self, number: u32) -> Option<u32> {
        self.host.mirror.as_ref()?.ghost(number)
    }

    /// Everything that was there when the recording began.
    fn begin_mirror(&mut self, mirror: &mut Mirror, start: &Record) {
        let numbers: Vec<_> = start.all("index").map(tag).collect();
        let objects: Vec<_> = start.all("object").filter_map(record).collect();
        // Protocol 48 numbers its texts, under the same name before the objects.
        let (texts, numbers) = numbers.split_at(numbers.len() - objects.len());
        for (i, value) in start.all("string").enumerate() {
            if let Value::Text(text) = value {
                let number = texts.get(i).copied().unwrap_or(i as u32);
                mirror.texts.insert(number, text.as_str().into());
            }
        }
        self.host.targets.clear();
        self.read_targets(mirror, start);
        let events: Vec<_> = start.all("event").filter_map(record).collect();
        let datablocks = events.iter().filter_map(|e| Some((*e, datablock(e)?)));
        self.receive_datablocks(mirror, datablocks);
        for event in events {
            self.receive_event(mirror, event);
        }
        for (number, object) in numbers.iter().zip(objects) {
            self.receive_object(mirror, *number, object, true);
        }
        let control = start.int("control").map(|n| n as u32);
        let state = start.all("state").find_map(record);
        self.receive_control(mirror, control.filter(|n| *n != u32::MAX), state, None);
        for (i, value) in start.all("value").enumerate() {
            if let Value::Text(text) = value {
                self.set_global(&format!("DemoValue{i}"), text.as_str());
            }
        }
        for (i, color) in start.all("groupColor").enumerate() {
            self.receive_color(i / 32, i % 32, color);
        }
        let group = start.int("sensorGroup").unwrap_or(0) as u32;
        super::connection::connection(self, mirror.server).sensor_group = group;
        for (i, bits) in start.all("visible").take(mirror.visible.len()).enumerate() {
            mirror.visible[i] = tag(bits);
            self.see(mirror.server, i, tag(bits), u32::MAX);
        }
        self.look_from(start.flag("firstPerson"), None);
        self.take_seats(mirror);
    }

    pub(super) fn tick_mirror(&mut self) {
        let Some(mut mirror) = self.host.mirror.take() else {
            return;
        };
        mirror.now += TICK;
        if let Some(time) = &mut self.host.playing {
            *time = mirror.now;
        }
        self.host.launched.clear();
        self.forget_blasts();
        let online = mirror.source.online().is_some();
        if online {
            self.tick_online(&mut mirror);
        } else {
            self.replay(&mut mirror);
        }
        // A script may have left, and nothing here is of use any more.
        if !self.host.stops {
            self.take_seats(&mut mirror);
            self.move_ghosts(&mut mirror);
            self.send_moves(&mut mirror);
        }
        self.begin_tape(&mirror);
        let (now, over) = (mirror.now, mirror.report.over);
        self.host.mirror = Some(mirror);
        self.tick_goals();
        self.tick_weather();
        self.tick_sounds();
        self.advance(TICK);
        if online {
            self.empty_outbox();
        } else {
            self.call("demoPlaybackUpdate", &[now.to_string().into()]);
        }
        if self.host.mirrored && (over || self.host.stops) {
            self.end_mirror();
        }
    }
    /// All blocks up to now.
    fn replay(&mut self, mirror: &mut Mirror) {
        let Source::Recording {
            recording, place, ..
        } = &mirror.source
        else {
            return;
        };
        let (recording, mut next) = (recording.clone(), *place);
        let mut blocks = recording.blocks_from(next);
        loop {
            let place = blocks.place;
            let block = match blocks.next() {
                Some(Ok((at, _))) if at >= mirror.now => {
                    next = place;
                    break;
                }
                Some(Ok((_, block))) => block,
                Some(Err(reason)) => {
                    mirror.report.fault = Some(reason.to_string());
                    mirror.report.over = true;
                    return;
                }
                None => {
                    mirror.report.over = true;
                    next = place;
                    break;
                }
            };
            match block {
                Block::Packet(bytes) => {
                    mirror.report.packets += 1;
                    let Source::Recording { link, .. } = &mut mirror.source else {
                        return;
                    };
                    match link.receive(bytes) {
                        Ok(Some(packet)) => self.receive(mirror, &packet),
                        Ok(None) => {}
                        Err(reason) => {
                            mirror.report.unread += 1;
                            mirror.report.fault.get_or_insert(reason);
                        }
                    }
                }
                Block::Move(step) => {
                    self.own_move(mirror, step);
                }
                Block::View(first, width) => self.look_from(first, Some(width)),
                Block::Sent => {}
            }
        }
        if let Source::Recording { place, .. } = &mut mirror.source {
            *place = next;
        }
    }
    /// The player's next move, before the server knows it.
    fn own_move(&mut self, mirror: &mut Mirror, step: Move) {
        self.record(Block::Move(step));
        let number = mirror.next_move;
        mirror.next_move += 1;
        mirror.moves.push_back((number, step));
        if mirror.moves.len() > MOST_MOVES {
            mirror.moves.pop_front();
        }
        self.step_control(mirror, step, false);
        if let Some(id) = self.host.control(mirror.server) {
            mirror.led.push_back(self.led_to(id, number));
            if mirror.led.len() > MOST_MOVES {
                mirror.led.pop_front();
            }
        }
    }
    fn receive(&mut self, mirror: &mut Mirror, packet: &Packet) {
        let view = &packet.view;
        for event in &packet.events {
            if event.class == "SimDataBlockEvent" {
                self.collect_datablock(mirror, event);
            } else {
                self.receive_event(mirror, event);
            }
            if self.host.stops {
                return;
            }
        }
        for (number, change) in &packet.objects {
            match change {
                Change::New(object) => self.receive_object(mirror, *number, object, true),
                Change::Update(object) => self.receive_object(mirror, *number, object, false),
                Change::Delete => self.drop_object(mirror, *number),
            }
        }
        self.receive_view(mirror, view);
        // The server has these, even if the player steers nothing.
        let done = view.int("acknowledged").unwrap_or(0) as u32;
        if view.int("control").is_none() {
            mirror.moves.retain(|(number, _)| *number >= done);
        }
        // Online the server watches this by itself.
        let recorded = matches!(mirror.source, Source::Recording { .. });
        if let Some(real) = view.place("origin").filter(|_| recorded) {
            self.keep_on_path(mirror, done, real);
        }
        let control = view.int("control").map(|n| n as u32);
        if control.is_some() {
            let state = view.all("state").find_map(record);
            let seen = view.int("acknowledged").map(|n| n as u32);
            self.receive_control(mirror, control, state, seen);
        }
        if let Some(id) = self.host.control(mirror.server) {
            let flash = view.float("damageFlash").unwrap_or(0.);
            let white = view.float("whiteOut").unwrap_or(0.);
            self.host.shape(id).set_flashes(flash, white);
        }
    }
    /// Keep datablocks until all of them are here.
    fn collect_datablock(&mut self, mirror: &mut Mirror, event: &Record) {
        let part = |name| event.int(name).unwrap_or(0);
        let (index, total) = (part("index") + 1, part("total"));
        if datablock(event).is_some() {
            mirror.arriving.push(event.clone());
            let args = [index, total].map(|n| n.to_string().into());
            self.call("ClientReceivedDataBlock", &args);
        }
        if index >= total {
            let events = std::mem::take(&mut mirror.arriving);
            let datablocks = events.iter().filter_map(|e| Some((e, datablock(e)?)));
            self.receive_datablocks(mirror, datablocks);
            self.compare_shapes(mirror, &events);
        }
    }
    /// The server gives a sum for some shapes. The original leaves if one is
    /// different here (`0x5e4600`).
    fn compare_shapes(&mut self, mirror: &mut Mirror, events: &[Record]) {
        let Some(online) = mirror.source.online() else {
            return;
        };
        for data in events.iter().filter_map(datablock) {
            let (Some(crc), Some(file)) = (data.get("crc"), data.text("shapeFile")) else {
                continue;
            };
            let own = self.file_sum(&format!("shapes/{file}"));
            if own.is_none_or(|own| own.crc != tag(crc)) {
                let why = format!("Shape \"{file}\" does not match version on server.");
                online.over.get_or_insert(why.into());
            }
        }
    }
    /// Make datablocks and fill them. They refer to each other in any order.
    fn receive_datablocks<'a>(
        &mut self,
        mirror: &mut Mirror,
        events: impl Iterator<Item = (&'a Record, &'a Record)>,
    ) {
        let mut made = Vec::new();
        for (event, data) in events {
            let number = event.int("object").unwrap_or(0) as u32;
            let Some(class) = self.host.classes.find(data.class) else {
                continue;
            };
            let old = mirror.datablocks.get(&number).copied();
            let old = old.filter(|id| self.host.get(*id).is_some());
            let old = old.filter(|id| self.host.objects[id].class == class);
            let id = old.unwrap_or_else(|| self.host.insert(class, "", true));
            mirror.datablocks.insert(number, id);
            made.push((id, data));
        }
        for (id, data) in made {
            for name in self.host.fill(id, data, &mirror.datablocks) {
                let name = format!("{}.{name}", data.class);
                *mirror.report.unknown.entry(name).or_default() += 1;
            }
            if data.class == "TSShapeConstructor" {
                for (i, line) in data.all("sequence").enumerate() {
                    if let Value::Text(line) = line {
                        self.host.set(id, &format!("sequence{i}"), line);
                    }
                }
            }
            if self.host.get(id).is_none() {
                self.register_object(id);
            }
        }
    }

    fn look_from(&mut self, first: bool, width: Option<f32>) {
        self.set_global("firstPerson", first);
        if let Some(width) = width {
            self.show_width(width);
        }
    }
}

fn record(value: &Value) -> Option<&Record> {
    match value {
        Value::Record(record) => Some(record),
        _ => None,
    }
}
fn datablock(event: &Record) -> Option<&Record> {
    event.all("data").find_map(record)
}
pub(super) fn tag(value: &Value) -> u32 {
    match value {
        Value::Tag(n) | Value::Word(n) => *n,
        Value::Number(n) => *n as u32,
        _ => 0,
    }
}
pub(super) fn input(step: Move) -> input::Move {
    let step = step.expand();
    let [yaw, pitch, _] = step.rotation;
    input::Move {
        axes: step.axes,
        pitch,
        yaw,
        triggers: step.triggers,
        free_look: step.free_look,
    }
}
