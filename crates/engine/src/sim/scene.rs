//! What the local player sees, as a list for the renderer. It is made from the
//! same objects and files that the simulation uses, whatever they are called.
use super::{
    animation::Spines,
    gui::{display, paint},
    sound::ears::Ears,
    storm, Sim,
};
use crate::{
    draw::{self, mode, Blend, Draw, Feed, Vertex, View},
    hash::Table,
    matrix::{self, Transform, Vector},
    vm::{number::to_float, Vm},
};
use std::{collections::HashMap, rc::Rc};

mod ahead;
mod effects;
mod fields;
mod ground;
pub(super) mod pictures;
pub(super) use effects::tilt;
mod decals;
mod flares;
mod lights;
mod shadows;
mod shapes;
mod shields;
mod shots;
mod stations;
mod weather;
mod windows;

const NEAR: f32 = 0.05;
/// The sky has no size, so nothing may clip it.
const FAR: f32 = 10_000.;
const DEFAULT_FOV: f32 = 90.;

/// What scripts offer for recordings. More would only make pictures rare.
const FASTEST: f64 = 16.;

/// What is loaded for drawing, and where everything was one tick ago.
#[derive(Default)]
pub struct Scene {
    pub feed: Feed,
    pictures: pictures::Pictures,
    ahead: ahead::Ahead,
    shapes: HashMap<Rc<str>, Option<Rc<shapes::Parts>>>,
    interiors: HashMap<Rc<str>, Option<Rc<ground::Interior>>>,
    terrain: Option<(ground::Shape, Option<ground::Terrain>)>,
    before: Table<u32, Transform>,
    eye_before: Option<(u32, Transform)>,
    /// Seconds of the game, for moving clouds and water. A recording can pause
    /// or slow them down.
    clock: f32,
    /// Seconds of the player, for menus.
    real_clock: f32,
    interface: paint::Loaded,
    /// Where the last picture had everything.
    places: paint::Places,
    ears: Ears,
    effects: effects::Effects,
    drops: weather::Drops,
    /// The material list of the drops, and its picture.
    sheet: Option<(Rc<str>, u32)>,
    /// The list of the sky, and the names in it.
    sky: Option<(Rc<str>, Rc<[String]>)>,
    /// Where things are in this picture.
    shown: Table<u32, Transform>,
    /// Seconds of the game since the last picture.
    passed: f32,
    round_shadow: Option<u32>,
    decals: decals::Decals,
    /// The clock when each glow began.
    stations: HashMap<u32, f32>,
    /// What shiny things reflect.
    around: Option<u32>,
    /// How often each shield was hit, and the clock at the last hit.
    shields: HashMap<u32, (u32, f32)>,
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
        let control = self.host.own_control()?;
        Some(self.host.viewpoint(control))
    }
    /// How fast the game goes. Scripts slow a recording down or speed it up.
    pub fn pace(&self) -> f64 {
        to_float(&self.global("timeScale")).clamp(0., FASTEST)
    }
    /// The eye of a viewer, or a place behind it.
    fn camera(&mut self, viewer: u32) -> Transform {
        let mut eye = self.eye(viewer);
        if !first_person(self) {
            let far = self.host.data_number(viewer, "cameraMaxDist");
            eye.position = self.behind(viewer, super::space::forward(eye.rotation), far);
        }
        eye
    }
    pub(super) fn first_of(&self, class: &str) -> Option<u32> {
        let mut placed = self.host.space.placed.iter().copied();
        placed.find(|id| self.host.is_a(*id, class))
    }
}

