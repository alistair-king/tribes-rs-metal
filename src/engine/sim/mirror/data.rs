//! From the values of a message to the fields of an object. The names in the
//! message are those that scripts use, and the type of the field says how to
//! take the bits.
use super::super::{
    data::{Data, Kind},
    Sim,
};
use crate::{
    engine::matrix,
    network::wire::{Record, Value},
};
use std::{collections::HashMap, rc::Rc};

/// Bytes of a colour become fractions.
const FULL: f32 = 255.;
/// Fields of images that name a state by its number.
const TRANSITION: &str = "statetransitionon";

/// The sequence of a state. Servers send its number.
const SEQUENCE: &str = "stateSequence";

/// Left out if they are as in `ShapeBaseData`, although some classes that
/// inherit them start with something else.
const BASIC: [(&str, f32); 4] = [
    ("mass", 1.),
    ("drag", 0.),
    ("density", 1.),
    ("maxenergy", 0.),
];

/// The parts of one value under one name, in order. `colors.r` and `colors.g`
/// are parts of `colors`.
struct Group<'a> {
    name: String,
    /// Which of the elements comes first.
    slot: Option<usize>,
    values: Vec<&'a Value>,
}
fn groups(record: &Record) -> Vec<Group<'_>> {
    let mut groups: Vec<Group> = Vec::new();
    let mut slot = 0;
    for (name, value) in &record.fields {
        if *name == "slot" {
            slot = record_number(value) as usize;
            continue;
        }
        let name = match name.rsplit_once('.') {
            Some((name, part)) if part.len() == 1 => name,
            _ => name,
        };
        let name = match (record.class, name) {
            ("ShapeBaseImageData", "sequence") => SEQUENCE,
            ("ShapeBaseImageData", "stateFlashSequence") => "stateSequenceRandomFlash",
            // Follows from the other.
            ("ShapeBaseImageData", "sequenceVis") => continue,
            _ => name,
        };
        // Only these come in groups that can be left out.
        let own = name.starts_with("hud") || name.starts_with("state");
        let slot = own.then_some(slot);
        let name = name.to_ascii_lowercase();
        match groups.iter_mut().find(|g| g.name == name && g.slot == slot) {
            Some(group) => group.values.push(value),
            None => groups.push(Group {
                name,
                slot,
                values: vec![value],
            }),
        }
    }
    groups
}
fn record_number(value: &Value) -> i64 {
    match value {
        Value::Number(n) => *n as i64,
        Value::Word(n) | Value::Tag(n) => i64::from(*n),
        _ => 0,
    }
}
fn float(value: &Value) -> f32 {
    match value {
        Value::Number(n) => *n as f32,
        Value::Word(n) => f32::from_bits(*n),
        _ => 0.,
    }
}
fn int(value: &Value) -> i32 {
    match value {
        Value::Word(n) => *n as i32,
        value => record_number(value) as i32,
    }
}

