//! Keys and mouse. Scripts bind them to functions, and those functions set the
//! `$mv` variables that become the player's next move.
use super::{
    methods::{add_rows, this, Row},
    Sim,
};
use crate::engine::{
    keys,
    vm::{number::to_float, to_bytes, Level, Objects, Value, Vm},
};
use std::{collections::HashMap, f32::consts::TAU, rc::Rc};

/// Its bindings come before those of any other map.
pub(super) const GLOBAL: &str = "GlobalActionMap";

/// What the player asks for in one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Move {
    /// Right, forward and up, from -1 to 1.
    pub axes: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    pub triggers: [bool; 6],
    /// Turn the head only.
    pub free_look: bool,
}

#[derive(Clone, Debug)]
enum Command {
    /// Called with how far the key or axis moved.
    Function(Rc<str>),
    /// Code for pressing and for releasing.
    Code { press: Rc<str>, release: Rc<str> },
}
#[derive(Clone, Debug)]
struct Binding {
    /// Lower case, such as `keyboard` and `shift w`.
    device: Rc<str>,
    action: Rc<str>,
    inverted: bool,
    /// Nothing happens between these.
    dead_zone: [f32; 2],
    scale: f32,
    command: Command,
}
impl Binding {
    fn calls(&self, function: &str) -> bool {
        matches!(&self.command, Command::Function(name) if name.eq_ignore_ascii_case(function))
    }
}
#[derive(Default)]
pub(super) struct Input {
    maps: HashMap<u32, Vec<Binding>>,
    /// The map a script pushed last comes last.
    active: Vec<u32>,
    /// What each held key will do on release.
    held: HashMap<(Rc<str>, Rc<str>), Binding>,
    trigger_counts: [u32; 6],
}
impl Input {
    pub(super) fn forget(&mut self, map: u32) {
        self.maps.remove(&map);
        self.active.retain(|id| *id != map);
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

/// `mouse0` and `mouse` are the same device.
fn device(name: &str) -> Rc<str> {
    let name = name.to_ascii_lowercase();
    name.trim_end_matches(|c: char| c.is_ascii_digit()).into()
}
fn number(vm: &Vm<Sim>, name: &str) -> f32 {
    to_float(&vm.global(name)) as f32
}

impl Vm<Sim> {
    /// Whether a key works everywhere, even while someone types.
    pub fn is_global(&self, device: &str, action: &str) -> bool {
        let map = self.host.find(GLOBAL);
        map.is_some_and(|map| find(self, map, device, action).is_some())
    }
    /// A key went down (1) or up (0), or an axis moved. Returns false if no
    /// binding wants it.
    pub fn input(&mut self, device_name: &str, action: &str, value: f32) -> bool {
        let device = device(device_name);
        let action: Rc<str> = keys::spelling(action).into();
        let key = (device.clone(), action.clone());
        let axis = action.ends_with("axis");
        // A release goes where the press went, whatever is bound by now.
        let binding = if !axis && value == 0. {
            self.host.input.held.remove(&key)
        } else {
            let input = &self.host.input;
            let global = self.host.find(GLOBAL);
            let wanted = |b: &&Binding| b.device == device && b.action == action;
            // While a recording plays, the keys of a player do nothing.
            let only = super::methods::truth(&self.global("globalActionMapOnly"));
            let active = input.active.iter().rev().filter(|_| !only);
            let order = global.iter().chain(active);
            let mut maps = order.filter_map(|id| input.maps.get(id));
            maps.find_map(|map| map.iter().find(wanted)).cloned()
        };
        let Some(binding) = binding else { return false };
        if !axis && value != 0. {
            self.host.input.held.insert(key, binding.clone());
        }
        match &binding.command {
            Command::Function(name) => {
                let [low, high] = binding.dead_zone;
                let quiet = low < high && (low..=high).contains(&value);
                let value = if quiet { 0. } else { value * binding.scale };
                let value = if binding.inverted { -value } else { value };
                let value = Value::from(f64::from(value)).into_text();
                self.call(name, &[value]);
            }
            Command::Code { press, release } => {
                let code = if value != 0. { press } else { release }.clone();
                self.eval_text(&code);
            }
        }
        true
    }

    /// Turn the `$mv` variables into a move.
    pub(super) fn next_move(&mut self) -> Move {
        let n = |name: &str| number(self, name);
        // Moves cross the network in sixteenths and in 1/65536 turns.
        let axis = |plus: &str, minus: &str| {
            let push = (n(plus) - n(minus)).clamp(-1., 1.);
            (push * 16. + 16.).trunc() / 16. - 1.
        };
        let turn = |total: f32| {
            let steps = (total / TAU * 65536.) as i64;
            f32::from(steps as i16) * TAU / 65536.
        };
        let mut input = Move {
            axes: [
                axis("mvRightAction", "mvLeftAction"),
                axis("mvForwardAction", "mvBackwardAction"),
                axis("mvUpAction", "mvDownAction"),
            ],
            pitch: turn(n("mvPitch") + n("mvPitchUpSpeed") - n("mvPitchDownSpeed")),
            yaw: turn(n("mvYaw") + n("mvYawLeftSpeed") - n("mvYawRightSpeed")),
            triggers: [false; 6],
            free_look: n("mvFreeLook") != 0.,
        };
        self.set_global("mvPitch", 0u32);
        self.set_global("mvYaw", 0u32);
        // Each press and each release adds one, so an odd count means held. A
        // key pressed and released within a tick still counts as pressed.
        for i in 0..input.triggers.len() {
            let count = number(self, &format!("mvTriggerCount{i}")) as u32;
            let last = std::mem::replace(&mut self.host.input.trigger_counts[i], count);
            input.triggers[i] =
                !count.is_multiple_of(2) || (last.is_multiple_of(2) && last != count);
        }
        input
    }
}

fn find<'a>(vm: &'a Vm<Sim>, map: u32, name: &str, action: &str) -> Option<&'a Binding> {
    let (name, action) = (device(name), keys::spelling(action));
    let mut bindings = vm.host.input.maps.get(&map)?.iter();
    bindings.find(|b| b.device == name && *b.action == *action)
}
fn unbind(vm: &mut Vm<Sim>, map: u32, name: &str, action: &str) {
    let (name, action) = (device(name), keys::spelling(action));
    if let Some(bindings) = vm.host.input.maps.get_mut(&map) {
        bindings.retain(|b| b.device != name || *b.action != *action);
    }
}
fn bind(vm: &mut Vm<Sim>, a: &[Rc<str>], command: Command) -> Binding {
    unbind(vm, this(a), &a[1], &a[2]);
    Binding {
        device: device(&a[1]),
        action: keys::spelling(&a[2]).into(),
        inverted: false,
        dead_zone: [0.; 2],
        scale: 1.,
        command,
    }
}
/// A script that makes the same bindings.
fn listing(vm: &Vm<Sim>, map: u32) -> String {
    let name = vm.host.get(map).map(|object| object.name.clone());
    let name = name.unwrap_or_default();
    let mut text = format!("{name}.clearMap();\r\n");
    for b in vm.host.input.maps.get(&map).into_iter().flatten() {
        let start = format!("({}, \"{}\"", b.device, b.action);
        let line = match &b.command {
            Command::Code { press, release } => {
                let [press, release] = [press, release].map(|code| escape(code));
                format!("bindCmd{start}, \"{press}\", \"{release}\");")
            }
            Command::Function(function) => {
                let mut flags = String::new();
                let mut values = String::new();
                if b.dead_zone != [0.; 2] {
                    flags.push('D');
                    values += &format!(", \"{} {}\"", b.dead_zone[0], b.dead_zone[1]);
                }
                if b.scale != 1. {
                    flags.push('S');
                    values += &format!(", {}", b.scale);
                }
                if b.inverted {
                    flags.push('I');
                }
                if !flags.is_empty() {
                    flags = format!(", \"{flags}\"");
                }
                format!("bind{start}{flags}{values}, {function});")
            }
        };
        text += &format!("{name}.{line}\r\n");
    }
    text
}
fn escape(code: &str) -> String {
    let mut text = String::new();
    for c in code.chars() {
        match c {
            '"' | '\\' => text.extend(['\\', c]),
            '\n' => text += "\\n",
            '\t' => text += "\\t",
            _ => text.push(c),
        }
    }
    text
}
fn save(vm: &mut Vm<Sim>, map: u32, path: &str, more: bool) {
    let old = more.then(|| vm.files.read(path).ok()).flatten();
    let mut bytes = old.unwrap_or_else(|| to_bytes("// Tribes 2 Input Map File\r\n"));
    bytes.extend(to_bytes(&listing(vm, map)));
    if let Err(e) = vm.files.write(path, &bytes) {
        vm.print(Level::Error, format!("Unable to write {path}: {e}"));
    }
}
fn add(vm: &mut Vm<Sim>, map: u32, binding: Binding) -> Value {
    vm.host.input.maps.entry(map).or_default().push(binding);
    ().into()
}

