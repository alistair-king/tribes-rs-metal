//! A match on another server, as its messages tell it. They come from a
//! recording. Nothing is decided here: between two messages, everything only
//! goes on as it probably will. Follows the original program, see
//! `docs/original-executable.md`.
use super::{
    client,
    collision::minus,
    local,
    player::TICK,
    recording::{Block, Link, Packet, Recording},
    server, space, vehicles,
    world::{self, World},
};
use crate::{
    matrix::{self, Vector},
    network::packet::Change,
    vm::{Level, Native, Vm},
};
use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

mod data;
mod events;
mod objects;
mod own;

/// Messages count clients from here.
const CLIENTS: u32 = world::MANAGER;
/// Things that the map shows have numbers after those of the clients.
const MARKS: usize = 128;
/// Ticks in which things glide to where they really are.
const GLIDE: u32 = 2;

pub(super) struct Mirror {
    recording: Rc<Recording>,
    /// The place of the next block in it.
    at: usize,
    /// Milliseconds.
    time: f64,
    link: Link,
    /// The client who sees all of this.
    own: u32,
    /// The objects here, by their numbers in messages.
    ids: HashMap<u32, u32>,
    /// All that always is in sight is here.
    is_ready: bool,
    moves: own::Moves,
    /// How far from their real places things still are, and for how long.
    glides: HashMap<u32, (Vector, u32)>,
    /// Position and angles along the ways of lifts and doors.
    paths: HashMap<i64, Vec<[Vector; 2]>>,
    /// The names of what the map shows.
    names: HashMap<usize, Rc<str>>,
    /// What the own team sees, one bit for each client or mark.
    seen: [u32; 8],
    /// How many of each item the own player has.
    counts: BTreeMap<u32, i32>,
}

pub(super) const TABLE: &[(&str, usize, usize, Native<World>)] = &[
    ("playDemo", 1, 1, |vm, a| {
        play(vm, &a[0]);
        "True".into()
    }),
    // It would show the messages as fast as possible.
    ("timeDemo", 1, 1, |vm, a| {
        play(vm, &a[0]);
        "True".into()
    }),
];
const FINISHED: &str = "onPlaybackFinished();";

fn play(vm: &mut Vm<World>, file: &str) {
    local::disconnect(vm);
    let recording = match vm.files.read(file).and_then(Recording::parse) {
        Ok(recording) => Rc::new(recording),
        Err(e) => {
            vm.print(Level::Warning, format!("Could not play {file}: {e}"));
            vm.host.server.schedule(&FINISHED.into(), 0., 0);
            return;
        }
    };
    world::begin_server(&mut vm.host);
    vm.host.is_mirror = true;
    let own = recording.client;
    vm.host.mirror = Some(Box::new(Mirror {
        at: recording.blocks().at,
        recording,
        time: 0.,
        link: Link::default(),
        own,
        ids: HashMap::new(),
        is_ready: false,
        moves: own::Moves::default(),
        glides: HashMap::new(),
        paths: HashMap::new(),
        names: HashMap::new(),
        seen: [0; 8],
        counts: BTreeMap::new(),
    }));
    local::watch(vm, own);
}

/// Let one tick pass.
pub(super) fn advance(vm: &mut Vm<World>) {
    // A script may end it here.
    server::pass_time(vm);
    let Some(mut mirror) = vm.host.mirror.take() else {
        return;
    };
    if mirror.tick(vm) {
        vm.host.mirror = Some(mirror);
    } else {
        local::disconnect(vm);
        vm.eval_text(FINISHED);
    }
}

