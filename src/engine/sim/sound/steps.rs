//! Sounds of a player's body: steps, landing, sliding, jets and water.
use super::{Part, Place};
use crate::{
    engine::{
        matrix::{self, numbers},
        sim::{blast::Dust, Sim},
        vm::{number::to_float, Vm},
    },
    terrain::Materials,
};
use std::rc::Rc;

/// Endings of the fields that name a sound for the ground, by its number.
const GROUNDS: [&str; 4] = ["Soft", "Hard", "Metal", "Snow"];
const SOFT: usize = 0;
const METAL: usize = 2;
/// The number of the left foot in a sequence.
const LEFT: u32 = 1;
/// How far below a foot its print can be, and its dust.
const PRINT_REACH: f32 = 2.;
const DUST_REACH: f32 = 1.;
/// Metres from the feet that still count as ground.
const REACH: f32 = 0.5;
/// Someone who holds the ski key is only heard above this speed.
const SLIDE_SPEED: f32 = 4.;
/// Landing slower than this is silent.
const LAND_SPEED: f32 = 5.;
/// Part of the body under water where wading ends and walking below starts.
const COVERED: f32 = 0.9;

/// What scripts say about a texture of the ground.
#[derive(Clone, Copy)]
pub(super) struct Surface {
    sound: Option<usize>,
    /// Colour, and its opacity at the start and at the end.
    dust: Option<[f32; 5]>,
}
/// What the last tick was like.
#[derive(Clone, Copy, Default)]
pub(in super::super) struct Feet {
    fall: f32,
    airborne: bool,
    wet: bool,
}

impl Vm<Sim> {
    /// Scripts say what a texture sounds like with `sound: 3`, and with
    /// `color: 0.5 0.4 0.2 0.4 0` what dust it gives.
    pub(super) fn map_surface(&mut self, a: &[Rc<str>]) {
        let name = a[0].to_ascii_lowercase();
        let find = |what: &str| a[1..].iter().find_map(|text| text.strip_prefix(what));
        let surface = Surface {
            sound: find("sound:").map(|sound| to_float(sound.trim()) as usize),
            dust: find("color:").map(numbers),
        };
        self.host.sounds.surfaces.insert(name.into(), surface);
    }
    /// The kind of ground below a place. Buildings have no mapping.
    pub(in super::super) fn surface(&mut self, [x, y, z]: [f32; 3]) -> Option<usize> {
        let mask = self.types(&["Terrain", "Interior", "StaticShape", "StaticTS", "Vehicle"]);
        let hit = self.cast([x, y, z + REACH], [x, y, z - REACH], mask, &[])?;
        if Some(hit.object) != self.host.terrain() {
            return Some(METAL);
        }
        let name = self.ground_texture(hit.object, [x, y]);
        let surfaces = &self.host.sounds.surfaces;
        let sound = name.and_then(|name| surfaces.get(&*name)?.sound);
        Some(sound.unwrap_or(SOFT).min(GROUNDS.len() - 1))
    }
    /// The texture that covers most of a square, as scripts name it.
    pub(in super::super) fn ground_texture(
        &mut self,
        terrain: u32,
        at: [f32; 2],
    ) -> Option<String> {
        let file = self.host.text(terrain, "terrainFile");
        let ground = &self.host.sounds.ground;
        if ground.as_ref().is_none_or(|(known, _)| *known != file) {
            let read = self.files.read(&format!("terrains/{file}"));
            let read = read.and_then(|bytes| Materials::parse(&bytes));
            self.host.sounds.ground = Some((file, read.ok()));
        }
        let square = self.host.number(terrain, "squareSize").max(1.);
        let from = self.host.position(terrain);
        let [x, y] = std::array::from_fn(|i| {
            (((at[i] - from[i]) / square).floor() as i32).rem_euclid(256) as usize
        });
        let (_, materials) = self.host.sounds.ground.as_ref()?;
        let materials = materials.as_ref()?;
        let weights = materials.weights.get(y * 256 + x)?;
        let layers = materials.names.iter().zip(weights);
        let (name, _) = layers.max_by_key(|(_, weight)| **weight)?;
        Some(format!("terrain/{name}").to_ascii_lowercase())
    }

