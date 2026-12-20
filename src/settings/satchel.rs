use super::{Data, Definitions, StateSound, Weapon};
use crate::script::runtime::Program;

#[derive(Debug)]
pub(crate) struct Scripts {
    pub shape: String,
    pub use_item: Program,
    pub throw: Program,
    pub inventory: Program,
    pub activate: Program,
    pub arm: Program,
    pub detonate: Program,
    pub destroyed: Program,
    pub damage: Program,
    pub enter_liquid: Program,
    pub invincible: bool,
    pub max_damage: f32,
    pub bounds: (crate::collision::V, crate::collision::V),
    pub mass: f32,
    pub friction: f32,
    pub bounce: f32,
    pub delay: f32,
    pub no_timeout: bool,
    pub voices: [u32; 4],
}
impl Scripts {
    pub fn read(
        defs: &Definitions,
        inv: &crate::Inventory,
        sounds: &mut Vec<StateSound>,
    ) -> Result<Self, String> {
        let d = Data(defs, "SatchelChargeThrown");
        let mut voice = |name| -> Result<u32, String> {
            sounds.push(StateSound::read(defs, name, 0, Weapon::Disc)?);
            Ok(sounds.len() as u32)
        };
        let fx = |k| Data(defs, d.symbol(k)?).symbol("soundProfile");
        let shape = d.text("shapeFile")?.to_ascii_lowercase();
        Ok(Self {
            bounds: super::sensor::bounds(
                inv.asset(&format!("shapes/{shape}"))
                    .map_err(|e| e.to_string())?,
            )?,
            enter_liquid: Program::datablock(
                defs,
                crate::combat::satchel::DATA,
                d.1,
                "onEnterLiquid",
            )?,
            invincible: defs.survey.optional_field(d.1, "isInvincible")?.is_some()
                && d.flag("isInvincible")? != 0,
            damage: Program::datablock(defs, crate::combat::satchel::DATA, d.1, "damageObject")?,
            max_damage: d.positive("maxDamage")?,
            shape,
            use_item: Program::load(defs, "SatchelCharge::onUse")?,
            throw: Program::objects(
                defs,
                "ShapeBase::throwObject",
                &[("", crate::combat::satchel::DATA, "ItemData")],
            )?,
            inventory: Program::load(defs, "Pack::onInventory")?,
            activate: Program::load(defs, "initArmSatchelCharge")?,
            arm: Program::load(defs, "armSatchelCharge")?,
            detonate: Program::load(defs, "detonateSatchelCharge")?,
            destroyed: Program::objects_with_deferred(
                defs,
                "SatchelChargeThrown::onDestroyed",
                &[],
                &["radiusexplosion"],
            )?,
            mass: d.positive("mass")?,
            bounce: d.fraction("elasticity")?,
            friction: d.fraction("friction")?,
            delay: d.positive("armDelay")?,
            no_timeout: d.flag("noTimeout")? != 0,
            voices: [
                voice("SatchelChargeActivateSound")?,
                voice("SatchelChargeExplosionSound")?,
                voice(fx("explosion")?)?,
                voice(fx("underwaterExplosion")?)?,
            ],
        })
    }
}
