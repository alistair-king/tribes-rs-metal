//! Evaluates syntax trees. Each operator converts its operands exactly as
//! Torque's compiler does, because scripts depend on the results.
use super::{
    number::{format_g, to_float, to_int, truncate},
    parser::{Expr, Name, Object, Op, Statement},
    Creation, Language, Level, Objects, Value, Vm,
};
use std::{cmp::Ordering, rc::Rc};

/// The type an expression's context asks for.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Want {
    Text,
    Float,
    Int,
    Nothing,
}
pub(super) enum Flow {
    Next,
    Break,
    Continue,
    Return(Rc<str>),
}

/// How two texts of the first game compare: as numbers if both look like one,
/// as yes or no if one of them is `True` or `False`, or else as text.
fn compare_texts(a: &str, b: &str) -> Ordering {
    let is_number = |text: &str| {
        let fits = |c: u8| c.is_ascii_digit() || b".eE+-".contains(&c);
        !text.is_empty() && text.bytes().all(fits)
    };
    let number = |text: &str| match text {
        _ if is_number(text) => Some((to_float(text), false)),
        _ if text.eq_ignore_ascii_case("true") => Some((1., true)),
        _ if text.eq_ignore_ascii_case("false") => Some((0., true)),
        _ => None,
    };
    match (number(a), number(b)) {
        (Some((a, false)), Some((b, false))) => a.partial_cmp(&b).unwrap_or(Ordering::Greater),
        (Some((a, _)), Some((b, _))) if (a != 0.) == (b != 0.) => Ordering::Equal,
        (Some(_), Some(_)) => Ordering::Greater,
        _ => a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()),
    }
}
/// In the first game, `True` is 1 wherever a number is needed.
fn older_number(text: &str) -> f64 {
    if text.eq_ignore_ascii_case("true") {
        1.
    } else {
        to_float(text)
    }
}

/// A stored variable keeps the type it was assigned.
#[derive(Clone, Debug)]
pub(super) enum Variable {
    Text(Rc<str>),
    Int(u32),
    Float(f32),
}
impl Variable {
    pub(super) fn read(&self, want: Want) -> Value {
        match (self, want) {
            (Self::Text(s), Want::Text) => Value::Text(s.clone()),
            // Stored numbers have 32-bit precision, even when read from text.
            (Self::Text(s), Want::Float) => Value::Float(f64::from(to_float(s) as f32)),
            (Self::Text(s), Want::Int) => Value::Int(to_int(s)),
            (Self::Int(n), Want::Float) => Value::Float(*n as f32 as f64),
            (Self::Int(n), _) => Value::Int(*n).to(want),
            (Self::Float(n), _) => Value::Float(*n as f64).to(want),
            (_, Want::Nothing) => Value::default(),
        }
    }
}
impl From<Value> for Variable {
    fn from(value: Value) -> Self {
        match value {
            Value::Text(s) => Self::Text(s),
            Value::Int(n) => Self::Int(n),
            Value::Float(n) => Self::Float(n as f32),
        }
    }
}

impl Value {
    pub(super) fn to(self, want: Want) -> Self {
        match (self, want) {
            // The original reads text with 32-bit precision, so that a field
            // equals a variable of the same value.
            (Self::Text(s), Want::Float) => Self::Float(f64::from(to_float(&s) as f32)),
            (Self::Text(s), Want::Int) => Self::Int(to_int(&s)),
            (Self::Int(n), Want::Text) => Self::Text((n as i32).to_string().into()),
            // Unsigned, so ~0 becomes 4294967295 here and -1 as text.
            (Self::Int(n), Want::Float) => Self::Float(f64::from(n)),
            (Self::Float(n), Want::Text) => Self::Text(format_g(n).into()),
            (Self::Float(n), Want::Int) => Self::Int(truncate(n)),
            (value, _) => value,
        }
    }
}

