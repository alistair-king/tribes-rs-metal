//! Engine calls that only involve objects, groups, time and files.
use super::{space, Event, Sim, DATABLOCKS, ROOT};
use crate::engine::matrix::{self, Transform};
use crate::engine::vm::{
    from_bytes,
    number::{to_float, to_int},
    to_bytes, Level, Native, Objects, Value, Vm,
};
use std::rc::Rc;

/// Class, name and code. Argument counts come from the original.
pub(super) type Row = (&'static str, &'static str, Native<Sim>);

pub(super) fn register(vm: &mut Vm<Sim>) {
    for table in [OBJECTS, SETS, SCENE, TIME, FILES] {
        add_rows(vm, table);
    }
}
pub(super) fn add_rows(vm: &mut Vm<Sim>, rows: &[Row]) {
    for &(class, name, run) in rows {
        let counts = vm.host.calls.arguments(class, name);
        let Some((min, max)) = counts else {
            panic!("the original has no {class}::{name}");
        };
        vm.register(class, name, min, max, run);
    }
}

/// A yes or no argument.
pub(super) fn truth(text: &str) -> bool {
    text.eq_ignore_ascii_case("true") || to_float(text) != 0.
}
/// The object a method was called on.
pub(super) fn this(args: &[Rc<str>]) -> u32 {
    to_int(&args[0])
}
pub(super) fn id_or_none(id: Option<u32>) -> Value {
    id.map_or(Value::from(-1), Value::from)
}

const OBJECTS: &[Row] = &[
    ("SimObject", "getId", |_, a| this(a).into()),
    ("SimObject", "getName", |vm, a| {
        vm.host.objects[&this(a)].name.clone().into()
    }),
    ("SimObject", "setName", |vm, a| {
        vm.host.rename(this(a), &a[1]);
        ().into()
    }),
    ("SimObject", "getClassName", |vm, a| {
        vm.host.class(this(a)).name.clone().into()
    }),
    ("SimObject", "getType", |vm, a| {
        vm.host.type_mask(this(a)).into()
    }),
    ("SimObject", "getGroup", |vm, a| {
        id_or_none(vm.host.objects[&this(a)].group)
    }),
    ("SimObject", "delete", |vm, a| {
        if let (Some(guest), Some(why)) = (vm.guest(this(a)), a.get(1)) {
            guest.why = why.clone();
            guest.farewell = Some(why.clone());
        }
        vm.delete(this(a));
        ().into()
    }),
    ("SimObject", "schedule", |vm, a| {
        // The method runs with the same arguments as a direct call.
        let event = Event {
            target: this(a),
            name: a[2].clone(),
            args: a[3..].to_vec(),
            method: true,
        };
        vm.host.post(delay(&a[1]), event).into()
    }),
    ("", "deleteDataBlocks", |vm, _| {
        if let Some(group) = vm.host.find(DATABLOCKS) {
            let mut members = vm.host.objects[&group].members.clone();
            members.sort_unstable();
            members.into_iter().rev().for_each(|id| vm.delete(id));
        }
        ().into()
    }),
    ("GameBase", "getDataBlock", |vm, a| {
        vm.host.reference(this(a), "dataBlock").unwrap_or(0).into()
    }),
    ("GameBase", "setDataBlock", |vm, a| {
        let data = vm.host.find(&a[1]);
        let data = data.filter(|id| vm.host.is_a(*id, "GameBaseData"));
        if let Some(data) = data {
            vm.set_datablock(this(a), data);
        }
        data.is_some().into()
    }),
];

