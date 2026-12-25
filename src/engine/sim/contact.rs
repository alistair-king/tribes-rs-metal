//! What happens when things meet: collision callbacks, triggers, liquid and
//! the edge of the mission area.
use super::{
    methods::{add_rows, this, Row},
    space::Bounds,
    Sim,
};
use crate::{
    collision::V,
    engine::{
        boot::TICK,
        matrix::{self, Vector},
        vm::{number::to_int, Objects, Vm},
    },
    movement::body::Medium,
};
use std::rc::Rc;

/// Two objects that stay in contact are reported again after this many
/// milliseconds.
const CONTACT_TIME: u32 = 250;

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

/// A corner and three edges, before scaling.
const CUBE: [f32; 12] = [0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1.];

/// The objects inside a trigger.
#[derive(Default)]
pub(super) struct Trigger {
    inside: Vec<u32>,
    /// Milliseconds since the last look.
    waited: u32,
}

pub(super) struct Liquid {
    pub id: u32,
    pub medium: Medium,
    /// See `liquid_kind`.
    pub kind: usize,
}

/// Whether a box reaches into a block given by a corner and three edges.
pub(super) fn block_meets([corner, x, y, z]: [Vector; 4], [low, high]: Bounds) -> bool {
    let v = |[x, y, z]: Vector| V(x, y, z);
    let edges = [v(x), v(y), v(z)];
    let middle = v(corner) + (edges[0] + edges[1] + edges[2]) * 0.5;
    let half = (v(high) - v(low)) * 0.5;
    let between = middle - (v(low) + v(high)) * 0.5;
    let sides = [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)];
    let apart = |axis: V| {
        let block: f32 = edges.iter().map(|e| e.dot(axis).abs() * 0.5).sum();
        let boxed = half.0 * axis.0.abs() + half.1 * axis.1.abs() + half.2 * axis.2.abs();
        between.dot(axis).abs() > block + boxed
    };
    let faces = [(0, 1), (1, 2), (2, 0)].map(|(a, b)| edges[a].cross(edges[b]));
    let crossed = sides.iter().flat_map(|s| edges.map(|e| s.cross(e)));
    !sides.into_iter().chain(faces).chain(crossed).any(apart)
}

impl Sim {
    /// Position of a liquid's kind in the list the class gives.
    pub(super) fn liquid_kind(&self, id: u32) -> usize {
        let kind = self.text(id, "liquidType");
        let field = self.class(id).field("liquidtype");
        let mut kinds = field.iter().flat_map(|f| f.words.iter());
        kinds
            .position(|k| k.eq_ignore_ascii_case(&kind))
            .unwrap_or(0)
    }
    /// The liquid around something of this height.
    pub(super) fn liquid(&self, [x, y, z]: Vector, height: f32) -> Option<Liquid> {
        self.space.placed.iter().copied().find_map(|id| {
            if !self.is_a(id, "WaterBlock") {
                return None;
            }
            let [left, front, bottom] = self.position(id);
            let [width, length, depth]: Vector = self.floats(id, "scale");
            let top = bottom + depth;
            let within =
                (left..=left + width).contains(&x) && (front..=front + length).contains(&y);
            if !within || !(bottom..top).contains(&z) {
                return None;
            }
            Some(Liquid {
                id,
                medium: Medium {
                    coverage: ((top - z) / height.max(0.01)).min(1.),
                    density: self.number(id, "density"),
                    viscosity: self.number(id, "viscosity"),
                },
                kind: self.liquid_kind(id),
            })
        })
    }
}

impl Vm<Sim> {
    /// Tell both sides that they touch, unless they were told a moment ago. The
    /// result is whether this touch is new.
    pub(super) fn contact(&mut self, id: u32, other: u32) -> bool {
        let now = self.host.time;
        let recent = &mut self.host.shape(id).contacts;
        recent.retain(|(_, until)| *until >= now);
        if recent.iter().any(|(known, _)| *known == other) {
            return false;
        }
        recent.push((other, now + CONTACT_TIME));
        for (a, b) in [(id, other), (other, id)] {
            if self.host.get(a).is_some() && self.host.get(b).is_some() {
                self.notify_data(a, "onCollision", &[b.to_string().into()]);
            }
        }
        true
    }
    /// What a player walks into without being stopped.
    pub(super) fn pass_through(&mut self, id: u32) {
        let around = self.world_box(id);
        for trigger in self.host.triggers_near(around) {
            self.enter_trigger(trigger, id);
        }
        let loose = self.types(&["Item", "Corpse"]);
        for other in self.inside(around, loose) {
            if other != id && !self.host.shape(other).item.ignores(id) {
                self.contact(id, other);
            }
        }
    }
    /// Report entering and leaving liquid.
    pub(super) fn wet(&mut self, id: u32, liquid: Option<Liquid>) {
        match (liquid, self.host.shape(id).liquid) {
            (Some(now), None) => {
                self.host.shape(id).liquid = Some(now.kind);
                let coverage = f64::from(now.medium.coverage).to_string();
                let args = [coverage.into(), now.kind.to_string().into()];
                self.notify_data(id, "onEnterLiquid", &args);
            }
            (None, Some(kind)) => {
                self.host.shape(id).liquid = None;
                self.notify_data(id, "onLeaveLiquid", &[kind.to_string().into()]);
            }
            _ => {}
        }
    }
    /// Report a player crossing the edge of the mission.
    pub(super) fn check_area(&mut self, id: u32) {
        let Some(area) = self.host.find("MissionArea") else {
            return;
        };
        let [left, front, width, length] = matrix::numbers(&self.host.text(area, "area"));
        let [x, y, _] = self.host.position(id);
        let outside = !(left..=left + width).contains(&x) || !(front..=front + length).contains(&y);
        if std::mem::replace(&mut self.host.shape(id).outside, outside) != outside {
            let call = if outside {
                "onLeaveMissionArea"
            } else {
                "onEnterMissionArea"
            };
            self.notify_data(id, call, &[]);
        }
    }

