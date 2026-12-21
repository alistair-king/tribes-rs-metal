//! Script-owned mine timers, radius queries and destruction.
use super::{Combat, Thrown, CLIENT, PLAYER, UP, V};
use super::{Grenades, Kind, World};
use crate::combat::Hit;
use crate::{
    script::{
        events::{Action, Events},
        runtime::{vector_text, Native, Val},
    },
    settings::{Blast, HandGrenade},
};
use Val::*;

pub(super) enum Trigger {
    Timer,
    Contact(u32),
    Damage(Hit),
}
impl Grenades {
    pub(in crate::combat) fn hit_mine(&mut self, index: usize, hit: Hit) {
        self.items[index].pending.push_back(Trigger::Damage(hit));
    }
}

const ITEM: u32 = 3;
const DATA: u32 = 7;

struct Host<'a> {
    p: V,
    v: V,
    mines: (&'a [V], usize),
    players: Vec<(V, V)>,
    events: &'a mut Events,
    results: Vec<u32>,
    deploy: bool,
    sound: bool,
    destroy: bool,
    blast: Option<Blast>,
    messages: Vec<Vec<Val>>,
}
impl Native for Host<'_> {
    fn lookup(&self, k: &str) -> Result<Val, String> {
        match k {
            "minedeployed" | "minedeploysound" | "destroyed" => Ok(Text(k.into())),
            _ => crate::collision::type_mask(k)
                .map(|n| Num(n as f32))
                .ok_or_else(|| format!("unknown mine symbol {k}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(PLAYER | 50..=99), "getclassname", []) => return Ok(Text("Player".into())),
            (Some(ITEM), "getvelocity", []) => return Ok(vector_text(self.v)),
            (Some(ITEM), "getworldboxcenter" | "getposition" | "gettransform", []) => {
                return Ok(Vector(self.p))
            }
            (Some(i), "getdatablock", []) if i == ITEM || i >= 100 => return Ok(Object(DATA)),
            (Some(DATA), "getname", []) => return Ok(Text("MineDeployed".into())),
            (None, "initcontainerradiussearch", [Vector(p), Num(r), Num(mask)]) if *p == self.p => {
                self.results.clear();
                if *mask as u32 & crate::collision::ITEM_MASK != 0 {
                    for (i, q) in self.mines.0.iter().enumerate() {
                        if (*q - self.p).length() <= *r {
                            self.results.push(if i == self.mines.1 {
                                ITEM
                            } else {
                                100 + i as u32
                            })
                        }
                    }
                }
                if *mask as u32 & crate::collision::PLAYER_MASK != 0 {
                    for (i, (q, h)) in self.players.iter().enumerate() {
                        let d = *q - self.p;
                        if V(
                            (d.0.abs() - h.0).max(0.),
                            (d.1.abs() - h.1).max(0.),
                            (d.2.abs() - h.2).max(0.),
                        )
                        .length()
                            <= *r
                        {
                            self.results.push(50 + i as u32)
                        }
                    }
                }
            }
            (None, "containersearchnext", []) => {
                return Ok(self.results.pop().map_or(Num(0.), Object))
            }
            (None, "schedule", [Num(ms), Object(ITEM), Text(method), Object(ITEM), rest @ ..]) => {
                let event = match (method.to_ascii_lowercase().as_str(), rest) {
                    ("armdeployedmine", []) => Action::MineArm,
                    ("minecheckvicinity", []) => Action::MineCheck,
                    ("deployminecheck", [Object(PLAYER)]) => Action::MineDeploy,
                    ("explodemine", [v]) => Action::MineExplode(v.truth()),
                    _ => return Err(format!("unknown mine schedule {method}")),
                };
                return self.events.schedule(*ms, event);
            }
            (Some(ITEM), "schedule", [Num(ms), Text(m)]) if m.eq_ignore_ascii_case("delete") => {
                return self.events.schedule(*ms, Action::Delete)
            }
            (Some(ITEM), "playthread", [Num(0.), Text(thread)])
                if thread.eq_ignore_ascii_case("deploy") =>
            {
                self.deploy = true
            }
            (None, "clientgroup.getcount", []) => return Ok(Num(1.)),
            (None, "clientgroup.getobject", [Num(0.)]) => return Ok(Object(CLIENT)),
            (Some(CLIENT), "play3d", [Text(s), Vector(_)])
                if s.eq_ignore_ascii_case("MineDeploySound") =>
            {
                self.sound = true
            }
            (None, "aideploymine", [Object(ITEM)]) => {}
            (None, "messageclient", [Object(CLIENT), _, Text(_)]) => {
                self.messages.push(args.to_vec())
            }
            (Some(ITEM), "setdamagestate", [Text(s)]) if s.eq_ignore_ascii_case("Destroyed") => {
                self.destroy = true
            }
            (
                None,
                "radiusexplosion",
                [Object(ITEM), Vector(p), Num(radius), Num(damage), Num(kick), Object(PLAYER), Num(_)],
            ) if *p == self.p => {
                self.blast = Some(Blast {
                    radius: *radius,
                    damage: *damage,
                    kick: *kick,
                })
            }
            _ => return Err(format!("unbound mine operation {id:?} {name} {args:?}")),
        }
        Ok(Empty)
    }
}
impl Combat {
    pub(super) fn mine_step(
        &mut self,
        g: &mut Thrown,
        trigger: Trigger,
        mines: (&[V], usize),
        eye: V,
        rules: &HandGrenade,
    ) -> Result<Option<Blast>, String> {
        let cfg = &rules.mine_scripts;
        let team = self.range.team(None);
        let key = format!("$TeamDeployedCount[{team},MineDeployed]");
        let f = &mut g.fields;
        let actions = if !matches!(trigger, Trigger::Timer) {
            vec![]
        } else if let Some(ms) = g.events.remaining() {
            g.events.advance(ms).collect::<Vec<_>>()
        } else {
            for &(key, n) in &cfg.params {
                f.put(DATA, key, Num(n))
            }
            f.put(ITEM, "team", Num(team.into()));
            f.put(ITEM, "sourceobject", Object(PLAYER));
            f.put(ITEM, "boom", Empty);
            f.put(ITEM, "nodamage", Empty);
            f.put(PLAYER, "team", Num(team.into()));
            f.put(PLAYER, "client", Object(CLIENT));
            vec![Action::MineDeploy]
        };
        f.global(&key, Num(self.grenades.mine_count));
        let mut players: Vec<_> = self.range.live_boxes().map(|(_, p, h)| (p, h)).collect();
        if self.status.health > 0. {
            let half = self.player_size() * 0.5;
            players.push((eye + UP * (half.2 - self.eye_height()), half));
        }
        let mut host = Host {
            p: g.p,
            v: if g.resting { V::default() } else { g.v },
            mines,
            players,
            results: vec![],
            events: &mut g.events,
            deploy: false,
            destroy: false,
            sound: false,
            blast: None,
            messages: vec![],
        };
        match trigger {
            Trigger::Contact(other) => {
                rules.mine.collision.run(
                    &mut host,
                    f,
                    &[Object(DATA), Object(ITEM), Object(other)],
                )?;
            }
            Trigger::Damage(hit) => {
                let kind = self.settings.damage.armour.kinds[hit.slot];
                let owner = if hit.slot == crate::settings::shield::EXPLOSION {
                    8
                } else {
                    hit.owner.map_or(PLAYER, |i| 50 + i as u32)
                };
                cfg.damage.run(
                    &mut host,
                    f,
                    &[
                        Object(DATA),
                        Object(ITEM),
                        Object(owner),
                        Vector(hit.point),
                        Num(hit.amount),
                        Num(kind),
                    ],
                )?;
            }
            Trigger::Timer => {}
        }
        for action in actions {
            let obj = Object(ITEM);
            match action {
                Action::MineDeploy => cfg.deploy.run(&mut host, f, &[obj, Object(PLAYER)])?,
                Action::MineArm => cfg.arm.run(&mut host, f, &[obj])?,
                Action::MineCheck => cfg.check.run(&mut host, f, &[obj])?,
                Action::MineExplode(safe) => {
                    cfg.explode
                        .run(&mut host, f, &[obj, Num(safe as u8 as f32)])?
                }
                _ => return Err("unexpected mine action".into()),
            };
            if host.destroy {
                break;
            }
        }
        if !host.messages.is_empty() {
            if let Some(scripts) = &self.settings.equipment {
                self.pack_notice = scripts.client_notice(&host.messages)?;
            }
        }
        if host.deploy {
            g.deployed = Some(0);
        }
        if host.sound {
            self.grenades.mine_report = Some((g.p, cfg.voices[0]));
        }
        if host.destroy {
            host.events.clone_from(&Events::default());
            cfg.destroyed.run(
                &mut host,
                f,
                &[Object(DATA), Object(ITEM), Text("Enabled".into())],
            )?;
            g.hidden = true;
            let wet = self.water.submerged(g.p);
            self.grenades.mine_report = Some((g.p, cfg.voices[1 + usize::from(wet)]));
            let slot = self.status.effects[32..]
                .iter_mut()
                .max_by(|a, b| a[3].total_cmp(&b[3]))
                .unwrap();
            *slot = [
                g.p.0,
                g.p.1,
                g.p.2,
                -0.56,
                0.56,
                0.,
                0.,
                if wet {
                    super::super::Weapon::Disc
                } else {
                    super::super::Weapon::Plasma
                } as u32 as f32,
            ];
        }
        self.grenades.mine_count = f.global_value(&key).ok_or("missing mine count")?.number()?;
        if host.destroy || matches!(trigger, Trigger::Timer) {
            g.remaining = host.events.remaining().ok_or("missing mine schedule")?;
        }
        Ok(host.blast)
    }
}

#[test]
fn mine_search_distinguishes_self_and_neighbours_and_uses_player_bounds() {
    let mines = [UP, UP, UP * 10.];
    let mut events = Events::default();
    let mut host = Host {
        p: UP,
        v: V::default(),
        mines: (&mines, 1),
        players: vec![(UP * 3., UP)],
        events: &mut events,
        results: vec![],
        deploy: false,
        sound: false,
        destroy: false,
        blast: None,
        messages: vec![],
    };
    let mut query = |mask: u32| {
        host.call(
            None,
            "initcontainerradiussearch",
            &[Vector(UP), Num(1.), Num(mask as f32)],
        )
        .unwrap();
        let mut hits = vec![];
        while let Object(id) = host.call(None, "containersearchnext", &[]).unwrap() {
            hits.push(id);
        }
        hits
    };
    assert_eq!(query(crate::collision::ITEM_MASK), [ITEM, 100]);
    assert_eq!(query(crate::collision::PLAYER_MASK), [50]);
    assert!(query(crate::collision::TERRAIN).is_empty());
}

impl Combat {
    pub(crate) fn deployed_mines(&self) -> impl Iterator<Item = (u32, V)> + '_ {
        self.mine_boxes()
            .map(|(i, center, _)| (self.grenades.items[i].serial, center))
    }
    pub(in crate::combat) fn mine_boxes(&self) -> impl Iterator<Item = (usize, V, V)> + '_ {
        let bounds = self
            .settings
            .grenade
            .as_ref()
            .map(|cfg| cfg.mine.liquid.bounds);
        self.grenades
            .items
            .iter()
            .enumerate()
            .filter_map(move |(i, g)| {
                let (offset, half) = bounds?;
                (g.kind == Kind::Mine && g.deployed.is_some() && !g.hidden).then_some((
                    i,
                    g.p + offset,
                    half,
                ))
            })
    }
    pub(super) fn mine_contacts(&mut self, eye: V) {
        let half = self.player_size() * 0.5;
        let player = eye + UP * (half.2 - self.eye_height());
        let Some(cfg) = &self.settings.grenade else {
            return;
        };
        let (offset, size) = cfg.mine.liquid.bounds;
        for g in &mut self.grenades.items {
            if g.kind != Kind::Mine || g.deployed.is_none() || g.hidden {
                continue;
            }
            let overlaps = |center: V, h: V| {
                let d = g.p + offset - center;
                d.0.abs() <= size.0 + h.0 && d.1.abs() <= size.1 + h.1 && d.2.abs() <= size.2 + h.2
            };
            if self.status.health > 0. && overlaps(player, half) {
                g.pending.push_back(Trigger::Contact(PLAYER));
            }
            for (i, center, h) in self.range.live_boxes() {
                if overlaps(center, h) {
                    g.pending.push_back(Trigger::Contact(50 + i as u32))
                }
            }
        }
    }
    // Finish the current blast before evaluating secondary blasts. A destroyed
    // mine leaves the search set before its own RadiusExplosion runs.
    pub(in crate::combat) fn resolve_mine_hits(&mut self, world: &World, eye: V, velocity: &mut V) {
        let Some(rules) = self.settings.grenade.clone() else {
            return;
        };
        while let Some(i) = self
            .grenades
            .items
            .iter()
            .position(|g| !g.pending.is_empty())
        {
            let mut g = self.grenades.items.remove(i);
            let trigger = g.pending.pop_front().unwrap();
            let result = if g.hidden {
                Ok(None)
            } else {
                self.mine_step(&mut g, trigger, (&[], 0), eye, &rules)
            };
            if g.hidden {
                g.pending.clear();
            }
            let point = g.p;
            self.grenades.items.insert(i, g);
            let result = result.and_then(|blast| match blast {
                Some(blast) => self.mine_blast(world, eye, velocity, point, blast),
                None => Ok(()),
            });
            if let Err(e) = result {
                self.callback_error = true;
                eprintln!("Mine hit failed {e}");
            }
        }
    }
}

#[cfg(test)]
impl Combat {
    pub(crate) fn deploy_test_mine(&mut self, at: V, advance: impl Fn(&mut Self)) {
        for _ in 0..190 {
            advance(self);
        }
        for down in [true, false] {
            self.hand_input(true, down, at, V(0., 0., -1.), V::default())
                .unwrap();
            for _ in 0..13 {
                advance(self);
            }
        }
        for _ in 0..260 {
            advance(self);
        }
    }
}
