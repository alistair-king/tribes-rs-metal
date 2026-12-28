//! What players carry and hold, and the functions of scripts for players and
//! items.
use super::{
    functions::{id_text, number, text_of, truth, FAILED},
    player::Player,
    world::{self, Base, World},
};
use crate::{
    matrix,
    vm::{number::to_int, Level, Native, Value, Vm},
};
use std::{collections::BTreeMap, rc::Rc};

/// Places on a player where something can be mounted.
const SLOTS: usize = 8;

#[derive(Default)]
pub(super) struct Gear {
    /// How many of each item, by its data block.
    counts: BTreeMap<u32, i32>,
    mounted: [Option<Mounted>; SLOTS],
    is_dead: bool,
    flash: f32,
    /// How well sensors can see the player, from the jammers around.
    suppression: i32,
    /// The vehicle and the seat in it.
    mount: Option<(u32, i32)>,
    animation: i32,
}
impl Gear {
    pub fn is_dead(&self) -> bool {
        self.is_dead
    }
    pub fn is_mounted(&self) -> bool {
        self.mount.is_some()
    }
}
struct Mounted {
    item: u32,
    is_triggered: bool,
}

type Row = (&'static str, usize, usize, Native<World>);

pub(super) const PLAYER: &[Row] = &[
    ("getClient", 1, 1, |vm, a| {
        let base = vm.host.object(&a[0]).and_then(|id| vm.host.base(id));
        let owner = base.map(|base| base.owner).filter(|owner| *owner != 0);
        owner.map_or(FAILED.into(), Value::from)
    }),
    ("getArmor", 1, 1, |vm, a| {
        let data = player(vm, &a[0]).and_then(|id| vm.host.data(id));
        data.map_or("False".into(), |data| vm.host.name(data))
            .into()
    }),
    ("setArmor", 2, 2, |vm, a| {
        let (Some(id), Some(armor)) = (player(vm, &a[0]), vm.host.find_data(&a[1])) else {
            return "False".into();
        };
        vm.host.base_mut(id).unwrap().data = Some(armor);
        "True".into()
    }),
    // Items.
    ("getItemCount", 2, 2, |vm, a| count(vm, a).into()),
    ("setItemCount", 3, 3, |vm, a| {
        set_count(vm, a, |_| to_int(&a[2]) as i32)
    }),
    ("incItemCount", 2, 3, |vm, a| {
        set_count(vm, a, |old| old + more(a))
    }),
    ("decItemCount", 2, 3, |vm, a| {
        set_count(vm, a, |old| old - more(a))
    }),
    ("getItemClassCount", 2, 2, |vm, a| {
        let Some(gear) = gear(vm, &a[0]) else {
            return "0".into();
        };
        let counts = gear.counts.iter().filter(|(_, count)| **count > 0);
        let has_class = |item: u32| vm.host.text(item, "className").eq_ignore_ascii_case(&a[1]);
        counts.filter(|(item, _)| has_class(**item)).count().into()
    }),
    ("useItem", 2, 2, |vm, a| run_if_there(vm, a, "onUse")),
    ("dropItem", 2, 2, |vm, a| run_if_there(vm, a, "onDrop")),
    ("deployItem", 2, 3, |vm, a| run_if_there(vm, a, "onDeploy")),
    // What is mounted.
    ("mountItem", 3, 4, |vm, a| {
        let (Some(id), Some(item)) = (player(vm, &a[0]), item(vm, &a[1])) else {
            return "False".into();
        };
        match slot(vm, &a[2]) {
            Some(slot) => text_of(mount(vm, id, item, slot)),
            None => "False".into(),
        }
    }),
    ("unmountItem", 2, 2, |vm, a| {
        let place = player(vm, &a[0]).zip(slot(vm, &a[1]));
        text_of(place.is_some_and(|(id, slot)| unmount(vm, id, slot)))
    }),
    ("getMountedItem", 2, 2, |vm, a| {
        let slot = slot(vm, &a[1]);
        let item = mounted(vm, &a[0], slot).map(|mounted| mounted.item);
        item.map_or(FAILED.into(), |item| vm.host.name(item)).into()
    }),
    ("getItemState", 2, 2, |vm, a| {
        let slot = slot(vm, &a[1]);
        let is_mounted = mounted(vm, &a[0], slot).is_some();
        if is_mounted { "Activate" } else { "False" }.into()
    }),
    ("trigger", 2, 3, |vm, a| {
        let place = player(vm, &a[0]).zip(slot(vm, &a[1]));
        let base = place.and_then(|(id, slot)| Some((vm.host.base_mut(id)?, slot)));
        let Some((base, slot)) = base else {
            return "False".into();
        };
        if let Some(mounted) = &mut base.gear.mounted[slot] {
            let is_on = a.get(2).map(|text| truth(text));
            mounted.is_triggered = is_on.unwrap_or(!mounted.is_triggered);
        }
        "True".into()
    }),
    ("isTriggered", 2, 2, |vm, a| {
        let slot = slot(vm, &a[1]);
        text_of(mounted(vm, &a[0], slot).is_some_and(|mounted| mounted.is_triggered))
    }),
    // The player itself.
    ("isDead", 1, 1, |vm, a| {
        text_of(gear(vm, &a[0]).is_some_and(|gear| gear.is_dead))
    }),
    ("kill", 1, 1, |vm, a| {
        let Some(id) = player(vm, &a[0]) else {
            return "False".into();
        };
        let data = vm.host.data(id);
        let most = data.map_or(0., |data| vm.host.max_damage(data));
        let base = vm.host.base_mut(id).unwrap();
        if !std::mem::replace(&mut base.gear.is_dead, true) {
            base.damage = most;
            world::callback(vm, id, "onKilled", &[]);
        }
        "True".into()
    }),
    ("setAnimation", 2, 2, |vm, a| {
        change(vm, &a[0], |gear| gear.animation = to_int(&a[1]) as i32);
        "True".into()
    }),
    ("getDamageFlash", 1, 1, |vm, a| {
        gear(vm, &a[0]).map_or(0., |gear| gear.flash).into()
    }),
    ("setDamageFlash", 2, 2, |vm, a| {
        change(vm, &a[0], |gear| gear.flash = number(&a[1]).clamp(0., 1.))
    }),
    ("getSensorSupression", 1, 1, |vm, a| {
        gear(vm, &a[0]).map_or(0, |gear| gear.suppression).into()
    }),
    ("setSensorSupression", 2, 2, |vm, a| {
        change(vm, &a[0], |gear| gear.suppression = to_int(&a[1]) as i32)
    }),
    ("getMountObject", 1, 1, |vm, a| {
        let mount = gear(vm, &a[0]).and_then(|gear| gear.mount);
        mount.map_or(FAILED.into(), |(vehicle, _)| vehicle.into())
    }),
    ("setMountObject", 3, 3, |vm, a| {
        let vehicle = vm.host.object(&a[1]);
        let seat = to_int(&a[2]) as i32;
        change(vm, &a[0], |gear| {
            gear.mount = vehicle.map(|vehicle| (vehicle, seat));
        })
    }),
    ("applyImpulse", 2, 2, |vm, a| {
        if let Some(id) = player(vm, &a[0]) {
            let mass = vm
                .host
                .data(id)
                .map_or(0., |data| vm.host.number(data, "mass"));
            let base = vm.host.base_mut(id).unwrap();
            let push = matrix::numbers::<3>(&a[1]).map(|n| n / mass.max(f32::MIN_POSITIVE));
            base.velocity = matrix::add(base.velocity, push);
        }
        "False".into()
    }),
    ("isExposed", 1, 1, |vm, a| {
        text_of(gear(vm, &a[0]).is_some_and(|gear| gear.mount.is_none()))
    }),
    ("isCrouching", 1, 1, |vm, a| {
        moves(vm, &a[0]).map_or(FAILED.into(), |player| text_of(player.is_crouching))
    }),
    ("isJetting", 1, 1, |vm, a| {
        text_of(moves(vm, &a[0]).is_some_and(|player| player.is_jetting))
    }),
    // In ticks.
    ("getLastContactCount", 1, 1, |vm, a| {
        moves(vm, &a[0]).map_or(FAILED.into(), |player| player.air_ticks.into())
    }),
    ("blowUp", 1, 1, |_, _| "True".into()),
    ("getNextMountedItem", 2, 2, |vm, a| {
        // There is no waiting yet, so nothing is next.
        slot(vm, &a[1]);
        FAILED.into()
    }),
    ("isAiControlled", 1, 1, |_, _| "False".into()),
];
pub(super) const ITEM: &[Row] = &[
    ("getItemData", 1, 1, |vm, a| {
        let data = dropped(vm, &a[0]).and_then(|id| vm.host.data(id));
        data.map_or(FAILED.into(), |data| vm.host.name(data)).into()
    }),
    ("getCount", 1, 1, |vm, a| {
        let count = dropped(vm, &a[0]).map(|id| vm.host.number(id, "count") as i32);
        count.unwrap_or(0).into()
    }),
    ("setCount", 2, 2, |vm, a| {
        native(vm, &a[0], "count", a[1].clone())
    }),
    ("isRotating", 1, 1, |vm, a| {
        text_of(dropped(vm, &a[0]).is_some_and(|id| vm.host.flag(id, "rotates")))
    }),
    ("setRotation", 2, 2, |vm, a| {
        native(vm, &a[0], "rotates", a[1].clone())
    }),
    ("hide", 2, 2, |vm, a| {
        native(vm, &a[0], "hidden", a[1].clone())
    }),
    ("getVelocity", 1, 1, |vm, a| {
        let id = vm.host.object(&a[0]);
        let base = id.and_then(|id| vm.host.base(id));
        matrix::print(&base.map_or([0.; 3], |base| base.velocity)).into()
    }),
    ("setVelocity", 2, 2, |vm, a| {
        let id = vm.host.object(&a[0]);
        let base = id.and_then(|id| vm.host.base_mut(id));
        let is_known = base.is_some();
        if let Some(base) = base {
            base.velocity = matrix::numbers(&a[1]);
            base.is_resting = false;
        }
        text_of(is_known)
    }),
];

/// A player by the number of the body or of the client.
fn player(vm: &Vm<World>, text: &str) -> Option<u32> {
    let is_player = |id: &u32| vm.host.is_a(*id, "Player");
    let own = || vm.host.server.client(text)?.owned;
    let body = vm.host.object(text).filter(is_player);
    body.or_else(|| own().filter(is_player))
}
/// An item by its name or its place in the list.
pub(super) fn item(vm: &Vm<World>, text: &str) -> Option<u32> {
    let text = text.trim_ascii_start();
    if text.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
        let place = usize::try_from(to_int(text) as i32).ok()?;
        return vm.host.all_data("ItemData").nth(place);
    }
    let block = vm.host.find_data(text);
    block.filter(|block| vm.host.is_a(*block, "ItemData"))
}
fn dropped(vm: &Vm<World>, text: &str) -> Option<u32> {
    vm.host.object(text).filter(|id| vm.host.is_item(*id))
}
fn native(vm: &mut Vm<World>, item: &str, field: &str, value: Rc<str>) -> Value {
    let id = dropped(vm, item);
    if let Some(id) = id {
        vm.host.set_native(id, field, value);
    }
    text_of(id.is_some())
}
fn slot(vm: &mut Vm<World>, text: &str) -> Option<usize> {
    let slot = usize::try_from(to_int(text) as i32).ok();
    let slot = slot.filter(|slot| *slot < SLOTS);
    if slot.is_none() {
        vm.print(Level::Warning, format!("invalid imageSlot {text}"));
    }
    slot
}
fn gear<'a>(vm: &'a Vm<World>, text: &str) -> Option<&'a Gear> {
    let base: &Base = vm.host.base(player(vm, text)?)?;
    Some(&base.gear)
}
fn moves<'a>(vm: &'a Vm<World>, text: &str) -> Option<&'a Player> {
    let base = vm.host.base(player(vm, text)?)?;
    base.body.as_ref().map(|body| &body.player)
}
fn change(vm: &mut Vm<World>, text: &str, change: impl FnOnce(&mut Gear)) -> Value {
    let id = player(vm, text);
    let base = id.and_then(|id| vm.host.base_mut(id));
    let is_known = base.is_some();
    if let Some(base) = base {
        change(&mut base.gear);
    }
    text_of(is_known)
}
fn mounted<'a>(vm: &'a Vm<World>, text: &str, slot: Option<usize>) -> Option<&'a Mounted> {
    gear(vm, text)?.mounted[slot?].as_ref()
}

