//! What throws out particles for as long as it is there: shots, weapons, jets,
//! wheels, damaged vehicles and the emitters of a mission.
use super::{add, dot, length, unit, Effects, Flow, Path, Scene};
use crate::engine::{
    matrix::{apply, Transform, Vector},
    sim::Sim,
    vm::{Objects, Vm},
};
use std::collections::HashSet;

const UP: Vector = [0., 0., 1.];
const DOWN: Vector = [0., 0., -1.];
/// Jets blow up dust when the ground is no further away than this.
const DUST_REACH: f32 = 3.;
/// Something that jumped this far does not leave a trail.
const JUMP: f32 = 40.;
/// Nodes of a flying vehicle, by the direction it is pushed.
const AHEAD: [&str; 2] = ["JetNozzle0", "JetNozzle1"];
const BACK: [&str; 1] = ["JetNozzleX"];
const LIFTS: [&str; 2] = ["JetNozzle2", "JetNozzle3"];
const TRAILS: [&str; 4] = ["contrail0", "contrail1", "contrail2", "contrail3"];

/// An emitter that has work to do in this picture.
struct Source {
    /// Tells it from the others of its object.
    part: u32,
    emitter: u32,
    at: Vector,
    axis: Vector,
    velocity: Vector,
    /// How much faster than usual it works.
    rate: f32,
}
struct Sources<'a> {
    vm: &'a mut Vm<Sim>,
    id: u32,
    data: u32,
    velocity: Vector,
    found: Vec<Source>,
}
impl Sources<'_> {
    fn emitter(&self, field: &str, i: Option<usize>) -> Option<u32> {
        let host = &self.vm.host;
        let name = match i {
            Some(i) => host.text_at(self.data, &field.to_ascii_lowercase(), &i.to_string()),
            None => host.text(self.data, field),
        };
        host.find(&name).filter(|_| !name.is_empty())
    }
    fn number(&self, field: &str) -> f32 {
        self.vm.host.number(self.data, field)
    }
    fn add(&mut self, part: u32, emitter: Option<u32>, at: Vector, axis: Vector) {
        self.add_at_rate(part, emitter, at, axis, 1.);
    }
    fn add_at_rate(
        &mut self,
        part: u32,
        emitter: Option<u32>,
        at: Vector,
        axis: Vector,
        rate: f32,
    ) {
        if let Some(emitter) = emitter {
            self.found.push(Source {
                part,
                emitter,
                at,
                axis,
                velocity: self.velocity,
                rate,
            });
        }
    }
    /// Where the ground is, if it is close.
    fn ground(&mut self, at: Vector, reach: f32) -> Option<Vector> {
        let mask = self.vm.types(&["Terrain", "Interior", "Water"]);
        let hit = self.vm.cast(at, add(at, DOWN, reach), mask, &[]);
        hit.map(|hit| hit.point)
    }

    fn shot(&mut self, place: Vector) {
        let Some(age) = self.vm.host.shot_age(self.id) else {
            return;
        };
        let back = unit(self.velocity.map(|n| -n));
        let seeks = self.vm.host.is_a(self.data, "SeekerProjectileData");
        let bubbles = self.emitter("bubbleEmitter", None);
        let wet = self.vm.host.liquid(place, 0.01).is_some();
        if wet && bubbles.is_some() {
            return self.add(2, bubbles, place, back);
        }
        self.add(0, self.emitter("baseEmitter", None), place, back);
        let delay = self.number("emitterDelay");
        if delay >= 0. && age as f32 >= delay {
            self.add(1, self.emitter("delayEmitter", None), place, back);
        }
        if seeks {
            self.add(3, self.emitter("puffEmitter", None), place, back);
            if (age as f32) < self.number("exhaustTimeMs") || self.number("exhaustTimeMs") <= 0. {
                self.add(4, self.emitter("exhaustEmitter", None), place, back);
            }
        }
    }
    fn body(&mut self, place: Transform) {
        let at = place.position;
        let jets = {
            let shape = self.vm.host.shape(self.id);
            shape.body.jetting && shape.mount.is_none()
        };
        let [low, high] = self.vm.world_box(self.id);
        let tall = high[2] - low[2];
        let wet = self.vm.host.liquid(at, tall);
        let covered = wet.as_ref().is_some_and(|l| l.medium.coverage >= 0.99);
        if jets && self.vm.host.is_alive(self.id) {
            let emitter = self.emitter("jetEmitter", None);
            for (i, node) in self.vm.nodes(self.id, "jet").into_iter().enumerate() {
                self.add(i as u32, emitter, place.then(node).position, DOWN);
            }
            if let Some(ground) = self.ground(at, DUST_REACH).filter(|_| wet.is_none()) {
                self.add(8, self.emitter("dustEmitter", None), ground, UP);
            }
        }
        let speed = length(self.velocity);
        if let Some(liquid) = wet {
            if covered {
                let middle = add(at, UP, tall / 2.);
                self.add(10, self.emitter("splashEmitter", Some(2)), middle, UP);
            } else if speed > self.number("splashVelEpsilon") {
                let top = [at[0], at[1], at[2] + tall * liquid.medium.coverage];
                // Milliseconds of work for each metre.
                let rate = (speed * self.number("splashFreqMod") / 1000.).min(4.);
                let along = unit(self.velocity);
                for i in 0..2 {
                    let emitter = self.emitter("splashEmitter", Some(i));
                    self.add_at_rate(11 + i as u32, emitter, top, along, rate);
                }
            }
        }
    }
    fn vehicle(&mut self, place: Transform) {
        let at = place.position;
        let Some(works) = self.vm.host.vehicle_works(self.id) else {
            return;
        };
        let mut part = 0;
        let mut nozzles = |sources: &mut Self, field: &str, names: &[&str], axis: Vector| {
            let emitter = sources.emitter(field, None);
            for name in names {
                part += 1;
                if let Some(node) = sources
                    .vm
                    .node(sources.id, name)
                    .filter(|_| emitter.is_some())
                {
                    let at = place.then(node).position;
                    sources.add(part, emitter, at, apply(place.rotation, axis));
                }
            }
        };
        let speed = length(self.velocity);
        let flies = self.vm.host.is_a(self.data, "FlyingVehicleData");
        if works.jets {
            let ahead = works.axes[1];
            if flies && ahead < -0.1 {
                nozzles(self, "backwardJetEmitter", &BACK, [0., 1., 0.]);
            } else if !flies || ahead > 0.1 {
                nozzles(self, "forwardJetEmitter", &AHEAD, [0., -1., 0.]);
            }
            if flies && ahead.abs() <= 0.1 {
                nozzles(self, "downJetEmitter", &LIFTS, DOWN);
            }
        }
        if flies && speed > self.number("minTrailSpeed") {
            nozzles(self, "trailEmitter", &TRAILS, [0., -1., 0.]);
        }

        let hovers = self.vm.host.is_a(self.data, "HoverVehicleData");
        let reach = self.number(if hovers {
            "triggerTrailHeight"
        } else {
            "triggerDustHeight"
        });
        if let Some(ground) = self.ground(at, reach.max(0.)).filter(|_| speed > 1.) {
            if hovers {
                let offset: Vector = self.vm.host.floats(self.data, "dustTrailOffset");
                let at = place.point(offset);
                let trail = self.emitter("dustTrailEmitter", None);
                self.add(20, trail, [at[0], at[1], ground[2]], UP);
            }
            let at = add(ground, UP, self.number("dustHeight"));
            if !works.lands {
                self.add(21, self.emitter("dustEmitter", None), at, UP);
            }
        }
        if works.lands && speed > 1. {
            let tire = self.emitter("tireEmitter", None);
            let back = unit(self.velocity.map(|n| -n));
            for (i, wheel) in works.touching.iter().enumerate() {
                self.add(30 + i as u32, tire, *wheel, add(back, UP, 1.));
            }
        }

        let hurt = self.vm.host.damage_share(self.id);
        let areas = (self.number("numDmgEmitterAreas") as usize).min(2);
        for level in 0..2 {
            let least = self
                .vm
                .host
                .text_at(self.data, "damageleveltolerance", &level.to_string());
            let least = crate::engine::vm::number::to_float(&least) as f32;
            if least <= 0. || hurt < least {
                continue;
            }
            for area in 0..areas {
                let name = area.to_string();
                let offset = self
                    .vm
                    .host
                    .text_at(self.data, "damageemitteroffset", &name);
                let at = place.point(crate::engine::matrix::numbers(&offset));
                let wet = self.vm.host.liquid(at, 0.01).is_some();
                let emitter = self.emitter("damageEmitter", Some(if wet { 2 } else { level }));
                self.add((40 + level * 2 + area) as u32, emitter, at, UP);
            }
        }
    }
}

