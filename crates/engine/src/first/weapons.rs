//! What mounted weapons and packs do while time passes: when they fire,
//! reload, spin or run out. Follows the original program, see
//! `docs/original-executable.md`.
use super::{
    functions::id_text,
    inventory::{self, Mounted},
    player::TICK,
    ray, shots,
    space::look_of,
    world::World,
};
use crate::{
    matrix::{self, Transform, Vector},
    vm::Vm,
};
use std::rc::Rc;

/// What the scripts give as `weaponType`. Without one nothing can be
/// triggered, and 0 is a single shot.
const SPINNING: i32 = 1;
const SUSTAINED: i32 = 2;
const DISC: i32 = 3;
/// For images that don't say more.
const ACTIVATE: f32 = 0.5;
const FIRE: f32 = 0.2;
const RELOAD: f32 = 1.;
const SPIN: f32 = 2.;
const ENERGY: [f32; 2] = [2., 10.];
/// Where a shape has its places for `mountPoint`. The first two turn up and
/// down with the eyes.
pub(super) const MOUNTS: [&str; 4] = [
    "dummy hand",
    "dummy unused",
    "dummy midback",
    "dummy lowback",
];
const MUZZLE: &str = "dummyalways muzzle";
/// How far weapons look for what the eyes see, in metres.
const AIM: f32 = 1200.;
/// The square of how close is too close to aim at.
const TOO_CLOSE: f32 = 2.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Phase {
    #[default]
    Activate,
    Fire,
    NoAmmo,
    Idle,
    Ready,
    Reload,
    SpinUp,
    SpinDown,
}

/// The data block of what an item looks like while it is mounted.
struct Image {
    id: u32,
    kind: i32,
    ammo: Option<u32>,
    shot: Option<u32>,
    /// The least energy to fire, and what a shot or a second of it takes.
    energy: [f32; 2],
}
impl Image {
    fn of(world: &World, item: u32) -> Option<Self> {
        let id = world.find_data(world.text(item, "imageType"))?;
        let block = |field| world.find_data(world.text(id, field));
        Some(Self {
            id,
            kind: world.number_or(id, "weaponType", -1.) as i32,
            ammo: block("ammoType"),
            shot: block("projectileType"),
            energy: [
                world.number_or(id, "minEnergy", ENERGY[0]),
                world.number_or(id, "maxEnergy", ENERGY[1]),
            ],
        })
    }
}

/// The data block of what the weapon in the hands fires.
pub(super) fn shot(world: &World, id: u32) -> Option<u32> {
    let item = world.base(id)?.gear.mounted[0].as_ref()?.item;
    Image::of(world, item)?.shot
}

fn held(vm: &mut Vm<World>, id: u32, slot: usize) -> Option<&mut Mounted> {
    vm.host.base_mut(id)?.gear.mounted[slot].as_mut()
}
fn image(vm: &Vm<World>, id: u32, slot: usize) -> Option<Image> {
    let mounted = vm.host.base(id)?.gear.mounted[slot].as_ref()?;
    Image::of(&vm.host, mounted.item)
}

pub(super) fn tick(vm: &mut Vm<World>) {
    for id in vm.host.all(&["Player"]).collect::<Vec<_>>() {
        let Some(base) = vm.host.base_mut(id) else {
            continue;
        };
        let is_steered = base.control != 0 && !base.gear.is_dead();
        let fires = is_steered && base.wish.fire;
        let changes = std::mem::replace(&mut base.gear.fires, fires) != fires;
        if changes && !vm.host.is_mirror {
            trigger(vm, id, 0, fires);
        }
        for slot in 0..inventory::SLOTS {
            update(vm, id, slot, TICK);
        }
    }
}
/// Hold the trigger or let it go.
pub(super) fn trigger(vm: &mut Vm<World>, id: u32, slot: usize, is_on: bool) {
    let can = image(vm, id, slot).is_some_and(|image| image.kind >= 0);
    let Some(held) = held(vm, id, slot).filter(|_| can || !is_on) else {
        return;
    };
    if std::mem::replace(&mut held.is_triggered, is_on) != is_on {
        update(vm, id, slot, 0.);
    }
}
/// Begin with something that was just mounted.
pub(super) fn begin(vm: &mut Vm<World>, id: u32, slot: usize) {
    enter(vm, id, slot, Phase::Activate);
}
/// End what still goes on before something is taken away.
pub(super) fn end(vm: &mut Vm<World>, id: u32, slot: usize) {
    let is_sustained = image(vm, id, slot).is_some_and(|image| image.kind == SUSTAINED);
    if is_sustained && held(vm, id, slot).is_some_and(|held| held.phase == Phase::Fire) {
        stop(vm, id, slot);
    }
}

