//! AI objective groups from mission files and the optional stock editor builder.
use super::*;
use crate::targets::Objectives;

pub(in crate::script) const POLL_MS: u32 = 500;
pub(super) const LOOT: u32 = 100_000;
pub(super) const MINE: u32 = 1_000_000;
pub(super) const FIRST: u32 = 30000;
#[derive(Clone, Default)]
pub(super) struct Scene {
    pub enabled: bool,
    roles: Objectives,
    combat: bool,
    pub victims: BTreeMap<u32, (u32, u64)>,
    active: BTreeMap<u32, usize>,
    pub defaults: BTreeMap<u32, BTreeMap<String, u32>>,
    pub drops: BTreeMap<u32, (V, &'static str)>,
    pub blocked: Vec<(V, V)>,
    pub mines: BTreeMap<u32, V>,
    retire_repair: Option<Arc<Program>>,
    pub repair_ranges: BTreeMap<u32, f32>,
    pub objects: BTreeMap<u32, u32>,
    pub targets: BTreeMap<u32, u32>,
    pub engaging: std::collections::BTreeSet<u32>,
    pub engagement_ms: u32,
    pub concealed: bool,
    pub visible: std::collections::BTreeSet<(u32, u32)>,
    pub seen: BTreeMap<(u32, u32), u64>,
    pub graph: Option<Arc<super::nav::Graph>>,
    pub goals: BTreeMap<u32, (V, f32)>,
    pub idle: std::collections::BTreeSet<u32>,
    pub pending: Vec<u32>,
    elapsed: u32,
    roster: usize,
    queues: [u32; 2],
    free: Vec<u32>,
    names: BTreeMap<String, u32>,
    labels: BTreeMap<u32, String>,
    classes: BTreeMap<u32, String>,
    created: BTreeMap<(u32, String), Val>,
    sets: BTreeMap<u32, Vec<u32>>,
}
impl Scene {
    pub fn aim(&self, id: u32, f: &Fields) -> crate::targets::AimTarget {
        use crate::targets::AimTarget;
        if let Some(&mine) = self.objects.get(&id) {
            return if self.mines.contains_key(&mine) {
                AimTarget::Mine(mine - MINE)
            } else {
                AimTarget::Hold
            };
        }
        match self.targets.get(&id).copied() {
            Some(CLIENT) => AimTarget::Local,
            Some(other) if other >= PEER => AimTarget::Peer((other - PEER) as usize),
            _ if self.combat || matches!(f.get(id, "objectiveTask"), Some(Object(_))) => {
                AimTarget::Hold
            }
            _ => AimTarget::Local,
        }
    }

