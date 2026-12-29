//! What comes out of weapons: how it flies, what it hits and what that does.
//! Follows the original program, see `docs/original-executable.md`.
use super::{
    base,
    collision::{along, dot, minus},
    effects::{self, UP},
    functions::id_text,
    player::TICK,
    ray,
    sensors::{self, middle},
    sounds, weapons,
    world::World,
};
use crate::{
    matrix::{self, Transform, Vector},
    vm::Vm,
};
use std::{f32::consts::PI, rc::Rc};

/// Classes of objects that fly. Their data blocks have `Data` at the end.
pub(super) const CLASSES: [&str; 7] = [
    "Bullet",
    "Rocket",
    "Grenade",
    "SeekingMissile",
    "TargetLaser",
    "Lightning",
    "RepairEffect",
];
/// Seconds in a step of rockets and grenades, for the clock and for their
/// speed.
const STEP: f64 = 0.033;
const STEP_SPEED: f32 = 1. / 30.;
/// Bounces that a grenade can have in a step.
const BOUNCES: usize = 10;
/// How much faster than it came a grenade leaves a surface.
const APART: f32 = 0.01;
/// Lasers reach as far as one can see, but no further than this.
const FAR: f32 = 4000.;
/// Seconds between two looks for a target.
const LOOK_AGAIN: f64 = 0.1;
/// Seconds between two questions of a missile about its target.
const ASK_AGAIN: f64 = 0.15;
/// Seconds that smoke is there, and the kind of trail that is smoke.
const ROCKET_SMOKE: f32 = 0.4;
const GRENADE_SMOKE: f32 = 1.;
const SMOKE_TRAIL: f32 = 2.;
/// For data blocks without these values.
const ELASTICITY: f32 = 0.5;

pub(super) struct Shot {
    pub kind: Kind,
    /// Who fired it, and which client that was.
    pub by: u32,
    /// Where it is on its way: position, and turned so that ahead is there.
    pub at: Transform,
    /// When it was fired, and up to when it has flown.
    pub start: f64,
    now: f64,
    /// Where and when it leaves the next smoke behind.
    smoke: (Vector, f64),
    /// How often it changed its way.
    pub turns: u32,
    /// Where it exploded, and where that faces.
    pub end: Option<[Vector; 2]>,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Bullet,
    /// Up to this speed it gets faster.
    Rocket {
        limit: Vector,
        push: Vector,
    },
    Grenade {
        has_bounced: bool,
    },
    /// It follows a target, as far as the scripts say how well.
    Seeking {
        target: Option<u32>,
        part: f32,
        next: f64,
    },
    /// These stay with the weapon.
    Pointer,
    Lightning {
        target: Option<(u32, Vector)>,
        next: f64,
    },
    Repair {
        /// The first is there once the scripts were told.
        target: Option<Option<u32>>,
        next: f64,
    },
}

