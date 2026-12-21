//! Run the activation sequence against staged inventory and player state.
//! The purchase bindings enter the existing offline inventory interpreter.
use super::power::{Feed, GROUP};
use crate::{
    collision::V,
    combat::{Combat, Supply, Weapon},
    script::{
        events::{Action, Events},
        runtime::{Fields, Native, Program, Val},
        Definitions, Value,
    },
};
use std::{collections::BTreeMap, sync::Arc};
const DATA: u32 = 1;
pub(super) const STATION: u32 = 2;
pub(super) const PLAYER: u32 = 3;
pub(super) const TRIGGER: u32 = 6;
const TRIGGER_DATA: u32 = 7;
const GAME: u32 = 8;
const IMAGE: u32 = 9;
const CLIENT: u32 = 4;
const ARMOUR: u32 = 5;
const MOUNT: u32 = 10;
const MOBILE: usize = 2;
const BLOCKS: [&str; 3] = [
    "StationInventory",
    "DeployedStationInventory",
    "MobileInvStation",
];

#[derive(Debug, Clone)]
pub(super) struct Scripts {
    activation: [Arc<Program>; 3],
    enter: [Arc<Program>; 3],
    leave: [Arc<Program>; 3],
    thread: f32,
    repair: [bool; 3],
    effect: Arc<Program>,
}
pub(super) struct Access {
    field: bool,
    pub mobile: Option<usize>,
    pub(super) team: u8,
    pub(super) disabled: bool,
}
impl Access {
    // The free-placement range uses friendly stations. CTF supplies ownership.
    pub fn offline(field: bool) -> Self {
        Self {
            field,
            mobile: None,
            team: 1,
            disabled: false,
        }
    }
}
pub(super) struct Entry {
    pub service: Option<(Session, super::callback::Move)>,
    pub notice: crate::settings::equipment::Notice,
}
#[derive(Clone, Default)]
pub(super) struct Session {
    fields: Fields,
    kind: usize,
    pub running: bool,
    pub sound: Option<String>,
    pub mounted: Option<Weapon>,
    events: Events,
    pub repair: f32,
    pub sweep: Option<f32>,
    pub effect: Option<f32>,
    pub concealed: bool,
}
impl Scripts {
    pub fn read(
        defs: &Definitions,
        repair: bool,
        field_repair: bool,
        mobile_repair: bool,
    ) -> Result<Self, String> {
        let Some(Value::Number(thread)) = defs.globals.get("$activatethread") else {
            return Err("missing activation thread".into());
        };
        let load = |method: &str| -> Result<_, String> {
            let [a, b, c] =
                BLOCKS.map(|block| Program::datablock(defs, DATA, block, method).map(Arc::new));
            Ok([a?, b?, c?])
        };
        if !defs
            .functions
            .contains_key("defaultgame::stationonentertrigger")
        {
            return Err("missing station permission callback".into());
        }
        let trigger = |name: &str| -> Result<_, String> {
            let [a, b, c] = BLOCKS.map(|block| {
                Program::named_scene(
                    defs,
                    name,
                    &[(DATA, block)],
                    &[(STATION, "GameBase"), (PLAYER, "ShapeBase")],
                    &[("Game", GAME, "DefaultGame")],
                    &[".use"],
                )
                .map(Arc::new)
            });
            Ok([a?, b?, c?])
        };
        Ok(Self {
            activation: load("onEndSequence")?,
            enter: trigger("stationTrigger::onEnterTrigger")?,
            leave: trigger("stationTrigger::onLeaveTrigger")?,
            thread: *thread as f32,
            repair: [repair, field_repair, mobile_repair],
            effect: Program::datablock(defs, DATA, "StationInventory", "beginPersonalInvEffect")?
                .into(),
        })
    }
    pub fn effect_name(&self, disabled: bool) -> Result<Option<String>, String> {
        let mut host = Effect {
            disabled,
            name: None,
        };
        self.effect.run(
            &mut host,
            &mut Fields::default(),
            &[Val::Object(DATA), Val::Object(STATION)],
        )?;
        Ok(host.name)
    }
    pub fn start(
        &self,
        combat: &Combat,
        access: Access,
        feed: Feed,
        pos: V,
        vel: V,
        origin: V,
    ) -> Result<Entry, String> {
        let i = access.mobile.map_or(usize::from(access.field), |_| MOBILE);
        let mut fields = Fields::default();
        fields.put(
            DATA,
            "doesRepair",
            Val::Num(u8::from(self.repair[i]) as f32),
        );
        fields.put(STATION, "triggeredBy", Val::Empty);
        if let Some(index) = access.mobile {
            for key in ["notDeployed", "goingOut"] {
                fields.put(
                    STATION,
                    key,
                    combat
                        .mobile_station_field(index, key)
                        .cloned()
                        .unwrap_or(Val::Empty),
                );
            }
            fields.put(STATION, "vehicle", Val::Object(MOUNT));
        } else {
            fields.put(STATION, "notDeployed", Val::Empty);
        }
        fields.put(STATION, "team", Val::Num(access.team.into()));
        fields.put(CLIENT, "team", Val::Num(combat.range.team(None).into()));
        fields.put(PLAYER, "client", Val::Object(CLIENT));
        fields.put(PLAYER, "teleporting", Val::Empty);
        fields.put(PLAYER, "stationRepairing", Val::Empty);
        fields.put(ARMOUR, "className", Val::Text("Armor".into()));
        fields.put(
            TRIGGER,
            "position",
            Val::Text(format!("{} {} {}", origin.0, origin.1, origin.2)),
        );
        for key in ["station", "mainObj", "disableObj"] {
            fields.put(TRIGGER, key, Val::Object(STATION));
        }
        let mut host = Host::new(
            combat,
            self.thread,
            Session {
                kind: i,
                mounted: (!combat.unarmed).then_some(combat.status.weapon),
                ..Default::default()
            },
        );
        host.disabled = access.disabled;
        feed.bind(&mut fields, STATION);
        host.motion = Some(super::callback::Host::new(pos, vel, origin));
        self.enter[i].run(
            &mut host,
            &mut fields,
            &[TRIGGER_DATA, TRIGGER, PLAYER].map(Val::Object),
        )?;
        let notice = combat
            .settings
            .equipment
            .as_ref()
            .map(|scripts| {
                scripts
                    .client_notice(&host.messages)
                    .unwrap_or_else(|error| {
                        eprintln!("Station feedback failed: {error}");
                        Default::default()
                    })
            })
            .unwrap_or_default();
        let service = if host.session.running {
            let action = host.motion.take().unwrap().finish()?;
            host.session.fields = fields;
            Some((host.session, action))
        } else {
            None
        };
        Ok(Entry { service, notice })
    }
    pub fn leave(&self, combat: &Combat, mut session: Session) -> Result<Option<Weapon>, String> {
        let i = session.kind;
        let mut fields = std::mem::take(&mut session.fields);
        sync_weapons(combat, &mut fields);
        let mut host = Host::new(combat, self.thread, session);
        self.leave[i].run(
            &mut host,
            &mut fields,
            &[TRIGGER_DATA, TRIGGER, PLAYER].map(Val::Object),
        )?;
        Ok(host.session.mounted)
    }
    // AIProcessBuyInventory owns equipment. Only the station activation
    // callback can begin repairs. Keep its writes separate from our human.
    pub(super) fn bot_repair(&self, c: &Combat, index: usize, armor: usize) -> Result<f32, String> {
        use Val::*;
        let mut fields = Fields::default();
        fields.put(DATA, "doesRepair", Num(self.repair[0] as u8 as f32));
        fields.put(STATION, "inUse", Text("Up".into()));
        fields.put(STATION, "triggeredBy", Object(PLAYER));
        fields.put(PLAYER, "client", Object(CLIENT));
        fields.put(PLAYER, "stationRepairing", Empty);
        let profile = c.settings.damage.profiles[armor];
        let mut host = Host::new(c, self.thread, Session::default());
        host.bot = Some((
            profile.health * c.range.damage_fraction(index),
            profile.capacity,
        ));
        host.energy = profile.capacity * c.range.energy_fraction(index);
        self.activation[0].run(
            &mut host,
            &mut fields,
            &[Object(DATA), Object(STATION), Num(self.thread)],
        )?;
        Ok(host.session.repair)
    }
    pub fn activate(&self, combat: &mut Combat, mut session: Session) -> Result<Session, String> {
        let i = session.kind;
        let mut fields = std::mem::take(&mut session.fields);
        let mut host = Host::new(combat, self.thread, session);
        self.activation[i].run(
            &mut host,
            &mut fields,
            &[
                Val::Object(DATA),
                Val::Object(STATION),
                Val::Num(self.thread),
            ],
        )?;
        host.session.fields = fields;
        let Host {
            order,
            energy,
            session,
            ..
        } = host;
        if let Some(order) = order {
            combat.commit_supply(order);
        }
        combat.energy = energy;
        Ok(session)
    }
    #[cfg(test)]
    pub fn fixture() -> Self {
        let code = Arc::new(Program::test(
            "(%data,%obj,%thread){%p=%obj.triggeredBy;%p.setRepairRate(0.00625);}",
        ));
        Self {
            activation: [code.clone(), code.clone(), code],
            enter: std::array::from_fn(|_| {
                Arc::new(Program::test(
                    r#"(%data,%trigger,%p){
            %obj=%trigger.station;
            if(!%obj.getGroup().powerCount || VectorLen(%p.getVelocity()) >= 22) return;
            %obj.triggeredBy=%p;
            %p.setTransform("0 0 0.8 0 0 1 0");
            %p.setVelocity("0 0 0");
            %p.setMoveState(true);
            %p.schedule(1600,"setMoveState",false);
            %obj.playThread(1,"activate");%obj.playAudio(1,"test");}"#,
                ))
            }),
            leave: std::array::from_fn(|_| Arc::new(Program::test("(%data,%trigger,%p){}"))),
            thread: 1.,
            repair: [true, true, true],
            effect: Program::test("(%data,%obj){}").into(),
        }
    }
}
impl Session {
    pub fn advance(&mut self, ms: u32, elapsed: f32, scripts: &Scripts) {
        for event in self.events.advance(ms) {
            match event {
                Action::Cloak(on) => self.concealed = on,
                Action::StationSweep => self.sweep = Some(elapsed),
                Action::StationEffect => match scripts.effect_name(false) {
                    Ok(Some(_)) => self.effect = Some(elapsed),
                    Ok(None) => {}
                    Err(e) => eprintln!("Station effect failed: {e}"),
                },
                _ => unreachable!("invalid station event"),
            }
        }
    }
}
fn sync_weapons(combat: &Combat, fields: &mut Fields) {
    fields.put(
        PLAYER,
        "weaponSlotCount",
        Val::Num(combat.weapons.len() as f32),
    );
    fields.put(PLAYER, "inv[]", Val::Num(0.));
    for (i, weapon) in Weapon::ALL.into_iter().enumerate() {
        fields.put(
            PLAYER,
            &format!("weaponSlot[{i}]"),
            combat
                .weapons
                .get(i)
                .map_or(Val::Empty, |w| Val::Text(w.item().into())),
        );
        let item = weapon.item();
        fields.put(
            PLAYER,
            &format!("inv[{item}]"),
            Val::Num(u8::from(combat.carries(weapon)) as f32),
        );
    }
}
pub(super) struct Host<'a> {
    combat: &'a Combat,
    bot: Option<(f32, f32)>,
    disabled: bool,
    messages: Vec<Vec<Val>>,
    motion: Option<super::callback::Host>,
    energy: f32,
    order: Option<Supply>,
    pub(super) session: Session,
    thread: f32,
}
impl<'a> Host<'a> {
    pub(super) fn occupant(combat: &'a Combat, session: &Session, fields: &mut Fields) -> Self {
        for key in ["lastWeapon", "stationRepairing", "client", "inStation"] {
            if let Some(value) = session.fields.get(PLAYER, key) {
                fields.put(PLAYER, key, value.clone());
            }
        }
        sync_weapons(combat, fields);
        Self::new(combat, 0., session.clone())
    }
    fn new(combat: &'a Combat, thread: f32, session: Session) -> Self {
        Self {
            combat,
            bot: None,
            disabled: false,
            messages: Vec::new(),
            motion: None,
            energy: combat.energy,
            order: None,
            session,
            thread,
        }
    }
    fn capacity(&self) -> f32 {
        self.bot
            .map_or_else(|| self.armour().capacity, |(_, cap)| cap)
    }
    fn armour(&self) -> crate::settings::Armour {
        self.order
            .as_ref()
            .map_or(self.combat.settings.tuning.armour, |o| o.armour)
    }
}
impl Native for Host<'_> {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "$weaponslot" => Ok(Val::Num(0.)),
            "stationvehicle" => Ok(Val::Text(key.into())),
            _ => Err(format!("unknown station variable {key}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Val::Object(IMAGE), "item") => Ok(Val::Text(self.combat.status.weapon.item().into())),
            (Val::Object(ARMOUR), "maxenergy") => Ok(Val::Num(self.capacity())),
            _ => Err(format!("unknown station field {obj:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (Some(PLAYER), "getstate", []) => Ok(Text(
                if self.combat.status.health > 0. {
                    "Move"
                } else {
                    "Dead"
                }
                .into(),
            )),
            (Some(STATION), "getgroup", []) => Ok(Object(GROUP)),
            (Some(STATION), "isdisabled", []) => Ok(Num(u8::from(self.disabled).into())),
            (None, "messageclient", [Object(CLIENT), Text(_), ..]) => {
                self.messages.push(args.to_vec());
                Ok(Empty)
            }
            (None, "commandtoclient", [Object(CLIENT), ..]) => Ok(Empty),
            (Some(PLAYER), "getmountedimage", [_]) => Ok(if self.session.mounted.is_some() {
                Object(IMAGE)
            } else {
                Num(0.)
            }),
            (Some(IMAGE), "getname", []) => Ok(Object(IMAGE)),
            (Some(PLAYER), "unmountimage", [_]) => {
                self.session.mounted = None;
                Ok(Empty)
            }
            (Some(PLAYER), "use", [Text(item)]) => {
                self.session.mounted = Weapon::from_item(item).filter(|&w| self.combat.carries(w));
                Ok(Empty)
            }
            (
                Some(PLAYER),
                "getvelocity" | "setvelocity" | "gettransform" | "settransform" | "setmovestate",
                _,
            )
            | (Some(STATION), "gettransform", [])
            | (Some(PLAYER), "schedule", [_, Text(_), _])
                if self.motion.is_some() =>
            {
                self.motion.as_mut().unwrap().call(id, name, args)
            }
            (None, "cancel", [_]) if self.motion.is_some() => {
                self.motion.as_mut().unwrap().call(id, name, args)
            }
            (Some(STATION), "getdatablock", []) => Ok(Object(DATA)),
            (Some(DATA), "getname", []) => Ok(Text(BLOCKS[self.session.kind].into())),
            (Some(STATION), "getobjectmount", []) if self.session.kind == MOBILE => {
                Ok(Object(MOUNT))
            }
            (Some(MOUNT), "playthread", [Num(t), Text(name)])
                if *t == self.thread && name.eq_ignore_ascii_case("activate") =>
            {
                Ok(Empty)
            }
            (Some(MOUNT), "stopthread", [Num(t)]) if *t == self.thread => Ok(Empty),
            (Some(STATION), "getobjectmount", []) => Ok(Num(0.)),
            (Some(STATION), "setthreaddir", [Num(t), Num(1.)]) if *t == self.thread => Ok(Empty),
            (Some(STATION), "playthread", [Num(t), Text(seq)])
                if *t == self.thread && seq.eq_ignore_ascii_case("activate") =>
            {
                self.session.running = true;
                Ok(Empty)
            }
            (Some(STATION), "stopthread", [Num(t)]) if *t == self.thread => {
                self.session.running = false;
                Ok(Empty)
            }
            (Some(STATION), "playaudio", [_, Text(profile)]) => {
                self.session.sound = Some(profile.to_ascii_lowercase());
                Ok(Empty)
            }
            (Some(CLIENT), "isaicontrolled", []) => Ok(Num(self.bot.is_some() as u8 as f32)),
            (None, "buyfavorites" | "buydeployablefavorites", [Object(CLIENT)])
                if self.order.is_none() && self.bot.is_none() =>
            {
                self.order = Some(
                    self.combat
                        .prepare_supply(name == "buydeployablefavorites")?
                        .ok_or("invalid station order")?,
                );
                Ok(Empty)
            }
            (Some(PLAYER), "getdatablock", []) => Ok(Object(ARMOUR)),
            (Some(PLAYER), "getenergylevel", []) => Ok(Num(self.energy)),
            (Some(PLAYER), "setenergylevel", [Num(level)]) if level.is_finite() => {
                self.energy = level.clamp(0., self.capacity());
                Ok(Empty)
            }
            (Some(PLAYER), "getdamagelevel", []) => {
                if let Some((amount, _)) = self.bot {
                    return Ok(Num(amount));
                }
                let health = self
                    .order
                    .as_ref()
                    .map_or(self.combat.status.health, |o| o.health);
                Ok(Num((self.armour().health - health).max(0.)))
            }
            (Some(PLAYER), "getrepairrate", []) => Ok(Num(self.session.repair)),
            (Some(PLAYER), "setrepairrate", [Num(rate)]) if rate.is_finite() && *rate >= 0. => {
                self.session.repair = *rate;
                Ok(Empty)
            }
            (Some(PLAYER), "setcloaked", [on]) => {
                self.session.concealed = on.truth();
                Ok(Empty)
            }
            (Some(PLAYER), "schedule", [Num(ms), Text(method), on])
                if method.eq_ignore_ascii_case("setCloaked") =>
            {
                self.session.events.schedule(*ms, Action::Cloak(on.truth()))
            }
            (Some(STATION), "schedule", [Num(ms), Text(method), Num(t), Text(seq)])
                if method.eq_ignore_ascii_case("playThread")
                    && *t == self.thread
                    && seq.eq_ignore_ascii_case("activate1") =>
            {
                self.session.events.schedule(*ms, Action::StationSweep)
            }
            (Some(STATION), "playthread", [Num(t), Text(seq)])
                if *t == self.thread && seq.eq_ignore_ascii_case("activate1") =>
            {
                self.session.sweep = Some(0.);
                Ok(Empty)
            }
            (Some(DATA), "schedule", [Num(ms), Text(method), Object(STATION)])
                if method.eq_ignore_ascii_case("beginPersonalInvEffect") =>
            {
                self.session.events.schedule(*ms, Action::StationEffect)
            }
            (None, "cancel", [handle]) => self.session.events.cancel(handle),
            _ => Err(format!(
                "unsupported station service call {id:?}.{name} {args:?}"
            )),
        }
    }
}
struct Effect {
    disabled: bool,
    name: Option<String>,
}
impl Native for Effect {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        if key.starts_with(['%', '$']) {
            return Err(format!("unknown effect variable {key}"));
        }
        Ok(Val::Text(key.into()))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(STATION), "isdisabled", []) => Ok(Val::Num(u8::from(self.disabled) as f32)),
            _ => Err(format!("unsupported station effect call {name}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if class != Val::Text("stationfxpersonal".into())
            || fields.get("stationobject") != Some(&Val::Object(STATION))
            || self.name.is_some()
        {
            return Err("invalid personal station effect".into());
        }
        self.name = Some(
            fields
                .get("datablock")
                .ok_or("missing station effect data")?
                .text()?,
        );
        Ok(Val::Object(6))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn station_inventory_refresh_clears_slots_after_removal() {
        let mut combat = Combat::default();
        combat.weapons = vec![Weapon::Grenade, Weapon::Disc];
        let mut fields = Fields::default();
        sync_weapons(&combat, &mut fields);
        assert_eq!(
            fields.get(PLAYER, "weaponSlot[1]"),
            Some(&Val::Text("Disc".into()))
        );
        combat.weapons.clear();
        sync_weapons(&combat, &mut fields);
        for key in ["weaponSlot[0]", "weaponSlot[1]"] {
            assert_eq!(fields.get(PLAYER, key), Some(&Val::Empty));
        }
        assert_eq!(fields.get(PLAYER, "inv[Disc]"), Some(&Val::Num(0.)));
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn station_trigger_selects_denial_priority_text_and_audio() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut combat = Combat::new(Default::default(), settings);
        let scripts = &combat.settings.station.as_ref().unwrap().scripts;
        for field in [false, true] {
            let enter = |team, disabled, count| {
                scripts
                    .start(
                        &combat,
                        Access {
                            field,
                            mobile: None,
                            team,
                            disabled,
                        },
                        Feed { count, own: false },
                        V::default(),
                        V::default(),
                        V::default(),
                    )
                    .unwrap()
            };
            let wrong = enter(2, true, 0.);
            assert!(wrong.service.is_none());
            assert_eq!(wrong.notice.line, "Access Denied -- Wrong team.");
            assert_eq!(
                wrong.notice.sound.as_deref(),
                Some("fx/powered/station_denied.wav")
            );
            let disabled = enter(1, true, 0.);
            assert!(disabled.service.is_none());
            assert_eq!(disabled.notice.line, "Station is disabled.");
            assert_eq!(disabled.notice.sound, None);
            let neutral = enter(0, false, 1.);
            assert!(neutral.service.is_some());
            assert_eq!(neutral.notice, Default::default());
        }
        let terrain = inv.terrain("raindance").unwrap();
        let mut stations = crate::station::Stations::new(
            &terrain,
            &Default::default(),
            combat.settings.station.as_ref(),
        );
        stations.outage = 255;
        let [x, y, z] = terrain.stations[0].position;
        let pad = V(x, y, z);
        for _ in 0..2 {
            stations.tick(pad, V::default(), &mut combat, 0.008);
            assert_eq!(
                stations.visit.notice.take().unwrap().line,
                "Station is not powered."
            );
            assert!(!stations.occupied());
            stations.tick(pad, V::default(), &mut combat, 0.008);
            assert!(stations.visit.notice.is_none());
            stations.tick(V(x, y, z + 10.), V::default(), &mut combat, 0.008);
        }
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn edited_station_callbacks_stage_purchases_and_schedule_independent_effects() {
        let path = std::path::Path::new(crate::INSTALLER);
        let (_, settings) = crate::Inventory::load_game(path).unwrap();
        let mut files = BTreeMap::new();
        crate::Inventory::visit_scripts(path, |file, data| {
            if Definitions::selected(file) {
                files.insert(file.to_owned(), data.to_vec());
            }
        })
        .unwrap();
        let mut combat = Combat::new(Default::default(), settings);
        // Run the original trigger against an edited mode. It can call engine
        // methods, inspect the player and change what the trigger sees next.
        let original = files.get_mut("scripts/defaultgame.cs").unwrap();
        let saved = original.clone();
        let signature = b"DefaultGame::stationOnEnterTrigger";
        let start = original
            .windows(signature.len())
            .position(|s| s.eq_ignore_ascii_case(signature))
            .unwrap();
        let body = start + original[start..].iter().position(|b| *b == b'{').unwrap() + 1;
        original.splice(
            body..body,
            br#"
            if (!%colObj.inStation || !%obj.station.isPowered()) return false;
            if (!(%colObj.client.team & 0x1)) return false;
            %game.visitor=%colObj;
            %obj.station.notDeployed=(%obj.position $= "1 0 0");
            return true;
        "#
            .iter()
            .copied(),
        );
        let mode = Scripts::read(&Definitions::load(&files).unwrap(), true, true, true).unwrap();
        for field in [false, true] {
            let enter = |x| {
                mode.start(
                    &combat,
                    Access::offline(field),
                    Feed {
                        count: 1.,
                        own: false,
                    },
                    V::default(),
                    V::default(),
                    V(x, 0., 0.),
                )
                .unwrap()
            };
            let denied = enter(1.);
            assert!(denied.service.is_none());
            assert_eq!(denied.notice.line, "Station is not deployed.");
            let accepted = enter(0.);
            assert_eq!(accepted.notice, Default::default());
            let (session, _) = accepted.service.unwrap();
            assert_eq!(
                session.fields.get(GAME, "visitor"),
                Some(&Val::Object(PLAYER))
            );
        }
        files.insert("scripts/defaultgame.cs".into(), saved);
        // The deployed trigger receives the selfPower field from power.cs.
        let open = |files: &BTreeMap<String, Vec<u8>>| {
            let defs = Definitions::load(files).unwrap();
            let trigger = crate::station::trigger::Opening::load(&defs, BLOCKS[1])
                .unwrap()
                .run(V::default(), V(0., 1., 0.))
                .unwrap();
            let scripts = Scripts::read(&defs, true, true, true).unwrap();
            scripts
                .start(
                    &combat,
                    Access::offline(true),
                    Feed {
                        count: 0.,
                        own: trigger.self_power,
                    },
                    V::default(),
                    V::default(),
                    V::default(),
                )
                .unwrap()
                .service
                .is_some()
        };
        assert!(open(&files));
        let path = "scripts/power.cs";
        let original = files[path].clone();
        let edited = String::from_utf8(original.clone())
            .unwrap()
            .replace("%this.selfPower = true;", "%this.selfPower = false;");
        files.insert(path.into(), edited.into_bytes());
        assert!(!open(&files));
        files.insert(path.into(), original);
        let source = String::from_utf8(files["scripts/station.cs"].clone()).unwrap();
        let point = V(1.2, 0., 0.);
        let fixed = |files: &BTreeMap<String, Vec<u8>>| {
            crate::station::trigger::Trigger::fixed(&Definitions::load(files).unwrap()).unwrap()
        };
        assert!(!fixed(&files).overlaps(point, 0.));
        files.insert(
            "scripts/station.cs".into(),
            source
                .replace("-0.75 0.75 0.1 1.5", "-1.25 0.75 0.1 2.5")
                .into_bytes(),
        );
        assert!(fixed(&files).overlaps(point, 0.));
        let mut altered_files = files.clone();
        let inventory = String::from_utf8(files["scripts/inventory.cs"].clone())
            .unwrap()
            .replace(
                "%this.use( %this.weaponSlot[%data] );",
                "%this.use( %this.weaponSlot[1] );",
            );
        altered_files.insert("scripts/inventory.cs".into(), inventory.into_bytes());
        let altered = Definitions::load(&altered_files).unwrap();
        let alternate = Scripts::read(&altered, true, true, true).unwrap();
        let mut load = |text: String| {
            files.insert("scripts/station.cs".into(), text.into_bytes());
            Scripts::read(&Definitions::load(&files).unwrap(), true, true, true).unwrap()
        };
        let edited = source
            .replace("%energy / %max));", "%energy / %max) - 3);")
            .replace("%oldRate + 0.00625", "%oldRate + (0.01 * 2)")
            .replace(
                r#"schedule(500, "setCloaked""#,
                r#"schedule(80, "setCloaked""#,
            )
            .replace(
                r#"schedule(500,"playThread""#,
                r#"schedule(100 + 20,"playThread""#,
            )
            .replace(
                r#"schedule( 500, "beginPersonalInvEffect""#,
                r#"schedule( 160, "beginPersonalInvEffect""#,
            );
        let code = load(edited.clone());
        assert!(code.effect_name(true).unwrap().is_none());

        // A non-first weapon distinguishes restoring lastWeapon from the slot-zero fallback.
        combat.status.weapon = Weapon::Chain;
        assert!(combat.carries(Weapon::Chain));
        let unpowered = |scripts: &Scripts| {
            scripts
                .start(
                    &combat,
                    Access::offline(false),
                    Feed::default(),
                    V::default(),
                    V::default(),
                    V::default(),
                )
                .unwrap()
                .service
        };
        assert!(unpowered(&code).is_none());
        let custom = load(edited.replace("Station is not powered.", "Backup offline."));
        let entry = custom
            .start(
                &combat,
                Access::offline(false),
                Feed::default(),
                V::default(),
                V::default(),
                V::default(),
            )
            .unwrap();
        assert_eq!(entry.notice.line, "Backup offline.");
        let bypass = load(edited.replace("!%obj.mainObj.isPowered()", "false"));
        let (entered, _) = unpowered(&bypass).unwrap();
        assert!(entered.mounted.is_none());
        assert_eq!(
            bypass.leave(&combat, entered).unwrap(),
            Some(combat.status.weapon)
        );
        let (entered, _) = unpowered(&bypass).unwrap();
        let original = std::mem::replace(&mut combat.weapons, vec![Weapon::Grenade, Weapon::Disc]);
        assert_eq!(
            bypass.leave(&combat, entered).unwrap(),
            Some(Weapon::Grenade)
        );
        combat.unarmed = true;
        for (weapons, expected) in [
            (vec![], None),
            (vec![Weapon::Targeter], None),
            (vec![Weapon::Disc], Some(Weapon::Disc)),
        ] {
            combat.weapons = weapons;
            let (session, _) = bypass
                .start(
                    &combat,
                    Access::offline(false),
                    Feed::default(),
                    V::default(),
                    V::default(),
                    V::default(),
                )
                .unwrap()
                .service
                .unwrap();
            assert_eq!(bypass.leave(&combat, session).unwrap(), expected);
        }
        combat.weapons = vec![Weapon::Disc, Weapon::Chain];
        let (session, _) = bypass
            .start(
                &combat,
                Access::offline(false),
                Feed::default(),
                V::default(),
                V::default(),
                V::default(),
            )
            .unwrap()
            .service
            .unwrap();
        assert_eq!(
            alternate.leave(&combat, session).unwrap(),
            Some(Weapon::Chain)
        );
        combat.unarmed = false;
        combat.weapons = original;
        combat.status.weapon = Weapon::Disc;
        combat.queued_loadout = 8;
        combat.queued_repair = false;
        combat.energy = 31.75;
        combat.status.health = 0.33;
        let old_max = combat.settings.tuning.armour.capacity;
        let mut session = code
            .start(
                &combat,
                Access::offline(false),
                Feed {
                    count: 1.,
                    own: false,
                },
                V::default(),
                V::default(),
                V::default(),
            )
            .unwrap()
            .service
            .unwrap()
            .0;
        assert!(session.sound.is_some() && session.running);
        session = code.activate(&mut combat, session).unwrap();
        assert_eq!(combat.active_loadout, 8);
        assert_eq!(
            combat.energy,
            (combat.settings.tuning.armour.capacity * 31.75 / old_max).floor() - 3.
        );
        assert_eq!(session.repair, 0.02);
        assert!(session.concealed);
        session.advance(80, 0.08, &code);
        assert!(!session.concealed);
        assert!(session.sweep.is_none());
        session.advance(40, 0.12, &code);
        assert_eq!(session.sweep, Some(0.12));
        assert!(session.effect.is_none());
        session.advance(40, 0.16, &code);
        assert_eq!(session.effect, Some(0.16));
        code.leave(&combat, session).unwrap();
        let broken = load(edited.replace(
            "buyFavorites(%player.client);",
            "buyFavorites(%player.client); missingAfterPurchase();",
        ));
        combat.queued_loadout = 2;
        let before = (
            combat.active_loadout,
            combat.status.health,
            combat.energy,
            combat.ammo,
        );
        let session = broken
            .start(
                &combat,
                Access::offline(false),
                Feed {
                    count: 1.,
                    own: false,
                },
                V::default(),
                V::default(),
                V::default(),
            )
            .unwrap()
            .service
            .unwrap()
            .0;
        let error = broken.activate(&mut combat, session).err().unwrap();
        assert!(
            error.to_lowercase().contains("missingafterpurchase"),
            "{error}"
        );
        assert_eq!(
            (
                combat.active_loadout,
                combat.status.health,
                combat.energy,
                combat.ammo
            ),
            before
        );
    }
}
