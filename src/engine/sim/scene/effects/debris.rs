//! Pieces that fly about: parts of something that broke, and spent shells.
use super::{add, dot, length, particles::Sprite, particles::GRAVITY, unit};
use super::{shapes, Dice, Effects, Flow, Path, Scene, Sight};
use crate::engine::{
    draw::Blend,
    matrix::{self, Transform, Vector},
    sim::{blast::Blast, projectile::FIXED, Sim},
    vm::{Objects, Vm},
};
use std::{f32::consts::TAU, rc::Rc};

/// Seconds in which a piece disappears.
const FADE: f32 = 1.;
/// Slower than this, a piece stays where it is.
const STILL: f32 = 0.5;

pub(super) struct Piece {
    /// DebrisData.
    pub(super) data: u32,
    file: Rc<str>,
    /// The part of the shape that flies, if not all of it.
    node: Option<usize>,
    skin: Option<Rc<str>>,
    place: Transform,
    velocity: Vector,
    axis: Vector,
    /// Radians a second.
    spin: f32,
    age: f32,
    life: f32,
    /// How often it may still bounce.
    bounces: i32,
    rests: bool,
    flows: Option<Vec<Flow>>,
}
impl Piece {
    pub fn new(
        vm: &Vm<Sim>,
        data: u32,
        place: Transform,
        velocity: Vector,
        dice: &mut Dice,
    ) -> Self {
        let n = |name| vm.host.number(data, name);
        let own = dice.near([n("velocity"), n("velocityVariance")]);
        let way = unit(velocity);
        let [slow, fast] = [n("minSpinSpeed"), n("maxSpinSpeed")];
        let axis = std::array::from_fn(|_| dice.part() * 2. - 1.);
        Self {
            data,
            file: vm.host.text(data, "shapeName"),
            node: None,
            skin: None,
            place,
            velocity: add(velocity, way, own),
            axis: unit(axis),
            spin: (slow + (fast - slow) * dice.part()).to_radians(),
            age: 0.,
            life: dice.near([n("lifetime"), n("lifetimeVariance")]).max(0.01),
            bounces: dice.near([n("numBounces"), n("bounceVariance")]).round() as i32,
            rests: false,
            flows: None,
        }
    }
}

impl Scene {
    /// Let the parts of an object's debris shape fly apart.
    pub(super) fn break_up(&mut self, vm: &mut Vm<Sim>, fx: &mut Effects, blast: &Blast) {
        let file = vm.host.text(blast.data, "debrisShapeName");
        let debris = vm.host.reference(blast.data, "debris");
        let Some(debris) = debris.filter(|_| !file.is_empty()) else {
            return;
        };
        let Some(parts) = self.parts(vm, &file) else {
            return;
        };
        let pose = parts.model.pose(&[]);
        for node in shapes::loose_nodes(&parts.model) {
            let place = blast.at.then(pose.nodes[node]);
            let theta = fx.dice.part() * TAU / 6.;
            let way = super::particles::tilt([0., 0., 1.], theta, fx.dice.part() * TAU);
            let mut piece = Piece::new(vm, debris, place, way, &mut fx.dice);
            piece.velocity = add(piece.velocity, blast.velocity, 1.);
            (piece.file, piece.node) = (file.clone(), Some(node));
            piece.skin = blast.skin.clone();
            fx.pieces.push(piece);
        }
    }

