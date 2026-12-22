//! Stage the item requests emitted by the supplied TR2 spawn and role callbacks.
use super::{bonus, V};
use super::{BTreeMap, Definitions};
use crate::script::events::{Action, Events};
use crate::script::runtime::{Fields, Native, Program, Val};
use Val::*;
pub(super) mod flag;
mod gauge;
const ARMOUR: u32 = 5;
const GAME: u32 = 1;
pub(super) const PLAYER: u32 = 2;
pub(super) const CLIENT: u32 = 3;
const PEER: u32 = 7;
const PEER_PLAYER: u32 = 8;
const IMAGE: u32 = 4;

pub(super) fn link(
    defs: &mut Definitions,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let source = |path: &str| {
        files
            .get(path)
            .map(|bytes| bytes.iter().copied().map(char::from).collect::<String>())
            .ok_or_else(|| format!("missing {path}"))
    };
    let gauge = source("scripts/tr2flagtoss.cs")?;
    defs.selected_callbacks(&source("scripts/controldefaults.cs")?, &["throwFlag"])?;
    defs.selected_callbacks(
        &gauge,
        &[
            "doFlagGauge",
            "hideFlagGauge",
            "flagTossHandleGrab",
            "flagTossHandleDrop",
            "createFlagTossGauge",
        ],
    )?;
    defs.table_assignments(&gauge, "__gauge", |k| {
        k.to_lowercase().starts_with("$tr2fgauge::") || k.eq_ignore_ascii_case("$IHaveFlag")
    })?;
    defs.selected_callbacks(
        &source("scripts/inventory.cs")?,
        &[
            "serverCmdThrowFlag",
            "ShapeBase::pickup",
            "ShapeBase::incInventory",
            "ShapeBase::maxInventory",
        ],
    )?;
    defs.selected_callbacks(
        &source("scripts/gamebase.cs")?,
        &["SimGroup::objectiveInit", "GameBase::objectiveInit"],
    )?;
    defs.selected_callbacks(
        &source("scripts/defaultgame.cs")?,
        &[
            "DefaultGame::missionLoadDone",
            "DefaultGame::setUpTeams",
            "SimGroup::setTeam",
            "DefaultGame::pickPlayerSpawn",
            "DefaultGame::populateTeamRankArray",
            "DefaultGame::recalcTeamRanks",
        ],
    )?;
    defs.table_assignments(&source("scripts/player.cs")?, "__tr2defaults", |k| {
        k.eq_ignore_ascii_case("$DefaultPlayerArmor")
            || k.eq_ignore_ascii_case("$CorpseTimeoutValue")
    })?;
    defs.table_assignments(&source("scripts/tr2physics.cs")?, "__tr2physics", |k| {
        k.eq_ignore_ascii_case("$TR2::Gravity")
            || matches!(
                k.to_ascii_lowercase().as_str(),
                "$tr2_upwardflagthrust"
                    | "$tr2_forwardflagthrust"
                    | "$tr2_generalflagboost"
                    | "$tr2_playervelocityaddedtoflagthrust"
                    | "$tr2_flagthrowscale"
            )
    })?;
    defs.selected_callbacks(
        &source("scripts/tr2observerqueue.cs")?,
        &["validateQueue", "getActiveCount"],
    )?;
    defs.table_assignments(&source("scripts/serverdefaults.cs")?, "__tr2server", |k| {
        k.eq_ignore_ascii_case("$Host::TournamentMode")
            || k.eq_ignore_ascii_case("$Host::UseCustomSkins")
    })?;
    let roles = source("scripts/tr2roles.cs")?;
    defs.selected_callbacks(
        &roles,
        &[
            "TR2Game::equipRoleWeapons",
            "TR2Game::updateRoles",
            "TR2Game::validateRoles",
            "TR2Game::assignOutermostRole",
            "TR2Game::trySetRole",
            "TR2Game::initRole",
            "TR2Game::resetPlayerRoles",
            "TR2Game::releaseRole",
        ],
    )?;
    defs.table_assignments(&source("scripts/tr2game.cs")?, "__tr2timing", |k| {
        k.eq_ignore_ascii_case("$TR2::datablockRoleChangeDelay")
            || k.eq_ignore_ascii_case("$InvincibleTime")
            || matches!(
                k.to_ascii_lowercase().as_str(),
                "$tr2::minimumjackpot"
                    | "$tr2::maximumjackpot"
                    | "$tr2::corpsetimeoutvalue"
                    | "$tr2::neutralcolor"
                    | "$tr2::practicemode"
                    | "$tr2::hotpotatotime"
                    | "$tr2::timeslice"
                    | "$tr2::goalrespawndelay"
                    | "$damagetype::respawnafterscoring"
                    | "$tr2::onetimergoalbonus"
                    | "$tr2::maxflagchargetime"
                    | "$tr2::flagupdatetime"
                    | "$tr2::pointspertimeslice"
                    | "$damagetype::hotpotato"
                    | "$tr2::goalieinvincibilitytime"
                    | "$tr2::selfpasstimeout"
            )
    })?;
    defs.table_assignments(&roles, "__tr2roles", |k| {
        k.to_ascii_lowercase().starts_with("$tr2::role") || k.eq_ignore_ascii_case("$tr2::numRoles")
    })?;
    defs.hud_table(&source("scripts/hud.cs")?, "Inventory", "__tr2inventory")
}

