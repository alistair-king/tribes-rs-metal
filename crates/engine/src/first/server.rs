//! A server of the first game. It starts with the game's own script, so
//! `console.cs` and `server.cs` decide what happens.
use super::{
    client::{self, Client, Objectives},
    functions, net, observer,
    player::TICK,
    space,
    world::World,
};
use crate::{
    invalid,
    vfs::Vfs,
    vm::{from_bytes, number::to_int, Vm},
};
use std::{collections::BTreeMap, io, path::Path, rc::Rc};

const START: &str = "console.cs";

#[derive(Default)]
pub struct Server {
    /// Seconds since the mission was loaded.
    pub(super) time: f64,
    /// How many missions there were.
    pub(super) missions: u32,
    calls: Vec<Call>,
    count: u64,
    pub(super) clients: Vec<Client>,
    pub(super) objectives: Objectives,
    pub(super) scores: BTreeMap<i32, (Rc<str>, i32)>,
    /// What the map shows besides players. Its place is its number.
    pub(super) marks: Vec<Option<u32>>,
    /// Above the scores of the players and of the teams.
    pub(super) headings: [Rc<str>; 2],
}
/// Code that runs later, if its object still exists then.
struct Call {
    time: f64,
    order: u64,
    code: Rc<str>,
    target: u32,
}
impl Server {
    pub(super) fn schedule(&mut self, code: &Rc<str>, delay: f32, target: u32) -> f64 {
        self.count += 1;
        let time = self.time + f64::from(delay.max(0.));
        self.calls.push(Call {
            time,
            order: self.count,
            code: code.clone(),
            target,
        });
        time
    }
    /// The next call that is due.
    fn due(&mut self) -> Option<Call> {
        let calls = self.calls.iter().enumerate();
        let due = calls.filter(|(_, call)| call.time <= self.time);
        let first =
            due.min_by(|(_, a), (_, b)| a.time.total_cmp(&b.time).then(a.order.cmp(&b.order)));
        let place = first?.0;
        Some(self.calls.swap_remove(place))
    }
    /// An object is gone.
    pub(super) fn forget(&mut self, object: u32) {
        self.calls.retain(|call| call.target != object);
        for client in &mut self.clients {
            for held in [&mut client.owned, &mut client.control] {
                held.take_if(|held| *held == object);
            }
        }
    }
    pub fn client_by_id(&self, id: u32) -> Option<&Client> {
        self.clients.iter().find(|client| client.id == id)
    }
    pub(super) fn client(&self, text: &str) -> Option<&Client> {
        self.client_by_id(text.trim().parse().ok()?)
    }
    pub(super) fn client_mut(&mut self, id: u32) -> Option<&mut Client> {
        self.clients.iter_mut().find(|client| client.id == id)
    }
}

/// Start a server with a mission. `user` holds what the scripts write.
pub fn start(game: &Path, user: &Path, mission: &str) -> io::Result<Vm<World>> {
    let mut vm = Vm::new(World::default(), Vfs::open(game, user)?);
    register(&mut vm);
    run(&mut vm, &["-dedicated", mission])?;
    let loaded = vm.global("missionName");
    if !loaded.eq_ignore_ascii_case(mission) || vm.host.object("MissionGroup").is_none() {
        return Err(invalid(&format!("no mission {mission}")));
    }
    Ok(vm)
}
/// Run the first script of the game with the options of a command line.
pub(super) fn run(vm: &mut Vm<World>, options: &[&str]) -> io::Result<()> {
    for (i, argument) in ["Tribes"].iter().chain(options).enumerate() {
        vm.set_global(&format!("cargv{i}"), *argument);
    }
    let script = from_bytes(&vm.files.read_root(START)?);
    if !vm.exec_source(START, &script, false) {
        return Err(invalid(&format!("{START} can't be read")));
    }
    Ok(())
}
pub(super) fn register(vm: &mut Vm<World>) {
    functions::register(vm);
    vm.register("", "resetSimTime", 0, 0, |vm, _| {
        vm.host.server.time = 0.;
        "true".into()
    });
    // What the original does here has no counterpart: there is one manager for
    // all objects, and nothing to send before others can join.
    for name in [
        "newServer",
        "focusServer",
        "focusClient",
        "deleteServer",
        "resetGhostManagers",
        "preloadServerDataBlocks",
        "checkMasterTranslation",
        "ircDisconnect",
        "connect",
    ] {
        vm.register("", name, 0, usize::MAX, |_, _| ().into());
    }
    // A new mission begins, so all that players know about the old one is over.
    vm.register("", "resetPlayerManager", 0, 0, |vm, _| {
        vm.host.server.missions += 1;
        ().into()
    });
    vm.register("Net", "kick", 1, 2, |vm, a| {
        let id = to_int(&a[0]);
        let reason = a.get(1).map(|reason| reason.to_string());
        let reason = reason.unwrap_or("You were kicked from the game.".into());
        vm.host.net.farewells.insert(id, reason);
        client::leave(vm, id);
        ().into()
    });
    // This server stays on this computer, so it needs no list of servers.
    vm.register("DNet", "resolveMasters", 0, usize::MAX, |_, _| ().into());
}
/// Time goes on, and scripts do what they planned for now.
pub(super) fn pass_time(vm: &mut Vm<World>) {
    vm.host.server.time += f64::from(TICK);
    while let Some(call) = vm.host.server.due() {
        vm.eval_text(&call.code);
    }
}
/// Let time pass, one step after the other.
pub fn advance(vm: &mut Vm<World>, seconds: f64) {
    for _ in 0..(seconds / f64::from(TICK)).round() as u32 {
        net::host::listen(vm);
        pass_time(vm);
        client::show_objects(vm);
        space::tick(vm);
        observer::tick(vm);
        net::host::speak(vm);
    }
}
