//! Load the offline subset in script order. No access to the filesystem,
//! native functions, packages or game modes from TorqueScript.
use super::{block, evaluate, lex, Survey, Value};
use std::collections::BTreeMap;

const SERVER: &str = "scripts/server.cs";
const FILES: [&str; 28] = [
    SERVER,
    "scripts/damagetypes.cs",
    "scripts/player.cs",
    "scripts/weapons.cs",
    "scripts/weapons/chaingun.cs",
    "scripts/weapons/disc.cs",
    "scripts/weapons/grenadelauncher.cs",
    "scripts/projectiles.cs",
    "scripts/light_male.cs",
    "scripts/medium_male.cs",
    "scripts/heavy_male.cs",
    "scripts/weapons/mortar.cs",
    "scripts/weapons/blaster.cs",
    "scripts/serveraudio.cs",
    "scripts/environmentals.cs",
    "scripts/weather.cs",
    "scripts/power.cs",
    "scripts/staticshape.cs",
    "scripts/pack.cs",
    "scripts/packs/repairpack.cs",
    "scripts/station.cs",
    "scripts/packs/energypack.cs",
    "scripts/packs/ammopack.cs",
    "scripts/packs/cloakingpack.cs",
    "scripts/packs/shieldpack.cs",
    "scripts/packs/satchelcharge.cs",
    "scripts/packs/sensorjammerpack.cs",
    "scripts/deployables.cs",
];

#[derive(Default)]
pub struct Definitions {
    pub survey: Survey,
    pub globals: BTreeMap<String, Value>,
    pub order: Vec<String>,
    pub(crate) functions: BTreeMap<String, Vec<String>>,
}

fn body_end(t: &[&str]) -> Result<usize, String> {
    let mut depth = 0;
    for (i, &s) in t.iter().enumerate() {
        match s {
            "{" => depth += 1,
            "}" => {
                depth -= 1;
                if depth == 0 {
                    return Ok(i);
                }
            }
            _ => {}
        }
    }
    Err("unterminated script body".into())
}

