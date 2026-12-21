//! Spawn tables from the terrain's .spn and mission-owned SpawnSphere groups.
use super::*;
use crate::script::runtime::{as_vector, random_unit, vector_text};

struct Zone {
    center: V,
    radius: f32,
    indoor: bool,
    range: std::ops::Range<usize>,
}
#[derive(Default)]
struct Nodes {
    points: Vec<V>,
    zones: Vec<Zone>,
}
impl Nodes {
    fn read(bytes: &[u8]) -> Result<Self, String> {
        let mut bytes = bytes;
        let mut word = || -> Result<u32, String> {
            let (w, tail) = bytes.split_at_checked(4).ok_or("short spawn header")?;
            bytes = tail;
            Ok(u32::from_le_bytes(w.try_into().unwrap()))
        };
        if word()? != 8 {
            return Err("unsupported spawn version".into());
        }
        for _ in 0..5 {
            word()?;
        }
        let count = word()? as usize;
        if !(1..=100000).contains(&count) {
            return Err("invalid node count".into());
        }
        let mut points = Vec::with_capacity(count);
        for _ in 0..count {
            let v = V(
                f32::from_bits(word()?),
                f32::from_bits(word()?),
                f32::from_bits(word()?),
            );
            if !v.length().is_finite() {
                return Err("invalid spawn point".into());
            }
            points.push(v);
        }
        let count = word()? as usize;
        if count > 4096 || bytes.len() != count * 29 {
            return Err("invalid zone count".into());
        }
        let mut zones = Vec::new();
        for row in bytes.as_chunks::<29>().0 {
            let at = |i: usize| u32::from_le_bytes(row[i..i + 4].try_into().unwrap());
            let float = |i| f32::from_bits(at(i));
            let center = V(float(4), float(8), float(12));
            let radius = float(16);
            let start = at(25) as usize;
            let end = start + at(21) as usize;
            if !center.length().is_finite()
                || !(radius > 0. && radius.is_finite())
                || row[20] > 1
                || end > points.len()
            {
                return Err("invalid spawn zone".into());
            }
            zones.push(Zone {
                center,
                radius,
                indoor: row[20] != 0,
                range: start..end,
            });
        }
        Ok(Self { points, zones })
    }
}

