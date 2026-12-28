//! Tokens, following the flex rules in Torque's CMDscan.l.
use super::Language;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Token {
    Word(Rc<str>),
    /// Lower case, including the leading `$` or `%`.
    Variable(Rc<str>),
    Text(Rc<str>),
    /// Single quotes create a network tag.
    Tag(Rc<str>),
    Int(u32),
    Float(f64),
    Symbol(&'static str),
    End,
}

/// Longest first, so that `<<=` is not read as `<<` and `=`.
const SYMBOLS: [&str; 48] = [
    "!$=", "<<=", ">>=", "==", "!=", ">=", "<=", "&&", "||", "::", "--", "++", "$=", "<<", ">>",
    "+=", "-=", "*=", "/=", "%=", "&=", "^=", "|=", "?", "[", "]", "(", ")", "+", "-", "*", "/",
    "<", ">", "|", ".", "!", ":", ";", "{", "}", ",", "&", "%", "^", "~", "=", "@",
];

/// Return each token with its line number.
pub(super) fn tokens(source: &str, language: Language) -> Result<Vec<(Token, u32)>, String> {
    let older = language == Language::First;
    let mut out: Vec<(Token, u32)> = Vec::new();
    let mut rest = source;
    let mut line = 1;
    loop {
        let trimmed = rest.trim_start_matches([' ', '\t', '\x0b', '\x0c', '\r', '\n']);
        line += newlines(&rest[..rest.len() - trimmed.len()]);
        rest = trimmed;
        let b = rest.as_bytes();
        let Some(&first) = b.first() else {
            out.push((Token::End, line));
            return Ok(out);
        };
        let error = |what: &str| Err(format!("line {line}: {what}"));
        if rest.starts_with("//") || (older && rest.starts_with('#')) {
            rest = &rest[rest.find(['\r', '\n']).unwrap_or(rest.len())..];
            continue;
        }
        if rest.starts_with("/*") {
            let Some(end) = rest[2..].find("*/") else {
                return error("unexpected end of file found in comment");
            };
            line += newlines(&rest[..end + 4]);
            rest = &rest[end + 4..];
            continue;
        }
        let (token, len) = match first {
            b'"' | b'\'' => {
                let Some(end) = string_end(b) else {
                    return error("unterminated string");
                };
                let Some(text) = unescape(&rest[1..end]) else {
                    return error("invalid escape in string");
                };
                let kind = if first == b'"' {
                    Token::Text
                } else {
                    Token::Tag
                };
                (kind(text.into()), end + 1)
            }
            b'0'..=b'9' => number(rest),
            // A field access such as %a.5 is not a number.
            b'.' if b.get(1).is_some_and(u8::is_ascii_digit)
                && !matches!(out.last(), Some((Token::Word(_) | Token::Variable(_), _))) =>
            {
                number(rest)
            }
            b'$' | b'%' if b.get(1).is_some_and(|&c| starts_word(c)) => {
                let end = 1 + count(&b[1..], |c| in_word(c) || c == b':');
                let mut name = &rest[..end];
                if !older {
                    name = name.trim_end_matches(':');
                }
                (
                    Token::Variable(name.to_ascii_lowercase().into()),
                    name.len(),
                )
            }
            // There, `::` is a part of the name like any letter.
            c if older && starts_word(c) => {
                let end = count(b, |c| in_word(c) || c == b':');
                (Token::Word(rest[..end].into()), end)
            }
            c if starts_word(c) => {
                let mut end = count(b, in_word);
                if rest[..end].eq_ignore_ascii_case("switch") && b.get(end) == Some(&b'$') {
                    end += 1;
                }
                (Token::Word(rest[..end].into()), end)
            }
            b'$' if older && b.get(1) == Some(&b'+') => (Token::Symbol("@"), 2),
            _ => match SYMBOLS.iter().find(|s| rest.starts_with(**s)) {
                Some(symbol) => (Token::Symbol(symbol), symbol.len()),
                None => return error("illegal character"),
            },
        };
        out.push((token, line));
        rest = &rest[len..];
    }
}

fn newlines(text: &str) -> u32 {
    text.bytes().filter(|&b| b == b'\n').count() as u32
}
fn count(bytes: &[u8], accept: impl Fn(u8) -> bool) -> usize {
    bytes.iter().take_while(|&&b| accept(b)).count()
}
fn starts_word(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}
fn in_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}
fn string_end(b: &[u8]) -> Option<usize> {
    let mut i = 1;
    loop {
        match *b.get(i)? {
            b'\r' | b'\n' => return None,
            b'\\' if !matches!(b.get(i + 1)?, b'\r' | b'\n') => i += 2,
            c if c == b[0] => return Some(i),
            _ => i += 1,
        }
    }
}
fn number(text: &str) -> (Token, usize) {
    let b = text.as_bytes();
    if text.starts_with("0x") || text.starts_with("0X") {
        let digits = count(&b[2..], |c| c.is_ascii_hexdigit());
        if digits > 0 {
            let value = b[2..2 + digits]
                .iter()
                .fold(0u32, |n, &c| (n << 4) | (c as char).to_digit(16).unwrap());
            return (Token::Int(value), 2 + digits);
        }
    }
    let digit = |c: u8| c.is_ascii_digit();
    let whole = count(b, digit);
    let mut end = whole;
    if b.get(end) == Some(&b'.') && b.get(end + 1).is_some_and(|&c| digit(c)) {
        end += 1 + count(&b[end + 1..], digit);
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(end + 1), Some(b'+' | b'-')));
        let digits = count(&b[(end + 1 + sign).min(b.len())..], digit);
        if digits > 0 {
            end += 1 + sign + digits;
        }
    }
    if end > whole {
        return (Token::Float(text[..end].parse().unwrap()), end);
    }
    let value = b[..whole].iter().fold(0u32, |n, &c| {
        n.wrapping_mul(10).wrapping_add(u32::from(c - b'0'))
    });
    (Token::Int(value), whole)
}

/// Control characters written as `\c0` to `\c9`, skipping tab and newlines.
const COLOURS: [char; 10] = [
    '\x01', '\x02', '\x03', '\x04', '\x05', '\x06', '\x07', '\x0b', '\x0c', '\x0e',
];

/// Torque's collapseEscape. `None` if a `\x` or `\c` code is invalid.
pub(super) fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('x') => {
                let high = chars.next()?.to_digit(16)?;
                out.push(char::from((high * 16 + chars.next()?.to_digit(16)?) as u8));
            }
            Some('c') => {
                let code = match chars.next()? {
                    'r' => '\x0f',
                    'p' => '\x10',
                    'o' => '\x11',
                    digit => COLOURS[digit.to_digit(10)? as usize],
                };
                // A leading 1 would make the text look like a network tag.
                if code == '\x01' && out.is_empty() {
                    out.push('\x02');
                }
                out.push(code);
            }
            Some(c) => out.push(c),
            None => out.push('\\'),
        }
    }
    Some(out)
}

/// Torque's expandEscape, used by `export`.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' | '\\' | '\'' => out.extend(['\\', c]),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\x0f' => out.push_str("\\cr"),
            '\x10' => out.push_str("\\cp"),
            '\x11' => out.push_str("\\co"),
            c => match COLOURS.iter().position(|&code| code == c) {
                Some(i) => out.push_str(&format!("\\c{i}")),
                None if c < ' ' => out.push_str(&format!("\\x{:02X}", c as u32)),
                None => out.push(c),
            },
        }
    }
    out
}
