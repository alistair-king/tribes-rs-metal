//! Functions for scripts of the first game that don't belong to one kind of
//! object: groups, texts, vectors, files and time.
use super::{
    base, bots, client, command, inventory, moving, observer, sounds, turrets, vehicles,
    world::{self, World, MANAGER},
};
use crate::{
    matrix::{self, Vector},
    vm::{
        number::{to_float, to_int, truncate},
        Creation, Level, Native, Objects, Value, Vm,
    },
};
use std::rc::Rc;

/// What most functions return when they fail.
pub(super) const FAILED: &str = "-1";
/// The bits that scripts use to search for objects.
const MASKS: [(&str, u32); 8] = [
    ("SimTerrain", 1 << 1),
    ("InteriorShape", 1 << 2),
    ("Player", 1 << 7),
    ("Item", 1 << 21),
    ("Moveable", 1 << 22),
    ("StaticShape", 1 << 23),
    ("Mine", 1 << 26),
    ("Flier", 1 << 29),
];
/// Screens, keys and sounds of a player's program. A server has none.
const ONLY_FOR_PLAYERS: [&str; 18] = [
    "Interior::setLightTime",
    "Client::limitCommandBandwidth",
    "setMaterialProperty",
    "addCMCommand",
    "bind",
    "newActionMap",
    "bindAction",
    "bindCommand",
    "cursorOn",
    "setCursor",
    "GuiLoadContentCtrl",
    "storeObject",
    "BanList::export",
    "Control::getVisible",
    "Control::setVisible",
    "renderCanvas",
    "purgeResources",
    "focusClient",
];

