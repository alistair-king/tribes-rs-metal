//! ScriptObject tables and category registration from the TR2 bonus modules.
use super::{BTreeMap, Definitions};
use crate::script::{
    lex,
    load::body_end,
    runtime::{Fields, Native, Program, Val},
};
use Val::*;
const MODULES: [&str; 8] = [
    "tr2prefixes",
    "tr2nouns",
    "tr2qualifiers",
    "tr2descriptions",
    "tr2weaponbonuses",
    "tr2bonuscategories",
    "tr2otherbonuses",
    "tr2bonuses",
];
const TABLE: &str = "__bonus_table_";
const BASE: u32 = 50000;
pub(super) fn selected(path: &str) -> bool {
    path.strip_prefix("scripts/")
        .and_then(|s| s.strip_suffix(".cs"))
        .is_some_and(|s| MODULES.contains(&s))
}
pub(super) fn link(
    defs: &mut Definitions,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let mut serial = 0;
    for module in MODULES {
        let path = format!("scripts/{module}.cs");
        let source = files
            .get(&path)
            .ok_or_else(|| format!("missing {path}"))?
            .iter()
            .copied()
            .map(char::from)
            .collect::<String>();
        defs.selected_callbacks(&source, &[])?;
        let tokens = lex(&source)?;
        let mut t = &tokens[..];
        let mut body = vec!["(", ")", "{"];
        let mut flush = |body: &mut Vec<&str>| {
            if body.len() == 3 {
                return;
            }
            body.push("}");
            defs.functions.insert(
                format!("{TABLE}{serial:04}"),
                body.iter().map(|v| v.to_string()).collect(),
            );
            serial += 1;
            body.truncate(3);
        };
        while !t.is_empty() {
            // Keep each top-level initializer within the ordinary callback budget.
            if t[0].starts_with('$') || t[0].eq_ignore_ascii_case("new") {
                let mut end = 0;
                while t.get(end) != Some(&";") {
                    match t.get(end) {
                        Some(&"{") => end += body_end(&t[end..])? + 1,
                        None => return Err(format!("unterminated initializer in {path}")),
                        _ => end += 1,
                    }
                }
                if body.len() + end + 2 > crate::script::function::Function::MAX_TOKENS {
                    flush(&mut body);
                }
                body.extend_from_slice(&t[..=end]);
                t = &t[end + 1..];
            } else if t[0] == "{" {
                t = &t[body_end(t)? + 1..]
            } else {
                t = &t[1..]
            }
        }
        flush(&mut body);
    }
    Ok(())
}
#[derive(Clone, Default)]
pub(super) struct Objects {
    names: BTreeMap<String, u32>,
    classes: BTreeMap<u32, String>,
    initial: Fields,
    next: u32,
}
impl Native for Objects {
    fn lookup(&self, k: &str) -> Result<Val, String> {
        if k.starts_with('$') {
            return Err(format!("unknown bonus global {k}"));
        }
        Ok(self
            .names
            .get(k)
            .copied()
            .map_or_else(|| Text(k.into()), Object))
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match obj {
            Object(id) if self.classes.contains_key(id) => {
                Ok(self.initial.get(*id, key).cloned().unwrap_or(Empty))
            }
            _ => Err(format!("unknown bonus object {obj:?}.{key}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if !class.text()?.eq_ignore_ascii_case("ScriptObject") {
            return Err("expected bonus ScriptObject".into());
        }
        let id = match fields.get("__name") {
            Some(Object(id)) => *id,
            _ => {
                self.next += 1;
                self.next
            }
        };
        let name = |v: &Val| match v {
            Object(id) => self
                .names
                .iter()
                .find(|(_, i)| *i == id)
                .map(|(k, _)| k.clone())
                .ok_or("unknown class name".to_string()),
            _ => v.text(),
        };
        let mut chain = name(fields.get("class").ok_or("missing bonus class")?)?;
        if let Some(parent) = fields.get("superclass") {
            chain.push(' ');
            chain.push_str(&name(parent)?);
        }
        if self.classes.insert(id, chain).is_some() {
            return Err(format!("duplicate bonus object {id}"));
        }
        for (key, v) in fields {
            self.initial.put(id, key, v);
        }
        Ok(Object(id))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "isobject", [Object(id)]) => {
                Ok(Num(u8::from(self.classes.contains_key(id)) as f32))
            }
            _ => Err(format!("unknown bonus operation {id:?}.{name} {args:?}")),
        }
    }
}
pub(super) const BONUS_DATA: u32 = 60000;
impl Objects {
    pub fn global(&self, key: &str) -> Option<Val> {
        self.initial.global_value(key).cloned()
    }
    pub fn declares(&self, id: u32) -> bool {
        self.classes.contains_key(&id)
    }
    pub fn flag_receivers(&self) -> Result<Vec<(&str, u32, &str)>, String> {
        let class = |id| {
            self.classes
                .get(&id)
                .map(String::as_str)
                .ok_or_else(|| format!("missing bonus class {id}"))
        };
        let mut receivers = Vec::new();
        for name in ["flagbonus", "flagbonushistory", "creativitybonus"] {
            let id = *self
                .names
                .get(name)
                .ok_or_else(|| format!("missing {name}"))?;
            receivers.push((name, id, class(id)?));
        }
        let id = self.names["flagbonus"];
        let mut index = 0;
        while let Some(Object(category)) = self.initial.get(id, &format!("category[{index}]")) {
            receivers.push(("", *category, class(*category)?));
            if let Some(Object(table)) = self.initial.get(*category, "data") {
                receivers.push(("", *table, class(*table)?));
            }
            index += 1;
        }
        receivers.push(("", BONUS_DATA, "BonusData"));
        Ok(receivers)
    }
    pub fn initialize(defs: &Definitions) -> Result<Self, String> {
        let mut host = Self {
            next: BASE,
            ..Default::default()
        };
        let mut fields = Fields::default();
        // Reserve named IDs before linking. isObject remains false until new runs.
        let entries = defs
            .functions
            .iter()
            .filter(|(key, _)| key.starts_with(TABLE) || *key == "initializebonuses");
        let mut declarations = Vec::new();
        for (_, body) in entries {
            for (i, w) in body.windows(6).enumerate() {
                if w[0].eq_ignore_ascii_case("new")
                    && w[1].eq_ignore_ascii_case("ScriptObject")
                    && w[2] == "("
                    && w[4] == ")"
                    && w[5] == "{"
                {
                    let key = w[3].to_lowercase();
                    host.next += 1;
                    host.names.insert(key.clone(), host.next);
                    let mut chain = String::new();
                    for field in body[i + 6..].windows(3).take_while(|v| v[0] != "}") {
                        if field[1] == "="
                            && matches!(field[0].to_lowercase().as_str(), "class" | "superclass")
                        {
                            if !chain.is_empty() {
                                chain.push(' ');
                            }
                            chain.push_str(&field[2]);
                        }
                    }
                    declarations.push((key, host.next, chain));
                }
            }
        }
        let named = declarations
            .iter()
            .map(|(k, id, c)| (k.as_str(), *id, c.as_str()))
            .collect::<Vec<_>>();
        for key in defs.functions.keys().filter(|k| k.starts_with(TABLE)) {
            Program::load(defs, key)?
                .run(&mut host, &mut fields, &[])
                .map_err(|e| format!("{key} {e}"))?;
        }
        Program::objects(defs, "initializeBonuses", &named)?.run(&mut host, &mut fields, &[])?;
        fields.bind_objects(&host.initial);
        host.initial = fields;
        Ok(host)
    }
}
#[test]
#[ignore = "requires the local base game installer"]
fn tr2_bonus_tables() {
    let mut files = super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
    let defs = super::load(&files).unwrap();
    let host = Objects::initialize(&defs).unwrap();
    let flag = host.names["flagbonus"];
    for (i, name) in ["prefix", "noun", "qualifier", "description"]
        .iter()
        .enumerate()
    {
        let category = host.names[*name];
        assert_eq!(
            host.initial.get(flag, &format!("category[{i}]")),
            Some(&Object(category))
        );
        assert_eq!(
            host.initial.get(category, "data"),
            host.initial.global_value(&format!("${name}list"))
        );
    }
    assert_eq!(host.initial.get(flag, "numcategories"), Some(&Num(4.)));
    assert_eq!(
        host.initial
            .get(host.names["noun"], "passerspeedthreshold[2]"),
        Some(&Num(57.))
    );
    let text = files.get_mut("scripts/tr2bonuscategories.cs").unwrap();
    let field = b"passerSpeedThreshold[2] = 57";
    let i = text.windows(field.len()).position(|s| s == field).unwrap();
    text[i + field.len() - 1] = b'9';
    let defs = super::load(&files).unwrap();
    let scene = super::mission::Scene::read(&files["missions/treasureisland.mis"], 1).unwrap();
    let (h, _) = super::spawn::run(&defs, 1, 5000, None, false, None, Some(scene)).unwrap();
    let changed = h.scene.as_ref().unwrap().bonuses.as_ref().unwrap();
    assert_eq!(
        changed
            .initial
            .get(changed.names["noun"], "passerspeedthreshold[2]"),
        Some(&Num(59.))
    );
}
