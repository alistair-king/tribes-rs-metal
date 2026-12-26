//! Particles and what throws them out. The rules are those of the original's
//! engine family: an emitter works off its periods one by one, however long a
//! picture took.
use super::{add, cross, dot, length, unit, Dice};
use crate::engine::{
    draw::{mode, Blend, Draw, Feed, Vertex},
    matrix::Vector,
    sim::{methods::truth, Sim},
    vm::{number::to_float, Objects, Vm},
};
use std::{collections::HashMap, rc::Rc};

pub(super) const GRAVITY: f32 = -9.81;
/// A faulty script must not stop the game.
const MOST: usize = 6000;
/// Colours and sizes over a particle's life.
const KEYS: usize = 4;

/// ParticleData.
#[derive(Clone)]
struct Dust {
    drag: f32,
    wind: f32,
    gravity: f32,
    inherit: f32,
    push: f32,
    /// Milliseconds.
    life: [f32; 2],
    /// Degrees a second.
    spin: f32,
    spin_random: [f32; 2],
    darkens: bool,
    textures: Vec<Rc<str>>,
    /// Pictures a second, if there are several.
    rate: f32,
    keys: [Key; KEYS],
}
#[derive(Clone, Copy)]
struct Key {
    time: f32,
    color: [f32; 4],
    size: f32,
}
/// ParticleEmitterData.
#[derive(Clone)]
pub(super) struct Jet {
    /// Milliseconds, with the most it differs by.
    period: [f32; 2],
    speed: [f32; 2],
    offset: f32,
    /// Degrees from the axis.
    theta: [f32; 2],
    /// Degrees a second, and the width of the range.
    phi: [f32; 2],
    stretched: bool,
    along_flight: bool,
    late: bool,
    life: [f32; 2],
    kinds: Vec<Rc<Dust>>,
}
impl Jet {
    /// The same in another colour, with its opacity at the start and the end.
    pub fn tinted(&self, [r, g, b, start, end]: [f32; 5]) -> Self {
        let mut jet = self.clone();
        for kind in &mut jet.kinds {
            let mut dust = (**kind).clone();
            for (i, key) in dust.keys.iter_mut().enumerate() {
                key.color = [r, g, b, if i == 0 { start } else { end }];
            }
            *kind = Rc::new(dust);
        }
        jet
    }
}
struct Particle {
    kind: Rc<Dust>,
    position: Vector,
    velocity: Vector,
    /// Where it was thrown.
    way: Vector,
    push: Vector,
    age: f32,
    life: f32,
    spin: f32,
    stretched: Option<bool>,
}
/// An emitter at work.
pub(super) struct Flow {
    pub jet: Rc<Jet>,
    /// Milliseconds until the next particle.
    next: f32,
    clock: f32,
    /// Milliseconds that are left. None goes on.
    left: Option<f32>,
}
impl Flow {
    pub fn new(jet: Rc<Jet>, dice: &mut Dice) -> Self {
        let life = dice.near(jet.life);
        Self {
            left: (jet.life[0] > 0.).then_some(life),
            jet,
            next: 0.,
            clock: 0.,
        }
    }
    pub fn is_timed(&self) -> bool {
        self.left.is_some()
    }
    /// Stop after some seconds, if it would not do so by itself.
    pub fn end_after(&mut self, seconds: f32) {
        self.left.get_or_insert(seconds * 1000.);
    }
    pub fn is_over(&self) -> bool {
        self.left.is_some_and(|left| left <= 0.)
    }
}
/// Where an emitter moved during a picture.
#[derive(Clone, Copy)]
pub(super) struct Path {
    pub from: Vector,
    pub to: Vector,
    pub axis: Vector,
    pub velocity: Vector,
}

#[derive(Default)]
pub(super) struct Particles {
    all: Vec<Particle>,
    jets: HashMap<u32, Option<Rc<Jet>>>,
}

