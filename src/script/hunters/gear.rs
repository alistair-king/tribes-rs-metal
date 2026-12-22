//! Static mission equipment shares the loose-item transfer programs. Their
//! respawn request runs against the original mission object and event queue.
use super::*;
use crate::{
    combat::{Combat, Weapon},
    settings::{
        pack_transfer::{Contact, Stock},
        purchase::PACKS,
        Pack,
    },
};
#[derive(Clone, Copy)]
pub(super) enum Gear {
    Gun(Weapon),
    Pack(Pack),
}
impl Gear {
    pub fn resolve(class: &str, name: &str) -> Option<Self> {
        match class {
            "weapon" => Weapon::from_item(name).map(Self::Gun),
            "pack" => PACKS.into_iter().find_map(|(item, kind)| {
                item.eq_ignore_ascii_case(name).then_some(Self::Pack(kind))
            }),
            _ => None,
        }
    }
    pub fn contact(
        self,
        g: &mut Match,
        c: &mut Combat,
        body: u32,
        id: u32,
        slot: usize,
        actor: crate::targets::Actor,
    ) -> Result<(), String> {
        let human = body == PLAYER;
        let toss = c
            .settings
            .toss
            .as_ref()
            .ok_or("missing item transfer programs")?;
        let count = |name: &str| {
            g.fields
                .get(body, &format!("inv[{name}]"))
                .and_then(|v| v.number().ok())
                .unwrap_or_default() as u32
        };
        let mut contact = Contact {
            profile: if human {
                c.player_profile
            } else {
                actor.armour
            },
            feet: g.world.positions[&body]
                - V(
                    0.,
                    0.,
                    if human {
                        c.player_size().2 * 0.5
                    } else {
                        actor.half.2
                    },
                ),
            fixed: true,
            mounted: g.world.avatars[&body].mounted,
            ..Default::default()
        };
        let (sound, messages) = match self {
            Self::Gun(w) => {
                let rules = toss
                    .weapons
                    .as_ref()
                    .ok_or("missing weapon transfer scripts")?;
                let carried = if human {
                    c.weapons.clone()
                } else {
                    let mut order = Vec::new();
                    for i in 0..g.number(body, "weaponSlotCount")? as usize {
                        let item = g
                            .fields
                            .get(body, &format!("weaponSlot[{i}]"))
                            .ok_or("absent weapon slot")?
                            .text()?;
                        order.push(Weapon::from_item(&item).ok_or("unknown carried weapon")?);
                    }
                    order
                };
                contact.occupied = if human {
                    !c.unarmed
                } else {
                    !g.world.avatars[&body].selected.is_empty()
                };
                let Some(result) = rules.pickup(w, &carried, contact)? else {
                    return Ok(());
                };
                for gun in Weapon::ALL {
                    g.fields.put(
                        body,
                        &format!("inv[{}]", gun.item()),
                        Num(result.order.contains(&gun) as u8 as f32),
                    );
                }
                for (i, gun) in result.order.iter().enumerate() {
                    g.fields
                        .put(body, &format!("weaponSlot[{i}]"), Text(gun.item().into()));
                }
                g.fields
                    .put(body, "weaponSlotCount", Num(result.order.len() as f32));
                if human {
                    c.weapons = result.order;
                    if result.equip {
                        c.select(w);
                    }
                    c.exchange_weapon_hud(None);
                } else if result.equip {
                    g.world.avatars.get_mut(&body).unwrap().selected = w.item().into();
                }
                (result.sound, result.messages)
            }
            Self::Pack(pack) => {
                contact.occupied = if human {
                    c.worn_pack.is_some()
                } else {
                    PACKS.iter().any(|(name, _)| count(name) > 0)
                };
                contact.charge = human && c.charge.as_ref().and_then(|v| v.armed()).is_some();
                let kit = &c.settings.field_orders[contact.profile][0];
                let mut ammo = if human {
                    c.ammo
                } else {
                    [0; Weapon::ALL.len()]
                };
                let empty = Stock::default();
                let stock = if human { &c.stock } else { &empty };
                let Some(result) = toss.scripts.pickup_stock(
                    pack,
                    contact,
                    kit,
                    &mut ammo,
                    [0; Weapon::ALL.len()],
                    (stock, &Default::default()),
                )?
                else {
                    return Ok(());
                };
                for (name, kind) in PACKS {
                    g.fields.put(
                        body,
                        &format!("inv[{name}]"),
                        Num((kind == pack) as u8 as f32),
                    );
                }
                if human {
                    c.worn_pack = Some(pack);
                    c.sensor_charges = result.sensors;
                    c.ammo = ammo;
                    c.sync_stock(result.stock);
                    c.sync_hud_ammo();
                    c.mount_energy_pack();
                } else {
                    let (gun, initial) = c.range.equipment(slot);
                    c.range.equip_runner(
                        slot,
                        actor.armour,
                        Some((gun, c.runner_ammo(slot).or(initial).unwrap_or_default())),
                        Some(pack),
                        &c.settings,
                    )?;
                }
                (result.play_sound, result.messages)
            }
        };
        if sound {
            g.world.pickups.pickup = Some(g.world.positions[&body]);
        }
        if human {
            for msg in messages {
                g.world.messages.push(msg.into_iter().skip(1).collect());
            }
        }
        g.run("Item::respawn", &[Object(id)])
    }
}