/// The type an expression produces naturally, if it has one.
fn natural(expr: &Expr) -> Option<Want> {
    match expr {
        Expr::Variable(..) | Expr::Field(..) => None,
        Expr::Int(_)
        | Expr::Both(..)
        | Expr::Either(..)
        | Expr::SameText(..)
        | Expr::Same(..)
        | Expr::Not(_)
        | Expr::Complement(_)
        | Expr::New(_) => Some(Want::Int),
        Expr::Float(_) | Expr::Negate(_) => Some(Want::Float),
        Expr::Binary(op, ..) => Some(match op {
            Op::Add | Op::Sub | Op::Mul | Op::Div => Want::Float,
            _ => Want::Int,
        }),
        Expr::Update(op, ..) => Some(operand(*op)),
        Expr::Assign(target, value) => match **target {
            Expr::Variable(..) => natural(value),
            _ => Some(Want::Text),
        },
        Expr::Choose(_, yes, _) => natural(yes),
        Expr::Text(_)
        | Expr::Tag(_)
        | Expr::Word(_)
        | Expr::Join(..)
        | Expr::List(_)
        | Expr::Call(..)
        | Expr::Method(..) => Some(Want::Text),
    }
}
fn operand(op: Op) -> Want {
    match op {
        Op::Mod | Op::And | Op::Or | Op::Xor | Op::Shl | Op::Shr => Want::Int,
        _ => Want::Float,
    }
}
fn constant_number(text: &str) -> f64 {
    match to_float(text) {
        0. if text.eq_ignore_ascii_case("true") => 1.,
        n => n,
    }
}
fn math(op: Op, a: f64, b: f64) -> f64 {
    match op {
        Op::Add => a + b,
        Op::Sub => a - b,
        Op::Mul => a * b,
        _ => a / b,
    }
}
fn bits(op: Op, a: u32, b: u32) -> u32 {
    match op {
        Op::Mod => a.checked_rem(b).unwrap_or(0),
        Op::And => a & b,
        Op::Or => a | b,
        Op::Xor => a ^ b,
        // The processor uses the low five bits of the shift.
        Op::Shl => a.wrapping_shl(b),
        _ => a.wrapping_shr(b),
    }
}

impl<H: Objects> Vm<H> {
    pub(super) fn text(&mut self, expr: &Expr) -> Rc<str> {
        match self.eval(expr, Want::Text) {
            Value::Text(s) => s,
            _ => unreachable!("text was requested"),
        }
    }
    /// Whether something is worked out as a number. In the first game all
    /// variables are text.
    fn is_text(&self, expr: &Expr) -> bool {
        let is_kept = matches!(expr, Expr::Assign(..) | Expr::Update(..));
        self.language == Language::First
            && (is_kept || matches!(natural(expr), None | Some(Want::Text)))
    }
    fn compare(&mut self, a: &Expr, b: &Expr) -> Option<Ordering> {
        if self.is_text(a) && self.is_text(b) {
            let a = self.text(a);
            return Some(compare_texts(&a, &self.next_text(b)));
        }
        let a = self.float(a);
        a.partial_cmp(&self.float(b))
    }
    fn float(&mut self, expr: &Expr) -> f64 {
        if self.is_text(expr) {
            return older_number(&self.text(expr));
        }
        match self.eval(expr, Want::Float) {
            Value::Float(n) => n,
            _ => unreachable!("a float was requested"),
        }
    }
    fn int(&mut self, expr: &Expr) -> u32 {
        if self.is_text(expr) {
            return truncate(older_number(&self.text(expr)));
        }
        match self.eval(expr, Want::Int) {
            Value::Int(n) => n,
            _ => unreachable!("an integer was requested"),
        }
    }
    /// Text that is not a number is false, as in Torque.
    fn truth(&mut self, expr: &Expr) -> bool {
        match natural(expr) {
            Some(Want::Int) => self.int(expr) != 0,
            _ => self.float(expr) != 0.,
        }
    }
    fn name_with(&mut self, name: &Name, index: &Option<Box<Expr>>) -> Name {
        match index {
            None => name.clone(),
            Some(index) => {
                let mut full = String::from(&**name);
                full.push_str(&self.text(index).to_ascii_lowercase());
                self.last = full.into();
                self.last.clone()
            }
        }
    }
    fn index_text(&mut self, index: &Option<Box<Expr>>) -> Rc<str> {
        match index {
            Some(index) => self.text(index),
            None => "".into(),
        }
    }

