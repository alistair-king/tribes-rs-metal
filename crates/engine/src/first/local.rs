//! The program of the player on this computer, during a match. In the original
//! it talks to the server over the network, even on the same computer. Here
//! both share the world, and their calls wait for the next step.
use super::{
    client::{self, Person},
    functions::{id_text, truth},
    keys::{self, Keys},
    player::Move,
    ray,
    world::{self, World, MANAGER},
};
use crate::{
    draw::Event,
    matrix::{self, Transform},
    vm::{number::to_int, Native, Vm},
};
use std::rc::Rc;

/// The start of the address of a server in the same program.
const HERE: &str = "LOOPBACK";
/// Metres behind the player to look from outside.
const BEHIND: f32 = 5.;
/// The pages of a match, by the numbers of the scripts.
const PLAY: i32 = 1;
const MAP: i32 = 2;
const VICTORY: i32 = 3;
const INVENTORY: i32 = 4;
const OBJECTIVES: i32 = 5;

/// Actions of the keys, by the numbers of the original.
mod action {
    pub const FIRE: u32 = 220_001;
    pub const PITCH: u32 = 220_003;
    pub const YAW: u32 = 220_004;
    pub const LEFT: u32 = 220_007;
    pub const RIGHT: u32 = 220_008;
    pub const BACK: u32 = 220_009;
    pub const AHEAD: u32 = 220_010;
    pub const JUMP: u32 = 220_011;
    pub const VIEW: u32 = 220_017;
    pub const HOLD_FIRE: u32 = 220_019;
    pub const RUN: u32 = 220_104;
    pub const STRAFE: u32 = 220_105;
    pub const JET: u32 = 220_107;
    pub const CROUCH: u32 = 220_110;
    pub const STAND: u32 = 220_111;
    pub const ESCAPE: u32 = 220_204;
    pub const LOOK_UP: u32 = 220_221;
    pub const LOOK_DOWN: u32 = 220_222;
    pub const TURN_LEFT: u32 = 220_223;
    pub const TURN_RIGHT: u32 = 220_224;
}

#[derive(Default)]
pub(super) struct Local {
    pub keys: Keys,
    /// The number of this player, once there is a connection.
    client: Option<u32>,
    connects: bool,
    /// The server says that the player just arrived. Its time goes on.
    arrives: bool,
    /// Calls to the server that wait.
    asked: Vec<(Rc<str>, Vec<Rc<str>>)>,
    /// The page of the match that is open.
    page: Option<i32>,
    /// Pages of the menu are open while the match goes on.
    is_away: bool,
    held: Held,
    /// From behind instead of through the eyes.
    pub is_outside: bool,
    /// All objects have arrived since the last look.
    pub has_objects: bool,
}
/// What the keys want at the moment.
#[derive(Default)]
struct Held {
    left: f32,
    right: f32,
    back: f32,
    ahead: f32,
    jet: bool,
    crouch: bool,
    fire: bool,
    /// Until the next tick.
    jump: bool,
    turn: [f32; 2],
    /// In each tick: up, down, left and right.
    turning: [f32; 4],
}
impl Local {
    pub fn client(&self) -> Option<u32> {
        self.client
    }
    pub fn is_playing(&self) -> bool {
        self.client.is_some() && self.page == Some(PLAY) && !self.is_away
    }
}

