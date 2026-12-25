//! Rings that spread: shockwaves and splashes.
use super::{
    add,
    particles::{keyed, sides, tint},
    Effects, Flow, Scene, Sight,
};
use crate::engine::{
    draw::{mode, Blend, Draw, Vertex},
    matrix::Vector,
    sim::Sim,
    vm::{Objects, Vm},
};
use std::{f32::consts::TAU, rc::Rc};

const KEYS: usize = 4;
/// How far above the ground a ring that follows it is drawn.
const LIFT: f32 = 0.1;
/// Ground further away than this from the middle is not followed.
const DROP: f32 = 30.;

pub(super) struct Ring {
    at: Vector,
    normal: Vector,
    age: f32,
    life: f32,
    segments: usize,
    /// Inner radius, how fast it grows, and how that changes.
    radius: [f32; 3],
    width: f32,
    /// Of the outer edge.
    height: f32,
    wrap: f32,
    colors: [(f32, [f32; 4]); KEYS],
    texture: Rc<str>,
    follows_ground: bool,
}
impl Ring {
    fn new(vm: &Vm<Sim>, data: u32, at: Vector, normal: Vector) -> Self {
        let n = |name| vm.host.number(data, name);
        let usual = [0., 1., 2., 2.];
        Self {
            at,
            normal,
            age: 0.,
            life: (n("lifetimeMS") / 1000.).max(0.01),
            segments: (n("numSegments") as usize).clamp(3, 64),
            radius: [0., n("velocity"), n("acceleration")],
            width: n("width"),
            height: n("height"),
            wrap: n("texWrap"),
            colors: std::array::from_fn(|i| {
                (keyed(vm, data, "times", i, usual[i]), tint(vm, data, i))
            }),
            texture: vm.host.text_at(data, "texture", "0"),
            follows_ground: false,
        }
    }
    pub fn wave(vm: &Vm<Sim>, data: u32, at: Vector, normal: Vector) -> Self {
        let on = |name| vm.host.is_on(data, name);
        let up = if on("orientToNormal") {
            normal
        } else {
            [0., 0., 1.]
        };
        let mut ring = Self::new(vm, data, at, up);
        ring.follows_ground = on("mapToTerrain");
        let delay = vm.host.number(data, "delayMS") / 1000.;
        ring.age = -delay.max(0.);
        ring
    }
    fn color(&self) -> [f32; 4] {
        let part = self.age / self.life;
        let next = self.colors[1..].iter().position(|(time, _)| *time >= part);
        let next = next.unwrap_or(KEYS - 2);
        let ((from, a), (to, b)) = (self.colors[next], self.colors[next + 1]);
        let mix = ((part - from) / (to - from).max(1e-6)).clamp(0., 1.);
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * mix)
    }
}

impl Scene {
    /// Something falls into a liquid.
    pub(super) fn splash(&mut self, vm: &mut Vm<Sim>, fx: &mut Effects, data: u32, at: Vector) {
        let n = |name| vm.host.number(data, name);
        let up = [0., 0., 1.];
        // Rings follow each other for as long as the splash lasts.
        let each = 1. / n("ejectionFreq").max(1e-3);
        let life = n("lifetimeMS") / 1000.;
        let angle = n("ejectionAngle").to_radians();
        for i in 0..((life / each) as usize + 1).min(20) {
            let mut ring = Ring::new(vm, data, at, up);
            ring.age = -(i as f32) * each;
            ring.life = n("ringLifetime").max(0.01);
            ring.radius[0] = n("startRadius");
            // Water is thrown up as well as out.
            ring.width = n("width") * angle.sin() * 0.25;
            ring.height = n("width") * angle.cos() * 0.25;
            fx.rings.push(ring);
        }
        for i in 0..3 {
            let emitter = vm
                .host
                .find(&vm.host.text_at(data, "emitter", &i.to_string()));
            if let Some(jet) = emitter.and_then(|id| fx.particles.jet(vm, id)) {
                let mut flow = Flow::new(jet, &mut fx.dice);
                flow.end_after(life);
                fx.loose.push((flow, at));
            }
        }
    }

    pub(super) fn rings(
        &mut self,
        vm: &mut Vm<Sim>,
        fx: &mut Effects,
        sight: &Sight,
        seconds: f32,
    ) {
        for ring in &mut fx.rings {
            ring.age += seconds;
            if ring.age < 0. {
                continue;
            }
            let time = ring.age;
            let [start, speed, change] = ring.radius;
            let radius = (start + speed * time + change * time * time / 2.).max(0.);
            let wide = radius + ring.width;
            if sight.see(ring.at, wide + ring.height).is_none() {
                continue;
            }
            let (x, y) = sides(ring.normal);
            let mask = vm.types(&["Terrain"]);
            let mut edge = |radius: f32, height: f32, i: usize| {
                let (sin, cos) = (i as f32 / ring.segments as f32 * TAU).sin_cos();
                let way: Vector = std::array::from_fn(|i| x[i] * cos + y[i] * sin);
                let mut at = add(ring.at, way, radius);
                if ring.follows_ground {
                    let top = [at[0], at[1], at[2] + DROP];
                    let low = [at[0], at[1], at[2] - DROP];
                    if let Some(hit) = vm.cast(top, low, mask, &[]) {
                        at[2] = hit.point[2] + LIFT;
                    }
                }
                add(at, ring.normal, height)
            };
            let rims: Vec<_> = (0..=ring.segments)
                .map(|i| [edge(radius, 0., i), edge(wide, ring.height, i)])
                .collect();
            let mut vertices = Vec::with_capacity(ring.segments * 6);
            for (i, pair) in rims.windows(2).enumerate() {
                let u = |i: usize| i as f32 / ring.segments as f32 * ring.wrap;
                let corner = |i: usize, out: usize, position| Vertex {
                    position,
                    uv: [u(i), 1. - out as f32],
                    color: [255; 4],
                    ..Vertex::default()
                };
                let [a, b] = [corner(i, 0, pair[0][0]), corner(i, 1, pair[0][1])];
                let [c, d] = [corner(i + 1, 0, pair[1][0]), corner(i + 1, 1, pair[1][1])];
                vertices.extend([a, b, d, a, d, c]);
            }
            let draw = Draw {
                texture: self.picture(vm, &ring.texture),
                mode: mode::FADES | mode::TWO_SIDED,
                blend: Blend::Additive,
                color: ring.color(),
                ..Draw::default()
            };
            self.feed.draw_now(&vertices, draw);
        }
        fx.rings.retain(|ring| ring.age < ring.life);
    }
}