fn list(vm: &Vm<Sim>, id: u32, name: &str, i: usize) -> Rc<str> {
    vm.host.text_at(id, name, &i.to_string())
}
/// Fields such as `sizes[2]`. Those that scripts leave out keep the usual value.
pub(super) fn keyed(vm: &Vm<Sim>, id: u32, name: &str, i: usize, usual: f32) -> f32 {
    let text = list(vm, id, name, i);
    if text.is_empty() {
        usual
    } else {
        to_float(&text) as f32
    }
}
/// The colour at a key, white where scripts have none.
pub(super) fn tint(vm: &Vm<Sim>, id: u32, i: usize) -> [f32; 4] {
    let text = list(vm, id, "colors", i);
    if text.is_empty() {
        [1.; 4]
    } else {
        crate::engine::matrix::numbers(&text)
    }
}
impl Dust {
    fn read(vm: &Vm<Sim>, id: u32) -> Self {
        let n = |name| vm.host.number(id, name);
        let animated = vm.host.is_on(id, "animateTexture");
        let frames = (0..50).map(|i| list(vm, id, "animtexname", i));
        let frames: Vec<_> = frames.take_while(|name| !name.is_empty()).collect();
        let textures = if animated && !frames.is_empty() {
            frames
        } else {
            // The first frame is another name for the same field.
            let name = vm.host.text(id, "textureName");
            let first = frames.into_iter().next().filter(|_| name.is_empty());
            vec![first.unwrap_or(name)]
        };
        Self {
            drag: n("dragCoefficient"),
            wind: n("windCoefficient"),
            gravity: n("gravityCoefficient"),
            inherit: n("inheritedVelFactor"),
            push: n("constantAcceleration"),
            life: [n("lifetimeMS").max(1.), n("lifetimeVarianceMS")],
            spin: n("spinSpeed"),
            spin_random: [n("spinRandomMin"), n("spinRandomMax")],
            darkens: vm.host.is_on(id, "useInvAlpha"),
            textures,
            rate: n("framesPerSec"),
            keys: std::array::from_fn(|i| Key {
                time: keyed(vm, id, "times", i, [0., 1., 2., 2.][i]),
                color: tint(vm, id, i),
                size: keyed(vm, id, "sizes", i, 1.),
            }),
        }
    }
    /// Colour and size at a part of the life.
    fn at(&self, part: f32) -> ([f32; 4], f32) {
        let later = self.keys[1..].iter().position(|key| key.time >= part);
        let Some(i) = later else {
            let last = self.keys[KEYS - 1];
            return (last.color, last.size);
        };
        let (a, b) = (self.keys[i], self.keys[i + 1]);
        let mix = ((part - a.time) / (b.time - a.time).max(1e-6)).clamp(0., 1.);
        let color = std::array::from_fn(|i| a.color[i] + (b.color[i] - a.color[i]) * mix);
        (color, a.size + (b.size - a.size) * mix)
    }
}

impl Particles {
    pub fn jet(&mut self, vm: &Vm<Sim>, id: u32) -> Option<Rc<Jet>> {
        let read = || {
            let names = vm.host.text(id, "particles");
            let dust = names.split_whitespace().filter_map(|name| {
                let id = vm.host.find(name)?;
                Some(Rc::new(Dust::read(vm, id)))
            });
            let kinds: Vec<_> = dust.collect();
            let n = |name| vm.host.number(id, name);
            let on = |name| truth(&vm.host.text(id, name));
            (!kinds.is_empty()).then(|| {
                Rc::new(Jet {
                    period: [n("ejectionPeriodMS").max(1.), n("periodVarianceMS")],
                    speed: [n("ejectionVelocity"), n("velocityVariance")],
                    offset: n("ejectionOffset"),
                    theta: [n("thetaMin"), n("thetaMax")],
                    phi: [n("phiReferenceVel"), n("phiVariance")],
                    stretched: on("orientParticles"),
                    along_flight: on("orientOnVelocity"),
                    late: on("overrideAdvance"),
                    life: [n("lifetimeMS"), n("lifetimeVarianceMS")],
                    kinds,
                })
            })
        };
        self.jets.entry(id).or_insert_with(read).clone()
    }
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.all.len()
    }

    /// Throw one out. `age` is how long ago that was, in seconds.
    fn throw(&mut self, jet: &Jet, at: Vector, axis: Vector, base: Vector, dice: &mut Dice) {
        if self.all.len() >= MOST {
            return;
        }
        let kind = &jet.kinds[dice.below(jet.kinds.len())];
        let velocity = add(axis.map(|n| n * dice.near(jet.speed)), base, kind.inherit);
        let [low, high] = kind.spin_random;
        self.all.push(Particle {
            kind: kind.clone(),
            position: add(at, axis, jet.offset),
            velocity,
            way: axis,
            push: velocity.map(|n| n * kind.push),
            age: 0.,
            life: dice.near(kind.life).max(1.) / 1000.,
            spin: kind.spin + low + (high - low) * dice.part(),
            stretched: jet.stretched.then_some(jet.along_flight),
        });
    }
    /// Let an emitter work for some seconds along a path.
    pub fn flow(&mut self, flow: &mut Flow, path: Path, seconds: f32, wind: Vector, d: &mut Dice) {
        let mut time = seconds * 1000.;
        if let Some(left) = &mut flow.left {
            let rest = left.max(0.);
            *left -= time;
            time = time.min(rest);
        }
        let mut at = flow.next;
        let jet = flow.jet.clone();
        while at < time && self.all.len() < MOST {
            let clock = (flow.clock + at) / 1000.;
            let [low, high] = jet.theta;
            let theta = (low + (high - low) * d.part()).to_radians();
            let phi = (clock * jet.phi[0] + d.part() * jet.phi[1]).to_radians();
            let axis = tilt(path.axis, theta, phi);
            let way = add(path.to, path.from, -1.);
            let place = add(path.from, way, at / time);
            let before = self.all.len();
            self.throw(&jet, place, axis, path.velocity, d);
            if let Some(new) = self.all.get_mut(before).filter(|_| !jet.late) {
                new.advance((time - at) / 1000., wind);
            }
            at += d.near(jet.period).max(1.);
        }
        flow.next = (at - time).max(0.);
        flow.clock += time;
    }
    /// Throw many at once from a half of a ball.
    pub fn burst(&mut self, jet: &Jet, at: Vector, normal: Vector, how: (f32, u32), d: &mut Dice) {
        let (radius, count) = how;
        let (x, y) = sides(normal);
        for _ in 0..count.min(1000) {
            let [a, b, c] = [d.part() * 2. - 1., d.part() * 2. - 1., d.part()];
            let way = std::array::from_fn(|i| (x[i] * a + y[i] * b + normal[i] * c) * radius);
            self.throw(jet, add(at, way, 1.), unit(way), [0.; 3], d);
        }
    }
    pub fn step(&mut self, seconds: f32, wind: Vector) {
        for particle in &mut self.all {
            particle.advance(seconds, wind);
        }
        self.all.retain(|p| p.age < p.life);
    }
    /// Turn them to the camera and list them, furthest first.
    pub fn draw(&self, eye: crate::engine::matrix::Transform, far: f32) -> Vec<Sprite> {
        let axes = crate::engine::matrix::transpose(eye.rotation);
        let [right, ahead, up] = axes;
        let mut sprites = Vec::new();
        for p in &self.all {
            let way = add(p.position, eye.position, -1.);
            let depth = dot(way, ahead);
            let (color, size) = p.kind.at(p.age / p.life);
            if depth < -size || depth > far || color[3] <= 0. || size <= 0. {
                continue;
            }
            let half = size * 0.5;
            let (x, y) = match p.stretched {
                Some(along) => {
                    let along = unit(if along { p.velocity } else { p.way });
                    (unit(cross(along, way)), along)
                }
                None => {
                    let (sin, cos) = (p.spin * p.age).to_radians().sin_cos();
                    let turn = |a: f32, b: f32| std::array::from_fn(|i| right[i] * a + up[i] * b);
                    (turn(cos, sin), turn(-sin, cos))
                }
            };
            let frame = (p.age * p.kind.rate) as usize % p.kind.textures.len();
            sprites.push(Sprite {
                texture: p.kind.textures[frame].clone(),
                blend: if p.kind.darkens {
                    Blend::Alpha
                } else {
                    Blend::Additive
                },
                depth,
                corners: [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[a, b]| {
                    std::array::from_fn(|i| p.position[i] + (x[i] * a + y[i] * b) * half)
                }),
                color,
            });
        }
        sprites.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        sprites
    }
}
impl Particle {
    fn advance(&mut self, seconds: f32, wind: Vector) {
        self.age += seconds;
        let kind = &self.kind;
        for (i, wind) in wind.into_iter().enumerate() {
            let slower = (self.velocity[i] - wind * kind.wind) * kind.drag;
            let fall = if i == 2 { GRAVITY * kind.gravity } else { 0. };
            self.velocity[i] += (self.push[i] - slower + fall) * seconds;
            self.position[i] += self.velocity[i] * seconds;
        }
    }
}