const SETS: &[Row] = &[
    ("SimSet", "getCount", |vm, a| {
        (vm.host.objects[&this(a)].members.len() as u32).into()
    }),
    ("SimSet", "getObject", |vm, a| {
        let index = to_int(&a[1]) as usize;
        let member = vm.host.objects[&this(a)].members.get(index).copied();
        if member.is_none() {
            vm.print(Level::Error, "Set::getObject index out of range.".into());
        }
        id_or_none(member)
    }),
    ("SimSet", "isMember", |vm, a| {
        let id = vm.host.find(&a[1]);
        let members = &vm.host.objects[&this(a)].members;
        id.is_some_and(|id| members.contains(&id)).into()
    }),
    ("SimSet", "add", |vm, a| {
        each(vm, a, "add", |vm, set, id| {
            vm.host.add_member(set, id);
            vm.regrouped(id, set);
        })
    }),
    ("SimSet", "remove", |vm, a| {
        each(vm, a, "remove", |vm, set, id| {
            vm.host.remove_member(set, id);
            // Everything belongs to some group.
            if vm.host.objects[&id].group.is_none() {
                vm.host.add_member(ROOT, id);
                vm.regrouped(id, ROOT);
            }
        })
    }),
    ("SimSet", "clear", |vm, a| {
        let set = this(a);
        for id in vm.host.objects[&set].members.clone() {
            vm.host.remove_member(set, id);
            if vm.host.objects[&id].group.is_none() {
                vm.host.add_member(ROOT, id);
            }
        }
        ().into()
    }),
    ("SimSet", "bringToFront", |vm, a| {
        reorder(vm, a, |members, id| members.insert(0, id))
    }),
    ("SimSet", "pushToBack", |vm, a| reorder(vm, a, Vec::push)),
];
fn each(vm: &mut Vm<Sim>, a: &[Rc<str>], verb: &str, run: fn(&mut Vm<Sim>, u32, u32)) -> Value {
    for text in &a[1..] {
        match vm.host.find(text) {
            Some(id) => run(vm, this(a), id),
            None => {
                let text = format!("Set::{verb}: Object \"{text}\" doesn't exist");
                vm.print(Level::Error, text);
            }
        }
    }
    ().into()
}
fn reorder(vm: &mut Vm<Sim>, a: &[Rc<str>], place: fn(&mut Vec<u32>, u32)) -> Value {
    if let Some(id) = vm.host.find(&a[1]) {
        let members = &mut vm.host.objects.get_mut(&this(a)).unwrap().members;
        if let Some(i) = members.iter().position(|member| *member == id) {
            members.remove(i);
            place(members, id);
        }
    }
    ().into()
}

/// Positions as scripts use them. Angles are degrees in the `rotation` field
/// and radians in a transform.
const SCENE: &[Row] = &[
    ("SceneObject", "getPosition", |vm, a| {
        vm.host.text(this(a), "position").into()
    }),
    ("SceneObject", "getScale", |vm, a| {
        vm.host.text(this(a), "scale").into()
    }),
    ("SceneObject", "setScale", |vm, a| {
        vm.host.set(this(a), "scale", &a[1]);
        vm.host.moved(this(a));
        ().into()
    }),
    ("SceneObject", "getTransform", |vm, a| {
        let rotation = vm.host.text(this(a), "rotation");
        let (axis, angle) = rotation.rsplit_once(' ').expect("four numbers");
        let angle = to_float(angle).to_radians();
        let angle = Value::from(angle).into_text();
        format!("{} {axis} {angle}", vm.host.text(this(a), "position")).into()
    }),
    ("SceneObject", "setTransform", |vm, a| {
        let id = this(a);
        if a[1].split_ascii_whitespace().count() >= 7 {
            let place = Transform::parse(&a[1]);
            vm.host.set_transform(id, place);
            if vm.host.is_a(id, "Player") {
                let [x, y, _] = space::forward(place.rotation);
                vm.host.shape(id).yaw = x.atan2(y);
                vm.follow(id);
            }
        } else {
            vm.host.set_position(id, matrix::numbers(&a[1]));
        }
        if vm.host.is_a(id, "Item") {
            vm.host.settle_item(id);
        }
        ().into()
    }),
    ("SceneObject", "getForwardVector", |vm, a| {
        let turn = vm.host.transform(this(a)).rotation;
        matrix::print(&space::forward(turn)).into()
    }),
    ("SceneObject", "getObjectBox", |vm, a| {
        let bounds = vm.object_box(this(a));
        matrix::print(bounds.as_flattened()).into()
    }),
    ("SceneObject", "getWorldBox", |vm, a| {
        let bounds = vm.world_box(this(a));
        matrix::print(bounds.as_flattened()).into()
    }),
    ("SceneObject", "getWorldBoxCenter", |vm, a| {
        let bounds = vm.world_box(this(a));
        matrix::print(&space::center(bounds)).into()
    }),
];

