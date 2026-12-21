//! Physical item contacts are native. The mode scripts decide which items to
//! create, who can take one, when it expires and what a return is worth.
use super::*;
use crate::{collision::World as Collision, Shape};
use std::collections::BTreeMap;
pub(super) const DISPLAY: usize = 32;
#[derive(Clone)]
pub(super) struct Drop {
    pub block: u32,
    pub rotation: [f32; 4],
    pub ignore: Option<u32>,
    pub velocity: V,
    pub resting: bool,
}
impl Drop {
    pub fn new(fields: &BTreeMap<&str, Val>) -> Result<Self, String> {
        let block = fields
            .get("datablock")
            .ok_or("missing flag datablock")?
            .number()? as u32;
        let rotation = crate::shape::mission_rotation(
            &fields
                .get("rotation")
                .ok_or("missing flag rotation")?
                .text()?,
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            block,
            rotation,
            ignore: None,
            velocity: V::default(),
            resting: false,
        })
    }
}
struct Physics {
    mass: f32,
    friction: f32,
    elasticity: f32,
    radius: f32,
}
pub(super) struct Rules {
    values: BTreeMap<u32, Physics>,
    nexus: f32,
    pub model: Shape,
    pub touching: [bool; 2],
}
impl Rules {
    pub fn read(defs: &Definitions) -> Result<Self, String> {
        use crate::script::Value;
        let number = |block: &str, key: &str| -> Result<f32, String> {
            match defs.survey.field(block, key)? {
                Value::Number(v) if v.is_finite() && *v >= 0. => Ok(*v as f32),
                _ => Err(format!("invalid {block}.{key}")),
            }
        };
        let mut values = BTreeMap::new();
        for (id, block) in BLOCKS {
            let mass = number(block, "mass")?;
            if mass == 0. {
                return Err("zero flag mass".into());
            }
            values.insert(
                id,
                Physics {
                    mass,
                    friction: number(block, "friction")?,
                    elasticity: number(block, "elasticity")?,
                    radius: number(block, "pickupRadius")?,
                },
            );
        }
        let Value::Text(name) = defs.survey.field(BLOCKS[0].1, "shapeFile")? else {
            return Err("missing Hunters flag shape".into());
        };
        Ok(Self {
            values,
            nexus: number("Nexus", "pickupRadius")?,
            model: Shape {
                file: name.to_lowercase(),
                position: [0.; 3],
                scale: [1.; 3],
                rotation: [0., 0., 0., 1.],
            },
            touching: [false; 2],
        })
    }
    pub fn step(
        &mut self,
        g: &mut Match,
        world: &Collision,
        gravity: f32,
        actor_half: [V; 2],
    ) -> Result<(), String> {
        let dt = crate::movement::DT;
        let actors = [(PLAYER, !g.world.dead), (BOT_BODY, !g.world.bot_dead)];
        for id in g.world.flags.clone() {
            let drop = g.world.drops.get_mut(&id).ok_or("missing dropped item")?;
            let data = self.values.get(&drop.block).ok_or("unknown flag type")?;
            if let Some(impulse) = g.world.impulses.remove(&id) {
                drop.velocity = impulse * (1. / data.mass);
            }
            let mut pos = g.world.positions[&id];
            if !drop.resting {
                drop.velocity.2 -= gravity * dt;
                let delta = drop.velocity * dt;
                if let Some((point, n)) = world.cast_normal(pos, delta) {
                    pos = point + n * 0.01;
                    drop.velocity = crate::combat::hand::item_bounce(
                        drop.velocity,
                        n,
                        data.friction,
                        data.elasticity,
                    );
                    drop.resting = n.2 > 0.6 && drop.velocity.length() < 0.4;
                } else {
                    pos = pos + delta;
                }
                g.world.positions.insert(id, pos);
            }
            for (body, alive) in actors {
                let close = (pos - g.world.positions[&body]).length() <= data.radius;
                if drop.ignore == Some(body) {
                    if !close || drop.resting || !alive {
                        drop.ignore = None;
                    }
                    continue;
                }
                if alive && close {
                    g.pickup(body, id)?;
                    break;
                }
            }
        }
        for (index, (body, alive)) in actors.into_iter().enumerate() {
            let V(x, y, z) = g.world.positions[&body] - g.world.positions[&NEXUS];
            let half = g.world.nexus_half;
            // Measure pickup reach to the nearest point on the player's
            // box and accept vertical overlap along the entire effect.
            let body_half = actor_half[index];
            let dx = (x.abs() - body_half.0).max(0.);
            let dy = (y.abs() - body_half.1).max(0.);
            let contact = alive && dx.hypot(dy) <= self.nexus && z.abs() <= half.2 + body_half.2;
            if contact && !self.touching[index] {
                g.deposit(body, g.world.now)?;
            }
            self.touching[index] = contact;
        }
        Ok(())
    }
}
