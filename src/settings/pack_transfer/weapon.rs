//! Loose weapons share the item creation, movement and pickup host with packs.
use super::*;
use crate::settings::pack::Physics;
use Val::*;
const DATA: u32 = 8;

#[derive(Debug)]
pub(crate) struct Scripts {
    throw: Program,
    collision: Program,
    pub physics: WeaponTable<Physics>,
    names: WeaponTable<String>,
    limits: [WeaponTable<f32>; 3],
    slots: [f32; 3],
    slot: f32,
}
pub(crate) struct Launch {
    pub position: V,
    pub velocity: V,
    pub yaw: f32,
    pub life: f32,
    pub fade: f32,
    pub timeout: bool,
    pub sound: bool,
    pub seed: u32,
}
pub(crate) struct Collected {
    pub equip: bool,
    pub order: Vec<Weapon>,
    pub sound: bool,
    pub messages: Vec<Vec<Val>>,
}

impl Scripts {
    pub fn read(defs: &Definitions, inv: &crate::Inventory) -> Result<Self, String> {
        let mut limits = [[0.; Weapon::ALL.len()]; 3];
        let mut slots = [0.; 3];
        for (i, name) in [
            "LightMaleHumanArmor",
            "MediumMaleHumanArmor",
            "HeavyMaleHumanArmor",
        ]
        .iter()
        .enumerate()
        {
            let d = Data(defs, name);
            slots[i] = d.number("maxWeapons", 0., 32.)? as f32;
            for w in Weapon::ALL {
                let key = format!("max[{}]", w.item());
                if defs.survey.optional_field(name, &key)?.is_some() {
                    limits[i][w as usize] = d.number(&key, 0., 1.)? as f32;
                }
            }
        }
        let classes = [(PLAYER, "Player"), (DROP, "Item")];
        let mut physics = Vec::new();
        let mut names = Vec::new();
        for w in Weapon::ALL {
            let d = Data(defs, w.item());
            names.push(d.text("pickUpName")?.to_owned());
            physics.push(Physics::read(d, inv)?);
        }
        let Some(crate::script::Value::Number(slot)) = defs.globals.get("$weaponslot") else {
            return Err("missing weapon slot".into());
        };
        let blocks = Weapon::ALL.map(|w| (DATA + w as u32, w.item()));
        Ok(Self {
            throw: Program::scene(defs, "ShapeBase::throwItem", &blocks, &classes)?,
            collision: Program::named_scene(
                defs,
                "ItemData::onCollision",
                &blocks,
                &classes,
                &[("Game", GAME, "DefaultGame")],
                &[".oninventory", ".respawn"],
            )?,
            physics: physics.try_into().unwrap(),
            names: names.try_into().unwrap(),
            slots,
            limits,
            slot: *slot as f32,
        })
    }
    pub fn launch(&self, w: Weapon, input: ThrowInput) -> Result<Launch, String> {
        let mut fields = Fields::default();
        fields.put(PLAYER, "client", Object(CLIENT));
        fields.put(DATA + w as u32, "ammoStore", Empty);
        let mut host = Inventory {
            input,
            data: DATA + w as u32,
            weapon: Some(w),
            ..Default::default()
        };
        self.throw.run(
            &mut host,
            &mut fields,
            &[Object(PLAYER), Object(DATA + w as u32)],
        )?;
        let (fade, delay) = host.fade.ok_or("missing weapon fade")?;
        let life = host.delete.ok_or("missing weapon expiry")?;
        if !host.registered
            || host.deleted
            || !(1.0..=600000.).contains(&life)
            || !(1.0..=life).contains(&fade)
            || delay != life - fade
        {
            return Err("invalid weapon throw".into());
        }
        Ok(Launch {
            position: host.position.ok_or("missing weapon transform")?,
            velocity: host.impulse * (1. / self.physics[w as usize].mass),
            yaw: host.yaw.ok_or("missing weapon rotation")?,
            life: life * 0.001,
            fade: fade * 0.001,
            seed: host.input.seed,
            sound: host.throw_sound,
            timeout: host.timeout,
        })
    }
    pub fn pickup(
        &self,
        w: Weapon,
        weapons: &[Weapon],
        contact: Contact,
    ) -> Result<Option<Collected>, String> {
        let mut f = Fields::default();
        let item = w.item();
        f.put(PLAYER, "client", Object(CLIENT));
        f.put(
            PLAYER,
            "weaponCount",
            Num(weapons.iter().filter(|&&w| w != Weapon::Targeter).count() as f32),
        );
        f.put(PLAYER, "weaponSlotCount", Num(weapons.len() as f32));
        for (i, &carried) in weapons.iter().enumerate() {
            f.put(
                PLAYER,
                &format!("weaponSlot[{i}]"),
                Text(carried.item().into()),
            );
            f.put(PLAYER, &format!("inv[{}]", carried.item()), Num(1.));
        }
        f.put(ARMOUR, "className", Text("Armor".into()));
        f.put(ARMOUR, "maxWeapons", Num(self.slots[contact.profile]));
        f.put(
            ARMOUR,
            &format!("max[{item}]"),
            Num(self.limits[contact.profile][w as usize]),
        );
        f.put(DATA + w as u32, "image", Object(IMAGE));
        f.put(DATA + w as u32, "className", Text("Weapon".into()));
        f.put(
            DATA + w as u32,
            "pickupName",
            Text(self.names[w as usize].clone()),
        );
        let mut host = Inventory {
            input: ThrowInput {
                feet: contact.feet,
                ..Default::default()
            },
            contact,
            slot: self.slot,

            weapon: Some(w),
            data: DATA + w as u32,
            ..Default::default()
        };
        self.collision.run(
            &mut host,
            &mut f,
            &[Object(DATA + w as u32), Object(DROP), Object(PLAYER)],
        )?;
        if !host.collected() {
            return Ok(None);
        }
        let n = f
            .get(PLAYER, "weaponSlotCount")
            .ok_or("missing weapon count")?
            .number()?;
        if n != weapons.len() as f32 + 1. || n > Weapon::ALL.len() as f32 {
            return Err("invalid weapon count".into());
        }
        let mut order = Vec::new();
        for i in 0..n as usize {
            let name = f
                .get(PLAYER, &format!("weaponSlot[{i}]"))
                .ok_or("missing weapon slot")?
                .text()?;
            let weapon = Weapon::from_item(&name).ok_or("unknown weapon slot")?;
            if order.contains(&weapon) || !(weapon == w || weapons.contains(&weapon)) {
                return Err("invalid weapon slot".into());
            }
            order.push(weapon);
        }
        Ok(Some(Collected {
            equip: host.equipped,
            order,
            sound: host.play_sound,
            messages: host.messages,
        }))
    }
}
#[test]
#[ignore = "local game"]
fn loose_weapons_run_item_callbacks() {
    let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let rules = s.toss.as_ref().unwrap().weapons.as_ref().unwrap();
    let shot = rules
        .launch(
            Weapon::Disc,
            ThrowInput {
                aim: V(0., 1., 0.),
                size: V(1., 1., 2.),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(shot.position, V(0., 0., 1.));
    assert_eq!(shot.velocity, V(0., 20., 8.));
    assert!(shot.timeout && shot.sound && shot.life > shot.fade);
    let first = rules
        .pickup(Weapon::Disc, &[], Contact::default())
        .unwrap()
        .unwrap();
    assert!(first.equip);
    let full = [
        Weapon::Chain,
        Weapon::Grenade,
        Weapon::Blaster,
        Weapon::Targeter,
    ];
    assert!(rules
        .pickup(Weapon::Disc, &full, Contact::default())
        .unwrap()
        .is_none());
    let carried = [Weapon::Chain, Weapon::Targeter];
    let result = rules
        .pickup(
            Weapon::Disc,
            &carried,
            Contact {
                occupied: true,
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
    assert!(!result.equip);
    assert!(result.sound && !result.messages.is_empty());
    assert_eq!(
        result.order,
        [Weapon::Chain, Weapon::Disc, Weapon::Targeter]
    );
    assert!(rules
        .pickup(Weapon::Disc, &result.order, Contact::default())
        .unwrap()
        .is_none());
}