/// What another server says about a weapon. `fired` counts the shots, but only
/// up to 7.
pub(super) fn tell_state(
    vm: &mut Vm<World>,
    id: u32,
    slot: usize,
    [on, loaded]: [bool; 2],
    fired: u32,
) {
    let Some(held) = held(vm, id, slot) else {
        return;
    };
    held.is_loaded = loaded;
    let is_new = held.fired % 8 != fired;
    trigger(vm, id, slot, on);
    let is_single = image(vm, id, slot).is_some_and(|i| i.kind == 0 || i.kind == DISC);
    if is_new && !on && is_single {
        // The button was down and up again.
        enter(vm, id, slot, Phase::Fire);
    }
    if let Some(held) = self::held(vm, id, slot) {
        held.fired = held.fired / 8 * 8 + fired;
    }
}

fn update(vm: &mut Vm<World>, id: u32, slot: usize, seconds: f32) {
    use Phase::*;
    let Some(image) = image(vm, id, slot) else {
        return;
    };
    let has_ammo = has_ammo(&vm.host, id, slot, &image);
    let time = vm.host.number_or(image.id, "fireTime", FIRE);
    let Some(held) = held(vm, id, slot) else {
        return;
    };
    held.left -= seconds;
    let is_over = held.left <= 0.;
    let wants = held.is_triggered;
    let goes = wants && has_ammo;
    let is_spinning = image.kind == SPINNING;
    let phase = held.phase;
    let next = match phase {
        Fire if image.kind == SUSTAINED => {
            go_on(vm, id, slot, &image, seconds);
            (is_over && !goes).then_some(Reload)
        }
        Fire if !is_over => None,
        Fire if is_spinning && goes => {
            held.left = time;
            shoot(vm, id, slot, &image);
            None
        }
        Fire if is_spinning => Some(SpinDown),
        Fire => Some(Reload),
        Activate | Reload if !is_over => None,
        Activate if is_spinning => Some(Idle),
        Activate if !has_ammo => Some(NoAmmo),
        Activate if image.kind == DISC => Some(Reload),
        Reload if image.kind == DISC => Some(SpinUp),
        Activate | Reload => Some(Ready),
        NoAmmo if !has_ammo => None,
        NoAmmo if is_spinning => Some(if wants { SpinUp } else { Idle }),
        NoAmmo => Some(Reload),
        Idle if !has_ammo => Some(NoAmmo),
        Idle if !wants => None,
        Idle => Some(if is_spinning { SpinUp } else { Ready }),
        Ready if is_spinning => (!goes).then_some(SpinDown),
        Ready => wants.then_some(Fire),
        SpinUp if image.kind == DISC && !has_ammo => Some(NoAmmo),
        SpinUp if image.kind != DISC && !goes => Some(SpinDown),
        SpinUp => is_over.then_some(Ready),
        SpinDown if goes => Some(SpinUp),
        SpinDown => is_over.then_some(Idle),
    };
    if let Some(next) = next {
        enter(vm, id, slot, next);
    }
}
fn enter(vm: &mut Vm<World>, id: u32, slot: usize, phase: Phase) {
    use Phase::*;
    let Some(image) = image(vm, id, slot) else {
        return;
    };
    let has_ammo = has_ammo(&vm.host, id, slot, &image);
    let Some(held) = held(vm, id, slot) else {
        return;
    };
    let left = held.left;
    let old = std::mem::replace(&mut held.phase, phase);
    let next = held.next.filter(|_| matches!(old, Fire | Reload));
    let wants = held.is_triggered;
    if old == Fire && image.kind == SUSTAINED {
        stop(vm, id, slot);
    }
    // Another weapon waited until this one was done.
    if let Some(next) = next {
        inventory::change_mounted(vm, id, next, slot);
        return;
    }
    let time = |field, usual| vm.host.number_or(image.id, field, usual);
    let [up, down] = ["spinUpTime", "spinDownTime"].map(|field| time(field, SPIN));
    let left = match phase {
        Activate => time("activateTime", ACTIVATE),
        Fire => time("fireTime", FIRE),
        Reload => time("reloadTime", RELOAD),
        // It takes less time if it still turns, or not at full speed yet.
        SpinUp if old == SpinDown => up * (1. - left / down),
        SpinUp => up,
        SpinDown if old == SpinUp => down * (1. - left / up),
        SpinDown => down,
        NoAmmo | Idle | Ready => left,
    };
    if let Some(held) = self::held(vm, id, slot) {
        held.left = left;
        held.fired += u32::from(phase == Fire);
    }
    match phase {
        Fire if image.kind == SUSTAINED => start(vm, id, slot, &image),
        Fire => shoot(vm, id, slot, &image),
        Reload if image.ammo.is_some() && !has_ammo => enter(vm, id, slot, NoAmmo),
        Reload if left == 0. => enter(vm, id, slot, Ready),
        Ready if wants => enter(vm, id, slot, Fire),
        NoAmmo if image.ammo.is_some() => {
            let item = self::held(vm, id, slot).map(|held| held.item);
            let item = item.map_or("".into(), |item| vm.host.name(item));
            let args = [id_text(slot as u32), item];
            super::world::callback(vm, id, "onNoAmmo", &args);
        }
        _ => (),
    }
}
/// Whether what is mounted could fire.
pub(super) fn is_loaded(world: &World, id: u32, slot: usize) -> bool {
    let mounted = world
        .base(id)
        .and_then(|base| base.gear.mounted[slot].as_ref());
    let image = mounted.and_then(|mounted| Image::of(world, mounted.item));
    image.is_some_and(|image| has_ammo(world, id, slot, &image))
}
fn has_ammo(world: &World, id: u32, slot: usize, image: &Image) -> bool {
    let Some(base) = world.base(id) else {
        return false;
    };
    if world.is_mirror {
        let held = base.gear.mounted[slot].as_ref();
        return held.is_some_and(|held| held.is_loaded);
    }
    match image.ammo {
        Some(ammo) => base.gear.count(ammo) > 0,
        None => base.energy > image.energy[0],
    }
}

