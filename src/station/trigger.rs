//! Fixed stations create their trigger on add. Field stations wait for deployment.
//! Stage the trigger until the script registers and attaches it.
use crate::{
    collision::V,
    script::{
        runtime::{basis, Fields, Native, Program, Val},
        Definitions, Value,
    },
};
use std::{collections::BTreeMap, sync::Arc};
const DATA: u32 = 1;
const STATION: u32 = 2;
const TRIGGER: u32 = 3;

#[derive(Debug, Clone)]
pub(crate) struct Opening {
    code: Arc<Program>,
    fields: Fields,
    thread: f32,
}
#[derive(Debug, Clone)]
pub(crate) struct Trigger {
    pub self_power: bool,
    pub(crate) origin: V,
    axes: [V; 3],
    low: V,
    high: V,
}
impl Trigger {
    pub(crate) fn data(
        defs: &Definitions,
        name: &str,
        id: u32,
        fields: &mut Fields,
    ) -> Result<(), String> {
        for key in [
            "deployedObject",
            "doesRepair",
            "ambientThreadPowered",
            "humSound",
            "targetTypeTag",
            "targetNameTag",
            "rechargeRate",
            "deployAmbientThread",
            "alwaysAmbient",
        ] {
            let value = match defs.survey.optional_field(name, key)? {
                Some(Value::Number(n)) => Val::Num(*n as f32),
                Some(Value::Text(s)) => Val::Text(s.clone()),
                Some(Value::Unresolved(s)) if s.starts_with('\'') && s.ends_with('\'') => {
                    Val::Text(s.trim_matches('\'').into())
                }
                Some(Value::Symbol(s)) if s.eq_ignore_ascii_case("false") => Val::Num(0.),
                Some(Value::Symbol(s)) if s.eq_ignore_ascii_case("true") => Val::Num(1.),
                Some(Value::Symbol(s)) if key == "humSound" => Val::Text(s.clone()),
                None => Val::Empty,
                _ => return Err(format!("unsupported station field {key}")),
            };
            fields.put(id, key, value);
        }
        Ok(())
    }
    // Run the fixed pad in local coordinates. Mission transforms are applied at overlap.
    pub fn fixed(defs: &Definitions) -> Result<Self, String> {
        let name = "StationInventory";
        let code = Program::datablock(defs, DATA, name, "onAdd")?;
        let mut fields = Fields::default();
        fields.put(STATION, "nameTag", Val::Empty);
        Self::data(defs, name, DATA, &mut fields)?;
        let mut host = Host {
            station: "0 0 0 0 0 1 0".into(),
            ..Default::default()
        };
        code.run(
            &mut host,
            &mut fields,
            &[Val::Object(DATA), Val::Object(STATION)],
        )?;
        host.finish(&fields)
    }
    #[cfg(test)]
    pub fn fixture() -> Self {
        Self {
            self_power: false,
            origin: V::default(),
            axes: basis(V(0., 0., 1.), 0.).unwrap(),
            low: V(-0.75, -0.75, 0.1),
            high: V(0.75, 0.75, 2.4),
        }
    }

