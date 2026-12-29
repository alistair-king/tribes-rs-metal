//! A match on another server, as its messages tell it. They come from there or
//! from a recording. Nothing is decided here: between two messages, everything only
//! goes on as it probably will. Follows the original program, see
//! `docs/original-executable.md`.
use super::{
    client,
    collision::minus,
    command, local,
    net::{
        call::{Call, Said},
        data,
        link::{Link, Packet},
        models, packet,
    },
    player::TICK,
    recording::{Block, Recording},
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
    f32::consts::{PI, TAU},
    rc::Rc,
};

mod events;
mod objects;
mod own;

/// Messages count clients from here.
const CLIENTS: u32 = world::MANAGER;
/// Things that the map shows have numbers after those of the clients.
const MARKS: usize = 128;
/// Ticks in which things glide to where they really are. The original takes 2.
/// But other players come in uneven steps, and the difference is mostly gone
/// with the next message.
const GLIDE: u32 = 8;

/// Where the messages come from.
enum Source {
    /// The recording, and the place of the next block in it.
    Recording(Rc<Recording>, usize),
    Server(Box<Call>),
}
pub(super) struct Mirror {
    source: Source,
    /// Milliseconds.
    time: f64,
    /// The receiving side of a recording.
    link: Link,
    /// The client who sees all of this.
    own: u32,
    /// The objects here, by their numbers in messages.
    ids: HashMap<u32, u32>,
    /// All that always is in sight is here.
    is_ready: bool,
    moves: own::Moves,
    /// What is still seen elsewhere than it really is.
    glides: HashMap<u32, Glide>,
    /// Position and angles along the ways of lifts and doors.
    paths: HashMap<i64, Vec<[Vector; 2]>>,
    /// The names of what the map shows.
    names: HashMap<usize, Rc<str>>,
    /// What the own team sees, one bit for each client or mark.
    seen: [u32; 8],
    /// The same while the map is open. Then the server says where they are.
    mapped: Option<[u32; 8]>,
    /// How many of each item the own player has.
    counts: BTreeMap<u32, i32>,
    /// Why this player has to leave.
    mistake: Option<String>,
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
    let (own, at) = (recording.client, recording.blocks().at);
    begin(vm, Source::Recording(recording, at), own);
}
/// Everything here already happened.
pub(super) fn is_recording(world: &World) -> bool {
    let source = world.mirror.as_ref().map(|mirror| &mirror.source);
    matches!(source, Some(Source::Recording(..)))
}
/// A server elsewhere lets this player in, with this number.
pub(super) fn join(vm: &mut Vm<World>, call: Call, client: u32) {
    begin(vm, Source::Server(call.into()), client);
}
fn begin(vm: &mut Vm<World>, source: Source, own: u32) {
    world::begin_server(&mut vm.host);
    vm.host.is_mirror = true;
    vm.host.mirror = Some(Box::new(Mirror {
        source,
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
        mapped: None,
        counts: BTreeMap::new(),
        mistake: None,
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
    if let Some(end) = mirror.tick(vm) {
        // It has nothing more to say to a server that is gone.
        vm.host.mirror = None;
        local::disconnect(vm);
        vm.eval_text(&end);
    } else if vm.host.is_mirror {
        vm.host.mirror = Some(mirror);
    } else {
        // A script ended it meanwhile.
        mirror.leave(&vm.host);
    }
}

impl Mirror {
    /// At the end, returns the script for it.
    fn tick(&mut self, vm: &mut Vm<World>) -> Option<String> {
        self.time += f64::from(TICK) * 1000.;
        let end = match &self.source {
            Source::Recording(recording, at) => {
                let (recording, at) = (recording.clone(), *at);
                (!self.replay(vm, &recording, at)).then(|| FINISHED.into())
            }
            Source::Server(_) => self.talk(vm),
        };
        if end.is_none() && self.is_ready {
            self.go_on(vm);
        }
        end
    }
    /// Take what the server says, and tell it what this player does.
    fn talk(&mut self, vm: &mut Vm<World>) -> Option<String> {
        let now = vm.host.net.time;
        let Source::Server(call) = &mut self.source else {
            return None;
        };
        for said in call.listen(now) {
            let end = match said {
                Said::Packet(packet) => {
                    self.take(vm, packet);
                    let Some(why) = self.mistake.take() else {
                        continue;
                    };
                    self.leave(&vm.host);
                    vm.set_global("errorString", why);
                    "Dropped"
                }
                Said::Welcome(_) => continue,
                Said::Silent => "TimedOut",
                Said::Refused(why) | Said::Dropped(why) => {
                    vm.set_global("errorString", why);
                    "Dropped"
                }
            };
            return Some(format!("onConnection({end});"));
        }
        let (asked, wide) = (
            local::asked(&mut vm.host.local),
            local::wide(&vm.host.local),
        );
        let known = self.moves.known;
        let Source::Server(call) = &mut self.source else {
            return None;
        };
        for (name, args) in asked {
            call.ask(&name, &args);
        }
        call.done(known);
        // What the keys want waits, too, if the server is far behind.
        let wish = (!call.is_full()).then(|| {
            let wish = packet::rounded(local::wish(&mut vm.host.local));
            call.go(wish);
            wish
        });
        call.speak(now, wide, vm.host.local.is_outside);
        if let Some(wish) = wish {
            self.go(vm, wish);
        }
        None
    }
    /// The object with a number in messages.
    #[cfg(test)]
    pub fn object(&self, number: u32) -> Option<u32> {
        self.ids.get(&number).copied()
    }
    pub fn leave(&mut self, world: &World) {
        if let Source::Server(call) = &mut self.source {
            call.leave(world.net.time);
        }
    }
    /// False at the end.
    fn replay(&mut self, vm: &mut Vm<World>, recording: &Recording, mut at: usize) -> bool {
        let mut blocks = recording.blocks_from(at);
        loop {
            let Some((time, block)) = blocks.next() else {
                return false;
            };
            if f64::from(time) > self.time {
                break;
            }
            at = blocks.at;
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
        if let Source::Recording(_, place) = &mut self.source {
            *place = at;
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
            glide.shift(&mut vm.host, *id, -1.);
        }
        let own = self.moves.steered(&vm.host);
        for id in vm.host.all(&["Player"]).collect::<Vec<_>>() {
            if Some(id) != own {
                guess(vm, id);
            }
        }
        space::mirror(vm);
        self.glides.retain(|_, glide| {
            glide.left -= 1;
            glide.left > 0
        });
        for (id, glide) in &self.glides {
            glide.shift(&mut vm.host, *id, 1.);
        }
        // Passengers and the camera go along with what is seen.
        vehicles::carry_all(vm);
        self.follow(vm);
        self.look(&mut vm.host);
        command::follow_targets(&mut vm.host);
    }
    /// Something is really somewhere else than it was seen at.
    fn glide(&mut self, world: &mut World, id: u32, seen: Pose) {
        let Some(now) = pose(world, id) else { return };
        let glide = Glide {
            place: minus(seen.0, now.0),
            turn: std::array::from_fn(|i| (seen.1[i] - now.1[i] + PI).rem_euclid(TAU) - PI),
            left: GLIDE,
        };
        glide.shift(world, id, 1.);
        self.glides.insert(id, glide);
    }
    /// Where something is seen. It is where it really is after this.
    fn settle(&mut self, world: &mut World, id: u32) -> Pose {
        let seen = pose(world, id).unwrap_or_default();
        if let Some(glide) = self.glides.remove(&id) {
            glide.shift(world, id, -1.);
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
            let word = self
                .mapped
                .unwrap_or(self.seen)
                .get(place / 32)
                .copied()
                .unwrap_or(0);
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
/// The place of something, its angles, and how far up it looks.
type Pose = (Vector, [f32; 4]);
fn pose(world: &World, id: u32) -> Option<Pose> {
    let base = world.base(id)?;
    let [x, y, z] = base.rotation;
    let up = base.body.as_ref().map_or(0., |body| body.pitch());
    Some((base.position, [x, y, z, up]))
}
/// The way between where something is seen and where it really is. It gets
/// shorter with every tick.
struct Glide {
    place: Vector,
    turn: [f32; 4],
    left: u32,
}
impl Glide {
    fn shift(&self, world: &mut World, id: u32, sign: f32) {
        let Some(base) = world.base_mut(id) else {
            return;
        };
        let part = sign * self.left as f32 / GLIDE as f32;
        base.position = matrix::add(base.position, self.place.map(|n| n * part));
        let [x, y, z, up] = self.turn.map(|n| n * part);
        base.rotation = matrix::add(base.rotation, [x, y, z]);
        if let Some(body) = &mut base.body {
            body.look([z, up]);
        }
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
