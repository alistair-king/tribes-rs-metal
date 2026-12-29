//! The program of the player on this computer, during a match. In the original
//! it talks to the server over the network, even on the same computer. Here
//! both share the world, and their calls wait for the next step.
use super::{
    chat::{self, Chat},
    client::{self, Person},
    functions::id_text,
    keys::{self, Keys},
    mirror,
    net::{
        self,
        call::{Call, Said},
    },
    player::{Move, TICK},
    ray, screen,
    world::{self, World, MANAGER},
};
use crate::{
    draw::{Event, Kind, SHIFT},
    matrix::{self, Transform},
    vm::{
        number::{to_float, to_int},
        Level, Native, Vm,
    },
};
use std::{
    f32::consts::{PI, TAU},
    rc::Rc,
};

/// The start of the address of a server in the same program.
pub(super) const HERE: &str = "LOOPBACK";
/// Metres behind the player to look from outside.
const BEHIND: f32 = 5.;
/// The pages of a match, by the numbers of the scripts.
const PLAY: i32 = 1;
const MAP: i32 = 2;
const VICTORY: i32 = 3;
const INVENTORY: i32 = 4;
const OBJECTIVES: i32 = 5;

/// Actions of the keys, by the numbers of the original.
pub(super) mod action {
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
    pub const ZOOM: u32 = 220_113;
    pub const NEXT_ZOOM: u32 = 220_114;
    pub const SAY: u32 = 220_200;
    pub const CHAT_SIZE: u32 = 220_201;
    pub const CHAT_PAGE: u32 = 220_202;
    pub const MENU_PAGE: u32 = 220_203;
}

type Asked = Vec<(Rc<str>, Vec<Rc<str>>)>;

