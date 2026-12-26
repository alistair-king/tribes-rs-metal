//! Rain, snow and lightning. Drops fill a box around the viewer and stop at
//! whatever is below them, so none fall indoors.
use super::{
    effects::{Dice, Sprite},
    unit, Scene, Sight,
};
use crate::engine::{
    draw::Blend,
    matrix::{self, Vector},
    sim::{storm, Sim},
    vm::Vm,
};
use std::rc::Rc;

/// The pictures of drops have four rows of four.
const TILES: usize = 4;
/// Kinds in PrecipitationData.
const RAIN: f32 = 0.;
const SAND: f32 = 2.;
/// Lines of a bolt.
const BENDS: usize = 24;
/// Nearer drops would cover the view.
const NEAREST: f32 = 0.8;
/// Roofs further up than this are not noticed.
const SKY: f32 = 300.;
/// Drops that can start again in one picture. Each looks for a roof, and a
/// fast viewer leaves nearly all of them behind at once.
const NEW_DROPS: usize = 60;

/// Corners, the tile of the picture, and opacity.
type Quad = ([Vector; 4], Option<[usize; 2]>, f32);

struct Drop {
    at: Vector,
    velocity: Vector,
    /// Where it ends.
    floor: f32,
}
#[derive(Default)]
pub(super) struct Drops {
    /// The object they belong to.
    id: u32,
    all: Vec<Drop>,
    dice: Dice,
}

