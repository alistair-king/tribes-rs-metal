//! What goes to the graphics card and the speakers.
use super::matrix::Transform;

pub use tribes_frame::*;

/// The matrix for a place and a size along each axis.
pub fn place(at: Transform, scale: [f32; 3]) -> [[f32; 4]; 3] {
    std::array::from_fn(|i| {
        let [x, y, z] = at.rotation[i];
        [x * scale[0], y * scale[1], z * scale[2], at.position[i]]
    })
}
