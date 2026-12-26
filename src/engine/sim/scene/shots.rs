//! Shots without a shape of their own: tracers, bolts, glowing balls and beams.
//! Colours, sizes and pictures come from the datablocks. How a beam is put
//! together from them is our reading of the field names.
use super::{
    effects::{Dice, Sprite},
    unit, Scene, Sight,
};
use crate::engine::{
    draw::{mode, Blend, Draw, Vertex},
    matrix::{self, Transform, Vector},
    sim::{space::center, Sim},
    vm::{number::to_int, Objects, Vm},
};
use std::rc::Rc;

/// A sniper's beam stays for this part of its time before it fades.
const FULL_SHARE: f32 = 0.5;

fn add(a: Vector, b: Vector, part: f32) -> Vector {
    std::array::from_fn(|i| a[i] + b[i] * part)
}
fn length(v: Vector) -> f32 {
    v.iter().map(|n| n * n).sum::<f32>().sqrt()
}
fn between(a: Vector, b: Vector) -> f32 {
    length(add(a, b, -1.))
}

/// A strip that turns to the viewer.
#[derive(Clone)]
struct Strip {
    from: Vector,
    to: Vector,
    /// At both ends.
    width: [f32; 2],
    /// Along the picture.
    span: [f32; 2],
    texture: Rc<str>,
    color: [f32; 4],
    blend: Blend,
}
struct Shot {
    id: u32,
    data: u32,
    at: Vector,
    age: f32,
}

impl Scene {
    pub(super) fn shots(&mut self, vm: &mut Vm<Sim>, sight: &Sight) {
        for id in vm.host.space.placed.clone() {
            if !vm.host.is_a(id, "Projectile") || vm.host.is_hidden(id) {
                continue;
            }
            let (Some(data), Some(age)) =
                (vm.host.reference(id, "dataBlock"), vm.host.shot_age(id))
            else {
                continue;
            };
            let shown = self.shown.get(&id).map(|place| place.position);
            let shot = Shot {
                id,
                data,
                at: shown.unwrap_or(vm.host.position(id)),
                age: age as f32 / 1000.,
            };
            let kind = vm.host.class(data).name.to_string();
            match &*kind {
                "TracerProjectileData" => self.tracer(vm, &shot, sight),
                "LinearFlareProjectileData" => self.ball(vm, &shot, sight),
                "EnergyProjectileData" => self.bolt(vm, &shot, sight),
                "FlareProjectileData" => {
                    let size = vm.host.number(data, "size");
                    let texture = vm.host.text_at(data, "texture", "0");
                    self.glow(vm, shot.at, size, texture, [1.; 4], sight);
                }
                "SniperProjectileData" => self.sniper(vm, &shot, sight),
                "TargetProjectileData" => self.target_beam(vm, &shot, sight),
                "RepairProjectileData" => self.repair_beam(vm, &shot, sight),
                "ELFProjectileData" => self.elf(vm, &shot, sight),
                "ShockLanceProjectileData" => self.lance(vm, &shot, sight),
                _ => {}
            }
        }
    }