impl Scene {
    /// How many particles, explosions, rings and pieces there are.
    #[cfg(test)]
    pub(super) fn effect_counts(&self) -> [usize; 4] {
        self.effects.counts()
    }
    #[cfg(test)]
    pub(super) fn ground_square(&self) -> Option<f32> {
        self.terrain.as_ref()?.0.square()
    }
    /// The clocks of the game and of the player.
    #[cfg(test)]
    pub(crate) fn clocks(&self) -> [f32; 2] {
        [self.clock, self.real_clock]
    }
    /// From the camera to where something was drawn.
    #[cfg(test)]
    pub(super) fn seen_at(&self, id: u32) -> Vector {
        let place = self.places[&id];
        std::array::from_fn(|i| place[i] - self.feed.view.eye[i])
    }
    /// The same moment for another renderer, which has nothing loaded yet.
    pub fn reload(&mut self) {
        *self = Self {
            effects: std::mem::take(&mut self.effects),
            drops: std::mem::take(&mut self.drops),
            shields: std::mem::take(&mut self.shields),
            decals: std::mem::take(&mut self.decals),
            stations: std::mem::take(&mut self.stations),
            clock: self.clock,
            real_clock: self.real_clock,
            ..Self::default()
        };
    }
    /// Note where things are before a tick moves them.
    pub fn remember(&mut self, vm: &mut Vm<Sim>) {
        self.before.clear();
        for id in vm.host.active() {
            self.before.insert(id, vm.host.transform(id));
        }
        self.eye_before = vm.viewer().map(|id| (id, vm.camera(id)));
    }
    /// The game keeps up with the clock, at its own pace.
    #[cfg(test)]
    pub fn draw(&mut self, vm: &mut Vm<Sim>, part: f32, size: [f32; 2], seconds: f32) {
        let game = seconds * vm.pace() as f32;
        self.draw_after(vm, part, size, seconds, game);
    }
    /// List everything for one picture. `part` is how much of the time to the
    /// next tick has passed. `seconds` went by for the player since the last
    /// picture, and `game` in the game.
    pub fn draw_after(
        &mut self,
        vm: &mut Vm<Sim>,
        part: f32,
        [width, height]: [f32; 2],
        seconds: f32,
        game: f32,
    ) {
        self.real_clock += seconds;
        self.passed = game;
        self.clock += self.passed;
        vm.host.screen.tick((self.real_clock * 1000.) as u32);
        vm.repeat_press();
        vm.zoom(seconds);
        self.read_ahead(vm);
        self.feed.clear();
        self.feed.view = View {
            area: [0., 0., width, height],
            ..View::default()
        };
        // Menus cover the game.
        let content = vm.host.screen.content();
        let playing = content.is_none_or(|id| vm.host.is_a(id, "GameTSCtrl"));
        let mut eye = None;
        if let Some(viewer) = vm.viewer().filter(|_| playing) {
            eye = Some(self.world(vm, viewer, part).eye);
            if vm.host.is_a(viewer, "ShapeBase") {
                self.flash(vm, viewer, [width, height]);
            }
        }
        let scale = interface_scale(vm, [width, height]);
        vm.resize_canvas([width, height].map(|n| (n / scale) as i32));
        let windows = paint::paint(vm, &mut self.feed, &mut self.interface, scale, &self.places);
        self.feed.close_view(0);
        self.fill_windows(vm, windows, part);
        // A recording has no view to turn, so the mouse stays free for the Mac.
        self.feed.capture_mouse = !vm.host.screen.shows_cursor() && vm.host.playing.is_none();
        self.feed.quit = vm.host.quit;
        self.ears.listen(vm, eye, &mut self.feed.speaker);
    }