    fn enter_trigger(&mut self, trigger: u32, id: u32) {
        let known = |sim: &Sim| {
            sim.triggers
                .get(&trigger)
                .is_some_and(|t| t.inside.contains(&id))
        };
        if known(&self.host) || !self.is_in_trigger(trigger, id) {
            return;
        }
        let state = self.host.triggers.entry(trigger).or_default();
        state.inside.push(id);
        self.notify_data(trigger, "onEnterTrigger", &[id.to_string().into()]);
    }
    fn is_in_trigger(&mut self, trigger: u32, id: u32) -> bool {
        let around = self.world_box(id);
        block_meets(self.host.block(trigger), around)
    }
    /// A trigger looks at its contents only as often as its datablock says.
    pub(super) fn tick_trigger(&mut self, id: u32) {
        let period = to_int(&self.data_text(id, "tickPeriodMS"));
        let Some(state) = self.host.triggers.get_mut(&id) else {
            return;
        };
        if state.inside.is_empty() {
            return;
        }
        // One tick later than the period suggests, as in the original.
        if state.waited <= period {
            state.waited += TICK;
            return;
        }
        state.waited = 0;
        for other in state.inside.clone().into_iter().rev() {
            if self.host.get(other).is_some() && !self.is_in_trigger(id, other) {
                self.leave_trigger(id, other);
            }
        }
        let occupied = |t: &Trigger| !t.inside.is_empty();
        if self.host.triggers.get(&id).is_some_and(occupied) {
            self.notify_data(id, "onTickTrigger", &[]);
        }
    }
    fn leave_trigger(&mut self, trigger: u32, id: u32) {
        let Some(state) = self.host.triggers.get_mut(&trigger) else {
            return;
        };
        let count = state.inside.len();
        state.inside.retain(|other| *other != id);
        if state.inside.len() < count {
            self.notify_data(trigger, "onLeaveTrigger", &[id.to_string().into()]);
        }
    }
    /// An object that disappears leaves its triggers first.
    pub(super) fn leave_triggers(&mut self, id: u32) {
        self.host.triggers.remove(&id);
        let mut inside: Vec<_> = self.host.triggers.keys().copied().collect();
        inside.sort_unstable();
        for trigger in inside {
            self.leave_trigger(trigger, id);
        }
    }
    fn data_text(&self, id: u32, name: &str) -> Rc<str> {
        let data = self.host.reference(id, "dataBlock");
        data.map_or_else(|| "".into(), |data| self.host.text(data, name))
    }
}

impl Sim {
    /// A corner and three edges in the world.
    pub(super) fn block(&self, id: u32) -> [Vector; 4] {
        let n: [f32; 12] = if self.is_a(id, "ForceFieldBare") {
            CUBE
        } else {
            self.floats(id, "polyhedron")
        };
        let place = self.transform(id);
        let scale: Vector = self.floats(id, "scale");
        let part = |i: usize| std::array::from_fn(|k| n[i * 3 + k] * scale[k]);
        [
            place.point(part(0)),
            matrix::apply(place.rotation, part(1)),
            matrix::apply(place.rotation, part(2)),
            matrix::apply(place.rotation, part(3)),
        ]
    }
    fn triggers_near(&self, around: Bounds) -> Vec<u32> {
        let placed = self.space.placed.iter().copied();
        placed
            .filter(|id| self.is_a(*id, "Trigger"))
            .filter(|id| block_meets(self.block(*id), around))
            .collect()
    }
}

const CALLS: &[Row] = &[
    ("Trigger", "getNumObjects", |vm, a| {
        let state = vm.host.triggers.get(&this(a));
        (state.map_or(0, |t| t.inside.len()) as u32).into()
    }),
    ("Trigger", "getObject", |vm, a| {
        let state = vm.host.triggers.get(&this(a));
        let object = state.and_then(|t| t.inside.get(to_int(&a[1]) as usize));
        super::methods::id_or_none(object.copied())
    }),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocks_can_lean() {
        // A unit square leaning towards +X as it rises.
        let block = [[0.; 3], [1., 0., 0.], [0., 1., 0.], [2., 0., 2.]];
        let around = |x: f32, z: f32| [[x, 0.4, z], [x + 0.2, 0.6, z + 0.2]];
        assert!(block_meets(block, around(0.5, 0.1)));
        assert!(block_meets(block, around(2., 1.7)));
        assert!(!block_meets(block, around(2., 0.1)));
        assert!(!block_meets(block, around(0.2, 1.7)));
    }
}
