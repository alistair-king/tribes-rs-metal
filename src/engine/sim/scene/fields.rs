//! Force fields. The original draws only a sheet through the middle, however
//! thick the field is.
use super::{ground::vertex, Scene};
use crate::engine::{
    draw::{mode, Blend, Draw},
    matrix,
    sim::Sim,
    vm::Vm,
};

impl Scene {
    pub(super) fn fields(&mut self, vm: &mut Vm<Sim>) {
        for id in vm.host.space.placed.clone() {
            if !vm.host.is_a(id, "ForceFieldBare") {
                continue;
            }
            let Some(data) = vm.host.reference(id, "dataBlock") else {
                continue;
            };
            let shut = vm.host.shut_share(id, data);
            let n = |vm: &Vm<Sim>, name| vm.host.number(data, name);
            let mix = |off: f32, on: f32| off + (on - off) * shut;
            let alpha = mix(n(vm, "powerOffTranslucency"), n(vm, "baseTranslucency"));
            if alpha <= 0. {
                continue;
            }
            let off: [f32; 3] = matrix::numbers(&vm.host.text(data, "powerOffColor"));
            let on: [f32; 3] = matrix::numbers(&vm.host.text(data, "color"));
            let [red, green, blue] = std::array::from_fn(|i| mix(off[i], on[i]));

            let frames = (n(vm, "numFrames") as usize).max(1);
            let frame = (self.clock * n(vm, "framesPerSec")) as usize % frames;
            let name = vm.host.text_at(data, "texture", &frame.to_string());
            let texture = self.picture(vm, &name);

            let place = vm.host.transform(id);
            let size: matrix::Vector = vm.host.floats(id, "scale");
            let thin = (0..3).min_by(|a, b| size[*a].total_cmp(&size[*b]));
            let thin = thin.unwrap_or(0);
            let (u, v) = ((thin + 1) % 3, (thin + 2) % 3);
            let (along, up) = (n(vm, "umapping"), n(vm, "vmapping"));
            let drift = self.clock * n(vm, "scrollSpeed") * 0.01;
            let corners = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|[a, b]| {
                let mut at = size.map(|n| n * 0.5);
                (at[u], at[v]) = (size[u] * a, size[v] * b);
                let uv = [size[u] * a * along, size[v] * b * up + drift];
                vertex(place.point(at), uv, 1.)
            });
            let [a, b, c, d] = corners;
            let draw = Draw {
                texture,
                mode: mode::FOG | mode::TWO_SIDED | mode::WEIGHTED,
                blend: Blend::Alpha,
                color: [red, green, blue, alpha.clamp(0., 1.)],
                ..Draw::default()
            };
            self.feed.draw_now(&[a, b, c, a, c, d], draw);
        }
    }
}
