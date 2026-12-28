//! What one player elsewhere knows, and what goes into the next packet to it.
//! Only the latest state counts, so a packet holds what differs from what the
//! player was told, and a lost packet makes that unknown again.
use super::{
    super::{connection, input::Move, net::Peer, Sim},
    objects::Teller,
};
use crate::{
    matrix::Vector,
    network::{
        bits::{Read, Writer},
        packet::Change,
        wire::{Known, Record, Unit, Value, Wheels},
    },
    vm::Vm,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    rc::Rc,
};

/// Numbers of objects have 10 bits.
const WIDTH: u32 = 10;
const MOST_GHOSTS: u32 = 1 << WIDTH;
/// Packets for one player in a tick, while much is waiting.
const BURST: usize = 8;
/// Moves that a player may catch up on in one tick.
pub(super) const MOST_STEPS: u32 = 8;
/// Clients know all of these at any distance.
const ALWAYS: [&str; 15] = [
    "AIObjective",
    "AudioEmitter",
    "InteriorInstance",
    "MissionArea",
    "MissionMarker",
    "PhysicalZone",
    "Precipitation",
    "Sky",
    "SpawnSphere",
    "Sun",
    "TSStatic",
    "TerrainBlock",
    "VehicleBlocker",
    "WaterBlock",
    "WayPoint",
];
/// These hardly ever change, so a packet only looks at some of them.
const TURNS: u32 = 16;
/// How much more urgent something gets with each packet it waits for.
const WAITING: f32 = 0.2;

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
#[derive(Clone, Copy, PartialEq)]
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
    stage: Stage,
    /// The player shouldn't know it any more.
    gone: bool,
    still: bool,
    told: HashMap<Key, Told>,
    waits: f32,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Ghosting {
    Off,
    /// What everyone always knows is on the way.
    Starting,
    On,
}
/// What was in a packet, in case it gets lost.
#[derive(Default)]
pub(in crate::sim) struct Sent {
    number: u32,
    ghosts: Vec<(u32, Stage, Vec<Key>)>,
    visible: Vec<(usize, u32)>,
    fov: bool,
}

pub(in crate::sim) struct Guest {
    pub peer: Peer<Sent>,
    /// Moves to carry out, and the number of the next one to receive.
    pub(super) moves: VecDeque<Move>,
    pub(super) next_move: u32,
    /// Moves it may still make. Nobody runs faster by sending more.
    pub(super) credit: u32,
    pub(super) ghosting: Ghosting,
    pub(super) sequence: u32,
    /// The datablocks it was told.
    pub(super) described: HashMap<u32, Record>,
    /// What scripts want to hear once all of them have arrived.
    pub(super) loading: Option<Rc<str>>,
    /// The question about files that it hasn't answered yet.
    pub(super) asked: Option<Asked>,
    /// When it has to go, as its files are others.
    pub(super) expires: Option<u32>,
    pub(super) news: super::news::News,
    pub seen: Seen,
    /// The player's own texts, by number.
    pub(super) texts: HashMap<u32, Rc<str>>,
    /// Why it goes, for scripts and for the player if it doesn't know yet.
    pub why: Rc<str>,
    pub farewell: Option<Rc<str>>,
    /// The number of a new attempt to join from the same address.
    pub(super) again: Option<u32>,
}
pub(super) struct Asked {
    pub seed: u32,
    pub textures: bool,
    pub sequence: Rc<str>,
}
/// What the player knows about the world.
#[derive(Default)]
pub(in crate::sim) struct Seen {
    ghosts: BTreeMap<u32, Ghost>,
    /// Numbers of the objects that the player surely knows.
    numbers: HashMap<u32, u32>,
    /// Objects that scripts want it to know.
    pub scoped: BTreeSet<u32>,
    /// Numbers of the datablocks.
    pub datablocks: HashMap<u32, u32>,
    packets: u32,
    /// Packets up to this one are about an earlier mission.
    before: u32,
    /// First descriptions on their way outside of packets' own objects, by
    /// number. Those of an earlier mission may still be among them.
    announced: HashMap<u32, u32>,
    visible: [u32; 16],
    fov: Option<u32>,
    /// How many wheels a model has.
    pub(super) wheels: Option<Wheels>,
}