/// How fast a shot starts.
pub(super) fn speed(world: &World, data: u32) -> f32 {
    if world.class(data).eq_ignore_ascii_case("GrenadeData") {
        // The scripts say how far it flies at best.
        (world.number(data, "maxLevelFlightDist").abs() * 20.).sqrt()
    } else {
        world.number(data, "muzzleVelocity")
    }
}
/// The place that a client marks with a target laser.
pub(super) fn painted(world: &World, client: u32) -> Option<Vector> {
    let mut lasers = world.all(&["TargetLaser"]);
    let laser = lasers.find(|id| world.base(*id).is_some_and(|b| b.credit == client))?;
    let shot = world.base(laser)?.shot.as_ref()?;
    let from = shot.at.position;
    let to = shot.at.point([0., FAR, 0.]);
    let hit = ray::cast(world, from, to, shot.by)?;
    Some(along(from, minus(to, from), hit.part))
}
/// Fire. Returns the object, unless everything has already happened.
pub(super) fn fire(
    vm: &mut Vm<World>,
    data: u32,
    by: u32,
    at: Transform,
    energy: [f32; 2],
) -> Option<u32> {
    let class = vm.host.class(data);
    let class = class.strip_suffix("Data")?;
    let number = |field: &str| vm.host.number(data, field);
    let ahead = matrix::apply(at.rotation, [0., 1., 0.]);
    let shooter = vm.host.base(by)?;
    // Whoever steers a turret gets the credit.
    let credit = match shooter.control {
        0 => shooter.owner,
        client => client,
    };
    if class.eq_ignore_ascii_case("Laser") {
        let value = energy[0] * energy[1] * number("damageConversion");
        laser(vm, data, by, credit, at.position, ahead, value);
        return None;
    }
    let is = |name: &str| class.eq_ignore_ascii_case(name);
    let now = vm.host.server.time;
    let speed = speed(&vm.host, data);
    let mut kind = if is("Bullet") {
        Kind::Bullet
    } else if is("Rocket") {
        Kind::Rocket {
            limit: [0.; 3],
            push: [0.; 3],
        }
    } else if is("Grenade") {
        Kind::Grenade { has_bounced: false }
    } else if is("SeekingMissile") {
        Kind::Seeking {
            target: None,
            part: 1.,
            next: now,
        }
    } else if is("TargetLaser") {
        Kind::Pointer
    } else if is("Lightning") {
        Kind::Lightning {
            target: None,
            next: now,
        }
    } else if is("RepairEffect") {
        Kind::Repair {
            target: None,
            next: now,
        }
    } else {
        return None;
    };
    let class = CLASSES.into_iter().find(|name| is(name))?;
    let mut velocity = along(
        ahead.map(|n| n * speed),
        shooter.velocity,
        number("inheritedVelocityScale"),
    );
    let spread = number("aimDeflection") * PI;
    if spread != 0. {
        let mut random = || (vm.next_random() as f32 / i32::MAX as f32 * 2. - 1.) * spread;
        let turn = matrix::from_euler(std::array::from_fn(|_| random()));
        velocity = matrix::apply(turn, velocity);
    }
    if let Kind::Rocket { limit, push } = &mut kind {
        let own = rocket(&vm.host, data, velocity);
        if let Kind::Rocket { push: faster, .. } = own {
            *push = faster;
        }
        *limit = ahead.map(|n| n * vm.host.number(data, "terminalVelocity"));
    }
    let shot = Shot {
        kind,
        by,
        at,
        start: now,
        now,
        smoke: (at.position, now),
        turns: 0,
        end: None,
    };
    let id = vm.host.put_shot(class, data, shot);
    let base = vm.host.base_mut(id).unwrap();
    base.position = at.position;
    base.velocity = velocity;
    base.credit = credit;
    Some(id)
}
/// A shot that another server tells of.
pub(super) fn put(
    vm: &mut Vm<World>,
    data: u32,
    by: u32,
    at: Vector,
    velocity: Vector,
) -> Option<u32> {
    let class = vm.host.class(data);
    let class = class.strip_suffix("Data")?;
    let class = CLASSES
        .into_iter()
        .find(|name| class.eq_ignore_ascii_case(name))?;
    let now = vm.host.server.time;
    let next = now;
    let kind = match class {
        "Bullet" => Kind::Bullet,
        "Rocket" => rocket(&vm.host, data, velocity),
        "Grenade" => Kind::Grenade { has_bounced: false },
        "SeekingMissile" => Kind::Seeking {
            target: None,
            part: 1.,
            next,
        },
        "TargetLaser" => Kind::Pointer,
        "Lightning" => Kind::Lightning { target: None, next },
        _ => Kind::Repair {
            target: Some(None),
            next,
        },
    };
    let at = Transform {
        position: at,
        rotation: weapons::facing(velocity),
    };
    let shot = Shot {
        kind,
        by,
        at,
        start: now,
        now,
        smoke: (at.position, now),
        turns: 0,
        end: None,
    };
    let id = vm.host.put_shot(class, data, shot);
    let base = vm.host.base_mut(id).unwrap();
    (base.position, base.velocity) = (at.position, velocity);
    Some(id)
}
/// What a beam reaches, as another server says it.
pub(super) fn reach(world: &mut World, id: u32, goal: Option<(u32, Vector)>) {
    let shot = world.base_mut(id).and_then(|base| base.shot.as_mut());
    match shot.map(|shot| &mut shot.kind) {
        Some(Kind::Lightning { target, .. }) => *target = goal,
        Some(Kind::Repair { target, .. }) => *target = Some(goal.map(|(id, _)| id)),
        _ => (),
    }
}
fn rocket(world: &World, data: u32, velocity: Vector) -> Kind {
    let mass = world.number_or(data, "mass", 1.).max(f32::MIN_POSITIVE);
    let size = dot(velocity, velocity).sqrt().max(f32::MIN_POSITIVE);
    let faster = world.number(data, "acceleration") / mass / size;
    let fastest = world.number(data, "terminalVelocity") / size;
    Kind::Rocket {
        limit: velocity.map(|n| n * fastest),
        push: velocity.map(|n| n * faster),
    }
}
/// Tell a missile what to follow.
pub(super) fn aim_at(world: &mut World, id: u32, object: u32) {
    let shot = world.base_mut(id).and_then(|base| base.shot.as_mut());
    if let Some(Kind::Seeking { target, .. }) = shot.map(|shot| &mut shot.kind) {
        *target = Some(object);
    }
}
/// A beam goes along with its weapon.
pub(super) fn point(world: &mut World, id: u32, at: Transform) {
    let base = world.base_mut(id);
    if let Some(base) = base {
        base.position = at.position;
        if let Some(shot) = &mut base.shot {
            shot.at = at;
        }
    }
}
/// End a beam.
pub(super) fn release(vm: &mut Vm<World>, id: u32) {
    let shot = vm.host.base_mut(id).and_then(|base| base.shot.take());
    let data = vm.host.data(id);
    if let (Some(shot), Some(data)) = (shot, data) {
        if matches!(
            shot.kind,
            Kind::Repair {
                target: Some(_),
                ..
            }
        ) {
            tell(vm, data, "onRelease", &[id_text(id), id_text(shot.by)]);
        }
    }
    vm.host.remove_shot(id);
}
/// The beam of a laser, which is over at once.
pub(super) fn flash(by: u32, [from, to]: [Vector; 2], now: f64) -> Shot {
    Shot {
        kind: Kind::Pointer,
        by,
        at: Transform {
            position: from,
            rotation: matrix::IDENTITY,
        },
        start: now,
        now,
        smoke: (from, now),
        turns: 0,
        end: Some([to, UP]),
    }
}
fn tell(vm: &mut Vm<World>, data: u32, name: &str, args: &[Rc<str>]) {
    let place = vm.host.name(data);
    if vm.has_in(&place, name) {
        vm.call_in(&place, name, args);
    }
}

