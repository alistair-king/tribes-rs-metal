//! Typed field values. Scripts read and write text, and each kind converts it
//! the way the original executable does, so rounding and defaults match.
use crate::engine::vm::number::{format_g, to_float, to_int};
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Int,
    Ints,
    Int2,
    Int4,
    Bool,
    Float,
    Float3,
    /// Prints six decimals, unlike other vectors.
    Fixed2,
    Color,
    Color8,
    /// Axis and degrees. Scripts read back the normalised form.
    Rotation,
    /// A trigger volume: a corner and three edges.
    Box,
    Text,
    Enum,
    /// Another object, which scripts see by name.
    Object,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    Text(Rc<str>),
    Ints(Vec<i32>),
    Floats(Vec<f32>),
    Object(u32),
}

impl Kind {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "int" => Self::Int,
            "ints" => Self::Ints,
            "int2" => Self::Int2,
            "int4" => Self::Int4,
            "bool" => Self::Bool,
            "float" => Self::Float,
            "float3" => Self::Float3,
            "fixed2" => Self::Fixed2,
            "color" => Self::Color,
            "color8" => Self::Color8,
            "rotation" => Self::Rotation,
            "box" => Self::Box,
            "text" => Self::Text,
            "enum" => Self::Enum,
            "object" => Self::Object,
            _ => return None,
        })
    }

    /// Convert text. `words` are the values an enum accepts. Object fields
    /// need the object store, so the caller resolves those.
    pub fn parse(self, text: &str, words: &[Rc<str>]) -> Data {
        match self {
            Self::Text | Self::Object => Data::Text(text.into()),
            Self::Enum => {
                let word = words.iter().find(|w| w.eq_ignore_ascii_case(text));
                Data::Text(word.or(words.first()).cloned().unwrap_or_default())
            }
            Self::Int => Data::Ints(vec![to_int(text) as i32]),
            Self::Bool => {
                let on = text.eq_ignore_ascii_case("true") || to_float(text) != 0.;
                Data::Ints(vec![i32::from(on)])
            }
            Self::Ints => Data::Ints(ints(text, usize::MAX)),
            Self::Int2 => Data::Ints(padded(ints(text, 2), &[0; 2])),
            Self::Int4 => Data::Ints(padded(ints(text, 4), &[0; 4])),
            Self::Color8 => {
                let bytes = ints(text, 4).into_iter().map(|n| n & 255).collect();
                Data::Ints(padded(bytes, &[0, 0, 0, 255]))
            }
            Self::Float => Data::Floats(vec![to_float(text) as f32]),
            Self::Float3 => Data::Floats(padded(floats(text, 3), &[0.; 3])),
            Self::Fixed2 => Data::Floats(padded(floats(text, 2), &[0.; 2])),
            Self::Color => Data::Floats(padded(floats(text, 4), &[0., 0., 0., 1.])),
            Self::Box => Data::Floats(padded(floats(text, 12), &[0.; 12])),
            Self::Rotation => {
                let [x, y, z, angle] = padded(floats(text, 4), &[0.; 4])[..] else {
                    unreachable!("four values were requested")
                };
                Data::Floats(normal_rotation([x, y, z], angle).to_vec())
            }
        }
    }
    pub fn print(self, data: &Data) -> Rc<str> {
        let join = |values: Vec<String>| values.join(" ").into();
        match (self, data) {
            (_, Data::Text(text)) => text.clone(),
            (_, Data::Ints(n)) => join(n.iter().map(i32::to_string).collect()),
            (_, Data::Object(id)) => id.to_string().into(),
            (Self::Color | Self::Fixed2, Data::Floats(n)) => {
                join(n.iter().map(|n| format!("{n:.6}")).collect())
            }
            (Self::Box, Data::Floats(n)) => join(n.iter().map(|n| format!("{n:.7}")).collect()),
            (_, Data::Floats(n)) => join(n.iter().map(|n| format_g(f64::from(*n))).collect()),
        }
    }
}

/// Fill what the text left out.
fn padded<T: Copy>(mut values: Vec<T>, rest: &[T]) -> Vec<T> {
    values.extend(rest.iter().skip(values.len()));
    values
}
/// Read numbers until a word is not entirely one. A word that only starts as a
/// number still counts, then reading stops, as with C's `scanf`.
fn ints(text: &str, limit: usize) -> Vec<i32> {
    let mut found = Vec::new();
    for word in text.split_ascii_whitespace().take(limit) {
        let sign = usize::from(word.starts_with(['-', '+']));
        let digits = word[sign..].bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            break;
        }
        found.push(to_int(word) as i32);
        if sign + digits < word.len() {
            break;
        }
    }
    found
}
fn floats(text: &str, limit: usize) -> Vec<f32> {
    let number = |word: &str| word.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c));
    text.split_ascii_whitespace()
        .take(limit)
        .take_while(|word| number(word))
        .map(|word| to_float(word) as f32)
        .collect()
}

/// The original keeps a matrix, so an axis that is not a unit vector changes
/// the angle too. Go through the same steps to get the same numbers.
fn normal_rotation(axis: [f32; 3], degrees: f32) -> [f32; 4] {
    let half = degrees.to_radians() / 2.;
    let [x, y, z] = axis.map(|n| n * half.sin());
    let w = half.cos();
    let m = [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - z * w),
            2. * (x * z + y * w),
        ],
        [
            2. * (x * y + z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z - x * w),
        ],
        [
            2. * (x * z - y * w),
            2. * (y * z + x * w),
            1. - 2. * (x * x + y * y),
        ],
    ];
    let trace = m[0][0] + m[1][1] + m[2][2];
    let (w, [x, y, z]) = if trace > 0. {
        let s = (trace + 1.).sqrt();
        let by = 0.5 / s;
        let part = |a: usize, b: usize| (m[a][b] - m[b][a]) * by;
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
        ((m[k][j] - m[j][k]) * by, q)
    };
    let length = (x * x + y * y + z * z).sqrt();
    if length < 1e-6 {
        return [1., 0., 0., 0.];
    }
    let angle = (2. * w.clamp(-1., 1.).acos()).to_degrees();
    [x / length, y / length, z / length, angle]
}