fn more(args: &[Rc<str>]) -> i32 {
    args.get(2).map_or(1, |text| to_int(text) as i32)
}
fn count(vm: &Vm<World>, args: &[Rc<str>]) -> i32 {
    let count = || {
        gear(vm, &args[0])?
            .counts
            .get(&item(vm, &args[1])?)
            .copied()
    };
    count().unwrap_or(0)
}
/// Whoever has none left can't hold it either.
fn set_count(vm: &mut Vm<World>, args: &[Rc<str>], new: impl FnOnce(i32) -> i32) -> Value {
    let (Some(id), Some(item)) = (player(vm, &args[0]), item(vm, &args[1])) else {
        return "0".into();
    };
    let count = new(count(vm, args)).max(0);
    let gear = &mut vm.host.base_mut(id).unwrap().gear;
    gear.counts.insert(item, count);
    if count == 0 {
        let is_it = |mounted: &Option<Mounted>| mounted.as_ref().is_some_and(|m| m.item == item);
        if let Some(slot) = gear.mounted.iter().position(is_it) {
            unmount(vm, id, slot);
        }
    }
    count.into()
}
fn run_if_there(vm: &mut Vm<World>, args: &[Rc<str>], name: &str) -> Value {
    let (Some(id), Some(item)) = (player(vm, &args[0]), item(vm, &args[1])) else {
        return "False".into();
    };
    if count(vm, args) > 0 {
        callback(vm, id, item, name, &args[2..]);
    }
    "True".into()
}
/// Items have functions by their own name, by their class name, or for all.
fn callback(vm: &mut Vm<World>, player: u32, item: u32, name: &str, args: &[Rc<str>]) {
    let own = vm.host.name(item);
    let places = [
        own.clone(),
        vm.host.text(item, "className").into(),
        "Item".into(),
    ];
    let mut places = places.iter().filter(|place| !place.is_empty());
    if let Some(place) = places.find(|place| vm.has_in(place, name)) {
        let mut all = vec![id_text(player), own];
        all.extend_from_slice(args);
        vm.call_in(place, name, &all);
    }
}
fn mount(vm: &mut Vm<World>, id: u32, item: u32, slot: usize) -> bool {
    if vm.host.text(item, "imageType").is_empty() {
        return false;
    }
    let is_same = |mounted: &Mounted| mounted.item == item;
    let gear = &vm.host.base(id).unwrap().gear;
    if gear.mounted[slot].as_ref().is_some_and(is_same) {
        return true;
    }
    if let Some(old) = gear.mounted[slot].as_ref().map(|old| old.item) {
        callback(vm, id, old, "onUnmount", &[]);
    }
    let Some(base) = vm.host.base_mut(id) else {
        return false;
    };
    base.gear.mounted[slot] = Some(Mounted {
        item,
        is_triggered: false,
    });
    callback(vm, id, item, "onMount", &[]);
    true
}
fn unmount(vm: &mut Vm<World>, id: u32, slot: usize) -> bool {
    let old = vm.host.base_mut(id).unwrap().gear.mounted[slot].take();
    if let Some(old) = &old {
        callback(vm, id, old.item, "onUnmount", &[]);
    }
    old.is_some()
}
