//! What another server tells once: data blocks, people, scores, messages and
//! sounds.
use super::*;
use crate::{
    first::{
        client::Person,
        command::{self, Order, COMMAND},
        sounds::{self, Part, Place},
    },
    network::wire::{Record, Value},
};

/// Types of data blocks, and the last one.
const TYPES: f32 = 31.;
const LAST_TYPE: i64 = 30;
/// The number of a type that has no blocks.
const NONE: i64 = 255;
/// The answer to an order. A new one has 1.
const ACCEPTED: i64 = 2;

impl Mirror {
    pub(super) fn event(&mut self, vm: &mut Vm<World>, record: &Record) {
        let text = |name| Rc::<str>::from(record.text(name).unwrap_or_default());
        let number = |name| record.int(name).unwrap_or(0);
        let client = |name| number(name) as u32 % CLIENTS + CLIENTS;
        let world = &mut vm.host;
        match record.class {
            "DataBlockEvent" => self.data(vm, record),
            "RemoteCommandEvent" => {
                let mut call = vec![text("function")];
                call.extend(record.all("arg").map(|arg| match arg {
                    Value::Text(text) => Rc::from(&**text),
                    _ => "".into(),
                }));
                self.client(world).calls.push(call);
            }
            "PathEvent" => self.path(record),
            "PlayerAddEvent" => {
                let id = client("client");
                let new = client::known(world, id);
                new.person = Person {
                    name: text("name"),
                    is_female: number("gender") != 0,
                    voice: text("voice"),
                };
                new.skin = text("skin");
                new.team = number("team") as i32;
                vm.call("onClientJoin", &[id.to_string().into()]);
            }
            "PlayerRemoveEvent" => {
                let id = client("client");
                vm.call("onClientDrop", &[id.to_string().into()]);
                if id != self.own {
                    let clients = &mut vm.host.server.clients;
                    clients.retain(|client| client.id != id);
                }
            }
            "PlayerTeamChangeEvent" => {
                let id = client("client");
                let team = number("team") as i32;
                let old = std::mem::replace(&mut client::known(world, id).team, team);
                if id == self.own {
                    // Its lines came without the number of a team.
                    let lines = world.server.objectives.remove(&old);
                    world
                        .server
                        .objectives
                        .extend(lines.map(|lines| (team, lines)));
                }
                self.dress(world, id);
                let args = [id, team as u32].map(|n| Rc::from((n as i32).to_string()));
                vm.call("onClientChangeTeam", &args);
            }
            "PlayerSkinEvent" => client::known(world, client("client")).skin = text("skin"),
            "TeamAddEvent" => self.team(vm, number("team") as i32, record),
            "MissionResetEvent" => {
                world.server.objectives.clear();
                world.server.marks.clear();
                self.names.clear();
            }
            "DeltaScoreEvent" => {
                let score = (text("text"), number("score") as i32);
                match (number("team") as i32, number("client")) {
                    (-1, _) if record.flag("isTeam") => world.server.headings[1] = score.0,
                    (team, _) if record.flag("isTeam") => {
                        world.server.scores.insert(team, score);
                    }
                    (_, 0) => world.server.headings[0] = score.0,
                    _ => client::known(world, client("client")).score = score,
                }
            }
            "PlayerSayEvent" => {
                let message = (
                    number("channel") as i32,
                    number("sender") as u32,
                    text("text"),
                );
                self.client(world).messages.push(message);
            }
            "TeamObjectiveEvent" => {
                let team = self.client(world).team;
                let lines = world.server.objectives.entry(team).or_default();
                match number("line") as u32 as i32 {
                    ..0 => lines.clear(),
                    line => {
                        lines.insert(line, text("text"));
                    }
                }
            }
            "TargetNameEvent" => {
                let mark = number("target") as usize;
                self.names.insert(mark, text("name"));
                let id = world.server.marks.get(mark).copied().flatten();
                if let Some(base) = id.and_then(|id| world.base_mut(id)) {
                    base.map_name = text("name");
                }
            }
            "PlayerCommandEvent" => self.order(world, record),
            "PlayerSelectCmdrEvent" => {
                let leader = record.int("commander").map(|_| client("commander"));
                client::known(world, client("client")).leader = leader;
            }
            "LocSoundEvent" => {
                let sound = world.find_data(&data::name("SoundData", number("sound")));
                let Some(sound) = sound else { return };
                // The place is seen from the camera.
                let eye = local::eye(world, |_| None).map(|aim| aim.eye.position);
                let way = record.place("direction").zip(eye);
                let place = way.map_or(Place::Flat, |(way, eye)| {
                    let profile = world.find_data(world.text(sound, "profile"));
                    let far = profile.map_or(0., |p| world.number(p, "maxDistance"));
                    let far = far * record.float("distance").unwrap_or(0.);
                    Place::At(matrix::add(eye, way.map(|n| n * far)))
                });
                sounds::play(vm, Some(sound), place);
            }
            "SoundEvent" => {
                let sound = world.find_data(&data::name("SoundData", number("sound")));
                if let Some(id) = self.ids.get(&(number("object") as u32)) {
                    sounds::start(vm, *id, Part::Slot(number("slot") as u32), sound);
                }
            }
            "VoiceEvent" => {
                let id = client("client");
                let body = client::known(world, id).owned;
                if let Some(body) = body {
                    let place = Place::At(world.place(body).position);
                    sounds::speak(vm, id, &text("file"), place);
                }
            }
            _ => (),
        }
    }
    fn data(&mut self, vm: &mut Vm<World>, record: &Record) {
        let number = |name| record.int(name).unwrap_or(0);
        let (kind, count, index) = (number("type"), number("count"), number("index"));
        if let Some(Value::Record(block)) = record.get("data") {
            if matches!(self.source, Source::Server(_)) && self.mistake.is_none() {
                self.mistake = models::mistake(vm, block);
            }
            let name = data::name(block.class, index);
            vm.host.put_data(block.class, &name, data::fields(block));
            let part = (kind as f32 + (index + 1) as f32 / count.max(1) as f32) / TYPES;
            let args = [name.into(), part.to_string().into()];
            vm.call("dataGotBlock", &args);
        }
        if kind == LAST_TYPE && (index == NONE || index + 1 == count) {
            vm.call("dataFinished", &[]);
        }
    }
    fn path(&mut self, record: &Record) {
        let points = |name| {
            let words = record.all(name).filter_map(|value| match value {
                Value::Word(bits) => Some(f32::from_bits(*bits)),
                _ => None,
            });
            let words: Vec<_> = words.collect();
            words.as_chunks::<3>().0.to_vec()
        };
        let points = points("position").into_iter().zip(points("rotation"));
        let points = points.map(|(position, rotation)| [position, rotation]);
        let path = record.int("path").unwrap_or(0);
        self.paths.insert(path, points.collect());
    }
    /// Players wear the skin of their team, if it has one.
    fn dress(&self, world: &mut World, id: u32) {
        let team = client::known(world, id).team;
        let groups: Vec<_> = world.all(&["TeamGroup"]).collect();
        let group = usize::try_from(team).ok().and_then(|team| groups.get(team));
        let skin = group.map_or("", |group| world.text(*group, "skin"));
        if !skin.is_empty() {
            let skin = skin.into();
            client::known(world, id).skin = skin;
        }
    }
    fn team(&self, vm: &mut Vm<World>, team: i32, record: &Record) {
        let name = record.text("name").unwrap_or_default();
        if let Ok(place) = usize::try_from(team) {
            let count = vm.host.all(&["TeamGroup"]).count();
            for i in count..=place {
                vm.host
                    .put_object("TeamGroup", &format!("Team {i}"), None, None);
            }
            let group = vm.host.all(&["TeamGroup"]).nth(place).unwrap();
            let skin = record.text("skin").unwrap_or_default();
            vm.host.set_native(group, "skin", skin.into());
            vm.set_global(&format!("Server::teamName{team}"), name);
        }
        let clients: Vec<_> = vm.host.server.clients.iter().map(|c| c.id).collect();
        for id in clients {
            self.dress(&mut vm.host, id);
        }
        vm.call("onTeamAdd", &[team.to_string().into(), name.into()]);
    }
    /// Someone wants a player to do something, or the player has answered.
    fn order(&self, world: &mut World, record: &Record) {
        let number = |name| record.int(name);
        let id = number("client").unwrap_or(0) as u32 % CLIENTS + CLIENTS;
        let status = number("status").unwrap_or(0);
        let order = match (number("commander"), number("x").zip(number("y"))) {
            (Some(by), Some((x, y))) => Some(Order {
                icon: number("icon").unwrap_or(0) as i32,
                by: by as u32 % CLIENTS + CLIENTS,
                point: [x as i32, y as i32],
                target: number("waypoint").and_then(|n| command::target(world, n as i32)),
                is_accepted: status == ACCEPTED,
            }),
            _ => None,
        };
        let by = order.as_ref().map_or(0, |order| order.by);
        let client = client::known(world, id);
        if order.is_some() || !record.flag("answered") {
            client.order = order;
        } else if let Some(order) = client.order.as_mut().filter(|_| status == ACCEPTED) {
            order.is_accepted = true;
        }
        if let Some(text) = record.text("text").filter(|_| id == self.own) {
            let message = (COMMAND, by, text.into());
            self.client(world).messages.push(message);
        }
    }
}
