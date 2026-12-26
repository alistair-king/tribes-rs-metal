//! Shots in the air. A straight shot knows its whole path from the start and
//! only looks out for things that move. A grenade falls and bounces until it
//! is armed. Beams and guided shots have files of their own. What a hit does
//! is up to the scripts.
mod beam;
mod mirrored;
mod seeker;

use super::{lock::Aim, space::Hit, Sim};
use crate::{
    collision::V,
    engine::{
        boot::TICK,
        matrix::Vector,
        vm::{Level, Objects, Vm},
    },
};
use beam::Beam;
use seeker::Seeker;
use std::f32::consts::PI;

/// Ticks during which a shot passes through whoever fired it.
const SPARE_TICKS: u32 = 7;
/// Ticks that a shot stays after its end, so that clients see where it hit.
const LINGER_TICKS: u32 = 13;
/// An explosion happens this far off the surface.
const OFF_SURFACE: f32 = 0.01;
/// Bounces that a grenade handles in one tick.
const MOST_BOUNCES: usize = 5;
/// A bouncing grenade continues this far off the surface.
const BOUNCE_GAP: f32 = 0.05;
/// A grenade starts this far behind the muzzle.
const SETBACK: f32 = 0.15;
/// The most kinds of marks that one datablock has.
const DECALS: usize = 6;
pub(super) const GRAVITY: f32 = -20. * 0.4905;
/// Liquids up to this position in the list are water. The rest are lava.
const LAST_WATER: usize = 3;
/// Bits that directions keep when they are sent.
const DIRECTION_BITS: u32 = 14;
const DRIFT_BITS: u32 = 7;
pub(super) const FIXED: [&str; 4] = ["Static", "Terrain", "Interior", "ForceField"];
const MOVING: [&str; 7] = [
    "Player",
    "Vehicle",
    "Turret",
    "DamagableItem",
    "Sensor",
    "Station",
    "Generator",
];

/// A straight part of a path. Times are in milliseconds from the shot.
struct Leg {
    start: Vector,
    velocity: Vector,
    from: u32,
    to: u32,
    end: Vector,
    normal: Vector,
    /// It ends at something solid.
    hit: bool,
    object: Option<u32>,
}
enum Flight {
    Straight(Vec<Leg>),
    Falling { velocity: Vector, armed: u32 },
    Beam(Beam),
    Seeking(Seeker),
}
/// What a falling shot does when it touches something.
#[derive(Clone, Copy, PartialEq)]
enum Touch {
    /// Bounce until it is armed.
    Grenade,
    /// The same without losing speed, but anything that moves sets it off.
    Bolt,
    /// Go off.
    Bomb,
}
pub(super) struct Shot {
    ticks: u32,
    /// The tick in which it disappears.
    last: u32,
    exploded: bool,
    flight: Flight,
    /// Where it went off, and the normal there.
    end: Option<[Vector; 2]>,
    /// Bounces so far.
    turns: u32,
    drift: Vector,
}
/// A shot as clients need to know it.
pub(super) struct Flown {
    pub ticks: u32,
    pub velocity: Vector,
    /// What it keeps of the shooter's velocity.
    pub drift: Vector,
    pub armed: bool,
    pub turns: u32,
    pub end: Option<[Vector; 2]>,
    pub aim: Aim,
}

fn sum(a: Vector, b: Vector, part: f32) -> Vector {
    std::array::from_fn(|i| a[i] + b[i] * part)
}
fn dot(a: Vector, b: Vector) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn length(v: Vector) -> f32 {
    dot(v, v).sqrt()
}
fn reflect(v: Vector, normal: Vector) -> Vector {
    sum(v, normal, -2. * dot(v, normal))
}
/// A direction as it arrives after being sent as two angles.
fn sent(v: Vector, bits: u32) -> Vector {
    let round = |part: f32, bits: u32| {
        let most = ((1u32 << bits) - 1) as f32;
        ((part + 1.) * 0.5 * most).trunc() * 2. / most - 1.
    };
    let turn = round(v[0].atan2(v[1]) / PI, bits + 1) * PI;
    let rise = round(v[2].atan2(v[0].hypot(v[1])) * 2. / PI, bits) * PI / 2.;
    [turn.sin() * rise.cos(), turn.cos() * rise.cos(), rise.sin()]
}
fn fixed([x, y, z]: Vector) -> String {
    format!("{x:.6} {y:.6} {z:.6}")
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    beam::register(vm);
    seeker::register(vm);
}

