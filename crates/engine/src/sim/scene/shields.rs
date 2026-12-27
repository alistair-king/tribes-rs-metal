//! The ball that lights up around something whose shield takes a hit.
use super::*;
use std::f32::consts::{PI, TAU};

const PICTURE: &str = "special/shieldmap";
/// Of the ball around the shape.
const SIZE: f32 = 0.8;
/// How often the picture goes round the ball.
const REPEAT: f32 = 2.;
/// The picture drifts this far in a second, and swings: how far, how often from
/// one side to the other, and how fast.
const DRIFT: f32 = 0.2;
const SWING: f32 = 0.02;
const WAVES: f32 = 10. * TAU;
const PACE: f32 = 6.;
/// Parts of the ball around and from top to bottom.
const AROUND: usize = 24;
const DOWN: usize = 12;

impl Scene {
    pub(super) fn shields(&mut self, vm: &mut Vm<Sim>, sight: &Sight) {
        let mut lit = std::mem::take(&mut self.shields);
        lit.retain(|id, _| vm.host.shapes.contains_key(id));
        for id in vm.host.space.placed.clone() {
            let Some(hits) = vm.host.shapes.get(&id).map(|shape| shape.shield.hits) else {
                continue;
            };
            if hits == 0 || vm.host.is_hidden(id) {
                continue;
            }
            let (seen, since) = lit.entry(id).or_insert((0, 0.));
            if *seen != hits {
                (*seen, *since) = (hits, self.clock);
            }
            let life = vm.host.data_number(id, "shieldEffectLifetimeMS") / 1000.;
            let part = (self.clock - *since) / life.max(1e-3);
            if part < 1. {
                let strength = vm.host.shape(id).shield.power * (1. - part * part);
                self.shield(vm, id, strength.min(1.), sight);
            }
        }
        self.shields = lit;
    }
    fn shield(&mut self, vm: &mut Vm<Sim>, id: u32, strength: f32, sight: &Sight) {
        let [low, high] = vm.world_box(id);
        let now = vm.host.position(id);
        let mut place = self.shown.get(&id).copied().unwrap_or(Transform {
            position: now,
            rotation: matrix::IDENTITY,
        });
        let sides: Vector = std::array::from_fn(|i| high[i] - low[i]);
        let radius = sides.map(|n| n * n).iter().sum::<f32>().sqrt() / 2.;
        place.position =
            std::array::from_fn(|i| place.position[i] + (low[i] + high[i]) / 2. - now[i]);
        if sight.see(place.position, radius).is_none() {
            return;
        }
        let data = vm.host.reference(id, "dataBlock");
        let scale: Vector = data.map_or([1.; 3], |id| vm.host.floats(id, "shieldEffectScale"));

        let (drift, swing) = (self.clock * DRIFT, self.clock * PACE);
        let corner = |i: usize, j: usize| {
            let uv = [i as f32 / AROUND as f32, j as f32 / DOWN as f32];
            let (sin, cos) = (uv[0] * TAU).sin_cos();
            let (wide, high) = (uv[1] * PI).sin_cos();
            Vertex {
                position: [cos * wide, sin * wide, high],
                uv: uv.map(|n| (n + drift + SWING * (n * WAVES + swing).sin()) * REPEAT),
                color: [255; 4],
                ..Vertex::default()
            }
        };
        let mut vertices = Vec::with_capacity(AROUND * DOWN * 6);
        for i in 0..AROUND {
            for j in 0..DOWN {
                let [a, b] = [corner(i, j), corner(i + 1, j)];
                let [c, d] = [corner(i + 1, j + 1), corner(i, j + 1)];
                vertices.extend([a, b, c, a, c, d]);
            }
        }
        let draw = Draw {
            texture: self.picture(vm, PICTURE),
            // The alpha of the picture is not how much shows.
            mode: mode::WEIGHTED | mode::FADES,
            blend: Blend::Additive,
            color: [1., 1., 1., strength],
            place: draw::place(place, scale.map(|n| n * radius * SIZE)),
            ..Draw::default()
        };
        self.feed.draw_now(&vertices, draw);
    }
}
