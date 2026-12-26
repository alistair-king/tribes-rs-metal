//! Recording a game that runs here. The recording is told what a player at
//! another computer would be told in the place of the one at this computer.
use super::{
    super::{
        connection::{connection, CLIENT},
        input::Move,
        net::Peer,
        recorder::Picture,
        Sim,
    },
    guest::{Ghosting, Guest},
    objects::packed,
};
use crate::{
    engine::vm::{number::to_int, Level, Objects, Vm},
    network::{
        recording::{self, Block},
        wire::Record,
    },
};

impl Vm<Sim> {
    /// Everything as it is now. From here on the recording hears of changes.
    pub(in crate::engine::sim) fn photograph(&mut self, client: u32) -> Record {
        let mut guest = Guest::new(Peer::file(self));
        guest.seen.wheels = Some(recording::wheels(self.files.clone()));
        if connection(self, client).ghosting {
            guest.ghosting = Ghosting::On;
        }
        self.teach(&mut guest);
        guest.news.send_targets();
        guest.tell_news(self, client);
        // The picture says the same.
        guest.peer.link.forget_events();
        let objects = guest.seen.meet_all(self, client);
        let control = self.host.control(client);
        let control = control.and_then(|id| Some((id, guest.seen.number(id)?)));
        let state = |(id, number)| {
            (
                number,
                guest.seen.teller(self, client, id, false).control(id),
            )
        };
        let (sent, next_event) = guest.peer.link.place();
        let mut counts = [0; 38];
        counts[32] = sent;
        let picture = Picture {
            connection: client,
            texts: guest.peer.link.texts().collect(),
            datablocks: &guest.described,
            numbers: &guest.seen.datablocks,
            objects,
            control: control.map(state),
            visible: [0; 16],
            moves: Vec::new(),
            first_move: guest.next_move,
            counts,
            trip: [0.; 2],
            next_event,
            ghosting: guest.sequence,
            mission: to_int(&self.global("missionCRC")),
        };
        let record = picture.record(self);
        let recorder = self.host.recorder.as_mut();
        recorder.expect("a recorder").guest = Some(Box::new(guest));
        record
    }
    /// The player's move and all that came of it in this tick.
    pub(in crate::engine::sim) fn tell_tape(&mut self, step: &Move) {
        let Some(mut recorder) = self.host.recorder.take() else {
            return;
        };
        let client = self.host.find(CLIENT);
        let guest = client.and_then(|client| Some((client, recorder.guest_of(client)?)));
        let packets = guest.map(|(client, guest)| {
            guest.next_move += 1;
            guest.tell_news(self, client);
            let packets = guest.packets(self, client);
            for fate in guest.peer.link.arrive() {
                guest.settle(true, &fate.events, fate.rest.more);
            }
            if guest.ghosting == Ghosting::Starting && guest.peer.link.backlog() == 0 {
                guest.ghosting = Ghosting::On;
            }
            packets
        });
        self.host.recorder = Some(recorder);
        self.record(Block::Move(packed(step)));
        match packets.unwrap_or(Ok(Vec::new())) {
            Ok(packets) => {
                for packet in packets {
                    self.record(Block::Packet(&packet));
                    self.record_view();
                }
            }
            Err(reason) => {
                self.print(Level::Error, format!("The recording stops: {reason}"));
                self.stop_recording();
            }
        }
    }
}
