//! What the local player sees, as a list for the renderer. It is made from the
//! same objects and files that the simulation uses, whatever they are called.
use super::{connection::CLIENT, Sim};
use crate::engine::{
    draw::{self, mode, Blend, Draw, Feed, Vertex, View},
    matrix::{self, Transform, Vector},
    vm::{number::to_float, Objects, Vm},
};
use std::{collections::HashMap, rc::Rc};

mod fields;
mod ground;
mod pictures;
mod shapes;

const NEAR: f32 = 0.05;
/// The sky has no size, so nothing may clip it.
const FAR: f32 = 10_000.;
const DEFAULT_FOV: f32 = 90.;

/// What is loaded for drawing, and where everything was one tick ago.
#[derive(Default)]
pub struct Scene {
    pub feed: Feed,
    pictures: pictures::Pictures,
    shapes: HashMap<Rc<str>, Option<Rc<shapes::Parts>>>,
    interiors: HashMap<Rc<str>, Option<Rc<ground::Interior>>>,
    terrain: Option<(Rc<str>, Option<ground::Terrain>)>,
    before: HashMap<u32, Transform>,
    eye_before: Option<(u32, Transform)>,
    /// Seconds, for moving clouds and water.
    clock: f32,
}
/// The camera of one picture.
#[derive(Clone, Copy)]
struct Sight {
    eye: Transform,
    /// Half the width and height of the view one metre ahead.
    reach: [f32; 2],
    /// Pixels that one metre covers one metre ahead.
    pixels: f32,
    far: f32,
}
impl Sight {
    /// How far ahead a ball is, or nothing if it is out of view.
    fn see(&self, center: Vector, radius: f32) -> Option<f32> {
        let from = self.eye.position;
        let away = std::array::from_fn(|i| center[i] - from[i]);
        let [x, y, z] = matrix::apply(matrix::transpose(self.eye.rotation), away);
        let outside =
            |side: f32, reach: f32| (side.abs() - y * reach) / (1. + reach * reach).sqrt() > radius;
        let hidden = y < -radius
            || y > self.far + radius
            || outside(x, self.reach[0])
            || outside(z, self.reach[1]);
        (!hidden).then(|| y.max(NEAR))
    }
}

/// Between two places. Turns are small, so mixing the axes is enough.
fn blend(a: Transform, b: Transform, part: f32) -> Transform {
    let far = (0..3).map(|i| (a.position[i] - b.position[i]).powi(2));
    // Something that far away jumped there.
    if far.sum::<f32>() > 400. {
        return b;
    }
    let mix = |a: Vector, b: Vector| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part);
    // Columns are the axes.
    let (from, to) = (matrix::transpose(a.rotation), matrix::transpose(b.rotation));
    let y = unit(mix(from[1], to[1]));
    let x = unit(cross(y, mix(from[2], to[2])));
    Transform {
        position: mix(a.position, b.position),
        rotation: matrix::transpose([x, y, cross(x, y)]),
    }
}
fn cross([a, b, c]: Vector, [x, y, z]: Vector) -> Vector {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}
fn unit(v: Vector) -> Vector {
    let length = v.iter().map(|n| n * n).sum::<f32>().sqrt();
    v.map(|n| n / length.max(1e-6))
}

impl Vm<Sim> {
    /// What the local player looks through.
    fn viewer(&self) -> Option<u32> {
        let control = self.host.control(self.host.find(CLIENT)?)?;
        Some(self.host.viewpoint(control))
    }
    fn first_of(&self, class: &str) -> Option<u32> {
        let mut placed = self.host.space.placed.iter().copied();
        placed.find(|id| self.host.is_a(*id, class))
    }
}

