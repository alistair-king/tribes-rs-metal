//! Weather that acts by itself: lightning, burning rocks from the sky, and how
//! strong rain, clouds and fog are at the moment.
use super::{
    methods::{add_rows, this, truth, Row},
    sound::Place,
    space::center,
    Sim, TICK,
};
use crate::{
    engine::{
        matrix::{self, Transform, Vector},
        vm::{number::to_float, random, Objects, Vm},
    },
    network::wire::{Record, Value},
};
use std::{collections::HashMap, f32::consts::TAU};

const MINUTE: f32 = 60_000.;
/// Metres that thunder covers in a second.
const SOUND: f32 = 330.;
/// Milliseconds that a bolt can be seen.
pub(super) const FLASH: u32 = 600;

/// Something that changes slowly from one strength to another.
#[derive(Clone, Copy)]
struct Change {
    from: f32,
    to: f32,
    start: u32,
    length: u32,
}
/// Parts of the weather that scripts can fade in and out.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Part {
    Drops,
    Clouds,
    Fog,
}
#[derive(Clone)]
pub(super) struct Bolt {
    pub storm: u32,
    pub from: Vector,
    pub to: Vector,
    pub time: u32,
}
#[derive(Default)]
pub(super) struct Weather {
    changes: HashMap<(u32, Part), Change>,
    /// Milliseconds until the next strike or rock.
    waits: HashMap<u32, f32>,
    pub bolts: Vec<Bolt>,
    /// Thunder on its way: when, which and from where.
    thunder: Vec<(u32, u32, Vector)>,
}

impl Sim {
    /// Strength of a part of the weather, from 0 to 1.
    pub(super) fn strength(&self, id: u32, part: Part) -> f32 {
        let Some(change) = self.weather.changes.get(&(id, part)) else {
            return match part {
                Part::Drops => self.number(id, "percentage").clamp(0., 1.),
                _ => 1.,
            };
        };
        let gone = self.time.saturating_sub(change.start) as f32;
        let share = (gone / change.length.max(1) as f32).min(1.);
        change.from + (change.to - change.from) * share
    }
    fn change(&mut self, id: u32, part: Part, to: f32, seconds: f64) {
        let change = Change {
            from: self.strength(id, part),
            to: to.clamp(0., 1.),
            start: self.time,
            length: (seconds.max(0.) * 1000.) as u32,
        };
        self.weather.changes.insert((id, part), change);
    }
    /// From 0 to 1, without touching the scripts' dice.
    fn chance(&mut self) -> f32 {
        random(&mut self.dice) as f32 / 0x7fff_ffff as f32
    }
}

impl Vm<Sim> {
    pub(super) fn tick_weather(&mut self) {
        for id in self.host.space.placed.clone() {
            if self.host.is_a(id, "Lightning") {
                // A server decides where they strike.
                if !self.host.mirrored && self.is_due(id, "strikesPerMinute") {
                    self.strike_somewhere(id);
                }
            } else if self.host.is_a(id, "FireballAtmosphere") && self.is_due(id, "dropsPerMinute")
            {
                self.drop_rock(id);
            }
        }
        let now = self.host.time;
        let weather = &mut self.host.weather;
        weather.bolts.retain(|bolt| bolt.time + FLASH > now);
        let (due, later) = std::mem::take(&mut weather.thunder)
            .into_iter()
            .partition(|(time, ..)| *time <= now);
        weather.thunder = later;
        let due: Vec<_> = due;
        for (_, profile, at) in due {
            if self.host.get(profile).is_some() {
                self.sound(Some(profile), Place::At(at));
            }
        }
    }
    fn is_due(&mut self, id: u32, rate: &str) -> bool {
        let rate = self.host.number(id, rate);
        if rate <= 0. {
            return false;
        }
        let wait = self.host.weather.waits.entry(id).or_insert(MINUTE / rate);
        *wait -= TICK as f32;
        let due = *wait <= 0.;
        if due {
            *wait += MINUTE / rate;
        }
        due
    }