impl Guest {
    pub(super) fn new(peer: Peer<Sent>) -> Self {
        Self {
            peer,
            moves: VecDeque::new(),
            next_move: 0,
            credit: 0,
            ghosting: Ghosting::Off,
            sequence: 0,
            described: HashMap::new(),
            loading: None,
            asked: None,
            expires: None,
            news: Default::default(),
            seen: Seen::default(),
            texts: HashMap::new(),
            why: "".into(),
            farewell: Some("".into()),
            again: None,
        }
    }
    pub(super) fn ghost_message(&mut self, message: u32, count: usize) {
        let number = |n: u32| Value::Number(n.into());
        self.peer.link.post(Record {
            class: "GhostingMessageEvent",
            fields: vec![
                ("sequence", Value::Word(self.sequence)),
                ("message", number(message)),
                ("count", number(count as u32)),
            ],
        });
    }
    /// Describe everything that is always known, before the game goes on.
    pub(super) fn begin_ghosting(&mut self, vm: &Vm<Sim>, client: u32) {
        self.sequence += 1;
        self.ghosting = Ghosting::Starting;
        self.seen.forget_ghosts();
        let wanted = vm.host.sent_objects().into_iter();
        let wanted = wanted.filter(|id| ALWAYS.contains(&&*vm.host.class(*id).name));
        self.seen.choose(&wanted.collect());
        self.ghost_message(3, self.seen.ghosts.len());
        let mut ghosts = std::mem::take(&mut self.seen.ghosts);
        for (number, ghost) in &mut ghosts {
            ghost.stage = Stage::Coming;
            let object = self.seen.introduce(vm, client, ghost);
            *self.seen.announced.entry(*number).or_default() += 1;
            self.peer.link.post(Record {
                class: "GhostAlwaysObjectEvent",
                fields: vec![
                    ("ghost", Value::Number((*number).into())),
                    ("object", Value::Record(Box::new(object))),
                ],
            });
        }
        self.seen.ghosts = ghosts;
        self.ghost_message(0, 0);
    }
    /// Post what changed about targets, teams and gravity.
    pub(super) fn tell_news(&mut self, vm: &Vm<Sim>, client: u32) {
        let link = vm.host.connections.get(&client);
        let group = link.map_or(0, |link| link.sensor_group);
        let (news, seen) = (&mut self.news, &self.seen);
        news.tell(vm, group, &seen.datablocks, &mut self.peer.link);
    }
    /// The next packets, as many as are due.
    pub(super) fn packets(&mut self, vm: &Vm<Sim>, client: u32) -> Read<Vec<Vec<u8>>> {
        let mut packets = Vec::new();
        let now = vm.host.time;
        let around = Around::new(vm, client);
        let runs = self.ghosting == Ghosting::On;
        if runs {
            let wanted = self.seen.wanted(vm, client, &around);
            self.seen.choose(&wanted);
        }
        for _ in 0..BURST {
            let waits = self.peer.link.backlog() > 0;
            if self.peer.link.is_full() || !(waits || self.peer.is_due(now)) {
                break;
            }
            let seen = &mut self.seen;
            seen.packets += 1;
            let mut sent = Sent {
                number: seen.packets,
                ..Sent::default()
            };
            let done = self.next_move - self.moves.len() as u32;
            let view = seen.view(vm, client, done, self.news.has_targets(), &mut sent);
            let size = self.peer.size();
            let packet = self.peer.packet(now, &view, |bits, known| {
                bits.flag(runs);
                if runs {
                    seen.write(vm, client, &around, bits, known, size, &mut sent)?;
                }
                Ok(sent)
            })?;
            packets.push(packet);
        }
        Ok(packets)
    }
    /// A packet arrived or was lost.
    pub(super) fn settle(&mut self, arrived: bool, events: &[Record], sent: Sent) {
        self.seen.settle(arrived, events, sent);
    }
}