impl Scene {
    /// Note where things are before a tick moves them.
    pub fn remember(&mut self, vm: &mut Vm<Sim>) {
        self.before.clear();
        for id in vm.host.active() {
            self.before.insert(id, vm.host.transform(id));
        }
        // Seen from outside, the camera follows a body that is drawn smoothly.
        let viewer = vm.viewer().filter(|_| first_person(vm));
        self.eye_before = viewer.map(|id| (id, vm.eye(id)));
    }
    /// List everything for one picture. `part` is how much of the time to the
    /// next tick has passed.
    pub fn draw(&mut self, vm: &mut Vm<Sim>, part: f32, [width, height]: [f32; 2], seconds: f32) {
        self.clock += seconds;
        self.feed.clear();
        self.feed.view = View {
            size: [width, height, 0., 0.],
            ..View::default()
        };
        if let Some(viewer) = vm.viewer() {
            let sight = self.look(vm, viewer, part, width / height.max(1.));
            self.sky(vm, &sight);
            let first = self.feed.draws.len();
            self.terrain(vm, &sight);
            self.objects(vm, &sight, viewer, part);
            self.water(vm);
            self.fields(vm);
            self.sort(first, &sight);
            self.tint(vm, &sight);
            self.gauges(vm, viewer, [width, height]);
        }
        self.feed.capture_mouse = !vm.host.screen.shows_cursor();
        self.feed.quit = vm.host.quit;
    }