type Row = (&'static str, usize, usize, Native<World>);

pub(super) fn register(vm: &mut Vm<World>) {
    for name in ONLY_FOR_PLAYERS {
        let (class, name) = name.rsplit_once("::").unwrap_or(("", name));
        vm.register(class, name, 0, usize::MAX, |_, _| ().into());
    }
    let tables = [
        ("", TABLE),
        ("", client::TABLE),
        ("", command::TABLE),
        ("Client", client::CLIENT),
        ("Observer", observer::TABLE),
        ("Team", client::TEAM),
        ("GameBase", base::TABLE),
        ("", sounds::TABLE),
        ("GameBase", sounds::BASE),
        ("Turret", turrets::TABLE),
        ("Vehicle", vehicles::TABLE),
        ("Player", inventory::PLAYER),
        ("Item", inventory::ITEM),
        ("AI", bots::TABLE),
        ("Moveable", moving::TABLE),
        ("Group", GROUP),
        ("String", STRING),
        ("Vector", VECTOR),
        ("File", FILE),
        ("Object", OBJECT),
    ];
    for (class, table) in tables {
        for &(name, min, max, run) in table {
            vm.register(class, name, min, max, run);
        }
    }
}

pub(super) fn text_of(is_true: bool) -> Value {
    if is_true { "True" } else { "False" }.into()
}
pub(super) fn truth(text: &str) -> bool {
    world::is_true(text)
}
pub(super) fn number(text: &str) -> f32 {
    to_float(text) as f32
}
pub(super) fn id_text(id: u32) -> Rc<str> {
    id.to_string().into()
}
fn vector(text: &str) -> Vector {
    matrix::numbers(text)
}

const TABLE: &[Row] = &[
    ("newObject", 2, usize::MAX, |vm, a| {
        new_object(vm, &a[0], &a[1], &a[2..]).unwrap_or(0).into()
    }),
    // Only the first object that exists goes, as in the original.
    ("deleteObject", 1, usize::MAX, |vm, a| {
        for name in a {
            if let Some(id) = vm.host.object(name) {
                world::delete(vm, id);
                return "True".into();
            }
            let text = format!("deleteObject: Object \"{name}\" doesn't exist");
            vm.print(Level::Warning, text);
        }
        "False".into()
    }),
    ("isObject", 1, usize::MAX, |vm, a| {
        text_of(a.iter().all(|name| vm.host.object(name).is_some()))
    }),
    ("nameToID", 1, 1, |vm, a| {
        vm.host.object(&a[0]).map_or(FAILED.into(), Value::from)
    }),
    ("addToSet", 1, usize::MAX, |vm, a| {
        let set = vm.host.object(&a[0]).filter(|set| vm.host.is_set(*set));
        let Some(set) = set else {
            let text = format!("addToSet: Set \"{}\" does not exist", a[0]);
            vm.print(Level::Warning, text);
            return "False".into();
        };
        let mut all_known = true;
        for name in &a[1..] {
            match vm.host.object(name) {
                Some(id) => vm.host.put(id, Some(set)),
                None => all_known = false,
            }
        }
        text_of(all_known)
    }),
    ("removeFromSet", 2, 2, |vm, a| {
        let set = vm.host.object(&a[0]).filter(|set| vm.host.is_set(*set));
        let (Some(set), Some(id)) = (set, vm.host.object(&a[1])) else {
            return "False".into();
        };
        vm.host.take(id, Some(set));
        if vm.host.group(id) == Some(set) {
            vm.host.put(id, None);
        }
        "True".into()
    }),
    ("setInstantGroup", 1, 1, |vm, a| {
        vm.host.instant = vm.host.object(&a[0]);
        ().into()
    }),
    ("getGroup", 1, 1, |vm, a| {
        let id = vm.host.object(&a[0]);
        id.map_or("False".into(), |id| {
            vm.host.group(id).unwrap_or(MANAGER).into()
        })
    }),
    ("getObjectType", 1, 1, |vm, a| {
        let id = vm.host.object(&a[0]);
        id.map_or("False".into(), |id| vm.host.class(id).into())
    }),
    // Only for how a shield looks.
    ("findPointOnSphere", 4, 4, |_, a| a[2].clone().into()),
    ("containerBoxFillSet", 6, 7, |vm, a| {
        let set = vm.host.object(&a[0]).filter(|set| vm.host.is_set(*set));
        let Some(set) = set else {
            return "False".into();
        };
        let mask = truncate(to_float(&a[1]));
        let half: Vector = std::array::from_fn(|i| number(&a[3 + i]) * 0.5);
        let middle = vector(&a[2]);
        let mut low: Vector = std::array::from_fn(|i| middle[i] - half[i]);
        let high = matrix::add(middle, half);
        // Scripts can ask for the upper half only.
        if a.get(6).is_some_and(|only_above| to_int(only_above) == 1) {
            low[2] = middle[2];
        }
        let wanted = MASKS.iter().filter(|(_, bit)| mask & bit != 0);
        let classes: Vec<_> = wanted.map(|(class, _)| *class).collect();
        let inside = |id: &u32| {
            let [from, to] = vm.host.bounds(*id);
            (0..3).all(|i| from[i] <= high[i] && to[i] >= low[i])
        };
        let found: Vec<_> = vm.host.all(&classes).filter(inside).collect();
        for id in &found {
            vm.host.put(*id, Some(set));
        }
        found.len().into()
    }),
    ("getBoxCenter", 1, 1, |vm, a| {
        let id = vm.host.object(&a[0]);
        let [low, high] = id.map_or([[0.; 3]; 2], |id| vm.host.bounds(id));
        let middle: Vector = std::array::from_fn(|i| (low[i] + high[i]) * 0.5);
        matrix::print(&middle).into()
    }),
    // Texts and numbers.
    ("getWord", 2, 2, |_, a| {
        let mut words = a[0].split(' ').filter(|word| !word.is_empty());
        let word = usize::try_from(to_int(&a[1]) as i32)
            .ok()
            .and_then(|i| words.nth(i));
        word.unwrap_or(FAILED).into()
    }),
    ("sprintf", 1, 10, |_, a| {
        let mut text = a[0].to_string();
        for (i, value) in a.iter().enumerate().skip(1) {
            text = text.replace(&format!("%{i}"), value);
        }
        text.into()
    }),
    ("strcat", 1, usize::MAX, |_, a| a.concat().into()),
    ("escapeString", 1, 1, |_, a| {
        a[0].replace('\\', "\\\\").replace('"', "\\\"").into()
    }),
    ("floor", 1, 1, |_, a| to_float(&a[0]).floor().into()),
    ("sqrt", 1, 1, |_, a| to_float(&a[0]).sqrt().into()),
    ("getRandom", 0, 0, |vm, _| {
        (f64::from(vm.next_random()) / f64::from(i32::MAX)).into()
    }),
    ("dbecho", 1, usize::MAX, |vm, a| {
        let level = to_int(&vm.global("Console::printLevel"));
        if to_int(&a[0]) <= level {
            vm.print(Level::Info, a[1..].concat());
        }
        ().into()
    }),
    // The lines of the console stay.
    ("cls", 0, 0, |_, _| ().into()),
    ("version", 0, 0, |_, _| "1.11".into()),
    // Time.
    ("getSimTime", 0, 0, |vm, _| {
        Value::from(vm.host.server.time as f32)
    }),
    ("getIntegerTime", 1, 1, |vm, _| {
        // Whole seconds and the rest in parts of 32.
        let ticks = (vm.host.server.time * 32.) as u32;
        format!("{}.{}", ticks >> 5, ticks & 31).into()
    }),
    ("schedule", 2, 3, |vm, a| {
        let target = match a.get(2) {
            Some(object) => vm.host.find(object),
            None => vm.host.object("ConsoleScheduler"),
        };
        let Some(target) = target else {
            return "False".into();
        };
        let time = vm.host.server.schedule(&a[0], number(&a[1]), target);
        (time as i32).into()
    }),
];
const GROUP: &[Row] = &[
    ("objectCount", 1, 1, |vm, a| {
        match vm.host.object(&a[0]).filter(|set| vm.host.is_set(*set)) {
            Some(set) => vm.host.members(Some(set)).len().into(),
            None => ().into(),
        }
    }),
    ("getObject", 2, 2, |vm, a| {
        let set = vm.host.object(&a[0]).filter(|set| vm.host.is_set(*set));
        let place = usize::try_from(to_int(&a[1]) as i32).ok();
        let member = set.zip(place);
        let member = member.and_then(|(set, i)| vm.host.members(Some(set)).get(i));
        member.map_or(FAILED.into(), |id| (*id).into())
    }),
    ("iterateRecursive", 2, usize::MAX, |vm, a| {
        if let Some(set) = vm.host.object(&a[0]).filter(|set| vm.host.is_set(*set)) {
            iterate(vm, set, &a[1], &a[2..]);
        }
        "0".into()
    }),
];
const OBJECT: &[Row] = &[("getName", 1, 1, |vm, a| {
    let id = vm.host.object(&a[0]);
    id.map_or("".into(), |id| vm.host.name(id)).into()
})];
const STRING: &[Row] = &[
    ("Compare", 2, 2, |_, a| order(&a[0], &a[1])),
    ("ICompare", 2, 2, |_, a| {
        order(&a[0].to_ascii_lowercase(), &a[1].to_ascii_lowercase())
    }),
    ("NCompare", 3, 3, |_, a| {
        let count = to_int(&a[2]) as usize;
        let part = |text: &str| text.chars().take(count).collect::<String>();
        order(&part(&a[0]), &part(&a[1]))
    }),
    ("empty", 1, 1, |_, a| text_of(a[0].trim().is_empty())),
    ("findSubStr", 2, 2, |_, a| {
        let place = a[0].find(&*a[1]);
        let place = place.map(|byte| a[0][..byte].chars().count() as i32);
        place.unwrap_or(-1).into()
    }),
    ("getSubStr", 3, 3, |_, a| {
        let [start, count] = [1, 2].map(|i| to_int(&a[i]) as usize);
        let part = a[0].chars().skip(start).take(count);
        part.collect::<String>().into()
    }),
    ("convertSpaces", 1, 1, |_, a| a[0].replace(' ', "_").into()),
];
fn order(a: &str, b: &str) -> Value {
    (a.cmp(b) as i32).into()
}
const VECTOR: &[Row] = &[
    ("add", 2, 2, |_, a| {
        print(matrix::add(vector(&a[0]), vector(&a[1])))
    }),
    ("sub", 2, 2, |_, a| {
        let [a, b] = [0, 1].map(|i| vector(&a[i]));
        print(std::array::from_fn(|i| a[i] - b[i]))
    }),
    ("neg", 1, 1, |_, a| print(vector(&a[0]).map(|n| -n))),
    ("dot", 2, 2, |_, a| dot(vector(&a[0]), vector(&a[1])).into()),
    ("getDistance", 2, 2, |_, a| {
        let [a, b] = [0, 1].map(|i| vector(&a[i]));
        length(std::array::from_fn(|i| a[i] - b[i])).into()
    }),
    ("normalize", 1, 1, |_, a| {
        let v = vector(&a[0]);
        print(v.map(|n| n / length(v)))
    }),
    // A direction from angles. The numbers after it are its length and how far
    // up it starts.
    ("getFromRot", 1, 3, |_, a| {
        let long = a.get(1).map_or(1., |text| number(text));
        let up = a.get(2).map_or(0., |text| number(text));
        let turn = matrix::from_euler(vector(&a[0]));
        print(matrix::apply(turn, [0., long, up]))
    }),
    // The angles of something that points this way.
    ("getRotation", 1, 1, |_, a| {
        let [x, y, z] = vector(&a[0]);
        if x + y == 0. {
            let tilt = if z >= 0. { 0. } else { std::f32::consts::PI };
            return print([tilt, 0., 0.]);
        }
        let flat = (x * x + y * y).sqrt();
        print([-flat.atan2(z), 0., -x.atan2(y)])
    }),
];
fn print(v: Vector) -> Value {
    matrix::print(&v).into()
}
fn dot(a: Vector, b: Vector) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn length(v: Vector) -> f32 {
    dot(v, v).sqrt()
}
const FILE: &[Row] = &[
    ("findFirst", 1, 1, |vm, a| {
        vm.files.find_first(&a[0]).unwrap_or_default().into()
    }),
    ("findNext", 1, 1, |vm, _| {
        vm.files.find_next().unwrap_or_default().into()
    }),
    ("getBase", 1, 1, |_, a| {
        let name = file_name(&a[0]);
        name.rsplit_once('.').map_or(name, |(base, _)| base).into()
    }),
];
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}

