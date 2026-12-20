//! Bounded callback parser. Record direct script calls for linking.
#[derive(Debug)]
pub(crate) enum Expr {
    Name(String),
    Update(Box<Expr>, Option<&'static str>, Box<Expr>),
    Method(Box<Expr>, String, Vec<Expr>),
    Member(Box<Expr>, String, Option<Box<Expr>>),
    Choose(Box<Expr>, Box<Expr>, Box<Expr>),
    Index(String, Box<Expr>),
    Number(f32),
    Mask(i32),
    Complement(Box<Expr>),
    Text(String),
    Call(String, Vec<Expr>),
    Not(Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    New(Box<Expr>, Vec<(String, Option<Expr>, Expr)>),
}
impl Expr {
    fn update(self, op: Option<&'static str>, rhs: Expr) -> Result<Self, String> {
        match &self {
            Self::Name(key) if key.starts_with(['%', '$']) || key.contains('.') => {}
            Self::Index(..) | Self::Member(..) => {}
            _ => return Err("invalid update target".into()),
        }
        Ok(Self::Update(Box::new(self), op, Box::new(rhs)))
    }
}
#[derive(Debug)]
pub(crate) enum Statement {
    Eval(Expr),
    Loop {
        test: Expr,
        body: Vec<Statement>,
        step: Vec<Statement>,
    },
    Switch {
        value: Expr,
        strings: bool,
        cases: Vec<(Vec<Expr>, Vec<Statement>)>,
        default: Vec<Statement>,
    },
    Break,
    Continue,
    Return(Option<Expr>),
    If(Expr, Vec<Statement>, Vec<Statement>),
}
#[derive(Debug)]
pub(crate) struct Function {
    pub args: Vec<String>,
    pub calls: std::collections::BTreeSet<String>,
    pub body: Vec<Statement>,
}

struct Parser<'a>(&'a [&'a str], std::collections::BTreeSet<String>);
impl<'a> Parser<'a> {
    fn take(&mut self) -> Result<&'a str, String> {
        let (token, rest) = self.0.split_first().ok_or("unexpected end of callback")?;
        self.0 = rest;
        Ok(token)
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.0.first().is_some_and(|t| t.eq_ignore_ascii_case(s)) {
            self.0 = &self.0[1..];
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Result<(), String> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(format!("expected {s}, found {:?}", self.0.first()))
        }
    }
    fn name(&mut self) -> Result<String, String> {
        let s = self.take()?;
        if !super::ident(s.strip_prefix(['%', '$']).unwrap_or(s)) {
            return Err(format!("invalid name {s}"));
        }
        Ok(s.to_ascii_lowercase())
    }
    fn arguments(&mut self, depth: usize) -> Result<Vec<Expr>, String> {
        let mut args = Vec::new();
        if !self.eat(")") {
            loop {
                args.push(self.expr(0, depth + 1)?);
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        Ok(args)
    }
    fn subscript(&mut self, depth: usize) -> Result<Expr, String> {
        let mut key = self.expr(0, depth + 1)?;
        let mut count = 1;
        while self.eat(",") {
            count += 1;
            if count > 16 {
                return Err("too many indices".into());
            }
            key = Expr::Binary(",", Box::new(key), Box::new(self.expr(0, depth + 1)?));
        }
        self.expect("]")?;
        Ok(key)
    }
    fn expr(&mut self, min: u8, depth: usize) -> Result<Expr, String> {
        if depth > 48 {
            return Err("expression depth exceeded".into());
        }
        let mut lhs = if self.eat("(") {
            let e = self.expr(0, depth + 1)?;
            self.expect(")")?;
            e
        } else if self.eat("new") {
            let class = if self.eat("(") {
                let value = self.expr(0, depth + 1)?;
                self.expect(")")?;
                value
            } else {
                Expr::Text(self.name()?)
            };
            self.expect("(")?;
            let mut fields = Vec::new();
            if !self.eat(")") {
                fields.push(("__name".into(), None, self.expr(0, depth + 1)?));
                self.expect(")")?;
            }
            if self.eat("{") {
                while !self.eat("}") {
                    let key = self.name()?;
                    let index = if self.eat("[") {
                        Some(self.subscript(depth)?)
                    } else {
                        None
                    };
                    self.expect("=")?;
                    fields.push((key, index, self.expr(0, depth + 1)?));
                    self.expect(";")?;
                }
            }
            Expr::New(Box::new(class), fields)
        } else if self.eat("-") {
            Expr::Binary(
                "-",
                Box::new(Expr::Number(0.)),
                Box::new(self.expr(10, depth + 1)?),
            )
        } else if self.eat("~") {
            Expr::Complement(Box::new(self.expr(10, depth + 1)?))
        } else if self.eat("!") {
            Expr::Not(Box::new(self.expr(10, depth + 1)?))
        } else {
            let token = *self.0.first().ok_or("expected expression")?;
            if token.starts_with('\'') || token.starts_with('"') {
                self.take()?;
                let mut chars = token[1..token.len() - 1].chars();
                let mut text = String::new();
                while let Some(ch) = chars.next() {
                    if ch != '\\' {
                        text.push(ch);
                        continue;
                    }
                    match chars.next().ok_or("unfinished escape")? {
                        't' => text.push('\t'),
                        'n' => text.push('\n'),
                        'r' => text.push('\r'),
                        c @ ('\\' | '"' | '\'') => text.push(c),
                        // Keep game-specific formatting codes for the UI host.
                        c => {
                            text.push('\\');
                            text.push(c)
                        }
                    }
                }
                Expr::Text(text)
            } else if let Some(digits) = token
                .strip_prefix("0x")
                .or_else(|| token.strip_prefix("0X"))
            {
                self.take()?;
                let bits =
                    u32::from_str_radix(digits, 16).map_err(|_| "invalid 32-bit mask")? as i32;
                Expr::Mask(bits)
            } else if let Ok(n) = token.parse::<f32>() {
                self.take()?;
                if !n.is_finite() {
                    return Err("non-finite number".into());
                }
                Expr::Number(n)
            } else {
                let mut name = self.name()?;
                while self.eat(".") {
                    if name.len() > 256 {
                        return Err("field chain too long".into());
                    }
                    name.push('.');
                    name.push_str(&self.name()?);
                }
                if self.eat("[") {
                    let index = self.subscript(depth)?;
                    Expr::Index(name, Box::new(index))
                } else if self.eat("(") {
                    let args = self.arguments(depth)?;
                    if let Some((_, method)) = name.rsplit_once('.') {
                        self.1.insert(format!(".{method}"));
                    } else {
                        self.1.insert(name.clone());
                    }
                    Expr::Call(name, args)
                } else {
                    Expr::Name(name)
                }
            }
        };
        let mut count = 0;
        while self.eat(".") {
            count += 1;
            if count > 32 {
                return Err("field chain too long".into());
            }
            let field = self.name()?;
            if self.eat("(") {
                let args = self.arguments(depth)?;
                self.1.insert(format!(".{field}"));
                lhs = Expr::Method(Box::new(lhs), field, args);
                continue;
            }
            let index = if self.eat("[") {
                Some(Box::new(self.subscript(depth)?))
            } else {
                None
            };
            lhs = Expr::Member(Box::new(lhs), field, index);
        }
        // The supplied scripts use %i++ as the incremented index, including
        // addQuickPackFavorite and the AI chat tables starting at -1.
        if let [op @ ("+" | "-"), next, ..] = self.0 {
            if op == next {
                self.0 = &self.0[2..];
                lhs = lhs.update(Some(if *op == "+" { "+" } else { "-" }), Expr::Number(1.))?;
            }
        }
        loop {
            // The survey lexer preserves punctuation as individual tokens.
            let (op, prec, n) = match self.0 {
                ["|", "|", ..] => ("||", 0, 2),
                ["&", "&", ..] => ("&&", 1, 2),
                ["|", ..] => ("|", 2, 1),
                ["&", ..] => ("&", 3, 1),
                ["=", "=", ..] => ("==", 4, 2),
                ["!", "=", ..] => ("!=", 4, 2),
                [">", "=", ..] => (">=", 5, 2),
                ["!", "$", "=", ..] => ("!$=", 4, 3),
                ["$", "=", ..] => ("$=", 4, 2),
                ["<", "=", ..] => ("<=", 5, 2),
                ["-" | "+" | "*" | "/", "=", ..] | ["-", "-", ..] | ["+", "+", ..] => break,
                [s, ..] if s.eq_ignore_ascii_case("SPC") => ("SPC", 7, 1),
                [s, ..] if s.eq_ignore_ascii_case("TAB") => ("TAB", 7, 1),
                [s, ..] if s.eq_ignore_ascii_case("NL") => ("NL", 7, 1),
                ["<", "<", ..] => ("<<", 6, 2),
                [">", ">", ..] => (">>", 6, 2),
                ["<", ..] => ("<", 5, 1),
                [">", ..] => (">", 5, 1),
                ["@", ..] => ("@", 7, 1),
                ["-", ..] => ("-", 8, 1),
                ["+", ..] => ("+", 8, 1),
                ["*", ..] => ("*", 9, 1),
                ["/", ..] => ("/", 9, 1),
                _ => break,
            };
            if prec < min {
                break;
            }
            count += 1;
            if count > 48 {
                return Err("expression too long".into());
            }
            self.0 = &self.0[n..];
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(self.expr(prec + 1, depth + 1)?));
        }
        if min == 0 && self.eat("?") {
            let yes = self.expr(0, depth + 1)?;
            self.expect(":")?;
            let no = self.expr(0, depth + 1)?;
            lhs = Expr::Choose(Box::new(lhs), Box::new(yes), Box::new(no));
        }
        // Assignments yield the stored value. Parse the RHS recursively so
        // chained assignments run right to left and comparisons bind first.
        if min == 0 {
            let (op, len) = match self.0 {
                ["=", ..] => (None, 1),
                ["+", "=", ..] => (Some("+"), 2),
                ["-", "=", ..] => (Some("-"), 2),
                ["*", "=", ..] => (Some("*"), 2),
                ["/", "=", ..] => (Some("/"), 2),
                _ => return Ok(lhs),
            };
            self.0 = &self.0[len..];
            lhs = lhs.update(op, self.expr(0, depth + 1)?)?;
        }
        Ok(lhs)
    }
    fn simple(&mut self) -> Result<Statement, String> {
        Ok(Statement::Eval(self.expr(0, 0)?))
    }
    fn statements(&mut self, depth: usize, in_loop: bool) -> Result<Vec<Statement>, String> {
        if depth > 32 {
            return Err("branch depth exceeded".into());
        }
        let group = self.eat("{");
        let mut out = Vec::new();
        loop {
            if group && self.eat("}") {
                break;
            }
            let stmt = if self.eat("switch") {
                let strings = self.eat("$");
                self.expect("(")?;
                let value = self.expr(0, 0)?;
                self.expect(")")?;
                self.expect("{")?;
                let mut cases = Vec::new();
                let mut default = Vec::new();
                while !self.eat("}") {
                    let label = if self.eat("case") {
                        let mut labels = vec![self.expr(0, 0)?];
                        while self.eat("or") {
                            labels.push(self.expr(0, 0)?);
                        }
                        Some(labels)
                    } else {
                        self.expect("default")?;
                        None
                    };
                    self.expect(":")?;
                    let mut statements = Vec::new();
                    while !self.0.first().is_some_and(|t| {
                        *t == "}"
                            || t.eq_ignore_ascii_case("case")
                            || t.eq_ignore_ascii_case("default")
                    }) {
                        statements.extend(self.statements(depth + 1, in_loop)?);
                    }
                    if let Some(label) = label {
                        cases.push((label, statements))
                    } else {
                        default = statements;
                        self.expect("}")?;
                        break;
                    }
                }
                Statement::Switch {
                    value,
                    strings,
                    cases,
                    default,
                }
            } else if self.eat("if") {
                self.expect("(")?;
                let cond = self.expr(0, 0)?;
                self.expect(")")?;
                let yes = self.statements(depth + 1, in_loop)?;
                let no = if self.eat("else") {
                    self.statements(depth + 1, in_loop)?
                } else {
                    Vec::new()
                };
                Statement::If(cond, yes, no)
            } else if self.eat("for") {
                self.expect("(")?;
                if !self.eat(";") {
                    out.push(self.simple()?);
                    self.expect(";")?;
                }
                let test = if self.eat(";") {
                    Expr::Number(1.)
                } else {
                    let test = self.expr(0, 0)?;
                    self.expect(";")?;
                    test
                };
                let mut step = Vec::new();
                if !self.eat(")") {
                    step.push(self.simple()?);
                    self.expect(")")?;
                }
                Statement::Loop {
                    test,
                    body: self.statements(depth + 1, true)?,
                    step,
                }
            } else if self.eat("while") {
                self.expect("(")?;
                let test = self.expr(0, 0)?;
                self.expect(")")?;
                Statement::Loop {
                    test,
                    body: self.statements(depth + 1, true)?,
                    step: Vec::new(),
                }
            } else if self.eat("break") {
                if !in_loop {
                    return Err("break outside loop".into());
                }
                self.expect(";")?;
                Statement::Break
            } else if self.eat("continue") {
                if !in_loop {
                    return Err("continue outside loop".into());
                }
                self.expect(";")?;
                Statement::Continue
            } else if self.eat("return") {
                if self.eat(";") {
                    Statement::Return(None)
                } else {
                    let v = self.expr(0, 0)?;
                    self.expect(";")?;
                    Statement::Return(Some(v))
                }
            } else {
                let stmt = self.simple()?;
                self.expect(";")?;
                stmt
            };
            out.push(stmt);
            if !group {
                break;
            }
        }
        Ok(out)
    }
}

impl Function {
    pub(crate) const MAX_TOKENS: usize = 2048;
    pub fn parse(tokens: &[&str]) -> Result<Self, String> {
        Self::parse_bounded(tokens, Self::MAX_TOKENS)
    }
    // Registered functions such as setupObjHud contain all game modes in
    // one switch. Keep generated expressions and table batches smaller.
    pub(super) fn registered(tokens: &[&str]) -> Result<Self, String> {
        Self::parse_bounded(tokens, 8192)
    }
    fn parse_bounded(tokens: &[&str], limit: usize) -> Result<Self, String> {
        if tokens.len() > limit {
            return Err("callback exceeds token limit".into());
        }
        let mut parser = Parser(tokens, Default::default());
        parser.expect("(")?;
        let mut args = Vec::new();
        if !parser.eat(")") {
            loop {
                let name = parser.name()?;
                if !name.starts_with('%') || args.contains(&name) {
                    return Err("invalid parameter".into());
                }
                args.push(name);
                if parser.eat(")") {
                    break;
                }
                parser.expect(",")?;
            }
        }
        let body = parser.statements(0, false)?;
        if !parser.0.is_empty() {
            return Err("unexpected trailing tokens".into());
        }
        Ok(Self {
            args,
            body,
            calls: parser.1,
        })
    }
}
