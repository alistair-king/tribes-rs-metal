//! A mission as a list for the renderer.
use super::{
    ground::{Ground, CORNERS, EDGE},
    materials,
    palette::{self, Kind, Palettes},
    world::{self, World},
};
use crate::{
    draw::{self, mode, Blend, Draw, Feed, Picture, Vertex, View},
    interior, invalid,
    matrix::{self, Transform, Vector},
    model::{Material, Model, Piece},
    sight::{Sight, FAR, NEAR},
    vm::{Level, Vm},
};
use std::{collections::HashMap, io, rc::Rc};

/// Half of the 90 degrees that the camera shows, one metre ahead.
const WIDE: f32 = 1.;
/// Metres above the ground to start at if the mission doesn't say where.
const ABOVE: f32 = 20.;
/// Squares along the pieces of the ground that are drawn or skipped together.
const TILE: usize = 32;

#[derive(Clone, Copy)]
struct Texture {
    id: u32,
    kind: Kind,
    size: [u32; 2],
}
struct Part {
    first: u32,
    count: u32,
    /// Texture, colour, mode, blending and light.
    look: Draw,
}
/// What hangs together and is drawn with one buffer.
struct Body {
    buffer: u32,
    parts: Vec<Part>,
}
/// One level of detail.
struct Detail {
    /// Smallest size on screen in pixels.
    size: f32,
    /// The node of each body.
    bodies: Vec<(usize, Body)>,
}
/// What is drawn for all objects with the same file.
struct Thing {
    center: Vector,
    radius: f32,
    details: Vec<Detail>,
    /// Buildings have none.
    model: Option<Model>,
    /// Where the nodes are without any animation.
    still: Rc<[Transform]>,
}
/// One object of the mission.
struct Placed {
    at: Transform,
    nodes: Rc<[Transform]>,
    thing: Rc<Thing>,
}
struct Tile {
    center: Vector,
    radius: f32,
    parts: Vec<Part>,
}
/// Sixteen pictures stand around the camera. The rest of the sky has the
/// colours of the corners of the first one.
struct Sky {
    size: f32,
    /// Degrees that the first picture is turned to the left.
    turned: f32,
    sides: Vec<Option<Texture>>,
    colors: [[u8; 3]; 2],
}

pub struct Scene {
    /// Where a player starts, and how far it is turned to the right.
    pub start: (Vector, f32),
    palettes: Palettes,
    pictures: HashMap<String, Option<Texture>>,
    /// By file.
    known: HashMap<String, Option<Rc<Thing>>>,
    things: Vec<Placed>,
    buffers: Vec<u32>,
    lights: Vec<u32>,
    ground: Vec<Tile>,
    ground_buffer: u32,
    /// The south west corner of each copy of the ground.
    copies: Vec<Vector>,
    sky: Option<Sky>,
    view: View,
    far: f32,
}

impl Scene {
    pub fn load(vm: &mut Vm<World>, feed: &mut Feed) -> io::Result<Self> {
        let missing = |what: &str| invalid(&format!("the mission has no {what}"));
        let world = &vm.host;
        let first = |class: &str| world.all(&[class]).next();
        let palette = first("SimPalette").ok_or_else(|| missing("palette"))?;
        let palettes = vm.files.read(world.text(palette, "fileName"))?;
        let land = first("SimTerrain").ok_or_else(|| missing("ground"))?;
        let far = world.number(land, "visibleDistance").max(1.);
        let haze = world.number(land, "hazeDistance").min(far);
        let (corner, ground) = world::ground(vm)?;
        let palettes = Palettes::read(&palettes)?;
        let [r, g, b] = palettes.haze.map(|n| f32::from(n) / 255.);
        let mut view = View {
            fog: [r, g, b, haze],
            ambient: [1.; 4],
            ..View::default()
        };
        if let Some(sun) = first("Planet") {
            let turn = (world.number(sun, "azimuth") + 90.).to_radians();
            let up = world.number(sun, "incidence").clamp(-89., 89.).to_radians();
            // The light goes the other way.
            let to = [turn.cos() * up.cos(), turn.sin() * up.cos(), up.sin()];
            let [x, y, z] = to.map(|n: f32| -n);
            view.sun = [x, y, z, 0.];
            view.sun_color = world.floats(sun, "intensity");
            view.ambient = world.floats(sun, "ambient");
        }
        let side = EDGE as f32 * ground.square;
        let copy = |i: usize| {
            let by = [i % 3, i / 3].map(|n| n as f32 * side);
            matrix::add(corner, [by[0], by[1], 0.])
        };
        let mut scene = Self {
            start: ([0.; 3], 0.),
            palettes,
            pictures: HashMap::new(),
            known: HashMap::new(),
            things: Vec::new(),
            buffers: Vec::new(),
            lights: Vec::new(),
            ground: Vec::new(),
            ground_buffer: 0,
            copies: (0..9).map(copy).collect(),
            sky: None,
            view,
            far,
        };
        scene.start = scene.start(vm, &ground, corner);
        scene.cover(vm, feed, &ground)?;
        scene.sky(vm, feed);
        scene.follow(vm, feed, |_| None);
        Ok(scene)
    }
    fn start(&self, vm: &Vm<World>, ground: &Ground, corner: Vector) -> (Vector, f32) {
        let world = &vm.host;
        let mut markers = world.all(&["Marker"]);
        let begins = |id: &u32| {
            let data = world.text(*id, "dataBlock");
            data.eq_ignore_ascii_case("DropPointMarker")
        };
        if let Some(id) = markers.find(begins) {
            let [x, y, z] = world.floats(id, "position");
            let [_, _, turn] = world.floats::<3>(id, "rotation");
            return ([x, y, z], -turn);
        }
        let middle = ground.heights[CORNERS * (EDGE / 2) + EDGE / 2];
        let side = EDGE as f32 * ground.square;
        let at = |i: usize| corner[i] + side * 1.5;
        ([at(0), at(1), corner[2] + middle + ABOVE], 0.)
    }

