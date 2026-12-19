//! Offline native bindings for the ammo-fed player weapon callback.
//! Effects stay local to a call until its returned projectile is validated.
use crate::{
    collision::V,
    script::{
        function::{Expr, Function, Statement},
        Definitions, Value,
    },
};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(crate) struct Binding {
    code: Function,
    ammo: String,
    projectile: String,
    class: String,
    spread: f32,
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Num(f32),
    Text(String),
    Vector(V),
    Rotation(V),
    Player,
    Projectile,
    Previous,
    Empty,
}
impl Val {
    fn truth(&self) -> bool {
        !matches!(self, Self::Num(0.) | Self::Empty)
            && !matches!(self,Self::Text(s) if s.is_empty())
    }
    fn text(&self) -> Result<String, String> {
        match self {
            Self::Text(s) => Ok(s.clone()),
            Self::Num(n) => Ok(n.to_string()),
            Self::Empty => Ok(String::new()),
            _ => Err("expected scalar".into()),
        }
    }
}

pub(crate) struct Input {
    pub origin: V,
    pub aim: V,
    pub ammo: u32,
    pub seed: u32,
    pub time_ms: u32,
    pub previous: bool,
    pub cloaked: bool,
    pub energy: f32,
}
#[derive(Debug)]
pub(crate) struct Fired {
    pub origin: V,
    pub direction: V,
    pub ammo: u32,
    pub seed: u32,
    pub light_start: f32,
    pub reveal_ms: Option<u32>,
}

// In the offline range the AI notification has no listener. Only inline
// wrappers that forward every argument unchanged and do nothing else.
fn forwards_to_parent(code: &Function) -> bool {
    let [Statement::Assign(result, Expr::Call(parent, args)), Statement::Eval(Expr::Call(notify, values))] =
        code.body.as_slice()
    else {
        return false;
    };
    parent == "parent::onfire"
        && code.args.len() == 3
        && args.len() == 3
        && args
            .iter()
            .zip(&code.args)
            .all(|(arg, param)| matches!(arg,Expr::Name(n) if n==param))
        && notify == "aigrenadethrown"
        && matches!(values.as_slice(),[Expr::Name(n)] if n==result)
}

impl Binding {
    pub fn load(
        defs: &Definitions,
        image: &str,
        index: usize,
        expected: &str,
    ) -> Result<Self, String> {
        let field = |key: &str| defs.survey.field(image, key);
        let symbol = |key: &str| match field(key)? {
            Value::Symbol(s) => Ok(s.to_owned()),
            _ => Err(format!("expected {image}.{key} reference")),
        };
        let Value::Text(method) = field(&format!("stateScript[{index}]"))? else {
            return Err(format!("invalid Fire callback for {image}"));
        };
        let class = symbol("projectileType")?;
        if !class.eq_ignore_ascii_case(expected) {
            return Err(format!("unsupported projectile type {class}"));
        }
        let blocks = &defs.survey.blocks[&image.to_ascii_lowercase()];
        let namespaces = [
            image.to_owned(),
            symbol("className")?,
            blocks[0].class.clone(),
        ];
        let mut candidates = namespaces.iter().filter_map(|ns| {
            let key = format!("{ns}::{method}").to_ascii_lowercase();
            defs.functions.get(&key).map(|t| (key, t))
        });
        let (name, code) = loop {
            let (name, tokens) = candidates
                .next()
                .ok_or_else(|| format!("missing {image}::{method}"))?;
            let code = Function::parse(&tokens.iter().map(String::as_str).collect::<Vec<_>>())
                .map_err(|e| format!("{name}: {e}"))?;
            if !forwards_to_parent(&code) {
                break (name, code);
            }
        };
        let spread = match field("projectileSpread") {
            Ok(Value::Number(n)) if (0. ..=1.).contains(n) => *n as f32,
            Err(_) if !blocks[0].fields.contains_key("projectilespread") => 0.,
            _ => return Err(format!("invalid {image}.projectileSpread")),
        };
        for key in ["usesEnergy", "deleteLastProjectile"] {
            if let Ok(v) = field(key) {
                if !matches!(v, Value::Number(0.))
                    && !matches!(v,Value::Symbol(s) if s.eq_ignore_ascii_case("false"))
                {
                    return Err(format!("unsupported {image}.{key}"));
                }
            }
        }
        let binding = Self {
            code,
            class,
            spread,
            ammo: symbol("ammo")?,
            projectile: symbol("projectile")?,
        };
        // Reject unsupported native calls on the active path at startup.
        binding
            .invoke(Input {
                origin: V::default(),
                aim: V(0., 1., 0.),
                ammo: u32::MAX,
                seed: 1,
                time_ms: 0,
                previous: false,
                cloaked: false,
                energy: 0.,
            })
            .map_err(|e| format!("{image} {name}: {e}"))?;
        Ok(binding)
    }
    pub fn invoke(&self, input: Input) -> Result<Option<Fired>, String> {
        let [data, player, slot] = self.code.args.as_slice() else {
            return Err("expected three onFire arguments".into());
        };
        let mut locals = BTreeMap::new();
        locals.insert(player.clone(), Val::Player);
        locals.insert(slot.clone(), Val::Num(0.));
        for (k, v) in [
            ("ammo", Val::Text(self.ammo.clone())),
            ("projectile", Val::Text(self.projectile.clone())),
            ("projectiletype", Val::Text(self.class.clone())),
            ("projectilespread", Val::Num(self.spread)),
            ("usesenergy", Val::Num(0.)),
            ("deletelastprojectile", Val::Num(0.)),
        ] {
            locals.insert(format!("{data}.{k}"), v);
        }
        for (k, v) in [
            ("client", Val::Num(0.)),
            ("station", Val::Empty),
            ("respawncloakthread", Val::Empty),
            ("deletelastprojectile", Val::Num(0.)),
            (
                "lastprojectile",
                if input.previous {
                    Val::Previous
                } else {
                    Val::Empty
                },
            ),
        ] {
            locals.insert(format!("{player}.{k}"), v);
        }
        let mut frame = Frame {
            binding: self,
            locals,
            input,
            spawn: None,
            registered: false,
            reveal_ms: None,
        };
        match frame.run(&self.code.body)? {
            Some(Val::Empty) => Ok(None),
            Some(Val::Projectile) if frame.registered => {
                let (origin, direction) = frame.spawn.ok_or("missing projectile")?;
                let light_start = match frame.locals.get(&format!("{data}.lightstart")) {
                    Some(Val::Num(n)) => *n,
                    _ => frame.input.time_ms as f32,
                };
                Ok(Some(Fired {
                    origin,
                    direction,
                    ammo: frame.input.ammo,
                    seed: frame.input.seed,
                    light_start,
                    reveal_ms: frame.reveal_ms,
                }))
            }
            _ => Err("expected a registered projectile or early return".into()),
        }
    }
}

