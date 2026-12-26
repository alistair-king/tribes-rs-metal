//! Shots of a game that runs elsewhere. A message says how a shot begins, and
//! it flies on by the same rules as in our own game. It stays until the server
//! takes it away. Hits on things that move are mostly the server's to tell.
use super::*;
use crate::{
    engine::sim::mirror::tag,
    network::wire::{Record, Value},
};
use std::collections::BTreeMap;

impl Vm<Sim> {
    pub(in crate::engine::sim) fn receive_shot(
        &mut self,
        id: u32,
        object: &Record,
        ghosts: &BTreeMap<u32, u32>,
        new: bool,
    ) {
        let ghost = |name| {
            // An object's own target number comes first under the same name.
            let number = object.all(name).last().filter(|n| **n != Value::None);
            number.and_then(|n| ghosts.get(&tag(n)).copied())
        };
        let fields = [
            ("sourceObject", "source"),
            ("vehicleObject", "vehicle"),
            ("targetObject", "target"),
            ("targetId", "target"),
        ];
        for (field, name) in fields {
            if let Some(other) = ghost(name) {
                self.host.set(id, field, &other.to_string());
            }
        }
        if new {
            self.begin_flight(id, object);
        }
        let place = object.place("position");
        let velocity = object.place("velocity");
        let aim = match (ghost("target"), object.place("targetPoint")) {
            (Some(target), _) => Aim::Object(target),
            (_, Some(point)) => Aim::Point(point),
            _ => Aim::None,
        };
        let Some(shot) = self.host.shots.get_mut(&id) else {
            return;
        };
        let flies = !shot.exploded;
        match &mut shot.flight {
            Flight::Straight(_) => {}
            Flight::Falling { velocity: old, .. } => *old = velocity.unwrap_or(*old),
            Flight::Seeking(seeker) => {
                seeker.velocity = velocity.unwrap_or(seeker.velocity);
                seeker.aim = aim;
            }
            Flight::Beam(beam) => {
                beam.end = object.place("endPoint").unwrap_or(beam.end);
                beam.power = object.float("energy").unwrap_or(beam.power);
                beam.target = ghost("target");
                return;
            }
        }
        if let Some(end) = object.place("endPoint").filter(|_| flies) {
            // It may have been over before we knew of it.
            let normal = object.place("endNormal").unwrap_or([0., 0., 1.]);
            self.host.set_position(id, end);
            self.explode(id, end, normal, true);
        } else if let Some(place) = place.filter(|_| flies && !self.is_straight(id)) {
            self.host.set_position(id, place);
        }
    }
    fn is_straight(&self, id: u32) -> bool {
        let shot = self.host.shots.get(&id);
        shot.is_some_and(|shot| matches!(shot.flight, Flight::Straight(_)))
    }
    fn begin_flight(&mut self, id: u32, object: &Record) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let n = |vm: &Self, name| vm.host.number(data, name);
        let ticks = object.int("ticks").unwrap_or(0) as u32;
        let start = object.place("position").unwrap_or_default();
        let direction = object.place("direction").unwrap_or([0., 0., 1.]);
        let flight = if self.host.is_a(id, "LinearProjectile") {
            let speed = object.float("excessVelocity").unwrap_or(0.);
            let drift = object.place("excessDirection").unwrap_or_default();
            let life = n(self, "lifetimeMS") as u32;
            let drift = drift.map(|part| part * speed);
            Flight::Straight(self.path(data, start, direction, drift, life))
        } else if self.host.is_a(id, "GrenadeProjectile") {
            let armed = n(self, "armingDelayMS") as u32 / TICK;
            let velocity = [0.; 3];
            Flight::Falling { velocity, armed }
        } else if self.host.is_a(id, "SeekerProjectile") {
            Flight::Seeking(Seeker::new(direction, 0., [0.; 3]))
        } else {
            Flight::Beam(Beam::default())
        };
        let shot = Shot {
            ticks,
            last: u32::MAX,
            exploded: false,
            flight,
            end: None,
            turns: 0,
            drift: [0.; 3],
        };
        let place = shot.along(ticks * TICK).unwrap_or(start);
        self.host.shots.insert(id, shot);
        self.host.set_position(id, place);
    }
}
