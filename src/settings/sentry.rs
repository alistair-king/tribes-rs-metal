//! The mounted turret image uses ShapeBaseImageData's ordinary fire callback.
use super::{Bolt, Data, Definitions, Inventory, StateSound};
use crate::{fire::Binding, image_state::Graph};

#[derive(Debug)]
pub(crate) struct Sentry {
    pub graph: Graph,
    pub fire: Binding,
    pub capacity: f32,
    pub recharge: f32,
    pub bolt: Bolt,
}
pub(super) const IMAGE: &str = "SentryTurretBarrel";
impl Sentry {
    pub(super) fn read(
        defs: &Definitions,
        inv: &Inventory,
        sounds: &mut Vec<StateSound>,
    ) -> Result<Self, String> {
        let data = Data(defs, "SentryTurret");
        let projectile = Data(defs, Data(defs, IMAGE).symbol("projectile")?);
        let mut sound = |name: &str| StateSound::vehicle(inv, defs, name, sounds);
        let graph = Graph::read(&defs.survey, IMAGE, |name, _| sound(name))?;
        let fire = Binding::load(defs, IMAGE, graph.fire_slot()?, "LinearFlareProjectile")?;
        Ok(Self {
            graph,
            fire,
            capacity: data.positive("maxEnergy")?,
            recharge: data.positive("rechargeRate")?,
            bolt: Bolt {
                inherit: projectile.fraction("velInheritFactor")?,
                flight: sound(projectile.symbol("sound")?)?,
                impact: sound(Data(defs, projectile.text("explosion")?).symbol("soundProfile")?)?,
                dry: projectile.positive("dryVelocity")?,
                wet: projectile.positive("wetVelocity")?,
                life: projectile.positive("lifetimeMS")? / 1000.,
                damage: projectile.positive("directDamage")?,
            },
        })
    }
}
