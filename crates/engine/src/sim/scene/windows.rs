//! Smaller views inside of the interface: the command map, its camera and the
//! models in menus.
use super::*;
use crate::sim::gui::{
    paint::{Scenery, Window},
    views,
};

/// Metres. The camera of the map is never closer to anything.
const MAP_NEAR: f32 = 5.;
/// How far the ground of the map goes on.
const MAP_FAR: f32 = 4000.;

impl Scene {
    /// Put the views between the draws that are below and above them.
    pub(super) fn fill_windows(&mut self, vm: &mut Vm<Sim>, windows: Vec<Window>, part: f32) {
        let mut added = 0;
        for window in windows {
            let first = window.after + added;
            let above = self.feed.draws.split_off(first);
            self.feed.view = View {
                area: window.area,
                fog: [0., 0., 0., FAR],
                ..View::default()
            };
            match window.scenery {
                Scenery::Map(id) => self.map(vm, id),
                Scenery::Player => {
                    if let Some(viewer) = vm.viewer() {
                        self.world(vm, viewer, part);
                    }
                }
                Scenery::Model(id) => {
                    if let Some(model) = vm.host.screen.models.get(&id).cloned() {
                        self.warrior(vm, &model);
                    }
                }
            }
            for draw in &mut self.feed.draws[first..] {
                draw.clip = window.clip;
            }
            self.feed.close_view(first);
            added = self.feed.draws.len() - window.after;
            self.feed.draws.extend(above);
        }
    }
    /// Only what stays where it is. Icons stand for the rest.
    fn map(&mut self, vm: &mut Vm<Sim>, id: u32) {
        let Some(from) = vm.host.screen.map(id).and_then(|map| map.sight()) else {
            return;
        };
        self.sunlight(vm);
        let sight = Sight::aim(
            &mut self.feed.view,
            from.eye(),
            from.wide,
            MAP_NEAR,
            MAP_FAR,
        );
        let first = self.feed.draws.len();
        self.terrain(vm, &sight);
        for id in vm.host.space.placed.clone() {
            if vm.host.is_a(id, "InteriorInstance") && !vm.host.is_hidden(id) {
                let place = vm.host.transform(id);
                self.interior(vm, id, place, &sight);
            }
        }
        self.water(vm);
        self.sort(first, &sight);
    }
    fn warrior(&mut self, vm: &mut Vm<Sim>, look: &views::Model) {
        let Some(model) = vm.model(&format!("{}.dts", look.shape)) else {
            return;
        };
        let eye = look.eye(model.center, model.radius);
        // The light comes from behind the camera.
        let [x, y, z] = matrix::apply(eye.rotation, unit([0.4, 1., -0.6]));
        self.feed.view.sun = [x, y, z, 0.];
        self.feed.view.sun_color = [0.7, 0.7, 0.7, 1.];
        self.feed.view.ambient = [0.4, 0.4, 0.4, 1.];
        let sight = Sight::aim(&mut self.feed.view, eye, views::Model::wide(), NEAR, FAR);
        let first = self.feed.draws.len();
        self.menu_model(vm, look, &sight);
        self.sort(first, &sight);
    }
}
