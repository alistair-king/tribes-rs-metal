//! Script and model inputs for the walk-up deployable inventory station.
use super::{Data, Definitions, Inventory, Value};
use crate::station::after;

#[derive(Debug, Clone)]
pub(crate) struct Field {
    pub file: String,
    pub deploy_sound: String,
    pub sound: String,
    pub limit: usize,
    pub spacing: f32,
    pub reach: f32,
    pub slope: f32,
    pub clearance: [f32; 2],
    pub allowed: [bool; 3],
    pub opening: f32,
    pub ready: f32,
    pub lock: f32,
    pub speed: f32,
    pub half: f32,
    pub front: [f32; 2],
    pub vertical: [f32; 2],
}
impl Field {
    pub fn read(defs: &Definitions, inv: &Inventory) -> Result<Self, String> {
        let item = Data(defs, "InventoryDeployable");
        let image = Data(defs, item.text("image")?);
        let model = Data(defs, image.symbol("deployed")?);
        let file = model.text("shapeFile")?.to_lowercase();
        if file.contains('/') || !file.ends_with(".dts") || model.flag("doesRepair")? != 1 {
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
        let limit = global("$teamdeployablemax[inventorydeployable]")?;
        if limit > 32. || limit.fract() != 0. {
            return Err("invalid station limit".into());
        }
        let callback = "deployedstationinventory::onendsequence";
        let bounds = after(defs, callback, &["polyhedron", "="])?.trim_matches('"');
        let [x, y, z, w, a, b, c, d, e, f, g, h] =
            crate::interior::vector(bounds).map_err(|e| e.to_string())?;
        if 2. * x != -w || w <= 0. || d >= 0. || h <= 0. || [a, b, c, e, f, g] != [0.; 6] {
            return Err("unsupported field trigger".into());
        }
        let number = |name, prefix: &[&str]| {
            after(defs, name, prefix)?
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.)
                .ok_or_else(|| format!("invalid {name} parameter"))
        };
        let shift = number(callback, &["vectorScale", "(", "%yrot", ",", "-"])?;
        let position = "deployedstationinventory::setplayersposition";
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
        if reach != image.positive("flatMaxDeployDis")? {
            return Err("unsupported field station reach".into());
        }
        Ok(Self {
            file,
            deploy_sound: sound(image.symbol("deploySound")?)?,
            sound: sound(after(
                defs,
                "deployedstationinventory::getsound",
                &["if", "(", "%forward", ")", "return"],
            )?)?,
            limit: limit as usize,
            spacing: global("$inventoryspaceradius")?,
            reach,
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
            ready: duration(b"Activate")?,
            lock: number(position, &["%colObj", ".", "schedule", "("])? / 1000.,
            speed: number(position, &["VectorLen", "(", "%vel", ")", "<"])?,
            half: -x,
            front: [y + d - shift, y - shift],
            vertical: [z, z + h],
        })
    }
}
