//! Mission repair patches. The engine exposes contact, visibility, time and
//! repair capacity. Item and AI scripts choose the action and timing.
use super::*;
use crate::{combat::Combat, settings::StateSound, Shape};
pub(super) const FIRST: u32 = 2000;
pub(super) const TABLE: u32 = 31;
#[derive(Default, Clone)]
pub(super) struct Items {
    pub hidden: Vec<bool>,
    pub blocked: Vec<V>,
    pub damage: [f32; 2],
    pub pending: [f32; 2],
    pub sound: Option<u32>,
}
impl Items {
    pub fn has(&self, id: u32) -> bool {
        id >= FIRST && id - FIRST < self.hidden.len() as u32
    }
    pub fn index(&self, id: u32) -> usize {
        (id - FIRST) as usize
    }
}
pub(super) struct Patches {
    pub models: Vec<Shape>,
    radius: f32,
    clip: Vec<u8>,
    sound: StateSound,
}
impl Patches {
    pub fn read(
        inv: &Inventory,
        defs: &Definitions,
        g: &mut Match,
        tokens: &[&str],
    ) -> Result<Self, String> {
        use crate::script::{
            mission::{enabled, field, object_bodies},
            Value,
        };
        let Value::Text(file) = defs.survey.field("RepairPatch", "shapeFile")? else {
            return Err("missing patch model".into());
        };
        let Value::Number(radius) = defs.survey.field("RepairPatch", "pickupRadius")? else {
            return Err("missing patch radius".into());
        };
        let Value::Text(label) = defs.survey.field("RepairPatch", "pickUpName")? else {
            return Err("missing patch name".into());
        };
        let data = g
            .world
            .items
            .id("RepairPatch")
            .ok_or("missing repair patch data")?;
        g.fields.put(data, "pickUpName", Text(label.clone()));
        let mut models = Vec::new();
        for body in object_bodies(tokens, "Item")? {
            if !enabled(body, "Hunters")
                || !field(body, "dataBlock")?.eq_ignore_ascii_case("RepairPatch")
            {
                continue;
            }
            let position =
                crate::interior::vector(field(body, "position")?).map_err(|e| e.to_string())?;
            let [x, y, z] = position;
            g.world
                .positions
                .insert(FIRST + models.len() as u32, V(x, y, z));
            models.push(Shape {
                file: file.to_lowercase(),
                position,
                rotation: crate::shape::mission_rotation(field(body, "rotation")?)
                    .map_err(|e| e.to_string())?,
                scale: crate::interior::vector(field(body, "scale")?).map_err(|e| e.to_string())?,
            });
        }
        g.world.patches.hidden = vec![false; models.len()];
        let sound = StateSound::read(defs, "RepairPatchSound", 0, crate::combat::Weapon::Disc)?;
        let clip = inv
            .message_audio
            .get(&sound.path[6..])
            .and_then(|v| v.samples())
            .ok_or("missing patch audio")?
            .to_vec();
        Ok(Self {
            models,
            radius: *radius as f32,
            clip,
            sound,
        })
    }
    pub fn audio(&self, offset: V, right: V) -> Option<(&[u8], [f32; 2])> {
        let gain = self.sound.gain(offset.length());
        (gain > 0.).then_some((&self.clip, [gain, crate::combat::stereo_pan(offset, right)]))
    }
    pub fn step(
        &self,
        g: &mut Match,
        c: &mut Combat,
        actor: crate::targets::Actor,
        world: &crate::collision::World,
        think: bool,
    ) -> Result<(), String> {
        let profile = c.settings.damage.profiles[actor.armour];
        g.world.patches.damage = [
            (c.settings.tuning.armour.health - c.status.health).max(0.),
            c.range.damage_fraction(0) * profile.health,
        ];
        if think {
            g.world.patches.blocked.clear();
        }
        for i in 0..self.models.len() {
            if g.world.patches.hidden[i] {
                continue;
            }
            let id = FIRST + i as u32;
            let point = g.world.positions[&id];
            for body in [PLAYER, BOT_BODY] {
                let from = g.world.positions[&body];
                let delta = point - from;
                if think
                    && body == BOT_BODY
                    && world
                        .cast_masked(
                            from,
                            delta,
                            0,
                            crate::collision::TERRAIN | crate::collision::INTERIOR,
                        )
                        .is_some()
                {
                    g.world.patches.blocked.push(point);
                }
                if delta.length() > self.radius || world.cast(from, delta).is_some() {
                    continue;
                }
                let data = g.world.items.id("RepairPatch").ok_or("missing patch")?;
                g.run(
                    "RepairPatch::onCollision",
                    &[Object(data), Object(id), Object(body)],
                )?;
                if g.world.patches.hidden[i] {
                    break;
                }
            }
        }
        let p = &mut g.world.patches;
        c.queue_patch(std::mem::take(&mut p.pending[0]));
        if g.world.bot_dead {
            p.pending[1] = 0.;
        }
        if p.pending[1] > 0. {
            let rate = profile.movement.ok_or("missing bot armour")?.repair_rate;
            let step =
                p.pending[1].min(rate * crate::movement::DT / crate::movement::ENERGY_INTERVAL);
            c.range.repair(&c.settings.damage, 0, step);
            p.pending[1] = (p.pending[1] - step).min((p.damage[1] - step).max(0.));
        }
        Ok(())
    }
}
