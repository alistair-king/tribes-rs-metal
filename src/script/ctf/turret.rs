//! Mission turret bases and their script-selected barrel images.
use super::*;
use crate::{script::Value, Shape};

#[derive(Clone)]
pub(super) struct Mount {
    block: String,
    pub barrel: String,
    base: Shape,
}
impl Mount {
    pub fn read(block: &str, body: &[&str]) -> Result<Self, String> {
        let vector = |key| crate::interior::vector(field(body, key)?).map_err(|e| e.to_string());
        Ok(Self {
            block: block.to_string(),
            barrel: field(body, "initialBarrel").unwrap_or("").into(),
            base: Shape {
                file: String::new(),
                position: vector("position")?,
                scale: vector("scale")?,
                rotation: crate::shape::mission_rotation(field(body, "rotation")?)
                    .map_err(|e| e.to_string())?,
            },
        })
    }
}
fn text(defs: &Definitions, block: &str, key: &str) -> Result<String, String> {
    match defs.survey.field(block, key)? {
        Value::Symbol(s) | Value::Text(s) | Value::Unresolved(s) => Ok(s.trim_matches('\'').into()),
        _ => Err(format!("invalid {block}.{key}")),
    }
}
pub(super) fn init(defs: &Definitions, h: &mut Host, f: &mut Fields) -> Result<(), String> {
    for id in h.turrets.keys().copied().collect::<Vec<_>>() {
        let block = h.turrets[&id].block.clone();
        let data = h.alloc();
        for key in ["targetTypeTag", "targetNameTag"] {
            f.put(data, key, Text(text(defs, &block, key)?));
        }
        for key in ["deployAmbientThread", "alwaysAmbient"] {
            f.put(data, key, Empty);
        }
        if defs.survey.optional_field(&block, "barrel")?.is_some() {
            f.put(data, "barrel", Text(text(defs, &block, "barrel")?));
        }
        Program::datablock(defs, data, &block, "onAdd")?.run(h, f, &[Object(data), Object(id)])?;
    }
    Ok(())
}
pub(super) fn models(
    h: &Host,
    defs: &Definitions,
    inv: &crate::Inventory,
) -> Result<Vec<Shape>, String> {
    let mut out = vec![];
    for mount in h.turrets.values() {
        let base = Shape {
            file: text(defs, &mount.block, "shapeFile")?.to_ascii_lowercase(),
            ..mount.base.clone()
        };
        let image = text(defs, &mount.barrel, "shapeFile")?.to_ascii_lowercase();
        // Sentry barrels are part of the base mesh. Their image is a node-only DTS.
        if image != "turret_muzzlepoint.dts" {
            let (barrel, _) = inv
                .weapon_mount(&base.file, 0, [0.; 3], &image)
                .map_err(|e| format!("{image} mount: {e}"))?;
            out.push(base.mounted(&barrel).map_err(|e| e.to_string())?);
        }
        out.push(base);
    }
    Ok(out)
}

#[cfg(test)]
pub(super) fn check(map: &str, h: &Host, f: &Fields) {
    // Independent counts from the eleven mission files, in barrel order below.
    let expected = match map {
        "archipelago" => [2, 0, 0, 0, 0],
        "dangerouscrossing_nef" | "minotaur" => [0, 2, 4, 0, 0],
        "raindance_nef" => [0, 4, 0, 2, 0],
        "titan" => [0, 0, 0, 0, 4],
        "tombstone" => [0, 2, 4, 2, 0],
        "riverdance" => [0, 4, 0, 0, 0],
        "katabatic" => [2, 2, 2, 0, 0],
        "dusttodust" => [0, 0, 2, 0, 0],
        "beggarsrun" => [0, 2, 2, 0, 0],
        "sanctuary" => [0, 2, 0, 0, 0],
        _ => panic!("unknown turret layout {map}"),
    };
    assert_eq!(h.turrets.len(), expected.iter().sum::<usize>(), "{map}");
    let barrels = [
        "AABarrelLarge",
        "PlasmaBarrelLarge",
        "SentryTurretBarrel",
        "MissileBarrelLarge",
        "ELFBarrelLarge",
    ];
    assert_eq!(
        barrels.map(|name| h
            .turrets
            .values()
            .filter(|t| t.barrel.eq_ignore_ascii_case(name))
            .count()),
        expected,
        "{map}"
    );
    for &id in h.turrets.keys() {
        assert_eq!(f.get(id, "target"), Some(&Num(id as f32)), "{map}");
        assert!(matches!(f.get(id, "team"), Some(Num(1. | 2.))));
    }
}