    pub(super) fn eval(&mut self, expr: &Expr, want: Want) -> Value {
        let value = match expr {
            Expr::Int(n) => Value::Int(*n),
            Expr::Float(n) => Value::Float(*n),
            Expr::Text(s) | Expr::Word(s) => match want {
                Want::Float | Want::Int => Value::Float(constant_number(s)),
                _ => Value::Text(s.clone()),
            },
            Expr::Tag(s) => Value::Text(self.tags.add(s)),
            Expr::Variable(..) if want == Want::Nothing => return Value::default(),
            Expr::Variable(name, index) => {
                let name = self.name_with(name, index);
                match self.variable(&name) {
                    Some(v) => v.read(want),
                    None => Value::default(),
                }
            }
            Expr::Field(object, name, index) => {
                let index = self.index_text(index);
                let object = self.text(object);
                match self.host.find(&object) {
                    Some(id) => Value::Text(H::field(self, id, name, &index)),
                    None => Value::default(),
                }
            }
            Expr::Assign(target, value) => self.assign(target, value, want),
            Expr::Update(op, target, value) => self.update(*op, target, value),
            Expr::Binary(op, a, b)
                if self.language == Language::First && natural(expr) == Some(Want::Float) =>
            {
                let a = self.float(a);
                Value::Float(math(*op, a, self.float(b)))
            }
            Expr::Binary(op, a, b)
                if self.language == Language::First && operand(*op) == Want::Float =>
            {
                let order = self.compare(a, b);
                self.last = "".into();
                Value::Int(u32::from(order.is_some_and(|order| match op {
                    Op::Less => order.is_lt(),
                    Op::LessEqual => order.is_le(),
                    Op::Greater => order.is_gt(),
                    _ => order.is_ge(),
                })))
            }
            // Torque evaluates the right side first. It matters when both
            // sides call something like getRandom.
            Expr::Binary(op, a, b) => {
                if natural(expr) == Some(Want::Float) {
                    let b = self.float(b);
                    Value::Float(math(*op, self.float(a), b))
                } else if operand(*op) == Want::Int {
                    let b = self.int(b);
                    Value::Int(bits(*op, self.int(a), b))
                } else {
                    let b = self.float(b);
                    let a = self.float(a);
                    Value::Int(u32::from(match op {
                        Op::Equal => a == b,
                        Op::Unequal => a != b,
                        Op::Less => a < b,
                        Op::LessEqual => a <= b,
                        Op::Greater => a > b,
                        _ => a >= b,
                    }))
                }
            }
            // In the first game, "True" counts here as well.
            Expr::Both(a, b) if self.language == Language::First => {
                Value::Int(u32::from(self.truth(a) && self.truth(b)))
            }
            Expr::Either(a, b) if self.language == Language::First => {
                Value::Int(u32::from(self.truth(a) || self.truth(b)))
            }
            // These return an operand, not always 0 or 1.
            Expr::Both(a, b) => match self.int(a) {
                0 => Value::Int(0),
                _ => Value::Int(self.int(b)),
            },
            Expr::Either(a, b) => match self.int(a) {
                0 => Value::Int(self.int(b)),
                n => Value::Int(n),
            },
            Expr::SameText(same, a, b) => {
                let a = self.text(a);
                let equal = a.eq_ignore_ascii_case(&self.next_text(b));
                self.last = "".into();
                Value::Int(u32::from(equal == *same))
            }
            Expr::Same(same, a, b) => {
                let order = self.compare(a, b);
                self.last = "".into();
                Value::Int(u32::from(order.is_some_and(Ordering::is_eq) == *same))
            }
            Expr::List(values) => {
                let values = values.iter().map(|value| self.text(value));
                Value::Text(values.collect::<Vec<_>>().join("\t").into())
            }
            Expr::Join(between, a, b) => {
                let mut text = String::from(&*self.text(a));
                text.extend(between);
                text.push_str(&self.next_text(b));
                Value::Text(text.into())
            }
            Expr::Negate(a) => Value::Float(-self.float(a)),
            Expr::Not(a) => Value::Int(u32::from(!self.truth(a))),
            Expr::Complement(a) => Value::Int(!self.int(a)),
            Expr::Choose(test, yes, no) => {
                let chosen = if self.truth(test) { yes } else { no };
                return self.eval(chosen, want);
            }
            Expr::Call(namespace, name, args) => {
                let args = self.arguments(args);
                self.call_named(namespace.as_ref(), name, &args)
                    .returned(want)
            }
            Expr::Method(name, args) => {
                let args = self.arguments(args);
                self.call_on(&args[0].clone(), name, &args).returned(want)
            }
            Expr::New(object) => Value::Int(self.create(object, None).unwrap_or(0)),
        };
        // Text that a call returns counts even if a number is wanted.
        if let Value::Text(text) = &value {
            self.last = text.clone();
        }
        let value = value.to(want);
        if let Value::Text(text) = &value {
            self.last = text.clone();
        }
        value
    }
    /// Text that the original puts behind other text, so it starts out empty.
    fn next_text(&mut self, expr: &Expr) -> Rc<str> {
        self.last = "".into();
        self.text(expr)
    }
    /// Arguments have their own place and leave the last text alone.
    fn arguments(&mut self, args: &[Expr]) -> Vec<Rc<str>> {
        let last = self.last.clone();
        let args = args.iter().map(|arg| self.next_text(arg)).collect();
        self.last = last;
        args
    }
    fn assign(&mut self, target: &Expr, value: &Expr, want: Want) -> Value {
        match target {
            Expr::Variable(name, index) => {
                let kind = match natural(value) {
                    _ if self.language == Language::First => Want::Text,
                    Some(kind) => kind,
                    None if want != Want::Nothing => want,
                    None => Want::Text,
                };
                let value = self.eval(value, kind);
                let name = self.name_with(name, index);
                self.set_variable(&name, value.clone().into());
                value
            }
            Expr::Field(object, name, index) => {
                let value = self.text(value);
                let index = self.index_text(index);
                let object = self.text(object);
                if let Some(id) = self.host.find(&object) {
                    H::set_field(self, id, name, &index, &value);
                }
                Value::Text(value)
            }
            _ => unreachable!("the parser only assigns variables and fields"),
        }
    }
    fn update(&mut self, op: Op, target: &Expr, value: &Expr) -> Value {
        let kind = operand(op);
        let value = match kind {
            Want::Int => Value::Int(self.int(value)),
            _ => Value::Float(self.float(value)),
        };
        let apply = |old: Value| match (old, value) {
            (Value::Float(a), Value::Float(b)) => Value::Float(math(op, a, b)),
            (Value::Int(a), Value::Int(b)) => Value::Int(bits(op, a, b)),
            _ => unreachable!("both sides were converted"),
        };
        match target {
            Expr::Variable(name, index) => {
                let name = self.name_with(name, index);
                let old = self.variable(&name).map(|v| v.read(kind));
                let new = apply(old.unwrap_or_else(|| Value::default().to(kind)));
                self.set_variable(&name, new.clone().into());
                new
            }
            Expr::Field(object, name, index) => {
                let index = self.index_text(index);
                let object = self.text(object);
                let id = self.host.find(&object);
                let old = match id {
                    Some(id) => Value::Text(H::field(self, id, name, &index)),
                    None => Value::default(),
                };
                let new = apply(old.to(kind));
                if let Some(id) = id {
                    let text = new.clone().into_text();
                    H::set_field(self, id, name, &index, &text);
                }
                new
            }
            _ => unreachable!("the parser only assigns variables and fields"),
        }
    }
    /// The object is registered after its own fields are set, and before its
    /// children exist.
    fn create(&mut self, object: &Object, group: Option<u32>) -> Option<u32> {
        let last = self.last.clone();
        let class = self.next_text(&object.class);
        let name = self.next_text(&object.name);
        self.last = last;
        let args = self.arguments(&object.args);
        if self.no_calls {
            return None;
        }
        let id = H::create(
            self,
            &Creation {
                class: &class,
                name: &name,
                parent: object.parent.as_deref(),
                args: &args,
                datablock: object.datablock,
            },
        )?;
        for (field, index, value) in &object.fields {
            let value = self.text(value);
            let index = match index {
                Some(index) => self.text(index),
                None => "".into(),
            };
            H::set_field(self, id, field, &index, &value);
        }
        if !H::add(self, id, group) {
            return None;
        }
        for child in &object.children {
            self.create(child, Some(id));
        }
        Some(id)
    }

