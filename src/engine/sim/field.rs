//! Force fields and the zones that change how players move. Scripts open and
//! close a field when its power changes, and it takes a moment to do so.
use super::{
    contact::block_meets,
    methods::{add_rows, this, Row},
    space::Bounds,
    Sim,
};
use crate::engine::{boot::TICK, matrix::Vector, vm::Vm};

#[derive(Clone, Copy, Default, PartialEq)]
enum Gate {
    Closed,
    Closing,
    Opening,
    #[default]
    Open,
}
#[derive(Clone, Copy, Default)]
pub(super) struct Field {
    gate: Gate,
    /// Milliseconds it has been closing.
    shut: u32,
}
/// What the zones around a player do in this tick.
pub(super) struct Zones {
    pub gravity: f32,
    pub force: Vector,
    /// The share of the velocity that is left after each tick.
    pub speed: f32,
}

impl Sim {
    /// Whether a field stops shots and players of the wrong team.
    pub(super) fn is_closed(&self, id: u32) -> bool {
        let gate = self.fields.get(&id).map(|field| field.gate);
        gate == Some(Gate::Closed)
    }
    /// How far a field has closed, from 0 to 1.
    pub(super) fn shut_share(&self, id: u32, data: u32) -> f32 {
        let field = self.fields.get(&id).copied().unwrap_or_default();
        let fade = self.number(data, "fadeMS").max(1.);
        (field.shut as f32 / fade).min(1.)
    }
    /// Its state as messages number it, and the milliseconds since it began to
    /// open or close.
    pub(super) fn gate(&self, id: u32, data: u32) -> (u32, u32) {
        let field = self.fields.get(&id).copied().unwrap_or_default();
        let fade = self.number(data, "fadeMS") as u32;
        match field.gate {
            Gate::Open => (0, 0),
            Gate::Opening => (1, fade.saturating_sub(field.shut)),
            Gate::Closing => (2, field.shut),
            Gate::Closed => (3, 0),
        }
    }
    pub(super) fn receive_gate(&mut self, id: u32, state: u32, time: u32) {
        let data = self.reference(id, "dataBlock");
        let fade = data.map_or(0., |data| self.number(data, "fadeMS")) as u32;
        let (gate, shut) = match state {
            0 => (Gate::Open, 0),
            1 => (Gate::Opening, fade.saturating_sub(time)),
            2 => (Gate::Closing, time),
            _ => (Gate::Closed, fade),
        };
        self.turn(id, gate);
        if let Some(field) = self.fields.get_mut(&id) {
            field.shut = shut;
        }
    }
    pub(super) fn is_idle(&self, zone: u32) -> bool {
        self.idle_zones.contains(&zone)
    }
    pub(super) fn set_idle(&mut self, zone: u32, idle: bool) {
        if idle {
            self.idle_zones.insert(zone);
        } else {
            self.idle_zones.remove(&zone);
        }
    }
    fn turn(&mut self, id: u32, gate: Gate) {
        let field = self.fields.entry(id).or_default();
        let solid = field.gate == Gate::Closed;
        field.gate = gate;
        if solid != (gate == Gate::Closed) {
            self.moved(id);
        }
    }
    /// The side an object is on, as sensors see it.
    fn side(&self, id: u32) -> u32 {
        self.targets.team(self.objects[&id].target)
    }
    /// Closed fields that let a player through.
    pub(super) fn permeable(&self, player: u32) -> Vec<u32> {
        let closed = self.fields.keys().copied();
        let mut open: Vec<_> = closed
            .filter(|id| {
                let same = self.side(*id) == self.side(player);
                let rule = if same {
                    "teamPermiable"
                } else {
                    "otherPermiable"
                };
                self.is_closed(*id) && self.data_is_on(*id, rule)
            })
            .collect();
        open.sort_unstable();
        open
    }
}
impl Vm<Sim> {
    pub(super) fn tick_field(&mut self, id: u32) {
        let field = self.host.fields.get(&id).copied().unwrap_or_default();
        let data = self.host.reference(id, "dataBlock");
        let fade = data.map_or(0., |data| self.host.number(data, "fadeMS")) as u32;
        let (shut, gate) = match field.gate {
            Gate::Closing if field.shut + TICK >= fade => (fade, Gate::Closed),
            Gate::Closing => (field.shut + TICK, Gate::Closing),
            Gate::Opening if field.shut <= TICK => (0, Gate::Open),
            Gate::Opening => (field.shut - TICK, Gate::Opening),
            Gate::Closed | Gate::Open => return,
        };
        self.host.turn(id, gate);
        if let Some(field) = self.host.fields.get_mut(&id) {
            field.shut = shut;
        }
    }
    /// The zones that reach into a box, and those it enters on its way.
    pub(super) fn zones(&self, [low, high]: Bounds, way: Vector) -> Zones {
        let mut found = Zones {
            gravity: 1.,
            force: [0.; 3],
            speed: 1.,
        };
        let passed = [
            std::array::from_fn(|i| low[i] + way[i].min(0.)),
            std::array::from_fn(|i| high[i] + way[i].max(0.)),
        ];
        for &id in &self.host.space.placed {
            if !self.host.is_a(id, "PhysicalZone") || self.host.idle_zones.contains(&id) {
                continue;
            }
            let block = self.host.block(id);
            let inside = block_meets(block, [low, high]);
            // Going in slows down, being inside does not.
            if !inside && block_meets(block, passed) {
                found.speed *= self.host.number(id, "velocityMod");
            }
            if inside {
                found.gravity *= self.host.number(id, "gravityMod");
                let force: Vector = self.host.floats(id, "appliedForce");
                found.force = std::array::from_fn(|i| found.force[i] + force[i]);
            }
        }
        found
    }
    /// A field around a shape that is not closed yet.
    fn field_around(&mut self, id: u32) -> u32 {
        let around = self.world_box(id);
        let mut fields: Vec<_> = self.host.fields.keys().copied().collect();
        fields.sort_unstable();
        let found = fields.into_iter().find(|field| {
            !self.host.is_closed(*field) && block_meets(self.host.block(*field), around)
        });
        found.unwrap_or(0)
    }
}