impl Sim {
    /// The object in one of the fields that hold a number.
    pub(super) fn numbered(&self, id: u32, field: &str) -> Option<u32> {
        self.find(&self.text(id, field))
    }
    /// The part of the shooter's velocity that a shot keeps.
    fn drift(&mut self, id: u32, data: u32) -> Vector {
        let source = self.numbered(id, "sourceObject");
        let Some(source) = source else {
            return [0.; 3];
        };
        let mover = self.numbered(id, "vehicleObject").unwrap_or(source);
        let V(x, y, z) = self.shape(mover).body.velocity;
        let kept = [x, y, z].map(|n| n * self.number(data, "velInheritFactor"));
        let speed = (length(kept) + 0.5).trunc();
        if speed == 0. {
            return [0.; 3];
        }
        sent(kept, DRIFT_BITS).map(|n| n * speed)
    }
    /// Where a shot is and how it moves, if it can still hit something.
    pub(super) fn shot_motion(&self, id: u32) -> Option<(V, V)> {
        let shot = self.shots.get(&id).filter(|shot| !shot.exploded)?;
        let velocity = match &shot.flight {
            Flight::Straight(legs) => legs.first()?.velocity,
            Flight::Falling { velocity, .. } => *velocity,
            Flight::Seeking(seeker) => seeker.velocity,
            Flight::Beam(_) => return None,
        };
        let [x, y, z] = velocity;
        Some((super::space::v(self.position(id)), V(x, y, z)))
    }
}

impl Sim {
    /// Milliseconds since a shot that still flies was fired.
    pub(super) fn shot_age(&self, id: u32) -> Option<u32> {
        let shot = self.shots.get(&id).filter(|shot| !shot.exploded)?;
        Some(shot.ticks * TICK)
    }
    pub(super) fn flown(&self, id: u32) -> Option<Flown> {
        let shot = self.shots.get(&id)?;
        let (armed, aim) = match &shot.flight {
            Flight::Falling { armed, .. } => (shot.ticks > *armed, Aim::None),
            Flight::Seeking(seeker) => (false, seeker.aim),
            _ => (false, Aim::None),
        };
        Some(Flown {
            ticks: shot.ticks,
            velocity: self.shot_velocity(id),
            drift: shot.drift,
            armed,
            turns: shot.turns,
            end: shot.end,
            aim,
        })
    }
    pub(super) fn shot_velocity(&self, id: u32) -> Vector {
        let Some(shot) = self.shots.get(&id) else {
            return [0.; 3];
        };
        match &shot.flight {
            Flight::Straight(legs) => {
                let time = shot.ticks * TICK;
                let leg = legs.iter().find(|leg| time <= leg.to).or(legs.last());
                leg.map_or([0.; 3], |leg| leg.velocity)
            }
            Flight::Falling { velocity, .. } => *velocity,
            Flight::Seeking(seeker) => seeker.velocity,
            Flight::Beam(_) => [0.; 3],
        }
    }
    /// Where a beam ends, whom it holds and how strong it is.
    pub(super) fn beam_state(&self, id: u32) -> Option<(Vector, Option<u32>, f32)> {
        match &self.shots.get(&id)?.flight {
            Flight::Beam(beam) => Some((beam.end, beam.target, beam.power)),
            _ => None,
        }
    }
}

impl Shot {
    pub(super) fn is_flying(&self) -> bool {
        !self.exploded
    }
    /// Where a straight shot is at a time.
    fn along(&self, time: u32) -> Option<Vector> {
        let Flight::Straight(legs) = &self.flight else {
            return None;
        };
        let leg = legs.iter().find(|leg| time <= leg.to);
        let point = |leg: &Leg| sum(leg.start, leg.velocity, (time - leg.from) as f32 * 0.001);
        leg.map(point).or(legs.last().map(|leg| leg.end))
    }
}

