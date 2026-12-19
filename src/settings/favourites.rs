//! Read literal client defaults separately from the server exec chain.
use super::{Armour, Data, Definitions, Tuning, Weapon};
use crate::script::lex;
use std::collections::BTreeMap;

pub(super) const CLIENT: [&str; 2] = ["scripts/clientdefaults.cs", "scripts/inventoryhud.cs"];

#[derive(Clone, Debug)]
pub struct Loadout {
    pub name: String,
    pub class: String,
    pub ammo: [u32; 4],
    pub allows_repair: bool,
    pub(crate) allows_jammer: bool,
    pub(crate) allows_cloak: bool,
    pub(crate) packed_limit: [u32; 4],
    pub(crate) energy_rate: f32,
    pub base_ammo: [u32; 4],
    pub pack: Option<super::Pack>,
    pub pack_name: String,
    pub(crate) pack_file: String,
    pub omitted: String,
    pub(crate) armour: Armour,
    pub(crate) profile: usize,
    pub(crate) first: Weapon,
}

fn literal(s: &str) -> Result<&str, String> {
    s.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .filter(|s| !s.contains('\0'))
        .ok_or_else(|| "invalid inventory string".into())
}

pub(super) fn read(
    defs: &Definitions,
    files: &BTreeMap<String, Vec<u8>>,
    base: &Tuning,
) -> Result<Vec<Loadout>, String> {
    let source = |name: &str| {
        files
            .get(name)
            .map(|v| v.iter().copied().map(char::from).collect::<String>())
            .ok_or_else(|| format!("missing {name}"))
    };
    let defaults = source(CLIENT[0])?;
    let inventory = source(CLIENT[1])?;
    let mut prefs = BTreeMap::new();
    for row in lex(&defaults)?.windows(4) {
        let key = row[0].to_ascii_lowercase();
        if key.starts_with("$pref::fav")
            && row[1] == "="
            && row[3] == ";"
            && row[2].starts_with('"')
        {
            prefs.insert(key, literal(row[2])?);
        }
    }
    let supply = super::ammo::Supply::read(defs, &inventory)?;
    let mut names = BTreeMap::new();
    for row in lex(&inventory)?.windows(7) {
        if row[0].eq_ignore_ascii_case("$NameToInv")
            && row[1] == "["
            && row[3] == "]"
            && row[4] == "="
            && row[6] == ";"
            && row[2].starts_with('"')
            && row[5].starts_with('"')
        {
            names.insert(
                literal(row[2])?.to_lowercase(),
                literal(row[5])?.to_lowercase(),
            );
        }
    }
    let mut practice_limit = [0; 4];
    for (i, image) in [
        "DiscImage",
        "ChaingunImage",
        "GrenadeLauncherImage",
        "MortarImage",
    ]
    .iter()
    .enumerate()
    {
        practice_limit[i] =
            supply.capacity(Data(defs, image).symbol("ammo")?, base.guns[i].ammo)?;
    }
    let mut result = vec![Loadout {
        allows_repair: true,
        allows_jammer: Data(defs, "LightMaleHumanArmor").flag("max[SensorJammerPack]")? == 1,
        allows_cloak: Data(defs, "LightMaleHumanArmor").number("max[CloakingPack]", 0., 1.)? == 1.,
        packed_limit: practice_limit,
        energy_rate: super::energy::mounted_rate(defs, base.armour.recharge)?,

        name: "Practice".into(),
        class: "Scout".into(),
        base_ammo: base.guns.map(|g| g.ammo),
        ammo: base.guns.map(|g| g.ammo),
        armour: base.armour,
        profile: 0,
        first: Weapon::Disc,
        pack: None,
        pack_name: String::new(),
        pack_file: String::new(),
        omitted: String::new(),
    }];
    let lookup = |label: &str| {
        names
            .get(&label.to_lowercase())
            .map(String::as_str)
            .ok_or_else(|| format!("unknown inventory entry {label}"))
    };
    let count = prefs
        .keys()
        .filter(|key| {
            key.strip_prefix("$pref::favorite")
                .is_some_and(|s| s.parse::<usize>().is_ok())
        })
        .count();
    // The input byte reserves zero for no change and one for Practice.
    if !(1..=253).contains(&count) {
        return Err(format!("invalid favourite count {count}"));
    }
    for index in 0..count {
        let name = prefs
            .get(&format!("$pref::favnames{index}"))
            .ok_or("missing favourite title")?;
        let fields = prefs
            .get(&format!("$pref::favorite{index}"))
            .ok_or("missing favourite")?
            .split("\\t")
            .collect::<Vec<_>>();
        let (pairs, rest) = fields.as_chunks::<2>();
        let Some([key, class]) = pairs.first() else {
            return Err("empty favourite".into());
        };
        if !rest.is_empty() || !key.eq_ignore_ascii_case("armor") {
            return Err(format!("invalid favourite {name}"));
        }
        let kind = lookup(class)?;
        let profile = match kind {
            "light" => 0,
            "medium" => 1,
            "heavy" => 2,
            _ => return Err("unknown favourite armour".into()),
        };
        let block = format!("{kind}malehumanarmor");
        let data = Data(defs, &block);
        let armour = Armour::read(&data)?;
        // Packs often follow the weapons in the favourite.
        let mut packs = pairs.iter().filter(|p| p[0].eq_ignore_ascii_case("pack"));
        let item = packs.next().map(|p| lookup(p[1])).transpose()?;
        let pack = match item {
            Some("inventorydeployable") => Some(super::Pack::Inventory),
            Some("ammopack") => Some(super::Pack::Ammo),
            Some("energypack") => Some(super::Pack::Energy),
            Some("pulsesensordeployable") => Some(super::Pack::Pulse),
            Some("motionsensordeployable") => Some(super::Pack::Motion),
            Some("sensorjammerpack") => Some(super::Pack::Jammer),
            Some("cloakingpack") => Some(super::Pack::Cloak),
            Some("shieldpack") => Some(super::Pack::Shield),
            _ => None,
        };
        if packs.next().is_some()
            || (pack.is_some() && data.number(&format!("max[{}]", item.unwrap()), 0., 1.)? != 1.)
        {
            return Err(format!("invalid pack for {name}"));
        }
        let mut pack_name = String::new();
        let mut pack_file = String::new();
        let mut packed_limit = [0; 4];
        let mut base_ammo = [0; 4];
        let mut ammo = [0; 4];
        let mut first = None;
        let mut omitted = Vec::new();
        for &[category, label] in &pairs[1..] {
            if category.eq_ignore_ascii_case("pack") {
                let item = lookup(label)?;
                pack_file = pack_shape(defs, item)?;
                pack_name = label.to_owned();
                continue;
            }
            if !category.eq_ignore_ascii_case("weapon") {
                continue;
            }
            let item = lookup(label)?;
            let weapon = match item {
                "disc" => Weapon::Disc,
                "chaingun" => Weapon::Chain,
                "grenadelauncher" => Weapon::Grenade,
                "mortar" => Weapon::Mortar,
                _ => {
                    omitted.push(label);
                    continue;
                }
            };
            let image = format!("{item}image");
            let resource = Data(defs, &image).symbol("ammo")?;
            let limit = data.number(&format!("max[{resource}]"), 1., 65535.)?;
            if limit.fract() != 0. {
                return Err("fractional inventory capacity".into());
            }
            packed_limit[weapon as usize] = supply.capacity(resource, limit as u32)?;
            base_ammo[weapon as usize] = limit as u32;
            ammo[weapon as usize] = if pack == Some(super::Pack::Ammo) {
                supply.refill(resource, limit as u32)?
            } else {
                limit as u32
            };
            first.get_or_insert(weapon);
        }
        result.push(Loadout {
            name: name.to_string(),
            class: class.to_string(),
            armour,
            profile,
            first: first.ok_or("no supported weapons")?,
            ammo,
            allows_jammer: data.flag("max[SensorJammerPack]")? == 1,
            allows_cloak: profile == 0 && data.number("max[CloakingPack]", 0., 1.)? == 1.,
            allows_repair: data.number("max[RepairPack]", 0., 1.)? == 1.,
            packed_limit,
            energy_rate: super::energy::mounted_rate(defs, armour.recharge)?,
            base_ammo,
            pack,
            pack_name,
            pack_file,
            omitted: omitted.join(" · "),
        });
    }
    // No stock favourite carries a motion sensor. Leave the original order intact.
    let mut sensor = result[0].clone();
    sensor.name = "MOTION SENSOR".into();
    sensor.pack_name = "Motion Sensor Pack".into();
    let item = lookup(&sensor.pack_name)?;
    sensor.pack_file = pack_shape(defs, item)?;
    sensor.pack = Some(super::Pack::Motion);
    result.push(sensor);
    Ok(result)
}

