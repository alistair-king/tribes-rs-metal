//! What lights up when a station hands something out: curtains of light around
//! a player, and the glow of a vehicle pad. Shapes and times come from the
//! datablocks, and how they are put together from the original program.
use super::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// A pad has this many pairs of nodes for its arms.
const ARMS: usize = 4;
/// The edges of the pictures are left out.
const INSET: [f32; 2] = [0.025, 0.97];

struct Glow {
    texture: u32,
    color: [f32; 4],
    place: Transform,
    scale: Vector,
}

/// From 0 to 1 at the start, and back at the end.
fn swell(time: f32, life: f32, fade: f32) -> f32 {
    let fade = fade.max(1e-3);
    (time / fade).min((life - time) / fade).clamp(0., 1.)
}

impl Scene {
    pub(super) fn stations(&mut self, vm: &mut Vm<Sim>) {
        let mut lit = std::mem::take(&mut self.stations);
        lit.retain(|id, _| vm.host.get(*id).is_some());
        for id in vm.host.space.placed.clone() {
            let personal = vm.host.is_a(id, "StationFXPersonal");
            if !personal && !vm.host.is_a(id, "StationFXVehicle") {
                continue;
            }
            let since = *lit.entry(id).or_insert(self.clock);
            let (Some(data), Some(station)) = (
                vm.host.reference(id, "dataBlock"),
                vm.host.numbered(id, "stationObject"),
            ) else {
                continue;
            };
            let time = self.clock - since;
            if vm.host.get(station).is_none() || time > vm.host.number(data, "lifetime") {
                continue;
            }
            if personal {
                self.personal(vm, data, station, time);
            } else {
                self.pad(vm, data, station, time);
            }
        }
        self.stations = lit;
    }
    /// The nodes of a station, in its own space.
    fn node(vm: &mut Vm<Sim>, station: u32, name: &str) -> Option<Transform> {
        let (model, pose) = vm.pose(station)?;
        Some(pose.nodes[model.find_node(name)?])
    }

    /// Two curtains that grow around a player and shrink again.
    fn personal(&mut self, vm: &mut Vm<Sim>, data: u32, station: u32, time: f32) {
        let n = |name| vm.host.number(data, name);
        let (life, fades, height) = (n("lifetime"), n("fadeDelay"), n("height"));
        let turn = n("numDegrees").to_radians() * swell(time, life, n("trailFadeTime"));
        let count = n("numArcSegments").max(2.) as usize;
        let shows = ((life - time) / (life - fades).max(1e-3)).clamp(0., 1.);
        let texture = self.picture(vm, &vm.host.text_at(data, "texture", "0"));
        for side in ["left", "right"] {
            let radius = vm.host.number(data, &format!("{side}Radius"));
            let name = vm.host.text(data, &format!("{side}NodeName"));
            let Some(node) = Self::node(vm, station, &name) else {
                continue;
            };
            let rims = (0..count).map(|i| {
                let u = i as f32 / (count - 1) as f32;
                let (sin, cos) = (turn * u).sin_cos();
                let at = |z: f32| [radius * sin, radius * cos - radius, z];
                [(at(height / 2.), [u, 0.]), (at(-height / 2.), [u, 1.])]
            });
            let glow = Glow {
                texture,
                color: [1., 1., 1., shows],
                place: vm.host.transform(station).then(node),
                scale: [1.; 3],
            };
            self.curtain(rims, glow, mode::TWO_SIDED);
        }
    }