    fn picture(&mut self, vm: &mut Vm<World>, feed: &mut Feed, name: &str) -> Option<Texture> {
        if let Some(known) = self.pictures.get(name) {
            return *known;
        }
        let read = vm.files.read(name);
        let read = read.and_then(|bytes| palette::picture(&bytes, &self.palettes));
        let texture = match read {
            Ok((picture, kind)) => Some(Texture {
                size: [picture.width, picture.height],
                kind,
                id: feed.add_picture(picture),
            }),
            Err(e) => {
                vm.print(Level::Warning, format!("Could not use {name}: {e}"));
                None
            }
        };
        self.pictures.insert(name.to_owned(), texture);
        texture
    }
    /// Nothing for materials without a picture and a colour, which don't show.
    fn dress(&mut self, vm: &mut Vm<World>, feed: &mut Feed, material: &Material) -> Option<Draw> {
        if material.name.is_empty() && material.color.is_none() {
            return None;
        }
        let mut look = Draw {
            mode: mode::FOG,
            ..Draw::default()
        };
        if let Some([r, g, b]) = material.color {
            look.color = [r, g, b, 255].map(|n| f32::from(n) / 255.);
        } else if let Some(texture) = self.picture(vm, feed, &material.name) {
            look.texture = texture.id;
            look.blend = match texture.kind {
                Kind::Solid => Blend::Opaque,
                Kind::Cut | Kind::Translucent => Blend::Alpha,
                Kind::Additive => Blend::Additive,
                Kind::Subtractive => Blend::Subtractive,
            };
        }
        if matches!(look.blend, Blend::Additive | Blend::Subtractive) {
            look.mode = mode::FADES;
        } else if material.flags & Material::GLOWS == 0 {
            look.mode |= mode::LIT;
        }
        Some(look)
    }

