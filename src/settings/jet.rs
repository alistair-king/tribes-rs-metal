//! Human armour jet emitter and optional textured exhaust.
use super::{Data, Definitions};

#[derive(Debug, Clone)]
pub(crate) struct Jet {
    pub plume: Option<Plume>,
    pub particle: String,
    pub period: f32,
    pub life: f32,
    pub spray: [f32; 4],
    pub sizes: [f32; 2],
    pub colors: [[f32; 4]; 2],
}

#[derive(Debug, Clone)]
pub(crate) struct Plume {
    pub texture: String,
    pub colors: [[f32; 4]; 2],
    pub shape: [f32; 4],
    pub offset: f32,
    pub rise: f32,
    pub fall: f32,
}

impl Jet {
    pub(crate) fn release_duration(&self) -> f32 {
        self.life.max(self.plume.as_ref().map_or(0., |p| p.fall))
    }

    pub(super) fn read(defs: &Definitions, name: &str) -> Result<Self, String> {
        let armour = Data(defs, name);
        let emitter = Data(defs, armour.symbol("jetEmitter")?);
        let p = Data(defs, emitter.text("particles")?);
        let life = p.positive("lifetimeMS")? * 0.001;
        let period = emitter.positive("ejectionPeriodMS")? * 0.001;
        if life / period > 128. {
            return Err("excessive jet emission".into());
        }
        for field in [
            "dragCoefficient",
            "gravityCoefficient",
            "constantAcceleration",
            "lifetimeVarianceMS",
        ] {
            p.number(field, 0., 0.)?;
        }
        for field in [
            "periodVarianceMS",
            "ejectionOffset",
            "thetaMin",
            "phiReferenceVel",
        ] {
            emitter.number(field, 0., 0.)?;
        }
        emitter.number("phiVariance", 360., 360.)?;
        let plume = match defs.survey.optional_field(name, "jetEffect")? {
            Some(super::Value::Symbol(effect)) => {
                let d = Data(defs, effect);
                Some(Plume {
                    texture: d.text("texture")?.to_ascii_lowercase(),
                    colors: [d.rgba("coolColor")?, d.rgba("hotColor")?],
                    shape: [
                        d.positive("length")?,
                        d.positive("width")?,
                        d.number("speed", -100., 100.)? as f32,
                        d.positive("stretch")?,
                    ],
                    offset: d.fraction("yOffset")?,
                    rise: d.positive("activateTime")?,
                    fall: d.positive("deactivateTime")?,
                })
            }
            None => None,
            _ => return Err(format!("invalid jet effect for {name}")),
        };
        Ok(Self {
            plume,
            life,
            period,
            particle: p.text("textureName")?.to_ascii_lowercase(),
            spray: [
                emitter.positive("ejectionVelocity")?,
                emitter.number("velocityVariance", 0., 100.)? as f32,
                (emitter.number("thetaMax", 0., 90.)? as f32).to_radians(),
                p.fraction("inheritedVelFactor")?,
            ],
            sizes: [p.positive("sizes[0]")?, p.positive("sizes[1]")?],
            colors: [p.color(0)?, p.color(1)?],
        })
    }
}