pub(super) const TABLE: &[(&str, usize, usize, Native<World>)] = &[
    ("connect", 1, 1, |vm, a| {
        let start = a[0].get(..HERE.len()).unwrap_or_default();
        if start.eq_ignore_ascii_case(HERE) {
            vm.host.local.connects = true;
        } else {
            // Step 9 of the plan brings other servers.
            let script = "onConnection(TimedOut);".into();
            vm.host.server.schedule(&script, 0., 0);
        }
        "True".into()
    }),
    ("disconnect", 0, 0, |vm, _| {
        if let Some(id) = vm.host.local.client {
            client::leave(vm, id);
        }
        vm.host.local = Local {
            keys: std::mem::take(&mut vm.host.local.keys),
            ..Local::default()
        };
        "True".into()
    }),
    ("getManagerId", 0, 0, |vm, _| {
        vm.host.local.client.unwrap_or(MANAGER).into()
    }),
    // Players and the server call each other by the same name.
    ("remoteEval", 2, usize::MAX, |vm, a| {
        if to_int(&a[0]) == MANAGER {
            vm.host.local.asked.push((a[1].clone(), a[2..].to_vec()));
            return "True".into();
        }
        client::ask(vm, a)
    }),
    ("useItem", 1, 1, |vm, a| {
        let asked = ("useItem".into(), a.to_vec());
        vm.host.local.asked.push(asked);
        "True".into()
    }),
    ("resetSimTime", 0, 0, |vm, _| {
        if !vm.host.local.arrives {
            vm.host.server.time = 0.;
        }
        "true".into()
    }),
    ("newServer", 0, 0, |vm, _| {
        world::begin_server(&mut vm.host);
        "True".into()
    }),
    ("deleteServer", 0, 0, |vm, _| {
        world::end_server(vm);
        "True".into()
    }),
];
pub(super) fn register(vm: &mut Vm<World>) {
    for &(name, min, max, run) in TABLE.iter().chain(keys::TABLE) {
        vm.register("", name, min, max, run);
    }
    vm.register("Client", "exitLobbyMode", 0, 0, |vm, _| {
        let local = &mut vm.host.local;
        (local.is_away, local.page) = (false, None);
        "True".into()
    });
}

/// An action of a key or of the mouse.
pub(super) fn act(vm: &mut Vm<World>, number: u32, value: f32) {
    let local = &mut vm.host.local;
    let is_playing = local.is_playing();
    let held = &mut local.held;
    match number {
        action::ESCAPE => {
            let_go(vm);
            vm.host.local.is_away = true;
            vm.call("EnterLobbyMode", &[]);
        }
        _ if !is_playing => {}
        action::YAW => held.turn[0] += value,
        action::PITCH => held.turn[1] += value,
        action::VIEW => local.is_outside = !local.is_outside,
        action::FIRE | action::HOLD_FIRE => {
            held.fire = number == action::FIRE;
            let is_down = held.fire;
            if let Some(id) = local.client.filter(|id| watches(&vm.host, *id)) {
                client::watcher_fires(vm, id, is_down);
            }
        }
        action::LEFT => held.left = value,
        action::RIGHT => held.right = value,
        action::BACK => held.back = value,
        action::AHEAD => held.ahead = value,
        action::RUN => (held.ahead, held.back) = (value, 0.),
        action::STRAFE => (held.right, held.left) = (value, 0.),
        action::JUMP => held.jump = true,
        action::JET => held.jet = value != 0.,
        action::CROUCH => held.crouch = true,
        action::STAND => held.crouch = false,
        action::LOOK_UP => held.turning[0] = value,
        action::LOOK_DOWN => held.turning[1] = value,
        action::TURN_LEFT => held.turning[2] = value,
        action::TURN_RIGHT => held.turning[3] = value,
        _ => {}
    }
}
/// The player steers a camera instead of a body.
fn watches(world: &World, client: u32) -> bool {
    let client = world.server.client_by_id(client);
    let steered = client.and_then(|client| client.control);
    steered.is_some_and(|id| world.is_a(id, "ObserverCamera"))
}
/// No key is held any more.
pub(super) fn let_go(vm: &mut Vm<World>) {
    let local = &mut vm.host.local;
    local.held = Held::default();
    local.keys.held.clear();
}
/// Keys and the mouse during a match. False if there is none.
pub(super) fn event(vm: &mut Vm<World>, event: &Event) -> bool {
    let local = &vm.host.local;
    let is_there = local.client.is_some() && local.page.is_some() && !local.is_away;
    if is_there {
        keys::event(vm, event);
    }
    is_there
}

