//! What the layouts of the first Tribes need beyond the bits.
use super::*;

/// There are no datablocks of a kind. Before version 1.40, only the first eight
/// bits of it are sent.
pub const NO_DATA: u32 = u32::MAX;
/// More of one kind can only be a mistake.
const MOST_DATA: u32 = 1 << 16;
/// In front of the name of a model that players must have as the server has it:
/// only its shape, or its textures, too.
pub const MARKS: [char; 2] = ['\u{ff}', '\u{fe}'];

/// A direction, always with the length 1 or, with one in front, longer.
pub(super) fn way(bits: &mut Reader<'_>, field: &Field) -> Read<[f32; 3]> {
    if field.kind == 'x' {
        let [x, y] = [bits.both(field.width)?, bits.both(field.width)?];
        let z = (1. - x * x - y * y).max(0.).sqrt();
        return Ok([x, y, if bits.flag()? { -z } else { z }]);
    }
    let length = if field.kind == 'r' { bits.int(8)? } else { 1 };
    if length == 0 {
        return Ok([0.; 3]);
    }
    use std::f32::consts::PI;
    let both = bits.int(8)?;
    let around = (both % 16) as f32 / 15. * 2. * PI;
    let up = (both / 16) as f32 / 15. * PI - PI / 2.;
    let length = length as f32 * field.scale as f32;
    Ok([
        around.cos() * up.cos() * length,
        around.sin() * up.cos() * length,
        up.sin() * length,
    ])
}

/// The datablock of an object of a class.
pub fn data_class(class: &str) -> String {
    let own = match class {
        "RocketDumb" => "Rocket",
        "LaserProjectile" => "Laser",
        _ => class,
    };
    format!("{own}Data")
}

impl Reading<'_, '_> {
    pub(super) fn first(&mut self, name: &'static str) -> Read<()> {
        match name {
            // Its number takes as many bits as there are datablocks of its kind.
            "datablock" => self.data_number("datablock", &data_class(self.record.class)),
            "explosion" => self.data_number("explosion", "ExplosionData"),
            "data" => {
                let last = |name| self.record.last(name);
                let (kind, count, index) = (last("type")?, last("count")?, last("index")?);
                if count > MOST_DATA {
                    return Err(format!("{count} datablocks of one kind"));
                }
                self.known.counts.insert(kind, count);
                if self.known.is_no_data(index) {
                    return Ok(());
                }
                self.inner("data", datablock_class(FIRST, kind)?, true)
            }
            "control" => {
                let index = self.record.last("control")?;
                let ghost = self.known.ghosts.get(&index);
                let ghost = ghost.ok_or_else(|| format!("no object {index} to control"))?;
                // The others say nothing about themselves.
                match control_layout(FIRST, ghost.class) {
                    Some(class) => self.inner("state", class, false),
                    None => Ok(()),
                }
            }
            "explode" => match layout_of(FIRST, "explode.", self.record.class) {
                Some(class) => self.layout(class),
                None => Ok(()),
            },
            // Without a shooter that is known here, it starts at a place.
            "muzzle" => {
                let shooter = self.record.int("shooter").map(|id| id as u32);
                if shooter.is_some_and(|id| self.known.ghosts.contains_key(&id)) {
                    return Ok(());
                }
                for _ in 0..3 {
                    let word = self.bits.int(32)?;
                    self.push("position", Value::Word(word));
                }
                Ok(())
            }
            // A mark in front of the name before it says that one follows.
            "checksum" => {
                let name = self.record.fields.last();
                if matches!(name, Some((_, Value::Text(name))) if name.starts_with(MARKS)) {
                    let sum = self.bits.int(32)?;
                    self.push("checksum", Value::Word(sum));
                }
                Ok(())
            }
            "lights" => {
                let count = self.known.lights.get(&self.known.object).copied();
                for _ in 0..count.unwrap_or(0) {
                    let on = self.bits.flag()?;
                    self.push("light", Value::Number(on.into()));
                }
                Ok(())
            }
            // The places on the map of eight objects at a time.
            "targets" => {
                for _ in 0..8 {
                    let slot = self.slot;
                    let place = (self.record.last("from")? + slot) % 256;
                    self.slot += 1;
                    if !self.bits.flag()? {
                        continue;
                    }
                    self.push("target", Value::Number(place.into()));
                    for name in ["x", "y"] {
                        let steps = f64::from(self.bits.int(11)?) - 512.;
                        self.push(name, Value::Number(steps));
                    }
                    self.number("sensed", 3)?;
                    self.number("team", 2)?;
                    if place < 128 {
                        self.number("status", 3)?;
                    } else {
                        self.number("active", 1)?;
                        self.number("working", 1)?;
                    }
                    self.number("type", 6)?;
                    let kind = self.record.last("type")?;
                    let width = self.known.data_bits(kind);
                    self.number("data", width)?;
                }
                Ok(())
            }
            // One that is not sent to everyone.
            "create" => {
                let class = object_class(FIRST, self.bits.int(10)?)?;
                self.inner("object", class, true)
            }
            // A part that other layouts share.
            _ => self.layout(name),
        }
    }
    fn number(&mut self, name: &'static str, width: usize) -> Read<()> {
        let number = self.bits.int(width)?;
        self.push(name, Value::Number(number.into()));
        Ok(())
    }
    fn data_number(&mut self, name: &'static str, class: &str) -> Read<()> {
        let kind = classes(List::Datablocks, FIRST).numbers.get(class);
        let kind = kind.ok_or_else(|| format!("no datablocks are of {class}"))?;
        self.number(name, self.known.data_bits(*kind))
    }
}
impl Known {
    /// The bits of a number that got more of them with version 1.40.
    pub(super) fn count_bits(&self, before: usize) -> usize {
        if self.is_1_40 {
            32
        } else {
            before
        }
    }
    pub(super) fn is_no_data(&self, index: u32) -> bool {
        let last = if self.is_1_40 {
            NO_DATA
        } else {
            NO_DATA & 0xff
        };
        [last, NO_DATA].contains(&index)
    }
    pub(super) fn data_bits(&self, kind: u32) -> usize {
        let count = self.counts.get(&kind).copied().unwrap_or(0);
        (u32::BITS - (count + 1).leading_zeros()) as usize
    }
}