    /// Prints and dust, on ground that scripts have described.
    fn leave_tracks(&mut self, id: u32, data: u32, left: bool, wet: bool) {
        let place = self.host.transform(id);
        let [side, ahead, _] = matrix::transpose(place.rotation);
        let apart = self.host.number(data, "decalOffset") * if left { -1. } else { 1. };
        let foot: [f32; 3] = std::array::from_fn(|i| place.position[i] + side[i] * apart);
        let [x, y, z] = foot;
        let mask = self.types(&["Terrain", "Interior"]);
        let Some(hit) = self.cast([x, y, z + 0.01], [x, y, z - PRINT_REACH], mask, &[]) else {
            return;
        };
        if Some(hit.object) != self.host.terrain() {
            return;
        }
        let name = self.ground_texture(hit.object, [x, y]);
        let surfaces = &self.host.sounds.surfaces;
        let Some(surface) = name.and_then(|name| surfaces.get(&*name).copied()) else {
            return;
        };
        if let Some(decal) = self.host.reference(data, "decalData") {
            self.stamp(decal, hit.point, hit.normal, ahead);
        }
        let emitter = self.host.reference(data, "footPuffEmitter");
        let near = z - hit.point[2] <= DUST_REACH && !wet;
        if let (Some(emitter), Some(color), true) = (emitter, surface.dust, near) {
            let dust = Dust {
                count: self.host.number(data, "footPuffNumParts").max(0.) as u32,
                radius: self.host.number(data, "footPuffRadius"),
                color,
            };
            self.dust(emitter, hit.point, dust);
        }
    }

    pub(super) fn tick_steps(&mut self, id: u32) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let place = Place::With(id);
        let at = self.host.position(id);
        let [_, _, height] = self.object_box(id)[1];
        let depth = self.host.liquid(at, height).map(|l| l.medium.coverage);
        let alive = self.host.is_alive(id);
        let shape = self.host.shape(id);
        let crate::collision::V(x, y, z) = shape.body.velocity;
        let speed = x.hypot(y).hypot(z);
        let mounted = shape.mount.is_some();
        let airborne = shape.animation.airborne > 0;
        let step = shape.animation.step.take();
        let slides = shape.jump_held && !airborne && speed > SLIDE_SPEED;
        let jets = alive && !mounted && shape.body.jetting;
        let feet = Feet {
            fall: z,
            airborne,
            wet: depth.is_some(),
        };
        let before = self.host.sounds.steps.insert(id, feet);
        let before = before.unwrap_or(feet);

        let jet = match depth {
            Some(_) => "wetJetSound",
            None => "jetSound",
        };
        self.keep_field(id, Part::Jet, jets.then_some(jet));
        let covered = depth.is_some_and(|depth| depth > COVERED);
        let breath = (covered && alive).then_some("waterBreathSound");
        self.keep_field(id, Part::Breath, breath);
        let n = |vm: &Self, name| vm.host.number(data, name);
        if before.wet != feet.wet {
            // The speed of the tick before, as water already slows it down.
            let speed = before.fall.abs();
            let field = if !feet.wet {
                (speed > n(self, "exitSplashSoundVelocity")).then_some("exitingWater")
            } else if speed > n(self, "hardSplashSoundVelocity") {
                Some("impactWaterHard")
            } else if speed > n(self, "mediumSplashSoundVelocity") {
                Some("impactWaterMedium")
            } else {
                (speed > n(self, "splashVelocity")).then_some("impactWaterEasy")
            };
            if feet.wet && speed > n(self, "splashVelocity") {
                if let Some(liquid) = self.host.liquid(at, height) {
                    let top = at[2] + height * liquid.medium.coverage;
                    self.splash_at(data, [at[0], at[1], top]);
                }
            }
            if let Some(field) = field {
                self.sound_of(data, field, place);
            }
        }

        let grounded = !airborne && !mounted;
        let landed = grounded && before.airborne && before.fall < -LAND_SPEED;
        let slides = slides && alive && !mounted;
        let step = step.filter(|_| grounded && !slides && alive);
        if landed && -before.fall > n(self, "groundImpactMinSpeed") {
            self.host.jolt = Some((id, -before.fall));
        }
        if let Some(side) = step {
            self.leave_tracks(id, data, side == LEFT, depth.is_some());
        }
        let ground = match landed || slides || step.is_some() {
            true => self.surface(at),
            false => None,
        };
        let sound = ground.map(|ground| GROUNDS[ground]);
        let slide = sound.filter(|_| slides && !covered);
        let slide = slide.map(|sound| format!("ski{sound}Sound"));
        let bubbles = (covered && speed > SLIDE_SPEED).then(|| "movingBubblesSound".into());
        self.keep_field(id, Part::Slide, slide.or(bubbles).as_deref());
        let Some(sound) = sound else { return };
        if landed && !feet.wet {
            self.sound_of(data, &format!("impact{sound}Sound"), place);
        }
        let Some(side) = step else { return };
        let side = if side == LEFT { "L" } else { "R" };
        let shallow = n(self, "footstepSplashHeight") / height.max(0.01);
        let sound = match depth {
            None => sound,
            Some(depth) if depth <= shallow => "Shallow",
            Some(depth) if depth < COVERED => "Wading",
            Some(_) => {
                self.sound_of(data, &format!("{side}FootBubblesSound"), place);
                "Underwater"
            }
        };
        self.sound_of(data, &format!("{side}Foot{sound}Sound"), place);
    }
}
