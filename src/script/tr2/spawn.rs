//! Stage the item requests emitted by the supplied TR2 spawn and role callbacks.
use super::V;
use super::{BTreeMap, Definitions};
use crate::script::runtime::{Fields, Native, Program, Val};
use Val::*;
const ARMOUR: u32 = 5;
const GAME: u32 = 1;
const PLAYER: u32 = 2;
const CLIENT: u32 = 3;
const IMAGE: u32 = 4;

pub(super) fn link(
    defs: &mut Definitions,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let source = |path: &str| {
        files
            .get(path)
            .map(|bytes| bytes.iter().copied().map(char::from).collect::<String>())
            .ok_or_else(|| format!("missing {path}"))
    };
    defs.selected_callbacks(
        &source("scripts/tr2game.cs")?,
        &[
            "TR2Game::playerSpawned",
            "TR2Game::equip",
            "TR2Game::restockRememberedAmmo",
        ],
    )?;
    let roles = source("scripts/tr2roles.cs")?;
    defs.selected_callbacks(
        &roles,
        &[
            "TR2Game::equipRoleWeapons",
            "TR2Game::updateRoles",
            "TR2Game::trySetRole",
            "TR2Game::initRole",
            "TR2Game::resetPlayerRoles",
            "TR2Game::releaseRole",
        ],
    )?;
    defs.table_assignments(&source("scripts/tr2game.cs")?, "__tr2timing", |k| {
        k.eq_ignore_ascii_case("$TR2::datablockRoleChangeDelay")
    })?;
    defs.table_assignments(&roles, "__tr2roles", |k| {
        k.to_ascii_lowercase().starts_with("$tr2::role") || k.eq_ignore_ascii_case("$tr2::numRoles")
    })?;
    defs.hud_table(&source("scripts/hud.cs")?, "Inventory", "__tr2inventory")
}