    fn cover(&mut self, vm: &mut Vm<World>, feed: &mut Feed, ground: &Ground) -> io::Result<()> {
        let (list, _) = materials::read(&vm.files.read(&ground.materials)?)?;
        let textures: Vec<_> = list
            .iter()
            .map(|material| self.picture(vm, feed, &material.name))
            .collect();
        let mut vertices = Vec::new();
        for start in 0..(EDGE / TILE).pow(2) {
            let (left, low) = (start % (EDGE / TILE) * TILE, start / (EDGE / TILE) * TILE);
            let mut groups = vec![Vec::new(); textures.len()];
            let mut heights = [f32::MAX, f32::MIN];
            for (x, y) in (0..TILE * TILE).map(|i| (left + i % TILE, low + i / TILE)) {
                let square = ground.squares[y * EDGE + x];
                let material = usize::from(square.material);
                let Some(group) = groups.get_mut(material).filter(|_| !square.is_hole()) else {
                    continue;
                };
                let size = textures[material].map_or([1; 2], |texture| texture.size);
                let corner = |dx: usize, dy: usize| {
                    let i = (y + dy) * CORNERS + x + dx;
                    let height = ground.heights[i];
                    let [r, g, b] = ground.light[i];
                    // Half a dot less on each side, so that the other side of
                    // the picture doesn't shine through at the edge.
                    let uv = square.uv([dx as f32, dy as f32]);
                    let uv = [0, 1].map(|i| {
                        let half = 0.5 / size[i] as f32;
                        half + uv[i] * (1. - 2. * half)
                    });
                    Vertex {
                        position: [
                            (x + dx) as f32 * ground.square,
                            (y + dy) as f32 * ground.square,
                            height,
                        ],
                        uv,
                        color: [r, g, b, 255],
                        ..Vertex::default()
                    }
                };
                let [a, b, c, d] = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
                for corner in [a, b, c, d] {
                    let height = corner.position[2];
                    heights = [heights[0].min(height), heights[1].max(height)];
                }
                group.extend(if (x + y) % 2 == 0 {
                    [a, d, c, a, c, b]
                } else {
                    [a, d, b, b, d, c]
                });
            }
            if heights[0] > heights[1] {
                continue;
            }
            let mut parts = Vec::new();
            for (texture, group) in textures.iter().zip(groups) {
                if group.is_empty() {
                    continue;
                }
                parts.push(Part {
                    first: vertices.len() as u32,
                    count: group.len() as u32,
                    look: Draw {
                        texture: texture.map_or(0, |texture| texture.id),
                        mode: mode::FOG | mode::WEIGHTED,
                        ..Draw::default()
                    },
                });
                vertices.extend(group);
            }
            let half = TILE as f32 * ground.square * 0.5;
            let rise = (heights[1] - heights[0]) * 0.5;
            self.ground.push(Tile {
                center: [
                    left as f32 * ground.square + half,
                    low as f32 * ground.square + half,
                    heights[0] + rise,
                ],
                radius: (half * half * 2. + rise * rise).sqrt(),
                parts,
            });
        }
        self.ground_buffer = self.buffer(feed, vertices);
        Ok(())
    }

    fn sky(&mut self, vm: &mut Vm<World>, feed: &mut Feed) {
        let Some(id) = vm.host.all(&["Sky"]).next() else {
            return;
        };
        let file = vm.host.text(id, "dmlName").to_owned();
        let color = |field: &str| vm.host.floats(id, field).map(|n: f32| (n * 255.) as u8);
        let colors = [color("skyColor"), color("hazeColor")];
        let (size, turned) = (
            vm.host.number(id, "size"),
            vm.host.number(id, "featurePosition"),
        );
        let wanted: Vec<_> = (0..16)
            .map(|i| vm.host.number(id, &format!("textures{i}")) as i32)
            .collect();
        let list = vm
            .files
            .read(&file)
            .and_then(|bytes| Ok(materials::read(&bytes)?.0));
        let list = list.unwrap_or_else(|e| {
            // Some missions want a sky without pictures.
            if !file.is_empty() {
                vm.print(Level::Warning, format!("Could not use {file}: {e}"));
            }
            Vec::new()
        });
        let chosen = |number: i32| {
            let number = usize::try_from(number).ok().filter(|_| !list.is_empty())?;
            Some(&*list[number % list.len()].name)
        };
        let names: Vec<_> = wanted.into_iter().map(chosen).collect();
        let sides = names
            .iter()
            .map(|name| self.picture(vm, feed, (*name)?))
            .collect();
        // The left edge of the first picture, at its top and at its bottom.
        let first = names.iter().flatten().next();
        let corners = first.and_then(|name| {
            let bytes = vm.files.read(name).ok()?;
            let (
                Picture {
                    width,
                    height,
                    pixels,
                },
                _,
            ) = palette::picture(&bytes, &self.palettes).ok()?;
            let bottom = (width * (height - 1)) as usize * 4;
            Some([0, bottom].map(|at| [pixels[at], pixels[at + 1], pixels[at + 2]]))
        });
        let colors = corners.unwrap_or(colors);
        self.sky = Some(Sky {
            size,
            turned,
            sides,
            colors,
        });
    }

