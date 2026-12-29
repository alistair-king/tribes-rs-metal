//! Reads and writes the bit layouts in `wire.txt`. The table is the only place
//! that knows them. The first Tribes has a table of its own.
mod build;
mod first;

mod write;

pub use build::{build, Ask, Built, Unit};
pub use first::{data_class, MARKS, NO_DATA};
#[cfg(test)]
pub use write::lies;
pub use write::{class_number, known_class, write};

use super::bits::{Read, Reader};
use super::Move;
use std::{collections::HashMap, sync::LazyLock};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// An optional value that wasn't sent.
    None,
    Number(f64),
    /// 32 bits. The user of the field knows if they are a fraction.
    Word(u32),
    Text(String),
    /// The number of a text both sides know.
    Tag(u32),
    /// A place or a direction.
    Place([f32; 3]),
    /// A place, then a turn as X, Y, Z and W.
    Pose([f32; 7]),
    Color([u8; 4]),
    Move(Move),
    Record(Box<Record>),
}

/// The values of one datablock, object, event or packet in their order.
/// Repeated values have the same name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    pub class: &'static str,
    pub fields: Vec<(&'static str, Value)>,
}
impl Record {
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Value> {
        let named = self.fields.iter().filter(move |field| field.0 == name);
        named.map(|field| &field.1)
    }
    pub fn get(&self, name: &str) -> Option<&Value> {
        let found = self.fields.iter().find(|field| field.0 == name)?;
        (found.1 != Value::None).then_some(&found.1)
    }
    pub fn int(&self, name: &str) -> Option<i64> {
        match self.get(name)? {
            Value::Number(n) => Some(*n as i64),
            Value::Word(n) | Value::Tag(n) => Some((*n).into()),
            _ => None,
        }
    }
    /// Whether this part came at all, also without a value.
    pub fn has(&self, name: &str) -> bool {
        self.fields.iter().any(|field| field.0 == name)
    }
    pub fn flag(&self, name: &str) -> bool {
        self.int(name).is_some_and(|n| n != 0)
    }
    pub fn float(&self, name: &str) -> Option<f32> {
        match self.get(name)? {
            Value::Number(n) => Some(*n as f32),
            Value::Word(n) => Some(f32::from_bits(*n)),
            _ => None,
        }
    }
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }
    /// A place, or three fractions with the same name.
    pub fn place(&self, name: &str) -> Option<[f32; 3]> {
        if let Value::Place(place) = self.get(name)? {
            return Some(*place);
        }
        let mut place = [0.; 3];
        for (n, value) in place.iter_mut().zip(self.all(name)) {
            let Value::Word(bits) = value else {
                return None;
            };
            *n = f32::from_bits(*bits);
        }
        Some(place)
    }
    fn last(&self, name: &str) -> Read<u32> {
        let found = self.fields.iter().rev().find(|field| field.0 == name);
        match found {
            Some((_, Value::Number(n))) => Ok(*n as u32),
            Some((_, Value::Word(n))) => Ok(*n),
            _ => Err(format!("{} needs {name}", self.class)),
        }
    }
}

/// From the file name of a model to its number of wheels.
pub type Wheels = Box<dyn Fn(&str) -> Option<usize>>;