fn delay(text: &str) -> u32 {
    to_float(text) as i64 as u32
}
const TIME: &[Row] = &[
    ("", "getSimTime", |vm, _| vm.host.time.into()),
    ("", "getRealTime", |vm, _| {
        (vm.host.started.elapsed().as_millis() as u32).into()
    }),
    ("", "schedule", |vm, a| {
        let target = match vm.host.find(&a[1]) {
            Some(id) => id,
            None if a[1].starts_with('0') => ROOT,
            None => return 0.into(),
        };
        let event = Event {
            target,
            name: a[2].clone(),
            args: a[3..].to_vec(),
            method: false,
        };
        vm.host.post(delay(&a[0]), event).into()
    }),
    ("", "cancel", |vm, a| {
        vm.host.cancel(this(a));
        ().into()
    }),
    ("", "isEventPending", |vm, a| {
        vm.host.due.contains_key(&this(a)).into()
    }),
    ("", "quit", |vm, _| {
        vm.stop_recording();
        vm.host.quit = true;
        ().into()
    }),
];

/// An open `FileObject`. Writing goes to the user folder when it closes.
#[derive(Default)]
pub(super) struct TextFile {
    text: Vec<u8>,
    position: usize,
    save_as: Option<Rc<str>>,
}
const FILES: &[Row] = &[
    ("FileObject", "openForRead", |vm, a| {
        close(vm, this(a));
        let Ok(text) = vm.files.read(&a[1]) else {
            return false.into();
        };
        let file = TextFile {
            text,
            ..Default::default()
        };
        vm.host.files.insert(this(a), file);
        true.into()
    }),
    ("FileObject", "openForWrite", |vm, a| {
        open_for_write(vm, a, false)
    }),
    ("FileObject", "openForAppend", |vm, a| {
        open_for_write(vm, a, true)
    }),
    ("FileObject", "isEOF", |vm, a| {
        let file = vm.host.files.get(&this(a));
        file.is_none_or(|f| f.position >= f.text.len()).into()
    }),
    ("FileObject", "readLine", |vm, a| {
        let Some(file) = vm.host.files.get_mut(&this(a)) else {
            return ().into();
        };
        let rest = &file.text[file.position..];
        let end = rest.iter().position(|c| *c == b'\n');
        let line = &rest[..end.unwrap_or(rest.len())];
        file.position += line.len() + usize::from(end.is_some());
        from_bytes(line.strip_suffix(b"\r").unwrap_or(line)).into()
    }),
    ("FileObject", "writeLine", |vm, a| {
        if let Some(file) = vm.host.files.get_mut(&this(a)) {
            file.text.extend(to_bytes(&a[1]));
            file.text.extend(b"\r\n");
        }
        ().into()
    }),
    ("FileObject", "close", |vm, a| {
        close(vm, this(a));
        ().into()
    }),
];
fn open_for_write(vm: &mut Vm<Sim>, a: &[Rc<str>], append: bool) -> Value {
    close(vm, this(a));
    if !vm.files.is_writable(&a[1]) {
        return false.into();
    }
    let old = append.then(|| vm.files.read(&a[1]).ok()).flatten();
    let file = TextFile {
        text: old.unwrap_or_default(),
        position: 0,
        save_as: Some(a[1].clone()),
    };
    vm.host.files.insert(this(a), file);
    true.into()
}
/// Also called when the object is deleted, so nothing written is lost.
pub(super) fn close(vm: &mut Vm<Sim>, id: u32) {
    let Some(file) = vm.host.files.remove(&id) else {
        return;
    };
    if let Some(path) = file.save_as {
        if let Err(e) = vm.files.write(&path, &file.text) {
            vm.print(Level::Error, format!("Could not write {path}: {e}"));
        }
    }
}