impl Sim {
    pub(super) fn set_alarm(&mut self, id: u32, on: bool) {
        if on {
            self.alarms.insert(id);
        } else {
            self.alarms.remove(&id);
        }
    }
}
impl Vm<Sim> {
    /// The light of a station goes by itself.
    pub(super) fn tick_glow(&mut self, id: u32) {
        let life = self.host.data_number(id, "lifetime");
        let ticks = self.host.glows.entry(id).or_default();
        *ticks += 1;
        if (*ticks * TICK) as f32 > life * 1000. {
            self.delete(id);
        }
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
const CALLS: &[Row] = &[
    ("ForceFieldBare", "open", |vm, a| {
        let gate = vm.host.fields.get(&this(a)).map(|field| field.gate);
        if matches!(gate, Some(Gate::Closed | Gate::Closing)) {
            vm.host.turn(this(a), Gate::Opening);
        }
        ().into()
    }),
    ("ForceFieldBare", "close", |vm, a| {
        let gate = vm.host.fields.get(&this(a)).map(|field| field.gate);
        if !matches!(gate, Some(Gate::Closed | Gate::Closing)) {
            vm.host.turn(this(a), Gate::Closing);
        }
        ().into()
    }),
    ("PhysicalZone", "activate", |vm, a| {
        vm.host.idle_zones.remove(&this(a));
        ().into()
    }),
    ("PhysicalZone", "deactivate", |vm, a| {
        vm.host.idle_zones.insert(this(a));
        ().into()
    }),
    // Changes the lights of a building.
    ("InteriorInstance", "setAlarmMode", |vm, a| {
        vm.host.set_alarm(this(a), a[1].eq_ignore_ascii_case("on"));
        ().into()
    }),
    ("ShapeBase", "isInForceField", |vm, a| {
        vm.field_around(this(a)).into()
    }),
];
