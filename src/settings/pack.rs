//! Loose inventory physics, energy pack state tables and sensor settings.
use super::{Data, Definitions, Value};

use crate::{image_state::Graph, script::runtime::Program};
use std::{collections::BTreeMap, sync::Arc};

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
    Satchel,
    Landspike,
    SpiderClamp,
}

// This order is also used for the model, audio and instance arrays in the viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum SensorKind {
    Motion,
    Pulse,
}

impl Pack {
    pub(crate) fn turret(self) -> Option<usize> {
        match self {
            Self::Landspike => Some(0),
            Self::SpiderClamp => Some(1),
            _ => None,
        }
    }
    pub fn sensor(self) -> Option<SensorKind> {
        match self {
            Self::Motion => Some(SensorKind::Motion),
            Self::Pulse => Some(SensorKind::Pulse),
            _ => None,
        }
    }
}

pub(super) const FILES: [&str; 2] = ["scripts/inventory.cs", "scripts/turret.cs"];

pub(crate) fn backpack_slot(defs: &Definitions) -> Result<f32, String> {
    match defs.globals.get("$backpackslot") {
        Some(Value::Number(n)) if n.fract() == 0. && (0.0..=255.).contains(n) => Ok(*n as f32),
        _ => Err("missing or invalid $BackpackSlot".into()),
    }
}

// Indexed by Pack, shared by physics lookup and script method dispatch.
pub(crate) const ITEMS: [&str; Pack::SpiderClamp as usize + 1] = [
    "AmmoPack",
    "EnergyPack",
    "RepairPack",
    "ShieldPack",
    "CloakingPack",
    "SensorJammerPack",
    "MotionSensorDeployable",
    "PulseSensorDeployable",
    "InventoryDeployable",
    "SatchelCharge",
    "TurretOutdoorDeployable",
    "TurretIndoorDeployable",
];

#[derive(Debug, Clone)]
pub(crate) struct Toss {
    pub weapons: Option<Arc<super::pack_transfer::weapon::Scripts>>,
    pub scripts: Arc<super::pack_transfer::Transfer>,
    pub sound: String,
    pub pickup_sound: String,
    pub physics: [Physics; Pack::SpiderClamp as usize + 1],
}

#[derive(Debug, Clone)]
pub(crate) struct Physics {
    pub liquid: Arc<super::item_liquid::Rules>,
    pub mass: f32,
    pub bounce: f32,
    pub friction: f32,
    pub radius: f32,
}

impl Physics {
    pub(super) fn read(data: Data, inv: &crate::Inventory) -> Result<Self, String> {
        Ok(Self {
            liquid: super::item_liquid::Rules::read(&data, inv)?.into(),
            mass: data.positive("mass")?,
            bounce: data.fraction("elasticity")?,
            friction: data.fraction("friction")?,
            radius: data.positive("pickupRadius")?,
        })
    }
}
impl Toss {
    pub(super) fn read(defs: &Definitions, inv: &crate::Inventory) -> Result<Self, String> {
        let sound = |name| -> Result<String, String> {
            Ok(format!(
                "audio/{}",
                Data(defs, name).text("filename")?.to_ascii_lowercase()
            ))
        };
        Ok(Self {
            weapons: Some(super::pack_transfer::weapon::Scripts::read(defs, inv)?.into()),
            scripts: super::pack_transfer::Transfer::read(defs)?.into(),
            sound: sound("ItemThrowSound")?,
            pickup_sound: sound("ItemPickupSound")?,
            physics: ITEMS
                .into_iter()
                .map(|item| Physics::read(Data(defs, item), inv))
                .collect::<Result<Vec<_>, _>>()?
                .try_into()
                .unwrap(),
        })
    }
}

#[derive(Debug)]
pub(crate) struct Active {
    pub slot: f32,
    pub minimum: f32,
    pub graph: Graph,
    pub callbacks: BTreeMap<usize, (String, Program)>,
    pub mount: Option<Program>,
    pub unmount: Program,
    pub sound: String,
}
impl Active {
    pub(super) fn read(defs: &Definitions, item: &str) -> Result<Arc<Self>, String> {
        let image = Data(defs, Data(defs, item).text("image")?);
        if image.flag("usesEnergy")? != 1 {
            return Err(format!("expected energy image for {item}"));
        }
        let graph = Graph::latched(&defs.survey, image.1)?;
        let bind = |method: &str| Program::load(defs, &format!("{}::{method}", image.1));
        let mut callbacks = BTreeMap::new();
        for i in graph.scripts() {
            let name = image.text(&format!("stateName[{i}]"))?;
            callbacks.insert(
                i,
                (
                    name.to_string(),
                    bind(image.text(&format!("stateScript[{i}]"))?)?,
                ),
            );
        }
        let mount = defs
            .functions
            .contains_key(&format!("{}::onmount", image.1.to_ascii_lowercase()))
            .then(|| bind("onMount"))
            .transpose()?;
        Ok(Arc::new(Self {
            slot: backpack_slot(defs)?,
            minimum: image.positive("minEnergy")?,
            graph,
            callbacks,
            mount,
            unmount: bind("onUnmount")?,
            sound: activation_sound(&image, activation_slot(&image)?)?,
        }))
    }
}
pub(super) fn activation_slot(image: &Data) -> Result<usize, String> {
    state_slot(image, image.text("stateTransitionOnTriggerDown[0]")?)
}
fn state_slot(image: &Data, name: &str) -> Result<usize, String> {
    (0..32)
        .find(|i| {
            image
                .text(&format!("stateName[{i}]"))
                .is_ok_and(|v| v.eq_ignore_ascii_case(name))
        })
        .ok_or_else(|| format!("missing {} state {name}", image.1))
}
pub(super) fn activation_sound(image: &Data, activate: usize) -> Result<String, String> {
    let sound = image.symbol(&format!("stateSound[{activate}]"))?;
    let path = Data(image.0, sound).text("filename")?.to_ascii_lowercase();
    if !path.starts_with("fx/packs/") || path.contains("..") || !path.ends_with(".wav") {
        return Err("invalid pack sound".into());
    }
    Ok(format!("audio/{path}"))
}

#[derive(Clone, Debug)]
pub(crate) struct Cloak {
    pub active: Arc<Active>,
}
impl Cloak {
    pub(super) fn read(defs: &Definitions) -> Result<Self, String> {
        Ok(Self {
            active: Active::read(defs, "CloakingPack")?,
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
    pub(crate) fn read(defs: &Definitions, name: &str) -> Result<Self, String> {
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
    pub active: Arc<Active>,
    pub radius: f32,
    pub player: Sensor,
}

impl Jammer {
    pub(super) fn read(defs: &Definitions) -> Result<Self, String> {
        let active = Active::read(defs, "SensorJammerPack")?;
        let name = super::equipment::jammer_profile(defs)?;
        let field = Data(defs, &name);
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
    #[cfg(test)]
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
        types: [f64; super::shield::GROUND],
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
            #[cfg(test)]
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
