//! The Energy Pack changes the live player's recharge rate on image changes.
//! The armour value stays immutable so resupply cannot compound a boost.
use super::{Data, Definitions};
use crate::script::runtime::{Fields, Native, Program, Val};

#[derive(Debug)]
pub(crate) struct Scripts {
    slot: f32,
    boost: f32,
    mount: Program,
    unmount: Program,
}
impl Scripts {
    pub(super) fn read(defs: &Definitions) -> Result<Self, String> {
        Self::for_item(defs, "EnergyPack")
    }
    pub(super) fn for_item(defs: &Definitions, item: &str) -> Result<Self, String> {
        let image = Data(defs, item).text("image")?;
        Ok(Self {
            slot: super::pack::backpack_slot(defs)?,
            boost: Data(defs, image).positive("rechargeRateBoost")?,
            mount: Program::load(defs, &format!("{image}::onMount"))?,
            unmount: Program::load(defs, &format!("{image}::onUnmount"))?,
        })
    }
}

pub(crate) struct Recharge {
    pub rate: f32,
    fields: Fields,
}
impl Recharge {
    pub fn new(base: f32) -> Self {
        Self {
            rate: base,
            fields: Fields::default(),
        }
    }
    pub fn mounted(&self) -> bool {
        self.fields
            .get(PLAYER, "hasEnergyPack")
            .is_some_and(Val::truth)
    }
    pub fn change(
        &mut self,
        scripts: &Scripts,
        mount: bool,
        base: f32,
        energy: f32,
    ) -> Result<(), String> {
        if mount == self.mounted() {
            return Ok(());
        }
        let mut fields = self.fields.clone();
        fields.put(IMAGE, "rechargeRateBoost", Val::Num(scripts.boost));
        let mut player = Player {
            rate: self.rate,
            energy,
        };
        let program = if mount {
            &scripts.mount
        } else {
            &scripts.unmount
        };
        program.run(
            &mut player,
            &mut fields,
            &[
                Val::Object(IMAGE),
                Val::Object(PLAYER),
                Val::Num(scripts.slot),
            ],
        )?;
        let next = Self {
            rate: player.rate,
            fields,
        };
        if next.mounted() != mount {
            return Err("Energy Pack callback did not update hasEnergyPack".into());
        }
        if !mount && (next.rate - base).abs() > f32::EPSILON * self.rate.max(base) {
            return Err("Energy Pack did not restore base recharge".into());
        }
        *self = next;
        Ok(())
    }
}

