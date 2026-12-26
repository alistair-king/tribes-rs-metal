//! What every player hears about targets, teams and gravity. Each of them gets
//! the difference to what it was told.
use super::super::{
    targets::{Entry, ENEMY},
    Sim,
};
use crate::{
    engine::vm::{Objects, Vm},
    network::{
        link::Link,
        wire::{Record, Value},
    },
};
use std::{collections::HashMap, rc::Rc};

#[derive(Default)]
pub(super) struct News {
    /// The target list as it was told, once scripts have sent it.
    targets: Option<Vec<Option<Entry>>>,
    colours: Vec<Vec<Option<Rc<str>>>>,
    group: u32,
    gravity: Option<f32>,
}
fn number(n: u32) -> Value {
    Value::Number(n.into())
}
impl News {
    /// Scripts want the player to know the target list from now on.
    pub fn send_targets(&mut self) {
        self.targets = Some(Vec::new());
    }
    pub fn has_targets(&self) -> bool {
        self.targets.is_some()
    }
    pub fn tell<P>(
        &mut self,
        vm: &Vm<Sim>,
        group: u32,
        datablocks: &HashMap<u32, u32>,
        link: &mut Link<P>,
    ) {
        let sim = &vm.host;
        if self.gravity != Some(sim.space.gravity) {
            self.gravity = Some(sim.space.gravity);
            link.post(Record {
                class: "GravityEvent",
                fields: vec![("gravity", Value::Word(sim.space.gravity.to_bits()))],
            });
        }
        if self.group != group {
            self.group = group;
            link.post(Record {
                class: "SetSensorGroupEvent",
                fields: vec![("group", number(group))],
            });
        }
        let Some(told) = &mut self.targets else {
            return;
        };
        let now = sim.targets.entries();
        told.resize(now.len(), None);
        for (i, (old, new)) in told.iter_mut().zip(now).enumerate() {
            if *old == new {
                continue;
            }
            if let Some(new) = &new {
                describe(vm, i as u32, old.as_ref(), new, datablocks, link);
            } else {
                link.post(Record {
                    class: "TargetFreeEvent",
                    fields: vec![("target", number(i as u32))],
                });
            }
            *old = new;
        }
        let colours = sim.targets.colours();
        self.colours.resize(colours.len(), Vec::new());
        for (group, (old, new)) in self.colours.iter_mut().zip(colours).enumerate() {
            old.resize(new.len(), None);
            let mut mask = 0;
            let mut fields = Vec::new();
            for (of, color) in new.iter().enumerate() {
                if old[of] == *color {
                    continue;
                }
                mask |= 1 << of;
                fields.push(("of", number(of as u32)));
                fields.push(("color", painted(color.as_deref())));
            }
            if mask != 0 {
                let mut all = vec![("group", number(group as u32)), ("mask", Value::Word(mask))];
                all.extend(fields);
                link.post(Record {
                    class: "SensorGroupColorEvent",
                    fields: all,
                });
            }
            *old = new;
        }
    }
}
pub(in crate::engine::sim) fn painted(color: Option<&str>) -> Value {
    color
        .filter(|text| *text != ENEMY)
        .map_or(Value::None, |text| {
            let mut parts = text.split_ascii_whitespace();
            let part = |_| parts.next().and_then(|n| n.parse().ok()).unwrap_or(255);
            Value::Color(std::array::from_fn(part))
        })
}
fn describe<P>(
    vm: &Vm<Sim>,
    target: u32,
    old: Option<&Entry>,
    new: &Entry,
    datablocks: &HashMap<u32, u32>,
    link: &mut Link<P>,
) {
    let mut fields = vec![("target", number(target))];
    let words =
        |entry: &Entry| [&entry.name, &entry.skin, &entry.voice, &entry.kind].map(Rc::clone);
    let before = old.map(words);
    let names = ["name", "skin", "voice", "type"];
    for (i, tag) in words(new).into_iter().enumerate() {
        if before.as_ref().is_none_or(|before| before[i] != tag) && !tag.is_empty() {
            fields.push((names[i], link.tag(&vm.tagged(&tag))));
        }
    }
    if old.is_none_or(|old| old.group != new.group) {
        fields.push(("sensorGroup", number(new.group)));
    }
    if old.is_none_or(|old| old.datablock != new.datablock) {
        let data = vm.host.find(&new.datablock);
        if let Some(data) = data.and_then(|id| datablocks.get(&id)) {
            fields.push(("datablock", number(*data)));
        }
    }
    if old.is_none_or(|old| old.render != new.render) {
        fields.push(("render", number(new.render)));
    }
    if old.is_none_or(|old| old.pitch != new.pitch) {
        if let Ok(pitch) = new.pitch.parse::<f64>() {
            fields.push(("voicePitch", Value::Number(pitch.clamp(0.5, 2.))));
        }
    }
    link.post(Record {
        class: "TargetInfoEvent",
        fields,
    });
}