impl Mirror {
    /// False at the end.
    fn tick(&mut self, vm: &mut Vm<World>) -> bool {
        self.time += f64::from(TICK) * 1000.;
        let recording = self.recording.clone();
        let mut blocks = recording.blocks_from(self.at);
        loop {
            let Some((time, block)) = blocks.next() else {
                return false;
            };
            if f64::from(time) > self.time {
                break;
            }
            self.at = blocks.at;
            match block {
                Block::Packet(bytes) => match self.link.receive(bytes) {
                    Ok(packet) => self.take(vm, packet),
                    Err(e) => {
                        vm.print(Level::Error, format!("The recording can't be read: {e}"));
                        return false;
                    }
                },
                Block::Move(wish, _) => self.go(vm, wish),
                Block::Action(number, value) => local::perform(vm, number, value, true),
            }
        }
        if self.is_ready {
            self.go_on(vm);
        }
        true
    }
    fn take(&mut self, vm: &mut Vm<World>, packet: Packet) {
        for event in &packet.events {
            self.event(vm, event);
        }
        // What the player steers may only come with the objects.
        for (index, change) in packet.objects {
            match change {
                Change::New(record) => self.begin(vm, index, &record),
                Change::Update(record) => self.update(vm, index, &record, false),
                Change::Delete => self.end(vm, index),
            }
        }
        if packet.complete {
            self.is_ready = true;
            local::got_objects(vm);
        }
        if let Some(view) = &packet.view {
            self.view(vm, view);
        }
    }

    /// Everything goes on by one tick.
    fn go_on(&mut self, vm: &mut Vm<World>) {
        self.glides.retain(|id, _| vm.host.base(*id).is_some());
        for (id, glide) in &self.glides {
            shift(&mut vm.host, *id, *glide, -1.);
        }
        let own = self.moves.steered(&vm.host);
        for id in vm.host.all(&["Player"]).collect::<Vec<_>>() {
            if Some(id) != own {
                guess(vm, id);
            }
        }
        space::mirror(vm);
        self.glides.retain(|_, (_, left)| {
            *left -= 1;
            *left > 0
        });
        for (id, glide) in &self.glides {
            shift(&mut vm.host, *id, *glide, 1.);
        }
        self.look(&mut vm.host);
    }
    /// Something is really somewhere else than it was seen at.
    fn glide(&mut self, world: &mut World, id: u32, seen: Vector) {
        let glide = (minus(seen, world.place(id).position), GLIDE);
        shift(world, id, glide, 1.);
        self.glides.insert(id, glide);
    }
    /// Where something really is, while it glides there.
    fn settle(&mut self, world: &mut World, id: u32) -> Vector {
        let seen = world.place(id).position;
        if let Some(glide) = self.glides.remove(&id) {
            shift(world, id, glide, -1.);
        }
        seen
    }
    /// The server says whom the own team sees.
    fn look(&self, world: &mut World) {
        let team = world.server.client_by_id(self.own).map_or(-1, |c| c.team);
        let bit = super::sensors::bit(team);
        let clients = world.server.clients.iter();
        let bodies = clients.filter_map(|c| Some(((c.id - CLIENTS) as usize, c.owned?)));
        let marks = world.server.marks.iter().enumerate();
        let marks = marks.filter_map(|(place, id)| Some((MARKS + place, (*id)?)));
        for (place, id) in bodies.chain(marks).collect::<Vec<_>>() {
            let word = self.seen.get(place / 32).copied().unwrap_or(0);
            if let Some(base) = world.base_mut(id) {
                let is_seen = word >> (place % 32) & 1 != 0;
                base.seen_by = if is_seen { bit } else { 0 };
            }
        }
    }
    fn client<'a>(&self, world: &'a mut World) -> &'a mut client::Client {
        client::known(world, self.own)
    }
}
/// Move something by a part of the way that it still has to glide.
fn shift(world: &mut World, id: u32, (way, left): (Vector, u32), sign: f32) {
    if let Some(base) = world.base_mut(id) {
        let part = sign * left as f32 / GLIDE as f32;
        base.position = matrix::add(base.position, way.map(|n| n * part));
    }
}
/// What a player whom someone else steers does in a tick.
fn guess(vm: &mut Vm<World>, id: u32) {
    let base = vm.host.base(id).unwrap();
    let wish = match base.gear.is_dead() {
        true => Default::default(),
        false => base.wish,
    };
    space::guess(vm, id, &wish);
}
