//! Shots that reach their end at once: the sniper rifle, the targeting laser
//! and the beams of the repair pack, the ELF projector and the shock lance.
use super::*;
use crate::engine::{
    sim::{
        methods::{add_rows, this, Row},
        shape::Health,
        space::center,
    },
    vm::number::{to_float, to_int},
};

/// The ELF projector searches from a little below its muzzle.
const ELF_DROP: f32 = 0.4;

#[derive(Default)]
pub(in crate::engine::sim) struct Beam {
    pub end: Vector,
    pub target: Option<u32>,
    /// How strong a sniper shot looks, from 0 to 1.
    pub power: f32,
}

impl Sim {
    fn beam(&mut self, id: u32) -> Option<&mut Beam> {
        match &mut self.shots.get_mut(&id)?.flight {
            Flight::Beam(beam) => Some(beam),
            _ => None,
        }
    }
}

impl Vm<Sim> {
    /// How many ticks a new beam lasts. Scripts end the others.
    pub(super) fn beam_life(&self, id: u32, data: u32) -> u32 {
        let ticks = |name| (self.host.number(data, name) * 1000. / TICK as f32) as u32;
        match &*self.host.class(id).name {
            // Half of the time it only shows, and then it fades.
            "SniperProjectile" => ticks("fadeTime") * 2,
            "ShockLanceProjectile" => ticks("zapDuration"),
            _ => u32::MAX,
        }
    }
    /// What a beam does when it starts.
    pub(super) fn start_beam(&mut self, id: u32, data: u32) {
        if self.host.is_a(id, "SniperProjectile") {
            let from = self.host.floats(id, "initialPosition");
            let direction = self.host.floats(id, "initialDirection");
            if let Some(hit) = self.reach(id, data, from, direction) {
                if self.host.type_mask(hit.object) & self.types(&MOVING) != 0 {
                    self.strike(id, hit.object, hit.point, hit.normal);
                }
            }
        }
        self.tick_beam(id);
    }
    pub(super) fn tick_beam(&mut self, id: u32) {
        // Messages say where the beams of another game end.
        if self.host.mirrored {
            return;
        }
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let Some(source) = self.host.numbered(id, "sourceObject") else {
            return;
        };
        let slot = to_int(&self.host.text(id, "sourceSlot")) as usize;
        match &*self.host.class(id).name {
            "TargetProjectile" => {
                let from = self.muzzle(source, slot).position;
                let direction = self.muzzle_vector(source, slot);
                self.reach(id, data, from, direction);
            }
            "ELFProjectile" => {
                let mut from = self.muzzle(source, slot).position;
                from[2] -= ELF_DROP;
                let ahead = self.muzzle_vector(source, slot);
                let target = self.elf_target(source, data, from, ahead);
                self.zap(id, target);
            }
            _ => {}
        }
    }
    /// Extend a beam to the first thing it meets.
    fn reach(&mut self, id: u32, data: u32, from: Vector, direction: Vector) -> Option<Hit> {
        let mask = self.types(&FIXED) | self.types(&MOVING) | self.types(&["Water"]);
        let end = sum(from, direction, self.host.number(data, "maxRifleRange"));
        let source = self.host.numbered(id, "sourceObject");
        let hit = self.cast(from, end, mask, source.as_slice());
        if let Some(beam) = self.host.beam(id) {
            beam.end = hit.as_ref().map_or(end, |hit| hit.point);
        }
        hit
    }

    /// What an ELF projector can drain: whatever is straight ahead, or else
    /// something in a narrow cone.
    fn elf_target(&mut self, source: u32, data: u32, from: Vector, ahead: Vector) -> Option<u32> {
        let range = self.host.number(data, "beamRange");
        let angle = self.host.number(data, "beamHitWidth").to_radians();
        let moving = self.types(&MOVING);
        let mask = self.types(&FIXED) | moving;
        let hit = self.cast(from, sum(from, ahead, range), mask, &[source]);
        let hit = hit.map(|hit| hit.object).filter(|id| self.drains(*id));
        if hit.is_some() {
            return hit;
        }
        let end = sum(from, ahead, range);
        let side = range * angle.sin();
        let around = [
            std::array::from_fn(|i| from[i].min(end[i]) - side),
            std::array::from_fn(|i| from[i].max(end[i]) + side),
        ];
        let found = self.inside(around, moving);
        found.into_iter().find(|&id| {
            if id == source || !self.drains(id) {
                return false;
            }
            let middle = center(self.world_box(id));
            let way = sum(middle, from, -1.);
            let far = length(way);
            let ahead = dot(way, ahead) >= far * angle.cos();
            let hit = |vm: &mut Self| vm.cast(from, middle, mask, &[source]);
            far < range && ahead && hit(self).is_none_or(|hit| hit.object == id)
        })
    }
    fn drains(&mut self, id: u32) -> bool {
        self.host.is_a(id, "ShapeBase")
            && self.host.type_mask(id) & self.types(&MOVING) != 0
            && self.host.mount(id).is_none()
            && !self.host.data_is_on(id, "isInvincible")
            && self.host.shape(id).health != Health::Destroyed
    }
    /// Tell the scripts when an ELF beam finds or loses its target.
    pub(super) fn zap(&mut self, id: u32, target: Option<u32>) {
        let Some(beam) = self.host.beam(id) else {
            return;
        };
        let old = beam.target;
        if old == target {
            return;
        }
        beam.target = target;
        let source = self.host.text(id, "sourceObject");
        for (name, target) in [("unzapTarget", old), ("zapTarget", target)] {
            if let Some(target) = target.filter(|t| self.host.get(*t).is_some()) {
                self.notify_data(id, name, &[target.to_string().into(), source.clone()]);
            }
        }
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
const CALLS: &[Row] = &[
    ("ELFProjectile", "hasTarget", |vm, a| {
        let target = vm.host.beam(this(a)).and_then(|beam| beam.target);
        target.is_some().into()
    }),
    ("SniperProjectile", "setEnergyPercentage", |vm, a| {
        if let Some(beam) = vm.host.beam(this(a)) {
            beam.power = to_float(&a[1]) as f32;
        }
        ().into()
    }),
];
