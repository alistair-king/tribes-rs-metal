//! Deployed sensors inherit weapon scales from StaticShapeDamageProfile.
use super::{Data, Definitions, StateSound, Weapon};
use crate::{collision::V, Inventory};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Hull {
    pub center: V,
    pub half: V,
    pub disabled: f32,
    pub destroyed: f32,
    pub scale: [f32; 5],
    pub delete_ms: u32,
}

// DTS 22 stores the bounding box immediately after the radii and centre.
fn bounds(bytes: &[u8]) -> Result<(V, V), String> {
    if bytes.first() != Some(&22) {
        return Err("expected DTS 22 sensor bounds".into());
    }
    let b = bytes.get(116..140).ok_or("truncated sensor bounds")?;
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
        types: [f64; 5],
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
        let mut scale = [0.; 5];
        for (s, id) in scale.iter_mut().zip(types) {
            *s = data.number(&format!("damageScale[{id}]"), 0., 100.)? as f32;
        }
        let callback = defs
            .functions
            .get(&format!("{}::ondestroyed", name.to_ascii_lowercase()))
            .ok_or("missing sensor destruction callback")?;
        let delete_ms = callback
            .windows(6)
            .find(|w| {
                w[0].eq_ignore_ascii_case("schedule")
                    && w[1] == "("
                    && w[3..] == [",", "\"delete\"", ")"]
            })
            .and_then(|w| w[2].parse().ok())
            .filter(|n| (1..=10000).contains(n))
            .ok_or("unsupported sensor deletion schedule")?;
        let path = format!("shapes/{}", data.text("shapeFile")?.to_ascii_lowercase());
        let (center, half) = bounds(inv.asset(&path).map_err(|e| e.to_string())?)?;
        Ok(Self {
            center,
            half,
            disabled,
            destroyed,
            scale,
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
        let fx = Data(&defs, "DeployablesExplosion");
        let sound = StateSound::read(&defs, fx.symbol("soundProfile")?, 0, Weapon::Disc)?;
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
        let mut size = [0.; 2];
        for (i, s) in size.iter_mut().enumerate() {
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
