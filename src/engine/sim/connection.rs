//! Players' connections and the commands that scripts send across them.
//!
//! A listen server runs the server and the client scripts in one program, as
//! in the original, so a local player still goes through every loading phase.
//! Commands arrive in order at the next step instead of immediately.
use super::{
    methods::{add_rows, this, truth, Row},
    Event, Sim, ROOT,
};
use crate::engine::{
    matrix::Vector,
    vm::{number::to_int, Objects, Value, Vm},
};
use std::rc::Rc;

/// What the player's next task is about.
#[derive(Clone, Copy)]
pub(super) struct Aim {
    /// Its number in the target list, or -1.
    pub target: i32,
    pub position: Vector,
}
impl Default for Aim {
    fn default() -> Self {
        Self {
            target: -1,
            position: [0.; 3],
        }
    }
}
#[derive(Default)]
pub(super) struct Connection {
    /// What the player's input moves: a player, vehicle, turret or camera.
    control: Option<u32>,
    /// The client receives the server's objects.
    pub(super) ghosting: bool,
    /// The controlled object that the client knows about.
    seen: Option<u32>,
    has_datablocks: bool,
    pub(super) sensor_group: u32,
    pub(super) aim: Aim,
    fov: Option<Rc<str>>,
    /// Whoever buys a vehicle walks to it instead of appearing in it.
    walks: bool,
}
impl Connection {
    /// The angle of view that scripts want, in degrees.
    pub(super) fn width(&self) -> Option<u32> {
        self.fov.as_ref()?.parse::<f32>().ok().map(|n| n as u32)
    }
    pub(super) fn steer(&mut self, object: Option<u32>) {
        self.control = object;
    }
}

/// Everything closer than this counts as seen, whatever the fog.
pub(super) const NEAR: f32 = 250.;
/// Milliseconds.
const LIGHTING_TIME: u32 = 1000;
pub(super) const SERVER: &str = "ServerConnection";
pub(super) const CLIENT: &str = "LocalClientConnection";

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
impl Sim {
    /// The connection of whoever sits at this computer, or of the player who
    /// made a recording.
    pub(super) fn own_connection(&self) -> Option<u32> {
        self.find(if self.mirrored { SERVER } else { CLIENT })
    }
    /// What that player steers.
    pub(super) fn own_control(&self) -> Option<u32> {
        self.control(self.own_connection()?)
    }
    /// The object that a connection steers.
    pub fn control(&self, connection: u32) -> Option<u32> {
        let object = self.connections.get(&connection)?.control;
        object.filter(|id| self.get(*id).is_some())
    }
    /// The connection that steers an object, perhaps through a player.
    pub fn controller(&self, object: u32) -> Option<u32> {
        let steers = |id: u32| id == object || self.steered(id) == Some(object);
        let mut found = self.connections.iter();
        found
            .find(|(_, c)| c.control.is_some_and(steers))
            .map(|(id, _)| *id)
    }
    /// What a player steers from its seat.
    pub(super) fn steered(&self, player: u32) -> Option<u32> {
        let control = self.shapes.get(&player)?.control;
        control.filter(|id| self.get(*id).is_some())
    }
    /// What a player or observer looks out of.
    pub(super) fn viewpoint(&self, id: u32) -> u32 {
        let steered = self.steered(id).filter(|_| self.mount(id).is_some());
        steered.unwrap_or(id)
    }
}

impl Vm<Sim> {
    /// Tell the client when it gets something to control and had nothing
    /// before. Scripts then leave the loading screen.
    pub(super) fn show_control(&mut self) {
        let Some(client) = self.host.find(CLIENT) else {
            return;
        };
        let control = self.host.control(client);
        let link = connection(self, client);
        let control = control.filter(|_| link.ghosting);
        let before = std::mem::replace(&mut link.seen, control);
        if let (None, Some(_), Some(server)) = (before, control, self.host.find(SERVER)) {
            self.notify(server, "initialControlSet", &[]);
        }
    }
}

pub(super) fn connection(vm: &mut Vm<Sim>, id: u32) -> &mut Connection {
    vm.host.connections.entry(id).or_default()
}
fn connect_locally(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    let mut join = |name: &str, group: &str| {
        let class = vm.host.classes.find("GameConnection").expect("a class");
        let id = vm.host.insert(class, name, false);
        vm.register_object(id);
        let group = vm.host.find(group).expect("a built-in group");
        vm.host.add_member(group, id);
        id
    };
    join(SERVER, "ClientConnectionGroup");
    let client = join(CLIENT, "ClientGroup");
    vm.notify(client, "onConnect", a);
    vm.call("LocalConnectionAccepted", &[]);
    ().into()
}
/// Run a script function at the next step, unless the connection closes.
pub(super) fn send(
    vm: &mut Vm<Sim>,
    connection: u32,
    name: &str,
    args: Vec<Rc<str>>,
    method: bool,
) {
    let event = Event {
        target: connection,
        name: name.into(),
        args,
        method,
    };
    vm.host.post(1, event);
}
/// Tags cross the network with their text. A `%1` in the text stands for the
/// argument after it.
pub(super) fn expand(vm: &Vm<Sim>, args: &[Rc<str>]) -> Vec<Rc<str>> {
    let mut args = args.to_vec();
    for i in (0..args.len()).rev() {
        if let Some(text) = vm.expand_tag(&args[i], &args[i + 1..]) {
            args[i] = text.into();
        }
    }
    args
}
/// The name of a command without its tag number.
pub(super) fn command(name: &str) -> &str {
    name.split_once(' ').map_or("", |(_, name)| name)
}

