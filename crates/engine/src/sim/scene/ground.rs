//! Sky, terrain, buildings and water.
use super::*;
use crate::vm::number::to_float;
use crate::{collision::slants, draw::Picture, interior, terrain::Materials};
use std::collections::HashSet;

/// Squares along one side of the terrain, which repeats without end.
const EDGE: usize = 256;
/// Squares along one side of the pieces that are drawn or skipped together.
const TILE: usize = 32;
/// A terrain texture covers this many squares.
const REPEAT: f32 = 8.;

/// Everything that the form of a terrain depends on. Missions may share a file
/// and still differ in the rest.
#[derive(PartialEq)]
pub(super) struct Shape {
    file: Rc<str>,
    square: f32,
    holes: Rc<str>,
}
#[cfg(test)]
impl Shape {
    pub fn square(&self) -> Option<f32> {
        Some(self.square)
    }
}
pub(super) struct Terrain {
    buffer: u32,
    layers: Vec<Rc<str>>,
    pieces: Vec<Tile>,
    square: f32,
}
struct Tile {
    /// First vertex and number for each layer that shows.
    layers: Vec<(usize, u32, u32)>,
    center: Vector,
    radius: f32,
}
pub(super) struct Interior {
    buffer: u32,
    pieces: Vec<interior::Piece>,
    lights: Vec<u32>,
    center: Vector,
    radius: f32,
}

pub(super) fn vertex(position: Vector, uv: [f32; 2], alpha: f32) -> Vertex {
    Vertex {
        position,
        uv,
        color: [255, 255, 255, (alpha.clamp(0., 1.) * 255.) as u8],
        ..Vertex::default()
    }
}

