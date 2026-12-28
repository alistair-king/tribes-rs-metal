//! What a camera sees.
use crate::{
    draw::View,
    matrix::{self, Transform, Vector},
};

pub const NEAR: f32 = 0.05;
/// The sky has no size, so nothing may clip it.
pub const FAR: f32 = 10_000.;

/// The camera of one picture.
#[derive(Clone, Copy)]
pub struct Sight {
    pub eye: Transform,
    /// Half the width and height of the view one metre ahead.
    pub reach: [f32; 2],
    /// Pixels that one metre covers one metre ahead.
    pub pixels: f32,
    pub far: f32,
}
impl Sight {
    /// How far ahead a ball is, or nothing if it is out of view.
    pub fn see(&self, center: Vector, radius: f32) -> Option<f32> {
        let from = self.eye.position;
        let away = std::array::from_fn(|i| center[i] - from[i]);
        let [x, y, z] = matrix::apply(matrix::transpose(self.eye.rotation), away);
        let outside =
            |side: f32, reach: f32| (side.abs() - y * reach) / (1. + reach * reach).sqrt() > radius;
        let hidden = y < -radius
            || y > self.far + radius
            || outside(x, self.reach[0])
            || outside(z, self.reach[1]);
        (!hidden).then(|| y.max(NEAR))
    }
    /// Point the open view. `wide` is half of what it shows from left to right,
    /// one metre ahead.
    pub fn aim(view: &mut View, eye: Transform, wide: f32, near: f32, far: f32) -> Sight {
        let [_, _, width, height] = view.area;
        let reach = [wide, wide * height / width.max(1.)];
        let [x, y, z] = matrix::transpose(eye.rotation);
        let place = |axis: Vector| -(0..3).map(|i| axis[i] * eye.position[i]).sum::<f32>();
        let deep = FAR / (FAR - near);
        let rows = [
            [x.map(|n| n / reach[0]), [place(x) / reach[0], 0., 0.]],
            [z.map(|n| n / reach[1]), [place(z) / reach[1], 0., 0.]],
            [y.map(|n| n * deep), [(place(y) - near) * deep, 0., 0.]],
            [y, [place(y), 0., 0.]],
        ];
        view.camera = std::array::from_fn(|column| {
            rows.map(|[axis, [offset, ..]]| axis.get(column).copied().unwrap_or(offset))
        });
        let [ex, ey, ez] = eye.position;
        view.eye = [ex, ey, ez, 0.];
        view.sun[3] = far;
        Sight {
            eye,
            reach,
            pixels: width * 0.5 / wide,
            far,
        }
    }
}
