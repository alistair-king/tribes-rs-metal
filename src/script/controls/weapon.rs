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

pub(in crate::script) fn sync_slots(f: &mut Fields, body: u32, c: &crate::combat::Combat) {
    // Station exchanges, pickups, throws and firing can change the slots
    // and ammunition between two key presses.
    f.put(body, "weaponSlotCount", Num(c.weapons.len() as f32));
    for (slot, w) in c.weapons.iter().enumerate() {
        f.put(
            body,
            &format!("weaponSlot[{slot}]"),
            Text(w.item().to_ascii_lowercase()),
        );
    }
    f.put(body, &format!("weaponSlot[{}]", c.weapons.len()), Empty);
    for w in Weapon::ALL {
        f.put(
            body,
            &format!("inv[{}]", w.item()),
            Num(c.carries(w) as u8 as f32),
        );
    }
    f.put(
        body,
        "inv[EnergyPack]",
        Num((c.worn_pack == Some(crate::settings::Pack::Energy)) as u8 as f32),
    );
}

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
