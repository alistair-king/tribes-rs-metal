//! The objects that one player elsewhere knows, and what the player sees and
//! carries. Only the latest state counts, so a packet holds what differs from
//! what the player was told, and a lost packet makes that unknown again.
use super::{
    facts::{self, Teller, NOTHING, PLAYERS, SCENERY},
    packet,
};
use crate::{
    first::{
        client::Client,
        command, sensors,
        world::{State, World, MANAGER},
    },
    matrix::Vector,
    network::{
        bits::Writer,
        packet::Change,
        wire::{self, Known, List, Record, Unit, Value, FIRST},
    },
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Numbers of objects have 10 bits, and the last one means nothing.
const WIDTH: usize = 10;
/// How much more urgent something gets with each packet it waits for.
const WAITING: f32 = 0.2;
/// Metres that players see if the mission doesn't say it.
const FAR: f32 = 1000.;
/// Pages of the player's program.
const PLAY: i32 = 1;
const MAP: i32 = 2;
const INVENTORY: i32 = 4;
/// Places on the map in one packet.
const PLACES: u32 = 8;
const MOST_PLACES: u32 = 256;
/// How the original marks someone or something that the team sees.
const SENSED: u32 = 1;
/// Limits of the change of a number of items in one packet.
const CHANGES: [i32; 2] = [-511, 511];

type Key = (usize, u32);
#[derive(PartialEq)]
enum What {
    Stamp(u32),
    Fields(Vec<(&'static str, Value)>),
}
struct Told {
    /// The packet that said so.
    packet: u32,
    what: What,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// The player hasn't heard of it.
    Unknown,
    /// Its first description is on the way.
    Coming,
    Known,
    /// The message that it is gone is on the way.
    Leaving,
}
struct Ghost {
    id: u32,
    class: &'static str,
    stage: Stage,
    /// The player shouldn't know it any more.
    gone: bool,
    told: HashMap<Key, Told>,
    waits: f32,
}
#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    /// There are no objects.
    #[default]
    Off,
    /// What everyone always knows is on the way.
    Starting,
    /// The message that this is complete is on the way.
    Complete,
    On,
}
/// What was in a packet, in case it gets lost.
#[derive(Default)]
struct Sent {
    ghosts: Vec<(u32, Stage, Vec<Key>)>,
    visible: Vec<(usize, u32)>,
    counts: Vec<(u32, i32)>,
    shops: Vec<usize>,
    /// The scenery of this mission is complete.
    complete: Option<u32>,
}

#[derive(Default)]
pub struct Seen {
    ghosts: BTreeMap<u32, Ghost>,
    /// Numbers of the objects that the player surely knows.
    numbers: HashMap<u32, u32>,
    phase: Phase,
    /// How often the objects started again.
    missions: u32,
    /// How many packets there were, and what those hold that are on the way.
    packets: u32,
    writing: Sent,
    flying: BTreeMap<u32, (u32, Sent)>,
    visible: [u32; 8],
    counts: BTreeMap<u32, i32>,
    /// What a station offers and marks, in groups of 32 items.
    shops: BTreeMap<usize, [u32; 2]>,
    /// The next place on the map.
    place: u32,
}
/// What is the same for all players.
pub struct Now<'a> {
    pub world: &'a World,
    pub limits: HashMap<u32, [f32; 2]>,
    pub tick: u32,
}

impl Seen {
    pub fn number(&self, id: u32) -> Option<u32> {
        self.numbers.get(&id).copied()
    }
    pub fn is_loading(&self) -> bool {
        self.phase != Phase::On
    }
    /// The object with a number.
    #[cfg(test)]
    pub fn known(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.numbers.iter().map(|(id, number)| (*id, *number))
    }
    /// The mission is over, and the objects go.
    pub fn end(&mut self) {
        self.phase = Phase::Off;
        self.missions += 1;
    }
    pub fn start(&mut self) {
        self.phase = Phase::Starting;
        self.missions += 1;
    }

    /// The packet that was just written has this number.
    pub fn sent(&mut self, packet: u32) {
        let sent = std::mem::take(&mut self.writing);
        self.flying.insert(packet, (self.packets, sent));
        self.packets += 1;
    }
    /// A packet arrived or was lost.
    pub fn settle(&mut self, packet: u32, arrived: bool) {
        let Some((packet, sent)) = self.flying.remove(&packet) else {
            return;
        };
        for (number, stage, keys) in sent.ghosts {
            let Some(ghost) = self.ghosts.get_mut(&number) else {
                continue;
            };
            match (stage, arrived) {
                (Stage::Coming, true) | (Stage::Leaving, false) => {
                    ghost.stage = Stage::Known;
                    self.numbers.insert(ghost.id, number);
                }
                (Stage::Coming, false) => {
                    ghost.stage = Stage::Unknown;
                    ghost.told.clear();
                }
                (Stage::Leaving, true) => {
                    self.ghosts.remove(&number);
                }
                (Stage::Known, false) => {
                    for key in keys {
                        let told = ghost.told.get(&key);
                        if told.is_some_and(|told| told.packet == packet) {
                            ghost.told.remove(&key);
                        }
                    }
                }
                _ => {}
            }
        }
        if sent.complete == Some(self.missions) && self.phase == Phase::Complete {
            self.phase = if arrived { Phase::On } else { Phase::Starting };
        }
        if arrived {
            return;
        }
        for (part, changed) in sent.visible {
            self.visible[part] ^= changed;
        }
        for (item, change) in sent.counts {
            *self.counts.entry(item).or_default() -= change;
        }
        for group in sent.shops {
            self.shops.remove(&group);
        }
    }

    fn teller<'a>(&'a self, now: &'a Now<'_>, client: u32, new: bool) -> Teller<'a> {
        Teller {
            world: now.world,
            numbers: &self.numbers,
            client,
            limits: &now.limits,
            tick: now.tick,
            new,
        }
    }
    /// The first description of an object.
    fn introduce(&self, now: &Now<'_>, client: u32, ghost: &mut Ghost) -> Record {
        let packet = self.packets;
        let teller = self.teller(now, client, false);
        // What it leaves out is as usual, so the player knows that too.
        let told = teller.describe(ghost.id, ghost.class).units.into_iter();
        let told = told.map(|unit| {
            let what = what(&teller, ghost, &unit);
            (unit.key, Told { packet, what })
        });
        let mut told: HashMap<_, _> = told.collect();
        let base = now.world.told_base(ghost.id);
        if base.is_some_and(|(base, _)| base.shot.as_ref().is_some_and(|s| s.end.is_some())) {
            // Only the next message can say that it exploded.
            told.clear();
        }
        ghost.told = told;
        let teller = self.teller(now, client, true);
        teller.describe(ghost.id, ghost.class).record(|_| true)
    }
    /// What the player doesn't know about an object yet.
    fn update(&self, now: &Now<'_>, client: u32, ghost: &mut Ghost) -> Option<(Record, Vec<Key>)> {
        let teller = self.teller(now, client, false);
        let built = teller.describe(ghost.id, ghost.class);
        let packet = self.packets;
        let mut news = Vec::new();
        for unit in built.units.iter().filter(|unit| !unit.fields.is_empty()) {
            let what = what(&teller, ghost, unit);
            if ghost.told.get(&unit.key).is_none_or(|old| old.what != what) {
                news.push((unit.key, Told { packet, what }));
            }
        }
        let is_there = |key: &Key| built.units.iter().any(|unit| unit.key == *key);
        ghost.told.retain(|key, _| is_there(key));
        let keys: Vec<_> = news.iter().map(|(key, _)| *key).collect();
        ghost.told.extend(news);
        let record = built.record(|unit| keys.contains(&unit.key));
        (!keys.is_empty()).then_some((record, keys))
    }

    /// Find a number for each object that the player should know.
    fn choose(&mut self, now: &Now<'_>, client: &Client) {
        let wanted = self.wanted(now.world, client);
        for ghost in self.ghosts.values_mut() {
            ghost.gone = !wanted.contains_key(&ghost.id);
        }
        self.ghosts
            .retain(|_, ghost| !ghost.gone || ghost.stage != Stage::Unknown);
        let known: BTreeSet<_> = self.ghosts.values().map(|ghost| ghost.id).collect();
        let used: BTreeSet<_> = self.ghosts.keys().copied().collect();
        let free = (0..NOTHING).filter(|number| !used.contains(number));
        let new = wanted.into_iter().filter(|(id, _)| !known.contains(id));
        for (number, (id, class)) in free.zip(new) {
            let ghost = Ghost {
                id,
                class,
                stage: Stage::Unknown,
                gone: false,
                told: HashMap::new(),
                waits: 0.,
            };
            self.ghosts.insert(number, ghost);
        }
    }
    fn wanted(&self, world: &World, client: &Client) -> BTreeMap<u32, &'static str> {
        let around = Around::new(world, client);
        let own = [client.owned, client.control, client.camera];
        let all = world.told().filter_map(|(id, class)| {
            let class = facts::class_of(class)?;
            let is_wanted = match self.phase {
                Phase::Off => false,
                _ if SCENERY.contains(&class) => true,
                Phase::On if own.contains(&Some(id)) => true,
                Phase::On if class == "ObserverCamera" => false,
                Phase::On => around.far(world, id) < around.reach,
                _ => false,
            };
            is_wanted.then_some((id, class))
        });
        all.collect()
    }

    /// Changes of the objects, until the packet has so many bits.
    pub fn write(
        &mut self,
        now: &Now<'_>,
        client: &Client,
        bits: &mut Writer,
        known: &mut Known,
        most: usize,
        may_complete: bool,
    ) -> Result<(), String> {
        self.choose(now, client);
        let start = bits.pos;
        let mut urgent = self.urgent(now.world, client);
        // First, the last mission goes.
        let is_leaving = self.ghosts.values().any(|ghost| ghost.gone);
        let is_starting = self.phase == Phase::Starting && !is_leaving;
        if self.phase != Phase::On && !is_starting {
            urgent.retain(|number| self.ghosts[number].gone);
        }
        let is_complete = is_starting && may_complete && {
            let mut all = self.ghosts.values();
            all.all(|ghost| ghost.stage == Stage::Known)
        };
        bits.flag(true);
        bits.flag(is_starting);
        bits.int(WIDTH as u32 - 3, 3);
        let mut count = 0;
        let mut result = Ok(());
        let mut ghosts = std::mem::take(&mut self.ghosts);
        for number in urgent {
            let ghost = ghosts.get_mut(&number).expect("a listed ghost");
            if bits.pos >= most {
                ghost.waits += WAITING;
                continue;
            }
            let (change, stage, keys) = match ghost.stage {
                Stage::Known if ghost.gone => (Change::Delete, Stage::Leaving, Vec::new()),
                Stage::Known => match self.update(now, client.id, ghost) {
                    Some((record, keys)) => (Change::Update(record), Stage::Known, keys),
                    None => continue,
                },
                _ => {
                    let record = self.introduce(now, client.id, ghost);
                    (Change::New(record), Stage::Coming, Vec::new())
                }
            };
            let own = is_starting.then_some(ghost.id);
            let place = bits.pos;
            if let Err(e) = packet::write_object(bits, known, WIDTH, number, &change, own) {
                bits.back_to(place);
                result = Err(e);
                continue;
            }
            count += 1;
            ghost.stage = stage;
            ghost.waits = 0.;
            if stage == Stage::Leaving {
                self.numbers.remove(&ghost.id);
            }
            self.writing.ghosts.push((number, stage, keys));
        }
        self.ghosts = ghosts;
        if count == 0 && !is_complete {
            bits.back_to(start);
            bits.flag(false);
            return result;
        }
        bits.flag(false);
        if is_starting {
            bits.flag(is_complete);
        }
        if is_complete {
            self.phase = Phase::Complete;
            self.writing.complete = Some(self.missions);
        }
        result
    }
    /// The objects there may be something to say about, the most urgent first.
    fn urgent(&self, world: &World, client: &Client) -> Vec<u32> {
        let around = Around::new(world, client);
        let mut found = Vec::new();
        for (number, ghost) in &self.ghosts {
            let is_known = ghost.stage == Stage::Known;
            let is_still = SCENERY.contains(&ghost.class) && ghost.class != "InteriorShape";
            if matches!(ghost.stage, Stage::Coming | Stage::Leaving)
                || is_known && is_still && !ghost.gone
            {
                continue;
            }
            let is_own = Some(ghost.id) == client.control;
            let class = match ghost.class {
                // Something that is gone shouldn't be seen any longer.
                _ if ghost.gone => 8.,
                _ if is_own => 4.,
                "Player" | "Flier" => 1.,
                class if facts::THINGS.contains(&class) => 0.,
                class if SCENERY.contains(&class) => 0.,
                _ => 2.,
            };
            let near = 1. - (around.far(world, ghost.id) / around.reach).min(1.);
            found.push((class + near + ghost.waits, *number));
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.into_iter().map(|(_, number)| number).collect()
    }

    /// What the player sees, steers and carries.
    pub fn view(&mut self, now: &Now<'_>, client: &Client, done: u32) -> Record {
        let world = now.world;
        let number = |n: u32| Value::Number(n.into());
        let flag = |on: bool| number(u32::from(on));
        let body = client.owned.and_then(|id| world.base(id));
        let control = client
            .control
            .zip(client.control.and_then(|id| self.number(id)));
        let mut fields = vec![
            ("mode", number(client.screen as u32)),
            ("showsScores", flag(client.shows_scores)),
            ("acknowledged", Value::Word(done)),
        ];
        let flash = body.map_or(0., |body| body.gear.flash).clamp(0., 1.);
        fields.push(("damageFlash", Value::Number(flash.into())));
        fields.push(("control", number(control.map_or(NOTHING, |(_, n)| n))));
        if let Some((id, _)) = control {
            let state = self.teller(now, client.id, false).control(id);
            fields.extend(state.map(|state| ("state", Value::Record(state.into()))));
        }
        if client.screen == INVENTORY {
            self.shop(world, client, &mut fields);
        }
        fields.push(("clearItems", flag(false)));
        let none = BTreeMap::new();
        self.count(
            world,
            body.map_or(&none, |body| &body.gear.counts),
            &mut fields,
        );
        match client.screen {
            MAP => self.places(world, client.team, &mut fields),
            PLAY => self.look(world, client.team, &mut fields),
            _ => {}
        }
        Record {
            class: "packet",
            fields,
        }
    }
    fn shop(&mut self, world: &World, client: &Client, fields: &mut Vec<(&'static str, Value)>) {
        let items: Vec<_> = world.all_data("ItemData").collect();
        for (group, items) in items.chunks(32).enumerate() {
            let lists = [&client.shopping, &client.buying].map(|list| {
                let bits = items.iter().enumerate();
                let bits = bits.filter(|(_, item)| list.contains(item));
                bits.map(|(bit, _)| 1 << bit).sum::<u32>()
            });
            if self.shops.get(&group) == Some(&lists) {
                continue;
            }
            self.shops.insert(group, lists);
            self.writing.shops.push(group);
            fields.push(("items", Value::Number(group as f64)));
            for (name, bits) in ["shopping", "buying"].into_iter().zip(lists) {
                let bits = if bits == 0 {
                    Value::None
                } else {
                    Value::Word(bits)
                };
                fields.push((name, bits));
            }
        }
    }
    fn count(
        &mut self,
        world: &World,
        counts: &BTreeMap<u32, i32>,
        fields: &mut Vec<(&'static str, Value)>,
    ) {
        for (place, id) in world.all_data("ItemData").enumerate() {
            let known = self.counts.entry(id).or_default();
            let change = counts.get(&id).copied().unwrap_or(0) - *known;
            if change != 0 {
                let change = change.clamp(CHANGES[0], CHANGES[1]);
                *known += change;
                self.writing.counts.push((id, change));
                fields.push(("item", Value::Number(place as f64)));
                fields.push(("change", Value::Number(change.into())));
            }
        }
    }
    /// What the team sees, one bit for each client or mark.
    fn look(&mut self, world: &World, team: i32, fields: &mut Vec<(&'static str, Value)>) {
        let mut seen = [0; 8];
        for (place, _) in shown(world, team) {
            seen[place as usize / 32] |= 1 << (place % 32);
        }
        for (part, now) in seen.into_iter().enumerate() {
            let changed = now ^ self.visible[part];
            if changed != 0 {
                self.visible[part] = now;
                self.writing.visible.push((part, changed));
                fields.push(("part", Value::Number(part as f64)));
                fields.push(("changed", Value::Word(changed)));
            }
        }
    }
    /// The next places on the map.
    fn places(&mut self, world: &World, team: i32, fields: &mut Vec<(&'static str, Value)>) {
        let number = |n: u32| Value::Number(n.into());
        let from = self.place;
        self.place = (from + PLACES) % MOST_PLACES;
        fields.push(("from", number(from)));
        let places = from..self.place.max(from + PLACES);
        for (place, id) in shown(world, team) {
            let Some(base) = world.base(id).filter(|_| places.contains(&place)) else {
                continue;
            };
            let Some(data) = base.data else { continue };
            let class = world.class(data);
            let kind = wire::known_class(List::Datablocks, FIRST, &class);
            let Some((kind, _)) = kind else { continue };
            let [x, y, _] = base.position;
            let steps = command::steps(world, [x, y]);
            fields.push(("target", number(place)));
            fields.push(("x", Value::Number(steps[0].into())));
            fields.push(("y", Value::Number(steps[1].into())));
            fields.push(("sensed", number(SENSED)));
            fields.push(("team", number(base.team.clamp(0, 3) as u32)));
            if place < PLAYERS {
                fields.push(("status", number(1)));
            } else {
                let works = base.state == State::Enabled;
                fields.push(("active", Value::Number(f64::from(u8::from(base.is_active)))));
                fields.push(("working", Value::Number(f64::from(u8::from(works)))));
            }
            fields.push(("type", number(kind)));
            let place = super::data::place(world, data).unwrap_or(0);
            fields.push(("data", number(place)));
        }
    }
}
/// The players and marks that a team knows, by their numbers.
fn shown(world: &World, team: i32) -> impl Iterator<Item = (u32, u32)> + '_ {
    let clients = world.server.clients.iter();
    let bodies = clients.filter_map(|client| Some((client.id - MANAGER, client.owned?)));
    let marks = world.server.marks.iter().zip(PLAYERS..);
    let marks = marks.filter_map(|(id, place)| Some((place, (*id)?)));
    let all = bodies.chain(marks);
    all.filter(move |(place, id)| {
        *place < MOST_PLACES
            && (world.base(*id)).is_some_and(|base| base.seen_by & sensors::bit(team) != 0)
    })
}
fn what(teller: &Teller<'_>, ghost: &Ghost, unit: &Unit) -> What {
    match teller.stamp(ghost.id, ghost.class, unit) {
        Some(stamp) => What::Stamp(stamp),
        None => What::Fields(unit.fields.clone()),
    }
}
/// Where a player looks from, and how far.
struct Around {
    from: Vector,
    reach: f32,
}
impl Around {
    fn new(world: &World, client: &Client) -> Self {
        let land = world.all(&["SimTerrain"]).next();
        let reach = land.map_or(0., |land| world.number(land, "visibleDistance"));
        let base = client.control.and_then(|id| world.base(id));
        Self {
            from: base.map_or([0.; 3], |base| base.position),
            reach: if reach > 0. { reach } else { FAR },
        }
    }
    fn far(&self, world: &World, id: u32) -> f32 {
        let at = world
            .told_base(id)
            .map_or(self.from, |(base, _)| base.position);
        let square: f32 = (0..3).map(|i| (at[i] - self.from[i]).powi(2)).sum();
        square.sqrt()
    }
}