    /// All that a viewer sees, in the view that is open.
    fn world(&mut self, vm: &mut Vm<Sim>, viewer: u32, part: f32) -> Sight {
        let sight = self.look(vm, viewer, part);
        vm.host.spines = Spines::StillFor(first_person(vm).then_some(viewer));
        self.sky(vm, &sight);
        let first = self.feed.draws.len();
        self.terrain(vm, &sight);
        self.objects(vm, &sight, viewer, part);
        self.lights(vm, &sight);
        self.shadows(vm, &sight);
        self.water(vm);
        self.fields(vm);
        self.sort(first, &sight);
        self.decals(vm, &sight);
        self.effects(vm, &sight, viewer);
        self.shields(vm, &sight);
        self.stations(vm);
        self.weather(vm, &sight);
        // Another view of the same moment changes nothing.
        self.passed = 0.;
        self.flares(vm, &sight, viewer);
        self.tint(vm, &sight);
        vm.host.spines = Spines::AllStill;
        sight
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

    fn look(&mut self, vm: &mut Vm<Sim>, viewer: u32, part: f32) -> Sight {
        let mut eye = vm.camera(viewer);
        if let Some((_, before)) = self.eye_before.filter(|(id, _)| *id == viewer) {
            eye = blend(before, eye, part);
        }
        eye = self.shake(eye);
        let fov = vm.field_of_view();
        let fov = if fov > 0. { fov } else { DEFAULT_FOV };
        let wide = (fov.clamp(5., 150.).to_radians() * 0.5).tan();
        let mut far = FAR;
        let view = &mut self.feed.view;
        if let Some(sky) = vm.first_of("Sky") {
            let [r, g, b, _] = vm.host.floats(sky, "fogColor");
            far = vm.host.number(sky, "visibleDistance").max(1.);
            let start = vm.host.number(sky, "fogDistance");
            let thick = vm.host.strength(sky, storm::Part::Fog);
            view.fog = [r, g, b, far + (start - far) * thick];
        } else {
            view.fog[3] = FAR;
        }
        self.sunlight(vm);
        self.aim(eye, wide, NEAR, far)
    }
    fn sunlight(&mut self, vm: &Vm<Sim>) {
        let view = &mut self.feed.view;
        view.ambient = [1.; 4];
        if let Some(sun) = vm.first_of("Sun") {
            let [x, y, z] = unit(vm.host.floats(sun, "direction"));
            view.sun = [x, y, z, 0.];
            view.sun_color = vm.host.floats(sun, "color");
            view.ambient = vm.host.floats(sun, "ambient");
        }
    }
    /// Point the open view. `wide` is half of what it shows from left to right,
    /// one metre ahead.
    fn aim(&mut self, eye: Transform, wide: f32, near: f32, far: f32) -> Sight {
        let view = &mut self.feed.view;
        let [_, _, width, height] = view.area;
        let reach = [wide, wide * height / width.max(1.)];
        let [x, y, z] = matrix::transpose(eye.rotation);
        let place = |axis: Vector| -(0..3).map(|i| axis[i] * eye.position[i]).sum::<f32>();
        let deep = FAR / (FAR - near);
        let rows = [
            [x.map(|n| n / reach[0]), [place(x) / reach[0], 0., 0.]],
            [z.map(|n| n / reach[1]), [place(z) / reach[1], 0., 0.]],
            [y.map(|n| n * deep), [(place(y) - near) * deep, 0., 0.]],
            [y, [place(y), 0., 0.]],
        ];
        view.camera = std::array::from_fn(|column| {
            rows.map(|[axis, [offset, ..]]| axis.get(column).copied().unwrap_or(offset))
        });
        let [ex, ey, ez] = eye.position;
        view.eye = [ex, ey, ez, 0.];
        view.sun[3] = far;
        Sight {
            eye,
            reach,
            pixels: width * 0.5 / wide,
            far,
        }
    }

    fn objects(&mut self, vm: &mut Vm<Sim>, sight: &Sight, viewer: u32, part: f32) {
        let first = first_person(vm);
        self.places.clear();
        self.shown.clear();
        for id in vm.host.space.placed.clone() {
            // Only an editor shows markers.
            if vm.host.is_hidden(id) || vm.host.is_a(id, "MissionMarker") {
                continue;
            }
            let mut place = vm.host.transform(id);
            if let Some(before) = self.before.get(&id) {
                place = blend(*before, place, part);
            }
            self.places.insert(id, place.position);
            self.shown.insert(id, place);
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
                if sim.shot_age(id).is_none() {
                    continue;
                }
                if let Some(file) = file.filter(|file| !file.is_empty()) {
                    let velocity = sim.shot_velocity(id);
                    if !sim.is_a(id, "GrenadeProjectile") && velocity != [0.; 3] {
                        // Its nose points along its way.
                        let front = unit(velocity);
                        let side = unit(cross(front, [0., 0., 1.]));
                        place.rotation = matrix::transpose([side, front, cross(side, front)]);
                    }
                    let scale = data.map_or([1.; 3], |data| sim_scale(vm, data));
                    self.still(vm, &file, place, scale, sight);
                }
            }
        }
    }

    /// The colour of pain, and of flash grenades.
    fn flash(&mut self, vm: &mut Vm<Sim>, viewer: u32, [width, height]: [f32; 2]) {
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
/// Pixels of the window for one of the original, which was made for screens of
/// 480 to 1024 lines.
fn scale(height: f32) -> f32 {
    (height / 800.).round().max(1.)
}
/// The same for menus and HUD. The player can have one step less or more.
pub fn interface_scale(vm: &Vm<Sim>, [width, height]: [f32; 2]) -> f32 {
    let step = match &*vm.global("pref::Video::interfaceSize") {
        "1" => -1.,
        "2" => 1.,
        _ => 0.,
    };
    let [w, h] = display::LEAST.map(|n| n as f32);
    let most = (width / w).min(height / h).floor();
    (scale(height) + step).min(most).max(1.)
}
/// Scripts have this variable, but it is empty until something sets it.
fn first_person(vm: &Vm<Sim>) -> bool {
    let first = vm.global("firstPerson");
    first.is_empty() || super::methods::truth(&first)
}
fn sim_scale(vm: &Vm<Sim>, id: u32) -> Vector {
    vm.host.floats(id, "scale")
}
