//! Shared TorqueScript lexer and constant evaluator. Survey indexes files
//! independently. Definitions loads a limited set in base-game script order.
use std::collections::{BTreeMap, BTreeSet};

pub(crate) mod cluster;
pub mod controls;
pub mod ctf;
pub(crate) mod events;
pub(crate) mod function;
pub mod hunters;
pub mod inventory;
mod load;
pub(crate) mod mission;
mod packages;
pub(crate) mod runtime;
pub(crate) mod scroll;
pub mod tr2;
pub use load::Definitions;

/// Torque reports a failing callback and carries on with the frame. Keep the
/// first error so the caller can report it once the remaining work is done.
#[derive(Default)]
pub(crate) struct Faults(Option<String>);
impl Faults {
    pub fn note<T>(&mut self, result: Result<T, String>) -> Option<T> {
        result
            .map_err(|error| self.0.get_or_insert(error).len())
            .ok()
    }
    pub fn finish(self) -> Result<(), String> {
        self.0.map_or(Ok(()), Err)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Text(String),
    Symbol(String),
    Unresolved(String),
}

#[derive(Debug)]
pub struct Block {
    pub file: String,
    pub class: String,
    pub parent: Option<String>,
    pub fields: BTreeMap<String, Value>,
}

#[derive(Default)]
pub struct Survey {
    pub files: usize,
    pub blocks: BTreeMap<String, Vec<Block>>,
    pub functions: BTreeSet<String>,
    /// Counts declarations, including overrides in inactive packages.
    /// Syntax acceptance alone says nothing about native binding coverage.
    pub parsed_bodies: usize,
    pub body_errors: Vec<(String, String, String)>,
    pub calls: BTreeMap<String, usize>,
    pub globals: BTreeSet<String>,
    pub packages: BTreeSet<String>,
    pub dependencies: BTreeMap<String, Vec<String>>,
}

// Preserve single-byte source text, including non-UTF8 comments. Quoted
// strings stay intact so that embedded script snippets never become code.
pub(crate) fn lex(mut s: &str) -> Result<Vec<&str>, String> {
    let mut tokens = Vec::new();
    while !s.is_empty() {
        s = s.trim_start();
        if s.is_empty() {
            break;
        }
        if s.starts_with("//") {
            s = s.split_once(['\r', '\n']).map_or("", |(_, rest)| rest);
            continue;
        }
        if let Some(comment) = s.strip_prefix("/*") {
            s = comment.split_once("*/").ok_or("unterminated comment")?.1;
            continue;
        }
        let c = s.as_bytes()[0];
        let n = if matches!(c, b'"' | b'\'') {
            let mut chars = s.char_indices().skip(1);
            loop {
                let (i, ch) = chars.next().ok_or("unterminated string")?;
                if ch == c as char {
                    break i + 1;
                }
                if ch == '\\' {
                    chars.next();
                }
            }
        } else if c.is_ascii_digit()
            || (c == b'.' && s.as_bytes().get(1).is_some_and(u8::is_ascii_digit))
        {
            let mut i = 0;
            let b = s.as_bytes();
            if s.starts_with("0x") || s.starts_with("0X") {
                i = 2;
                while b.get(i).is_some_and(u8::is_ascii_hexdigit) {
                    i += 1
                }
            } else {
                while b.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1
                }
                if b.get(i) == Some(&b'.') {
                    i += 1;
                    while b.get(i).is_some_and(u8::is_ascii_digit) {
                        i += 1
                    }
                }
                if matches!(b.get(i), Some(b'e' | b'E')) {
                    i += 1;
                    if matches!(b.get(i), Some(b'+' | b'-')) {
                        i += 1
                    }
                    while b.get(i).is_some_and(u8::is_ascii_digit) {
                        i += 1
                    }
                }
            }
            i
        } else if ident(s) || (matches!(c, b'$' | b'%') && ident(&s[1..])) {
            let mut i = 1;
            while i < s.len() {
                if s.as_bytes()[i].is_ascii_alphanumeric() || s.as_bytes()[i] == b'_' {
                    i += 1;
                } else if s[i..].starts_with("::") && ident(&s[i + 2..]) {
                    i += 2;
                } else {
                    break;
                }
            }
            i
        } else {
            s.chars().next().unwrap().len_utf8()
        };
        tokens.push(&s[..n]);
        s = &s[n..];
    }
    Ok(tokens)
}