fn shoot(vm: &mut Vm<World>, id: u32, slot: usize, image: &Image) {
    if vm.host.is_mirror {
        return;
    }
    let Some(shot) = image.shot else {
        return tell(vm, id, slot, image, "onFire");
    };
    let from = aim(vm, id, image);
    // Only lasers care how much energy there was.
    let mut energy = [0., 1.];
    if let Some(ammo) = image.ammo {
        inventory::use_one(vm, id, ammo);
    } else if let Some(base) = vm.host.base_mut(id) {
        let most = image.energy[1];
        let used = most.min(base.energy);
        base.energy -= used;
        energy = [used, if used < most { used / most } else { 1. }];
    }
    shots::fire(vm, shot, id, from, energy);
}
fn start(vm: &mut Vm<World>, id: u32, slot: usize, image: &Image) {
    if vm.host.is_mirror {
        return;
    }
    let Some(shot) = image.shot else {
        return tell(vm, id, slot, image, "onActivate");
    };
    let from = aim(vm, id, image);
    let beam = shots::fire(vm, shot, id, from, [0., 1.]);
    if let Some(held) = held(vm, id, slot) {
        held.beam = beam;
    }
}
fn go_on(vm: &mut Vm<World>, id: u32, slot: usize, image: &Image, seconds: f32) {
    if vm.host.is_mirror {
        return;
    }
    let beam = held(vm, id, slot).and_then(|held| held.beam);
    match (image.shot, beam) {
        (None, _) => tell(vm, id, slot, image, "onUpdateFire"),
        (_, Some(beam)) => {
            let from = aim(vm, id, image);
            shots::point(&mut vm.host, beam, from);
        }
        _ => (),
    }
    if image.ammo.is_none() {
        let data = vm.host.data(id);
        let most = data.map_or(0., |data| vm.host.number(data, "maxEnergy"));
        if let Some(base) = vm.host.base_mut(id) {
            base.energy = (base.energy - image.energy[1] * seconds).min(most).max(0.);
        }
    }
}
fn stop(vm: &mut Vm<World>, id: u32, slot: usize) {
    let Some(image) = image(vm, id, slot) else {
        return;
    };
    if image.shot.is_none() {
        return tell(vm, id, slot, &image, "onDeactivate");
    }
    if let Some(beam) = held(vm, id, slot).and_then(|held| held.beam.take()) {
        shots::release(vm, beam);
    }
}
/// Images without a projectile have functions instead.
fn tell(vm: &mut Vm<World>, id: u32, slot: usize, image: &Image, name: &str) {
    let is_mirror = vm.host.is_mirror;
    let Some(held) = held(vm, id, slot).filter(|_| !is_mirror) else {
        return;
    };
    let item = held.item;
    let places: [Rc<str>; 2] = [
        vm.host.name(image.id),
        vm.host.text(item, "className").into(),
    ];
    let place = places.iter().find(|place| vm.has_in(place, name));
    if let Some(place) = place {
        vm.call_in(place, name, &[id_text(id), id_text(slot as u32)]);
    }
}

