//! Which keys do what. Scripts bind them in maps: one for the whole match, one
//! for playing and one for the pages of a match.
use super::{
    functions::{number, text_of},
    local,
    world::World,
};
use crate::{
    draw::{Event, Kind, ALT, CTRL, SHIFT},
    vm::{escape, to_bytes, Level, Native, Vm},
};
use std::{collections::HashSet, rc::Rc};

const EVERYWHERE: &str = "actionMap.sae";
const PLAYING: &str = "playMap.sae";
const PAGES: &str = "pdaMap.sae";

#[derive(Default)]
pub(super) struct Keys {
    maps: Vec<Map>,
    /// The map that scripts change now.
    edited: usize,
    /// Keys that are down, so that repeated ones don't count.
    pub held: HashSet<&'static str>,
}
struct Map {
    name: Rc<str>,
    bindings: Vec<Binding>,
}
struct Binding {
    trigger: Trigger,
    effect: Effect,
}
#[derive(PartialEq)]
struct Trigger {
    moment: Moment,
    is_mouse: bool,
    key: String,
    modifiers: u32,
}
#[derive(Clone, Copy, PartialEq)]
enum Moment {
    Down,
    Up,
    Move,
}
#[derive(Clone)]
pub(super) enum Effect {
    /// The number of an action and its value. Of a mouse axis, how much each
    /// step counts.
    Action(u32, f32),
    Script(Rc<str>),
}
/// The original's names of some keys.
fn usual(name: &str) -> &str {
    match name {
        "pageup" => "prior",
        "pagedown" => "next",
        "return" => "enter",
        "'" => "quote",
        "," => "comma",
        "." => "period",
        "numpadmult" => "numpad*",
        "numpadadd" => "numpad+",
        "numpadminus" => "numpad-",
        "numpaddivide" => "numpad/",
        "numpaddecimal" => "decimal",
        name => name,
    }
}
/// `mouse` and `mouse0` are the same.
fn numbered(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    if name.ends_with(|c: char| c.is_ascii_digit()) {
        name
    } else {
        name + "0"
    }
}
/// What stands before `to` in a binding, and what after it.
fn read(args: &[Rc<str>]) -> Option<(Trigger, &[Rc<str>])> {
    let to = args.iter().position(|arg| arg.eq_ignore_ascii_case("to"))?;
    let (trigger, effect) = (&args[..to], &args[to + 1..]);
    let is_mouse = match &*numbered(trigger.first()?) {
        "mouse0" => true,
        "keyboard0" => false,
        // There are no joysticks yet.
        _ => return None,
    };
    let (key, before) = trigger[1..].split_last()?;
    let moment = match before.first() {
        None => Moment::Move,
        Some(word) if word.eq_ignore_ascii_case("break") => Moment::Up,
        Some(_) => Moment::Down,
    };
    let modifier = |word: &Rc<str>| match &*word.to_ascii_lowercase() {
        "shift" => SHIFT,
        "control" => CTRL,
        "alt" => ALT,
        _ => 0,
    };
    let trigger = Trigger {
        moment,
        is_mouse,
        key: if is_mouse {
            numbered(key)
        } else {
            usual(&key.to_ascii_lowercase()).into()
        },
        modifiers: before.iter().map(modifier).fold(0, |all, one| all | one),
    };
    Some((trigger, effect))
}
impl Trigger {
    fn is_key(&self, key: &Key) -> bool {
        self.moment != Moment::Move
            && self.is_mouse == key.is_mouse
            && self.key == key.name
            && self.modifiers == key.modifiers
    }
}
impl Effect {
    /// Whether it does the same, as far as the settings can tell.
    fn is_like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Action(a, x), Self::Action(b, y)) => a == b && (x - y).abs() < 0.01,
            (Self::Script(a), Self::Script(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        }
    }
}
/// A key or a button of the mouse, with what is held down beside it.
#[derive(PartialEq)]
pub(super) struct Key {
    is_mouse: bool,
    name: String,
    modifiers: u32,
}
impl Key {
    pub fn of_keyboard(name: &str, modifiers: u32) -> Self {
        Self {
            is_mouse: false,
            name: usual(name).into(),
            modifiers: modifiers & (SHIFT | CTRL | ALT),
        }
    }
    pub fn of_mouse(button: u32, modifiers: u32) -> Self {
        Self {
            is_mouse: true,
            name: format!("button{button}"),
            modifiers: modifiers & (SHIFT | CTRL | ALT),
        }
    }
    /// The pictures of the keys beside it, and its own name.
    pub fn label(&self) -> (Vec<&'static str>, String) {
        let pictures = [
            (SHIFT, "I_Shift.BMP"),
            (CTRL, "I_Ctrl.BMP"),
            (ALT, "I_Alt.BMP"),
        ];
        let pictures = pictures.into_iter();
        let pictures = pictures.filter(|(modifier, _)| self.modifiers & modifier != 0);
        let name = match &*self.name {
            "button0" => "L Button".into(),
            "button1" => "R Button".into(),
            "button2" => "C Button".into(),
            name => {
                let (first, rest) = name.split_at(1);
                first.to_ascii_uppercase() + rest
            }
        };
        (pictures.map(|(_, picture)| picture).collect(), name)
    }
}
/// What a key has to do in a map when it goes down and up.
pub(super) struct Wanted {
    pub map: Rc<str>,
    pub down: Option<Effect>,
    pub up: Option<Effect>,
}
fn map_named<'a>(world: &'a World, name: &str) -> Option<&'a Map> {
    let mut maps = world.local.keys.maps.iter();
    maps.find(|map| map.name.eq_ignore_ascii_case(name))
}
/// The first key that does what is wanted.
pub(super) fn key_of(world: &World, wanted: &Wanted) -> Option<Key> {
    let bindings = &map_named(world, &wanted.map)?.bindings;
    let does = |moment: Moment, effect: &Option<Effect>, trigger: &Trigger| {
        let Some(effect) = effect else { return true };
        bindings.iter().any(|binding| {
            let own = &binding.trigger;
            own.moment == moment
                && (own.is_mouse, &own.key, own.modifiers)
                    == (trigger.is_mouse, &trigger.key, trigger.modifiers)
                && binding.effect.is_like(effect)
        })
    };
    let mut triggers = bindings.iter().map(|binding| &binding.trigger);
    let found = triggers.find(|trigger| {
        trigger.moment != Moment::Move
            && does(Moment::Down, &wanted.down, trigger)
            && does(Moment::Up, &wanted.up, trigger)
    })?;
    Some(Key {
        is_mouse: found.is_mouse,
        name: found.key.clone(),
        modifiers: found.modifiers,
    })
}
/// No key does it any more.
pub(super) fn free(world: &mut World, wanted: &Wanted) {
    if let Some(key) = key_of(world, wanted) {
        edit(world, &wanted.map, false);
        let keys = &mut world.local.keys;
        let bindings = &mut keys.maps[keys.edited].bindings;
        bindings.retain(|binding| !binding.trigger.is_key(&key));
    }
}
pub(super) fn set_key(world: &mut World, wanted: &Wanted, key: Key) {
    free(world, wanted);
    edit(world, &wanted.map, false);
    let moments = [(Moment::Down, &wanted.down), (Moment::Up, &wanted.up)];
    for (moment, effect) in moments {
        let trigger = Trigger {
            moment,
            is_mouse: key.is_mouse,
            key: key.name.clone(),
            modifiers: key.modifiers,
        };
        if let Some(effect) = effect.clone() {
            bind(world, trigger, effect);
        }
    }
}
/// Write the maps of the game as a script that binds everything again.
pub(super) fn save(vm: &mut Vm<World>, file: &str) {
    save_maps(vm, file, &[EVERYWHERE, PLAYING, PAGES]);
}
fn save_maps(vm: &mut Vm<World>, file: &str, names: &[&str]) {
    let mut text = String::new();
    for name in names {
        let Some(map) = map_named(&vm.host, name) else {
            vm.print(Level::Warning, format!("Unknown map '{name}'"));
            continue;
        };
        text += &format!("NewActionMap(\"{}\");\r\n", map.name);
        for binding in &map.bindings {
            text += &line(vm, binding);
        }
    }
    if let Err(e) = vm.files.write(file, &to_bytes(&text)) {
        vm.print(Level::Error, format!("Error creating file '{file}': {e}"));
    }
}
fn line(vm: &Vm<World>, Binding { trigger, effect }: &Binding) -> String {
    let device = if trigger.is_mouse {
        "mouse0"
    } else {
        "keyboard0"
    };
    let moment = match trigger.moment {
        Moment::Down => "make, ",
        Moment::Up => "break, ",
        Moment::Move => "",
    };
    let modifiers = [(SHIFT, "shift, "), (CTRL, "control, "), (ALT, "alt, ")];
    let modifiers = modifiers.into_iter();
    let modifiers = modifiers.filter(|(modifier, _)| trigger.modifiers & modifier != 0);
    let modifiers: String = modifiers.map(|(_, name)| name).collect();
    let key = match trigger.key.as_str() {
        key if key.len() == 1 => format!("\"{}\"", escape(key)),
        key => key.into(),
    };
    let start = format!("({device}, {moment}{modifiers}{key}, TO, ");
    match effect {
        Effect::Script(script) => format!("bindCommand{start}\"{}\");\r\n", escape(script)),
        Effect::Action(action, value) => {
            let name = vm.name_of_number(*action);
            let action = name.unwrap_or_else(|| action.to_string());
            let value = match trigger.moment {
                Moment::Move if *value < 0. => format!("Flip, Scale, {:.6}", -value),
                Moment::Move => format!("Scale, {value:.6}"),
                _ => format!("{value:.6}"),
            };
            format!("bindAction{start}{action}, {value});\r\n")
        }
    }
}
/// How the mouse turns the player, along one of its axes.
fn mouse(world: &World, map: &str, axis: &str) -> f32 {
    let bindings = map_named(world, map).map(|map| &map.bindings);
    let mut bindings = bindings.into_iter().flatten();
    let found = bindings.find(|binding| {
        let trigger = &binding.trigger;
        trigger.moment == Moment::Move && trigger.is_mouse && trigger.key == axis
    });
    match found.map(|binding| &binding.effect) {
        Some(Effect::Action(_, scale)) => *scale,
        _ => 0.,
    }
}
pub(super) const CLIENT: &[(&str, usize, usize, Native<World>)] = &[
    ("getMouseSensitivity", 1, 1, |vm, a| {
        let scale = mouse(&vm.host, &a[0], "xaxis0").abs();
        format!("{scale:.6}").into()
    }),
    // The program calls what scripts write as `Flip` the usual way.
    ("getMouseXAxisFlip", 1, 1, |vm, a| {
        text_of(mouse(&vm.host, &a[0], "xaxis0") > 0.)
    }),
    ("getMouseYAxisFlip", 1, 1, |vm, a| {
        text_of(mouse(&vm.host, &a[0], "yaxis0") > 0.)
    }),
];
fn bind(world: &mut World, trigger: Trigger, effect: Effect) {
    let keys = &mut world.local.keys;
    let Some(map) = keys.maps.get_mut(keys.edited) else {
        return;
    };
    map.bindings.retain(|binding| binding.trigger != trigger);
    map.bindings.push(Binding { trigger, effect });
}
fn edit(world: &mut World, name: &Rc<str>, is_new: bool) {
    let keys = &mut world.local.keys;
    let mut maps = keys.maps.iter();
    let known = maps.position(|map| map.name.eq_ignore_ascii_case(name));
    keys.edited = known.unwrap_or(keys.maps.len());
    if known.is_none() {
        keys.maps.push(Map {
            name: name.clone(),
            bindings: Vec::new(),
        });
    } else if is_new {
        keys.maps[keys.edited].bindings.clear();
    }
}
pub(super) const TABLE: &[(&str, usize, usize, Native<World>)] = &[
    ("newActionMap", 1, 1, |vm, a| {
        edit(&mut vm.host, &a[0], true);
        "True".into()
    }),
    ("editActionMap", 1, 1, |vm, a| {
        edit(&mut vm.host, &a[0], false);
        "True".into()
    }),
    ("saveActionMap", 2, usize::MAX, |vm, a| {
        let names: Vec<_> = a[1..].iter().map(|name| &**name).collect();
        save_maps(vm, &a[0], &names);
        "True".into()
    }),
    ("bindAction", 4, usize::MAX, |vm, a| {
        let Some((trigger, [action, options @ ..])) = read(a) else {
            return "False".into();
        };
        let named = vm.number_named(action);
        let action = named.unwrap_or_else(|| crate::vm::number::to_int(action));
        let value = if trigger.moment == Moment::Move {
            let is = |name: &str| options.iter().position(|o| o.eq_ignore_ascii_case(name));
            let scale = is("scale").and_then(|at| options.get(at + 1));
            let scale = scale.map_or(1., |scale| number(scale));
            if is("flip").is_some() {
                -scale
            } else {
                scale
            }
        } else {
            options.first().map_or(0., |value| number(value))
        };
        bind(&mut vm.host, trigger, Effect::Action(action, value));
        "True".into()
    }),
    ("bindCommand", 4, usize::MAX, |vm, a| {
        let Some((trigger, [script, ..])) = read(a) else {
            return "False".into();
        };
        bind(&mut vm.host, trigger, Effect::Script(script.clone()));
        "True".into()
    }),
];

