//! Loose ItemData instances retain their script fields across liquid crossings.
//! Deletion retires the entire item, including any outstanding fuse or deployment.
use super::{Data, Inventory};
use crate::{
    collision::V,
    combat::Water,
    script::runtime::{Fields, Native, Program, Val},
    LiquidType,
};
use Val::*;

// Match the IDs used by the thrown item's other callbacks.
const DATA: u32 = 7;
const ITEM: u32 = 3;

#[derive(Debug)]
pub(crate) struct Rules {
    enter: Program,
    leave: Program,
    invincible: bool,
    pub bounds: (V, V),
}

struct Host {
    invincible: bool,
    deleted: bool,
}
impl Native for Host {
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Object(DATA), "isinvincible") => Ok(Num(self.invincible as u8 as f32)),
            _ => Err(format!("unbound liquid field {obj:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(ITEM), "delete", []) => {
                self.deleted = true;
                Ok(Empty)
            }
            _ => Err(format!(
                "unsupported item liquid operation {id:?}.{name} {args:?}"
            )),
        }
    }
}

impl Rules {
    pub(super) fn read(d: &Data, inv: &Inventory) -> Result<Self, String> {
        let path = format!("shapes/{}", d.text("shapeFile")?.to_ascii_lowercase());
        Ok(Self {
            bounds: super::sensor::bounds(inv.asset(&path).map_err(|e| e.to_string())?)?,
            invincible: d.0.survey.optional_field(d.1, "isInvincible")?.is_some()
                && d.flag("isInvincible")? != 0,
            enter: Program::datablock(d.0, DATA, d.1, "onEnterLiquid")?,
            leave: Program::datablock(d.0, DATA, d.1, "onLeaveLiquid")?,
        })
    }

    /// Returns true when a callback requested deletion.
    pub fn deleted_on_crossing(
        &self,
        water: Water,
        position: V,
        yaw: f32,
        inside: &mut Option<LiquidType>,
        fields: &mut Fields,
    ) -> Result<bool, String> {
        let coverage = water.item_coverage(position, yaw, self.bounds);
        let current = (coverage > 0.).then_some(water.kind);
        if current == *inside {
            return Ok(false);
        }
        let mut host = Host {
            invincible: self.invincible,
            deleted: false,
        };
        if let Some(old) = *inside {
            self.leave.run(
                &mut host,
                fields,
                &[Object(DATA), Object(ITEM), Num(old as u8 as f32)],
            )?;
        }
        if let Some(kind) = current.filter(|_| !host.deleted) {
            self.enter.run(
                &mut host,
                fields,
                &[
                    Object(DATA),
                    Object(ITEM),
                    Num(coverage),
                    Num(kind as u8 as f32),
                ],
            )?;
        }
        *inside = current;
        Ok(host.deleted)
    }

    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self {
            bounds: (V::default(), V(0.15, 0.15, 0.15)),
            enter: Program::test(
                "(%d,%obj,%coverage,%type){
                %obj.entry=%coverage;
                if(!%d.isInvincible && %type==2) %obj.delete();
            }",
            ),
            leave: Program::test("(%d,%obj,%type){%obj.exit=%type;}"),
            invincible: false,
        }
    }
}

#[cfg(test)]
pub(crate) fn test_pool(kind: LiquidType) -> Water {
    let mut water = Water::from_environment(crate::Environment {
        water: [-20., -20., 5., 1.],
        extent: [40., 40., 0., 0.],
        ..Default::default()
    });
    water.kind = kind;
    water
}

#[test]
fn item_liquid_crossings_dispatch_once_and_respect_the_datablock() {
    let mut cfg = Rules::fixture();
    let mut inside = None;
    let mut fields = Fields::default();
    let ocean = test_pool(LiquidType::OceanWater);
    let river = test_pool(LiquidType::RiverWater);
    let update = |cfg: &Rules, water, z, inside: &mut Option<LiquidType>, fields: &mut Fields| {
        cfg.deleted_on_crossing(water, V(0., 0., z), 0., inside, fields)
            .unwrap()
    };
    assert!(!update(&cfg, ocean, 5., &mut inside, &mut fields));
    assert!(!update(&cfg, ocean, 2., &mut inside, &mut fields));
    assert!((fields.get(ITEM, "entry").unwrap().number().unwrap() - 0.5).abs() < 1e-5);
    cfg.invincible = true;
    assert!(!update(&cfg, river, 2., &mut inside, &mut fields));
    assert_eq!(fields.get(ITEM, "exit"), Some(&Num(1.)));
    assert!(!update(&cfg, river, 6., &mut inside, &mut fields));
    assert_eq!(fields.get(ITEM, "exit"), Some(&Num(2.)));
    cfg.invincible = false;
    assert!(update(&cfg, river, 2., &mut inside, &mut fields));
}