/// What earlier messages said, as far as later ones can't be read without it.
#[derive(Default)]
pub struct Known {
    pub protocol: u32,
    pub datablocks: HashMap<u32, Record>,
    /// The class and datablock of each object.
    pub ghosts: HashMap<u32, Ghost>,
    /// Places are sent as steps from here.
    pub origin: [f32; 3],
    /// The datablock of the object that is being read.
    pub datablock: Option<u32>,
    /// The object that the connection controls. That is the player also while
    /// they steer something else.
    pub control: Option<u32>,
    /// Whether it is the object that is being read.
    pub direct: bool,
    /// How many wheels a model has.
    pub wheels: Option<Wheels>,
    /// In the first Tribes, how many datablocks there are of each kind.
    pub counts: HashMap<u32, u32>,
    /// Both sides speak version 1.40 of it.
    pub is_1_40: bool,
    /// And how many lights each building has.
    pub lights: HashMap<u32, u32>,
    /// The object that is being read.
    pub object: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct Ghost {
    pub class: &'static str,
    pub datablock: Option<u32>,
}

/// More repeats than this can only be a mistake.
const MANY: u32 = 1 << 17;

struct Layout {
    parent: Option<&'static str>,
    steps: Vec<Step>,
}
enum Step {
    Field(Field),
    Either(Vec<Step>, Vec<Step>),
    /// A flag with a name, then the steps if it is set.
    Named(&'static str, Vec<Step>),
    Repeat(Count, Vec<Step>),
    While(Vec<Step>),
    When(&'static str, Vec<u32>, Vec<Step>),
    /// If a value is not this one.
    Unless(&'static str, u32, Vec<Step>),

    /// If the object is new, or if it is not.
    New(bool, Vec<Step>),
    Code(&'static str),
}
enum Count {
    Fixed(u32),
    Field(&'static str),
}
struct Field {
    name: &'static str,
    optional: bool,
    count: u32,
    kind: char,
    width: usize,
    scale: f64,
    offset: f64,
}

#[derive(Default)]
struct Table {
    layouts: HashMap<&'static str, Layout>,
    /// For each list, protocol 48 and then the later one.
    classes: [[Classes; 2]; 3],
}
/// The lists of classes that have numbers.
#[derive(Clone, Copy)]
pub enum List {
    Objects,
    Datablocks,
    Events,
}
#[derive(Default)]
struct Classes {
    names: Vec<&'static str>,
    numbers: HashMap<&'static str, u32>,
}
/// Stands for the protocol of the first Tribes.
pub const FIRST: u32 = 1;
static TABLE: LazyLock<Table> = LazyLock::new(|| Table::parse(include_str!("wire.txt")));
static FIRST_TABLE: LazyLock<Table> =
    LazyLock::new(|| Table::parse(include_str!("../first/wire.txt")));
fn table(protocol: u32) -> &'static Table {
    if protocol == FIRST {
        &FIRST_TABLE
    } else {
        &TABLE
    }
}

pub fn object_class(protocol: u32, number: u32) -> Read<&'static str> {
    class(List::Objects, protocol, number)
}
/// What is sent about an object of this class to the player who steers it.
pub fn control_layout(protocol: u32, class: &str) -> Option<&'static str> {
    layout_of(protocol, "control.", class)
}
/// The layout of a part of a class.
fn layout_of(protocol: u32, part: &str, class: &str) -> Option<&'static str> {
    let mut layouts = table(protocol).layouts.keys().copied();
    layouts.find(|name| name.strip_prefix(part) == Some(class))
}
pub fn datablock_class(protocol: u32, number: u32) -> Read<&'static str> {
    class(List::Datablocks, protocol, number)
}
/// Whether a layout is another one, or belongs to a class that has it as parent.
pub fn is_a(protocol: u32, class: &str, other: &str) -> bool {
    let layouts = &table(protocol).layouts;
    let parent = |class: &&str| layouts.get(class).and_then(|layout| layout.parent);
    std::iter::successors(Some(class), parent).any(|class| class == other)
}
pub fn event_class(protocol: u32, number: u32) -> Read<&'static str> {
    class(List::Events, protocol, number)
}
fn classes(list: List, protocol: u32) -> &'static Classes {
    &table(protocol).classes[list as usize][usize::from(protocol != 48)]
}
fn class(list: List, protocol: u32, number: u32) -> Read<&'static str> {
    let name = classes(list, protocol).names.get(number as usize).copied();
    let name = name.filter(|name| !name.is_empty());
    name.ok_or_else(|| format!("there is no class {number}"))
}

