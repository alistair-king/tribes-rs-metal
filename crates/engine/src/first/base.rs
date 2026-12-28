//! What scripts can do with everything that has a place: teams, power, damage
//! and animations. Each rule comes from the original program.
use super::{
    collision::dot,
    effects::{self, UP},
    functions::{id_text, number, text_of, truth, FAILED},
    moving, ray, shots, space, vehicles,
    world::{self, State, Thread, World},
};
use crate::{
    matrix::{self, Vector},
    vm::{number::to_int, Native, Value, Vm},
};
use std::rc::Rc;

/// The parts of `maxDamage` from which on a shape is disabled and destroyed.
const DAMAGE_LEVELS: [f32; 2] = [0.5, 0.75];
/// Shapes that react to power, and that can be active.
const POWERED: [&str; 4] = ["StaticShape", "Turret", "Sensor", "Moveable"];

/// What explosions can damage.
pub(super) const BREAKABLE: [&str; 7] = [
    "Player",
    "Moveable",
    "StaticShape",
    "Turret",
    "Sensor",
    "Mine",
    "Flier",
];

type Row = (&'static str, usize, usize, Native<World>);

pub(super) const TABLE: &[Row] = &[
    ("getPosition", 1, 1, |vm, a| {
        vector(vm, &a[0], |base| base.position)
    }),
    ("getRotation", 1, 1, |vm, a| {
        vector(vm, &a[0], |base| base.rotation)
    }),
    ("setPosition", 2, 2, |vm, a| {
        moved(vm, &a[0], |base| base.position = matrix::numbers(&a[1]))
    }),
    ("setRotation", 2, 2, |vm, a| {
        moved(vm, &a[0], |base| base.rotation = matrix::numbers(&a[1]))
    }),
    ("getTeam", 1, 1, |vm, a| {
        if let Some(base) = base(vm, &a[0]) {
            return base.team.into();
        }
        let client = vm.host.server.client(&a[0]);
        client.map_or(-1, |client| client.team).into()
    }),
    ("setTeam", 2, 2, |vm, a| {
        let team = to_int(&a[1]) as i32;
        if let Some(id) = vm.host.object(&a[0]) {
            set_team(vm, id, team);
            return "True".into();
        }
        if let Some(client) = vm.host.server.client(&a[0]) {
            super::client::set_team(vm, client.id, team);
        }
        FAILED.into()
    }),
    ("getDataName", 1, 1, |vm, a| {
        let id = vm.host.object(&a[0]);
        let data = id.and_then(|id| vm.host.data(id));
        data.map_or("".into(), |data| vm.host.name(data)).into()
    }),
    ("getMapName", 1, 1, |vm, a| {
        base(vm, &a[0])
            .map_or("".into(), |base| base.map_name.clone())
            .into()
    }),
    ("setMapName", 2, 2, |vm, a| {
        change(vm, &a[0], |base| base.map_name = a[1].clone())
    }),
    ("virtual", 2, usize::MAX, |vm, a| {
        let id = vm.host.object(&a[0]);
        let result = id.and_then(|id| world::callback(vm, id, &a[1], &a[2..]));
        result.unwrap_or_default().into()
    }),
    ("testPosition", 2, 2, |vm, a| {
        let id = vm.host.object(&a[0]);
        text_of(id.is_some_and(|id| vehicles::fits(vm, id, matrix::numbers(&a[1]))))
    }),
    ("getOwnerClient", 1, 1, |vm, a| {
        client_text(base(vm, &a[0]).map(|base| base.owner))
    }),
    ("getControlClient", 1, 1, |vm, a| {
        client_text(base(vm, &a[0]).map(|base| base.control))
    }),
    // Power and activity.
    ("generatePower", 2, 2, |vm, a| {
        let Some(id) = vm.host.object(&a[0]) else {
            return "False".into();
        };
        generate_power(vm, id, truth(&a[1]));
        "True".into()
    }),
    ("isPowered", 1, 1, |vm, a| {
        text_of(base(vm, &a[0]).is_some_and(|base| base.power > 0))
    }),
    ("isActive", 1, 1, |vm, a| {
        text_of(base(vm, &a[0]).is_some_and(|base| base.is_active))
    }),
    ("setActive", 2, 2, |vm, a| {
        let Some(id) = vm.host.object(&a[0]) else {
            return "False".into();
        };
        set_active(vm, id, truth(&a[1]));
        text_of(vm.host.base(id).is_some_and(|base| base.is_active))
    }),
    ("throw", 4, 4, |vm, a| {
        let [thing, by] = [0, 1].map(|i| vm.host.object(&a[i]));
        let both = thing.zip(by);
        if let Some((thing, by)) = both {
            space::throw(vm, thing, by, number(&a[2]), truth(&a[3]));
        }
        text_of(both.is_some())
    }),
    ("getLOSInfo", 2, 3, ray::LOOK),
    ("applyRadiusDamage", 6, 6, |vm, a| {
        let [radius, value, force] = [2, 3, 4].map(|i| number(&a[i]));
        let (kind, by) = (to_int(&a[0]) as i32, to_int(&a[5]));
        explode(vm, kind, matrix::numbers(&a[1]), [radius, value, force], by);
        "true".into()
    }),
    ("getRadius", 1, 1, |vm, a| {
        base(vm, &a[0]).map_or("false".into(), |base| base.radius.into())
    }),
    ("isAtRest", 1, 1, |vm, a| {
        text_of(base(vm, &a[0]).is_some_and(|base| base.is_resting))
    }),
    ("activateShield", 2, 3, |_, _| "True".into()),
    // Nobody sees or hears these on a server.
    ("startFadeIn", 1, 1, |_, _| "True".into()),
    ("startFadeOut", 1, 1, |_, _| "True".into()),
    ("playSound", 2, 3, |_, _| "True".into()),
    // Damage and energy.
    ("applyDamage", 7, 7, |vm, a| {
        let Some(id) = vm.host.object(&a[0]) else {
            return "False".into();
        };
        let [place, way, push] = [3, 4, 5].map(|i| matrix::numbers(&a[i]));
        let (kind, by) = (to_int(&a[1]) as i32, to_int(&a[6]));
        hurt(vm, id, kind, number(&a[2]), place, [way, push], by);
        "True".into()
    }),
    ("getDamageLevel", 1, 1, |vm, a| {
        base(vm, &a[0]).map_or(0., |base| base.damage).into()
    }),
    ("setDamageLevel", 2, 2, |vm, a| {
        let Some(id) = vm.host.object(&a[0]) else {
            return "False".into();
        };
        set_damage(vm, id, number(&a[1]));
        "True".into()
    }),
    ("getDamageState", 1, 1, |vm, a| {
        let state = base(vm, &a[0]).map(|base| base.state);
        state.map_or("0", state_name).into()
    }),
    ("getDisabledDamage", 1, 1, |vm, a| {
        let data = vm.host.object(&a[0]).and_then(|id| vm.host.data(id));
        match data {
            Some(data) => levels(vm, data)[0].into(),
            None => "false".into(),
        }
    }),
    ("repairDamage", 2, 2, |vm, a| {
        let amount = number(&a[1]);
        change(vm, &a[0], |base| {
            if base.damage != 0. && amount > 0. {
                base.repairs += amount;
            }
        })
    }),
    ("getAutoRepairRate", 1, 1, |vm, a| {
        base(vm, &a[0]).map_or(0., |base| base.repair_rate).into()
    }),
    ("setAutoRepairRate", 2, 2, |vm, a| {
        change(vm, &a[0], |base| base.repair_rate = number(&a[1]))
    }),
    ("getEnergy", 1, 1, |vm, a| {
        base(vm, &a[0]).map_or(0., |base| base.energy).into()
    }),
    ("setEnergy", 2, 2, |vm, a| {
        let data = vm.host.object(&a[0]).and_then(|id| vm.host.data(id));
        let most = data.map_or(0., |data| vm.host.number(data, "maxEnergy"));
        change(vm, &a[0], |base| {
            base.energy = number(&a[1]).min(most).max(0.);
        })
    }),
    ("setRechargeRate", 2, 2, |vm, a| {
        let Some(id) = vm.host.object(&a[0]) else {
            return "False".into();
        };
        vm.host.set_native(id, world::RECHARGE, a[1].clone());
        "True".into()
    }),
    ("setIsTarget", 2, 2, |vm, a| {
        change(vm, &a[0], |base| base.is_target = truth(&a[1]))
    }),
    // Animations.
    ("playSequence", 2, 3, |vm, a| {
        thread(vm, a, |thread| {
            if let Some(name) = a.get(2) {
                if thread.is_playing && thread.sequence.eq_ignore_ascii_case(name) {
                    return;
                }
                *thread = Thread {
                    sequence: name.clone(),
                    ..Thread::default()
                };
            }
            thread.is_playing = true;
        })
    }),
    ("pauseSequence", 2, 2, |vm, a| {
        thread(vm, a, |thread| thread.is_playing = false)
    }),
    ("stopSequence", 2, 2, |vm, a| {
        thread(vm, a, |thread| *thread = Thread::default())
    }),
    ("setSequenceDirection", 3, 3, |vm, a| {
        thread(vm, a, |thread| thread.is_backward = !truth(&a[2]))
    }),
];

fn base<'a>(vm: &'a Vm<World>, text: &str) -> Option<&'a world::Base> {
    vm.host.base(vm.host.object(text)?)
}
fn change(vm: &mut Vm<World>, text: &str, change: impl FnOnce(&mut world::Base)) -> Value {
    let id = vm.host.object(text);
    let base = id.and_then(|id| vm.host.base_mut(id));
    let known = base.is_some();
    base.map(change);
    text_of(known)
}
/// Put something elsewhere. Loose things start to fall.
fn moved(vm: &mut Vm<World>, text: &str, how: impl FnOnce(&mut world::Base)) -> Value {
    if let Some(id) = vm.host.object(text) {
        let is_loose = ["Player", "Item", "Mine", "ObserverCamera"];
        let is_loose = is_loose.iter().any(|class| vm.host.is_a(id, class));
        vm.host.is_changed |= !is_loose;
    }
    change(vm, text, |base| {
        how(base);
        base.is_resting = false;
    })
}
fn vector(vm: &Vm<World>, text: &str, which: impl FnOnce(&world::Base) -> matrix::Vector) -> Value {
    matrix::print(&base(vm, text).map_or([0.; 3], which)).into()
}
fn client_text(client: Option<u32>) -> Value {
    let client = client.filter(|client| *client != 0);
    client.map_or(FAILED.into(), Value::from)
}
fn thread(vm: &mut Vm<World>, args: &[Rc<str>], what: impl FnOnce(&mut Thread)) -> Value {
    let slot = to_int(&args[1]) as usize;
    change(vm, &args[0], |base| {
        if let Some(thread) = base.threads.get_mut(slot) {
            what(thread);
        }
    })
}

