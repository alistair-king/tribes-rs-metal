//! Mission and player bindings for individual Hunters.
use super::*;
use crate::script::controls::{respawn::RespawnCommand, weapon::WeaponKeys};
use crate::script::ctf::nav::Graph;
use crate::{
    combat::{Combat, Weapon},
    Shape,
};
use std::collections::BTreeMap;

use crate::script::ctf::hud::Hud;
struct Initial {
    world: World,
    fields: Fields,
    hud: Hud,
}
use crate::settings::{equipment::Notice, StateSound};
#[derive(Default)]
pub(super) struct Runner {
    pub(super) visit: crate::station::BotVisit,
    approach: Option<V>,
    next_plan: f32,
    steering: Steering,
    descent: entrance::Descent,
}
pub struct Live {
    entrances: Vec<V>,
    descents: Vec<Vec<V>>,
    debrief: debrief::Debrief,
    board: crate::script::ctf::score::Board,
    pub(super) runners: Vec<Runner>,
    bots: Vec<u32>,
    voices: crate::script::ctf::chat::Voices,
    pickup: StateSound,
    clip: Vec<u8>,
    notices: std::collections::VecDeque<Notice>,
    initial: Box<Initial>,
    pub(super) game: Match,
    hud: Hud,
    flags: flags::Rules,
    pickups: pickups::Pickups,
    mount: crate::script::mission::FlagMount,
    keys: WeaponKeys,
    respawn_command: RespawnCommand,
    pub(super) next_think: f32,
    ammo: [Option<String>; Weapon::ALL.len()],
}
use super::steering::Steering;
impl Live {
    #[cfg(test)]
    pub(crate) fn counters(&self) -> (String, String) {
        (self.hud.value("yourScore"), self.hud.value("yourFlags"))
    }
    #[cfg(test)]
    pub(crate) fn nexus(&self) -> V {
        self.game.world.positions[&NEXUS]
    }
    #[cfg(test)]
    pub(crate) fn bot_return_fixture(&mut self, c: &mut Combat, world: &crate::collision::World) {
        use crate::collision::UP;
        let nexus = self.nexus();
        let g = &mut self.game;
        g.advance(6000).unwrap();
        let point = |x: f32| {
            world
                .cast_normal(nexus + V(x, 0., 0.), UP * -10.)
                .unwrap()
                .0
        };
        c.clear_targets();
        c.range.join_bot(
            c.settings.damage.profiles[0],
            point(-3.8),
            0.,
            g.world.bot_team,
        );
        c.range.start_match();
        g.fields.put(CLIENT, "flagCount", Num(5.));
        g.release(PLAYER).unwrap();
        for &id in &g.world.flags {
            g.world.positions.insert(id, point(-2.5) + UP * 0.1);
            g.world.impulses.remove(&id);
            g.world.drops.get_mut(&id).unwrap().resting = true;
        }
    }
    #[cfg(test)]
    pub(crate) fn valley_fixture(&mut self, c: &mut Combat, world: &crate::collision::World) {
        use crate::collision::UP;
        self.replay();
        let p = self.nexus() - V(8., 0., 0.);
        let feet = world.cast(p, UP * -100.).unwrap();
        c.clear_targets();
        let profile = c.settings.damage.profiles[0];
        c.range
            .join_bot(profile, feet, 0., self.game.world.bot_team);
        self.equip_bot(BOT, c).unwrap();
        self.game.fields.put(BOT, "flagCount", Num(5.));
        self.next_think = 0.;
        self.game.advance(6000).unwrap();
    }
    #[cfg(test)]
    pub(crate) fn bought_at_station(&self) -> bool {
        let f = &self.game.fields;
        f.get(BOT, "invBuyList")
            .is_some_and(|v| !v.text().unwrap_or_default().is_empty())
            && f.get(BOT, "spawnUseInv").is_some_and(|v| !v.truth())
    }
    #[cfg(test)]
    pub(crate) fn bot_result(&self) -> (f32, f32, Option<V>) {
        (
            self.game.number(BOT, "score").unwrap(),
            self.game.number(BOT, "flagCount").unwrap(),
            self.game.world.ai_clients[&BOT].destination,
        )
    }
    pub(crate) fn load(
        inv: &Inventory,
        mission: &[u8],
        host: HostOptions,
        t: &mut crate::Terrain,
    ) -> Result<(Self, Vec<Shape>), String> {
        use crate::script::{
            mission::{enabled, field, object_bodies},
            Value,
        };
        let mut scene = Scene::read(mission)?;
        scene.host = host;
        let mut defs = Definitions::load(&inv.resources)?;
        defs.visit("scripts/huntersgame.cs", &inv.resources)?;
        let pickup = StateSound::read(&defs, "HuntersFlagPickupSound", 0, Weapon::Disc)?;
        let clip = inv
            .message_audio
            .get(&pickup.path[6..])
            .and_then(|entry| entry.samples())
            .ok_or("missing flag pickup audio")?
            .to_vec();
        let ammo = Weapon::ALL.map(|w| match defs.survey.field(w.image(), "ammo") {
            Ok(Value::Text(name) | Value::Symbol(name)) => Some(name.to_lowercase()),
            _ => None,
        });
        let source = String::from_utf8_lossy(mission);
        let tokens = crate::script::lex(&source)?;
        let terrain = field(&tokens, "terrainFile")?.to_lowercase();
        let path = format!("terrains/{}.nav", terrain.trim_end_matches(".ter"));
        let graph = inv
            .resources
            .get(&path)
            .map(|data| Graph::read(data, t.spacing, &t.heights))
            .transpose()?;
        let (mut game, pickups) = Match::start_with(inv, &scene, |game| {
            game.pads(&t.stations);
            pickups::Pickups::read(inv, &defs, game, &tokens, &ammo)
        })?;
        game.world.graph = graph.map(std::sync::Arc::new);
        let mut entrances = Vec::new();
        if game.world.graph.is_none() {
            for body in object_bodies(&tokens, "WayPoint")? {
                if enabled(body, "Hunters")
                    && field(body, "nameTag")
                        .is_ok_and(|s| s.to_ascii_lowercase().contains("nexus entrance"))
                {
                    let [x, y, z] = crate::interior::vector(field(body, "position")?)
                        .map_err(|e| e.to_string())?;
                    entrances.push(V(x, y, z));
                }
            }
        }
        let mut shapes = vec![];
        for class in ["Item", "StaticShape"] {
            for body in object_bodies(&tokens, class)? {
                if !enabled(body, "Hunters") {
                    continue;
                }
                let name = field(body, "dataBlock")?;
                if !matches!(
                    name.to_ascii_lowercase().as_str(),
                    "nexus" | "nexusbase" | "nexuscap"
                ) {
                    continue;
                }
                let Value::Text(file) = defs.survey.field(name, "shapeFile")? else {
                    return Err(format!("missing Nexus model {name}"));
                };
                let shape = Shape {
                    file: file.to_ascii_lowercase(),
                    position: crate::interior::vector(field(body, "position")?)
                        .map_err(|e| e.to_string())?,
                    rotation: crate::shape::mission_rotation(field(body, "rotation")?)
                        .map_err(|e| e.to_string())?,
                    scale: crate::interior::vector(field(body, "scale")?)
                        .map_err(|e| e.to_string())?,
                };
                let component = match name.to_ascii_lowercase().as_str() {
                    "nexus" => 0,
                    "nexusbase" => 1,
                    _ => 2,
                };
                t.nexus.push((component, shape.clone()));
                if class == "Item"
                    && field(body, "collideable")
                        .is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("false"))
                {
                    t.visuals.push(shape);
                } else {
                    shapes.push(shape);
                }
            }
        }
        let hud = Hud::hunters(&inv.resources, &game.world.messages)?;
        game.world.messages.clear();
        let keys = WeaponKeys::new(&game.defs)?;
        let flags = flags::Rules::read(&defs)?;
        t.flag_skins.clone_from(&game.world.target_skins);
        let mount = crate::script::mission::FlagMount::read(
            &defs,
            "HuntersFlagImage",
            flags.model.clone(),
        )?;
        Ok((
            Self {
                entrances,
                descents: Vec::new(),
                debrief: debrief::Debrief::read(inv)?,
                board: crate::script::ctf::score::Board::with_objects(
                    &game.defs,
                    &inv.resources,
                    OBJECTS,
                )?,
                runners: game
                    .world
                    .ai_clients
                    .keys()
                    .map(|_| Runner::default())
                    .collect(),
                bots: game
                    .world
                    .clients
                    .iter()
                    .copied()
                    .filter(|id| game.world.ai_clients.contains_key(id))
                    .collect(),
                voices: crate::script::ctf::chat::Voices::new(&defs, &inv.resources)?,
                pickup,
                clip,
                notices: Default::default(),
                initial: Box::new(Initial {
                    world: game.world.clone(),
                    fields: game.fields.clone(),
                    hud: hud.clone(),
                }),
                respawn_command: RespawnCommand::new(&game.defs)?,
                game,
                pickups,
                flags,
                mount,
                hud,
                next_think: 0.,
                ammo,
                keys,
            },
            shapes,
        ))
    }
    pub(crate) fn spawn(&mut self, client: u32) -> Result<(V, f32), String> {
        let team = self.game.number(client, "team")? as u32;
        self.game
            .world
            .pool
            .as_mut()
            .ok_or("missing spawns")?
            .pick(team)
    }
    pub(crate) fn local_spawn(&mut self) -> Result<(V, f32), String> {
        self.spawn(CLIENT)
    }
    fn equip_bot(&mut self, client: u32, c: &mut Combat) -> Result<(), String> {
        let Agent { slot, body, .. } = self.game.world.ai_clients[&client];
        let weapon = Weapon::from_item(&self.game.world.avatars[&body].selected)
            .ok_or("unrecognized bot weapon")?;
        let count = |item: &str| {
            self.game
                .fields
                .get(body, &format!("inv[{item}]"))
                .and_then(|v| v.number().ok())
                .unwrap_or_default() as u32
        };
        let rounds = self.ammo[weapon as usize].as_deref().map_or(0, count);
        let pack = crate::settings::purchase::PACKS
            .into_iter()
            .find_map(|(name, kind)| (count(name) > 0).then_some(kind));
        c.range
            .equip_runner(slot, 0, Some((weapon, rounds)), pack, &c.settings)?;
        c.resupply_runner(slot, true);
        c.range.start_match();
        c.range.armed = true;
        c.range.aim_targets[slot] = crate::targets::AimTarget::Hold;
        self.game
            .world
            .ai_clients
            .get_mut(&client)
            .unwrap()
            .hidden_ms = Some(f32::MAX);
        Ok(())
    }
    fn aim(world: &World, client: u32, c: &mut Combat) {
        use crate::targets::AimTarget;
        let agent = &world.ai_clients[&client];
        c.range.aim_targets[agent.slot] = if let Some(serial) = agent
            .mine_target
            .filter(|id| world.positions.contains_key(&(MINE_BASE + id)))
        {
            AimTarget::Mine(serial)
        } else {
            match agent.enemy {
                Some(CLIENT) if !world.dead => AimTarget::Local,
                Some(id) if id != client => world
                    .ai_clients
                    .get(&id)
                    .filter(|other| {
                        c.range
                            .roster()
                            .nth(other.slot)
                            .is_some_and(|actor| actor.death.is_none())
                    })
                    .map_or(AimTarget::Hold, |other| AimTarget::Peer(other.slot)),
                _ => AimTarget::Hold,
            }
        };
    }
    fn choose_weapon(&mut self, client: u32, c: &mut Combat) -> Result<(), String> {
        use crate::targets::AimTarget;
        let g = &mut self.game;
        let Agent { slot, body, .. } = g.world.ai_clients[&client];
        let (target, target_body, method) = match c.range.aim_targets[slot] {
            AimTarget::Mine(serial) => (
                MINE_BASE + serial,
                MINE_BASE + serial,
                "AIChooseObjectWeapon",
            ),
            AimTarget::Local => (CLIENT, PLAYER, "AIChooseEngageWeapon"),
            AimTarget::Peer(index) => {
                let (&other, peer) = g
                    .world
                    .ai_clients
                    .iter()
                    .find(|(_, a)| a.slot == index)
                    .ok_or("unknown Hunters opponent")?;
                g.world.avatars.get_mut(&peer.body).unwrap().energy =
                    c.range.energy_fraction(index);
                (other, peer.body, "AIChooseEngageWeapon")
            }
            _ => return Ok(()),
        };
        let from = g.world.positions[&body];
        let to = g.world.positions[&target_body];
        let mut args = vec![Object(client), Object(target), Num((to - from).length())];
        if target >= MINE_BASE {
            args.push(Text("Destroy".into()));
        }
        args.push(Text((!c.range.jetting(slot)).to_string()));
        args.push(Text(
            if c.water.submerged(from) {
                "water"
            } else {
                "outdoors"
            }
            .into(),
        ));
        g.world.avatars.get_mut(&PLAYER).unwrap().energy =
            c.energy / c.settings.tuning.armour.capacity;
        g.world.avatars.get_mut(&body).unwrap().energy = c.range.energy_fraction(slot);
        g.run(method, &args)?;
        let armed = !g.world.ai_clients[&client]
            .projectile
            .eq_ignore_ascii_case("NoAmmo");
        c.range.disarmed[slot] = !armed;
        let gun =
            Weapon::from_item(&g.world.avatars[&body].selected).ok_or("unknown selected weapon")?;
        if armed && gun != c.range.equipment(slot).0 {
            let count = if let Some(ammo) = &self.ammo[gun as usize] {
                g.number(body, &format!("inv[{ammo}]"))? as u32
            } else {
                0
            };
            c.range.change_weapon(slot, (gun, count));
            c.resupply_runner(slot, true);
        }
        Ok(())
    }
    pub(crate) fn join_bot(
        &mut self,
        c: &mut Combat,
        world: &crate::collision::World,
        feet: V,
    ) -> Result<(), String> {
        self.descents = entrance::routes(world, &self.entrances, self.game.world.positions[&NEXUS]);
        for index in 0..self.bots.len() {
            self.spawn_runner(index, c, world, feet)?;
        }
        Ok(())
    }
    pub(crate) fn service_bots(
        &mut self,
        stations: &crate::station::Stations,
        c: &mut Combat,
        dt: f32,
    ) -> Result<(), String> {
        for (slot, runner) in self.runners.iter_mut().enumerate() {
            stations.service_bot(slot, &mut runner.visit, c, dt)?;
        }
        Ok(())
    }
    fn spawn_runner(
        &mut self,
        slot: usize,
        c: &mut Combat,
        world: &crate::collision::World,
        feet: V,
    ) -> Result<(), String> {
        let client = self.bots[slot];
        use crate::collision::UP;
        let team = self.game.number(client, "team")? as u8;
        for _ in 0..32 {
            let (point, yaw) = self.spawn(client)?;
            if (point - feet).length() < 3.
                || c.range
                    .roster()
                    .any(|actor| actor.death.is_none() && (point - actor.center).length() < 3.)
            {
                continue;
            }
            let profile = c.settings.damage.profiles[0];
            let Some((base, normal)) = world.cast_normal(point + UP, UP * (-3.)) else {
                continue;
            };
            if normal.2 >= 0.75 && world.cast(base + UP * 0.02, UP * profile.size.2).is_none() {
                c.range.spawn_bot(slot, profile, base, yaw, team)?;
                return self.equip_bot(client, c);
            }
        }
        Err("no clear Hunters bot spawn".into())
    }
    #[cfg(test)]
    pub(crate) fn camp_for_test(&mut self) {
        for body in [PLAYER, BOT_BODY] {
            self.game.world.positions.insert(body, self.nexus());
            self.game.fields.put(body, "position", Vector(self.nexus()));
            self.game.check_zone(body, V::default(), true).unwrap();
        }
        self.game.advance(15000).unwrap();
        assert_eq!(self.game.world.harm.len(), 2);
    }
    #[cfg(test)]
    pub(crate) fn expire_for_test(&mut self) {
        let left = self.hud.clock_ms();
        self.game.advance(left + 1).unwrap();
        assert!(self.cycle_requested());
    }
    pub(crate) fn clock_panel(&self) -> Option<([u32; 4], &[u8])> {
        self.hud.clock_panel()
    }
    pub(crate) fn nexus_time(&self) -> u64 {
        let w = &self.game.world;
        w.timers.now_ms().saturating_sub(w.threads[0][0].started)
    }
    pub(crate) fn animate_nexus(&self, rig: &crate::shape::nexus::Rig, out: &mut [[f32; 8]; 120]) {
        let w = &self.game.world;
        rig.sample(w.timers.now_ms(), &w.threads, out);
    }
    pub(crate) fn spark_frames(&mut self) -> [&[[f32; 12]]; 2] {
        self.game.world.sparks.frames()
    }
    pub(crate) fn toggle_score(&mut self) -> Result<(), String> {
        let g = &mut self.game;
        self.board.request(&mut g.world, &mut g.fields, CLIENT)?;
        self.board.receive(g.world.scores.drain(..))
    }
    pub(crate) fn score_pixels(&self) -> Option<&[u8]> {
        self.results().or_else(|| {
            self.board
                .open
                .then_some(self.board.pixels.as_slice())
                .filter(|p| !p.is_empty())
        })
    }
    pub(crate) fn debrief_chat(&self) -> bool {
        self.debrief.chat_attached()
    }
    pub(crate) fn continue_button(&self) -> Option<[u32; 4]> {
        self.debrief.button()
    }
    pub(crate) fn results(&self) -> Option<&[u8]> {
        self.debrief.pixels.as_deref()
    }
    // Match timers are frozen behind the debrief, but chat callbacks still run.
    pub(crate) fn tick_chat(&mut self) -> Result<(), String> {
        let g = &mut self.game;
        let ms = (crate::movement::DT * 1000.).round() as u32;
        if self.debrief.pixels.is_some() {
            g.world.now += ms as f32;
        }
        let events = g.world.chat_events.advance(ms).collect::<Vec<_>>();
        let mut faults = Faults::default();
        for event in events {
            let method = match event {
                Action::SpamReset => "GameConnection::spamReset",
                Action::SpamTimeout => "GameConnection::spamMessageTimeout",
                _ => return Err("unexpected chat timer".into()),
            };
            faults.note(g.run(method, &[Object(CLIENT)]));
        }
        faults.finish()
    }
    pub(crate) fn chat_key(&mut self, c: &Combat, key: &str) -> Result<(), String> {
        if let Some(text) = self.debrief.key(key)? {
            self.send_chat(c, text)?;
        }
        Ok(())
    }
    pub(crate) fn match_closed(&self) -> bool {
        self.debrief.closed_match()
    }
    pub(crate) fn hover(&mut self, p: [usize; 2]) {
        self.debrief.hover(p)
    }
    pub(crate) fn button_sound(&mut self) -> Option<(&[u8], f32)> {
        self.debrief.sound()
    }
    pub(crate) fn pointer(&mut self, point: [usize; 2], drag: bool) -> Result<(), String> {
        self.debrief.pointer(point, drag)
    }
    pub(crate) fn click(&mut self, point: [usize; 2]) -> Result<bool, String> {
        self.debrief.click(point)
    }
    pub(crate) fn editing(&self) -> bool {
        self.debrief.editing()
    }
    pub(crate) fn send_chat(&mut self, c: &Combat, text: String) -> Result<(), String> {
        let g = &mut self.game;
        g.run("serverCmdMessageSent", &[Object(CLIENT), Text(text)])?;
        if let Some(packet) = g.world.chat_packet.take() {
            let feedback = c
                .settings
                .equipment
                .as_ref()
                .ok_or("missing chat receiver")?;
            self.notices.push_back(feedback.chat_notice(&packet)?);
        }
        collect(&mut self.notices, c, &mut g.world)
    }
    pub(crate) fn scroll_results(&mut self, point: [usize; 2], rows: isize) -> Result<(), String> {
        self.debrief.scroll(point, rows)
    }
    pub(crate) fn proceed(&mut self) -> Result<(), String> {
        self.debrief.proceed()
    }
    pub(crate) fn cycle_requested(&self) -> bool {
        self.game.world.cycle
    }
    pub(crate) fn replay(&mut self) {
        // The desktop session owns a single mission. Keep the spawn generator
        // moving while resetting the two clients and all scheduled events.
        let pool = self.game.world.pool.take();
        self.game.world = self.initial.world.clone();
        self.game.world.pool = pool;
        self.game.fields = self.initial.fields.clone();
        self.hud = self.initial.hud.clone();
        self.next_think = 0.;
        self.runners.fill_with(Runner::default);
    }
    pub(crate) fn request_respawn(&self, c: &mut Combat, pos: V) -> Result<(), String> {
        self.respawn_command.run(&self.game.fields, c, pos)
    }
    pub(crate) fn respawn(&mut self) -> Result<(V, f32), String> {
        let spawn = self.local_spawn()?;
        self.game.revive(CLIENT, PLAYER)?;
        Ok(spawn)
    }
    fn combat_events(g: &mut Match, c: &mut Combat) -> Result<(), String> {
        let client_for = |world: &World, owner: Option<usize>| -> Result<u32, String> {
            let Some(index) = owner else {
                return Ok(CLIENT);
            };
            world
                .ai_clients
                .iter()
                .find_map(|(&id, agent)| (agent.slot == index).then_some(id))
                .ok_or_else(|| format!("unregistered Hunters actor {index}"))
        };
        if !g.world.dead {
            if let Some((kind, owner)) = c.death_score() {
                g.kill(CLIENT, client_for(&g.world, owner)?, kind, String::new())?;
            }
        }
        let count = c.range.roster().len();
        for slot in 0..count {
            let client = client_for(&g.world, Some(slot))?;
            let body = g.world.ai_clients[&client].body;
            if let Some(kind) = c.range.take_local_hit(slot) {
                g.bot_hit(client, kind)?;
            }
            if g.world.avatars[&body].dead {
                continue;
            }
            if let Some((kind, owner)) = c.range.roster().nth(slot).unwrap().death {
                g.kill(
                    client,
                    client_for(&g.world, owner)?,
                    kind,
                    c.range.death_location(&c.settings.damage, slot),
                )?;
            }
        }
        Ok(())
    }
    /// Queue a timer the mode cannot run. Returns the match clock in ms.
    #[cfg(test)]
    pub(crate) fn inject_fault(&mut self) -> f32 {
        let w = &mut self.game.world;
        w.timers.schedule(1., Action::DynamicUpdate).unwrap();
        w.now
    }
    pub(crate) fn step(
        &mut self,
        c: &mut Combat,
        world: &crate::collision::World,
        feet: V,
        movement: &mut V,
        mounted: bool,
    ) -> Result<(), String> {
        let mut faults = Faults::default();
        let g = &mut self.game;
        let ms = (crate::movement::DT * 1000.).round() as u32;
        if !g.world.cycle {
            faults.note(g.advance(ms));
        }
        if g.world.cycle {
            self.board.close();
            faults.note(self.debrief.show(&g.world.messages));
            faults.note(collect(&mut self.notices, c, &mut g.world));
            return faults.finish();
        }
        if !g.world.scores.is_empty() {
            faults.note(self.board.receive(g.world.scores.drain(..)));
        }
        self.hud.advance(ms);
        for (body, point, amount, kind) in g.world.harm.drain(..) {
            if body == PLAYER {
                c.sourceless_damage(point, amount, kind, g.world.flash);
            } else {
                let slot = g
                    .world
                    .ai_clients
                    .values()
                    .find(|a| a.body == body)
                    .ok_or("unknown trigger victim")?
                    .slot;
                c.range.environment_damage(
                    &c.settings.damage,
                    slot,
                    amount,
                    kind,
                    g.world.now as u32,
                )?;
            }
        }
        let actors: Vec<_> = c
            .range
            .roster()
            .zip(&self.bots)
            .map(|(actor, client)| (g.world.ai_clients[client].body, actor))
            .collect();
        if actors.is_empty() {
            return faults.finish();
        }
        let center = feet + crate::collision::UP * (c.player_size().2 * 0.5);
        g.world.avatars.get_mut(&PLAYER).unwrap().velocity = *movement;
        g.world.positions.insert(PLAYER, center);
        g.fields.put(PLAYER, "position", Vector(center));
        for (slot, &(body, actor)) in actors.iter().enumerate() {
            let avatar = g.world.avatars.get_mut(&body).unwrap();
            avatar.velocity = actor.velocity;
            avatar.mounted = self.runners[slot].visit.occupied();
            g.world
                .ai_clients
                .get_mut(&self.bots[slot])
                .unwrap()
                .bot_half = actor.half.2;
            g.world.positions.insert(body, actor.center);
            g.fields.put(body, "position", Vector(actor.center));
        }
        faults.note(Self::combat_events(g, c));
        if !g.world.dead {
            faults.note(g.boundary(PLAYER, CLIENT));
        }
        let mut contacts = vec![(PLAYER, !g.world.dead, c.player_size() * 0.5)];
        for (slot, &(body, actor)) in actors.iter().enumerate() {
            let alive = !g.world.avatars[&body].dead;
            if alive {
                faults.note(g.boundary(body, self.bots[slot]));
            }
            contacts.push((body, alive, actor.half));
        }
        for &(body, alive, half) in &contacts {
            faults.note(g.check_zone(body, half, alive));
        }
        g.world.avatars.get_mut(&PLAYER).unwrap().mounted = mounted;
        let thinking = g.world.now >= self.next_think;
        if thinking {
            for task in g.world.tasks.values_mut() {
                if !g.world.avatars[&g.world.ai_clients[&task.owner].body].dead {
                    task.clock.schedule(&mut g.world.budget, g.world.now as u32);
                }
            }
        }
        let scan = thinking
            && g.world
                .tasks
                .values()
                .any(|t| t.name == "aipickupitemtask" && t.clock.due);
        faults.note(self.pickups.step(g, c, &actors, world, scan));
        faults.note(
            self.flags
                .step(g, world, c.settings.tuning.gravity, &contacts),
        );
        for (slot, (body, _)) in actors.iter().enumerate() {
            if let Some(impulse) = g.world.impulses.remove(body) {
                c.range.apply_impulse(&c.settings.damage, slot, impulse);
            }
        }
        if let Some(impulse) = g.world.impulses.remove(&PLAYER) {
            *movement = *movement + impulse * (1. / c.settings.tuning.armour.mass);
        }
        faults.note(self.hud.receive(
            g.world.messages.iter().map(Vec::as_slice),
            g.world.timers.now_ms().saturating_sub(g.world.clock_sent),
        ));
        faults.note(collect(&mut self.notices, c, &mut g.world));
        if thinking {
            let interval = crate::network::MOVE_MS as f32;
            self.next_think = g.world.now + interval;
            g.world.avatars.get_mut(&PLAYER).unwrap().damage =
                1. - c.status.health / c.settings.tuning.armour.health;
            g.sync_mines(c.deployed_mines());
            for (slot, &(body, actor)) in actors.iter().enumerate() {
                if actor.death.is_some() {
                    continue;
                }
                let client = self.bots[slot];
                g.world.avatars.get_mut(&body).unwrap().damage = c.range.damage_fraction(slot);
                let agent = g.world.ai_clients.get_mut(&client).unwrap();
                agent.hidden_ms = if c.concealed()
                    || world.obstructed(actor.center, center - actor.center, u32::MAX)
                {
                    Some(agent.hidden_ms.unwrap_or_default() + interval)
                } else {
                    None
                };
                for (peer, (_, other)) in actors.iter().enumerate() {
                    if slot == peer {
                        continue;
                    }
                    let target = self.bots[peer];
                    if other.death.is_some()
                        || world.obstructed(actor.center, other.center - actor.center, u32::MAX)
                    {
                        *agent.peer_hidden.entry(target).or_default() += interval;
                    } else {
                        agent.peer_hidden.remove(&target);
                    }
                }
                let gun = c.range.equipment(slot).0;
                if let (Some(rounds), Some(ammo)) = (c.runner_ammo(slot), &self.ammo[gun as usize])
                {
                    if g.fields.get(body, &format!("inv[{ammo}]")) != Some(&Num(rounds as f32)) {
                        faults.note(g.run(
                            "ShapeBase::setInventory",
                            &[Object(body), Text(ammo.clone()), Num(rounds as f32), Empty],
                        ));
                    }
                }
            }
        }
        for (slot, &(body, actor)) in actors.iter().enumerate() {
            faults.note(self.run_bot(slot, body, actor, c, world, feet, thinking));
        }
        faults.finish()
    }
    #[allow(clippy::too_many_arguments)]
    fn run_bot(
        &mut self,
        slot: usize,
        body: u32,
        actor: crate::targets::Actor,
        c: &mut Combat,
        world: &crate::collision::World,
        feet: V,
        thinking: bool,
    ) -> Result<(), String> {
        let client = self.bots[slot];
        if actor.death.is_some() {
            if self.game.number(client, "waitRespawn")? == 0. {
                self.game.revive(client, body)?;
                self.runners[slot] = Runner::default();
                self.next_think = 0.;
                self.spawn_runner(slot, c, world, feet)?;
            }
            return Ok(());
        }
        if thinking {
            self.game.world.probe_pads(client, actor, world);
            self.game.arbitrate(client, false)?;
            Self::aim(&self.game.world, client, c);
            if self.game.world.pads.purchased.remove(&body) {
                self.equip_bot(client, c)?;
            }
            self.choose_weapon(client, c)?;
        }
        self.navigate(slot, actor, c, world);
        Ok(())
    }
    fn navigate(
        &mut self,
        slot: usize,
        actor: crate::targets::Actor,
        c: &mut Combat,
        world: &crate::collision::World,
    ) {
        let g = &mut self.game;
        let client = self.bots[slot];
        let runner = &mut self.runners[slot];
        if g.world.graph.is_none() {
            let agent = g.world.ai_clients.get_mut(&client).unwrap();
            let feet = actor.center - crate::collision::UP * actor.half.2;
            agent
                .travel
                .observe(g.world.now, feet, agent.destination, agent.tolerance);
        }
        let mut destination = g.world.ai_clients[&client].destination;
        let nexus = g.world.positions[&NEXUS];
        if destination == Some(nexus) {
            let feet = actor.center - crate::collision::UP * actor.half.2;
            if let Some(p) = runner.descent.next(&self.descents, feet, nexus) {
                destination = Some(p);
            }
        } else {
            runner.descent = Default::default();
        }
        if destination != Some(nexus) || nexus.2 - actor.center.2 <= g.world.nexus_half.2 {
            runner.approach = None;
        } else if c.range.at_rest(slot) {
            let profile = &c.settings.damage.profiles[actor.armour];
            let feet = actor.center - crate::collision::UP * actor.half.2;
            if runner.approach.is_none_or(|p| (feet - p).length() < 1.)
                && g.world.now >= runner.next_plan
            {
                let jump = if self.descents.is_empty() {
                    flight::plan(world, profile, actor.center, nexus)
                } else {
                    flight::platform(world, profile, actor.center, nexus, g.world.nexus_half.2)
                };
                if let Some(jump) = jump {
                    let started = c
                        .range
                        .start_jump(slot, jump.velocity, jump.burn, jump.energy);
                    runner.approach = None;
                    c.range.runner_goal(
                        slot,
                        started.then_some((nexus, g.world.ai_clients[&client].tolerance)),
                    );
                    return;
                }
                runner.next_plan = g.world.now + crate::script::ctf::POLL_MS as f32;
                runner.approach = flight::approach(world, profile, actor.center, nexus);
            }
            if let Some(p) = runner.approach {
                destination = Some(p);
            }
        }
        let goal = runner
            .steering
            .steer(&g.world, client, c, actor, world, destination);
        c.range.runner_goal(slot, goal);
    }
    pub(crate) fn death_pose(&self, c: &Combat, frame: &mut crate::TargetFrame) {
        let w = &self.game.world;
        let Some(rigs) = &c.range.rigs else { return };
        for agent in w.ai_clients.values() {
            let Some((seq, start)) = &w.avatars[&agent.body].death_action else {
                continue;
            };
            let Some(actor) = c
                .range
                .roster()
                .nth(agent.slot)
                .filter(|a| a.death.is_some())
            else {
                continue;
            };
            if let Some(pose) = rigs[actor.armour].death_pose(seq, (w.now - start) / 1000.) {
                let (center, forward) = c.range.orientation(agent.slot);
                frame.fallen(
                    center - crate::collision::UP * actor.half.2,
                    forward,
                    actor.armour,
                    pose,
                );
            }
        }
    }
    pub(crate) fn take_notice(&mut self) -> Option<Notice> {
        self.notices.pop_front()
    }
    pub(crate) fn take_pack_drop(&mut self) -> Option<(usize, crate::settings::Pack)> {
        self.game.world.drop_packs.pop_front()
    }
    pub(crate) fn pickup_sound(&mut self, eye: V, right: V) -> Option<(&[u8], [f32; 2])> {
        let w = &mut self.game.world;
        if let Some(body) = w.pickups.sound.take() {
            return self.pickups.audio(w.positions[&body] - eye, right);
        }
        if let Some(pos) = w.pickups.pickup.take() {
            return self.pickups.item.audio(pos - eye, right);
        }
        if w.pickup.is_none() {
            let (body, key) = w.chat.audio.pop_first()?;
            return self.voices.mix(&key, w.positions[&body] - eye, right);
        }
        let body = w.pickup.take()?;
        let offset = w.positions[&body] - eye;
        let gain = self.pickup.gain(offset.length());
        (gain > 0.).then_some((&self.clip, [gain, crate::combat::stereo_pan(offset, right)]))
    }
    pub(crate) fn panel(&self) -> ([u32; 4], &[u8]) {
        (self.hud.rect, &self.hud.pixels)
    }
    pub(crate) fn flag_key(&mut self, down: bool, yaw: f32) -> Result<(), String> {
        let g = &mut self.game;
        g.world.avatars.get_mut(&PLAYER).unwrap().yaw = yaw;
        g.run("throwFlag", &[Num(down as u8 as f32)])?;
        if std::mem::take(&mut g.world.throw) && !g.world.dead {
            g.run("serverCmdThrowFlag", &[Object(CLIENT)])?;
        }
        Ok(())
    }
    pub(crate) fn pickups(&self) -> &[Shape] {
        &self.pickups.models
    }
    pub(crate) fn pickup_visibility(&self) -> [u32; 8] {
        self.game.world.pickups.mask()
    }
    pub(crate) fn flag_model(&self) -> &Shape {
        &self.flags.model
    }
    pub(crate) fn flag_poses(
        &self,
        out: &mut [[f32; 8]],
        c: &Combat,
        view: &crate::movement::ChaseView,
    ) -> usize {
        let w = &self.game.world;
        let count = out.len().min(FLAG_SLOTS);
        for (index, pose) in out[..count].iter_mut().enumerate() {
            let hidden = [0., 0., 0., 1., 0., 0., 0., -1.];
            *pose = if index >= flags::DISPLAY {
                match index - flags::DISPLAY {
                    0 if w.avatars[&PLAYER].flag_slot.is_some() => c
                        .range
                        .rigs
                        .as_ref()
                        .and_then(|rigs| self.mount.pose(&rigs[c.player_profile], view))
                        .unwrap_or(hidden),
                    n if n > 0 && n <= self.bots.len() => {
                        let agent = &w.ai_clients[&self.bots[n - 1]];
                        w.avatars[&agent.body]
                            .flag_slot
                            .and_then(|_| c.range.flag_pose(agent.slot, &self.mount))
                            .unwrap_or(hidden)
                    }
                    _ => hidden,
                }
            } else if let Some(id) = w.flags.get(index) {
                let [a, b, c, d] = w.drops[id].rotation;
                let V(x, y, z) = w.positions[id];
                // 1 is the normal model and 2 is reserved for wrecks. Each
                // allocated skin follows the base layer in the scene atlas.
                let skin = w.drops[id].target.map_or(1., |index| 3. + index as f32);
                [a, b, c, d, x, y, z, skin]
            } else {
                hidden
            };
        }
        count
    }
    pub(crate) fn weapon_input(&mut self, c: &Combat, key: u32) -> Result<Option<Weapon>, String> {
        if c.status.health <= 0. {
            return Ok(None);
        }
        let Some((command, value)) = self.keys.request(key)? else {
            return Ok(None);
        };
        let name = match command.as_str() {
            "use" => return Ok(Weapon::from_item(&value.text()?).filter(|w| c.carries(*w))),
            "selectweaponslot" => "serverCmdSelectWeaponSlot",
            "cycleweapon" => "serverCmdCycleWeapon",
            _ => return Err(format!("unknown weapon control {command}")),
        };
        let g = &mut self.game;
        crate::script::controls::weapon::sync_slots(&mut g.fields, PLAYER, c);
        for w in Weapon::ALL {
            if let Some(item) = &self.ammo[w as usize] {
                g.fields.put(
                    PLAYER,
                    &format!("inv[{item}]"),
                    Num(c.ammo[w as usize] as f32),
                );
            }
        }
        g.world.mounted = if c.unarmed {
            None
        } else {
            g.world.items.id(c.status.weapon.image())
        };
        let spawn = std::mem::take(&mut g.world.avatars.get_mut(&PLAYER).unwrap().selected);
        let result = g.run(name, &[Object(CLIENT), value]);
        let requested = std::mem::replace(
            &mut g.world.avatars.get_mut(&PLAYER).unwrap().selected,
            spawn,
        );
        result?;
        Ok(Weapon::from_item(&requested).filter(|w| c.carries(*w)))
    }
    pub(crate) fn equip(&self, c: &mut Combat) -> Result<(), String> {
        let w = &self.game.world;
        let count = |item: &str| {
            self.game
                .fields
                .get(PLAYER, &format!("inv[{item}]"))
                .and_then(|v| v.number().ok())
                .unwrap_or_default() as u32
        };
        let mut weapons = vec![];
        for i in 0..self.game.number(PLAYER, "weaponSlotCount")? as usize {
            let item = self
                .game
                .fields
                .get(PLAYER, &format!("weaponSlot[{i}]"))
                .ok_or("missing slot")?
                .text()?;
            weapons.push(
                Weapon::from_item(&item).ok_or_else(|| format!("unrecognized weapon {item}"))?,
            );
        }
        let selected =
            Weapon::from_item(&w.avatars[&PLAYER].selected).ok_or("missing Hunters weapon")?;
        let ammo = std::array::from_fn(|i| self.ammo[i].as_deref().map_or(0, count));
        let hand = &c
            .settings
            .equipment
            .as_ref()
            .ok_or("missing HUD")?
            .weapons
            .hand;
        let mut items = hand.counts(&BTreeMap::new());
        for (item, n) in &mut items {
            *n = count(item);
        }
        c.inventory_panel = hand.purchase(&items)?;
        c.stock.items = items;
        c.role_weapons(weapons, ammo, selected);
        c.worn_pack = crate::settings::purchase::PACKS
            .into_iter()
            .find_map(|(item, pack)| (count(item) > 0).then_some(pack));
        c.mount_energy_pack();
        c.sync_weapon_hud(true);
        Ok(())
    }
}