fn laser(
    vm: &mut Vm<World>,
    data: u32,
    by: u32,
    credit: u32,
    from: Vector,
    ahead: Vector,
    value: f32,
) {
    /// The scripts name this one, but the program always uses it.
    const LASER: i32 = 6;
    let land = vm.host.all(&["SimTerrain"]).next();
    let far = land.map_or(FAR, |land| vm.host.number(land, "visibleDistance"));
    let to = along(from, ahead, far.min(FAR));
    let hit = ray::cast(&vm.host, from, to, by);
    let part = hit.as_ref().map_or(1., |hit| hit.part);
    let way = minus(to, from).map(|n| n * part);
    let ends = [from, matrix::add(from, way)];
    vm.host.put_flash(data, by, ends, hit.is_some());
    effects::beam(&mut vm.host, data, by, ends, hit.is_some());
    sounds::play_field(vm, data, "hitSoundId", sounds::Place::At(ends[1]));
    let Some(hit) = hit else {
        return;
    };
    if value != 0. && is_breakable(&vm.host, hit.object) {
        let place = matrix::add(from, way);
        base::hurt(
            vm,
            hit.object,
            LASER,
            value,
            place,
            [way, [0.; 3]],
            known(&vm.host, credit),
        );
    }
}
fn is_breakable(world: &World, id: u32) -> bool {
    base::BREAKABLE.iter().any(|class| world.is_a(id, class))
}
/// The client, if it is still there.
fn known(world: &World, client: u32) -> u32 {
    world.server.client_by_id(client).map_or(0, |_| client)
}