    /// Solid things first, then what shows them through, furthest first.
    fn sort(&mut self, first: usize, sight: &Sight) {
        let key = |draw: &Draw| {
            if draw.blend == Blend::Opaque {
                return (0, 0.);
            }
            if draw.mode & mode::SAME_DEPTH != 0 {
                return (1, 0.);
            }
            // Water is made afresh and covers wide areas, so it comes first.
            let away = |i: usize| (draw.place[i][3] - sight.eye.position[i]).powi(2);
            let water = draw.buffer == 0;
            let far = if water {
                f32::MAX
            } else {
                (0..3).map(away).sum()
            };
            (2, -far)
        };
        let compare = |a: &Draw, b: &Draw| {
            let (a, b) = (key(a), key(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        };
        self.feed.draws[first..].sort_by(compare);
    }

    fn look(&mut self, vm: &mut Vm<Sim>, viewer: u32, part: f32, shape: f32) -> Sight {
        let mut eye = vm.eye(viewer);
        if !first_person(vm) {
            let far = vm.host.data_number(viewer, "cameraMaxDist");
            eye.position = vm.behind(viewer, super::space::forward(eye.rotation), far);
        }
        if let Some((_, before)) = self.eye_before.filter(|(id, _)| *id == viewer) {
            eye = blend(before, eye, part);
        }
        // The stock scripts keep the zoom in this variable. It is the angle
        // from left to right.
        let fov = to_float(&vm.global("cameraFov")) as f32;
        let fov = if fov > 0. { fov } else { DEFAULT_FOV };
        let wide = (fov.clamp(5., 150.).to_radians() * 0.5).tan();
        let reach = [wide, wide / shape];
        let view = &mut self.feed.view;
        let [x, y, z] = matrix::transpose(eye.rotation);
        let place = |axis: Vector| -(0..3).map(|i| axis[i] * eye.position[i]).sum::<f32>();
        let deep = FAR / (FAR - NEAR);
        let rows = [
            [x.map(|n| n / reach[0]), [place(x) / reach[0], 0., 0.]],
            [z.map(|n| n / reach[1]), [place(z) / reach[1], 0., 0.]],
            [y.map(|n| n * deep), [(place(y) - NEAR) * deep, 0., 0.]],
            [y, [place(y), 0., 0.]],
        ];
        view.camera = std::array::from_fn(|column| {
            rows.map(|[axis, [offset, ..]]| axis.get(column).copied().unwrap_or(offset))
        });
        let [ex, ey, ez] = eye.position;
        view.eye = [ex, ey, ez, 0.];
        let mut far = FAR;
        if let Some(sky) = vm.first_of("Sky") {
            let [r, g, b, _] = vm.host.floats(sky, "fogColor");
            view.fog = [r, g, b, vm.host.number(sky, "fogDistance")];
            far = vm.host.number(sky, "visibleDistance").max(1.);
        } else {
            view.fog[3] = FAR;
        }
        view.sun[3] = far;
        view.ambient = [1.; 4];
        if let Some(sun) = vm.host.ids().find(|id| vm.host.is_a(*id, "Sun")) {
            let [x, y, z] = unit(vm.host.floats(sun, "direction"));
            view.sun = [x, y, z, far];
            view.sun_color = vm.host.floats(sun, "color");
            view.ambient = vm.host.floats(sun, "ambient");
        }
        Sight {
            eye,
            reach,
            pixels: view.size[0] * 0.5 / wide,
            far,
        }
    }

    fn objects(&mut self, vm: &mut Vm<Sim>, sight: &Sight, viewer: u32, part: f32) {
        let first = first_person(vm);
        for id in vm.host.space.placed.clone() {
            if vm.host.is_hidden(id) {
                continue;
            }
            let mut place = vm.host.transform(id);
            if let Some(before) = self.before.get(&id) {
                place = blend(*before, place, part);
            }
            let sim = &vm.host;
            if sim.is_a(id, "InteriorInstance") {
                self.interior(vm, id, place, sight);
            } else if sim.is_a(id, "ShapeBase") {
                // Nobody sees their own body from inside.
                self.shape(vm, id, place, sight, id == viewer && first);
            } else if sim.is_a(id, "TSStatic") {
                let file = sim.text(id, "shapeName");
                self.still(vm, &file, place, sim_scale(vm, id), sight);
            } else if sim.is_a(id, "Projectile") {
                let data = sim.reference(id, "dataBlock");
                let file = data.map(|data| sim.text(data, "projectileShapeName"));
                if let Some(file) = file.filter(|file| !file.is_empty()) {
                    self.still(vm, &file, place, [1.; 3], sight);
                }
            }
        }
    }

    /// Health, energy and the middle of the view, until the stock HUD draws.
    fn gauges(&mut self, vm: &mut Vm<Sim>, viewer: u32, [width, height]: [f32; 2]) {
        if !vm.host.is_a(viewer, "Player") {
            return;
        }
        let share = |part: f32, whole: f32| (part / whole.max(0.01)).clamp(0., 1.);
        let hurt = share(
            vm.host.shape(viewer).damage,
            vm.host.data_number(viewer, "maxDamage"),
        );
        let energy = share(
            vm.host.shape(viewer).energy,
            vm.host.data_number(viewer, "maxEnergy"),
        );
        let unit = height / 480.;
        let mut bar = |line: f32, part: f32, color| {
            let [x, y] = [10. * unit, height - line * unit];
            self.fill([x, y, x + 120. * unit, y + 6. * unit], [0., 0., 0., 0.5]);
            self.fill([x, y, x + 120. * unit * part, y + 6. * unit], color);
        };
        bar(28., 1. - hurt, [0.1, 0.9, 0.2, 0.9]);
        bar(18., energy, [0.2, 0.6, 1., 0.9]);
        let (x, y) = (width * 0.5, height * 0.5);
        self.fill(
            [x - unit, y - unit, x + unit, y + unit],
            [0.2, 1., 0.4, 0.9],
        );
        let flash = vm.host.shape(viewer).flashes();
        for (strength, [r, g, b]) in flash.into_iter().zip([[1., 0., 0.], [1.; 3]]) {
            if strength > 0. {
                self.fill([0., 0., width, height], [r, g, b, strength]);
            }
        }
    }
    /// A box on the screen: left, top, right and bottom in pixels.
    fn fill(&mut self, [left, top, right, bottom]: [f32; 4], color: [f32; 4]) {
        let corner = |x, y| Vertex {
            position: [x, y, 0.],
            color: [255; 4],
            ..Vertex::default()
        };
        let [a, b] = [corner(left, top), corner(right, top)];
        let [c, d] = [corner(right, bottom), corner(left, bottom)];
        self.feed.draw_now(
            &[a, b, c, a, c, d],
            Draw {
                mode: mode::SCREEN,
                blend: Blend::Alpha,
                color,
                ..Draw::default()
            },
        );
    }
}
/// Scripts have this variable, but it is empty until something sets it.
fn first_person(vm: &Vm<Sim>) -> bool {
    let first = vm.global("firstPerson");
    first.is_empty() || super::methods::truth(&first)
}
fn sim_scale(vm: &Vm<Sim>, id: u32) -> Vector {
    vm.host.floats(id, "scale")
}
