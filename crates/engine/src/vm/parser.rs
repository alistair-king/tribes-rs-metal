//! Syntax tree, following the grammar and precedence in Torque's CMDgram.y.
use super::{
    lexer::{tokens, Token},
    Language,
};
use std::rc::Rc;

pub(super) type Name = Rc<str>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Equal,
    Unequal,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}
#[derive(Debug)]
pub(super) enum Expr {
    Int(u32),
    Float(f64),
    Text(Name),
    Tag(Name),
    /// A bare word is its own name, such as a datablock or class.
    Word(Name),
    /// An index is appended to the name, so `%a[1]` is the variable `%a1`.
    Variable(Name, Option<Box<Expr>>),
    Field(Box<Expr>, Name, Option<Box<Expr>>),
    Assign(Box<Expr>, Box<Expr>),
    Update(Op, Box<Expr>, Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    Both(Box<Expr>, Box<Expr>),
    Either(Box<Expr>, Box<Expr>),
    SameText(bool, Box<Expr>, Box<Expr>),
    /// The `==` of the first Tribes, which compares text and numbers.
    Same(bool, Box<Expr>, Box<Expr>),
    /// Values in braces, for a field of the first Tribes.
    List(Vec<Expr>),
    /// Joined with nothing, or with the space, tab, newline or `_` given.
    Join(Option<char>, Box<Expr>, Box<Expr>),
    Negate(Box<Expr>),
    Not(Box<Expr>),
    Complement(Box<Expr>),
    Choose(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Option<Name>, Name, Vec<Expr>),
    Method(Name, Vec<Expr>),
    New(Box<Object>),
}
#[derive(Debug)]
pub(super) struct Object {
    pub class: Expr,
    pub name: Expr,
    pub parent: Option<Name>,
    pub args: Vec<Expr>,
    pub fields: Vec<(Name, Option<Expr>, Expr)>,
    pub children: Vec<Object>,
    pub datablock: bool,
}
#[derive(Debug)]
pub(super) enum Statement {
    Expr(Expr),
    If(Expr, Vec<Statement>, Vec<Statement>),
    Switch {
        value: Expr,
        text: bool,
        cases: Vec<(Vec<Expr>, Vec<Statement>)>,
        default: Vec<Statement>,
    },
    Loop {
        start: Option<Expr>,
        test: Option<Expr>,
        step: Option<Expr>,
        body: Vec<Statement>,
        body_first: bool,
    },
    Break,
    Continue,
    Return(Option<Expr>),
    Function(Rc<Function>),
    /// A numbered text of the first Tribes, such as the file of a menu.
    Numbered(Name, u32, Option<Name>),
}
#[derive(Debug)]
pub(super) struct Function {
    /// Lower case. Empty for global functions.
    pub namespace: Name,
    pub name: Name,
    pub package: Option<Name>,
    pub params: Vec<Name>,
    pub body: Vec<Statement>,
}

/// Deepest nesting of brackets and blocks. Protects our own stack.
const MAX_DEPTH: u32 = 100;
const TERNARY: u8 = 1;
const UNARY: u8 = 13;

/// Parse a file. As in Torque, one syntax error rejects all of it.
pub(super) fn parse(source: &str, language: Language) -> Result<Vec<Statement>, String> {
    let mut parser = Parser {
        language,
        tokens: tokens(source, language)?,
        at: 0,
        depth: 0,
    };
    let mut out = Vec::new();
    while *parser.peek() != Token::End {
        parser.declaration(&mut out).map_err(|e| {
            let line = parser.tokens[parser.at].1;
            format!("line {line}: {e}, found {:?}", parser.peek())
        })?;
    }
    Ok(out)
}

pub(super) fn lower(name: &str) -> Name {
    name.to_ascii_lowercase().into()
}

struct Parser {
    language: Language,
    tokens: Vec<(Token, u32)>,
    at: usize,
    depth: u32,
}
type Parsed<T> = Result<T, String>;

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.at].0
    }
    fn peek_at(&self, ahead: usize) -> &Token {
        &self.tokens[(self.at + ahead).min(self.tokens.len() - 1)].0
    }
    fn next(&mut self) -> Token {
        let token = self.peek().clone();
        if token != Token::End {
            self.at += 1;
        }
        token
    }
    fn is(&self, symbol: &str) -> bool {
        matches!(self.peek(), Token::Symbol(s) if *s == symbol)
    }
    fn eat(&mut self, symbol: &str) -> bool {
        let found = self.is(symbol);
        self.at += usize::from(found);
        found
    }
    fn expect(&mut self, symbol: &str) -> Parsed<()> {
        if self.eat(symbol) {
            return Ok(());
        }
        Err(format!("expected {symbol:?}"))
    }
    fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), Token::Word(w) if w.eq_ignore_ascii_case(word))
    }
    fn eat_word(&mut self, word: &str) -> bool {
        let found = self.is_word(word);
        self.at += usize::from(found);
        found
    }
    fn expect_word(&mut self, word: &str) -> Parsed<()> {
        if self.eat_word(word) {
            return Ok(());
        }
        Err(format!("expected {word:?}"))
    }
    fn word(&mut self) -> Parsed<Name> {
        let Token::Word(word) = self.peek().clone() else {
            return Err("expected a name".into());
        };
        self.at += 1;
        Ok(word)
    }
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        if self.depth == MAX_DEPTH {
            return Err("nested too deeply".into());
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    fn declaration(&mut self, out: &mut Vec<Statement>) -> Parsed<()> {
        if self.is_word("function") {
            out.push(self.function(None)?);
        } else if self.eat_word("package") {
            let package = lower(&self.word()?);
            self.expect("{")?;
            while !self.eat("}") {
                out.push(self.function(Some(package.clone()))?);
            }
            self.expect(";")?;
        } else {
            out.push(self.statement()?);
        }
        Ok(())
    }
    fn function(&mut self, package: Option<Name>) -> Parsed<Statement> {
        self.expect_word("function")?;
        let mut namespace = lower("");
        let mut name = lower(&self.word()?);
        if self.eat("::") {
            namespace = std::mem::replace(&mut name, lower(&self.word()?));
        } else if let Some((first, last)) = name.clone().rsplit_once("::") {
            (namespace, name) = (first.into(), last.into());
        }
        self.expect("(")?;
        let mut params = Vec::new();
        while !self.eat(")") {
            if !params.is_empty() {
                self.expect(",")?;
            }
            let Token::Variable(param) = self.next() else {
                return Err("expected a parameter".into());
            };
            params.push(param);
        }
        self.expect("{")?;
        Ok(Statement::Function(Rc::new(Function {
            namespace,
            name,
            package,
            params,
            body: self.until_brace()?,
        })))
    }
    fn until_brace(&mut self) -> Parsed<Vec<Statement>> {
        let mut out = Vec::new();
        while !self.eat("}") {
            out.push(self.statement()?);
        }
        Ok(out)
    }
    fn block(&mut self) -> Parsed<Vec<Statement>> {
        if self.eat("{") {
            return self.until_brace();
        }
        Ok(vec![self.statement()?])
    }
    fn condition(&mut self) -> Parsed<Expr> {
        self.expect("(")?;
        let test = self.expr()?;
        self.expect(")")?;
        Ok(test)
    }
    /// An optional expression followed by `end`.
    fn optional(&mut self, end: &str) -> Parsed<Option<Expr>> {
        if self.eat(end) {
            return Ok(None);
        }
        let value = self.expr()?;
        self.expect(end)?;
        Ok(Some(value))
    }
    fn statement(&mut self) -> Parsed<Statement> {
        self.nested(Self::bare_statement)
    }
    fn bare_statement(&mut self) -> Parsed<Statement> {
        if self.language == Language::First {
            if let Some(statement) = self.first_statement()? {
                return Ok(statement);
            }
        }
        if self.eat_word("if") {
            let test = self.condition()?;
            let yes = self.block()?;
            let no = if self.eat_word("else") {
                self.block()?
            } else {
                Vec::new()
            };
            return Ok(Statement::If(test, yes, no));
        }
        if self.eat_word("while") {
            return Ok(Statement::Loop {
                start: None,
                test: Some(self.condition()?),
                step: None,
                body: self.block()?,
                body_first: false,
            });
        }
        if self.eat_word("do") {
            let body = self.block()?;
            self.expect_word("while")?;
            let test = Some(self.condition()?);
            self.eat(";");
            return Ok(Statement::Loop {
                start: None,
                test,
                step: None,
                body,
                body_first: true,
            });
        }
        if self.eat_word("for") {
            self.expect("(")?;
            return Ok(Statement::Loop {
                start: self.optional(";")?,
                test: self.optional(";")?,
                step: self.optional(")")?,
                body: self.block()?,
                body_first: false,
            });
        }
        for (word, text) in [("switch", false), ("switch$", true)] {
            if self.eat_word(word) {
                return self.switch(text);
            }
        }
        if self.eat_word("return") {
            return Ok(Statement::Return(self.optional(";")?));
        }
        let first = self.language == Language::First;
        let statement = if self.eat_word("break") {
            Statement::Break
        } else if self.eat_word("continue") {
            Statement::Continue
        } else if self.eat_word("datablock") {
            Statement::Expr(Expr::New(Box::new(self.object(true)?)))
        } else {
            Statement::Expr(self.expr()?)
        };
        // Some files of the first game end without the last one.
        if !(first && *self.peek() == Token::End) {
            self.expect(";")?;
        }
        Ok(statement)
    }
    /// What only the first Tribes has.
    fn first_statement(&mut self) -> Parsed<Option<Statement>> {
        if self.is_word("function") {
            return self.function(None).map(Some);
        }
        if self.eat(";") {
            return Ok(Some(Statement::Expr(Expr::Int(0))));
        }
        let Token::Word(word) = self.peek().clone() else {
            return Ok(None);
        };
        let next = self.peek_at(1).clone();
        let statement = if next == Token::Symbol("=") {
            self.at += 2;
            let Token::Int(number) = self.next() else {
                return Err("expected a number".into());
            };
            let mut text = None;
            if self.eat(",") {
                let Token::Text(found) = self.next() else {
                    return Err("expected a text".into());
                };
                text = Some(found);
            }
            Statement::Numbered(lower(&word), number, text)
        } else if word.eq_ignore_ascii_case("instant") {
            self.at += 1;
            Statement::Expr(Expr::New(Box::new(self.block_object(false)?)))
        } else if matches!(next, Token::Word(_)) && *self.peek_at(2) == Token::Symbol("{") {
            Statement::Expr(Expr::New(Box::new(self.block_object(true)?)))
        } else {
            return Ok(None);
        };
        self.expect(";")?;
        Ok(Some(statement))
    }
    /// A class, perhaps a name, and fields in braces. Mission files have more
    /// objects in it.
    fn block_object(&mut self, datablock: bool) -> Parsed<Object> {
        self.nested(|p| p.bare_block_object(datablock))
    }
    fn bare_block_object(&mut self, datablock: bool) -> Parsed<Object> {
        let class = Expr::Word(self.word()?);
        let name = match self.peek().clone() {
            Token::Word(name) | Token::Text(name) => {
                self.at += 1;
                name
            }
            _ => "".into(),
        };
        let (mut fields, mut children) = (Vec::new(), Vec::new());
        // Without anything in it, an object needs no braces.
        let empty = !datablock && self.is(";");
        if !empty {
            self.expect("{")?;
        }
        while !empty && !self.eat("}") {
            if self.eat_word("instant") {
                children.push(self.block_object(false)?);
            } else {
                let name = lower(&self.word()?);
                let index = self.index()?.map(|index| *index);
                self.expect("=")?;
                let value = if self.eat("{") {
                    Expr::List(self.list("}")?)
                } else {
                    self.expr()?
                };
                fields.push((name, index, value));
            }
            self.expect(";")?;
        }
        Ok(Object {
            class,
            name: Expr::Text(name),
            parent: None,
            args: Vec::new(),
            fields,
            children,
            datablock,
        })
    }
    fn switch(&mut self, text: bool) -> Parsed<Statement> {
        let value = self.condition()?;
        self.expect("{")?;
        let (mut cases, mut default) = (Vec::new(), Vec::new());
        while !self.eat("}") {
            let labels = if self.eat_word("case") {
                let mut labels = vec![self.expr()?];
                while self.eat_word("or") {
                    labels.push(self.expr()?);
                }
                Some(labels)
            } else {
                self.expect_word("default")?;
                None
            };
            self.expect(":")?;
            let mut body = Vec::new();
            while !self.is("}") && !self.is_word("case") && !self.is_word("default") {
                body.push(self.statement()?);
            }
            match labels {
                Some(labels) => cases.push((labels, body)),
                None => {
                    default = body;
                    self.expect("}")?;
                    break;
                }
            }
        }
        Ok(Statement::Switch {
            value,
            text,
            cases,
            default,
        })
    }

    fn expr(&mut self) -> Parsed<Expr> {
        self.binary(0)
    }
    fn binary(&mut self, min: u8) -> Parsed<Expr> {
        self.nested(|p| p.bare_binary(min))
    }
    /// Every operator is left associative.
    fn bare_binary(&mut self, min: u8) -> Parsed<Expr> {
        let mut left = self.unary()?;
        loop {
            let operator = match self.peek() {
                Token::Symbol(s) => *s,
                Token::Word(w) => match w.to_ascii_uppercase().as_str() {
                    "SPC" => "SPC",
                    "TAB" => "TAB",
                    "NL" => "NL",
                    _ => break,
                },
                _ => break,
            };
            let level = match operator {
                "?" => TERNARY,
                "||" => 2,
                "&&" => 3,
                "|" => 4,
                "^" => 5,
                "&" => 6,
                "==" | "!=" => 7,
                "<" | "<=" | ">" | ">=" => 8,
                "@" | "SPC" | "TAB" | "NL" | "$=" | "!$=" => 9,
                "<<" | ">>" => 10,
                "+" | "-" => 11,
                "*" | "/" | "%" => 12,
                _ => break,
            };
            if level < min {
                break;
            }
            self.at += 1;
            if operator == "?" {
                let yes = self.expr()?;
                self.expect(":")?;
                let no = self.binary(TERNARY + 1)?;
                left = Expr::Choose(left.into(), yes.into(), no.into());
                continue;
            }
            let (left_box, right) = (Box::new(left), Box::new(self.binary(level + 1)?));
            left = match operator {
                "||" => Expr::Either(left_box, right),
                "&&" => Expr::Both(left_box, right),
                "$=" => Expr::SameText(true, left_box, right),
                "!$=" => Expr::SameText(false, left_box, right),
                "==" | "!=" if self.language == Language::First => {
                    Expr::Same(operator == "==", left_box, right)
                }
                "@" => Expr::Join(None, left_box, right),
                "SPC" => Expr::Join(Some(' '), left_box, right),
                "TAB" => Expr::Join(Some('\t'), left_box, right),
                "NL" => Expr::Join(Some('\n'), left_box, right),
                _ => Expr::Binary(binary_op(operator), left_box, right),
            };
        }
        Ok(left)
    }
    fn unary(&mut self) -> Parsed<Expr> {
        for (symbol, make) in [
            ("-", Expr::Negate as fn(Box<Expr>) -> Expr),
            ("!", Expr::Not),
            ("~", Expr::Complement),
        ] {
            if self.eat(symbol) {
                return Ok(make(Box::new(self.binary(UNARY)?)));
            }
        }
        let mut value = self.primary()?;
        while self.eat(".") {
            let name = lower(&self.word()?);
            value = if self.eat("(") {
                let mut args = vec![value];
                args.extend(self.list(")")?);
                Expr::Method(name, args)
            } else {
                let index = self.index()?;
                self.assignment(Expr::Field(Box::new(value), name, index))?
            };
        }
        Ok(value)
    }
    fn primary(&mut self) -> Parsed<Expr> {
        let token = self.peek().clone();
        if token == Token::End {
            return Err("unexpected end of file".into());
        }
        self.at += 1;
        Ok(match token {
            Token::Int(n) => Expr::Int(n),
            Token::Float(n) => Expr::Float(n),
            Token::Text(text) => Expr::Text(text),
            Token::Tag(text) => Expr::Tag(text),
            Token::Variable(name) => {
                let index = self.index()?;
                self.assignment(Expr::Variable(name, index))?
            }
            Token::Symbol("(") => {
                let value = self.expr()?;
                self.expect(")")?;
                value
            }
            Token::Word(word) => {
                if word.eq_ignore_ascii_case("new") {
                    return Ok(Expr::New(Box::new(self.object(false)?)));
                }
                if self.is("::") && matches!(self.peek_at(2), Token::Symbol("(")) {
                    self.at += 1;
                    let name = lower(&self.word()?);
                    self.at += 1;
                    return Ok(Expr::Call(Some(lower(&word)), name, self.list(")")?));
                }
                if self.eat("(") {
                    // The first Tribes has `::` inside of the word.
                    let (namespace, name) = match word.rsplit_once("::") {
                        Some((namespace, name)) => (Some(lower(namespace)), lower(name)),
                        None => (None, lower(&word)),
                    };
                    return Ok(Expr::Call(namespace, name, self.list(")")?));
                }
                match word.to_ascii_lowercase().as_str() {
                    // The first game has no words for these.
                    _ if self.language == Language::First => Expr::Word(word),
                    "true" => Expr::Int(1),
                    "false" => Expr::Int(0),
                    _ => Expr::Word(word),
                }
            }
            _ => {
                self.at -= 1;
                return Err("expected an expression".into());
            }
        })
    }
    /// Comma separated values up to and including `end`.
    fn list(&mut self, end: &str) -> Parsed<Vec<Expr>> {
        let mut out = Vec::new();
        while !self.eat(end) {
            if !out.is_empty() {
                self.expect(",")?;
            }
            out.push(self.expr()?);
        }
        Ok(out)
    }
    fn index(&mut self) -> Parsed<Option<Box<Expr>>> {
        if !self.eat("[") {
            return Ok(None);
        }
        let mut values = self.list("]")?.into_iter();
        let first = values.next().ok_or("expected an index")?;
        Ok(Some(Box::new(values.fold(first, |a, b| {
            Expr::Join(Some('_'), Box::new(a), Box::new(b))
        }))))
    }
    /// Assignment binds to the nearest variable or field on its left and takes
    /// everything on its right.
    fn assignment(&mut self, target: Expr) -> Parsed<Expr> {
        let Token::Symbol(symbol) = *self.peek() else {
            return Ok(target);
        };
        let target = Box::new(target);
        let op = match symbol {
            "=" => {
                self.at += 1;
                return Ok(Expr::Assign(target, Box::new(self.expr()?)));
            }
            "++" | "--" => {
                self.at += 1;
                let op = if symbol == "++" { Op::Add } else { Op::Sub };
                return Ok(Expr::Update(op, target, Box::new(Expr::Float(1.))));
            }
            "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=" => {
                binary_op(symbol.strip_suffix('=').unwrap())
            }
            _ => return Ok(*target),
        };
        self.at += 1;
        Ok(Expr::Update(op, target, Box::new(self.expr()?)))
    }

    fn object(&mut self, datablock: bool) -> Parsed<Object> {
        self.nested(|p| p.bare_object(datablock))
    }
    fn bare_object(&mut self, datablock: bool) -> Parsed<Object> {
        let class = if self.eat("(") {
            let class = self.expr()?;
            self.expect(")")?;
            class
        } else {
            Expr::Word(self.word()?)
        };
        self.expect("(")?;
        let name = if self.is(")") || self.is(",") {
            Expr::Text("".into())
        } else {
            self.expr()?
        };
        let args = if self.eat(",") {
            self.list(")")?
        } else {
            self.expect(")")?;
            Vec::new()
        };
        // Tribes 2 puts the parent outside the brackets. Later Torque moved it.
        let parent = if datablock && self.eat(":") {
            Some(self.word()?)
        } else {
            None
        };
        let (mut fields, mut children) = (Vec::new(), Vec::new());
        if self.eat("{") {
            while !self.eat("}") {
                if self.eat_word("new") {
                    children.push(self.object(false)?);
                } else {
                    let name = lower(&self.word()?);
                    let index = self.index()?.map(|index| *index);
                    self.expect("=")?;
                    fields.push((name, index, self.expr()?));
                }
                self.expect(";")?;
            }
        }
        Ok(Object {
            class,
            name,
            parent,
            args,
            fields,
            children,
            datablock,
        })
    }
}

fn binary_op(symbol: &str) -> Op {
    match symbol {
        "+" => Op::Add,
        "-" => Op::Sub,
        "*" => Op::Mul,
        "/" => Op::Div,
        "%" => Op::Mod,
        "&" => Op::And,
        "|" => Op::Or,
        "^" => Op::Xor,
        "<<" => Op::Shl,
        ">>" => Op::Shr,
        "==" => Op::Equal,
        "!=" => Op::Unequal,
        "<" => Op::Less,
        "<=" => Op::LessEqual,
        ">" => Op::Greater,
        ">=" => Op::GreaterEqual,
        _ => unreachable!("not a binary operator: {symbol}"),
    }
}
