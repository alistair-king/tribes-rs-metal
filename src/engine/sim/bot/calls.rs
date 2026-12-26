//! What scripts can ask of a computer player.
use super::{
    aim::{Prey, KINDS},
    text,
    walk::{Mode, EXPRESS, LEAST_TOLERANCE, MODES, TOLERANCE},
    Bot, Sim, Slicer, Status, Step, CLIENTS, JET, JUMP,
};
use crate::{
    collision::V,
    engine::{
        matrix,
        sim::{
            methods::{add_rows, id_or_none, this, truth, Row},
            space::v,
        },
        vm::{
            number::{to_float, to_int},
            Level, Objects, Value, Vm,
        },
    },
};
use std::{rc::Rc, time::Instant};

const FIELDS: &str = "ForceFieldBare";
const GRENADE: usize = 4;
const MINE: usize = 5;
/// Milliseconds.
const GLANCE: u32 = 1500;
/// Ticks.
const DANGER: i32 = 30;
const PACE: [u32; 2] = [30, 15];

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

fn bot<'a>(vm: &'a mut Vm<Sim>, a: &[Rc<str>]) -> &'a mut Bot {
    vm.host.bot(this(a))
}
fn point(a: &[Rc<str>], i: usize) -> Option<V> {
    a.get(i).map(|text| v(matrix::numbers(text)))
}
fn number(a: &[Rc<str>], i: usize, default: f32) -> f32 {
    a.get(i).map_or(default, |text| to_float(text) as f32)
}
/// Another client, by name or number.
fn client(vm: &Vm<Sim>, name: &str) -> Option<u32> {
    let found = vm.host.find(name);
    found.filter(|id| vm.host.is_a(*id, "GameConnection"))
}
fn stop(bot: &mut Bot) {
    bot.legs.mode = Mode::Stop;
}
/// An order that does not last replaces the step.
fn clear_step(vm: &mut Vm<Sim>, id: u32) {
    let bot = vm.host.bot(id);
    (bot.step, bot.status) = (None, Status::Finished);
}
fn begin(vm: &mut Vm<Sim>, a: &[Rc<str>], step: Option<Step>) -> Value {
    clear_step(vm, this(a));
    if let Some(step) = step {
        vm.begin(this(a), step);
    }
    ().into()
}
fn sight(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> (bool, u32, V) {
    let other = client(vm, &a[1]).unwrap_or(0);
    vm.sight(this(a), other)
}
fn feet(vm: &Vm<Sim>, id: u32) -> Option<(u32, V)> {
    let body = vm.host.control(id)?;
    Some((body, v(vm.host.position(body))))
}

fn connect(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    let class = vm.host.classes.find("AIConnection").expect("a class");
    let id = vm.host.insert(class, "", false);
    vm.register_object(id);
    let group = vm.host.find(CLIENTS).expect("a built-in group");
    vm.host.add_member(group, id);
    let mut args: Vec<Rc<str>> = ["", "-1", "0.5", "true", "", ""].map(Rc::from).to_vec();
    for (arg, given) in args.iter_mut().zip(a) {
        *arg = given.clone();
    }
    vm.notify(id, "onAIConnect", &args);
    id.into()
}
/// Find the force fields that can close a way. Whose way depends on the team.
fn find_gates(vm: &mut Vm<Sim>, _: &[Rc<str>]) -> Value {
    let Some(graph) = vm.graph() else {
        return ().into();
    };
    let fields = vm.host.fields.keys().copied();
    let mut fields: Vec<u32> = fields.filter(|id| vm.host.is_a(*id, FIELDS)).collect();
    fields.sort_unstable();
    vm.host.minds.forget_gates();
    for field in fields {
        let bounds = vm.world_box(field).map(v);
        let doors = graph.doors_in(bounds);
        vm.host.minds.gates.add(field, doors);
    }
    ().into()
}

/// Calls a function and measures it. Stock bots choose their goals this way.
fn measure(vm: &mut Vm<Sim>, a: &[Rc<str>], number: u32) -> Value {
    let start = Instant::now();
    vm.call(&a[0], &a[1..]);
    let spent = start.elapsed().as_millis() as f64;
    let mut count = |what: &str, more: f64| {
        let name = format!("patch{number}{what}");
        let sum = to_float(&vm.global(&name)) + more;
        vm.set_global(&name, sum);
        sum
    };
    let average = count("Total", spent) / count("Calls", 1.);
    vm.set_global(&format!("patch{number}Avg"), average);
    ().into()
}

const CALLS: &[Row] = &[
    ("", "ProfilePatch1", |vm, a| measure(vm, a, 1)),
    ("", "ProfilePatch2", |vm, a| measure(vm, a, 2)),
    ("", "aiConnect", connect),
    ("", "AIGetPathDistance", |vm, a| {
        let [from, to] = [0, 1].map(|i| v(matrix::numbers(&a[i])));
        vm.path_distance(None, from, to).into()
    }),
    ("", "AISlicerInit", |vm, _| {
        let now = vm.host.time;
        let minds = &mut vm.host.minds;
        [minds.weighing, minds.fighting] = PACE.map(|pace| Slicer::new(pace, now));
        ().into()
    }),
    ("", "AISlicerReset", |vm, _| {
        let now = vm.host.time;
        vm.host.minds.weighing.reset(now);
        vm.host.minds.fighting.reset(now);
        ().into()
    }),
    ("", "AISystemEnabled", |vm, a| {
        let on = a.first().is_none_or(|text| truth(text));
        vm.host.minds.enabled = on;
        on.into()
    }),
    ("", "NavDetectForceFields", find_gates),
    // Read the graph while the mission loads and not when a bot needs it.
    ("", "pathOnMissionLoadDone", |vm, _| {
        vm.graph();
        true.into()
    }),
    ("AIConnection", "drop", |vm, a| {
        let id = this(a);
        vm.notify(id, "onAIDrop", &[]);
        vm.print(Level::Info, format!("AI Client {id} is disconnected."));
        vm.notify(id, "onDrop", &["Removed".into()]);
        vm.delete(id);
        ().into()
    }),
    ("AIConnection", "missionCycleCleanup", |vm, a| {
        vm.clear_tasks(this(a));
        clear_step(vm, this(a));
        bot(vm, a).legs.forget();
        ().into()
    }),
    ("AIConnection", "setSkillLevel", |vm, a| {
        bot(vm, a).skill = number(a, 1, 0.).clamp(0., 1.);
        ().into()
    }),
    ("AIConnection", "getSkillLevel", |vm, a| {
        bot(vm, a).skill.into()
    }),
    // Tasks.
    ("AIConnection", "addTask", |vm, a| {
        vm.add_task(this(a), &a[1]).into()
    }),
    ("AIConnection", "removeTask", |vm, a| {
        let task = to_int(&a[1]);
        if bot(vm, a).tasks.contains(&task) {
            vm.remove_task(this(a), task);
        }
        ().into()
    }),
    ("AIConnection", "clearTasks", |vm, a| {
        vm.clear_tasks(this(a));
        ().into()
    }),
    ("AIConnection", "listTasks", |vm, a| {
        for task in bot(vm, a).tasks.clone() {
            let weight = vm.host.tasks.get(&task).map_or(0, |task| task.weight());
            let name = vm.host.objects[&task].name.clone();
            vm.print(Level::Info, format!("{weight}: {name}"));
        }
        ().into()
    }),
    ("AIConnection", "getTaskId", |vm, a| {
        id_or_none(bot(vm, a).task)
    }),
    ("AIConnection", "getTaskName", |vm, a| {
        let task = bot(vm, a).task;
        let task = task.and_then(|task| vm.host.get(task));
        task.map_or("NONE".into(), |task| task.name.clone().into())
    }),
    ("AIConnection", "getTaskTime", |vm, a| {
        let now = vm.host.time;
        (now - bot(vm, a).task_since).into()
    }),
    // Steps.
    ("AIConnection", "clearStep", |vm, a| begin(vm, a, None)),
    ("AIConnection", "stop", |vm, a| {
        clear_step(vm, this(a));
        stop(bot(vm, a));
        ().into()
    }),
    ("AIConnection", "stepMove", |vm, a| {
        clear_step(vm, this(a));
        let bot = bot(vm, a);
        bot.legs.tolerance = number(a, 2, TOLERANCE).max(LEAST_TOLERANCE);
        bot.legs.reserve = [0., 0.1];
        let mode = a.get(3).map(|mode| MODES.get(to_int(mode) as usize));
        let mode = mode.map_or(EXPRESS, |mode| *mode.unwrap_or(&EXPRESS));
        bot.legs.go(v(matrix::numbers(&a[1])), mode);
        ().into()
    }),
    ("AIConnection", "stepEscort", |vm, a| {
        let step = client(vm, &a[1]).map(Step::escort);
        begin(vm, a, step)
    }),
    ("AIConnection", "stepEngage", |vm, a| {
        let foe = client(vm, &a[1]);
        let bot = bot(vm, a);
        let same = matches!(&bot.step, Some(Step::Engage(now)) if Some(now.client) == foe);
        if same && bot.status == Status::InProgress {
            return ().into();
        }
        begin(vm, a, foe.map(Step::engage))
    }),
    ("AIConnection", "stepRangeObject", |vm, a| {
        let Some(object) = vm.host.find(&a[1]) else {
            return begin(vm, a, None);
        };
        let shot = vm.host.find(&a[2]);
        let limits = [number(a, 3, 0.), number(a, 4, 0.)];
        begin(vm, a, Some(Step::range(object, shot, limits, point(a, 5))))
    }),
    ("AIConnection", "stepIdle", |vm, a| {
        let step = point(a, 1).map(Step::idle);
        begin(vm, a, step)
    }),
    ("AIConnection", "stepJet", |vm, a| {
        let step = point(a, 1).map(|goal| Step::Jet { goal });
        begin(vm, a, step)
    }),
    ("AIConnection", "getStepStatus", |vm, a| {
        match bot(vm, a).status {
            Status::InProgress => "InProgress",
            Status::Failed => "Failed",
            Status::Finished => "Finished",
        }
        .into()
    }),
    ("AIConnection", "getStepName", |vm, a| {
        let step = bot(vm, a).step.as_ref();
        step.map_or("NONE", Step::name).into()
    }),
    // A path that a mission maker drew. Without one there is none.
    ("AIConnection", "setPath", |_, _| ().into()),
    ("AIConnection", "isMountingVehicle", |vm, a| {
        (bot(vm, a).legs.mode == Mode::Mount).into()
    }),
    ("AIConnection", "getPathDistance", |vm, a| {
        let to = v(matrix::numbers(&a[1]));
        let own = feet(vm, this(a));
        let from = point(a, 2).or(own.map(|(_, feet)| feet));
        let Some(from) = from else {
            return (-1).into();
        };
        vm.path_distance(own.map(|(body, _)| body), from, to).into()
    }),
    ("AIConnection", "pathDistRemaining", |vm, a| {
        let most = number(a, 1, 0.);
        let own = feet(vm, this(a)).map_or(V::default(), |(_, feet)| feet);
        bot(vm, a).legs.remaining(own, most).into()
    }),
    ("AIConnection", "getLOSLocation", |vm, a| {
        let target = v(matrix::numbers(&a[1]));
        let limits = [number(a, 2, 0.), number(a, 3, 1e6)];
        let own = feet(vm, this(a)).map_or(target, |(_, feet)| feet);
        let near = point(a, 4).unwrap_or(own);
        (&*text(vm.place_with_view(target, limits, near))).into()
    }),
    ("AIConnection", "getHideLocation", |vm, a| {
        let [target, near] = [1, 3].map(|i| v(matrix::numbers(&a[i])));
        let (range, away) = (number(a, 2, 0.), number(a, 4, 0.));
        (&*text(vm.hidden_place(target, range, near, away))).into()
    }),
    // Fighting.
    ("AIConnection", "setEngageTarget", |vm, a| {
        let foe = client(vm, &a[1]);
        vm.fight_client(this(a), foe);
        ().into()
    }),
    ("AIConnection", "getEngageTarget", |vm, a| {
        id_or_none(bot(vm, a).foe)
    }),
    ("AIConnection", "setTargetObject", |vm, a| {
        let object = vm.host.find(&a[1]);
        let object = object.filter(|id| vm.host.is_a(*id, "GameBase"));
        let kind = a.get(3).map_or("Destroy", |kind| kind);
        let kind = KINDS
            .iter()
            .position(|name| name.eq_ignore_ascii_case(kind));
        let prey = object.map(|object| Prey {
            object,
            range: number(a, 2, 30.),
            kind: kind.unwrap_or(0),
        });
        let bot = bot(vm, a);
        let same = |old: &Prey| prey.is_some_and(|new| new.object == old.object);
        if !bot.prey.as_ref().is_some_and(same) {
            bot.fight.reset();
        }
        bot.prey = prey;
        ().into()
    }),
    ("AIConnection", "getTargetObject", |vm, a| {
        id_or_none(bot(vm, a).prey.map(|prey| prey.object))
    }),
    ("AIConnection", "targetInSight", |vm, a| {
        bot(vm, a).fight.in_sight.into()
    }),
    ("AIConnection", "targetInRange", |vm, a| {
        bot(vm, a).fight.in_range.into()
    }),
    // Shot, best and greatest distance, ticks to hold the trigger, energy
    // that it needs and how far it may miss.
    ("AIConnection", "setWeaponInfo", |vm, a| {
        let shot = vm.host.find(&a[1]);
        let weapon = &mut bot(vm, a).fight.weapon;
        weapon.shot = shot;
        weapon.name = a[1].clone();
        (weapon.near, weapon.far) = (number(a, 2, 20.), number(a, 3, 75.));
        weapon.trigger = number(a, 4, 1.) as i32;
        weapon.energy = number(a, 5, 0.);
        weapon.error = number(a, 6, 1.);
        ().into()
    }),
    ("AIConnection", "setVictim", |vm, a| {
        let now = vm.host.time;
        let pair = client(vm, &a[1]).zip(vm.host.find(&a[2]));
        if let Some((client, corpse)) = pair {
            bot(vm, a).victim = Some((client, corpse, now));
        }
        ().into()
    }),
    ("AIConnection", "getVictimCorpse", |vm, a| {
        id_or_none(bot(vm, a).victim.map(|(_, corpse, _)| corpse))
    }),
    ("AIConnection", "getVictimTime", |vm, a| {
        bot(vm, a).victim.map_or(0, |(_, _, time)| time).into()
    }),
    // Senses.
    ("AIConnection", "hasLOSToClient", |vm, a| {
        sight(vm, a).0.into()
    }),
    ("AIConnection", "getClientLOSTime", |vm, a| {
        sight(vm, a).1.into()
    }),
    ("AIConnection", "getDetectLocation", |vm, a| {
        (&*text(sight(vm, a).2)).into()
    }),
    ("AIConnection", "clientDetected", |vm, a| {
        if let Some(other) = client(vm, &a[1]) {
            vm.notice(this(a), other);
        }
        ().into()
    }),
    ("AIConnection", "setDetectPeriod", |vm, a| {
        bot(vm, a).watch_period = to_int(&a[1]);
        ().into()
    }),
    ("AIConnection", "getDetectPeriod", |vm, a| {
        bot(vm, a).watch_period.into()
    }),
    ("AIConnection", "setBlinded", |vm, a| {
        vm.blind(this(a), to_int(&a[1]));
        ().into()
    }),
    ("AIConnection", "setDangerLocation", |vm, a| {
        let ticks = a.get(2).map_or(DANGER, |ticks| to_int(ticks) as i32);
        vm.evade(this(a), v(matrix::numbers(&a[1])), ticks);
        ().into()
    }),
    ("AIConnection", "aimAt", |vm, a| {
        let time = a.get(2).map(|time| to_int(time) as i32);
        let time = time.filter(|time| *time > 0).map_or(GLANCE, |t| t as u32);
        let spot = v(matrix::numbers(&a[1]));
        vm.glance(this(a), spot, time).into()
    }),
    ("AIConnection", "getAimLocation", |vm, a| {
        (&*text(bot(vm, a).look)).into()
    }),
    // Keys.
    ("AIConnection", "pressFire", |vm, a| {
        bot(vm, a).fight.hold = a.get(1).map_or(1, |ticks| to_int(ticks) as i32);
        ().into()
    }),
    ("AIConnection", "pressJump", |vm, a| press(vm, a, JUMP)),
    ("AIConnection", "pressJet", |vm, a| press(vm, a, JET)),
    ("AIConnection", "pressGrenade", |vm, a| {
        press(vm, a, GRENADE)
    }),
    ("AIConnection", "pressMine", |vm, a| press(vm, a, MINE)),
    // Vehicles.
    ("AIConnection", "setTurretMounted", |vm, a| {
        let turret = vm.host.find(&a[1]);
        bot(vm, a).turret = turret;
        ().into()
    }),
    ("AIConnection", "setPilotDestination", |vm, a| {
        let pilot = &mut bot(vm, a).pilot;
        pilot.goal = v(matrix::numbers(&a[1]));
        pilot.speed = number(a, 2, 1.).clamp(0., 1.);
        ().into()
    }),
    ("AIConnection", "setPilotAim", |vm, a| {
        bot(vm, a).pilot.aim = v(matrix::numbers(&a[1]));
        ().into()
    }),
    ("AIConnection", "setPilotPitchRange", |vm, a| {
        bot(vm, a).pilot.tilt = [1, 2, 3].map(|i| number(a, i, 0.));
        ().into()
    }),
];
fn press(vm: &mut Vm<Sim>, a: &[Rc<str>], key: usize) -> Value {
    bot(vm, a).keys[key] = true;
    ().into()
}