    /// As in the original: pick a place in the storm. The highest thing around
    /// it that nothing covers may draw the bolt.
    fn strike_somewhere(&mut self, id: u32) {
        let middle = self.host.position(id);
        let size: Vector = self.host.floats(id, "scale");
        let [x, y] = [0, 1].map(|i| middle[i] + (self.host.chance() - 0.5) * size[i]);
        let [top, low] = [0.5, -0.5].map(|part| middle[2] + size[2] * part);
        let radius = self.host.number(id, "strikeRadius");
        let around = [[x - radius, y - radius, low], [x + radius, y + radius, top]];
        let mask = self.types(&["Player", "Vehicle"]);
        let mut best: Option<(Vector, u32)> = None;
        for target in self.inside(around, mask) {
            let at = center(self.world_box(target));
            let hit = self.cast([at[0], at[1], top], [at[0], at[1], low], u32::MAX, &[]);
            let open = hit.is_some_and(|hit| hit.object == target);
            if open && best.is_none_or(|(known, _)| at[2] > known[2]) {
                best = Some((at, target));
            }
        }
        let lucky = self.host.chance() <= self.host.number(id, "chanceToHitTarget");
        match best.filter(|_| lucky) {
            Some((_, target)) => self.strike_object(id, target),
            None => self.bolt(id, [x, y], None),
        }
    }
    /// Where a server says, as a part of the way from side to side.
    pub(super) fn strike_part(&mut self, id: u32, part: [f32; 2]) {
        let middle = self.host.position(id);
        let size: Vector = self.host.floats(id, "scale");
        let at = [0, 1].map(|i| middle[i] + (part[i] - 0.5) * size[i]);
        self.bolt(id, at, None);
    }
    fn strike_object(&mut self, id: u32, target: u32) {
        let [x, y, _] = center(self.world_box(target));
        self.bolt(id, [x, y], Some(target));
    }
    /// Tell everyone elsewhere where it strikes.
    fn post_bolt(&mut self, id: u32, at: [f32; 2], target: Option<u32>) {
        let middle = self.host.position(id);
        let size: Vector = self.host.floats(id, "scale");
        for guest in self.host.net.guests.values_mut() {
            let Some(storm) = guest.seen.number(id) else {
                continue;
            };
            let part = |i: usize| ((at[i] - middle[i]) / size[i].max(1.) + 0.5).clamp(0., 1.);
            let mut fields = vec![
                ("lightning", Value::Number(storm.into())),
                ("x", Value::Number(part(0).into())),
                ("y", Value::Number(part(1).into())),
            ];
            if let Some(target) = target.and_then(|id| guest.seen.number(id)) {
                fields.push(("target", Value::Number(target.into())));
            }
            guest.peer.link.post(Record {
                class: "LightningStrikeEvent",
                fields,
            });
        }
    }
    fn bolt(&mut self, id: u32, [x, y]: [f32; 2], target: Option<u32>) {
        self.post_bolt(id, [x, y], target);
        let middle = self.host.position(id);
        let [_, _, tall]: Vector = self.host.floats(id, "scale");
        let (top, low) = (middle[2] + tall / 2., middle[2] - tall / 2.);
        let hit = self.cast([x, y, top], [x, y, low], u32::MAX, &[]);
        let (to, normal) = hit.map_or(([x, y, low], [0., 0., 1.]), |hit| (hit.point, hit.normal));
        let angle = self.host.chance() * TAU;
        let away = self.host.number(id, "boltStartRadius") * self.host.chance();
        let from = [x + angle.cos() * away, y + angle.sin() * away, top];
        let time = self.host.time;
        let bolt = Bolt {
            storm: id,
            from,
            to,
            time,
        };
        self.host.weather.bolts.push(bolt);
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        self.sound_of(data, "strikeSound", Place::At(to));
        let which = ((self.host.chance() * 8.) as u32).min(7).to_string();
        let thunder = self.host.text_at(data, "thundersounds", &which);
        if let Some(profile) = self.host.find(&thunder) {
            let ear = self.host.own_control();
            let far = ear.map_or(0., |ear| {
                let at = self.host.position(ear);
                (0..3).map(|i| (at[i] - to[i]).powi(2)).sum::<f32>().sqrt()
            });
            let due = time + (far / SOUND * 1000.) as u32;
            self.host.weather.thunder.push((due, profile, to));
        }
        if let Some(target) = target {
            let args = [
                id.to_string().into(),
                target.to_string().into(),
                matrix::print(&to).into(),
                matrix::print(&normal).into(),
            ];
            self.notify(data, "applyDamage", &args);
        }
    }

    /// A burning rock, which does no harm.
    fn drop_rock(&mut self, id: u32) {
        let n = |vm: &Self, name| vm.host.number(id, name);
        let data = self.host.reference(id, "dataBlock");
        let Some(rock) = data.and_then(|data| self.host.reference(data, "fireball")) else {
            return;
        };
        let (angle, away) = (self.host.chance() * TAU, self.host.chance().sqrt());
        let away = away * n(self, "dropRadius");
        let [x, y, z] = self.host.position(id);
        let position = [
            x + angle.cos() * away,
            y + angle.sin() * away,
            z + n(self, "dropHeight"),
        ];
        let (low, high) = (n(self, "minDropAngle"), n(self, "maxDropAngle"));
        let theta = (low + (high - low) * self.host.chance()).to_radians();
        let phi = self.host.chance() * TAU;
        let way = super::scene::tilt(self.host.floats(id, "dropDir"), theta, phi);
        let speed = n(self, "startVelocity");
        let place = Transform {
            position,
            rotation: matrix::IDENTITY,
        };
        self.show(rock, place, way, way.map(|n| n * speed));
    }
}

fn shown(text: &str) -> f32 {
    f32::from(u8::from(truth(text)))
}
pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
const CALLS: &[Row] = &[
    ("Lightning", "strikeRandomPoint", |vm, a| {
        vm.strike_somewhere(this(a));
        ().into()
    }),
    ("Lightning", "strikeObject", |vm, a| {
        if let Some(target) = vm.host.find(&a[1]) {
            vm.strike_object(this(a), target);
        }
        ().into()
    }),
    ("Precipitation", "setPercentage", |vm, a| {
        let to = to_float(&a[1]) as f32;
        vm.host.change(this(a), Part::Drops, to, 0.);
        ().into()
    }),
    // Strength and seconds to get there.
    ("Precipitation", "stormPrecipitation", |vm, a| {
        let to = to_float(&a[1]) as f32;
        vm.host.change(this(a), Part::Drops, to, to_float(&a[2]));
        ().into()
    }),
    ("Precipitation", "stormShow", |vm, a| {
        vm.host.change(this(a), Part::Drops, shown(&a[1]), 0.);
        ().into()
    }),
    ("Sky", "stormClouds", |vm, a| {
        vm.host
            .change(this(a), Part::Clouds, shown(&a[1]), to_float(&a[2]));
        ().into()
    }),
    ("Sky", "stormCloudsShow", |vm, a| {
        vm.host.change(this(a), Part::Clouds, shown(&a[1]), 0.);
        ().into()
    }),
    ("Sky", "stormFog", |vm, a| {
        let to = to_float(&a[1]) as f32;
        vm.host.change(this(a), Part::Fog, to, to_float(&a[2]));
        ().into()
    }),
    ("Sky", "stormFogShow", |vm, a| {
        vm.host.change(this(a), Part::Fog, shown(&a[1]), 0.);
        ().into()
    }),
];
