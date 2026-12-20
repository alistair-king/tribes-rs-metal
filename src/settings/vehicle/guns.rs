//! Trigger and image callbacks share the vehicle fields created by onAdd.
use super::{Data, Fields, Instance, Native, Program, Val, DATA};
use crate::{
    collision::V,
    fire::{Binding, FireContext, Input},
    image_state::{Cursor, Graph},
    script::{
        events::{Action, Events},
        runtime::as_vector,
    },
};
use std::collections::BTreeMap;
use Val::*;

#[derive(Debug)]
pub(crate) struct Scripts {
    trigger: Program,
    next: Program,
    guns: BTreeMap<String, Gun>,
}
#[derive(Debug)]
struct Gun {
    mount: Program,
    graph: Graph,
    fire: Binding,
    offset: V,
    other: BTreeMap<usize, Program>,
}
impl Scripts {
    pub(super) fn read(data: Data) -> Result<Self, String> {
        let defs = data.0;
        let mut guns = BTreeMap::new();
        for image in ["ScoutChaingunImage", "ScoutChaingunPairImage"] {
            let graph = Graph::scripted(&defs.survey, image)?;
            let fire = graph.fire_slot()?;
            let mut other = BTreeMap::new();
            for slot in graph.scripts().filter(|&i| i != fire) {
                let method = Data(defs, image).text(&format!("stateScript[{slot}]"))?;
                other.insert(slot, Program::datablock(defs, DATA, image, method)?);
            }
            guns.insert(
                image.to_ascii_lowercase(),
                Gun {
                    mount: Program::datablock(defs, DATA, image, "onMount")?,
                    fire: Binding::load(defs, image, fire, "TracerProjectile")?,
                    offset: as_vector(&Text(Data(defs, image).text("offset")?.into()))?,
                    graph,
                    other,
                },
            );
        }
        Ok(Self {
            trigger: Program::datablock(defs, DATA, data.1, "onTrigger")?,
            next: Program::load(defs, "fireNextGun")?,
            guns,
        })
    }
}

#[derive(Default, Clone)]
pub(crate) struct State {
    cursors: BTreeMap<u32, Cursor>,
    events: Events,
    held: bool,
    seed: u32,
    time: u32,
}
impl Instance {
    fn controls(&self) -> Controls {
        Controls {
            object: self.object,
            triggers: self.triggers.clone(),
        }
    }
}
struct Controls {
    object: u32,
    triggers: BTreeMap<u32, bool>,
}
impl Native for Controls {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        if let (Some(obj), "setimagetrigger", [Num(slot), value]) = (id, name, args) {
            if obj == self.object && slot.fract() == 0. && (0. ..=31.).contains(slot) {
                let trigger = self
                    .triggers
                    .get_mut(&(*slot as u32))
                    .ok_or("trigger on missing image")?;
                *trigger = value.truth();
                return Ok(Empty);
            }
        }
        Err(format!("unsupported gun control {id:?}.{name}"))
    }
}

impl Scripts {
    pub fn mount(&self, vehicle: &mut Instance, fields: &mut Fields) -> Result<(), String> {
        for (&slot, name) in &vehicle.mounted_images {
            if let Some(gun) = self.guns.get(name) {
                vehicle.triggers.insert(slot, false);
                vehicle.weapons.cursors.insert(slot, gun.graph.start(false));
                let mut controls = vehicle.controls();
                gun.mount.run(
                    &mut controls,
                    fields,
                    &[Object(DATA), Object(vehicle.object), Num(slot as f32)],
                )?;
                vehicle.triggers = controls.triggers;
            }
        }
        Ok(())
    }
    pub fn advance(
        &self,
        vehicle: &mut Instance,
        fields: &mut Fields,
        elapsed: u32,
        held: bool,
    ) -> Result<Vec<(u32, crate::fire::Fired)>, String> {
        let mut controls = vehicle.controls();
        let obj = vehicle.object;
        let state = &mut vehicle.weapons;
        state.time = state.time.wrapping_add(elapsed);
        if held != state.held {
            self.trigger.run(
                &mut controls,
                fields,
                &[
                    Object(DATA),
                    Object(obj),
                    Num(0.),
                    Num(u8::from(held) as f32),
                ],
            )?;
            state.held = held;
        }
        for event in state.events.advance(elapsed) {
            if event == Action::FireNextGun {
                self.next.run(&mut controls, fields, &[Object(obj)])?;
            }
        }
        let mut shots = Vec::new();
        for (&slot, cursor) in &mut state.cursors {
            let gun = &self.guns[&vehicle.mounted_images[&slot]];
            let down = controls.triggers[&slot];
            let energy = vehicle.energy;
            let remaining = gun.graph.advance_energy(
                cursor,
                elapsed as f32 * 0.001,
                energy,
                gun.fire.minimum(),
                down,
                |index| {
                    if let Some(code) = gun.other.get(&index) {
                        code.run(
                            &mut controls,
                            fields,
                            &[Object(DATA), Object(obj), Num(slot as f32)],
                        )?;
                    } else {
                        let mut context = FireContext {
                            slot,
                            ..Default::default()
                        };
                        let shot = gun.fire.invoke_with(
                            Input {
                                origin: gun.offset,
                                aim: V(0., 1., 0.),
                                ammo: 0,
                                energy: vehicle.energy,
                                seed: state.seed,
                                time_ms: state.time,
                                previous: false,
                                cloaked: false,
                            },
                            &mut context,
                        )?;
                        if let Some(next) = context.next_gun {
                            fields.put(obj, "nextWeaponFire", next);
                        }
                        if let Some((delay, method)) = context.scheduled {
                            if method != "firenextgun" {
                                return Err(format!("unsupported mounted timer {method}"));
                            }
                            state.events.schedule(delay as f32, Action::FireNextGun)?;
                        }
                        if let Some(shot) = shot {
                            state.seed = shot.seed;
                            vehicle.energy = shot.energy;
                            shots.push((slot, shot));
                        }
                    }
                    Ok(controls.triggers[&slot])
                },
            )?;
            vehicle.energy = (remaining + vehicle.energy - energy).clamp(0., vehicle.maximum);
        }
        vehicle.triggers = controls.triggers;
        Ok(shots)
    }
}
