//! Walk through a mission of the first game, or fly with a free camera.
use super::{player::Move, scene::Scene, server, walker::Walker, world::World};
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
const RIGHT_BUTTON: u32 = 1;
/// Between walking and flying.
const CHANGE: &str = "f";

pub struct Viewer {
    scene: Scene,
    pub(super) feed: Feed,
    walker: Walker,
    flies: bool,
    jets: bool,
    /// What the mission needs and doesn't get.
    pub warnings: Vec<String>,
    held: HashSet<&'static str>,
    fast: bool,
    /// The mouse turns the camera.
    looking: bool,
    /// Of the camera.
    position: Vector,
    /// To the right and up, in radians.
    turned: [f32; 2],
}
impl Viewer {
    pub fn open(game: &Path, user: &Path, mission: &str) -> io::Result<Self> {
        Self::new(server::start(game, user, mission)?)
    }
    pub fn new(mut vm: Vm<World>) -> io::Result<Self> {
        // The scripts look for settings that a new player doesn't have.
        let mut feed = Feed::default();
        let before = vm.console.len();
        let scene = Scene::load(&mut vm, &mut feed)?;
        let (start, turn) = scene.start;
        let walker = Walker::new(&mut vm, start)?;
        let warnings = vm.console.iter().skip(before);
        let warnings = warnings.filter(|(level, _)| *level != Level::Info);
        let warnings = warnings.map(|(_, line)| line.clone()).collect();
        Ok(Self {
            scene,
            feed,
            position: matrix::add(start, [0., 0., walker.eyes]),
            walker,
            flies: false,
            jets: false,
            warnings,
            held: HashSet::new(),
            fast: false,
            looking: true,
            turned: [turn, 0.],
        })
    }
    /// Fly somewhere else.
    pub fn place(&mut self, position: Vector, turned: [f32; 2]) {
        self.flies = true;
        (self.position, self.turned) = (position, turned);
    }
    pub fn position(&self) -> Vector {
        self.position
    }
    /// Go on walking from where the camera is, or fly from there.
    fn change(&mut self) {
        self.flies = !self.flies;
        if !self.flies {
            let down = [0., 0., -self.walker.eyes];
            self.walker.place(matrix::add(self.position, down));
        }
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
                    if self.held.insert(event.name) && event.name == CHANGE {
                        self.change();
                    }
                } else {
                    self.held.remove(event.name);
                }
            }
            Kind::Button if event.code == LEFT_BUTTON && event.down != 0 => self.looking = true,
            Kind::Button if event.code == RIGHT_BUTTON => self.jets = event.down != 0,
            Kind::Motion if event.code == 1 && self.looking => {
                let [right, up] = &mut self.turned;
                *right += event.x * TURN;
                *up = (*up - event.y * TURN).clamp(-1.55, 1.55);
            }
            Kind::Focus => {
                self.held.clear();
                self.jets = false;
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
        let side = along(&["d", "right"], &["a", "left"]);
        let ahead = along(&["w", "up"], &["s", "down"]);
        if self.flies {
            let up = along(&["space", "e"], &["c", "q"]);
            let speed = SPEED * if self.fast { FASTER } else { 1. };
            let far = [side, ahead, up].map(|n| n * speed * seconds as f32);
            let moved = matrix::apply(self.eye().rotation, far);
            self.position = matrix::add(self.position, moved);
        } else {
            let wish = Move {
                way: [side, ahead],
                jet: self.jets,
                jump: self.held.contains("space"),
                crouch: self.held.contains("x"),
                ..Move::default()
            };
            let [right, up] = self.turned;
            self.position = self.walker.walk(seconds as f32, &wish, [-right, up]);
        }
        let eye = self.eye();
        self.feed.clear();
        self.scene
            .draw(&mut self.feed, eye, 1., [0., 0., size[0], size[1]]);
        self.feed.close_view(0);
        self.feed.capture_mouse = self.looking;
        &mut self.feed
    }
}