impl Table {
    fn parse(text: &'static str) -> Self {
        let mut table = Self::default();
        let mut lines = text
            .lines()
            .map(|line| line.split('#').next().unwrap_or(""))
            .filter(|line| !line.trim().is_empty())
            .peekable();
        while let Some(line) = lines.next() {
            let mut words = line.split_ascii_whitespace();
            let name = words.next().expect("a word");
            let list = match name {
                "objects" => List::Objects,
                "datablocks" => List::Datablocks,
                "events" => List::Events,
                _ => {
                    let mut body = Vec::new();
                    while let Some(line) = lines.next_if(|line| line.starts_with(' ')) {
                        body.extend(line.split_ascii_whitespace());
                    }
                    let mut body = body.into_iter();
                    let steps = steps(&mut body).0;
                    let parent = words.nth(1);
                    table.layouts.insert(name, Layout { parent, steps });
                    continue;
                }
            };
            for word in words {
                let (only, name) = match word.split_once(':') {
                    Some((only, name)) => (Some(only), name),
                    None => (None, word),
                };
                for (classes, protocol) in table.classes[list as usize].iter_mut().zip(["48", "51"])
                {
                    // In the first Tribes, numbers have gaps.
                    let number = only.filter(|only| !matches!(*only, "48" | "51"));
                    if let Some(number) = number.map(|n| n.parse::<usize>().expect("a number")) {
                        let end = classes.names.len().max(number + 1);
                        classes.names.resize(end, "");
                        classes.names[number] = name;
                        classes.numbers.insert(name, number as u32);
                    } else if only.is_none_or(|only| only == protocol) {
                        let number = classes.names.len() as u32;

                        classes.numbers.entry(name).or_insert(number);
                        classes.names.push(name);
                    }
                }
            }
        }
        table
    }
}
/// Everything up to the end of the group, and if a `|` ended it.
fn steps(words: &mut dyn Iterator<Item = &'static str>) -> (Vec<Step>, bool) {
    let mut list = Vec::new();
    while let Some(word) = words.next() {
        let Some(head) = word.strip_suffix('{') else {
            match word {
                "}" => return (list, false),
                "|" => return (list, true),
                _ => list.push(match word.strip_prefix('@') {
                    Some(code) => Step::Code(code),
                    None => Step::Field(Field::parse(word)),
                }),
            }
            continue;
        };
        let (body, more) = steps(words);
        list.push(match head {
            "?" if more => Step::Either(body, steps(words).0),
            "?" => Step::Either(body, Vec::new()),
            "~" => Step::While(body),
            "@initial" => Step::New(true, body),
            "@update" => Step::New(false, body),
            _ if head.ends_with('?') => Step::Named(head.trim_end_matches('?'), body),
            _ => match (head.strip_prefix('*'), head.split_once('=')) {
                (Some(count), _) => {
                    let fixed = count.parse().map(Count::Fixed);
                    Step::Repeat(fixed.unwrap_or(Count::Field(count)), body)
                }
                (_, Some((name, value))) if name.ends_with('!') => {
                    let value = value.parse().expect("a number");
                    Step::Unless(name.trim_end_matches('!'), value, body)
                }
                (_, Some((name, values))) => {
                    let values = values.split(',').map(|n| n.parse().expect("a number"));
                    Step::When(name, values.collect(), body)
                }
                _ => panic!("wire.txt: {word}"),
            },
        });
    }
    (list, false)
}
impl Field {
    fn parse(word: &'static str) -> Self {
        let bad = || panic!("wire.txt: {word}");
        let (name, kind) = word.split_once(':').unwrap_or_else(bad);
        let (name, count) = match name.split_once('[') {
            Some((name, count)) => (name, count.trim_end_matches(']').parse().unwrap()),
            None => (name, 1),
        };
        let (kind, offset) = kind.split_once('+').unwrap_or((kind, "0"));
        let (kind, scale) = kind.split_once('*').unwrap_or((kind, "1"));
        let letter = kind.chars().next().unwrap_or_else(|| panic!("{word}"));
        Self {
            name: name.trim_end_matches('?'),
            optional: name.ends_with('?'),
            count,
            kind: letter,
            width: kind[1..].parse().unwrap_or(0),
            scale: scale.parse().unwrap_or_else(|_| panic!("{word}")),
            offset: offset.parse().unwrap_or_else(|_| panic!("{word}")),
        }
    }
}

/// Read one thing with the layout `class`.
pub fn read(
    bits: &mut Reader<'_>,
    known: &mut Known,
    class: &'static str,
    new: bool,
) -> Read<Record> {
    let mut record = Record {
        class,
        fields: Vec::new(),
    };
    let mut reading = Reading {
        bits,
        known,
        new,
        slot: 0,
        record: &mut record,
    };
    reading.layout(class).map_err(|reason| {
        let near = reading.record.fields.last().map_or("", |field| field.0);
        format!("{class} after {near:?}: {reason}")
    })?;
    Ok(record)
}

