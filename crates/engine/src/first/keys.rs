//! Which keys do what. Scripts bind them in maps: one for the whole match, one
//! for playing and one for the pages of a match.
use super::{functions::number, local, world::World};
use crate::{
    draw::{Event, Kind, ALT, CTRL, SHIFT},
    vm::{Native, Vm},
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
enum Effect {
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
            key.to_ascii_lowercase()
        },
        modifiers: before.iter().map(modifier).fold(0, |all, one| all | one),
    };
    Some((trigger, effect))
}
fn bind(vm: &mut Vm<World>, trigger: Trigger, effect: Effect) {
    let keys = &mut vm.host.local.keys;
    let Some(map) = keys.maps.get_mut(keys.edited) else {
        return;
    };
    map.bindings.retain(|binding| binding.trigger != trigger);
    map.bindings.push(Binding { trigger, effect });
}
fn edit(vm: &mut Vm<World>, name: &Rc<str>, is_new: bool) {
    let keys = &mut vm.host.local.keys;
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
        edit(vm, &a[0], true);
        "True".into()
    }),
    ("editActionMap", 1, 1, |vm, a| {
        edit(vm, &a[0], false);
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
            options.first().map_or(1., |value| number(value))
        };
        bind(vm, trigger, Effect::Action(action, value));
        "True".into()
    }),
    ("bindCommand", 4, usize::MAX, |vm, a| {
        let Some((trigger, [script, ..])) = read(a) else {
            return "False".into();
        };
        bind(vm, trigger, Effect::Script(script.clone()));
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
