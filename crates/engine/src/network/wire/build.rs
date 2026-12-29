//! Records from a source that knows the value of each field.
use super::*;

/// What a layout wants to know.
pub struct Ask {
    /// The layout it is in, which can be that of a parent class.
    pub layout: &'static str,
    pub name: &'static str,
    /// The letter of its type.
    pub kind: char,
    /// How often this name came before.
    pub nth: usize,
    /// Which repeat of a group this is.
    pub slot: usize,
    /// The answer decides whether something is sent at all.
    pub optional: bool,
}
type Source<'a> = &'a dyn Fn(&Ask) -> Option<Value>;

/// Values that are only sent together: a group with a flag in front of it, or
/// everything that has none.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    /// The same for every object of a class.
    pub key: (usize, u32),
    pub fields: Vec<(&'static str, Value)>,
}
#[derive(Default)]
pub struct Built {
    class: &'static str,
    /// The first holds what every message must have. The others are optional.
    pub units: Vec<Unit>,
    /// The unit of each field, in the order of the layout.
    order: Vec<usize>,
    /// Names that got a zero because the source had no value.
    pub missing: Vec<&'static str>,
}
impl Built {
    /// A message with some of the units.
    pub fn record(&self, wanted: impl Fn(&Unit) -> bool) -> Record {
        let mut units: Vec<_> = self.units.iter().map(|unit| unit.fields.iter()).collect();
        let wanted: Vec<_> = self.units.iter().map(wanted).collect();
        let mut fields = Vec::new();
        for &unit in &self.order {
            let field = units[unit].next().expect("a field");
            if unit == 0 || wanted[unit] {
                fields.push(field.clone());
            }
        }
        Record {
            class: self.class,
            fields,
        }
    }
}

