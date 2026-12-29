//! What a server tells a player once, or again when it changes: teams, people,
//! scores, orders, data blocks and sounds. `mirror/events.rs` reads it.
use super::{data, facts, link, link::Post, Heard};
use crate::{
    first::{
        client::{self, Client, Person},
        command::Order,
        world::{World, MANAGER},
    },
    matrix::Vector,
    network::wire::{self, Record, Value, FIRST},
    vm::Vm,
};
use std::{collections::BTreeMap, rc::Rc};

/// Types of data blocks, and what stands for the number of none.
const TYPES: u32 = 31;
const NO_DATA: u32 = 255;
/// The original has one object that knows all ways of lifts and doors.
const PATHS: u32 = 42;
/// Answers to an order.
const WAITS: u32 = 1;
const ACCEPTED: u32 = 2;

type Score = (Rc<str>, i32);

/// What a player was told.
#[derive(Default)]
pub struct News {
    missions: Option<u32>,
    teams: BTreeMap<i32, [Rc<str>; 2]>,
    people: BTreeMap<u32, Known>,
    scores: BTreeMap<i32, Score>,
    headings: [Rc<str>; 2],
    objectives: BTreeMap<i32, Rc<str>>,
    names: BTreeMap<usize, Rc<str>>,
    has_data: bool,
}
struct Known {
    person: Person,
    team: i32,
    skin: Rc<str>,
    score: Score,
    leader: Option<u32>,
    order: Option<Told>,
}
/// An order without its answer. Players follow targets by themselves.
#[derive(Clone, PartialEq)]
struct Told {
    icon: i32,
    by: u32,
    point: Option<[i32; 2]>,
    target: Option<u32>,
    is_accepted: bool,
}
impl Told {
    fn new(world: &World, order: &Order) -> Self {
        let target = order.target.and_then(|id| target(world, id));
        Self {
            icon: order.icon,
            by: order.by,
            point: target.is_none().then_some(order.point),
            target,
            is_accepted: order.is_accepted,
        }
    }
}
/// The number of a player's body or of something on the map.
fn target(world: &World, id: u32) -> Option<u32> {
    let marks = &world.server.marks;
    let mark = marks.iter().position(|mark| *mark == Some(id));
    let mark = mark.map(|mark| facts::PLAYERS + mark as u32);
    let mut clients = world.server.clients.iter();
    mark.or_else(|| {
        let owner = clients.find(|client| client.owned == Some(id));
        owner.map(|client| client.id - MANAGER)
    })
}

fn event(class: &'static str, fields: Vec<(&'static str, Value)>) -> Record {
    Record { class, fields }
}
fn number(n: impl Into<f64>) -> Value {
    Value::Number(n.into())
}
fn flag(on: bool) -> Value {
    number(u32::from(on))
}
fn text(text: &str) -> Value {
    Value::Text(text.to_owned())
}
fn short(client: u32) -> Value {
    number(client - MANAGER)
}
fn word(n: i32) -> Value {
    Value::Word(n as u32)
}

