//! Compile the normal-ammo portion of invAmmoPackPass for a full station
//! exchange. Only carried weapon slots are exposed to the offline simulation.
use super::{Data, Definitions, Value};
use crate::script::{evaluate, lex};
use std::collections::BTreeMap;

pub(super) struct Supply<'a> {
    pack: Data<'a>,
    grants: BTreeMap<String, u32>,
    amount: Vec<String>,
}

impl<'a> Supply<'a> {
    pub(super) fn read(defs: &'a Definitions, inventory: &str) -> Result<Self, String> {
        let callback = defs
            .functions
            .get("player::maxinventory")
            .ok_or("missing Player::maxInventory")?;
        let tokens: Vec<_> = callback.iter().map(|t| t.to_lowercase()).collect();
        let tokens: Vec<_> = tokens.iter().map(String::as_str).collect();
        let ["(", player, ",", data, ")", "{", max, "=", body @ ..] = tokens.as_slice() else {
            return Err("unsupported maxInventory parameters".into());
        };
        let body = body
            .strip_prefix(&["shapebase::maxinventory", "(", player, ",", data, ")", ";"])
            .ok_or("expected base inventory limit")?;
        let body = body
            .strip_prefix(&[
                "if",
                "(",
                player,
                ".",
                "getinventory",
                "(",
                "ammopack",
                ")",
                ")",
            ])
            .ok_or("expected ammo pack check")?;
        let body = body
            .strip_prefix(&[
                *max, "+", "=", "ammopack", ".", "max", "[", data, ".", "getname", "(", ")", "]",
                ";",
            ])
            .ok_or("expected ammo pack capacity increase")?;
        if body != ["return", max, ";", "}"] {
            return Err("unsupported maxInventory return".into());
        }

        let source = inventory.to_ascii_lowercase();
        let tokens = lex(&source)?;
        let start = tokens
            .windows(2)
            .position(|w| w == ["function", "invammopackpass"])
            .ok_or("missing invAmmoPackPass")?;
        let ["(", client, ")", "{", "for", "(", index, "=", "0", ";", counter, "<", bound, ";", step, "+", "+", ")", "{", body @ ..] =
            &tokens[start + 2..]
        else {
            return Err("unsupported invAmmoPackPass loop".into());
        };
        let [ammo, "=", table, "[", sub, "]", ";", call @ ..] = body else {
            return Err("expected indexed ammo lookup".into());
        };
        if index != counter || index != step || index != sub {
            return Err("unexpected ammo loop bindings".into());
        }
        let tail = call
            .strip_prefix(&[*client, ".", "player", ".", "incinventory", "(", ammo, ","])
            .ok_or("missing player.incInventory")?;
        let end = tail
            .windows(3)
            .position(|w| w == [")", ";", "}"])
            .ok_or("missing incInventory end")?;
        let mut amount = Vec::new();
        let mut expr = &tail[..end];
        while !expr.is_empty() {
            if let Some(rest) = expr.strip_prefix(&["ammopack", ".", "max", "[", ammo, "]"]) {
                amount.push("%bonus".to_owned());
                expr = rest;
            } else {
                amount.push(expr[0].to_owned());
                expr = &expr[1..];
            }
        }
        let Some(Value::Number(count)) = defs.globals.get(*bound) else {
            return Err("missing ammo item count".into());
        };
        if !(0.0..=256.0).contains(count) || count.fract() != 0. {
            return Err("invalid ammo item count".into());
        }
        let mut grants = BTreeMap::new();
        for i in 0..*count as usize {
            let Some(Value::Symbol(resource)) = defs.globals.get(&format!("{table}[{i}]")) else {
                return Err(format!("missing {table}[{i}]"));
            };
            *grants.entry(resource.to_ascii_lowercase()).or_default() += 1;
        }
        Ok(Self {
            pack: Data(defs, "AmmoPack"),
            grants,
            amount,
        })
    }

    pub(super) fn capacity(&self, resource: &str, base: u32) -> Result<u32, String> {
        let bonus = self.pack.number(&format!("max[{resource}]"), 0., 65535.)?;
        if bonus.fract() != 0. || base + bonus as u32 > 65535 {
            return Err("invalid ammo capacity".into());
        }
        Ok(base + bonus as u32)
    }

    pub(super) fn refill(&self, resource: &str, base: u32) -> Result<u32, String> {
        let limit = self.capacity(resource, base)?;
        let bonus = f64::from(limit - base);
        let passes = self
            .grants
            .get(&resource.to_ascii_lowercase())
            .copied()
            .unwrap_or(0);
        if passes == 0 {
            return Ok(base);
        }
        let vars = BTreeMap::from([("%bonus".into(), Value::Number(bonus))]);
        let expr = self.amount.iter().map(String::as_str).collect::<Vec<_>>();
        match evaluate(&expr, &vars) {
            Value::Number(n) if (0.0..=65535.).contains(&n) && n.fract() == 0. => {
                Ok(limit.min(base + passes * n as u32))
            }
            _ => Err(format!("invalid incInventory grant for {resource}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn station_grant_respects_table_expression_and_capacity() {
        let mut defs = Definitions::default();
        defs.survey
            .add(
                "pack.cs",
                b"datablock ItemData(AmmoPack) { max[Shell] = 8; max[Bullet] = 9; };",
            )
            .unwrap();
        let capacity = "(%p,%d) {
            %n = ShapeBase::maxInventory(%p,%d);
            if (%p.getInventory(AmmoPack)) %n += AmmoPack.max[%d.getName()];
            return %n;
        }";
        defs.functions.insert(
            "player::maxinventory".into(),
            lex(capacity)
                .unwrap()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        );
        defs.globals.insert("$count".into(), Value::Number(1.));
        defs.globals
            .insert("$list[0]".into(), Value::Symbol("Shell".into()));
        let callback = "function invAmmoPackPass(%c) {
            for (%i=0; %i<$count; %i++) {
                %a=$list[%i];
                %c.player.incInventory(%a, AmmoPack.max[%a] / 2);
            }
        }";
        let supply = Supply::read(&defs, callback).unwrap();
        assert_eq!(supply.refill("Shell", 11).unwrap(), 15);
        assert_eq!(supply.refill("Bullet", 11).unwrap(), 11);
        let extra = Supply::read(&defs, &callback.replace("/ 2", "* 3")).unwrap();
        assert_eq!(extra.refill("Shell", 11).unwrap(), 19);
        defs.globals.insert("$count".into(), Value::Number(2.));
        assert!(Supply::read(&defs, callback).is_err());
    }
}