    /// Take over what is there now and where it is. `place` knows better for
    /// things on their way from one tick to the next.
    pub fn follow(
        &mut self,
        vm: &mut Vm<World>,
        feed: &mut Feed,
        place: impl Fn(u32) -> Option<Transform>,
    ) {
        self.things.clear();
        for (id, file) in world::things(vm) {
            if !self.known.contains_key(&file) {
                let made = if file.ends_with(".dts") {
                    self.shape(vm, feed, &file)
                } else {
                    self.building(vm, feed, &file)
                };
                let made = made.map(Rc::new).map_err(|e| {
                    vm.print(Level::Warning, format!("Could not use {file}: {e}"));
                });
                self.known.insert(file.clone(), made.ok());
            }
            let Some(thing) = &self.known[&file] else {
                continue;
            };
            let running = thing.model.as_ref().map(|model| {
                let threads = vm.host.base(id).into_iter().flat_map(|base| &base.threads);
                let threads = threads.filter(|thread| !thread.sequence.is_empty());
                let known = |name: &str| {
                    let mut all = model.sequences.iter();
                    all.position(|sequence| sequence.name.eq_ignore_ascii_case(name))
                };
                let running = threads.filter_map(|t| Some((known(&t.sequence)?, t.position)));
                (model, running.collect::<Vec<_>>())
            });
            let nodes = match running {
                Some((model, running)) if !running.is_empty() => model.pose(&running).nodes.into(),
                _ => thing.still.clone(),
            };
            self.things.push(Placed {
                at: place(id).unwrap_or_else(|| vm.host.place(id)),
                nodes,
                thing: thing.clone(),
            });
        }
    }
    /// The graphics card can forget all of it.
    pub fn unload(self, feed: &mut Feed) {
        let textures = self.pictures.values().flatten().map(|texture| texture.id);
        for picture in textures.chain(self.lights) {
            feed.drop_picture(picture);
        }
        for buffer in self.buffers {
            feed.drop_buffer(buffer);
        }
    }
    fn buffer(&mut self, feed: &mut Feed, vertices: Vec<Vertex>) -> u32 {
        let buffer = feed.add_buffer(vertices);
        self.buffers.push(buffer);
        buffer
    }
    fn shape(&mut self, vm: &mut Vm<World>, feed: &mut Feed, file: &str) -> io::Result<Thing> {
        let model = Model::read(&vm.files.read(file)?)?;
        let pose = model.pose(&[]);
        let looks: Vec<_> = model
            .materials
            .iter()
            .map(|material| self.dress(vm, feed, material))
            .collect();
        let mut details = Vec::new();
        for detail in &model.details {
            let mut bodies = Vec::new();
            let [objects, _] = &model.subshapes[detail.subshape];
            for object in &model.objects[objects.clone()] {
                let mesh = model.meshes[object.meshes.start].as_ref();
                let (Some(node), Some(mesh)) = (object.node, mesh.filter(|_| object.visible()))
                else {
                    continue;
                };
                let (vertices, pieces) = mesh.triangles(0, 0);
                let part = |piece: &Piece| {
                    Some(Part {
                        first: piece.first,
                        count: piece.count,
                        look: (*looks.get(piece.material?)?)?,
                    })
                };
                let body = Body {
                    buffer: self.buffer(feed, vertices),
                    parts: pieces.iter().filter_map(part).collect(),
                };
                bodies.push((node, body));
            }
            details.push(Detail {
                size: detail.size,
                bodies,
            });
        }
        Ok(Thing {
            center: model.center,
            radius: model.radius,
            details,
            still: pose.nodes.into(),
            model: Some(model),
        })
    }
    fn building(&mut self, vm: &mut Vm<World>, feed: &mut Feed, file: &str) -> io::Result<Thing> {
        let index = interior::first::index(&vm.files.read(file)?)?;
        let read = |name: &str| {
            let bytes = vm.files.read(name);
            bytes.map_err(|e| invalid(&format!("{name}: {e}")))
        };
        let form = read(&index.form)?;
        let light = read(&index.whole_light)?;
        let changed = (index.light != index.whole_light)
            .then(|| read(&index.light))
            .transpose()?;
        let list = read(&index.materials)?;
        let size = |name: &str| self.picture(vm, feed, name).map(|texture| texture.size);
        let looks = interior::first::looks(&form, &light, changed.as_deref(), &list, size)?;
        let lights: Vec<_> = looks
            .lights
            .into_iter()
            .map(|pixels| {
                feed.add_picture(Picture {
                    width: interior::LIGHT_EDGE,
                    height: interior::LIGHT_EDGE,
                    pixels,
                })
            })
            .collect();
        self.lights.extend(&lights);
        let mut parts = Vec::new();
        for piece in &looks.pieces {
            let material = Material {
                name: piece.texture.clone(),
                flags: Material::GLOWS,
                color: None,
            };
            let Some(mut look) = self.dress(vm, feed, &material) else {
                continue;
            };
            look.light = lights[piece.light];
            look.mode |= mode::BAKED;
            parts.push(Part {
                first: piece.first,
                count: piece.count,
                look,
            });
        }
        let [low, high] = looks.bounds;
        let half: Vector = std::array::from_fn(|i| (high[i] - low[i]) * 0.5);
        let still = Transform {
            position: [0.; 3],
            rotation: matrix::IDENTITY,
        };
        let body = Body {
            buffer: self.buffer(feed, looks.vertices),
            parts,
        };
        Ok(Thing {
            center: matrix::add(low, half),
            radius: half.iter().map(|n| n * n).sum::<f32>().sqrt(),
            details: vec![Detail {
                size: 0.,
                bodies: vec![(0, body)],
            }],
            model: None,
            still: [still].into(),
        })
    }