#[derive(Clone, Default)]
pub(super) struct Inventory {
    flag: flag::Binding,
    bonus_serial: u32,
    pub items: BTreeMap<String, u32>,
    pub mounted: Option<String>,
    hud: Vec<(String, Vec<Val>)>,
    now: u32,
    pub position: V,
    pub yaw: f32,
    armour: String,
    profiles: BTreeMap<String, (f32, f32)>,
    damage: f32,
    energy: f32,
    invincible: bool,
    events: Events,
    protection: Option<(f32, f32)>,
    registered: bool,
    sensor_group: Option<u8>,
    target: Option<u32>,
    pub(super) scene: Option<super::mission::Scene>,
    pub control: bool,
}
impl Inventory {
    fn advance(&mut self, now: u32) -> Result<(), String> {
        let elapsed = now.checked_sub(self.now).ok_or("TR2 time reversed")?;
        for event in self.events.advance(elapsed) {
            match event {
                Action::Invincible(on) => self.invincible = on,
                _ => return Err("unexpected TR2 event".into()),
            }
        }
        self.now = now;
        Ok(())
    }
}
impl Inventory {
    fn bonuses(&self) -> Option<&bonus::Objects> {
        self.scene.as_ref()?.bonuses.as_deref()
    }
}
impl Native for Inventory {
    fn method_table(&self, id: u32) -> u32 {
        if id >= bonus::BONUS_DATA {
            bonus::BONUS_DATA
        } else {
            id
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if class.text()?.eq_ignore_ascii_case("ScriptObject")
            && fields
                .get("class")
                .is_some_and(|v| v.text().is_ok_and(|s| s.eq_ignore_ascii_case("bonusdata")))
        {
            if self.bonus_serial >= (1 << 24) - bonus::BONUS_DATA {
                return Err("bonus object limit".into());
            }
            self.bonus_serial += 1;
            return Ok(Object(bonus::BONUS_DATA + self.bonus_serial));
        }
        let name = fields
            .get("datablock")
            .ok_or("missing player datablock")?
            .text()?
            .to_ascii_lowercase();
        if !class.text()?.eq_ignore_ascii_case("Player")
            || !self.armour.is_empty()
            || !self.profiles.contains_key(&name)
        {
            return Err(format!("invalid TR2 player {name}"));
        }
        self.armour = name;
        Ok(Object(PLAYER))
    }
    fn call_method(
        &mut self,
        id: u32,
        name: &str,
        args: &[Val],
        fields: &mut Fields,
    ) -> Result<Val, String> {
        if let (PLAYER, "setownerclient", [Object(CLIENT)]) = (id, name, args) {
            fields.put(PLAYER, "client", Object(CLIENT));
            return Ok(Empty);
        }
        if id >= bonus::BONUS_DATA && name == "delete" && args.is_empty() {
            fields.take_object(id);
            return Ok(Empty);
        }
        self.call(Some(id), name, args)
    }
    fn lookup(&self, key: &str) -> Result<Val, String> {
        if let Some(value) = self.bonuses().and_then(|o| o.global(key)) {
            return Ok(value);
        }
        if matches!(key, "$tr2::speclock" | "$tr2::crowdlooptransitiondown[-1]")
            || key.starts_with("$tr2::audioslot[")
            || key.starts_with("$flagreturntimer[")
            || key == "$tr2::rolearmor[]"
            || matches!(
                key,
                "$logechoenabled"
                    | "$host::usecustomskins"
                    | "$teamname[0]"
                    | "$updateflagthread"
                    | "$teamskin[0]"
            )
            || key == "$tr2::neutralcolor"
            || key.starts_with("$teamscorejackpot[")
            || key.starts_with("$teamscorepossession[")
            || key.starts_with("$teamrank[")
        {
            return Ok(Empty);
        }
        if !key.starts_with(['$', '%']) {
            Ok(Text(key.into()))
        } else {
            Err(format!("unbound TR2 equipment symbol {key}"))
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (
                Object(CLIENT),
                "goals"
                | "score"
                | "interceptingscore"
                | "receivingscore"
                | "passingscore"
                | "saves"
                | "plyrdiedholdingflag"
                | "assists",
            ) => Ok(Empty),
            (Object(id), _) if *id >= bonus::BONUS_DATA => Ok(Empty),
            (Object(id), _) if self.bonuses().is_some_and(|o| o.declares(*id)) => {
                self.bonuses().unwrap().field(obj, key)
            }
            (Object(PLAYER), "mode") => Ok(Empty),
            (Object(PLAYER), "position") => Ok(Vector(self.position)),
            (Object(ARMOUR), "classname") => Ok(Text("Armor".into())),
            (Object(ARMOUR), "maxdamage") => Ok(Num(self.profiles[&self.armour].0)),
            (Object(ARMOUR), "maxenergy") => Ok(Num(self.profiles[&self.armour].1)),
            (Object(CLIENT), k) if k.starts_with("rolechangeticks[") || k == "currentrole" => {
                Ok(Empty)
            }
            (Object(super::mission::FLAG), "ongoal") => Ok(Empty),
            (Object(PLAYER), "delayrolechangetime") => Ok(Empty),
            (Object(IMAGE), "item") => Ok(self.mounted.clone().map_or(Empty, Text)),
            (Object(CLIENT), "respawntimer" | "extraroleitems") => Ok(Empty),
            _ => self.flag.field(obj, key),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "missioncleanup.add", [Object(id)]) if *id >= bonus::BONUS_DATA => {}
            (Some(id), "schedule", [delay, Text(method), Object(component), Object(obj)])
                if method.eq_ignore_ascii_case("performEffects")
                    && self.bonuses().is_some_and(|o| o.declares(id)) =>
            {
                return self
                    .scene
                    .as_mut()
                    .ok_or("missing bonus scene")?
                    .updates
                    .schedule(delay.number()?, Action::BonusEffect(id, *component, *obj));
            }
            (None, "observerqueue.getcount", []) => return Ok(Num(0.)),
            (None, "alxstop", _) => self.hud.push((name.into(), args.to_vec())),
            (Some(GAME), "schedule", [_, Text(method), ..])
                if !method.eq_ignore_ascii_case("dynamicUpdate") =>
            {
                return self.flag_call(id, name, args)
            }
            (Some(GAME), "schedule", _) => {
                return self
                    .scene
                    .as_mut()
                    .ok_or("missing scene")?
                    .call(id, name, args)
            }
            (None, "nametoid" | "getrandom", _) => {
                return self
                    .scene
                    .as_mut()
                    .ok_or("missing mission")?
                    .call(id, name, args)
            }
            (Some(super::mission::FLAG), "setcollisiontimeout", [Object(PLAYER)]) => {
                self.flag.ignore_owner = true
            }
            (Some(i), _, _) if super::mission::Scene::owns(i) => {
                return self
                    .scene
                    .as_mut()
                    .ok_or("missing mission")?
                    .call(id, name, args)
            }
            (None, "isobject", [Object(CLIENT)]) => return Ok(Num(1.)),
            (Some(6), "setflymode", []) => {}
            (Some(CLIENT), "setcontrolobject", [Object(PLAYER)]) => self.control = true,
            (None, "commandtoclient", [Object(CLIENT), ..]) => {
                self.hud.push((name.into(), args.to_vec()))
            }
            (None, "isobject", [Text(s)]) if s.is_empty() => return Ok(Num(0.)),
            (None, "isobject", [Empty]) => return Ok(Num(0.)),
            (Some(PLAYER), "setinvinciblemode", [Num(seconds), Num(alpha)]) => {
                self.protection = Some((*seconds, *alpha))
            }
            (Some(PLAYER), "schedule", [Num(delay), Text(method), on])
                if method.eq_ignore_ascii_case("setInvincible") =>
            {
                return self.events.schedule(*delay, Action::Invincible(on.truth()))
            }
            (Some(PLAYER), "settransform", [Text(transform)]) => {
                let [x, y, z, a, b, c, angle] =
                    crate::interior::vector(transform).map_err(|_| "invalid TR2 spawn")?;
                self.position = V(x, y, z);
                let q = crate::shape::axis_rotation([a, b, c], angle)
                    .map_err(|_| "invalid spawn orientation")?;
                let [dx, dy, _] = crate::shape::rotate(q, [0., 1., 0.]);
                self.yaw = dx.atan2(dy);
            }
            (None, "missioncleanup.add", [Object(PLAYER)]) => self.registered = true,
            (Some(PLAYER), "settarget", [Num(id)]) => self.target = Some(*id as u32),
            (None, "settargetdatablock", [Num(id), Object(ARMOUR)])
                if self.target == Some(*id as u32) => {}
            (None, "settargetsensordata", [Num(id), Text(sensor)])
                if self.target == Some(*id as u32)
                    && sensor.eq_ignore_ascii_case("PlayerSensor") => {}
            (None, "settargetsensorgroup", [Num(id), Num(team)])
                if self.target == Some(*id as u32) =>
            {
                self.sensor_group = Some(*team as u8)
            }
            (Some(CLIENT), "setsensorgroup", [Num(team)])
                if self.sensor_group == Some(*team as u8) => {}
            (None, "clientgroup.getcount", []) => {
                return Ok(Num(if self.scene.as_ref().and_then(|s| s.peer).is_some() {
                    2.
                } else {
                    1.
                }))
            }
            (None, "clientgroup.getobject", [Num(1.)]) => return Ok(Object(PEER)),
            (Some(PEER_PLAYER), "getposition", []) => {
                return Ok(crate::script::runtime::vector_text(
                    self.scene
                        .as_ref()
                        .and_then(|s| s.peer)
                        .ok_or("missing peer")?
                        .1,
                ))
            }
            (None, "clientgroup.getobject", [Num(0.)]) => return Ok(Object(CLIENT)),
            (None, "isobject", [Object(PLAYER)]) => return Ok(Num(1.)),
            (Some(PLAYER), "getposition", []) => {
                return Ok(crate::script::runtime::vector_text(self.position))
            }
            (Some(PLAYER), "setinvincible", [flag]) => self.invincible = flag.truth(),
            (Some(PLAYER), "getdatablock", []) => return Ok(Object(ARMOUR)),
            (Some(ARMOUR), "getname", []) => return Ok(Text(self.armour.clone())),
            (Some(PLAYER), "setdatablock", [Text(name)])
                if self.profiles.contains_key(&name.to_ascii_lowercase()) =>
            {
                self.armour = name.to_ascii_lowercase()
            }
            (Some(PLAYER), "getdamagepercent", []) => {
                return Ok(Num(self.damage / self.profiles[&self.armour].0))
            }
            (Some(PLAYER), "getenergypercent", []) => {
                return Ok(Num(self.energy / self.profiles[&self.armour].1))
            }
            (Some(PLAYER), "setdamagelevel", [Num(n)]) if n.is_finite() => self.damage = *n,
            (Some(PLAYER), "setenergylevel", [Num(n)]) if n.is_finite() => self.energy = *n,
            (Some(CLIENT), "play3d" | "play2d", _)
            | (None, "messageclient", [Object(CLIENT), ..]) => {
                self.hud.push((name.into(), args.to_vec()))
            }
            (None, "getsimtime", []) => return Ok(Num(self.now as f32)),
            (
                Some(CLIENT),
                "setinventoryhuditem" | "clearbackpackicon" | "setweaponshuditem",
                _,
            ) => self.hud.push((name.into(), args.to_vec())),
            (Some(PLAYER), "setinventory", [Text(item), Num(n)])
                if n.fract() == 0. && (0. ..=65535.).contains(n) =>
            {
                self.items.insert(item.to_ascii_lowercase(), *n as u32);
            }
            (Some(PLAYER), "use", [Text(item)])
                if self
                    .items
                    .get(&item.to_ascii_lowercase())
                    .is_some_and(|n| *n > 0) =>
            {
                self.mounted = Some(item.to_ascii_lowercase())
            }
            (Some(PLAYER), "getmountedimage", [_]) => {
                return Ok(if self.mounted.is_some() {
                    Object(IMAGE)
                } else {
                    Empty
                })
            }
            _ => return self.flag_call(id, name, args),
        }
        Ok(Empty)
    }
}
type Remembered<'a> = (&'a str, &'a [(&'a str, u32)]);
pub(super) fn run(
    defs: &Definitions,
    team: u8,
    now: u32,
    remembered: Option<Remembered<'_>>,
    respawn: bool,
    transform: Option<&str>,
    scene: Option<super::mission::Scene>,
) -> Result<(Inventory, Fields), String> {
    let mut fields = Fields::default();
    let mut host = Inventory {
        now,
        ..Default::default()
    };
    for (name, blocks) in &defs.survey.blocks {
        if !name.starts_with("tr2") || !blocks[0].class.eq_ignore_ascii_case("PlayerData") {
            continue;
        }
        let read = |key| match defs.survey.field(name, key)? {
            crate::script::Value::Number(n) if *n > 0. && n.is_finite() => Ok(*n as f32),
            _ => Err(format!("invalid {name}.{key}")),
        };
        host.profiles
            .insert(name.clone(), (read("maxDamage")?, read("maxEnergy")?));
    }
    for entry in [
        "__tr2server",
        "__tr2physics",
        "__tr2defaults",
        "__tr2timing",
        "__tr2roles",
        "__tr2inventory",
    ] {
        Program::load(defs, entry)?.run(&mut host, &mut fields, &[])?;
    }
    fields.put(GAME, "numTeams", Num(2.));
    fields.put(CLIENT, "name", Text("Offline".into()));
    fields.put(CLIENT, "nameBase", Text("Offline".into()));
    fields.put(CLIENT, "race", Text("Human".into()));
    fields.put(CLIENT, "sex", Text("Male".into()));
    fields.put(CLIENT, "player", Empty);
    fields.put(CLIENT, "team", Num(team.into()));
    fields.put(CLIENT, "target", Num(1.));
    fields.put(
        CLIENT,
        "knockedDown",
        Num(remembered.is_some() as u8 as f32),
    );
    if let Some((role, items)) = remembered {
        fields.put(CLIENT, "currentRole", Text(role.into()));
        for (name, n) in items {
            fields.put(CLIENT, name, Num(*n as f32));
        }
    }
    if let Some(mut scene) = scene {
        scene.setup(defs, &mut fields, GAME)?;
        fields.put(CLIENT, "forceRespawn", Num(0.));
        if let Some(previous) = transform {
            fields.put(CLIENT, "plyrTransformAtDeath", Text(previous.into()));
        }
        if let Some((team, _)) = scene.peer {
            fields.put(PEER, "team", Num(team.into()));
            fields.put(PEER, "player", Object(PEER_PLAYER));
        }
        host.scene = Some(scene);
        fields.put(CLIENT, "camera", Object(6));
        Program::objects(
            defs,
            "TR2Game::spawnPlayer",
            &[("Game", GAME, "TR2Game DefaultGame")],
        )?
        .run(
            &mut host,
            &mut fields,
            &[Object(GAME), Object(CLIENT), Num(respawn as u8 as f32)],
        )?;
    } else {
        Program::objects(
            defs,
            "TR2Game::createPlayer",
            &[("Game", GAME, "TR2Game DefaultGame")],
        )?
        .run(
            &mut host,
            &mut fields,
            &[
                Object(GAME),
                Object(CLIENT),
                transform.map_or(Num(-1.), |s| Text(s.into())),
                Num(respawn as u8 as f32),
            ],
        )?;
    }
    if !host.registered || fields.get(CLIENT, "player") != Some(&Object(PLAYER)) {
        return Err("incomplete TR2 spawn".into());
    }
    Ok((host, fields))
}

