//! Writing with the same table. A record names its values, but not the flags
//! in front of groups. A group is written if the record goes on with one of
//! the fields that it starts with.
use super::*;
use crate::network::bits::Writer;

mod first;

/// Write one thing with its layout. Its fields must be in the table's order.
/// Fields with a `?` may be left out.
pub fn write(bits: &mut Writer, known: &mut Known, record: &Record, new: bool) -> Read<()> {
    let mut writing = Writing {
        bits,
        known,
        new,
        slot: 0,
        record,
        at: 0,
    };
    let done = writing.layout(record.class);
    let next = writing.next().unwrap_or("the end");
    done.map_err(|reason| format!("{} at {next}: {reason}", record.class))?;
    if writing.at < record.fields.len() {
        return Err(format!("{}: {next} is out of place", record.class));
    }
    Ok(())
}
/// The number of a class in one of the table's lists.
pub fn class_number(list: List, protocol: u32, class: &str) -> u32 {
    let known = known_class(list, protocol, class);
    known
        .unwrap_or_else(|| panic!("wire.txt: {class} has no number"))
        .0
}
/// A class with its number, if one of the lists has it.
pub fn known_class(list: List, protocol: u32, class: &str) -> Option<(u32, &'static str)> {
    let numbers = &classes(list, protocol).numbers;
    numbers.get_key_value(class).map(|(name, n)| (*n, *name))
}

