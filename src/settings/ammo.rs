//! Execute inventory capacity checks with staged item fields.
use super::{Data, Definitions};
use crate::script::runtime::{Fields, Native, Program, Val};

const PLAYER: u32 = 1;
const ITEM: u32 = 2;
const ARMOUR: u32 = 3;
const PACK: u32 = 4;

pub(super) struct Supply<'a> {
    pack: Data<'a>,
    code: Program,
}
impl<'a> Supply<'a> {
    pub fn read(defs: &'a Definitions) -> Result<Self, String> {
        Ok(Self {
            pack: Data(defs, "AmmoPack"),
            code: Program::load(defs, "player::maxinventory")?,
        })
    }
    pub fn capacity(&self, resource: &str, base: u32) -> Result<u32, String> {
        limit(
            &self.code,
            resource,
            base,
            bonus(&self.pack, resource)?,
            true,
        )
    }
}

pub(super) fn bonus(pack: &Data, resource: &str) -> Result<u32, String> {
    let amount = pack.number(&format!("max[{resource}]"), 0., 65535.)?;
    if amount.fract() != 0. {
        return Err(format!("fractional capacity for {resource}"));
    }
    Ok(amount as u32)
}

pub(super) fn limit(
    code: &Program,
    key: &str,
    base: u32,
    bonus: u32,
    packed: bool,
) -> Result<u32, String> {
    let mut fields = Fields::default();
    let field = format!("max[{key}]");
    fields.put(ARMOUR, &field, Val::Num(base as f32));
    fields.put(PACK, &field, Val::Num(bonus as f32));
    let mut host = Slot { key, packed };
    match code.run(
        &mut host,
        &mut fields,
        &[Val::Object(PLAYER), Val::Object(ITEM)],
    )? {
        Some(Val::Num(n)) if (0. ..=65535.).contains(&n) && n.fract() == 0. => Ok(n as u32),
        _ => Err(format!("invalid capacity for {key}")),
    }
}
struct Slot<'a> {
    key: &'a str,
    packed: bool,
}
impl Native for Slot<'_> {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "ammopack" => Ok(Val::Object(PACK)),
            "$testcheats" => Ok(Val::Num(0.)),
            _ => Err(format!("unknown capacity variable {key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(PLAYER), "getdatablock", []) => Ok(Val::Object(ARMOUR)),
            (Some(ITEM), "getname", []) => Ok(Val::Text(self.key.into())),
            (Some(PLAYER), "getinventory", [Val::Object(PACK)]) => {
                Ok(Val::Num(u8::from(self.packed) as f32))
            }
            _ => Err(format!("unknown capacity binding {name}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capacity_uses_script_math_and_the_actual_pack_slot() {
        let mut defs = Definitions::default();
        defs.callbacks("function ShapeBase::maxInventory(%p,%d){return %p.getDataBlock().max[%d.getName()];}
            function Player::maxInventory(%p,%d){%n=ShapeBase::maxInventory(%p,%d);if(%p.getInventory(AmmoPack)) %n+=AmmoPack.max[%d.getName()]/2; return %n;}").unwrap();
        let code = Program::load(&defs, "player::maxinventory").unwrap();
        assert_eq!(limit(&code, "Shell", 11, 8, false).unwrap(), 11);
        assert_eq!(limit(&code, "Shell", 11, 8, true).unwrap(), 15);
        assert!(limit(&code, "Shell", 11, 9, true).is_err());
    }
}