impl Sim {
    /// Set every built-in field that a message has a value for. `known` turns
    /// numbers of datablocks into objects. Gives back the names without a field.
    pub(in crate::engine::sim) fn fill(
        &mut self,
        id: u32,
        record: &Record,
        known: &HashMap<u32, u32>,
    ) -> Vec<String> {
        let mut unknown = Vec::new();
        for group in groups(record) {
            // How many holes the ground has. They follow if there are any.
            if group.name == "runs" {
                self.set(id, "emptySquares", "");
                continue;
            }
            let class = self.class(id);
            // Scripts number the parts of a few lists: `fogVolume1` and so on.
            let numbered = |n: usize| class.field(&format!("{}{n}", group.name)).cloned();
            let list: Vec<_> = (1..).map_while(numbered).collect();
            let Some(field) = class.field(&group.name).or(list.first()).cloned() else {
                unknown.push(group.name);
                continue;
            };
            let parts = match (field.kind, group.values[0]) {
                (_, Value::Place(_) | Value::Color(_) | Value::Pose(_)) => 1,
                (Kind::Float3, _) => 3,
                // Some come without their opacity.
                (Kind::Color | Kind::Color8, _) if group.values.len() % 4 != 0 => 3,
                (Kind::Color | Kind::Color8, _) => 4,
                (Kind::Fixed2 | Kind::Int2, _) => 2,
                (Kind::Int4, _) => 4,
                (Kind::Ints, _) => group.values.len(),
                _ => 1,
            };
            if group.name == "particles" {
                let found = group
                    .values
                    .iter()
                    .map(|n| known.get(&(record_number(n) as u32)));
                let names: Vec<_> = found.flatten().map(u32::to_string).collect();
                let fields = &mut self.objects.get_mut(&id).expect("an object").fields;
                fields.insert((field.slot, 0), Data::Text(names.join(" ").into()));
                continue;
            }
            if let Value::Pose([x, y, z, a, b, c, d]) = group.values[0] {
                let [i, j, k, angle] =
                    matrix::axis_angle(matrix::from_quaternion([*a, *b, *c, *d]));
                self.set(id, &group.name, &matrix::print(&[*x, *y, *z]));
                let turn = matrix::print(&[i, j, k, angle.to_degrees()]);
                self.set(id, "rotation", &turn);
                continue;
            }
            for (i, values) in group.values.chunks(parts).enumerate() {
                let index = group.slot.unwrap_or(0) + i;
                let (field, index) = match list.get(index) {
                    Some(field) => (field, 0),
                    None => (&field, index),
                };
                let basic = BASIC.iter().find(|(name, _)| *name == group.name);
                if let (Value::None, Some((_, usual))) = (values[0], basic) {
                    let fields = &mut self.objects.get_mut(&id).expect("an object").fields;
                    fields.insert((field.slot, index), Data::Floats(vec![*usual]));
                }
                let missing = values.contains(&&Value::None) || values.len() < parts;
                if missing || index >= field.count {
                    continue;
                }
                let data = match (field.kind, values[0]) {
                    (_, Value::Text(text)) => Data::Text(text.as_str().into()),
                    (Kind::Object, value) => {
                        let number = record_number(value) as u32;
                        let Some(object) = known.get(&number) else {
                            continue;
                        };
                        Data::Object(*object)
                    }
                    (Kind::Enum, value) => {
                        let word = field.words.get(record_number(value) as usize);
                        Data::Text(word.cloned().unwrap_or_default())
                    }
                    (Kind::Text, value) if group.name.starts_with(TRANSITION) => {
                        let state = usize::try_from(record_number(value)).ok();
                        let state = state.map(|n| self.text_at(id, "statename", &n.to_string()));
                        // Later states have no name yet, so this comes again.
                        match state {
                            Some(name) if name.is_empty() => {
                                Data::Text(format!("#{}", record_number(value)).into())
                            }
                            name => Data::Text(name.unwrap_or_default()),
                        }
                    }
                    (Kind::Color, Value::Color(bytes)) => {
                        Data::Floats(bytes.map(|n| f32::from(n) / FULL).to_vec())
                    }
                    (_, Value::Color(bytes)) => Data::Ints(bytes.map(i32::from).to_vec()),
                    (_, Value::Place(place)) => Data::Floats(place.to_vec()),
                    (Kind::Float | Kind::Float3 | Kind::Fixed2 | Kind::Color, _) => {
                        Data::Floats(values.iter().map(|v| float(v)).collect())
                    }
                    (Kind::Color8, _) => {
                        let bytes = values.iter().map(|v| (float(v) * FULL).round() as i32);
                        Data::Ints(bytes.collect())
                    }
                    (Kind::Text, value) if group.name.eq_ignore_ascii_case(SEQUENCE) => {
                        Data::Text(format!("#{}", record_number(value)).into())
                    }
                    (Kind::Text, value) => Data::Text(record_number(value).to_string().into()),
                    _ => Data::Ints(values.iter().map(|v| int(v)).collect()),
                };
                let data = match data {
                    Data::Floats(mut parts) if field.kind == Kind::Color => {
                        parts.resize(4, 1.);
                        Data::Floats(parts)
                    }
                    data => data,
                };
                let fields = &mut self.objects.get_mut(&id).expect("an object").fields;
                fields.insert((field.slot, index), data);
            }
        }
        self.name_states(id);
        self.forget_type(id);
        unknown
    }
    /// Ways to states that got their names after them.
    fn name_states(&mut self, id: u32) {
        let object = &self.objects[&id];
        let open = object.fields.iter().filter_map(|(key, data)| match data {
            Data::Text(text) => Some((*key, text.strip_prefix('#')?.parse::<usize>().ok()?)),
            _ => None,
        });
        let open: Vec<_> = open.collect();
        if self.class(id).field("statename").is_none() {
            return;
        }
        for (key, state) in open {
            let name: Rc<str> = self.text_at(id, "statename", &state.to_string());
            let fields = &mut self.objects.get_mut(&id).expect("an object").fields;
            fields.insert(key, Data::Text(name));
        }
    }
}
