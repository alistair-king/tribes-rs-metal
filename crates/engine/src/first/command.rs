//! What a commander's map needs from the server: numbers for the things on it,
//! orders, and who leads whom. Follows the original program, see
//! `docs/original-executable.md`.
use super::{
    client::Client,
    functions::{id_text, text_of, FAILED},
    sensors::bit,
    world::{World, MANAGER},
};
use crate::{
    matrix::Vector,
    vm::{number::to_int, Native, Value, Vm},
};
use std::rc::Rc;

/// Orders count the area of the mission in so many steps.
pub(super) const STEPS: f32 = 1024.;
/// Smaller numbers of targets are players.
const PLAYERS: usize = 128;
/// The most things on the map, besides players.
const MOST: usize = 128;
/// What the map can show, besides players.
const CLASSES: [&str; 4] = ["StaticShape", "Sensor", "Turret", "Flier"];
/// Kinds of messages.
const TEAM: i32 = 3;
pub(super) const COMMAND: i32 = 4;

pub(super) struct Order {
    /// The number of its picture.
    pub icon: i32,
    pub by: u32,
    /// Where to go, in steps.
    pub point: [i32; 2],
    /// The object that the point follows while the team sees it.
    pub target: Option<u32>,
    /// The player has said yes to it.
    pub is_accepted: bool,
}
enum Goal {
    Point([i32; 2]),
    Target(i32),
}

/// The corner and the size of the area of the mission.
pub(super) fn area(world: &World) -> Option<[[f32; 2]; 2]> {
    let area = world.all(&["MissionCenterPos"]).next()?;
    let area = [["x", "y"], ["w", "h"]].map(|fields| fields.map(|field| world.number(area, field)));
    area[1].iter().all(|size| *size > 0.).then_some(area)
}
/// A place in the steps of the map.
pub(super) fn steps(world: &World, at: [f32; 2]) -> [i32; 2] {
    let [start, size] = area(world).unwrap_or([[0.; 2], [1.; 2]]);
    [0, 1].map(|i| ((at[i] - start[i]) / size[i] * STEPS).clamp(0., STEPS - 1.) as i32)
}
/// Where the steps of the map lead.
pub(super) fn place(world: &World, steps: [f32; 2]) -> [f32; 2] {
    let [start, size] = area(world).unwrap_or_default();
    [0, 1].map(|i| start[i] + size[i] * steps[i] / STEPS)
}

/// Whether a team knows where something is.
pub(super) fn knows(world: &World, team: i32, id: u32) -> bool {
    let base = world.base(id);
    base.is_some_and(|base| base.team == team || base.seen_by & bit(team) != 0)
}

pub(super) const TABLE: &[(&str, usize, usize, Native<World>)] = &[
    ("waypointToWorld", 1, 1, |vm, a| {
        let [x, y] = crate::matrix::numbers(&a[0]);
        let [x, y] = place(&vm.host, [x, y]);
        format!("{x} {y} 0").into()
    }),
    // The area of the mission, or its steps.
    ("issueCommand", 6, 7, |vm, a| {
        let at = [4, 5].map(|i| super::functions::number(&a[i]));
        let goal = Goal::Point(steps(&vm.host, at));
        text_of(give(vm, a, goal))
    }),
    ("issueCommandI", 6, 7, |vm, a| {
        let goal = Goal::Point([4, 5].map(|i| to_int(&a[i]) as i32));
        text_of(give(vm, a, goal))
    }),
    ("issueTargCommand", 5, 6, |vm, a| {
        let goal = Goal::Target(to_int(&a[4]) as i32);
        text_of(give(vm, a, goal))
    }),
    ("setCommandStatus", 3, 3, |vm, a| {
        text_of(answer(vm, to_int(&a[0]), to_int(&a[1]) != 0, &a[2]))
    }),
    ("getObjectByTargetIndex", 1, 1, |vm, a| {
        let marks = &vm.host.server.marks;
        let object = marks.get(to_int(&a[0]) as usize).copied().flatten();
        object.map_or(FAILED.into(), Value::from)
    }),
    // Players ask for this from the map.
    ("remoteSelectCommander", 2, 2, |vm, a| {
        let leader = Some(to_int(&a[1])).filter(|id| vm.host.server.client_by_id(*id).is_some());
        follow(vm, to_int(&a[0]), leader);
        ().into()
    }),
];