/// The object is in its group now, so it gets its team and its power.
pub(super) fn join_group(vm: &mut Vm<World>, id: u32) {
    let is_powered = POWERED.iter().any(|class| vm.host.is_a(id, class));
    if is_powered {
        world::callback(vm, id, "onEnabled", &[]);
    }
    let makes_power = |vm: &Vm<World>, id| vm.host.base(id).is_some_and(|base| base.is_generator);
    if makes_power(vm, id) {
        add_power(vm, id, id, true);
    }
    let around: Vec<_> = vm.host.groups(id).collect();
    for group in &around {
        for other in vm.host.members(Some(*group)).to_vec() {
            if makes_power(vm, other) {
                add_power(vm, id, other, true);
            }
        }
    }
    if makes_power(vm, id) {
        power_group(vm, around.first().copied(), id, true);
    }
    if let Some(team) = world::team_of(vm, id) {
        set_team(vm, id, team);
    }
}
pub(super) fn set_team(vm: &mut Vm<World>, id: u32, team: i32) {
    let Some(base) = vm.host.base_mut(id) else {
        return;
    };
    let old = std::mem::replace(&mut base.team, team);
    let owner = base.owner;
    if old == team {
        return;
    }
    world::callback(vm, id, "onSetTeam", &[old.to_string().into()]);
    if owner != 0 {
        super::client::set_team(vm, owner, team);
    }
}

