//! Bind the on-foot shield image and run ShapeBaseData::checkShields on a hit.
//! The native side supplies the energy pool and plays the requested effect.
use super::{Data, Definitions, Value};
use crate::script::function::{Expr, Function, Statement};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(crate) struct Shield {
    pub minimum: f32,
    pub drain: f32,
    pub sound: String,
    armour: [Protection; 3],
    callback: Function,
}

#[derive(Debug, Copy, Clone)]
struct Protection {
    cost: f32,
    // Four weapon damage types, generator explosion, impact.
    scales: [Option<f32>; 6],
}

pub(crate) const EXPLOSION: usize = 4;
pub(crate) const IMPACT: usize = 5;

impl Shield {
    pub(super) fn read(
        defs: &Definitions,
        weapons: [f64; 4],
        explosion: f64,
    ) -> Result<Self, String> {
        let active = super::pack::Active::read(defs, "ShieldPack")?;
        let Some(Value::Number(impact)) = defs.globals.get("$damagetype::impact") else {
            return Err("missing impact damage type".into());
        };
        let profile = |name: &str| -> Result<Protection, String> {
            let mut scales = [None; 6];
            for (slot, id) in scales
                .iter_mut()
                .zip(weapons.into_iter().chain([explosion, *impact]))
            {
                let key = format!("shieldDamageScale[{id}]");
                if defs.survey.optional_field(name, &key)?.is_some() {
                    *slot = Some(Data(defs, name).positive(&key)?);
                }
            }
            Ok(Protection {
                cost: Data(defs, name).positive("energyPerDamagePoint")?,
                scales,
            })
        };
        let tokens = defs
            .functions
            .get("shapebasedata::checkshields")
            .ok_or("missing checkShields")?;
        let callback = Function::parse(&tokens.iter().map(String::as_str).collect::<Vec<_>>())?;
        let result = Self {
            minimum: active.minimum,
            drain: active.drain,
            sound: active.sound,
            armour: [
                profile("LightMaleHumanArmor")?,
                profile("MediumMaleHumanArmor")?,
                profile("HeavyMaleHumanArmor")?,
            ],
            callback,
        };
        // Exercise both branches before accepting the binding.
        for energy in [0., 100.] {
            result
                .hit(0, 0, energy, 0.1)
                .ok_or("unsupported checkShields callback")?;
        }
        Ok(result)
    }

    pub fn hit(
        &self,
        profile: usize,
        source: usize,
        energy: f32,
        amount: f32,
    ) -> Option<(f32, f32, bool)> {
        let armour = self.armour[profile];
        let mut frame = Hit {
            vars: BTreeMap::from([
                ("%amount", Some(amount)),
                ("%data.energyperdamagepoint", Some(armour.cost)),
                (
                    "%data.shielddamagescale[%damagetype]",
                    armour.scales[source],
                ),
            ]),
            energy,
            flash: false,
        };
        let remaining = frame.run(&self.callback.body).ok()??;
        ((0.0..=energy).contains(&frame.energy) && (0.0..=amount).contains(&remaining)).then_some((
            frame.energy,
            remaining,
            frame.flash,
        ))
    }
}

// None represents the empty string returned by a missing indexed field.
struct Hit<'a> {
    vars: BTreeMap<&'a str, Option<f32>>,
    energy: f32,
    flash: bool,
}

impl<'a> Hit<'a> {
    fn run(&mut self, body: &'a [Statement]) -> Result<Option<f32>, ()> {
        for stmt in body {
            match stmt {
                Statement::Assign(name, Expr::Text(_)) if name == "%normal" => {}
                Statement::Assign(name, expr) => {
                    let value = self.eval(expr)?;
                    self.vars.insert(name, value);
                }
                Statement::If(cond, yes, no) => {
                    let test = self.eval(cond)?.ok_or(())?;
                    if let Some(n) = self.run(if test != 0. { yes } else { no })? {
                        return Ok(Some(n));
                    }
                }
                Statement::Eval(Expr::Call(name, args)) => match (name.as_str(), args.as_slice()) {
                    ("%targetobject.setenergylevel", [level]) => {
                        self.energy = self.eval(level)?.ok_or(())?.max(0.)
                    }
                    ("%targetobject.playshieldeffect", [_]) => self.flash = true,
                    _ => return Err(()),
                },
                Statement::Return(Some(expr)) => return self.eval(expr),
                _ => return Err(()),
            }
        }
        Ok(None)
    }
    fn eval(&self, e: &Expr) -> Result<Option<f32>, ()> {
        let n = match e {
            Expr::Name(key) => return self.vars.get(key.as_str()).copied().ok_or(()),
            Expr::Number(n) => *n,
            Expr::Text(s) if s.is_empty() => return Ok(None),
            Expr::Text(_) => return Err(()),
            Expr::Call(name, args) if name == "%targetobject.getenergylevel" && args.is_empty() => {
                self.energy
            }
            Expr::Binary("$=", a, b) => u8::from(self.eval(a)? == self.eval(b)?) as f32,
            Expr::Binary(op, a, b) => {
                let a = self.eval(a)?.ok_or(())?;
                let b = self.eval(b)?.ok_or(())?;
                match *op {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" => a / b,
                    "<=" => u8::from(a <= b) as f32,
                    _ => return Err(()),
                }
            }
            _ => return Err(()),
        };
        n.is_finite().then_some(Some(n)).ok_or(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::lex;

    #[test]
    fn indexed_scale_default_and_callback_control_absorption() {
        let callback = Function::parse(
            &lex(r#"(%data,%targetObject,%position,%amount,%damageType){
            %s=%data.shieldDamageScale[%damageType];
            if(%s $= "") %s=2;
            %e=%targetObject.getEnergyLevel();
            %cost=%s * %amount * %data.energyPerDamagePoint;
            if(%cost <= %e){
                %e-=%cost;
                %targetObject.setEnergyLevel(%e);
                %targetObject.playShieldEffect("0 0 1");
                return 0;
            }
            %targetObject.setEnergyLevel(0);
            return %amount / 3;
        }"#)
            .unwrap(),
        )
        .unwrap();
        let mut armour = [Protection {
            cost: 10.,
            scales: [None; 6],
        }; 3];
        armour[1].scales[0] = Some(0.5);
        let shield = Shield {
            minimum: 1.,
            drain: 1.,
            sound: String::new(),
            armour,
            callback,
        };
        assert_eq!(shield.hit(0, 0, 10., 0.5), Some((0., 0., true)));
        assert_eq!(shield.hit(1, 0, 10., 0.5), Some((7.5, 0., true)));
        assert_eq!(shield.hit(1, 1, 5., 0.75), Some((0., 0.25, false)));
    }
}
