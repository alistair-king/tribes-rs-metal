//! Route direct CTF weapon controls through the client callbacks and
//! server inventory methods. Native image timing still gates the switch.
use super::*;
use crate::combat::Weapon;

const SLOTS: [&str; 6] = [
    "useFirstWeaponSlot",
    "useSecondWeaponSlot",
    "useThirdWeaponSlot",
    "useFourthWeaponSlot",
    "useFifthWeaponSlot",
    "useSixthWeaponSlot",
];

pub(super) struct Selection {
    keys: Vec<Program>,
    laser: Program,
    wheel: Program,
    select: Program,
    cycle: Program,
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
impl Selection {
    pub(super) fn new(defs: &Definitions) -> Result<Self, String> {
        Ok(Self {
            keys: SLOTS
                .iter()
                .map(|name| Program::load(defs, name))
                .collect::<Result<_, _>>()?,
            laser: Program::load(defs, "useTargetingLaser")?,
            wheel: Program::load(defs, "cycleWeaponAxis")?,
            select: inventory::link(defs, "serverCmdSelectWeaponSlot", &[])?,
            cycle: inventory::link(defs, "serverCmdCycleWeapon", &[])?,
        })
    }
}

impl Live {
    pub(crate) fn weapon_input(&mut self, c: &Combat, key: u32) -> Result<Option<Weapon>, String> {
        self.player_weapon_input(c, key, false)
    }
    pub(crate) fn player_weapon_input(
        &mut self,
        c: &Combat,
        key: u32,
        peer: bool,
    ) -> Result<Option<Weapon>, String> {
        let (body, client) = if peer { (BODY, PEER) } else { (PLAYER, CLIENT) };
        if c.status.health <= 0. {
            return Ok(None);
        }
        let controls = &self.scripts.selection;
        let (program, value) = match key {
            1..=6 => (&controls.keys[key as usize - 1], 1.),
            11 => (&controls.laser, 1.),
            24 => (&controls.wheel, 1.),
            25 => (&controls.wheel, -1.),
            _ => return Ok(None),
        };
        let mut request = Request::default();
        program.run(&mut request, &mut Fields::default(), &[Num(value)])?;
        let Some((command, value)) = request.0 else {
            return Ok(None);
        };
        let server = match command.as_str() {
            "use" => return Ok(Weapon::from_item(&value.text()?).filter(|w| c.carries(*w))),
            "selectweaponslot" => &controls.select,
            "cycleweapon" => &controls.cycle,
            _ => return Err(format!("unexpected weapon command {command}")),
        };
        let f = &mut self.fields;
        let h = &mut self.host;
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
            if let Text(resource) = h.items.field(w.image(), "ammo") {
                f.put(
                    body,
                    &format!("inv[{resource}]"),
                    Num(c.ammo[w as usize] as f32),
                );
            }
        }
        f.put(
            body,
            "inv[EnergyPack]",
            Num((c.worn_pack == Some(crate::settings::Pack::Energy)) as u8 as f32),
        );
        let current = if c.unarmed {
            Empty
        } else {
            Text(c.status.weapon.item().to_ascii_lowercase())
        };
        f.put(body, "selectedWeapon", current);
        h.weapon_requested = None;
        server.run(h, f, &[Object(client), value])?;
        if h.weapon_requested != Some(body) {
            return Ok(None);
        }
        Ok(h.items.weapon(f, body)?.map(|(w, _)| w))
    }
}