fn tell(world: &mut World, client: u32, kind: i32, sender: u32, text: &str) {
    if let Some(client) = world.server.client_mut(client).filter(|c| !c.is_bot) {
        client.messages.push((kind, sender, text.into()));
    }
}
fn name(world: &World, client: u32) -> Rc<str> {
    let client = world.server.client_by_id(client);
    client.map_or("".into(), |client| client.person.name.clone())
}
/// Whether a client is somewhere above another one.
pub(super) fn leads(world: &World, by: u32, other: u32) -> bool {
    let leader = |id: &u32| world.server.client_by_id(*id)?.leader;
    std::iter::successors(leader(&other), leader).any(|id| id == by)
}
/// Whether an order would count. The server itself can order everybody.
fn may_order(world: &World, by: u32, to: &Client) -> bool {
    if by == 0 {
        return true;
    }
    let same_team = world.server.client_by_id(by).map(|by| by.team) == Some(to.team);
    let is_busy = to.order.as_ref().is_some_and(|order| order.by == to.id);
    same_team && (by == to.id || leads(world, by, to.id) || to.leader.is_none() && !is_busy)
}
/// `args` begin with the commander, the player, the picture and the text.
fn give(vm: &mut Vm<World>, args: &[Rc<str>], goal: Goal) -> bool {
    let world = &mut vm.host;
    let [by, to] = [0, 1].map(|i| to_int(&args[i]));
    let (icon, text) = (to_int(&args[2]) as i32, &args[3]);
    let Some(client) = world.server.client_by_id(to) else {
        return false;
    };
    if !may_order(world, by, client) {
        return false;
    }
    let (point, target, number) = match goal {
        Goal::Point(point) => (point, None, -1),
        Goal::Target(number) => {
            let Some(object) = target(world, number) else {
                return false;
            };
            let [x, y, _] = world.place(object).position;
            (steps(world, [x, y]), Some(object), number)
        }
    };
    let is_own = by == to;
    let client = world.server.client_mut(to).unwrap();
    client.order = Some(Order {
        icon,
        by,
        point,
        target,
        is_accepted: is_own,
    });
    client.commands += 1;
    let (count, is_bot) = (client.commands, client.is_bot);
    tell(world, to, COMMAND, by, text);
    if !is_own {
        let words = text.split("~w").next().unwrap_or_default();
        let line = format!("Cmd. to {}: {words}", name(world, to));
        tell(world, by, TEAM, 0, &line);
    }
    // The scripts of bots hear of it.
    if let Some(bot) = super::bots::name(&vm.host, to).filter(|_| is_bot) {
        let args = [
            bot,
            id_text(by),
            args[2].clone(),
            format!("{} {}", point[0], point[1]).into(),
            number.to_string().into(),
            text.clone(),
            if is_own { "2" } else { "1" }.into(),
            count.to_string().into(),
        ];
        vm.call_in("AI", "onCommand", &args);
    }
    true
}
/// The object with the number of a target.
pub(super) fn target(world: &World, number: i32) -> Option<u32> {
    let number = usize::try_from(number).ok()?;
    match number.checked_sub(PLAYERS) {
        Some(mark) => *world.server.marks.get(mark)?,
        None => world.server.client_by_id(MANAGER + number as u32)?.owned,
    }
}
/// A player accepts an order, or is done with it. False if there is nothing
/// to answer.
fn answer(vm: &mut Vm<World>, id: u32, accepts: bool, text: &str) -> bool {
    let world = &mut vm.host;
    let Some(client) = world.server.client_mut(id) else {
        return false;
    };
    let Some(order) = client.order.as_mut() else {
        return false;
    };
    if accepts && order.is_accepted {
        return false;
    }
    let by = order.by;
    order.is_accepted = true;
    if !accepts {
        client.order = None;
    }
    if by != id {
        tell(world, by, TEAM, id, text);
    }
    tell(world, id, TEAM, id, text);
    true
}
/// Put a player under the command of another one, or of nobody.
fn follow(vm: &mut Vm<World>, id: u32, leader: Option<u32>) {
    let world = &mut vm.host;
    let team = |id| world.server.client_by_id(id).map(|client| client.team);
    let Some(own) = team(id) else { return };
    if let Some(leader) = leader {
        // Nobody can lead those above.
        if leader == id || team(leader) != Some(own) || leads(world, id, leader) {
            return;
        }
    }
    let client = world.server.client_mut(id).unwrap();
    if std::mem::replace(&mut client.leader, leader) == leader {
        return;
    }
    match leader {
        Some(leader) => {
            let [above, below] = [leader, id].map(|id| name(world, id));
            let line = format!("You have been placed under the command of {above}.");
            tell(world, id, TEAM, 0, &line);
            let line = format!("You are now in command of {below}.");
            tell(world, leader, TEAM, 0, &line);
        }
        None => tell(world, id, TEAM, 0, "You now have no commander."),
    }
}
/// A player changes the team or is gone.
pub(super) fn forget(world: &mut World, id: u32) {
    for client in &mut world.server.clients {
        if client.id == id {
            (client.order, client.leader) = (None, None);
        }
        client.leader.take_if(|leader| *leader == id);
    }
}

/// Keep the numbers of things, and follow the targets of orders.
pub(super) fn tick(world: &mut World) {
    let is_shown = |id: &u32| {
        let data = world.data(*id);
        data.is_some_and(|data| {
            !world.text(data, "mapIcon").is_empty() || world.flag(data, "visibleToSensor")
        })
    };
    let there: Vec<_> = world.all(&CLASSES).filter(is_shown).collect();
    let marks = &mut world.server.marks;
    marks.resize(MOST, None);
    for mark in marks.iter_mut() {
        mark.take_if(|id| there.binary_search(id).is_err());
    }
    for id in there {
        if !marks.contains(&Some(id)) {
            // Those that come too late have no place.
            let Some(free) = marks.iter_mut().find(|mark| mark.is_none()) else {
                break;
            };
            *free = Some(id);
        }
    }
    follow_targets(world);
}
/// Orders to go to something that moves.
pub(super) fn follow_targets(world: &mut World) {
    let moved = |client: &Client| {
        let target = client.order.as_ref()?.target?;
        let [x, y, _]: Vector = world.place(target).position;
        knows(world, client.team, target).then(|| (client.id, steps(world, [x, y])))
    };
    let moved: Vec<_> = world.server.clients.iter().filter_map(moved).collect();
    for (id, point) in moved {
        let client = world.server.client_mut(id).unwrap();
        client.order.as_mut().unwrap().point = point;
    }
}