impl Scene {
    pub(super) fn sources(
        &mut self,
        vm: &mut Vm<Sim>,
        fx: &mut Effects,
        seconds: f32,
        wind: Vector,
    ) {
        let mut active = HashSet::new();
        for id in vm.host.space.placed.clone() {
            let sim = &mut vm.host;
            if sim.is_hidden(id) {
                continue;
            }
            let Some(data) = sim.reference(id, "dataBlock") else {
                continue;
            };
            let velocity = if sim.is_a(id, "ShapeBase") {
                let crate::collision::V(x, y, z) = sim.shape(id).body.velocity;
                [x, y, z]
            } else {
                sim.shot_velocity(id)
            };
            let now = sim.transform(id);
            let place = self.shown.get(&id).copied().unwrap_or(now);
            let kinds = ["Projectile", "Player", "Vehicle", "ParticleEmissionDummy"];
            let kind = kinds.into_iter().find(|kind| sim.is_a(id, kind));
            let mut sources = Sources {
                vm,
                id,
                data,
                velocity,
                found: Vec::new(),
            };
            match kind {
                Some("Projectile") => sources.shot(place.position),
                Some("Player") => sources.body(place),
                Some("Vehicle") => sources.vehicle(place),
                Some(_) => {
                    let emitter = sources.vm.host.reference(id, "emitter");
                    let rate = sources.number("timeMultiple");
                    let axis = apply(place.rotation, UP);
                    let speed = sources.vm.host.number(id, "velocity");
                    sources.velocity = axis.map(|n| n * speed);
                    sources.add_at_rate(0, emitter, place.position, axis, rate);
                }
                None => {}
            }
            if sources.vm.host.is_a(id, "ShapeBase") {
                let shift = place.then(now.inverse());
                for (slot, emitter) in sources.vm.image_emitters(id) {
                    let muzzle = shift.then(sources.vm.muzzle(id, slot));
                    let ahead = crate::engine::sim::space::forward(muzzle.rotation);
                    sources.add(100 + slot as u32, Some(emitter), muzzle.position, ahead);
                }
            }
            for source in sources.found {
                let key = (id, source.part);
                let Some(jet) = fx.particles.jet(vm, source.emitter) else {
                    continue;
                };
                active.insert(key);
                let same = |flow: &Flow| std::rc::Rc::ptr_eq(&flow.jet, &jet);
                if !fx.flows.get(&key).is_some_and(|(flow, _)| same(flow)) {
                    let flow = Flow::new(jet, &mut fx.dice);
                    fx.flows.insert(key, (flow, source.at));
                }
                let Some((flow, before)) = fx.flows.get_mut(&key) else {
                    continue;
                };
                let way = add(source.at, *before, -1.);
                let from = if dot(way, way) > JUMP * JUMP {
                    source.at
                } else {
                    *before
                };
                let path = Path {
                    from,
                    to: source.at,
                    axis: source.axis,
                    velocity: source.velocity,
                };
                let time = seconds * source.rate;
                fx.particles.flow(flow, path, time, wind, &mut fx.dice);
                *before = source.at;
            }
        }
        fx.flows.retain(|key, _| active.contains(key));
    }
}
