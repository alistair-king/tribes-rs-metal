//! Route direct CTF weapon controls through the client callbacks and
//! server inventory methods. Native image timing still gates the switch.
use super::*;
use crate::combat::Weapon;

use crate::script::controls::weapon::WeaponKeys;
pub(super) struct Selection {
    keys: WeaponKeys,
    select: Program,
    cycle: Program,
}
impl Selection {
    pub(super) fn new(defs: &Definitions) -> Result<Self, String> {
        Ok(Self {
            keys: WeaponKeys::new(defs)?,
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
        let Some((command, value)) = controls.keys.request(key)? else {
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
        crate::script::controls::weapon::sync_slots(f, body, c);
        for w in Weapon::ALL {
            if let Text(resource) = h.items.field(w.image(), "ammo") {
                f.put(
                    body,
                    &format!("inv[{resource}]"),
                    Num(c.ammo[w as usize] as f32),
                );
            }
        }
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
