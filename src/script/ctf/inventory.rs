//! Bridge mission inventory objects to the same pads and power grid as the player.
use super::*;
#[derive(Clone, Default)]
pub(super) struct Pad {
    pub trigger: V,
    pub powered: bool,
}
impl Host {
    pub(super) fn sync_stations(
        &mut self,
        stations: &crate::station::Stations,
        config: &crate::station::Config,
    ) {
        for (&id, pad) in &mut self.stations {
            if let Some((trigger, powered)) = stations.ai_pad(config, self.models[&id].position) {
                *pad = Pad { trigger, powered };
            }
        }
    }
}

pub(super) const SIZES: [&str; 3] = ["Light", "Medium", "Heavy"];
pub(super) const SUIT: u32 = 10;
pub(super) const AMMO: u32 = 13;

pub(super) fn init(defs: &Definitions, f: &mut Fields) -> Result<(), String> {
    struct Table;
    impl Native for Table {
        fn lookup(&self, name: &str) -> Result<Val, String> {
            if name.starts_with('$') {
                return Err(format!("unexpected AI equipment variable {name}"));
            }
            Ok(Text(name.into()))
        }
    }
    Program::objects(defs, "ctfEquipment", &[])?.run_with_budget(&mut Table, f, &[], 40000)?;
    for (i, armor) in [
        "LightMaleHumanArmor",
        "MediumMaleHumanArmor",
        "HeavyMaleHumanArmor",
        "AmmoPack",
    ]
    .into_iter()
    .enumerate()
    {
        let mut current = Some(armor.to_ascii_lowercase());
        let mut seen = std::collections::BTreeSet::new();
        while let Some(name) = current {
            if !seen.insert(name.clone()) {
                return Err(format!("cyclic AI inventory datablock {name}"));
            }
            let block = defs
                .survey
                .blocks
                .get(&name)
                .and_then(|v| v.first())
                .ok_or_else(|| format!("missing AI inventory datablock {name}"))?;
            for (key, val) in &block.fields {
                let id = SUIT + i as u32;
                if key.starts_with("max[") && f.get(id, key).is_none() {
                    if let super::super::Value::Number(n) = val {
                        f.put(id, key, Num(*n as f32));
                    }
                }
            }
            current = block.parent.as_ref().map(|n| n.to_ascii_lowercase());
        }
    }
    Ok(())
}
