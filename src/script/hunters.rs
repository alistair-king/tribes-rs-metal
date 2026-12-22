//! Individual Hunters. Keep the mode isolated from Team Hunters and CTF.
mod cadence;
pub(super) mod debrief;
mod entrance;
mod flags;
mod flight;
mod gear;
mod pickups;
mod sets;
mod sparks;
mod stations;
mod steering;
mod zone;
pub const MAX_BOTS: usize = crate::targets::LIMIT;
pub(crate) const FLAG_SLOTS: usize = flags::DISPLAY + 1 + MAX_BOTS;
mod live;
const BLOCKS: [(u32, &str); 4] = [
    (10, "huntersflag1"),
    (11, "huntersflag2"),
    (12, "huntersflag4"),
    (13, "huntersflag8"),
];
use super::events::{Action, Events};
use super::{
    runtime::{
        Fields, Native, Program,
        Val::{self, *},
    },
    Definitions,
};
use crate::{collision::V, script::runtime::as_vector, Inventory};
pub use live::Live;
use std::path::Path;

const GAME: u32 = 1;
const CLIENT: u32 = 2;
const PLAYER: u32 = 3;
const FIRST_ITEM: u32 = 100000;
const NEXUS: u32 = 5;
const BASE: u32 = 25;
const CAP: u32 = 26;
const BOT: u32 = 6;
const GROUP: u32 = 7;
const ARMOR: u32 = 8;
const BOT_BODY: u32 = 14;
const CLEANUP: u32 = 23;
const SALES: u32 = 24;
const CORPSE: u32 = 70;

const MINE_BASE: u32 = 1_000_000;
const FLAGS: u32 = 15;
const DATA: u32 = 9;

#[derive(Clone, Default)]
struct Avatar {
    mounted: bool,
    in_zone: bool,
    damage_level: f32,
    pending_repair: f32,
    dead: bool,
    death_action: Option<(String, f32)>,
    velocity: V,
    yaw: f32,
    damage: f32,
    energy: f32,
    selected: String,
    flag_slot: Option<u32>,
    touching_nexus: bool,
}

#[derive(Clone)]
struct Task {
    owner: u32,
    name: String,
    clock: cadence::Clock,
    weight: Option<f32>,
}

#[derive(Clone, Default)]
struct Agent {
    slot: usize,
    body: u32,
    bot_half: f32,
    hidden_ms: Option<f32>,
    peer_hidden: std::collections::BTreeMap<u32, f32>,
    projectile: String,
    tolerance: f32,
    active_task: Option<u32>,
    mine_target: Option<u32>,
    range_goal: Option<(V, f32)>,
    victim_ms: Option<f32>,
    weight: f32,
    destination: Option<V>,
    travel: steering::Travel,
    blocked_pads: Vec<V>,
    inaccessible_pads: Vec<V>,
    probe_position: Option<V>,
    enemy: Option<u32>,
}
#[derive(Clone, Default)]
struct World {
    target_skins: Vec<String>,
    avatars: std::collections::BTreeMap<u32, Avatar>,
    clients: Vec<u32>,
    cameras: std::collections::BTreeSet<u32>,
    ai_clients: std::collections::BTreeMap<u32, Agent>,
    objectives: Vec<(u32, std::sync::Arc<Program>)>,
    sets: sets::Sets,
    mission: Vec<u32>,
    graph: Option<std::sync::Arc<super::ctf::nav::Graph>>,
    distances: super::ctf::nav::Distances,
    // Several task weights can ask about the same destination on one poll.
    paths: std::collections::BTreeMap<[u32; 6], f32>,
    threads: [[crate::shape::nexus::Thread; 2]; 3],
    sparks: sparks::Sparks,
    now: f32,
    clock_sent: u64,
    pickup: Option<u32>,
    harm: Vec<(u32, V, f32, f32)>,
    flash: f32,
    area: [f32; 4],
    zone: zone::Zone,
    nexus_half: V,
    cycle: bool,
    dead: bool,
    timers: Events,
    pads: stations::Pads,
    pickups: pickups::Items,
    mines: Vec<u32>,
    chat: super::ctf::chat::Queue,
    pool: Option<super::ctf::spawn::Spawns>,
    drop_packs: std::collections::VecDeque<(usize, crate::settings::Pack)>,
    #[cfg(test)]
    bot_team: u8,
    sensor_groups: std::collections::BTreeMap<u32, u32>,
    tasks: std::collections::BTreeMap<u32, Task>,
    next_task: u32,
    budget: cadence::Slicer,
    seed: u32,
    next: u32,
    flags: Vec<u32>,
    sales: Vec<u32>,
    deleted: Vec<u32>,
    drops: std::collections::BTreeMap<u32, flags::Drop>,
    throw: bool,
    impulses: std::collections::BTreeMap<u32, V>,
    items: super::ctf::inventory::Items,
    positions: std::collections::BTreeMap<u32, V>,
    mounted: Option<u32>,

