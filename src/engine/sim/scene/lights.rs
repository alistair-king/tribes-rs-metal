//! Light from shots, items and what shapes carry. As in the original,
//! explosions have none of their own.
use super::{Scene, Sight};
use crate::engine::{
    draw::{Light, LIGHTS},
    matrix::Vector,
    sim::Sim,
    vm::Vm,
};
use std::f32::consts::PI;

/// How bright a pulsing light is at least.
const DIMMEST: f32 = 0.15;

/// The light of an item or image. `fired` is how long ago the weapon fired, and
/// both times are in milliseconds.
fn strength(sim: &Sim, data: u32, now: f32, fired: Option<f32>) -> f32 {
    let time = sim.number(data, "lightTime").max(1.);
    match &*sim.text(data, "lightType") {
        "ConstantLight" => 1.,
        "PulsingLight" => {
            let wave = 0.5 + 0.5 * (PI * now / time).sin();
            DIMMEST + (1. - DIMMEST) * wave
        }
        "WeaponFireLight" => fired.map_or(0., |fired| (1. - fired / time).max(0.)),
        _ => 0.,
    }
}

impl Scene {
    #[cfg(test)]
    pub fn feed_lights(&self) -> usize {
        self.feed.view.eye[3] as usize
    }
    pub(super) fn lights(&mut self, vm: &mut Vm<Sim>, sight: &Sight) {
        let mut found = Vec::new();
        let mut add = |at: Vector, radius: f32, color: [f32; 4], strength: f32| {
            if radius <= 0. || strength <= 0. || sight.see(at, radius).is_none() {
                return;
            }
            let [x, y, z] = at;
            let [r, g, b] = [0, 1, 2].map(|i| (color[i] * strength).clamp(0., 1.));
            let away = (0..3).map(|i| (at[i] - sight.eye.position[i]).powi(2));
            let light = Light {
                place: [x, y, z, radius],
                color: [r, g, b, 1.],
            };
            found.push((away.sum::<f32>().sqrt() - radius, light));
        };
        let now = self.clock * 1000.;
        for id in vm.host.space.placed.clone() {
            let sim = &vm.host;
            let (is_shot, is_shape) = (sim.is_a(id, "Projectile"), sim.is_a(id, "ShapeBase"));
            let Some(place) = self.shown.get(&id).filter(|_| is_shot || is_shape) else {
                continue;
            };
            let at = place.position;
            let Some(data) = sim.reference(id, "dataBlock") else {
                continue;
            };
            let light = |sim: &Sim, data| {
                let radius = sim.number(data, "lightRadius");
                (radius, sim.floats(data, "lightColor"))
            };
            if is_shot {
                if sim.shot_age(id).is_none() {
                    continue;
                }
                let (radius, mut color) = light(sim, data);
                if sim.is_a(data, "SniperProjectileData") {
                    // Where in the beam is our reading.
                    let end = sim.beam_state(id).map_or(at, |(end, ..)| end);
                    add(end, radius, color, 1.);
                } else if sim.is_on(data, "hasLight") {
                    if sim.is_on(data, "hasLightUnderwaterColor") && sim.liquid(at, 0.1).is_some() {
                        color = sim.floats(data, "underWaterLightColor");
                    }
                    add(at, radius, color, 1.);
                }
                continue;
            }
            if sim.is_a(id, "Item")
                && (!sim.is_on(data, "lightOnlyStatic") || sim.is_on(id, "static"))
            {
                let shows = sim.shapes.get(&id).map_or(1., |shape| shape.opacity());
                let (radius, color) = light(sim, data);
                add(at, radius, color, strength(sim, data, now, None) * shows);
            }
            for (image, fired) in sim.lit_images(id) {
                let (radius, color) = light(sim, image);
                let strength = strength(sim, image, now, fired);
                add(at, radius, color, strength);
            }
        }
        // The nearest ones, if there are too many.
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let view = &mut self.feed.view;
        view.eye[3] = found.len().min(LIGHTS) as f32;
        for (own, (_, light)) in view.lights.iter_mut().zip(found) {
            *own = light;
        }
    }
}
