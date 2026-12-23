//! Script and model inputs for the walk-up deployable inventory station.
use super::{Data, Definitions, Inventory, Value};
use crate::station::trigger::Opening;

#[derive(Debug, Clone)]
pub(crate) struct Field {
    pub file: String,
    pub repair: bool,
    pub deploy_sound: super::StateSound,
    pub sound: String,
    #[cfg(test)]
    pub limit: usize,

    pub reach: f32,
    pub flat_reach: f32,
    pub slope: f32,
    pub clearance: [f32; 2],
    pub allowed: [bool; 3],
    pub opening: f32,
    pub ready: f32,
    pub trigger: Opening,
}
impl Field {
    pub fn read(defs: &Definitions, inv: &Inventory) -> Result<Self, String> {
        let item = Data(defs, "InventoryDeployable");
        let image = Data(defs, item.text("image")?);
        let model = Data(defs, image.symbol("deployed")?);
        let file = model.text("shapeFile")?.to_lowercase();
        if file.contains('/') || !file.ends_with(".dts") {
            return Err("invalid deployed inventory station".into());
        }
        let shape = inv
            .asset(&format!("shapes/{file}"))
            .map_err(|e| e.to_string())?;
        let duration =
            |label: &[u8]| crate::shape::station_duration(shape, label).map_err(|e| e.to_string());
        let global = |name: &str| match defs.globals.get(name) {
            Some(Value::Number(n)) if (1. ..=1000.).contains(n) => Ok(*n as f32),
            _ => Err(format!("invalid {name}")),
        };
        global("$inventoryspaceradius")?;
        let limit = global("$teamdeployablemax[inventorydeployable]")?;
        if limit > 32. || limit.fract() != 0. {
            return Err("invalid station limit".into());
        }
        let ready = duration(b"Activate")?;
        let sound = |name: &str| -> Result<String, String> {
            let path = Data(defs, name.trim_matches('"'))
                .text("filename")?
                .to_lowercase();
            if !path.starts_with("fx/") || path.contains("..") || !path.ends_with(".wav") {
                return Err("invalid inventory sound".into());
            }
            Ok(format!("audio/{path}"))
        };
        let allowed = |name| {
            Data(defs, name)
                .flag("max[InventoryDeployable]")
                .map(|n| n == 1)
        };
        let reach = image.positive("maxDeployDis")?;
        crate::station::callback::Entry::load(defs, "DeployedStationInventory", ready)?;
        Ok(Self {
            file,
            repair: model.flag("doesRepair")? != 0,
            deploy_sound: super::StateSound::read(
                defs,
                image.symbol("deploySound")?,
                0,
                crate::combat::Weapon::Disc,
            )?,
            sound: sound(&crate::station::callback::sound(
                defs,
                "DeployedStationInventory",
            )?)?,
            #[cfg(test)]
            limit: limit as usize,

            reach,
            flat_reach: image.positive("flatMaxDeployDis")?,
            slope: image.number("maxDepSlope", 0., 90.)? as f32,
            clearance: [
                image.positive("flatMinDeployDis")?,
                image.positive("minDeployDis")?,
            ],
            allowed: [
                allowed("LightMaleHumanArmor")?,
                allowed("MediumMaleHumanArmor")?,
                allowed("HeavyMaleHumanArmor")?,
            ],
            opening: duration(b"Deploy")?,
            ready,
            trigger: Opening::load(defs, image.symbol("deployed")?)?,
        })
    }
}
