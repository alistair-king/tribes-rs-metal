//! Flat marks on the ground and on buildings: footprints and bullet holes.
use super::{shadows::above_surface, *};
use crate::engine::{sim::blast::Blast, vm::number::to_float};
use std::collections::VecDeque;

/// Unless scripts say otherwise: how many there are at most, and how many
/// milliseconds they stay.
const MOST: usize = 256;
const STAY: f32 = 5000.;
const LIFT: f32 = 0.008;

struct Mark {
    texture: Rc<str>,
    corners: [Vector; 4],
    since: f32,
}
#[derive(Default)]
pub(super) struct Decals(VecDeque<Mark>);

fn option(vm: &Vm<Sim>, name: &str, usual: f32) -> f32 {
    match &*vm.global(name) {
        "" => usual,
        text => to_float(text) as f32,
    }
}

impl Decals {
    pub fn add(&mut self, vm: &Vm<Sim>, blast: &Blast, now: f32) {
        let normal = unit(blast.normal);
        let up = unit(blast.velocity);
        let flat: f32 = (0..3).map(|i| up[i] * normal[i]).sum();
        // From there it has no top.
        if flat >= 0.98 || option(vm, "pref::decalsOn", 1.) == 0. {
            return;
        }
        let side = unit(cross(up, normal));
        let up = cross(normal, side);
        let half = ["sizeX", "sizeY"].map(|name| vm.host.number(blast.data, name) / 2.);
        let corner = |[x, y]: [f32; 2]| {
            std::array::from_fn(|i| {
                let flat = side[i] * x * half[0] + up[i] * y * half[1];
                blast.at.position[i] + normal[i] * LIFT + flat
            })
        };
        self.0.push_back(Mark {
            texture: vm.host.text(blast.data, "textureName"),
            corners: [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(corner),
            since: now,
        });
        let most = option(vm, "pref::Decal::maxNumDecals", MOST as f32) as usize;
        while self.0.len() > most {
            self.0.pop_front();
        }
    }
}

impl Scene {
    #[cfg(test)]
    pub fn mark_count(&self) -> usize {
        self.decals.0.len()
    }
    pub(super) fn decals(&mut self, vm: &mut Vm<Sim>, sight: &Sight) {
        let stay = option(vm, "pref::Decal::decalTimeout", STAY) / 1000.;
        let now = self.clock;
        self.decals.0.retain(|mark| now - mark.since < stay);
        let marks = std::mem::take(&mut self.decals);
        for mark in &marks.0 {
            if sight.see(mark.corners[0], 1.).is_none() {
                continue;
            }
            let uvs = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];
            let vertices = [0, 1, 2, 0, 2, 3].map(|i| Vertex {
                position: above_surface(mark.corners[i], sight.eye.position),
                uv: uvs[i],
                color: [255; 4],
                ..Vertex::default()
            });
            let draw = Draw {
                texture: self.picture(vm, &mark.texture),
                mode: mode::FOG | mode::CLAMPED | mode::TWO_SIDED,
                blend: Blend::Alpha,
                ..Draw::default()
            };
            self.feed.draw_now(&vertices, draw);
        }
        self.decals = marks;
    }
}