impl Seen {
    /// The number by which the player knows an object.
    pub fn number(&self, id: u32) -> Option<u32> {
        self.numbers.get(&id).copied()
    }
    #[cfg(test)]
    pub fn known(&self, number: u32) -> Option<u32> {
        let ghost = self.ghosts.get(&number)?;
        (ghost.stage == Stage::Known).then_some(ghost.id)
    }
    pub(super) fn forget_ghosts(&mut self) {
        self.ghosts.clear();
        self.numbers.clear();
        self.scoped.clear();
        self.visible = [0; 16];
        self.before = self.packets;
    }

    /// A packet arrived or was lost.
    fn settle(&mut self, arrived: bool, events: &[Record], sent: Sent) {
        for event in events {
            if event.class == "GhostAlwaysObjectEvent" {
                let number = event.int("ghost").unwrap_or(0) as u32;
                let left = self.announced.get(&number).map_or(0, |n| n - 1);
                if left > 0 {
                    self.announced.insert(number, left);
                    continue;
                }
                self.announced.remove(&number);
                let ghost = self.ghosts.get_mut(&number);
                if let Some(ghost) = ghost.filter(|ghost| ghost.stage == Stage::Coming) {
                    ghost.stage = Stage::Known;
                    self.numbers.insert(ghost.id, number);
                }
            }
        }
        if !arrived && sent.fov {
            self.fov = None;
        }
        // The numbers mean other objects since a new mission began.
        if sent.number <= self.before {
            return;
        }
        for (number, stage, keys) in sent.ghosts {
            let Some(ghost) = self.ghosts.get_mut(&number) else {
                continue;
            };
            match (stage, arrived) {
                (Stage::Coming, true) if ghost.stage == stage => {
                    ghost.stage = Stage::Known;
                    self.numbers.insert(ghost.id, number);
                }
                (Stage::Coming, false) if ghost.stage == stage => {
                    ghost.stage = Stage::Unknown;
                    ghost.told.clear();
                }
                (Stage::Leaving, true) if ghost.stage == stage => {
                    self.ghosts.remove(&number);
                }
                (Stage::Leaving, false) if ghost.stage == stage => {
                    ghost.stage = Stage::Known;
                    self.numbers.insert(ghost.id, number);
                }
                (Stage::Known, false) => {
                    for key in keys {
                        let told = ghost.told.get(&key);
                        if told.is_some_and(|told| told.packet == sent.number) {
                            ghost.told.remove(&key);
                        }
                    }
                }
                _ => {}
            }
        }
        if !arrived {
            for (part, changed) in sent.visible {
                self.visible[part] ^= changed;
            }
        }
    }