/// Do what a key or the mouse is bound to in a match.
pub(super) fn event(vm: &mut Vm<World>, event: &Event) {
    let is_down = event.down != 0;
    let keys = &mut vm.host.local.keys;
    match event.kind {
        Kind::Key => {
            let is_new = if is_down {
                keys.held.insert(event.name)
            } else {
                keys.held.remove(event.name)
            };
            if is_new {
                press(vm, false, usual(event.name), event.modifiers, is_down);
            }
        }
        Kind::Button => {
            let name = format!("button{}", event.code);
            press(vm, true, &name, event.modifiers, is_down);
        }
        Kind::Motion if event.code == 1 => {
            for (axis, way) in [("xaxis0", event.x), ("yaxis0", event.y)] {
                let wanted = |trigger: &Trigger| {
                    trigger.moment == Moment::Move && trigger.is_mouse && trigger.key == axis
                };
                if let Some(Effect::Action(action, scale)) = find(vm, wanted) {
                    local::act(vm, action, way * scale);
                }
            }
        }
        // Another window has the keys now.
        Kind::Focus => local::let_go(vm),
        _ => {}
    }
}
fn find(vm: &Vm<World>, is_wanted: impl Fn(&Trigger) -> bool) -> Option<Effect> {
    let local = &vm.host.local;
    let first = if local.is_playing() { PLAYING } else { PAGES };
    [first, EVERYWHERE].into_iter().find_map(|name| {
        let mut maps = local.keys.maps.iter();
        let map = maps.find(|map| map.name.eq_ignore_ascii_case(name))?;
        let mut bindings = map.bindings.iter();
        let found = bindings.find(|binding| is_wanted(&binding.trigger));
        found.map(|binding| binding.effect.clone())
    })
}
fn press(vm: &mut Vm<World>, is_mouse: bool, key: &str, modifiers: u32, is_down: bool) {
    let moment = if is_down { Moment::Down } else { Moment::Up };
    let with = |modifiers: u32| {
        move |trigger: &Trigger| {
            trigger.moment == moment
                && trigger.is_mouse == is_mouse
                && trigger.key == key
                && trigger.modifiers == modifiers
        }
    };
    let modifiers = modifiers & (SHIFT | CTRL | ALT);
    // Nobody stops walking because of another key.
    let effect = find(vm, with(modifiers)).or_else(|| find(vm, with(0)));
    match effect {
        Some(Effect::Action(action, value)) => local::act(vm, action, value),
        Some(Effect::Script(script)) => {
            vm.eval_text(&script);
        }
        None => {}
    }
}
