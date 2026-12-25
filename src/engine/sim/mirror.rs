//! The client's side of a game that runs elsewhere, for now in a recording.
//! Objects appear, change and vanish because a message says so. Between
//! messages players and items move on by themselves, as in the original client.
//! No rule of the game is decided here.
mod data;
mod objects;

use super::{connection::SERVER, input, Sim, TICK};
use crate::{
    engine::vm::{Objects, Vm},
    network::{
        packet::{Change, Connection, Packet},
        recording::{self, Block, Bookmark, Recording},
        wire::{Record, Value},
        Move,
    },
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io,
    path::Path,
    rc::Rc,
};

/// Moves the server may still be missing.
const MOST_MOVES: usize = 512;

pub(super) struct Mirror {
    recording: Rc<Recording>,
    place: Bookmark,
    link: Connection,
    /// Milliseconds of the recording that are over.
    now: u32,
    /// Its connection object.
    server: u32,
    /// Objects by their numbers in messages.
    datablocks: HashMap<u32, u32>,
    ghosts: BTreeMap<u32, u32>,
    texts: HashMap<u32, Rc<str>>,
    /// The number of the player's next move, and those that a correction may
    /// not know yet.
    next_move: u32,
    moves: VecDeque<(u32, Move)>,
    /// Where each move led, to compare with corrections.
    led: VecDeque<(u32, [f32; 3])>,
    /// The last word on how an object moves.
    motions: HashMap<u32, objects::Motion>,
    /// Who sits where, while the seat may still be unknown.
    seats: HashMap<u32, Option<(u32, u32)>>,
    pub report: Report,
}
impl Mirror {
    /// Newer servers send what a camera circles, instead of its own place.
    fn sends_centers(&self) -> bool {
        self.recording.protocol >= 51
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
    /// Names in messages that no field has.
    pub unknown: BTreeMap<String, u32>,
    pub over: bool,
}

impl Vm<Sim> {
    /// Show a recording instead of a game. The rest of the tick stays the same.
    pub fn play_recording(&mut self, file: &Path) -> io::Result<()> {
        let recording = Rc::new(Recording::open(file)?);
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
        let mut mirror = Mirror {
            recording,
            place: Bookmark::default(),
            link,
            now: 0,
            server,
            datablocks: HashMap::new(),
            ghosts: BTreeMap::new(),
            texts: HashMap::new(),
            next_move: start.int("nextMove").unwrap_or(0) as u32,
            moves: VecDeque::new(),
            led: VecDeque::new(),
            motions: HashMap::new(),
            seats: HashMap::new(),
            report: Report::default(),
        };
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

    /// Everything that was there when the recording began.
    fn begin_mirror(&mut self, mirror: &mut Mirror, start: &Record) {
        let tagged = start.all("string").enumerate();
        for (number, value) in tagged {
            if let Value::Text(text) = value {
                let number = start.all("index").nth(number).map_or(number as u32, tag);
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
        let numbers: Vec<_> = start.all("index").map(tag).collect();
        let objects: Vec<_> = start.all("object").filter_map(record).collect();
        // Protocol 48 has numbers of texts under the same name before them.
        let numbers = &numbers[numbers.len() - objects.len()..];
        for (number, object) in numbers.iter().zip(objects) {
            self.receive_object(mirror, *number, object, true);
        }
        let control = start.int("control").map(|n| n as u32);
        let state = start.all("state").find_map(record);
        self.receive_control(mirror, control.filter(|n| *n != u32::MAX), state, None);
        self.look_from(start.flag("firstPerson"), start.float("cameraFov"));
        self.take_seats(mirror);
    }

    pub(super) fn tick_mirror(&mut self) {
        let Some(mut mirror) = self.host.mirror.take() else {
            return;
        };
        mirror.now += TICK;
        self.host.launched.clear();
        self.forget_blasts();
        self.replay(&mut mirror);
        self.take_seats(&mut mirror);
        self.move_ghosts(&mut mirror);
        self.host.mirror = Some(mirror);
        self.tick_weather();
        self.tick_sounds();
        self.advance(TICK);
    }
    /// All blocks up to now.
    fn replay(&mut self, mirror: &mut Mirror) {
        let recording = mirror.recording.clone();
        let mut blocks = recording.blocks_from(mirror.place);
        loop {
            let place = blocks.place;
            let block = match blocks.next() {
                Some(Ok((at, _))) if at >= mirror.now => {
                    mirror.place = place;
                    return;
                }
                Some(Ok((_, block))) => block,
                Some(Err(reason)) => {
                    mirror.report.fault = Some(reason.to_string());
                    mirror.report.over = true;
                    return;
                }
                None => {
                    mirror.report.over = true;
                    mirror.place = place;
                    return;
                }
            };
            match block {
                Block::Packet(bytes) => {
                    mirror.report.packets += 1;
                    match mirror.link.receive(bytes) {
                        Ok(Some(packet)) => self.receive(mirror, &packet),
                        Ok(None) => {}
                        Err(reason) => {
                            mirror.report.unread += 1;
                            mirror.report.fault.get_or_insert(reason);
                        }
                    }
                }
                Block::Move(step) => {
                    let number = mirror.next_move;
                    mirror.next_move += 1;
                    mirror.moves.push_back((number, step));
                    if mirror.moves.len() > MOST_MOVES {
                        mirror.moves.pop_front();
                    }
                    self.step_control(mirror, step, false);
                    if let Some(id) = self.host.control(mirror.server) {
                        let place = self.host.position(id);
                        mirror.led.push_back((number, place));
                        if mirror.led.len() > MOST_MOVES {
                            mirror.led.pop_front();
                        }
                    }
                }
                Block::View(first, width) => self.look_from(first, Some(width)),
                Block::Sent => {}
            }
        }
    }
    fn receive(&mut self, mirror: &mut Mirror, packet: &Packet) {
        let view = &packet.view;
        for event in &packet.events {
            if let Some(data) = datablock(event) {
                self.receive_datablocks(mirror, [(event, data)].into_iter());
            } else {
                self.receive_event(mirror, event);
            }
        }
        for (number, change) in &packet.objects {
            match change {
                Change::New(object) => self.receive_object(mirror, *number, object, true),
                Change::Update(object) => self.receive_object(mirror, *number, object, false),
                Change::Delete => self.drop_object(mirror, *number),
            }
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
    fn receive_event(&mut self, mirror: &mut Mirror, event: &Record) {
        match event.class {
            "NetStringEvent" => {
                let index = event.int("index").unwrap_or(0) as u32;
                let text = event.text("text").unwrap_or("");
                mirror.texts.insert(index, text.into());
            }
            "GhostAlwaysObjectEvent" => {
                let number = event.int("ghost").unwrap_or(0) as u32;
                if let Some(object) = event.all("object").find_map(record) {
                    self.receive_object(mirror, number, object, true);
                }
            }
            "GhostingMessageEvent" if event.int("message") == Some(2) => {
                let numbers: Vec<_> = mirror.ghosts.keys().copied().collect();
                for number in numbers {
                    self.drop_object(mirror, number);
                }
            }
            "GravityEvent" => {
                self.host.space.gravity = event.float("gravity").unwrap_or(0.);
            }
            "TargetInfoEvent" => self.receive_target(mirror, event),
            "TargetFreeEvent" => {
                let number = event.int("target").unwrap_or(0) as usize;
                self.host.targets.free(number);
            }
            _ => {}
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
fn tag(value: &Value) -> u32 {
    match value {
        Value::Tag(n) | Value::Word(n) => *n,
        Value::Number(n) => *n as u32,
        _ => 0,
    }
}
fn input(step: Move) -> input::Move {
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