impl Scene {
    pub(super) fn sky(&mut self, vm: &mut Vm<Sim>, sight: &Sight) {
        let Some(sky) = vm.first_of("Sky") else {
            return;
        };
        let list = vm.host.text(sky, "materialList");
        if self.sky.as_ref().is_none_or(|(known, _)| *known != list) {
            let path = format!("textures/{list}");
            let text = match vm.files.read(&path) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(e) => return vm.unusable(&path, e),
            };
            let names = text.lines().map(str::trim).filter(|l| !l.is_empty());
            self.sky = Some((list, names.map(String::from).collect()));
        }
        let Some((_, names)) = self.sky.clone() else {
            return;
        };
        // After the six sides comes what shiny things reflect. Some lists name
        // one that is not there.
        let around = names.get(6).map_or("emap", String::as_str);
        let around = self.picture(vm, around);
        let wanted = &*vm.global("pref::environmentMaps") != "0";
        self.around = Some(around).filter(|id| *id != 0 && wanted);
        let behind = Draw {
            mode: mode::ON_TOP | mode::CLAMPED | mode::TWO_SIDED,
            place: draw::place(
                Transform {
                    position: sight.eye.position,
                    rotation: matrix::IDENTITY,
                },
                [100.; 3],
            ),
            ..Draw::default()
        };
        // Front, right, back, left, up and down: the way each one faces, then
        // the ways its picture runs.
        const FACES: [[Vector; 3]; 6] = [
            [[0., 1., 0.], [1., 0., 0.], [0., 0., -1.]],
            [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
            [[0., -1., 0.], [-1., 0., 0.], [0., 0., -1.]],
            [[-1., 0., 0.], [0., 1., 0.], [0., 0., -1.]],
            [[0., 0., 1.], [1., 0., 0.], [0., 1., 0.]],
            [[0., 0., -1.], [1., 0., 0.], [0., -1., 0.]],
        ];
        let textured = vm.host.is_on(sky, "useSkyTextures");
        for (name, [ahead, right, down]) in names.iter().zip(FACES).filter(|_| textured) {
            let texture = self.picture(vm, name);
            let corner = |x: f32, y: f32| {
                let at = std::array::from_fn(|i| ahead[i] + right[i] * x + down[i] * y);
                vertex(at, [(x + 1.) * 0.5, (y + 1.) * 0.5], 1.)
            };
            let [a, b, c, d] = [
                corner(-1., -1.),
                corner(1., -1.),
                corner(1., 1.),
                corner(-1., 1.),
            ];
            let draw = Draw { texture, ..behind };
            self.feed.draw_now(&[a, b, c, a, c, d], draw);
        }
        self.clouds(vm, sky, names.get(7..).unwrap_or(&[]), behind);
        self.horizon(behind);
    }
    fn clouds(&mut self, vm: &mut Vm<Sim>, sky: u32, names: &[String], behind: Draw) {
        const STEPS: usize = 12;
        for (i, name) in names.iter().enumerate().take(3) {
            let index = i.to_string();
            let height = to_float(&vm.host.text_at(sky, "cloudheightper", &index)) as f32;
            let speed = vm.host.number(sky, &format!("cloudSpeed{}", i + 1));
            let strength = vm.host.strength(sky, storm::Part::Clouds);
            if height <= 0. || strength <= 0. {
                continue;
            }
            let [wx, wy, _]: Vector = vm.host.floats(sky, "windVelocity");
            let shift = speed * self.clock * 32.;
            let drift = [wx * shift, wy * shift].map(|n| n.rem_euclid(1.));
            let texture = self.picture(vm, name);
            // A flat dome that ends at the horizon.
            let point = |x: usize, y: usize| {
                let [u, v] = [x, y].map(|n| n as f32 / STEPS as f32 * 2. - 1.);
                let out = u.hypot(v).max(1e-4);
                let square = u.abs().max(v.abs());
                let [px, py] = [u, v].map(|n| n / out * square);
                let up = (1. - square * square).max(0.);
                let far = height / (up + 0.12);
                let uv = [0.5 + px * far - drift[0], 0.5 + py * far - drift[1]];
                vertex([px, py, up], uv, up * 4.)
            };
            let mut mesh = Vec::with_capacity(STEPS * STEPS * 6);
            for x in 0..STEPS {
                for y in 0..STEPS {
                    let [a, b] = [point(x, y), point(x + 1, y)];
                    let [c, d] = [point(x + 1, y + 1), point(x, y + 1)];
                    mesh.extend([a, b, c, a, c, d]);
                }
            }
            let draw = Draw {
                texture,
                mode: mode::ON_TOP | mode::TWO_SIDED,
                blend: Blend::Alpha,
                color: [1., 1., 1., strength],
                ..behind
            };
            self.feed.draw_now(&mesh, draw);
        }
    }
    /// Fog hides the lowest part of the sky, where terrain ends.
    fn horizon(&mut self, behind: Draw) {
        const SIDES: usize = 24;
        let [r, g, b, _] = self.feed.view.fog;
        let point = |i: usize, z: f32, alpha| {
            let (x, y) = (i as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
            vertex([x, y, z], [0.; 2], alpha)
        };
        let mut mesh = Vec::new();
        for i in 0..SIDES {
            for [(low, from), (high, to)] in [[(0., 1.), (0.13, 0.)], [(-2., 1.), (0., 1.)]] {
                let [a, b] = [point(i, low, from), point(i + 1, low, from)];
                let [c, d] = [point(i + 1, high, to), point(i, high, to)];
                mesh.extend([a, b, c, a, c, d]);
            }
        }
        let draw = Draw {
            texture: 0,
            color: [r, g, b, 1.],
            blend: Blend::Alpha,
            ..behind
        };
        self.feed.draw_now(&mesh, draw);
    }

    pub(super) fn terrain(&mut self, vm: &mut Vm<Sim>, sight: &Sight) {
        let Some(id) = vm.host.terrain() else { return };
        let shape = Shape {
            file: vm.host.text(id, "terrainFile"),
            square: vm.host.number(id, "squareSize"),
            holes: vm.host.text(id, "emptySquares"),
        };
        if self
            .terrain
            .as_ref()
            .is_none_or(|(known, _)| *known != shape)
        {
            self.leave_ground(vm);
            let made = self.make_terrain(vm, &shape);
            self.terrain = Some((shape, made));
        }
        let Some((shape, Some(terrain))) = self.terrain.take() else {
            return;
        };
        let origin = vm.host.position(id);
        let side = terrain.square * EDGE as f32;
        let textures: Vec<_> = terrain
            .layers
            .iter()
            .map(|name| self.picture(vm, name))
            .collect();
        let range = |i: usize| {
            let at = |n: f32| ((sight.eye.position[i] - origin[i] + n) / side).floor() as i32;
            at(-sight.far)..=at(sight.far)
        };
        for x in range(0) {
            for y in range(1) {
                let position = [
                    origin[0] + x as f32 * side,
                    origin[1] + y as f32 * side,
                    origin[2],
                ];
                let at = Transform {
                    position,
                    rotation: matrix::IDENTITY,
                };
                for piece in &terrain.pieces {
                    if sight.see(at.point(piece.center), piece.radius).is_none() {
                        continue;
                    }
                    for (i, &(layer, first, count)) in piece.layers.iter().enumerate() {
                        let mode = mode::LIT | mode::FOG | mode::WEIGHTED;
                        // The first layer covers everything, the rest add up.
                        let (blend, mode) = if i == 0 {
                            (Blend::Opaque, mode)
                        } else {
                            (Blend::Additive, mode | mode::SAME_DEPTH)
                        };
                        self.feed.draws.push(Draw {
                            buffer: terrain.buffer,
                            first,
                            count,
                            texture: textures[layer],
                            mode,
                            blend,
                            place: draw::place(at, [1.; 3]),
                            ..Draw::default()
                        });
                    }
                }
            }
        }
        self.terrain = Some((shape, Some(terrain)));
    }
    /// Another mission has begun. Let go of what only the last one had.
    fn leave_ground(&mut self, vm: &Vm<Sim>) {
        if let Some((_, Some(old))) = self.terrain.take() {
            self.feed.drop_buffer(old.buffer);
        }
        let placed = vm.host.space.placed.iter();
        let placed = placed.filter(|id| vm.host.is_a(**id, "InteriorInstance"));
        let used: HashSet<_> = placed.map(|id| vm.host.text(*id, "interiorFile")).collect();
        let feed = &mut self.feed;
        self.interiors.retain(|file, interior| {
            let keep = used.contains(file);
            if let Some(old) = interior.as_ref().filter(|_| !keep) {
                feed.drop_buffer(old.buffer);
                for light in &old.lights {
                    feed.drop_picture(*light);
                }
            }
            keep
        });
    }
    fn make_terrain(&mut self, vm: &mut Vm<Sim>, shape: &Shape) -> Option<Terrain> {
        let path = format!("terrains/{}", shape.file);
        let read = vm.files.read(&path).and_then(|bytes| {
            let materials = Materials::parse(&bytes)?;
            Ok((bytes, materials))
        });
        let (bytes, materials) = match read {
            Ok(read) => read,
            Err(e) => {
                vm.unusable(&path, e);
                return None;
            }
        };
        let square = shape.square;
        let holes = crate::terrain::empty_squares(&shape.holes).ok()?;
        let cell = |x: usize, y: usize| (x % EDGE) + (y % EDGE) * EDGE;
        let height = |x: usize, y: usize| {
            let at = 1 + 2 * cell(x, y);
            f32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]])) / 32.
        };
        let layers = materials.names.len();
        let corner = |x: usize, y: usize, layer: usize| {
            let rise = |a: f32, b: f32| (a - b) / (2. * square);
            let west = height(x + EDGE - 1, y);
            let south = height(x, y + EDGE - 1);
            let weights = &materials.weights[cell(x, y)][..layers];
            let all: u32 = weights.iter().map(|w| u32::from(*w)).sum();
            let weight = if all == 0 {
                f32::from(u8::from(layer == 0))
            } else {
                f32::from(weights[layer]) / all as f32
            };
            let [gx, gy] = [x as f32, y as f32];
            let mut v = vertex(
                [gx * square, gy * square, height(x, y)],
                [gx / REPEAT, gy / REPEAT],
                weight,
            );
            v.normal = unit([
                rise(west, height(x + 1, y)),
                rise(south, height(x, y + 1)),
                1.,
            ]);
            v
        };
        let (mut vertices, mut pieces) = (Vec::new(), Vec::new());
        for start in 0..(EDGE / TILE).pow(2) {
            let (left, top) = (start % (EDGE / TILE) * TILE, start / (EDGE / TILE) * TILE);
            let mut piece = Tile {
                layers: Vec::new(),
                center: [0.; 3],
                radius: 0.,
            };
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for layer in 0..layers {
                let first = vertices.len();
                let mut shows = false;
                for x in left..left + TILE {
                    for y in top..top + TILE {
                        if holes[cell(x, y)] != 0 {
                            continue;
                        }
                        let [a, b] = [corner(x, y, layer), corner(x + 1, y, layer)];
                        let [c, d] = [corner(x + 1, y + 1, layer), corner(x, y + 1, layer)];
                        for v in [a, b, c, d] {
                            shows |= v.color[3] > 0;
                            low = low.min(v.position[2]);
                            high = high.max(v.position[2]);
                        }
                        // The same diagonal that things collide with.
                        vertices.extend(if slants(x, y) {
                            [a, d, c, a, c, b]
                        } else {
                            [a, d, b, b, d, c]
                        });
                    }
                }
                if shows {
                    let count = (vertices.len() - first) as u32;
                    piece.layers.push((layer, first as u32, count));
                } else {
                    vertices.truncate(first);
                }
            }
            if piece.layers.is_empty() {
                continue;
            }
            let half = TILE as f32 * square * 0.5;
            let rise = (high - low) * 0.5;
            piece.center = [
                left as f32 * square + half,
                top as f32 * square + half,
                low + rise,
            ];
            piece.radius = (half * half * 2. + rise * rise).sqrt();
            pieces.push(piece);
        }
        Some(Terrain {
            buffer: self.feed.add_buffer(vertices),
            layers: materials
                .names
                .iter()
                .map(|name| format!("terrain/{name}").into())
                .collect(),
            pieces,
            square,
        })
    }

    pub(super) fn interior(&mut self, vm: &mut Vm<Sim>, id: u32, place: Transform, sight: &Sight) {
        let file = vm.host.text(id, "interiorFile");
        if !self.interiors.contains_key(&file) {
            let made = self.make_interior(vm, &file).map(Rc::new);
            for piece in made.iter().flat_map(|interior| &interior.pieces) {
                self.ahead.want(&piece.texture);
            }
            self.interiors.insert(file.clone(), made);
        }
        let Some(interior) = self.interiors[&file].clone() else {
            return;
        };
        let scale = sim_scale(vm, id);
        let middle = std::array::from_fn(|i| interior.center[i] * scale[i]);
        let radius = interior.radius * scale.into_iter().fold(0., f32::max);
        if sight.see(place.point(middle), radius).is_none() {
            return;
        }
        let alarm = vm.host.alarms.contains(&id);
        for piece in &interior.pieces {
            let light = if alarm { piece.alarm } else { piece.light };
            let texture = self.picture(vm, &piece.texture);
            self.feed.draws.push(Draw {
                buffer: interior.buffer,
                first: piece.first,
                count: piece.count,
                texture,
                light: interior.lights.get(light).copied().unwrap_or(0),
                mode: mode::BAKED | mode::FOG | mode::WEIGHTED,
                place: draw::place(place, scale),
                ..Draw::default()
            });
        }
    }
    fn make_interior(&mut self, vm: &mut Vm<Sim>, file: &str) -> Option<Interior> {
        let path = format!("interiors/{file}");
        let read = vm.files.read(&path);
        let looks = match read.and_then(|bytes| interior::looks(&bytes)) {
            Ok(looks) => looks,
            Err(e) => {
                vm.unusable(&path, e);
                return None;
            }
        };
        let [low, high] = looks.bounds;
        let half: Vector = std::array::from_fn(|i| (high[i] - low[i]) * 0.5);
        let lights = looks.lights.into_iter().map(|pixels| {
            self.feed.add_picture(Picture {
                width: interior::LIGHT_EDGE,
                height: interior::LIGHT_EDGE,
                pixels,
            })
        });
        Some(Interior {
            lights: lights.collect(),
            buffer: self.feed.add_buffer(looks.vertices),
            pieces: looks.pieces,
            center: std::array::from_fn(|i| low[i] + half[i]),
            radius: half.iter().map(|n| n * n).sum::<f32>().sqrt(),
        })
    }

    pub(super) fn water(&mut self, vm: &mut Vm<Sim>) {
        // The surface is cut up so that far corners do not lose precision.
        const PARTS: usize = 16;
        for id in vm.host.space.placed.clone() {
            if !vm.host.is_a(id, "WaterBlock") || vm.host.is_hidden(id) {
                continue;
            }
            let name = vm.host.text(id, "surfaceTexture");
            let texture = self.picture(vm, &name);
            let corner = vm.host.position(id);
            let [width, depth, height] = sim_scale(vm, id);
            let [u, v] = vm.host.floats::<2>(id, "textureSize");
            let [u, v] = [u, v].map(|n| if n > 0. { n } else { 32. });
            let top = corner[2] + height;
            let drift = self.clock * 0.01;
            let point = |i: usize, j: usize| {
                let x = corner[0] + width * i as f32 / PARTS as f32;
                let y = corner[1] + depth * j as f32 / PARTS as f32;
                vertex([x, y, top], [x / u + drift, y / v - drift], 1.)
            };
            let mut mesh = Vec::with_capacity(PARTS * PARTS * 6);
            for i in 0..PARTS {
                for j in 0..PARTS {
                    let [a, b] = [point(i, j), point(i + 1, j)];
                    let [c, d] = [point(i + 1, j + 1), point(i, j + 1)];
                    mesh.extend([a, b, c, a, c, d]);
                }
            }
            let opacity = vm.host.number(id, "surfaceOpacity");
            let draw = Draw {
                texture,
                mode: mode::FOG | mode::TWO_SIDED | mode::WEIGHTED,
                blend: Blend::Alpha,
                color: [1., 1., 1., opacity.clamp(0., 1.)],
                ..Draw::default()
            };
            self.feed.draw_now(&mesh, draw);
        }
    }
    /// Everything below the surface looks like the water.
    pub(super) fn tint(&mut self, vm: &mut Vm<Sim>, sight: &Sight) {
        let liquid = vm.host.liquid(sight.eye.position, 0.01);
        if liquid.is_some_and(|liquid| liquid.medium.coverage > 0.5) {
            let [_, _, width, height] = self.feed.view.area;
            self.fill([0., 0., width, height], [0.05, 0.2, 0.3, 0.5]);
        }
    }
}
