//! Named SimSets created by AIInit and populated by the mission callbacks.
use super::*;
use std::collections::BTreeMap;

pub(super) const MISSION: u32 = 32;
pub(super) const ITEM_DATA: u32 = 33;
const FIRST_SET: u32 = 50_000;
#[derive(Default, Clone)]
pub(super) struct Sets {
    names: BTreeMap<String, u32>,
    members: BTreeMap<u32, Vec<u32>>,
    next: u32,
}

impl Sets {
    pub fn bind(&mut self, name: &str, id: u32) -> Result<Val, String> {
        let key = name.to_ascii_lowercase();
        if self.names.contains_key(&key) {
            return Err(format!("duplicate Hunters group {name}"));
        }
        self.names.insert(key, id);
        Ok(Object(id))
    }
    pub fn create(&mut self, name: &str) -> Result<Val, String> {
        let key = name.to_ascii_lowercase();
        if self.names.contains_key(&key) {
            return Err(format!("duplicate AI set {name}"));
        }
        let id = FIRST_SET + self.next;
        if id >= FIRST_ITEM {
            return Err("too many Hunters AI sets".into());
        }
        self.next += 1;
        self.names.insert(key, id);
        self.members.insert(id, Vec::new());
        Ok(Object(id))
    }

    pub fn lookup(&self, name: &str) -> Val {
        if name.eq_ignore_ascii_case("MissionGroup") {
            return Object(MISSION);
        }
        self.names
            .get(&name.to_ascii_lowercase())
            .copied()
            .map_or(Num(-1.), Object)
    }

    pub fn call(&mut self, id: u32, method: &str, args: &[Val]) -> Option<Result<Val, String>> {
        let set = self.members.get_mut(&id)?;
        if method == "delete" && args.is_empty() {
            self.members.remove(&id);
            self.names.retain(|_, v| *v != id);
            Some(Ok(Empty))
        } else {
            Some(crate::script::runtime::sim_set(set, id, method, args))
        }
    }
    pub fn replace_mines(&mut self, mines: &[u32]) {
        if let Some(id) = self.names.get("aideployedmineset") {
            let list = self.members.get_mut(id).unwrap();
            list.clear();
            list.extend_from_slice(mines);
        }
    }
}

#[test]
#[ignore = "local installer"]
fn hunters_scripted_membership() -> Result<(), String> {
    let mut inv = Inventory::load(Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let script = inv.resources.get_mut("scripts/ai.cs").unwrap();
    *script = String::from_utf8_lossy(script)
        .replace(
            "$AIInvStationSet.add(%object);",
            "$AIWeaponSet.add(%object);",
        )
        .into_bytes();
    let (_, _, live) = inv.hunters("escalade").map_err(|e| e.to_string())?;
    let game = &live.game;
    let list = |name: &str| {
        let Object(id) = game.fields.global_value(name).unwrap() else {
            panic!("missing {name}")
        };
        &game.world.sets.members[id]
    };
    assert!(list("$AIInvStationSet").is_empty());
    assert_eq!(list("$AIWeaponSet").len(), 9);
    assert!(list("$AIWeaponSet")
        .iter()
        .all(|id| game.world.pads.contains(*id)));
    assert_eq!(list("$AIItemSet").len(), game.world.pickups.hidden.len());
    Ok(())
}
