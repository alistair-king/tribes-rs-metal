//! Text and number conversion with the C library behaviour scripts rely on.

/// The leading number in a string, or 0.
pub(crate) fn to_float(text: &str) -> f64 {
    let text = text.trim_start();
    let b = text.as_bytes();
    let digits = |from: usize| {
        let rest = b.get(from..).unwrap_or(&[]);
        rest.iter().take_while(|c| c.is_ascii_digit()).count()
    };
    let sign = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let whole = digits(sign);
    let mut end = sign + whole;
    let mut decimals = 0;
    if b.get(end) == Some(&b'.') {
        decimals = digits(end + 1);
        end += 1 + decimals;
    }
    if whole + decimals == 0 {
        return 0.;
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(end + 1), Some(b'+' | b'-')));
        let exponent = digits(end + 1 + sign);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    text[..end].parse().unwrap_or(0.)
}

/// The leading integer in a string, or 0. Large values wrap to 32 bits.
pub(crate) fn to_int(text: &str) -> u32 {
    let text = text.trim_start();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let value = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0u32, |n, c| {
            n.wrapping_mul(10).wrapping_add(u32::from(c - b'0'))
        });
    if text.starts_with('-') {
        value.wrapping_neg()
    } else {
        value
    }
}

/// Truncate as Tribes 2 does, keeping the low 32 bits.
pub(crate) fn truncate(n: f64) -> u32 {
    n as i64 as u32
}

/// C's `%g`: six significant digits. Tribes 2 formats every number with this,
/// so a script sees 1234567.5 as `1.23457e+06`.
pub(crate) fn format_g(n: f64) -> String {
    if n.is_nan() {
        return "nan".into();
    }
    if n.is_infinite() {
        return if n > 0. { "inf" } else { "-inf" }.into();
    }
    if n == 0. {
        return if n.is_sign_negative() { "-0" } else { "0" }.into();
    }
    let scientific = format!("{n:.5e}");
    let (digits, exponent) = scientific.split_once('e').unwrap();
    let exponent: i32 = exponent.parse().unwrap();
    let trim = |s: &str| {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            s.to_owned()
        }
    };
    if (-4..6).contains(&exponent) {
        return trim(&format!("{n:.*}", (5 - exponent) as usize));
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{}e{sign}{:02}", trim(digits), exponent.abs())
}