impl News {
    /// Post all that is new for this player.
    pub fn tell(&mut self, vm: &mut Vm<World>, client: u32, post: &mut Post) {
        let missions = vm.host.server.missions;
        if self
            .missions
            .replace(missions)
            .is_some_and(|n| n != missions)
        {
            post.push(event("MissionResetEvent", Vec::new()));
            self.teams.clear();
            self.objectives.clear();
            self.names.clear();
        }
        let has_teams = self.teams(vm, post);
        self.people(&vm.host, post, has_teams);
        let Some(own) = vm.host.server.client_mut(client) else {
            return;
        };
        let calls = std::mem::take(&mut own.calls);
        let messages = std::mem::take(&mut own.messages);
        for call in calls {
            post.push(link::remote(&call[0], &call[1..]));
        }
        if !std::mem::replace(&mut self.has_data, true) {
            super::models::prepare(vm);
            data_blocks(&vm.host, post);
        }
        for (kind, sender, line) in messages {
            let fields = vec![
                ("sender", number(sender)),
                ("channel", number(kind)),
                ("text", text(&line)),
            ];
            post.push(event("PlayerSayEvent", fields));
        }
        self.scores(&vm.host, post);
        self.objectives(&vm.host, client, post);
        self.names(&vm.host, post);
    }
    fn teams(&mut self, vm: &Vm<World>, post: &mut Post) -> bool {
        let count = vm.host.all(&["TeamGroup"]).count() as i32;
        let mut is_new = false;
        for team in -1..count {
            let name = client::team_name(vm, team);
            let skin = vm.global(&format!("Server::teamSkin{team}"));
            let now = [name, skin];
            if self.teams.get(&team) == Some(&now) {
                continue;
            }
            let fields = vec![
                ("score", word(0)),
                ("team", word(team)),
                ("name", text(&now[0])),
                ("skin", text(&now[1])),
            ];
            post.push(event("TeamAddEvent", fields));
            self.teams.insert(team, now);
            is_new = true;
        }
        is_new
    }
    /// Programs give players the skin of a team that is new.
    fn people(&mut self, world: &World, post: &mut Post, has_teams: bool) {
        let clients = &world.server.clients;
        let is_same = |id: &u32, known: &Known| {
            let client = world.server.client_by_id(*id);
            client.is_some_and(|client| client.person.name == known.person.name)
        };
        self.people.retain(|id, known| {
            let stays = is_same(id, known);
            if !stays {
                post.push(event("PlayerRemoveEvent", vec![("client", short(*id))]));
            }
            stays
        });
        // The oldest one is the last in the list.
        for client in clients.iter().rev() {
            let known = self.people.entry(client.id).or_insert_with(|| {
                post.push(joined(client));
                Known {
                    person: client.person.clone(),
                    team: client.team,
                    skin: client.skin.clone(),
                    score: Score::default(),
                    leader: None,
                    order: None,
                }
            });
            known.tell(world, client, post, has_teams);
        }
    }
    fn scores(&mut self, world: &World, post: &mut Post) {
        let headings = &world.server.headings;
        for (i, is_team) in [false, true].into_iter().enumerate() {
            if self.headings[i] != headings[i] {
                self.headings[i] = headings[i].clone();
                let whose = if is_team {
                    ("team", number(-1))
                } else {
                    ("client", number(0))
                };
                post.push(score(whose, &(headings[i].clone(), 0)));
            }
        }
        // The number of nobody's team stands for the heading.
        for (team, now) in world.server.scores.range(0..) {
            if self.scores.get(team) != Some(now) {
                self.scores.insert(*team, now.clone());
                post.push(score(("team", number(*team)), now));
            }
        }
    }
    fn objectives(&mut self, world: &World, client: u32, post: &mut Post) {
        let team = world.server.client_by_id(client).map(|client| client.team);
        let lines = team.and_then(|team| world.server.objectives.get(&team));
        let lines = lines.cloned().unwrap_or_default();
        let mut line = |number: i32, line: &str| {
            let fields = vec![("line", word(number)), ("text", text(line))];
            post.push(event("TeamObjectiveEvent", fields));
        };
        if self.objectives.keys().any(|old| !lines.contains_key(old)) {
            line(-1, "");
            self.objectives.clear();
        }
        for (place, now) in &lines {
            if self.objectives.get(place) != Some(now) {
                line(*place, now);
            }
        }
        self.objectives = lines;
    }
    fn names(&mut self, world: &World, post: &mut Post) {
        for (mark, id) in world.server.marks.iter().enumerate() {
            let Some(base) = id.and_then(|id| world.base(id)) else {
                continue;
            };
            if self.names.get(&mark).map_or("", |name| name) != &*base.map_name {
                self.names.insert(mark, base.map_name.clone());
                let fields = vec![
                    ("target", number(mark as u32)),
                    ("name", text(&base.map_name)),
                ];
                post.push(event("TargetNameEvent", fields));
            }
        }
    }
}
impl Known {
    fn tell(&mut self, world: &World, client: &Client, post: &mut Post, has_teams: bool) {
        let id = ("client", short(client.id));
        let mut is_dressed = !has_teams;
        if self.team != client.team {
            self.team = client.team;
            is_dressed = false;
            let team = ("team", number(client.team));
            post.push(event("PlayerTeamChangeEvent", vec![id.clone(), team]));
        }
        if self.skin != client.skin || !is_dressed {
            self.skin = client.skin.clone();
            let skin = ("skin", text(&client.skin));
            post.push(event("PlayerSkinEvent", vec![id.clone(), skin]));
        }
        if self.score != client.score {
            self.score = client.score.clone();
            post.push(score(id.clone(), &client.score));
        }
        if self.leader != client.leader {
            self.leader = client.leader;
            let leader = client.leader.map_or(Value::None, short);
            let fields = vec![id.clone(), ("commander", leader)];
            post.push(event("PlayerSelectCmdrEvent", fields));
        }
        let order = client.order.as_ref().map(|order| Told::new(world, order));
        if self.order != order {
            let old = std::mem::replace(&mut self.order, order.clone());
            let waited = |old: Told| Told {
                is_accepted: true,
                ..old
            };
            let is_answer = order.is_some() && old.map(waited) == order;
            post.push(ordered(id, order, client.order.as_ref(), is_answer));
        }
    }
}
fn joined(client: &Client) -> Record {
    let fields = vec![
        ("client", Value::Word(client.id)),
        ("own", flag(false)),
        ("name", text(&client.person.name)),
        ("skin", text(&client.skin)),
        ("voice", text(&client.person.voice)),
        ("gender", flag(client.person.is_female)),
        ("team", word(client.team)),
        ("info", Value::None),
    ];
    event("PlayerAddEvent", fields)
}
fn score(whose: (&'static str, Value), (line, order): &Score) -> Record {
    let fields = vec![
        ("isTeam", flag(whose.0 == "team")),
        whose,
        ("score", word(*order)),
        ("text", text(line)),
    ];
    event("DeltaScoreEvent", fields)
}
fn ordered(
    id: (&'static str, Value),
    told: Option<Told>,
    order: Option<&Order>,
    is_answer: bool,
) -> Record {
    let status = told.as_ref().map_or(0, |told| match told.is_accepted {
        true => ACCEPTED,
        false => WAITS,
    });
    let mut fields = vec![
        id,
        ("status", number(status)),
        ("answered", flag(is_answer)),
    ];
    if let Some((told, order)) = told.zip(order).filter(|_| !is_answer) {
        fields.extend([
            ("commander", number(told.by.saturating_sub(MANAGER))),
            ("icon", number(told.icon)),
            ("waypoint", told.target.map_or(Value::None, number)),
            ("x", number(order.point[0])),
            ("y", number(order.point[1])),
        ]);
    }
    // The words come as a message.
    fields.push(("ownText", flag(false)));
    event("PlayerCommandEvent", fields)
}
fn data_blocks(world: &World, post: &mut Post) {
    let mut block = |kind: u32, count: u32, index: u32, data: Option<Record>| {
        let mut fields = vec![
            ("type", number(kind)),
            ("count", number(count)),
            ("index", number(index)),
        ];
        fields.extend(data.map(|data| ("data", Value::Record(data.into()))));
        post.push(event("DataBlockEvent", fields));
    };
    for kind in 0..TYPES {
        let class = wire::datablock_class(FIRST, kind).ok();
        let all: Vec<_> = class
            .into_iter()
            .flat_map(|class| world.all_data(class).map(move |id| (class, id)))
            .collect();
        for (place, (class, id)) in all.iter().enumerate() {
            let data = data::record(world, *id, class);
            block(kind, all.len() as u32, place as u32, Some(data));
        }
        if all.is_empty() {
            block(kind, 0, NO_DATA, None);
        }
    }
}
/// The ways of lifts and doors. Players need them before the objects.
pub fn paths(world: &World, post: &mut Post) {
    for (path, id) in facts::paths(world).enumerate() {
        let route = world.base(id).and_then(|base| base.route.as_ref());
        let points = route.map_or(&[][..], |route| route.points());
        let mut fields = vec![
            ("id", Value::Word(PATHS)),
            ("path", Value::Word(path as u32)),
            ("loops", flag(false)),
            ("points", Value::Word(points.len() as u32)),
        ];
        for (i, [position, rotation]) in points.iter().enumerate() {
            let next = &points[(i + 1) % points.len()];
            let to = |from: &Vector, to: &Vector| std::array::from_fn(|i| to[i] - from[i]);
            let rows: [(&str, Vector); 4] = [
                ("turn", to(rotation, &next[1])),
                ("way", to(position, &next[0])),
                ("rotation", *rotation),
                ("position", *position),
            ];
            for (name, row) in rows {
                fields.extend(row.map(|n| (name, Value::Word(n.to_bits()))));
            }
        }
        post.push(event("PathEvent", fields));
    }
}
/// A sound for a player at a place who knows some objects by their numbers.
pub fn heard(
    world: &World,
    heard: &Heard,
    at: Vector,
    knows: impl Fn(u32) -> Option<u32>,
) -> Option<Record> {
    let place = |sound| data::place(world, sound).map_or(-1, |place| place as i32);
    match heard {
        Heard::At(sound, from) => {
            let way: Vector = std::array::from_fn(|i| from[i] - at[i]);
            let far = way.iter().map(|n| n * n).sum::<f32>().sqrt();
            let profile = world.find_data(world.text(*sound, "profile"))?;
            let part = far / world.number(profile, "maxDistance");
            let way = way.map(|n| n / far.max(f32::MIN_POSITIVE));
            let fields = vec![
                ("sound", number(place(*sound))),
                ("direction", Value::Place(way)),
                ("distance", number(part)),
            ];
            (part <= 1.).then(|| event("LocSoundEvent", fields))
        }
        Heard::With {
            object,
            slot,
            sound,
        } => {
            let fields = vec![
                ("object", number(knows(*object)?)),
                ("slot", number(*slot)),
                ("sound", number(sound.map_or(-1, place))),
            ];
            Some(event("SoundEvent", fields))
        }
        Heard::Voice(client, line) => {
            knows(world.server.client_by_id(*client)?.owned?)?;
            let fields = vec![("client", short(*client)), ("file", text(line))];
            Some(event("VoiceEvent", fields))
        }
    }
}
