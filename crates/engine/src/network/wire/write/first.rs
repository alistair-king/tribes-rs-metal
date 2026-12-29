//! What the layouts of the first Tribes need beyond the bits, for writing.
use super::*;
use crate::network::wire::first::data_class;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// The other side of `wire::first::way`.
pub(super) fn way(bits: &mut Writer, field: &Field, way: [f32; 3]) {
    let [x, y, z] = way.map(f64::from);
    if field.kind == 'x' {
        bits.both(x, field.width);
        bits.both(y, field.width);
        return bits.flag(z < 0.);
    }
    let flat = x.hypot(y);
    if field.kind == 'r' {
        let length = (flat.hypot(z) / field.scale).round().min(255.) as u32;
        bits.int(length, 8);
        if length == 0 {
            return;
        }
    }
    let around = y.atan2(x).rem_euclid(TAU) / TAU * 15.;
    let up = (z.atan2(flat) + FRAC_PI_2) / PI * 15.;
    bits.int(around.round() as u32 + 16 * up.round() as u32, 8);
}

impl Writing<'_> {
    /// The field that the special part `code` starts with. It may also write
    /// nothing, and then what follows counts.
    pub(super) fn starts_first(&self, code: &str, at: usize, slot: Option<u32>) -> Starts {
        let name = self.record.fields[at].0;
        let own = match code {
            "control" => "state",
            "create" => "object",
            "muzzle" => "position",
            "lights" => "light",
            "checksum" => code,
            "targets" => "target",
            "datablock" | "explosion" | "data" => code,
            _ => {
                let class = match code {
                    "explode" => layout_of(FIRST, "explode.", self.record.class),
                    _ => Some(code),
                };
                return class.map_or(Starts::Later, |class| self.starts_layout(class, at, slot));
            }
        };
        match own == name {
            true => Starts::Yes,
            false if ["muzzle", "lights", "checksum"].contains(&code) => Starts::Later,
            false => Starts::No,
        }
    }
    fn starts_layout(&self, class: &str, at: usize, slot: Option<u32>) -> Starts {
        let Some(layout) = table(FIRST).layouts.get(class) else {
            return Starts::No;
        };
        let parent = layout.parent.map(|name| self.starts_layout(name, at, slot));
        match parent {
            Some(found) if found != Starts::Later => found,
            _ => self.starts(&layout.steps, at, slot),
        }
    }
    pub(super) fn first(&mut self, name: &'static str) -> Read<()> {
        match name {
            "datablock" => self.data_number("datablock", &data_class(self.record.class)),
            "explosion" => self.data_number("explosion", "ExplosionData"),
            "data" => {
                let last = |name| self.last(name);
                let (kind, count, index) = (last("type")?, last("count")?, last("index")?);
                self.known.counts.insert(kind, count);
                if self.known.is_no_data(index) {
                    return Ok(());
                }
                let data = self.inner("data")?.clone();
                write(self.bits, self.known, &data, true)
            }
            "control" => {
                if self.next() != Some("state") {
                    return Ok(());
                }
                let state = self.inner("state")?.clone();
                write(self.bits, self.known, &state, false)
            }
            "explode" => match layout_of(FIRST, "explode.", self.record.class) {
                Some(class) => self.layout(class),
                None => Ok(()),
            },
            "muzzle" => {
                while self.next() == Some("position") {
                    let word = self.number("position")?;
                    self.bits.int(word, 32);
                }
                Ok(())
            }
            "checksum" => {
                if self.next() == Some("checksum") {
                    let sum = self.number("checksum")?;
                    self.bits.int(sum, 32);
                }
                Ok(())
            }
            "lights" => {
                while self.next() == Some("light") {
                    let on = self.number("light")? != 0;
                    self.bits.flag(on);
                }
                Ok(())
            }
            "targets" => {
                for _ in 0..8 {
                    let place = (self.last("from")? + self.slot) % 256;
                    self.slot += 1;
                    let next = self.record.fields.get(self.at);
                    let is_next = next == Some(&("target", Value::Number(place.into())));
                    self.bits.flag(is_next);
                    if is_next {
                        self.number("target")?;
                        self.target(place)?;
                    }
                }
                Ok(())
            }
            "create" => {
                let object = self.inner("object")?.clone();
                let number = class_number(List::Objects, FIRST, object.class);
                self.bits.int(number, 10);
                write(self.bits, self.known, &object, true)
            }
            _ => self.layout(name),
        }
    }
    fn target(&mut self, place: u32) -> Read<()> {
        for name in ["x", "y"] {
            let Value::Number(steps) = self.take(name)? else {
                return Err(format!("{name} is no number"));
            };
            let steps = (steps + 512.).round() as u32;
            self.bits.int(steps, 11);
        }
        let state: &[(&str, usize)] = match place < 128 {
            true => &[("status", 3)],
            false => &[("active", 1), ("working", 1)],
        };
        let all = [("sensed", 3), ("team", 2)];
        for (name, width) in all.iter().chain(state).chain(&[("type", 6)]) {
            let number = self.number(name)?;
            self.bits.int(number, *width);
        }
        let width = self.known.data_bits(self.last("type")?);
        let data = self.number("data")?;
        self.bits.int(data, width);
        Ok(())
    }
    fn data_number(&mut self, name: &str, class: &str) -> Read<()> {
        let kind = class_number(List::Datablocks, FIRST, class);
        let number = self.number(name)?;
        self.bits.int(number, self.known.data_bits(kind));
        Ok(())
    }
}