/// Tell the server what the keys want in the next tick.
pub(super) fn steer(vm: &mut Vm<World>) {
    let Some(client) = vm.host.local.client else {
        return;
    };
    let held = &mut vm.host.local.held;
    let [up, down, left, right] = held.turning;
    let turn = std::mem::take(&mut held.turn);
    let wish = Move {
        way: [held.right - held.left, held.ahead - held.back],
        turn: [turn[0] + left - right, turn[1] + up - down],
        jet: held.jet,
        jump: std::mem::take(&mut held.jump),
        crouch: held.crouch,
        fire: held.fire,
    };
    client::steer(vm, client, wish);
}
/// Where the player looks from. `place` knows better where things are between
/// two ticks.
pub(super) fn eye(world: &World, place: impl Fn(u32) -> Option<Transform>) -> Option<Transform> {
    let client = world.server.client_by_id(world.local.client?)?;
    let id = client.control?;
    let base = world.base(id)?;
    let at = place(id).unwrap_or_else(|| world.place(id));
    // What the mouse did since the last tick shows at once.
    let [left, up] = world.local.held.turn;
    let mut feet = Transform {
        position: at.position,
        rotation: matrix::from_euler(base.rotation),
    };
    let Some(body) = &base.body else {
        let turned = matrix::from_euler([base.rotation[0] + up, 0., base.rotation[2] + left]);
        feet.rotation = turned;
        return Some(feet);
    };
    feet.rotation = matrix::multiply(matrix::from_euler([0., 0., left]), feet.rotation);
    let mut eye = body.eye(feet);
    eye.rotation = matrix::multiply(eye.rotation, matrix::from_euler([up, 0., 0.]));
    if world.local.is_outside {
        eye = ray::behind(world, eye, BEHIND, id);
    }
    Some(eye)
}
/// Pass on what the player and the server have for each other.
pub(super) fn step(vm: &mut Vm<World>) {
    if std::mem::take(&mut vm.host.local.connects) {
        arrive(vm);
    }
    let Some(id) = vm.host.local.client else {
        return;
    };
    for (name, args) in std::mem::take(&mut vm.host.local.asked) {
        client::remote(vm, id, &name, &args);
    }
    let Some(client) = vm.host.server.client_mut(id) else {
        // The server doesn't want this player any more.
        vm.host.local.client = None;
        vm.call("onConnection", &["Dropped".into()]);
        return;
    };
    let calls = std::mem::take(&mut client.calls);
    let messages = std::mem::take(&mut client.messages);
    for call in calls {
        let mut args = vec![id_text(MANAGER)];
        args.extend_from_slice(&call[1..]);
        vm.call(&format!("remote{}", call[0]), &args);
    }
    for (_, text) in messages {
        let shown = vm.call("onClientMessage", &["0".into(), text]);
        // The display of the match will show them.
        let _ = truth(&shown);
    }
    show_page(vm, id);
}
fn arrive(vm: &mut Vm<World>) {
    let text = |name: &str| vm.global(&format!("PCFG::{name}"));
    let person = Person {
        name: text("Name"),
        is_female: text("Gender").eq_ignore_ascii_case("FEMALE"),
        voice: text("Voice"),
    };
    let id = client::arrive(vm, person);
    vm.host.local.client = Some(id);
    vm.host.local.arrives = true;
    vm.call("onConnection", &["Accepted".into()]);
    vm.host.local.arrives = false;
    // The data blocks are here already.
    vm.call("dataGotBlock", &["".into(), "1".into()]);
    vm.call("dataFinished", &[]);
}
/// The server is ready to show its objects, and all of them are here.
pub(super) fn got_objects(vm: &mut Vm<World>) {
    vm.host.local.has_objects = true;
    vm.call("onClientGhostAlwaysDone", &[]);
}
/// Open the page that the server wants.
fn show_page(vm: &mut Vm<World>, id: u32) {
    let client = vm.host.server.client_by_id(id);
    let Some(wanted) = client.map(|client| client.screen) else {
        return;
    };
    let local = &mut vm.host.local;
    if local.is_away || local.page == Some(wanted) {
        return;
    }
    let script = match wanted {
        PLAY => "loadPlayGui(); cursorOff(MainWindow);",
        MAP => r#"GuiLoadContentCtrl(MainWindow, "gui\\command.gui"); cursorOn(MainWindow);"#,
        INVENTORY => {
            r#"GuiLoadContentCtrl(MainWindow, "gui\\CmdInventory.gui"); cursorOn(MainWindow);"#
        }
        VICTORY | OBJECTIVES => {
            r#"GuiLoadContentCtrl(MainWindow, "gui\\CmdObjectives.gui"); cursorOn(MainWindow);"#
        }
        _ => return,
    };
    local.page = Some(wanted);
    let_go(vm);
    vm.eval_text(script);
}
