//! Bind the active team's TR2 images to the presentation slots used by Combat.
use super::*;
use std::sync::Arc;

pub(crate) const ARMOURS: [&str; 3] = [
    "TR2LightMaleHumanArmor",
    "TR2MediumMaleHumanArmor",
    "TR2HeavyMaleHumanArmor",
];
pub(crate) const IMAGES: [(Weapon, &str, &str); 7] = [
    (Weapon::Disc, "TR2DiscImage", "LinearProjectile"),
    (
        Weapon::Grenade,
        "TR2GrenadeLauncherImage",
        "GrenadeProjectile",
    ),
    (Weapon::Chain, "TR2ChaingunImage", "TracerProjectile"),
    (Weapon::Mortar, "TR2MortarImage", "GrenadeProjectile"),
    (
        Weapon::Targeter,
        "TR2GoldTargetingLaserImage",
        "TargetProjectile",
    ),
    (
        Weapon::Targeter,
        "TR2SilverTargetingLaserImage",
        "TargetProjectile",
    ),
    (Weapon::Lance, "TR2ShockLanceImage", "ShockLanceProjectile"),
];

pub(crate) struct Slot {
    pub weapon: Weapon,
    pub item: String,
    pub ammo: Option<String>,
    image: &'static str,
    class: &'static str,
}
impl Slot {
    pub fn read(defs: &Definitions, items: &BTreeMap<String, u32>) -> Result<Vec<Self>, String> {
        let mut slots = Vec::new();
        for (weapon, image, class) in IMAGES {
            let data = Data(defs, image);
            let item = data.symbol("item")?.to_ascii_lowercase();
            if weapon == Weapon::Targeter && !items.contains_key(&item) {
                continue;
            }
            slots.push(Self {
                weapon,
                item,
                ammo: data.ammunition()?.map(str::to_ascii_lowercase),
                image,
                class,
            });
        }
        Ok(slots)
    }
}
impl Settings {
    pub(crate) fn bind_tr2(
        &mut self,
        inv: &Inventory,
        defs: &Definitions,
        slots: &[Slot],
        items: &BTreeMap<String, u32>,
        gravity: f32,
    ) -> Result<(), String> {
        self.energy_pack = Some(Arc::new(energy::Scripts::for_item(defs, "TR2EnergyPack")?));
        let hand = Arc::get_mut(self.grenade.as_mut().ok_or("missing grenade")?)
            .ok_or("shared grenades")?;
        let item = "TR2Grenade";
        let d = Data(defs, Data(defs, item).symbol("thrownItem")?);
        let (use_item, mass) = hand_use(defs, item)?;
        let kind = d.number("radiusDamageType", 0., 65535.)? as f32;
        let effects = HandEffects::read(&d, gravity, "TR2GrenadeExplosionSound")?;
        hand.offsets = effects.offsets;
        for (dst, src) in hand.bursts.iter_mut().zip(effects.bursts) {
            *dst = src;
        }
        hand.shape = d.text("shapeFile")?.to_ascii_lowercase();
        hand.standard = ThrownItem {
            name: d.1.to_ascii_lowercase(),
            liquid: item_liquid::Rules::read(&d, inv)?,
            collision: crate::script::runtime::Program::datablock_with_objects(
                defs,
                7,
                d.1,
                "onCollision",
                &[("", 2, "ShapeBase")],
                &[],
            )?,
            use_item,
            mass,
            friction: d.fraction("friction")?,
            elasticity: d.fraction("elasticity")?,
            detonate: Some((
                crate::combat::radius::Projectile::hand(defs, d.1, kind)?,
                d.blast()?,
            )),
        };
        let graphs = Arc::get_mut(&mut self.graphs).ok_or("shared weapon images")?;
        let callbacks = Arc::get_mut(&mut self.callbacks).ok_or("shared weapon callbacks")?;
        let damage = Arc::get_mut(&mut self.damage).ok_or("shared weapon damage")?;
        // TR2 loads its own definitions. The host preference stays the shared one.
        let team_damage = damage.armour.team_damage;
        damage.armour =
            crate::combat::armour::Scripts::for_profiles(defs, damage.armour.kinds, ARMOURS)?;
        damage.armour.team_damage = team_damage;
        for ((profile, name), image) in damage.profiles.iter_mut().zip(ARMOURS).zip([
            "TR2DiscImage",
            "TR2ChaingunImage",
            "TR2GrenadeLauncherImage",
        ]) {
            *profile =
                damage_profile(defs, name, &Data(defs, image), gravity, damage.armour.kinds)?;
        }
        let sounds = Arc::make_mut(&mut self.sounds);
        for slot in slots {
            let weapon = slot.weapon;
            let i = weapon as usize;
            let image = Data(defs, slot.image);
            let graph = read_graph(inv, &image, weapon, sounds)?;
            callbacks[i] =
                crate::fire::Binding::load(defs, slot.image, graph.fire_slot()?, slot.class)?;
            let data = Data(defs, image.symbol("projectile")?);
            if weapon == Weapon::Lance {
                self.lance_tracer = lance_tracer(&data)?;
                self.lance_duration = data.positive("zapDuration")?;
                self.lance_shape = image.text("shapeFile")?.to_ascii_lowercase();
            }
            if weapon == Weapon::Targeter {
                self.target_tracer = target_tracer(&data)?;
                self.target_shape = image.text("shapeFile")?.to_ascii_lowercase();
                self.target_beacon = data.flag("beacon")? != 0;
                self.target_end = Some(crate::fire::Deconstruct::read(defs, &graph)?.into());
            }
            graphs[i] = graph;
            let Some(ammo) = &slot.ammo else { continue };
            self.tuning.guns[i] =
                read_gun(&image, weapon, items.get(ammo).copied().unwrap_or_default())?;
            if weapon == Weapon::Chain {
                damage.bullet = data.positive("directDamage")?;
                continue;
            }
            damage.projectiles[i] = Some(crate::combat::radius::Projectile::load(
                defs,
                data.1,
                data.flag("hasDamageRadius")? != 0,
                data.number("radiusDamageType", 0., 65535.)? as f32,
            )?);
            match weapon {
                Weapon::Disc => self.tuning.disc = data.blast()?,
                Weapon::Grenade => self.tuning.grenade = data.blast()?,
                Weapon::Mortar => {
                    self.tuning.mortar = data.blast()?;
                    self.tuning.mortar_depth = data.positive("depthTolerance")?;
                }
                _ => return Err(format!("unsupported TR2 projectile {}", data.1)),
            }
        }
        Ok(())
    }
}
