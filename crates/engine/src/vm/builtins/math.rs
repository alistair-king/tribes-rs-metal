//! Numbers, random values and vectors. Vectors are text such as "1 0 0".
use super::{
    super::number::{format_g, truncate},
    int, to_float, Objects, Rc, Row, Value, Vm,
};
use crate::clock;
use crate::matrix::{self, Transform};

const MODULUS: u32 = 0x7fff_ffff;
const MULTIPLIER: u64 = 16807;

fn float(args: &[Rc<str>], i: usize) -> f64 {
    to_float(&args[i])
}
fn vector(text: &str) -> [f32; 3] {
    matrix::numbers(text)
}
pub(super) fn vector_text(v: [f32; 3]) -> Value {
    matrix::print(&v).into()
}
fn each(a: &str, b: &str, combine: impl Fn(f32, f32) -> f32) -> Value {
    let (a, b) = (vector(a), vector(b));
    vector_text(std::array::from_fn(|i| combine(a[i], b[i])))
}
fn length(v: [f32; 3]) -> f32 {
    v.iter().map(|n| n * n).sum::<f32>().sqrt()
}
fn number_text(n: f32) -> Value {
    Value::from(f64::from(n)).into_text().into()
}

/// The generator in the original executable: multiply by 16807, modulo
/// 2^31 - 1.
pub fn random(state: &mut u32) -> u32 {
    *state = (u64::from(*state) * MULTIPLIER % u64::from(MODULUS)) as u32;
    *state
}
impl<H: Objects> Vm<H> {
    pub fn next_random(&mut self) -> u32 {
        random(&mut self.random)
    }
    /// Zero would repeat for ever.
    pub fn seed_random(&mut self, seed: u32) {
        self.random = (seed % MODULUS).max(1);
    }
    /// Both ends are included.
    fn random_between(&mut self, low: i32, high: i32) -> Value {
        let (low, high) = (low.min(high), low.max(high));
        let span = high.wrapping_sub(low).wrapping_add(1) as u32;
        let n = self.next_random().checked_rem(span).unwrap_or(0);
        Value::from(f64::from(low.wrapping_add(n as i32)))
    }
}

/// Only the forms scripts use: `%5.1f`, `%d` and similar, with other text.
fn format_number(n: f64, format: &str) -> String {
    let Some((before, rest)) = format.split_once('%') else {
        return format.into();
    };
    let Some(end) = rest.find(|c: char| c.is_ascii_alphabetic()) else {
        return format.into();
    };
    let (options, after) = (&rest[..end], &rest[end + 1..]);
    let (width, precision) = options.split_once('.').unwrap_or((options, "6"));
    let precision = precision.parse::<usize>().unwrap_or(0).min(20);
    let mut text = match rest.as_bytes()[end] {
        b'f' => format!("{n:.precision$}"),
        b'd' | b'i' => (truncate(n) as i32).to_string(),
        _ => format_g(n),
    };
    if width.contains('+') && n >= 0. {
        text.insert(0, '+');
    }
    let columns = width.trim_start_matches(['-', '+', ' ']);
    let size = columns.parse::<usize>().unwrap_or(0).min(64);
    let text = if width.starts_with('-') {
        format!("{text:<size$}")
    } else if columns.starts_with('0') {
        let sign = usize::from(text.starts_with(['-', '+']));
        let zeros = "0".repeat(size.saturating_sub(text.len()));
        [&text[..sign], &zeros, &text[sign..]].concat()
    } else {
        format!("{text:>size$}")
    };
    [before, &text, after].concat()
}