#[derive(Default)]
pub(super) struct Local {
    pub keys: Keys,
    /// The number of this player, once there is a connection.
    client: Option<u32>,
    connects: bool,
    /// The server says that the player just arrived. Its time goes on.
    arrives: bool,
    /// Calls to the server that wait.
    asked: Asked,
    /// The page of the match that is open.
    page: Option<i32>,
    /// Pages of the menu are open while the match goes on.
    is_away: bool,
    held: Held,
    /// From behind instead of through the eyes.
    pub is_outside: bool,
    /// All objects have arrived since the last look.
    pub has_objects: bool,
    /// Seconds since the program connected.
    pub time: f64,
    /// Seconds on the clock, less than none until something is over.
    pub timer: f64,
    pub zoom: Zoom,
    pub chat: Chat,
    /// The page of the scores is open.
    shows_scores: bool,
    /// Whose line of the scores was clicked.
    pub chosen: Option<u32>,
}
/// How the camera shows what is far away larger.
#[derive(Default)]
pub(super) struct Zoom {
    /// The step in `ZOOMS`.
    step: usize,
    is_on: bool,
    /// The angle and the time when it last changed.
    from: Option<(f32, f64)>,
    /// When the step last changed.
    chosen: Option<f64>,
}
/// Degrees from side to side.
const USUAL_VIEW: f32 = 90.;
const ZOOMS: [f32; 4] = [45., 22.5, 11.25, 5.625];
impl Zoom {
    fn angle(&self, time: f64) -> f32 {
        /// Seconds from one angle to the next.
        const SPEED: f64 = 0.2;

        let goal = if self.is_on {
            ZOOMS[self.step]
        } else {
            USUAL_VIEW
        };
        let Some((from, start)) = self.from.filter(|_| self.is_on) else {
            return goal;
        };
        from + (goal - from) * ((time - start) / SPEED).clamp(0., 1.) as f32
    }
    /// The number to show for a while after it changed.
    pub fn shown(&self, time: f64) -> Option<u32> {
        const SHOWN: f64 = 2.;
        let is_new = self.chosen.is_some_and(|start| time - start < SHOWN);
        is_new.then_some((USUAL_VIEW / ZOOMS[self.step]) as u32)
    }
    fn next(&mut self, back: bool, time: f64) {
        self.from = Some((self.angle(time), time));
        self.chosen = Some(time);
        let count = ZOOMS.len();
        self.step = (self.step + if back { count - 1 } else { 1 }) % count;
    }
}
/// Where the player looks from, and half of what it shows from side to side,
/// one metre ahead.
#[derive(Clone, Copy)]
pub(super) struct Aim {
    pub eye: Transform,
    pub wide: f32,
    /// The player whose eyes these are.
    pub inside: Option<u32>,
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
    /// What the keys move.
    pub fn steered(&self, world: &World) -> Option<u32> {
        world.server.client_by_id(self.client?)?.control
    }
    /// How far the mouse turned since the last tick: left and up.
    pub fn turned(&self) -> [f32; 2] {
        self.held.turn
    }
    /// The living body of the player, if the keys move it or what it sits in.
    pub fn body(&self, world: &World) -> Option<u32> {
        let client = world.server.client_by_id(self.client?)?;
        let id = client.owned?;
        let is_alive = world.base(id).is_some_and(|base| !base.gear.is_dead());
        let steered = client.control?;
        (is_alive && !world.is_a(steered, "ObserverCamera")).then_some(id)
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
            call(vm, &a[0]);
        }
        "True".into()
    }),
    ("disconnect", 0, 0, |vm, _| {
        disconnect(vm);
        "True".into()
    }),
    ("getManagerId", 0, 0, |vm, _| {
        vm.host.local.client.unwrap_or(MANAGER).into()
    }),
    // Players and the server call each other by the same name.
    // Scripts press keys with this, for example to ski: what gets it, which
    // action and its value. The player's program is the only one that acts.
    ("postAction", 3, 3, |vm, a| {
        let action = vm.number_named(&a[1]);
        let action = action.unwrap_or_else(|| to_int(&a[1]));
        let is_known = to_int(&a[0]) == MANAGER && action != 0;
        if is_known {
            act(vm, action, to_float(&a[2]) as f32);
        } else {
            let text = format!("postAction: nothing does {} {}", a[0], a[1]);
            vm.print(Level::Warning, text);
        }
        if is_known { "True" } else { "False" }.into()
    }),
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
/// Ask another server to let this player in.
fn call(vm: &mut Vm<World>, address: &str) {
    disconnect(vm);
    let call = match net::parse(address) {
        Some(to) => Call::begin(vm, to).map_err(|e| e.to_string()),
        None => Err(format!("{address} is not an address.")),
    };
    match call {
        Ok(call) => {
            // A server that doesn't answer is only given up after 48 seconds.
            vm.print(Level::Info, format!("Asking {address} to let us join."));
            vm.host.net.call = Some(call.into());
        }
        Err(e) => {
            vm.set_global("errorString", e);
            let script = "onConnection(Rejected);".into();
            vm.host.server.schedule(&script, 0., 0);
        }
    }
}
/// Hear whether another server lets this player in.
fn hear(vm: &mut Vm<World>) {
    let Some(mut call) = vm.host.net.call.take() else {
        return;
    };
    let said = call.listen(vm.host.net.time);
    let Some(said) = said.into_iter().next() else {
        vm.host.net.call = Some(call);
        return;
    };
    let news = match said {
        Said::Welcome(client) => return mirror::join(vm, *call, client),
        Said::Refused(why) | Said::Dropped(why) => {
            vm.set_global("errorString", why);
            "Rejected"
        }
        _ => "TimedOut",
    };
    vm.call("onConnection", &[news.into()]);
}
pub(super) fn disconnect(vm: &mut Vm<World>) {
    if let Some(mut call) = vm.host.net.call.take() {
        call.leave(vm.host.net.time);
    }
    if vm.host.is_mirror {
        world::end_server(vm);
    } else if let Some(id) = vm.host.local.client {
        client::leave(vm, id);
    }
    vm.host.local = Local {
        keys: std::mem::take(&mut vm.host.local.keys),
        chat: chat::next(&mut vm.host),
        ..Local::default()
    };
}
/// See what another server shows to a client.
pub(super) fn watch(vm: &mut Vm<World>, client: u32) {
    client::known(&mut vm.host, client);
    begin(vm, client);
}
fn begin(vm: &mut Vm<World>, client: u32) {
    vm.host.local.client = Some(client);
    vm.host.local.arrives = true;
    vm.call("onConnection", &["Accepted".into()]);
    vm.host.local.arrives = false;
}
pub(super) fn register(vm: &mut Vm<World>) {
    for &(name, min, max, run) in TABLE
        .iter()
        .chain(keys::TABLE)
        .chain(chat::TABLE)
        .chain(mirror::TABLE)
    {
        vm.register("", name, min, max, run);
    }
    vm.register("Client", "exitLobbyMode", 0, 0, |vm, _| {
        let local = &mut vm.host.local;
        (local.is_away, local.page) = (false, None);
        "True".into()
    });
    vm.register("Client", "centerPrint", 2, 2, |vm, a| {
        chat::center(vm, a);
        "True".into()
    });
}