/// Everything that flies moves on.
pub(super) fn tick(vm: &mut Vm<World>, gravity: Vector) {
    for id in vm.host.all(&CLASSES).collect::<Vec<_>>() {
        // The scripts can end it at any time.
        let Some(data) = vm.host.data(id) else {
            continue;
        };
        let Some(mut shot) = vm.host.base_mut(id).and_then(|base| base.shot.take()) else {
            continue;
        };
        let time = vm.host.server.time;
        let stays = match shot.kind {
            Kind::Bullet => fly(vm, id, data, &mut shot, time),
            Kind::Rocket { .. } | Kind::Grenade { .. } => {
                let mut stays = !is_late(vm, id, data, &shot, time);
                while stays && shot.now + STEP <= time {
                    stays = step(vm, id, data, &mut shot, gravity);
                }
                stays
            }
            Kind::Seeking { target, part, next } => {
                let stays = seek(vm, id, data, &mut shot, target, part, next);
                stays && fly(vm, id, data, &mut shot, time)
            }
            _ if vm.host.is_mirror => {
                hold(vm, id, &mut shot);
                true
            }
            Kind::Pointer => vm.host.base(shot.by).is_some(),
            Kind::Lightning { target, next } => {
                lightning(vm, id, data, &mut shot, target, next, time)
            }
            Kind::Repair { target, next } => repair(vm, id, data, &mut shot, target, next, time),
        };
        if stays {
            leave_smoke(&mut vm.host, id, data, &mut shot);
        }
        match vm.host.base_mut(id).filter(|_| stays) {
            Some(base) => base.shot = Some(shot),
            None => {
                shot.end = vm.host.net.hits.remove(&id);
                vm.host.end_shot(id, *shot);
            }
        }
    }
}
/// A beam stays with the weapon that it comes from.
fn hold(vm: &mut Vm<World>, id: u32, shot: &mut Shot) {
    let from = match vm.host.is_a(shot.by, "Turret") {
        true => super::turrets::end_of(vm, shot.by),
        false => weapons::end_of(vm, shot.by),
    };
    if let (Some(from), Some(base)) = (from, vm.host.base_mut(id)) {
        shot.at = from;
        base.position = from.position;
    }
}
/// Rockets leave smoke at even distances, and grenades less often the faster
/// they are.
fn leave_smoke(world: &mut World, id: u32, data: u32, shot: &mut Shot) {
    let (place, speed) = {
        let base = world.base(id).unwrap();
        (base.position, dot(base.velocity, base.velocity).sqrt())
    };
    let is_rocket = match shot.kind {
        Kind::Rocket { .. } => world.number(data, "trailType") == SMOKE_TRAIL,
        Kind::Seeking { .. } => true,
        Kind::Grenade { .. } => false,
        _ => return,
    };
    let file = |field, usual| match world.text(data, field) {
        "" => usual,
        file => file.to_owned(),
    };
    if is_rocket {
        let file = file("trailString", "rsmoke.dts".to_owned());
        let step = world.number(data, "smokeDist");
        let way = minus(place, shot.smoke.0);
        let far = dot(way, way).sqrt();
        let count = if step > 0. { (far / step) as usize } else { 0 };
        for _ in 0..count {
            shot.smoke.0 = along(shot.smoke.0, way, step / far);
            effects::smoke(world, &file, shot.smoke.0, ROCKET_SMOKE);
        }
    } else if matches!(shot.kind, Kind::Grenade { .. }) && shot.now > shot.smoke.1 {
        let file = file("smokeName", "smoke.dts".to_owned());
        let usual = world.number(data, "projSpecialTime");
        let fastest = self::speed(world, data).max(f32::MIN_POSITIVE);
        let slow = (1. - speed / fastest).max(0.);
        shot.smoke.1 = shot.now + f64::from(usual + 2. * usual * slow);
        effects::smoke(world, &file, place, GRENADE_SMOKE);
    }
}
/// Its time is over. Grenades explode then.
fn is_late(vm: &mut Vm<World>, id: u32, data: u32, shot: &Shot, time: f64) -> bool {
    let is_late = time - shot.start > f64::from(vm.host.number(data, "totalTime"));
    if vm.host.is_mirror {
        return false;
    }
    if is_late && matches!(shot.kind, Kind::Grenade { .. } | Kind::Seeking { .. }) {
        explode(vm, id, data, UP);
    }
    is_late
}
/// Who can't be hit. Most never hit who fired them, others only at first.
fn spared(world: &World, data: u32, shot: &Shot) -> u32 {
    let grace = f64::from(world.number(data, "ownerGraceMS")) * 0.001;
    let is_grace = shot.now - shot.start < grace;
    if world.flag(data, "collideWithOwner") && !is_grace {
        0
    } else {
        shot.by
    }
}
/// What is in the way. Other servers decide that themselves.
fn meet(world: &World, from: Vector, to: Vector, spared: u32) -> Option<ray::Hit> {
    if world.is_mirror {
        return None;
    }
    ray::cast(world, from, to, spared)
}
/// A bullet, straight ahead.
fn fly(vm: &mut Vm<World>, id: u32, data: u32, shot: &mut Shot, time: f64) -> bool {
    if is_late(vm, id, data, shot, time) {
        return false;
    }
    let base = vm.host.base(id).unwrap();
    let from = base.position;
    let to = along(from, base.velocity, (time - shot.now) as f32);
    let hit = meet(&vm.host, from, to, spared(&vm.host, data, shot));
    shot.now = time;
    if let Some(hit) = hit {
        strike(vm, id, data, &hit, place(from, to, hit.part));
        return false;
    }
    vm.host.base_mut(id).unwrap().position = to;
    true
}
/// Turn a missile towards its target. False if it was close enough to explode.
fn seek(
    vm: &mut Vm<World>,
    id: u32,
    data: u32,
    shot: &mut Shot,
    target: Option<u32>,
    mut part: f32,
    mut next: f64,
) -> bool {
    let Some(object) = target.filter(|target| vm.host.base(*target).is_some()) else {
        shot.kind = Kind::Seeking {
            target: None,
            part,
            next,
        };
        return true;
    };
    if shot.now >= next {
        next = shot.now + ASK_AGAIN;
        let name = "updateTargetPercentage";
        if vm.has_in("SeekingMissile", name) {
            let answer = vm.call_in("SeekingMissile", name, &[id_text(object)]);
            part = super::functions::number(&answer);
        }
    }
    let (world, base) = (&vm.host, vm.host.base(id).unwrap());
    let number = |field| world.number(data, field);
    let (from, before) = (base.position, base.velocity);
    let Some(followed) = world.base(object) else {
        return true;
    };
    let speed = number("muzzleVelocity").max(f32::MIN_POSITIVE);
    let to = middle(world, object);
    let mut way = minus(to, from);
    let far = dot(way, way).sqrt();
    if far < number("proximityDist") {
        explode(vm, id, data, UP);
        return false;
    }
    if sensors::is_free(world, from, to, [id, object]) {
        way = along(way, followed.velocity, far / speed);
    }
    let unit = |v: Vector| v.map(|n| n / dot(v, v).sqrt().max(f32::MIN_POSITIVE));
    let (ahead, wanted) = (unit(before), unit(way));
    let cos = dot(ahead, wanted);
    let mut target = Some(object);
    if cos < 0. {
        // It never comes back to a target behind it.
        target = None;
    } else {
        let [wide, narrow] = ["nonSeekingTurningRadius", "seekingTurningRadius"].map(number);
        let radius = (wide + (narrow - wide) * part).max(f32::MIN_POSITIVE);
        let most = speed / (2. * PI * radius) * TICK;
        let angle = cos.min(1.).acos();
        let new = if angle <= most {
            wanted
        } else {
            // Part of the way in the plane of both.
            let side = unit(along(wanted, ahead, -cos));
            along(ahead.map(|n| n * most.cos()), side, most.sin())
        };
        vm.host.base_mut(id).unwrap().velocity = new.map(|n| n * speed);
    }
    shot.kind = Kind::Seeking { target, part, next };
    true
}
fn place(from: Vector, to: Vector, part: f32) -> Vector {
    along(from, minus(to, from), part)
}
/// One step of a rocket or a grenade.
fn step(vm: &mut Vm<World>, id: u32, data: u32, shot: &mut Shot, gravity: Vector) -> bool {
    let is_grenade = matches!(shot.kind, Kind::Grenade { .. });
    let base = vm.host.base_mut(id).unwrap();
    let before = base.velocity;
    let faster = match &mut shot.kind {
        Kind::Rocket { limit, push } => {
            // Fast enough along every axis.
            if (0..3).all(|i| base.velocity[i].abs() >= limit[i].abs()) && *push != [0.; 3] {
                base.velocity = *limit;
                *push = [0.; 3];
            }
            *push
        }
        _ => gravity,
    };
    let before = if is_grenade { before } else { base.velocity };
    base.velocity = along(base.velocity, faster, STEP_SPEED);
    let mean = matrix::add(before, base.velocity).map(|n| n * 0.5);
    let from = base.position;
    let mut to = along(from, mean, STEP_SPEED);
    let spared = spared(&vm.host, data, shot);
    shot.now += STEP;
    if !is_grenade {
        let hit = meet(&vm.host, from, to, spared);
        if let Some(hit) = hit {
            strike(vm, id, data, &hit, place(from, to, hit.part));
            return false;
        }
        vm.host.base_mut(id).unwrap().position = to;
        return true;
    }
    let elasticity = vm.host.number_or(data, "elasticity", ELASTICITY);
    let mut from = from;
    let mut left = STEP_SPEED;
    let mut has_hit = false;
    let mut facing = UP;
    for _ in 0..BOUNCES {
        let hit = meet(&vm.host, from, to, spared);
        let base = vm.host.base_mut(id).unwrap();
        let Some(hit) = hit else {
            from = to;
            break;
        };
        let into = dot(base.velocity, hit.normal);
        if into >= 0. {
            from = to;
            break;
        }
        base.velocity = along(base.velocity, hit.normal, (APART - into) * 2.);
        base.velocity = base.velocity.map(|n| n * elasticity);
        from = place(from, to, hit.part);
        left *= 1. - hit.part;
        has_hit = true;
        shot.turns += 1;
        facing = hit.normal;
        to = along(from, base.velocity, left);
    }
    let base = vm.host.base_mut(id).unwrap();
    base.position = from;
    if let Kind::Grenade { has_bounced } = &mut shot.kind {
        *has_bounced |= has_hit;
        // Only a touch after its first moments sets it off.
        let is_armed = shot.now - shot.start > f64::from(vm.host.number(data, "liveTime"));
        if has_hit && is_armed {
            explode(vm, id, data, facing);
            return false;
        }
    }
    true
}

