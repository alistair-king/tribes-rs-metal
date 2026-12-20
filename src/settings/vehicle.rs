//! Bind mission vehicle creation and removal to persistent script fields.
pub(crate) mod flight;
mod guns;
pub(crate) mod pilot;
use super::Data;
use crate::script::{
    runtime::{Fields, Native, Program, Val},
    Value,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use Val::*;

const DATA: u32 = 1;
const BODY: u32 = 3;
// GameBaseData::onRemove reserves the first 32 targets for teams.
pub(crate) fn mission_target(index: u32) -> u32 {
    32 + index
}

#[derive(Debug)]
pub(crate) struct Lifecycle {
    images: Arc<BTreeSet<String>>,
    pub pilot: Option<pilot::Pilot>,
    pub guns: Option<guns::Scripts>,
    add: Program,
    remove: Program,
    block: String,
    fields: Fields,
    maximum: f32,
}

impl Lifecycle {
    pub(super) fn read(
        d: Data,
        inv: &crate::Inventory,
        sounds: &mut Vec<super::StateSound>,
    ) -> Result<Self, String> {
        let mut fields = Fields::default();
        let maximum = d.positive("maxEnergy")?;
        fields.put(
            DATA,
            "numMountPoints",
            Num(d.number("numMountPoints", 0., 64.)? as f32),
        );
        fields.put(DATA, "maxEnergy", Num(maximum));
        fields.put(
            DATA,
            "rechargeRate",
            Num(d.number("rechargeRate", 0., 1e6)? as f32),
        );
        for key in [
            "targetTypeTag",
            "targetNameTag",
            "sensorData",
            "deployAmbientThread",
            "alwaysAmbient",
        ] {
            let v = match d.0.survey.optional_field(d.1, key)? {
                None => Empty,
                Some(Value::Number(n)) => Num(*n as f32),
                Some(Value::Symbol(s) | Value::Text(s)) => Text(s.clone()),
                Some(Value::Unresolved(s)) if s.starts_with('\'') && s.ends_with('\'') => {
                    Text(s.trim_matches('\'').into())
                }
                value => return Err(format!("invalid {}.{key} {value:?}", d.1)),
            };
            fields.put(DATA, key, v);
        }
        Ok(Self {
            images: Arc::new(
                d.0.survey
                    .blocks
                    .iter()
                    .filter(|(_, blocks)| {
                        blocks.len() == 1
                            && blocks[0].class.eq_ignore_ascii_case("ShapeBaseImageData")
                    })
                    .map(|(key, _)| key.clone())
                    .collect(),
            ),
            pilot: if d.1.eq_ignore_ascii_case("ScoutFlyer") {
                Some(pilot::Pilot::read(Data(d.0, d.1), inv, sounds)?)
            } else {
                None
            },
            guns: if d.1.eq_ignore_ascii_case("ScoutFlyer") {
                Some(guns::Scripts::read(Data(d.0, d.1), inv, sounds)?)
            } else {
                None
            },
            block: d.1.to_owned(),
            remove: Program::datablock(d.0, DATA, d.1, "onRemove")?,
            add: Program::datablock(d.0, DATA, d.1, "onAdd")?,
            fields,
            maximum,
        })
    }
}

#[derive(Clone, Default)]
pub(crate) struct Instance {
    images: Arc<BTreeSet<String>>,
    weapons: guns::State,
    triggers: BTreeMap<u32, bool>,
    pub mounted_images: BTreeMap<u32, String>,
    pub energy: f32,
    pub maximum: f32,
    pub rate: f32,
    pub mountable: bool,
    pub immobilized: bool,
    pub powered: bool,
    pub name: String,
    pub kind: String,
    pub sensor: String,
    object: u32,
    target: u32,
    pub removed: bool,
    registered: bool,
    threads: std::collections::BTreeMap<u32, String>,
    pending: Vec<(u32, u32, String)>,
}
impl Instance {
    pub fn release(&mut self, exit: &pilot::Entry) {
        self.triggers.extend(&exit.triggers);
    }
    pub fn object(&self) -> u32 {
        self.object
    }
    pub fn advance(&mut self, elapsed: u32) {
        self.pending.retain_mut(|(delay, slot, name)| {
            *delay = delay.saturating_sub(elapsed);
            if *delay != 0 {
                return true;
            }
            self.threads.insert(*slot, std::mem::take(name));
            false
        });
    }
    #[cfg(test)]
    pub fn sequence(&self, slot: u32) -> Option<&str> {
        self.threads.get(&slot).map(String::as_str)
    }
}

impl Lifecycle {
    pub fn remove(&self, instance: &mut Instance, fields: &mut Fields) -> Result<(), String> {
        if instance.removed {
            return Ok(());
        }
        let mut staged = fields.clone();
        staged.bind_objects(&self.fields);
        let id = instance.object;
        let mut host = Removal {
            instance: instance.clone(),
            block: &self.block,
        };
        self.remove
            .run(&mut host, &mut staged, &[Object(DATA), Object(id)])?;
        staged.take_object(id);
        host.instance.mounted_images.clear();
        host.instance.removed = true;
        host.instance.pending.clear();
        host.instance.threads.clear();
        *fields = staged;
        *instance = host.instance;
        Ok(())
    }
    pub fn spawn(
        &self,
        spawn: &crate::shape::VehicleSpawn,
        index: u32,
        fields: &mut Fields,
    ) -> Result<Instance, String> {
        fields.bind_objects(&self.fields);
        let object = index + BODY;
        for key in ["disablemove", "mountable", "deployed", "nametag", "team"] {
            fields.put(
                object,
                key,
                spawn.fields.get(key).map_or(Empty, |v| Text(v.clone())),
            );
        }
        let mut host = Instance {
            images: self.images.clone(),
            object,
            target: mission_target(index),
            maximum: self.maximum,
            ..Default::default()
        };
        self.add
            .run(&mut host, fields, &[Object(DATA), Object(object)])?;
        if let Some(guns) = &self.guns {
            guns.mount(&mut host, fields)?;
        }
        host.mountable = fields.get(object, "mountable").is_some_and(Val::truth);
        host.immobilized = fields.get(object, "immobilized").is_some_and(Val::truth);
        Ok(host)
    }
}

impl Native for Instance {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        self.images
            .get(key)
            .cloned()
            .map(Text)
            .ok_or_else(|| format!("unknown vehicle symbol {key}"))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        let object = self.object;
        if id.is_some_and(|id| id != object) {
            return Err(format!("unknown vehicle receiver for {name}"));
        }
        match (id, name, args) {
            (None, "createtarget", [Object(obj), tag, _, _, kind, _, _])
                if *obj == self.object && !self.registered =>
            {
                self.registered = true;
                self.name = tag.text()?;
                self.kind = kind.text()?;
                return Ok(Num(self.target as f32));
            }
            (Some(_), "gettarget", []) => {
                return Ok(Num(if self.registered {
                    self.target as f32
                } else {
                    -1.
                }))
            }
            (None, "settargetsensordata", [Num(id), Text(sensor)])
                if self.registered && *id == self.target as f32 =>
            {
                self.sensor = sensor.clone()
            }
            (Some(_), "setrechargerate", [Num(rate)]) if rate.is_finite() => self.rate = *rate,
            (Some(_), "setenergylevel", [Num(energy)]) if energy.is_finite() => {
                self.energy = energy.clamp(0., self.maximum)
            }
            (Some(_), "mountimage", [Text(image), Num(slot)])
                if (0. ..=31.).contains(slot)
                    && slot.fract() == 0.
                    && self.images.contains(image) =>
            {
                self.mounted_images.insert(*slot as u32, image.clone());
                return Ok(Num(1.));
            }
            (Some(_), "setselfpowered", []) => self.powered = true,
            (Some(_), "schedule", [Num(ms), Text(method), Num(slot), Text(seq)])
                if method.eq_ignore_ascii_case("playThread")
                    && (1. ..=60000.).contains(ms)
                    && ms.fract() == 0.
                    && (0. ..=31.).contains(slot)
                    && slot.fract() == 0. =>
            {
                self.pending.push((*ms as u32, *slot as u32, seq.clone()));
                return Ok(Num(self.pending.len() as f32));
            }
            _ => return Err(format!("unsupported vehicle add {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}

struct Removal<'a> {
    instance: Instance,
    block: &'a str,
}
impl Native for Removal<'_> {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        if ["$vehicleinfield[", "$vehicletotalcount[", "$vehiclemax["]
            .iter()
            .any(|prefix| key.starts_with(prefix))
        {
            return Ok(Empty);
        }
        Err(format!("unsupported vehicle removal symbol {key}"))
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (
                Object(i),
                "lastpilot" | "station" | "turret" | "shield" | "beacon" | "turretobject",
            ) if *i == self.instance.object => Ok(Empty),
            (Empty, "lastvehicle") => Ok(Empty),
            _ => Err(format!("unknown vehicle removal field {obj:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(DATA), "getname", []) => Ok(Text(self.block.into())),
            (Some(obj), "getdatablock", []) if obj == self.instance.object => Ok(Object(DATA)),
            (Some(obj), "getmountnodeobject", [_]) if obj == self.instance.object => Ok(Num(0.)),
            (None, "isobject", [val]) => Ok(Num(u8::from(matches!(val, Object(_))) as f32)),
            (None, "removetaggedstring", [_]) => {
                self.instance.name.clear();
                Ok(Empty)
            }
            (None, "freetarget", [Num(t)]) if *t == self.instance.target as f32 => {
                self.instance.registered = false;
                self.instance.sensor.clear();
                Ok(Empty)
            }
            _ => self.instance.call(id, name, args),
        }
    }
}

pub(crate) fn mission_fields() -> Fields {
    let mut fields = Fields::default();
    // Practice has no server countdown. Keep the original pre-game queue.
    fields.global("$countDownStarted", Num(0.));
    fields
}

#[test]
fn scheduled_threads_start_on_deadline_and_replace_their_slot() {
    let mut instance = Instance {
        object: BODY,
        ..Default::default()
    };
    for (delay, sequence) in [(12., "open"), (23., "idle")] {
        instance
            .call(
                Some(BODY),
                "schedule",
                &[
                    Num(delay),
                    Text("playThread".into()),
                    Num(2.),
                    Text(sequence.into()),
                ],
            )
            .unwrap();
    }
    instance.advance(11);
    assert_eq!(instance.sequence(2), None);
    instance.advance(1);
    assert_eq!(instance.sequence(2), Some("open"));
    instance.advance(13);
    assert_eq!(instance.sequence(2), Some("idle"));
}
