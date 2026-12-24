//! The target list: what players see on sensors, in name tags and on the
//! command map. The first 32 belong to the teams and are never freed.
use super::{
    methods::{add_rows, id_or_none, this, Row},
    Sim,
};
use crate::engine::vm::{number::to_int, Value, Vm};
use std::rc::Rc;

const TARGETS: usize = 512;
const TEAMS: usize = 32;

/// Text fields hold tags, as scripts pass them.
#[derive(Clone, Default)]
struct Target {
    used: bool,
    object: Option<u32>,
    name: Rc<str>,
    skin: Rc<str>,
    voice: Rc<str>,
    kind: Rc<str>,
    pitch: Rc<str>,
    datablock: Rc<str>,
    sensor: Rc<str>,
    group: u32,
    render: u32,
    always_visible: u32,
    never_visible: u32,
    friendly: u32,
}
/// How a team's sensors treat the others. Each mask has a bit per team.
#[derive(Clone, Default)]
struct Group {
    friendly: u32,
    listen: u32,
    always_visible: u32,
    never_visible: u32,
    colours: [Option<Rc<str>>; TEAMS],
}
pub(super) struct Targets {
    list: Vec<Target>,
    groups: Vec<Group>,
    count: u32,
}
impl Default for Targets {
    fn default() -> Self {
        Self {
            list: vec![Target::default(); TARGETS],
            groups: vec![Group::default(); TEAMS],
            count: 0,
        }
    }
}
impl Targets {
    fn at(&mut self, id: &str) -> Option<&mut Target> {
        self.list.get_mut(to_int(id) as usize)
    }
    fn group(&mut self, id: &str) -> Option<&mut Group> {
        self.groups.get_mut(to_int(id) as usize)
    }
    /// The skin of an object as a tag.
    pub(super) fn skin(&self, object: u32) -> Option<Rc<str>> {
        let mut list = self.list.iter();
        let target = list.find(|target| target.object == Some(object));
        target.map(|target| target.skin.clone())
    }
    /// Forget a deleted object.
    pub(super) fn release(&mut self, object: u32) {
        for target in &mut self.list {
            target.object = target.object.filter(|id| *id != object);
        }
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
    PAIRS.iter().for_each(|pair| add_rows(vm, pair));
}

/// A pair of calls, such as `setTargetName` and `getTargetName`.
macro_rules! text {
    ($find:ident, $field:ident, $name:literal) => {
        [
            ("", concat!("set", $name), |vm, a| {
                if let Some(entry) = vm.host.targets.$find(&a[0]) {
                    entry.$field = a[1].clone();
                }
                ().into()
            }),
            ("", concat!("get", $name), |vm, a| {
                let entry = vm.host.targets.$find(&a[0]);
                entry.map_or(Value::default(), |entry| entry.$field.clone().into())
            }),
        ]
    };
}
macro_rules! number {
    ($find:ident, $field:ident, $name:literal) => {
        [
            ("", concat!("set", $name), |vm, a| {
                if let Some(entry) = vm.host.targets.$find(&a[0]) {
                    entry.$field = to_int(&a[1]);
                }
                ().into()
            }),
            ("", concat!("get", $name), |vm, a| {
                let entry = vm.host.targets.$find(&a[0]);
                entry.map_or(0, |entry| entry.$field).into()
            }),
        ]
    };
}
const PAIRS: [[Row; 2]; 16] = [
    text!(at, name, "TargetName"),
    text!(at, skin, "TargetSkin"),
    text!(at, voice, "TargetVoice"),
    text!(at, pitch, "TargetVoicePitch"),
    text!(at, kind, "TargetType"),
    text!(at, datablock, "TargetDataBlock"),
    text!(at, sensor, "TargetSensorData"),
    number!(at, group, "TargetSensorGroup"),
    number!(at, render, "TargetRenderMask"),
    number!(at, friendly, "TargetFriendlyMask"),
    number!(at, always_visible, "TargetAlwaysVisMask"),
    number!(at, never_visible, "TargetNeverVisMask"),
    number!(group, friendly, "SensorGroupFriendlyMask"),
    number!(group, listen, "SensorGroupListenMask"),
    number!(group, always_visible, "SensorGroupAlwaysVisMask"),
    number!(group, never_visible, "SensorGroupNeverVisMask"),
];

const CALLS: &[Row] = &[
    ("", "allocTarget", |vm, a| {
        let list = &mut vm.host.targets.list;
        let free = list.iter().skip(TEAMS).position(|target| !target.used);
        let Some(id) = free.map(|i| i + TEAMS) else {
            return (-1).into();
        };
        list[id] = Target {
            used: true,
            name: a[0].clone(),
            skin: a[1].clone(),
            voice: a[2].clone(),
            kind: a[3].clone(),
            group: to_int(&a[4]),
            datablock: a[5].clone(),
            pitch: a[6].clone(),
            ..Default::default()
        };
        (id as u32).into()
    }),
    ("", "freeTarget", |vm, a| {
        let id = to_int(&a[0]) as usize;
        if id >= TEAMS {
            if let Some(target) = vm.host.targets.at(&a[0]) {
                *target = Target::default();
            }
        }
        ().into()
    }),
    ("", "resetTargets", |vm, _| {
        vm.host.targets.list.fill(Target::default());
        ().into()
    }),
    ("", "getTargetObject", |vm, a| {
        let object = vm.host.targets.at(&a[0]).and_then(|target| target.object);
        id_or_none(object)
    }),
    ("", "getTargetGameName", |vm, a| {
        // The name and type in words, such as "Main Generator".
        let words = vm
            .host
            .targets
            .at(&a[0])
            .map(|t| [&t.name, &t.kind].map(Rc::clone));
        let words = words.unwrap_or_default().map(|tag| vm.tagged(&tag));
        words.join(" ").trim().into()
    }),
    ("", "isTargetFriendly", |vm, a| {
        let targets = &mut vm.host.targets;
        let viewer = to_int(&a[1]);
        let Some((team, own)) = targets.at(&a[0]).map(|t| (t.group, t.friendly)) else {
            return false.into();
        };
        let mask = targets.groups.get(team as usize).map_or(0, |g| g.friendly);
        ((mask | own) & 1u32.wrapping_shl(viewer) != 0).into()
    }),
    ("GameBase", "getTarget", |vm, a| {
        vm.host.objects[&this(a)].target.into()
    }),
    ("GameBase", "setTarget", |vm, a| {
        let id = this(a);
        vm.host.targets.release(id);
        vm.host.objects.get_mut(&id).unwrap().target = to_int(&a[1]) as i32;
        if let Some(target) = vm.host.targets.at(&a[1]) {
            target.object = Some(id);
        }
        ().into()
    }),
    ("", "setSensorGroupCount", |vm, a| {
        vm.host.targets.count = to_int(&a[0]);
        ().into()
    }),
    ("", "getSensorGroupCount", |vm, _| {
        vm.host.targets.count.into()
    }),
    ("", "setSensorGroupColor", |vm, a| {
        // How the first team sees each team in the mask.
        let mask = to_int(&a[1]);
        if let Some(group) = vm.host.targets.group(&a[0]) {
            for (team, colour) in group.colours.iter_mut().enumerate() {
                if mask & 1 << team != 0 {
                    *colour = Some(a[2].clone());
                }
            }
        }
        ().into()
    }),
    ("", "getSensorGroupColor", |vm, a| {
        let group = vm.host.targets.group(&a[0]);
        let colour = group.and_then(|g| g.colours.get(to_int(&a[1]) as usize)?.clone());
        colour.unwrap_or_else(|| "0 0 0 0".into()).into()
    }),
    // One program holds the only list, so there is no copy to send or clear.
    ("", "sendTargetsToClient", |_, _| ().into()),
    ("", "resetClientTargets", |_, _| ().into()),
];
