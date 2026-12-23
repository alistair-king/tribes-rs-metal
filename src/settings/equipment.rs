//! Offline pack, deployment and HUD bindings. Each invocation stages its
//! object fields and native requests before simulation state is changed.
use super::{Definitions, SensorKind};
use crate::combat::WeaponTable;
mod display;
pub(crate) use display::Visibility;
pub(crate) mod font;
pub use font::CounterFont;
mod icons;
pub use icons::BackpackPanel;
mod messages;
mod placement;
mod weapons;
use crate::script::events::{Action, Events, Recloak};
use crate::{
    collision::V,
    script::runtime::{Fields, Native, Program, Val},
};
pub(crate) use messages::Notice;
pub(crate) use placement::{Preview, Scene};
use std::collections::BTreeMap;
pub use weapons::WeaponPanel;
pub(crate) use weapons::{WeaponEvent, WeaponHud};

const DATA: u32 = 1;
const PLAYER: u32 = 2;
const CLIENT: u32 = 3;
const PACK: u32 = 4;
const ARMOUR: u32 = 5;
const DEPLOYED: u32 = 6;
const SHAPE: u32 = 7;
const GROUP: u32 = 8;
const ITEMS: [&str; 2] = ["MotionSensorDeployable", "PulseSensorDeployable"];

#[derive(Default, Clone)]
pub(crate) struct PackOutput {
    pub messages: Vec<Vec<Val>>,
    pub commands: Vec<String>,
}
impl PackOutput {
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty() && self.commands.is_empty()
    }
}

#[derive(Debug)]
pub(crate) struct Scripts {
    pub gui_height: f32,
    sensors: [Sensor; 2],
    #[cfg(test)]
    quota: Program,
    #[cfg(test)]
    slope: Program,
    station: Deployment,
    turrets: [Deployment; 2],
    feedback: messages::Feedback,
    pub font: font::Font,
    pub display: display::Display,
    pub death: crate::combat::death::Scripts,
    pub indicator: placement::Indicator,
    slot: f32,