    /// List everything that the camera sees, as the view of the feed.
    pub fn draw(&self, feed: &mut Feed, eye: Transform, [width, height]: [f32; 2]) {
        feed.view = View {
            area: [0., 0., width, height],
            ..self.view
        };
        let sight = Sight::aim(&mut feed.view, eye, WIDE, NEAR, self.far);
        self.draw_sky(feed, eye.position);
        let mut draws = Vec::new();
        for corner in &self.copies {
            for tile in &self.ground {
                if sight
                    .see(matrix::add(*corner, tile.center), tile.radius)
                    .is_none()
                {
                    continue;
                }
                let place = draw::place(
                    Transform {
                        position: *corner,
                        rotation: matrix::IDENTITY,
                    },
                    [1.; 3],
                );
                draws.extend(tile.parts.iter().map(|part| Draw {
                    buffer: self.ground_buffer,
                    first: part.first,
                    count: part.count,
                    place,
                    ..part.look
                }));
            }
        }
        let mut see_through = Vec::new();
        for Placed { at, nodes, thing } in &self.things {
            let Some(ahead) = sight.see(at.point(thing.center), thing.radius) else {
                continue;
            };
            let pixels = thing.radius * sight.pixels / ahead;
            let Some(detail) = thing.details.iter().find(|detail| pixels >= detail.size) else {
                continue;
            };
            for (node, body) in &detail.bodies {
                let place = draw::place(at.then(nodes[*node]), [1.; 3]);
                for part in &body.parts {
                    let draw = Draw {
                        buffer: body.buffer,
                        first: part.first,
                        count: part.count,
                        place,
                        ..part.look
                    };
                    if draw.blend == Blend::Opaque {
                        draws.push(draw);
                    } else {
                        see_through.push((ahead, draw));
                    }
                }
            }
        }
        see_through.sort_by(|(a, _), (b, _)| b.total_cmp(a));
        draws.extend(see_through.into_iter().map(|(_, draw)| draw));
        feed.draws.extend(draws);
    }
    /// The same ring as in the original: the pictures reach from an eighth of
    /// the size below the camera to six eighths above it.
    fn draw_sky(&self, feed: &mut Feed, eye: Vector) {
        let Some(sky) = &self.sky else { return };
        const SIDES: usize = 16;
        // How far away it is only matters next to its size.
        let shrink = 100. / (self.far * 1.5).min(FAR);
        let (far, size) = (100., sky.size * shrink);
        let point = |i: usize, height: f32| {
            let turn = (90. + sky.turned - 22.5 * (i % SIDES + 1) as f32).to_radians();
            [turn.cos() * far, turn.sin() * far, height * size]
        };
        let base = Draw {
            mode: mode::ON_TOP | mode::TWO_SIDED,
            place: draw::place(
                Transform {
                    position: eye,
                    rotation: matrix::IDENTITY,
                },
                [1.; 3],
            ),
            ..Draw::default()
        };
        let vertex = |position, uv, [r, g, b]: [u8; 3]| Vertex {
            position,
            uv,
            color: [r, g, b, 255],
            ..Vertex::default()
        };
        let mut caps = Vec::new();
        for (color, tip, edge) in [(sky.colors[1], -1., -0.125), (sky.colors[0], 1., 0.75)] {
            for i in 0..SIDES {
                let corners = [[0., 0., tip * size], point(i, edge), point(i + 1, edge)];
                caps.extend(corners.map(|at| vertex(at, [0.; 2], color)));
            }
        }
        feed.draw_now(&caps, base);
        let white = [255; 3];
        for (i, texture) in sky.sides.iter().enumerate() {
            let Some(texture) = texture else { continue };
            let [a, b, c, d] = [
                vertex(point(i, -0.125), [0., 1.], white),
                vertex(point(i, 0.75), [0., 0.], white),
                vertex(point(i + 1, 0.75), [1., 0.], white),
                vertex(point(i + 1, -0.125), [1., 1.], white),
            ];
            let look = Draw {
                texture: texture.id,
                mode: base.mode | mode::CLAMPED,
                blend: if texture.kind == Kind::Solid {
                    Blend::Opaque
                } else {
                    Blend::Alpha
                },
                ..base
            };
            feed.draw_now(&[a, b, c, a, c, d], look);
        }
    }
}
