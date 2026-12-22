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
    Ok(())
}
