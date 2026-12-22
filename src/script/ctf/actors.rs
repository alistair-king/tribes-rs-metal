//! Feed practice combat results into the mission's own rank and scoring callbacks.
use super::*;
#[derive(Clone)]
pub(super) struct Peer {
    pub human: bool,
    pub aim: V,
    pub repair: crate::movement::repair::Session,
    pub purchased: bool,
    pub switched: bool,
    pub spawned: bool,
    pub suit: Option<usize>,
    pub route: super::nav::Route,
    pub state: crate::targets::Actor,
    pub timeout: Option<u32>,
    pub overlap: Vec<u32>,
    image: Option<Val>,
}
impl Peer {
    pub fn call(&mut self, id: u32, key: &str, args: &[Val]) -> Result<Val, String> {
        let V(x, y, z) = self.state.center;
        let V(w, d, h) = self.state.half;
        match (key, args) {
            ("ismounted", []) => return Ok(Num(0.)),
            ("getstate", []) => {
                return Ok(Text(
                    if self.state.death.is_some() {
                        "Dead"
                    } else {
                        "Move"
                    }
                    .into(),
                ))
            }
            ("getworldboxcenter", []) => {
                return Ok(crate::script::runtime::vector_text(self.state.center))
            }
            ("getworldbox", []) => {
                return Ok(Text(format!(
                    "{} {} {} {} {} {}",
                    x - w,
                    y - d,
                    z - h,
                    x + w,
                    y + d,
                    z + h
                )))
            }
            ("geteyevector", []) if self.human => return Ok(Vector(self.aim)),
            ("getvelocity", []) => return Ok(Vector(self.state.velocity)),
            ("gettarget", []) => return Ok(Num(id as f32)),
            ("mountimage", [_, slot, _, _]) => self.image = Some(slot.clone()),
            ("unmountimage", [slot]) if self.image.as_ref() == Some(slot) => self.image = None,
            ("scopewhensensorvisible", [_]) => {}
            _ => return Err(format!("unknown practice flag operation {key} {args:?}")),
        }
        Ok(Empty)
    }
}
pub(super) struct Rules {
    end_thread: Program,
    pub selection: ai::Selection,
    respawn: Program,
    pub damaged: Program,
    pub(super) spawn: Program,
    pub(super) clear_inventory: Program,
    drop: Program,
    reset_flag: Program,
    reset: Program,
    join: Program,
    leave: Program,
    killed: Program,
    announce: Program,
    cry: Program,
}
impl Host {
    pub(super) fn radius(&mut self, point: &Val, radius: f32, mask: u32) -> Result<(), String> {
        let center = crate::script::runtime::position_operand(point)?;
        self.search.clear();
        if mask & crate::collision::PLAYER_MASK != 0 {
            if !self.dead && (self.center - center).length() <= radius {
                self.search.push(PLAYER);
            }
            for (i, p) in self.actors.iter().enumerate() {
                if p.state.death.is_none() && (p.state.center - center).length() <= radius {
                    self.search.push(BODY + i as u32);
                }
            }
        }
        if mask & crate::collision::STATIC != 0 {
            self.search.extend(
                self.generators
                    .iter()
                    .filter_map(|(&id, &p)| ((p - center).length() <= radius).then_some(id)),
            );
        }
        if mask & crate::collision::ITEM_MASK != 0 {
            for (&id, &block) in &self.blocks {
                if block == DATA && self.hidden.get(&id) != Some(&true) {
                    let p = crate::script::runtime::position_operand(&Text(
                        self.transforms[&id].clone(),
                    ))?;
                    if (p - center).length() <= radius {
                        self.search.push(id)
                    }
                }
            }
        }
        Ok(())
    }
}
impl Rules {
    pub fn new(defs: &Definitions) -> Result<Self, String> {
        let link = |name| {
            Program::objects(
                defs,
                name,
                &[
                    ("Game", GAME, "CTFGame DefaultGame"),
                    ("MissionGroup", ROOT, "SimGroup"),
                ],
            )
        };
        Ok(Self {
            end_thread: link("AIEndMessageThread")?,
            selection: ai::Selection::new(defs)?,
            respawn: link("CTFGame::onAIRespawn")?,
            damaged: link("DefaultGame::onClientDamaged")?,
            spawn: inventory::link(defs, "DefaultGame::playerSpawned", &[])?,
            clear_inventory: inventory::link(defs, "ShapeBase::clearInventory", &[])?,

            reset: link("CTFGame::resetScore")?,
            reset_flag: Program::objects(
                defs,
                "CTFGame::flagReturn",
                &[
                    ("Game", GAME, "CTFGame"),
                    ("MissionGroup", ROOT, "SimGroup"),
                    ("", STAND_DATA, "ExteriorFlagStand"),
                ],
            )?,
            drop: Program::objects(
                defs,
                "CTFGame::dropFlag",
                &[
                    ("Game", GAME, "CTFGame"),
                    ("MissionGroup", ROOT, "SimGroup"),
                    ("", DATA, "Flag"),
                    ("", PLAYER, "ShapeBase"),
                ],
            )?,
            join: link("DefaultGame::populateTeamRankArray")?,
            leave: link("DefaultGame::removeFromTeamRankArray")?,
            cry: link("playDeathCry")?,
            announce: link("DefaultGame::displayDeathMessages")?,
            killed: link("CTFGame::updateKillScores")?,
        })
    }
    pub fn sync(
        &self,
        h: &mut Host,
        f: &mut Fields,
        c: &crate::combat::Combat,
        pos: V,
    ) -> Result<(), String> {
        let roster = || c.range.roster();
        if h.actors.len() > roster().len()
            || roster()
                .zip(&h.actors)
                .any(|(a, old)| a.team != old.state.team)
        {
            h.ai.victims.clear();
            h.ai.seen.clear();
            h.ai.visible.clear();
            // Rebuilding the roster reuses client IDs. Retire any pending speakers first.
            if let Some(thread) = f.global_value("$AIMsgThreadId").cloned() {
                h.timers
                    .cancel_action(Action::CtfRadio(thread.number()? as u32));
                self.end_thread.run(h, f, &[thread])?;
            }
            while !h.actors.is_empty() {
                let id = PEER + h.actors.len() as u32 - 1;
                let body = BODY + (id - PEER);
                self.selection.clear(h, f, id)?;
                if let Some(tasks) = h.ai.defaults.remove(&id) {
                    for task in tasks.into_values() {
                        f.take_object(task);
                        h.ai.call(task, "delete", &[])?;
                    }
                }
                if let Some(Object(flag)) = f.get(body, "holdingflag").cloned() {
                    self.reset_flag
                        .run(h, f, &[Object(GAME), Object(flag), Empty])?;
                }
                self.leave.run(h, f, &[Object(GAME), Object(id)])?;
                h.chat.cancel(&mut h.timers, id, body);
                h.timers.cancel_action(Action::CtfBoundary(body));
                f.take_object(body);
                h.targets.remove(&body);
                f.take_object(id);
                h.actors.pop();
            }
        }
        for (i, actor) in roster().enumerate().skip(h.actors.len()) {
            let id = PEER + i as u32;
            h.actors.push(Peer {
                human: c.range.human.is_some(),
                repair: Default::default(),
                purchased: false,
                switched: false,
                spawned: false,
                suit: None,
                route: Default::default(),
                state: crate::targets::Actor {
                    death: None,
                    ..actor
                },
                aim: V::default(),
                image: None,
                timeout: None,
                overlap: Vec::new(),
            });
            f.put(id, "voiceTag", Text("male1".into()));
            f.put(id, "voicePitch", Num(1.));
            f.put(id, "spawnTime", Num(h.timers.now_ms() as f32));
            f.put(id, "target", Object(BODY + i as u32));
            f.put(id, "player", Object(BODY + i as u32));
            f.put(BODY + i as u32, "client", Object(id));
            f.put(id, "team", Num(actor.team as f32));
            let name = Text(
                c.range
                    .human
                    .clone()
                    .unwrap_or_else(|| format!("Practice {}", i + 1)),
            );
            f.put(id, "sex", Text("Male".into()));
            f.put(id, "name", name.clone());
            f.put(id, "nameBase", name);
            for p in [&self.reset, &self.join] {
                p.run(h, f, &[Object(GAME), Object(id)])?;
            }
        }
        for (i, actor) in roster().enumerate() {
            let prior = std::mem::replace(&mut h.actors[i].state, actor)
                .death
                .is_some();
            if prior && actor.death.is_none() {
                h.ai.victims.retain(|_, (body, _)| *body != BODY + i as u32);
            }
            // Keep the separate stationary and lane targets on their range kits.
            // A CTF participant receives its scripted loadout once per life.
            if actor.death.is_none() && c.range.objectives() && !h.actors[i].spawned {
                f.put(PEER + i as u32, "spawnTime", Num(h.timers.now_ms() as f32));
                let body = Object(BODY + i as u32);
                self.clear_inventory
                    .run(h, f, std::slice::from_ref(&body))?;
                self.spawn.run(h, f, &[Object(GAME), body])?;
                if !h.actors[i].human {
                    self.respawn
                        .run(h, f, &[Object(GAME), Object(PEER + i as u32)])?;
                }
                h.actors[i].spawned = true;
                h.actors[i].purchased = true;
            }
            if !prior {
                if let Some(hit) = actor.death {
                    h.actors[i].spawned = false;
                    self.selection.clear(h, f, PEER + i as u32)?;
                    self.score(h, f, PEER + i as u32, actor.center, hit)?;
                    if h.actors[i].image.is_some() {
                        self.drop
                            .run(h, f, &[Object(GAME), Object(BODY + i as u32)])?;
                    }
                }
            }
        }
        if h.dead && c.status.health > 0. {
            h.ai.victims.retain(|_, (body, _)| *body != PLAYER);
        }
        if !h.dead && c.status.health <= 0. {
            if let Some(hit) = c.death_score() {
                self.score(h, f, CLIENT, pos, hit)?;
            }
        }
        Ok(())
    }
    pub(super) fn score(
        &self,
        h: &mut Host,
        f: &mut Fields,
        victim: u32,
        pos: V,
        (kind, killer): (f32, Option<usize>),
    ) -> Result<(), String> {
        let killer = match killer {
            None => Object(CLIENT),
            Some(i) if i < h.actors.len() => Object(PEER + i as u32),
            _ => Num(0.),
        };
        h.ai.targets.retain(|_, target| *target != victim);
        let flag = if let Some(Object(body)) = f.get(victim, "player") {
            if let Object(id) = killer {
                if id != CLIENT && id != victim {
                    h.ai.victims.insert(id, (*body, h.timers.now_ms()));
                }
            }
            f.get(*body, "holdingflag").cloned().unwrap_or(Empty)
        } else {
            Empty
        };
        f.put(victim, "plyrDiedHoldingFlag", flag);
        f.put(victim, "plyrPointOfDeath", Vector(pos));
        if let Some(body @ Object(_)) = f.get(victim, "player").cloned() {
            self.cry.run(h, f, &[body])?;
        }
        let args = [Object(GAME), Object(victim), killer, Num(kind), Empty];
        let start = h.requests.len();
        self.announce.run(h, f, &args)?;
        for (_, name, _) in &mut h.requests[start..] {
            if name == "messageall" {
                *name = "deathmessage".into();
            }
        }
        self.killed.run(h, f, &args)?;
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn check_selection(
    defs: &Definitions,
    mut h: Host,
    mut f: Fields,
    map: &str,
) -> Result<(), String> {
    let selection = ai::Selection::new(defs)?;
    assert!(!h.ai.enabled);

    for i in 0..4 {
        let team = 1 + i % 2;
        h.actors.push(Peer {
            human: false,
            repair: Default::default(),
            purchased: false,
            switched: false,
            spawned: false,
            suit: None,
            route: Default::default(),
            state: crate::targets::Actor {
                armour: i as usize % 3,
                team: team as u8,
                center: V::default(),
                half: V::default(),
                velocity: V::default(),
                death: None,
            },
            aim: V::default(),
            image: None,
            timeout: None,
            overlap: vec![],
        });
        f.put(PEER + i, "target", Object(BODY + i));
        f.put(PEER + i, "player", Object(BODY + i));
        f.put(PEER + i, "team", Num(team as f32));
        f.put(PEER + i, "name", Text(format!("Runner {i}")));
    }
    selection.update(&mut h, &mut f, 500)?;
    assert!(h.ai.goals.is_empty());
    h.call(None, "aisystemenabled", &[Num(1.)])?;
    selection.update(&mut h, &mut f, 500)?;
    selection.update(&mut h, &mut f, 500)?;
    if map == "beggarsrun" {
        inventory::check_cycle(defs, h.clone(), f.clone())?;
        assert!((0..4).all(|i| !matches!(f.get(PEER + i, "objectiveTask"), Some(Object(_)))));
        for i in 0..4 {
            f.put(BODY + i, "inv[EnergyPack]", Num(1.));
        }
        selection.update(&mut h, &mut f, 500)?;
        selection.update(&mut h, &mut f, 500)?;
    }
    for i in 0..2 {
        let Some(Object(task)) = [PEER + i, PEER + i + 2]
            .into_iter()
            .filter_map(|id| f.get(id, "objectiveTask"))
            .find(|v| matches!(v, Object(_)))
        else {
            return Err(format!("no initial task team {}", i + 1));
        };
        assert_eq!(f.get(*task, "mode"), Some(&Text("FlagGrab".into())));
        assert_eq!(
            f.get(*task, "targetObject"),
            f.global_value(&format!("$TeamFlag[{}]", 2 - i))
        );
    }
    selection.roles(&mut h, &mut f, crate::targets::Objectives::Defence)?;
    for _ in 0..4 {
        selection.update(&mut h, &mut f, 500)?;
    }
    for team in 1..=2 {
        let home = f.global_value(&format!("$TeamFlag[{team}]")).unwrap();
        let assigned = (0..4).any(|i| {
            let Some(Object(task)) = f.get(PEER + i, "objectiveTask") else {
                return false;
            };
            f.get(*task, "targetObject") == Some(home) && h.actors[i as usize].state.team == team
        });
        assert!(assigned, "no defenders {map} {team}");
    }
    // The direct CTF match spawns light armour. Beggars Run requires LIGHT for team one flag defence.
    for actor in &mut h.actors {
        actor.state.armour = 0;
    }
    selection.roles(&mut h, &mut f, crate::targets::Objectives::Match)?;
    for _ in 0..4 {
        selection.update(&mut h, &mut f, 500)?;
    }
    // Selection order differs by mission. Each team should send a runner
    // and keep a defender, including location-only defence objectives.
    for team in 1..=2 {
        let enemy = f.global_value(&format!("$TeamFlag[{}]", 3 - team)).unwrap();
        let tasks = h
            .actors
            .iter()
            .enumerate()
            .filter(|(_, actor)| actor.state.team == team)
            .filter_map(|(i, _)| {
                let Object(task) = f.get(PEER + i as u32, "objectiveTask")? else {
                    return None;
                };
                Some(*task)
            })
            .collect::<Vec<_>>();
        assert!(
            tasks
                .iter()
                .any(|&t| f.get(t, "mode") == Some(&Text("FlagGrab".into()))
                    && f.get(t, "targetObject") == Some(enemy)),
            "missing runner {map} team {team}"
        );
        assert!(
            tasks.iter().any(|&t| h
                .ai
                .label(t)
                .text()
                .unwrap()
                .eq_ignore_ascii_case("AIDefendLocation")),
            "missing defender {map} team {team}"
        );
    }
    selection.roles(&mut h, &mut f, crate::targets::Objectives::Flags)?;
    for i in 0..4 {
        selection.clear(&mut h, &mut f, PEER + i)?;
    }
    Ok(())
}