    pub(super) fn pieces(
        &mut self,
        vm: &mut Vm<Sim>,
        fx: &mut Effects,
        sight: &Sight,
        seconds: f32,
        wind: Vector,
    ) {
        let mut pieces = std::mem::take(&mut fx.pieces);
        let mut sprites = Vec::new();
        pieces.retain_mut(|piece| {
            if vm.host.get(piece.data).is_none() {
                return false;
            }
            piece.age += seconds;
            let from = piece.place.position;
            let stays = piece.age < piece.life && piece.fly(vm, seconds);
            let flows = piece.flows.get_or_insert_with(|| {
                let emitter = |i: usize| {
                    let name = vm.host.text_at(piece.data, "emitters", &i.to_string());
                    let jet = fx.particles.jet(vm, vm.host.find(&name)?)?;
                    Some(Flow::new(jet, &mut fx.dice))
                };
                (0..2).filter_map(emitter).collect()
            });
            let path = Path {
                from,
                to: piece.place.position,
                axis: unit(piece.velocity.map(|n| -n)),
                velocity: piece.velocity,
            };
            for flow in flows.iter_mut().filter(|_| !piece.rests) {
                fx.particles.flow(flow, path, seconds, wind, &mut fx.dice);
            }
            if stays {
                sprites.extend(self.show_piece(vm, piece, sight));
            }
            stays
        });
        pieces.append(&mut fx.pieces);
        fx.pieces = pieces;
        self.sprites(vm, sprites);
    }
    fn show_piece(&mut self, vm: &mut Vm<Sim>, piece: &Piece, sight: &Sight) -> Option<Sprite> {
        let fades = vm.host.is_on(piece.data, "fade");
        let left = ((piece.life - piece.age) / FADE.min(piece.life)).clamp(0., 1.);
        let opacity = if fades { left } else { 1. };
        if !piece.file.is_empty() {
            let (node, skin) = (piece.node, piece.skin.as_deref());
            self.piece(vm, &piece.file, node, piece.place, skin, opacity, sight);
            return None;
        }
        // Without a shape it is a picture.
        let texture = vm.host.text(piece.data, "texture");
        if texture.is_empty() || !vm.host.is_on(piece.data, "render2D") {
            return None;
        }
        let size = vm.host.number(piece.data, "baseRadius");
        let depth = sight.see(piece.place.position, size)?;
        let [right, _, up] = matrix::transpose(sight.eye.rotation);
        let corner = |[a, b]: [f32; 2]| {
            let at = add(piece.place.position, right, a * size);
            add(at, up, b * size)
        };
        Some(Sprite {
            texture,
            blend: Blend::Alpha,
            depth,
            corners: [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(corner),
            color: [1., 1., 1., opacity],
        })
    }
}
impl Piece {
    /// Move for some seconds. False if that was its end.
    fn fly(&mut self, vm: &mut Vm<Sim>, seconds: f32) -> bool {
        if self.rests || seconds <= 0. {
            return true;
        }
        let n = |vm: &Vm<Sim>, name| vm.host.number(self.data, name);
        self.velocity[2] += GRAVITY * n(vm, "gravModifier") * seconds;
        let most = n(vm, "terminalVelocity");
        let speed = length(self.velocity);
        if most > 0. && speed > most {
            self.velocity = self.velocity.map(|n| n * most / speed);
        }
        self.place.rotation = matrix::multiply(
            matrix::rotation(self.axis, self.spin * seconds),
            self.place.rotation,
        );
        let from = self.place.position;
        let to = add(from, self.velocity, seconds);
        let mut mask = vm.types(&FIXED);
        if !vm.host.is_on(self.data, "ignoreWater") {
            mask |= vm.types(&["Water"]);
        }
        let Some(hit) = vm.cast(from, to, mask, &[]) else {
            self.place.position = to;
            return true;
        };
        self.place.position = add(hit.point, hit.normal, 0.02);
        self.bounces -= 1;
        if self.bounces < 0 {
            let on = |vm: &Vm<Sim>, name| vm.host.is_on(self.data, name);
            if on(vm, "explodeOnMaxBounce") {
                let explosion = vm.host.reference(self.data, "explosion");
                let place = Transform {
                    position: hit.point,
                    rotation: matrix::IDENTITY,
                };
                vm.explosion(explosion, place, hit.normal, 0);
                return false;
            }
            if on(vm, "snapOnMaxBounce") {
                // Lie flat.
                let (x, y) = super::particles::sides(hit.normal);
                self.place.rotation = matrix::transpose([x, y, hit.normal]);
            }
            self.rests = on(vm, "staticOnMaxBounce") || on(vm, "snapOnMaxBounce");
            return self.rests;
        }
        let into = dot(self.velocity, hit.normal);
        let slide = add(self.velocity, hit.normal, -into);
        let slide = slide.map(|v| v * (1. - n(vm, "friction")));
        let back = add(slide, hit.normal, -into);
        self.velocity = back.map(|v| v * n(vm, "elasticity"));
        self.spin *= n(vm, "elasticity");
        if length(self.velocity) < STILL {
            self.rests = true;
        }
        true
    }
}
