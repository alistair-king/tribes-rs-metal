//! Stage the item requests emitted by the supplied TR2 spawn and role callbacks.
use super::{BTreeMap, Definitions};
use crate::script::runtime::{Fields, Native, Program, Val};
use Val::*;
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
    defs.selected_callbacks(&roles, &["TR2Game::equipRoleWeapons"])?;
    defs.table_assignments(&roles, "__tr2roles", |k| {
        k.to_ascii_lowercase().starts_with("$tr2::role") || k.eq_ignore_ascii_case("$tr2::numRoles")
    })?;
    defs.hud_table(&source("scripts/hud.cs")?, "Inventory", "__tr2inventory")
}

#[derive(Default)]
pub(super) struct Inventory {
    pub items: BTreeMap<String, u32>,
    pub mounted: Option<String>,
    hud: Vec<(String, Vec<Val>)>,
    now: u32,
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
            (Object(IMAGE), "item") => Ok(self.mounted.clone().map_or(Empty, Text)),
            (Object(CLIENT), "respawntimer" | "extraroleitems") => Ok(Empty),
            _ => Err(format!("unknown spawn field {obj:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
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

pub(super) fn issue_role(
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
}