    messages: Vec<Vec<Val>>,
    chat_packet: Option<Vec<Val>>,
    chat_events: Events,
    scores: Vec<Vec<Val>>,
}
impl Agent {
    fn hidden(&self, args: &[Val]) -> Option<f32> {
        let target = args
            .first()
            .and_then(|v| v.number().ok())
            .map(|v| v as u32)
            .unwrap_or(CLIENT);
        if target == CLIENT {
            self.hidden_ms
        } else {
            self.peer_hidden.get(&target).copied()
        }
    }
}
impl Native for World {
    // Nexus::onCollision cancels the pending event then invokes %game
    // without assigning it. Do not redirect the call to the named Game.
    fn ignore_missing_method(&self, caller: &str, local: &str, method: &str) -> bool {
        (caller, local, method) == ("nexus::oncollision", "%game", "sendflagcountmessage")
    }
    fn create(
        &mut self,
        class: Val,
        fields: std::collections::BTreeMap<&str, Val>,
    ) -> Result<Val, String> {
        if let Some(Text(name)) = fields.get("__name") {
            if class.text()?.eq_ignore_ascii_case("simgroup")
                && name.eq_ignore_ascii_case("FlagGroup")
            {
                return self.sets.bind("MissionCleanup/FlagGroup", FLAGS);
            }
            if class.text()?.eq_ignore_ascii_case("simset")
                && name.eq_ignore_ascii_case("HuntersYardSaleSet")
            {
                return self.sets.bind(name, SALES);
            }
        }
        if class.text()?.eq_ignore_ascii_case("simset") {
            return self
                .sets
                .create(&fields.get("__name").ok_or("missing AI set name")?.text()?);
        }
        let pos = as_vector(
            fields
                .get("position")
                .ok_or("missing mission object position")?,
        )?;
        let id = FIRST_ITEM + self.next;
        self.next += 1;
        match class.text()?.to_ascii_lowercase().as_str() {
            "item" => {
                self.drops.insert(id, flags::Drop::new(&fields)?);
            }
            "particleemissiondummy" => self.sparks.create(id, pos, &fields)?,
            "waypoint" => {}
            _ => return Err(format!("unknown Hunters class {class:?}")),
        }
        self.positions.insert(id, pos);
        Ok(Object(id))
    }
    fn method_table(&self, id: u32) -> u32 {
        if id != PLAYER && self.avatars.contains_key(&id) {
            BOT_BODY
        } else if self.pickups.has(id) {
            pickups::TABLE
        } else if self.pads.contains(id) {
            stations::TABLE
        } else if self.items.name(id).is_some() {
            sets::ITEM_DATA
        } else {
            id
        }
    }
    fn named_receiver(&self, name: &str) -> Option<u32> {
        name.parse()
            .ok()
            .filter(|id| self.clients.contains(id) || self.positions.contains_key(id))
            .or_else(|| self.items.id(name))
    }
    fn lookup(&self, key: &str) -> Result<Val, String> {
        if let Some(mask) = crate::collision::type_mask(key) {
            return Ok(Num(mask as f32));
        }
        Ok(match key {
            "defaultemissiondummy"
            | "nexusparticlecapemitter"
            | "nexusparticledeniedemitter"
            | "hunters"
            | "itempickupsound"
            | "repairpatchsound" => Text(key.into()),
            "clientgroup" => Object(GROUP),
            "spamreset" | "spammessagetimeout" => Text(key.into()),
            "audioclosest3d" => Text(key.into()),
            item if BLOCKS.iter().any(|(_, name)| *name == item) => {
                Object(BLOCKS.iter().find(|(_, name)| *name == item).unwrap().0)
            }
            item if super::ctf::deployment_key(item)
                || item == "laserrifle"
                || self.items.id(item).is_some() =>
            {
                Text(item.into())
            }
            "count" | "armor" | "huntersflagimage" | "huntersflagpickupsound" => Text(key.into()),
            k if k.starts_with("ai") && k.ends_with("task") => Text(k.into()),
            k if k.starts_with('$') => Empty,
            _ => return Err(format!("unknown Hunters symbol {key}")),
        })
    }
    fn field(&self, o: &Val, key: &str) -> Result<Val, String> {
        if let Text(name) = o {
            if name.eq_ignore_ascii_case("AmmoPack") && key.starts_with("max[") {
                return Ok(self.pickups.bonus.get(key).cloned().unwrap_or(Empty));
            }
            return Ok(self.items.field(name, key));
        }
        if let Object(id) = o {
            if key == "sourceobject" && self.mines.contains(id) {
                return Ok(Object(PLAYER));
            }
            if let Some(name) = self.items.name(*id) {
                return Ok(self.items.field(name, key));
            }
        }
        Ok(Empty)
    }
    fn script_call(&mut self, name: &str, args: &[Val]) {
        if let ("shapebase::cycleweapon", Some(Object(body))) = (name, args.first()) {
            if *body != PLAYER && self.avatars.contains_key(body) {
                self.pads.purchased.insert(*body);
            }
        }
    }
    fn call_method(
        &mut self,
        id: u32,
        name: &str,
        args: &[Val],
        fields: &mut Fields,
    ) -> Result<Val, String> {
        if self.ai_clients.contains_key(&id) && name == "getsensorgroup" {
            let team = fields
                .get(id, "team")
                .ok_or("missing Hunters sensor group")?
                .clone();
            self.sensor_groups.insert(team.number()? as u32, id);
            return Ok(team);
        }
        if id == sets::MISSION && name == "objectiveinit" {
            for (object, program) in std::mem::take(&mut self.objectives) {
                program.run(self, fields, &[Object(DATA), Object(object)])?;
            }
            return Ok(Empty);
        }
        if id == GAME && name == "pickplayerspawn" {
            let client = args[0].number()? as u32;
            let team = fields
                .get(client, "team")
                .ok_or("missing patrol team")?
                .number()? as u32;
            let (V(x, y, z), angle) = self
                .pool
                .as_mut()
                .ok_or("missing patrol spawns")?
                .pick(team)?;
            return Ok(Text(format!("{x} {y} {z} 0 0 1 {angle}")));
        }
        if id == GAME && name == "setupteams" {
            // The spawn pool runs HuntersGame::setUpTeams against its mission groups.
            fields.put(
                GAME,
                "numTeams",
                self.pool
                    .as_ref()
                    .ok_or("missing spawn groups")?
                    .team_count()?,
            );
            return Ok(Empty);
        }
        if self.avatars.contains_key(&id)
            && (id != PLAYER || self.pickups.checking_pack)
            && name == "getmountedimage"
            && fields.global_value("$BackpackSlot") == args.first()
        {
            for (item, _) in crate::settings::purchase::PACKS {
                if fields
                    .get(id, &format!("inv[{item}]"))
                    .is_some_and(Val::truth)
                {
                    return Ok(self.items.image(&Text(item.into())).unwrap_or(Num(0.)));
                }
            }
            return Ok(Num(0.));
        }
        self.call(Some(id), name, args)
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        if let Some(result) = id.and_then(|id| self.sets.call(id, name, args)) {
            return result;
        }
        if let Some(value) = id.and_then(|id| self.pads.call(id, name)) {
            return Ok(value);
        }
        Ok(match (id, name) {
            (Some(CLIENT), "schedule") if args.len() == 2 => {
                let action = match args[1].text()?.to_lowercase().as_str() {
                    "spamreset" => Action::SpamReset,
                    "spammessagetimeout" => Action::SpamTimeout,
                    other => return Err(format!("unsupported client schedule {other}")),
                };
                return self.chat_events.schedule(args[0].number()?, action);
            }
            (None, "commandtoclient") if matches!(args,[Object(CLIENT),Text(key),..] if key.eq_ignore_ascii_case("ChatMessage")) =>
            {
                self.chat_packet = Some(args[2..].to_vec());
                Empty
            }
            (Some(sets::MISSION), "clearpower" | "powerinit" | "setuppositionmarkers")
            | (
                None,
                "setsensorgroupcolor"
                | "setsensorgroupalwaysvismask"
                | "setsensorgroupfriendlymask"
                | "settargetalwaysvismask"
                | "settargetfriendlymask",
            ) => Empty,
            (Some(sets::MISSION), "getcount") => Num(self.mission.len() as f32),
            (Some(sets::MISSION), "getobject") => Object(
                *self
                    .mission
                    .get(args[0].number()? as usize)
                    .ok_or("invalid mission index")?,
            ),
            (None, "aislicerinit") => {
                self.budget = Default::default();
                Empty
            }
            // Dynamic threat and force-field routing are not yet available.
            (None, "installnavthreats" | "navdetectforcefields") => Empty,
            (Some(id), "ishidden") if self.pickups.has(id) => {
                Num(self.pickups.hidden[self.pickups.index(id)] as u8 as f32)
            }
            (Some(id), "gettransform") if self.pickups.has(id) => Vector(self.positions[&id]),
            (Some(id), "getdatablock") if self.pickups.has(id) => {
                Object(self.pickups.data[self.pickups.index(id)])
            }
            (Some(id), "startfade") if self.pickups.has(id) => Empty,
            (Some(id), "hide") if self.pickups.has(id) => {
                let i = self.pickups.index(id);
                self.pickups.hidden[i] = args[0].truth();
                Empty
            }
            (Some(id), "schedule") if self.pickups.has(id) => {
                match args[1].text()?.to_lowercase().as_str() {
                    "hide" => {
                        return self.timers.schedule(
                            args[0].number()?,
                            Action::PickupVisibility(id, args[2].truth()),
                        )
                    }
                    "startfade" => Empty,
                    _ => return Err("unsupported pickup schedule".into()),
                }
            }
            (None, "containerraycast")
                if args[2].number()? as u32
                    == crate::collision::TERRAIN | crate::collision::INTERIOR =>
            {
                Num(self.pickups.blocked.contains(&(
                    super::runtime::position_operand(&args[0])?,
                    super::runtime::position_operand(&args[1])?,
                )) as u8 as f32)
            }
            (Some(body), "getdamagelevel") if self.avatars.contains_key(&body) => {
                Num(self.avatars[&body].damage_level)
            }
            (Some(body), "applyrepair") if self.avatars.contains_key(&body) => {
                self.avatars.get_mut(&body).unwrap().pending_repair += args[0].number()?;
                Empty
            }
            (Some(body), "playaudio")
                if self.avatars.contains_key(&body)
                    && args[1].text()?.eq_ignore_ascii_case("RepairPatchSound") =>
            {
                self.pickups.sound = Some(body);
                Empty
            }
            (None, "serverplay3d") if args[0].text()?.eq_ignore_ascii_case("ItemPickupSound") => {
                self.pickups.pickup = Some(super::runtime::position_operand(&args[1])?);
                Empty
            }
            (Some(stations::DATA), "getname") => Text("StationInventory".into()),
            (Some(id), "gettransform") if self.pads.contains(id) => Vector(self.positions[&id]),
            (Some(body), "setarmor")
                if self.avatars.contains_key(&body)
                    && args[0].text()?.eq_ignore_ascii_case("Light") =>
            {
                Empty
            }
            (Some(body), "getarmorsize") if self.avatars.contains_key(&body) => {
                Text("Light".into())
            }
            (None, "initcontainerradiussearch")
                if args[2].number()? as u32 == crate::collision::PLAYER_MASK =>
            {
                let point = super::runtime::position_operand(&args[0])?;
                let radius = args[1].number()?;
                self.pads.visitors.clear();
                for (&body, avatar) in &self.avatars {
                    if !avatar.dead
                        && !(body == PLAYER && self.dead)
                        && self
                            .positions
                            .get(&body)
                            .is_some_and(|pos| (point - *pos).length() <= radius)
                    {
                        self.pads.visitors.push_back(body);
                    }
                }
                Empty
            }
            (None, "containersearchnext") => self.pads.visitors.pop_front().map_or(Num(0.), Object),
            (None, "isdemo") => Num(0.),
            (None, "iseventpending") => Num(self.timers.is_pending(&args[0])? as u8 as f32),
            (Some(GAME), "getid") => Object(GAME),
            (None, "aisystemenabled") => Empty,
            (Some(CLIENT), "endmission") => {
                self.mounted = None;
                Empty
            }
            (Some(client), "cleartasks") if self.ai_clients.contains_key(&client) => {
                self.tasks.retain(|id, task| {
                    if task.owner == client {
                        self.deleted.push(*id);
                        false
                    } else {
                        true
                    }
                });
                self.ai_clients.get_mut(&client).unwrap().active_task = None;
                Empty
            }
            (Some(client), "missioncyclecleanup") if self.ai_clients.contains_key(&client) => {
                self.ai_clients.get_mut(&client).unwrap().hidden_ms = None;
                self.ai_clients.get_mut(&client).unwrap().victim_ms = None;
                Empty
            }
            (None, "cyclemissions") => {
                self.cycle = true;
                Empty
            }
            (Some(GAME), "schedule") => {
                let action = match args[1].text()?.to_ascii_lowercase().as_str() {
                    "checktimelimit" => Action::MatchClock,
                    "campingdamage" => {
                        Action::HunterCamp(args[2].number()? as u32, args[3].truth())
                    }
                    "notifyhoardstart" => Action::HunterHoard(true, args[2].number()? as u32),
                    "notifyhoardend" => Action::HunterHoard(false, args[2].number()? as u32),
                    "outofboundsthrowflags" => Action::HunterBoundary(args[2].number()? as u32),
                    "clearwaitrespawn" => Action::HunterRespawn(args[2].number()? as u32),
                    "sendflagcountmessage" => Action::HunterCount(args[2].number()? as u32),
                    _ => return Ok(Empty),
                };
                return self.timers.schedule(args[0].number()?, action);
            }

            (Some(CLIENT), "getcontrolobject") => Object(PLAYER),
            (Some(PLAYER), "getmountedimage") => self.mounted.map_or(Num(0.), Object),
            (None, "getsimtime") => Num(self.now),
            (None, "isobject") => Num(match &args[0] {
                Object(id @ FIRST_ITEM..) => self.positions.contains_key(id) as u8 as f32,
                Object(_) => 1.,
                Text(s) if self.named_receiver(s).is_some() => 1.,
                _ => 0.,
            }),
            (None, "settargetskin" | "updatecanlistenstate" | "setsensorgroupcount") => Empty,
            (Some(body), "getworldboxcenter") => {
                super::runtime::vector_text(*self.positions.get(&body).ok_or("missing position")?)
            }
            (Some(id @ (NEXUS | BASE | CAP)), "playthread" | "setthreaddir") => {
                use crate::shape::nexus::{Sequence, Thread};
                let component = match id {
                    NEXUS => 0,
                    BASE => 1,
                    _ => 2,
                };
                let slot = args[0].number()? as usize;
                let thread = self.threads[component]
                    .get_mut(slot)
                    .ok_or("unsupported Nexus track")?;
                if name == "playthread" {
                    let sequence = match args[1].text()?.to_ascii_lowercase().as_str() {
                        "ambient" => Sequence::Ambient,
                        "transition" => Sequence::Transition,
                        "flash" => Sequence::Flash,
                        other => return Err(format!("unknown Nexus animation {other}")),
                    };
                    *thread = Thread {
                        sequence,
                        started: self.timers.now_ms(),
                        reverse: false,
                    };
                } else {
                    thread.reverse = !args[1].truth();
                }
                Empty
            }
            (Some(id), "applyimpulse") if self.avatars.contains_key(&id) => {
                self.impulses.insert(id, as_vector(&args[1])?);
                Empty
            }
            (Some(NEXUS), "getid") => Object(NEXUS),
            (Some(client), "getpathdistance") if self.ai_clients.contains_key(&client) => {
                if matches!(&args[0], Empty) || matches!(&args[0],Text(s) if s.is_empty()) {
                    return Ok(Num(-1.));
                }
                let target = super::runtime::position_operand(&args[0])?;
                let agent = &self.ai_clients[&client];
                let center = self.positions[&agent.body];
                if target == center {
                    return Ok(Num(0.));
                }
                let feet = center - crate::collision::UP * agent.bot_half;
                if agent.inaccessible_pads.contains(&target)
                    || agent.travel.failed(self.now, feet, target)
                {
                    return Ok(Num(-1.));
                }
                let key = [feet.0, feet.1, feet.2, target.0, target.1, target.2].map(f32::to_bits);
                let distance = self.paths.entry(key).or_insert_with(|| {
                    self.distances.distance(
                        self.graph.as_deref(),
                        feet,
                        target,
                        !agent.blocked_pads.contains(&target),
                    )
                });
                Num(*distance)
            }
            (Some(client), "getvictimcorpse") if self.ai_clients.contains_key(&client) => {
                self.ai_clients[&client].victim_ms.map_or(Num(-1.), |_| {
                    Object(CORPSE + self.ai_clients[&client].slot as u32)
                })
            }
            (Some(client), "getvictimtime") if self.ai_clients.contains_key(&client) => {
                Num(self.ai_clients[&client].victim_ms.unwrap_or_default())
            }
            // No independent aim-at animation yet. Use the stock voice-only branch.
            (Some(client), "aimat") if self.ai_clients.contains_key(&client) => Num(0.),
            (None, "addtaggedstring") => args[0].clone(),
            (Some(id), "setactionthread") if args.len() == 1 && self.avatars.contains_key(&id) => {
                if id != PLAYER {
                    self.avatars.get_mut(&id).unwrap().death_action =
                        Some((args[0].text()?.to_lowercase(), self.now));
                }
                Empty
            }
            (None, "playtargetaudio")
                if matches!(args, [Object(body), _, _, _] if self.avatars.contains_key(body))
                    && args[2].text()?.eq_ignore_ascii_case("AudioClosest3d") =>
            {
                self.chat
                    .audio
                    .insert(args[0].number()? as u32, args[1].text()?.to_lowercase());
                Empty
            }
            (Some(client), "steprangeobject") if self.ai_clients.contains_key(&client) => {
                let id = args[0].number()? as u32;
                let point = *self.positions.get(&id).ok_or("missing range object")?;
                self.ai_clients.get_mut(&client).unwrap().range_goal =
                    Some(super::ctf::range_goal(
                        self.positions[&self.ai_clients[&client].body],
                        point,
                        args[2].number()?,
                        args[3].number()?,
                    ));
                Empty
            }
            (Some(client), "getstepstatus") if self.ai_clients.contains_key(&client) => {
                let done = self.ai_clients[&client]
                    .range_goal
                    .is_none_or(|(point, radius)| {
                        let d = point - self.positions[&self.ai_clients[&client].body];
                        d.0.hypot(d.1) <= radius
                    });
                Text(if done { "Finished" } else { "InProgress" }.into())
            }
            (Some(client), "settargetobject") if self.ai_clients.contains_key(&client) => {
                self.ai_clients.get_mut(&client).unwrap().mine_target = match args[0] {
                    Object(id) if self.mines.contains(&id) => Some(id - MINE_BASE),
                    Num(-1.) => None,
                    _ => return Err("unknown Hunters object target".into()),
                };
                Empty
            }
            (Some(client), "getskilllevel") if self.ai_clients.contains_key(&client) => Num(0.7),
            (None, "istargetvisible") => {
                let body = args[0].number()? as u32;
                let group = args[1].number()? as u32;
                let source = self
                    .sensor_groups
                    .get(&group)
                    .ok_or("missing sensor group owner")?;
                let observer = &self.ai_clients[source];
                let visible = if body == PLAYER {
                    observer.hidden_ms.is_none()
                } else {
                    self.ai_clients
                        .iter()
                        .any(|(id, a)| a.body == body && !observer.peer_hidden.contains_key(id))
                };
                Num(visible as u8 as f32)
            }
            (Some(client), "haslostoclient") if self.ai_clients.contains_key(&client) => {
                Num(self.ai_clients[&client].hidden(args).is_none() as u8 as f32)
            }
            (Some(client), "getclientlostime") if self.ai_clients.contains_key(&client) => {
                Num(self.ai_clients[&client].hidden(args).unwrap_or_default())
            }

            (Some(client), "getdetectperiod") if self.ai_clients.contains_key(&client) => {
                Num(super::ctf::DETECT_MS)
            }
            (Some(client), "stepidle" | "stop" | "clearstep")
                if self.ai_clients.contains_key(&client) =>
            {
                self.ai_clients.get_mut(&client).unwrap().range_goal = None;
                self.ai_clients.get_mut(&client).unwrap().destination = None;
                Empty
            }
            (Some(client), "isaicontrolled") if self.clients.contains(&client) => {
                Num(self.ai_clients.contains_key(&client) as u8 as f32)
            }
            (Some(body), "getenergypercent") if self.avatars.contains_key(&body) => {
                Num(self.avatars[&body].energy)
            }
            (Some(client), "setweaponinfo") if self.ai_clients.contains_key(&client) => {
                self.ai_clients.get_mut(&client).unwrap().projectile = args[0].text()?;
                Empty
            }
            (Some(id), "getdatablock") if self.mines.contains(&id) => Object(
                self.items
                    .id("MineDeployed")
                    .ok_or("missing mine datablock")?,
            ),
            (Some(id), "getclassname") if self.items.id("MineDeployed") == Some(id) => {
                Text("ItemData".into())
            }
            (Some(body), "getdamagepercent") if self.avatars.contains_key(&body) => {
                Num(self.avatars[&body].damage)
            }
            (None, "navgraph.randnode" | "navgraph.randnodeloc") => {
                return self
                    .pool
                    .as_mut()
                    .ok_or("missing patrol graph")?
                    .patrol(name, args)
            }
            (None, "nametoid") => self.sets.lookup(&args[0].text()?),
            (Some(ARMOR), "getclassname") => Text("PlayerData".into()),
            (Some(ARMOR), "getname") => Text("LightMaleHumanArmor".into()),
            (Some(client), "clientdetected")
                if self.ai_clients.contains_key(&client)
                    && args.first() == Some(&Object(CLIENT)) =>
            {
                self.ai_clients.get_mut(&client).unwrap().hidden_ms = None;
                Empty
            }
            (Some(id), "getname") => Text(self.items.name(id).ok_or("unknown item")?.into()),
            (Some(_), "oninventory" | "inccatagory") => Empty,
            (Some(client), "getengagetarget") if self.ai_clients.contains_key(&client) => {
                self.ai_clients[&client].enemy.map_or(Num(-1.), Object)
            }
            (Some(client), "stepmove") if self.ai_clients.contains_key(&client) => {
                self.ai_clients.get_mut(&client).unwrap().destination =
                    Some(super::runtime::position_operand(&args[0])?);
                self.ai_clients.get_mut(&client).unwrap().tolerance = args[1].number()?;
                Empty
            }
            (Some(client), "stepengage" | "setengagetarget")
                if self.ai_clients.contains_key(&client) =>
            {
                // getWord returns a textual client ID in AIEngageTask.
                self.ai_clients.get_mut(&client).unwrap().enemy = self
                    .named_receiver(&args[0].text()?)
                    .filter(|id| self.clients.contains(id));
                Empty
            }
            (Some(CLEANUP), "add") => Empty,
            (Some(SALES), "add") => {
                self.sales.push(args[0].number()? as u32);
                Empty
            }
            (Some(id @ FIRST_ITEM..), "settransform") => {
                *self.positions.get_mut(&id).ok_or("unknown waypoint")? =
                    super::runtime::position_operand(&args[0])?;
                Empty
            }
            (Some(FLAGS), "getcount") => Num(self.flags.len() as f32),
            (Some(FLAGS), "add") => {
                self.flags.push(args[0].number()? as u32);
                Empty
            }
            (None, "getrandom") if args.len() == 1 => {
                super::runtime::random_to(&mut self.seed, args[0].number()?)?
            }
            (None, "getrandom") => super::runtime::random_unit(&mut self.seed),
            (None, "schedule") => {
                let id = args[1].number()? as u32;
                let action = match args[2].text()?.to_lowercase().as_str() {
                    name @ ("aiplayanimsound" | "aiplay3dsound")
                        if self.ai_clients.contains_key(&id) =>
                    {
                        return self.chat.schedule(
                            &mut self.timers,
                            args[0].number()?,
                            id,
                            name,
                            &args[3..],
                        )
                    }
                    "updatescorehudthread"
                        if id == CLIENT
                            && args[3] == Object(CLIENT)
                            && args[4].text()?.eq_ignore_ascii_case("scoreScreen") =>
                    {
                        Action::CtfScores
                    }
                    "notifymatchend" => Action::MatchWarning(args[3].number()? as u32),
                    "huntersyardsaletimeout" => Action::HunterYardSale(id),
                    "huntersstartflagtimeout" => Action::HunterFade(id),
                    "huntersendflagtimeout" => Action::HunterDelete(id),
                    other => return Err(format!("unexpected flag timer {other}")),
                };
                return self.timers.schedule(args[0].number()?, action);
            }
            (Some(FIRST_ITEM..), "startfade") => Empty,
            (Some(body), "getstate") if self.avatars.get(&body).is_some_and(|a| a.dead) => {
                Text("Dead".into())
            }
            (Some(body), "ismounted") if self.avatars.contains_key(&body) => Num(0.),
            (Some(body), "throw") if body != PLAYER && self.avatars.contains_key(&body) => {
                let item = args[0].text()?;
                let pack = crate::settings::purchase::PACKS
                    .into_iter()
                    .find_map(|(name, kind)| name.eq_ignore_ascii_case(&item).then_some(kind))
                    .ok_or_else(|| format!("unknown bot drop {item}"))?;
                let actor = self
                    .ai_clients
                    .values()
                    .find(|a| a.body == body)
                    .ok_or("unknown pack carrier")?;
                self.drop_packs.push_back((actor.slot, pack));
                Empty
            }
            (Some(body), "getmountedimage") if self.avatars.contains_key(&body) => Num(0.),
            (
                Some(client),
                "setweaponshudclearall"
                | "setinventoryhudclearall"
                | "setammohudcount"
                | "setcontrolobject",
            ) if self.clients.contains(&client) => Empty,
            (Some(camera), "settransform" | "setorbitmode") if self.cameras.contains(&camera) => {
                Empty
            }
            (Some(body), "setrepairrate" | "setimagetrigger")
                if self.avatars.contains_key(&body) =>
            {
                Empty
            }
            (Some(GAME), "onaikilledclient" | "onaikilled")
            | (
                None,
                "commandtoclient"
                | "settargetdatablock"
                | "settargetsensordata"
                | "deactivatedeploysensor"
                | "servercmdresetcontrolobject"
                | "aireleasehumancontrol"
                | "aicorpseadded",
            ) => Empty,
            (Some(body), "getvelocity") if self.avatars.contains_key(&body) => {
                Vector(self.avatars[&body].velocity)
            }
            (Some(id), "gettransform") if self.avatars.contains_key(&id) => {
                let V(x, y, z) = self.positions[&id];
                Text(format!("{x} {y} {z} 0 0 1 {}", self.avatars[&id].yaw))
            }
            (Some(id @ FIRST_ITEM..), "applyimpulse") => {
                self.impulses.insert(id, as_vector(&args[1])?);
                Empty
            }
            (Some(id @ FIRST_ITEM..), "setcollisiontimeout") => {
                self.drops.get_mut(&id).ok_or("unknown flag")?.ignore =
                    Some(args[0].number()? as u32);
                Empty
            }
            (Some(id @ FIRST_ITEM..), "settarget") => {
                let target = args[0].number()? as i32;
                if target < -1 || target >= self.target_skins.len() as i32 {
                    return Err("unknown flag target".into());
                }
                self.drops.get_mut(&id).ok_or("unknown flag")?.target =
                    usize::try_from(target).ok();
                Empty
            }
            (None, "commandtoserver") if args[0].text()?.eq_ignore_ascii_case("throwflag") => {
                self.throw = true;
                Empty
            }
            (Some(FLAGS), "getobject") => Object(self.flags[args[0].number()? as usize]),
            (Some(id), "setweightfreq" | "setmonitorfreq") => {
                let clock = &mut self.tasks.get_mut(&id).ok_or("unknown AI task")?.clock;
                let value = args[0].number()? as i32;
                if name == "setweightfreq" {
                    clock.set_weight_freq(value);
                } else {
                    clock.set_monitor_freq(value);
                }
                Empty
            }
            (Some(id), "setweight") => {
                let task = self.tasks.get_mut(&id).ok_or("unknown AI task")?;
                task.weight = Some(args[0].number()?);
                Empty
            }
            (None, "alloctarget") => {
                let skin = args
                    .get(1)
                    .ok_or("missing target skin")?
                    .text()?
                    .to_ascii_lowercase();
                let target = self.target_skins.len();
                self.target_skins.push(skin);
                Num(target as f32)
            }
            (None, "cancel") => return self.timers.cancel(&args[0]),
            (None, "gettaggedstring") => args[0].clone(),
            (None, "logecho") => Empty,
            (None, "messageclient" | "messageall" | "messageallexcept") => {
                if matches!((name,args),("messageclient",[Object(CLIENT),Text(tag),..])|("messageall",[Text(tag),..]) if tag.eq_ignore_ascii_case("MsgSystemClock"))
                {
                    self.clock_sent = self.timers.now_ms();
                }
                match (name, args) {
                    ("messageclient", [Object(CLIENT), args @ ..]) | ("messageall", args) => {
                        if matches!(args.first(),Some(Text(tag)) if is_score_message(tag)) {
                            self.scores.push(args.to_vec());
                        } else {
                            self.messages.push(args.to_vec())
                        }
                    }
                    ("messageallexcept", [Object(id), _, args @ ..]) if *id != CLIENT => {
                        self.messages.push(args.to_vec())
                    }
                    _ => {}
                }
                Empty
            }
            (None, "echo") | (Some(GAME), "sendclientteamlist" | "setupclienthuds") => Empty,
            (Some(body), "use") if self.avatars.contains_key(&body) => {
                self.avatars.get_mut(&body).unwrap().selected = args[0].text()?;
                Empty
            }
            (Some(client), "clearbackpackicon" | "setinventoryhuditem")
                if self.clients.contains(&client) =>
            {
                Empty
            }
            (Some(PLAYER), "getstate") if self.dead => Text("Dead".into()),
            (Some(body), "getstate") if self.avatars.contains_key(&body) => Text("Move".into()),
            (Some(body), "setdamageflash") if self.avatars.contains_key(&body) => {
                if body == PLAYER {
                    self.flash = args[0].number()?;
                }
                Empty
            }
            (Some(ARMOR), "damageobject") => {
                let [Object(body), Num(0.), point, Num(amount), Num(kind)] = args else {
                    return Err("unexpected trigger damage".into());
                };
                if !self.avatars.contains_key(body) {
                    return Err("unknown trigger victim".into());
                }
                self.harm.push((*body, as_vector(point)?, *amount, *kind));
                Empty
            }
            (Some(body), "getdatablock") if self.avatars.contains_key(&body) => Object(ARMOR),
            (Some(body), "playaudio")
                if self.avatars.contains_key(&body)
                    && args[1]
                        .text()?
                        .eq_ignore_ascii_case("HuntersFlagPickupSound") =>
            {
                self.pickup = Some(body);
                Empty
            }
            (Some(body), "mountimage")
                if self.avatars.contains_key(&body)
                    && args[0].text()?.eq_ignore_ascii_case("HuntersFlagImage") =>
            {
                self.avatars.get_mut(&body).unwrap().flag_slot = Some(args[1].number()? as u32);
                Empty
            }
            (Some(body), "unmountimage") if self.avatars.contains_key(&body) => {
                let slot = &mut self.avatars.get_mut(&body).unwrap().flag_slot;
                if *slot == Some(args[0].number()? as u32) {
                    *slot = None;
                }
                Empty
            }
            (Some(GROUP), "getcount" | "getobject") => {
                return super::runtime::sim_set(&mut self.clients, GROUP, name, args)
            }
            (Some(id), "schedule")
                if self.sparks.has(id) && args[1].text()?.eq_ignore_ascii_case("delete") =>
            {
                return self
                    .timers
                    .schedule(args[0].number()?, Action::HunterEmitter(id))
            }
            (Some(id @ FIRST_ITEM..), "delete") => {
                self.timers.cancel_action(Action::HunterEmitter(id));
                self.sparks.remove(id);
                self.timers.cancel_action(Action::HunterFade(id));
                self.timers.cancel_action(Action::HunterDelete(id));
                self.sales.retain(|&x| x != id);
                self.deleted.push(id);
                self.flags.retain(|&x| x != id);
                self.positions.remove(&id);
                self.impulses.remove(&id);
                self.drops.remove(&id);
                Empty
            }
            (Some(client), "addtask") if self.ai_clients.contains_key(&client) => {
                // Task objects occupy the gap below the mission station IDs.
                let id = 101 + self.next_task;
                if id >= stations::FIRST {
                    return Err("too many Hunters task objects".into());
                }
                self.next_task += 1;
                self.tasks.insert(
                    id,
                    Task {
                        owner: client,
                        name: args[0].text()?,
                        clock: Default::default(),
                        weight: None,
                    },
                );
                Object(id)
            }
            _ => return Err(format!("unsupported Hunters call {id:?} {name} {args:?}")),
        })
    }
}
const OBJECTS: &[(&str, u32, &str)] = &[
    ("Game", GAME, "HuntersGame DefaultGame"),
    ("ClientGroup", GROUP, "SimGroup"),
    ("MissionCleanup", CLEANUP, "SimGroup"),
    ("objectiveHud", 22, "GuiControl"),
    ("", PLAYER, "Player ShapeBase"),
    ("", BOT_BODY, "Player ShapeBase"),
    ("", pickups::TABLE, "Item GameBase"),
    ("MissionGroup", sets::MISSION, "SimGroup"),
    ("", sets::ITEM_DATA, "ItemData"),
    ("", stations::TABLE, "GameBase"),
    ("", stations::DATA, "StationInventory"),
];
fn is_score_message(tag: &str) -> bool {
    [
        "OpenHud",
        "CloseHud",
        "SetScoreHudHeader",
        "SetScoreHudSubheader",
        "SetLineHud",
        "ClearHud",
    ]
    .iter()
    .any(|key| tag.eq_ignore_ascii_case(key))
}
struct Match {
    programs: std::collections::BTreeMap<String, Program>,
    defs: Definitions,
    world: World,
    fields: Fields,
}
impl Match {
    fn register_client(
        &mut self,
        client: u32,
        body: u32,
        camera: u32,
        name: &str,
        ai: bool,
    ) -> Result<(), String> {
        if self.world.clients.contains(&client) {
            return Err(format!("duplicate Hunters client {client}"));
        }
        if self.world.avatars.contains_key(&body) {
            return Err(format!("duplicate Hunters body {body}"));
        }
        if !self.world.cameras.insert(camera) {
            return Err("duplicate Hunters camera".into());
        }
        self.world.avatars.insert(body, Avatar::default());
        self.world.clients.push(client);
        if ai {
            self.world.ai_clients.insert(
                client,
                Agent {
                    slot: self.world.ai_clients.len(),
                    body,
                    ..Default::default()
                },
            );
        }
        for key in ["name", "nameBase"] {
            self.fields.put(client, key, Text(name.into()));
        }
        self.fields.put(client, "sex", Text("Male".into()));
        self.fields.put(client, "camera", Object(camera));
        self.fields.put(client, "target", Object(body));
        self.fields.put(client, "player", Object(body));
        self.fields.put(body, "client", Object(client));
        Ok(())
    }
    fn run(&mut self, name: &str, args: &[Val]) -> Result<(), String> {
        if !self.programs.contains_key(name) {
            let p = Program::objects_with_deferred(
                &self.defs,
                name,
                OBJECTS,
                &[".pickplayerspawn", "cyclemissions", ".formattime"],
            )?;
            self.programs.insert(name.into(), p);
        }
        // AIFindSafeItem compares candidates against each live opponent. Scale
        // the bounded allowance with the registered roster for nested scans.
        let budget = 8192 * self.world.clients.len().clamp(1, MAX_BOTS + 1);
        self.programs[name]
            .run_with_budget(&mut self.world, &mut self.fields, args, budget)
            .map_err(|e| format!("{name}: {e}"))?;
        for id in self.world.deleted.drain(..) {
            self.fields.take_object(id);
        }
        Ok(())
    }
    fn start(inv: &Inventory, scene: &Scene) -> Result<Self, String> {
        Self::start_with(inv, scene, |_| Ok(())).map(|(game, ())| game)
    }
    fn start_with<T>(
        inv: &Inventory,
        scene: &Scene,
        load: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<(Self, T), String> {
        let mut defs = Definitions::default();
        defs.death_messages(&inv.resources)?;
        defs.table_assignments(
            &String::from_utf8_lossy(&inv.resources["scripts/player.cs"]),
            "deathActions",
            |k| k.to_ascii_lowercase().starts_with("$playerdeathanim::"),
        )?;
        let controls = String::from_utf8_lossy(
            inv.resources
                .get("scripts/controldefaults.cs")
                .ok_or("missing controls")?,
        );
        defs.selected_callbacks(&controls, &super::controls::weapon::SLOTS)?;
        defs.selected_callbacks(
            &controls,
            &[
                "toggleScoreScreen",
                "cycleWeaponAxis",
                "useTargetingLaser",
                "throwFlag",
                "suicide",
            ],
        )?;
        for (file, names) in [
            (
                "scripts/hud.cs",
                &[
                    "serverCmdMessageSent",
                    "serverCmdShowHud",
                    "serverCmdHideHud",
                    "updateScoreHudThread",
                ][..],
            ),
            (
                "scripts/scorescreen.cs",
                &[
                    "ScoreScreen::loadHud",
                    "ScoreScreen::addLine",
                    "setScoreHudHeader",
                    "setScoreHudSubheader",
                ][..],
            ),
            (
                "scripts/message.cs",
                &[
                    "chatMessageAll",
                    "chatMessageClient",
                    "spamAlert",
                    "GameConnection::spamReset",
                    "GameConnection::spamMessageTimeout",
                ][..],
            ),
            ("scripts/staticshape.cs", &["ShapeBase::damage"][..]),
            (
                "scripts/server.cs",
                &[
                    "EndCountdown",
                    "CancelCountdown",
                    "CancelEndCountdown",
                    "serverCmdSuicide",
                ][..],
            ),
            (
                "scripts/huntersgame.cs",
                &[
                    "HuntersGame::missionLoadDone",
                    "HuntersGame::initGameVars",
                    "HuntersGame::assignClientTeam",
                    "HuntersGame::playerSpawned",
                    "HuntersGame::equip",
                    "HuntersGame::setUpTeams",
                    "HuntersGame::pickPlayerSpawn",
                    "HuntersGame::throwFlags",
                    "HuntersGame::dropFlag",
                    "HuntersGame::onClientKilled",
                    "HuntersGame::clientMissionDropReady",
                    "HuntersGame::updateKillScores",
                    "HuntersGame::awardScoreKill",
                    "HuntersGame::awardScoreSuicide",
                    "HuntersYardSaleTimeOut",
                    "HuntersStartFlagTimeOut",
                    "HuntersEndFlagTimeOut",
                    "createDroppedFlag",
                    "HuntersGame::resetScore",
                    "HuntersGame::playerTouchFlag",
                    "HuntersGame::updateFlagHoarder",
                    "Nexus::onCollision",
                    "HuntersGame::NexusSparkEmitter",
                    "HuntersGame::recalcScore",
                    "HuntersGame::hoardModeActive",
                    "HuntersGame::checkScoreLimit",
                    "HuntersGame::onEnterTrigger",
                    "HuntersGame::onLeaveTrigger",
                    "HuntersGame::CampingDamage",
                    "HuntersGame::startMatch",
                    "HuntersGame::setupHoardCountdown",
                    "HuntersGame::notifyHoardStart",
                    "HuntersGame::notifyHoardEnd",
                    "HuntersGame::setNexusDisabled",
                    "HuntersGame::setNexusEnabled",
                    "HuntersGame::flashNexus",
                    "HuntersGame::enterMissionArea",
                    "HuntersGame::leaveMissionArea",
                    "HuntersGame::outOfBoundsThrowFlags",
                    "HuntersGame::checkTimeLimit",
                    "HuntersGame::sendFlagCountMessage",
                    "HuntersGame::timeLimitReached",
                    "HuntersGame::gameOver",
                    "HuntersGame::sendDebriefing",
                    "HuntersGame::updateScoreHud",
                ][..],
            ),
            (
                "scripts/defaultgame.cs",
                &[
                    "notifyMatchEnd",
                    "UpdateClientTimes",
                    "DefaultGame::missionLoadDone",
                    "DefaultGame::startMatch",
                    "DefaultGame::gameOver",
                    "DefaultGame::recalcTeamRanks",
                    "DefaultGame::checkTimeLimit",
                    "DefaultGame::clearTeamRankArray",
                    "DefaultGame::populateTeamRankArray",
                    "DefaultGame::clearDeployableMaxes",
                    "DefaultGame::playerSpawned",
                    "DefaultGame::setUpTeams",
                    "DefaultGame::onClientDamaged",
                    "DefaultGame::onAIDamaged",
                    "DefaultGame::onAIFriendlyFire",
                    "DefaultGame::onClientKilled",
                    "DefaultGame::clientMissionDropReady",
                    "DefaultGame::clearWaitRespawn",
                    "DefaultGame::awardScoreKill",
                    "DefaultGame::awardScoreSuicide",
                    "DefaultGame::awardScoreDeath",
                    "DefaultGame::testKill",
                    "DefaultGame::testSuicide",
                    "DefaultGame::pickTeamSpawn",
                    "DefaultGame::selectSpawnSphere",
                    "DefaultGame::selectSpawnZone",
                    "DefaultGame::selectSpawnFacing",
                    "DefaultGame::activatePackages",
                ][..],
            ),
            (
                "scripts/aihunters.cs",
                &[
                    "HuntersGame::AIInit",
                    "HuntersGame::onAIRespawn",
                    "AIHuntersTask::retire",
                    "AIHuntersTask::weight",
                    "AIHuntersTask::assume",
                    "AIHuntersTask::monitor",
                    "AIFindClosestFlag",
                    "AICheckEnemyDanger",
                    "findClientWithMostFlags",
                ][..],
            ),
            (
                "scripts/inventory.cs",
                &[
                    "ShapeBase::selectWeaponSlot",
                    "ShapeBase::cycleWeapon",
                    "ShapeBase::hasAmmo",
                    "ShapeBase::hasInventory",
                    "serverCmdSelectWeaponSlot",
                    "serverCmdCycleWeapon",
                    "serverCmdThrowFlag",
                    "ShapeBase::clearInventory",
                    "ShapeBase::cycleWeapon",
                    "ShapeBase::hasInventory",
                    "ShapeBase::hasAmmo",
                    "ShapeBase::maxInventory",
                    "ShapeBase::incInventory",
                    "ShapeBase::setInventory",
                    "ShapeBase::getInventory",
                ][..],
            ),
            (
                "scripts/weapturretcode.cs",
                &["Ammo::onCollision", "HandInventory::onCollision"][..],
            ),
            (
                "scripts/item.cs",
                &[
                    "HuntersFlag::onCollision",
                    "RepairPatch::onCollision",
                    "Item::respawn",
                ][..],
            ),
            (
                "scripts/player.cs",
                &[
                    "Player::maxInventory",
                    "Player::scriptKill",
                    "playDeathCry",
                    "playDeathAnimation",
                ][..],
            ),
            ("scripts/aiobjectives.cs", &["AIUnassignClient"][..]),
            (
                "scripts/ai.cs",
                &[
                    "AIInit",
                    "SimGroup::AIMissionInit",
                    "GameBase::AIMissionInit",
                    "StationInventory::AIMissionInit",
                    "ItemData::AIMissionInit",
                    "AIMissionEnd",
                    "AIClientIsAlive",
                    "AIFindClosestEnemy",
                    "AIFindClosestEnemyToLoc",
                ][..],
            ),
            (
                "scripts/aidefaulttasks.cs",
                &[
                    "AIEngageWhoWillWin",
                    "AIEngageTurretTask::weight",
                    "AIEngageTurretTask::monitor",
                    "AIEngageTurretTask::assume",
                    "AIEngageTurretTask::retire",
                    "AIPatrolTask::retire",
                    "AIEngageTask::weight",
                    "AIEngageTask::assume",
                    "AIEngageTask::monitor",
                    "AIEngageTask::retire",
                    "AIPickupItemTask::weight",
                    "AIPickupItemTask::monitor",
                    "AIPickupItemTask::assume",
                    "AIPickupItemTask::retire",
                    "AIUseInventoryTask::weight",
                    "AIUseInventoryTask::assume",
                    "AIUseInventoryTask::retire",
                    "AIUseInventoryTask::monitor",
                    "AIDetectMineTask::weight",
                    "AIDetectMineTask::assume",
                    "AIDetectMineTask::monitor",
                    "AIDetectMineTask::retire",
                    "AITauntCorpseTask::weight",
                    "AITauntCorpseTask::assume",
                    "AITauntCorpseTask::retire",
                    "AITauntCorpseTask::monitor",
                    "AIPatrolTask::assume",
                    "AIPatrolTask::monitor",
                    "AIPatrolTask::weight",
                ][..],
            ),
            (
                "scripts/aichat.cs",
                &["AIPlayAnimSound", "AIPlay3DSound"][..],
            ),
            (
                "scripts/aiinventory.cs",
                &[
                    "AICouldUseItem",
                    "AICanPickupWeapon",
                    "AIBuyInventory",
                    "AIMustUseRegularInvStation",
                    "AIFindSameArmorEquipSet",
                    "AIProcessBuyInventory",
                    "AIChooseEngageWeapon",
                    "AIChooseObjectWeapon",
                    "AIEngageWeaponRating",
                    "AIEngageOutOfAmmo",
                    "AIFindSafeItem",
                    "AIFindClosestInventory",
                ][..],
            ),
        ] {
            defs.selected_callbacks(
                &String::from_utf8_lossy(inv.resources.get(file).ok_or(file)?),
                names,
            )?;
        }
        defs.packages.collect(&String::from_utf8_lossy(
            &inv.resources["scripts/huntersgame.cs"],
        ))?;
        defs.packages.collect(&String::from_utf8_lossy(
            &inv.resources["scripts/defaultgame.cs"],
        ))?;
        defs.select_packages("HuntersGame", "DefaultGame::activatePackages")?;
        defs.table_assignments(
            &String::from_utf8_lossy(&inv.resources["scripts/aiinventory.cs"]),
            "ctfEquipment",
            |k| matches!(k, "$EquipConfigIndex" | "$AIEquipmentSet"),
        )?;
        defs.table_assignments(
            &String::from_utf8_lossy(&inv.resources["scripts/weapons.cs"]),
            "AmmoIncrements",
            |k| k.eq_ignore_ascii_case("$AmmoIncrement"),
        )?;
        defs.table_assignments(
            &String::from_utf8_lossy(
                inv.asset("scripts/inventoryhud.cs")
                    .map_err(|e| e.to_string())?,
            ),
            "PickupNames",
            |k| {
                matches!(
                    k.to_ascii_lowercase().as_str(),
                    "$invgrenade" | "$nametoinv"
                )
            },
        )?;
        let tables = [
            ("scripts/defaultgame.cs", "ScoreLimits"),
            ("scripts/item.cs", "ItemTiming"),
            ("scripts/huntersgame.cs", "HunterBans"),
            ("scripts/serverdefaults.cs", "ServerDefaults"),
            ("scripts/message.cs", "ChatLimits"),
            ("scripts/ai.cs", "Sight"),
            ("scripts/aihunters.cs", "Ranges"),
            ("scripts/aidefaulttasks.cs", "Weights"),
        ];
        for (file, name) in tables {
            defs.table_assignments(
                &String::from_utf8_lossy(inv.resources.get(file).ok_or(file)?),
                name,
                |key| {
                    let key = key.to_ascii_lowercase();
                    key.starts_with("$spam_")
                        || key == "$scorehudmaxvisible"
                        || key == "$itemrespawntime"
                        || key == "$invbanlist"
                        || key.starts_with("$aihunters")
                        || matches!(
                            key.as_str(),
                            "$aiweightpatrolling"
                                | "$aiweightneeditem"
                                | "$aiweightneeditembadly"
                                | "$aiweightfounditem"
                                | "$aiweightdetectmine"
                                | "$aiweighttauntvictim"
                                | "$aitauntchat"
                                | "$aiweightreturnturretfire"
                                | "$aiweightdestroyturret"
                                | "$aiweightreturnfire"
                                | "$aiweightfoundenemy"
                                | "$aiweightfoundtoughenemy"
                        )
                        || matches!(
                            key.as_str(),
                            "$host::maxmessagelen"
                                | "$host::floodprotectionenabled"
                                | "$host::timelimit"
                                | "$host::huntersgreedmode"
                                | "$host::huntershoardmode"
                                | "$aiclientminlostime"
                                | "$aiclientlostimeout"
                        )
                },
            )?;
        }
        let mut m = Self {
            defs,
            world: World::default(),
            programs: Default::default(),
            fields: Fields::default(),
        };
        m.defs.init_death_messages(&mut m.fields)?;
        m.run("deathActions", &[])?;
        super::ctf::inventory::equipment_table(&m.defs, &mut m.fields)?;
        for name in ["AmmoIncrements", "PickupNames"] {
            Program::load(&m.defs, name)?.run(
                &mut super::ctf::inventory::EquipmentTable,
                &mut m.fields,
                &[],
            )?;
        }
        m.fields.global(
            "$TypeMasks::PlayerObjectType",
            Num(crate::collision::PLAYER_MASK as f32),
        );
        m.fields
            .global("$CurrentMissionType", Text("Hunters".into()));
        let stock = Definitions::load(&inv.resources)?;
        for key in ["$flagslot", "$host::playerrespawntimeout"] {
            let Some(super::Value::Number(v)) = stock.globals.get(key) else {
                return Err(format!("missing {key}"));
            };
            m.fields.global(key, Num(*v as f32));
        }
        m.world.sparks.load(&stock)?;
        m.world.items = super::ctf::inventory::Items::load(&stock, &mut m.fields)?;
        for item in stock.survey.blocks.keys() {
            let key = format!("max[{item}]");
            if let Some(super::Value::Number(n)) = stock.survey.optional_field("AmmoPack", &key)? {
                m.world.pickups.bonus.insert(key.clone(), Num(*n as f32));
            }
            if let Some(super::Value::Number(n)) =
                stock.survey.optional_field("LightMaleHumanArmor", &key)?
            {
                m.fields.put(ARMOR, &key, Num(*n as f32));
            }
        }
        for (_, name) in tables {
            m.run(name, &[])?;
        }
        let resources = load(&mut m)?;
        m.fields.put(22, "gameType", Text("HuntersGame".into()));
        for (setting, enabled) in [
            ("$Host::HuntersGreedMode", scene.host.greed),
            ("$Host::HuntersHoardMode", scene.host.hoard),
        ] {
            if enabled {
                m.fields.global(setting, Num(1.));
            }
        }
        if let Some(minutes) = scene.minutes {
            m.fields.global("$Host::TimeLimit", Num(minutes));
        }
        m.fields.global("$MissionStartTime", Num(0.));
        m.register_client(CLIENT, PLAYER, 20, "Player", false)?;
        m.fields.put(ARMOR, "className", Text("armor".into()));
        let pool = super::ctf::spawn::Spawns::hunters(&m.defs, &inv.resources, scene.mission)?;
        m.world.pool = Some(pool);
        m.world.area = scene.area;
        m.world.zone = scene.zone;
        for (name, id) in [("NexusBase", BASE), ("NexusCap", CAP), ("Nexus", NEXUS)] {
            let program = Program::objects(&m.defs, &format!("{name}::objectiveInit"), OBJECTS)?;
            m.world.objectives.push((id, std::sync::Arc::new(program)));
        }
        m.fields
            .global("$currentMissionType", Text("Hunters".into()));
        Program::objects_with_deferred(
            &m.defs,
            "HuntersGame::missionLoadDone",
            OBJECTS,
            &[".setupteams", ".objectiveinit"],
        )?
        .run_with_budget(&mut m.world, &mut m.fields, &[Object(GAME)], 100_000)?;
        // A fresh bot joins after mission loading. Only bots carried over from
        // an earlier mission are reassigned by DefaultGame::missionLoadDone.
        let count = scene.host.bots.unwrap_or(1);
        if !(1..=MAX_BOTS).contains(&count) {
            return Err(format!("expected 1 to {MAX_BOTS} Hunters bots"));
        }
        for slot in 0..count {
            // The additional client, body and camera triples fit between mission objects and corpses.
            let id = 34 + 3 * slot as u32;
            let (client, body, camera, name) = if slot == 0 {
                (BOT, BOT_BODY, 21, "Bot".to_owned())
            } else {
                (id, id + 1, id + 2, format!("Bot {}", slot + 1))
            };
            m.register_client(client, body, camera, &name, true)?;
            m.run("HuntersGame::resetScore", &[Object(GAME), Object(client)])?;
        }
        for client in m.world.clients.clone() {
            let body = m.number(client, "player")? as u32;
            let pos = if client == CLIENT {
                V(40., 0., 0.)
            } else {
                V::default()
            };
            m.world.positions.insert(body, pos);
            m.fields.put(body, "position", Vector(pos));
            if !m.fields.get(client, "team").is_some_and(Val::truth) {
                m.run(
                    "HuntersGame::assignClientTeam",
                    &[Object(GAME), Object(client)],
                )?;
            }
            m.run(
                "HuntersGame::playerSpawned",
                &[Object(GAME), Object(body), Object(ARMOR)],
            )?;
        }
        // The item origin is at the foot of the effect. Script world box
        // queries use its transformed DTS centre, not the mission origin.
        let super::Value::Text(file) = stock.survey.field("Nexus", "shapeFile")? else {
            return Err("missing Nexus shape".into());
        };
        let (center, half) = crate::settings::sensor::bounds(
            inv.asset(&format!("shapes/{}", file.to_lowercase()))
                .map_err(|e| e.to_string())?,
        )?;
        let transform = |V(x, y, z): V| {
            let [x, y, z] = crate::shape::rotate(
                scene.rotation,
                std::array::from_fn(|i| [x, y, z][i] * scene.scale[i]),
            );
            V(x, y, z)
        };
        let mut extent = V::default();
        for axis in [V(half.0, 0., 0.), V(0., half.1, 0.), V(0., 0., half.2)] {
            let V(x, y, z) = transform(axis);
            extent = extent + V(x.abs(), y.abs(), z.abs());
        }
        m.world.nexus_half = extent;
        m.world
            .positions
            .insert(NEXUS, scene.nexus + transform(center));
        m.fields.put(NEXUS, "position", Vector(scene.nexus));
        let bots: Vec<_> = m.world.ai_clients.keys().copied().collect();
        for &client in &bots {
            m.run("HuntersGame::onAIRespawn", &[Object(GAME), Object(client)])?;
        }
        m.fields.put(GAME, "class", Text("HuntersGame".into()));

        m.run(
            "HuntersGame::clientMissionDropReady",
            &[Object(GAME), Object(CLIENT)],
        )?;
        m.run("HuntersGame::startMatch", &[Object(GAME)])?;
        #[cfg(test)]
        {
            m.world.bot_team = m.number(BOT, "team")? as u8;
        }
        for client in bots {
            m.task(client, "AIHuntersTask::assume")?;
        }
        Ok((m, resources))
    }
    fn task(&mut self, client: u32, name: &str) -> Result<(), String> {
        let task = self
            .fields
            .get(client, "huntersTask")
            .ok_or("missing bot task")?
            .clone();
        self.run(name, &[task, Object(client)])
    }
    fn bot_hit(&mut self, client: u32, kind: f32) -> Result<(), String> {
        self.run(
            "DefaultGame::onClientDamaged",
            &[
                Object(GAME),
                Object(client),
                Object(CLIENT),
                Num(kind),
                Object(PLAYER),
            ],
        )
    }
    fn sync_mines(&mut self, mines: impl Iterator<Item = (u32, V)>) {
        let w = &mut self.world;
        for id in w.mines.drain(..) {
            w.positions.remove(&id);
        }
        for (serial, center) in mines {
            let id = MINE_BASE + serial;
            w.positions.insert(id, center);
            w.mines.push(id);
        }
        w.sets.replace_mines(&w.mines);
    }
    // The headless scenario probe requests immediate decisions without stepping time.
    fn decide(&mut self) -> Result<(), String> {
        self.arbitrate(BOT, true)
    }
    fn arbitrate(&mut self, client: u32, force: bool) -> Result<(), String> {
        if !self.world.ai_clients.contains_key(&client) {
            return Err(format!("unknown AI client {client}"));
        }
        self.world.paths.clear();
        // Hunters::assume initializes the task at spawn. Its weight callback
        // selects a destination and target that must survive until monitor.
        let mut best = 0.;
        let mut winner = None;
        // addTask supplies the order. Keep a stable snapshot while calling scripts.
        let order: Vec<_> = self
            .world
            .tasks
            .iter()
            .filter(|(_, t)| t.owner == client)
            .map(|(&id, t)| (id, t.name.clone()))
            .collect();
        for (id, task) in order {
            let state = &self.world.tasks[&id];
            if force || state.clock.due {
                if task == "aipickupitemtask" && state.weight.is_none() {
                    self.run("AIPickupItemTask::assume", &[Object(id), Object(client)])?;
                }
                self.run(&format!("{task}::weight"), &[Object(id), Object(client)])?;
                // A callback can keep its previous weight by returning early.
                self.world
                    .tasks
                    .get_mut(&id)
                    .ok_or("missing weighted task")?
                    .weight
                    .get_or_insert(0.);
            }
            let weight = self.world.tasks[&id].weight.unwrap_or_default();
            if winner.is_none() || weight > best {
                best = weight;
                winner = Some((id, task));
            }
        }
        self.world.ai_clients.get_mut(&client).unwrap().weight = best;
        let next = winner.as_ref().map(|(id, _)| *id);
        let previous = self.world.ai_clients[&client].active_task;
        if previous != next {
            if let Some(id) = previous {
                let old = &self.world.tasks[&id].name;
                self.run(&format!("{old}::retire"), &[Object(id), Object(client)])?;
            }
            let agent = self.world.ai_clients.get_mut(&client).unwrap();
            agent.range_goal = None;
            agent.active_task = next;
            agent.enemy = None;
        }
        if let Some((id, task)) = winner {
            let args = [Object(id), Object(client)];
            if previous != next && !matches!(task.as_str(), "aihunterstask" | "aipickupitemtask") {
                self.run(&format!("{task}::assume"), &args)?;
            }
            if force
                || self
                    .world
                    .tasks
                    .get_mut(&id)
                    .ok_or("missing active task")?
                    .clock
                    .monitor(previous != next)
            {
                self.world.ai_clients.get_mut(&client).unwrap().destination = None;
                self.run(&format!("{task}::monitor"), &args)?;
            }
            let agent = self.world.ai_clients.get_mut(&client).unwrap();
            if let Some((point, tolerance)) = agent.range_goal {
                agent.destination = Some(point);
                agent.tolerance = tolerance;
            }
        }
        Ok(())
    }
    fn boundary(&mut self, body: u32, client: u32) -> Result<(), String> {
        let [x, y, w, h] = self.world.area;
        let p = self.world.positions[&body];
        let outside = !(x..=x + w).contains(&p.0) || !(y..=y + h).contains(&p.1);
        if outside
            != self
                .fields
                .get(client, "outofbounds")
                .is_some_and(Val::truth)
        {
            self.run(
                if outside {
                    "HuntersGame::leaveMissionArea"
                } else {
                    "HuntersGame::enterMissionArea"
                },
                &[Object(GAME), Object(ARMOR), Object(body)],
            )?;
        }
        Ok(())
    }
    fn pickup(&mut self, body: u32, id: u32) -> Result<(), String> {
        if !self.world.flags.contains(&id) {
            return Err("flag already taken".into());
        }
        self.run(
            "HuntersFlag::onCollision",
            &[
                Object(self.world.drops[&id].block),
                Object(id),
                Object(body),
            ],
        )
    }
    fn deposit(&mut self, body: u32, ms: f32) -> Result<(), String> {
        self.world.now = ms;
        self.run(
            "Nexus::onCollision",
            &[Object(DATA), Object(NEXUS), Object(body)],
        )
    }
    fn number(&self, id: u32, key: &str) -> Result<f32, String> {
        self.fields
            .get(id, key)
            .ok_or_else(|| format!("missing {id}.{key}"))?
            .number()
    }
    fn kill(
        &mut self,
        victim: u32,
        killer: u32,
        kind: f32,
        location: String,
    ) -> Result<(), String> {
        let body = self.number(victim, "player")? as u32;
        if victim != CLIENT {
            self.world.chat.cancel(&mut self.world.timers, victim, body);
        } else {
            self.world.mounted = None;
        }
        self.run(
            "HuntersGame::onClientKilled",
            &[
                Object(GAME),
                Object(victim),
                Object(killer),
                Num(kind),
                Empty,
                Text(location),
            ],
        )?;
        if let Some(agent) = self.world.ai_clients.get_mut(&victim) {
            agent.victim_ms = None;
            self.world.positions.remove(&(CORPSE + agent.slot as u32));
            self.world.avatars.get_mut(&body).unwrap().dead = true;
        } else {
            self.world.dead = true;
        }
        if let Some(agent) = self
            .world
            .ai_clients
            .get_mut(&killer)
            .filter(|_| killer != victim)
        {
            agent.victim_ms = Some(self.world.now);
            self.world
                .positions
                .insert(CORPSE + agent.slot as u32, self.world.positions[&body]);
        }
        Ok(())
    }
    fn advance(&mut self, ms: u32) -> Result<(), String> {
        let mut elapsed = ms;
        while let Some(delay) = self.world.timers.remaining().filter(|d| *d <= elapsed) {
            elapsed -= delay;
            self.world.sparks.advance(delay);
            self.world.now += delay as f32;
            let pending = self.world.timers.advance(delay).collect::<Vec<_>>();
            for action in pending {
                match action {
                    Action::CtfScores => self.run(
                        "updateScoreHudThread",
                        &[Object(CLIENT), Text("scoreScreen".into())],
                    )?,
                    Action::PickupVisibility(id, hidden) => {
                        let i = self.world.pickups.index(id);
                        self.world.pickups.hidden[i] = hidden;
                    }
                    Action::CtfVoice(slot) => {
                        if let Some((method, args)) = self.world.chat.take_scheduled(slot) {
                            self.run(method, &args)?;
                        }
                    }
                    Action::MatchClock => {
                        self.run("HuntersGame::checkTimeLimit", &[Object(GAME)])?
                    }
                    Action::MatchWarning(ms) => self.run("notifyMatchEnd", &[Num(ms as f32)])?,
                    Action::HunterCamp(client, warn) => self.run(
                        "HuntersGame::CampingDamage",
                        &[Object(GAME), Object(client), Num(warn as u8 as f32)],
                    )?,
                    Action::HunterBoundary(client) => self.run(
                        "HuntersGame::outOfBoundsThrowFlags",
                        &[Object(GAME), Object(client)],
                    )?,
                    Action::HunterHoard(start, sec) => self.run(
                        if start {
                            "HuntersGame::notifyHoardStart"
                        } else {
                            "HuntersGame::notifyHoardEnd"
                        },
                        &[Object(GAME), Num(sec as f32)],
                    )?,
                    Action::HunterCount(client) => self.run(
                        "HuntersGame::sendFlagCountMessage",
                        &[Object(GAME), Object(client)],
                    )?,
                    Action::HunterRespawn(client) => self.run(
                        "DefaultGame::clearWaitRespawn",
                        &[Object(GAME), Object(client)],
                    )?,
                    Action::HunterYardSale(id) => {
                        self.run("HuntersYardSaleTimeOut", &[Object(id)])?
                    }
                    Action::HunterEmitter(id) => {
                        self.world.sparks.remove(id);
                        self.world.positions.remove(&id);
                        self.fields.take_object(id);
                    }
                    Action::HunterFade(id) => self.run("HuntersStartFlagTimeOut", &[Object(id)])?,
                    Action::HunterDelete(id) => self.run("HuntersEndFlagTimeOut", &[Object(id)])?,
                    _ => return Err("unexpected Hunters timer".into()),
                }
            }
            if self.world.cycle {
                return Ok(());
            }
        }
        self.world.sparks.advance(elapsed);
        drop(self.world.timers.advance(elapsed));
        self.world.now += elapsed as f32;
        Ok(())
    }
    fn revive(&mut self, client: u32, body: u32) -> Result<(), String> {
        self.world.avatars.insert(body, Avatar::default());
        self.fields.take_object(body);
        self.fields
            .put(body, "position", Vector(self.world.positions[&body]));
        self.fields.put(client, "player", Object(body));
        self.fields.put(body, "client", Object(client));
        self.run(
            "HuntersGame::playerSpawned",
            &[Object(GAME), Object(body), Object(ARMOR)],
        )?;
        if self.world.ai_clients.contains_key(&client) {
            self.run("HuntersGame::onAIRespawn", &[Object(GAME), Object(client)])?;
            let agent = self.world.ai_clients.get_mut(&client).unwrap();
            *agent = Agent {
                slot: agent.slot,
                body,
                ..Default::default()
            };
            for task in self.world.tasks.values_mut().filter(|t| t.owner == client) {
                task.weight = None;
                task.clock = Default::default();
            }
            self.task(client, "AIHuntersTask::assume")?;
        } else {
            self.world.dead = false;
        }
        Ok(())
    }
    fn release(&mut self, body: u32) -> Result<(), String> {
        self.run("HuntersGame::throwFlags", &[Object(GAME), Object(body)])
    }
}
/// Opt in to host settings. Unspecified preferences keep the installed defaults.
#[derive(Default, Copy, Clone, Debug)]
pub struct HostOptions {
    pub bots: Option<usize>,
    pub greed: bool,
    pub hoard: bool,
}

#[derive(Clone)]
struct Scene<'a> {
    mission: &'a [u8],
    area: [f32; 4],
    zone: zone::Zone,
    nexus: V,
    scale: [f32; 3],
    rotation: [f32; 4],
    host: HostOptions,
    minutes: Option<f32>,
    spawns: Vec<V>,
}
impl<'a> Scene<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self, String> {
        use super::mission::{field, object_bodies};
        let source = String::from_utf8_lossy(bytes);
        let tokens = super::lex(&source)?;
        let active = |t: &[&str]| super::mission::enabled(t, "Hunters");
        let position = |t: &[&str]| -> Result<V, String> {
            let [x, y, z] =
                crate::interior::vector(field(t, "position")?).map_err(|e| e.to_string())?;
            Ok(V(x, y, z))
        };
        let mut objects = object_bodies(&tokens, "Item")?.into_iter().filter(|t| {
            active(t) && field(t, "dataBlock").is_ok_and(|v| v.eq_ignore_ascii_case("Nexus"))
        });
        let item = objects.next().ok_or("no Nexus")?;
        let area = crate::interior::vector(field(
            object_bodies(&tokens, "MissionArea")?
                .first()
                .ok_or("missing mission area")?,
            "area",
        )?)
        .map_err(|e| e.to_string())?;
        let nexus = position(item)?;
        let scale = crate::interior::vector(field(item, "scale")?).map_err(|e| e.to_string())?;
        let rotation =
            crate::shape::mission_rotation(field(item, "rotation")?).map_err(|e| e.to_string())?;
        if objects.next().is_some() {
            return Err("multiple Nexus items".into());
        }
        let spawns = object_bodies(&tokens, "SpawnSphere")?
            .into_iter()
            .filter(|t| active(t))
            .map(position)
            .collect::<Result<Vec<_>, _>>()?;
        let minutes = field(&tokens, "Hunters_timeLimit")
            .ok()
            .map(str::parse::<f32>)
            .transpose()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            host: HostOptions::default(),
            mission: bytes,
            zone: zone::Zone::read(&tokens)?,
            area,
            nexus,
            scale,
            rotation,
            minutes,
            spawns,
        })
    }
}
fn scenes(inv: &Inventory) -> Result<std::collections::BTreeMap<&str, Scene<'_>>, String> {
    let mut maps = std::collections::BTreeMap::new();
    for (path, bytes) in &inv.resources {
        let Some(map) = path
            .strip_prefix("missions/")
            .and_then(|s| s.strip_suffix(".mis"))
        else {
            continue;
        };
        if super::mission::supports(bytes, "Hunters") {
            maps.insert(map, Scene::read(bytes).map_err(|e| format!("{map}: {e}"))?);
        }
    }
    Ok(maps)
}
fn check_spawns(inv: &Inventory, defs: &Definitions, maps: &[&str]) -> Result<(), String> {
    for map in maps {
        let mut pool = super::ctf::spawn::Spawns::hunters(
            defs,
            &inv.resources,
            &inv.resources[&format!("missions/{map}.mis")],
        )
        .map_err(|e| format!("{map}: {e}"))?;
        for team in [1, 2] {
            let (position, yaw) = pool.pick(team).map_err(|e| format!("{map}: {e}"))?;
            if !position.length().is_finite() || !yaw.is_finite() {
                return Err(format!("invalid spawn on {map}"));
            }
        }
    }
    Ok(())
}
pub fn check(path: &Path) -> Result<Vec<String>, String> {
    let inv = Inventory::load(path).map_err(|e| e.to_string())?;
    let scenes = scenes(&inv)?;
    let maps = scenes.keys().copied().collect::<Vec<_>>();
    let scene = scenes.get("dusttodust").ok_or("missing Dust to Dust")?;
    let mut m = Match::start(&inv, scene)?;
    check_spawns(&inv, &m.defs, &maps)?;
    m.decide()?;
    let opponent = m.world.ai_clients[&BOT].enemy;
    // Fixture with four carried flags, dropped through the live script.
    m.fields.put(CLIENT, "flagCount", Num(5.));
    m.release(PLAYER)?;
    m.decide()?;
    let destination = m.world.ai_clients[&BOT].destination;
    for id in m.world.flags.clone() {
        m.pickup(BOT_BODY, id)?;
    }
    m.decide()?;
    let nexus = m.world.ai_clients[&BOT].destination;
    m.release(BOT_BODY)?;
    for id in m.world.flags.clone() {
        m.pickup(PLAYER, id)?;
    }
    m.deposit(PLAYER, 6000.)?;
    Ok(vec![
        format!("Hunters maps: {}", maps.join(", ")),
        format!(
            "Dust to Dust: {} spawn spheres, {} minutes",
            scene.spawns.len(),
            m.fields
                .global_value("$Host::TimeLimit")
                .ok_or("missing time limit")?
                .number()?
        ),
        format!("Nexus score for four flags: {}", m.number(CLIENT, "score")?),
        format!(
            "Bot tasks: {}",
            m.world
                .tasks
                .values()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        format!("Bot target {opponent:?}, pickup {destination:?}, return {nexus:?}"),
    ])
}

#[test]
#[ignore = "local installer"]
fn hunters_roster() -> Result<(), String> {
    let inv = Inventory::load(Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let scene = scenes(&inv)?.remove("dusttodust").unwrap();
    let mut roster = Match::start(&inv, &scene)?;
    assert_eq!(roster.number(CLIENT, "playerTrackLine")?, -1.);
    for id in [CLIENT, BOT] {
        assert_eq!(roster.number(id, "flagCount")?, 1.);
    }
    assert_eq!(
        roster.world.sets.lookup("MissionCleanup/FlagGroup"),
        Object(FLAGS)
    );
    assert_eq!(
        roster.world.sets.lookup("HuntersYardSaleSet"),
        Object(SALES)
    );
    assert_eq!(
        roster.fields.global_value("$previousMissionType"),
        Some(&Text("Hunters".into()))
    );
    let extra = 50;
    roster.register_client(extra, 51, 52, "Scout", true)?;
    assert!(roster
        .register_client(extra, 51, 52, "Duplicate", true)
        .is_err());
    roster.run(
        "HuntersGame::assignClientTeam",
        &[Object(GAME), Object(extra)],
    )?;
    roster.run("HuntersGame::resetScore", &[Object(GAME), Object(extra)])?;
    let third = roster.number(extra, "team")?;
    assert_ne!(third, roster.number(CLIENT, "team")?);
    assert_ne!(third, roster.number(BOT, "team")?);
    assert_eq!(
        roster.world.call(Some(GROUP), "getobject", &[Num(2.)])?,
        Object(extra)
    );
    assert_eq!(
        roster.world.call(Some(GROUP), "getobject", &[Num(1.5)])?,
        Object(BOT)
    );
    for index in [-1., 3.] {
        assert!(roster
            .world
            .call(Some(GROUP), "getobject", &[Num(index)])
            .is_err());
    }
    assert!(roster
        .world
        .call(Some(extra), "isaicontrolled", &[])?
        .truth());
    assert!(roster
        .register_client(53, BOT_BODY, 54, "Duplicate body", true)
        .is_err());
    roster.run(
        "HuntersGame::playerSpawned",
        &[Object(GAME), Object(51), Object(ARMOR)],
    )?;
    assert_eq!(
        roster.number(51, "inv[DiscAmmo]")?,
        roster.number(BOT_BODY, "inv[DiscAmmo]")?
    );
    assert_eq!(
        roster.world.avatars[&51].selected,
        roster.world.avatars[&BOT_BODY].selected
    );
    roster
        .world
        .call(Some(51), "use", &[Text("Blaster".into())])?;
    assert_ne!(
        roster.world.avatars[&51].selected,
        roster.world.avatars[&BOT_BODY].selected
    );
    roster.world.positions.insert(51, V(12., 0., 0.));
    roster.fields.put(51, "position", Vector(V(12., 0., 0.)));
    roster.fields.put(CLIENT, "flagCount", Num(5.));
    roster.release(PLAYER)?;
    for flag in roster.world.flags.clone() {
        roster.pickup(51, flag)?;
    }
    assert!(roster.world.avatars[&51].flag_slot.is_some());
    assert!(roster.world.avatars[&BOT_BODY].flag_slot.is_none());
    let args = [Object(GAME), Object(extra)];
    roster.run("DefaultGame::populateTeamRankArray", &args)?;
    for _ in 0..2 {
        roster.run("HuntersGame::onAIRespawn", &args)?;
    }
    let original = roster.number(BOT, "huntersTask")? as u32;
    let added = roster.number(extra, "huntersTask")? as u32;
    assert_ne!(original, added);
    assert_eq!(roster.world.tasks.len(), 16);
    roster.run("AIHuntersTask::assume", &[Object(added), Object(extra)])?;
    roster.arbitrate(extra, true)?;
    assert_eq!(roster.world.ai_clients[&extra].active_task, Some(added));
    assert!(roster.world.tasks[&added].weight.is_some());
    assert_eq!(
        roster.world.ai_clients[&extra].destination,
        Some(roster.world.positions[&NEXUS])
    );
    assert_eq!(roster.world.ai_clients[&BOT].destination, None);
    assert_eq!(roster.world.tasks[&original].weight, None);
    roster.arbitrate(BOT, true)?;
    assert_eq!(roster.world.ai_clients[&BOT].enemy, Some(extra));
    assert_eq!(
        roster.world.ai_clients[&extra].destination,
        Some(roster.world.positions[&NEXUS])
    );
    roster.world.call(Some(extra), "cleartasks", &[])?;
    assert_eq!(roster.world.tasks.len(), 8);
    assert!(roster.world.tasks.values().all(|t| t.owner == BOT));
    roster.deposit(51, 6000.)?;
    assert_eq!(roster.number(extra, "score")?, 10.);
    assert_eq!(roster.number(BOT, "score")?, 0.);
    assert!(roster.world.avatars[&51].flag_slot.is_none());
    assert_eq!(
        roster.fields.global_value("$TeamRank[0,count]"),
        Some(&Num(3.))
    );
    assert_eq!(
        roster.fields.global_value("$TeamRank[0,0]"),
        Some(&Object(extra))
    );
    roster.run(
        "HuntersGame::updateScoreHud",
        &[Object(GAME), Object(CLIENT), Text("scoreScreen".into())],
    )?;
    assert!(roster
        .world
        .scores
        .iter()
        .any(|row| row.contains(&Text("Scout".into()))));
    Ok(())
}

#[test]
#[ignore = "local installer"]
fn hunters_round() -> Result<(), String> {
    let mut inv = Inventory::load(Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let mut maps = scenes(&inv)?;
    assert_eq!(maps.len(), 12);
    for (name, scene) in &maps {
        assert!(!scene.spawns.is_empty(), "{name}");
    }
    let names = maps.keys().copied().collect::<Vec<_>>();
    let scene = maps.remove("dusttodust").unwrap();
    let mut timed = Match::start(
        &inv,
        &Scene {
            minutes: Some(0.5),
            ..scene.clone()
        },
    )?;
    assert!(matches!(timed.world.sets.lookup("aiItemSet"), Object(_)));
    assert!(matches!(
        timed.world.sets.lookup("AIStationInventorySet"),
        Object(_)
    ));
    timed.fields.put(BOT, "flagPoints", Num(17.));
    timed.run("HuntersGame::recalcScore", &[Object(GAME), Object(BOT)])?;
    assert_eq!(
        timed.fields.global_value("$TeamRank[0,0]"),
        Some(&Object(BOT))
    );
    timed.advance(20000)?;
    assert!(timed
        .world
        .messages
        .iter()
        .any(|p| matches!(p.first(),Some(Text(key)) if key=="MsgHuntHoardStatus")));
    assert!(!timed.world.cycle);
    timed.advance(10000)?;
    assert!(!timed.world.cycle);
    timed.advance(1)?;
    assert!(timed.world.cycle);
    assert!(timed.world.tasks.is_empty());
    assert_eq!(timed.world.sets.lookup("aiItemSet"), Num(-1.));
    assert_eq!(timed.world.sets.lookup("AIStationInventorySet"), Num(-1.));
    assert_eq!(timed.number(BOT, "score")?, 0.);
    let rows = timed
        .world
        .messages
        .iter()
        .filter(|p| matches!(p.first(),Some(Text(tag)) if tag=="MsgDebriefAddLine"))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1][3].text()?, "Bot");
    assert_eq!(rows[1][4].number()?, 17.);
    assert_eq!(rows[2][3].text()?, "Player");
    assert!(timed.world.messages.iter().any(|p|matches!(p.as_slice(),[Text(tag),_,_,Text(name),Num(17.)] if tag=="MsgDebriefResult" && name=="Bot")));
    assert!(timed
        .world
        .messages
        .iter()
        .any(|p| matches!(p.first(),Some(Text(key)) if key=="MsgGameOver")));
    let mut report = debrief::Debrief::read(&inv)?;
    report.show(&timed.world.messages)?;
    let (winner, scores) = report.text();
    assert!(winner.contains("Bot wins with a score of 17!"), "{winner}");
    assert_eq!(scores.lines().count(), 3);
    assert!(scores.lines().nth(1).unwrap().contains("Bot"));
    report.proceed()?;
    assert!(report.pixels.is_none());
    let mut m = Match::start(&inv, &scene)?;
    check_spawns(&inv, &m.defs, &names)?;
    assert_eq!(m.number(PLAYER, "inv[disc]")?, 1.);
    assert_eq!(m.number(PLAYER, "inv[discammo]")?, 15.);
    assert!(m.world.avatars[&PLAYER]
        .selected
        .eq_ignore_ascii_case("Disc"));
    assert_ne!(m.number(CLIENT, "team")?, m.number(BOT, "team")?);
    assert_eq!(m.number(CLIENT, "flagCount")?, 1.);
    assert_eq!(m.world.tasks.len(), 8);
    m.run("HuntersGame::onAIRespawn", &[Object(GAME), Object(BOT)])?;
    assert_eq!(m.world.tasks.len(), 8);
    let mut mines = Match::start(&inv, &scene)?;
    let at = V(11., 0., 0.);
    mines.sync_mines(std::iter::once((34, at)));
    mines.decide()?;
    assert_eq!(mines.world.ai_clients[&BOT].mine_target, None);
    assert!(mines.world.tasks.values().all(|t| t.weight.is_some()));
    let (&turret, task) = mines
        .world
        .tasks
        .iter()
        .find(|(_, t)| t.name == "aiengageturrettask")
        .unwrap();
    assert_eq!(task.weight, Some(0.));
    assert_eq!(mines.number(turret, "engageTurret")?, -1.);
    mines.world.avatars.get_mut(&BOT_BODY).unwrap().velocity = V(7., 0., 0.);
    mines.decide()?;
    assert_eq!(
        mines.world.ai_clients[&BOT].destination,
        Some(V(2., 0., 0.))
    );
    mines.decide()?;
    assert_eq!(mines.world.ai_clients[&BOT].mine_target, Some(34));
    mines.sync_mines(std::iter::empty());
    mines.decide()?;
    assert_eq!(mines.world.ai_clients[&BOT].mine_target, None);
    assert_eq!(mines.world.ai_clients[&BOT].enemy, Some(CLIENT));
    let mut taunt = Match::start(&inv, &scene)?;
    taunt.advance(30000)?;
    taunt.kill(CLIENT, BOT, 1., String::new())?;
    let cry = taunt.world.chat.audio.remove(&PLAYER).unwrap();
    assert!(cry.starts_with("avo.deathcry_"));
    assert!(inv
        .resources
        .contains_key(&format!("audio/voice/male1/{cry}.wav")));
    taunt.decide()?;
    let corpse = taunt.world.positions[&CORPSE];
    assert_eq!(taunt.world.ai_clients[&BOT].destination, Some(corpse));
    taunt.advance(5000)?;
    let respawn = V(400., 0., 0.);
    taunt.world.positions.insert(PLAYER, respawn);
    taunt.revive(CLIENT, PLAYER)?;
    taunt.world.ai_clients.get_mut(&BOT).unwrap().hidden_ms = Some(30000.);
    taunt.decide()?;
    assert_eq!(taunt.world.ai_clients[&BOT].destination, Some(corpse));
    taunt.world.positions.insert(BOT_BODY, corpse);
    taunt.advance(500)?;
    taunt.decide()?;
    taunt.advance(999)?;
    assert!(taunt.world.chat.audio.is_empty());
    taunt.advance(1)?;
    let clip = &taunt.world.chat.audio[&BOT_BODY];
    assert!(
        inv.resources
            .contains_key(&format!("audio/voice/male1/{clip}.wav")),
        "{clip}"
    );
    let voices =
        super::ctf::chat::Voices::new(&Definitions::load(&inv.resources)?, &inv.resources)?;
    let right = V(1., 0., 0.);
    let (wav, [gain, pan]) = voices.mix(clip, right, right).ok_or("inaudible taunt")?;
    assert!(!wav.is_empty() && gain > 0. && pan > 0.);
    assert!(voices.mix(clip, right * 10000., right).is_none());
    taunt.advance(15000)?;
    taunt.decide()?;
    assert_ne!(taunt.world.ai_clients[&BOT].destination, Some(corpse));
    let mut attacked = Match::start(&inv, &scene)?;
    attacked.advance(30000)?;
    attacked.world.ai_clients.get_mut(&BOT).unwrap().hidden_ms = Some(10000.);
    attacked.bot_hit(BOT, 1.)?;
    assert_eq!(attacked.world.ai_clients[&BOT].hidden_ms, None);
    assert_eq!(
        attacked.fields.get(BOT, "lastDamageClient"),
        Some(&Object(CLIENT))
    );
    attacked.decide()?;
    assert_eq!(attacked.world.ai_clients[&BOT].enemy, Some(CLIENT));
    assert_eq!(
        Some(&Num(attacked.world.ai_clients[&BOT].weight)),
        attacked.fields.global_value("$AIWeightReturnFire")
    );
    let player = m.world.positions[&PLAYER];
    let near = V(10., 0., 0.);
    m.world.positions.insert(PLAYER, near);
    m.fields.put(PLAYER, "position", Vector(near));
    m.decide()?;
    assert_eq!(
        m.world.ai_clients[&BOT]
            .active_task
            .map(|id| m.world.tasks[&id].name.as_str()),
        Some("aiengagetask")
    );
    assert_eq!(m.world.ai_clients[&BOT].enemy, Some(CLIENT));
    assert_eq!(
        Some(&Num(m.world.ai_clients[&BOT].weight)),
        m.fields.global_value("$AIWeightReturnFire")
    );
    m.world.positions.insert(PLAYER, player);
    m.fields.put(PLAYER, "position", Vector(player));
    m.decide()?;
    assert_eq!(m.world.ai_clients[&BOT].enemy, Some(CLIENT));
    m.fields.put(CLIENT, "flagCount", Num(5.));
    m.release(PLAYER)?;
    assert_eq!(m.world.flags.len(), 4);
    assert!(m.world.impulses.values().all(|v| v.1 > 0.));
    m.decide()?;
    assert_eq!(
        m.world.ai_clients[&BOT].destination,
        Some(m.world.positions[&PLAYER])
    );
    for id in m.world.flags.clone() {
        m.pickup(BOT_BODY, id)?;
        assert!(m.pickup(PLAYER, id).is_err());
    }
    m.decide()?;
    assert_eq!(
        m.world.ai_clients[&BOT].destination,
        Some(m.world.positions[&NEXUS])
    );
    m.release(BOT_BODY)?;
    for id in m.world.flags.clone() {
        m.pickup(PLAYER, id)?;
    }
    m.deposit(PLAYER, 6000.)?;
    assert_eq!(m.number(CLIENT, "score")?, 10.);
    assert_eq!(m.number(CLIENT, "flagCount")?, 1.);
    assert_eq!(m.number(BOT, "score")?, 0.);
    assert!(m
        .world
        .messages
        .iter()
        .any(|s| matches!(s.first(),Some(Text(tag)) if tag=="MsgHuntYouScored")));
    let first = m.number(CLIENT, "nexusEmitter")? as u32;
    m.fields.put(CLIENT, "flagCount", Num(3.));
    m.deposit(PLAYER, 10999.)?;
    assert!(m.world.sparks.has(first));
    assert_eq!(m.number(CLIENT, "score")?, 10.);
    m.deposit(PLAYER, 11000.)?;
    assert_eq!(m.number(CLIENT, "score")?, 13.);
    let emitter = m.number(CLIENT, "nexusEmitter")? as u32;
    assert_ne!(emitter, first);
    assert!(!m.world.sparks.has(first));
    assert_eq!(m.world.positions[&emitter], m.world.positions[&NEXUS]);
    m.advance(199)?;
    let [cap, denied] = m.world.sparks.frames();
    assert!(denied.is_empty());
    assert!(cap.len() > 70 && cap.iter().all(|v| v[5] > v[4]));
    assert!(m.world.sparks.has(emitter));
    m.advance(1)?;
    assert!(!m.world.positions.contains_key(&emitter));
    assert!(!m.world.sparks.frames()[0].is_empty());
    m.advance(1601)?;
    assert!(m.world.sparks.frames()[0].is_empty());
    m.run(
        "HuntersGame::NexusSparkEmitter",
        &[Object(GAME), Object(CLIENT), Num(1.), Num(20.)],
    )?;
    let longer = m.number(CLIENT, "nexusEmitter")? as u32;
    m.advance(399)?;
    assert!(m.world.sparks.has(longer));
    m.advance(1)?;
    assert!(!m.world.sparks.has(longer));
    let mut greed = Match::start(
        &inv,
        &Scene {
            host: HostOptions {
                greed: true,
                hoard: true,
                ..Default::default()
            },
            minutes: Some(4.),
            ..scene.clone()
        },
    )?;
    assert_eq!(greed.number(GAME, "greedMode")?, 1.);
    assert_eq!(greed.number(GAME, "hoardMode")?, 0.);
    let threshold = greed.number(GAME, "greedMinFlags")?;
    greed.fields.put(CLIENT, "flagCount", Num(threshold));
    greed.advance(6000)?;
    greed.deposit(PLAYER, 6000.)?;
    assert_eq!(greed.number(CLIENT, "score")?, 0.);
    assert!(greed.world.impulses.contains_key(&PLAYER));
    assert!(greed
        .world
        .messages
        .iter()
        .any(|m| matches!(m.first(),Some(Text(tag)) if tag=="MsgHuntNeedGreed")));
    assert!(greed.world.threads[0][1].sequence == crate::shape::nexus::Sequence::Flash);
    greed.fields.put(CLIENT, "flagCount", Num(threshold + 1.));
    greed.advance(6000)?;
    greed.deposit(PLAYER, 12000.)?;
    assert!(greed.number(CLIENT, "score")? > 0.);
    let mut hoard = Match::start(
        &inv,
        &Scene {
            host: HostOptions {
                hoard: true,
                ..Default::default()
            },
            minutes: Some(6.),
            ..scene.clone()
        },
    )?;
    assert_eq!(hoard.number(GAME, "hoardMode")?, 1.);
    hoard.fields.put(CLIENT, "flagCount", Num(3.));
    hoard.advance(60000)?;
    hoard.deposit(PLAYER, 60000.)?;
    assert!(hoard.world.impulses.contains_key(&PLAYER));
    assert_eq!(hoard.number(CLIENT, "score")?, 0.);
    let dummy = hoard.number(CLIENT, "nexusEmitter")? as u32;
    assert_eq!(
        hoard.world.positions[&dummy],
        hoard.world.positions[&PLAYER]
    );
    hoard.advance(32)?;
    let [cap, denied] = hoard.world.sparks.frames();
    assert!(cap.is_empty());
    assert!(!denied.is_empty() && denied.iter().all(|v| v[4] > 0. && v[5] == 0.));
    hoard.advance(180000 - 32)?;
    hoard.deposit(PLAYER, 240000.)?;
    assert_eq!(hoard.number(CLIENT, "score")?, 3.);
    let mut camp = Match::start(&inv, &scene)?;
    camp.world
        .positions
        .insert(PLAYER, camp.world.positions[&NEXUS]);
    camp.check_zone(PLAYER, V::default(), true)?;
    camp.advance(9999)?;
    let warned = |m: &Match| {
        m.world
            .messages
            .iter()
            .any(|p| matches!(p.first(),Some(Text(name)) if name=="MsgHuntersNoCampZone"))
    };
    assert!(!warned(&camp));
    camp.advance(1)?;
    assert!(warned(&camp));
    camp.advance(4999)?;
    assert!(camp.world.harm.is_empty());
    camp.advance(1)?;
    assert_eq!(camp.world.harm.len(), 1);
    camp.world.positions.insert(PLAYER, V::default());
    camp.check_zone(PLAYER, V::default(), true)?;
    camp.advance(2000)?;
    assert_eq!(camp.world.harm.len(), 1);
    let mut edge = Match::start(&inv, &scene)?;
    let [x, y, _, _] = edge.world.area;
    let cross = |edge: &mut Match, dx: f32| -> Result<(), String> {
        let p = V(x + dx, y + 10., 100.);
        edge.world.positions.insert(PLAYER, p);
        edge.fields.put(PLAYER, "position", Vector(p));
        edge.boundary(PLAYER, CLIENT)
    };
    edge.fields.put(CLIENT, "flagCount", Num(4.));
    cross(&mut edge, -1.)?;
    edge.advance(2999)?;
    cross(&mut edge, 1.)?;
    edge.advance(10)?;
    assert!(edge.world.flags.is_empty());
    cross(&mut edge, -1.)?;
    edge.advance(3000)?;
    assert_eq!(edge.world.flags.len(), 3);
    assert_eq!(edge.number(CLIENT, "flagCount")?, 1.);
    assert!(edge.world.impulses.values().all(|v| v.0 > 0.));
    let source = inv.resources.get_mut("scripts/huntersgame.cs").unwrap();
    *source = String::from_utf8_lossy(source)
        .replace(
            "%totalScore = (%numToScore * (%numToScore + 1)) / 2;",
            "%totalScore = 37;",
        )
        .into_bytes();
    // The registration script determines the tasks and their handles.
    let ai = inv.resources.get_mut("scripts/aihunters.cs").unwrap();
    *ai = String::from_utf8_lossy(ai)
        .replace("%client.addTask(AIEngageTurretTask);", "")
        .replace("setWeightFreq(10)", "setWeightFreq(2)")
        .replace("setMonitorFreq(10)", "setMonitorFreq(3)")
        .into_bytes();
    let mut edited = Match::start(
        &inv,
        &Scene::read(&inv.resources["missions/dusttodust.mis"])?,
    )?;
    let mut clock = edited
        .world
        .tasks
        .values()
        .next_back()
        .unwrap()
        .clock
        .clone();
    let mut budget = cadence::Slicer::default();
    let mut weights = Vec::new();
    let mut monitors = Vec::new();
    for tick in 0..8 {
        clock.schedule(&mut budget, tick * crate::network::MOVE_MS);
        if clock.due {
            weights.push(tick);
        }
        if clock.monitor(tick == 0) {
            monitors.push(tick);
        }
    }
    assert_eq!(weights, [0, 7]);
    assert_eq!(monitors, [0, 3, 6]);
    edited.decide()?;
    assert_eq!(
        edited
            .world
            .tasks
            .values()
            .filter(|t| t.weight.is_some())
            .count(),
        7
    );
    assert!(!edited
        .world
        .tasks
        .values()
        .any(|task| task.name == "aiengageturrettask"));
    edited.fields.put(CLIENT, "flagCount", Num(5.));
    edited.deposit(PLAYER, 6000.)?;
    assert_eq!(edited.number(CLIENT, "score")?, 37.);
    let kind = m
        .fields
        .global_value("$DamageType::Ground")
        .unwrap()
        .number()?;
    m.kill(BOT, CLIENT, kind, String::new())?;
    assert_eq!(m.number(CLIENT, "score")?, 14.);
    assert_eq!(m.number(BOT, "deaths")?, 1.);
    assert_eq!(m.world.flags.len(), 1);
    m.advance(1999)?;
    assert_eq!(m.number(BOT, "waitRespawn")?, 1.);
    m.advance(1)?;
    assert_eq!(m.number(BOT, "waitRespawn")?, 0.);
    m.revive(BOT, BOT_BODY)?;
    assert_eq!(m.number(BOT, "flagCount")?, 1.);
    assert_eq!(m.number(BOT_BODY, "inv[discammo]")?, 15.);
    m.advance(118000)?;
    assert_eq!(m.world.flags.len(), 1);
    m.advance(2000)?;
    assert!(m.world.flags.is_empty());
    m.fields.put(CLIENT, "flagCount", Num(17.));
    m.run(
        "HuntersGame::updateFlagHoarder",
        &[Object(GAME), Object(CLIENT)],
    )?;
    let marker = m.number(GAME, "hoarderWaypoint")? as u32;
    assert_eq!(m.world.positions[&marker], m.world.positions[&PLAYER]);
    m.release(PLAYER)?;
    assert!(!m.world.positions.contains_key(&marker));
    assert_eq!(m.world.sales.len(), 1);
    m.advance(29999)?;
    assert_eq!(m.world.sales.len(), 1);
    m.advance(1)?;
    assert!(m.world.sales.is_empty());
    for id in m.world.flags.clone() {
        m.pickup(BOT_BODY, id)?;
    }
    assert_eq!(m.number(BOT, "flagCount")?, 17.);
    Ok(())
}