impl Scene {
    pub(super) fn weather(&mut self, vm: &mut Vm<Sim>, sight: &Sight) {
        self.bolts(vm, sight);
        let Some(id) = vm.first_of("Precipitation") else {
            return;
        };
        let Some(data) = vm.host.reference(id, "dataBlock") else {
            return;
        };
        let n = |name| vm.host.number(id, name);
        let d = |name| vm.host.number(data, name);
        let radius = n("maxRadius").clamp(1., 500.);
        let most = n("maxNumDrops").clamp(0., 10_000.);
        let count = (most * vm.host.strength(id, storm::Part::Drops)) as usize;
        let (slow, fast) = (n("minVelocity").max(0.01), n("maxVelocity").max(0.02));
        let (kind, width, height) = (d("type"), d("sizeX"), d("sizeY"));
        // The faster part of the rain is the one close to the viewer.
        let rush = d("frontBoxSpeed") / fast;
        let tall = radius / d("divHeightVal").max(0.1);
        let near = d("movingBoxPer").clamp(0.01, 1.);
        let near_share = 1. - d("topBoxDrawPer").clamp(0., 1.);
        let speeds = [d("topBoxSpeed") / fast, rush];
        let offset = n("offsetSpeed");
        let color: [f32; 4] = vm.host.floats(id, "color1");
        let list = vm.host.text(data, "materialList");
        let sky = vm.first_of("Sky");
        let blows = sky.filter(|sky| vm.host.is_on(*sky, "windEffectPrecipitation"));
        let wind = blows.map_or([0.; 3], |sky| vm.host.floats(sky, "windVelocity"));

        let mut drops = std::mem::take(&mut self.drops);
        if drops.id != id {
            drops = Drops {
                id,
                ..Drops::default()
            };
        }
        let seconds = self.passed.min(0.25 * vm.pace().max(1.) as f32);
        let eye = sight.eye.position;
        let mask = vm.types(&["Terrain", "Interior", "StaticShape", "Water", "StaticTS"]);
        drops.all.truncate(count);
        let started = drops.all.len();
        let mut new = |dice: &mut Dice, anywhere: bool, i: usize| {
            let close = (i as f32 + 0.5) / most.max(1.) < near_share;
            let wide = if close { radius * near } else { radius };
            let deep = if close { tall * near } else { tall };
            let mut speed = slow + (fast - slow) * dice.part();
            if kind == RAIN {
                speed *= speeds[usize::from(close)];
            }
            let up = if anywhere { dice.part() * 2. - 1. } else { 1. };
            let [x, y] = [0, 1].map(|i| eye[i] + (dice.part() * 2. - 1.) * wide);
            let at = [x, y, eye[2] + up * deep];
            let roof = vm.cast([x, y, eye[2] + SKY], [x, y, eye[2] - tall], mask, &[]);
            Drop {
                at,
                velocity: [wind[0] * offset, wind[1] * offset, -speed],
                floor: roof.map_or(f32::MIN, |hit| hit.point[2]),
            }
        };
        for i in started..count {
            let drop = new(&mut drops.dice, true, i);
            drops.all.push(drop);
        }
        let mut left = NEW_DROPS;
        for i in 0..drops.all.len() {
            let drop = &mut drops.all[i];
            for (at, speed) in drop.at.iter_mut().zip(drop.velocity) {
                *at += speed * seconds;
            }
            let away = |axis: usize| (drop.at[axis] - eye[axis]).abs();
            let gone = away(0).max(away(1)) > radius;
            if left > 0 && (gone || drop.at[2] < drop.floor.max(eye[2] - tall)) {
                left -= 1;
                let drop = new(&mut drops.dice, gone, i);
                drops.all[i] = drop;
            }
        }

        let texture = self.sheet(vm, &list);
        let [right, _, up] = matrix::transpose(sight.eye.rotation);
        let mut sprites = Vec::with_capacity(count);
        for (i, drop) in drops.all.iter().enumerate() {
            let way: Vector = std::array::from_fn(|i| drop.at[i] - eye[i]);
            let far = way.iter().map(|n| n * n).sum::<f32>().sqrt();
            if far < NEAREST || drop.at[2] < drop.floor || sight.see(drop.at, height).is_none() {
                continue;
            }
            let (x, y) = if kind == RAIN {
                let along = unit(drop.velocity.map(|n| -n));
                (unit(super::cross(along, way)), along)
            } else {
                (right, up)
            };
            let fade = ((radius - far) / (radius * 0.3)).clamp(0., 1.);
            let corner = |[a, b]: [f32; 2]| {
                std::array::from_fn(|i| drop.at[i] + (x[i] * a * width + y[i] * b * height) / 2.)
            };
            let corners = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(corner);
            let tile = (kind != SAND).then_some([i % TILES, i / TILES % TILES]);
            sprites.push((corners, tile, fade));
        }
        self.drops = drops;
        self.drop_sprites(texture, &sprites, color);
    }
    #[cfg(test)]
    pub(in super::super) fn drops(&self) -> usize {
        self.drops.all.len()
    }
    /// The first picture of a list of materials.
    fn sheet(&mut self, vm: &mut Vm<Sim>, list: &str) -> u32 {
        if list.is_empty() {
            return 0;
        }
        if let Some((known, texture)) = &self.sheet {
            if **known == *list {
                return *texture;
            }
        }
        let path = format!("textures/{list}");
        let texture = match vm.files.read(&path) {
            Ok(text) => {
                let text = String::from_utf8_lossy(&text).into_owned();
                let name = text.split_whitespace().next().unwrap_or("").to_owned();
                self.picture(vm, &name)
            }
            Err(e) => {
                vm.unusable(&path, e);
                0
            }
        };
        self.sheet = Some((list.into(), texture));
        texture
    }
    fn drop_sprites(&mut self, texture: u32, drops: &[Quad], color: [f32; 4]) {
        use crate::engine::draw::{mode, Draw, Vertex};
        let mut vertices = Vec::with_capacity(drops.len() * 6);
        for (corners, tile, fade) in drops {
            let size = 1. / TILES as f32;
            let [left, top] = tile.map_or([0.; 2], |tile| tile.map(|n| n as f32 * size));
            let size = if tile.is_some() { size } else { 1. };
            let uvs = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];
            let alpha = (fade * 255.) as u8;
            for i in [0, 1, 2, 0, 2, 3] {
                let [u, v] = uvs[i];
                vertices.push(Vertex {
                    position: corners[i],
                    uv: [left + u * size, top + v * size],
                    color: [255, 255, 255, alpha],
                    ..Vertex::default()
                });
            }
        }
        if vertices.is_empty() {
            return;
        }
        let draw = Draw {
            texture,
            mode: mode::FOG | mode::TWO_SIDED,
            blend: Blend::Alpha,
            color,
            ..Draw::default()
        };
        self.feed.draw_now(&vertices, draw);
    }

    fn bolts(&mut self, vm: &mut Vm<Sim>, sight: &Sight) {
        for bolt in vm.host.weather.bolts.clone() {
            let id = bolt.storm;
            let Some(data) = vm.host.get(id).and(vm.host.reference(id, "dataBlock")) else {
                continue;
            };
            let age = vm.host.time.saturating_sub(bolt.time) as f32 / storm::FLASH as f32;
            let texture: Rc<str> = vm.host.text_at(data, "striketextures", "0");
            let width = vm.host.number(id, "strikeWidth");
            let (first, last): ([f32; 4], [f32; 4]) =
                (vm.host.floats(id, "color"), vm.host.floats(id, "fadeColor"));
            let mut color = std::array::from_fn(|i| first[i] + (last[i] - first[i]) * age);
            color[3] = 1. - age;
            let mut dice = Dice::new(bolt.time);
            let mut from = bolt.from;
            let long = bolt.from[2] - bolt.to[2];
            let mut sprites = Vec::new();
            for i in 1..=BENDS {
                let part = i as f32 / BENDS as f32;
                let off = if i < BENDS { long * 0.03 } else { 0. };
                let to: Vector = std::array::from_fn(|i| {
                    let line = bolt.from[i] + (bolt.to[i] - bolt.from[i]) * part;
                    line + (dice.part() * 2. - 1.) * off
                });
                let eye = sight.eye.position;
                let along = std::array::from_fn(|i| to[i] - from[i]);
                let way = std::array::from_fn(|i| from[i] - eye[i]);
                let side = unit(super::cross(along, way)).map(|n| n * width / 2.);
                let corner =
                    |at: Vector, sign: f32| std::array::from_fn(|i| at[i] + side[i] * sign);
                sprites.push(Sprite {
                    texture: texture.clone(),
                    blend: Blend::Additive,
                    depth: 0.,
                    corners: [
                        corner(from, -1.),
                        corner(from, 1.),
                        corner(to, 1.),
                        corner(to, -1.),
                    ],
                    color,
                });
                from = to;
            }
            self.sprites(vm, sprites);
        }
    }
}
