//! Bind unoccupied mission vehicles before their first physics update.
use super::Data;
use crate::script::{
    runtime::{Fields, Native, Program, Val},
    Value,
};
use Val::*;

const DATA: u32 = 1;
const BODY: u32 = 2;

#[derive(Debug)]
pub(crate) struct Opening {
    add: Program,
    fields: Fields,
    maximum: f32,
}

impl Opening {
    pub(super) fn read(d: Data) -> Result<Self, String> {
        let mut fields = Fields::default();
        let maximum = d.positive("maxEnergy")?;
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
            add: Program::datablock(d.0, DATA, d.1, "onAdd")?,
            fields,
            maximum,
        })
    }
}

#[derive(Default)]
pub(crate) struct Instance {
    pub energy: f32,
    pub maximum: f32,
    pub rate: f32,
    pub mountable: bool,
    pub immobilized: bool,
    pub powered: bool,
    pub name: String,
    pub kind: String,
    pub sensor: String,
    target: u32,
    registered: bool,
    threads: std::collections::BTreeMap<u32, String>,
    pending: Vec<(u32, u32, String)>,
}
impl Instance {
    pub fn object(&self) -> u32 {
        self.target + BODY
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

impl Opening {
    pub fn spawn(
        &self,
        spawn: &crate::shape::VehicleSpawn,
        target: u32,
        fields: &mut Fields,
    ) -> Result<Instance, String> {
        fields.bind_objects(&self.fields);
        let object = target + BODY;
        for key in ["disablemove", "mountable", "deployed", "nametag"] {
            fields.put(
                object,
                key,
                spawn.fields.get(key).map_or(Empty, |v| Text(v.clone())),
            );
        }
        let mut host = Instance {
            target,
            maximum: self.maximum,
            ..Default::default()
        };
        self.add
            .run(&mut host, fields, &[Object(DATA), Object(object)])?;
        host.mountable = fields.get(object, "mountable").is_some_and(Val::truth);
        host.immobilized = fields.get(object, "immobilized").is_some_and(Val::truth);
        Ok(host)
    }
}

impl Native for Instance {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        let object = self.target + BODY;
        if id.is_some_and(|id| id != object) {
            return Err(format!("unknown vehicle receiver for {name}"));
        }
        match (id, name, args) {
            (None, "createtarget", [Object(obj), tag, _, _, kind, _, _])
                if *obj == self.target + BODY && !self.registered =>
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

pub(crate) fn mission_fields() -> Fields {
    let mut fields = Fields::default();
    // Practice has no server countdown. Keep the original pre-game queue.
    fields.global("$countDownStarted", Num(0.));
    fields
}

#[test]
fn scheduled_threads_start_on_deadline_and_replace_their_slot() {
    let mut instance = Instance::default();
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
