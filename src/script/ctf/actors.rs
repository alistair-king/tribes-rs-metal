//! Feed practice combat results into the mission's own rank and scoring callbacks.
use super::*;
pub(super) struct Rules {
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
            || roster().zip(&h.actors).any(|(a, old)| a.team != old.0)
        {
            while !h.actors.is_empty() {
                let id = PEER + h.actors.len() as u32 - 1;
                self.leave.run(h, f, &[Object(GAME), Object(id)])?;
                f.take_object(id);
                h.actors.pop();
            }
        }
        for (i, actor) in roster().enumerate().skip(h.actors.len()) {
            let id = PEER + i as u32;
            h.actors.push((actor.team, false));
            f.put(id, "team", Num(actor.team as f32));
            let name = Text(format!("Practice {}", i + 1));
            f.put(id, "name", name.clone());
            f.put(id, "nameBase", name);
            for p in [&self.reset, &self.join] {
                p.run(h, f, &[Object(GAME), Object(id)])?;
            }
        }
        for (i, actor) in roster().enumerate() {
            let prior = std::mem::replace(&mut h.actors[i].1, actor.death.is_some());
            if !prior {
                if let Some(hit) = actor.death {
                    self.score(h, f, PEER + i as u32, actor.center, hit)?;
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
        let flag = if victim == CLIENT {
            f.get(PLAYER, "holdingflag").cloned().unwrap_or(Empty)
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