const CALLS: &[Row] = &[
    // Device, action, then optional flags with their values, then a function.
    ("ActionMap", "bind", |vm, a| {
        let function = a.last().expect("a function name").clone();
        // A function has one key in each map. The last one counts.
        if let Some(bindings) = vm.host.input.maps.get_mut(&this(a)) {
            bindings.retain(|b| function.is_empty() || !b.calls(&function));
        }
        let mut binding = bind(vm, a, Command::Function(function));
        if a.len() > 4 {
            let flags = a[3].to_ascii_uppercase();
            let mut values = a[4..a.len() - 1].iter();
            if flags.contains('D') {
                let zone = values
                    .next()
                    .map(|text| crate::engine::matrix::numbers(text));
                binding.dead_zone = zone.unwrap_or_default();
            }
            if flags.contains('S') {
                binding.scale = values.next().map_or(1., |text| to_float(text) as f32);
            }
            binding.inverted = flags.contains('I');
        }
        add(vm, this(a), binding)
    }),
    ("ActionMap", "bindCmd", |vm, a| {
        let command = Command::Code {
            press: a[3].clone(),
            release: a[4].clone(),
        };
        let binding = bind(vm, a, command);
        add(vm, this(a), binding)
    }),
    ("ActionMap", "unbind", |vm, a| {
        unbind(vm, this(a), &a[1], &a[2]);
        ().into()
    }),
    ("ActionMap", "clearMap", |vm, a| {
        vm.host.input.maps.remove(&this(a));
        ().into()
    }),
    ("ActionMap", "push", |vm, a| {
        let active = &mut vm.host.input.active;
        active.retain(|id| *id != this(a));
        active.push(this(a));
        ().into()
    }),
    ("ActionMap", "pop", |vm, a| {
        vm.host.input.active.retain(|id| *id != this(a));
        ().into()
    }),
    // Device and action that call this function.
    ("ActionMap", "getBinding", |vm, a| {
        let bindings = vm.host.input.maps.get(&this(a));
        let found = bindings.into_iter().flatten().find(|b| b.calls(&a[1]));
        let pair = found.map(|b| format!("{}\t{}", b.device, b.action));
        pair.unwrap_or_default().into()
    }),
    ("ActionMap", "getCommand", |vm, a| {
        match find(vm, this(a), &a[1], &a[2]).map(|b| &b.command) {
            Some(Command::Function(name)) => name.clone().into(),
            Some(Command::Code { press, .. }) => press.clone().into(),
            None => "".into(),
        }
    }),
    ("ActionMap", "save", |vm, a| {
        let more = a.get(2).is_some_and(|more| super::methods::truth(more));
        match a.get(1).filter(|path| !path.is_empty()) {
            Some(path) => save(vm, this(a), path, more),
            None => {
                let text = listing(vm, this(a));
                vm.print(Level::Info, text);
            }
        }
        ().into()
    }),
    // Only joysticks have those.
    ("ActionMap", "isRelativeAxis", |_, _| false.into()),
    ("ActionMap", "isInverted", |vm, a| {
        let binding = find(vm, this(a), &a[1], &a[2]);
        binding.is_some_and(|b| b.inverted).into()
    }),
    ("ActionMap", "getScale", |vm, a| {
        let binding = find(vm, this(a), &a[1], &a[2]);
        f64::from(binding.map_or(1., |b| b.scale)).into()
    }),
    ("ActionMap", "getDeadZone", |vm, a| {
        let zone = find(vm, this(a), &a[1], &a[2]).map_or([0.; 2], |b| b.dead_zone);
        crate::engine::matrix::print(&zone).into()
    }),
];