struct Reading<'a, 'b> {
    bits: &'a mut Reader<'b>,
    known: &'a mut Known,
    new: bool,
    /// Which repeat of a group is being read.
    slot: u32,
    record: &'a mut Record,
}
impl Reading<'_, '_> {
    fn layout(&mut self, class: &str) -> Read<()> {
        let layout = table(self.known.protocol).layouts.get(class);

        let layout = layout.ok_or_else(|| format!("no layout for {class}"))?;
        if let Some(parent) = layout.parent {
            self.layout(parent)?;
        }
        self.steps(&layout.steps)
    }
    fn steps(&mut self, steps: &[Step]) -> Read<()> {
        for step in steps {
            match step {
                Step::Field(field) => self.field(field)?,
                Step::Either(yes, no) => {
                    let chosen = if self.bits.flag()? { yes } else { no };
                    self.steps(chosen)?;
                }
                Step::Named(name, body) => {
                    let on = self.bits.flag()?;
                    self.push(name, Value::Number(on.into()));
                    if on {
                        self.steps(body)?;
                    }
                }
                Step::Repeat(count, body) => {
                    let count = match count {
                        Count::Fixed(n) => *n,
                        Count::Field(name) => self.record.last(name)?,
                    };
                    if count > MANY {
                        return Err(format!("{count} repeats"));
                    }
                    for slot in 0..count {
                        self.slot = slot;
                        self.steps(body)?;
                    }
                }
                Step::While(body) => {
                    while self.bits.flag()? {
                        self.steps(body)?;
                    }
                }
                Step::When(name, values, body) => {
                    let value = match *name {
                        "protocol" => self.known.protocol,
                        _ => self.record.last(name)?,
                    };
                    if values.contains(&value) {
                        self.steps(body)?;
                    }
                }
                Step::Unless(name, value, body) => {
                    if self.record.last(name)? != *value {
                        self.steps(body)?;
                    }
                }
                Step::New(new, body) => {
                    if *new == self.new {
                        self.steps(body)?;
                    }
                }
                Step::Code(name) => self.code(name)?,
            }
        }
        Ok(())
    }
    fn push(&mut self, name: &'static str, value: Value) {
        self.record.fields.push((name, value));
    }
    fn field(&mut self, field: &Field) -> Read<()> {
        for _ in 0..field.count {
            let value = if field.optional && !self.bits.flag()? {
                Value::None
            } else {
                self.value(field)?
            };
            self.push(field.name, value);
        }
        Ok(())
    }
    fn value(&mut self, field: &Field) -> Read<Value> {
        let (bits, width) = (&mut *self.bits, field.width);
        let number: f64 = match field.kind {
            'b' => bits.int(1)?.into(),
            'y' => bits.int(8)?.into(),
            'i' => bits.int(width)?.into(),
            'j' => bits.int(self.known.count_bits(width))?.into(),
            'D' | 'H' => bits.int(11)?.into(),
            'G' => bits.int(10)?.into(),
            's' => bits.signed(width)?.into(),
            'f' => bits.part(width)?.into(),
            'g' => bits.both(width)?.into(),
            'w' => return Ok(Value::Word(bits.int(32)?)),
            'S' => return bits.text().map(Value::Text),
            'n' => return bits.direction(width).map(Value::Place),
            'x' | 'v' | 'r' => return first::way(bits, field).map(Value::Place),

            'P' => return bits.near(self.known.origin, 0.01).map(Value::Place),
            'Q' => return bits.near(self.known.origin, 0.5).map(Value::Place),
            'O' => {
                self.known.origin = bits.point()?;
                return Ok(Value::Place(self.known.origin));
            }
            'M' => return bits.movement().map(Value::Move),
            'T' => {
                let mut pose = [0.; 7];
                for n in &mut pose[..6] {
                    *n = bits.float()?;
                }
                let rest: f32 = 1. - pose[3..6].iter().map(|n| n * n).sum::<f32>();
                let negative = bits.flag()?;
                pose[6] = rest.max(0.).sqrt() * if negative { -1. } else { 1. };
                return Ok(Value::Pose(pose));
            }
            'c' => return Ok(Value::Color(bits.int(32)?.to_le_bytes())),
            'N' => return bits.int(self.known.text_bits()).map(Value::Tag),
            'a' => return argument(bits, self.known.text_bits()),
            _ if bits.flag()? => {
                return if self.known.protocol == 48 || bits.flag()? {
                    bits.int(self.known.text_bits()).map(Value::Tag)
                } else {
                    bits.text().map(Value::Text)
                }
            }
            _ => return Ok(Value::None),
        };
        Ok(Value::Number(number * field.scale + field.offset))
    }
    /// Another thing inside this one.
    fn inner(&mut self, name: &'static str, class: &'static str, new: bool) -> Read<()> {
        let inner = read(self.bits, self.known, class, new)?;
        self.push(name, Value::Record(Box::new(inner)));
        Ok(())
    }
    fn code(&mut self, name: &'static str) -> Read<()> {
        if self.known.protocol == FIRST && name != "slot" {
            return self.first(name);
        }
        match name {
            "control" => {
                let index = self.record.last(match self.record.class {
                    "packet" | "start" => "control",
                    _ => "controlObject",
                })?;
                let ghost = self.known.ghosts.get(&index);
                let ghost = ghost.ok_or_else(|| format!("no object {index} to control"))?;
                self.known.datablock = ghost.datablock;
                if self.record.class == "packet" {
                    self.known.control = Some(index);
                }
                let class = control_layout(self.known.protocol, ghost.class)
                    .ok_or("this class can't be controlled")?;
                self.inner("state", class, false)
            }
            // Not in the bits. Both sides know it.
            "direct" => {
                self.push(name, Value::Number(self.known.direct.into()));
                Ok(())
            }
            "slot" => {
                self.push(name, Value::Number(self.slot.into()));
                Ok(())
            }
            "startcontrol" if self.record.last("control")? == u32::MAX => Ok(()),
            "startcontrol" => self.code("control"),
            "event" => self.inner(name, "SimDataBlockEvent", true),
            "guaranteed" => {
                let class = event_class(self.known.protocol, self.bits.int(6)?)?;
                self.inner("event", class, true)
            }
            "ghost" => {
                let index = self.bits.int(10)?;
                self.push("index", Value::Number(index.into()));
                self.object(index)
            }
            "object" => {
                let index = self.record.last("ghost")?;
                self.object(index)
            }
            "datablock" => {
                let number = self.record.last("class")?;
                let class = datablock_class(self.known.protocol, number)?;
                let data = read(self.bits, self.known, class, true)?;
                let id = self.record.last("object")?;
                self.known.datablocks.insert(id, data.clone());
                self.push("data", Value::Record(Box::new(data)));
                Ok(())
            }
            // All 65535 places: some that are used, some that are not, and on.
            "strings" => {
                let mut place = 0;
                while place < 0xffff {
                    let used = self.bits.int(32)?;
                    for _ in 0..used {
                        let text = self.bits.text()?;
                        self.push("known", Value::Text(text));
                    }
                    let unused = self.bits.int(32)?;
                    place += u64::from(used) + u64::from(unused);
                }
                Ok(())
            }
            "wheels" => {
                let count = self.wheels()?;
                for _ in 0..count * 3 {
                    let word = self.bits.int(32)?;
                    self.push("wheel", Value::Word(word));
                }
                Ok(())
            }
            // The program reads flags for the lights that scripts can switch, as
            // many as the building has. None in the recordings has any.
            "lights" => Ok(()),
            "groupcolors" => {
                let mask = self.record.last("mask")?;
                for group in (0..32).filter(|n| mask >> n & 1 != 0) {
                    self.push("of", Value::Number(group.into()));
                    let color = if self.bits.flag()? {
                        Value::Color(self.bits.int(32)?.to_le_bytes())
                    } else {
                        Value::None
                    };
                    self.push("color", color);
                }
                Ok(())
            }
            _ => Err(format!("wire.txt: @{name}")),
        }
    }
    fn object(&mut self, index: u32) -> Read<()> {
        let number = self.bits.int(7)?;
        let class = object_class(self.known.protocol, number)?;
        let object = read(self.bits, self.known, class, true)?;
        self.known.remember(index, &object);
        self.push("object", Value::Record(Box::new(object)));
        Ok(())
    }
    fn wheels(&self) -> Read<usize> {
        let new = self.record.int("datablock").map(|id| id as u32);
        let id = new.or(self.known.datablock);
        let shape = id
            .and_then(|id| self.known.datablocks.get(&id))
            .and_then(|data| data.text("shapeFile"));
        let count = shape.and_then(|shape| self.known.wheels.as_ref()?(shape));
        count.ok_or_else(|| format!("the number of wheels of {shape:?} isn't known"))
    }
}
impl Known {
    fn text_bits(&self) -> usize {
        if self.protocol == 48 {
            16
        } else {
            10
        }
    }
    pub fn remember(&mut self, index: u32, object: &Record) {
        let datablock = object.int("datablock").map(|id| id as u32);
        let class = object.class;
        self.ghosts.insert(index, Ghost { class, datablock });
    }
}
/// An argument of a command.
fn argument(bits: &mut Reader<'_>, text_bits: usize) -> Read<Value> {
    Ok(match bits.int(2)? {
        0 => Value::Text(String::new()),
        1 => Value::Text(bits.text()?),
        2 => Value::Tag(bits.int(text_bits)?),
        _ => {
            let negative = bits.flag()?;
            let width = if bits.flag()? {
                7
            } else if bits.flag()? {
                15
            } else {
                31
            };
            let amount = f64::from(bits.int(width)?);
            Value::Number(if negative { -amount } else { amount })
        }
    })
}
