//! What flies, burns and explodes. Follows the original program, see
//! `docs/original-executable.md`.
use super::{Band, Placed, Scene, Texture, Thing};
use crate::{
    draw::{mode, Blend, Draw, Feed, Light, LIGHTS},
    first::{
        collision::{along, dot, minus},
        effects::{stem, Form},
        local::Aim,
        palette::Kind as Mix,
        ray, sensors,
        shots::{Kind, CLASSES},
        weapons::facing,
        world::World,
    },
    matrix::{self, Transform, Vector},
    vm::Vm,
};
use std::{f32::consts::TAU, rc::Rc};

/// The colour of tracers, by its palette and number.
const TRACER: (i32, u8) = (1976, 250);
/// Half the width of a laser in metres.
const LASER: f32 = 0.04;
/// How far away the end of a target laser can be.
const FAR: f32 = 4000.;
/// The trail of discs: its picture, and how much narrower it is at the end.
const TRAIL: &str = "trailadd2.bmp";
const TRAIL_KIND: f32 = 1.;
const NARROWER: f32 = 1. / 3.;
/// How often the picture of the trail goes along it in a second.
const TRAIL_SPEED: f32 = 5.;
/// Bolts of the beam that repairs, whose data block doesn't say.
const REPAIR_BOLTS: u32 = 2;
/// An explosion comes at most this many of its radii, and this part of the way
/// to the camera, closer.
const CLOSER: [f32; 2] = [3., 0.3];

/// A number from 0 to 1 that is always the same for the same number.
fn dice(number: u32) -> f32 {
    let mut n = number.wrapping_mul(0x9e37_79b9);
    n = (n ^ n >> 15).wrapping_mul(0x85eb_ca6b);
    n = (n ^ n >> 13).wrapping_mul(0xc2b2_ae35);
    ((n ^ n >> 16) >> 8) as f32 / (1 << 24) as f32
}
fn unit(v: Vector) -> Vector {
    v.map(|n| n / dot(v, v).sqrt().max(f32::MIN_POSITIVE))
}
/// The points of a bolt. Its middle moves to the side, then the middles of
/// both halves, and so on.
fn bolt(ends: [Vector; 2], times: u32, bias: f32, seed: u32) -> Vec<Vector> {
    let mut points = ends.to_vec();
    let mut seed = seed;
    for _ in 0..times.min(8) {
        let mut next = vec![points[0]];
        for pair in points.windows(2) {
            let way = minus(pair[1], pair[0]);
            let ahead = unit(way);
            let other = if ahead[0].abs() > 0.9 {
                [0., 1., 0.]
            } else {
                [1., 0., 0.]
            };
            let side = unit(matrix::cross(other, ahead));
            let up = matrix::cross(ahead, side);
            seed = seed.wrapping_add(1);
            let (turn, far) = (dice(seed) * TAU, dice(!seed));
            let far = far * bias * dot(way, way).sqrt();
            let middle = along(pair[0], way, 0.5);
            let middle = along(middle, side, turn.cos() * far);
            next.push(along(middle, up, turn.sin() * far));
            next.push(pair[1]);
        }
        points = next;
    }
    points
}

/// The camera, for what has to face it.
struct Camera {
    eye: Transform,
    /// Metres of one pixel, one metre away.
    pixel: f32,
}
impl Camera {
    fn far(&self, at: Vector) -> f32 {
        let way = minus(at, self.eye.position);
        dot(way, way).sqrt()
    }
    /// To the side of a line, seen from here.
    fn side(&self, at: Vector, ahead: Vector) -> Vector {
        unit(matrix::cross(ahead, minus(at, self.eye.position)))
    }
    /// A line of this half width, but never thinner than a pixel.
    fn band(&self, ends: [Vector; 2], half: f32, across: [f32; 2], look: Draw) -> Band {
        let ahead = minus(ends[1], ends[0]);
        let side = self.side(ends[0], ahead);
        let half = ends.map(|end| half.max(self.far(end) * self.pixel * 0.5));
        let [[a, b], [c, d]] = [0, 1].map(|i| [-1., 1.].map(|n| along(ends[i], side, n * half[i])));
        let [low, high] = across;
        Band {
            corners: [a, b, d, c],
            uvs: [[low, 0.], [low, 1.], [high, 1.], [high, 0.]],
            look,
        }
    }
}
/// How a picture without any light on it is drawn.
fn glow(texture: Texture) -> Draw {
    Draw {
        texture: texture.id,
        mode: mode::FADES | mode::TWO_SIDED,
        blend: match texture.kind {
            Mix::Additive => Blend::Additive,
            Mix::Subtractive => Blend::Subtractive,
            _ => Blend::Alpha,
        },
        ..Draw::default()
    }
}