/// It hits something: that alone takes the damage, or everything around.
fn strike(vm: &mut Vm<World>, id: u32, data: u32, hit: &ray::Hit, at: Vector) {
    let base = vm.host.base_mut(id).unwrap();
    base.position = at;
    let (velocity, credit) = (base.velocity, base.credit);
    if vm.host.number(data, "damageClass") == 1. {
        explode(vm, id, data, hit.normal);
        return;
    }
    vm.host.net.hit(id, at, hit.normal);
    show(vm, data, at, hit.normal);
    if is_breakable(&vm.host, hit.object) {
        let kind = vm.host.number(data, "damageType") as i32;
        let value = vm.host.number(data, "damageValue");
        let credit = known(&vm.host, credit);
        base::hurt(vm, hit.object, kind, value, at, [velocity, [0.; 3]], credit);
    }
}
pub(super) fn show(vm: &mut Vm<World>, data: u32, at: Vector, facing: Vector) {
    let name = match vm.host.text(data, "explosionTag") {
        "" => vm.host.text(data, "explosionId"),
        tag => tag,
    };
    let name = name.to_owned();
    let cycle = vm.host.number_or(data, "expRandCycle", 1.) as u32;
    effects::explosion(vm, &name, at, facing, cycle);
}
/// Damage everything around, as the data block says.
pub(super) fn explode(vm: &mut Vm<World>, id: u32, data: u32, facing: Vector) {
    let middle = middle(&vm.host, id);
    vm.host.net.hit(id, middle, facing);
    show(vm, data, middle, facing);
    let number = |field| vm.host.number(data, field);
    let numbers = ["explosionRadius", "damageValue", "kickBackStrength"].map(number);
    let kind = number("damageType") as i32;
    let credit = vm.host.base(id).map_or(0, |base| base.credit);
    if numbers[0] > 0. {
        let credit = known(&vm.host, credit);
        base::explode(vm, kind, middle, numbers, credit);
    }
}

