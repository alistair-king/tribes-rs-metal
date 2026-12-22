//! Offline client death. Run the default game callback in a staged scene.
//! Publish HUD state, camera, action thread and the respawn queue together.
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
    animation: Fields,
    ready: Program,
    trigger: Program,
}
#[derive(Default)]
struct Host {
    score: Option<(f32, u32)>,
    delete_charge: bool,
    now: u32,
    spawn: bool,
    orbit: Option<f32>,
    action: Option<String>,
    events: Events,
    commands: Vec<(String, Vec<Val>)>,
    messages: Vec<Vec<Val>>,
}
pub(super) struct Pending {
    score: Option<(f32, Option<usize>)>,
    spawn: bool,
    orbit: Option<f32>,
    action: Option<String>,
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
            (Some(PLAYER), "setactionthread", [Text(seq)]) => {
                self.action = Some(seq.to_ascii_lowercase())
            }
            (Some(CAMERA), "setorbitmode", [Object(PLAYER), _, lo, hi, distance]) => {
                let (lo, hi) = (lo.number()?, hi.number()?);
                if !(0.0..=hi).contains(&lo) || hi > 1000. {
                    return Err("invalid camera orbit".into());
                }
                self.orbit = Some(distance.number()?.clamp(lo, hi));
            }
            // The game mode owns world drops, broadcasts and AI.
            (Some(PLAYER), "getmountedimage", [_]) => return Ok(Num(0.)),
            (Some(PLAYER), "gettransform", []) => return Ok(Empty),
            (Some(PLAYER), "setrepairrate" | "setimagetrigger", _)
            | (Some(CAMERA), "settransform", _)
            | (Some(CLIENT), "setcontrolobject", _)
            | (Some(GAME), "displaydeathmessages", _)
            | (
                None,
                "playdeathcry"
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
        let mut animation = Fields::default();
        for (key, value) in &defs.globals {
            if key.starts_with("$playerdeathanim::") || key.starts_with("$damagetype::") {
                if let crate::script::Value::Number(n) = value {
                    animation.global(key, Val::Num(*n as f32));
                }
            }
        }
        Ok(Self {
            animation,
            killed: Program::objects_with_deferred(
                defs,
                "DefaultGame::onClientKilled",
                &[("", CLIENT, "GameConnection")],
                &[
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
        fields.import_globals(&self.animation, "$");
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
                Text(c.damage_location(hit.point)),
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
            action: host.action,
            orbit: host.orbit,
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
    // Express the contact in the standing player box. A contact at the
    // centre has no incoming quadrant, so leave it unset for the script.
    fn damage_location(&self, point: crate::collision::V) -> String {
        let Some((feet, aim)) = self.hit_frame else {
            return String::new();
        };
        let delta = point - feet;
        let profile = &self.settings.damage.profiles[self.player_profile];
        let height = delta.2 / self.player_size().2;
        let vertical = if height >= profile.head {
            "head"
        } else if height >= profile.torso {
            "torso"
        } else {
            "legs"
        };
        let front = delta.0 * aim.0 + delta.1 * aim.1;
        let right = delta.0 * aim.1 - delta.1 * aim.0;
        if front.abs() + right.abs() < 0.0001 {
            return vertical.into();
        }
        let depth = if front >= 0. { "front" } else { "back" };
        let side = if right >= 0. { "right" } else { "left" };
        format!("{vertical} {depth}_{side}")
    }
    pub(crate) fn death_view(&self) -> Option<(&str, f32, f32)> {
        let wait = self.death.as_ref()?;
        Some((
            wait.action.as_deref()?,
            wait.orbit?,
            wait.events.now_ms() as f32 / 1000.,
        ))
    }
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

#[test]
#[ignore = "local installer"]
fn death_action_selection() {
    use crate::collision::V;
    let (_, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    for (kind, point, expected) in [
        ("disc", V(-0.1, 0.1, 0.98), "death9"),
        ("disc", V(-0.1, -0.1, 0.98), "death10"),
        ("disc", V(0.1, 0.1, 0.6), "death5"),
        ("disc", V(-0.1, 0.1, 0.1), "death6"),
        ("mortar", V(0.1, 0.1, 0.6), "death11"),
        ("mortar", V(0.1, -0.1, 0.6), "death8"),
    ] {
        let mut c = Combat::new(Default::default(), settings.clone());
        c.hit_frame = Some((V::default(), V(0., 1., 0.)));
        let label = format!("$DamageType::{kind}");
        let damage = c
            .settings
            .equipment
            .as_ref()
            .unwrap()
            .death
            .animation
            .global_value(&label)
            .unwrap()
            .number()
            .unwrap();
        let point = V(point.0, point.1, point.2 * c.player_size().2);
        c.client_killed(
            damage,
            Hit {
                point,
                owner: None,
                slot: 0,
                amount: 1.,
                momentum: V::default(),
            },
        );
        assert_eq!(c.death_view().unwrap().0, expected, "{kind} {point:?}");
    }
}
