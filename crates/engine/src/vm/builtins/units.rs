//! Words, tab-separated fields and newline-separated records. Ported from
//! Torque's stringUnit.cc, including how it treats trailing separators.
use super::{index, Value};
use std::rc::Rc;

/// Byte range of one unit.
fn find(text: &str, index: usize, set: &str) -> Option<(usize, usize)> {
    let mut start = 0;
    for _ in 0..index {
        start += text[start..].find(|c| set.contains(c))? + 1;
    }
    let len = text[start..].find(|c| set.contains(c));
    Some((start, len.map_or(text.len(), |len| start + len)))
}
pub(super) fn get<'a>(text: &'a str, index: usize, set: &str) -> &'a str {
    find(text, index, set).map_or("", |(start, end)| &text[start..end])
}
/// Arguments are the text, the first unit and optionally the last one.
pub(super) fn range(args: &[Rc<str>], set: &str) -> Value {
    let first = index(args, 1);
    // Torque uses a large number here so that it reaches the end.
    let last = if args.len() > 2 {
        index(args, 2)
    } else {
        usize::MAX
    };
    let Some((start, _)) = find(&args[0], first, set).filter(|_| first <= last) else {
        return Value::default();
    };
    let end = find(&args[0], last, set).map_or(args[0].len(), |(_, end)| end);
    let text = &args[0][start..end];
    text.into()
}
/// A trailing separator does not start another unit.
pub(super) fn count(text: &str, set: &str) -> i32 {
    let separators = text.chars().filter(|&c| set.contains(c)).count();
    let ends_in_unit = text.chars().last().is_some_and(|c| !set.contains(c));
    (separators + usize::from(ends_in_unit)) as i32
}
/// Arguments are the text, the unit and its new value. Missing units before it
/// are added.
pub(super) fn set(args: &[Rc<str>], set: &str) -> String {
    /// Stops a script typo from filling memory.
    const LARGEST: usize = 65536;
    let (text, i) = (&*args[0], index(args, 1));
    if let Some((start, end)) = find(text, i, set) {
        return [&text[..start], &args[2], &text[end..]].concat();
    }
    if i > LARGEST {
        return text.into();
    }
    let present = text.chars().filter(|&c| set.contains(c)).count();
    let padding = set[..1].repeat(i - present);
    [text, &padding, &args[2]].concat()
}
pub(super) fn remove(text: &str, index: usize, set: &str) -> String {
    let Some((start, end)) = find(text, index, set) else {
        return text.into();
    };
    if end == text.len() {
        return text[..start.saturating_sub(1)].into();
    }
    [&text[..start], &text[end + 1..]].concat()
}