    fn strip(&mut self, vm: &mut Vm<Sim>, strip: &Strip, sight: &Sight) {
        let along = add(strip.to, strip.from, -1.);
        let half = |at: Vector, width: f32| {
            let way = add(at, sight.eye.position, -1.);
            unit(super::cross(along, way)).map(|n| n * width / 2.)
        };
        let ends = [(strip.from, 0), (strip.to, 1)];
        let corners = ends.map(|(at, i)| {
            let side = half(at, strip.width[i]);
            let corner = |part: f32, v: f32| Vertex {
                position: add(at, side, part),
                uv: [strip.span[i], v],
                color: [255; 4],
                ..Vertex::default()
            };
            [corner(-1., 0.), corner(1., 1.)]
        });
        let [[a, b], [c, d]] = corners;
        let fog = match strip.blend {
            Blend::Additive => mode::FADES,
            _ => mode::FOG,
        };
        let draw = Draw {
            texture: self.picture(vm, &strip.texture),
            mode: fog | mode::TWO_SIDED,
            blend: strip.blend,
            color: strip.color,
            ..Draw::default()
        };
        self.feed.draw_now(&[a, b, d, a, d, c], draw);
    }
    /// A picture that faces the viewer.
    fn glow(
        &mut self,
        vm: &mut Vm<Sim>,
        at: Vector,
        size: f32,
        texture: Rc<str>,
        color: [f32; 4],
        sight: &Sight,
    ) {
        let Some(depth) = sight.see(at, size) else {
            return;
        };
        let [right, _, up] = matrix::transpose(sight.eye.rotation);
        let corner = |[a, b]: [f32; 2]| add(add(at, right, a * size / 2.), up, b * size / 2.);
        let sprite = Sprite {
            texture,
            blend: Blend::Additive,
            depth,
            corners: [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(corner),
            color,
        };
        self.sprites(vm, vec![sprite]);
    }

    fn tracer(&mut self, vm: &mut Vm<Sim>, shot: &Shot, sight: &Sight) {
        let n = |name| vm.host.number(shot.data, name);
        let velocity = vm.host.shot_velocity(shot.id);
        let way = unit(velocity);
        let start = vm.host.floats(shot.id, "initialPosition");
        let long = n("tracerLength").min(between(shot.at, start));
        let far = between(shot.at, sight.eye.position);
        let least = n("tracerMinPixels") * far / sight.pixels;
        let blend = if vm.host.is_on(shot.data, "tracerAlpha") {
            Blend::Alpha
        } else {
            Blend::Additive
        };
        let color = vm.host.floats(shot.data, "tracerColor");
        let strip = Strip {
            from: add(shot.at, way, -long),
            to: shot.at,
            width: [n("tracerWidth").max(least); 2],
            span: [0., 1.],
            texture: vm.host.text_at(shot.data, "tracertex", "0"),
            color,
            blend,
        };
        let look = unit(add(shot.at, sight.eye.position, -1.));
        let along = (0..3).map(|i| look[i] * way[i]).sum::<f32>().abs();
        let crossed = along > n("crossViewAng") && vm.host.is_on(shot.data, "renderCross");
        let size = n("crossSize");
        self.strip(vm, &strip, sight);
        if crossed {
            let texture = vm.host.text_at(shot.data, "tracertex", "1");
            self.glow(vm, shot.at, size, texture, color, sight);
        }
    }
    fn bolt(&mut self, vm: &mut Vm<Sim>, shot: &Shot, sight: &Sight) {
        let [wide, long, _]: Vector = vm.host.floats(shot.data, "scale");
        let n = |name| vm.host.number(shot.data, name);
        let way = unit(vm.host.shot_velocity(shot.id));
        let speed = length(vm.host.shot_velocity(shot.id));
        let flown = speed * shot.age;
        let look = unit(add(shot.at, sight.eye.position, -1.));
        let along = (0..3).map(|i| look[i] * way[i]).sum::<f32>().abs();
        let (angle, size) = (n("crossViewAng"), n("crossSize"));
        let blur = Strip {
            from: add(shot.at, way, -(speed * n("blurLifetime")).min(flown)),
            to: shot.at,
            width: [0., n("blurWidth")],
            span: [0., 1.],
            texture: "".into(),
            color: vm.host.floats(shot.data, "blurColor"),
            blend: Blend::Additive,
        };
        let strip = Strip {
            from: add(shot.at, way, -long.min(flown)),
            width: [wide; 2],
            texture: vm.host.text_at(shot.data, "texture", "0"),
            color: [1.; 4],
            ..blur.clone()
        };
        self.strip(vm, &strip, sight);
        self.strip(vm, &blur, sight);
        if along > angle {
            let texture = vm.host.text_at(shot.data, "texture", "1");
            self.glow(vm, shot.at, size, texture, [1.; 4], sight);
        }
    }
    /// A core with rays around it.
    fn ball(&mut self, vm: &mut Vm<Sim>, shot: &Shot, sight: &Sight) {
        let [r, g, b, _]: [f32; 4] = vm.host.floats(shot.data, "flareColor");
        let color = [r, g, b, 1.];
        let size = |i: &str| {
            crate::engine::vm::number::to_float(&vm.host.text_at(shot.data, "size", i)) as f32
        };
        let sizes = ["0", "1", "2"].map(size);
        let rays = (vm.host.number(shot.data, "numFlares") as usize).min(64);
        let base = vm.host.text(shot.data, "flareBaseTexture");
        self.glow(vm, shot.at, sizes[1] * 2., base, color, sight);
        let texture = vm.host.text(shot.data, "flareModTexture");
        // The same shot always has the same rays.
        let mut dice = Dice::new(shot.id);
        for _ in 0..rays {
            let way = unit(std::array::from_fn(|_| dice.part() * 2. - 1.));
            let strip = Strip {
                from: shot.at,
                to: add(shot.at, way, sizes[1]),
                width: [sizes[0], sizes[2]],
                span: [0., 1.],
                texture: texture.clone(),
                color: [r, g, b, 0.3],
                blend: Blend::Additive,
            };
            self.strip(vm, &strip, sight);
        }
    }

    /// Where a beam comes out of the weapon.
    fn beam_start(&mut self, vm: &mut Vm<Sim>, shot: &Shot) -> Vector {
        let source = vm.host.find(&vm.host.text(shot.id, "sourceObject"));
        let slot = to_int(&vm.host.text(shot.id, "sourceSlot")) as usize;
        source.map_or(shot.at, |source| {
            let now = vm.host.transform(source);
            let shown = self.shown.get(&source).copied().unwrap_or(now);
            let muzzle: Transform = vm.muzzle(source, slot);
            shown.then(now.inverse()).then(muzzle).position
        })
    }
    fn sniper(&mut self, vm: &mut Vm<Sim>, shot: &Shot, sight: &Sight) {
        let Some((end, _, power)) = vm.host.beam_state(shot.id) else {
            return;
        };
        let n = |name| vm.host.number(shot.data, name);
        let fade = n("fadeTime").max(0.01);
        let part = shot.age / (fade / FULL_SHARE);
        let strength = ((1. - part) / FULL_SHARE).clamp(0., 1.) * (0.25 + 0.75 * power);
        let [r, g, b, _]: [f32; 4] = vm.host.floats(shot.data, "beamColor");
        let start = self.beam_start(vm, shot);
        let n = |name| vm.host.number(shot.data, name);
        let widths = [n("startBeamWidth"), n("endBeamWidth")];
        let pulse = n("pulseBeamWidth");
        let speed = n("pulseSpeed");
        let texture = |i: usize| vm.host.text_at(shot.data, "texturename", &i.to_string());
        // The beam tears apart while it fades.
        let torn = 2 + ((part * 9.) as usize).min(8);
        let long = between(start, end);
        let color = [r, g, b, strength];
        let strips = [
            (texture(1), widths, [0., 1.]),
            (
                texture(torn),
                [pulse; 2],
                [shot.age * speed, shot.age * speed + long / 10.],
            ),
        ];
        let flare = texture(0);
        for (texture, width, span) in strips {
            let strip = Strip {
                from: start,
                to: end,
                width,
                span,
                texture,
                color,
                blend: Blend::Additive,
            };
            self.strip(vm, &strip, sight);
        }
        self.glow(vm, end, widths[1] * 2., flare, color, sight);
    }
    fn target_beam(&mut self, vm: &mut Vm<Sim>, shot: &Shot, sight: &Sight) {
        let Some((end, ..)) = vm.host.beam_state(shot.id) else {
            return;
        };
        let start = self.beam_start(vm, shot);
        let n = |name| vm.host.number(shot.data, name);
        let [r, g, b, _]: [f32; 4] = vm.host.floats(shot.data, "beamColor");
        let color = [r, g, b, 1.];
        let (width, pulse) = (n("startBeamWidth"), n("pulseBeamWidth"));
        let at = (shot.age * n("pulseSpeed")).fract();
        let part = n("pulseLength");
        let texture = |i: &str| vm.host.text_at(shot.data, "texturename", i);
        let [beam, flare, wave] = ["0", "1", "2"].map(texture);
        // The spot stays visible from far away.
        let spot = (8. * between(end, sight.eye.position) / sight.pixels).max(width);
        let way = add(end, start, -1.);
        let whole = Strip {
            from: start,
            to: end,
            width: [width; 2],
            span: [0., 1.],
            texture: beam,
            color,
            blend: Blend::Additive,
        };
        let moving = Strip {
            from: add(start, way, at),
            to: add(start, way, (at + part).min(1.)),
            width: [pulse; 2],
            texture: wave,
            ..whole.clone()
        };
        self.strip(vm, &whole, sight);
        self.strip(vm, &moving, sight);
        self.glow(vm, end, spot, flare, color, sight);
    }
    fn repair_beam(&mut self, vm: &mut Vm<Sim>, shot: &Shot, sight: &Sight) {
        let target = vm.host.find(&vm.host.text(shot.id, "targetObject"));
        let Some(target) = target else { return };
        let start = self.beam_start(vm, shot);
        let end = center(vm.world_box(target));
        let n = |name| vm.host.number(shot.data, name);
        let (repeat, drift) = (n("texRepeat"), shot.age * n("beamSpeed"));
        let strip = Strip {
            from: start,
            to: end,
            width: [n("beamWidth"); 2],
            span: [-drift, between(start, end) * repeat - drift],
            texture: vm.host.text_at(shot.data, "textures", "0"),
            color: [1.; 4],
            blend: Blend::Additive,
        };
        let size = n("beamWidth") * 4.;
        let flare = vm.host.text_at(shot.data, "textures", "1");
        self.strip(vm, &strip, sight);
        self.glow(vm, end, size, flare, [1.; 4], sight);
    }
    fn elf(&mut self, vm: &mut Vm<Sim>, shot: &Shot, sight: &Sight) {
        let start = self.beam_start(vm, shot);
        let Some((_, target, _)) = vm.host.beam_state(shot.id) else {
            return;
        };
        let Some(target) = target.filter(|id| vm.host.get(*id).is_some()) else {
            return;
        };
        let end = center(vm.world_box(target));
        let n = |name| vm.host.number(shot.data, name);
        let drift = shot.age * n("mainBeamSpeed");
        let strip = Strip {
            from: start,
            to: end,
            width: [n("mainBeamWidth"); 2],
            span: [-drift, between(start, end) * n("mainBeamRepeat") - drift],
            texture: vm.host.text_at(shot.data, "textures", "0"),
            color: [1.; 4],
            blend: Blend::Additive,
        };
        let (width, bend) = (n("lightningWidth"), n("lightningDist"));
        let texture = |i| vm.host.text_at(shot.data, "textures", i);
        let [spark, hit] = ["1", "2"].map(texture);
        self.strip(vm, &strip, sight);
        self.lightning(vm, [start, end], [width, bend], spark, shot, sight);
        self.glow(vm, end, 1., hit, [1.; 4], sight);
    }
    /// A line that jumps about.
    fn lightning(
        &mut self,
        vm: &mut Vm<Sim>,
        [start, end]: [Vector; 2],
        [width, bend]: [f32; 2],
        texture: Rc<str>,
        shot: &Shot,
        sight: &Sight,
    ) {
        const PARTS: usize = 10;
        let mut dice = Dice::new(shot.id + (self.clock * 20.) as u32);
        let way = add(end, start, -1.);
        let mut from = start;
        for i in 1..=PARTS {
            let mut to = add(start, way, i as f32 / PARTS as f32);
            if i < PARTS {
                let off = std::array::from_fn(|_| (dice.part() * 2. - 1.) * bend);
                to = add(to, off, 1.);
            }
            let strip = Strip {
                from,
                to,
                width: [width; 2],
                span: [(i - 1) as f32 / PARTS as f32, i as f32 / PARTS as f32],
                texture: texture.clone(),
                color: [1.; 4],
                blend: Blend::Additive,
            };
            self.strip(vm, &strip, sight);
            from = to;
        }
    }
    fn lance(&mut self, vm: &mut Vm<Sim>, shot: &Shot, sight: &Sight) {
        let start = self.beam_start(vm, shot);
        let n = |name| vm.host.number(shot.data, name);
        let target = vm.host.find(&vm.host.text(shot.id, "targetId"));
        let ahead: Vector = vm.host.floats(shot.id, "initialDirection");
        let long = n("boltLength");
        let left = (1. - shot.age / n("zapDuration").max(0.01)).clamp(0., 1.);
        let (width, bend) = (n("lightningWidth"), n("lightningAmp"));
        let end = match target.filter(|id| vm.host.is_a(*id, "SceneObject")) {
            Some(target) => center(vm.world_box(target)),
            None => add(start, unit(ahead), long),
        };
        let part = |name: &str, i: &str| {
            crate::engine::vm::number::to_float(&vm.host.text_at(shot.data, name, i)) as f32
        };
        let frame = (self.clock * 20.) as usize % 3;
        let bolts = ["0", "1"].map(|i| {
            let drift = shot.age * part("boltspeed", i);
            Strip {
                from: start,
                to: end,
                width: [part("startwidth", i), part("endwidth", i)],
                span: [-drift, part("texwrap", i) - drift],
                texture: vm.host.text_at(shot.data, "texture", &frame.to_string()),
                color: [1., 1., 1., left],
                blend: Blend::Additive,
            }
        });
        let spark = vm.host.text_at(shot.data, "texture", "3");
        for bolt in &bolts {
            self.strip(vm, bolt, sight);
        }
        if left > 0.5 {
            self.lightning(vm, [start, end], [width, bend], spark, shot, sight);
        }
    }
}