/// An object from a script goes to the top. Its first argument is the data
/// block, or the file of a volume.
fn new_object(vm: &mut Vm<World>, name: &str, class: &str, args: &[Rc<str>]) -> Option<u32> {
    let request = Creation {
        class,
        name,
        parent: None,
        args,
        datablock: false,
    };
    let id = World::create(vm, &request)?;
    let is_volume = vm.host.is_a(id, "SimVolume");
    let fields: &[&str] = match () {
        _ if is_volume => &["filename"],
        _ if vm.host.is_a(id, "ChatMenu") => &["title"],
        _ if vm.host.is_item(id) => &["datablock", "count", "rotates"],
        _ => &["datablock", "destroyable"],
    };
    if fields.len() == 1 || vm.host.base(id).is_some() {
        for (field, value) in fields.iter().zip(args) {
            World::set_field(vm, id, field, "", value);
        }
    }
    let instant = vm.host.instant.take();
    let is_there = World::add(vm, id, None);
    vm.host.instant = instant;
    is_there.then_some(id)
}
fn iterate(vm: &mut Vm<World>, set: u32, function: &str, args: &[Rc<str>]) {
    for member in vm.host.members(Some(set)).to_vec() {
        let mut all = vec![id_text(member)];
        all.extend_from_slice(args);
        let (class, name) = function.rsplit_once("::").unwrap_or(("", function));
        vm.call_in(class, name, &all);
        if vm.host.is_set(member) {
            iterate(vm, member, function, args);
        }
    }
}