impl Definitions {
    pub(crate) fn selected(path: &str) -> bool {
        FILES.contains(&path)
    }
    pub fn load(files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let mut defs = Self::default();
        defs.visit(SERVER, files)?;
        // CreateServer's direct exec statements load the base definitions after
        // server.cs initializes globals. Do not run unrelated server commands.
        let server = &files[SERVER];
        let text: String = server.iter().copied().map(char::from).collect();
        let t = lex(&text)?;
        let start = t
            .windows(2)
            .position(|w| {
                w[0].eq_ignore_ascii_case("function") && w[1].eq_ignore_ascii_case("CreateServer")
            })
            .ok_or("missing CreateServer")?;
        let brace = t[start..]
            .iter()
            .position(|s| *s == "{")
            .ok_or("missing CreateServer body")?
            + start;
        let end = brace + body_end(&t[brace..])?;
        defs.statements(SERVER, &t[brace + 1..end], files, true)?;
        for file in FILES {
            if !defs.order.iter().any(|f| f == file) {
                return Err(format!("missing base exec for {file}"));
            }
        }
        Ok(defs)
    }
    fn visit(&mut self, path: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        if self.order.iter().any(|s| s == path) {
            return Err(format!("repeated or recursive exec of {path}"));
        }
        self.order.push(path.into());
        let bytes = files.get(path).ok_or_else(|| format!("missing {path}"))?;
        let text: String = bytes.iter().copied().map(char::from).collect();
        let t = lex(&text)?;
        self.statements(path, &t, files, false)
            .map_err(|e| format!("{path}: {e}"))
    }
    fn statements(
        &mut self,
        path: &str,
        mut t: &[&str],
        files: &BTreeMap<String, Vec<u8>>,
        exec_only: bool,
    ) -> Result<(), String> {
        while !t.is_empty() {
            if !exec_only && t[0].eq_ignore_ascii_case("datablock") {
                let (name, b, n) = block(path, &t[1..], &self.globals)?;
                self.survey.blocks.entry(name).or_default().push(b);
                t = &t[1 + n..];
                continue;
            }
            // Only act on whole statements. Skip functions, packages, conditional
            // bodies and other unsupported statements, including their nested calls.
            let Some(end) = t.iter().position(|s| matches!(*s, ";" | "{")) else {
                break;
            };
            if t[end] == "{" {
                let after = end + body_end(&t[end..])? + 1;
                if !exec_only && t[0].eq_ignore_ascii_case("function") && end >= 3 {
                    let name = t[1].to_ascii_lowercase();
                    if name.ends_with("::onfire")
                        || matches!(
                            name.as_str(),
                            "energypackimage::onmount" | "energypackimage::onunmount"
                        )
                        || name == "staticshapedata::ongainpowerenabled"
                        || name == "deployedmotionsensor::ondestroyed"
                        || name == "deployedpulsesensor::ondestroyed"
                        || name == "armor::damageobject"
                        || name == "sensorjammerpackimage::onactivate"
                        || name == "shapebasedata::checkshields"
                        || name == "player::maxinventory"
                        || name == "radiusexplosion"
                        || name == "interiorinstance::powercheck"
                        || matches!(
                            name.as_str(),
                            "deployedstationinventory::onendsequence"
                                | "deployedstationinventory::setplayersposition"
                                | "deployedstationinventory::getsound"
                                | "stationinventory::stationready"
                                | "stationinventory::beginpersonalinveffect"
                                | "stationinventory::getsound"
                                | "stationinventory::onadd"
                                | "stationinventory::setplayersposition"
                                | "station::onendsequence"
                        )
                    {
                        let tokens = t[2..after].iter().map(|s| s.to_string()).collect();
                        if self.functions.insert(name.clone(), tokens).is_some() {
                            return Err(format!("duplicate callback {name}"));
                        }
                    }
                }
                t = &t[after..];
                continue;
            }
            match &t[..end] {
                [cmd, "(", target, ")"]
                    if cmd.eq_ignore_ascii_case("exec") && target.starts_with('"') =>
                {
                    let target = target[1..target.len() - 1].to_ascii_lowercase();
                    if Self::selected(&target) {
                        self.visit(&target, files)?;
                    }
                }
                [key, "[", index, "]", "=", expr @ ..]
                    if !exec_only
                        && key.starts_with('$')
                        && (index.parse::<u32>().is_ok()
                            || key.eq_ignore_ascii_case("$TeamDeployableMax")) =>
                {
                    let value = evaluate(expr, &self.globals);
                    self.globals
                        .insert(format!("{key}[{index}]").to_ascii_lowercase(), value);
                }
                [key, "=", expr @ ..] if !exec_only && key.starts_with('$') && key.len() > 1 => {
                    let value = evaluate(expr, &self.globals);
                    self.globals.insert(key.to_ascii_lowercase(), value);
                }
                _ => {}
            }
            t = &t[end + 1..];
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> BTreeMap<String, Vec<u8>> {
        let mut files: BTreeMap<_, _> = FILES.iter().map(|s| (s.to_string(), Vec::new())).collect();
        files.insert(
            SERVER.into(),
            br#"
            function unused() { exec("scripts/player.cs"); }
            function CreateServer() {
                if (false) {exec("scripts/player.cs");}
                exec("scripts/serverAudio.cs");
                exec("scripts/environmentals.cs");
                exec("scripts/weather.cs");
                exec("scripts/power.cs");
                exec("scripts/staticShape.cs");
                exec("scripts/station.cs");
                exec("scripts/pack.cs");
                exec("scripts/deployables.cs");
                exec("scripts/damageTypes.cs");
                exec("scripts/projectiles.cs");
                exec("scripts/player.cs");
                exec("scripts/weapons.cs");
            }
            $base = -2;
        "#
            .to_vec(),
        );
        files.insert(
            FILES[1].into(),
            br#"
            $type::test = 3;
            $force = ($BASE + 5) * 2;
            datablock Profile(Parent) { scale[$Type::Test] = $force; };
        "#
            .to_vec(),
        );
        files.insert(
            FILES[2].into(),
            br#"
            exec("scripts/light_male.cs");
            exec("scripts/medium_male.cs");
            exec("scripts/heavy_male.cs");
            $force = $force + 1;
            function unused() { $force = 99; }
            datablock Body(Child) : Parent { speed = $force; unknown = $missing + 1; };
        "#
            .to_vec(),
        );
        files.insert(
            FILES[3].into(),
            br#"
            exec("scripts/weapons/Disc.cs");
            exec("scripts/weapons/chaingun.cs");
            exec("scripts/weapons/grenadeLauncher.cs");
            exec("scripts/weapons/mortar.cs");
            exec("scripts/weapons/blaster.cs");
        "#
            .to_vec(),
        );
        files.insert(
            FILES[18].into(),
            br#"exec("scripts/packs/ammopack.cs"); exec("scripts/packs/cloakingpack.cs");
                exec("scripts/packs/energypack.cs"); exec("scripts/packs/repairpack.cs");
                exec("scripts/packs/shieldpack.cs"); exec("scripts/packs/satchelcharge.cs");
                exec("scripts/packs/sensorjammerpack.cs");"#
                .to_vec(),
        );
        files
    }
    #[test]
    fn ordered_exec_and_globals() {
        let d = Definitions::load(&fixture()).unwrap();
        assert_eq!(
            d.order,
            [
                SERVER, FILES[13], FILES[14], FILES[15], FILES[16], FILES[17], FILES[20],
                FILES[18], FILES[22], FILES[23], FILES[21], FILES[19], FILES[24], FILES[25],
                FILES[26], FILES[27], FILES[1], FILES[7], FILES[2], FILES[8], FILES[9], FILES[10],
                FILES[3], FILES[5], FILES[4], FILES[6], FILES[11], FILES[12]
            ]
        );
        assert_eq!(
            d.survey.field("child", "scale[3]").unwrap(),
            &Value::Number(6.)
        );
        assert_eq!(
            d.survey.field("child", "speed").unwrap(),
            &Value::Number(7.)
        );
        assert!(matches!(
            d.survey.field("child", "unknown"),
            Ok(Value::Unresolved(_))
        ));
    }
    #[test]
    fn missing_or_recursive_exec_fails() {
        let mut files = fixture();
        files.remove(FILES[4]);
        assert!(Definitions::load(&files).err().unwrap().contains("missing"));
        files.insert(FILES[4].into(), br#"exec("scripts/weapons.cs");"#.to_vec());
        assert!(Definitions::load(&files)
            .err()
            .unwrap()
            .contains("recursive"));
    }
}
