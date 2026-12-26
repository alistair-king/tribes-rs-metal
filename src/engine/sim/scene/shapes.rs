//! Shapes: players, weapons, items, vehicles, plants and anything else a mod
//! brings along.
use super::*;
use crate::engine::model::{Material, Model, Pose};
use crate::engine::sim::{gui::views, shape::Health};
use std::cell::RefCell;

/// One material of one frame of an object.
#[derive(Clone, Copy)]
struct Piece {
    first: u32,
    count: u32,
    material: Option<usize>,
}
#[derive(Clone)]
struct Part {
    buffer: u32,
    pieces: Vec<Piece>,
}
pub(super) struct Parts {
    pub model: Rc<Model>,
    /// By mesh, frame and texture frame. Made when first seen.
    meshes: RefCell<HashMap<(usize, usize, usize), Part>>,
}

/// How a shape should look.
#[derive(Clone, Copy)]
struct Look<'a> {
    place: Transform,
    scale: Vector,
    /// Replaces `base` in the names of textures.
    skin: Option<&'a str>,
    opacity: f32,
    /// Only what hangs on this node.
    node: Option<usize>,
    /// Reflects what is around it.
    shines: bool,
}

/// Nodes whose parts fly apart when a shape breaks.
pub(super) fn loose_nodes(model: &Model) -> Vec<usize> {
    let below = |parent: Option<usize>| {
        let nodes = model.nodes.iter().enumerate();
        let nodes = nodes.filter(move |(_, node)| node.parent == parent);
        nodes.map(|(i, _)| i).collect::<Vec<_>>()
    };
    let mut nodes = below(None);
    // A single one only holds the others together.
    while let [only] = nodes[..] {
        let next = below(Some(only));
        if next.is_empty() {
            break;
        }
        nodes = next;
    }
    nodes
}
fn hangs_on(model: &Model, mut node: Option<usize>, on: usize) -> bool {
    while let Some(i) = node {
        if i == on {
            return true;
        }
        node = model.nodes[i].parent;
    }
    false
}

