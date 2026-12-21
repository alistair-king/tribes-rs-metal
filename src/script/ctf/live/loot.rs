//! Shared loose items use the same contact test and server pickup programs as the local player.
use super::*;
use crate::{
    combat::Weapon,
    movement::LooseItem,
    settings::{
        pack::ITEMS,
        pack_transfer::{Contact, Stock},
        Pack,
    },
};

impl Live {
    pub(crate) fn update_drops(&mut self, packs: &[LooseItem], guns: &[LooseItem<Weapon>]) {
        let drops = &mut self.host.ai.drops;
        drops.clear();
        for item in packs {
            drops.insert(
                ai::LOOT + item.serial,
                (item.pos, ITEMS[item.kind as usize]),
            );
        }
        for item in guns {
            drops.insert(ai::LOOT + item.serial, (item.pos, item.kind.item()));
        }
    }

    fn give(&mut self, body: u32, item: &str, n: u32) -> Result<(), String> {
        self.scripts.actors.selection.engagement.set.forward(
            &mut self.host,
            &mut self.fields,
            &[Object(body), Text(item.into()), Num(n as f32)],
        )?;
        Ok(())
    }

    pub(crate) fn pickups(
        &mut self,
        c: &Combat,
        world: &crate::collision::World,
        packs: &mut Vec<LooseItem>,
        guns: &mut Vec<LooseItem<Weapon>>,
    ) -> Result<(), String> {
        if !c.range.armed || (packs.is_empty() && guns.is_empty()) {
            return Ok(());
        }
        let Some(toss) = &c.settings.toss else {
            return Ok(());
        };
        for i in 0..self.host.actors.len() {
            let peer = &self.host.actors[i];
            let actor = peer.state;
            if actor.death.is_some() || peer.purchased {
                continue;
            }
            let Some(task) = self
                .host
                .ai
                .defaults
                .get(&(PEER + i as u32))
                .and_then(|m| m.get("aipickupitemtask"))
            else {
                continue;
            };
            let Some(Object(id)) = self.fields.get(*task, "pickupItem").cloned() else {
                continue;
            };
            let body = BODY + i as u32;
            let mut contact = Contact {
                feet: actor.center - V(0., 0., actor.half.2),
                profile: actor.armour,
                ..Default::default()
            };
            let count = |name: &str| {
                self.fields
                    .get(body, &format!("inv[{name}]"))
                    .and_then(|v| v.number().ok())
                    .unwrap_or(0.) as u32
            };
            if let Some(n) = packs.iter().position(|p| ai::LOOT + p.serial == id) {
                let p = &packs[n];
                if !p.contact(
                    world,
                    actor.center,
                    actor.half * 2.,
                    toss.physics[p.kind as usize].radius,
                ) {
                    continue;
                }
                contact.occupied = inventory::pack(&self.fields, body).is_some();
                contact.sensors = p.sensors;
                let kit = &c.settings.field_orders[actor.armour][0];
                let names = Weapon::ALL.map(|w| self.host.items.field(w.image(), "ammo"));
                let mut ammo = std::array::from_fn(|j| match &names[j] {
                    Text(name) => count(name),
                    _ => 0,
                });
                if let Some(rounds) = c.runner_ammo(i) {
                    ammo[c.range.equipment(i).0 as usize] = rounds;
                }
                let stock = Stock {
                    items: c
                        .stock
                        .items
                        .keys()
                        .map(|k| (k.clone(), count(k)))
                        .collect(),
                    mine: None,
                };
                let Some(output) = toss.scripts.pickup_stock(
                    p.kind,
                    contact,
                    kit,
                    &mut ammo,
                    p.ammo,
                    (&stock, &p.contents),
                )?
                else {
                    continue;
                };
                self.give(body, ITEMS[p.kind as usize], 1)?;
                if p.kind == Pack::Ammo {
                    for (key, n) in names.iter().zip(ammo) {
                        if let Text(key) = key {
                            self.give(body, key, n)?;
                        }
                    }
                    for (key, n) in output.stock.items {
                        if stock.items.get(&key) != Some(&n) {
                            self.give(body, &key, n)?;
                        }
                    }
                } else if let Some(rounds) = c.runner_ammo(i) {
                    if let Text(key) = &names[c.range.equipment(i).0 as usize] {
                        self.give(body, key, rounds)?;
                    }
                }
                packs.remove(n);
                self.host.actors[i].purchased = true;
            } else if let Some(n) = guns.iter().position(|p| ai::LOOT + p.serial == id) {
                let Some(rules) = &toss.weapons else { continue };
                let g = &guns[n];
                if !g.contact(
                    world,
                    actor.center,
                    actor.half * 2.,
                    rules.physics[g.kind as usize].radius,
                ) {
                    continue;
                }
                let carried = Weapon::ALL
                    .into_iter()
                    .filter(|w| count(w.item()) > 0)
                    .collect::<Vec<_>>();
                contact.occupied = self
                    .fields
                    .get(body, "selectedWeapon")
                    .is_some_and(Val::truth);
                let Some(pickup) = rules.pickup(g.kind, &carried, contact)? else {
                    continue;
                };
                self.give(body, g.kind.item(), 1)?;
                self.host.actors[i].purchased = pickup.equip;
                guns.remove(n);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn check(live: Live, settings: &crate::settings::Settings, home: V) {
    let floor = || {
        let mut scene = crate::collision::World::empty();
        scene.insert(
            home + V(-120., -100., 0.),
            home + V(120., -100., 0.),
            home + V(0., 160., 0.),
        );
        scene
    };
    let scene = floor();
    let origin = home + V(-48., 0., 0.);
    let player = home + V(110., 0., 0.);
    let pos = origin + V(5., 0., 0.1);
    for kind in [Some(Pack::Energy), Some(Pack::Ammo), None] {
        let mut l = live.clone();
        let mut c = Combat::new(Default::default(), settings.clone());
        assert!(c.range.place(
            &scene,
            &settings.damage,
            origin + V(0., 0., 8.),
            V(0., 0., -1.),
            1
        ));
        for _ in 0..3 {
            c.range.cycle_practice(true);
        }
        c.toggle_return_fire();
        let mut packs = kind
            .map(|k| LooseItem::resting(k, pos))
            .into_iter()
            .collect::<Vec<_>>();
        let mut guns = if kind.is_none() {
            vec![LooseItem::resting(Weapon::Plasma, pos)]
        } else {
            vec![]
        };
        if kind == Some(Pack::Ammo) {
            packs[0].ammo[Weapon::Disc as usize] = 5;
        }
        let mut blocked = floor();
        let at = origin + V(2., 0., 0.);
        blocked.insert(
            at + V(0., -4., -2.),
            at + V(0., 4., -2.),
            at + V(0., 0., 4.),
        );
        l.update_drops(&packs, &guns);
        let mut hidden = l.clone();
        hidden
            .tick(&c, &blocked, player, V::default(), false, 500)
            .unwrap();
        let task = hidden.host.ai.defaults[&PEER]["aipickupitemtask"];
        assert_eq!(hidden.fields.get(task, "taskWeight"), Some(&Num(0.)));
        l.tick(&c, &scene, player, V::default(), false, 500)
            .unwrap();
        l.purchases(&mut c).unwrap();
        if kind == Some(Pack::Ammo) {
            l.give(BODY, "DiscAmmo", 3).unwrap();
        }
        let task = l.host.ai.defaults[&PEER]["aipickupitemtask"];
        for _ in 0..2 {
            l.tick(&c, &scene, player, V::default(), false, 500)
                .unwrap();
        }
        assert_eq!(
            l.goal(0),
            Some((pos, 0.25)),
            "{kind:?} {:?} {:?}",
            l.fields.get(task, "taskWeight"),
            l.fields.get(PEER, "objectiveWeight")
        );
        for _ in 0..240 {
            c.range.follow_goals(|i| l.goal(i));
            c.range.tick(&scene, 0.008);
            l.update_drops(&packs, &guns);
            l.tick(&c, &scene, player, V::default(), false, 8).unwrap();
            l.pickups(&c, &scene, &mut packs, &mut guns).unwrap();
            l.purchases(&mut c).unwrap();
            if packs.is_empty() && guns.is_empty() {
                break;
            }
        }
        assert!(packs.is_empty() && guns.is_empty(), "{kind:?}");
        if kind.is_some() {
            assert_eq!(inventory::pack(&l.fields, BODY), kind);
            if kind == Some(Pack::Ammo) {
                assert_eq!(l.fields.get(BODY, "inv[DiscAmmo]"), Some(&Num(8.)));
            }
        } else {
            assert_eq!(l.fields.get(BODY, "inv[Plasma]"), Some(&Num(1.)));
        }
        l.update_drops(&packs, &guns);
        l.tick(&c, &scene, player, V::default(), false, 500)
            .unwrap();
        assert_eq!(l.fields.get(task, "taskWeight"), Some(&Num(0.)));
    }
}