pub(super) fn table<H: Objects>() -> &'static [Row<H>] {
    &[
        ("mFloor", 1, 1, |_, a| {
            Value::Int(truncate(float(a, 0).floor()))
        }),
        ("mCeil", 1, 1, |_, a| {
            Value::Int(truncate(float(a, 0).ceil()))
        }),
        ("mAbs", 1, 1, |_, a| float(a, 0).abs().into()),
        ("mSqrt", 1, 1, |_, a| float(a, 0).sqrt().into()),
        ("mPow", 2, 2, |_, a| float(a, 0).powf(float(a, 1)).into()),
        ("mLog", 1, 1, |_, a| float(a, 0).ln().into()),
        ("mSin", 1, 1, |_, a| float(a, 0).sin().into()),
        ("mCos", 1, 1, |_, a| float(a, 0).cos().into()),
        ("mTan", 1, 1, |_, a| float(a, 0).tan().into()),
        ("mAsin", 1, 1, |_, a| float(a, 0).asin().into()),
        ("mAcos", 1, 1, |_, a| float(a, 0).acos().into()),
        ("mAtan", 2, 2, |_, a| float(a, 0).atan2(float(a, 1)).into()),
        ("mRadToDeg", 1, 1, |_, a| float(a, 0).to_degrees().into()),
        ("mDegToRad", 1, 1, |_, a| float(a, 0).to_radians().into()),
        ("mMod", 2, 2, |_, a| {
            Value::from(int(a, 0).checked_rem(int(a, 1)).unwrap_or(0))
        }),
        ("mFloatLength", 2, 2, |_, a| {
            // Unsigned, so a negative length also means nine digits.
            let digits = (int(a, 1) as u32).min(9) as usize;
            format!("{:.digits$}", float(a, 0)).into()
        }),
        ("mFormatFloat", 2, 2, |_, a| {
            format_number(float(a, 0), &a[1]).into()
        }),
        ("getRandom", 0, 2, |vm, a| match a.len() {
            0 => Value::from(f64::from(vm.next_random()) / 2_147_483_648.),
            1 => vm.random_between(0, int(a, 0)),
            _ => vm.random_between(int(a, 0), int(a, 1)),
        }),
        ("setRandomSeed", 0, 1, |vm, a| {
            let clock = || {
                let now = clock::SystemTime::now().duration_since(clock::UNIX_EPOCH);
                now.map_or(1, |t| t.as_millis() as u32)
            };
            let seed = if a.is_empty() {
                clock()
            } else {
                int(a, 0) as u32
            };
            vm.seed_random(seed);
            Value::default()
        }),
        ("getRandomSeed", 0, 0, |vm, _| vm.random.into()),
        ("VectorAdd", 2, 2, |_, a| each(&a[0], &a[1], |a, b| a + b)),
        ("VectorSub", 2, 2, |_, a| each(&a[0], &a[1], |a, b| a - b)),
        ("VectorScale", 2, 2, |_, a| {
            let scale = float(a, 1) as f32;
            vector_text(vector(&a[0]).map(|n| n * scale))
        }),
        ("VectorNormalize", 1, 1, |_, a| {
            let v = vector(&a[0]);
            let len = length(v);
            vector_text(if len > 0. { v.map(|n| n / len) } else { v })
        }),
        ("VectorDot", 2, 2, |_, a| {
            let (a, b) = (vector(&a[0]), vector(&a[1]));
            (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).into()
        }),
        ("VectorCross", 2, 2, |_, a| {
            let (a, b) = (vector(&a[0]), vector(&a[1]));
            vector_text([
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ])
        }),
        ("VectorDist", 2, 2, |_, a| {
            let (a, b) = (vector(&a[0]), vector(&a[1]));
            number_text(length(std::array::from_fn(|i| a[i] - b[i])))
        }),
        ("VectorLen", 1, 1, |_, a| number_text(length(vector(&a[0])))),
        ("getBoxCenter", 1, 1, |_, a| {
            let mut n = a[0].split_ascii_whitespace().map(|w| to_float(w) as f32);
            let mut corner = || std::array::from_fn::<f32, 3, _>(|_| n.next().unwrap_or(0.));
            let (low, high) = (corner(), corner());
            vector_text(std::array::from_fn(|i| (low[i] + high[i]) * 0.5))
        }),
        // This one takes degrees and keeps the axis as written.
        ("MatrixCreate", 2, 2, |_, a| {
            let [x, y, z, angle] = matrix::numbers(&a[1]);
            let [px, py, pz] = vector(&a[0]);
            matrix::print(&[px, py, pz, x, y, z, angle.to_radians()]).into()
        }),
        ("MatrixCreateFromEuler", 1, 1, |_, a| {
            let place = Transform {
                position: [0.; 3],
                rotation: matrix::from_euler(vector(&a[0])),
            };
            place.to_string().into()
        }),
        ("MatrixMultiply", 2, 2, |_, a| {
            let (outer, inner) = (Transform::parse(&a[0]), Transform::parse(&a[1]));
            outer.then(inner).to_string().into()
        }),
        ("MatrixMulVector", 2, 2, |_, a| {
            let turn = Transform::parse(&a[0]).rotation;
            vector_text(matrix::apply(turn, vector(&a[1])))
        }),
        ("MatrixMulPoint", 2, 2, |_, a| {
            vector_text(Transform::parse(&a[0]).point(vector(&a[1])))
        }),
        // Right, forward and up after turning about an axis.
        ("VectorOrthoBasis", 1, 1, |_, a| {
            let [x, y, z, angle] = matrix::numbers(&a[0]);
            let sides = matrix::transpose(matrix::rotation([x, y, z], angle));
            matrix::print(sides.as_flattened()).into()
        }),
    ]
}