#[derive(Default, Clone)]
pub(super) struct Groups {
    paths: BTreeMap<String, u32>,
    children: BTreeMap<u32, Vec<u32>>,
    transforms: BTreeMap<u32, String>,
    nodes: Arc<Nodes>,
    seed: u32,
    occupied: Vec<(V, V)>,
}
impl Groups {
    fn add(&mut self, name: String) -> Result<u32, String> {
        let id = 10000 + self.paths.len() as u32;
        if self.paths.insert(name, id).is_some() {
            return Err("duplicate spawn group".into());
        }
        self.children.insert(id, vec![]);
        Ok(id)
    }
    pub(super) fn receivers(&self) -> impl Iterator<Item = (&'static str, u32, &'static str)> + '_ {
        self.children.keys().map(|&id| ("", id, "SimGroup"))
    }
    pub(super) fn index(&mut self, body: &[&str], f: &mut Fields) -> Result<(), String> {
        self.index_for(body, f, None)
    }
    fn index_for(
        &mut self,
        body: &[&str],
        f: &mut Fields,
        mode: Option<&str>,
    ) -> Result<(), String> {
        let teams = group(body, "Teams")?;
        let root = self.add("missiongroup/teams".into())?;
        for team in 0..=2 {
            let name = format!("team{team}");
            let Ok(body) = group(teams, &name) else {
                continue;
            };
            let path = format!("missiongroup/teams/{name}");
            let parent = self.add(path.clone())?;
            f.global(&format!("$teams[{team}]"), Object(parent));
            self.children.get_mut(&root).unwrap().push(parent);
            let Ok(spawns) = group(body, "spawnspheres") else {
                continue;
            };
            let set = self.add(format!("{path}/spawnspheres"))?;
            self.children.get_mut(&parent).unwrap().push(set);
            for (i, w) in spawns.windows(3).enumerate() {
                if w[0] != "new" || !w[1].eq_ignore_ascii_case("SpawnSphere") {
                    continue;
                }
                let t = &spawns[i..];
                let start = t
                    .iter()
                    .position(|w| *w == "{")
                    .ok_or("missing sphere body")?;
                let t = &t[start..];
                let t = &t[..body_end(t)?];
                if mode.is_some_and(|mode| !super::super::mission::enabled(t, mode)) {
                    continue;
                }
                let id = 20000 + self.transforms.len() as u32;
                let pos = field(t, "position")?;
                let [x, y, z, angle] =
                    crate::interior::vector(field(t, "rotation")?).map_err(|e| e.to_string())?;
                self.transforms
                    .insert(id, format!("{pos} {x} {y} {z} {}", angle.to_radians()));
                for key in ["radius", "sphereWeight", "indoorWeight", "outdoorWeight"] {
                    let v = field(t, key)?
                        .parse::<f32>()
                        .map_err(|_| "invalid sphere field")?;
                    if !v.is_finite() || v < 0. {
                        return Err(format!("bad sphere {key}"));
                    }
                    f.put(id, key, Num(v));
                }
                self.children.get_mut(&set).unwrap().push(id);
            }
        }
        Ok(())
    }
}
impl Native for Groups {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "$matchstarted" => Ok(Num(0.)),
            "simgroup" | "spawnsphere" => Ok(Text(key.into())),
            "$typemasks::gamebaseobjecttype" => Ok(Num(1.)),
            _ => crate::collision::type_mask(key)
                .map(|v| Num(v as f32))
                .ok_or_else(|| format!("missing spawn symbol {key}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        let name = fields
            .get("__name")
            .ok_or("missing group name")?
            .text()?
            .to_ascii_lowercase();
        let path = match class.text()?.to_ascii_lowercase().as_str() {
            "simset" => "missioncleanup",
            "simgroup" => "missiongroup/teams",
            _ => return Err("bad spawn group".into()),
        };
        Ok(Object(self.add(format!("{path}/{name}"))?))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "nametoid", [Text(path)]) => Ok(self
                .paths
                .get(&path.to_lowercase())
                .copied()
                .map_or(Num(-1.), Object)),
            (Some(_), "setteam", _)
            | (None, "setsensorgrouplistenmask" | "clearvehiclecount", _) => Ok(Empty),
            (None, "missioncleanup.add" | "setsensorgroupcount" | "echo", _) => Ok(Empty),
            (Some(id), "add", [Object(child)]) => {
                let set = self.children.get_mut(&id).ok_or("missing spawn group")?;
                if !set.contains(child) {
                    set.push(*child)
                }
                Ok(Empty)
            }
            (Some(id), "getcount", []) => {
                Ok(Num(
                    self.children.get(&id).ok_or("missing spawn set")?.len() as f32,
                ))
            }
            (Some(id), "getobject", [Num(i)]) => Ok(Object(
                *self
                    .children
                    .get(&id)
                    .and_then(|s| s.get(*i as usize))
                    .ok_or("missing spawn child")?,
            )),
            (Some(id), "getclassname", []) => Ok(Text(
                if self.transforms.contains_key(&id) {
                    "SpawnSphere"
                } else {
                    "SimGroup"
                }
                .into(),
            )),
            (Some(_), "gettype" | "ishidden", []) => Ok(Num(0.)),
            (Some(id), "gettransform", []) => Ok(Text(
                self.transforms
                    .get(&id)
                    .ok_or("missing spawn transform")?
                    .clone(),
            )),
            (None, "getrandom", []) => Ok(random_unit(&mut self.seed)),
            (None, "getrandom", [Num(n)]) => Ok(Num((random_unit(&mut self.seed).number()?
                * (n + 1.))
                .floor())),
            (None, "navgraphexists", []) => Ok(Num((!self.nodes.points.is_empty()) as u8 as f32)),
            (None, "navgraph.randnode", [pos, Num(radius), indoor, outdoor]) => {
                let center = as_vector(pos)?;
                let Some(zone) = self.nodes.zones.iter().find(|z| {
                    (z.center - center).length() < 0.01
                        && (z.radius - radius).abs() < 0.01
                        && if z.indoor {
                            indoor.truth()
                        } else {
                            outdoor.truth()
                        }
                }) else {
                    return Ok(Num(-1.));
                };
                if zone.range.is_empty() {
                    return Ok(Num(-1.));
                }
                let i = (random_unit(&mut self.seed).number()? * zone.range.len() as f32) as usize;
                Ok(Num((zone.range.start + i) as f32))
            }
            (None, "navgraph.randnodeloc", [Num(i)]) => Ok(vector_text(
                *self.nodes.points.get(*i as usize).ok_or("bad spawn node")?,
            )),
            (None, "containerboxempty", [mask, point, Num(size)]) => {
                let p = as_vector(point)?;
                let blocked = mask.bits()? & crate::collision::PLAYER_MASK as i32 != 0
                    && self.occupied.iter().any(|&(c, half)| {
                        let V(x, y, z) = p - c;
                        x.abs() < half.0 + size * 0.5
                            && y.abs() < half.1 + size * 0.5
                            && z.abs() < half.2 + size * 0.5
                    });
                Ok(Num((!blocked) as u8 as f32))
            }
            (None, "wheretolook", [transform]) => Ok(transform.clone()),
            _ => Err(format!("unknown spawn call {id:?}.{name} {args:?}")),
        }
    }
}
#[derive(Clone)]
pub(in crate::script) struct Spawns {
    groups: Groups,
    fields: Fields,
    pick: Arc<Program>,
}
impl Spawns {
    pub(super) fn read(
        defs: &Definitions,
        files: &BTreeMap<String, Vec<u8>>,
        mission: &[u8],
        groups: Groups,
        fields: Fields,
    ) -> Result<Self, String> {
        Self::link(
            defs,
            files,
            mission,
            groups,
            fields,
            "CTFGame DefaultGame",
            "DefaultGame::pickPlayerSpawn",
        )
    }
    pub(in crate::script) fn team_count(&self) -> Result<Val, String> {
        self.fields
            .get(GAME, "numTeams")
            .cloned()
            .ok_or_else(|| "missing script team count".into())
    }
    pub(in crate::script) fn hunters(
        defs: &Definitions,
        files: &BTreeMap<String, Vec<u8>>,
        mission: &[u8],
    ) -> Result<Self, String> {
        let mut groups = Groups::default();
        let mut fields = Fields::default();
        groups.index_for(
            &lex(&String::from_utf8_lossy(mission))?,
            &mut fields,
            Some("Hunters"),
        )?;
        let class = "HuntersGame DefaultGame";
        Program::objects(defs, "HuntersGame::setUpTeams", &[("Game", GAME, class)])?.run(
            &mut groups,
            &mut fields,
            &[Object(GAME)],
        )?;
        Self::link(
            defs,
            files,
            mission,
            groups,
            fields,
            class,
            "HuntersGame::pickPlayerSpawn",
        )
    }
    fn link(
        defs: &Definitions,
        files: &BTreeMap<String, Vec<u8>>,
        mission: &[u8],
        mut groups: Groups,
        fields: Fields,
        class: &'static str,
        entry: &str,
    ) -> Result<Self, String> {
        let source = String::from_utf8_lossy(mission);
        let tokens = lex(&source)?;
        let terrain = field(&tokens, "terrainFile")?.to_ascii_lowercase();
        let path = format!(
            "terrains/{}.spn",
            terrain.strip_suffix(".ter").ok_or("invalid terrain name")?
        );
        groups.nodes = Arc::new(Nodes::read(
            files.get(&path).ok_or_else(|| format!("missing {path}"))?,
        )?);
        let mut receivers = vec![("Game", GAME, class)];
        receivers.extend(groups.receivers());
        let pick = Program::objects(defs, entry, &receivers)?;
        Ok(Self {
            groups,
            fields,
            pick: Arc::new(pick),
        })
    }
    pub fn respawn(&mut self, combat: &crate::combat::Combat) -> Result<(V, f32), String> {
        self.for_team(combat, combat.range.team(None))
    }
    pub(super) fn for_team(
        &mut self,
        combat: &crate::combat::Combat,
        team: u8,
    ) -> Result<(V, f32), String> {
        self.groups.occupied.clear();
        self.groups.occupied.extend(
            combat
                .range
                .live_boxes()
                .map(|(_, center, half)| (center, half)),
        );
        self.pick(team.into())
    }
    // Patrol requests are centred on arbitrary pickups, not spawn zones.
    pub(in crate::script) fn patrol(&mut self, name: &str, args: &[Val]) -> Result<Val, String> {
        if let ("navgraph.randnode", [pos, Num(radius), inside, outside]) = (name, args) {
            let center = as_vector(pos)?;
            let candidates = self
                .groups
                .nodes
                .zones
                .iter()
                .filter(|zone| {
                    if zone.indoor {
                        inside.truth()
                    } else {
                        outside.truth()
                    }
                })
                .flat_map(|zone| zone.range.clone())
                .filter(|&i| i > 0 && (self.groups.nodes.points[i] - center).length() <= *radius)
                .collect::<Vec<_>>();
            if candidates.is_empty() {
                return Ok(Num(-1.));
            }
            let i =
                (random_unit(&mut self.groups.seed).number()? * candidates.len() as f32) as usize;
            return Ok(Num(candidates[i.min(candidates.len() - 1)] as f32));
        }
        self.groups.call(None, name, args)
    }
    pub(in crate::script) fn pick(&mut self, team: u32) -> Result<(V, f32), String> {
        self.fields.put(CLIENT, "team", Num(team as f32));
        let result = self
            .pick
            .run(
                &mut self.groups,
                &mut self.fields,
                &[Object(GAME), Object(CLIENT), Num(1.)],
            )?
            .ok_or("no spawn result")?;
        let [x, y, z, _, _, _, yaw] = crate::interior::vector(&result.text()?)
            .map_err(|_| format!("invalid spawn {result:?}"))?;
        Ok((V(x, y, z), yaw))
    }
}
#[test]
#[ignore = "requires local installer"]
fn ctf_spawn_nodes() {
    let files = crate::Inventory::load(Path::new(crate::INSTALLER))
        .unwrap()
        .resources;
    let defs = definitions(&files).unwrap();
    for map in [
        "archipelago",
        "dangerouscrossing_nef",
        "raindance_nef",
        "titan",
    ]
    .into_iter()
    .chain(crate::script::ctf::NAV_MAPS.iter().copied())
    {
        let bytes = &files[&format!("missions/{map}.mis")];
        let (h, f) = setup(&defs, bytes).unwrap();
        let mut spawns = Spawns::read(&defs, &files, bytes, h.groups, f).unwrap();
        for team in 1..=2 {
            for _ in 0..20 {
                let before = spawns.groups.seed;
                let (point, yaw) = spawns.pick(team).unwrap();
                assert!(yaw.is_finite());
                let g = &spawns.groups;
                let group = g.paths[&format!("missioncleanup/teamdrops{team}")];
                assert!(
                    g.children[&group].iter().any(|id| {
                        let [x, y, z, _, _, _, _] =
                            crate::interior::vector(&g.transforms[id]).unwrap();
                        g.nodes.zones.iter().any(|zone| {
                            (zone.center - V(x, y, z)).length() < 0.01
                                && g.nodes.points[zone.range.clone()].contains(&point)
                        })
                    }),
                    "{map} team {team} picked {point:?}"
                );
                if spawns.groups.occupied.is_empty() {
                    spawns.groups.seed = before;
                    spawns
                        .groups
                        .occupied
                        .push((point + V(0., 0., 1.), V(0.5, 0.5, 1.)));
                    let (next, _) = spawns.pick(team).unwrap();
                    assert_ne!(next, point);
                }
            }
        }
    }
}

#[test]
fn packed_spawn_ranges_are_checked() {
    let mut bytes = Vec::new();
    for word in [
        8u32,
        0,
        0,
        0,
        0,
        0,
        1,
        1f32.to_bits(),
        2f32.to_bits(),
        3f32.to_bits(),
        1,
        0,
        0,
        0,
        0,
        4f32.to_bits(),
    ] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.push(1);
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    let nodes = Nodes::read(&bytes).unwrap();
    assert_eq!(nodes.points, [V(1., 2., 3.)]);
    assert_eq!(nodes.zones[0].range, 0..1);
    assert!(nodes.zones[0].indoor);
    for n in 0..bytes.len() {
        assert!(Nodes::read(&bytes[..n]).is_err());
    }
    for (offset, word) in [
        (0, 9u32),
        (24, u32::MAX),
        (28, f32::NAN.to_bits()),
        (60, 0),
        (65, 2),
        (69, 1),
    ] {
        let mut bad = bytes.clone();
        bad[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
        assert!(Nodes::read(&bad).is_err());
    }
}
