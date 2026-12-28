//! Fly through a mission of the first game with a free camera.
use super::{
    scene::Scene,
    world::{self, World},
};
use crate::{
    draw::{Event, Feed, Game, Kind},
    matrix::{self, Transform, Vector},
    vm::{Level, Vm},
};
use std::{collections::HashSet, io, path::Path};

/// Metres in a second, and how much faster with Shift.
const SPEED: f32 = 30.;
const FASTER: f32 = 5.;
/// Radians for a pixel of the mouse.
pub(super) const TURN: f32 = 0.0025;
const LEFT_BUTTON: u32 = 0;

pub struct Viewer {
    scene: Scene,
    /// What the mission needs and doesn't get.
    pub warnings: Vec<String>,
    held: HashSet<&'static str>,
    fast: bool,
    /// The mouse turns the camera.
    looking: bool,
    position: Vector,
    /// To the right and up, in radians.
    turned: [f32; 2],
}
impl Viewer {
    pub fn open(game: &Path, user: &Path, mission: &str) -> io::Result<Self> {
        Self::new(world::load(game, user, mission)?)
    }
    pub fn new(mut vm: Vm<World>) -> io::Result<Self> {
        let scene = Scene::load(&mut vm)?;
        let warnings = vm.console.iter();
        let warnings = warnings.filter(|(level, _)| *level != Level::Info);
        let warnings = warnings.map(|(_, line)| line.clone()).collect();
        let (position, turn) = scene.start;
        Ok(Self {
            scene,
            warnings,
            held: HashSet::new(),
            fast: false,
            looking: true,
            position,
            turned: [turn, 0.],
        })
    }
    /// Look from somewhere else.
    pub fn place(&mut self, position: Vector, turned: [f32; 2]) {
        (self.position, self.turned) = (position, turned);
    }
    pub fn position(&self) -> Vector {
        self.position
    }
    fn eye(&self) -> Transform {
        let [right, up] = self.turned;
        let level = matrix::rotation([0., 0., 1.], right);
        let tilt = matrix::rotation([1., 0., 0.], -up);
        Transform {
            position: self.position,
            rotation: matrix::multiply(level, tilt),
        }
    }
}
impl Game for Viewer {
    fn event(&mut self, event: Event) {
        match event.kind {
            Kind::Key => {
                self.fast = event.modifiers & crate::draw::SHIFT != 0;
                if event.name == "escape" && event.down != 0 {
                    self.looking = false;
                } else if event.down != 0 {
                    self.held.insert(event.name);
                } else {
                    self.held.remove(event.name);
                }
            }
            Kind::Button if event.code == LEFT_BUTTON && event.down != 0 => self.looking = true,
            Kind::Motion if event.code == 1 && self.looking => {
                let [right, up] = &mut self.turned;
                *right += event.x * TURN;
                *up = (*up - event.y * TURN).clamp(-1.55, 1.55);
            }
            Kind::Focus => {
                self.held.clear();
                self.looking = false;
            }
            _ => {}
        }
    }
    fn frame(&mut self, seconds: f64, size: [f32; 2]) -> &mut Feed {
        let along = |more: &[&str], less: &[&str]| {
            let held = |names: &[&str]| names.iter().any(|name| self.held.contains(name));
            f32::from(u8::from(held(more))) - f32::from(u8::from(held(less)))
        };
        let way = [
            along(&["d", "right"], &["a", "left"]),
            along(&["w", "up"], &["s", "down"]),
            along(&["space", "e"], &["c", "q"]),
        ];
        let speed = SPEED * if self.fast { FASTER } else { 1. };
        let far = way.map(|n| n * speed * seconds as f32);
        let moved = matrix::apply(self.eye().rotation, far);
        self.position = matrix::add(self.position, moved);
        let eye = self.eye();
        self.scene.draw(eye, size);
        self.scene.feed.capture_mouse = self.looking;
        &mut self.scene.feed
    }
}