#[test]
#[ignore = "local installer"]
fn hunters_desktop() -> Result<(), String> {
    let (inv, settings) =
        Inventory::load_game(std::path::Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let (_, _, mode) = inv.hunters("dusttodust").map_err(|e| e.to_string())?;
    mine_encounter(mode, settings.clone())?;
    let mut failures = vec![];
    for name in scenes(&inv)?.keys() {
        if let Err(error) = desktop_map(&inv, settings.clone(), name) {
            failures.push(format!("{name}: {error}"));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
    Ok(())
}
#[cfg(test)]
fn desktop_map(
    inv: &Inventory,
    settings: crate::settings::Settings,
    name: &str,
) -> Result<(), String> {
    let (t, sky, mode) = inv.hunters(name).map_err(|e| e.to_string())?;
    inv.tiles(&t.materials).map_err(|e| e.to_string())?;
    assert!(t.ctf.is_none() && t.tr2.is_none());
    assert!(t.fixtures.len() + t.visuals.len() >= 3, "{name}");
    let mut mesh = inv.interiors(&t.instances).map_err(|e| e.to_string())?;
    inv.append_shapes(&mut mesh, &t.fixtures)
        .map_err(|e| e.to_string())?;
    if name == "rimehold" {
        let world = crate::collision::World::new(&t, &mesh, &settings.ground);
        let mut pool = mode.game.world.pool.clone().unwrap();
        for _ in 0..12 {
            let start = pool.pick(1)?.0 + crate::collision::UP;
            let end = pool.pick(2)?.0 + crate::collision::UP;
            for mask in [
                u32::MAX,
                crate::collision::TERRAIN | crate::collision::INTERIOR,
            ] {
                assert_eq!(
                    world.obstructed(start, end - start, mask),
                    world.cast_masked(start, end - start, 0, mask).is_some(),
                    "{start:?} to {end:?}"
                );
            }
        }
    }
    let mut sim = crate::movement::Simulation::new(&t, &mesh, settings);
    sim.append_vehicle_scene(inv, &mut mesh, &t)
        .map_err(|e| e.to_string())?;
    sim.set_mission_water(&sky);
    sim.start_hunters(mode)?;
    let mut poses = [[0.; 8]; 120];
    let count = sim.deployment_pose(&mut poses);
    assert!(
        poses[count - FLAG_SLOTS..count].iter().all(|p| p[7] < 0.),
        "{name} lost flag slots"
    );
    assert_ne!(sim.nexus_layers(), [0; 4], "{name}");
    let state = sim.advance(0.032, Default::default());
    sim.flag_key(true, 0., 0.)?;
    sim.flag_key(false, 0., 0.)?;
    assert!(state.eye.iter().all(|f| f.is_finite()));
    assert_eq!(state.combat.weapon, Weapon::Disc);
    assert_eq!(state.combat.ammo, 15);
    assert_eq!(sim.ctf_weapon_key(1)?, Some(Weapon::Blaster));
    assert_eq!(sim.ctf_weapon_key(2)?, Some(Weapon::Chain));
    assert_eq!(sim.ctf_weapon_key(11)?, Some(Weapon::Targeter));
    assert_eq!(sim.ctf_weapon_key(24)?, Some(Weapon::Chain));
    assert_eq!(sim.ctf_weapon_key(25)?, Some(Weapon::Blaster));
    assert!(state.combat.health > 0.);
    assert_eq!(sim.targets().count, 1, "{name}");
    assert_eq!(sim.targets().friendly, 0, "{name}");
    assert_eq!(sim.targets().return_fire, 1, "{name}");
    let start = sim.targets().instances[0];
    let mut fired = false;
    for _ in 0..50 {
        sim.advance(0.032, Default::default());
        fired |=
            sim.targets().shot_volume.iter().any(|&v| v > 0.) || sim.targets().muzzles[0][3] > 0.;
    }
    assert_eq!(sim.targets().return_fire, 1, "{name}");
    let end = sim.targets().instances[0];
    assert!(
        fired || start[..3] != end[..3],
        "{name}: no patrol or attack"
    );
    Ok(())
}

fn collect(
    queue: &mut std::collections::VecDeque<Notice>,
    c: &Combat,
    world: &mut World,
) -> Result<(), String> {
    for mut packet in world.messages.drain(..) {
        if let Some(ui) = &c.settings.equipment {
            if matches!(packet.get(1),Some(Text(line)) if !line.is_empty()) {
                packet.insert(0, Object(CLIENT));
                let notice = ui.client_notice(&[packet])?;
                if notice != Notice::default() {
                    if queue.len() >= 32 {
                        queue.pop_front();
                    }
                    queue.push_back(notice);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
fn mine_encounter(mut mode: Live, settings: crate::settings::Settings) -> Result<(), String> {
    let at = mode.nexus() + V(60., 0., -10.);
    let player = at + V(120., 0., 0.);
    let mut scene = crate::collision::World::empty();
    scene.insert(
        at + V(-200., -100., 0.),
        at + V(200., -100., 0.),
        at + V(0., 160., 0.),
    );
    let mut c = Combat::new(Default::default(), settings);
    c.queued_loadout = 1;
    c.resupply();
    let advance = |c: &mut Combat| {
        c.tick(
            crate::movement::DT,
            &scene,
            player + V(0., 0., 1.5),
            &mut V::default(),
            V(0., 1., 0.),
        );
    };
    c.deploy_test_mine(at, advance);
    // The bot is already in motion when the mine is encountered, after deployment.
    mode.game.advance(1000)?;
    let (serial, center) = c.deployed_mines().next().ok_or("no mine")?;
    let feet = V(center.0 - 12., center.1, at.2);
    c.range.join_bot(
        c.settings.damage.profiles[0],
        feet,
        0.,
        mode.game.world.bot_team,
    );
    mode.equip_bot(BOT, &mut c)?;
    mode.game.world.positions.insert(BOT_BODY, feet);
    mode.game
        .world
        .positions
        .insert(PLAYER, feet + V(7., 0., 0.));
    c.range.aim_targets[0] = crate::targets::AimTarget::Local;
    mode.choose_weapon(BOT, &mut c)?;
    assert_eq!(c.range.equipment(0).0, Weapon::Chain);
    mode.game.world.positions.insert(PLAYER, player);
    mode.choose_weapon(BOT, &mut c)?;
    assert_eq!(c.range.equipment(0).0, Weapon::Disc);
    c.range.aim_targets[0] = crate::targets::AimTarget::Hold;
    let rounds = c.range.equipment(0).1.unwrap();
    c.range.follow_goals(|_| Some((center, 0.25)));
    for _ in 0..35 {
        c.range.tick(&scene, crate::movement::DT);
    }
    let mut targeted = false;
    for _ in 0..600 {
        mode.step(&mut c, &scene, player, &mut V::default(), false)?;
        targeted |= c.range.aim_targets[0] == crate::targets::AimTarget::Mine(serial);
        advance(&mut c);
        if c.deployed_mines().next().is_none() {
            break;
        }
    }
    assert!(targeted);
    assert!(c.deployed_mines().next().is_none());
    let left = c.runner_ammo(0).unwrap();
    assert!(left < rounds);
    mode.next_think = 0.;
    mode.step(&mut c, &scene, player, &mut V::default(), false)?;
    assert_eq!(mode.game.number(BOT_BODY, "inv[discammo]")?, left as f32);
    c.range.aim_targets[0] = crate::targets::AimTarget::Local;
    mode.game
        .world
        .positions
        .insert(PLAYER, feet + V(7., 0., 0.));
    mode.choose_weapon(BOT, &mut c)?;
    assert_eq!(c.range.equipment(0).0, Weapon::Chain);
    mode.game.world.positions.insert(PLAYER, player);
    mode.choose_weapon(BOT, &mut c)?;
    assert_eq!(c.range.equipment(0), (Weapon::Disc, Some(left)));
    assert!(c.range.roster().next().unwrap().death.is_none());
    Ok(())
}

#[test]
#[ignore = "local installer"]
fn hunters_peer_fire() -> Result<(), String> {
    let (inv, settings) =
        Inventory::load_game(Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let (_, _, mut mode) = inv.hunters("dusttodust").map_err(|e| e.to_string())?;
    let mut combat = Combat::new(Default::default(), settings);
    let mut scene = crate::collision::World::empty();
    scene.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
    let extra = 50;
    let g = &mut mode.game;
    g.register_client(extra, 51, 52, "Scout", true)?;
    for callback in [
        "HuntersGame::assignClientTeam",
        "HuntersGame::resetScore",
        "HuntersGame::onAIRespawn",
    ] {
        g.run(callback, &[Object(GAME), Object(extra)])?;
    }
    g.run(
        "HuntersGame::playerSpawned",
        &[Object(GAME), Object(51), Object(ARMOR)],
    )?;
    let task = g.number(extra, "huntersTask")? as u32;
    g.run("AIHuntersTask::assume", &[Object(task), Object(extra)])?;
    for (client, x) in [(BOT, 0.), (extra, 7.)] {
        let agent = &g.world.ai_clients[&client];
        combat.range.spawn_bot(
            agent.slot,
            combat.settings.damage.profiles[0],
            V(x, 0., 0.),
            0.,
            g.number(client, "team")? as u8,
        )?;
        let center = combat.range.roster().nth(agent.slot).unwrap().center;
        g.world.positions.insert(agent.body, center);
        g.fields.put(agent.body, "position", Vector(center));
    }
    let player = V(0., 60., 1.);
    g.world.positions.insert(PLAYER, player);
    g.fields.put(PLAYER, "position", Vector(player));
    for client in [BOT, extra] {
        mode.equip_bot(client, &mut combat)?;
        let g = &mut mode.game;
        g.world.ai_clients.get_mut(&client).unwrap().hidden_ms = None;
        g.arbitrate(client, true)?;
        Live::aim(&g.world, client, &mut combat);
        mode.choose_weapon(client, &mut combat)?;
    }
    use crate::targets::AimTarget;
    assert_eq!(
        combat.range.aim_targets[..2],
        [AimTarget::Peer(1), AimTarget::Peer(0)]
    );
    for slot in 0..2 {
        assert_eq!(combat.range.equipment(slot).0, Weapon::Chain);
    }
    // A dead local player waiting to respawn must not suspend peer combat.
    let health = combat.status.health;
    combat.status.health = 0.;
    for _ in 0..400 {
        combat.tick(
            crate::movement::DT,
            &scene,
            player,
            &mut V::default(),
            V(0., 1., 0.),
        );
        if (0..2).all(|i| combat.range.damage_fraction(i) > 0.) {
            break;
        }
    }
    for slot in 0..2 {
        assert!(
            combat.range.damage_fraction(slot) > 0.,
            "runner {slot} was not hit"
        );
    }
    combat.status.health = health;
    combat.range.aim_targets[1] = AimTarget::Hold;
    for _ in 0..600 {
        combat.tick(
            crate::movement::DT,
            &scene,
            player,
            &mut V::default(),
            V(0., 1., 0.),
        );
        if combat.range.roster().nth(1).unwrap().death.is_some() {
            break;
        }
    }
    // A fallen actor can appear in multiple updates before respawn.
    for _ in 0..2 {
        Live::combat_events(&mut mode.game, &mut combat)?;
    }
    assert_eq!(mode.game.number(BOT, "kills")?, 1.);
    assert_eq!(mode.game.number(extra, "deaths")?, 1.);
    assert!(!mode.game.world.dead);
    assert!(mode.game.world.avatars[&51].dead);
    assert!(mode.game.world.avatars[&51].death_action.is_some());
    assert_eq!(
        mode.take_pack_drop(),
        Some((1, crate::settings::Pack::Energy))
    );
    mode.game.advance(2000)?;
    assert_eq!(mode.game.number(extra, "waitRespawn")?, 0.);
    mode.game.revive(extra, 51)?;
    combat.range.spawn_bot(
        1,
        combat.settings.damage.profiles[0],
        V(14., 0., 0.),
        0.,
        mode.game.number(extra, "team")? as u8,
    )?;
    mode.equip_bot(extra, &mut combat)?;
    assert_eq!(combat.range.live_ids().count(), 2);
    assert!(!mode.game.world.avatars[&51].dead);
    Ok(())
}

#[test]
#[ignore = "local installer"]
fn hunters_mission_pickups() -> Result<(), String> {
    let (inv, settings) =
        Inventory::load_game(std::path::Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let (terrain, _, mut mode) = inv.hunters("dusttodust").map_err(|e| e.to_string())?;
    assert!(terrain.pickups.len() > 36);
    let locate = |name: &str| {
        mode.game
            .world
            .pickups
            .data
            .iter()
            .position(|id| Some(*id) == mode.game.world.items.id(name))
            .unwrap()
    };
    let pack = locate("RepairPack");
    let plasma = locate("Plasma");
    let patch = locate("RepairPatch");
    let kit = locate("RepairKit");
    let grenade = locate("ConcussionGrenade");
    let mine = locate("Mine");
    let disc = locate("DiscAmmo");
    let p = mode.game.world.positions[&(pickups::FIRST + patch as u32)];
    let mut c = Combat::new(Default::default(), settings);
    let world = crate::collision::World::empty();
    c.range.join_bot(
        c.settings.damage.profiles[0],
        p - V(8., 0., 0.),
        0.,
        mode.game.world.bot_team,
    );
    mode.equip_bot(BOT, &mut c)?;
    mode.equip(&mut c)?;
    let actor = c.range.roster().next().unwrap();
    let g = &mut mode.game;
    g.world.positions.insert(PLAYER, p);
    g.world.positions.insert(BOT_BODY, actor.center);
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, true)?;
    assert!(!g.world.pickups.hidden[patch]);
    c.status.health *= 0.5;
    let damaged = c.status.health;
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, true)?;
    assert!(g.world.pickups.hidden[patch]);
    assert_eq!(g.world.pickups.sound, Some(PLAYER));
    let time = g
        .fields
        .global_value("$ItemRespawnTime")
        .unwrap()
        .number()? as u32;
    g.advance(time - 1)?;
    assert!(g.world.pickups.hidden[patch]);
    g.advance(1)?;
    assert!(!g.world.pickups.hidden[patch]);
    c.tick(
        crate::movement::DT,
        &world,
        p,
        &mut V::default(),
        V(0., 1., 0.),
    );
    assert!(c.status.health > damaged);
    g.world.positions.insert(PLAYER, p + V(200., 0., 0.));
    g.world.avatars.get_mut(&BOT_BODY).unwrap().damage = 0.55;
    g.fields.put(BOT_BODY, "inv[RepairKit]", Num(0.));
    g.world.ai_clients.get_mut(&BOT).unwrap().hidden_ms = Some(60000.);
    g.world.ai_clients.get_mut(&BOT).unwrap().bot_half = actor.half.2;
    // In the mission, the closest health item by walking distance can
    // differ from the closest by straight line in our empty collision scene.
    let old = (g.world.clone(), g.fields.clone());
    let repair = g.world.positions[&(pickups::FIRST + kit as u32)];
    let to_kit = g
        .world
        .call(Some(BOT), "getpathdistance", &[Vector(repair)])?
        .number()?;
    let to_patch = g
        .world
        .call(Some(BOT), "getpathdistance", &[Vector(p)])?
        .number()?;
    g.decide()?;
    assert!(to_kit < to_patch, "{to_kit} {to_patch}");
    assert_eq!(g.world.ai_clients[&BOT].destination, Some(repair));
    (g.world, g.fields) = old;
    g.world.graph = None;
    g.decide()?;
    assert_eq!(g.world.ai_clients[&BOT].destination, Some(p));
    assert_eq!(
        g.world.ai_clients[&BOT]
            .active_task
            .map(|id| g.world.tasks[&id].name.as_str()),
        Some("aipickupitemtask")
    );
    g.world.positions.insert(BOT_BODY, p);
    c.range.bullet(&c.settings.damage, 0);
    let before = c.range.damage_fraction(0);
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, true)?;
    assert_eq!(g.world.pickups.sound, Some(BOT_BODY));
    assert!(c.range.damage_fraction(0) < before);
    g.world.positions.insert(BOT_BODY, p + V(200., 0., 0.));
    let ammo = g.world.positions[&(pickups::FIRST + disc as u32)];
    g.world.positions.insert(PLAYER, ammo);
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(!g.world.pickups.hidden[disc]);
    c.ammo[Weapon::Disc as usize] = 12;
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(g.world.pickups.hidden[disc]);
    assert_eq!(c.status.ammo, 15);
    assert!(g.world.pickups.pickup.take().is_some());
    g.world
        .positions
        .insert(PLAYER, g.world.positions[&(pickups::FIRST + kit as u32)]);
    c.stock.items.insert("repairkit".into(), 0);
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert_eq!(c.stock.items["repairkit"], 1);
    assert!(g.world.pickups.hidden[kit]);
    g.advance(time)?;
    g.world.positions.insert(BOT_BODY, ammo);
    c.range.change_weapon(0, (Weapon::Disc, 1));
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert_eq!(g.number(BOT_BODY, "inv[discammo]")?, 6.);
    assert_eq!(c.range.equipment(0).1, Some(6));
    g.advance(time)?;
    g.world.positions.insert(PLAYER, ammo);
    c.worn_pack = Some(crate::settings::Pack::Ammo);
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert_eq!(c.status.ammo, 20);
    c.worn_pack = None;
    g.world
        .positions
        .insert(PLAYER, g.world.positions[&(pickups::FIRST + mine as u32)]);
    c.stock.items.insert("mine".into(), 0);
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(c.stock.items["mine"] > 0);
    g.world.positions.insert(
        PLAYER,
        g.world.positions[&(pickups::FIRST + grenade as u32)],
    );
    c.stock.items.insert("grenade".into(), 1);
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(!g.world.pickups.hidden[grenade]);
    for (name, count) in &mut c.stock.items {
        if name.ends_with("grenade") {
            *count = 0;
        }
    }
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(c.stock.items["concussiongrenade"] > 0);
    let pack_pos = g.world.positions[&(pickups::FIRST + pack as u32)];
    g.world.positions.insert(PLAYER, pack_pos);
    c.worn_pack = Some(crate::settings::Pack::Energy);
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(!g.world.pickups.hidden[pack]);
    c.worn_pack = None;
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(g.world.pickups.hidden[pack]);
    assert_ne!(g.world.pickups.mask()[pack / 32] & (1 << (pack % 32)), 0);
    assert_eq!(c.worn_pack, Some(crate::settings::Pack::Repair));
    let gun_pos = g.world.positions[&(pickups::FIRST + plasma as u32)];
    g.world.positions.insert(PLAYER, gun_pos);
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(!g.world.pickups.hidden[plasma]);
    c.weapons.retain(|w| *w != Weapon::Chain);
    g.world.avatars.get_mut(&PLAYER).unwrap().mounted = true;
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(!g.world.pickups.hidden[plasma]);
    g.world.avatars.get_mut(&PLAYER).unwrap().mounted = false;
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(g.world.pickups.hidden[plasma]);
    assert!(c.carries(Weapon::Plasma));
    g.advance(time)?;
    assert!(!g.world.pickups.hidden[pack]);
    assert!(!g.world.pickups.hidden[plasma]);
    g.world.positions.insert(BOT_BODY, pack_pos);
    for (name, _) in crate::settings::purchase::PACKS {
        g.fields.put(BOT_BODY, &format!("inv[{name}]"), Num(0.));
    }
    mode.pickups
        .step(g, &mut c, &[(BOT_BODY, actor)], &world, false)?;
    assert!(g.world.pickups.hidden[pack]);
    assert_eq!(g.number(BOT_BODY, "inv[repairpack]")?, 1.);
    c.ammo[Weapon::Plasma as usize] = 1;
    let key = c
        .weapons
        .iter()
        .position(|&gun| gun == Weapon::Plasma)
        .unwrap() as u32
        + 1;
    assert_eq!(mode.weapon_input(&c, key)?, Some(Weapon::Plasma));
    Ok(())
}
#[test]
#[ignore = "local installer"]
fn hunters_scoreboard() -> Result<(), String> {
    let inv = Inventory::load(Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let (_, _, mut mode) = inv.hunters("dusttodust").map_err(|e| e.to_string())?;
    mode.toggle_score()?;
    assert!(mode.board.open);
    assert_eq!(mode.board.updates, 1);
    let board = mode
        .score_pixels()
        .ok_or("missing Hunters scoreboard")?
        .to_vec();
    assert_eq!(board.len(), 640 * 480 * 4);
    mode.game.fields.put(BOT, "flagCount", Num(7.));
    mode.game.fields.put(BOT, "flagPoints", Num(17.));
    mode.game
        .run("HuntersGame::recalcScore", &[Object(GAME), Object(BOT)])?;
    mode.game.advance(2999)?;
    assert!(mode.game.world.scores.is_empty());
    mode.game.advance(1)?;
    let rows = mode
        .game
        .world
        .scores
        .iter()
        .filter(|p| matches!(p.first(),Some(Text(k)) if k=="SetLineHud"))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][5].text()?, "Bot");
    assert_eq!(rows[0][6].number()?, 17.);
    assert_eq!(rows[0][7].number()?, 6.);
    assert_eq!(rows[0][8].text()?, "<color:00dc00>");
    mode.board.receive(mode.game.world.scores.drain(..))?;
    assert_ne!(mode.score_pixels().unwrap(), board);
    mode.toggle_score()?;
    assert!(mode.score_pixels().is_none());
    mode.game.advance(3000)?;
    assert!(mode.game.world.scores.is_empty());
    Ok(())
}

#[test]
#[ignore = "local installer"]
fn hunters_nexus_animation() -> Result<(), String> {
    let inv = Inventory::load(Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let (t, _, mut mode) = inv.hunters("dusttodust").map_err(|e| e.to_string())?;
    let mut mesh = crate::interior::Mesh::default();
    let mut rigs = vec![];
    let mut next = 0;
    for (id, shape) in &t.nexus {
        inv.append_shapes(&mut mesh, [shape])
            .map_err(|e| e.to_string())?;
        let rig = inv
            .bind_nexus(&mut mesh, *id, shape, next)
            .map_err(|e| e.to_string())?;
        next = rig.end();
        rigs.push((*id, rig));
    }
    assert_eq!(rigs.len(), 5);
    assert!(next + FLAG_SLOTS <= 120);
    let pose = |m: &Live| {
        let mut out = [[0.; 8]; 120];
        for (_, rig) in &rigs {
            m.animate_nexus(rig, &mut out);
        }
        out
    };
    let center = &rigs.iter().find(|(i, _)| *i == 0).unwrap().1;
    let end = center.end();
    let first = center.image_layers(0).unwrap();
    assert_eq!(center.image_layers(1000), Some(first));
    assert_eq!(
        center.image_layers(500),
        Some([first[1], first[0], first[3], first[2]])
    );
    assert_ne!(center.image_layers(34), Some(first));
    assert!(!mesh.power_lights.is_empty());
    let active = |m: &Live| {
        pose(m)[end - 4..end]
            .iter()
            .map(|p| p[7] > 0.)
            .collect::<Vec<_>>()
    };
    assert_eq!(active(&mode), [true, true, false, false]);
    let start = pose(&mode);
    mode.game.advance(500)?;
    let later = pose(&mode);
    assert!(start.iter().zip(later).any(|(a, b)| a[..4] != b[..4]));
    assert!(start.iter().zip(later).any(|(a, b)| a[7] != b[7]));
    for (method, enabled) in [("setNexusDisabled", false), ("setNexusEnabled", true)] {
        mode.game
            .run(&format!("HuntersGame::{method}"), &[Object(GAME)])?;
        mode.game.advance(1100)?;
        assert_eq!(active(&mode), [enabled, enabled, !enabled, !enabled]);
    }
    for reverse in [false, true] {
        mode.game.run("HuntersGame::flashNexus", &[Object(GAME)])?;
        for pair in mode.game.world.threads {
            assert_eq!(pair[1].reverse, reverse);
        }
        mode.game.advance(250)?;
        assert_ne!(pose(&mode)[end - 1][7], start[end - 1][7]);
        mode.game.advance(250)?;
    }
    Ok(())
}

#[test]
#[ignore = "local installer"]
fn hunters_navigation_distance() -> Result<(), String> {
    let inv = Inventory::load(Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let (_, _, mut mode) = inv.hunters("dusttodust").map_err(|e| e.to_string())?;
    let w = &mut mode.game.world;
    let graph = w.graph.clone().ok_or("missing Dust to Dust graph")?;
    let items: Vec<_> = (0..w.pickups.hidden.len())
        .map(|i| w.positions[&(pickups::FIRST + i as u32)])
        .collect();
    let mut example = None;
    for &from in &items {
        for &to in &items {
            if let Some(path) = graph.route(from, to) {
                let mut last = from;
                let mut total = 0.;
                for p in path {
                    total += (p - last).length();
                    last = p;
                }
                if total > (from - to).length() + 1. {
                    example = Some((from, to, total));
                    break;
                }
            }
        }
        if example.is_some() {
            break;
        }
    }
    let (from, to, total) = example.ok_or("no routed item pair")?;
    w.ai_clients.get_mut(&BOT).unwrap().bot_half = 1.;
    w.positions.insert(BOT_BODY, from + crate::collision::UP);
    for _ in 0..2 {
        assert_eq!(
            w.call(Some(BOT), "getpathdistance", &[Vector(to)])?
                .number()?,
            total
        );
    }
    assert_eq!(w.paths.len(), 1);
    w.graph = None;
    w.paths.clear();
    assert_eq!(
        w.call(Some(BOT), "getpathdistance", &[Vector(to)])?
            .number()?,
        (from - to).length()
    );
    // A failed route takes precedence over the cached direct estimate.
    let travel = &mut w.ai_clients.get_mut(&BOT).unwrap().travel;
    travel.observe(w.now, from, Some(to), 0.);
    w.now += 16000.;
    travel.observe(w.now, from, Some(to), 0.);
    assert_eq!(
        w.call(Some(BOT), "getpathdistance", &[Vector(to)])?
            .number()?,
        -1.
    );
    w.now += 31000.;
    assert_eq!(
        w.call(Some(BOT), "getpathdistance", &[Vector(to)])?
            .number()?,
        (from - to).length()
    );
    Ok(())
}

#[test]
#[ignore = "local installer"]
fn hunters_returns_flags_from_both_underground_entrances() {
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let (t, _, mut mode) = inv.hunters("rimehold").unwrap();
    let mut mesh = inv.interiors(&t.instances).unwrap();
    inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
    let world = crate::collision::World::new(&t, &mesh, &settings.ground);
    let mut c = Combat::new(Default::default(), settings);
    mode.join_bot(&mut c, &world, V::default()).unwrap();
    let nexus = mode.nexus();
    assert!(mode.descents.len() > 2);
    for (index, offset) in [(0, 44.), (0, 0.), (1, 0.)] {
        let entry = mode.descents[index][0];
        let p = if offset == 0. {
            entry
        } else {
            world
                .cast(entry + V(0., offset, 20.), crate::collision::UP * (-80.))
                .unwrap()
        };
        c.clear_targets();
        c.range.join_bot(
            c.settings.damage.profiles[0],
            p,
            0.,
            mode.game.world.bot_team,
        );
        c.range.start_match();
        mode.runners[0] = Runner::default();
        mode.game
            .world
            .ai_clients
            .get_mut(&BOT)
            .unwrap()
            .destination = Some(nexus);
        mode.game.fields.put(BOT, "flagCount", Num(5.));
        let before = mode.game.number(BOT, "score").unwrap();
        let mut scored = false;
        for _ in 0..11000 {
            let a = c.range.roster().next().unwrap();
            mode.game.world.positions.insert(BOT_BODY, a.center);
            mode.flags
                .step(
                    &mut mode.game,
                    &world,
                    c.settings.damage.profiles[0].gravity,
                    &[(BOT_BODY, true, a.half)],
                )
                .unwrap();
            if mode.game.number(BOT, "score").unwrap() > before {
                scored = true;
                break;
            }
            mode.game.world.now += crate::movement::DT * 1000.;
            mode.navigate(0, a, &mut c, &world);
            c.range.tick(&world, crate::movement::DT);
        }
        assert!(scored, "no scripted Nexus deposit from {p:?}");
    }
}

#[test]
#[ignore = "local installer"]
fn hunters_flag_skins() -> Result<(), String> {
    let (mut inv, settings) =
        Inventory::load_game(std::path::Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let (t, _, mut mode) = inv.hunters("dusttodust").map_err(|e| e.to_string())?;
    assert_eq!(t.flag_skins, ["blue", "yellow", "green"]);
    let mut mesh = inv.interiors(&t.instances).map_err(|e| e.to_string())?;
    inv.append_shapes(&mut mesh, &t.fixtures)
        .map_err(|e| e.to_string())?;
    let mut sim = crate::movement::Simulation::new(&t, &mesh, settings.clone());
    sim.append_vehicle_scene(&inv, &mut mesh, &t)
        .map_err(|e| e.to_string())?;
    let base = mesh
        .names
        .iter()
        .position(|s| s == "skins/base.hflag")
        .unwrap();
    assert!(mesh.vertices.iter().any(|v| v[3] == base as f32 + 0.875));
    let combat = Combat::new(Default::default(), settings);
    let mut poses = [[0.; 8]; FLAG_SLOTS];
    mode.game.fields.put(CLIENT, "flagCount", Num(76.));
    mode.game.release(PLAYER)?;
    mode.flag_poses(&mut poses, &combat, &Default::default());
    let mut seen = std::collections::BTreeSet::new();
    for (&id, pose) in mode.game.world.flags.iter().zip(poses) {
        let value = mode.game.number(id, "value")? as usize;
        seen.insert(value);
        let expected = match value {
            1 => "base",
            2 => "blue",
            4 => "yellow",
            8 => "green",
            _ => panic!("unexpected value {value}"),
        };
        let layer = base + (pose[7] as usize).saturating_sub(2);
        assert_eq!(mesh.names[layer], format!("skins/{expected}.hflag"));
        let offset = layer * 256 * 256 * 4;
        let pixel = &mesh.tiles[offset..offset + 4];
        assert_eq!(pixel[3], 255);
        assert!(pixel[0..3].iter().all(|&c| c > 0));
        if value == 1 {
            assert!(pixel[0] > pixel[1] && pixel[0] > pixel[2]);
        }
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [1, 2, 4, 8]);
    let source = inv.resources.get_mut("scripts/huntersgame.cs").unwrap();
    let pos = source.windows(6).position(|s| s == b"'Blue'").unwrap();
    source.splice(pos..pos + 6, b"'Green'".iter().copied());
    let (changed, _, _) = inv.hunters("dusttodust").map_err(|e| e.to_string())?;
    assert_eq!(changed.flag_skins[0], "green");
    Ok(())
}
