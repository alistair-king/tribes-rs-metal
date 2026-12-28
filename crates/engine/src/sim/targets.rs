//! The target list: what players see on sensors, in name tags and on the
//! command map. The first 32 belong to the teams and are never freed.
use super::{
    methods::{add_rows, id_or_none, this, Row},
    Sim,
};
use crate::vm::{number::to_int, tag_number, Value, Vm};
use std::rc::Rc;

const TARGETS: usize = 512;
const TEAMS: usize = 32;
/// How teams colour each other until a script says otherwise. Messages leave
/// this colour out.
pub(super) const ENEMY: &str = "255 0 0 255";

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
    sensed: Sensed,
}
/// The last look that sensors took at a target.
#[derive(Clone, Copy, Default)]
pub(super) struct Sensed {
    /// A bit for each team that sees it.
    pub visible: u32,
    /// An enemy jammer reaches it.
    pub jammed: bool,
}
/// What sensors need to know about a target.
pub(super) struct Watched {
    pub object: u32,
    pub group: u32,
    pub sensor: Rc<str>,
    /// Teams for which scripts have decided whether they see it.
    pub decided: u32,
}
/// A target with what players read about it. Name and type are numbers of tags.
pub(super) struct Titled {
    pub number: u32,
    pub object: Option<u32>,
    pub name: Rc<str>,
    pub kind: Rc<str>,
    pub group: u32,
    pub datablock: Option<Rc<str>>,
    /// Lists show it to every team.
    pub everyone: bool,
}
/// What servers tell players about a target. The texts are tags.
#[derive(Clone, PartialEq)]
pub(super) struct Entry {
    pub name: Rc<str>,
    pub skin: Rc<str>,
    pub voice: Rc<str>,
    pub kind: Rc<str>,
    pub pitch: Rc<str>,
    pub datablock: Rc<str>,
    pub group: u32,
    pub render: u32,
}
/// What a message says about a target. The rest stays as it was.
#[derive(Default)]
pub(super) struct Described {
    pub name: Option<Rc<str>>,
    pub skin: Option<Rc<str>>,
    pub voice: Option<Rc<str>>,
    pub kind: Option<Rc<str>>,
    pub pitch: Option<f32>,
    pub datablock: Option<Rc<str>>,
    pub group: Option<u32>,
    pub render: Option<u32>,
    pub visible: Option<u32>,
    pub friendly: Option<u32>,
}
/// The bit of the render mask for that.
pub(super) const LISTED: u32 = 256;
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
    /// The target that sensors looked at last.
    looked: usize,
}
impl Default for Targets {
    fn default() -> Self {
        Self {
            list: targets(),
            // At first a team only knows itself.
            groups: (0..TEAMS)
                .map(|team| Group {
                    friendly: 1 << team,
                    listen: 1 << team,
                    always_visible: 1 << team,
                    ..Default::default()
                })
                .collect(),
            count: 0,
            looked: 0,
        }
    }
}
fn targets() -> Vec<Target> {
    let mut list = vec![Target::default(); TARGETS];
    for (team, target) in list.iter_mut().take(TEAMS).enumerate() {
        target.group = team as u32;
    }
    list
}
impl Target {
    fn shows(&self, team: u32) -> bool {
        // Teams see their own, which servers don't mention.
        let own = 1u32.wrapping_shl(self.group);
        let team = 1u32.wrapping_shl(team);
        (own | self.sensed.visible | self.always_visible) & !self.never_visible & team != 0
    }
}
impl Targets {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
    pub(super) fn free(&mut self, number: usize) {
        if let Some(target) = self.list.get_mut(number) {
            *target = Target::default();
        }
    }
    /// An object says which target is its own.
    pub(super) fn belongs(&mut self, number: usize, object: u32) {
        self.release(object);
        if let Some(target) = self.list.get_mut(number) {
            target.object = Some(object);
        }
    }
    pub(super) fn describe(&mut self, number: usize, what: Described) {
        let Some(target) = self.list.get_mut(number) else {
            return;
        };
        fn put<T>(field: &mut T, value: Option<T>) {
            if let Some(value) = value {
                *field = value;
            }
        }
        target.used = true;
        put(&mut target.name, what.name);
        put(&mut target.skin, what.skin);
        put(&mut target.voice, what.voice);
        put(&mut target.kind, what.kind);
        put(&mut target.pitch, what.pitch.map(|n| n.to_string().into()));
        put(&mut target.datablock, what.datablock);
        if let Some(group) = what.group {
            target.group = group;
            // Messages after the start don't say who its friends are.
            target.friendly = self.groups.get(group as usize).map_or(0, |g| g.friendly);
        }
        put(&mut target.render, what.render);
        put(&mut target.sensed.visible, what.visible);
        put(&mut target.friendly, what.friendly);
    }
    /// The whole list, as players get to know it.
    pub(super) fn entries(&self) -> Vec<Option<Entry>> {
        let all = self.list.iter().enumerate();
        let all = all.map(|(i, target)| {
            (target.used || i < TEAMS).then(|| Entry {
                name: target.name.clone(),
                skin: target.skin.clone(),
                voice: target.voice.clone(),
                kind: target.kind.clone(),
                pitch: target.pitch.clone(),
                datablock: target.datablock.clone(),
                group: target.group,
                render: target.render,
            })
        });
        all.collect()
    }
    /// The teams that see a target, and its friends.
    pub(super) fn masks(&self, number: usize) -> [u32; 2] {
        let target = &self.list[number];
        [target.sensed.visible, target.friendly]
    }
    /// How each team sees the others.
    pub(super) fn colours(&self) -> Vec<Vec<Option<Rc<str>>>> {
        let groups = self.groups.iter();
        groups.map(|group| group.colours.to_vec()).collect()
    }
    /// The targets that a team sees, one bit for each.
    pub(super) fn seen_by(&self, team: u32) -> [u32; TARGETS / 32] {
        let mut seen = [0; TARGETS / 32];
        for (i, target) in self.list.iter().enumerate() {
            if target.object.is_some() && target.shows(team) {
                seen[i / 32] |= 1 << (i % 32);
            }
        }
        seen
    }
    fn at(&mut self, id: &str) -> Option<&mut Target> {
        self.list.get_mut(to_int(id) as usize)
    }
    fn group(&mut self, id: &str) -> Option<&mut Group> {
        self.groups.get_mut(to_int(id) as usize)
    }
    fn of(&self, object: u32) -> Option<&Target> {
        self.list.iter().find(|t| t.object == Some(object))
    }
    pub(super) fn object(&self, target: i32) -> Option<u32> {
        self.list.get(usize::try_from(target).ok()?)?.object
    }
    pub(super) fn number(&self, object: u32) -> Option<usize> {
        self.list.iter().position(|t| t.object == Some(object))
    }
    /// Whether an object is on the side of another.
    pub(super) fn allied(&self, viewer: u32, object: u32) -> bool {
        let (Some(viewer), Some(target)) = (self.of(viewer), self.of(object)) else {
            return false;
        };
        target.friendly & 1u32.wrapping_shl(viewer.group) != 0
    }
    /// A target takes over the masks of its new team. Scripts can then change
    /// those of the target alone.
    fn join(&mut self, id: usize) {
        let target = &mut self.list[id];
        if let Some(group) = self.groups.get(target.group as usize) {
            target.friendly = group.friendly;
            target.always_visible = group.always_visible;
            target.never_visible = group.never_visible;
        }
    }
    pub(super) fn team(&self, target: i32) -> u32 {
        let target = usize::try_from(target).ok().and_then(|i| self.list.get(i));
        target.map_or(0, |target| target.group)
    }
    pub(super) fn watched_at(&self, id: usize) -> Option<Watched> {
        let target = &self.list[id];
        Some(Watched {
            object: target.object?,
            group: target.group,
            sensor: target.sensor.clone(),
            decided: target.always_visible | target.never_visible,
        })
    }
    /// Every target that belongs to an object.
    pub(super) fn watched(&self) -> Vec<Watched> {
        let all = 0..self.list.len();
        all.filter_map(|id| self.watched_at(id)).collect()
    }
    /// Sensors look at one target after another.
    pub(super) fn next_watched(&mut self) -> Option<usize> {
        let ids = (1..=TARGETS).map(|i| (self.looked + i) % TARGETS);
        let next = ids.into_iter().find(|id| self.list[*id].object.is_some())?;
        self.looked = next;
        Some(next)
    }
    /// The colour in which one team sees another.
    pub(super) fn paint(&mut self, group: usize, of: usize, color: Rc<str>) {
        let colours = self.groups.get_mut(group).map(|g| &mut g.colours);
        if let Some(colour) = colours.and_then(|c| c.get_mut(of)) {
            *colour = Some(color);
        }
    }
    pub(super) fn sensed(&mut self, id: usize, sensed: Sensed) {
        self.list[id].sensed = sensed;
    }
    pub(super) fn is_jammed(&self, object: u32) -> bool {
        self.of(object).is_some_and(|target| target.sensed.jammed)
    }
    /// Whether the team of `viewer` sees an object.
    pub(super) fn shows(&self, viewer: u32, object: u32) -> bool {
        let (Some(viewer), Some(target)) = (self.of(viewer), self.of(object)) else {
            return false;
        };
        target.shows(viewer.group)
    }
    /// Every object with a target, seen by the team of `viewer`: whether it
    /// sees the object, whether that is a friend, and the marks it carries.
    pub(super) fn listed(&self, viewer: u32) -> Vec<(u32, bool, bool, u32)> {
        let team = self.of(viewer).map_or(0, |target| target.group);
        let bit = 1u32.wrapping_shl(team);
        let all = self.list.iter().filter_map(|target| {
            let friendly = target.friendly & bit != 0;
            Some((target.object?, target.shows(team), friendly, target.render))
        });
        all.collect()
    }
    /// Every object that a team sees, for the command map.
    pub(super) fn titled(&self, team: u32) -> Vec<Titled> {
        let all = self.list.iter().enumerate();
        let all = all.filter(|(_, target)| {
            // Teammates may be too far away for us to know their objects.
            let known = target.object.is_some() || target.group == team;
            known && target.shows(team) && !target.kind.is_empty()
        });
        all.map(|(number, target)| Titled {
            number: number as u32,
            object: target.object,
            name: tag_number(&target.name),
            kind: tag_number(&target.kind),
            group: target.group,
            datablock: Some(target.datablock.clone()).filter(|data| !data.is_empty()),
            everyone: target.render & LISTED != 0,
        })
        .collect()
    }
    /// Name and type as numbers of tags.
    pub(super) fn titles(&self, number: usize) -> [Rc<str>; 2] {
        let target = self.list.get(number);
        target.map_or_else(Default::default, |target| {
            [&target.name, &target.kind].map(|tag| tag_number(tag))
        })
    }
    pub(super) fn sensor(&self, number: usize) -> Option<Rc<str>> {
        Some(self.list.get(number)?.sensor.clone())
    }
    /// Name and type as tags.
    pub(super) fn words(&self, object: u32) -> [Rc<str>; 2] {
        let target = self.of(object);
        target.map_or_else(Default::default, |t| [t.name.clone(), t.kind.clone()])
    }
    /// How the team of `viewer` colours an object.
    pub(super) fn color(&self, viewer: u32, object: u32) -> [u8; 4] {
        let group = |id| self.of(id).map_or(0, |target| target.group);
        self.group_color(group(viewer), group(object))
    }
    /// How one team colours another.
    pub(super) fn group_color(&self, viewer: u32, group: u32) -> [u8; 4] {
        let colours = self.groups.get(viewer as usize).map(|g| &g.colours);
        let colour = colours.and_then(|c| c.get(group as usize)?.as_deref());
        let mut parts = colour.unwrap_or(ENEMY).split_ascii_whitespace();
        std::array::from_fn(|_| parts.next().map_or(255, |n| to_int(n) as u8))
    }
    /// The voice of a target and the object that has it.
    pub(super) fn voice(&self, target: u32) -> Option<(Rc<str>, Option<u32>)> {
        let target = self.list.get(target as usize)?;
        Some((target.voice.clone(), target.object))
    }
    /// Forget a deleted object.
    pub(super) fn release(&mut self, object: u32) {
        for target in &mut self.list {
            target.object = target.object.filter(|id| *id != object);
        }
    }
}