/// Fill a layout. A group is left out if its first field has no value. Others
/// without a value become zero.
pub fn build(protocol: u32, class: &'static str, new: bool, source: Source<'_>) -> Built {
    let mut building = Building {
        protocol,
        layout: class,
        new,
        slot: 0,
        source,
        built: Built {
            class,
            units: vec![Unit {
                key: (0, 0),
                fields: Vec::new(),
            }],
            ..Built::default()
        },
        unit: 0,
        names: HashMap::new(),
    };
    building.layout(class);
    building.built
}
struct Building<'a> {
    protocol: u32,
    layout: &'static str,
    new: bool,
    slot: usize,
    source: Source<'a>,
    built: Built,
    unit: usize,
    /// How often each name came so far, and its last value.
    names: HashMap<&'static str, (usize, u32)>,
}
impl Building<'_> {
    fn ask(&self, name: &'static str, kind: char, optional: bool) -> Option<Value> {
        (self.source)(&Ask {
            layout: self.layout,
            name,
            kind,
            nth: self.count(name),
            slot: self.slot,
            optional,
        })
    }
    fn count(&self, name: &str) -> usize {
        self.names.get(name).map_or(0, |(count, _)| *count)
    }
    fn value(&self, name: &str) -> u32 {
        self.names.get(name).map_or(0, |(_, last)| *last)
    }
    fn push(&mut self, name: &'static str, value: Value) {
        let known = self.names.entry(name).or_default();
        known.0 += 1;
        known.1 = match &value {
            Value::Number(n) => *n as u32,
            Value::Word(n) | Value::Tag(n) => *n,
            _ => 0,
        };
        self.built.units[self.unit].fields.push((name, value));
        self.built.order.push(self.unit);
    }
    /// Run something in a unit of its own, unless one is open.
    fn in_unit(&mut self, key: (usize, u32), run: impl FnOnce(&mut Self)) {
        if self.unit != 0 {
            return run(self);
        }
        self.unit = self.built.units.len();
        self.built.units.push(Unit {
            key,
            fields: Vec::new(),
        });
        run(self);
        self.unit = 0;
    }
    /// Whether a group has anything to say. Its first field decides. If there
    /// are only groups in it, those decide for themselves.
    fn has(&self, steps: &[Step]) -> bool {
        let first = steps.iter().find_map(|step| match step {
            Step::Field(field) => Some(self.ask(field.name, field.kind, true).is_some()),
            Step::Named(name, _) if self.protocol == FIRST => {
                Some(self.ask(name, 'b', true).is_some())
            }
            Step::Code(name) if self.protocol == FIRST => self.has_first(name),
            _ => None,
        });
        first.unwrap_or_else(|| {
            steps.iter().any(|step| match step {
                Step::Repeat(_, body) => is_group(body) || self.has(body),
                Step::Either(yes, no) => self.has(yes) || self.has(no),
                _ => false,
            })
        })
    }
    fn layout(&mut self, class: &'static str) {
        let layout = &table(self.protocol).layouts[class];
        if let Some(parent) = layout.parent {
            self.layout(parent);
        }
        self.layout = class;
        self.steps(&layout.steps);
    }
    fn group(&mut self, steps: &[Step]) {
        if is_group(steps) {
            return self.steps(steps);
        }
        let key = (steps.as_ptr() as usize, self.slot as u32);
        self.in_unit(key, |own| own.steps(steps));
    }
    fn steps(&mut self, steps: &[Step]) {
        for step in steps {
            match step {
                Step::Field(field) => {
                    for nth in 0..field.count {
                        if field.optional {
                            let nth = self.slot as u32 * 32 + nth;
                            let key = (field as *const Field as usize, nth);
                            self.in_unit(key, |own| own.field(field));
                        } else {
                            self.field(field);
                        }
                    }
                }
                Step::Named(name, body) => {
                    let on = self.ask(name, 'b', false).unwrap_or(Value::Number(0.));
                    let is_on = on != Value::Number(0.);
                    self.push(name, on);
                    if is_on {
                        self.steps(body);
                    }
                }
                Step::Either(yes, no) => {
                    // Where both would do, the first is for new objects.
                    if self.has(yes) && (self.new || !self.has(no)) {
                        self.group(yes);
                    } else if self.protocol == FIRST {
                        // Without the first, the second always comes.
                        self.steps(no);
                    } else if self.has(no) {
                        self.group(no);
                    }
                }
                Step::Repeat(count, body) => {
                    let count = match count {
                        Count::Fixed(n) => *n,
                        Count::Field(name) => self.value(name),
                    };
                    for slot in 0..count {
                        self.slot = slot as usize;
                        self.steps(body);
                    }
                    self.slot = 0;
                }
                Step::When(name, values, body) => {
                    let value = match *name {
                        "protocol" => self.protocol,
                        _ => self.value(name),
                    };
                    if values.contains(&value) {
                        self.steps(body);
                    }
                }
                Step::New(new, body) if *new == self.new => self.steps(body),
                Step::Code("slot") => self.push("slot", Value::Number(self.slot as f64)),
                Step::Code("direct") => {
                    let direct = self.ask("direct", 'b', false);
                    self.push("direct", direct.unwrap_or(Value::Number(0.)));
                }
                Step::Code("control") => {
                    if let Some(state) = self.ask("state", 'r', false) {
                        self.push("state", state);
                    }
                }
                Step::Code("wheels") => {
                    while let Some(wheel) = self.ask("wheel", 'w', false) {
                        self.push("wheel", wheel);
                    }
                }
                Step::Code(name) if self.protocol == FIRST => self.first(name),
                Step::New(..) | Step::While(_) | Step::Unless(..) | Step::Code(_) => {}
            }
        }
    }
    /// Whether a special part of the first Tribes has anything to say. None if
    /// what follows decides.
    fn has_first(&self, name: &'static str) -> Option<bool> {
        match name {
            "slot" => None,
            "datablock" | "explosion" => Some(self.ask(name, 'i', true).is_some()),
            "muzzle" | "lights" | "checksum" => Some(false),
            _ => {
                let steps = &table(FIRST).layouts.get(name)?.steps;
                Some(self.has(steps))
            }
        }
    }
    fn first(&mut self, name: &'static str) {
        match name {
            "datablock" | "explosion" => {
                let number = self.ask(name, 'i', false);
                self.push(name, number.unwrap_or(Value::Number(0.)));
            }
            "muzzle" => {
                for _ in 0..3 {
                    if let Some(word) = self.ask("position", 'w', true) {
                        self.push("position", word);
                    }
                }
            }
            "checksum" => {
                if let Some(sum) = self.ask(name, 'w', true) {
                    self.push(name, sum);
                }
            }
            "explode" => {
                let class = layout_of(FIRST, "explode.", self.built.class);
                if let Some(class) = class {
                    self.inner(class);
                }
            }
            _ if table(FIRST).layouts.contains_key(name) => self.inner(name),
            _ => {}
        }
    }
    /// A layout inside of another one.
    fn inner(&mut self, class: &'static str) {
        let own = self.layout;
        self.layout(class);
        self.layout = own;
    }
    fn field(&mut self, field: &Field) {
        let value = self.ask(field.name, field.kind, field.optional);
        if value.is_none() && !field.optional {
            self.built.missing.push(field.name);
        }
        let value = value.unwrap_or(match field.kind {
            _ if field.optional => Value::None,
            'S' => Value::Text(String::new()),
            'w' => Value::Word(0),
            'c' => Value::Color([0; 4]),
            'n' | 'P' | 'Q' | 'O' | 'x' | 'v' | 'r' => Value::Place([0.; 3]),
            'T' => Value::Pose([0.; 7]),
            _ => Value::Number(0.),
        });
        self.push(field.name, field.rounded(value));
    }
}
/// If there is nothing in it but other groups.
fn is_group(steps: &[Step]) -> bool {
    steps.iter().all(|step| match step {
        Step::Either(..) => true,
        Step::Repeat(_, body) => is_group(body),
        _ => false,
    })
}
impl Field {
    /// Round to what the other side gets, so that a change too small to be sent
    /// is none.
    fn rounded(&self, value: Value) -> Value {
        match (self.kind, value) {
            ('f' | 'g', Value::Number(n)) => {
                let most = ((1u64 << self.width) - 1) as f64;
                let low = if self.kind == 'g' { -1. } else { 0. };
                let part = ((n - self.offset) / self.scale - low) / (1. - low);
                let part = (part.clamp(0., 1.) * most + 0.02).floor() / most;
                Value::Number((part * (1. - low) + low) * self.scale + self.offset)
            }
            (_, value) => value,
        }
    }
}