impl Scene {
    pub(super) fn parts(&mut self, vm: &mut Vm<Sim>, file: &str) -> Option<Rc<Parts>> {
        let model = vm.model(file);
        let known = self.shapes.get(file).cloned().flatten();
        if let (Some(model), Some(known)) = (&model, &known) {
            if Rc::ptr_eq(model, &known.model) {
                return Some(known.clone());
            }
        }
        // The same file with other sequences has the same meshes.
        let meshes = known.map(|known| known.meshes.take()).unwrap_or_default();
        let parts = model.map(|model| {
            Rc::new(Parts {
                model,
                meshes: meshes.into(),
            })
        });
        self.shapes.insert(file.into(), parts.clone());
        parts
    }
    /// A shape that does not move by itself.
    pub(super) fn still(
        &mut self,
        vm: &mut Vm<Sim>,
        file: &str,
        place: Transform,
        scale: Vector,
        sight: &Sight,
    ) {
        if let Some(parts) = self.parts(vm, file) {
            let pose = parts.model.pose(&[]);
            let look = Look {
                place,
                scale,
                skin: None,
                opacity: 1.,
                node: None,
                shines: false,
            };
            self.model(vm, &parts, &pose, look, sight);
        }
    }
    /// A shape at a part of its sequence `ambient`.
    pub(super) fn playing(
        &mut self,
        vm: &mut Vm<Sim>,
        file: &str,
        place: Transform,
        scale: Vector,
        part: f32,
        sight: &Sight,
    ) {
        if let Some(parts) = self.parts(vm, file) {
            let sequence = parts.model.find_sequence("ambient").unwrap_or(0);
            let pose = parts.model.pose(&[(sequence, part)]);
            let look = Look {
                place,
                scale,
                skin: None,
                opacity: 1.,
                node: None,
                shines: false,
            };
            self.model(vm, &parts, &pose, look, sight);
        }
    }
    /// A part of a shape, or all of it. The place is that of the part.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn piece(
        &mut self,
        vm: &mut Vm<Sim>,
        file: &str,
        node: Option<usize>,
        place: Transform,
        skin: Option<&str>,
        opacity: f32,
        sight: &Sight,
    ) {
        if let Some(parts) = self.parts(vm, file) {
            let pose = parts.model.pose(&[]);
            let own = node.map(|node| pose.nodes[node].inverse());
            let look = Look {
                place: own.map_or(place, |own| place.then(own)),
                scale: [1.; 3],
                skin,
                opacity,
                node,
                shines: false,
            };
            self.model(vm, &parts, &pose, look, sight);
        }
    }
    pub(super) fn shape(
        &mut self,
        vm: &mut Vm<Sim>,
        id: u32,
        place: Transform,
        sight: &Sight,
        inside: bool,
    ) {
        let file = vm.shape_file(id);
        let opacity = vm.host.shape(id).opacity();
        // Its pieces fly away instead.
        let gone = vm.host.shape(id).health == Health::Destroyed
            && !vm.host.data_is_on(id, "renderWhenDestroyed");
        if file.is_empty() || opacity <= 0. || gone {
            return;
        }
        let cloaked = vm.host.shape(id).cloaked;
        let skin = vm.host.targets.skin(id);
        let skin = skin.and_then(|tag| vm.expand_tag(&tag, &[]));
        if !inside {
            if let (Some(parts), Some((_, pose))) = (self.parts(vm, &file), vm.pose(id)) {
                let look = Look {
                    place,
                    scale: sim_scale(vm, id),
                    skin: skin.as_deref(),
                    opacity,
                    node: None,
                    shines: vm.host.data_is_on(id, "emap") && !cloaked,
                };
                self.model(vm, &parts, &pose, look, sight);
            }
        }
        // What it carries moves along with it.
        let shift = place.then(vm.host.transform(id).inverse());
        for image in vm.carried(id) {
            let Some(parts) = self.parts(vm, &image.file) else {
                continue;
            };
            let at = if inside {
                let now = vm.eye(id);
                sight.eye.then(now.inverse()).then(image.place)
            } else {
                shift.then(image.place)
            };
            let own = vm.expand_tag(&image.skin, &[]);
            let look = Look {
                place: at,
                scale: [1.; 3],
                skin: own.as_deref().or(skin.as_deref()),
                opacity,
                node: None,
                shines: image.shines && !cloaked,
            };
            let pose = parts.model.pose(&image.running);
            self.model(vm, &parts, &pose, look, sight);
        }
    }

    /// A warrior with a weapon, for menus.
    pub(super) fn menu_model(&mut self, vm: &mut Vm<Sim>, view: &views::Model, sight: &Sight) {
        let still = Transform {
            position: [0.; 3],
            rotation: matrix::IDENTITY,
        };
        let look = |place| Look {
            place,
            scale: [1.; 3],
            skin: Some(&view.skin)
                .map(|skin| &**skin)
                .filter(|s| !s.is_empty()),
            opacity: 1.,
            node: None,
            shines: false,
        };
        let Some(body) = self.parts(vm, &format!("{}.dts", view.shape)) else {
            return;
        };
        let length = body.model.sequences.get(view.sequence).map(|s| s.duration);
        let passed = vm.host.screen.clock.saturating_sub(view.since) as f32 / 1000.;
        let running = length.filter(|length| *length > 0.);
        let running = running.map(|length| (view.sequence, passed / length % 1.));
        let pose = body.model.pose(running.as_slice());
        self.model(vm, &body, &pose, look(still), sight);
        let hand = body.model.find_node("mount0").map(|node| pose.nodes[node]);
        let weapon = self.parts(vm, view.weapon());
        if let (Some(hand), Some(weapon)) = (hand, weapon) {
            let pose = weapon.model.pose(&[]);
            let grip = weapon.model.find_node("mountPoint");
            let grip = grip.map_or(still, |node| pose.nodes[node].inverse());
            self.model(vm, &weapon, &pose, look(hand.then(grip)), sight);
        }
    }

    fn model(&mut self, vm: &mut Vm<Sim>, parts: &Parts, pose: &Pose, look: Look, sight: &Sight) {
        let model = &parts.model;
        let most = look.scale.into_iter().fold(0., f32::max);
        let middle = std::array::from_fn(|i| model.center[i] * look.scale[i]);
        let radius = model.radius * most;
        let Some(far) = sight.see(look.place.point(middle), radius) else {
            return;
        };
        // The first detail that is not too fine for its size on screen.
        let pixels = radius * sight.pixels / far;
        let shown = model.details.iter().filter(|d| d.size >= 0.);
        let Some(detail) = shown.clone().find(|d| pixels >= d.size) else {
            return;
        };
        let Some([objects, _]) = model.subshapes.get(detail.subshape) else {
            return;
        };
        for i in objects.clone() {
            let (object, state) = (&model.objects[i], pose.objects[i]);
            let visible = state.visible * look.opacity;
            let apart = look
                .node
                .is_some_and(|on| !hangs_on(model, object.node, on));
            if apart || visible <= 0.01 || detail.level >= object.meshes.len() {
                continue;
            }
            let mesh = object.meshes.start + detail.level;
            let Some(part) = self.part(parts, mesh, state.frame, state.uv_frame) else {
                continue;
            };
            let (mut place, mut scale) = (look.place, look.scale);
            if let Some(node) = object.node {
                let mut node_place = pose.nodes[node];
                node_place.position = std::array::from_fn(|i| node_place.position[i] * scale[i]);
                place = place.then(node_place);
                scale = std::array::from_fn(|i| scale[i] * pose.scales[node][i]);
            }
            let base = Draw {
                buffer: part.buffer,
                color: [1., 1., 1., visible],
                place: draw::place(place, scale),
                ..Draw::default()
            };
            for piece in &part.pieces {
                let material = piece.material.and_then(|m| model.materials.get(m));
                let mut draw = self.dress(vm, material, look.skin, base);
                let around = self
                    .around
                    .filter(|_| look.shines && draw.blend == Blend::Opaque);
                let never = |m: &Material| m.flags & Material::NEVER_REFLECTS != 0;
                if let Some(around) = around.filter(|_| !material.is_none_or(never)) {
                    draw.light = around;
                    draw.mode |= mode::REFLECTS;
                }
                self.feed.draws.push(Draw {
                    first: piece.first,
                    count: piece.count,
                    ..draw
                });
            }
        }
    }
    /// Texture and blending of a material.
    fn dress(
        &mut self,
        vm: &mut Vm<Sim>,
        material: Option<&Material>,
        skin: Option<&str>,
        draw: Draw,
    ) -> Draw {
        let Some(material) = material else {
            let mode = mode::LIT | mode::FOG;
            return Draw { mode, ..draw };
        };
        let has = |flag| material.flags & flag != 0;
        let mut name = material.name.clone();
        // `base.lmale` becomes the player's own skin where one exists.
        let (folder, last) = name.rsplit_once('/').unwrap_or(("", &name));
        if let (Some(skin), Some(kind)) = (skin, last.strip_prefix("base.")) {
            let own = format!("{folder}/{skin}.{kind}");
            let own = own.trim_start_matches('/').to_ascii_lowercase();
            let paths = ["textures/", "textures/skins/"];
            let exists = |p: &&str| {
                let path = format!("{p}{own}");
                vm.files.is_file(&path) || vm.files.is_file(&format!("{path}.png"))
            };
            if paths.iter().any(exists) {
                name = own;
            }
        }
        let texture = self.picture(vm, &name);
        let see_through = has(Material::TRANSLUCENT) || draw.color[3] < 0.99;
        let blend = if has(Material::ADDITIVE) {
            Blend::Additive
        } else if has(Material::SUBTRACTIVE) {
            Blend::Subtractive
        } else if see_through {
            Blend::Alpha
        } else {
            Blend::Opaque
        };
        let mut mode = match blend {
            Blend::Additive | Blend::Subtractive => mode::FADES,
            _ => mode::FOG,
        };
        // Elsewhere alpha says how shiny a surface is.
        if !has(Material::TRANSLUCENT) {
            mode |= mode::WEIGHTED;
        }
        if !has(Material::GLOWS) {
            mode |= mode::LIT;
        }
        Draw {
            texture,
            mode,
            blend,
            ..draw
        }
    }
    fn part(&mut self, parts: &Parts, mesh: usize, frame: usize, uv_frame: usize) -> Option<Part> {
        let key = (mesh, frame, uv_frame);
        if let Some(known) = parts.meshes.borrow().get(&key) {
            return Some(known.clone());
        }
        let shape = parts.model.meshes.get(mesh)?.as_ref()?;
        let point = |corner: u16| {
            let i = usize::from(corner) + frame * shape.frame;
            Some(Vertex {
                position: *shape.positions.get(i)?,
                normal: shape.normals.get(i).copied().unwrap_or_default(),
                uv: *shape
                    .uvs
                    .get(usize::from(corner) + uv_frame * shape.uv_frame)?,
                light: [0.; 2],
                color: [255; 4],
            })
        };
        let mut faces = shape.faces.clone();
        faces.sort_by_key(|face| face.material);
        let (mut vertices, mut pieces) = (Vec::new(), Vec::<Piece>::new());
        for face in faces {
            let [Some(a), Some(b), Some(c)] = face.corners.map(point) else {
                continue;
            };
            match pieces.last_mut().filter(|p| p.material == face.material) {
                Some(piece) => piece.count += 3,
                None => pieces.push(Piece {
                    first: vertices.len() as u32,
                    count: 3,
                    material: face.material,
                }),
            }
            vertices.extend([a, b, c]);
        }
        let part = Part {
            buffer: self.feed.add_buffer(vertices),
            pieces,
        };
        parts.meshes.borrow_mut().insert(key, part.clone());
        Some(part)
    }
}
