//! ParticleEmissionDummy instances are owned and scheduled by TorqueScript.
use super::*;
use crate::{settings::Burst, trail::Smoke};
use std::{collections::BTreeMap, sync::Arc};
const EMITTERS: [&str; 2] = ["NexusParticleCapEmitter", "NexusParticleDeniedEmitter"];
#[derive(Default, Clone)]
pub(super) struct Sparks {
    data: Option<Arc<[Burst; 2]>>,
    clouds: [Smoke; 2],
    active: BTreeMap<u32, (usize, usize, V)>,
}
impl Sparks {
    pub fn load(&mut self, defs: &Definitions) -> Result<(), String> {
        let [cap, deny] = EMITTERS.map(|name| Burst::continuous(defs, name));
        let configs = [cap?, deny?];
        if configs
            .iter()
            .any(|b| b.particles.texture != "particletest")
        {
            return Err("unexpected Nexus particle texture".into());
        }
        self.data = Some(Arc::new(configs));
        Ok(())
    }
    pub fn create(&mut self, id: u32, pos: V, fields: &BTreeMap<&str, Val>) -> Result<(), String> {
        let name = fields
            .get("emitter")
            .ok_or("missing Nexus emitter")?
            .text()?;
        let index = EMITTERS
            .iter()
            .position(|s| s.eq_ignore_ascii_case(&name))
            .ok_or("unknown Nexus emitter")?;
        let slot = (0..32)
            .find(|slot| {
                !self
                    .active
                    .values()
                    .any(|(kind, s, _)| *kind == index && s == slot)
            })
            .ok_or("Nexus emitter pool full")?;
        self.clouds[index].start(
            slot,
            &self.data.as_ref().ok_or("missing Nexus settings")?[index].particles,
        );
        self.active.insert(id, (index, slot, pos));
        Ok(())
    }
    pub fn has(&self, id: u32) -> bool {
        self.active.contains_key(&id)
    }
    pub fn remove(&mut self, id: u32) {
        self.active.remove(&id);
    }
    pub fn advance(&mut self, ms: u32) {
        if ms == 0 {
            return;
        }
        let Some(configs) = &self.data else { return };
        let dt = ms as f32 * 0.001;
        for cloud in &mut self.clouds {
            cloud.age(dt);
        }
        for &(index, slot, pos) in self.active.values() {
            self.clouds[index].emit(&configs[index].particles, slot, pos, pos, dt, false);
        }
    }
    pub fn frames(&mut self) -> [&[[f32; 12]]; 2] {
        let [cap, deny] = &mut self.clouds;
        let Some(data) = &self.data else {
            return [&[], &[]];
        };
        [cap.burst_frame(&data[0]), deny.burst_frame(&data[1])]
    }
}
