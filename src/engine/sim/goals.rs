//! Client targets: places and objects that one player's screen and command map
//! point out. They are waypoints, and tasks from other players.
use super::{
    connection::{connection, Aim, CLIENT, SERVER},
    methods::{add_rows, id_or_none, this, truth, Row},
    Sim,
};
use crate::engine::{
    matrix::{self, Vector},
    vm::{number::to_int, Objects, Vm},
};
use crate::network::wire::Value;
use std::rc::Rc;

const MOST: usize = 32;
/// Their numbers follow those of the target list.
const FIRST: usize = 512;
/// Milliseconds that a task nobody has accepted stays on screen.
const TASK_TIME: u32 = 2000;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Assigned,
    Potential,
    Waypoint,
    Unused,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Assigned => "AssignedTask",
            Self::Potential => "PotentialTask",
            Self::Waypoint => "Waypoint",
            Self::Unused => "",
        }
    }
}
#[derive(Clone)]
pub(super) struct Goal {
    pub kind: Kind,
    /// The target that it follows, or -1.
    pub target: i32,
    pub position: Vector,
    pub text: Rc<str>,
    /// Its place in the list, if it shows.
    slot: Option<usize>,
    expires: Option<u32>,
}
impl Goal {
    pub fn number(&self) -> Option<u32> {
        self.slot.map(|slot| (slot + FIRST) as u32)
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Sim {
    /// Those that show, by object, in the order of their numbers.
    pub(super) fn shown_goals(&self) -> Vec<(u32, Goal)> {
        let shown = self.goals.iter().filter(|(_, goal)| goal.slot.is_some());
        let mut shown: Vec<_> = shown.map(|(id, goal)| (*id, goal.clone())).collect();
        shown.sort_by_key(|(_, goal)| goal.slot);
        shown
    }
    fn list_goal(&mut self, id: u32, expires: Option<u32>) {
        let used = |slot: &usize| !self.goals.values().any(|goal| goal.slot == Some(*slot));
        let free = (0..MOST).find(used);
        if let Some(goal) = self.goals.get_mut(&id).filter(|goal| goal.slot.is_none()) {
            goal.slot = free;
            goal.expires = expires;
        }
    }
    /// A task that the player looks at does not run out.
    pub(super) fn hold_goal(&mut self, id: u32, hold: bool) {
        let end = self.time + TASK_TIME;
        let goal = self.goals.get_mut(&id);
        if let Some(goal) = goal.filter(|goal| goal.kind == Kind::Potential) {
            goal.expires = (!hold).then_some(end);
        }
    }
}

impl Vm<Sim> {
    /// None unless this player is in a game.
    pub(super) fn add_goal(&mut self, kind: Kind, target: i32, position: Vector) -> Option<u32> {
        let server = self.host.find(SERVER)?;
        let id = self.add_built_in("ClientTarget", "");
        self.host.add_member(server, id);
        let goal = Goal {
            kind,
            target,
            position,
            text: "".into(),
            slot: None,
            expires: None,
        };
        self.host.goals.insert(id, goal);
        self.place_goal(id);
        if kind == Kind::Assigned {
            self.host.list_goal(id, None);
        }
        if matches!(kind, Kind::Assigned | Kind::Potential) {
            self.notify(id, "onAdd", &[kind.name().into()]);
        }
        Some(id)
    }
    /// Move it to the middle of the object that it follows.
    fn place_goal(&mut self, id: u32) {
        let target = self.host.goals[&id].target;
        if let Some(object) = self.host.targets.object(target) {
            let [low, high] = self.world_box(object);
            if let Some(goal) = self.host.goals.get_mut(&id) {
                goal.position = std::array::from_fn(|i| (low[i] + high[i]) / 2.);
            }
        }
    }
    pub(super) fn tick_goals(&mut self) {
        let now = self.host.time;
        for (id, goal) in self.host.shown_goals() {
            // A script may have deleted it because of another one.
            if !self.host.goals.contains_key(&id) {
                continue;
            }
            self.place_goal(id);
            if goal.expires.is_some_and(|end| end <= now) {
                self.end_goal(id, goal.kind);
            }
        }
    }
    /// Scripts keep it by moving it to a group of their own.
    fn end_goal(&mut self, id: u32, kind: Kind) {
        if let Some(goal) = self.host.goals.get_mut(&id) {
            (goal.slot, goal.expires) = (None, None);
        }
        match kind {
            Kind::Waypoint => {
                self.call("waypointRemoved", &[id.to_string().into()]);
            }
            _ => {
                self.notify(id, "onDie", &[kind.name().into()]);
            }
        }
        let group = self.host.get(id).and_then(|object| object.group);
        if group.is_some() && group == self.host.find(SERVER) {
            self.delete(id);
        }
    }
    fn remove_goals(
        &mut self,
        client: &str,
        remove: impl Fn(Kind) -> bool,
        event: (&'static str, &'static str, u32),
    ) {
        let (class, field, value) = event;
        let id = self.host.find(client).unwrap_or(0);
        if self.post(id, class, vec![(field, Value::Number(value.into()))]) {
            return;
        }
        // Bots have no screen.
        if self.host.find(client) != self.host.find(CLIENT) {
            return;
        }
        self.clear_goals(remove);
    }
    pub(super) fn clear_goals(&mut self, remove: impl Fn(Kind) -> bool) {
        for (id, goal) in self.host.shown_goals() {
            if remove(goal.kind) && self.host.goals.contains_key(&id) {
                self.end_goal(id, goal.kind);
            }
        }
    }
}

const CALLS: &[Row] = &[
    ("", "createClientTarget", |vm, a| {
        let position = a.get(1).map_or([0.; 3], |text| matrix::numbers(text));
        id_or_none(vm.add_goal(Kind::Unused, to_int(&a[0]) as i32, position))
    }),
    ("", "removeClientTargetType", |vm, a| {
        let which = |kind: Kind| kind.name().eq_ignore_ascii_case(&a[1]);
        let kinds = [Kind::Assigned, Kind::Potential, Kind::Waypoint];
        let kind = kinds.into_iter().position(which).unwrap_or(0) as u32;
        vm.remove_goals(&a[0], which, ("RemoveClientTargetTypeEvent", "type", kind));
        ().into()
    }),
    ("", "resetClientTargets", |vm, a| {
        let tasks_only = truth(&a[1]);
        let all = ("ResetClientTargetsEvent", "all", u32::from(!tasks_only));
        vm.remove_goals(&a[0], |kind| !tasks_only || kind != Kind::Waypoint, all);
        ().into()
    }),
    ("ClientTarget", "createWaypoint", |vm, a| {
        if let Some(goal) = vm.host.goals.get_mut(&this(a)) {
            goal.text = a[1].clone();
            goal.kind = Kind::Waypoint;
        }
        vm.host.list_goal(this(a), None);
        ().into()
    }),
    ("ClientTarget", "addPotentialTask", |vm, a| {
        let id = this(a);
        let goal = vm.host.goals.get(&id);
        if goal.is_some_and(|goal| goal.kind == Kind::Potential) {
            vm.host.list_goal(id, Some(vm.host.time + TASK_TIME));
        }
        ().into()
    }),
    ("ClientTarget", "getTargetId", |vm, a| {
        id_or_none(vm.host.goals.get(&this(a)).and_then(Goal::number))
    }),
    ("ClientTarget", "setText", |vm, a| {
        if let Some(goal) = vm.host.goals.get_mut(&this(a)) {
            goal.text = a[1].clone();
        }
        ().into()
    }),
    ("ClientTarget", "sendToServer", |vm, a| {
        let goal = vm.host.goals.get(&this(a)).cloned();
        if let Some(goal) = goal.as_ref().filter(|_| vm.host.mirrored) {
            vm.aim_at(goal.target, goal.position);
        } else if let (Some(goal), Some(client)) = (goal, vm.host.find(CLIENT)) {
            connection(vm, client).aim = Aim {
                target: goal.target,
                position: goal.position,
            };
        }
        ().into()
    }),
    ("GameConnection", "sendTargetToServer", |vm, a| {
        if vm.host.mirrored {
            vm.aim_at(to_int(&a[1]) as i32, matrix::numbers(&a[2]));
        } else if let Some(client) = vm.host.find(CLIENT) {
            connection(vm, client).aim = Aim {
                target: to_int(&a[1]) as i32,
                position: matrix::numbers(&a[2]),
            };
        }
        ().into()
    }),
    ("GameConnection", "sendTargetTo", |vm, a| {
        let Aim { target, position } = connection(vm, this(a)).aim;
        let kind = match truth(&a[2]) {
            true => Kind::Assigned,
            false => Kind::Potential,
        };
        let to = vm.host.find(&a[1]);
        if to.is_some_and(|to| vm.post_goal(to, kind, target, position)) {
            return ().into();
        }
        if to == vm.host.find(CLIENT) {
            vm.add_goal(kind, target, position);
        }
        ().into()
    }),
    // What the player looks at, up to a kilometre away.
    ("GameConnection", "sendLOSTarget", |vm, _| {
        let client = vm.host.own_connection();
        let Some((client, viewer)) = client.and_then(|id| Some((id, vm.host.control(id)?))) else {
            return false.into();
        };
        let eye = vm.eye(viewer);
        let ahead = super::space::forward(eye.rotation);
        let to = std::array::from_fn(|i| eye.position[i] + ahead[i] * 1000.);
        let Some(hit) = vm.cast(eye.position, to, u32::MAX, &[viewer]) else {
            return false.into();
        };
        let target = vm.host.targets.number(hit.object);
        let target = target.map_or(-1, |id| id as i32);
        if vm.host.mirrored {
            vm.aim_at(target, hit.point);
        }
        connection(vm, client).aim = Aim {
            target,
            position: hit.point,
        };
        true.into()
    }),
    ("GameConnection", "setTargetId", |vm, a| {
        connection(vm, this(a)).aim.target = to_int(&a[1]) as i32;
        ().into()
    }),
    ("GameConnection", "getTargetId", |vm, a| {
        connection(vm, this(a)).aim.target.into()
    }),
    ("GameConnection", "setTargetPos", |vm, a| {
        connection(vm, this(a)).aim.position = matrix::numbers(&a[1]);
        ().into()
    }),
    ("GameConnection", "getTargetPos", |vm, a| {
        let position = connection(vm, this(a)).aim.position;
        matrix::print(&position).into()
    }),
    // It only decides what is sent to other computers.
    ("GameConnection", "scopeCommanderMap", |_, _| ().into()),
];