const IMAGE: u32 = 1;
const PLAYER: u32 = 2;
struct Player {
    rate: f32,
    energy: f32,
}
impl Native for Player {
    fn call(&mut self, receiver: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (receiver, name, args) {
            (Some(PLAYER), "getenergylevel", []) => Ok(Val::Num(self.energy)),
            (Some(PLAYER), "getrechargerate", []) => Ok(Val::Num(self.rate)),
            (Some(PLAYER), "setrechargerate", [Val::Num(rate)])
                if rate.is_finite() && *rate > 0. =>
            {
                self.rate = *rate;
                Ok(Val::Empty)
            }
            _ => Err(format!("unsupported recharge call {name}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the local base game installer"]
    fn remount_reads_live_energy_and_the_scripted_backpack_slot() {
        use crate::{combat::Combat, settings::Pack};
        let mut files = std::collections::BTreeMap::new();
        crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |name, bytes| {
            if Definitions::selected(name) {
                files.insert(name.to_owned(), bytes.to_vec());
            }
        })
        .unwrap();
        let original = Definitions::load(&files).unwrap();
        assert_eq!(super::super::pack::backpack_slot(&original).unwrap(), 2.);
        // Change the slot and make the amount depend on energy at mount time.
        // Save it on the player so removal still works after spending energy.
        let mut edit = |path: &str, from: &str, to: &str| {
            let bytes = files.get_mut(path).unwrap();
            let i = bytes
                .windows(from.len())
                .position(|w| w == from.as_bytes())
                .unwrap();
            bytes.splice(i..i + from.len(), to.bytes());
        };
        edit(
            "scripts/item.cs",
            "$BackpackSlot = 2;",
            "$BackpackSlot = 4;",
        );
        let path = "scripts/packs/energypack.cs";
        edit(
            path,
            "%obj.setRechargeRate(%obj.getRechargeRate() + %data.rechargeRateBoost);",
            r#"
            if (%node != $BackpackSlot) return;
            %obj.savedBoost = %node * %obj.getEnergyLevel() / 400;
            %obj.setRechargeRate(%obj.getRechargeRate() + %obj.savedBoost);"#,
        );
        edit(
            path,
            "%obj.setRechargeRate(%obj.getRechargeRate() - %data.rechargeRateBoost);",
            r#"
            %obj.removedAt = %obj.getEnergyLevel();
            %obj.setRechargeRate(%obj.getRechargeRate() - %obj.savedBoost);"#,
        );
        let defs = Definitions::load(&files).unwrap();
        let mut settings = crate::settings::baseline();
        settings.energy_pack = Some(Scripts::read(&defs).unwrap().into());
        let base = settings.tuning.armour.recharge;
        let mut player = Combat::new(Default::default(), settings);
        player.worn_pack = Some(Pack::Energy);
        for level in [10., 30., 20.] {
            player.energy = level;
            player.mount_energy_pack();
            assert!(player.recharge.mounted());
            let expected = base + level / 100.;
            assert!((player.recharge.rate - expected).abs() < 1e-6);
            player.energy = level - 5.;
            player.mount_energy_pack();
            assert!((player.recharge.rate - expected).abs() < 1e-6);
            player.unmount_energy_pack();
            assert!(!player.recharge.mounted());
            assert_eq!(
                player.recharge.fields.get(PLAYER, "removedAt"),
                Some(&Val::Num(level - 5.))
            );
            assert!((player.recharge.rate - base).abs() < 1e-6);
        }
    }

    #[test]
    fn callbacks_control_rate_and_must_reverse_each_other() {
        let mut defs = Definitions::default();
        defs.globals
            .insert("$backpackslot".into(), super::super::Value::Number(2.));
        defs.survey
            .add(
                "test.cs",
                br#"
            datablock ItemData(EnergyPack) { image = "TestImage"; };
            datablock ShapeBaseImageData(TestImage) { rechargeRateBoost = 0.125; };
        "#,
            )
            .unwrap();
        let tokens = |source: &str| {
            crate::script::lex(source)
                .unwrap()
                .into_iter()
                .map(str::to_owned)
                .collect()
        };
        defs.functions.insert("testimage::onmount".into(), tokens(
            "(%i,%p,%slot){ %p.setRechargeRate(%p.getRechargeRate()+2*%i.rechargeRateBoost); %p.hasEnergyPack=true; }"
        ));
        let unmount = r#"(%i,%p,%slot){ %p.setRechargeRate(%p.getRechargeRate()-2*%i.rechargeRateBoost); %p.hasEnergyPack=""; }"#;
        defs.functions
            .insert("testimage::onunmount".into(), tokens(unmount));
        let scripts = Scripts::read(&defs).unwrap();
        let mut recharge = Recharge::new(0.5);
        for _ in 0..3 {
            recharge.change(&scripts, true, 0.5, 20.).unwrap();
            assert_eq!(recharge.rate, 0.75);
        }
        recharge.change(&scripts, false, 0.5, 20.).unwrap();
        assert_eq!(recharge.rate, 0.5);
        assert!(!recharge.mounted());
        recharge.change(&scripts, true, 0.5, 20.).unwrap();
        defs.functions.insert(
            "testimage::onunmount".into(),
            tokens(&unmount.replace("2*", "")),
        );
        let broken = Scripts::read(&defs).unwrap();
        assert!(recharge.change(&broken, false, 0.5, 20.).is_err());
        assert!(recharge.mounted());
        assert_eq!(recharge.rate, 0.75);
    }
}