/// If a group starts with a field.
#[derive(Clone, Copy, PartialEq)]
enum Starts {
    Yes,
    No,
    /// It may be empty, and then what follows counts.
    Later,
}
struct Writing<'a> {
    bits: &'a mut Writer,
    known: &'a mut Known,
    new: bool,
    slot: u32,
    record: &'a Record,
    /// The next field to write.
    at: usize,
}
impl Writing<'_> {
    fn next(&self) -> Option<&'static str> {
        self.record.fields.get(self.at).map(|field| field.0)
    }
    fn take(&mut self, name: &str) -> Read<&Value> {
        match self.record.fields.get(self.at) {
            Some((found, value)) if *found == name => {
                self.at += 1;
                Ok(value)
            }
            _ => Err(format!("needs {name}")),
        }
    }
    fn number(&mut self, name: &str) -> Read<u32> {
        match self.take(name)? {
            Value::Number(n) => Ok(*n as u32),
            Value::Word(n) | Value::Tag(n) => Ok(*n),
            _ => Err(format!("{name} is no number")),
        }
    }
    fn inner(&mut self, name: &str) -> Read<&Record> {
        match self.take(name)? {
            Value::Record(record) => Ok(record),
            _ => Err(format!("{name} is no record")),
        }
    }
    /// The last value with a name that was written.
    fn last(&self, name: &str) -> Read<u32> {
        let mut done = self.record.fields[..self.at].iter().rev();
        match done.find(|field| field.0 == name) {
            Some((_, Value::Number(n))) => Ok(*n as u32),
            Some((_, Value::Word(n) | Value::Tag(n))) => Ok(*n),
            _ => Err(format!("needs {name} before")),
        }
    }

    /// If the field at the place `at` starts these steps. Inside of repeats
    /// that are still to come, any `slot` will do.
    fn starts(&self, steps: &[Step], at: usize, slot: Option<u32>) -> Starts {
        let Some((name, value)) = self.record.fields.get(at) else {
            return Starts::No;
        };
        let is = |own: &str| {
            if own == *name {
                Starts::Yes
            } else {
                Starts::No
            }
        };
        for (i, step) in steps.iter().enumerate() {
            let found = match step {
                Step::Field(field) if field.optional && field.name != *name => Starts::Later,
                Step::Field(Field { name, .. }) | Step::Named(name, _) => is(name),
                Step::Either(yes, no) => {
                    let [yes, no] = [yes, no].map(|side| self.starts(side, at, slot));
                    match (yes, no) {
                        (Starts::Yes, _) | (_, Starts::Yes) => Starts::Yes,
                        (Starts::No, Starts::No) => Starts::No,
                        _ => Starts::Later,
                    }
                }
                Step::When("protocol", values, _) if !values.contains(&self.known.protocol) => {
                    Starts::Later
                }
                Step::New(new, _) if *new != self.new => Starts::Later,
                Step::When("protocol", _, body) | Step::New(_, body) => self.starts(body, at, slot),
                Step::When(_, _, body) | Step::Unless(_, _, body) => self.maybe(body, at, slot),
                Step::Repeat(_, body) | Step::While(body) => self.maybe(body, at, None),
                Step::Code("slot") => {
                    let ours = slot.is_none_or(|slot| *value == Value::Number(slot.into()));
                    if *name == "slot" && ours {
                        // Many groups start with a slot. The next field tells.
                        self.starts(&steps[i + 1..], at + 1, slot)
                    } else {
                        Starts::No
                    }
                }
                Step::Code(code) if self.known.protocol == FIRST => {
                    self.starts_first(code, at, slot)
                }
                Step::Code("lights") => Starts::Later,
                Step::Code("strings") if *name != "known" => Starts::Later,
                Step::Code("wheels") if *name != "wheel" => Starts::Later,
                Step::Code("startcontrol") if *name != "state" => Starts::Later,
                Step::Code(code) => is(match *code {
                    "control" | "startcontrol" => "state",
                    "guaranteed" => "event",
                    "ghost" => "index",
                    "datablock" => "data",
                    "strings" => "known",
                    "wheels" => "wheel",
                    "groupcolors" => "of",
                    code => code,
                }),
            };
            if found != Starts::Later {
                return found;
            }
        }
        Starts::Later
    }
    fn maybe(&self, steps: &[Step], at: usize, slot: Option<u32>) -> Starts {
        match self.starts(steps, at, slot) {
            Starts::Yes => Starts::Yes,
            _ => Starts::Later,
        }
    }
    /// If the record goes on with this group.
    fn goes_on(&self, steps: &[Step]) -> bool {
        self.starts(steps, self.at, Some(self.slot)) == Starts::Yes
    }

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
                Step::Named(name, body) => {
                    let on = self.number(name)? != 0;
                    self.bits.flag(on);
                    if on {
                        self.steps(body)?;
                    }
                }
                Step::Either(yes, no) => {
                    // Where both can start alike, the first is for new objects.
                    let on = match yes.is_empty() {
                        // The flag alone says that it is as usual.
                        true => !self.goes_on(no),
                        false => self.goes_on(yes) && (self.new || !self.goes_on(no)),
                    };
                    self.bits.flag(on);
                    self.steps(if on { yes } else { no })?;
                }
                Step::Repeat(count, body) => {
                    let count = match count {
                        Count::Fixed(n) => *n,
                        Count::Field(name) => self.last(name)?,
                    };
                    for slot in 0..count {
                        self.slot = slot;
                        self.steps(body)?;
                    }
                }
                Step::While(body) => {
                    while self.goes_on(body) {
                        self.bits.flag(true);
                        self.steps(body)?;
                    }
                    self.bits.flag(false);
                }
                Step::When(name, values, body) => {
                    let value = match *name {
                        "protocol" => self.known.protocol,
                        _ => self.last(name)?,
                    };
                    if values.contains(&value) {
                        self.steps(body)?;
                    }
                }
                Step::Unless(name, value, body) => {
                    if self.last(name)? != *value {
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
    fn field(&mut self, field: &Field) -> Read<()> {
        for _ in 0..field.count {
            if field.optional {
                let value = match self.next() {
                    Some(name) if name == field.name => self.take(name)?,
                    _ => &Value::None,
                };
                let there = *value != Value::None;
                let value = value.clone();
                self.bits.flag(there);
                if there {
                    self.value(field, &value)?;
                }
            } else {
                let value = self.take(field.name)?.clone();
                self.value(field, &value)?;
            }
        }
        Ok(())
    }
    fn value(&mut self, field: &Field, value: &Value) -> Read<()> {
        let (bits, width) = (&mut *self.bits, field.width);
        let texts = self.known.text_bits();
        let origin = self.known.origin;
        let width = match field.kind {
            'j' => self.known.count_bits(width),
            _ => width,
        };
        #[cfg(test)]
        if lies::tell(field.kind, width, bits) {
            return Ok(());
        }
        match (field.kind, value) {
            ('w', Value::Word(n)) => bits.int(*n, 32),
            ('N', Value::Tag(n)) => bits.int(*n, texts),
            ('S', Value::Text(text)) => bits.text(text),
            ('n', Value::Place(way)) => bits.direction(*way, width),
            ('x' | 'v' | 'r', Value::Place(way)) => first::way(bits, field, *way),
            ('P', Value::Place(place)) => bits.near(*place, origin, 0.01),
            ('Q', Value::Place(place)) => bits.near(*place, origin, 0.5),
            ('O', Value::Place(place)) => {
                self.known.origin = *place;
                bits.point(*place);
            }
            ('M', Value::Move(step)) => step.write(bits),
            ('T', Value::Pose(pose)) => {
                pose[..6].iter().for_each(|n| bits.float(*n));
                bits.flag(pose[6].is_sign_negative());
            }
            ('c', Value::Color(color)) => bits.int(u32::from_le_bytes(*color), 32),
            ('a', value) => argument(bits, value, texts)?,
            ('t', Value::None) => bits.flag(false),
            ('t', Value::Tag(n)) => {
                bits.flag(true);
                if self.known.protocol != 48 {
                    bits.flag(true);
                }
                bits.int(*n, texts);
            }
            ('t', Value::Text(text)) => {
                bits.flag(true);
                bits.flag(false);
                bits.text(text);
            }
            (kind, Value::Number(n)) => {
                let n = (n - field.offset) / field.scale;
                match kind {
                    'b' => bits.flag(n != 0.),
                    'y' => bits.int(n as u32, 8),
                    'i' => bits.int(whole(n) as u32, width),
                    'j' => bits.int(whole(n) as u32, width),
                    'D' | 'H' => bits.int(n as u32, 11),
                    'G' => bits.int(n as u32, 10),
                    's' => bits.signed(whole(n) as i32, width),
                    'f' => bits.part(n, width),
                    'g' => bits.both(n, width),
                    _ => return Err(format!("{} is of another type", field.name)),
                }
            }
            _ => return Err(format!("{} is of another type", field.name)),
        }
        Ok(())
    }
    fn code(&mut self, name: &'static str) -> Read<()> {
        let protocol = self.known.protocol;
        if protocol == FIRST && name != "slot" {
            return self.first(name);
        }
        match name {
            "slot" => {
                self.number(name)?;
            }
            "direct" => {
                self.number(name)?;
            }
            "startcontrol" if self.last("control")? == u32::MAX => {}
            "control" | "startcontrol" => {
                let index = self.last(match self.record.class {
                    "packet" | "start" => "control",
                    _ => "controlObject",
                })?;
                self.known.datablock = self.known.ghosts.get(&index).and_then(|g| g.datablock);
                let state = self.inner("state")?.clone();
                write(self.bits, self.known, &state, false)?;
            }
            "event" => {
                let event = self.inner(name)?.clone();
                write(self.bits, self.known, &event, true)?;
            }
            "guaranteed" => {
                let event = self.inner("event")?.clone();
                self.bits
                    .int(class_number(List::Events, protocol, event.class), 6);
                write(self.bits, self.known, &event, true)?;
            }
            "ghost" => {
                let index = self.number("index")?;
                self.bits.int(index, 10);
                self.object(index)?;
            }
            "object" => {
                let index = self.last("ghost")?;
                self.object(index)?;
            }
            "datablock" => {
                let data = self.inner("data")?.clone();
                write(self.bits, self.known, &data, true)?;
                let id = self.last("object")?;
                self.known.datablocks.insert(id, data);
            }
            "wheels" => {
                while self.next() == Some("wheel") {
                    let word = self.number("wheel")?;
                    self.bits.int(word, 32);
                }
            }
            "lights" => {}
            "groupcolors" => {
                let mask = self.last("mask")?;
                for _ in 0..mask.count_ones() {
                    self.number("of")?;
                    let color = match self.take("color")? {
                        Value::Color(color) => Some(u32::from_le_bytes(*color)),
                        _ => None,
                    };
                    self.bits.flag(color.is_some());
                    if let Some(color) = color {
                        self.bits.int(color, 32);
                    }
                }
            }
            _ => return Err(format!("@{name} can't be written")),
        }
        Ok(())
    }
    fn object(&mut self, index: u32) -> Read<()> {
        let object = self.inner("object")?.clone();
        let number = class_number(List::Objects, self.known.protocol, object.class);
        self.bits.int(number, 7);
        write(self.bits, self.known, &object, true)?;
        self.known.remember(index, &object);
        Ok(())
    }
}
fn whole(n: f64) -> i64 {
    n.round() as i64
}
fn argument(bits: &mut Writer, value: &Value, text_bits: usize) -> Read<()> {
    match value {
        Value::Text(text) if text.is_empty() => bits.int(0, 2),
        Value::Text(text) => {
            bits.int(1, 2);
            bits.text(text);
        }
        Value::Tag(n) => {
            bits.int(2, 2);
            bits.int(*n, text_bits);
        }
        Value::Number(n) => {
            bits.int(3, 2);
            bits.flag(n.is_sign_negative());
            let amount = n.abs() as u32;
            if amount < 1 << 7 {
                bits.flag(true);
                bits.int(amount, 7);
            } else {
                bits.flag(false);
                let short = amount < 1 << 15;
                bits.flag(short);
                bits.int(amount, if short { 15 } else { 31 });
            }
        }
        _ => return Err("a command can't have this argument".into()),
    }
    Ok(())
}

/// Extreme values instead of the right ones, for tests.
#[cfg(test)]
pub mod lies {
    use super::Writer;
    use std::cell::Cell;

    thread_local! {
        /// The state of the dice, and how many values are true for one lie.
        pub static DICE: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
    }
    thread_local! {
        /// How many lies this thread told.
        pub static TOLD: Cell<u32> = const { Cell::new(0) };
    }
    const NUMBERS: [f32; 12] = [
        0.,
        -0.,
        -1.,
        1e-30,
        1e9,
        -1e9,
        f32::MAX,
        f32::MIN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        2147483648.,
    ];
    const TEXTS: [&str; 8] = [
        "",
        "../../../etc/passwd",
        "/etc/passwd",
        "%n%s",
        "\\\\..\\..",
        "\u{1}99999999",
        "\"; $broken = true; //",
        "<bitmap:x><font:Arial:99999><just:right><a:x>",
    ];
    pub fn tell(kind: char, width: usize, bits: &mut Writer) -> bool {
        let Some((mut dice, rate)) = DICE.get() else {
            return false;
        };
        let mut roll = || (crate::vm::random(&mut dice) >> 8) as usize;
        let lie = roll().is_multiple_of(rate as usize);
        let (which, what) = (roll(), roll() as u32);
        DICE.set(Some((dice, rate)));
        if !lie {
            return false;
        }
        match kind {
            'w' if which % 16 < 12 => bits.float(NUMBERS[which % 16]),
            'w' => bits.int([what, u32::MAX, 1 << 31, 255][which % 4], 32),
            'S' => bits.text(TEXTS[which % 8]),
            'i' if width > 0 => {
                let all = u32::MAX >> (32 - width);
                bits.int([what & all, all, 0][which % 3], width);
            }
            'j' => bits.int([what, u32::MAX, 0][which % 3], width),
            'y' => bits.int(what & 255, 8),
            _ => return false,
        }
        TOLD.set(TOLD.get() + 1);
        true
    }
}
