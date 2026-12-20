//! Mission groups and marker transforms used by setUpTeams and pickPlayerSpawn.
//! Keep unrelated geometry and object types in the world loader.
use super::{BTreeMap, Definitions, V};
use crate::script::{
    lex,
    load::body_end,
    runtime::{random_unit, vector_text, Fields, Native, Program, Val},
};
use Val::*;
const GROUP: u32 = 10;
const FIRST: u32 = 100;
#[derive(Clone, Default)]
pub(super) struct Scene {
    names: BTreeMap<String, u32>,
    groups: BTreeMap<u32, Vec<u32>>,
    markers: BTreeMap<u32, (V, String)>,
    pub peer: Option<(u8, V)>,
    seed: u32,
    pub groups_count: u32,
}
fn group<'a>(t: &'a [&'a str], name: &str) -> Result<&'a [&'a str], String> {
    let i = t
        .windows(6)
        .position(|w| {
            w[0] == "new"
                && w[1].eq_ignore_ascii_case("SimGroup")
                && w[3].eq_ignore_ascii_case(name)
                && w[5] == "{"
        })
        .ok_or_else(|| format!("missing group {name}"))?
        + 5;
    Ok(&t[i + 1..i + body_end(&t[i..])?])
}
fn field<'a>(t: &'a [&'a str], name: &str) -> Result<&'a str, String> {
    t.windows(3)
        .find(|w| w[0].eq_ignore_ascii_case(name) && w[1] == "=")
        .map(|w| w[2].trim_matches('"'))
        .ok_or_else(|| format!("missing marker {name}"))
}
pub(super) fn fixtures(defs: &Definitions, mission: &[u8]) -> Result<Vec<crate::Shape>, String> {
    let source = String::from_utf8_lossy(mission);
    let tokens = lex(&source)?;
    let mut shapes = Vec::new();
    for (i, w) in tokens.windows(3).enumerate() {
        if w[0] != "new" || !w[1].eq_ignore_ascii_case("StaticShape") || w[2] != "(" {
            continue;
        }
        let t = &tokens[i + 3..];
        let start = t
            .iter()
            .take(3)
            .position(|s| *s == "{")
            .ok_or("missing static shape body")?;
        let t = &t[start..];
        let t = &t[..body_end(t)?];
        let name = field(t, "dataBlock")?;
        let crate::script::Value::Text(file) = defs.survey.field(name, "shapeFile")? else {
            return Err(format!("invalid {name}.shapeFile"));
        };
        shapes.push(crate::Shape {
            file: file.to_ascii_lowercase(),
            position: crate::interior::vector(field(t, "position")?).map_err(|e| e.to_string())?,
            rotation: crate::shape::mission_rotation(field(t, "rotation")?)
                .map_err(|e| e.to_string())?,
            scale: crate::interior::vector(field(t, "scale")?).map_err(|e| e.to_string())?,
        });
    }
    Ok(shapes)
}
impl Scene {
    fn add_group(&mut self, name: String) -> Result<u32, String> {
        let id = FIRST + self.groups.len() as u32;
        if id >= 1000 || self.names.insert(name, id).is_some() {
            return Err("duplicate or excessive team groups".into());
        }
        self.groups.insert(id, Vec::new());
        Ok(id)
    }
    pub fn read(bytes: &[u8], seed: u32) -> Result<Self, String> {
        let mut scene = Self {
            seed,
            ..Default::default()
        };
        let source = String::from_utf8_lossy(bytes);
        let tokens = lex(&source)?;
        let teams = group(&tokens, "teams")?;
        let root = scene.add_group("missiongroup/teams".into())?;
        for team in 0..=2 {
            let name = format!("team{team}");
            let Ok(body) = group(teams, &name) else {
                continue;
            };
            let path = format!("missiongroup/teams/{name}");
            let id = scene.add_group(path.clone())?;
            scene.groups.get_mut(&root).unwrap().push(id);
            let Ok(markers) = group(body, "spawnspheres") else {
                continue;
            };
            let set = scene.add_group(format!("{path}/spawnspheres"))?;
            scene.groups.get_mut(&id).unwrap().push(set);
            for (i, w) in markers.windows(5).enumerate() {
                if w[0] != "new" || !w[1].eq_ignore_ascii_case("marker") || w[4] != "{" {
                    continue;
                }
                let t = &markers[i + 4..];
                let t = &t[..body_end(t)?];
                let [x, y, z] = crate::interior::vector(field(t, "position")?)
                    .map_err(|_| "invalid spawn point")?;
                let [a, b, c, d] = crate::interior::vector(field(t, "rotation")?)
                    .map_err(|_| "invalid spawn rotation")?;
                let key = 1000 + scene.markers.len() as u32;
                scene.markers.insert(
                    key,
                    (
                        V(x, y, z),
                        format!("{x} {y} {z} {a} {b} {c} {}", d.to_radians()),
                    ),
                );
                scene.groups.get_mut(&set).unwrap().push(key);
            }
        }
        Ok(scene)
    }
    pub fn setup(
        &mut self,
        defs: &Definitions,
        fields: &mut Fields,
        game: u32,
    ) -> Result<(), String> {
        fields.global("$MatchStarted", Num(0.));
        Program::objects_with_deferred(
            defs,
            "DefaultGame::setUpTeams",
            &[
                ("Game", game, "TR2Game DefaultGame"),
                ("", GROUP, "SimGroup"),
            ],
            &["clearvehiclecount"],
        )?
        .run(self, fields, &[Object(game)])?;
        fields.global("$MatchStarted", Num(1.));
        Ok(())
    }
    pub fn owns(id: u32) -> bool {
        id >= FIRST
    }
}
impl Native for Scene {
    fn method_table(&self, id: u32) -> u32 {
        if self.groups.contains_key(&id) {
            GROUP
        } else {
            id
        }
    }
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "spawnsphere" | "simgroup" => Ok(Text(key.into())),
            "$typemasks::gamebaseobjecttype" => Ok(Num(1.)),
            _ => Err(format!("unknown team symbol {key}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        let name = fields
            .get("__name")
            .ok_or("missing team group name")?
            .text()?
            .to_ascii_lowercase();
        let prefix = match class.text()?.to_ascii_lowercase().as_str() {
            "simset" => "missioncleanup",
            "simgroup" => "missiongroup/teams",
            _ => return Err("invalid team container".into()),
        };
        Ok(Object(self.add_group(format!("{prefix}/{name}"))?))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "nametoid", [Text(path)]) => {
                return Ok(self
                    .names
                    .get(&path.to_ascii_lowercase())
                    .copied()
                    .map_or(Num(-1.), Object))
            }
            (None, "missioncleanup.add", [Object(i)]) if self.groups.contains_key(i) => {}
            (None, "clearvehiclecount", [_]) => {}
            (None, "setsensorgroupcount", [Num(n)]) => self.groups_count = *n as u32,
            (None, "getrandom", []) => return Ok(random_unit(&mut self.seed)),
            (Some(i), "getclassname", []) => {
                return Ok(Text(
                    if self.groups.contains_key(&i) {
                        "SimGroup"
                    } else {
                        "Marker"
                    }
                    .into(),
                ))
            }
            (Some(_), "gettype", []) => return Ok(Num(0.)),
            (Some(i), "getcount", []) => {
                return Ok(Num(
                    self.groups.get(&i).ok_or("missing drop set")?.len() as f32
                ))
            }
            (Some(i), "getobject", [Num(index)]) if index.fract() == 0. && *index >= 0. => {
                return Ok(Object(
                    *self
                        .groups
                        .get(&i)
                        .and_then(|v| v.get(*index as usize))
                        .ok_or("missing marker")?,
                ))
            }
            (Some(i), "add", [Object(child)]) => self
                .groups
                .get_mut(&i)
                .ok_or("missing drop group")?
                .push(*child),
            (Some(i), "getposition", []) => {
                return Ok(vector_text(
                    self.markers.get(&i).ok_or("missing marker position")?.0,
                ))
            }
            (Some(i), "gettransform", []) => {
                return Ok(Text(
                    self.markers
                        .get(&i)
                        .ok_or("missing marker transform")?
                        .1
                        .clone(),
                ))
            }
            _ => {
                return Err(format!(
                    "unsupported mission operation {id:?}.{name} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}

pub(super) fn exercise(defs: &Definitions, bytes: &[u8]) -> Result<(), String> {
    let scene = Scene::read(bytes, 1)?;
    for team in [1, 2] {
        let (host, fields) =
            super::spawn::run(defs, team, 5000, None, false, None, Some(scene.clone()))?;
        let point = fields
            .get(super::spawn::CLIENT, "lastSpawnPoint")
            .ok_or("missing spawn point")?
            .text()?;
        let set = scene
            .names
            .get(&format!("missiongroup/teams/team{team}/spawnspheres"))
            .ok_or("missing mission spawns")?;
        if !host.control
            || !scene.groups[set]
                .iter()
                .any(|id| scene.markers[id].1 == point)
        {
            return Err(format!("team {team} did not spawn on a team marker"));
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_mission_markers() {
    let files = super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
    let defs = super::load(&files).unwrap();
    let mut maps = 0;
    for (path, bytes) in files.iter().filter(|(n, _)| n.ends_with(".mis")) {
        exercise(&defs, bytes).unwrap_or_else(|e| panic!("{path} {e}"));
        maps += 1;
    }
    assert_eq!(maps, 8);
    let mut scene = Scene::read(&files["missions/treasureisland.mis"], 7).unwrap();
    let position = |d: &Definitions, s: &Scene| {
        super::spawn::run(d, 1, 5000, None, false, None, Some(s.clone()))
            .unwrap()
            .0
            .position
    };
    let original = position(&defs, &scene);
    let overhead = original + V(0., 0., 30.);
    scene.peer = Some((2, overhead));
    assert_eq!(position(&defs, &scene), original);
    scene.peer = Some((1, overhead));
    assert_ne!(position(&defs, &scene), original);
    let remembered = [
        ("lastChaingunAmmo", 18),
        ("lastDiscAmmo", 7),
        ("lastGrenadeLauncherAmmo", 2),
        ("lastGrenades", 3),
        ("lastBeacons", 1),
    ];
    let (revived, _) = super::spawn::run(
        &defs,
        1,
        5000,
        Some(("Defense", &remembered)),
        true,
        Some("30 12 45 0 0 1 0"),
        Some(scene.clone()),
    )
    .unwrap();
    assert_eq!(revived.position, V(30., 12., 45.));
    let mut files = files;
    let source = files.get_mut("scripts/tr2game.cs").unwrap();
    let needle = b"if (%diff <= 1)";
    let offset = source
        .windows(needle.len())
        .position(|l| l == needle)
        .unwrap();
    source.splice(offset..offset + needle.len(), b"if (false)".iter().copied());
    assert_eq!(position(&super::load(&files).unwrap(), &scene), original);
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_viewer_assets_and_camera() {
    let inv = crate::Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
    let mut maps = 0;
    for (path, bytes) in &inv.resources {
        let Some(name) = path
            .strip_prefix("missions/")
            .and_then(|p| p.strip_suffix(".mis"))
        else {
            continue;
        };
        if !super::is_mission(bytes) {
            continue;
        }
        let scene = Scene::read(bytes, 1).unwrap();
        let t = inv.terrain(name).unwrap();
        let [x, y, z] = t.start_eye;
        assert!(
            scene.groups[&scene.names["missiongroup/teams/team1/spawnspheres"]]
                .iter()
                .any(|id| {
                    let V(a, b, c) = scene.markers[id].0;
                    [a, b, c + crate::movement::EYE] == [x, y, z]
                }),
            "{name}"
        );
        assert!(t.start_yaw.is_finite());
        let sky = inv.sky(name).unwrap();
        assert_eq!(sky.pixels.len(), sky.paths.len() * 512 * 512 * 4);
        inv.tiles(&t.materials).unwrap();
        let mut mesh = inv.interiors(&t.instances).unwrap();
        assert_eq!(
            t.fixtures
                .iter()
                .filter(|s| s.file == "goal_panel.dts")
                .count(),
            2,
            "{name}"
        );
        inv.append_shapes(&mut mesh, &t.fixtures)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(mesh.vertices.iter().flatten().all(|x| x.is_finite()));
        assert_eq!(
            t.fixtures.len(),
            String::from_utf8_lossy(bytes)
                .matches("new StaticShape(")
                .count()
        );
        inv.append_shapes(&mut mesh, &t.shapes).unwrap();
        maps += 1;
    }
    assert_eq!(maps, 8);
}