/// Look for a target ahead, and drain it.
fn lightning(
    vm: &mut Vm<World>,
    id: u32,
    data: u32,
    shot: &mut Shot,
    mut target: Option<(u32, Vector)>,
    mut next: f64,
    time: f64,
) -> bool {
    let from = shot.at.position;
    if time >= next {
        next = time + LOOK_AGAIN;
        target = catch(&vm.host, data, shot);
    }
    shot.kind = Kind::Lightning { target, next };
    let seconds = time - std::mem::replace(&mut shot.now, time);
    let Some((victim, place)) = target.filter(|(victim, _)| vm.host.base(*victim).is_some()) else {
        return vm.host.base(shot.by).is_some();
    };
    let way = minus(place, from);
    let size = dot(way, way).sqrt().max(f32::MIN_POSITIVE);
    let number = |field| Rc::<str>::from(vm.host.number(data, field).to_string());
    let credit = vm.host.base(id).map_or(0, |base| base.credit);
    let args = [
        id_text(victim),
        seconds.to_string().into(),
        number("damagePerSec"),
        number("energyDrainPerSec"),
        matrix::print(&place).into(),
        matrix::print(&way.map(|n| n / size)).into(),
        "0 0 0".into(),
        id_text(known(&vm.host, credit)),
    ];
    if vm.has_in("Lightning", "damageTarget") {
        vm.call_in("Lightning", "damageTarget", &args);
    }
    vm.host.base(shot.by).is_some()
}
/// What lightning can jump to: what is right ahead, or else within a cone.
fn catch(world: &World, data: u32, shot: &Shot) -> Option<(u32, Vector)> {
    let from = shot.at.position;
    let ahead = matrix::apply(shot.at.rotation, [0., 1., 0.]);
    let length = world.number(data, "boltLength");
    let to = along(from, ahead, length);
    let hits = |to| ray::cast_to(world, from, to, shot.by, &["Player", "Mine"]);
    let is_free = |id| hits(middle(world, id)).is_none_or(|hit| hit.object == id);
    let straight = hits(to).filter(|hit| is_breakable(world, hit.object));
    if let Some(hit) = straight {
        let place = place(from, to, hit.part);
        return is_free(hit.object).then_some((hit.object, place));
    }
    let least = (world.number(data, "coneAngle") * PI / 180.).cos();
    let mut best: Option<(f32, u32)> = None;
    for id in world.all(&base::BREAKABLE) {
        let is_there = world.base(id).is_some_and(|base| !base.gear.is_dead());
        if id == shot.by || !is_there {
            continue;
        }
        let way = minus(middle(world, id), from);
        let distance = dot(way, ahead);
        let part = distance / dot(way, way).sqrt().max(f32::MIN_POSITIVE);
        // The program prefers what is furthest to the side.
        let is_better = best.is_none_or(|(best, _)| part < best);
        if distance <= length && part >= least && is_better && is_free(id) {
            best = Some((part, id));
        }
    }
    best.map(|(_, id)| (id, middle(world, id)))
}

