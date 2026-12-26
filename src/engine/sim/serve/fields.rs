//! From the fields of an object to the values of a message, the other way
//! round from `mirror/data.rs`.
use super::super::{
    classes::Field,
    data::{Data, Kind},
    methods::truth,
    Sim,
};
use crate::{
    engine::{
        matrix,
        vm::{number::to_float, Objects},
    },
    network::wire::{Ask, Value},
};

/// Colours cross the network as bytes.
const FULL: f32 = 255.;
const PARTS: [&str; 7] = ["r", "g", "b", "a", "x", "y", "z"];

fn parts(kind: Kind) -> usize {
    match kind {
        Kind::Float3 => 3,
        Kind::Color | Kind::Color8 | Kind::Int4 => 4,
        Kind::Fixed2 | Kind::Int2 => 2,
        _ => 1,
    }
}

impl Sim {
    fn field_data(&self, id: u32, field: &Field, index: usize) -> Data {
        let known = self.objects[&id].fields.get(&(field.slot, index)).cloned();
        known.unwrap_or_else(|| self.default_data(field, index))
    }
    fn default_data(&self, field: &Field, index: usize) -> Data {
        field.kind.parse(&field.default(index), &field.words)
    }
    /// The value of a built-in field as a message has it. `number` finds the
    /// number under which the other side knows a datablock.
    pub(in crate::engine::sim) fn field_value(
        &self,
        id: u32,
        ask: &Ask,
        number: &dyn Fn(u32) -> Option<u32>,
    ) -> Option<Value> {
        // Only states with a name are sent.
        let is_state = ask.name.starts_with("state");
        if is_state
            && self
                .text_at(id, "statename", &ask.slot.to_string())
                .is_empty()
        {
            return None;
        }
        if let Some(value) = self.derived_value(id, ask, number) {
            return value;
        }
        let (name, part) = match ask.name.rsplit_once('.') {
            Some((name, part)) if PARTS.contains(&part) => {
                (name, PARTS.iter().position(|own| *own == part))
            }
            _ => (ask.name, None),
        };
        let part = part.map(|part| if part < 4 { part } else { part - 4 });
        let name = name.to_ascii_lowercase();
        let class = self.class(id);
        // Only these come in groups that belong to a slot.
        let grouped = name.starts_with("hud") || name.starts_with("state");
        let one = class.field(&name);
        let one = one.or_else(|| class.field(&format!("{name}1")))?;
        let size = match (ask.kind, part) {
            (_, Some(_)) | ('c' | 'n', _) => 1,
            _ => parts(one.kind),
        };
        let nth = if grouped { ask.slot } else { ask.nth };
        let (mut index, part) = (nth / size, part.unwrap_or(nth % size));
        let mut field = one;
        if index >= one.count || class.field(&name).is_none() {
            // Scripts number the parts of a few lists: `fogVolume1` and so on.
            field = class.field(&format!("{name}{}", index + 1))?;
            index = 0;
        }
        let data = self.field_data(id, field, index);
        // The other side has the same defaults. A class can change those that it
        // inherits, but its parent does the sending.
        let parent = self
            .classes
            .find(ask.layout)
            .map(|class| self.classes.get(class));
        let own = parent.and_then(|class| class.field(&field.name.to_ascii_lowercase()));
        let usual = self.default_data(own.map_or(field, |own| own), index);
        if ask.optional && data == usual {
            return None;
        }
        self.convert(ask.kind, field, &data, part, number)
    }
    fn convert(
        &self,
        kind: char,
        field: &Field,
        data: &Data,
        part: usize,
        number: &dyn Fn(u32) -> Option<u32>,
    ) -> Option<Value> {
        let amount = || match data {
            Data::Floats(n) => n.get(part).map(|n| f64::from(*n)),
            Data::Ints(n) => n.get(part).map(|n| f64::from(*n)),
            Data::Text(word) if field.kind == Kind::Enum => {
                let place = field.words.iter().position(|own| own == word);
                Some(place.unwrap_or(0) as f64)
            }
            Data::Text(text) => Some(to_float(text)),
            Data::Object(_) => None,
        };
        Some(match kind {
            'D' => {
                let object = match data {
                    Data::Object(id) => Some(*id),
                    _ => self.find(&field.kind.print(data)),
                };
                Value::Number(number(object?)?.into())
            }
            'S' => Value::Text(field.kind.print(data).to_string()),
            'c' => Value::Color(match data {
                Data::Floats(n) => {
                    std::array::from_fn(|i| (n.get(i).copied().unwrap_or(1.) * FULL).round() as u8)
                }
                Data::Ints(n) => std::array::from_fn(|i| n.get(i).copied().unwrap_or(255) as u8),
                _ => return None,
            }),
            'n' => match data {
                Data::Floats(n) => Value::Place(n.get(..3)?.try_into().ok()?),
                _ => return None,
            },
            'w' => Value::Word(match data {
                Data::Floats(n) => n.get(part)?.to_bits(),
                Data::Ints(n) => *n.get(part)? as u32,
                _ => amount()? as i64 as u32,
            }),
            _ => Value::Number(amount()?),
        })
    }
    /// Values that no field holds as they are. The outer option says if this is
    /// one of them.
    fn derived_value(
        &self,
        id: u32,
        ask: &Ask,
        number: &dyn Fn(u32) -> Option<u32>,
    ) -> Option<Option<Value>> {
        let class = &*self.class(id).name;
        let listed = |name: &str, count: usize| {
            let text = |i: usize| self.text_at(id, name, &i.to_string());
            (0..count).take_while(|i| !text(*i).is_empty()).count()
        };
        // Emitters name their particles in one text.
        let particles = || {
            let names = self.text(id, "particles");
            let found = names.split_ascii_whitespace();
            let found = found.filter_map(|name| number(self.find(name)?));
            found.collect::<Vec<_>>()
        };
        // The last key is the one at the end, and only particles send it.
        let keys = |most: usize| {
            let time = |i: &usize| to_float(&self.text_at(id, "times", &i.to_string()));
            (0..most).take_while(|i| time(i) < 1.).count()
        };
        let count = |n: usize| Some(Some(Value::Number(n as f64)));
        let state = |name: &str| self.text_at(id, name, &ask.slot.to_string());
        let sequence = || {
            let shape = self.space.shapes.get(&*self.text(id, "shapeFile"))?;
            let shape = shape.as_ref()?;
            Some((shape, shape.find_sequence(&state("stateSequence"))?))
        };
        let float = |n: f32| Some(Some(Value::Word(n.to_bits())));
        match (class, ask.name) {
            (_, "computeCRC") => count(usize::from(truth(&self.text(id, "computeCRC")))),
            (_, "crc") => {
                let path = format!("shapes/{}", self.text(id, "shapeFile"));
                let sum = self.space.sums.get(&*path).copied().flatten();
                Some(Some(Value::Word(sum.map_or(0, |sum| sum.crc))))
            }
            // The same for every datablock. Scripts can't change them.
            (_, "stateScaleAnimation") => count(1),
            // Sequences go by number.
            ("ShapeBaseImageData", "stateFlashSequence") => {
                let flashes = truth(&state("stateSequenceRandomFlash"));
                count(usize::from(flashes && sequence().is_some()))
            }
            ("ShapeBaseImageData", "sequence") => {
                Some(sequence().map(|(_, number)| Value::Number(number as f64)))
            }
            ("ShapeBaseImageData", "sequenceVis") => {
                let flashes = truth(&state("stateSequenceRandomFlash"));
                let found = sequence().filter(|_| flashes);
                let found = found.and_then(|(shape, number)| shape.find_flash(number));
                Some(found.map(|number| Value::Number(number as f64)))
            }
            // These come twice.
            (_, "minSpin") => float(self.number(id, "minSpinSpeed")),
            (_, "maxSpin") => float(self.number(id, "maxSpinSpeed")),
            (_, "proximityRadius") => float(10.),
            (_, "segments") => Some(Some(Value::Word(10))),
            (_, "offset") if self.class(id).field("rotation").is_some() => {
                let [x, y, z] = self.floats(id, "offset");
                let [a, b, c, angle] = self.floats(id, "rotation");
                if [x, y, z, angle] == [0.; 4] {
                    return Some(None);
                }
                let turn = matrix::rotation([a, b, c], angle.to_radians());
                let [i, j, k, w] = matrix::quaternion(turn);
                Some(Some(Value::Pose([x, y, z, i, j, k, w])))
            }
            ("ParticleData", "keys") => count(keys(3) + 1),
            ("ParticleData", "frames") => count(listed("animtexname", 50).max(1)),
            ("ParticleData", "animTexName") if listed("animtexname", 1) == 0 => {
                Some(Some(Value::Text(self.text(id, "textureName").to_string())))
            }
            // Two values share a flag, and either can be the unusual one.
            ("ParticleData", "spinRandomMin") if ask.optional => {
                let [low, high] = ["spinRandomMin", "spinRandomMax"].map(|n| self.number(id, n));
                Some((low != 0. || high != 0.).then_some(Value::None))
            }
            ("ExplosionData", "keys") => count(keys(4)),
            ("ParticleEmitterData", "count") => Some(Some(Value::Word(particles().len() as u32))),
            ("ParticleEmitterData", "particles") => {
                let found = particles().get(ask.nth).copied();
                Some(found.map(|n| Value::Number(n.into())))
            }
            ("TSShapeConstructor", "count") => {
                let text = |i: &usize| self.text(id, &format!("sequence{i}"));
                count((0..127).take_while(|i| !text(i).is_empty()).count())
            }
            ("TSShapeConstructor", "sequence") => {
                let text = self.text(id, &format!("sequence{}", ask.nth));
                Some(Some(Value::Text(text.to_string())))
            }
            (_, name) if name.starts_with("stateTransition") => {
                let wanted = self.text_at(id, &name.to_ascii_lowercase(), &ask.slot.to_string());
                let state = |i: usize| self.text_at(id, "statename", &i.to_string());
                let found = (0..31).find(|i| state(*i).eq_ignore_ascii_case(&wanted));
                let found = found.filter(|_| !wanted.is_empty());
                Some(Some(Value::Number(found.map_or(-1., |n| n as f64))))
            }
            _ => None,
        }
    }
}
