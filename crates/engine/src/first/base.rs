//! What scripts can do with everything that has a place: teams, power, damage
//! and animations. Each rule comes from the original program.
use super::{
    functions::{id_text, number, text_of, truth, FAILED},
    world::{self, State, Thread, World},
};
use crate::{
    matrix,
    vm::{number::to_int, Native, Value, Vm},
};
use std::rc::Rc;

/// The parts of `maxDamage` from which on a shape is disabled and destroyed.
const DAMAGE_LEVELS: [f32; 2] = [0.5, 0.75];
/// Shapes that react to power, and that can be active.
const POWERED: [&str; 4] = ["StaticShape", "Turret", "Sensor", "Moveable"];

type Row = (&'static str, usize, usize, Native<World>);

pub(super) const TABLE: &[Row] = &[
    ("getPosition", 1, 1, |vm, a| {
        vector(vm, &a[0], |base| base.position)
    }),
    ("getRotation", 1, 1, |vm, a| {
        vector(vm, &a[0], |base| base.rotation)
    }),
    ("setPosition", 2, 2, |vm, a| {
        change(vm, &a[0], |base| base.position = matrix::numbers(&a[1]))
    }),
    ("setRotation", 2, 2, |vm, a| {
        change(vm, &a[0], |base| base.rotation = matrix::numbers(&a[1]))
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
    // Damage and energy.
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
                thread.sequence = name.clone();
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
    let name = if is_active {
        "onActivate"
    } else {
        "onDeactivate"
    };
    world::callback(vm, id, name, &[]);
}

/// The damage from which on a shape is disabled and destroyed.
fn levels(vm: &Vm<World>, data: u32) -> [f32; 2] {
    let world = &vm.host;
    let most = world.number(data, "maxDamage");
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
pub(super) fn set_damage(vm: &mut Vm<World>, id: u32, damage: f32) {
    let Some(data) = vm.host.data(id) else {
        return;
    };
    let most = vm.host.number(data, "maxDamage");
    let [disabled, destroyed] = levels(vm, data);
    let has_states = POWERED.iter().any(|class| vm.host.is_a(id, class));
    let base = vm.host.base_mut(id).unwrap();
    base.damage = damage.max(0.).min(most);
    if !has_states {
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
    }
    let name = format!("on{}", state_name(state));
    world::callback(vm, id, &name, &[]);
}