    fn insert(&mut self, class: &str, name: &str) -> Result<u32, String> {
        if self.classes.len() >= 2048 {
            return Err("CTF objective limit".into());
        }
        let id = self.free.pop().unwrap_or(FIRST + self.classes.len() as u32);
        self.classes.insert(id, class.into());
        if !name.is_empty() {
            self.labels.insert(id, name.into());
        }
        if !class.eq_ignore_ascii_case("AIObjective") {
            self.sets.insert(id, Vec::new());
        }
        Ok(id)
    }
    pub fn task(&mut self, name: &str) -> Result<u32, String> {
        self.insert("AITask", name)
    }
    pub fn on_remove(&self, task: u32) -> Option<Arc<Program>> {
        if self.table(task) == TECH {
            self.retire_repair.clone()
        } else {
            None
        }
    }
    pub fn table(&self, id: u32) -> u32 {
        match self.labels.get(&id).map(String::as_str) {
            Some(n) if n.eq_ignore_ascii_case("AIOTouchObject") => TOUCH,
            Some(n) if n.eq_ignore_ascii_case("AITouchObject") => TASK,
            Some(n) if n.eq_ignore_ascii_case("AIORepairObject") => REPAIR,
            Some(n) if n.eq_ignore_ascii_case("AIRepairObject") => TECH,
            Some(n) if n.eq_ignore_ascii_case("AIODefendLocation") => DEFEND,
            Some(n) if n.eq_ignore_ascii_case("AIDefendLocation") => GUARD,
            _ => id,
        }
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
        // All 351 AIObjective records across the seven authored CTF maps
        // serialize an absent issuer as -1. Empty compares equal to an
        // unassigned controller and would promote these to human commands.
        if class.eq_ignore_ascii_case("aiobjective") {
            self.created
                .insert((id, "issuedbyclientid".into()), Num(-1.));
        }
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
            ("setweightfreq" | "setmonitorfreq", [_])
                if self.classes.get(&id).is_some_and(|name| name == "AITask") =>
            {
                return Ok(Empty)
            }
            ("getname", []) => return Ok(self.label(id)),
            ("getclassname", []) => return Ok(Text(self.classes[&id].clone())),
            ("delete", []) => {
                if self.classes.remove(&id).is_none() {
                    return Err("missing AI object".into());
                }
                self.labels.remove(&id);
                self.names.retain(|_, v| *v != id);
                self.sets.remove(&id);
                for set in self.sets.values_mut() {
                    set.retain(|v| *v != id);
                }
                self.free.push(id);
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
    h.ai.retire_repair = Some(Arc::new(inventory::link(
        defs,
        "AIRepairObject::retire",
        &[],
    )?));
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
    // Practice vehicles are not registered as AI clients yet.
    f.global("$AIVehicleSet", Object(h.ai.insert("SimSet", "")?));
    Program::objects(defs, "practiceWeights", &[])?.run(h, f, &[])?;
    Program::objects(defs, "practiceTaskWeights", &[])?.run(h, f, &[])?;
    if !authored {
        // Use the supplied editor builder in memory only, leaving authored
        // queues and the original mission files untouched.
        let mut sources = BTreeMap::<&str, Vec<(u32, u32)>>::new();
        for (&id, &data) in &h.blocks {
            let class = match data {
                DATA => "Flag",
                INVENTORY => "StationInventory",
                _ => continue,
            };
            sources.entry(class).or_default().push((id, data));
        }
        for (&id, t) in &h.turrets {
            sources.entry("TurretData").or_default().push((id, t.data));
        }
        for (&id, (data, _)) in &h.sensor_data {
            sources.entry("Sensor").or_default().push((id, *data));
        }
        for &id in h.generators.keys() {
            sources
                .entry("Generator")
                .or_default()
                .push((id, GENERATOR));
        }
        for (class, objects) in sources {
            let build = Program::objects(defs, &format!("{class}::AIobjectiveInit"), &[])?;
            for (id, data) in objects {
                build.run(h, f, &[Object(data), Object(id)])?;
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
            match map {
                "katabatic" => [52, 54],
                "riverdance" => [20, 20],
                "minotaur" => [14, 14],
                "tombstone" => [28, 27],
                "dusttodust" => [7, 7],
                "beggarsrun" => [25, 25],
                "sanctuary" => [26, 32],
                "archipelago" => [30, 30],
                "dangerouscrossing_nef" => [22, 22],
                "raindance_nef" => [21, 21],
                "titan" => [25, 25],
                _ => panic!("missing queue check for {map}"),
            }[team - 1],
            "{map}"
        );
        for &id in goals {
            let issuer = f
                .get(id, "issuedByClientId")
                .cloned()
                .unwrap_or_else(|| h.ai.field(id, "issuedbyclientid"));
            assert_eq!(issuer.number().unwrap(), -1., "{map} objective {id}");
        }
        if !super::NAV_MAPS.contains(&map) {
            let assets = h
                .generators
                .keys()
                .chain(h.stations.keys())
                .chain(h.sensor_data.keys())
                .chain(h.turrets.keys())
                .filter(|&&id| f.get(id, "team") == Some(&Num(team as f32)))
                .copied()
                .collect::<std::collections::BTreeSet<_>>();
            let repairs = goals
                .iter()
                .filter(|&&id| h.ai.table(id) == REPAIR)
                .map(|&id| {
                    let Some(Object(t)) = f.get(id, "targetObjectId") else {
                        panic!("missing {map} repair target {id}")
                    };
                    assert!(!h.ai.label(*t).text().unwrap().is_empty());
                    *t
                })
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(assets, repairs, "{map} team {team}");
        }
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

const TOUCH: u32 = 9000;
const TASK: u32 = 9001;
const DEFEND: u32 = 9010;
const GUARD: u32 = 9011;
const REPAIR: u32 = 9020;
const TECH: u32 = 9021;
pub(super) struct Selection {
    assume: Program,
    monitor: Program,
    defend: Program,
    repair_assume: Program,
    repair_weight: Program,
    repair_monitor: Program,
    tasks: Vec<Task>,
    touch_weight: Program,
    guard_weight: Program,
    guard: Program,
    choose: Program,
    pub engagement: inventory::Engagement,
    unassign: Program,
}
struct Task {
    name: String,
    weight: Program,
    assume: Program,
    monitor: Program,
    retire: Program,
}
impl Selection {
    pub fn new(defs: &Definitions) -> Result<Self, String> {
        let link = |name: &str| {
            inventory::link(
                defs,
                name,
                &[
                    ("", TOUCH, "AIOTouchObject"),
                    ("", TASK, "AITouchObject"),
                    ("", DEFEND, "AIODefendLocation"),
                    ("", GUARD, "AIDefendLocation"),
                    ("", REPAIR, "AIORepairObject"),
                    ("", TECH, "AIRepairObject"),
                ],
            )
        };
        Ok(Self {
            assume: link("AITouchObject::assume")?,
            repair_assume: link("AIRepairObject::assume")?,
            repair_weight: link("AIRepairObject::weight")?,
            repair_monitor: link("AIRepairObject::monitor")?,
            defend: link("AIDefendLocation::assume")?,
            tasks: [
                "AIEngageTask",
                "AIEngageTurretTask",
                "AITauntCorpseTask",
                "AIDetectMineTask",
                "AIPickupItemTask",
            ]
            .into_iter()
            .map(|name| {
                Ok::<_, String>(Task {
                    name: name.to_ascii_lowercase(),
                    weight: link(&format!("{name}::weight"))?,
                    assume: link(&format!("{name}::assume"))?,
                    monitor: link(&format!("{name}::monitor"))?,
                    retire: link(&format!("{name}::retire"))?,
                })
            })
            .collect::<Result<_, _>>()?,
            touch_weight: link("AITouchObject::weight")?,
            guard_weight: link("AIDefendLocation::weight")?,
            guard: link("AIDefendLocation::monitor")?,
            monitor: link("AITouchObject::monitor")?,
            choose: link("AIChooseObjective")?,
            engagement: inventory::Engagement::new(defs)?,
            unassign: link("AIUnassignClient")?,
        })
    }
    pub fn clear(&self, h: &mut Host, f: &mut Fields, id: u32) -> Result<(), String> {
        if matches!(f.get(id, "objective"), Some(Object(_))) {
            self.unassign.run(h, f, &[Object(id)])?;
        }
        self.retire(h, f, id)?;
        h.ai.victims.remove(&id);
        f.put(id, "shouldEngage", Num(-1.));
        h.ai.targets.remove(&id);
        h.ai.engaging.remove(&id);
        h.ai.roster = 0;
        Ok(())
    }
    pub fn prepare(
        &self,
        h: &mut Host,
        f: &mut Fields,
        c: &crate::combat::Combat,
        ms: u32,
    ) -> Result<(), String> {
        h.ai.combat = c.range.armed && c.range.objectives();
        if !h.ai.combat || h.actors.is_empty() {
            return Ok(());
        }
        let weigh = h.ai.roster != h.actors.len() || h.ai.elapsed.saturating_add(ms) >= POLL_MS;
        if weigh || h.ai.engagement_ms.saturating_add(ms) >= POLL_MS {
            self.engagement.observe(h, f, c)?;
        }
        if !weigh {
            return Ok(());
        }
        let ai = &mut h.ai;
        let Some(Object(items)) = f.global_value("$AIItemSet") else {
            return Err("missing scripted AI item set".into());
        };
        let items = ai.sets.get_mut(items).ok_or("missing AI items")?;
        items.clear();
        items.extend(ai.drops.keys().copied());
        ai.mines.clear();
        let Some(Object(set_id)) = f.global_value("$AIDeployedMineSet") else {
            return Err("missing scripted mine set".into());
        };
        let set = ai.sets.get_mut(set_id).ok_or("missing deployed mine set")?;
        set.clear();
        for (serial, center) in c.deployed_mines() {
            let id = MINE + serial;
            ai.mines.insert(id, center);
            set.push(id);
        }
        let suit = inventory::SUIT + c.player_profile as u32;
        for gun in crate::combat::Weapon::ALL {
            f.put(
                PLAYER,
                &format!("inv[{}]", gun.item()),
                Num(c.carries(gun) as u8 as f32),
            );
            if let Text(ammo) = h.items.field(gun.image(), "ammo") {
                f.put(
                    PLAYER,
                    &format!("inv[{ammo}]"),
                    Num(c.ammo[gun as usize] as f32),
                );
                let key = format!("max[{ammo}]");
                if let Some(value) = f.get(suit, &key).cloned() {
                    f.put(ARMOUR, &key, value);
                }
            }
        }
        f.put(
            PLAYER,
            "inv[EnergyPack]",
            Num((c.worn_pack == Some(crate::settings::Pack::Energy)) as u8 as f32),
        );
        Ok(())
    }
    pub fn sight(&self, h: &mut Host, world: &crate::collision::World, ms: u32, concealed: bool) {
        if !h.ai.enabled
            || (h.ai.roster == h.actors.len() && h.ai.elapsed.saturating_add(ms) < POLL_MS)
        {
            return;
        }
        h.ai.visible.clear();
        h.ai.blocked.clear();
        h.ai.concealed = concealed;
        let now = h.timers.now_ms();
        for (i, peer) in h.actors.iter().enumerate() {
            if peer.state.death.is_some() {
                continue;
            }
            let eye = peer.state.center;
            for &(item, _) in h.ai.drops.values() {
                if world
                    .cast_masked(
                        eye,
                        item - eye,
                        0,
                        crate::collision::TERRAIN | crate::collision::INTERIOR,
                    )
                    .is_some()
                {
                    h.ai.blocked.push((eye, item));
                }
            }
            let mut observe = |id, center| {
                let key = (PEER + i as u32, id);
                if world.cast(eye, center - eye).is_none() {
                    h.ai.visible.insert(key);
                    h.ai.seen.insert(key, now);
                }
            };
            if !h.dead && h.team != peer.state.team as u32 {
                observe(CLIENT, h.center);
            }
            for (j, other) in h.actors.iter().enumerate() {
                if other.state.team != peer.state.team && other.state.death.is_none() {
                    observe(PEER + j as u32, other.state.center);
                }
            }
        }
    }
    pub fn roles(&self, h: &mut Host, f: &mut Fields, roles: Objectives) -> Result<(), String> {
        if h.ai.roles != roles {
            for id in PEER..PEER + h.actors.len() as u32 {
                self.clear(h, f, id)?;
            }
            h.ai.roles = roles;
            for queue in h.ai.queues {
                if queue != 0 {
                    h.ai.call(queue, "delete", &[])?;
                }
            }
            h.ai.queues = [0; 2];
            h.ai.pending.clear();
            h.ai.visible.clear();
            h.ai.seen.clear();
        }
        Ok(())
    }
    fn retire(&self, h: &mut Host, f: &mut Fields, id: u32) -> Result<(), String> {
        if let Some(index) = h.ai.active.remove(&id) {
            let task = &self.tasks[index];
            let handle = h.ai.defaults[&id][&task.name];
            task.retire.run(h, f, &[Object(handle), Object(id)])?;
            h.ai.engaging.remove(&id);
            h.ai.targets.remove(&id);
            h.ai.idle.remove(&id);
            h.ai.goals.remove(&id);
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn focus_repair(&self, h: &mut Host, f: &mut Fields, target: u32) {
        let q = h.ai.queues[1];
        let goals =
            h.ai.queue(q)
                .iter()
                .copied()
                .filter(|&id| {
                    h.ai.table(id) == REPAIR && f.get(id, "targetObjectId") == Some(&Object(target))
                })
                .collect::<Vec<_>>();
        assert_eq!(goals.len(), 1);
        self.clear(h, f, PEER).unwrap();
        h.ai.sets.insert(q, goals);
    }
    #[cfg(test)]
    pub fn check_retaliation(&self, h: &mut Host, f: &mut Fields, task: u32, id: u32) {
        let t = self
            .tasks
            .iter()
            .find(|t| t.name == "aiengageturrettask")
            .unwrap();
        let args = [Object(task), Object(PEER)];
        t.weight.run(h, f, &args).unwrap();
        assert_eq!(f.get(task, "engageTurret"), Some(&Object(id)));
        let immediate = f.get(task, "taskWeight").cloned().unwrap();
        assert_eq!(
            Some(&immediate),
            f.global_value("$AIWeightReturnTurretFire")
        );
        h.timers.advance(5000).for_each(drop);
        t.weight.run(h, f, &args).unwrap();
        assert_eq!(
            f.get(task, "taskWeight"),
            f.global_value("$AIWeightDestroyTurret")
        );
    }

    fn run_default(
        &self,
        h: &mut Host,
        f: &mut Fields,
        id: u32,
        objective: Option<u32>,
    ) -> Result<bool, String> {
        let weight = |f: &Fields, t| {
            f.get(t, "taskWeight")
                .and_then(|v| v.number().ok())
                .unwrap_or(0.)
        };
        let mut best = objective.map_or(0., |t| weight(f, t));
        let mut winner = None;
        if h.ai.combat {
            for (index, task) in self.tasks.iter().enumerate() {
                let Some(&handle) = h.ai.defaults.get(&id).and_then(|m| m.get(&task.name)) else {
                    continue;
                };
                let args = [Object(handle), Object(id)];
                task.weight.run(h, f, &args)?;
                let value = weight(f, handle);
                if value > best {
                    best = value;
                    winner = Some((index, args));
                }
            }
        } else {
            f.put(id, "shouldEngage", Num(-1.));
        }
        let Some((index, args)) = winner else {
            self.retire(h, f, id)?;
            return Ok(false);
        };
        let task = &self.tasks[index];
        if h.ai.active.get(&id) != Some(&index) {
            self.retire(h, f, id)?;
            if let Some(handle) = objective {
                if let Some(callback) = h.ai.on_remove(handle) {
                    callback.run(h, f, &[Object(handle), Object(id)])?;
                }
            }
            task.assume.run(h, f, &args)?;
            h.ai.active.insert(id, index);
        }
        task.monitor.run(h, f, &args)?;
        Ok(true)
    }
    fn monitor(&self, h: &mut Host, f: &mut Fields, task: u32, id: u32) -> Result<(), String> {
        let (weight, monitor) = if h.ai.table(task) == TECH {
            (&self.repair_weight, &self.repair_monitor)
        } else if h.ai.table(task) == GUARD {
            (&self.guard_weight, &self.guard)
        } else {
            (&self.touch_weight, &self.monitor)
        };
        let args = [Object(task), Object(id)];
        weight.run(h, f, &args)?;
        if !self.run_default(h, f, id, Some(task))? {
            monitor.run(h, f, &args)?;
        }
        Ok(())
    }
    pub fn update(&self, h: &mut Host, f: &mut Fields, ms: u32) -> Result<(), String> {
        if !h.ai.enabled || h.actors.is_empty() {
            return Ok(());
        }
        h.ai.elapsed = h.ai.elapsed.saturating_add(ms);
        if h.ai.roster == h.actors.len() && h.ai.elapsed < POLL_MS {
            return Ok(());
        }
        h.ai.elapsed = 0;
        h.ai.roster = h.actors.len();
        h.ai.pending
            .extend((PEER..PEER + h.actors.len() as u32).rev());
        let mut remaining = h.actors.len() * 5;
        while let Some(id) = h.ai.pending.pop() {
            if remaining == 0 {
                return Err("AI reassignment limit".into());
            }
            remaining -= 1;
            let i = (id - PEER) as usize;
            let actor = h.actors[i].state;
            if actor.death.is_some() {
                continue;
            }
            let team = actor.team as usize;
            if !(1..=2).contains(&team) {
                continue;
            }
            // Practice restricts the available roles. The original queue and
            // its priorities remain intact when the user changes mode.
            if h.ai.queues[team - 1] == 0 {
                let Some(Object(q)) = f.global_value(&format!("$ObjectiveQ[{team}]")) else {
                    return Err("missing objective queue".into());
                };
                let goals =
                    h.ai.queue(*q)
                        .iter()
                        .copied()
                        .filter(|&id| {
                            let class = h.ai.table(id);
                            if class == TOUCH {
                                return h.ai.roles != Objectives::Defence;
                            }
                            if h.ai.roles == Objectives::Flags {
                                return false;
                            }
                            let target = f
                                .get(id, "targetObjectId")
                                .cloned()
                                .unwrap_or_else(|| h.ai.field(id, "targetObjectId"));
                            let Object(t) = target else { return false };
                            match class {
                                REPAIR => h.repair_points.contains_key(&t),
                                DEFEND => {
                                    h.blocks.get(&t) == Some(&DATA) || h.generators.contains_key(&t)
                                }
                                _ => false,
                            }
                        })
                        .collect();
                let id = h.ai.insert("AIObjectiveQ", "")?;
                h.ai.sets.insert(id, goals);
                h.ai.queues[team - 1] = id;
            }
            if let Some(Object(task)) = f.get(id, "objectiveTask").cloned() {
                self.monitor(h, f, task, id)?;
                if !matches!(f.get(id, "objectiveTask"), Some(Object(_))) {
                    continue;
                }
            }
            let queue = h.ai.queues[team - 1];
            self.choose.run(h, f, &[Object(id), Object(queue)])?;
            if let Some(Object(task)) = f.get(id, "objectiveTask").cloned() {
                if f.get(task, "buyInvTime").is_none() {
                    let assume = if h.ai.table(task) == TECH {
                        &self.repair_assume
                    } else if h.ai.table(task) == GUARD {
                        &self.defend
                    } else {
                        &self.assume
                    };
                    assume.run(h, f, &[Object(task), Object(id)])?;
                    self.monitor(h, f, task, id)?;
                }
            } else {
                self.run_default(h, f, id, None)?;
            }
        }
        Ok(())
    }
}