fn generate_power(vm: &mut Vm<World>, id: u32, is_on: bool) {
    let Some(base) = vm.host.base_mut(id) else {
        return;
    };
    if std::mem::replace(&mut base.is_generator, is_on) != is_on {
        power_group(vm, vm.host.group(id), id, is_on);
    }
}
/// A generator changed. Everything in its group and the groups inside gets
/// power from it or loses it.
pub(super) fn power_group(vm: &mut Vm<World>, group: Option<u32>, generator: u32, is_on: bool) {
    let Some(group) = group else {
        return;
    };
    for member in vm.host.members(Some(group)).to_vec() {
        if vm.host.base(member).is_some() {
            add_power(vm, member, generator, is_on);
        } else if vm.host.is_set(member) {
            power_group(vm, Some(member), generator, is_on);
        }
    }
}
fn add_power(vm: &mut Vm<World>, id: u32, generator: u32, is_on: bool) {
    let base = vm.host.base_mut(id).unwrap();
    match (is_on, base.power) {
        (true, _) => base.power += 1,
        (false, 0) => return,
        (false, _) => base.power -= 1,
    }
    let is_on = if base.power > 0 { "True" } else { "False" };
    let is_enabled = base.state == State::Enabled;
    if is_enabled && POWERED.iter().any(|class| vm.host.is_a(id, class)) {
        world::callback(vm, id, "onPower", &[is_on.into(), id_text(generator)]);
    }
}
pub(super) fn set_active(vm: &mut Vm<World>, id: u32, is_active: bool) {
    let Some(base) = vm.host.base_mut(id) else {
        return;
    };
    if base.is_active == is_active || base.state != State::Enabled {
        return;
    }
    base.is_active = is_active;
    if !is_active {
        moving::stop(&mut vm.host, id);
    }
    let name = if is_active {
        "onActivate"
    } else {
        "onDeactivate"
    };
    world::callback(vm, id, name, &[]);
}

