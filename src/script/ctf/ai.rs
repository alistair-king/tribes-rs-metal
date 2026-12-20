//! AI objective groups from mission files and the optional stock editor builder.
use super::*;

pub(super) const FIRST: u32 = 30000;
#[derive(Clone, Default)]
pub(super) struct Scene {
    names: BTreeMap<String, u32>,
    labels: BTreeMap<u32, String>,
    classes: BTreeMap<u32, String>,
    created: BTreeMap<(u32, String), Val>,
    sets: BTreeMap<u32, Vec<u32>>,
}
impl Scene {
    fn insert(&mut self, class: &str, name: &str) -> Result<u32, String> {
        if self.classes.len() >= 2048 {
            return Err("CTF objective limit".into());
        }
        let id = FIRST + self.classes.len() as u32;
        self.classes.insert(id, class.into());
        if !name.is_empty() {
            self.labels.insert(id, name.into());
        }
        if !class.eq_ignore_ascii_case("AIObjective") {
            self.sets.insert(id, Vec::new());
        }
        Ok(id)
    }
    fn group(
        &mut self,
        parent: u32,
        mut tokens: &[&str],
        f: &mut Fields,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 8 {
            return Err("nested objective groups".into());
        }
        while let Some(i) = tokens.iter().position(|t| *t == "new") {
            let t = &tokens[i..];
            let class = *t.get(1).ok_or("missing AI class")?;
            let brace = t.iter().position(|x| *x == "{").ok_or("missing AI body")?;
            let end = brace + body_end(&t[brace..])?;
            let body = &t[brace + 1..end];
            tokens = &t[end + 1..];
            if !matches!(class, "SimGroup" | "AIObjective") {
                continue;
            }
            let name = if brace == 5 {
                t[3].trim_matches('"')
            } else {
                ""
            };
            let id = self.insert(class, name)?;
            self.sets.get_mut(&parent).unwrap().push(id);
            let end = body.iter().position(|t| *t == "new").unwrap_or(body.len());
            for field in body[..end].windows(4) {
                if field[1] == "=" && field[3] == ";" {
                    f.put(id, field[0], Text(field[2].trim_matches('"').into()));
                }
            }
            if class == "SimGroup" {
                self.group(id, body, f, depth + 1)?;
            }
        }
        Ok(())
    }
    pub fn name(&mut self, id: u32, name: &str) {
        if !name.is_empty() {
            self.labels.insert(id, name.into());
            self.names.insert(name.to_ascii_lowercase(), id);
        }
    }
    pub fn create(&mut self, class: &str, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        let name = fields
            .get("__name")
            .map(Val::text)
            .transpose()?
            .unwrap_or_default();
        let id = self.insert(class, &name)?;
        if class.eq_ignore_ascii_case("simset") {
            self.name(id, &name);
        }
        for (k, v) in fields {
            self.created.insert((id, k.into()), v);
        }
        Ok(Object(id))
    }
    pub fn field(&self, id: u32, key: &str) -> Val {
        self.created
            .get(&(id, key.into()))
            .cloned()
            .unwrap_or(Empty)
    }
    pub fn find(&self, name: &str) -> Option<u32> {
        self.names.get(&name.to_ascii_lowercase()).copied()
    }
    pub fn label(&self, id: u32) -> Val {
        self.labels.get(&id).cloned().map_or(Empty, Text)
    }
    pub fn call(&mut self, id: u32, name: &str, args: &[Val]) -> Result<Val, String> {
        match (name, args) {
            ("getname", []) => return Ok(self.label(id)),
            ("getclassname", []) => return Ok(Text(self.classes[&id].clone())),
            ("delete", []) => {
                self.created.retain(|(k, _), _| *k != id);
                return Ok(Empty);
            }
            _ => {}
        }
        let list = self
            .sets
            .get_mut(&id)
            .ok_or_else(|| format!("unknown AI object {id}.{name}"))?;
        match (name, args) {
            ("getcount", []) => return Ok(Num(list.len() as f32)),
            ("getobject", [Num(i)]) => {
                return Ok(Object(*list.get(*i as usize).ok_or("bad objective index")?))
            }
            ("clear", []) => list.clear(),
            ("add", [Object(child)]) => {
                if !list.contains(child) {
                    list.push(*child)
                }
            }
            _ => return Err(format!("unhandled objective {id}.{name} {args:?}")),
        }
        Ok(Empty)
    }
    #[cfg(test)]
    pub fn queue(&self, id: u32) -> &[u32] {
        &self.sets[&id]
    }
    pub fn sort(&mut self, id: u32, f: &Fields) -> Result<(), String> {
        let list = self.sets.get_mut(&id).ok_or("missing objective queue")?;
        let created = &self.created;
        list.sort_by_cached_key(|&id| {
            let weight = f
                .get(id, "weightlevel1")
                .or_else(|| created.get(&(id, "weightlevel1".into())))
                .and_then(|v| v.number().ok())
                .unwrap_or(0.);
            std::cmp::Reverse(weight as i32)
        });
        Ok(())
    }
}
pub(super) fn prepare(
    defs: &Definitions,
    h: &mut Host,
    f: &mut Fields,
    teams: &[&str],
) -> Result<(), String> {
    h.ai.name(ROOT, "MissionGroup");
    let mut authored = false;
    for team in 1..=2 {
        let team_group = group(teams, &format!("Team{team}"))?;
        let id = h.ai.insert("SimGroup", "AIObjectives")?;
        h.ai.name(id, &format!("missiongroup/teams/team{team}/aiobjectives"));
        if let Ok(body) = group(team_group, "AIObjectives") {
            h.ai.group(id, body, f, 0)?;
            authored |= !h.ai.sets[&id].is_empty();
        }
    }
    if !authored {
        Program::objects(defs, "practiceWeights", &[])?.run(h, f, &[])?;
        let build = Program::objects(defs, "Flag::AIobjectiveInit", &[])?;
        for (id, block) in h.blocks.clone() {
            if block == DATA {
                build.run(h, f, &[Object(DATA), Object(id)])?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn check_queues(map: &str, h: &Host, f: &Fields) {
    for team in 1..=2 {
        let Some(Object(queue)) = f.global_value(&format!("$ObjectiveQ[{team}]")) else {
            panic!("missing {map} queue")
        };
        let goals = h.ai.queue(*queue);
        assert_eq!(
            goals.len(),
            if map == "katabatic" {
                [52, 54][team - 1]
            } else {
                6
            }
        );
        let own = f.global_value(&format!("$TeamFlag[{team}]")).unwrap();
        let enemy = f.global_value(&format!("$TeamFlag[{}]", 3 - team)).unwrap();
        assert_eq!(f.global_value(&format!("$AITeamFlag[{team}]")), Some(own));
        let mut touches = Vec::new();
        for &id in goals {
            if h.ai
                .label(id)
                .text()
                .unwrap()
                .eq_ignore_ascii_case("AIOTouchObject")
            {
                let mode = f
                    .get(id, "mode")
                    .cloned()
                    .unwrap_or_else(|| h.ai.field(id, "mode"));
                touches.push((mode.text().unwrap(), f.get(id, "targetObjectId").unwrap()));
            }
        }
        assert_eq!(touches.len(), 4);
        for (mode, target) in [
            ("FlagGrab", enemy),
            ("FlagCapture", enemy),
            ("FlagDropped", enemy),
            ("FlagDropped", own),
        ] {
            assert!(
                touches.contains(&(mode.into(), target)),
                "{map} team {team} {mode}"
            );
        }
    }
}