/// Where the shots of a player come out now.
pub(super) fn end_of(vm: &mut Vm<World>, id: u32) -> Option<Transform> {
    let image = image(vm, id, 0)?;
    Some(aim(vm, id, &image))
}
/// The end of the barrel, and where it points to. Most weapons aim at what the
/// eyes see.
fn aim(vm: &mut Vm<World>, id: u32, image: &Image) -> Transform {
    let mut from = muzzle(vm, id, image);
    let is_exact = vm.host.text(image.id, "accuFire");
    if !is_exact.is_empty() && !super::functions::truth(is_exact) {
        return from;
    }
    let [eyes, ahead] = ray::view(&vm.host, id, None);
    let end = matrix::add(eyes, ahead.map(|n| n * AIM));
    let Some(hit) = ray::cast(&vm.host, eyes, end, id) else {
        return from;
    };
    let seen: Vector = std::array::from_fn(|i| eyes[i] + ahead[i] * AIM * hit.part);
    if let Some(rotation) = towards(from.position, seen) {
        from.rotation = rotation;
    }
    from
}
fn muzzle(vm: &mut Vm<World>, id: u32, image: &Image) -> Transform {
    let place = vm.host.place(id);
    let Some(data) = vm.host.data(id) else {
        return place;
    };
    let body = look_of(vm, data);
    let weapon = look_of(vm, image.id);
    let base = vm.host.base(id);
    let player = base.and_then(|base| base.body.as_ref());
    let pitch = player.map_or(0., |body| body.pitch());
    let held = player.and_then(|body| Some(body.posture()?.hand(pitch)));
    let point = vm.host.number(image.id, "mountPoint") as usize;
    let hand = MOUNTS.get(point).and_then(|name| body.nodes.get(*name));
    let mut hand = hand.copied().unwrap_or(Transform::parse(""));
    if point < 2 {
        hand.rotation = matrix::from_euler([pitch, 0., 0.]);
        hand.position = held.unwrap_or(hand.position);
    }
    let own = Transform {
        position: vm.host.floats(image.id, "mountOffset"),
        rotation: matrix::from_euler(vm.host.floats(image.id, "mountRotation")),
    };
    let end = weapon.nodes.get(MUZZLE);
    let end = end.copied().unwrap_or(Transform::parse(""));
    place.then(hand).then(own).then(end)
}
/// Turned so that ahead is there, however close that is.
pub(super) fn facing(way: Vector) -> matrix::Rotation {
    let far = way.map(|n| n * 1000.);
    towards([0.; 3], far).unwrap_or(matrix::IDENTITY)
}
/// Turned so that ahead is there.
pub(super) fn towards(from: Vector, to: Vector) -> Option<matrix::Rotation> {
    let way: Vector = std::array::from_fn(|i| to[i] - from[i]);
    let square: f32 = way.iter().map(|n| n * n).sum();
    if square < TOO_CLOSE {
        return None;
    }
    let [x, y, z] = way;
    let left = (-x).atan2(y);
    let up = z.atan2(x.hypot(y));
    let turned = matrix::from_euler([0., 0., left]);
    Some(matrix::multiply(turned, matrix::from_euler([up, 0., 0.])))
}
