//! Deployed sensors inherit weapon scales from StaticShapeDamageProfile.
use super::{Data, Definitions, StateSound, Weapon};
use crate::{collision::V, Inventory};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub(crate) struct Hull {
    pub center: V,
    pub half: V,
    pub destroyed: f32,
    pub rules: std::sync::Arc<super::static_damage::Rules>,
    pub delete_ms: u32,
}

// DTS 22 and 23 store the bounding box immediately after the radii and centre.
pub(crate) fn bounds(bytes: &[u8]) -> Result<(V, V), String> {
    let start = match bytes.first() {
        Some(21) => 100,
        Some(22) => 116,
        Some(23) => 112,
        _ => return Err("unsupported DTS bounds version".into()),
    };
    let b = bytes
        .get(start..start + 24)
        .ok_or("truncated sensor bounds")?;
    let mut xyz = [0.; 6];
    for (value, chunk) in xyz.iter_mut().zip(b.as_chunks::<4>().0) {
        *value = f32::from_le_bytes(*chunk);
        if !value.is_finite() {
            return Err("invalid sensor bounds".into());
        }
    }
    let [x, y, z, a, b, c] = xyz;
    if x >= a || y >= b || z >= c {
        return Err("inverted sensor bounds".into());
    }
    let lo = V(x, y, z);
    let hi = V(a, b, c);
    Ok(((hi + lo) * 0.5, (hi - lo) * 0.5))
}

impl Hull {
    pub(super) fn read(
        defs: &Definitions,
        name: &str,
        inv: &Inventory,
        types: [f64; super::shield::GROUND],
    ) -> Result<Self, String> {
        let data = Data(defs, name);
        let disabled = data.positive("disabledLevel")?;
        let destroyed = data.positive("destroyedLevel")?;
        if disabled >= destroyed
            || destroyed != data.positive("maxDamage")?
            || !data
                .symbol("explosion")?
                .eq_ignore_ascii_case("DeployablesExplosion")
        {
            return Err(format!("unsupported sensor damage profile {name}"));
        }
        let delete_ms = super::equipment::deletion_delay(defs, name)?;
        Self::from_shape(data, inv, types, destroyed, delete_ms)
    }
    pub(super) fn from_shape(
        data: Data,
        inv: &Inventory,
        types: [f64; super::shield::GROUND],
        destroyed: f32,
        delete_ms: u32,
    ) -> Result<Self, String> {
        let rules = super::static_damage::Rules::read(
            &data,
            &types,
            types[super::shield::EXPLOSION] as f32,
        )?;
        let path = format!("shapes/{}", data.text("shapeFile")?.to_ascii_lowercase());
        let (center, half) = bounds(inv.asset(&path).map_err(|e| e.to_string())?)?;
        Ok(Self {
            center,
            half,
            destroyed,
            rules,
            delete_ms,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Explosion {
    pub sound: StateSound,
    pub duration: f32,
    pub size: [f32; 2],
}

impl Explosion {
    pub(super) fn read(inv: &Inventory, files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        // Resolve the two declarations without activating turret callbacks.
        let mut defs = Definitions::default();
        for name in [
            "scripts/item.cs",
            "scripts/turret.cs",
            "scripts/serveraudio.cs",
        ] {
            defs.survey.add(
                name,
                files.get(name).ok_or_else(|| format!("missing {name}"))?,
            )?;
        }
        Self::from_data(inv, Data(&defs, "DeployablesExplosion"))
    }
    pub(super) fn from_data(inv: &Inventory, fx: Data) -> Result<Self, String> {
        let sound = StateSound::read(fx.0, fx.symbol("soundProfile")?, 0, Weapon::Disc)?;
        let shape = fx.text("explosionShape")?;
        if shape != "effect_plasma_explosion.dts" {
            return Err("unexpected sensor explosion".into());
        }
        let bytes = inv
            .asset(&format!("shapes/{shape}"))
            .map_err(|e| e.to_string())?;
        let (_, half) = bounds(bytes)?;
        let tail = 16 + 4 * u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let header = bytes
            .get(tail..tail + 20)
            .ok_or("missing sensor explosion sequence")?;
        let duration = f32::from_le_bytes(header[16..20].try_into().unwrap());
        if !(0.01..=10.).contains(&duration) {
            return Err("invalid sensor explosion duration".into());
        }
        let mut size = [half.0; 2];
        for (i, s) in size.iter_mut().enumerate() {
            if fx
                .0
                .survey
                .optional_field(fx.1, &format!("sizes[{i}]"))?
                .is_none()
            {
                continue;
            }
            let value = fx
                .text(&format!("sizes[{i}]"))?
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| (0.01..=10.).contains(v))
                .ok_or("invalid sensor explosion size")?;
            *s = value * half.0;
        }
        Ok(Self {
            sound,
            duration,
            size,
        })
    }
}
