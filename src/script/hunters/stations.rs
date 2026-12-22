//! Fixed inventory stations share power and trigger geometry with human service.
use super::*;
pub(super) const TABLE: u32 = 18;
pub(super) const DATA: u32 = 30;
pub(super) const FIRST: u32 = 500;
#[derive(Default, Clone)]
pub(super) struct Pads {
    origins: Vec<[f32; 3]>,
    status: std::collections::BTreeMap<u32, (bool, bool)>,
    pub visitors: std::collections::VecDeque<u32>,
    pub purchased: std::collections::BTreeSet<u32>,
}
impl Match {
    pub(super) fn pads(&mut self, stations: &[crate::Shape]) {
        for shape in stations {
            let id = FIRST + 2 * self.world.pads.origins.len() as u32;
            self.world.pads.origins.push(shape.position);
            self.world.mission.push(id);
            self.world.pads.status.insert(id, (false, true));
            let [x, y, z] = shape.position;
            self.world.positions.insert(id, V(x, y, z));
            self.fields.put(id, "trigger", Object(id + 1));
            self.fields.put(id, "team", Num(0.));
        }
    }
}
impl Live {
    pub(crate) fn refresh_pads(
        &mut self,
        stations: &crate::station::Stations,
        config: &crate::station::Config,
    ) {
        let w = &mut self.game.world;
        if w.now < self.next_think {
            return;
        }
        for (i, &origin) in w.pads.origins.iter().enumerate() {
            let id = FIRST + 2 * i as u32;
            if let Some((trigger, powered, disabled)) = stations.ai_pad(config, origin) {
                w.positions.insert(id + 1, trigger);
                w.pads.status.insert(id, (powered, disabled));
            }
        }
    }
}
impl Pads {
    pub fn call(&self, id: u32, name: &str) -> Option<Val> {
        let &(powered, disabled) = self.status.get(&id)?;
        Some(match name {
            "ishidden" => Num(0.),
            "ispowered" => Num(powered as u8 as f32),
            "isdisabled" => Num(disabled as u8 as f32),
            "isenabled" => Num((powered && !disabled) as u8 as f32),
            "getdatablock" => Object(DATA),
            _ => return None,
        })
    }
    pub fn contains(&self, id: u32) -> bool {
        self.status.contains_key(&id)
    }
}