impl Vm<Sim> {
    /// The name of an object's skin. Many flags can share one target.
    pub(super) fn skin(&self, object: u32) -> Option<Rc<str>> {
        let target = usize::try_from(self.host.get(object)?.target).ok()?;
        self.skin_name(&self.host.targets.list.get(target)?.skin)
    }
    pub(super) fn skin_name(&self, tag: &str) -> Option<Rc<str>> {
        Some(self.tagged(tag)).filter(|name| !name.is_empty())
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    // Bits of the render mask: pictures on the HUD, then this.
    vm.set_global("TargetInfo::HudRenderStart", 0);
    vm.set_global("TargetInfo::NumHudRenderImages", 8);
    vm.set_global("TargetInfo::CommanderListRender", LISTED);
    add_rows(vm, CALLS);
    let pairs = PAIRS.iter().chain(&MASKS);
    pairs.for_each(|pair| add_rows(vm, pair));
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
const PAIRS: [[Row; 2]; 12] = [
    text!(at, name, "TargetName"),
    text!(at, skin, "TargetSkin"),
    text!(at, voice, "TargetVoice"),
    text!(at, pitch, "TargetVoicePitch"),
    text!(at, kind, "TargetType"),
    text!(at, datablock, "TargetDataBlock"),
    text!(at, sensor, "TargetSensorData"),
    number!(at, render, "TargetRenderMask"),
    number!(at, friendly, "TargetFriendlyMask"),
    number!(at, always_visible, "TargetAlwaysVisMask"),
    number!(at, never_visible, "TargetNeverVisMask"),
    number!(group, listen, "SensorGroupListenMask"),
];
/// Setting the mask of a team also sets it for each of its targets.
macro_rules! mask {
    ($field:ident, $name:literal) => {
        [
            ("", concat!("set", $name), |vm, a| {
                let (team, mask) = (to_int(&a[0]), to_int(&a[1]));
                let targets = &mut vm.host.targets;
                if let Some(group) = targets.group(&a[0]) {
                    group.$field = mask;
                    let of_team = targets.list.iter_mut().filter(|t| t.group == team);
                    of_team.for_each(|target| target.$field = mask);
                }
                ().into()
            }),
            ("", concat!("get", $name), |vm, a| {
                let group = vm.host.targets.group(&a[0]);
                group.map_or(0, |group| group.$field).into()
            }),
        ]
    };
}
const MASKS: [[Row; 2]; 3] = [
    mask!(friendly, "SensorGroupFriendlyMask"),
    mask!(always_visible, "SensorGroupAlwaysVisMask"),
    mask!(never_visible, "SensorGroupNeverVisMask"),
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
        vm.host.targets.join(id);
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
        vm.host.targets.list = targets();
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
        let viewer = 1u32.wrapping_shl(to_int(&a[1]));
        let target = vm.host.targets.at(&a[0]);
        target.is_some_and(|t| t.friendly & viewer != 0).into()
    }),
    ("", "isTargetVisible", |vm, a| {
        let team = to_int(&a[1]);
        let target = vm.host.targets.at(&a[0]);
        target.is_some_and(|target| target.shows(team)).into()
    }),
    ("", "getTargetSensorGroup", |vm, a| {
        vm.host.targets.at(&a[0]).map_or(0, |t| t.group).into()
    }),
    ("", "setTargetSensorGroup", |vm, a| {
        let (id, team) = (to_int(&a[0]) as usize, to_int(&a[1]));
        let changed = vm.host.targets.at(&a[0]).filter(|t| t.group != team);
        if let Some(target) = changed {
            target.group = team;
            vm.host.targets.join(id);
        }
        ().into()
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
        let colour = group.and_then(|g| g.colours.get(to_int(&a[1]) as usize));
        match colour {
            Some(colour) => colour.clone().unwrap_or_else(|| ENEMY.into()).into(),
            None => "0 0 0 0".into(),
        }
    }),
];