impl Scene {
    pub(super) fn follow_effects(
        &mut self,
        vm: &mut Vm<World>,
        feed: &mut Feed,
        aim: &Aim,
        time: f64,
        place: &impl Fn(u32) -> Option<Transform>,
    ) {
        let [_, _, width, _] = self.view.area;
        let camera = Camera {
            eye: aim.eye,
            pixel: 2. * aim.wide / width.max(640.),
        };
        self.shines.clear();
        for id in vm.host.all(&CLASSES).collect::<Vec<_>>() {
            let at = place(id).unwrap_or_else(|| vm.host.place(id)).position;
            self.follow_shot(vm, feed, &camera, id, at, time);
        }
        self.follow_marks(vm, feed, &camera, time, place);
    }
    fn follow_shot(
        &mut self,
        vm: &mut Vm<World>,
        feed: &mut Feed,
        camera: &Camera,
        id: u32,
        at: Vector,
        time: f64,
    ) {
        let world = &vm.host;
        let Some((base, data)) = world.base(id).zip(world.data(id)) else {
            return;
        };
        let Some(shot) = &base.shot else { return };
        let number = |field| world.number(data, field);
        let age = (time - shot.start) as f32;
        let (velocity, start) = (base.velocity, shot.at);
        match shot.kind {
            Kind::Pointer => {
                let ahead = matrix::apply(start.rotation, [0., 1., 0.]);
                let to = along(start.position, ahead, FAR);
                let hit = ray::cast(world, start.position, to, shot.by);
                let part = hit.map_or(1., |hit| hit.part);
                let end = along(start.position, minus(to, start.position), part);
                self.beam(vm, feed, camera, data, [start.position, end], age.fract());
                return;
            }
            Kind::Lightning { target, .. } => {
                let ahead = matrix::apply(start.rotation, [0., 1., 0.]);
                let to = along(start.position, ahead, number("boltLength"));
                let end = target.map(|(id, _)| sensors::middle(world, id));
                let end = end.unwrap_or_else(|| {
                    let hit = ray::cast(world, start.position, to, shot.by);
                    let part = hit.map_or(1., |hit| hit.part);
                    along(start.position, minus(to, start.position), part)
                });
                let bolts = number("numSegments").max(1.) as u32;
                let ends = [start.position, end];
                self.lightning(vm, feed, camera, data, ends, bolts, id, time);
                return;
            }
            Kind::Repair { target, .. } => {
                if let Some(Some(target)) = target {
                    let ends = [start.position, sensors::middle(world, target)];
                    self.lightning(vm, feed, camera, data, ends, REPAIR_BOLTS, id, time);
                }
                return;
            }
            _ => (),
        }
        self.shines.push((data, at, 1.));
        let speed = dot(velocity, velocity).sqrt().max(f32::MIN_POSITIVE);
        let is_bullet = shot.kind == Kind::Bullet;
        if is_bullet && dice(id) < number("tracerPercentage") {
            self.tracer(camera, at, velocity, number("tracerLength") / speed, age);
            return;
        }
        if is_bullet && !world.flag(data, "isVisible") {
            return;
        }
        let period = number("rotationPeriod");
        let roll = if period > 0. { age / period * TAU } else { 0. };
        let [live, total] = ["liveTime", "totalTime"].map(number);
        let has_trail = number("trailType") == TRAIL_KIND;
        let trail = ["trailLength", "trailWidth"].map(number);
        let file = format!("{}.dts", stem(world.text(data, "bulletShapeName")));
        let turned = facing(velocity);
        let at = Transform {
            position: at,
            rotation: matrix::multiply(turned, matrix::from_euler([0., roll, 0.])),
        };
        if let Some(thing) = self.thing(vm, feed, &file) {
            let pose = running(&thing, age);
            let mut placed = Placed::new(at, thing, pose);
            if is_bullet && age > live && total > live {
                placed.alpha = (1. - (age - live) / (total - live)).clamp(0., 1.);
            }
            self.things.push(placed);
        }
        if has_trail {
            let side = matrix::apply(turned, [1., 0., 0.]);
            self.trail(
                vm,
                feed,
                [at.position, start.position],
                side,
                trail,
                time as f32,
            );
        }
    }
    /// A line behind a bullet, as wide as a pixel at its front.
    fn tracer(&mut self, camera: &Camera, at: Vector, velocity: Vector, seconds: f32, age: f32) {
        // It only shows after a part of its own length.
        if age < seconds * 1.5 {
            return;
        }
        let Some(color) = self.palettes.color_in(TRACER.0, TRACER.1) else {
            return;
        };
        let look = Draw {
            mode: mode::FADES | mode::TWO_SIDED,
            blend: Blend::Alpha,
            color: color.map(|n| f32::from(n) / 255.),
            ..Draw::default()
        };
        let tail = along(at, velocity, -seconds);
        let mut band = camera.band([at, tail], 0., [0., 1.], look);
        (band.corners[2], band.corners[3]) = (tail, tail);
        self.bands.push(band);
    }
    fn trail(
        &mut self,
        vm: &mut Vm<World>,
        feed: &mut Feed,
        [at, start]: [Vector; 2],
        side: Vector,
        [length, width]: [f32; 2],
        time: f32,
    ) {
        let Some(texture) = self.picture(vm, feed, TRAIL) else {
            return;
        };
        let way = minus(start, at);
        let far = dot(way, way).sqrt();
        let end = along(at, unit(way), length.min(far));
        let half = [width * 0.5, width * 0.5 * NARROWER];
        let row = [0., 1.].map(|n| ((time * TRAIL_SPEED).fract() + n) * 0.5);
        let edge = |to: Vector, half: f32| [-half, half].map(|n| along(to, side, n));
        let ([a, b], [c, d]) = (edge(at, half[0]), edge(end, half[1]));
        self.bands.push(Band {
            corners: [a, b, d, c],
            uvs: [[0., row[0]], [0., row[1]], [1., row[1]], [1., row[0]]],
            look: glow(texture),
        });
    }
    /// `part` is the column of the picture that shows.
    fn beam(
        &mut self,
        vm: &mut Vm<World>,
        feed: &mut Feed,
        camera: &Camera,
        data: u32,
        ends: [Vector; 2],
        part: f32,
    ) {
        let name = vm.host.text(data, "laserBitmapName").to_ascii_lowercase();
        if let Some(texture) = self.picture(vm, feed, &name) {
            let band = camera.band(ends, LASER, [part; 2], glow(texture));
            self.bands.push(band);
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn lightning(
        &mut self,
        vm: &mut Vm<World>,
        feed: &mut Feed,
        camera: &Camera,
        data: u32,
        ends: [Vector; 2],
        bolts: u32,
        id: u32,
        time: f64,
    ) {
        let world = &vm.host;
        let number = |field| world.number(data, field);
        let [times, bias] = ["segmentDivisions", "displaceBias"].map(number);
        let half = number("beamWidth") * 0.5;
        let period = (number("updateTime") * 0.001).max(0.01);
        let name = world.text(data, "bitmapName").to_ascii_lowercase();
        self.shines.push((data, ends[0], 1.));
        let Some(texture) = self.picture(vm, feed, &name) else {
            return;
        };
        for i in 0..bolts {
            // Each gets a new form at a time of its own.
            let own = id.wrapping_mul(31).wrapping_add(i);
            let round = (time / f64::from(period) + f64::from(dice(own))) as u32;
            let seed = own
                .wrapping_mul(7919)
                .wrapping_add(round.wrapping_mul(1009));
            for pair in bolt(ends, times as u32, bias, seed).windows(2) {
                let band = camera.band([pair[0], pair[1]], half, [0., 1.], glow(texture));
                self.bands.push(band);
            }
        }
    }
    /// Explosions, smoke and lasers.
    fn follow_marks(
        &mut self,
        vm: &mut Vm<World>,
        feed: &mut Feed,
        camera: &Camera,
        time: f64,
        place: &impl Fn(u32) -> Option<Transform>,
    ) {
        for i in 0..vm.host.effects.all.len() {
            let effect = &vm.host.effects.all[i];
            let (age, seconds) = ((time - effect.start) as f32, effect.seconds);
            if age >= seconds {
                continue;
            }
            let (at, part) = (effect.at, age / seconds);
            match &effect.form {
                Form::Shape {
                    file,
                    roll,
                    ahead,
                    is_near,
                    pick,
                    light,
                } => {
                    let (file, pick) = (file.clone(), *pick);
                    let roll = matrix::from_euler([0., *roll, 0.]);
                    let rotation = ahead.map_or(camera.eye.rotation, facing);
                    let toward = ahead.unwrap_or([0., 0., 1.]);
                    let is_near = *is_near;
                    self.shines.extend(light.map(|data| (data, at, part)));
                    let Some(thing) = self.thing(vm, feed, &file) else {
                        continue;
                    };
                    let mut position = at;
                    if is_near {
                        position = closer(camera, at, toward, thing.radius);
                    }
                    let at = Transform {
                        position,
                        rotation: matrix::multiply(rotation, roll),
                    };
                    let model = thing.model.as_ref();
                    let pose = model.map(|model| {
                        let mut all = vec![(0, part)];
                        all.extend(model.find_sequence("visibility").map(|i| (i, pick)));
                        model.pose(&all).into()
                    });
                    if let Some(pose) = pose {
                        self.things.push(Placed::new(at, thing, pose));
                    }
                }
                Form::Beam {
                    data,
                    by,
                    from,
                    hits,
                } => {
                    let (data, by, hits) = (*data, *by, *hits);
                    let shooter = place(by).unwrap_or_else(|| vm.host.place(by));
                    let from = shooter.point(*from);
                    self.beam(vm, feed, camera, data, [from, at], part);
                    let file = format!("{}.dts", stem(vm.host.text(data, "hitName")));
                    if hits && file != ".dts" {
                        self.shines.push((data, at, 1.));
                        if let Some(thing) = self.thing(vm, feed, &file) {
                            let pose = running(&thing, age);
                            let at = Transform {
                                position: at,
                                rotation: camera.eye.rotation,
                            };
                            self.things.push(Placed::new(at, thing, pose));
                        }
                    }
                }
            }
        }
        self.shine(&vm.host);
    }
    /// Light from shots and explosions. The newest ones count.
    fn shine(&mut self, world: &World) {
        let mut count = 0;
        for (data, at, part) in self.shines.iter().rev() {
            let (color, reach) = light(world, *data, *part);
            if reach <= 0. || count == LIGHTS {
                continue;
            }
            let [x, y, z] = *at;
            let [r, g, b] = color;
            self.view.lights[count] = Light {
                place: [x, y, z, reach],
                color: [r, g, b, 1.],
            };
            count += 1;
        }
        self.lit = count;
    }
}
/// The first sequence of a shape, again and again if that is how it is made.
fn running(thing: &Rc<Thing>, age: f32) -> super::Posed {
    let sequence = thing.model.as_ref().and_then(|model| {
        let first = model.sequences.first()?;
        let part = age / first.duration.max(f32::MIN_POSITIVE);
        let part = if first.cyclic {
            part.fract()
        } else {
            part.min(1.)
        };
        Some(model.pose(&[(0, part)]).into())
    });
    sequence.unwrap_or_else(|| thing.still.clone())
}
/// Explosions at a wall come towards the camera, so that the wall doesn't hide
/// half of them.
fn closer(camera: &Camera, at: Vector, facing: Vector, radius: f32) -> Vector {
    let ahead = unit(minus(at, camera.eye.position));
    let against = dot(ahead, facing);
    if against >= 0. {
        return at;
    }
    let far = radius * (-1. / against).min(CLOSER[0]);
    along(at, ahead, -far.min(camera.far(at) * CLOSER[1]))
}
/// The colour of a light and how far it reaches, once a part of its time is
/// over. Only explosions change.
fn light(world: &World, data: u32, part: f32) -> (Vector, f32) {
    let reach = world.number(data, "lightRange");
    let color = |i: usize| world.floats::<3>(data, &format!("colors{i}"));
    if !world.flag(data, "hasLight") {
        return (world.floats(data, "lightColor"), reach);
    }
    let radii: Vector = world.floats(data, "radFactors");
    let [zero, one] = ["timeZero", "timeOne"].map(|field| world.number(data, field));
    let mix = |from: usize, to: usize, part: f32| {
        let (a, b) = (color(from), color(to));
        let color = along(a, minus(b, a), part);
        (
            color,
            (radii[from] + (radii[to] - radii[from]) * part) * reach,
        )
    };
    if part < zero {
        mix(0, 1, part / zero)
    } else if part < one {
        mix(1, 2, (part - zero) / (one - zero))
    } else {
        let left = ((1. - part) / (1. - one).max(f32::MIN_POSITIVE)).clamp(0., 1.);
        (color(2).map(|n| n * left), radii[2] * left * reach)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bolts_stay_near_their_line() {
        let ends = [[0.; 3], [0., 40., 0.]];
        let points = bolt(ends, 4, 0.15, 7);
        assert_eq!(points.len(), 17);
        assert_eq!([points[0], points[16]], ends);
        let far = points
            .iter()
            .map(|[x, _, z]| x.hypot(*z))
            .fold(0., f32::max);
        assert!(far > 0.1 && far < 40. * 0.15 * 2., "{far}");
        assert_ne!(points, bolt(ends, 4, 0.15, 8));
    }
    #[test]
    fn explosions_come_out_of_walls() {
        let camera = Camera {
            eye: Transform {
                position: [0.; 3],
                rotation: matrix::IDENTITY,
            },
            pixel: 0.002,
        };
        let wall = [0., 100., 0.];
        assert_eq!(closer(&camera, wall, [0., -1., 0.], 2.), [0., 98., 0.]);
        // From behind it stays where it is.
        assert_eq!(closer(&camera, wall, [0., 1., 0.], 2.), wall);
        // Never more than a part of the way.
        let near = closer(&camera, [0., 1., 0.], [0., -1., 0.], 2.);
        assert!((near[1] - 0.7).abs() < 1e-5);
    }
}