    fn pad(&mut self, vm: &mut Vm<Sim>, data: u32, station: u32, time: f32) {
        let n = |vm: &Vm<Sim>, name: &str| vm.host.number(data, name);
        let place = vm.host.transform(station);
        let glows = vm.host.text(data, "glowNodeName");
        let Some(middle) = Self::node(vm, station, &glows) else {
            return;
        };
        let part = |i: usize, count: usize| i as f32 / (count - 1) as f32;

        // A wide ring for all of the time.
        let count = n(vm, "numGlowSegments").max(2.) as usize;
        let [top, bottom] = ["Top", "Bottom"]
            .map(|end| ["Radius", "Height"].map(|what| n(vm, &format!("glow{end}{what}"))));
        let shows = swell(time, n(vm, "lifetime"), n(vm, "glowFadeTime"));
        let ring = (0..count).map(|i| {
            let u = part(i, count);
            let (sin, cos) = (u * TAU).sin_cos();
            let at = |[radius, z]: [f32; 2]| [radius * sin, radius * cos, z];
            [(at(top), [u, 0.05]), (at(bottom), [u, 0.97])]
        });
        let glow = Glow {
            texture: self.picture(vm, &vm.host.text_at(data, "texture", "0")),
            color: [1., 1., 1., shows],
            place: place.then(middle),
            scale: [1.; 3],
        };
        self.curtain(ring, glow, mode::TWO_SIDED);

        let time = time - n(vm, "armLightDelay");
        let shows = swell(time, n(vm, "armLightLifetime"), n(vm, "armLightFadeTime"));
        if shows <= 0. {
            return;
        }
        // A dome over the pad.
        let [across, down] = ["sphereThetaSegments", "spherePhiSegments"]
            .map(|name| (n(vm, name) as usize).clamp(2, 64));
        let radius = n(vm, "sphereRadius");
        let [r, g, b, _]: [f32; 4] = vm.host.floats(data, "sphereColor");
        let scale = vm.host.floats(data, "sphereScale");
        for i in 0..down - 1 {
            let [low, high] = [i, i + 1].map(|i| (part(i, down) * FRAC_PI_2).sin_cos());
            let band = (0..across).map(|j| {
                let u = part(j, across);
                let (sin, cos) = (u * TAU).sin_cos();
                let at = |(up, wide): (f32, f32)| {
                    [sin * wide * radius, cos * wide * radius, up * radius]
                };
                [(at(low), [0.; 2]), (at(high), [0.; 2])]
            });
            let glow = Glow {
                texture: 0,
                color: [r, g, b, shows],
                place: place.then(middle),
                scale,
            };
            self.curtain(band, glow, 0);
        }

        // Light sweeps from each arm to the one across.
        let texture = self.picture(vm, &vm.host.text_at(data, "texture", "1"));
        let count = vm.host.number(data, "numArcSegments").max(2.) as usize;
        let mut arms = Vec::new();
        for side in ["leftnodename", "rightnodename"] {
            let nodes = (0..ARMS).map(|i| {
                let name = vm.host.text_at(data, side, &i.to_string());
                Some(Self::node(vm, station, &name)?.position)
            });
            arms.push(nodes.collect::<Vec<_>>());
        }
        for pair in [0, 2] {
            for side in 0..2 {
                let [near, far] =
                    [side, 1 - side].map(|side| [pair, pair + 1].map(|i| arms[side][i]));
                let ([Some(low), Some(high)], [Some(low_end), Some(high_end)]) = (near, far) else {
                    continue;
                };
                let half = |a: Vector, b: Vector| {
                    let sum = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>();
                    sum.sqrt() / 2.
                };
                let radii = [half(high, high_end), half(low, low_end)];
                let start = (high[0] - middle.position[0]).atan2(high[1] - middle.position[1]);
                let rims = (0..count).map(|i| {
                    let u = part(i, count);
                    let (sin, cos) = (start + PI * shows * u).sin_cos();
                    let at = |radius: f32, z: f32| {
                        let [x, y, _] = middle.position;
                        [x + radius * sin, y + radius * cos, z]
                    };
                    let u = u.min(INSET[1]);
                    [
                        (at(radii[0], high[2]), [u, INSET[0]]),
                        (at(radii[1], low[2]), [u, INSET[1]]),
                    ]
                });
                let glow = Glow {
                    texture,
                    color: [1., 1., 1., shows],
                    place,
                    scale: [1.; 3],
                };
                self.curtain(rims, glow, mode::TWO_SIDED);
            }
        }
    }

    /// A strip between two rims, each with its places in the picture.
    fn curtain(
        &mut self,
        rims: impl Iterator<Item = [(Vector, [f32; 2]); 2]>,
        glow: Glow,
        more: u32,
    ) {
        let rims: Vec<_> = rims
            .map(|rim| {
                rim.map(|(position, uv)| Vertex {
                    position,
                    uv,
                    color: [255; 4],
                    ..Vertex::default()
                })
            })
            .collect();
        let quads = rims.windows(2).flat_map(|pair| {
            let ([a, b], [c, d]) = (pair[0], pair[1]);
            [a, b, d, a, d, c]
        });
        let vertices: Vec<_> = quads.collect();
        let draw = Draw {
            texture: glow.texture,
            mode: mode::FADES | mode::CLAMPED | more,
            blend: Blend::Additive,
            color: glow.color,
            place: draw::place(glow.place, glow.scale),
            ..Draw::default()
        };
        self.feed.draw_now(&vertices, draw);
    }
}