impl Vm<Sim> {
    /// Start the flight of a new projectile.
    pub(super) fn launch(&mut self, id: u32) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        if self.host.numbered(id, "sourceObject").is_none() {
            let text = "Projectile::onAdd: mSourceObjectId is invalid";
            self.print(Level::Error, text.into());
        }
        let start = self.host.floats(id, "initialPosition");
        let direction = self.host.floats(id, "initialDirection");
        let drift = self.host.drift(id, data);
        let life = self.host.number(data, "lifetimeMS") as u32;
        let (start, last, flight) = if self.host.is_a(id, "LinearProjectile") {
            let legs = self.path(data, start, sent(direction, DIRECTION_BITS), drift, life);
            let end = legs.last().map_or(0, |leg| leg.to);
            (start, end / TICK + LINGER_TICKS, Flight::Straight(legs))
        } else if self.host.is_a(id, "GrenadeProjectile") {
            let speed = self.host.number(data, "muzzleVelocity");
            let velocity = sum(drift, direction, speed);
            let armed = self.host.number(data, "armingDelayMS") as u32 / TICK;
            let far = length(velocity);
            let start = if far > 0.01 {
                sum(start, velocity, -SETBACK / far)
            } else {
                start
            };
            (start, life / TICK, Flight::Falling { velocity, armed })
        } else if self.host.is_a(id, "SeekerProjectile") {
            let speed = self.host.number(data, "muzzleVelocity");
            let seeker = Seeker::new(direction, speed, drift);
            let last = life / TICK + LINGER_TICKS;
            (start, last, Flight::Seeking(seeker))
        } else {
            let last = self.beam_life(id, data);
            (start, last, Flight::Beam(Beam::default()))
        };
        let beam = matches!(flight, Flight::Beam(_));
        let shot = Shot {
            ticks: 0,
            last,
            exploded: false,
            flight,
            end: None,
            turns: 0,
            drift,
        };
        self.host.shots.insert(id, shot);
        self.host.launched.push(id);
        self.host.set_position(id, start);
        if beam {
            self.start_beam(id, data);
        }
    }
    /// A shot ends without an explosion. Only the server takes its shots away.
    fn vanish(&mut self, id: u32) {
        if !self.host.mirrored {
            self.delete(id);
        } else if let Some(shot) = self.host.shots.get_mut(&id) {
            shot.exploded = true;
        }
    }
    /// A shot disappears.
    pub(super) fn end_projectile(&mut self, id: u32) {
        self.zap(id, None);
    }

    /// Plan a straight shot up to the first solid thing. Water slows it down,
    /// turns it away or sets it off.
    fn path(
        &mut self,
        data: u32,
        start: Vector,
        direction: Vector,
        drift: Vector,
        life: u32,
    ) -> Vec<Leg> {
        let speed = |vm: &Self, name| sum(drift, direction, vm.host.number(data, name));
        if self.host.liquid(start, 1.).is_some() {
            let velocity = speed(self, "wetVelocity");
            return vec![self.leg(start, velocity, 0, life)];
        }
        let mut first = self.leg(start, speed(self, "dryVelocity"), 0, life);
        let Some(water) = self.cast_surface(start, first.end) else {
            return vec![first];
        };
        let way = sum(first.end, start, -1.);
        let part = length(sum(water.point, start, -1.)) / length(way).max(f32::EPSILON);
        first.to = (first.to as f32 * part) as u32;
        (first.end, first.normal, first.hit) = (water.point, water.normal, false);

        let velocity = if !self.host.is_on(data, "explodeOnWaterImpact") {
            speed(self, "wetVelocity")
        } else {
            let angle = self.host.number(data, "reflectOnWaterImpactAngle");
            let steep = (90. - angle).to_radians().cos();
            let along = dot(first.velocity, water.normal).abs() / length(first.velocity);
            if along >= steep || self.host.liquid_kind(water.object) > LAST_WATER {
                first.hit = true;
                return vec![first];
            }
            reflect(first.velocity, water.normal)
        };
        let second = self.leg(first.end, velocity, first.to, life);
        vec![first, second]
    }
    fn leg(&mut self, start: Vector, velocity: Vector, from: u32, life: u32) -> Leg {
        let left = life.saturating_sub(from) as f32;
        let end = sum(start, velocity, left * 0.001);
        let hit = self.cast(start, end, self.types(&FIXED), &[]);
        let speed = length(velocity).max(f32::EPSILON);
        let mut leg = Leg {
            start,
            velocity,
            from,
            to: life,
            end,
            normal: velocity.map(|n| -n / speed),
            hit: hit.is_some(),
            object: None,
        };
        if let Some(hit) = hit {
            let whole = length(sum(end, start, -1.)).max(f32::EPSILON);
            let part = length(sum(hit.point, start, -1.)) / whole;
            leg.to = from + (left * part) as u32;
            (leg.end, leg.normal, leg.object) = (hit.point, hit.normal, Some(hit.object));
        }
        leg
    }

    pub(super) fn tick_projectile(&mut self, id: u32) {
        let Some(shot) = self.host.shots.get_mut(&id) else {
            return;
        };
        shot.ticks += 1;
        if shot.ticks >= shot.last {
            return self.vanish(id);
        }
        if shot.exploded {
            return;
        }
        let spared: Vec<u32> = if shot.ticks < SPARE_TICKS {
            let fields = ["sourceObject", "vehicleObject"].into_iter();
            fields.filter_map(|f| self.host.numbered(id, f)).collect()
        } else {
            Vec::new()
        };
        match self.host.shots[&id].flight {
            Flight::Straight(_) => self.fly(id, &spared),
            Flight::Falling { velocity, armed } => self.fall(id, velocity, armed, &spared),
            Flight::Beam(_) => self.tick_beam(id),
            Flight::Seeking(_) => self.seek(id),
        }
    }
    fn fly(&mut self, id: u32, spared: &[u32]) {
        let shot = &self.host.shots[&id];
        let Flight::Straight(legs) = &shot.flight else {
            return;
        };
        let Some(last) = legs.last() else { return };
        if (shot.ticks - 1) * TICK >= last.to {
            let (point, normal, object) = (last.end, last.normal, last.object);
            let data = self.host.reference(id, "dataBlock");
            let ends = data.is_some_and(|data| self.host.is_on(data, "explodeOnDeath"));
            if !last.hit && !ends {
                return self.vanish(id);
            }
            if let Some(object) = object {
                self.strike(id, object, point, normal);
            }
            return self.explode(id, point, normal, true);
        }
        let time = shot.ticks * TICK;
        let to = shot.along(time).unwrap_or(last.end);
        self.pass_surface(id, to);
        let mask = if self.host.mirrored && !self.host.data_is_on(id, "doDynamicClientHits") {
            0
        } else {
            self.types(&MOVING)
        };
        match self.cast(self.host.position(id), to, mask, spared) {
            Some(Hit {
                object,
                point,
                normal,
            }) => {
                self.host.set_position(id, point);
                self.strike(id, object, point, normal);
                self.explode(id, point, normal, true);
            }
            None => self.host.set_position(id, to),
        }
    }
    fn fall(&mut self, id: u32, mut velocity: Vector, armed: u32, spared: &[u32]) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let touch = if self.host.is_a(id, "EnergyProjectile") {
            Touch::Bolt
        } else if self.host.is_a(id, "BombProjectile") {
            Touch::Bomb
        } else {
            Touch::Grenade
        };
        // Bolts can hit whoever fired them.
        let spared = if touch == Touch::Bolt { &[] } else { spared };
        let step = TICK as f32 * 0.001;
        let n = |name| self.host.number(data, name);
        let (friction, bounce) = (n("grenadeFriction"), n("grenadeElasticity"));
        let mut from = self.host.position(id);
        let liquid = self.host.liquid(from, 1.);
        if liquid.is_some_and(|liquid| liquid.kind <= LAST_WATER) {
            velocity = sum(velocity, velocity, -15. * n("drag") * step);
        }
        velocity[2] += GRAVITY * n("gravityMod") * step;
        let mut to = sum(from, velocity, step);

        // Lava sets it off.
        let surface = self.cast_surface(from, to);
        if let Some(hit) = surface.filter(|h| self.host.liquid_kind(h.object) > LAST_WATER) {
            return self.end(id, hit);
        }
        self.pass_surface(id, to);
        let moving = self.types(&MOVING);
        let mask = self.types(&FIXED) | moving;
        let mut left = 1.;
        let mut turns = 0;
        let mut place = None;
        for _ in 0..MOST_BOUNCES {
            let way = sum(to, from, -1.);
            let hit = if way.iter().all(|n| n.abs() < 1e-4) {
                None
            } else {
                self.cast(from, to, mask, spared)
            };
            let Some(hit) = hit else {
                place = Some(to);
                break;
            };
            let moving = self.host.type_mask(hit.object) & moving != 0;
            let sets_off = match touch {
                Touch::Grenade => false,
                Touch::Bolt => moving,
                Touch::Bomb => true,
            };
            if sets_off || self.host.shots[&id].ticks > armed {
                let (object, point, normal) = (hit.object, hit.point, hit.normal);
                self.end(id, hit);
                if touch == Touch::Bolt && self.host.get(id).is_some() {
                    self.strike(id, object, point, normal);
                }
                return;
            }
            turns += 1;
            let normal = hit.normal;
            velocity = reflect(velocity, normal);
            if touch == Touch::Grenade {
                let slide = sum(velocity, normal, -dot(velocity, normal));
                velocity = sum(velocity, slide, -friction).map(|n| n * bounce);
            }
            left *= 1. - length(sum(hit.point, from, -1.)) / length(way);
            from = sum(hit.point, normal, BOUNCE_GAP);
            to = sum(from, velocity, left * step);
        }
        // After too many bounces it stays where it was for this tick.
        if let Some(place) = place {
            self.host.set_position(id, place);
        } else if touch == Touch::Bolt {
            return self.vanish(id);
        }
        if let Some(shot) = self.host.shots.get_mut(&id) {
            shot.flight = Flight::Falling { velocity, armed };
            shot.turns += turns;
        }
    }
    /// Splash where the way to a place goes into a liquid.
    fn pass_surface(&mut self, id: u32, to: Vector) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let from = self.host.position(id);
        let dry = self.host.liquid(from, 0.01).is_none();
        if let Some(hit) = self.cast_surface(from, to).filter(|_| dry) {
            self.splash_at(data, hit.point);
        }
    }
    /// A grenade goes off and disappears a moment later.
    fn end(&mut self, id: u32, hit: Hit) {
        self.host.set_position(id, hit.point);
        if let Some(shot) = self.host.shots.get_mut(&id) {
            shot.last = shot.ticks + LINGER_TICKS;
        }
        self.explode(id, hit.point, hit.normal, false);
    }
    fn strike(&mut self, id: u32, object: u32, point: Vector, normal: Vector) {
        let args = [
            object.to_string().into(),
            "1.000000".into(),
            fixed(point).into(),
            fixed(normal).into(),
        ];
        self.notify_data(id, "onCollision", &args);
    }
    /// One of the marks that this kind of shot leaves on ground and buildings.
    fn scar(&mut self, id: u32, point: Vector, normal: Vector) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let decals = (0..DECALS).filter_map(|i| {
            let name = self.host.text_at(data, "decaldata", &i.to_string());
            self.host.find(&name)
        });
        let decals: Vec<_> = decals.collect();
        if decals.is_empty() {
            return;
        }
        let near = |far: f32| sum(point, normal, far);
        let mask = self.types(&["Terrain", "Interior"]);
        if self.cast(near(0.1), near(-0.1), mask, &[]).is_none() {
            return;
        }
        // Only for looks, so the game's own dice stay as they are.
        let dice = self.host.blasts.dice();
        let up = std::array::from_fn(|i| dice[i] - 0.5);
        let decal = decals[(dice[3] * decals.len() as f32) as usize % decals.len()];
        self.stamp(decal, point, normal, up);
    }
    fn explode(&mut self, id: u32, point: Vector, normal: Vector, straight: bool) {
        // The hit may have deleted it.
        let Some(shot) = self.host.shots.get_mut(&id) else {
            return;
        };
        shot.exploded = true;
        shot.end = Some([point, normal]);
        self.blast(id, point, normal);
        self.scar(id, point, normal);
        let point = fixed(sum(point, normal, OFF_SURFACE)).into();
        let strength = if straight { "1.000000" } else { "1.0" };
        self.notify_data(id, "onExplode", &[point, strength.into()]);
    }
}
