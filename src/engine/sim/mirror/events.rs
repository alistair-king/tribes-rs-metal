//! What a server tells the client besides its objects: commands for the
//! scripts, sounds, tasks and the colours of teams.
use super::{record, tag, Mirror};
use crate::{
    engine::{
        sim::{
            connection, goals, sound,
            targets::{Sensed, ENEMY},
            Sim,
        },
        vm::Vm,
    },
    network::wire::{Record, Value},
};
use std::{collections::HashMap, rc::Rc};

const GHOSTING: &str = "GhostingMessageEvent";

impl Vm<Sim> {
    pub(super) fn receive_event(&mut self, mirror: &mut Mirror, event: &Record) {
        let number = |name| event.int(name).map(|n| n as u32);
        if let Some(sequence) = event.get("sequence").filter(|_| event.class == GHOSTING) {
            mirror.ghosting = tag(sequence);
        }
        match event.class {
            "SetMissionCRCEvent" => mirror.mission = event.get("crc").map_or(0, tag),
            "NetStringEvent" => {
                let text = event.text("text").unwrap_or("");
                mirror
                    .texts
                    .insert(number("index").unwrap_or(0), text.into());
            }
            "GhostAlwaysObjectEvent" => {
                if let Some(object) = event.all("object").find_map(record) {
                    self.receive_object(mirror, number("ghost").unwrap_or(0), object, true);
                    self.call("ghostAlwaysObjectReceived", &[]);
                }
            }
            "GhostingMessageEvent" if event.int("message") == Some(2) => {
                let numbers: Vec<_> = mirror.ghosts.keys().copied().collect();
                for number in numbers {
                    self.drop_object(mirror, number);
                }
            }
            "GhostingMessageEvent" if event.int("message") == Some(3) => {
                let count = number("count").unwrap_or(0);
                self.call("ghostAlwaysStarted", &[count.to_string().into()]);
            }
            // Everything is here, so the server can go on.
            "GhostingMessageEvent" if event.int("message") == Some(0) => {
                if let Some(online) = mirror.source.online() {
                    let mut answer = event.clone();
                    for (name, value) in &mut answer.fields {
                        if *name == "message" {
                            *value = Value::Number(1.);
                        }
                    }
                    online.peer.link.post(answer);
                }
            }
            "CRCChallengeEvent" => self.answer_sum(mirror, event),
            "GravityEvent" => {
                self.host.space.gravity = event.float("gravity").unwrap_or(0.);
            }
            "RemoteCommandEvent" => self.receive_command(&mirror.texts, event, None),
            "TargetInfoEvent" => self.receive_target(mirror, event),
            "TargetFreeEvent" => {
                let number = number("target").unwrap_or(0) as usize;
                self.host.targets.free(number);
            }
            "SensorGroupColorEvent" => self.receive_colors(event),
            "SetSensorGroupEvent" => {
                let group = number("group").unwrap_or(0);
                connection::connection(self, mirror.server).sensor_group = group;
            }
            "Sim2DAudioEvent" => {
                let profile = number("profile").and_then(|n| mirror.datablocks.get(&n));
                self.sound(profile.copied(), sound::Place::Flat);
            }
            "Sim3DAudioEvent" => {
                let profile = number("profile").and_then(|n| mirror.datablocks.get(&n));
                let at = event.place("position").unwrap_or_default();
                self.sound(profile.copied(), sound::Place::At(at));
            }
            "SimTargetAudioEvent" => {
                let manner = number("description").and_then(|n| mirror.datablocks.get(&n));
                let file = event.get("file").map(tag);
                let file = file.and_then(|n| mirror.texts.get(&n).cloned());
                if let (Some(manner), Some(file)) = (manner.copied(), file) {
                    let at = event.place("position").map(sound::Place::At);
                    let target = number("target").unwrap_or(0);
                    self.speak(target, &file, manner, at, event.flag("single"));
                }
            }
            "LightningStrikeEvent" => {
                let storm = number("lightning").and_then(|n| mirror.ghosts.get(&n));
                if let Some(storm) = storm.copied() {
                    let part = |name| event.float(name).unwrap_or(0.5);
                    self.strike_part(storm, [part("x"), part("y")]);
                }
            }
            "TargetToEvent" => {
                let kind = match event.flag("assigned") {
                    true => goals::Kind::Assigned,
                    false => goals::Kind::Potential,
                };
                let target = event.int("target").unwrap_or(-1);
                let at = event.place("position").unwrap_or_default();
                self.add_goal(kind, target as i32, at);
            }
            "ResetClientTargetsEvent" => {
                let all = event.flag("all");
                self.clear_goals(|kind| all || kind != goals::Kind::Waypoint);
            }
            "RemoveClientTargetTypeEvent" => {
                let gone = number("type");
                self.clear_goals(|kind| Some(kind as u32) == gone);
            }
            _ => {}
        }
    }
    /// The server wants to know whether our files are like its own.
    fn answer_sum(&mut self, mirror: &mut Mirror, event: &Record) {
        let Some(online) = mirror.source.online() else {
            return;
        };
        // This takes a while, so it isn't done twice in a tick.
        if online.summed.replace(self.host.time) == Some(self.host.time) {
            return;
        }
        let mut datablocks: Vec<_> = mirror.datablocks.iter().collect();
        datablocks.sort_unstable();
        let datablocks: Vec<_> = datablocks.into_iter().map(|(_, id)| *id).collect();
        let seed = event.get("seed").map_or(0, tag);
        let sum = self.shapes_sum(seed, event.flag("textures"), &datablocks);
        let sequence = event.get("sequence").map_or(0, tag);
        online.peer.link.post(Record {
            class: "CRCChallengeResponseEvent",
            fields: vec![
                ("crc", Value::Word(sum.crc)),
                ("size", Value::Word(sum.size)),
                ("sequence", Value::Word(sequence)),
            ],
        });
    }
    /// Call a `clientCmd` function, as `commandToClient` does in one program.
    /// A command from a player calls a `serverCmd` function.
    pub(in crate::engine::sim) fn receive_command(
        &mut self,
        texts: &HashMap<u32, Rc<str>>,
        event: &Record,
        client: Option<u32>,
    ) {
        let mut args: Vec<Rc<str>> = Vec::new();
        for value in event.all("arg") {
            args.push(match value {
                Value::Text(text) => text.as_str().into(),
                Value::Number(n) => n.to_string().into(),
                value => {
                    let text = texts.get(&tag(value)).cloned();
                    self.mark(&text.unwrap_or_default())
                }
            });
        }
        let args = connection::expand(self, &args);
        for arg in &args {
            self.host.trust.hear(arg);
        }
        if let Some((name, args)) = args.split_first() {
            let name = connection::command(name);
            if let Some(client) = client {
                let args = [&[client.to_string().into()], args].concat();
                self.call(&format!("serverCmd{name}"), &args);
            } else if !self.hear_login(name, args) {
                self.call(&format!("clientCmd{name}"), args);
            }
        }
    }
    /// A text as scripts pass it when it has a number.
    pub(in crate::engine::sim) fn mark(&mut self, text: &str) -> Rc<str> {
        format!("\u{1}{}", self.add_tag(text)).into()
    }
    pub(in crate::engine::sim) fn receive_colors(&mut self, event: &Record) {
        let group = event.int("group").unwrap_or(0) as usize;
        for (of, color) in event.all("of").zip(event.all("color")) {
            self.receive_color(group, tag(of) as usize, color);
        }
    }
    pub(super) fn receive_color(&mut self, group: usize, of: usize, color: &Value) {
        let text = match color {
            Value::Color([r, g, b, a]) => format!("{r} {g} {b} {a}").into(),
            _ => ENEMY.into(),
        };
        self.host.targets.paint(group, of, text);
    }

    /// Which targets the player's own team sees, one bit for each.
    pub(super) fn receive_view(&mut self, mirror: &mut Mirror, view: &Record) {
        for (part, bits) in view.all("visible").zip(view.all("changes")) {
            let part = tag(part) as usize;
            if let Some(known) = mirror.visible.get_mut(part) {
                let changed = tag(bits);
                *known ^= changed;
                let known = *known;
                self.see(mirror.server, part, known, changed);
            }
        }
    }
    pub(super) fn see(&mut self, server: u32, part: usize, known: u32, changed: u32) {
        let team = connection::connection(self, server).sensor_group;
        for bit in (0..32).filter(|bit| changed >> bit & 1 != 0) {
            let visible = (known >> bit & 1) << team;
            let sensed = Sensed {
                visible,
                jammed: false,
            };
            self.host.targets.sensed(part * 32 + bit, sensed);
        }
    }
}