struct Frame<'a> {
    binding: &'a Binding,
    locals: BTreeMap<String, Val>,
    input: Input,
    spawn: Option<(V, V)>,
    registered: bool,
    reveal_ms: Option<u32>,
}
impl Frame<'_> {
    fn run(&mut self, body: &[Statement]) -> Result<Option<Val>, String> {
        for stmt in body {
            match stmt {
                Statement::Assign(name, e) => {
                    let value = self.eval(e)?;
                    self.locals.insert(name.clone(), value);
                }
                Statement::Eval(e) => {
                    self.eval(e)?;
                }
                Statement::Return(e) => {
                    return Ok(Some(match e {
                        Some(e) => self.eval(e)?,
                        None => Val::Empty,
                    }))
                }
                Statement::If(test, yes, no) => {
                    let branch = if self.eval(test)?.truth() { yes } else { no };
                    if let Some(v) = self.run(branch)? {
                        return Ok(Some(v));
                    }
                }
            }
        }
        Ok(None)
    }
    fn eval(&mut self, e: &Expr) -> Result<Val, String> {
        match e {
            Expr::Number(n) => Ok(Val::Num(*n)),
            Expr::Text(s) => Ok(Val::Text(s.clone())),
            Expr::Name(name) => match name.as_str() {
                "false" => Ok(Val::Num(0.)),
                "true" => Ok(Val::Num(1.)),
                _ => self
                    .locals
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("unbound {name}")),
            },
            Expr::Not(e) => Ok(Val::Num(u8::from(!self.eval(e)?.truth()) as f32)),
            Expr::Binary(op, a, b) => {
                let left = self.eval(a)?;
                if *op == "&&" && !left.truth() {
                    return Ok(Val::Num(0.));
                }
                let right = self.eval(b)?;
                let boolean = |v: bool| Ok(Val::Num(u8::from(v) as f32));
                match *op {
                    "&&" => return boolean(right.truth()),
                    "$=" => return boolean(left.text()? == right.text()?),
                    "!$=" => return boolean(left.text()? != right.text()?),
                    "@" => {
                        let s = left.text()? + &right.text()?;
                        if s.len() > 256 {
                            return Err("string limit exceeded".into());
                        }
                        return Ok(Val::Text(s));
                    }
                    _ => {}
                }
                let (Val::Num(a), Val::Num(b)) = (left, right) else {
                    return Err(format!("expected numbers for {op}"));
                };
                let n = match *op {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" => a / b,
                    "<" => return boolean(a < b),
                    "<=" => return boolean(a <= b),
                    ">" => return boolean(a > b),
                    _ => return Err(format!("unsupported operator {op}")),
                };
                if !n.is_finite() {
                    return Err("non-finite result".into());
                }
                Ok(Val::Num(n))
            }
            Expr::Call(name, args) => {
                let args = args
                    .iter()
                    .map(|a| self.eval(a))
                    .collect::<Result<Vec<_>, _>>()?;
                self.call(name, &args)
            }
            Expr::New(class, fields) => {
                if self.spawn.is_some()
                    || self.eval(class)? != Val::Text(self.binding.class.clone())
                {
                    return Err("unsupported object creation".into());
                }
                let mut values = BTreeMap::new();
                for (name, value) in fields {
                    values.insert(name.as_str(), self.eval(value)?);
                }
                if values.get("datablock") != Some(&Val::Text(self.binding.projectile.clone()))
                    || values.get("sourceobject") != Some(&Val::Player)
                    || values.get("sourceslot") != Some(&Val::Num(0.))
                    || values.get("vehicleobject") != Some(&Val::Num(0.))
                {
                    return Err("unsupported projectile fields".into());
                }
                let (Some(Val::Vector(p)), Some(Val::Vector(v))) = (
                    values.get("initialposition"),
                    values.get("initialdirection"),
                ) else {
                    return Err("missing muzzle transform".into());
                };
                self.spawn = Some((*p, *v));
                Ok(Val::Projectile)
            }
        }
    }
    fn call(&mut self, name: &str, args: &[Val]) -> Result<Val, String> {
        let method = match name.split_once('.') {
            Some((obj, method)) if self.locals.get(obj) == Some(&Val::Player) => Some(method),
            _ => None,
        };
        let value = match (method, name, args) {
            (None, "getsimtime", []) => Val::Num(self.input.time_ms as f32),
            (Some("iscloaked"), _, []) => Val::Num(u8::from(self.input.cloaked) as f32),
            (Some("getenergylevel"), _, []) => Val::Num(self.input.energy),
            (Some("setcloaked"), _, [Val::Num(0.)]) => {
                self.input.cloaked = false;
                Val::Empty
            }
            (Some("schedule"), _, [Val::Num(delay), Val::Text(method), Val::Num(1.)])
                if method.eq_ignore_ascii_case("setCloaked")
                    && !self.input.cloaked
                    && (1.0..=60000.).contains(delay)
                    && delay.fract() == 0. =>
            {
                // Commit the timer only if the shot is registered successfully.
                self.reveal_ms = Some(*delay as u32);
                Val::Num(1.)
            }
            (Some("getmuzzlevector"), _, [Val::Num(0.)]) => Val::Vector(self.input.aim),
            (Some("getmuzzlepoint"), _, [Val::Num(0.)]) => Val::Vector(self.input.origin),
            (None, "isobject", [v]) => Val::Num(u8::from(matches!(
                v,
                Val::Previous | Val::Projectile | Val::Player
            )) as f32),
            (None, "missioncleanup.add", [Val::Projectile]) => {
                self.registered = true;
                Val::Empty
            }
            (Some("decinventory"), _, [Val::Text(ammo), Val::Num(n)])
                if ammo == &self.binding.ammo && *n >= 0. && n.fract() == 0. =>
            {
                self.input.ammo = self
                    .input
                    .ammo
                    .checked_sub(*n as u32)
                    .ok_or("insufficient ammo")?;
                Val::Num(self.input.ammo as f32)
            }
            (None, "getrandom", []) => {
                self.input.seed = self
                    .input
                    .seed
                    .wrapping_mul(1664525)
                    .wrapping_add(1013904223);
                Val::Num(self.input.seed as f32 / u32::MAX as f32)
            }
            (None, "matrixcreatefromeuler", [Val::Text(s)]) => {
                let angles = s
                    .split_whitespace()
                    .map(str::parse::<f32>)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "invalid angles")?;
                let [x, y, z] = angles[..] else {
                    return Err("expected three angles".into());
                };
                if !angles.iter().all(|v| v.is_finite()) {
                    return Err("non-finite angle".into());
                }
                Val::Rotation(V(x, y, z))
            }
            (None, "matrixmulvector", [Val::Rotation(a), Val::Vector(v)]) => {
                Val::Vector(rotate(*a, *v))
            }
            _ => return Err(format!("unsupported native call {name}")),
        };
        Ok(value)
    }
}

