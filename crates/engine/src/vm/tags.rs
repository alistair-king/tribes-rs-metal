//! Tagged strings. The network sends a short number in place of repeated
//! text, and scripts write them with single quotes.
use std::{collections::HashMap, rc::Rc};

/// First character of a tag, followed by its number.
const MARK: char = '\x01';

#[derive(Default)]
pub(super) struct Tags {
    text: Vec<Rc<str>>,
    ids: HashMap<Rc<str>, usize>,
}
impl Tags {
    pub(super) fn add(&mut self, text: &str) -> Rc<str> {
        // Tagging a tag returns it unchanged.
        if text.starts_with(MARK) {
            return text.into();
        }
        let next = self.text.len();
        let id = *self.ids.entry(text.into()).or_insert(next);
        if id == next {
            self.text.push(text.into());
        }
        format!("{MARK}{}", id + 1).into()
    }
    pub(super) fn len(&self) -> usize {
        self.text.len()
    }
    /// The text for a tag, or for its number without the mark.
    pub(super) fn get(&self, tag: &str) -> Rc<str> {
        let id = super::number::to_int(tag.trim_start_matches(MARK)) as usize;
        let text = id.checked_sub(1).and_then(|i| self.text.get(i));
        text.cloned().unwrap_or_else(|| "".into())
    }
    /// Text after a tag number, used when both are sent together.
    pub(super) fn after(text: &str) -> &str {
        match text.strip_prefix(MARK) {
            Some(rest) => rest.split_once(' ').map_or("", |(_, rest)| rest),
            None => text,
        }
    }
    /// The number part of a tag.
    pub(super) fn number(text: &str) -> &str {
        match text.strip_prefix(MARK) {
            Some(rest) => rest.split(' ').next().unwrap(),
            None => "",
        }
    }
    pub(super) fn expand(&self, tag: &str, args: &[Rc<str>]) -> Option<String> {
        // Text that arrived earlier already has its words. Only the number
        // counts, as in the original.
        let number = tag.starts_with(MARK).then(|| Self::number(tag))?;
        let args: Vec<_> = args.iter().map(|arg| Self::after(arg).into()).collect();
        Some(format!("{MARK}{number} {}", self.build(number, &args)))
    }
    /// Replace `%1` to `%9`.
    pub(super) fn build(&self, tag: &str, args: &[Rc<str>]) -> String {
        let format = self.get(tag);
        let mut out = String::new();
        let mut chars = format.chars().peekable();
        while let Some(c) = chars.next() {
            let digit = chars.peek().and_then(|c| c.to_digit(10)).unwrap_or(0) as usize;
            if c == '%' && digit > 0 {
                chars.next();
                out.push_str(args.get(digit - 1).map_or("", |s| s));
            } else {
                out.push(c);
            }
        }
        out
    }
}
