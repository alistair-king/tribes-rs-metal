//! Throw parameters shared by the supported loose inventory items.
use super::{Data, Definitions, Value};
use crate::script::{evaluate, lex};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Pack {
    Ammo,
    Energy,
    Repair,
    Shield,
    Cloak,
    Jammer,
    Motion,
    Pulse,
    Inventory,
}

// This order is also used for the model, audio and instance arrays in the viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum SensorKind {
    Motion,
    Pulse,
}

impl Pack {
    pub fn sensor(self) -> Option<SensorKind> {
        match self {
            Self::Motion => Some(SensorKind::Motion),
            Self::Pulse => Some(SensorKind::Pulse),
            _ => None,
        }
    }
}

pub(super) const FILES: [&str; 3] = [
    "scripts/inventory.cs",
    "scripts/item.cs",
    "scripts/turret.cs",
];

#[derive(Debug, Clone)]
pub(crate) struct Toss {
    pub sound: String,
    pub pickup_sound: String,
    pub speed: f32,
    pub lift: f32,
    pub life: f32,
    pub fade: f32,
    pub physics: [Physics; Pack::Inventory as usize + 1],
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Physics {
    pub mass: f32,
    pub bounce: f32,
    pub friction: f32,
    pub radius: f32,
}

impl Toss {
    pub(super) fn read(
        defs: &Definitions,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, String> {
        let source = |name: &str| {
            files
                .get(name)
                .map(|data| {
                    data.iter()
                        .map(|b| char::from(*b).to_ascii_lowercase())
                        .collect::<String>()
                })
                .ok_or_else(|| format!("missing {name}"))
        };
        let inventory = source(FILES[0])?;
        let items = source(FILES[1])?;
        fn after<'a>(tokens: &[&'a str], prefix: &[&str]) -> Result<&'a str, String> {
            tokens
                .windows(prefix.len() + 1)
                .find(|w| w.starts_with(prefix))
                .map(|w| w[prefix.len()])
                .ok_or_else(|| format!("missing throw setting {prefix:?}"))
        }
        fn time(tokens: &[&str], key: &str) -> Result<f32, String> {
            let expr = tokens
                .windows(2)
                .position(|w| w == [key, "="])
                .and_then(|start| tokens[start + 2..].split(|t| *t == ";").next())
                .ok_or_else(|| format!("missing {key}"))?;
            match evaluate(expr, &BTreeMap::new()) {
                Value::Number(n) if (1.0..=600000.).contains(&n) => Ok(n as f32 * 0.001),
                _ => Err(format!("invalid {key}")),
            }
        }
        let tokens = lex(&inventory)?;
        let start = tokens
            .windows(2)
            .position(|w| w == ["function", "shapebase::throwobject"])
            .ok_or("missing throwObject")?;
        let body = &tokens[start..];
        let speed = after(body, &["vectorscale", "(", "%eye", ","])?
            .parse::<f32>()
            .map_err(|_| "invalid throw speed")?;
        let vector = after(body, &["vectoradd", "(", "%vec", ",", "vectorscale", "("])?
            .trim_matches('"')
            .split_whitespace()
            .map(str::parse::<f32>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "invalid throw lift")?;
        let [0., 0., lift] = vector[..] else {
            return Err("unexpected throw vector".into());
        };
        let tokens = lex(&items)?;
        let life = time(&tokens, "$itempoptime")?;
        let fade = time(&tokens, "%itemfadetime")?;
        if fade > life || !(0.0..=500.).contains(&speed) || !(0.0..=500.).contains(&lift) {
            return Err("invalid throw parameters".into());
        }
        let mut item_defs = Definitions::default();
        item_defs.survey.add(FILES[1], &files[FILES[1]])?;
        let sound = |name| -> Result<String, String> {
            Ok(format!(
                "audio/{}",
                Data(&item_defs, name)
                    .text("filename")?
                    .to_ascii_lowercase()
            ))
        };
        let physics = |item| -> Result<Physics, String> {
            let data = Data(defs, item);
            Ok(Physics {
                mass: data.positive("mass")?,
                bounce: data.fraction("elasticity")?,
                friction: data.fraction("friction")?,
                radius: data.positive("pickupRadius")?,
            })
        };
        Ok(Self {
            sound: sound("ItemThrowSound")?,
            pickup_sound: sound("ItemPickupSound")?,
            speed,
            lift,
            life,
            fade,
            physics: [
                physics("AmmoPack")?,
                physics("EnergyPack")?,
                physics("RepairPack")?,
                physics("ShieldPack")?,
                physics("CloakingPack")?,
                physics("SensorJammerPack")?,
                physics("MotionSensorDeployable")?,
                physics("PulseSensorDeployable")?,
                physics("InventoryDeployable")?,
            ],
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Active {
    pub minimum: f32,
    pub drain: f32,
    pub sound: String,
}
impl Active {
    pub(super) fn read(defs: &Definitions, item: &str) -> Result<Self, String> {
        let image = Data(defs, Data(defs, item).text("image")?);
        let state = |name: &str| {
            (0..32)
                .find(|i| {
                    image
                        .text(&format!("stateName[{i}]"))
                        .is_ok_and(|s| s.eq_ignore_ascii_case(name))
                })
                .ok_or_else(|| format!("missing {item} state {name}"))
        };
        let activate = state(image.text("stateTransitionOnTriggerDown[0]")?)?;
        let off = image.text(&format!("stateTransitionOnNoAmmo[{activate}]"))?;
        let deactivate = state(off)?;
        if image.flag("usesEnergy")? != 1
            || image.text(&format!("stateTransitionOnTriggerUp[{activate}]"))? != off
            || image.text(&format!("stateScript[{activate}]"))? != "onActivate"
            || image.text(&format!("stateScript[{deactivate}]"))? != "onDeactivate"
            || state(image.text(&format!("stateTransitionOnTimeout[{deactivate}]"))?)? != 0
        {
            return Err("unsupported pack states".into());
        }
        let sound = image.symbol(&format!("stateSound[{activate}]"))?;
        let path = Data(defs, sound).text("filename")?.to_ascii_lowercase();
        if !path.starts_with("fx/packs/") || path.contains("..") || !path.ends_with(".wav") {
            return Err("invalid pack sound".into());
        }
        Ok(Self {
            minimum: image.positive("minEnergy")?,
            drain: image.positive(&format!("stateEnergyDrain[{activate}]"))?,
            sound: format!("audio/{path}"),
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Cloak {
    pub active: Active,
    pub damage_threshold: f32,
    pub reveal_ms: u32,
}
impl Cloak {
    pub(super) fn read(defs: &Definitions) -> Result<Self, String> {
        let active = Active::read(defs, "CloakingPack")?;
        // Only the surviving hit branch of Armor::damageObject schedules a reveal.
        let tokens = defs
            .functions
            .get("armor::damageobject")
            .ok_or("missing damageObject")?;
        let body: Vec<_> = tokens.iter().map(|s| s.to_ascii_lowercase()).collect();
        let body: Vec<_> = body.iter().map(String::as_str).collect();
        let index = body
            .windows(5)
            .rposition(|w| w == ["else", "if", "(", "%amount", ">"])
            .ok_or("missing cloak damage threshold")?;
        let [threshold, ")", "{", "if", "(", condition @ ..] = &body[index + 5..] else {
            return Err("unsupported damage threshold".into());
        };
        let reveal = condition
            .strip_prefix(&["%targetobject", ".", "station", "$", "=", "\"\"", "&", "&"])
            .and_then(|t| t.strip_prefix(&["%targetobject", ".", "iscloaked", "(", ")", ")", "{"]))
            .and_then(|t| {
                t.strip_prefix(&["%targetobject", ".", "setcloaked", "(", "false", ")", ";"])
            })
            .ok_or("unsupported damage reveal condition")?;
        let schedule = reveal
            .strip_prefix(&[
                "%targetobject",
                ".",
                "recloak",
                "=",
                "%targetobject",
                ".",
                "schedule",
                "(",
            ])
            .ok_or("missing damage recloak schedule")?;
        let [delay, ",", "\"setcloaked\"", ",", "true", ")", ";", "}", "playpain", ..] = schedule
        else {
            return Err("unsupported damage recloak schedule".into());
        };
        let damage_threshold = threshold
            .parse::<f32>()
            .map_err(|_| "invalid cloak threshold")?;
        let reveal_ms = delay.parse::<u32>().map_err(|_| "invalid cloak delay")?;
        if !(0.0..=100.).contains(&damage_threshold) || !(1..=60000).contains(&reveal_ms) {
            return Err("invalid damage reveal".into());
        }
        Ok(Self {
            active,
            damage_threshold,
            reveal_ms,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Sensor {
    pub pings: bool,
    radius: f32,
    min_speed: f32,
    sees_cloak: bool,
    sees_jammed: bool,
}

impl Sensor {
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self {
            radius: 60.,
            min_speed: 2.,
            sees_cloak: true,
            sees_jammed: false,
            pings: false,
        }
    }
    fn read(defs: &Definitions, name: &str) -> Result<Self, String> {
        let data = Data(defs, name);
        let present = |k| defs.survey.optional_field(name, k).map(|f| f.is_some());
        let flag = |k| -> Result<bool, String> { Ok(present(k)? && data.flag(k)? == 1) };
        if !flag("detects")? || !flag("detectsUsingLOS")? {
            return Err(format!("unsupported detection rules for {name}"));
        }
        Ok(Self {
            pings: flag("detectionPings")?,
            radius: data.positive("detectRadius")?,
            min_speed: if present("detectMinVelocity")? {
                data.positive("detectMinVelocity")?
            } else {
                0.
            },
            sees_cloak: flag("detectsCloaked")?,
            sees_jammed: flag("detectsActiveJammed")?,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Jammer {
    pub active: Active,
    pub radius: f32,
    pub player: Sensor,
}

impl Jammer {
    pub(super) fn read(defs: &Definitions) -> Result<Self, String> {
        let active = Active::read(defs, "SensorJammerPack")?;
        let tokens = defs
            .functions
            .get("sensorjammerpackimage::onactivate")
            .ok_or("missing jammer activation")?;
        let name = tokens
            .windows(10)
            .find(|w| {
                w[0].eq_ignore_ascii_case("setTargetSensorData")
                    && w[1..8] == ["(", "%obj", ".", "client", ".", "target", ","]
                    && w[9] == ")"
            })
            .ok_or("unsupported jammer sensor binding")?;
        let field = Data(defs, &name[8]);
        for key in ["jams", "jamsOnlyGroup", "jamsUsingLOS"] {
            if field.flag(key)? != 1 {
                return Err(format!("unsupported jammer rule {key}"));
            }
        }
        Ok(Self {
            active,
            radius: field.positive("jamRadius")?,
            player: Sensor::read(defs, "PlayerSensor")?,
        })
    }
}

impl Sensor {
    pub(crate) fn detects(&self, distance: f32, speed: f32, cloaked: bool, jammed: bool) -> bool {
        distance <= self.radius
            && speed >= self.min_speed
            && (!cloaked || self.sees_cloak)
            && (!jammed || self.sees_jammed)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SensorPack {
    pub hull: super::sensor::Hull,
    pub power_delay_ms: u32,
    pub detector: Sensor,
    pub shape: String,
    pub sound: String,
    pub charges: u32,
    pub limit: usize,
    pub reach: f32,
    pub clearance: f32,
    pub slope: f32,
    pub allowed: [bool; 3],
}

impl SensorPack {
    pub(super) fn read(
        defs: &Definitions,
        name: &str,
        inv: &crate::Inventory,
        types: [f64; 5],
    ) -> Result<Self, String> {
        let item = Data(defs, name);
        let image = Data(defs, item.text("image").or_else(|_| item.symbol("image"))?);
        let model = Data(defs, image.symbol("deployed")?);
        let power_delay_ms = if model.flag("deployAmbientThread")? == 1 {
            let body = defs
                .functions
                .get("staticshapedata::ongainpowerenabled")
                .ok_or("missing static shape power callback")?;
            body.windows(10)
                .find(|w| {
                    w[0].eq_ignore_ascii_case("schedule")
                        && w[1] == "("
                        && w[3..]
                            .iter()
                            .zip([
                                ",",
                                "\"playThread\"",
                                ",",
                                "$PowerThread",
                                ",",
                                "\"Power\"",
                                ")",
                            ])
                            .all(|(a, b)| a.eq_ignore_ascii_case(b))
                })
                .and_then(|w| w[2].parse::<u32>().ok())
                .ok_or("unknown deployable power delay")?
        } else {
            0
        };
        let sound = Data(defs, image.symbol("deploySound")?)
            .text("filename")?
            .to_lowercase();
        let shape = model.text("shapeFile")?.to_lowercase();
        let Some(Value::Number(limit)) = defs.globals.get(&format!(
            "$teamdeployablemax[{}]",
            name.to_ascii_lowercase()
        )) else {
            return Err(format!("missing team limit for {name}"));
        };
        let charges = item.number("maxSensors", 1., 255.)?;
        let reach = image.positive("maxDeployDis")?;
        let clearance = image.positive("minDeployDis")?;
        if !(1. ..=32.).contains(limit)
            || limit.fract() != 0.
            || charges.fract() != 0.
            || reach <= clearance
            || !sound.starts_with("fx/")
            || !sound.ends_with(".wav")
            || sound.contains("..")
            || shape.contains('/')
            || !shape.ends_with(".dts")
        {
            return Err(format!("invalid sensor data for {name}"));
        }
        let allowed = |armour| {
            Data(defs, armour)
                .flag(&format!("max[{name}]"))
                .map(|v| v == 1)
        };
        Ok(Self {
            hull: super::sensor::Hull::read(defs, model.1, inv, types)?,
            power_delay_ms,
            detector: Sensor::read(defs, model.symbol("sensorData")?)?,
            shape,
            sound: format!("audio/{sound}"),
            limit: *limit as usize,
            charges: charges as u32,
            reach,
            clearance,
            slope: image.number("maxDepSlope", 0., 360.)? as f32,
            allowed: [
                allowed("LightMaleHumanArmor")?,
                allowed("MediumMaleHumanArmor")?,
                allowed("HeavyMaleHumanArmor")?,
            ],
        })
    }
}