/// A picture in the world, seen from both sides.
pub(in super::super) struct Sprite {
    pub texture: Rc<str>,
    pub blend: Blend,
    pub depth: f32,
    /// Counted from the lower left.
    pub corners: [Vector; 4],
    pub color: [f32; 4],
}
/// Draw neighbours with the same picture together.
pub(super) fn draw_sprites(feed: &mut Feed, sprites: &[(Sprite, u32)]) {
    for run in sprites.chunk_by(|(a, x), (b, y)| x == y && a.blend == b.blend) {
        let mut vertices = Vec::with_capacity(run.len() * 6);
        for (sprite, _) in run {
            let color = sprite.color.map(|n| (n.clamp(0., 1.) * 255.) as u8);
            let uvs = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];
            for i in [0, 1, 2, 0, 2, 3] {
                vertices.push(Vertex {
                    position: sprite.corners[i],
                    uv: uvs[i],
                    color,
                    ..Vertex::default()
                });
            }
        }
        let (first, texture) = &run[0];
        let fog = match first.blend {
            Blend::Additive => mode::FADES,
            _ => mode::FOG,
        };
        let draw = Draw {
            texture: *texture,
            mode: fog | mode::TWO_SIDED | mode::CLAMPED,
            blend: first.blend,
            ..Draw::default()
        };
        feed.draw_now(&vertices, draw);
    }
}

/// Two directions across an axis.
pub(super) fn sides(axis: Vector) -> (Vector, Vector) {
    let other = if axis[2].abs() < 0.9 {
        [0., 0., 1.]
    } else {
        [0., 1., 0.]
    };
    let x = unit(cross(axis, other));
    (x, cross(axis, x))
}
/// An axis bent by one angle and turned around itself by another.
pub(in super::super::super) fn tilt(axis: Vector, theta: f32, phi: f32) -> Vector {
    if length(axis) < 1e-6 {
        return [0., 0., 1.];
    }
    let axis = unit(axis);
    let (x, y) = sides(axis);
    let (sin, cos) = theta.sin_cos();
    std::array::from_fn(|i| axis[i] * cos + (x[i] * phi.cos() + y[i] * phi.sin()) * sin)
}
