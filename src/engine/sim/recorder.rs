//! Recording what the player at this computer goes through. On a server
//! elsewhere its packets are kept as they come. In a game that runs here there
//! are none, so `serve/tape.rs` writes those that a player elsewhere would get.
use super::{
    connection::{CLIENT, SERVER},
    methods::truth,
    serve::{datablock_number, painted, Guest},
    Sim,
};
use crate::{
    engine::vm::{Level, Objects, Vm},
    network::{
        recording::{Block, Tape},
        wire::{Record, Value},
        Move,
    },
};
use std::{collections::HashMap, rc::Rc};

pub(super) struct Recorder {
    pub path: Rc<str>,
    /// The connection of the player.
    connection: u32,
    /// None until everything is known that the first packets build on.
    pub tape: Option<Tape>,
    /// Who hears what the player is told, in a game that runs here.
    pub guest: Option<Box<Guest>>,
}
impl Recorder {
    pub fn is_of(&self, connection: u32) -> bool {
        self.connection == connection
    }
    pub fn guest_of(&mut self, connection: u32) -> Option<&mut Guest> {
        let guest = self.guest.as_deref_mut();
        guest.filter(|_| self.connection == connection)
    }
}
/// Everything that a recording starts with.
pub(super) struct Picture<'a> {
    pub connection: u32,
    pub texts: Vec<(u32, &'a str)>,
    pub datablocks: &'a HashMap<u32, Record>,
    /// The numbers of the datablocks by their objects.
    pub numbers: &'a HashMap<u32, u32>,
    pub objects: Vec<(u32, Record)>,
    /// What the player steers, and its exact state.
    pub control: Option<(u32, Record)>,
    pub visible: [u32; 16],
    /// Moves that the server hasn't answered, and the number of the first.
    pub moves: Vec<Move>,
    pub first_move: u32,
    pub counts: [u32; 38],
    /// Milliseconds there and back, and the part that gets lost.
    pub trip: [f32; 2],
    pub next_event: u32,
    pub ghosting: u32,
    pub mission: u32,
}
/// Texts that have a number.
const TEXTS: usize = 1024;
/// Targets that belong to teams.
const TEAMS: usize = 32;
/// What the original has here in every recording: a camera's speed.
const CAMERA_SPEED: f32 = 10.;
const NOTHING: u32 = u32::MAX;
/// Two timers that nobody reads: if it runs, and four times.
const TIMERS: usize = 2;
type Names = [&'static str; 10];
const TEAM: Names = [
    "visibleTo",
    "friendTo",
    "name",
    "skin",
    "voice",
    "type",
    "sensorGroup",
    "render",
    "datablock",
    "voicePitch",
];
const TARGET: Names = [
    "target.visibleTo",
    "target.friendTo",
    "target.name",
    "target.skin",
    "target.voice",
    "target.type",
    "target.sensorGroup",
    "target.render",
    "target.datablock",
    "target.voicePitch",
];

fn number(n: impl Into<f64>) -> Value {
    Value::Number(n.into())
}
impl Picture<'_> {
    pub fn record(self, vm: &Vm<Sim>) -> Record {
        let mut fields = Vec::new();
        let mut texts = vec![Value::None; TEXTS];
        for (number, text) in &self.texts {
            texts[*number as usize] = Value::Text((*text).into());
        }
        fields.extend(texts.into_iter().map(|text| ("string", text)));
        self.datablocks_into(&mut fields);

        let moves = self.moves.len() as u32;
        let group = vm.host.connections.get(&self.connection);
        let group = group.map_or(0, |connection| connection.sensor_group);
        fields.push(("firstPerson", number(vm.in_first_person())));
        fields.extend([
            ("cameraPosition", Value::Word(0)),
            ("cameraSpeed", Value::Word(CAMERA_SPEED.to_bits())),
            ("acknowledged", Value::Word(self.first_move)),
            ("nextMove", Value::Word(self.first_move + moves)),
            ("lastMove", Value::Word(self.first_move)),
            ("sensorGroup", Value::Word(group)),
        ]);
        fields.extend(self.visible.map(|part| ("visible", Value::Word(part))));
        fields.push(("moves", Value::Word(moves)));
        fields.extend(self.moves.iter().map(|step| ("move", Value::Move(*step))));
        // What `saveDemoSettings` in the scripts wants to find again.
        let values = (0..).map(|i| vm.global(&format!("DemoValue{i}")));
        let values = values.take_while(|value| !value.is_empty());
        fields.extend(values.map(|value| ("value", Value::Text(value.to_string()))));

        for color in vm.host.targets.colours().into_iter().flatten() {
            fields.push(("groupColor", painted(color.as_deref())));
        }
        targets_into(vm, self.numbers, &mut fields);

        fields.extend(self.counts.map(|count| ("link", Value::Word(count))));
        let [answered, sent] = [self.counts[33], self.counts[34]];
        fields.extend([
            ("ready", number(1)),
            ("trip", Value::Word(self.trip[0].to_bits())),
            ("trip", Value::Word(self.trip[1].to_bits())),
            ("paths", Value::Word(0)),
            ("notices", Value::Word(sent - answered)),
            ("eventSequence", Value::Word(self.next_event)),
            ("ghosting", Value::Word(self.ghosting)),
        ]);
        for (index, object) in self.objects {
            fields.push(("index", number(index)));
            fields.push(("object", Value::Record(Box::new(object))));
        }
        let control = self.control.as_ref().map_or(NOTHING, |control| control.0);
        fields.push(("control", Value::Word(control)));
        let state = self
            .control
            .map(|(_, state)| Value::Record(Box::new(state)));
        fields.extend(state.map(|state| ("state", state)));
        let mission = vm.global("MissionName").to_string();
        fields.push(("mission", Value::Text(mission)));
        fields.push(("missionCRC", Value::Word(self.mission)));
        for _ in 0..TIMERS {
            fields.push(("timer.on", number(0)));
            fields.extend([0; 4].map(|time| ("timer", Value::Word(time))));
        }
        Record {
            class: "start",
            fields,
        }
    }
    fn datablocks_into(&self, fields: &mut Vec<(&'static str, Value)>) {
        let mut datablocks: Vec<_> = self.datablocks.iter().collect();
        datablocks.sort_by_key(|(object, _)| **object);
        fields.push(("datablockCount", Value::Word(datablocks.len() as u32)));
        for (object, data) in datablocks {
            let event = Record {
                class: "SimDataBlockEvent",
                fields: vec![
                    ("object", number(*object)),
                    ("class", number(datablock_number(data.class))),
                    ("index", number(0)),
                    ("total", number(0)),
                    ("data", Value::Record(Box::new(data.clone()))),
                ],
            };
            fields.push(("event", Value::Record(Box::new(event))));
        }
    }
}
fn targets_into(
    vm: &Vm<Sim>,
    datablocks: &HashMap<u32, u32>,
    fields: &mut Vec<(&'static str, Value)>,
) {
    for (i, target) in vm.host.targets.entries().into_iter().enumerate() {
        let Some(target) = target else { continue };
        let is_team = i < TEAMS;
        let names = if is_team { TEAM } else { TARGET };
        let [visible, friends, name, skin, voice, kind, group, render, datablock, pitch] = names;
        let slot = if is_team { i } else { i - TEAMS };
        fields.push(("slot", number(slot as u32)));
        let [seen, liked] = vm.host.targets.masks(i);
        let masks = [(visible, seen), (friends, liked)];
        let masks = masks.into_iter().filter(|(_, mask)| *mask != 0);
        fields.extend(masks.map(|(name, mask)| (name, Value::Word(mask))));
        let texts = [
            (name, &target.name),
            (skin, &target.skin),
            (voice, &target.voice),
            (kind, &target.kind),
        ];
        for (name, tag) in texts {
            let text = vm.tagged(tag);
            if !text.is_empty() {
                fields.push((name, Value::Text(text.to_string())));
            }
        }
        fields.push((group, number(target.group)));
        fields.push((render, number(target.render)));
        let data = vm.host.find(&target.datablock).filter(|_| !is_team);
        let data = data.and_then(|id| datablocks.get(&id));
        fields.extend(data.map(|data| (datablock, number(*data))));
        let tone = target.pitch.parse::<f64>().unwrap_or(1.);
        fields.push((pitch, number(tone.clamp(0.5, 2.))));
    }
}

impl Sim {
    /// Everyone who has to be told what the player at this computer sees and
    /// hears anyway.
    pub(super) fn hearers(&mut self) -> impl Iterator<Item = &mut Guest> {
        let own = self.recorder.iter_mut();
        let own = own.filter_map(|recorder| recorder.guest.as_deref_mut());
        self.net.guests.values_mut().chain(own)
    }
}
impl Vm<Sim> {
    pub(super) fn start_recording(&mut self, path: &str) {
        self.stop_recording();
        // Nothing else moves while a recording plays.
        let plays = self.host.playing.is_some();
        let player = if self.host.mirrored { SERVER } else { CLIENT };
        let (Some(connection), false) = (self.host.find(player), plays) else {
            return;
        };
        self.host.recorder = Some(Recorder {
            path: path.into(),
            connection,
            tape: None,
            guest: None,
        });
        if !self.host.mirrored {
            let picture = self.photograph(connection);
            self.load_tape(&picture);
        }
    }
    /// Begin with the first picture. Saved at once, it shows whether that works.
    pub(super) fn load_tape(&mut self, picture: &Record) {
        match Tape::new(picture) {
            Ok(tape) => {
                let recorder = self.host.recorder.as_mut();
                recorder.expect("a recorder").tape = Some(tape);
                if !self.save_tape() {
                    self.host.recorder = None;
                }
            }
            Err(reason) => {
                self.print(Level::Error, format!("The recording can't start: {reason}"));
                self.host.recorder = None;
            }
        }
    }
    fn save_tape(&mut self) -> bool {
        let Some(recorder) = &self.host.recorder else {
            return false;
        };
        let Some(tape) = &recorder.tape else {
            return false;
        };
        let path = recorder.path.clone();
        let result = tape.file().and_then(|file| self.files.write(&path, &file));
        if let Err(reason) = &result {
            self.print(Level::Error, format!("{path}: {reason}"));
        }
        result.is_ok()
    }
    /// Write the file. Also needed when the program ends.
    pub fn stop_recording(&mut self) {
        self.save_the_rest();
        if self.host.recorder.is_none() {
            return;
        }
        let saved = self.save_tape();
        let recorder = self.host.recorder.take().expect("a recorder");
        if saved {
            self.call("demoRecordComplete", &[]);
            return;
        }
        let path = recorder.path;
        // Keep it, as there may be room for it later.
        let kept = recorder.tape.and_then(|tape| tape.file().ok());
        let text = if let Some(file) = kept {
            self.host.unsaved.push((path.clone(), file));
            format!(
                "{path} can't be saved. It is tried again with the next recording and at the end."
            )
        } else {
            format!("Nothing was recorded to {path}.")
        };
        self.tell_of_failure(text);
    }
    /// Scripts only know recordings that succeed, or fail at once.
    pub(super) fn tell_of_failure(&mut self, text: String) {
        self.print(Level::Error, text.clone());
        self.set_global("DemoFile", "");
        if self.has_function("addMessageHudLine") {
            self.call("addMessageHudLine", &[text.into()]);
        }
    }
    /// Try again to write recordings that could not be saved.
    fn save_the_rest(&mut self) {
        for (path, file) in std::mem::take(&mut self.host.unsaved) {
            match self.files.write(&path, &file) {
                Ok(()) => self.print(Level::Info, format!("Saved {path} after all.")),
                Err(reason) => {
                    self.print(Level::Error, format!("{path}: {reason}"));
                    self.host.unsaved.push((path, file));
                }
            }
        }
    }
    pub(super) fn record(&mut self, block: Block<'_>) {
        let recorder = self.host.recorder.as_mut();
        if let Some(tape) = recorder.and_then(|recorder| recorder.tape.as_mut()) {
            tape.add(block);
        }
    }
    /// How the player looks at it, which no packet says.
    pub(super) fn record_view(&mut self) {
        let view = Block::View(self.in_first_person(), self.field_of_view());
        self.record(view);
    }
    fn in_first_person(&self) -> bool {
        truth(&self.global("firstPerson"))
    }
}
