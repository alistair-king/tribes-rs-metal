//! What the sun does in a lens: rings and spots in a line across the view.
use super::{effects::Dice, *};

/// How far the view must be turned to the sun, as the cosine of the angle.
const LEAST: f32 = 0.6;
/// How much each colour differs from what scripts say, either way.
const VARIES: f32 = 0.25;
/// Size in pixels, place along the line, and number of the picture.
const PARTS: [(f32, f32, usize); 12] = [
    (100., 0.2, 3),
    (50., 0.23, 3),
    (20., 0.27, 4),
    (200., 0.3, 2),
    (30., 0.35, 4),
    (60., 0.4, 4),
    (40., 0.5, 2),
    (20., 0.6, 3),
    (110., 0.65, 4),
    (90., 0.8, 2),
    (60., 0.9, 3),
    (150., 1., 3),
];

impl Scene {
    /// Nothing shows if something stands in front of the sun.
    pub(super) fn flares(&mut self, vm: &mut Vm<Sim>, sight: &Sight, viewer: u32) {
        let Some(sun) = vm.first_of("Sun") else {
            return;
        };
        let to_sun = unit(vm.host.floats(sun, "direction")).map(|n| -n);
        let [right, ahead, up] = matrix::transpose(sight.eye.rotation);
        let dot = |a: Vector, b: Vector| (0..3).map(|i| a[i] * b[i]).sum::<f32>();
        let facing = dot(ahead, to_sun);
        let strength = vm.host.number(sun, "lensFlareIntensity") * (facing - LEAST) / (1. - LEAST);
        if strength <= 0. || self.behind_something(vm, sight, viewer, to_sun) {
            return;
        }
        let tint: [f32; 4] = vm.host.floats(sun, "flareColor");
        let [_, _, width, height] = self.feed.view.area;
        let size = vm.host.number(sun, "lensFlareScale") * scale(height);
        // The same colours each time.
        let mut dice = Dice::default();
        for (pixels, along, picture) in PARTS {
            let color = std::array::from_fn(|i| match i {
                3 => strength.min(1.),
                i => dice.near([tint[i], tint[i] * VARIES]).clamp(0., 1.),
            });
            let way: Vector = std::array::from_fn(|i| ahead[i] + to_sun[i] * (2. * along - 1.));
            let deep = dot(way, ahead);
            if deep < 0.01 {
                continue;
            }
            let x = (1. + dot(way, right) / deep / sight.reach[0]) * width / 2.;
            let y = (1. - dot(way, up) / deep / sight.reach[1]) * height / 2.;
            let half = pixels * size / 2.;
            let name = vm.host.text_at(sun, "texture", &picture.to_string());
            // The original has none of those that it names by itself.
            let texture = self.picture(vm, &name);
            if texture == 0 {
                continue;
            }
            let corner = |[a, b]: [f32; 2]| Vertex {
                position: [x + a * half, y + b * half, 0.],
                uv: [(a + 1.) / 2., (b + 1.) / 2.],
                color: [255; 4],
                ..Vertex::default()
            };
            let [a, b, c, d] = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(corner);
            let draw = Draw {
                texture,
                mode: mode::SCREEN | mode::CLAMPED,
                blend: Blend::Additive,
                color,
                ..Draw::default()
            };
            self.feed.draw_now(&[a, b, c, a, c, d], draw);
        }
    }
    fn behind_something(
        &self,
        vm: &mut Vm<Sim>,
        sight: &Sight,
        viewer: u32,
        to_sun: Vector,
    ) -> bool {
        let from = sight.eye.position;
        let end = std::array::from_fn(|i| from[i] + to_sun[i] * sight.far);
        let own = vm.host.ship(viewer);
        vm.cast(from, end, u32::MAX, &own).is_some()
    }
}
