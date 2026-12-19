//! Pack::onInventory auto-mounts the image. For the offline single-pack slot
//! the callbacks only depend on the armour's base rate and the image data.
//! Evaluate once per kit so repeated service and respawns never stack boosts.
use super::{Data, Definitions};
use crate::script::function::{Expr, Function, Statement};

pub(super) fn mounted_rate(defs: &Definitions, base: f32) -> Result<f32, String> {
    let image = Data(defs, "EnergyPack").text("image")?;
    let boost = Data(defs, image).positive("rechargeRateBoost")?;
    let callback = |method: &str| {
        let key = format!("{}::{method}", image.to_ascii_lowercase());
        let tokens = defs
            .functions
            .get(&key)
            .ok_or_else(|| format!("missing {key}"))?;
        Function::parse(&tokens.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let mut player = Player {
        rate: base,
        equipped: false,
    };
    player.run(callback("onmount")?, boost)?;
    let mounted = player.rate;
    if !player.equipped || mounted <= base {
        return Err("Energy Pack failed to mount".into());
    }
    player.run(callback("onunmount")?, boost)?;
    if player.equipped || (player.rate - base).abs() > f32::EPSILON * mounted {
        return Err("Energy Pack did not restore base recharge".into());
    }
    Ok(mounted)
}

struct Player {
    rate: f32,
    equipped: bool,
}

impl Player {
    fn run(&mut self, callback: Function, boost: f32) -> Result<(), String> {
        let [data, obj, _] = callback.args.as_slice() else {
            return Err("invalid Energy Pack callback parameters".into());
        };
        for statement in callback.body {
            match statement {
                Statement::Eval(Expr::Call(name, args))
                    if name == format!("{obj}.setrechargerate") && args.len() == 1 =>
                {
                    self.rate = self.value(&args[0], data, obj, boost)?;
                    if !self.rate.is_finite() || self.rate <= 0. {
                        return Err("invalid Energy Pack recharge".into());
                    }
                }
                Statement::Assign(name, value) if name == format!("{obj}.hasenergypack") => {
                    self.equipped = match value {
                        Expr::Name(s) if s == "true" => true,
                        Expr::Text(s) if s.is_empty() => false,
                        _ => return Err("unexpected hasEnergyPack assignment".into()),
                    };
                }
                _ => return Err("unsupported Energy Pack statement".into()),
            }
        }
        Ok(())
    }

    fn value(&self, expr: &Expr, data: &str, obj: &str, boost: f32) -> Result<f32, String> {
        match expr {
            Expr::Call(name, args)
                if name == &format!("{obj}.getrechargerate") && args.is_empty() =>
            {
                Ok(self.rate)
            }
            Expr::Name(name) if name == &format!("{data}.rechargerateboost") => Ok(boost),
            Expr::Number(n) => Ok(*n),
            Expr::Binary(op, left, right) => {
                let a = self.value(left, data, obj, boost)?;
                let b = self.value(right, data, obj, boost)?;
                match *op {
                    "+" => Ok(a + b),
                    "-" => Ok(a - b),
                    "*" => Ok(a * b),
                    _ => Err("unsupported Energy Pack operator".into()),
                }
            }
            _ => Err("unsupported Energy Pack expression".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callbacks_control_rate_and_must_reverse_each_other() {
        let mut defs = Definitions::default();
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
        assert_eq!(mounted_rate(&defs, 0.5).unwrap(), 0.75);
        defs.functions.insert(
            "testimage::onunmount".into(),
            tokens(&unmount.replace("2*", "")),
        );
        assert!(mounted_rate(&defs, 0.5).is_err());
    }
}