    counter: Program,
    send_counter: Program,
    pub(crate) icons: icons::Icons,
    pub weapons: weapons::Weapons,
}
#[derive(Debug)]
struct Sensor {
    inventory: Program,
    destroy: Program,
    deploy: Deployment,
}
#[derive(Debug)]
struct Deployment {
    activate: Program,
    validate: Program,
    limit: f32,
    missing: f32,
    item: String,
    class: String,
    recharge: f32,
    placement: [f32; 3],
}
impl Deployment {
    fn read(defs: &Definitions, image: &str) -> Result<Self, String> {
        let data = super::Data(defs, image);
        let model = if image.eq_ignore_ascii_case("TurretIndoorDeployableImage") {
            "TurretDeployedFloorIndoor"
        } else {
            data.symbol("deployed")?
        };
        let recharge = match defs.survey.optional_field(model, "rechargeRate")? {
            Some(super::Value::Number(rate)) if rate.is_finite() && *rate >= 0. => *rate as f32,
            None => 0.,
            _ => return Err(format!("invalid recharge rate for {model}")),
        };
        let reason = |key: &str| match defs.globals.get(&format!("$notdeployablereason::{key}")) {
            Some(super::Value::Number(n)) => Ok(*n as f32),
            _ => Err(format!("missing reason {key}")),
        };
        Ok(Self {
            activate: Program::datablock(defs, DATA, image, "onActivate")?,
            validate: Program::datablock(defs, DATA, image, "testInvalidDeployConditions")?,
            limit: reason("maxdeployed")?,
            missing: reason("nosurfacefound")?,

            item: data.symbol("item")?.into(),
            class: super::Data(defs, model).symbol("className")?.into(),
            placement: [
                data.positive("maxDeployDis")?,
                data.positive("minDeployDis")?,
                data.number("maxDepSlope", 0., 360.)? as f32,
            ],
            recharge,
        })
    }
}
#[derive(Default)]
struct Host {
    output: PackOutput,
    slot: f32,
    enabled: bool,
    trigger: bool,
    passive: bool,
    state: String,
    profile: Option<String>,
    text: Option<u32>,
    counter_value: Option<Val>,
    visible: bool,
    item: String,
    yaw: f32,
    events: Events,
    count: u32,
    created: bool,
    added: bool,
    started: bool,
    removed: bool,
    transform: Option<String>,
}
fn pack_fields(armour: usize) -> Fields {
    let mut fields = Fields::default();
    fields.put(PLAYER, "client", Val::Object(CLIENT));
    fields.put(
        CLIENT,
        "armor",
        Val::Text(["Light", "Medium", "Heavy"][armour].into()),
    );
    fields.put(CLIENT, "target", Val::Num(1.));
    fields.put(PLAYER, "reCloak", Val::Empty);
    fields
}
// Resolve the active sensor profile before a player exists.
fn probe_image(defs: &Definitions, code: &Program, on: bool) -> Result<Host, String> {
    let mut host = Host {
        slot: super::pack::backpack_slot(defs)?,
        enabled: !on,
        trigger: on,
        state: if on { "activate" } else { "deactivate" }.into(),
        ..Default::default()
    };
    image_callback(code, &mut host, &mut pack_fields(0))?;
    Ok(host)
}
// The image trigger remains down during a temporary reveal. Only a script
// entry can change the visible effect or cancel a pending recloak.
pub(crate) struct Session {
    pub output: PackOutput,
    config: std::sync::Arc<super::pack::Active>,
    cursor: crate::image_state::Cursor,
    trigger: bool,
    fields: Fields,
    passive: bool,
}
fn image_callback(code: &Program, host: &mut Host, fields: &mut Fields) -> Result<(), String> {
    let slot = host.slot;
    code.run(
        host,
        fields,
        &[Val::Object(DATA), Val::Object(PLAYER), Val::Num(slot)],
    )?;
    Ok(())
}
impl Session {
    pub fn mount(
        config: &std::sync::Arc<super::pack::Active>,
        armour: usize,
    ) -> Result<Self, String> {
        let mut fields = pack_fields(armour);
        let mut host = Host {
            slot: config.slot,
            ..Default::default()
        };
        if let Some(program) = &config.mount {
            image_callback(program, &mut host, &mut fields)?;
        }
        Ok(Self {
            output: host.output,
            config: config.clone(),
            cursor: config.graph.start(false),
            trigger: host.trigger,
            fields,
            passive: host.passive,
        })
    }
    pub fn trigger(&self) -> bool {
        self.trigger
    }
    pub fn unmount(mut self) -> Result<PackOutput, String> {
        let mut host = Host {
            slot: self.config.slot,
            trigger: self.trigger,
            passive: self.passive,
            ..Default::default()
        };
        image_callback(&self.config.unmount, &mut host, &mut self.fields)?;
        Ok(host.output)
    }
    pub fn advance(
        &mut self,
        dt: f32,
        down: bool,
        energy: &mut f32,
        enabled: bool,
        pending: &mut Recloak,
    ) -> Result<Option<bool>, String> {
        let mut cursor = self.cursor;
        let mut host = Host {
            slot: self.config.slot,
            trigger: down,
            enabled,
            passive: self.passive,
            ..Default::default()
        };
        // Stage variables and the scheduler only on state entry.
        let mut staged = None;
        let remaining = self.config.graph.advance_energy(
            &mut cursor,
            dt,
            *energy,
            self.config.minimum,
            down,
            |slot| {
                let fields = staged.get_or_insert_with(|| {
                    host.events = pending.events.clone();
                    let mut fields = self.fields.clone();
                    fields.put(
                        PLAYER,
                        "reCloak",
                        pending.handle.clone().unwrap_or(Val::Empty),
                    );
                    fields
                });
                let (state, program) = &self.config.callbacks[&slot];
                host.state = state.clone();
                image_callback(program, &mut host, fields)?;
                Ok(host.trigger)
            },
        )?;
        self.cursor = cursor;
        self.trigger = host.trigger;
        self.passive = host.passive;
        *energy = remaining;
        if let Some(fields) = staged {
            self.output = host.output;
            pending.events = host.events;
            pending.handle = fields.get(PLAYER, "reCloak").filter(|v| v.truth()).cloned();
            self.fields = fields;
            Ok(Some(host.enabled))
        } else {
            Ok(None)
        }
    }
}

