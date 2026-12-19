//! A bounded statement/expression subset for offline callbacks. No loops,
//! recursive function calls, or implicit native dispatch.
#[derive(Debug)]
pub(crate) enum Expr {
    Name(String),
    Number(f32),
    Text(String),
    Call(String, Vec<Expr>),
    Not(Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    New(Box<Expr>, Vec<(String, Expr)>),
}
#[derive(Debug)]
pub(crate) enum Statement {
    Assign(String, Expr),
    Eval(Expr),
    Return(Option<Expr>),
    If(Expr, Vec<Statement>, Vec<Statement>),
}
#[derive(Debug)]
pub(crate) struct Function {
    pub args: Vec<String>,
    pub body: Vec<Statement>,
}

struct Parser<'a>(&'a [&'a str]);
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
        if !super::ident(s.trim_start_matches('%')) {
            return Err(format!("invalid name {s}"));
        }
        Ok(s.to_ascii_lowercase())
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
            self.expect("(")?;
            let class = self.expr(0, depth + 1)?;
            for t in [")", "(", ")", "{"] {
                self.expect(t)?
            }
            let mut fields = Vec::new();
            while !self.eat("}") {
                let key = self.name()?;
                self.expect("=")?;
                fields.push((key, self.expr(0, depth + 1)?));
                self.expect(";")?;
            }
            Expr::New(Box::new(class), fields)
        } else if self.eat("!") {
            Expr::Not(Box::new(self.expr(7, depth + 1)?))
        } else {
            let token = *self.0.first().ok_or("expected expression")?;
            if token.starts_with('"') && !token.contains('\\') {
                self.take()?;
                Expr::Text(token[1..token.len() - 1].into())
            } else if let Ok(n) = token.parse::<f32>() {
                self.take()?;
                if !n.is_finite() {
                    return Err("non-finite number".into());
                }
                Expr::Number(n)
            } else {
                let mut name = self.name()?;
                while self.eat(".") {
                    name.push('.');
                    name.push_str(&self.name()?);
                }
                // Preserve a single symbolic subscript for the host binding.
                if self.eat("[") {
                    name.push('[');
                    name.push_str(&self.name()?);
                    self.expect("]")?;
                    name.push(']');
                }
                if self.eat("(") {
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
                    Expr::Call(name, args)
                } else {
                    Expr::Name(name)
                }
            }
        };
        let mut count = 0;
        loop {
            // The survey lexer preserves punctuation as individual tokens.
            let (op, prec, n) = match self.0 {
                ["&", "&", ..] => ("&&", 1, 2),
                ["!", "$", "=", ..] => ("!$=", 2, 3),
                ["$", "=", ..] => ("$=", 2, 2),
                ["<", "=", ..] => ("<=", 3, 2),
                ["-", "=", ..] => break,
                ["<", ..] => ("<", 3, 1),
                [">", ..] => (">", 3, 1),
                ["@", ..] => ("@", 4, 1),
                ["-", ..] => ("-", 5, 1),
                ["+", ..] => ("+", 5, 1),
                ["*", ..] => ("*", 6, 1),
                ["/", ..] => ("/", 6, 1),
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
        Ok(lhs)
    }
    fn statements(&mut self, depth: usize) -> Result<Vec<Statement>, String> {
        if depth > 32 {
            return Err("branch depth exceeded".into());
        }
        let group = self.eat("{");
        let mut out = Vec::new();
        loop {
            if group && self.eat("}") {
                break;
            }
            let stmt = if self.eat("if") {
                self.expect("(")?;
                let cond = self.expr(0, 0)?;
                self.expect(")")?;
                let yes = self.statements(depth + 1)?;
                let no = if self.eat("else") {
                    self.statements(depth + 1)?
                } else {
                    Vec::new()
                };
                Statement::If(cond, yes, no)
            } else if self.eat("return") {
                if self.eat(";") {
                    Statement::Return(None)
                } else {
                    let v = self.expr(0, 0)?;
                    self.expect(";")?;
                    Statement::Return(Some(v))
                }
            } else {
                let e = self.expr(0, 0)?;
                let stmt = if self.eat("-") {
                    self.expect("=")?;
                    let Expr::Name(key) = e else {
                        return Err("invalid subtraction target".into());
                    };
                    let rhs = self.expr(0, 0)?;
                    Statement::Assign(
                        key.clone(),
                        Expr::Binary("-", Box::new(Expr::Name(key)), Box::new(rhs)),
                    )
                } else if self.eat("=") {
                    let Expr::Name(key) = e else {
                        return Err("invalid assignment target".into());
                    };
                    Statement::Assign(key, self.expr(0, 0)?)
                } else {
                    Statement::Eval(e)
                };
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
    pub fn parse(tokens: &[&str]) -> Result<Self, String> {
        if tokens.len() > 2048 {
            return Err("callback exceeds token limit".into());
        }
        let mut parser = Parser(tokens);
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
        let body = parser.statements(0)?;
        if !parser.0.is_empty() {
            return Err("unexpected trailing tokens".into());
        }
        Ok(Self { args, body })
    }
}
