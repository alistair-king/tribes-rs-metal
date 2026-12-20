//! Feed practice combat results into the mission's own rank and scoring callbacks.
use super::*;
#[derive(Clone)]
pub(super) struct Peer {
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
            ("getdatablock", []) => return Ok(Object(ARMOUR)),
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
    drop: Program,
    reset_flag: Program,
    reset: Program,
    join: Program,
    leave: Program,
    killed: Program,
}
impl Host {
    pub(super) fn radius(&mut self, point: &Val, radius: f32, mask: u32) -> Result<(), String> {
        let center = crate::script::runtime::position_operand(point)?;
        self.search.clear();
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
            while !h.actors.is_empty() {
                let id = PEER + h.actors.len() as u32 - 1;
                let body = BODY + (id - PEER);
                if let Some(Object(flag)) = f.get(body, "holdingflag").cloned() {
                    self.reset_flag
                        .run(h, f, &[Object(GAME), Object(flag), Empty])?;
                }
                self.leave.run(h, f, &[Object(GAME), Object(id)])?;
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
                state: crate::targets::Actor {
                    death: None,
                    ..actor
                },
                image: None,
                timeout: None,
                overlap: Vec::new(),
            });
            f.put(id, "player", Object(BODY + i as u32));
            f.put(BODY + i as u32, "client", Object(id));
            f.put(id, "team", Num(actor.team as f32));
            let name = Text(format!("Practice {}", i + 1));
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
            if !prior {
                if let Some(hit) = actor.death {
                    self.score(h, f, PEER + i as u32, actor.center, hit)?;
                    if h.actors[i].image.is_some() {
                        self.drop
                            .run(h, f, &[Object(GAME), Object(BODY + i as u32)])?;
                    }
                }
            }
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
        let flag = if let Some(Object(body)) = f.get(victim, "player") {
            f.get(*body, "holdingflag").cloned().unwrap_or(Empty)
        } else {
            Empty
        };
        f.put(victim, "plyrDiedHoldingFlag", flag);
        f.put(victim, "plyrPointOfDeath", Vector(pos));
        self.killed.run(
            h,
            f,
            &[Object(GAME), Object(victim), killer, Num(kind), Empty],
        )?;
        Ok(())
    }
}
