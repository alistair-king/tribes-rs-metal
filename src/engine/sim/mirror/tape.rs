//! Recording a game that runs on a server elsewhere.
use super::{Mirror, Source};
use crate::{
    engine::{
        sim::{recorder::Picture, serve::Teller, Sim},
        vm::Vm,
    },
    network::{
        greeting::PROTOCOL,
        recording,
        wire::{self, Known, Record, Value},
    },
};
use std::collections::HashMap;

impl Vm<Sim> {
    /// A script may ask for a recording at any time. It starts at the end of a
    /// tick in which nothing waits for something that is still on its way.
    pub(super) fn begin_tape(&mut self, mirror: &Mirror) {
        let Source::Online(online) = &mirror.source else {
            return;
        };
        let recorder = self.host.recorder.as_ref();
        if self.host.stops || recorder.is_none_or(|recorder| recorder.tape.is_some()) {
            return;
        }
        let link = &online.peer.link;
        let Some(next_event) = link.inn.settled().filter(|_| mirror.arriving.is_empty()) else {
            return;
        };
        let turned = |(number, id): (&u32, &u32)| (*id, *number);
        let numbers: HashMap<_, _> = mirror.datablocks.iter().map(turned).collect();
        let ghosts = mirror.ghosts.iter().map(turned);
        let ghosts: HashMap<_, _> = ghosts.filter(|g| self.host.get(g.0).is_some()).collect();
        let wheels = recording::wheels(self.files.clone());
        let teller = |id, new| Teller {
            vm: self,
            ghosts: &ghosts,
            datablocks: &numbers,
            steers: self.host.controller(id) == Some(mirror.server),
            new,
            wheels: Some(&wheels),
        };
        let known = &link.inn.known;
        let mut all: Vec<_> = known.ghosts.keys().copied().collect();
        all.sort_unstable();
        let objects = all.into_iter().map(|number| {
            let id = mirror.ghosts.get(&number);
            let id = id.filter(|id| ghosts.contains_key(id));
            let object = match id {
                Some(id) => teller(*id, true).describe(*id).record(|_| true),
                None => unseen(known, number),
            };
            (number, object)
        });
        let control = self.host.control(mirror.server);
        let control = control.and_then(|id| Some((id, *ghosts.get(&id)?)));
        let texts = mirror.texts.iter().map(|(n, text)| (*n, &**text));
        let picture = Picture {
            connection: mirror.server,
            texts: texts.collect(),
            datablocks: &known.datablocks,
            numbers: &numbers,
            objects: objects.collect(),
            control: control.map(|(id, number)| (number, teller(id, false).control(id))),
            visible: mirror.visible,
            moves: mirror.moves.iter().map(|(_, step)| *step).collect(),
            first_move: mirror.next_move - mirror.moves.len() as u32,
            counts: link.counts(),
            trip: [online.peer.trip, online.peer.lost],
            next_event,
            ghosting: mirror.ghosting,
            mission: mirror.mission,
        };
        let picture = picture.record(self);
        let recorder = self.host.recorder.as_ref();
        let path = recorder.map_or("".into(), |recorder| recorder.path.clone());
        self.load_tape(&picture);
        if self.host.recorder.is_none() {
            self.tell_of_failure(format!("Can't record to {path}."));
        }
    }
}
/// An object that is already gone here, such as a shot that has hit. The server
/// may still send changes, so the recording needs it.
fn unseen(known: &Known, number: u32) -> Record {
    let ghost = &known.ghosts[&number];
    let built = wire::build(PROTOCOL, ghost.class, true, &|ask| {
        let datablock = ghost.datablock.filter(|_| ask.name == "datablock");
        datablock.map(|number| Value::Number(number.into()))
    });
    built.record(|_| true)
}
