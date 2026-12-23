//! Scripted turret images and their projectile datablocks.
use super::{Bolt, Data, Definitions, Inventory, StateSound};
use crate::{fire::Binding, image_state::Graph};
use std::collections::BTreeMap;

pub(super) const SENTRY: &str = "SentryTurretBarrel";
pub(super) const PLASMA: &str = "PlasmaBarrelLarge";
pub(super) const MISSILE: &str = "MissileBarrelLarge";
pub(super) const ELF: &str = "ELFBarrelLarge";
pub(super) const AA: &str = "AABarrelLarge";
#[derive(Debug)]
pub(crate) struct Barrel {
    pub elf: Option<super::elf::Rules>,
    pub graph: Graph,
    pub fire: BTreeMap<usize, Binding>,
    pub bolt: Bolt,
    pub flight: Option<super::Flight>,
    pub explosion: Option<(crate::combat::radius::Projectile, super::Blast)>,
    pub slot: usize,
    pub seek: Option<Seek>,
}
#[derive(Debug)]
pub(crate) struct Seek {
    pub min_heat: f32,
    pub seconds: f32,
    pub cosine: f32,
    pub radius: f32,
    pub near: f32,
}

impl Barrel {
    pub(super) fn read(
        defs: &Definitions,
        inv: &Inventory,
        sounds: &mut Vec<StateSound>,
        image: &str,
        slot: usize,
    ) -> Result<Self, String> {
        let data = Data(defs, image);
        let projectile = Data(defs, data.symbol("projectile")?);
        let mut sound = |name: &str| StateSound::vehicle(inv, defs, name, sounds);
        let graph = Graph::sustained(&defs.survey, image, |name, _| sound(name))?;
        let class = data.symbol("projectileType")?;
        if !matches!(
            class,
            "LinearFlareProjectile" | "TracerProjectile" | "SeekerProjectile" | "ELFProjectile"
        ) {
            return Err(format!("unsupported direct turret projectile {class}"));
        }
        let mut fire = BTreeMap::new();
        for i in graph.firing_scripts() {
            fire.insert(i, Binding::load(defs, image, i, class)?);
        }
        if fire.is_empty() {
            return Err(format!("missing {image} fire callback"));
        }
        if class == "ELFProjectile" {
            let elf = super::elf::Rules::read(&projectile, &graph, sounds)?;
            return Ok(Self {
                graph,
                fire,
                slot,
                elf: Some(elf),
                bolt: Default::default(),
                flight: None,
                explosion: None,
                seek: None,
            });
        }
        // The base game declares AAActivateReady and AAReady without defining
        // them. Allow absent optional callbacks, but never ignore script bodies.
        for i in graph.scripts().filter(|i| !fire.contains_key(i)) {
            let method = data.text(&format!("stateScript[{i}]"))?;
            if [image, "TurretImageData", "ShapeBaseImageData"]
                .iter()
                .any(|class| {
                    defs.functions
                        .contains_key(&format!("{class}::{method}").to_ascii_lowercase())
                })
            {
                return Err(format!("unbound turret image callback {image}::{method}"));
            }
        }
        let seek = if defs.survey.optional_field(image, "isSeeker")?.is_some()
            && data.flag("isSeeker")? != 0
        {
            Some(Seek {
                min_heat: data.fraction("minSeekHeat")?,
                seconds: data.positive("seekTime")?,
                cosine: data.positive("maxSeekAngle")?.to_radians().cos(),
                radius: data.positive("seekRadius")?,
                near: if defs
                    .survey
                    .optional_field(image, "minTargetingDistance")?
                    .is_some()
                {
                    data.positive("minTargetingDistance")?
                } else {
                    0.
                },
            })
        } else {
            None
        };
        let explosion = if defs
            .survey
            .optional_field(projectile.1, "hasDamageRadius")?
            .is_some()
            && projectile.flag("hasDamageRadius")? != 0
        {
            Some((
                crate::combat::radius::Projectile::load(
                    defs,
                    projectile.1,
                    true,
                    projectile.number("radiusDamageType", 0., 65535.)? as f32,
                )?,
                projectile.blast()?,
            ))
        } else {
            None
        };
        let radial = explosion.is_some();
        let guided = class == "SeekerProjectile";
        let flight = guided
            .then(|| super::Flight::read(&projectile))
            .transpose()?;
        let speed = if guided {
            projectile.positive("muzzleVelocity")?
        } else {
            projectile.positive("dryVelocity")?
        };
        Ok(Self {
            elf: None,
            explosion,
            flight,
            graph,
            fire,
            slot,
            seek,
            bolt: Bolt {
                inherit: projectile.fraction("velInheritFactor")?,
                flight: if defs.survey.optional_field(projectile.1, "sound")?.is_some() {
                    sound(projectile.symbol("sound")?)?
                } else {
                    0
                },
                impact: sound(
                    Data(defs, projectile.reference("explosion")?).reference("soundProfile")?,
                )?,
                dry: speed,
                wet: if guided {
                    speed
                } else if radial && projectile.flag("explodeOnWaterImpact")? != 0 {
                    -1. // Water impact ends flight even if the datablock also gives a wet speed.
                } else {
                    projectile.positive("wetVelocity")?
                },
                life: projectile.positive("lifetimeMS")? / 1000.,
                damage: if guided {
                    0.
                } else {
                    projectile.number("directDamage", 0., 1e6)? as f32
                },
            },
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Base {
    pub hull: super::sensor::Hull,
    pub voice: u32,
    pub duration: f32,
    pub plasma: Option<[f32; 2]>,
    pub shockwave: bool,
}
impl Base {
    pub(super) fn read(
        data: Data,
        inv: &Inventory,
        types: [f64; super::shield::GROUND],
        sounds: &mut Vec<StateSound>,
    ) -> Result<Self, String> {
        let destroyed = data.positive("destroyedLevel")?;
        let fx = Data(data.0, data.symbol("explosion")?);
        let voice = StateSound::vehicle(inv, data.0, fx.symbol("soundProfile")?, sounds)?;
        let shockwave = data.0.survey.optional_field(fx.1, "shockwave")?.is_some();
        let (duration, plasma) = match fx.text("explosionShape").unwrap_or("") {
            "" if fx.1 == "HandGrenadeExplosion" => (
                Data(data.0, fx.symbol("emitter[0]")?).positive("lifetimeMS")? / 1000.,
                None,
            ),
            "effect_plasma_explosion.dts" => {
                let e = super::sensor::Explosion::from_data(inv, fx)?;
                (e.duration, Some(e.size))
            }
            "disc_explosion.dts" => (
                inv.asset("shapes/disc_explosion.dts")
                    .and_then(crate::shape::explosion_clip_duration)
                    .map_err(|e| e.to_string())?,
                None,
            ),
            name => return Err(format!("unmapped turret explosion {name}")),
        };
        Ok(Self {
            voice,
            duration,
            plasma,
            shockwave,
            hull: super::sensor::Hull::from_shape(data, inv, types, destroyed, 0)?,
        })
    }
}