    pub(super) fn center(&self) -> V {
        let V(x, y, z) = (self.low + self.high) * 0.5;
        self.origin + self.axes[0] * x + self.axes[1] * y + self.axes[2] * z
    }
    pub fn overlaps(&self, pos: V, radius: f32) -> bool {
        let offset = pos - self.origin;
        let [x, y, z] = self.axes.map(|axis| axis.dot(offset));
        x >= self.low.0 - radius
            && x <= self.high.0 + radius
            && y >= self.low.1 - radius
            && y <= self.high.1 + radius
            && z <= self.high.2
            && z + crate::movement::EYE >= self.low.2
    }
}
impl super::Placed {
    pub fn advance(&mut self, field: &crate::settings::field::Field, ms: u64) {
        let before = self.age_ms;
        self.age_ms += ms;
        let end = field.opening * 1000.;
        if (before as f32) < end && self.age_ms as f32 >= end {
            match field.trigger.run(self.center, self.forward) {
                Ok(trigger) => self.trigger = Some(trigger),
                Err(e) => eprintln!("Station opening failed: {e}"),
            }
        }
    }
}
impl Opening {
    pub fn load(defs: &Definitions, name: &str) -> Result<Self, String> {
        let Some(Value::Number(thread)) = defs.globals.get("$deploythread") else {
            return Err("missing deploy thread".into());
        };
        let mut fields = Fields::default();
        Trigger::data(defs, name, DATA, &mut fields)?;
        super::power::Feed::default().bind(&mut fields, STATION);
        let code = Self {
            fields,
            code: Program::bound_callback(
                defs,
                DATA,
                name,
                &format!("{name}::onEndSequence"),
                &[("", STATION, "GameBase")],
            )?
            .into(),
            thread: *thread as f32,
        };
        code.run(V::default(), V(0., 1., 0.))?;
        Ok(code)
    }
    pub(super) fn run(&self, V(x, y, z): V, forward: V) -> Result<Trigger, String> {
        let mut fields = self.fields.clone();
        let mut host = Host {
            station: format!("{x} {y} {z} 0 0 1 {}", forward.0.atan2(forward.1)),
            ..Default::default()
        };
        self.code.run(
            &mut host,
            &mut fields,
            &[
                Val::Object(DATA),
                Val::Object(STATION),
                Val::Num(self.thread),
            ],
        )?;
        if !host.powered {
            return Err("unpowered deployed station".into());
        }
        host.finish(&fields)
    }
}
impl Host {
    fn finish(self, fields: &Fields) -> Result<Trigger, String> {
        let host = self;
        if !host.added
            || fields.get(STATION, "trigger") != Some(&Val::Object(TRIGGER))
            || ["station", "mainObj", "disableObj"]
                .iter()
                .any(|key| fields.get(TRIGGER, key) != Some(&Val::Object(STATION)))
        {
            return Err("incomplete station trigger".into());
        }
        let [x, y, z, u, v, w, angle] = host.transform.ok_or("missing trigger transform")?;
        let axes = basis(V(u, v, w), angle)?;
        let [l, d, b, width, a, c, e, depth, f, g, h, height] =
            host.bounds.ok_or("missing trigger shape")?;
        if [a, c, e, f, g, h] != [0.; 6]
            || width <= 0.
            || depth >= 0.
            || height <= 0.
            || axes[2].2 <= 0.
        {
            return Err("unsupported trigger geometry".into());
        }
        Ok(Trigger {
            self_power: fields.get(STATION, "selfPower").is_some_and(Val::truth),
            origin: V(x, y, z),
            axes,
            low: V(l, d + depth, b),
            high: V(l + width, d, b + height),
        })
    }
}
#[derive(Default)]
struct Host {
    station: String,
    slots: Vec<String>,
    transform: Option<[f32; 7]>,
    bounds: Option<[f32; 12]>,
    powered: bool,
    added: bool,
}
impl Native for Host {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "stationtrigger" => Ok(Val::Text(key.into())),
            _ => Err(format!("unknown trigger symbol {key}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if self.bounds.is_some()
            || class != Val::Text("trigger".into())
            || fields.get("datablock") != Some(&Val::Text("stationtrigger".into()))
        {
            return Err("unsupported trigger creation".into());
        }
        let shape = fields
            .get("polyhedron")
            .ok_or("missing trigger polyhedron")?
            .text()?;
        self.bounds = Some(crate::interior::vector(&shape).map_err(|_| "invalid trigger bounds")?);
        Ok(Val::Object(TRIGGER))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(4), "getslottransform", [Val::Num(i)]) if *i >= 0. && i.fract() == 0. => {
                return self
                    .slots
                    .get(*i as usize)
                    .cloned()
                    .map(Val::Text)
                    .ok_or("invalid vehicle station slot".into())
            }
            (Some(STATION), "getdatablock", []) => return Ok(Val::Object(DATA)),
            (Some(STATION), "setrechargerate", [Val::Num(n)]) if *n >= 0. && n.is_finite() => {}
            // No network target registry in the offline range.
            (None, "createtarget", [Val::Object(STATION), _, _, _, _, _, _]) => {
                return Ok(Val::Num(-1.))
            }
            (Some(STATION), "getgroup", []) => return Ok(Val::Object(super::power::GROUP)),
            (Some(STATION), "isenabled", []) => return Ok(Val::Num(1.)),
            (Some(STATION), "setpoweredstate", [on]) => self.powered = on.truth(),
            // The deployed model's playback is driven by its existing animation clock.
            (Some(STATION), "playthread", [_, Val::Text(sequence)])
                if sequence.eq_ignore_ascii_case("power") => {}
            (Some(STATION), "gettransform", []) => return Ok(Val::Text(self.station.clone())),
            (None, "missioncleanup.add", [Val::Object(TRIGGER)]) => self.added = true,
            (Some(TRIGGER), "settransform", [Val::Text(s)]) => {
                self.transform =
                    Some(crate::interior::vector(s).map_err(|_| "invalid trigger transform")?)
            }
            _ => return Err(format!("unsupported trigger call {name}")),
        }
        Ok(Val::Empty)
    }
}

#[derive(Debug)]
pub(crate) struct Mobile {
    create: Program,
    fields: Fields,
}
impl Mobile {
    pub fn read(defs: &Definitions) -> Result<Self, String> {
        let name = "MobileInvStation";
        let mut fields = Fields::default();
        Trigger::data(defs, name, DATA, &mut fields)?;
        fields.put(STATION, "vehicle", Val::Object(4));
        fields.put(STATION, "nameTag", Val::Empty);
        Ok(Self {
            create: Program::datablock(defs, DATA, name, "createTrigger")?,
            fields,
        })
    }
    pub fn run(&self, slots: Vec<String>) -> Result<Trigger, String> {
        let mut host = Host {
            slots,
            ..Default::default()
        };
        let mut fields = self.fields.clone();
        self.create.run(
            &mut host,
            &mut fields,
            &[Val::Object(DATA), Val::Object(STATION)],
        )?;
        host.finish(&fields)
    }
}

#[test]
fn tilted_station_trigger_uses_its_mount_axes() {
    let mut trigger = Trigger::fixture();
    trigger.axes = basis(V(1., 0., 0.), 0.1).unwrap();
    trigger.origin = V(3., 5., 11.);
    let at = |y| trigger.origin + trigger.axes[1] * y + trigger.axes[2] * 2.;
    assert!(trigger.overlaps(at(0.74), 0.));
    assert!(!trigger.overlaps(at(0.76), 0.));
}