/// Look for something to repair. The scripts do the rest.
fn repair(
    vm: &mut Vm<World>,
    id: u32,
    data: u32,
    shot: &mut Shot,
    target: Option<Option<u32>>,
    next: f64,
    time: f64,
) -> bool {
    if time < next || vm.host.base(shot.by).is_none() {
        return vm.host.base(shot.by).is_some();
    }
    let next = time + LOOK_AGAIN;
    let [this, by] = [id, shot.by].map(id_text);
    let found = match target {
        // Whoever began with themselves doesn't look for others.
        Some(None) => None,
        _ => {
            let [from, ahead] = ray::view(&vm.host, shot.by, None);
            let to = along(from, ahead, vm.host.number(data, "boltLength"));
            let loose = ["Player", "Mine"];
            let hit = ray::cast_to(&vm.host, from, to, shot.by, &loose);
            hit.map(|hit| hit.object)
                .filter(|id| is_breakable(&vm.host, *id))
        }
    };
    shot.kind = Kind::Repair {
        target: Some(found),
        next,
    };
    // A script can end the beam, and `release` has to know what it was.
    if let Some(base) = vm.host.base_mut(id) {
        base.shot = Some(Box::new(Shot {
            kind: shot.kind,
            ..*shot
        }));
    }
    match target {
        None => {
            let target = id_text(found.unwrap_or(shot.by));
            tell(vm, data, "onAcquire", &[this, by, target]);
        }
        Some(old) if old.is_some() && old != found => {
            super::weapons::trigger(vm, shot.by, 0, false);
        }
        Some(_) => tell(vm, data, "checkDone", &[this, by]),
    }
    vm.host.base(id).is_some_and(|base| base.shot.is_some())
}