/// An action of a key or of the mouse.
pub(super) fn act(vm: &mut Vm<World>, number: u32, value: f32) {
    // Someone else plays in a recording.
    let is_playing = vm.host.local.is_playing() && !mirror::is_recording(&vm.host);
    perform(vm, number, value, is_playing);
}
pub(super) fn perform(vm: &mut Vm<World>, number: u32, value: f32, is_playing: bool) {
    let local = &mut vm.host.local;
    let time = local.time;
    // The same way of the mouse turns less if everything looks larger.
    let value = match number {
        action::YAW | action::PITCH => value * local.zoom.angle(time) / USUAL_VIEW,
        _ => value,
    };
    let held = &mut local.held;
    match number {
        action::ESCAPE => {
            let_go(vm);
            vm.host.local.is_away = true;
            vm.call("EnterLobbyMode", &[]);
        }
        action::SAY => {
            vm.set_global("pref::msgChannel", format!("{value}"));
            screen::say(vm);
        }
        action::CHAT_SIZE => {
            let now = screen::chat_lines(&vm.host);
            vm.host.local.chat.resize(now, value as i32);
        }
        action::CHAT_PAGE => {
            let lines = screen::chat_lines(&vm.host) as usize;
            vm.host.local.chat.turn_page(value < 0., lines);
        }
        action::MENU_PAGE if value == 1. => {
            let name = ["scoresOn", "scoresOff"][usize::from(local.shows_scores)];
            local.asked.push((name.into(), Vec::new()));
        }
        _ if !is_playing => {}
        action::YAW => held.turn[0] += value,
        action::PITCH => held.turn[1] += value,
        action::VIEW => {
            local.is_outside = !local.is_outside;
            local.zoom.is_on = false;
        }
        action::ZOOM => {
            let zoom = &mut local.zoom;
            zoom.is_on = value != 0. && !local.is_outside;
            zoom.from = None;
        }
        action::NEXT_ZOOM => local.zoom.next(value <= 0., time),
        action::FIRE | action::HOLD_FIRE => {
            held.fire = number == action::FIRE;
            let is_down = held.fire;
            let own = local.client.filter(|_| !vm.host.is_mirror);
            if let Some(id) = own.filter(|id| client::watches(&vm.host, *id)) {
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
    if !is_there {
        return false;
    }
    let shows_cursor = vm.host.screens.shows_cursor;
    let is_for_page = match event.kind {
        Kind::Motion => shows_cursor && event.code == 0,
        Kind::Button | Kind::Wheel => shows_cursor,
        Kind::Text => true,
        Kind::Key => event.down != 0 && screen::is_typing(&vm.host),
        _ => false,
    };
    if is_for_page {
        screen::event(vm, event);
    } else if !takes_key(vm, event) {
        keys::event(vm, event);
    }
    true
}
/// Give a key to an open menu.
fn takes_key(vm: &mut Vm<World>, event: &Event) -> bool {
    if event.kind != Kind::Key || event.down == 0 {
        return false;
    }
    let mut letters = event.name.chars();
    match (letters.next(), letters.next()) {
        _ if event.name == "escape" => chat::escape(vm),
        (Some(letter), None) => {
            let is_large = event.modifiers & SHIFT != 0;
            chat::press(
                vm,
                if is_large {
                    letter.to_ascii_uppercase()
                } else {
                    letter
                },
            )
        }
        _ => false,
    }
}

/// Tell the server what the keys want in the next tick.
pub(super) fn steer(vm: &mut Vm<World>) {
    if let Some(client) = vm.host.local.client {
        let wish = wish(&mut vm.host.local);
        client::steer(vm, client, wish);
    }
}
/// What the keys want in the next tick.
pub(super) fn wish(local: &mut Local) -> Move {
    let held = &mut local.held;
    let [up, down, left, right] = held.turning;
    let turn = std::mem::take(&mut held.turn);
    Move {
        way: [held.right - held.left, held.ahead - held.back],
        turn: [turn[0] + left - right, turn[1] + up - down],
        jet: held.jet,
        jump: std::mem::take(&mut held.jump),
        crouch: held.crouch,
        fire: held.fire,
    }
}
/// Calls to the server that wait.
pub(super) fn asked(local: &mut Local) -> Asked {
    std::mem::take(&mut local.asked)
}
/// Degrees that the player sees from side to side.
pub(super) fn wide(local: &Local) -> f32 {
    local.zoom.angle(local.time)
}
/// What the player steers, and how far it is turned to the left and up.
pub(super) fn direction(world: &World) -> Option<(u32, [f32; 2])> {
    let id = world.local.steered(world)?;
    let base = world.base(id)?;
    let up = base.body.as_ref().map(|body| body.pitch());
    Some((id, [base.rotation[2], up.unwrap_or(base.rotation[0])]))
}
/// In a recording no mouse shows what comes before the next tick. So the view
/// goes from the last direction to the present one.
pub(super) fn turn_smoothly(world: &mut World, before: Option<(u32, [f32; 2])>, part: f32) {
    let turn = match (before, direction(world)) {
        (Some((old, from)), Some((id, to))) if old == id => std::array::from_fn(|i| {
            let way = (from[i] - to[i] + PI).rem_euclid(TAU) - PI;
            way * (1. - part)
        }),
        _ => [0.; 2],
    };
    world.local.held.turn = turn;
}
/// What the player sees. `place` knows better where things are between
/// two ticks.
pub(super) fn eye(world: &World, place: impl Fn(u32) -> Option<Transform>) -> Option<Aim> {
    let wide = (wide(&world.local) * 0.5).to_radians().tan();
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
        return Some(Aim {
            eye: feet,
            wide,
            inside: None,
        });
    };
    feet.rotation = matrix::multiply(matrix::from_euler([0., 0., left]), feet.rotation);
    let mut eye = body.eye(feet, up);
    if world.local.is_outside {
        eye = ray::behind(world, eye, BEHIND, id);
    }
    let inside = (!world.local.is_outside).then_some(id);
    Some(Aim { eye, wide, inside })
}
/// Pass on what the player and the server have for each other.
pub(super) fn step(vm: &mut Vm<World>) {
    if std::mem::take(&mut vm.host.local.connects) {
        arrive(vm);
    }
    hear(vm);
    screen::servers::tick(vm);
    let Some(id) = vm.host.local.client else {
        return;
    };
    vm.host.local.time += f64::from(TICK);
    vm.host.local.timer += f64::from(TICK);
    for (name, args) in asked(&mut vm.host.local) {
        // A recording doesn't answer.
        if !vm.host.is_mirror {
            client::remote(vm, id, &name, &args);
        }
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
    for (kind, sender, text) in messages {
        chat::receive(vm, sender, kind, text);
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
    let id = client::arrive(vm, person, HERE);
    begin(vm, id);
    // The data blocks are here already.
    vm.call("dataGotBlock", &["".into(), "1".into()]);
    vm.call("dataFinished", &[]);
}
/// The server is ready to show its objects, and all of them are here.
pub(super) fn got_objects(vm: &mut Vm<World>) {
    vm.host.local.has_objects = true;
    vm.call("onClientGhostAlwaysDone", &[]);
}
/// The scores are a dialog over the page.
const SCORES: &str = r#"GuiPushDialog(MainWindow, "gui\\score.gui");"#;
/// Open the page that the server wants.
fn show_page(vm: &mut Vm<World>, id: u32) {
    let client = vm.host.server.client_by_id(id);
    let wanted = client.map(|client| (client.screen, client.shows_scores));
    let Some((wanted, shows_scores)) = wanted else {
        return;
    };
    let local = &mut vm.host.local;
    if local.is_away {
        return;
    }
    if local.page == Some(wanted) {
        if local.shows_scores != shows_scores {
            local.shows_scores = shows_scores;
            let is_page = shows_scores || wanted != PLAY;
            vm.eval_text(if shows_scores {
                SCORES
            } else {
                "GuiPopDialog(MainWindow);"
            });
            vm.host.screens.shows_cursor = is_page;
        }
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
    // The page takes all dialogs away.
    local.shows_scores = false;
    let_go(vm);
    vm.eval_text(script);
}
