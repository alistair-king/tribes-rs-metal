//! Mission-authored gameTrigger volume and transitions for each actor.
use super::*;
#[derive(Clone, Copy, Default)]
pub(super) struct Zone {
    center: V,
    half: V,
}
impl Zone {
    pub fn read(tokens: &[&str]) -> Result<Self, String> {
        use crate::script::mission::{enabled, field, object_bodies};
        let mut triggers = object_bodies(tokens, "Trigger")?.into_iter().filter(|t| {
            enabled(t, "Hunters")
                && field(t, "dataBlock").is_ok_and(|n| n.eq_ignore_ascii_case("gameTrigger"))
        });
        let t = triggers.next().ok_or("missing Nexus trigger")?;
        let vector = |key| crate::interior::vector::<3>(field(t, key)?).map_err(|e| e.to_string());
        let origin = vector("position")?;
        let scale = vector("scale")?;
        let poly =
            crate::interior::vector::<12>(field(t, "polyhedron")?).map_err(|e| e.to_string())?;
        let rotation =
            crate::shape::mission_rotation(field(t, "rotation")?).map_err(|e| e.to_string())?;
        if triggers.next().is_some() {
            return Err("multiple Hunters game triggers".into());
        }
        // The polyhedron stores a corner followed by three edge vectors.
        // Gehenna and another mission export the last two edges reversed.
        let transform = |p: &[f32]| {
            let [x, y, z] =
                crate::shape::rotate(rotation, std::array::from_fn(|i| p[i] * scale[i]));
            V(x, y, z)
        };
        let mut center = V(origin[0], origin[1], origin[2]) + transform(&poly[..3]);
        let mut half = V::default();
        for edge in poly[3..].as_chunks::<3>().0 {
            let v = transform(edge) * 0.5;
            if [v.0, v.1, v.2]
                .into_iter()
                .filter(|x| x.abs() > 1e-5)
                .count()
                != 1
            {
                return Err("expected axis-aligned trigger".into());
            }
            center = center + v;
            half = half + V(v.0.abs(), v.1.abs(), v.2.abs());
        }
        if half.0.min(half.1).min(half.2) <= 0. {
            return Err("empty Hunters trigger".into());
        }
        Ok(Self { center, half })
    }
}
impl Match {
    pub(super) fn check_zone(&mut self, body: u32, half: V, alive: bool) -> Result<(), String> {
        let zone = &mut self.world.zone;
        let V(x, y, z) = self.world.positions[&body] - zone.center;
        let h = zone.half + half;
        let contact = alive && x.abs() <= h.0 && y.abs() <= h.1 && z.abs() <= h.2;
        let inside = &mut self
            .world
            .avatars
            .get_mut(&body)
            .ok_or("unknown trigger body")?
            .in_zone;
        if contact != *inside {
            *inside = contact;
            self.run(
                if contact {
                    "HuntersGame::onEnterTrigger"
                } else {
                    "HuntersGame::onLeaveTrigger"
                },
                &[
                    Object(GAME),
                    Text("NexusTrigger".into()),
                    Object(27),
                    Object(28),
                    Object(body),
                ],
            )?;
        }
        Ok(())
    }
}
