//! Offline client death. Run the default game callback in a staged scene.
//! Only the local HUD and respawn queue are published by this adapter.
use super::{Combat, Hit};
use crate::script::{
    events::{Action, Events},
    runtime::{Fields, Native, Program, Val},
    Definitions,
};
const GAME: u32 = 1;
const CLIENT: u32 = 2;
const PLAYER: u32 = 3;
const CAMERA: u32 = 4;
const OTHER: u32 = 5;
const OBSERVER: u32 = 6;
const CHARGE: u32 = 7;

#[derive(Debug)]
pub(crate) struct Scripts {
    killed: Program,
    ready: Program,
    trigger: Program,
}
#[derive(Default)]
struct Host {
    score: Option<(f32, u32)>,
    delete_charge: bool,
    now: u32,
    spawn: bool,
    events: Events,
    commands: Vec<(String, Vec<Val>)>,
    messages: Vec<Vec<Val>>,
}
pub(super) struct Pending {
    score: Option<(f32, Option<usize>)>,
    spawn: bool,
    fields: Fields,
    events: Events,
}
impl Native for Host {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "itemdataname" | "ammodataname" | "slot" => Ok(Val::Text(key.into())),
            _ => Err(format!("unbound death symbol {key}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (
                Val::Object(PLAYER),
                "holdingflag" | "recloak" | "thrownchargeid" | "lastvehicle" | "station"
                | "deploycheckthread",
            )
            | (
                Val::Object(CLIENT),
                "respawntimer" | "outofbounds" | "controlai" | "name" | "target",
            ) => Ok(Val::Empty),
            _ => Err(format!("unknown death field {obj:?}.{key}")),
        }
    }
    fn call_method(
        &mut self,
        id: u32,
        name: &str,
        args: &[Val],
        fields: &mut Fields,
    ) -> Result<Val, String> {
        if let (GAME, "spawnplayer", [Val::Object(CLIENT), _]) = (id, name, args) {
            // The offline spawn bridge commits a fresh body after the callback returns.
            self.spawn = true;
            fields.put(CLIENT, "player", Val::Object(PLAYER));
            return Ok(Val::Empty);
        }
        self.call(Some(id), name, args)
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (Some(CHARGE), "delete", []) => self.delete_charge = true,
            (Some(CAMERA), "getcontrollingclient", []) => return Ok(Object(CLIENT)),
            (Some(CAMERA), "setflymode", []) => {}
            (Some(GAME), "schedule", [Num(ms), Text(method), Object(CLIENT), rest @ ..]) => {
                let action = match method.to_ascii_lowercase().as_str() {
                    "clearwaitrespawn" if rest.is_empty() => Action::ClearWaitRespawn,
                    "forceobserver" if rest.len() == 1 => Action::ForceObserver,
                    _ => return Err(format!("unsupported death timer {method}")),
                };
                return self.events.schedule(*ms, action);
            }
            (None, "cancel", [handle]) => return self.events.cancel(handle),
            (None, "getsimtime", []) => return Ok(Num(self.now as f32)),
            (None, "commandtoclient", [Object(CLIENT), Text(cmd), rest @ ..]) => self
                .commands
                .push((cmd.to_ascii_lowercase(), rest.to_vec())),
            (None, "messageclient", [Object(CLIENT), ..]) => self.messages.push(args.to_vec()),
            (None, "isobject", [v]) => return Ok(Num(u8::from(matches!(v, Object(_))).into())),
            (Some(CLIENT | OTHER), "isaicontrolled", []) | (Some(PLAYER), "ismounted", []) => {
                return Ok(Num(0.))
            }
            (Some(GAME), "updatekillscores", [Object(CLIENT), Object(killer), kind, _]) => {
                self.score = Some((kind.number()?, *killer))
            }
            // World drops, camera orbits and AI have no local receivers.
            (Some(PLAYER), "getmountedimage", [_]) => return Ok(Num(0.)),
            (Some(PLAYER), "gettransform", []) => return Ok(Empty),
            (Some(PLAYER), "setrepairrate" | "setimagetrigger", _)
            | (Some(CAMERA), "settransform" | "setorbitmode", _)
            | (Some(CLIENT), "setcontrolobject", _)
            | (Some(GAME), "displaydeathmessages", _)
            | (
                None,
                "playdeathanimation"
                | "playdeathcry"
                | "settargetdatablock"
                | "settargetsensordata"
                | "deactivatedeploysensor"
                | "servercmdresetcontrolobject"
                | "aireleasehumancontrol"
                | "aicorpseadded",
                _,
            ) => {}
            _ => return Err(format!("unsupported death call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
impl Scripts {
    pub fn read(defs: &Definitions) -> Result<Self, String> {
        Ok(Self {
            killed: Program::objects_with_deferred(
                defs,
                "DefaultGame::onClientKilled",
                &[("", CLIENT, "GameConnection")],
                &[
                    "playdeathanimation",
                    "playdeathcry",
                    "deactivatedeploysensor",
                    "servercmdresetcontrolobject",
                ],
            )?,
            ready: Program::load(defs, "DefaultGame::clearWaitRespawn")?,
            trigger: Program::objects(
                defs,
                "Observer::onTrigger",
                &[("Game", GAME, "DefaultGame")],
            )?,
        })
    }
    fn start(&self, c: &mut Combat, kind: f32, hit: Hit) -> Result<Pending, String> {
        use Val::*;
        let scripts = c.settings.equipment.as_ref().ok_or("missing client HUD")?;
        let mut fields = scripts.weapons.hand.globals();
        fields.put(CLIENT, "suicideRespawnTime", Num(0.));
        fields.put(CLIENT, "player", Object(PLAYER));
        fields.put(CLIENT, "camera", Object(CAMERA));
        fields.put(PLAYER, "client", Object(CLIENT));
        fields.put(PLAYER, "position", Vector(hit.point));
        if c.charge
            .as_ref()
            .is_some_and(|charge| charge.armed().is_some())
        {
            fields.put(PLAYER, "thrownChargeId", Object(CHARGE));
            fields.put(CHARGE, "kaboom", Num(0.));
        }
        fields.put(PLAYER, "inStation", Num(u8::from(c.in_station).into()));
        fields.put(OTHER, "player", Empty);
        let killer = if hit.owner.is_none() { CLIENT } else { OTHER };
        let mut host = Host {
            now: c.time_ms,
            ..Default::default()
        };
        self.killed.run(
            &mut host,
            &mut fields,
            &[
                Object(GAME),
                Object(CLIENT),
                Object(killer),
                Num(kind),
                Empty,
                Empty,
            ],
        )?;
        if host.events.next() != Some(Action::ClearWaitRespawn) {
            return Err("expected a respawn release before observer timeout".into());
        }
        let mut weapons = c.weapon_hud.clone();
        let mut visibility = c.visibility.clone();
        let mut inventory = c.inventory_panel;
        let mut icon = c.pack_icon;
        for (name, args) in &host.commands {
            match name.as_str() {
                "sethudmode" => {
                    visibility = scripts
                        .display
                        .enter(&args.first().ok_or("missing HUD mode")?.text()?)?
                }
                "setstationkeys" => {}
                "setinventoryhudclearall" | "setinventoryhuditem" | "setinventoryhudamount" => {}
                _ => scripts.weapons.dispatch(name, args, &mut weapons)?,
            }
        }
        scripts.weapons.hand.death_commands(
            &host.commands,
            &mut inventory,
            &mut visibility,
            &mut icon,
        )?;
        c.close_inventory = scripts.death_messages(
            &host.messages,
            c.visibility.menu_open(),
            &mut visibility,
            &mut icon,
        )?;
        if host.delete_charge {
            c.charge = None;
        }
        c.visibility = visibility;
        c.inventory_panel = inventory;
        c.weapon_hud = weapons;
        c.pack_icon = icon;
        Ok(Pending {
            score: host
                .score
                .map(|(kind, killer)| (kind, if killer == CLIENT { None } else { hit.owner })),
            spawn: false,
            fields,
            events: host.events,
        })
    }
}
impl Combat {
    pub(crate) fn death_score(&self) -> Option<(f32, Option<usize>)> {
        self.death.as_ref()?.score
    }
    pub(super) fn client_killed(&mut self, kind: f32, hit: Hit) {
        // Retain the prototype delay for isolated fixtures and failed callbacks.
        self.status.respawn = 2.5;
        if let Some(scripts) = self.settings.equipment.clone() {
            match scripts.death.start(self, kind, hit) {
                Ok(pending) => {
                    self.status.respawn =
                        pending.events.remaining().unwrap_or_default() as f32 / 1000.;
                    self.death = Some(pending);
                }
                Err(e) => eprintln!("client death: {e}"),
            }
        }
    }
    pub fn observer_trigger(&mut self, trigger: u8, down: bool) -> Result<(), String> {
        use Val::*;
        let Some(wait) = &mut self.death else {
            return Ok(());
        };
        if wait.spawn {
            return Ok(());
        }
        let scripts = self
            .settings
            .equipment
            .as_ref()
            .ok_or("missing observer scripts")?;
        let mut fields = wait.fields.clone();
        let mut host = Host {
            now: self.time_ms,
            ..Default::default()
        };
        scripts.death.trigger.run(
            &mut host,
            &mut fields,
            &[
                Object(OBSERVER),
                Object(CAMERA),
                Num(trigger.into()),
                Num(u8::from(down).into()),
            ],
        )?;
        for (command, args) in host.commands {
            if command != "sethudmode" {
                return Err(format!("unsupported observer command {command}"));
            }
            self.visibility = scripts
                .display
                .enter(&args.first().ok_or("missing observer HUD mode")?.text()?)?;
        }
        wait.fields = fields;
        wait.spawn = host.spawn;
        Ok(())
    }
    pub fn advance_death(&mut self, elapsed: u32) -> bool {
        let Some(wait) = &mut self.death else {
            self.status.respawn -= elapsed as f32 / 1000.;
            return self.status.respawn <= 0.;
        };
        if wait.spawn {
            return true;
        }
        let due = wait
            .events
            .advance(elapsed)
            .any(|a| a == Action::ClearWaitRespawn);
        if due {
            let scripts = self
                .settings
                .equipment
                .as_ref()
                .expect("pending client death");
            if let Err(e) = scripts.death.ready.run(
                &mut Host::default(),
                &mut wait.fields,
                &[Val::Object(GAME), Val::Object(CLIENT)],
            ) {
                eprintln!("clearWaitRespawn: {e}");
            }
        }
        // The later observer timeout is separate from the respawn countdown.
        self.status.respawn = if wait.events.next() == Some(Action::ClearWaitRespawn) {
            wait.events.remaining().unwrap_or_default() as f32 / 1000.
        } else {
            0.
        };
        false
    }
}
