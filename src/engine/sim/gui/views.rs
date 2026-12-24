//! Views of the world or of a model inside of other controls, and the buttons
//! around the command map.
use super::{
    super::{
        methods::{this, Row},
        Sim,
    },
    layout::int,
    paint::{Area, Painter, Scenery, WHITE},
    Rect,
};
use crate::engine::{
    matrix::{self, Transform, Vector},
    vm::Vm,
};
use std::rc::Rc;

/// The angle from left to right in which menus show a warrior.
const ANGLE: f32 = 0.897_571_4;
/// Metres to the model.
const DISTANCE: f32 = 3.5;
const FURTHEST: f32 = 5.;

/// A warrior in a menu. The mouse turns it.
#[derive(Clone)]
pub(in super::super) struct Model {
    pub shape: Rc<str>,
    pub skin: Rc<str>,
    /// The number of the animation.
    pub sequence: usize,
    pub since: u32,
    /// Down and around, in radians.
    turn: [f32; 2],
    distance: f32,
    /// The button that holds it, and where the pointer was.
    held: Option<(u32, [i32; 2])>,
}
impl Model {
    /// What armour carries in the menu.
    pub fn weapon(&self) -> &'static str {
        if self.shape.contains("heavy") {
            "weapon_mortar.dts"
        } else if self.shape.contains("medium") {
            "weapon_plasma.dts"
        } else {
            "weapon_disc.dts"
        }
    }
    /// Where the camera is for a model of this size.
    pub fn eye(&self, center: Vector, radius: f32) -> Transform {
        let turn = matrix::rotation([1., 0., 0.], self.turn[0]);
        let around = matrix::rotation([0., 0., 1.], self.turn[1]);
        let rotation = matrix::multiply(around, turn);
        let far = self.distance.clamp(radius, FURTHEST.max(radius));
        let ahead = matrix::apply(rotation, [0., far, 0.]);
        Transform {
            position: std::array::from_fn(|i| center[i] - ahead[i]),
            rotation,
        }
    }
    pub fn wide() -> f32 {
        (ANGLE / 2.).tan()
    }
}

impl Vm<Sim> {
    pub(super) fn is_view(&self, id: u32) -> bool {
        self.host.is_a(id, "GuiPlayerView")
    }
    pub(super) fn hold_model(&mut self, id: u32, button: Option<u32>) {
        let at = self.host.screen.mouse.at;
        if let Some(model) = self.host.screen.models.get_mut(&id) {
            model.held = button.map(|button| (button, at));
        }
    }
    pub(super) fn drag_model(&mut self, id: u32) {
        let at = self.host.screen.mouse.at;
        let Some(model) = self.host.screen.models.get_mut(&id) else {
            return;
        };
        let Some((button, from)) = model.held else {
            return;
        };
        let [x, y] = std::array::from_fn(|i| (at[i] - from[i]) as f32 * 0.01);
        if button == 0 {
            model.turn[0] += y;
            model.turn[1] += x;
        } else {
            model.distance += y;
        }
        model.held = Some((button, at));
    }
}

pub(super) fn model(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    if vm.host.screen.models.contains_key(&area.id) {
        p.scenery(Scenery::Model(area.id), area.rect);
    }
}
/// The camera of the command map, or noise while it watches nothing.
pub(super) fn television(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    if vm.host.is_on(area.id, "attached") {
        p.scenery(Scenery::Player, area.rect);
    } else {
        let name = vm.host.text(area.id, "staticBitmap");
        if let Some(image) = vm.image(&name) {
            // The noise starts somewhere else in each picture.
            let clock = vm.host.screen.clock / 30;
            let shift = [97, 61].map(|n| (clock.wrapping_mul(n) % 100) as f32 / 100.);
            p.noise(&image, area.rect, shift);
        }
    }
    let name = vm.host.text(area.id, "frameBitmap");
    if let Some(image) = vm.image(&name) {
        p.stretch(&image, area.rect, WHITE);
    }
}
/// Normal, below the pointer, and pressed or on.
pub(super) fn button(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let name = vm.host.text(area.id, "bitmap");
    let Some(parts) = vm.parts(&name, 4, 1).or_else(|| vm.parts(&name, 1, 4)) else {
        return;
    };
    let (over, down) = vm.pointed(area.id);
    let state = match (vm.host.screen.is_on(area.id) || down, over) {
        (false, false) => 0,
        (false, true) => 1,
        (true, false) => 2,
        (true, true) => 3,
    };
    p.image(&parts[state], area.rect.at, WHITE);
}
impl Vm<Sim> {
    /// Some buttons only react in a part of their area.
    pub(super) fn takes_pointer(&self, id: u32, at: [i32; 2]) -> bool {
        let mut classes = ["GuiCommanderMapButton", "GuiCommanderMapCheckbox"].into_iter();
        if !classes.any(|class| self.host.is_a(id, class)) {
            return true;
        }
        let [x, y, w, h] = self.host.ints(id, "mouseRegion");
        w <= 0 || h <= 0 || Rect::new(x, y, w, h).holds(at)
    }
}

pub(super) const CALLS: &[Row] = &[
    ("GuiPlayerView", "setModel", |vm, a| {
        let model = Model {
            shape: a[1].clone(),
            skin: a[2].clone(),
            sequence: 0,
            since: vm.host.screen.clock,
            turn: [0., 3.9],
            distance: DISTANCE,
            held: None,
        };
        let models = &mut vm.host.screen.models;
        // Another armour is seen from the same side.
        let model = match models.get(&this(a)) {
            Some(old) => Model {
                turn: old.turn,
                distance: old.distance,
                ..model
            },
            None => model,
        };
        models.insert(this(a), model);
        ().into()
    }),
    ("GuiPlayerView", "setSeq", |vm, a| {
        let clock = vm.host.screen.clock;
        let sequence = usize::try_from(int(&a[1])).ok().filter(|n| *n <= 6);
        let model = vm.host.screen.models.get_mut(&this(a));
        if let (Some(model), Some(sequence)) = (model, sequence) {
            (model.sequence, model.since) = (sequence, clock);
        }
        ().into()
    }),
];