fn ident(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
}

fn number(
    tokens: &mut &[&str],
    min: u8,
    depth: u8,
    globals: &BTreeMap<String, Value>,
) -> Option<f64> {
    if depth > 48 {
        return None;
    }
    let (first, rest) = tokens.split_first()?;
    *tokens = rest;
    let mut left = match *first {
        "(" => {
            let n = number(tokens, 0, depth + 1, globals)?;
            *tokens = tokens.strip_prefix(&[")"])?;
            n
        }
        "-" => -number(tokens, 3, depth + 1, globals)?,
        "+" => number(tokens, 3, depth + 1, globals)?,
        literal if literal.starts_with("0x") || literal.starts_with("0X") => {
            u32::from_str_radix(&literal[2..], 16).ok()? as f64
        }
        key if key.starts_with(['$', '%']) => match globals.get(&key.to_ascii_lowercase())? {
            Value::Number(n) => *n,
            _ => return None,
        },
        literal if !ident(literal) => literal.parse().ok()?,
        _ => return None,
    };
    while let Some((&op, rest)) = tokens.split_first() {
        let prec = match op {
            "+" | "-" => 1,
            "*" | "/" => 2,
            _ => break,
        };
        if prec < min {
            break;
        }
        *tokens = rest;
        let right = number(tokens, prec + 1, depth + 1, globals)?;
        left = match op {
            "+" => left + right,
            "-" => left - right,
            "*" => left * right,
            _ => left / right,
        };
    }
    left.is_finite().then_some(left)
}

pub(crate) fn evaluate(tokens: &[&str], globals: &BTreeMap<String, Value>) -> Value {
    // Arithmetic binds before concatenation. Quoted @ signs remain inside
    // a single token. Keep unsupported expressions unresolved as a whole.
    if tokens.contains(&"@") {
        let mut text = String::new();
        for part in tokens.split(|&t| t == "@") {
            match scalar(part, globals) {
                Value::Number(n) => text.push_str(&n.to_string()),
                Value::Text(s) | Value::Symbol(s) => text.push_str(&s),
                Value::Unresolved(_) => return Value::Unresolved(tokens.join(" ")),
            }
            if text.len() > 65536 {
                return Value::Unresolved(tokens.join(" "));
            }
        }
        return Value::Text(text);
    }
    scalar(tokens, globals)
}

fn scalar(tokens: &[&str], globals: &BTreeMap<String, Value>) -> Value {
    if let [key] = tokens {
        if let Some(value) = globals.get(&key.to_ascii_lowercase()) {
            return value.clone();
        }
    }
    match tokens {
        [s] if s.starts_with('"') && !s.contains('\\') => {
            return Value::Text(s[1..s.len() - 1].into())
        }
        [s] if ident(s) => return Value::Symbol(s.to_string()),
        _ => {}
    }
    let mut rest = tokens;
    if let Some(n) = number(&mut rest, 0, 0, globals) {
        if rest.is_empty() {
            return Value::Number(n);
        }
    }
    Value::Unresolved(tokens.join(" "))
}

fn block(
    file: &str,
    tokens: &[&str],
    globals: &BTreeMap<String, Value>,
) -> Result<(String, Block, usize), String> {
    let [class, "(", name, ")", rest @ ..] = tokens else {
        return Err("invalid datablock header".into());
    };
    let (parent, rest) = match rest {
        [":", p, r @ ..] => (Some(p.to_ascii_lowercase()), r),
        _ => (None, rest),
    };
    let mut body = rest
        .strip_prefix(&["{"])
        .ok_or_else(|| format!("missing body for {name}"))?;
    let mut fields = BTreeMap::new();
    while !body.starts_with(&["}", ";"]) {
        let end = body
            .iter()
            .position(|s| matches!(*s, ";" | "}"))
            .ok_or("unterminated block")?;
        let line = &body[..end];
        if body[end] != ";" {
            return Err(format!("missing semicolon in {name}"));
        }
        body = &body[end + 1..];
        if line.is_empty() {
            continue;
        }
        let eq = line
            .iter()
            .position(|s| *s == "=")
            .ok_or_else(|| format!("expected assignment in {name}"))?;
        let key = match &line[..eq] {
            [k] if ident(k) => k.to_ascii_lowercase(),
            [k, "[", index @ .., "]"] if ident(k) && !index.is_empty() => format!(
                "{}[{}]",
                k.to_ascii_lowercase(),
                match evaluate(index, globals) {
                    Value::Number(n) => n.to_string(),
                    _ => index.join("").to_ascii_lowercase(),
                }
            ),
            _ => {
                return Err(format!(
                    "unsupported field in {name}: {}",
                    line[..eq].join(" ")
                ))
            }
        };
        if eq + 1 == line.len() {
            return Err(format!("missing value for {name}.{key}"));
        }
        fields.insert(key, evaluate(&line[eq + 1..], globals));
    }
    Ok((
        name.to_ascii_lowercase(),
        Block {
            file: file.into(),
            class: class.to_string(),
            parent,
            fields,
        },
        tokens.len() - body.len() + 2,
    ))
}

