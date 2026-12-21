//! Mission turret bases and their script-selected barrel images.
use super::*;
use crate::{script::Value, Shape};

#[derive(Clone)]
pub(super) struct Mount {
    block: String,
    pub barrel: String,
    base: Shape,
    pub data: u32,
    pub image: u32,
    pub team: u32,
    pub powered: bool,
    pub muzzle: V,
    pub valid: Vec<u32>,
    pub target: Option<u32>,
    sensor: Option<crate::settings::pack::Sensor>,
}
impl Mount {
    pub fn read(block: &str, body: &[&str]) -> Result<Self, String> {
        let vector = |key| crate::interior::vector(field(body, key)?).map_err(|e| e.to_string());
        Ok(Self {
            data: 0,
            image: 0,
            team: 0,
            powered: false,
            muzzle: V::default(),
            valid: vec![],
            target: None,
            sensor: None,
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
        let image = h.alloc();
        let mount = h.turrets.get_mut(&id).unwrap();
        mount.team = f.get(id, "team").ok_or("missing turret team")?.number()? as u32;
        mount.data = data;
        mount.image = image;
        mount.sensor = Some(crate::settings::pack::Sensor::read(
            defs,
            &text(defs, &block, "sensorData")?,
        )?);
        let Value::Number(radius) = defs.survey.field(&mount.barrel, "attackRadius")? else {
            return Err("missing turret radius".into());
        };
        f.put(image, "attackRadius", Num(*radius as f32));
    }
    Ok(())
}
pub(super) fn models(
    h: &mut Host,
    defs: &Definitions,
    inv: &crate::Inventory,
) -> Result<Vec<Shape>, String> {
    let mut out = vec![];
    for mount in h.turrets.values_mut() {
        let base = Shape {
            file: text(defs, &mount.block, "shapeFile")?.to_ascii_lowercase(),
            ..mount.base.clone()
        };
        let image = text(defs, &mount.barrel, "shapeFile")?.to_ascii_lowercase();
        // Sentry barrels are part of the base mesh. Their image is a node-only DTS.
        let tip = if image != "turret_muzzlepoint.dts" {
            let (barrel, tip) = inv
                .weapon_mount(&base.file, 0, [0.; 3], &image)
                .map_err(|e| format!("{image} mount: {e}"))?;
            out.push(base.mounted(&barrel).map_err(|e| e.to_string())?);
            tip
        } else {
            inv.shape_node(&base.file, "Mount0")
                .map_err(|e| e.to_string())?
        };
        let [x, y, z] = base.mounted(&tip).map_err(|e| e.to_string())?.position;
        mount.muzzle = V(x, y, z);
        out.push(base);
    }
    Ok(out)
}

pub(super) fn power(h: &mut Host, stations: &crate::station::Stations) {
    for t in h.turrets.values_mut() {
        t.powered = stations.turret_power(t.base.position).unwrap_or(false);
        if !t.powered {
            t.target = None;
        }
    }
}
pub(super) fn select(
    h: &mut Host,
    f: &mut Fields,
    program: &Program,
    world: &crate::collision::World,
    c: &crate::combat::Combat,
    ms: u32,
) -> Result<(), String> {
    // Provisional polling cadence, independent of simulation integration.
    h.turret_ms = h.turret_ms.saturating_add(ms);
    if h.turret_ms < 128 {
        return Ok(());
    }
    h.turret_ms %= 128;
    for id in h.turrets.keys().copied().collect::<Vec<_>>() {
        let t = h.turrets.get_mut(&id).unwrap();
        let data = t.data;
        t.valid.clear();
        let sensor = t.sensor.as_ref().ok_or("missing turret sensor")?;
        let mut observe = |who, center: V, speed: f32, cloak, jam| {
            let delta = center - t.muzzle;
            if sensor.detects(delta.length(), speed, cloak, jam)
                && world.cast(t.muzzle, delta).is_none()
            {
                t.valid.push(who);
            }
        };
        if !h.dead {
            observe(
                PLAYER,
                h.center,
                h.velocity.length(),
                c.concealed(),
                c.jamming,
            );
        }
        for (i, p) in h.actors.iter().enumerate() {
            if p.state.death.is_none() {
                observe(
                    BODY + i as u32,
                    p.state.center,
                    p.state.velocity.length(),
                    false,
                    false,
                );
            }
        }
        if t.target.is_some_and(|body| !t.valid.contains(&body)) {
            t.target = None;
        }
        program.run(h, f, &[Object(data), Object(id)])?;
    }
    Ok(())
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
