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
pub(super) const FLAG: u32 = 12;
pub(super) const FLAG_DATA: u32 = 13;
const WAYPOINT: u32 = 14;
#[derive(Clone, Default)]
struct Flag {
    block: String,
    transform: String,
    velocity: V,
    home: V,
    position: V,
    elasticity: f32,
    friction: f32,
    resting: bool,
    mass: f32,
    scale: [f32; 3],
    target: u32,
    render: i32,
    sensor: i32,
    hidden: bool,
    scoped: bool,
    waypoint_render: i32,
    marker: Option<(String, String)>,
    cleanup: bool,
}
const FIRST: u32 = 100;
#[derive(Clone, Default)]
pub(super) struct Scene {
    names: BTreeMap<String, u32>,
    groups: BTreeMap<u32, Vec<u32>>,
    markers: BTreeMap<u32, (V, String)>,
    pub peer: Option<(u8, V)>,
    seed: u32,
    pub groups_count: u32,
    music: String,
    area: String,
    flag: Flag,
    objects: BTreeMap<u32, (String, V)>,
    masks: BTreeMap<(String, u8), i32>,
    colors: Vec<(u8, i32, String)>,
    pub gravity: Option<f32>,
    pending: Vec<(String, Vec<Val>)>,
    pub bonuses: Option<std::sync::Arc<super::bonus::Objects>>,
    pub updates: crate::script::events::Events,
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
        .ok_or_else(|| format!("missing mission field {name}"))
}
fn object_bodies<'a>(tokens: &'a [&'a str], class: &str) -> Result<Vec<&'a [&'a str]>, String> {
    let mut bodies = Vec::new();
    for (i, w) in tokens.windows(3).enumerate() {
        if w[0] != "new" || !w[1].eq_ignore_ascii_case(class) || w[2] != "(" {
            continue;
        }
        let t = &tokens[i + 3..];
        let start = t
            .iter()
            .take(3)
            .position(|s| *s == "{")
            .ok_or("missing mission object body")?;
        let t = &t[start..];
        let t = &t[..body_end(t)?];
        bodies.push(t);
    }
    Ok(bodies)
}
pub(super) fn fixtures(defs: &Definitions, mission: &[u8]) -> Result<Vec<crate::Shape>, String> {
    let source = String::from_utf8_lossy(mission);
    let tokens = lex(&source)?;
    let mut shapes = Vec::new();
    for t in object_bodies(&tokens, "StaticShape")? {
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
    pub fn mission_object(
        &self,
        defs: &Definitions,
        position: [f32; 3],
        file: &str,
    ) -> Option<u32> {
        let [x, y, z] = position;
        self.objects.iter().find_map(|(&id, (name, pos))| {
            if *pos != V(x, y, z) {
                return None;
            }
            let crate::script::Value::Text(asset) = defs.survey.field(name, "shapeFile").ok()?
            else {
                return None;
            };
            asset.eq_ignore_ascii_case(file).then_some(id)
        })
    }
    pub fn flag_pose(&self) -> [f32; 8] {
        let V(x, y, z) = self.flag.position - self.flag.home;
        [
            0.,
            0.,
            0.,
            1.,
            x,
            y,
            z,
            if self.flag.hidden { -1. } else { 1. },
        ]
    }
    pub fn flag_step(
        &mut self,
        world: &crate::collision::World,
        dt: f32,
        gravity: f32,
        home: bool,
        feet: V,
        size: V,
    ) -> (bool, Option<u32>) {
        let mut other = None;
        let flag = &mut self.flag;
        if flag.hidden {
            return (false, None);
        }
        let start = flag.position;
        if !home && !flag.resting {
            flag.velocity.2 += gravity * dt;
            let delta = flag.velocity * dt;
            if let Some((point, n, object)) = world.cast_object(start, delta) {
                other = object;
                flag.position = point + n * 0.01;
                flag.velocity = crate::combat::hand::item_bounce(
                    flag.velocity,
                    n,
                    flag.friction,
                    flag.elasticity,
                );
                flag.resting = n.2 > 0.6 && flag.velocity.length() < 0.4;
                if flag.resting {
                    flag.velocity = V::default();
                }
            } else {
                flag.position = start + delta;
            }
            let V(x, y, z) = flag.position;
            flag.transform = format!("{x} {y} {z} 0 0 1 0");
        }
        let center = feet + V(0., 0., size.2 * 0.5);
        (
            crate::targets::intersect(center, size * 0.5, start, flag.position - start).is_some(),
            other,
        )
    }
    pub fn home_flag(&self, defs: &Definitions, fields: &Fields) -> Result<crate::Shape, String> {
        if fields.global_value("$TheFlag") != Some(&Object(FLAG))
            || !fields.get(FLAG, "isHome").is_some_and(Val::truth)
            || !self.flag.cleanup
        {
            return Err("missing flag objective".into());
        }
        let transform = fields
            .get(FLAG, "originalPosition")
            .ok_or("missing flag home")?
            .text()?;
        let [x, y, z, a, b, c, d] =
            crate::interior::vector(&transform).map_err(|e| e.to_string())?;
        let crate::script::Value::Text(file) = defs.survey.field(&self.flag.block, "shapeFile")?
        else {
            return Err("invalid flag model".into());
        };
        Ok(crate::Shape {
            file: file.to_ascii_lowercase(),
            position: [x, y, z],
            scale: self.flag.scale,
            rotation: crate::shape::axis_rotation([a, b, c], d).map_err(|e| e.to_string())?,
        })
    }
    fn add_group(&mut self, name: String) -> Result<u32, String> {
        let id = FIRST + self.groups.len() as u32;
        if id >= 1000 || self.names.insert(name, id).is_some() {
            return Err("duplicate or excessive team groups".into());
        }
        self.groups.insert(id, Vec::new());
        Ok(id)
    }
    fn instances(
        &mut self,
        path: String,
        body: &[&str],
        class: &str,
        key: &str,
    ) -> Result<u32, String> {
        let group = self.add_group(path)?;
        for t in object_bodies(body, class)? {
            let [x, y, z] =
                crate::interior::vector(field(t, "position")?).map_err(|e| e.to_string())?;
            let id = 10000 + self.objects.len() as u32;
            self.objects.insert(id, (field(t, key)?.into(), V(x, y, z)));
            self.groups.get_mut(&group).unwrap().push(id);
        }
        Ok(group)
    }
    pub fn read(bytes: &[u8], seed: u32) -> Result<Self, String> {
        let mut scene = Self {
            seed,
            ..Default::default()
        };
        let source = String::from_utf8_lossy(bytes);
        let tokens = lex(&source)?;
        scene.music = field(&tokens, "musicTrack").unwrap_or("").into();
        let items = object_bodies(&tokens, "Item")?;
        let item = *items
            .iter()
            .find(|t| field(t, "dataBlock").is_ok_and(|name| name.eq_ignore_ascii_case("TR2Flag1")))
            .ok_or("missing TR2 flag")?;
        let [a, b, c, d] =
            crate::interior::vector(field(item, "rotation")?).map_err(|e| e.to_string())?;
        scene.flag.block = field(item, "dataBlock")?.into();
        scene.flag.transform = format!(
            "{} {a} {b} {c} {}",
            field(item, "position")?,
            d.to_radians()
        );
        scene.flag.scale =
            crate::interior::vector(field(item, "scale")?).map_err(|e| e.to_string())?;
        // Allocate an offline target after the 32 reserved sensor groups.
        scene.flag.target = field(item, "target")
            .unwrap_or("32")
            .parse()
            .map_err(|_| "invalid flag target")?;
        scene.groups.insert(GROUP, vec![FLAG]);
        scene.area = field(
            object_bodies(&tokens, "MissionArea")?
                .first()
                .ok_or("missing MissionArea")?,
            "area",
        )?
        .into();
        scene.instances(
            "missiongroup/sphere".into(),
            group(&tokens, "sphere")?,
            "InteriorInstance",
            "interiorFile",
        )?;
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
            if team != 0 {
                let name = format!("goal{team}");
                let g = scene.instances(
                    format!("{path}/{name}"),
                    group(body, &name)?,
                    "StaticShape",
                    "dataBlock",
                )?;
                scene.groups.get_mut(&id).unwrap().push(g);
            }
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
        fields.put(GROUP, "musicTrack", Text(self.music.clone()));
        fields.put(FLAG, "target", Num(self.flag.target as f32));
        let crate::script::Value::Number(mass) = defs.survey.field(&self.flag.block, "mass")?
        else {
            return Err("missing flag mass".into());
        };
        if !mass.is_finite() || *mass <= 0. {
            return Err("invalid flag mass".into());
        }
        self.flag.mass = *mass as f32;
        let read = |field| match defs.survey.field(&self.flag.block, field)? {
            crate::script::Value::Number(n) if (0.0..=1.0).contains(n) => Ok(*n as f32),
            _ => Err(format!("invalid flag {field}")),
        };
        self.flag.elasticity = read("elasticity")?;
        self.flag.friction = read("friction")?;
        let [x, y, z, _, _, _, _] =
            crate::interior::vector(&self.flag.transform).map_err(|_| "invalid flag home")?;
        self.flag.home = V(x, y, z);
        self.flag.position = self.flag.home;
        fields.put(FLAG, "team", Num(0.));
        fields.put(FLAG, "isTeamSkinned", Empty);
        fields.put(game, "class", Text("TR2Game".into()));
        fields.put(game, "oldCorpseTimeout", Empty);
        fields.put(11, "area", Text(self.area.clone()));
        fields.global("$currentMissionType", Text("TR2".into()));
        fields.global("$previousMissionType", Empty);
        for (&id, (name, pos)) in &self.objects {
            fields.put(id, "position", vector_text(*pos));
            if !name.ends_with(".dif") {
                if let Ok(crate::script::Value::Text(class)) = defs.survey.field(name, "className")
                {
                    fields.put(id + 10000, "className", Text(class.clone()));
                }
            }
            fields.put(
                id,
                if name.ends_with(".dif") {
                    "interiorFile"
                } else {
                    "dataBlock"
                },
                Text(name.clone()),
            );
        }
        Program::objects_with_deferred(
            defs,
            "TR2Game::missionLoadDone",
            &[
                ("Game", game, "TR2Game DefaultGame"),
                ("MissionArea", 11, "MissionArea"),
                ("MissionGroup", GROUP, "SimGroup"),
                ("", FLAG, "Item GameBase"),
                ("", FLAG_DATA, "TR2Flag1 TR2Flag"),
            ],
            &[
                "clearvehiclecount",
                ".powerinit",
                ".clearpower",
                ".clearflagwaypoints",
                ".setuppositionmarkers",
                ".aiinit",
                "messageall",
                "initializebonuses",
            ],
        )?
        .run(self, fields, &[Object(game)])?;
        if let Some(i) = self
            .pending
            .iter()
            .position(|(name, _)| name == "initializebonuses")
        {
            self.bonuses = Some(std::sync::Arc::new(super::bonus::Objects::initialize(
                defs,
            )?));
            self.pending.remove(i);
        }
        fields.global("$MatchStarted", Num(1.));
        Ok(())
    }
    pub fn owns(id: u32) -> bool {
        id >= FIRST || matches!(id, FLAG | WAYPOINT)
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
            // Stock setBonus reads this unset global in its neutral broadcast.
            "$tr2::neutralcolor" => Ok(Empty),
            "count" | "spawnsphere" | "simgroup" => Ok(Text(key.into())),
            "$typemasks::gamebaseobjecttype" => Ok(Num(1.)),
            _ => Err(format!("unknown team symbol {key}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if class.text()?.eq_ignore_ascii_case("MissionMarker") {
            self.flag.marker = Some((
                fields
                    .get("position")
                    .ok_or("missing marker position")?
                    .text()?,
                fields
                    .get("datablock")
                    .ok_or("missing marker block")?
                    .text()?,
            ));
            return Ok(Object(WAYPOINT));
        }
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
            (Some(WAYPOINT), "gettarget", []) => return Ok(Num((self.flag.target + 1) as f32)),
            (None, "settargetrendermask", [Num(id), mask])
                if *id == (self.flag.target + 1) as f32 =>
            {
                self.flag.waypoint_render = mask.bits()?
            }
            (Some(id), "getdatablock", []) if self.objects.contains_key(&id) => {
                return Ok(Object(id + 10000))
            }
            (Some(FLAG), "setvelocity", [v]) => {
                self.flag.velocity = crate::script::runtime::as_vector(v)?
            }
            (Some(FLAG), "settransform", [t]) => {
                let mut text = t.text()?;
                // goalCollision appends two trailing zeroes to a position.
                // Treat an incomplete all-zero axis as identity.
                match text.split_whitespace().count() {
                    3 => text.push_str(" 0 0 1 0"),
                    5 if text.ends_with(" 0 0") => text.push_str(" 1 0"),
                    _ => {}
                }
                let [x, y, z, _, _, _, _] = crate::interior::vector(&text)
                    .map_err(|_| format!("invalid flag transform {text:?}"))?;
                self.flag.position = V(x, y, z);
                self.flag.transform = text;
            }
            (Some(FLAG), "applyimpulse", [_, v]) => {
                self.flag.resting = false;
                self.flag.velocity = self.flag.velocity
                    + crate::script::runtime::as_vector(v)? * (1. / self.flag.mass)
            }
            (Some(FLAG), "getspeed", []) => return Ok(Num(self.flag.velocity.length())),
            (Some(FLAG), "hide", [v]) => self.flag.hidden = v.truth(),
            (Some(FLAG), "startfade", [Num(_), Num(0.), _]) => {
                self.pending.push((name.into(), args.to_vec()))
            }
            (Some(FLAG), "getposition", []) => return Ok(vector_text(self.flag.position)),
            (Some(FLAG), "getvelocity", []) => return Ok(vector_text(self.flag.velocity)),
            (Some(FLAG), "getdatablock", []) => return Ok(Object(FLAG_DATA)),
            (Some(FLAG), "getgroup", []) => return Ok(Object(GROUP)),
            (Some(FLAG), "gettransform", []) => return Ok(Text(self.flag.transform.clone())),
            (Some(FLAG), "gettarget", []) => return Ok(Num(self.flag.target as f32)),
            (Some(FLAG), "scopewhensensorvisible", [v]) => self.flag.scoped = v.truth(),
            (None, "settargetrendermask", [Num(id), mask]) if *id == self.flag.target as f32 => {
                self.flag.render = mask.bits()?
            }
            (None, "gettargetrendermask", [Num(id)]) if *id == self.flag.target as f32 => {
                return Ok(Num(self.flag.render as f32))
            }
            (None, "settargetsensorgroup", [Num(id), v]) if *id == self.flag.target as f32 => {
                self.flag.sensor = v.bits()?
            }
            (None, "missioncleanup.add", [Object(WAYPOINT)]) => self.flag.cleanup = true,
            (None, "clientgroup.getcount", []) => return Ok(Num(0.)),
            (None, "setgravity", [Num(n)]) => self.gravity = Some(*n),
            (None, "setsensorgroupcolor", [Num(team), mask, Text(color)]) => {
                self.colors.push((*team as u8, mask.bits()?, color.clone()))
            }
            (
                None,
                "setsensorgroupalwaysvismask"
                | "setsensorgroupfriendlymask"
                | "settargetalwaysvismask"
                | "settargetfriendlymask",
                [Num(team), mask],
            ) => {
                self.masks.insert((name.into(), *team as u8), mask.bits()?);
            }
            (Some(_), "schedule", [Num(delay), Text(method)])
                if method.eq_ignore_ascii_case("dynamicUpdate") =>
            {
                return self
                    .updates
                    .schedule(*delay, crate::script::events::Action::DynamicUpdate);
            }
            (
                Some(GROUP),
                "clearpower" | "powerinit" | "setuppositionmarkers" | "clearflagwaypoints",
                _,
            )
            | (None, "messageall" | "initializebonuses", _)
            | (Some(_), "aiinit", []) => self.pending.push((name.into(), args.to_vec())),
            (None, "echo", _) => {}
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
                    if self.objects.contains_key(&i) {
                        "StaticShape"
                    } else if self.groups.contains_key(&i) {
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
            (Some(i), "getposition", []) if self.objects.contains_key(&i) => {
                return Ok(vector_text(self.objects[&i].1))
            }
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
        let (mut host, mut fields) =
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
        let goal = fields
            .global_value(&format!("$teamGoalPosition[{team}]"))
            .ok_or("missing goal position")?;
        let pos = crate::script::runtime::as_vector(goal)?;
        let group = scene.names[&format!("missiongroup/teams/team{team}/goal{team}")];
        if !scene.groups[&group].iter().any(|id| {
            scene.objects[id].0.eq_ignore_ascii_case("goal") && scene.objects[id].1 == pos
        }) {
            return Err(format!("team {team} goal is not in its mission group"));
        }
        let updates = super::spawn::Updates::read(defs, &host)?;
        updates.advance(&mut host, &mut fields, pos, 6000)?;
        if !fields
            .get(super::spawn::CLIENT, "currentRole")
            .ok_or("missing goalie role")?
            .text()?
            .eq_ignore_ascii_case("goalie")
            || host.items.get("tr2mortarammo").copied().unwrap_or(0) == 0
        {
            return Err(format!("missing team {team} goalie"));
        }
        super::spawn::flag::exercise(defs, &mut host, &mut fields)?;
        if !host.scene.as_ref().is_some_and(|s| s.flag.hidden) {
            return Err("home flag still visible".into());
        }
        super::spawn::flag::exercise_pass(defs, &mut host, &mut fields, &updates)?;
        if host.scene.as_ref().is_none_or(|s| s.flag.hidden) {
            return Err("released flag still hidden".into());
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
    let (host, fields) =
        super::spawn::run(&defs, 1, 5000, None, false, None, Some(scene.clone())).unwrap();
    let check_clock = |defs: &Definitions, ms: u32| {
        let (mut h, mut f) =
            super::spawn::run(defs, 1, 5000, None, false, None, Some(scene.clone())).unwrap();
        let goal =
            crate::script::runtime::as_vector(f.global_value("$teamGoalPosition[1]").unwrap())
                .unwrap();
        let update = super::spawn::Updates::read(defs, &h).unwrap();
        let role = |fields: &Fields| {
            fields
                .get(super::spawn::CLIENT, "currentRole")
                .unwrap()
                .text()
                .unwrap()
                .to_ascii_lowercase()
        };
        update.advance(&mut h, &mut f, goal, 5000).unwrap();
        assert_eq!(role(&f), "goalie");
        assert_eq!(h.scene.as_ref().unwrap().updates.remaining(), Some(ms));
        assert!(!f.global_value("$TR2::validatingQueue").unwrap().truth());
        let away = goal + V(500., 0., 0.);
        update.advance(&mut h, &mut f, away, 5000 + ms - 1).unwrap();
        assert_eq!(role(&f), "goalie");
        update.advance(&mut h, &mut f, away, 5000 + ms).unwrap();
        assert_ne!(role(&f), "goalie");
        assert!(f.global_value("$TR2::validatingQueue").unwrap().truth());
    };
    check_clock(&defs, 1000);
    let mut edited = files.clone();
    let game = edited.get_mut("scripts/tr2game.cs").unwrap();
    let key = b"$TR2::dynamicUpdateFrequency = 1000";
    let i = game.windows(key.len()).position(|v| v == key).unwrap() + key.len();
    game[i - 4..i].copy_from_slice(b"1750");
    check_clock(&super::load(&edited).unwrap(), 1750);
    let loaded = host.scene.unwrap();
    assert_eq!(loaded.gravity, Some(-43.));
    assert_eq!(
        loaded.flag.marker,
        Some((loaded.flag.transform.clone(), "FlagMarker".into()))
    );
    assert!(loaded.flag.scoped && loaded.flag.cleanup);
    assert_eq!((loaded.flag.sensor, loaded.flag.render), (3, 2));
    assert_eq!(
        loaded.masks[&("settargetalwaysvismask".into(), loaded.flag.target as u8)],
        7
    );
    assert_eq!(fields.global_value("$TeamFlag[0]"), Some(&Object(FLAG)));
    assert_eq!(fields.get(FLAG, "waypoint"), Some(&Object(WAYPOINT)));
    assert_eq!(fields.global_value("$teamScore[2]"), Some(&Num(0.)));
    assert!(matches!(
        fields.global_value("$TR2::TheSphere"),
        Some(Object(_))
    ));
    assert_eq!(loaded.updates.remaining(), Some(0));
    for i in 0..32 {
        assert_eq!(
            loaded.masks[&("settargetfriendlymask".into(), i)],
            1i32 << i
        );
        assert!(loaded
            .colors
            .iter()
            .any(|(t, mask, _)| *t == i && *mask == !(1i32 << i)));
    }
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
        let world = crate::collision::World::new(&t, &mesh, &crate::settings::baseline().ground);
        let mut panels = 0;
        for (&start, (_, file)) in &mesh.shape_starts {
            if file != "goal_panel.dts" {
                continue;
            }
            let end = mesh
                .shape_starts
                .range(start + 1..)
                .next()
                .map_or(mesh.vertices.len(), |(i, _)| *i);
            let mut hit = false;
            for tri in mesh.vertices[start..end].as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|p| V(p[0], p[1], p[2]));
                let normal = (b - a).cross(c - a);
                if normal.length() < 0.01 {
                    continue;
                }
                let ray = normal * (0.02 / normal.length());
                if let Some((_, _, Some(id))) =
                    world.cast_object((a + b + c) * (1. / 3.) + ray, ray * (-2.))
                {
                    if scene.objects[&id].0.eq_ignore_ascii_case("goal") {
                        hit = true;
                        break;
                    }
                }
            }
            assert!(hit, "missing goal panel {name} {start}");
            panels += 1;
        }
        assert_eq!(panels, 2);
        assert!(t.flag.as_ref().is_some_and(|s| s.file == "tr2flag.dts"));
        inv.append_shapes(&mut mesh, t.flag.iter()).unwrap();
        inv.append_shapes(&mut mesh, &t.shapes).unwrap();
        maps += 1;
    }
    assert_eq!(maps, 8);
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_goal_collision() {
    let files = super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
    let defs = super::load(&files).unwrap();
    let scene = Scene::read(&files["missions/treasureisland.mis"], 1).unwrap();
    let id = scene.groups[&scene.names["missiongroup/teams/team2/goal2"]]
        .iter()
        .copied()
        .find(|id| scene.objects[id].0.eq_ignore_ascii_case("goal"))
        .unwrap();
    let pos = scene.objects[&id].1;
    let (mut h, mut f) = super::spawn::run(&defs, 1, 5000, None, false, None, Some(scene)).unwrap();
    let updates = super::spawn::Updates::read(&defs, &h).unwrap();
    updates.advance(&mut h, &mut f, V::default(), 5000).unwrap();
    super::spawn::flag::touch(&defs, &mut h, &mut f).unwrap();
    super::spawn::flag::exercise_pass(&defs, &mut h, &mut f, &updates).unwrap();
    assert_eq!(f.get(id, "team"), Some(&Num(2.)));
    let hit = |h: &mut super::spawn::Inventory, f: &mut Fields| {
        super::spawn::flag::collide(&defs, h, f, id).unwrap()
    };
    hit(&mut h, &mut f);
    assert!(!f.get(FLAG, "onGoal").unwrap().truth());
    let thrower = f.get(FLAG, "dropperPosition").cloned().unwrap();
    f.put(1, "currentBonus", Num(55.));
    f.put(FLAG, "dropperPosition", vector_text(pos));
    hit(&mut h, &mut f);
    assert!(!f.get(FLAG, "onGoal").unwrap().truth());
    f.put(FLAG, "dropperPosition", thrower);
    hit(&mut h, &mut f);
    assert!(f.get(FLAG, "onGoal").unwrap().truth());
    assert_eq!(f.global_value("$teamscore[1]"), Some(&Num(55.)));
    let actual = h.scene.as_ref().unwrap().flag.position;
    assert!((actual - pos - V(0., 0., 80.)).length() < 0.001);
    for t in [6350, 7350, 9599] {
        updates.advance(&mut h, &mut f, pos, t).unwrap();
        assert!(f.get(1, "goalJustScored").unwrap().truth());
    }
    updates.advance(&mut h, &mut f, pos, 9600).unwrap();
    assert!(!f.get(1, "goalJustScored").unwrap().truth());
    assert!(f
        .get(super::spawn::PLAYER, "scriptKilled")
        .is_some_and(Val::truth));
    assert!(f
        .get(super::spawn::CLIENT, "forceRespawn")
        .is_some_and(Val::truth));
}