    pub(super) fn run(&mut self, statements: &[Statement]) -> Flow {
        for statement in statements {
            if !self.spend() {
                return Flow::Return("".into());
            }
            match self.step(statement) {
                Flow::Next => {}
                flow => return flow,
            }
        }
        Flow::Next
    }
    fn step(&mut self, statement: &Statement) -> Flow {
        match statement {
            Statement::Expr(expr) => {
                self.eval(expr, Want::Nothing);
            }
            Statement::If(test, yes, no) => {
                let chosen = if self.truth(test) { yes } else { no };
                return self.run(chosen);
            }
            Statement::Switch {
                value,
                text,
                cases,
                default,
            } => {
                // Torque compiles this to a chain of ifs, so the value is
                // evaluated again for every label.
                for (labels, body) in cases {
                    for label in labels {
                        let found = if *text {
                            let value = self.text(value);
                            let found = value.eq_ignore_ascii_case(&self.next_text(label));
                            self.last = "".into();
                            found
                        } else {
                            let label = self.float(label);
                            self.float(value) == label
                        };
                        if found {
                            return self.run(body);
                        }
                    }
                }
                return self.run(default);
            }
            Statement::Loop {
                start,
                test,
                step,
                body,
                body_first,
            } => {
                if let Some(start) = start {
                    self.eval(start, Want::Nothing);
                }
                let mut skip_test = *body_first;
                while self.spend() {
                    if !skip_test && !test.as_ref().is_none_or(|test| self.truth(test)) {
                        break;
                    }
                    skip_test = false;
                    match self.run(body) {
                        Flow::Break => break,
                        Flow::Return(value) => return Flow::Return(value),
                        Flow::Next | Flow::Continue => {}
                    }
                    if let Some(step) = step {
                        self.eval(step, Want::Nothing);
                    }
                }
            }
            Statement::Break => return Flow::Break,
            Statement::Continue => return Flow::Continue,
            Statement::Return(value) => {
                return Flow::Return(match value {
                    Some(value) => self.text(value),
                    None => self.last.clone(),
                })
            }
            Statement::Numbered(name, number, text) => {
                self.numbered.insert(name.clone(), (*number, text.clone()));
                if let Some(text) = text.clone().filter(|text| !text.is_empty()) {
                    self.number_texts.insert(*number, text);
                }
            }
            Statement::Function(function) => {
                if !self.no_calls {
                    self.define(function);
                }
            }
        }
        Flow::Next
    }
    /// Count one step. False once the current callback has run for too long.
    fn spend(&mut self) -> bool {
        if self.steps == 0 {
            if !self.halted {
                self.halted = true;
                self.print(Level::Error, "Script stopped: it ran for too long.".into());
            }
            return false;
        }
        self.steps -= 1;
        !self.halted
    }
}