    /// Find a number for each object that the player should know.
    fn choose(&mut self, wanted: &BTreeSet<u32>) {
        for ghost in self.ghosts.values_mut() {
            ghost.gone = !wanted.contains(&ghost.id);
        }
        self.ghosts
            .retain(|_, ghost| !ghost.gone || ghost.stage != Stage::Unknown);
        let known: BTreeSet<_> = self.ghosts.values().map(|ghost| ghost.id).collect();
        let used: BTreeSet<_> = self.ghosts.keys().copied().collect();
        let free = (0..MOST_GHOSTS).filter(|number| !used.contains(number));
        for (number, id) in free.zip(wanted.difference(&known)) {
            let ghost = Ghost {
                id: *id,
                stage: Stage::Unknown,
                gone: false,
                still: false,
                told: HashMap::new(),
                waits: 0.,
            };
            self.ghosts.insert(number, ghost);
        }
    }
    /// All objects at once, for the start of a recording.
    pub(super) fn meet_all(&mut self, vm: &Vm<Sim>, client: u32) -> Vec<(u32, Record)> {
        let wanted = self.wanted(vm, client, &Around::new(vm, client));
        self.choose(&wanted);
        let mut ghosts = std::mem::take(&mut self.ghosts);
        for (number, ghost) in &mut ghosts {
            ghost.stage = Stage::Known;
            self.numbers.insert(ghost.id, *number);
        }
        let all = ghosts.iter_mut();
        let all = all.map(|(number, ghost)| (*number, self.introduce(vm, client, ghost)));
        let all = all.collect();
        self.ghosts = ghosts;
        all
    }
    pub(super) fn teller<'a>(
        &'a self,
        vm: &'a Vm<Sim>,
        client: u32,
        id: u32,
        new: bool,
    ) -> Teller<'a> {
        Teller {
            vm,
            ghosts: &self.numbers,
            datablocks: &self.datablocks,
            steers: vm.host.controller(id) == Some(client),
            direct: !new && vm.host.control(client) == Some(id),
            new,
            wheels: self.wheels.as_ref(),
        }
    }
    /// The first description of an object.
    fn introduce(&self, vm: &Vm<Sim>, client: u32, ghost: &mut Ghost) -> Record {
        let packet = self.packets;
        let class = &*vm.host.class(ghost.id).name;
        ghost.still = ALWAYS.contains(&class) && class != "PhysicalZone";
        let teller = self.teller(vm, client, ghost.id, false);
        // What it leaves out is as usual, so the player knows that too.
        let told = teller.describe(ghost.id).units.into_iter().map(|unit| {
            let what = what(&teller, ghost.id, &unit);
            (unit.key, Told { packet, what })
        });
        ghost.told = told.collect();
        let teller = self.teller(vm, client, ghost.id, true);
        teller.describe(ghost.id).record(|_| true)
    }
    /// What the player doesn't know about an object yet.
    fn update(&self, vm: &Vm<Sim>, client: u32, ghost: &mut Ghost) -> Option<(Record, Vec<Key>)> {
        let teller = self.teller(vm, client, ghost.id, false);
        let built = teller.describe(ghost.id);
        let packet = self.packets;
        let mut news = Vec::new();
        for unit in &built.units {
            let what = what(&teller, ghost.id, unit);
            let old = ghost.told.get(&unit.key);
            if old.is_none_or(|old| old.what != what) && !unit.fields.is_empty() {
                news.push((unit.key, Told { packet, what }));
            }
        }
        ghost
            .told
            .retain(|key, _| built.units.iter().any(|unit| unit.key == *key));
        let keys: Vec<_> = news.iter().map(|(key, _)| *key).collect();
        ghost.told.extend(news);
        let record = built.record(|unit| keys.contains(&unit.key));
        (!keys.is_empty()).then_some((record, keys))
    }

    /// Objects that this player should know: those in view, and what scripts
    /// or the kind of object ask for.
    fn wanted(&self, vm: &Vm<Sim>, client: u32, around: &Around) -> BTreeSet<u32> {
        let sim = &vm.host;
        let steered = around.steered;
        let ids = sim.sent_objects().into_iter().filter(|id| {
            let class = &*sim.class(*id).name;
            ALWAYS.contains(&class)
                || self.scoped.contains(id)
                || sim.always_scoped.contains(id)
                || sim.controller(*id) == Some(client)
                || steered.is_some() && around.far(sim, *id) < around.reach
        });
        ids.collect()
    }

    /// Changes, until the packet is long enough.
    #[allow(clippy::too_many_arguments)]
    fn write(
        &mut self,
        vm: &Vm<Sim>,
        client: u32,
        around: &Around,
        bits: &mut Writer,
        known: &mut Known,
        size: usize,
        sent: &mut Sent,
    ) -> Read<()> {
        bits.int(WIDTH - 3, 3);
        let urgent = self.urgent(around, vm);
        let mut ghosts = std::mem::take(&mut self.ghosts);
        for number in urgent {
            let ghost = ghosts.get_mut(&number).expect("a listed ghost");
            if bits.bytes.len() >= size {
                ghost.waits += WAITING;
                continue;
            }
            let (change, stage, keys) = match ghost.stage {
                Stage::Known if ghost.gone => (Change::Delete, Stage::Leaving, Vec::new()),
                Stage::Known => match self.update(vm, client, ghost) {
                    Some((record, keys)) => (Change::Update(record), Stage::Known, keys),
                    None => continue,
                },
                _ => {
                    let record = self.introduce(vm, client, ghost);
                    (Change::New(record), Stage::Coming, Vec::new())
                }
            };
            ghost.stage = stage;
            ghost.waits = 0.;
            if stage == Stage::Leaving {
                self.numbers.remove(&ghost.id);
            }
            change.write(bits, known, number, WIDTH as usize)?;
            sent.ghosts.push((number, stage, keys));
        }
        self.ghosts = ghosts;
        bits.flag(false);
        Ok(())
    }
    /// The objects there may be something to say about, the most urgent first.
    fn urgent(&self, around: &Around, vm: &Vm<Sim>) -> Vec<u32> {
        let mut found = Vec::new();
        for (number, ghost) in &self.ghosts {
            let quiet = ghost.still && !(number + self.packets).is_multiple_of(TURNS);
            if matches!(ghost.stage, Stage::Coming | Stage::Leaving)
                || quiet && ghost.stage == Stage::Known && !ghost.gone
            {
                continue;
            }
            // Something that is gone shouldn't be seen any longer.
            let near = match ghost.gone {
                true => 2.,
                false => 1. - (around.far(&vm.host, ghost.id) / around.reach).min(1.),
            };
            let moves = !ghost.gone
                && ["Player", "Vehicle", "Projectile"]
                    .iter()
                    .any(|class| vm.host.is_a(ghost.id, class));
            let kind = if moves { 1. } else { 0. };
            found.push((near + kind + ghost.waits, *number));
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.into_iter().map(|(_, number)| number).collect()
    }

    /// What the player sees and steers.
    fn view(
        &mut self,
        vm: &Vm<Sim>,
        client: u32,
        done: u32,
        targets: bool,
        sent: &mut Sent,
    ) -> Record {
        let sim = &vm.host;
        let mut fields = vec![("acknowledged", Value::Word(done))];
        let flag = |on: bool| Value::Number(f64::from(u8::from(on)));
        let control = sim.control(client);
        let shape = control.and_then(|id| sim.shapes.get(&id));
        let [red, white] = shape.map_or([0.; 2], |shape| shape.flashes());
        if red > 0. {
            fields.push(("damageFlash", Value::Number(red.into())));
        }
        if white > 0. {
            fields.push(("whiteOut", Value::Number(white.into())));
        }
        let jammed = control.is_some_and(|id| sim.targets.is_jammed(id));
        if let Some(id) = control {
            fields.extend(self.teller(vm, client, id, false).locked(id));
        }
        fields.extend([("pinged", flag(false)), ("jammed", flag(jammed))]);
        if let Some(id) = control {
            match self.number(id) {
                Some(number) => {
                    let state = self.teller(vm, client, id, false).control(id);
                    fields.push(("control", Value::Number(number.into())));
                    fields.push(("state", Value::Record(Box::new(state))));
                }
                None => fields.push(("origin", Value::Place(sim.position(id)))),
            }
        }
        if targets {
            let team = sim.connections.get(&client).map_or(0, |c| c.sensor_group);
            for (part, bits) in sim.targets.seen_by(team).into_iter().enumerate() {
                let changed = bits ^ self.visible[part];
                if changed != 0 {
                    self.visible[part] = bits;
                    fields.push(("visible", Value::Number(part as f64)));
                    fields.push(("changes", Value::Word(changed)));
                    sent.visible.push((part, changed));
                }
            }
        }
        let fov = sim.connections.get(&client).and_then(|c| c.width());
        if let Some(fov) = fov.filter(|fov| self.fov != Some(*fov)) {
            self.fov = Some(fov);
            sent.fov = true;
            fields.push(("fov", Value::Number(fov.into())));
        }
        Record {
            class: "packet",
            fields,
        }
    }
}
fn what(teller: &Teller<'_>, id: u32, unit: &Unit) -> What {
    match teller.stamp(id, unit) {
        Some(stamp) => What::Stamp(stamp),
        None => What::Fields(unit.fields.clone()),
    }
}
/// Where a player looks from, and how far.
struct Around {
    steered: Option<u32>,
    from: Vector,
    reach: f32,
}
impl Around {
    fn new(vm: &Vm<Sim>, client: u32) -> Self {
        let sim = &vm.host;
        let steered = sim.control(client);
        let sky = vm
            .first_of("Sky")
            .map_or(0., |sky| sim.number(sky, "visibleDistance"));
        Self {
            steered,
            from: steered.map_or([0.; 3], |id| sim.position(id)),
            reach: sky.max(connection::NEAR),
        }
    }
    fn far(&self, sim: &Sim, id: u32) -> f32 {
        let at = sim.position(id);
        let square: f32 = (0..3).map(|i| (at[i] - self.from[i]).powi(2)).sum();
        square.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(stage: Stage) -> Seen {
        let mut seen = Seen::default();
        seen.choose(&[70].into());
        seen.ghosts.get_mut(&0).unwrap().stage = stage;
        seen
    }
    fn sent(number: u32, stage: Stage) -> Sent {
        Sent {
            number,
            ghosts: vec![(0, stage, Vec::new())],
            ..Sent::default()
        }
    }
    fn announcement() -> Record {
        Record {
            class: "GhostAlwaysObjectEvent",
            fields: vec![("ghost", Value::Number(0.))],
        }
    }

    #[test]
    fn a_lost_farewell_leaves_the_object_known() {
        let mut seen = seen(Stage::Leaving);
        seen.settle(false, &[], sent(1, Stage::Leaving));
        assert_eq!((seen.known(0), seen.number(70)), (Some(70), Some(0)));
        seen.ghosts.get_mut(&0).unwrap().stage = Stage::Leaving;
        seen.numbers.clear();
        seen.settle(true, &[], sent(2, Stage::Leaving));
        assert_eq!((seen.known(0), seen.number(70)), (None, None));
    }
    #[test]
    fn packets_of_the_last_mission_change_nothing() {
        for arrived in [true, false] {
            for stage in [Stage::Coming, Stage::Leaving, Stage::Known] {
                let mut seen = seen(Stage::Known);
                seen.packets = 5;
                seen.forget_ghosts();
                seen.choose(&[80].into());
                seen.ghosts.get_mut(&0).unwrap().stage = Stage::Coming;
                let mut old = sent(5, stage);
                old.visible.push((3, 1));
                seen.settle(arrived, &[], old);
                assert!(seen.ghosts[&0].stage == Stage::Coming);
                assert_eq!((seen.number(80), seen.visible[3]), (None, 0));
                seen.settle(true, &[], sent(6, Stage::Coming));
                assert_eq!(seen.number(80), Some(0));
            }
        }
    }
    #[test]
    fn announcements_of_the_last_mission_do_not_count() {
        let mut seen = seen(Stage::Coming);
        // One of each mission is on its way.
        seen.announced.insert(0, 2);
        seen.settle(true, &[announcement()], Sent::default());
        assert_eq!(seen.number(70), None);
        seen.settle(true, &[announcement()], Sent::default());
        assert_eq!((seen.known(0), seen.number(70)), (Some(70), Some(0)));
    }
}