pub(super) fn pack_shape(defs: &Definitions, item: &str) -> Result<String, String> {
    let data = Data(defs, item);
    let image = data.text("image").or_else(|_| data.symbol("image"))?;
    let model = Data(defs, image);
    model.number("mountPoint", 1., 1.)?;
    if model.text("offset")?.split_whitespace().ne(["0", "0", "0"]) {
        return Err(format!("unsupported pack offset on {image}"));
    }
    Ok(model.text("shapeFile")?.to_lowercase())
}

// buyDeployableFavorites equips the selected weapons on the existing armour.
// Prepare each combination once so the station and loose packs use the same caps.
pub(super) fn field_orders(
    defs: &Definitions,
    files: &BTreeMap<String, Vec<u8>>,
    kits: &[Loadout],
) -> Result<[Vec<Loadout>; 3], String> {
    let source = files[CLIENT[1]]
        .iter()
        .copied()
        .map(char::from)
        .collect::<String>();
    let inventory = source.to_ascii_lowercase();
    if !lex(&inventory)?.windows(9).any(|w| {
        w == [
            "$invbanlist",
            "[",
            "deployinv",
            ",",
            "\"inventorydeployable\"",
            "]",
            "=",
            "1",
            ";",
        ]
    }) {
        return Err("unsupported deployed inventory ban list".into());
    }
    let supply = super::ammo::Supply::read(defs, &source)?;
    let mut orders = [kits.to_vec(), kits.to_vec(), kits.to_vec()];
    for (profile, block) in [
        "LightMaleHumanArmor",
        "MediumMaleHumanArmor",
        "HeavyMaleHumanArmor",
    ]
    .into_iter()
    .enumerate()
    {
        let data = Data(defs, block);
        let current = kits
            .iter()
            .find(|k| k.profile == profile)
            .ok_or("missing armour")?;
        for kit in &mut orders[profile] {
            kit.profile = profile;
            kit.armour = current.armour;
            kit.class.clone_from(&current.class);
            kit.energy_rate = current.energy_rate;
            kit.allows_jammer = current.allows_jammer;
            kit.allows_repair = current.allows_repair;
            kit.allows_cloak = current.allows_cloak;
            if let Some(pack) = kit.pack {
                use super::Pack::*;
                let item = match pack {
                    Ammo => "AmmoPack",
                    Energy => "EnergyPack",
                    Shield => "ShieldPack",
                    Cloak => "CloakingPack",
                    Repair => "RepairPack",
                    Jammer => "SensorJammerPack",
                    Motion => "MotionSensorDeployable",
                    Pulse => "PulseSensorDeployable",
                    Inventory => "InventoryDeployable",
                };
                if data.number(&format!("max[{item}]"), 0., 1.)? == 0. {
                    kit.pack = None;
                }
            }
            for (i, image) in [
                "DiscImage",
                "ChaingunImage",
                "GrenadeLauncherImage",
                "MortarImage",
            ]
            .into_iter()
            .enumerate()
            {
                if kit.ammo[i] == 0 {
                    continue;
                }
                let resource = Data(defs, image).symbol("ammo")?;
                let limit = data.number(&format!("max[{resource}]"), 0., 65535.)? as u32;
                kit.base_ammo[i] = limit;
                kit.packed_limit[i] = if limit == 0 {
                    0
                } else {
                    supply.capacity(resource, limit)?
                };
                kit.ammo[i] = if limit > 0 && kit.pack == Some(super::Pack::Ammo) {
                    supply.refill(resource, limit)?
                } else {
                    limit
                };
            }
            if kit.ammo[kit.first as usize] == 0 {
                kit.first = [Weapon::Disc, Weapon::Chain, Weapon::Grenade, Weapon::Mortar]
                    .into_iter()
                    .find(|&w| kit.ammo[w as usize] > 0)
                    .ok_or("no compatible weapons")?;
            }
        }
    }
    Ok(orders)
}