#[test]
#[ignore = "local installer"]
fn hunters_station() -> Result<(), String> {
    let (inv, settings) =
        Inventory::load_game(std::path::Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let (terrain, _, mut live) = inv.hunters("escalade").map_err(|e| e.to_string())?;
    let mesh = inv
        .interiors(&terrain.instances)
        .map_err(|e| e.to_string())?;
    let config = settings.station.as_ref().unwrap();
    let mut stations = crate::station::Stations::new(&terrain, &mesh, Some(config));
    stations.sync_power(&crate::combat::Combat::new(
        Default::default(),
        settings.clone(),
    ))?;
    live.refresh_pads(&stations, config);
    let g = &mut live.game;
    assert_eq!(g.world.pads.status.len(), 9);
    let id = *g
        .world
        .pads
        .status
        .iter()
        .find(|(_, s)| **s == (true, false))
        .ok_or("no powered pad")?
        .0;
    let trigger = g.world.positions[&(id + 1)];
    g.advance(30000)?;
    g.world.avatars.get_mut(&BOT_BODY).unwrap().damage = 0.5;
    g.world.ai_clients.get_mut(&BOT).unwrap().hidden_ms = Some(60000.);
    g.world.positions.insert(PLAYER, trigger + V(150., 0., 0.));
    g.world.positions.insert(BOT_BODY, trigger + V(7., 0., 0.));
    let powered = g.world.pads.status.clone();
    for status in g.world.pads.status.values_mut() {
        *status = (false, false);
    }
    let (&station_task, _) = g
        .world
        .tasks
        .iter()
        .find(|(_, t)| t.name == "aiuseinventorytask")
        .unwrap();
    g.fields.put(station_task, "buyInvTime", Num(1.));
    g.run(
        "AIUseInventoryTask::weight",
        &[Object(station_task), Object(BOT)],
    )?;
    assert_eq!(g.world.tasks[&station_task].weight.unwrap_or_default(), 0.);
    g.world.pads.status = powered;
    g.decide()?;
    assert_eq!(g.world.ai_clients[&BOT].destination, Some(trigger));
    assert_eq!(g.fields.get(BOT, "invToUse").unwrap().number()?, id as f32);
    g.world.positions.insert(PLAYER, trigger);
    g.advance(500)?;
    g.decide()?;
    assert!(g.world.ai_clients[&BOT].range_goal.is_some());
    assert!(!g.world.pads.purchased.contains(&BOT_BODY));
    g.world.positions.insert(PLAYER, trigger + V(150., 0., 0.));
    g.world.positions.insert(BOT_BODY, trigger);
    g.advance(500)?;
    g.decide()?;
    assert!(g.world.pads.purchased.contains(&BOT_BODY));
    assert!(g
        .fields
        .global_value("$InvBanList[Hunters,Mine]")
        .is_some_and(Val::truth));
    assert!(!g.fields.get(BOT_BODY, "inv[mine]").is_some_and(Val::truth));
    assert!(!g.fields.get(BOT, "spawnUseInv").is_some_and(Val::truth));
    assert!(g
        .fields
        .get(BOT, "invBuyList")
        .is_some_and(|s| !s.text().unwrap().is_empty()));
    assert!(g.number(BOT_BODY, "inv[discammo]")? > 0.);
    let mut c = crate::combat::Combat::new(Default::default(), settings);
    let hp = c.status.health;
    c.range.join_bot(
        c.settings.damage.profiles[0],
        trigger - crate::collision::UP,
        0.,
        g.world.bot_team,
    );
    c.range.bullet(&c.settings.damage, 0);
    let damage = c.range.damage_fraction(0);
    assert!(damage > 0.);
    stations.service_bot(0, &mut live.runners[0].visit, &mut c, crate::movement::DT)?;
    assert_eq!(c.range.damage_fraction(0), damage);
    for _ in 0..600 {
        stations.service_bot(0, &mut live.runners[0].visit, &mut c, crate::movement::DT)?;
    }
    assert_eq!(c.range.damage_fraction(0), 0.);
    assert_eq!(c.status.health, hp);
    // Bridge Tower entry from the side. The scripted purchase succeeds
    // here while a point probe under the runner misses the repair trigger.
    c.clear_targets();
    let profile = c.settings.damage.profiles[0];
    let center = V(729.19586, -72.20839, 114.1825);
    assert!((center - g.world.positions[&(FIRST + 7)]).length() < 1.5);
    c.range.join_bot(
        profile,
        center - crate::collision::UP * (profile.size.2 * 0.5),
        0.,
        g.world.bot_team,
    );
    c.range.bullet(&c.settings.damage, 0);
    assert!(c.range.damage_fraction(0) > 0.);
    let mut visit = Default::default();
    for _ in 0..600 {
        stations.service_bot(0, &mut visit, &mut c, crate::movement::DT)?;
    }
    assert_eq!(c.range.damage_fraction(0), 0.);
    Ok(())
}

impl World {
    // A straight-line estimate through solid floors cannot establish a route.
    // Without a graph accept a clear approach or an exposed landing. Recheck
    // from the actor's current position before the scripts query distances.
    pub(super) fn probe_pads(
        &mut self,
        client: u32,
        actor: crate::targets::Actor,
        world: &crate::collision::World,
    ) {
        let agent = self.ai_clients.get_mut(&client).unwrap();
        // Static approaches need a new visibility query only after movement.
        if agent
            .probe_position
            .is_some_and(|p| (actor.center - p).length() < 2.)
        {
            return;
        }
        agent.probe_position = Some(actor.center);
        agent.blocked_pads.clear();
        agent.inaccessible_pads.clear();
        let up = crate::collision::UP;
        for (i, &[x, y, z]) in self.pads.origins.iter().enumerate() {
            let id = FIRST + 2 * i as u32;
            let Some(&trigger) = self.positions.get(&(id + 1)) else {
                continue;
            };
            let origin = V(x, y, z);
            let offset = trigger - actor.center;
            if !world.obstructed(actor.center, offset, u32::MAX) {
                continue;
            }
            let covered = world.obstructed(trigger, up * 32., u32::MAX);
            if let Some(graph) = self.graph.as_ref().filter(|_| covered) {
                let height = up * actor.half.2;
                if !graph.pad_entry(actor.center - height, origin, |a, b| {
                    !world.obstructed(a + height, b - a, u32::MAX)
                }) {
                    agent.inaccessible_pads.push(origin);
                }
            }
            if covered
                || world.obstructed(actor.center, up * 32., u32::MAX)
                || (self.graph.is_some() && offset.2.abs() >= 40.)
            {
                agent.blocked_pads.push(origin);
            }
        }
    }
}

#[test]
#[ignore = "local installer"]
fn hunters_station_approaches() -> Result<(), String> {
    let (inv, settings) = Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    for (name, start) in [
        ("escalade", V(365., 233., 84.)),
        ("rasp", V(-638.6, -466.7, 54.13)),
    ] {
        let (t, _, mut mode) = inv.hunters(name).unwrap();
        let mut mesh = inv.interiors(&t.instances).unwrap();
        inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
        let world = crate::collision::World::new(&t, &mesh, &settings.ground);
        let config = settings.station.as_ref().unwrap();
        let stations = crate::station::Stations::new(&t, &mesh, Some(config));
        mode.refresh_pads(&stations, config);
        let mut c = crate::combat::Combat::new(Default::default(), settings.clone());
        let w = &mut mode.game.world;
        c.range
            .join_bot(c.settings.damage.profiles[0], start, 0., w.bot_team);
        let mut actor = c.range.roster().next().unwrap();
        let chute = w
            .pads
            .status
            .keys()
            .copied()
            .find(|id| (w.positions[id] - V(-642.397, -466.703, 110.135)).length() < 2.);
        let mut distance = |actor: crate::targets::Actor, id: u32| -> Result<f32, String> {
            w.positions.insert(BOT_BODY, actor.center);
            w.ai_clients.get_mut(&BOT).unwrap().bot_half = actor.half.2;
            w.probe_pads(BOT, actor, &world);
            w.call(Some(BOT), "getpathdistance", &[Vector(w.positions[&id])])?
                .number()
        };
        if name == "escalade" {
            assert_eq!(distance(actor, FIRST + 2)?, -1.);
            assert!(distance(actor, FIRST + 6)? > 0.);
        } else {
            let id = chute.unwrap();
            assert_eq!(distance(actor, id)?, -1.);
            actor.center = V(-642.397, -466.703, 111.385);
            assert!(distance(actor, id)? > 0.);
        }
    }
    Ok(())
}
