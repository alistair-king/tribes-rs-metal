//! Mission turret bases and their script-selected barrel images.
use super::*;
use crate::{script::Value, Shape};

#[derive(Clone)]
pub(super) struct Mount {
    block: String,
    pub barrel: String,
    base: Shape,
    activate_ms: u32,
    delay_ms: u32,
    think_ms: u32,
    poll: u32,
    extension: u32,
    idle: u32,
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
            activate_ms: 0,
            delay_ms: 0,
            think_ms: 0,
            poll: 0,
            extension: 0,
            idle: 0,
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
        let ms = |key| match defs.survey.field(&mount.barrel, key)? {
            Value::Number(n) if n.fract() == 0. && *n >= 1. && *n <= u32::MAX as f64 => {
                Ok(*n as u32)
            }
            _ => Err(format!("invalid {}.{key}", mount.barrel)),
        };
        mount.activate_ms = ms("activationMS")?;
        mount.delay_ms = ms("deactivateDelayMS")?;
        mount.think_ms = ms("thinkTimeMS")?;
    }
    Ok(())
}
#[derive(Clone)]
pub(super) struct Model {
    id: u32,
    base: Shape,
    barrel: Option<Shape>,
    tracks: Vec<Arc<crate::shape::deploy::Track>>,
}
impl Model {
    pub fn bind(
        &mut self,
        inv: &crate::Inventory,
        mesh: &mut crate::Mesh,
        mut next: usize,
    ) -> std::io::Result<usize> {
        self.tracks.clear();
        inv.append_shapes(mesh, std::iter::once(&self.base).chain(&self.barrel))?;
        let base = inv
            .bind_fixture(mesh, &self.base, "Activate", next)
            .map_err(|e| crate::invalid(&format!("{} activation: {e}", self.base.file)))?;
        next = base.end();
        let slot = base.mounts.get(&0).copied();
        self.tracks.push(Arc::new(base));
        if let Some(barrel) = &self.barrel {
            let mut track = inv
                .bind_fixture(mesh, barrel, "Deploy", next)
                .map_err(|e| crate::invalid(&format!("{} deployment: {e}", barrel.file)))?;
            track.parent = Some(slot.ok_or_else(|| crate::invalid("missing turret Mount0"))?);
            next = track.end();
            self.tracks.push(Arc::new(track));
        }
        Ok(next)
    }
    pub fn sample(&self, h: &Host, out: &mut [[f32; 8]; 120], mut count: usize) -> usize {
        let t = &h.turrets[&self.id];
        for track in &self.tracks {
            let time =
                u64::from(t.extension) * u64::from(track.duration_ms()) / u64::from(t.activate_ms);
            track.sample(time as u32, false, out);
            count = track.end();
        }
        count
    }
}
pub(super) fn models(
    h: &mut Host,
    defs: &Definitions,
    inv: &crate::Inventory,
) -> Result<Vec<Model>, String> {
    let mut out = vec![];
    for (&id, mount) in &mut h.turrets {
        let base = Shape {
            file: text(defs, &mount.block, "shapeFile")?.to_ascii_lowercase(),
            ..mount.base.clone()
        };
        let image = text(defs, &mount.barrel, "shapeFile")?.to_ascii_lowercase();
        // Sentry barrels are part of the base mesh. Their image is a node-only DTS.
        let mut gun = None;
        let tip = if image != "turret_muzzlepoint.dts" {
            let (barrel, tip) = inv
                .weapon_mount(&base.file, 0, [0.; 3], &image)
                .map_err(|e| format!("{image} mount: {e}"))?;
            gun = Some(base.mounted(&barrel).map_err(|e| e.to_string())?);
            tip
        } else {
            inv.shape_node(&base.file, "Mount0")
                .map_err(|e| e.to_string())?
        };
        let [x, y, z] = base.mounted(&tip).map_err(|e| e.to_string())?.position;
        mount.muzzle = V(x, y, z);
        out.push(Model {
            id,
            base,
            barrel: gun,
            tracks: vec![],
        });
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
    let mut due = vec![];
    for (&id, t) in &mut h.turrets {
        if t.target.is_some() {
            t.idle = 0;
            t.extension = t.extension.saturating_add(ms).min(t.activate_ms);
        } else {
            let wait = if t.powered {
                t.delay_ms.saturating_sub(t.idle)
            } else {
                0
            };
            t.idle = t.idle.saturating_add(ms);
            t.extension = t.extension.saturating_sub(ms.saturating_sub(wait));
        }
        t.poll = t.poll.saturating_add(ms);
        if t.poll >= t.think_ms {
            t.poll %= t.think_ms;
            due.push(id);
        }
    }
    for id in due {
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