// Provisional Euler convention. The source supplies the angles, not the
// original engine's matrix order or random number generator.
fn rotate(a: V, V(x, y, z): V) -> V {
    let (s, c) = a.0.sin_cos();
    let (y, z) = (c * y - s * z, s * y + c * z);
    let (s, c) = a.1.sin_cos();
    let (x, z) = (c * x + s * z, c * z - s * x);
    let (s, c) = a.2.sin_cos();
    V(c * x - s * y, s * x + c * y, z)
}

#[cfg(test)]
pub(crate) fn fixture() -> Binding {
    let source = r#"(%image,%player,%index) {
        %shot = new (%image.projectileType)() {
            dataBlock = %image.projectile;
            sourceObject = %player;
            sourceSlot = %index;
            vehicleObject = 0;
            initialPosition = %player.getMuzzlePoint(%index);
            initialDirection = %player.getMuzzleVector(%index);
        };
        MissionCleanup.add(%shot);
        %player.decInventory(%image.ammo,1);
        return %shot;
    }"#;
    Binding {
        code: Function::parse(&crate::script::lex(source).unwrap()).unwrap(),
        ammo: "test".into(),
        projectile: "ball".into(),
        class: "test".into(),
        spread: 0.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input() -> Input {
        Input {
            origin: V(1., 2., 3.),
            aim: V(0., 1., 0.),
            ammo: 4,
            seed: 77,
            time_ms: 16,
            previous: false,
            cloaked: false,
            energy: 0.,
        }
    }
    fn script(source: &str) -> Binding {
        Binding {
            code: Function::parse(&crate::script::lex(source).unwrap()).unwrap(),
            ..fixture()
        }
    }
    #[test]
    fn parent_forwarding_requires_exact_arguments_and_notification() {
        for (args, notify, expected) in [
            ("%data,%obj,%slot", "AIGrenadeThrown(%p);", true),
            ("%obj,%data,%slot", "AIGrenadeThrown(%p);", false),
            ("%data,%obj,%slot", "AIGrenadeThrown(%obj);", false),
            ("%data,%obj,%slot", "AIGrenadeThrown(%p); other();", false),
        ] {
            let callback = script(&format!(
                "(%data,%obj,%slot){{%p=Parent::onFire({args});{notify}}}"
            ));
            assert_eq!(forwards_to_parent(&callback.code), expected);
        }
    }

    #[test]
    fn short_circuit_and_return_stop_execution() {
        let callback=script("(%a,%b,%c){ if (false && unknown()) invalid(); else if (!%b.client) return; unsupported(); }");
        assert!(callback.invoke(input()).unwrap().is_none());
    }
    #[test]
    fn rejects_unbound_native_calls_and_invalid_syntax() {
        let callback = script("(%a,%b,%c){ %b.decInventory(%a.ammo, 1); unknown(); }");
        assert!(callback.invoke(input()).unwrap_err().contains("unknown"));
        for source in [
            "(%x){ if (true) {",
            "(%x){ while (true) run(); }",
            "(%x,%X){}",
        ] {
            assert!(Function::parse(&crate::script::lex(source).unwrap()).is_err());
        }
    }
    #[test]
    fn staged_shot_needs_enough_inventory() {
        let callback = fixture();
        let shot = callback.invoke(input()).unwrap().unwrap();
        assert_eq!(shot.ammo, 3);
        assert_eq!(shot.direction, input().aim);
        assert_eq!(shot.origin, input().origin);
        assert!(callback.invoke(Input { ammo: 0, ..input() }).is_err());
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn original_callbacks_dispatch_and_spread() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (i, callback) in settings.callbacks.iter().enumerate() {
            for (energy, expected) in [(20., None), (20.01, Some(500))] {
                let shot = callback
                    .invoke(Input {
                        cloaked: true,
                        energy,
                        ..input()
                    })
                    .unwrap()
                    .unwrap();
                assert_eq!(shot.reveal_ms, expected, "weapon {i}");
                assert_eq!(shot.ammo, 3);
            }
            let shot = callback.invoke(input()).unwrap().unwrap();
            assert_eq!(shot.ammo, 3);
            assert_eq!(shot.origin, input().origin);
            assert_eq!(shot.light_start, 16.);
            assert!((shot.direction.length() - 1.).abs() < 1e-5);
            let repeat = callback
                .invoke(Input {
                    previous: true,
                    seed: shot.seed,
                    ammo: 3,
                    ..input()
                })
                .unwrap()
                .unwrap();
            assert_eq!(repeat.ammo, 2);
            if i == crate::combat::Weapon::Chain as usize {
                assert_ne!(shot.direction, input().aim);
                assert_ne!(repeat.direction, shot.direction);
                assert_eq!(
                    callback.invoke(input()).unwrap().unwrap().direction,
                    shot.direction
                );
            } else {
                assert_eq!(shot.direction, input().aim);
                assert_eq!(repeat.seed, input().seed);
            }
        }
    }
}