#[cfg(test)]
fn issue_role(
    defs: &Definitions,
    host: &mut Inventory,
    fields: &mut Fields,
    role: &str,
) -> Result<(), String> {
    fields.put(CLIENT, "currentRole", Text(role.into()));
    Program::objects(
        defs,
        "TR2Game::equipRoleWeapons",
        &[("Game", GAME, "TR2Game")],
    )?
    .run(host, fields, &[Object(GAME), Object(CLIENT)])?;
    Ok(())
}
use crate::settings::Armour;
use std::sync::Arc;
#[derive(Clone)]
pub(crate) struct Live {
    pub assets: Arc<[crate::settings::ArmourAssets; 3]>,
    defs: Arc<Definitions>,
    slots: Arc<Vec<crate::settings::tr2::Slot>>,
    initial: Arc<(Inventory, Fields)>,
    current: Option<(Inventory, Fields)>,
    carry: flag::Carry,
    gauge: gauge::Gauge,
    contact: Arc<Program>,
    pass: Arc<flag::Pass>,
    updates: Arc<Updates>,
    profiles: Arc<BTreeMap<String, (usize, Armour, V)>>,
    elapsed: u32,
    gravity: f32,
}
impl Live {
    pub(crate) fn configure(
        &self,
        inv: &crate::Inventory,
        s: &mut crate::settings::Settings,
    ) -> Result<(), String> {
        s.armour_assets = self.assets.clone();
        s.bind_tr2(
            inv,
            &self.defs,
            &self.slots,
            &self.initial.0.items,
            -self.gravity,
        )
    }
    pub(super) fn new(
        source: Definitions,
        host: Inventory,
        fields: Fields,
    ) -> Result<Self, String> {
        let defs = &source;
        let names = crate::settings::tr2::ARMOURS;
        let mut profiles = BTreeMap::new();
        for (i, name) in names.iter().enumerate() {
            let crate::script::Value::Text(size) = defs.survey.field(name, "boundingBox")? else {
                return Err(format!("missing {name} bounds"));
            };
            let [x, y, z] = crate::interior::vector(size).map_err(|e| e.to_string())?;
            if ![x, y, z].iter().all(|n| (0.1..=32.).contains(n)) || z < x.min(y) {
                return Err(format!("invalid {name} bounds"));
            }
            profiles.insert(
                name.to_ascii_lowercase(),
                (i, Armour::from_script(defs, name)?, V(x, y, z)),
            );
        }
        let [light, medium, heavy] = names.map(|n| crate::settings::armour_assets(defs, n));
        let gravity = host
            .scene
            .as_ref()
            .and_then(|s| s.gravity)
            .ok_or("missing TR2 gravity")?;
        Ok(Self {
            assets: Arc::new([light?, medium?, heavy?]),
            profiles: Arc::new(profiles),
            carry: flag::Carry::read(
                defs,
                "TR2FlagImage",
                host.scene
                    .as_ref()
                    .ok_or("missing flag scene")?
                    .home_flag(defs, &fields)?,
            )?,
            gauge: gauge::Gauge::read(defs)?,
            contact: Arc::new(flag::collision(defs, &host)?),
            pass: Arc::new(flag::Pass::read(defs)?),
            updates: Arc::new(Updates::read(defs, &host)?),
            slots: Arc::new(crate::settings::tr2::Slot::read(defs, &host.items)?),
            defs: Arc::new(source),
            initial: Arc::new((host, fields)),
            current: None,
            elapsed: 0,
            gravity,
        })
    }
    pub(crate) fn flag_gauge(&self, height: f32) -> [f32; 5] {
        self.gauge.frame(height)
    }
    pub(crate) fn max_radius(&self) -> f32 {
        self.profiles
            .values()
            .map(|(_, _, v)| v.0.min(v.1) * 0.5)
            .fold(0., f32::max)
    }
    // A zero interval starts a new offline life. Between script deadlines,
    // the native simulation owns position, damage and jet energy.
    pub(crate) fn tick(
        &mut self,
        c: &mut crate::combat::Combat,
        pos: V,
        ms: u32,
    ) -> Result<(), String> {
        let first = ms == 0 || self.current.is_none();
        if first {
            self.gauge = gauge::Gauge::read(&self.defs)?;
            c.match_state = Default::default();
            self.current = Some((*self.initial).clone());
            self.elapsed = 0;
        }
        self.gauge.advance(ms)?;
        let (h, f) = self.current.as_mut().unwrap();
        self.elapsed = self.elapsed.checked_add(ms).ok_or("match clock overflow")?;
        let now = h
            .now
            .checked_add(self.elapsed)
            .ok_or("TR2 clock overflow")?;
        c.match_state.now = Some(now);
        if let Some(delay) = c.match_state.delay.take() {
            f.put(PLAYER, "delayRoleChangeTime", delay);
        }
        if !first
            && h.events
                .remaining()
                .is_none_or(|deadline| self.elapsed < deadline)
            && self.elapsed
                < h.scene
                    .as_ref()
                    .and_then(|s| s.updates.remaining())
                    .ok_or("missing match update")?
        {
            return Ok(());
        }
        if !first {
            h.damage = (c.settings.tuning.armour.health - c.status.health).max(0.);
            h.energy = c.energy;
            for slot in self.slots.iter() {
                if c.status.weapon == slot.weapon {
                    h.mounted = Some(slot.item.clone());
                }
                if let Some(ammo) = &slot.ammo {
                    h.items.insert(ammo.clone(), c.ammo[slot.weapon as usize]);
                }
            }
        }
        self.updates.advance(h, f, pos, now)?;
        c.match_state.invincible = h.invincible;
        c.match_state.goal = f.get(GAME, "goalJustScored").is_some_and(Val::truth);
        self.elapsed = 0;
        h.hud.clear();
        let &(profile, armour, size) = self
            .profiles
            .get(&h.armour)
            .ok_or_else(|| format!("unknown role armour {}", h.armour))?;
        let mut ammo = c.ammo;
        let mut weapons = Vec::new();
        let mut mounted = None;
        for slot in self.slots.iter() {
            if h.items.get(&slot.item).copied().unwrap_or(0) == 0 {
                continue;
            }
            if let Some(key) = &slot.ammo {
                ammo[slot.weapon as usize] = h.items.get(key).copied().unwrap_or(0);
            }
            if h.mounted.as_ref() == Some(&slot.item) {
                mounted = Some(slot.weapon);
            }
            weapons.push(slot.weapon);
        }
        let mounted = mounted.ok_or("TR2 issued no mounted image")?;
        if first || weapons != c.weapons || ammo != c.ammo || mounted != c.status.weapon {
            c.role_weapons(weapons, ammo, mounted);
        }
        if first || profile != c.player_profile {
            if first {
                c.unmount_energy_pack();
                c.active_repair = false;
                c.worn_pack = h
                    .items
                    .get("tr2energypack")
                    .filter(|n| **n > 0)
                    .map(|_| crate::settings::Pack::Energy);
                let mut stock = c.stock.clone();
                for (key, count) in &mut stock.items {
                    *count = h.items.get(key).copied().unwrap_or_default();
                }
                if let Some(&n) = h.items.get("tr2grenade") {
                    stock.items.insert("tr2grenade".into(), n);
                }
                c.sync_stock(stock);
            }
            c.player_profile = profile;
            c.role_size = Some(size);
            c.settings.tuning.armour = armour;
            c.settings.tuning.gravity = -self.gravity;
            c.recharge = crate::settings::energy::Recharge::new(armour.recharge);
            c.status.health = (armour.health - h.damage).clamp(0., armour.health);
            c.energy = h.energy.clamp(0., armour.capacity);
            c.mount_energy_pack();
        }
        Ok(())
    }
}
pub(super) struct Updates {
    dynamic: Program,
    health: Program,
    points: Program,
    hot: Program,
    transform: Program,
    fade: Program,
    home: Program,
    effects: BTreeMap<u32, Program>,
    after_goal: Program,
    crowd: Program,
    reset: Program,
}
impl Updates {
    pub fn read(defs: &Definitions, host: &Inventory) -> Result<Self, String> {
        let mut receivers = host
            .bonuses()
            .ok_or("missing bonus registry")?
            .flag_receivers()?;
        receivers.push(("Game", GAME, "TR2Game DefaultGame"));
        let mut effects = BTreeMap::new();
        for &(_, id, classes) in &receivers {
            if let Some(callback) = classes
                .split_whitespace()
                .map(|class| format!("{class}::performEffects").to_ascii_lowercase())
                .find(|name| defs.functions.contains_key(name))
            {
                effects.insert(id, Program::objects(defs, &callback, &receivers)?);
            }
        }
        let game =
            |method| Program::objects(defs, method, &[("Game", GAME, "TR2Game DefaultGame")]);
        Ok(Self {
            dynamic: Program::objects_with_deferred(
                defs,
                "TR2Game::dynamicUpdate",
                &[
                    ("Game", GAME, "TR2Game DefaultGame"),
                    ("", super::mission::FLAG, "Item ShapeBase"),
                ],
                &[".spawnplayer", ".assignclientteam"],
            )?,
            health: game("TR2Game::UpdateCarrierHealth")?,
            points: game("TR2Game::awardPointsPerTimeSlice")?,
            hot: game("TR2Game::hotPotato")?,
            transform: game("TR2Game::updateFlagTransform")?,
            fade: game("TR2Game::flagReturnFade")?,
            home: Program::objects(defs, "TR2Game::flagReturn", &receivers)?,
            effects,
            after_goal: game("TR2Game::afterGoal")?,
            crowd: game("TR2Game::afterGoal1")?,
            reset: Program::objects_with_deferred(
                defs,
                "TR2Game::resetTheField",
                &[
                    ("Game", GAME, "TR2Game DefaultGame"),
                    ("", PLAYER, "Player"),
                ],
                &[".observerontrigger"],
            )?,
        })
    }
    pub fn advance(
        &self,
        host: &mut Inventory,
        fields: &mut Fields,
        position: V,
        now: u32,
    ) -> Result<(), String> {
        let mut h = host.clone();
        let mut f = fields.clone();
        h.position = position;
        for _ in 0..128 {
            let remaining = now.checked_sub(h.now).ok_or("TR2 clock reversed")?;
            let scene = h.scene.as_mut().ok_or("missing TR2 scene")?;
            let delay = scene.updates.remaining().ok_or("missing dynamic update")?;
            let dt = delay.min(remaining);
            let events: Vec<_> = scene.updates.advance(dt).collect();
            h.advance(h.now + dt)?;
            if events.is_empty() {
                *host = h;
                *fields = f;
                return Ok(());
            }
            for event in events {
                match event {
                    Action::DynamicUpdate => {
                        self.dynamic.run(&mut h, &mut f, &[Object(GAME)])?;
                    }
                    Action::AfterGoal(team)
                    | Action::GoalCrowd(team)
                    | Action::ResetField(team) => {
                        let program = match event {
                            Action::AfterGoal(_) => &self.after_goal,
                            Action::GoalCrowd(_) => &self.crowd,
                            _ => &self.reset,
                        };
                        f.put(PLAYER, "invincible", Num(u8::from(h.invincible) as f32));
                        program.run(&mut h, &mut f, &[Object(GAME), Num(team.into())])?;
                        h.invincible = f.get(PLAYER, "invincible").is_some_and(Val::truth);
                    }
                    Action::BonusEffect(id, component, obj) => {
                        self.effects
                            .get(&id)
                            .ok_or("unknown bonus category effect")?
                            .run(
                                &mut h,
                                &mut f,
                                &[Object(id), Object(component), Object(obj)],
                            )?;
                    }
                    Action::GoalMessage(index) => {
                        let args = h
                            .flag
                            .messages
                            .get_mut(index as usize)
                            .and_then(Option::take)
                            .ok_or("missing delayed message")?;
                        h.call(None, "messageall", &args)?;
                    }
                    Action::FlagFade => {
                        self.fade.run(
                            &mut h,
                            &mut f,
                            &[Object(GAME), Object(super::mission::FLAG)],
                        )?;
                    }
                    Action::FlagReturn => {
                        self.home.run(
                            &mut h,
                            &mut f,
                            &[Object(GAME), Object(super::mission::FLAG), Empty],
                        )?;
                    }
                    Action::FlagTransform => {
                        self.transform.run(&mut h, &mut f, &[Object(GAME)])?;
                    }
                    Action::CarrierHealth => {
                        self.health
                            .run(&mut h, &mut f, &[Object(GAME), Object(PLAYER)])?;
                    }
                    Action::PossessionPoints => {
                        self.points.run(&mut h, &mut f, &[Object(GAME)])?;
                    }
                    Action::HotPotato(first) => {
                        self.hot.run(
                            &mut h,
                            &mut f,
                            &[Object(GAME), Object(PLAYER), Num(u8::from(first) as f32)],
                        )?;
                    }
                    _ => return Err(format!("unsupported match event {event:?}")),
                }
            }
        }
        Err("too many TR2 updates".into())
    }
}
pub(super) struct Roles(Program);
impl Roles {
    pub fn read(
        defs: &Definitions,
        host: &mut Inventory,
        fields: &mut Fields,
        team: u8,
    ) -> Result<Self, String> {
        Program::objects(
            defs,
            "TR2Game::resetPlayerRoles",
            &[("Game", GAME, "TR2Game DefaultGame")],
        )?
        .run(host, fields, &[Object(GAME)])?;
        if host.scene.is_none() {
            fields.global(&format!("$teamGoalPosition[{team}]"), Vector(V::default()));
        }
        Ok(Self(Program::objects(
            defs,
            "TR2Game::updateRoles",
            &[("Game", GAME, "TR2Game DefaultGame")],
        )?))
    }
    pub fn update(
        &self,
        host: &mut Inventory,
        fields: &mut Fields,
        position: V,
        now: u32,
    ) -> Result<(), String> {
        let mut staged = host.clone();
        let mut state = fields.clone();
        staged.position = position;
        staged.advance(now)?;
        self.0.run(&mut staged, &mut state, &[Object(GAME)])?;
        *host = staged;
        *fields = state;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_unissued_weapon_cannot_be_mounted() {
        let mut host = Inventory::default();
        let weapon = Text("Example".into());
        assert!(host
            .call(Some(PLAYER), "use", std::slice::from_ref(&weapon))
            .is_err());
        host.call(Some(PLAYER), "setinventory", &[weapon.clone(), Num(1.)])
            .unwrap();
        host.call(Some(PLAYER), "use", &[weapon]).unwrap();
        assert_eq!(host.mounted.as_deref(), Some("example"));
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn tr2_equipment_and_role_changes() {
        let mut files = super::super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
        let defs = super::super::load(&files).unwrap();
        for (team, laser) in [(1, "tr2goldtargetinglaser"), (2, "tr2silvertargetinglaser")] {
            let (host, fields) = run(&defs, team, 7321, None, false, None, None).unwrap();
            assert_eq!(host.items[laser], 1);
            assert_eq!(host.items["tr2discammo"], 15);
            assert_eq!(host.mounted.as_deref(), Some("tr2disc"));
            assert_eq!(fields.get(CLIENT, "spawnTime"), Some(&Num(7321.)));
            assert_eq!(fields.get(PLAYER, "weaponCount"), Some(&Num(3.)));
            assert!(host.hud.iter().any(|(n, _)| n == "setinventoryhuditem"));
        }
        let remembered = [
            ("lastChaingunAmmo", 18),
            ("lastDiscAmmo", 7),
            ("lastGrenadeLauncherAmmo", 2),
            ("lastGrenades", 3),
            ("lastBeacons", 1),
        ];
        let spawn = |d: &Definitions| {
            run(d, 1, 5000, Some(("Goalie", &remembered)), true, None, None).unwrap()
        };
        let (mut host, mut fields) = spawn(&defs);
        assert_eq!(host.items["tr2discammo"], 7);
        assert_eq!(host.items["tr2grenade"], 3);
        assert_eq!(host.items["tr2mortarammo"], 99);
        host.mounted = Some("tr2mortar".into());
        for (name, lance) in [("Defense", 1), ("Offense", 0)] {
            issue_role(&defs, &mut host, &mut fields, name).unwrap();
            assert_eq!(host.mounted.as_deref(), Some("tr2disc"));
            assert_eq!(host.items["tr2mortar"], 0);
            assert_eq!(host.items["tr2shocklance"], lance);
        }
        let text = files.get_mut("scripts/tr2roles.cs").unwrap();
        let key = b"roleExtraItemCount[Goalie2] = 99";
        let i = text.windows(key.len()).position(|v| v == key).unwrap();
        text[i + key.len() - 1] = b'4';
        let edited = super::super::load(&files).unwrap();
        assert_eq!(spawn(&edited).0.items["tr2mortarammo"], 94);
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn tr2_player_creation_and_timed_respawn() {
        let mut files = super::super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
        let defs = super::super::load(&files).unwrap();
        let (initial, fields) = run(&defs, 2, 1000, None, false, None, None).unwrap();
        assert_eq!(initial.position, V(0., 0., 300.));
        assert_eq!(initial.energy, 60.);
        assert_eq!(initial.sensor_group, Some(2));
        assert!(!initial.invincible && initial.events.next().is_none());
        assert_eq!(fields.global_value("$teamrank[2,count]"), Some(&Num(1.)));
        assert_eq!(fields.global_value("$teamrank[2,0]"), Some(&Object(CLIENT)));
        let respawn = |defs: &Definitions| {
            run(defs, 1, 2000, None, true, Some("12 9 22 0 0 1 0"), None)
                .unwrap()
                .0
        };
        let mut p = respawn(&defs);
        assert_eq!(p.position, V(12., 9., 22.));
        assert_eq!(p.protection, Some((3., 0.02)));
        p.advance(4999).unwrap();
        assert!(p.invincible);
        p.advance(5000).unwrap();
        assert!(!p.invincible);
        let src = files.get_mut("scripts/tr2game.cs").unwrap();
        let key = b"$InvincibleTime = 3";
        let i = src.windows(key.len()).position(|l| l == key).unwrap();
        src[i + key.len() - 1] = b'2';
        let edited = respawn(&super::super::load(&files).unwrap());
        assert_eq!(edited.protection, Some((2., 0.02)));
        assert_eq!(edited.events.remaining(), Some(2000));
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn tr2_role_distance_delay_capacity_and_armour_ratios() {
        let mut files = super::super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
        let scenario = |defs: &Definitions| {
            let (mut h, mut f) = run(defs, 1, 5000, None, false, None, None).unwrap();
            let roles = Roles::read(defs, &mut h, &mut f, 1).unwrap();
            h.energy *= 0.5;
            h.damage = h.profiles[&h.armour].0 * 0.25;
            h.invincible = true;
            f.put(PLAYER, "delayRoleChangeTime", Num(5000.));
            roles.update(&mut h, &mut f, V(70., 0., 0.), 5400).unwrap();
            assert!(h.invincible);
            roles.update(&mut h, &mut f, V(70., 0., 0.), 5401).unwrap();
            assert!(!h.invincible);
            assert!(h.hud.iter().any(|(n, _)| n == "play3d"));
            (roles, h, f)
        };
        let defs = super::super::load(&files).unwrap();
        let (roles, mut h, mut f) = scenario(&defs);
        assert_eq!(h.armour, "tr2heavymalehumanarmor");
        assert_eq!((h.damage, h.energy), (1.5, 60.));
        assert_eq!(h.items["tr2mortarammo"], 99);
        for (distance, suit) in [(71., "medium"), (350., "medium"), (351., "light")] {
            roles
                .update(&mut h, &mut f, V(distance, 0., 0.), 6000)
                .unwrap();
            assert_eq!(h.armour, format!("tr2{suit}malehumanarmor"));
            let (max, capacity) = h.profiles[&h.armour];
            assert!((h.damage / max - 0.25).abs() < 1e-5);
            assert!((h.energy / capacity - 0.5).abs() < 1e-5);
        }
        assert_eq!(f.global_value("$numPlayers[goalie1]"), Some(&Num(0.)));
        f.global("$numPlayers[goalie1]", Num(1.));
        roles.update(&mut h, &mut f, V::default(), 7000).unwrap();
        assert_eq!(h.armour, "tr2mediummalehumanarmor");
        let bytes = files.get_mut("scripts/tr2roles.cs").unwrap();
        let key = b"roleDistanceFromGoal[Goalie] = 70";
        let i = bytes.windows(key.len()).position(|v| v == key).unwrap();
        bytes[i + key.len() - 2] = b'6';
        let (_, changed, _) = scenario(&super::super::load(&files).unwrap());
        assert_eq!(changed.armour, "tr2mediummalehumanarmor");
    }
}