impl Survey {
    pub fn add(&mut self, file: &str, bytes: &[u8]) -> Result<(), String> {
        let text: String = bytes.iter().copied().map(char::from).collect();
        let t = lex(&text)?;
        // Reject malformed declarations before committing any part of this file.
        let mut declarations = Vec::new();
        for (i, head) in t.windows(3).enumerate() {
            if head[0].eq_ignore_ascii_case("datablock") && ident(head[1]) && head[2] == "(" {
                declarations.push(block(file, &t[i + 1..], &BTreeMap::new())?);
            }
        }
        for (name, block, _) in declarations {
            self.blocks.entry(name).or_default().push(block);
        }
        self.files += 1;
        for (i, &word) in t.iter().enumerate() {
            let next = t.get(i + 1).copied().unwrap_or_default();
            let prev = i.checked_sub(1).map_or("", |j| t[j]);
            let key = word.to_ascii_lowercase();
            match key.as_str() {
                "function" if ident(next) => {
                    self.functions.insert(next.to_ascii_lowercase());
                    let tokens = &t[i + 2..];
                    let result = tokens
                        .iter()
                        .position(|&word| word == "{")
                        .ok_or_else(|| "missing function body".to_string())
                        .and_then(|brace| {
                            let end = brace + load::body_end(&tokens[brace..])?;
                            function::Function::parse(&tokens[..=end])
                        });
                    match result {
                        Ok(_) => self.parsed_bodies += 1,
                        Err(err) => self.body_errors.push((file.into(), next.into(), err)),
                    }
                }
                "package" if ident(next) => {
                    self.packages.insert(next.to_ascii_lowercase());
                }
                _ if word.starts_with('$') && word.len() > 1 => {
                    self.globals.insert(key);
                }
                _ if ident(word)
                    && next == "("
                    && !matches!(
                        key.as_str(),
                        "if" | "for"
                            | "while"
                            | "switch"
                            | "return"
                            | "else"
                            | "new"
                            | "spc"
                            | "tab"
                            | "nl"
                    )
                    && !["new", "function", "datablock"]
                        .iter()
                        .any(|s| prev.eq_ignore_ascii_case(s)) =>
                {
                    if key == "exec" {
                        let target = match &t[i + 2..] {
                            [s, ")", ..] if s.starts_with('"') => s[1..s.len() - 1].to_owned(),
                            _ => "<dynamic>".into(),
                        };
                        self.dependencies
                            .entry(file.into())
                            .or_default()
                            .push(target);
                    }
                    *self.calls.entry(key).or_default() += 1;
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn field(&self, name: &str, key: &str) -> Result<&Value, String> {
        self.optional_field(name, key)?
            .ok_or_else(|| format!("missing {name}.{}", key.to_ascii_lowercase()))
    }

    pub(crate) fn optional_field(&self, name: &str, key: &str) -> Result<Option<&Value>, String> {
        let mut current = name.to_ascii_lowercase();
        let key = key.to_ascii_lowercase();
        let mut seen = BTreeSet::new();
        loop {
            if !seen.insert(current.clone()) {
                return Err(format!("cycle at {current}"));
            }
            // TR2 grenade switch profiles disagree on effect but share the
            // playback fields. Resolve only explicitly unanimous audio fields.
            if let Some(blocks) = self.blocks.get(&current).filter(|v| v.len() > 1) {
                if let Some(first) = blocks[0].fields.get(&key) {
                    if blocks.iter().all(|b| {
                        b.class.eq_ignore_ascii_case("AudioProfile")
                            && b.fields.get(&key).is_some_and(|v| match (first, v) {
                                (Value::Symbol(a), Value::Symbol(b)) => a.eq_ignore_ascii_case(b),
                                _ => first == v,
                            })
                    }) {
                        return Ok(Some(first));
                    }
                }
            }
            let Some([b]) = self.blocks.get(&current).map(Vec::as_slice) else {
                return Err(format!("missing or ambiguous datablock {current}"));
            };
            if let Some(value) = b.fields.get(&key) {
                return Ok(Some(value));
            }
            let Some(parent) = &b.parent else {
                return Ok(None);
            };
            current = parent.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concatenate_arithmetic_and_text_constants() {
        let globals = BTreeMap::from([("$scale".to_string(), Value::Number(4.))]);
        let eval = |s: &str| evaluate(&lex(s).unwrap(), &globals);
        assert_eq!(
            eval(r#"1/2 @ " @ " @ (1+2)*$scale @ " 0.75""#),
            Value::Text("0.5 @ 12 0.75".into())
        );
        for s in [r#"1 @ $missing"#, r#"1 @ 1/0"#, "1 @", "@ 1", "1 @ @ 2"] {
            assert!(matches!(eval(s), Value::Unresolved(_)));
        }
    }

    #[test]
    fn evaluates_constants_and_inherited_fields() {
        let mut s = Survey::default();
        s.add(
            "child",
            br#"datablock Body(Kid):Base { speed = -2 + 3 * (8 - 2) / 2; state[0] = "go; //"; };"#,
        )
        .unwrap();
        s.add(
            "base",
            b"datablock Body(Base){ speed = 2; mass = .25e2; ammo[Disc] = 0xff; };",
        )
        .unwrap();
        assert_eq!(s.field("kid", "Speed").unwrap(), &Value::Number(7.));
        assert_eq!(s.field("kid", "mass").unwrap(), &Value::Number(25.));
        assert_eq!(s.field("kid", "AMMO[disc]").unwrap(), &Value::Number(255.));
        assert_eq!(
            s.field("kid", "state[0]").unwrap(),
            &Value::Text("go; //".into())
        );
    }

    #[test]
    fn syntax_survey_counts_overrides_and_skips_quoted_braces() {
        let mut survey = Survey::default();
        survey.add("sample",br#"function f(){return "}";} package P {function f(){return 2;}}; function g(){%v=;}"#).unwrap();
        assert_eq!(survey.functions.len(), 2);
        assert_eq!(survey.parsed_bodies, 2);
        assert_eq!(survey.body_errors.len(), 1);
        assert_eq!(survey.body_errors[0].1, "g");
    }

    #[test]
    fn ignores_comments_and_quoted_code() {
        let mut s = Survey::default();
        s.add(
            "test",
            br#"
// function fake() {}
/* datablock A(B) {}; */
package Foo { function N::bar(%s) { echo("exec(\"bad\");"); return (%s%60); } };
exec("ok.cs"); exec($Mod @ "/file.cs");
"#,
        )
        .unwrap();
        assert!(s.blocks.is_empty());
        assert!(s.functions.contains("n::bar"));
        assert_eq!(s.calls.len(), 2);
        assert_eq!(s.dependencies["test"], ["ok.cs", "<dynamic>"]);
        assert!(s.globals.contains("$mod"));
        assert!(s.packages.contains("foo"));
    }

    #[test]
    fn preserves_unresolved_values_and_rejects_ambiguous_lookups() {
        let mut s = Survey::default();
        s.add(
            "a",
            b"datablock A(X):Y {a=1/0;b=2*$g;}; datablock A(Y):X {};",
        )
        .unwrap();
        for k in ["a", "b"] {
            assert!(matches!(s.field("x", k), Ok(Value::Unresolved(_))))
        }
        assert!(s.field("x", "unknown").unwrap_err().contains("cycle"));
        s.add("b", b"datablock A(x) {};").unwrap();
        assert!(s.field("X", "a").unwrap_err().contains("ambiguous"));
    }

    #[test]
    fn rejects_truncated_input_without_partial_results() {
        let mut s = Survey::default();
        for input in [
            "/*",
            "\"",
            "datablock A(x) {}; datablock B(y){ val=1",
            "datablock A(x){ val=; };",
        ] {
            assert!(s.add("bad", input.as_bytes()).is_err());
        }
        assert_eq!(s.files, 0);
        assert!(s.blocks.is_empty());
    }
}
