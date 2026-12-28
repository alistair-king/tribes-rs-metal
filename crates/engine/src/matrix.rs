//! Positions with a rotation, as scripts write them: `x y z`, an axis and an
//! angle in radians. A positive angle turns clockwise seen from the axis tip.
use super::vm::number::{format_g, to_float};

pub type Vector = [f32; 3];
/// Rows that are multiplied with a column vector.
pub type Rotation = [Vector; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub position: Vector,
    pub rotation: Rotation,
}

pub const IDENTITY: Rotation = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

/// The original does not normalise the axis first, so neither does this.
pub fn rotation(axis: Vector, radians: f32) -> Rotation {
    let (sin, w) = (radians / 2.).sin_cos();
    let [x, y, z] = axis.map(|n| n * sin);
    turn([x, y, z, w])
}
/// From a quaternion of any length.
pub fn from_quaternion(q: [f32; 4]) -> Rotation {
    let length = q.iter().map(|n| n * n).sum::<f32>().sqrt();
    if length < 1e-6 {
        return IDENTITY;
    }
    turn(q.map(|n| n / length))
}
fn turn([x, y, z, w]: [f32; 4]) -> Rotation {
    [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y + z * w),
            2. * (x * z - y * w),
        ],
        [
            2. * (x * y - z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z + x * w),
        ],
        [
            2. * (x * z + y * w),
            2. * (y * z - x * w),
            1. - 2. * (x * x + y * y),
        ],
    ]
}
/// The other way round, as X, Y, Z and W.
pub fn quaternion(m: Rotation) -> [f32; 4] {
    let [x, y, z, angle] = axis_angle(m);
    let (sin, cos) = (angle * 0.5).sin_cos();
    [x * sin, y * sin, z * sin, cos]
}
/// Turn about Y, then X, then Z. These angles run the other way.
pub fn from_euler([x, y, z]: Vector) -> Rotation {
    let turn = |axis, angle: f32| rotation(axis, -angle);
    let tilt = multiply(turn([1., 0., 0.], x), turn([0., 1., 0.], y));
    multiply(turn([0., 0., 1.], z), tilt)
}
/// A unit axis and an angle in radians.
pub fn axis_angle(m: Rotation) -> [f32; 4] {
    let trace = m[0][0] + m[1][1] + m[2][2];
    let (w, [x, y, z]) = if trace > 0. {
        let s = (trace + 1.).sqrt();
        let by = 0.5 / s;
        let part = |a: usize, b: usize| (m[b][a] - m[a][b]) * by;
        (s * 0.5, [part(2, 1), part(0, 2), part(1, 0)])
    } else {
        // Half a turn or close to it: start from the largest diagonal.
        let i = (0..3).max_by(|&a, &b| m[a][a].total_cmp(&m[b][b])).unwrap();
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let s = (m[i][i] - m[j][j] - m[k][k] + 1.).sqrt();
        let by = 0.5 / s;
        let mut q = [0.; 3];
        q[i] = s * 0.5;
        q[j] = (m[i][j] + m[j][i]) * by;
        q[k] = (m[i][k] + m[k][i]) * by;
        ((m[j][k] - m[k][j]) * by, q)
    };
    let length = (x * x + y * y + z * z).sqrt();
    if length < 1e-6 {
        return [1., 0., 0., 0.];
    }
    let angle = 2. * w.clamp(-1., 1.).acos();
    [x / length, y / length, z / length, angle]
}
pub fn multiply(a: Rotation, b: Rotation) -> Rotation {
    a.map(|row| std::array::from_fn(|j| (0..3).map(|k| row[k] * b[k][j]).sum()))
}
pub fn apply(m: Rotation, v: Vector) -> Vector {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}
pub fn transpose(m: Rotation) -> Rotation {
    std::array::from_fn(|i| std::array::from_fn(|j| m[j][i]))
}
pub fn add(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| a[i] + b[i])
}

/// Numbers from text. What is missing is 0.
pub fn numbers<const N: usize>(text: &str) -> [f32; N] {
    let mut words = text.split_ascii_whitespace().map(|w| to_float(w) as f32);
    std::array::from_fn(|_| words.next().unwrap_or(0.))
}
pub fn print(numbers: &[f32]) -> String {
    let words: Vec<_> = numbers.iter().map(|n| format_g((*n).into())).collect();
    words.join(" ")
}

impl Transform {
    pub fn parse(text: &str) -> Self {
        let [px, py, pz, x, y, z, angle] = numbers(text);
        Self {
            position: [px, py, pz],
            rotation: rotation([x, y, z], angle),
        }
    }
    /// A place inside another one.
    pub fn then(self, inner: Self) -> Self {
        Self {
            position: self.point(inner.position),
            rotation: multiply(self.rotation, inner.rotation),
        }
    }
    pub fn inverse(self) -> Self {
        let rotation = transpose(self.rotation);
        let position = apply(rotation, self.position).map(|n| -n);
        Self { position, rotation }
    }
    pub fn point(&self, p: Vector) -> Vector {
        add(apply(self.rotation, p), self.position)
    }
    /// The box around a box in this place, from its lowest to its highest
    /// corner.
    pub fn around(&self, own: [Vector; 2]) -> [Vector; 2] {
        let mut bounds = [[f32::MAX; 3], [f32::MIN; 3]];
        for i in 0..8 {
            let corner = self.point(std::array::from_fn(|axis| own[i >> axis & 1][axis]));
            for axis in 0..3 {
                bounds[0][axis] = bounds[0][axis].min(corner[axis]);
                bounds[1][axis] = bounds[1][axis].max(corner[axis]);
            }
        }
        bounds
    }
}
impl std::fmt::Display for Transform {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let ([x, y, z], [ax, ay, az, angle]) = (self.position, axis_angle(self.rotation));
        f.write_str(&print(&[x, y, z, ax, ay, az, angle]))
    }
}
/// Between two places. Turns are small, so mixing the axes is enough.
pub fn blend(a: Transform, b: Transform, part: f32) -> Transform {
    let far = (0..3).map(|i| (a.position[i] - b.position[i]).powi(2));
    // Something that far away jumped there.
    if far.sum::<f32>() > 400. {
        return b;
    }
    let mix = |a: Vector, b: Vector| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part);
    // Columns are the axes.
    let (from, to) = (transpose(a.rotation), transpose(b.rotation));
    let y = unit(mix(from[1], to[1]));
    let x = unit(cross(y, mix(from[2], to[2])));
    Transform {
        position: mix(a.position, b.position),
        rotation: transpose([x, y, cross(x, y)]),
    }
}
pub fn cross([a, b, c]: Vector, [x, y, z]: Vector) -> Vector {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}
pub fn unit(v: Vector) -> Vector {
    let length = v.iter().map(|n| n * n).sum::<f32>().sqrt();
    v.map(|n| n / length.max(1e-6))
}