#[derive(Clone, Default)]
pub(super) struct Inventory {
    pub items: BTreeMap<String, u32>,
    pub mounted: Option<String>,
    hud: Vec<(String, Vec<Val>)>,
    now: u32,
    position: V,
    armour: String,
    profiles: BTreeMap<String, (f32, f32)>,
    damage: f32,
    energy: f32,
    invincible: bool,
}
impl Native for Inventory {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        if !key.starts_with(['$', '%']) {
            Ok(Text(key.into()))
        } else {
            Err(format!("unbound TR2 equipment symbol {key}"))
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Object(ARMOUR), "maxdamage") => Ok(Num(self.profiles[&self.armour].0)),
            (Object(ARMOUR), "maxenergy") => Ok(Num(self.profiles[&self.armour].1)),
            (Object(CLIENT), k) if k.starts_with("rolechangeticks[") || k == "currentrole" => {
                Ok(Empty)
            }
            (Object(PLAYER), "delayrolechangetime") => Ok(Empty),
            (Object(IMAGE), "item") => Ok(self.mounted.clone().map_or(Empty, Text)),
            (Object(CLIENT), "respawntimer" | "extraroleitems") => Ok(Empty),
            _ => Err(format!("unknown spawn field {obj:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "clientgroup.getcount", []) => return Ok(Num(1.)),
            (None, "clientgroup.getobject", [Num(0.)]) => return Ok(Object(CLIENT)),
            (None, "isobject", [Object(PLAYER)]) => return Ok(Num(1.)),
            (Some(PLAYER), "getposition", []) => return Ok(Vector(self.position)),
            (Some(PLAYER), "setinvincible", [flag]) => self.invincible = flag.truth(),
            (Some(PLAYER), "getdatablock", []) => return Ok(Object(ARMOUR)),
            (Some(ARMOUR), "getname", []) => return Ok(Text(self.armour.clone())),
            (Some(PLAYER), "setdatablock", [Text(name)])
                if self.profiles.contains_key(&name.to_ascii_lowercase()) =>
            {
                self.armour = name.to_ascii_lowercase()
            }
            (Some(PLAYER), "getdamagepercent", []) => {
                return Ok(Num(self.damage / self.profiles[&self.armour].0))
            }
            (Some(PLAYER), "getenergypercent", []) => {
                return Ok(Num(self.energy / self.profiles[&self.armour].1))
            }
            (Some(PLAYER), "setdamagelevel", [Num(n)]) if n.is_finite() => self.damage = *n,
            (Some(PLAYER), "setenergylevel", [Num(n)]) if n.is_finite() => self.energy = *n,
            (Some(CLIENT), "play3d", _) | (None, "messageclient", [Object(CLIENT), ..]) => {
                self.hud.push((name.into(), args.to_vec()))
            }
            (None, "getsimtime", []) => return Ok(Num(self.now as f32)),
            (
                Some(CLIENT),
                "setinventoryhuditem" | "clearbackpackicon" | "setweaponshuditem",
                _,
            ) => self.hud.push((name.into(), args.to_vec())),
            (Some(PLAYER), "setinventory", [Text(item), Num(n)])
                if n.fract() == 0. && (0. ..=65535.).contains(n) =>
            {
                self.items.insert(item.to_ascii_lowercase(), *n as u32);
            }
            (Some(PLAYER), "use", [Text(item)])
                if self
                    .items
                    .get(&item.to_ascii_lowercase())
                    .is_some_and(|n| *n > 0) =>
            {
                self.mounted = Some(item.to_ascii_lowercase())
            }
            (Some(PLAYER), "getmountedimage", [_]) => {
                return Ok(if self.mounted.is_some() {
                    Object(IMAGE)
                } else {
                    Empty
                })
            }
            _ => {
                return Err(format!(
                    "unsupported spawn operation {id:?}.{name} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}
type Remembered<'a> = (&'a str, &'a [(&'a str, u32)]);
pub(super) fn run(
    defs: &Definitions,
    team: u8,
    now: u32,
    remembered: Option<Remembered<'_>>,
) -> Result<(Inventory, Fields), String> {
    let mut fields = Fields::default();
    let mut host = Inventory {
        now,
        ..Default::default()
    };
    for entry in ["__tr2roles", "__tr2inventory"] {
        Program::load(defs, entry)?.run(&mut host, &mut fields, &[])?;
    }
    fields.put(PLAYER, "client", Object(CLIENT));
    fields.put(PLAYER, "team", Num(team.into()));
    fields.put(CLIENT, "team", Num(team.into()));
    fields.put(CLIENT, "player", Object(PLAYER));
    fields.put(
        CLIENT,
        "restockAmmo",
        Num(remembered.is_none() as u8 as f32),
    );
    if let Some((role, items)) = remembered {
        fields.put(CLIENT, "currentRole", Text(role.into()));
        for (name, n) in items {
            fields.put(CLIENT, name, Num(*n as f32));
        }
    }
    Program::objects(
        defs,
        "TR2Game::playerSpawned",
        &[("Game", GAME, "TR2Game DefaultGame")],
    )?
    .run(&mut host, &mut fields, &[Object(GAME), Object(PLAYER)])?;
    Ok((host, fields))
}

#[cfg(test)]
fn issue_role(
    defs: &Definitions,
    host: &mut Inventory,
    fields: &mut Fields,
    role: &str,
) -> Result<(), String> {
    fields.put(CLIENT, "currentRole", Text(role.into()));
    Program::objects(
        defs,
        "TR2Game::equipRoleWeapons",
        &[("Game", GAME, "TR2Game")],
    )?
    .run(host, fields, &[Object(GAME), Object(CLIENT)])?;
    Ok(())
}
pub(super) struct Roles(Program);
impl Roles {
    pub fn read(
        defs: &Definitions,
        host: &mut Inventory,
        fields: &mut Fields,
        team: u8,
    ) -> Result<Self, String> {
        Program::load(defs, "__tr2timing")?.run(host, fields, &[])?;
        Program::objects(
            defs,
            "TR2Game::resetPlayerRoles",
            &[("Game", GAME, "TR2Game DefaultGame")],
        )?
        .run(host, fields, &[Object(GAME)])?;
        for (name, blocks) in &defs.survey.blocks {
            if !name.starts_with("tr2") || !blocks[0].class.eq_ignore_ascii_case("PlayerData") {
                continue;
            }
            let read = |key| match defs.survey.field(name, key)? {
                crate::script::Value::Number(n) if *n > 0. && n.is_finite() => Ok(*n as f32),
                _ => Err(format!("invalid {name}.{key}")),
            };
            host.profiles
                .insert(name.clone(), (read("maxDamage")?, read("maxEnergy")?));
        }
        // Single-client diagnostic starts with a light suit at full energy.
        host.armour = "tr2lightmalehumanarmor".into();
        host.energy = host
            .profiles
            .get(&host.armour)
            .ok_or("missing TR2 starting armour")?
            .1;
        fields.put(CLIENT, "sex", Text("male".into()));
        fields.global(&format!("$teamGoalPosition[{team}]"), Vector(V::default()));
        Ok(Self(Program::objects(
            defs,
            "TR2Game::updateRoles",
            &[("Game", GAME, "TR2Game DefaultGame")],
        )?))
    }
    pub fn update(
        &self,
        host: &mut Inventory,
        fields: &mut Fields,
        position: V,
        now: u32,
    ) -> Result<(), String> {
        let mut staged = host.clone();
        let mut state = fields.clone();
        staged.position = position;
        staged.now = now;
        self.0.run(&mut staged, &mut state, &[Object(GAME)])?;
        *host = staged;
        *fields = state;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_unissued_weapon_cannot_be_mounted() {
        let mut host = Inventory::default();
        let weapon = Text("Example".into());
        assert!(host
            .call(Some(PLAYER), "use", std::slice::from_ref(&weapon))
            .is_err());
        host.call(Some(PLAYER), "setinventory", &[weapon.clone(), Num(1.)])
            .unwrap();
        host.call(Some(PLAYER), "use", &[weapon]).unwrap();
        assert_eq!(host.mounted.as_deref(), Some("example"));
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn tr2_equipment_and_role_changes() {
        let mut files = super::super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
        let defs = super::super::load(&files).unwrap();
        for (team, laser) in [(1, "tr2goldtargetinglaser"), (2, "tr2silvertargetinglaser")] {
            let (host, fields) = run(&defs, team, 7321, None).unwrap();
            assert_eq!(host.items[laser], 1);
            assert_eq!(host.items["tr2discammo"], 15);
            assert_eq!(host.mounted.as_deref(), Some("tr2disc"));
            assert_eq!(fields.get(CLIENT, "spawnTime"), Some(&Num(7321.)));
            assert_eq!(fields.get(PLAYER, "weaponCount"), Some(&Num(3.)));
            assert!(host.hud.iter().any(|(n, _)| n == "setinventoryhuditem"));
        }
        let remembered = [
            ("lastChaingunAmmo", 18),
            ("lastDiscAmmo", 7),
            ("lastGrenadeLauncherAmmo", 2),
            ("lastGrenades", 3),
            ("lastBeacons", 1),
        ];
        let spawn = |d: &Definitions| run(d, 1, 5000, Some(("Goalie", &remembered))).unwrap();
        let (mut host, mut fields) = spawn(&defs);
        assert_eq!(host.items["tr2discammo"], 7);
        assert_eq!(host.items["tr2grenade"], 3);
        assert_eq!(host.items["tr2mortarammo"], 99);
        host.mounted = Some("tr2mortar".into());
        for (name, lance) in [("Defense", 1), ("Offense", 0)] {
            issue_role(&defs, &mut host, &mut fields, name).unwrap();
            assert_eq!(host.mounted.as_deref(), Some("tr2disc"));
            assert_eq!(host.items["tr2mortar"], 0);
            assert_eq!(host.items["tr2shocklance"], lance);
        }
        let text = files.get_mut("scripts/tr2roles.cs").unwrap();
        let key = b"roleExtraItemCount[Goalie2] = 99";
        let i = text.windows(key.len()).position(|v| v == key).unwrap();
        text[i + key.len() - 1] = b'4';
        let edited = super::super::load(&files).unwrap();
        assert_eq!(spawn(&edited).0.items["tr2mortarammo"], 94);
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn tr2_role_distance_delay_capacity_and_armour_ratios() {
        let mut files = super::super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
        let scenario = |defs: &Definitions| {
            let (mut h, mut f) = run(defs, 1, 5000, None).unwrap();
            let roles = Roles::read(defs, &mut h, &mut f, 1).unwrap();
            h.energy *= 0.5;
            h.damage = h.profiles[&h.armour].0 * 0.25;
            h.invincible = true;
            f.put(PLAYER, "delayRoleChangeTime", Num(5000.));
            roles.update(&mut h, &mut f, V(70., 0., 0.), 5400).unwrap();
            assert!(h.invincible);
            roles.update(&mut h, &mut f, V(70., 0., 0.), 5401).unwrap();
            assert!(!h.invincible);
            assert!(h.hud.iter().any(|(n, _)| n == "play3d"));
            (roles, h, f)
        };
        let defs = super::super::load(&files).unwrap();
        let (roles, mut h, mut f) = scenario(&defs);
        assert_eq!(h.armour, "tr2heavymalehumanarmor");
        assert_eq!((h.damage, h.energy), (1.5, 60.));
        assert_eq!(h.items["tr2mortarammo"], 99);
        for (distance, suit) in [(71., "medium"), (350., "medium"), (351., "light")] {
            roles
                .update(&mut h, &mut f, V(distance, 0., 0.), 6000)
                .unwrap();
            assert_eq!(h.armour, format!("tr2{suit}malehumanarmor"));
            let (max, capacity) = h.profiles[&h.armour];
            assert!((h.damage / max - 0.25).abs() < 1e-5);
            assert!((h.energy / capacity - 0.5).abs() < 1e-5);
        }
        assert_eq!(f.global_value("$numPlayers[goalie1]"), Some(&Num(0.)));
        f.global("$numPlayers[goalie1]", Num(1.));
        roles.update(&mut h, &mut f, V::default(), 7000).unwrap();
        assert_eq!(h.armour, "tr2mediummalehumanarmor");
        let bytes = files.get_mut("scripts/tr2roles.cs").unwrap();
        let key = b"roleDistanceFromGoal[Goalie] = 70";
        let i = bytes.windows(key.len()).position(|v| v == key).unwrap();
        bytes[i + key.len() - 2] = b'6';
        let (_, changed, _) = scenario(&super::super::load(&files).unwrap());
        assert_eq!(changed.armour, "tr2mediummalehumanarmor");
    }
}