pub(super) fn jammer_profile(defs: &Definitions) -> Result<String, String> {
    probe_image(
        defs,
        &Program::load(defs, "SensorJammerPackImage::onActivate")?,
        true,
    )?
    .profile
    .ok_or("missing jammer sensor profile".into())
}
fn destroy(code: &Program, count: u32, team: u8) -> Result<Events, String> {
    let mut fields = Fields::default();
    fields.put(SHAPE, "team", Val::Num(team.into()));
    let mut host = Host {
        count,
        ..Default::default()
    };
    code.run(
        &mut host,
        &mut fields,
        &[
            Val::Object(DEPLOYED),
            Val::Object(SHAPE),
            Val::Text("Enabled".into()),
        ],
    )?;
    if host.events.next() != Some(Action::Delete) {
        return Err("missing sensor deletion request".into());
    }
    Ok(host.events)
}
pub(super) fn deletion_delay(defs: &Definitions, name: &str) -> Result<u32, String> {
    destroy(
        &Program::datablock(defs, DEPLOYED, name, "onDestroyed")?,
        1,
        1,
    )?
    .remaining()
    .ok_or("missing sensor deadline".into())
}
// Direct scalar properties preceding any child controls in a serialized GUI object.
pub(crate) fn gui_fields<'a>(
    tokens: &'a [&'a str],
    class: &str,
    name: &'a str,
) -> Result<impl Fn(&str) -> Result<&'a str, String> + 'a, String> {
    let header = if name.is_empty() { 5 } else { 6 };
    let start = tokens
        .windows(header)
        .position(|w| {
            w[..3] == ["new", class, "("]
                && w[header - 2..] == [")", "{"]
                && (name.is_empty() || w[3].trim_matches('"') == name)
        })
        .ok_or_else(|| format!("missing {class}({name})"))?
        + header;
    let body = &tokens[start..];
    let fields = &body[..body
        .iter()
        .position(|t| matches!(*t, "}" | "new"))
        .ok_or_else(|| format!("unterminated {name}"))?];
    Ok(move |key: &str| {
        fields
            .windows(4)
            .find(|w| w[0] == key && w[1] == "=" && w[3] == ";")
            .map(|w| w[2].trim_matches('"'))
            .ok_or_else(|| format!("missing {name}.{key}"))
    })
}
impl Scripts {
    pub fn read(
        defs: &Definitions,
        inv: &crate::Inventory,
        messages: &Definitions,
        graphs: &WeaponTable<crate::image_state::Graph>,
    ) -> Result<Self, String> {
        let source = inv
            .asset("gui/playgui.gui")
            .map_err(|e| e.to_string())?
            .iter()
            .copied()
            .map(char::from)
            .collect::<String>();
        let gui = crate::script::lex(&source)?;
        let weapons = weapons::Weapons::read(defs, messages, graphs, &gui)?;
        let icons = icons::Icons::read(defs, &gui)?;
        let sensor = |item: &str, name: &str| -> Result<Sensor, String> {
            Ok(Sensor {
                deploy: Deployment::read(defs, &format!("{item}Image"))?,
                inventory: Program::load(defs, &format!("{item}::onInventory"))?,
                destroy: Program::datablock(defs, DEPLOYED, name, "onDestroyed")?,
            })
        };
        let extent = gui_fields(&gui, "GameTSCtrl", "PlayGui")?("extent")?;
        let [_, gui_height] =
            crate::interior::vector(extent).map_err(|_| "invalid PlayGui extent")?;
        if !(1. ..=16384.).contains(&gui_height) {
            return Err("invalid PlayGui height".into());
        }
        Ok(Self {
            gui_height,
            icons,
            weapons,
            feedback: messages::Feedback::read(messages, inv)?,
            font: font::Font::read(inv, &gui)?,
            display: display::Display::read(defs)?,
            death: crate::combat::death::Scripts::read(defs)?,
            indicator: placement::Indicator::read(&gui)?,
            slot: super::pack::backpack_slot(defs)?,
            sensors: [
                sensor(ITEMS[0], "DeployedMotionSensor")?,
                sensor(ITEMS[1], "DeployedPulseSensor")?,
            ],
            #[cfg(test)]
            quota: Program::load(defs, "ShapeBaseImageData::testMaxDeployed")?,
            turrets: [
                Deployment::read(defs, "TurretOutdoorDeployableImage")?,
                Deployment::read(defs, "TurretIndoorDeployableImage")?,
            ],
            station: Deployment::read(defs, "InventoryDeployableImage")?,
            #[cfg(test)]
            slope: Program::load(defs, "ShapeBaseImageData::testSlopeTooGreat")?,
            send_counter: Program::load(defs, "GameConnection::updateSensorPackText")?,
            counter: Program::load(defs, "clientCmdUpdatePackText")?,
        })
    }
    pub fn display(&self, n: u32) -> Result<u32, String> {
        let mut host = Host::default();
        self.send_counter.run(
            &mut host,
            &mut Fields::default(),
            &[Val::Object(CLIENT), Val::Num(n as f32)],
        )?;
        let Some(value) = host.counter_value.take() else {
            return Ok(0);
        };
        self.counter
            .forward(&mut host, &mut Fields::default(), &[value])?;
        Ok(if host.visible {
            host.text.ok_or("missing sensor text")?
        } else {
            0
        })
    }
    pub fn deleted(&self, kind: usize, count: u32, team: u8) -> Result<Events, String> {
        destroy(&self.sensors[kind].destroy, count, team)
    }
    pub fn equip(&self, kind: SensorKind, n: u32) -> Result<u32, String> {
        let k = kind as usize;
        let sensor = &self.sensors[k];
        let mut host = Host {
            item: ITEMS[k].into(),
            ..Default::default()
        };
        let mut fields = Fields::default();
        fields.put(DATA, "maxSensors", Val::Num(n as f32));
        fields.put(DATA, "image", Val::Object(DATA));
        fields.put(PLAYER, "deploySensors", Val::Num(n as f32));
        fields.put(PLAYER, "client", Val::Object(CLIENT));
        fields.put(PLAYER, "thrownChargeId", Val::Num(0.));
        fields.put(ARMOUR, "className", Val::Text("Armor".into()));
        sensor.inventory.run(
            &mut host,
            &mut fields,
            &[Val::Object(DATA), Val::Object(PLAYER), Val::Num(1.)],
        )?;
        quantity(&fields, PLAYER, "deploySensors")
    }
    #[cfg(test)]
    pub fn quota_reached(&self, kind: Option<usize>, count: usize) -> Result<bool, String> {
        let mut fields = Fields::default();
        let item = kind.map_or("InventoryDeployable", |k| ITEMS[k]);
        fields.put(DATA, "item", Val::Text(item.into()));
        fields.put(PLAYER, "team", Val::Num(1.));
        let mut host = Host {
            count: count as u32,
            ..Default::default()
        };
        self.quota
            .run(
                &mut host,
                &mut fields,
                &[Val::Object(DATA), Val::Object(PLAYER)],
            )?
            .map(|v| v.truth())
            .ok_or_else(|| "missing quota result".into())
    }
    #[cfg(test)]
    pub fn too_steep(&self, normal: V, max: f32) -> Result<bool, String> {
        let mut fields = Fields::default();
        fields.put(DATA, "surface", Val::Num(1.));
        fields.put(DATA, "surfaceNrm", vector(normal));
        fields.put(DATA, "maxDepSlope", Val::Num(max));
        self.slope
            .run(&mut Host::default(), &mut fields, &[Val::Object(DATA)])?
            .map(|v| v.truth())
            .ok_or_else(|| "missing slope result".into())
    }
}
impl Host {
    fn finish(
        &self,
        kind: Option<SensorKind>,
        fields: &Fields,
    ) -> Result<(u32, bool, V, V), String> {
        let host = self;
        if !host.created || !host.added || !host.started {
            return Err("incomplete deployment".into());
        }
        let [x, y, z, u, v, w, angle] =
            crate::interior::vector(host.transform.as_deref().ok_or("missing transform")?)
                .map_err(|_| "invalid deployment transform")?;
        let [_, forward, up] = crate::script::runtime::basis(V(u, v, w), angle)?;
        let normal = if kind.is_some() { up } else { forward };
        Ok((
            quantity(fields, PLAYER, "deploySensors")?,
            host.removed,
            V(x, y, z),
            normal,
        ))
    }
}
fn vector(V(x, y, z): V) -> Val {
    Val::Text(format!("{x} {y} {z}"))
}
fn quantity(f: &Fields, obj: u32, key: &str) -> Result<u32, String> {
    let n = f
        .get(obj, key)
        .ok_or_else(|| format!("missing {key}"))?
        .number()?;
    if !(0. ..=255.).contains(&n) || n.fract() != 0. {
        return Err(format!("invalid {key}"));
    }
    Ok(n as u32)
}
impl Native for Host {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            "turretoutdoordeployable"
            | "turretindoordeployable"
            | "armor"
            | "playersensor"
            | "jammersensorobjectactive"
            | "itemthrowsound"
            | "motionsensordeployable"
            | "pulsesensordeployable" => Ok(Val::Text(name.into())),
            k if k.starts_with("$teamdeployedcount[") => Ok(Val::Num(self.count as f32)),
            _ => Err(format!("unknown pack variable {name}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if self.created
            || !matches!(class,Val::Text(ref v) if v=="StaticShape" || v=="Turret")
            || fields.get("datablock") != Some(&Val::Object(DEPLOYED))
        {
            return Err("unsupported deployment".into());
        }
        self.created = true;
        Ok(Val::Object(SHAPE))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "isdemo", []) => return Ok(Num(0.)),
            (Some(PLAYER), "iscloaked", []) => return Ok(Num(u8::from(self.enabled) as f32)),
            (Some(PLAYER), "schedule", [Num(ms), Text(method), Num(1.)])
                if method.eq_ignore_ascii_case("setcloaked") =>
            {
                return self.events.schedule(*ms, Action::Cloak(true))
            }
            (Some(PLAYER), "cancloak", []) => return Ok(Text("true".into())),
            (Some(PLAYER), "getimagestate", [_]) => return Ok(Text(self.state.clone())),
            (Some(PLAYER), "setcloaked" | "setjammerfx", [v]) => self.enabled = v.truth(),
            (Some(PLAYER), "setimagetrigger", [Num(slot), value]) if *slot == self.slot => {
                self.trigger = value.truth()
            }
            (Some(PLAYER), "setpassivejammed", [value]) => self.passive = value.truth(),
            (None, "cancel", [id]) => return self.events.cancel(id),
            (None, "settargetsensordata", [_, Text(profile)]) => {
                self.profile = Some(profile.clone())
            }
            (None, "commandtoclient", [Object(CLIENT), Text(cmd), amount])
                if cmd.eq_ignore_ascii_case("updatePackText") =>
            {
                self.counter_value = Some(amount.clone())
            }
            (None, "commandtoclient", [Object(CLIENT), Text(cmd)]) => {
                self.output.commands.push(cmd.clone())
            }
            (None, "backpacktext.setvalue", [Num(value)]) => self.text = Some(*value as u32),
            (None, "backpacktext.setvisible", [v]) => self.visible = v.truth(),
            (Some(PLAYER), "getclassname", []) => return Ok(Text("Player".into())),
            (Some(PLAYER), "getmountedimage", [_]) => return Ok(Num(0.)),
            (Some(PLAYER), "getdatablock", []) => return Ok(Object(ARMOUR)),
            (Some(DATA), "getname", []) => return Ok(Text(self.item.clone())),
            (Some(PLAYER), "gettransform", []) => {
                return Ok(Text(format!("0 0 0 0 0 1 {}", self.yaw)))
            }
            (Some(PLAYER), "mountimage" | "unmountimage", _) | (Some(PACK), "schedulepop", []) => {}
            (Some(PLAYER), "decinventory", [_, Num(1.)]) => self.removed = true,
            (Some(CLIENT), "updatesensorpacktext" | "setbackpackhuditem", _) => {}
            (Some(SHAPE), "schedule", [Num(ms), Text(action)])
                if action.eq_ignore_ascii_case("delete") && (1. ..=10000.).contains(ms) =>
            {
                return self.events.schedule(*ms, Action::Delete)
            }
            // Static shape energy is not simulated in the offline range.
            (Some(SHAPE), "setrechargerate", [Num(rate)]) if rate.is_finite() && *rate >= 0. => {}
            (Some(SHAPE), "settransform", [Text(v)]) => self.transform = Some(v.clone()),
            (Some(SHAPE), "gettransform", []) => {
                return Ok(Text(
                    self.transform.clone().ok_or("shape transform missing")?,
                ))
            }
            (Some(SHAPE), "getdatablock", []) => return Ok(Object(DEPLOYED)),
            (Some(SHAPE), "gettarget", []) => return Ok(Num(-1.)),
            (None, "nametoid", [Text(s)]) if s == "MissionCleanup/Deployables" => {
                return Ok(Object(GROUP))
            }
            (Some(GROUP), "add", [Object(SHAPE)]) => self.added = true,
            (Some(SHAPE), "deploy", []) => self.started = true,
            (None, "clientgroup.getcount", []) => return Ok(Num(1.)),
            (None, "clientgroup.getobject", [Num(0.)]) => return Ok(Object(CLIENT)),
            (None, "messageclient", [Object(CLIENT), Text(_), ..]) => {
                self.output.messages.push(args.to_vec())
            }
            (Some(CLIENT), "play3d", [_, _]) | (None, "aideployobject", _) => {}
            _ => return Err(format!("unsupported pack call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}

// Other static shapes cannot match a
// deployed inventory datablock, so only index the stations for this query.
struct StationSearch<'a> {
    stations: &'a [crate::station::Placed],
    found: Vec<u32>,
}
const FIRST_STATION: u32 = 10;
impl Native for StationSearch<'_> {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "deployedstationinventory" => Ok(Val::Text(key.into())),
            _ => Err(format!("unknown search variable {key}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Val::Object(id), "team") if *id >= FIRST_STATION => self
                .stations
                .get((*id - FIRST_STATION) as usize)
                .map(|s| Val::Num(s.team.into()))
                .ok_or("unknown station".into()),
            _ => Err(format!("unsupported search field {key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "containersearchnext", []) => Ok(self.found.pop().map_or(Num(0.), Object)),
            (Some(id), "getdatablock", []) if id >= FIRST_STATION => Ok(Object(DEPLOYED)),
            (Some(DEPLOYED), "getname", []) => Ok(Text("DeployedStationInventory".into())),
            _ => Err(format!("unsupported search call {name}")),
        }
    }
}
impl StationSearch<'_> {
    fn stations_in_range(&mut self, center: V, radius: f32) {
        self.found = self
            .stations
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, s)| (s.center - center).length() < radius)
            .map(|(i, _)| FIRST_STATION + i as u32)
            .collect();
    }
}
