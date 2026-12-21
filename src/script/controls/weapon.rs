use super::*;
use crate::combat::Weapon;
use Val::*;
pub(in crate::script) const SLOTS: [&str; 6] = [
    "useFirstWeaponSlot",
    "useSecondWeaponSlot",
    "useThirdWeaponSlot",
    "useFourthWeaponSlot",
    "useFifthWeaponSlot",
    "useSixthWeaponSlot",
];

pub(in crate::script) struct WeaponKeys {
    keys: Vec<Program>,
    laser: Program,
    wheel: Program,
}

#[derive(Default)]
struct Request(Option<(String, Val)>);
impl Native for Request {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        Weapon::from_item(name)
            .map(|w| Text(w.item().into()))
            .ok_or_else(|| format!("unknown weapon input {name}"))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "use", [Text(item)]) if self.0.is_none() => {
                self.0 = Some(("use".into(), Text(item.clone())));
                Ok(Empty)
            }
            (None, "commandtoserver", [Text(cmd), value]) if self.0.is_none() => {
                self.0 = Some((cmd.to_ascii_lowercase(), value.clone()));
                Ok(Empty)
            }
            _ => Err(format!("unknown weapon request {name} {args:?}")),
        }
    }
}
impl WeaponKeys {
    pub(in crate::script) fn new(defs: &Definitions) -> Result<Self, String> {
        Ok(Self {
            keys: SLOTS
                .iter()
                .map(|name| Program::load(defs, name))
                .collect::<Result<_, _>>()?,
            laser: Program::load(defs, "useTargetingLaser")?,
            wheel: Program::load(defs, "cycleWeaponAxis")?,
        })
    }
    pub(in crate::script) fn request(&self, key: u32) -> Result<Option<(String, Val)>, String> {
        let (program, value) = match key {
            1..=6 => (&self.keys[key as usize - 1], 1.),
            11 => (&self.laser, 1.),
            24 => (&self.wheel, 1.),
            25 => (&self.wheel, -1.),
            _ => return Ok(None),
        };
        let mut request = Request::default();
        program.run(&mut request, &mut Fields::default(), &[Num(value)])?;
        Ok(request.0)
    }
}