const CALLS: &[Row] = &[
    ("", "localConnect", connect_locally),
    ("", "commandToServer", |vm, a| {
        if vm.command_server(a) {
            return ().into();
        }
        let client = vm.host.find(CLIENT);
        if let Some(client) = client {
            let mut args = expand(vm, a);
            let name = format!("serverCmd{}", command(&args[0]));
            args[0] = client.to_string().into();
            send(vm, client, &name, args, false);
        }
        ().into()
    }),
    ("", "commandToClient", |vm, a| {
        let Some(client) = vm.host.find(&a[0]) else {
            return ().into();
        };
        let tagged = |arg: &str| arg.starts_with('\u{1}').then(|| vm.tagged(arg).to_string());
        if vm.host.net.guests.contains_key(&client) {
            let texts: Vec<_> = a[1..].iter().map(|arg| tagged(arg)).collect();
            let guest = vm.guest(client).expect("a guest");
            guest.peer.command(&a[1..], &texts);
            return ().into();
        }
        // Computer players have no client to run a command on.
        if &*vm.host.class(client).name == "GameConnection" {
            let args = expand(vm, &a[1..]);
            let name = format!("clientCmd{}", command(&args[0]));
            send(vm, client, &name, args[1..].to_vec(), false);
        }
        ().into()
    }),
    ("NetConnection", "getAddress", |vm, a| {
        let name = &vm.host.objects[&this(a)].name;
        let local = [CLIENT, SERVER].contains(&&**name);
        if local && !vm.host.mirrored {
            return "Local".into();
        }
        let address = vm.host.peer_address(this(a));
        address
            .map_or(String::new(), |ip| format!("IP:{ip}"))
            .into()
    }),
    ("GameConnection", "setReceivedDataBlocks", |vm, a| {
        connection(vm, this(a)).has_datablocks = truth(&a[1]);
        ().into()
    }),
    ("GameConnection", "getReceivedDataBlocks", |vm, a| {
        connection(vm, this(a)).has_datablocks.into()
    }),
    ("GameConnection", "getAuthInfo", |_, _| "".into()),
    ("GameConnection", "isAIControlled", |vm, a| {
        vm.host.is_a(this(a), "AIConnection").into()
    }),
    ("GameConnection", "setVehicleTeleportEnabled", |vm, a| {
        connection(vm, this(a)).walks = !truth(&a[1]);
        ().into()
    }),
    ("GameConnection", "isVehicleTeleportEnabled", |vm, a| {
        (!connection(vm, this(a)).walks).into()
    }),
    // For the crosshair of other computers. It ignores a local player.
    ("GameConnection", "setObjectActiveImage", |_, _| ().into()),
    ("GameConnection", "setSensorGroup", |vm, a| {
        connection(vm, this(a)).sensor_group = to_int(&a[1]);
        ().into()
    }),
    ("GameConnection", "getSensorGroup", |vm, a| {
        connection(vm, this(a)).sensor_group.into()
    }),
    ("GameConnection", "setControlCameraFov", |vm, a| {
        connection(vm, this(a)).fov = Some(a[1].clone());
        ().into()
    }),
    ("GameConnection", "getControlCameraFov", |vm, a| {
        let fov = connection(vm, this(a)).fov.clone();
        fov.unwrap_or_else(|| "90".into()).into()
    }),
    ("GameConnection", "getControlObject", |vm, a| {
        vm.host.control(this(a)).unwrap_or(0).into()
    }),
    ("GameConnection", "setControlObject", |vm, a| {
        let object = vm.host.find(&a[1]);
        let object = object.filter(|id| vm.host.is_a(*id, "ShapeBase"));
        let Some(object) = object else {
            return false.into();
        };
        // An object has one controller at a time.
        if let Some(old) = vm.host.controller(object) {
            connection(vm, old).control = None;
        }
        connection(vm, this(a)).control = Some(object);
        true.into()
    }),
    // Nothing is lit here, but it still takes a while. Scripts look every half
    // second whether to show the loading screen, and a faster load would leave
    // that screen on top of the game.
    ("", "lightScene", |vm, a| {
        if let Some(done) = a.first() {
            let event = Event {
                target: ROOT,
                name: done.clone(),
                args: vec![],
                method: false,
            };
            vm.host.post(LIGHTING_TIME, event);
        }
        true.into()
    }),
    ("ShapeBase", "getControllingClient", |vm, a| {
        vm.host.controller(this(a)).unwrap_or(0).into()
    }),
];