/// Tell the scripts about damage. They decide what it does. `ways` are the
/// direction it comes from and the push.
pub(super) fn hurt(
    vm: &mut Vm<World>,
    id: u32,
    kind: i32,
    value: f32,
    place: Vector,
    ways: [Vector; 2],
    by: u32,
) {
    let mut args: Vec<Rc<str>> = vec![kind.to_string().into(), value.to_string().into()];
    args.extend(
        [place, ways[0], ways[1]]
            .iter()
            .map(|v| matrix::print(v).into()),
    );
    if vm.host.is_a(id, "Player") {
        args.extend(hit_place(&vm.host, id, place).map(Rc::from));
    }
    args.push(id_text(by));
    world::callback(vm, id, "onDamage", &args);
}
/// Damage to everything around that isn't behind something. It gets less
/// with the distance, and so does the push.
pub(super) fn explode(
    vm: &mut Vm<World>,
    kind: i32,
    from: Vector,
    [radius, value, force]: [f32; 3],
    by: u32,
) {
    for id in vm.host.all(&BREAKABLE).collect::<Vec<_>>() {
        if vm.host.base(id).is_none() {
            continue;
        }
        let [low, high] = vm.host.bounds(id);
        let away: Vector = std::array::from_fn(|i| (low[i] + high[i]) * 0.5 - from[i]);
        let size = (0..3).map(|i| high[i] - low[i]).fold(0., f32::max);
        let distance = (dot(away, away).sqrt() - size).max(1.);
        if distance >= radius {
            continue;
        }
        let part = (radius - distance) / radius * exposed(&vm.host, id, from);
        if part > 0. {
            let way = away.map(|n| n / distance);
            let push = way.map(|n| n * force * part);
            hurt(vm, id, kind, value * part, from, [way, push], by);
        }
    }
}
/// How much of an object can be seen from a place, from 0 to 1. Four points
/// count for a player: two in the middle and two at the sides.
fn exposed(world: &World, id: u32, from: Vector) -> f32 {
    let is_player = world.is_a(id, "Player");
    // For players only other players count, and not things that lie around.
    let loose = if is_player {
        &["Player"]
    } else {
        &ray::LOOSE[..]
    };
    let sees = |to: Vector| {
        let hit = ray::cast_to(world, from, to, id, loose);
        // What explodes doesn't hide what is around it.
        hit.is_none_or(|hit| hit.part == 0.)
    };
    let [low, high] = world.bounds(id);
    let middle: Vector = std::array::from_fn(|i| (low[i] + high[i]) * 0.5);
    if !is_player {
        return f32::from(u8::from(sees(middle)));
    }
    let height = high[2] - low[2];
    let turned = world.place(id).rotation;
    let side = (high[0] - low[0]) * 0.25;
    let points = [(0., 0.25), (0., 0.75), (-side, 0.625), (side, 0.625)];
    let seen = points.iter().filter(|(side, up)| {
        let [x, y, _] = matrix::apply(turned, [*side, 0., 0.]);
        sees([middle[0] + x, middle[1] + y, low[2] + height * up])
    });
    seen.count() as f32 * 0.25
}
/// Which part of a player a place belongs to: the height, and the side.
fn hit_place(world: &World, id: u32, place: Vector) -> [&'static str; 2] {
    let (at, data) = (world.place(id), world.data(id));
    let away: Vector = std::array::from_fn(|i| place[i] - at.position[i]);
    let [x, y, z] = matrix::apply(matrix::transpose(at.rotation), away);
    let value = |field| data.map_or(0., |data| world.number(data, field));
    let part = z / value("boxNormalHeight");
    if part <= value("boxNormalHeadPercentage") {
        let height = if part <= value("boxNormalTorsoPercentage") {
            "legs"
        } else {
            "torso"
        };
        let side = match (y >= 0., x <= 0.) {
            (true, true) => "front_left",
            (true, false) => "front_right",
            (false, true) => "back_left",
            (false, false) => "back_right",
        };
        return [height, side];
    }
    let end = |field, size| (value(field) - 0.5) * value(size);
    let row = if y < end("boxHeadBackPercentage", "boxWidth") {
        0
    } else if y <= end("boxHeadFrontPercentage", "boxWidth") {
        1
    } else {
        2
    };
    let column = if x < end("boxHeadLeftPercentage", "boxDepth") {
        0
    } else if x <= end("boxHeadRightPercentage", "boxDepth") {
        1
    } else {
        2
    };
    let sides = [
        ["left_back", "middle_back", "right_back"],
        ["left_middle", "middle_middle", "right_middle"],
        ["left_front", "middle_front", "right_front"],
    ];
    ["head", sides[row][column]]
}
/// The damage from which on a shape is disabled and destroyed.
fn levels(vm: &Vm<World>, data: u32) -> [f32; 2] {
    let world = &vm.host;
    let most = world.max_damage(data);
    let text = world.text(data, "damageLevel").replace(',', " ");
    let parts = if text.is_empty() {
        DAMAGE_LEVELS
    } else {
        matrix::numbers(&text)
    };
    parts.map(|part| part * most)
}
fn state_name(state: State) -> &'static str {
    match state {
        State::Enabled => "Enabled",
        State::Disabled => "Disabled",
        State::Destroyed => "Destroyed",
    }
}
/// Whether it is gone once it is destroyed.
fn is_one_off(world: &World, id: u32) -> bool {
    world.is_a(id, "Mine") || world.is_a(id, "Flier")
}
pub(super) fn set_damage(vm: &mut Vm<World>, id: u32, damage: f32) {
    let Some(data) = vm.host.data(id) else {
        return;
    };
    let most = vm.host.max_damage(data);
    let [disabled, destroyed] = levels(vm, data);
    let has_states =
        POWERED.iter().any(|class| vm.host.is_a(id, class)) || is_one_off(&vm.host, id);
    let base = vm.host.base_mut(id).unwrap();
    base.damage = damage.max(0.).min(most);
    if !has_states {
        if base.damage >= most && vm.host.is_a(id, "Player") {
            super::inventory::kill(vm, id);
        }
        return;
    }
    let state = if base.damage >= destroyed {
        base.damage = most;
        State::Destroyed
    } else if base.damage >= disabled {
        State::Disabled
    } else {
        State::Enabled
    };
    if std::mem::replace(&mut base.state, state) == state {
        return;
    }
    if state != State::Enabled {
        base.is_active = false;
        moving::stop(&mut vm.host, id);
    }
    let name = format!("on{}", state_name(state));
    world::callback(vm, id, &name, &[]);
    if state == State::Destroyed && !vm.host.is_a(id, "Mine") {
        let explosion = vm.host.text(data, "explosionId").to_owned();
        let middle = super::sensors::middle(&vm.host, id);
        effects::explosion(vm, &explosion, middle, UP, 1);
    }
    // Nothing stays of a vehicle.
    if state == State::Destroyed && vm.host.is_a(id, "Flier") {
        world::delete(vm, id);
        return;
    }
    // Mines and hand grenades blow up then.
    if state == State::Destroyed && vm.host.is_a(id, "Mine") {
        shots::explode(vm, id, data, UP);
        world::delete(vm, id);
    }
}
