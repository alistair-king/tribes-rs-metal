//! A shared mission tree for power.cs. Keep generators, stations and interiors,
//! including their ancestors. Unrelated scene objects stay outside this host.
use super::{power::Feed, service, trigger::Trigger, PowerStartup};
use crate::{
    interior::power::Layout,
    script::{
        runtime::{Fields, Native, Program, Val},
        Definitions,
    },
};
use std::sync::Arc;

const GENERATOR_DATA: u32 = 1;
const STATION_DATA: u32 = 2;
const MEDIUM: u32 = 4;
const LARGE: u32 = 5;
const GROUP: u32 = 8;
const DEVICE: u32 = 9;
const INTERIOR: u32 = 7;
// Disjoint object ID ranges keep identities stable across notifications.
const FIRST_GROUP: u32 = 10;
const FIRST_INTERIOR: u32 = 1 << 22;
const FIRST_GENERATOR: u32 = 1 << 23;
const FIRST_PAD: u32 = FIRST_GENERATOR + u8::BITS;

#[derive(Debug)]
pub(super) struct Scripts {
    clear: Program,
    init: Program,
    disable: Program,
    enable: Program,
    device_disable: Program,
    device_enable: Program,
    powered: Program,
    fields: Fields,
}
impl Scripts {
    pub fn read(defs: &Definitions) -> Result<Arc<Self>, String> {
        let blocks = [
            (GENERATOR_DATA, "GeneratorLarge"),
            (STATION_DATA, "StationInventory"),
            (MEDIUM, "SensorMediumPulse"),
            (LARGE, "SensorLargePulse"),
        ];
        let link = |entry| {
            Program::scene_deferred(
                defs,
                entry,
                &blocks,
                &[
                    (GROUP, "SimGroup"),
                    (DEVICE, "GameBase"),
                    (INTERIOR, "InteriorInstance"),
                    (service::PLAYER, "ShapeBase"),
                ],
                &[".use"],
            )
        };
        let mut fields = Fields::default();
        for (id, name) in blocks {
            Trigger::data(defs, name, id, &mut fields)?;
            let class = match defs.survey.optional_field(name, "className")? {
                Some(crate::script::Value::Symbol(s) | crate::script::Value::Text(s)) => s.clone(),
                _ => return Err(format!("missing class for {name}")),
            };
            fields.put(id, "className", Val::Text(class));
            if matches!(id, MEDIUM | LARGE) {
                let Some(crate::script::Value::Symbol(profile)) =
                    defs.survey.optional_field(name, "sensorData")?
                else {
                    return Err(format!("missing sensorData for {name}"));
                };
                fields.put(id, "sensorData", Val::Text(profile.clone()));
            }
        }
        Ok(Arc::new(Self {
            clear: link("SimGroup::clearPower")?,
            init: link("SimGroup::powerInit")?,
            disable: link("Generator::onDisabled")?,
            enable: link("Generator::onEnabled")?,
            device_disable: link("StaticShapeData::onDisabled")?,
            device_enable: link("StaticShapeData::onEnabled")?,
            powered: link("GameBase::isPowered")?,
            fields,
        }))
    }
}

#[derive(Default)]
struct Tree {
    children: Vec<Vec<u32>>,
    owners: [Option<u32>; 8],
    stations: Vec<u32>,
    sensors: Vec<([f32; 3], u32, u32)>,
    turrets: Vec<([f32; 3], u32)>,
    interiors: Vec<u32>,
}
impl Tree {
    fn new(layout: &Layout) -> Self {
        let mut tree = Self {
            children: vec![vec![]; layout.groups.len()],
            ..Default::default()
        };
        for (i, (_, group)) in layout.groups.iter().enumerate() {
            for bit in 0..u8::BITS {
                if group.sources & (1 << bit) != 0 {
                    tree.owners[bit as usize] = Some(FIRST_GROUP + i as u32);
                    tree.children[i].push(FIRST_GENERATOR + bit);
                }
            }
        }
        for (i, &group) in layout.stations.iter().enumerate() {
            tree.stations.push(FIRST_GROUP + group as u32);
            tree.children[group].push(FIRST_PAD + i as u32);
        }
        for (i, &group) in layout.interiors.iter().enumerate() {
            tree.interiors.push(FIRST_GROUP + group as u32);
            tree.children[group].push(FIRST_INTERIOR + i as u32);
        }
        for &(position, group, large) in &layout.sensors {
            let index = tree.stations.len() + tree.sensors.len();
            tree.children[group].push(FIRST_PAD + index as u32);
            tree.sensors.push((
                position,
                FIRST_GROUP + group as u32,
                if large { LARGE } else { MEDIUM },
            ));
        }
        tree.turrets = layout
            .turrets
            .iter()
            .map(|&(p, g)| (p, FIRST_GROUP + g as u32))
            .collect();
        for i in (1..tree.children.len()).rev() {
            if !tree.children[i].is_empty() || layout.turrets.iter().any(|&(_, g)| g == i) {
                tree.children[layout.groups[i].0].push(FIRST_GROUP + i as u32);
            }
        }
        tree
    }
}

#[derive(Clone, Default)]
struct State {
    disabled: u8,
    fields: Fields,
    devices: Vec<Device>,
    pads: Vec<(Feed, bool)>,
    turrets: Vec<bool>,
    lights: Vec<u32>,
    alarms: Vec<u32>,
}
#[derive(Clone, Default)]
struct Device {
    clear_energy: bool,
    disabled: bool,
    ambient: Option<f32>,
    sound: Option<(f32, String)>,
    profile: Option<String>,
    recharge: f32,
    powered: bool,
}

#[derive(Default)]
pub(super) struct Grid {
    pub(super) startup: Vec<PowerStartup>,
    tree: Tree,
    state: State,
    initialized: bool,
}
impl Grid {
    pub fn new(layout: &Layout, code: &Scripts) -> Self {
        let tree = Tree::new(layout);
        let mut fields = code.fields.clone();
        for (i, (_, group)) in layout.groups.iter().enumerate() {
            fields.put(
                FIRST_GROUP + i as u32,
                "providesPower",
                Val::Num(u8::from(group.permanent) as f32),
            );
        }
        let count = 8 + tree.stations.len() + tree.sensors.len();
        for i in 0..tree.turrets.len() {
            fields.put(
                FIRST_GENERATOR + (count + i) as u32,
                "selfPower",
                Val::Empty,
            );
        }
        for i in 0..count {
            let id = FIRST_GENERATOR + i as u32;
            fields.put(id, "selfPower", Val::Empty);
            fields.put(id, "initDeploy", Val::Empty);
            if i >= 8 + tree.stations.len() {
                fields.put(id, "target", Val::Object(id));
            }
        }
        Self {
            startup: vec![PowerStartup::Init(0.)],
            tree,
            state: State {
                fields,
                devices: vec![Device::default(); count],
                // SimObject::powerInit is empty for interiors. Start in normal
                // mode and retain the last setAlarmMode until another callback.
                alarms: vec![0; layout.interiors.len().div_ceil(32)],
                ..Default::default()
            },
            initialized: false,
        }
    }
    pub fn alarms(&self) -> &[u32] {
        &self.state.alarms
    }
    pub fn lights(&self) -> &[u32] {
        &self.state.lights
    }
    pub(super) fn charge_fixtures(&mut self, combat: &mut crate::combat::Combat, dt: f32) {
        for body in &mut combat.fixtures {
            if let Some(i) = body.station() {
                let device = &mut self.state.devices[8 + i];
                if std::mem::take(&mut device.clear_energy) {
                    body.state.energy = 0.;
                }
                if body.enabled() {
                    body.state.energy = (body.state.energy
                        + device.recharge * dt / crate::movement::ENERGY_INTERVAL)
                        .min(body.capacity);
                }
            }
        }
        let start = 8 + self.tree.stations.len();
        for ((pos, _, _), device) in self
            .tree
            .sensors
            .iter()
            .zip(self.state.devices.iter_mut().skip(start))
        {
            let Some(body) = combat
                .fixtures
                .iter_mut()
                .find(|t| t.sensor() && t.position == *pos)
            else {
                continue;
            };
            if std::mem::take(&mut device.clear_energy) {
                body.state.energy = 0.;
            }
            if body.enabled() {
                body.state.energy = (body.state.energy
                    + device.recharge * dt / crate::movement::ENERGY_INTERVAL)
                    .min(body.capacity);
            }
        }
    }
    fn sensor(&self, position: [f32; 3]) -> Option<&Device> {
        let i = self
            .tree
            .sensors
            .iter()
            .position(|(p, _, _)| *p == position)?;
        self.state.devices.get(8 + self.tree.stations.len() + i)
    }
    pub(super) fn sensor_profile(&self, position: [f32; 3]) -> Option<&str> {
        self.sensor(position)?.profile.as_deref()
    }
    pub(super) fn station_sound(&self, index: usize) -> Option<&str> {
        self.state
            .devices
            .get(8 + index)?
            .sound
            .as_ref()
            .map(|(_, name)| name.as_str())
    }
    pub(super) fn sensor_sound(&self, position: [f32; 3]) -> Option<&str> {
        self.sensor(position)?
            .sound
            .as_ref()
            .map(|(_, name)| name.as_str())
    }
    pub(super) fn sensor_ambient(&self, position: [f32; 3]) -> bool {
        self.sensor(position).is_some_and(|d| d.ambient.is_some())
    }
    pub(super) fn turret_power(&self, position: [f32; 3]) -> Option<bool> {
        let i = self.tree.turrets.iter().position(|(p, _)| *p == position)?;
        self.state.turrets.get(i).copied()
    }
    pub(super) fn powered(&self, index: usize) -> bool {
        self.state.pads.get(index).is_some_and(|p| p.1)
    }
    pub(super) fn disabled(&self, index: usize) -> bool {
        self.state.devices[8 + index].disabled
    }
    pub fn pad(&self, index: usize) -> (Feed, bool) {
        let (feed, on) = self.state.pads[index];
        (feed, on && !self.disabled(index))
    }
    #[cfg(test)]
    pub fn sync(
        &mut self,
        code: &Scripts,
        disabled: u8,
        visitor: Option<(usize, &service::Session, &crate::combat::Combat)>,
    ) -> Result<Option<service::Session>, String> {
        self.sync_devices(code, disabled, visitor, &[])
    }
    pub fn sync_devices(
        &mut self,
        code: &Scripts,
        disabled: u8,
        visitor: Option<(usize, &service::Session, &crate::combat::Combat)>,
        fixtures: &[crate::combat::turrets::Fixture],
    ) -> Result<Option<service::Session>, String> {
        let first = 8 + self.tree.stations.len();
        let mut device_changes = self
            .tree
            .sensors
            .iter()
            .enumerate()
            .filter_map(|(i, (pos, _, data))| {
                let off = fixtures
                    .iter()
                    .any(|t| t.sensor() && t.position == *pos && !t.enabled());
                (self.state.devices[first + i].disabled != off).then_some((first + i, *data, off))
            })
            .collect::<Vec<_>>();
        for t in fixtures {
            if let Some(i) = t.station() {
                let off = !t.enabled();
                if self.disabled(i) != off {
                    device_changes.push((8 + i, STATION_DATA, off));
                }
            }
        }
        if self.tree.children.is_empty()
            || (self.initialized && self.state.disabled == disabled && device_changes.is_empty())
        {
            return Ok(None);
        }
        // One transaction per set of changed bits. Failed callbacks must not
        // leave partially updated counts or apply a delta twice on retry.
        let mut next = self.state.clone();
        for i in 0..self.tree.stations.len() {
            next.fields
                .put(FIRST_PAD + i as u32, "triggeredBy", Val::Empty);
        }
        let occupant = visitor.map(|(i, session, combat)| {
            let id = FIRST_PAD + i as u32;
            next.fields
                .put(id, "triggeredBy", Val::Object(service::PLAYER));
            next.fields.put(service::PLAYER, "station", Val::Object(id));
            service::Host::occupant(combat, session, &mut next.fields)
        });
        let mut host = Host {
            occupant,
            tree: &self.tree,
            disabled: next.disabled,
            devices: &mut next.devices,
            alarms: &mut next.alarms,
        };
        if !self.initialized {
            for call in &self.startup {
                let root = Val::Object(FIRST_GROUP);
                match *call {
                    PowerStartup::Clear => code.clear.run(&mut host, &mut next.fields, &[root])?,
                    PowerStartup::Init(count) => {
                        code.init
                            .run(&mut host, &mut next.fields, &[root, Val::Num(count)])?
                    }
                };
            }
        }
        let changed = next.disabled ^ disabled;
        for (i, owner) in self.tree.owners.iter().enumerate() {
            let bit = 1 << i;
            if changed & bit == 0 || owner.is_none() {
                continue;
            }
            host.disabled ^= bit;
            let (callback, prev) = if disabled & bit != 0 {
                (&code.disable, "Enabled")
            } else {
                (&code.enable, "Disabled")
            };
            callback.run(
                &mut host,
                &mut next.fields,
                &[
                    Val::Object(GENERATOR_DATA),
                    Val::Object(FIRST_GENERATOR + i as u32),
                    Val::Text(prev.into()),
                ],
            )?;
        }
        for (index, data, off) in device_changes {
            host.devices[index].disabled = off;
            let (callback, prev) = if off {
                (&code.device_disable, "Enabled")
            } else {
                (&code.device_enable, "Disabled")
            };
            callback.run(
                &mut host,
                &mut next.fields,
                &[
                    Val::Object(data),
                    Val::Object(FIRST_GENERATOR + index as u32),
                    Val::Text(prev.into()),
                ],
            )?;
        }
        next.disabled = disabled;
        next.pads.clear();
        for (i, &group) in self.tree.stations.iter().enumerate() {
            let id = FIRST_PAD + i as u32;
            let on = code
                .powered
                .run(&mut host, &mut next.fields, &[Val::Object(id)])?
                .ok_or("missing isPowered result")?
                .truth();
            let count = next
                .fields
                .get(group, "powerCount")
                .ok_or("missing group count")?
                .number()?;
            let own = next.fields.get(id, "selfPower").is_some_and(Val::truth);
            next.pads.push((Feed { count, own }, on));
        }
        // Turrets consume group power. Only their owning groups participate in
        // the propagation walk. Query the same scripted GameBase method as pads.
        next.turrets.clear();
        for i in 0..self.tree.turrets.len() {
            let id = FIRST_PAD + (self.tree.stations.len() + self.tree.sensors.len() + i) as u32;
            next.turrets.push(
                code.powered
                    .run(&mut host, &mut next.fields, &[Val::Object(id)])?
                    .ok_or("missing turret isPowered result")?
                    .truth(),
            );
        }
        let released = visitor.and_then(|(i, _, _)| {
            let attached = next.fields.get(FIRST_PAD + i as u32, "triggeredBy")
                == Some(&Val::Object(service::PLAYER));
            host.occupant.filter(|_| !attached).map(|h| h.session)
        });
        next.lights.clear();
        for devices in next.devices[8..8 + self.tree.stations.len()].chunks(32) {
            next.lights.push(
                devices
                    .iter()
                    .enumerate()
                    .fold(0, |bits, (index, d)| bits | (u32::from(d.powered) << index)),
            );
        }
        self.state = next;
        self.initialized = true;
        Ok(released)
    }
}
struct Host<'a> {
    occupant: Option<service::Host<'a>>,
    tree: &'a Tree,
    disabled: u8,
    devices: &'a mut [Device],
    alarms: &'a mut [u32],
}
impl Native for Host<'_> {
    fn method_table(&self, id: u32) -> u32 {
        match id {
            FIRST_GENERATOR.. => DEVICE,
            FIRST_INTERIOR.. => INTERIOR,
            FIRST_GROUP.. => GROUP,
            _ => id,
        }
    }
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "$typemasks::gamebaseobjecttype" => Ok(Val::Num(1.)),
            "deployedstationinventory" => Ok(Val::Text(key.into())),
            _ => self
                .occupant
                .as_ref()
                .ok_or_else(|| format!("unknown grid binding {key}"))?
                .lookup(key),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        if let (None, "settargetsensordata", [Object(target), profile]) = (id, name, args) {
            let index = target
                .checked_sub(FIRST_GENERATOR)
                .ok_or("invalid sensor target")? as usize;
            let device = self.devices.get_mut(index).ok_or("unknown sensor target")?;
            device.profile = match profile {
                Text(name) => Some(name.clone()),
                Num(0.) => None,
                _ => return Err("invalid sensor profile".into()),
            };
            return Ok(Empty);
        }
        if matches!(id, None | Some(service::PLAYER)) {
            if let Some(h) = &mut self.occupant {
                return h.call(id, name, args);
            }
        }
        if id == Some(STATION_DATA) && name == "getname" {
            return Ok(Text("StationInventory".into()));
        }
        let id = id.ok_or_else(|| format!("unsupported grid function {name}"))?;
        let err = || format!("unsupported grid call {id}.{name} {args:?}");
        if name == "gettype" && args.is_empty() {
            return Ok(Num(u8::from(id >= FIRST_GENERATOR) as f32));
        }
        if (FIRST_INTERIOR..FIRST_GENERATOR).contains(&id) {
            let i = (id - FIRST_INTERIOR) as usize;
            let owner = *self.tree.interiors.get(i).ok_or_else(err)?;
            return match (name, args) {
                ("getgroup", []) => Ok(Object(owner)),
                ("setalarmmode", [Text(mode)]) => {
                    let word = &mut self.alarms[i / 32];
                    let bit = 1u32 << (i % 32);
                    if crate::interior::power::alarm_mode(mode)? {
                        *word |= bit;
                    } else {
                        *word &= !bit;
                    }
                    Ok(Empty)
                }
                _ => Err(err()),
            };
        }
        if id < FIRST_GENERATOR {
            let children = self
                .tree
                .children
                .get(id.checked_sub(FIRST_GROUP).ok_or_else(err)? as usize)
                .ok_or_else(err)?;
            return match (name, args) {
                ("getcount", []) => Ok(Num(children.len() as f32)),
                ("getobject", [Num(n)]) if *n >= 0. && n.fract() == 0. => children
                    .get(*n as usize)
                    .copied()
                    .map(Object)
                    .ok_or_else(err),
                _ => Err(err()),
            };
        }
        let i = (id - FIRST_GENERATOR) as usize;
        if let Some(index) = i.checked_sub(self.devices.len()) {
            return match (name, args) {
                ("getgroup", []) => Ok(Object(self.tree.turrets.get(index).ok_or_else(err)?.1)),
                _ => Err(err()),
            };
        }
        let device = self.devices.get_mut(i).ok_or_else(err)?;
        let sensor = i
            .checked_sub(8 + self.tree.stations.len())
            .and_then(|j| self.tree.sensors.get(j));
        let disabled = device.disabled || (i < 8 && self.disabled & (1 << i) != 0);
        match (name, args) {
            ("getgroup", []) => Ok(Object(if i < 8 {
                self.tree.owners[i].ok_or_else(err)?
            } else if let Some(s) = sensor {
                s.1
            } else {
                self.tree.stations[i - 8]
            })),
            ("getdatablock", []) => Ok(Object(if i < 8 {
                GENERATOR_DATA
            } else if let Some(s) = sensor {
                s.2
            } else {
                STATION_DATA
            })),
            ("isdisabled", []) => Ok(Num(u8::from(disabled) as f32)),
            ("isenabled", []) => Ok(Num(u8::from(!disabled) as f32)),
            ("getcontrollingclient", []) => Ok(Num(0.)),
            ("getrechargerate", []) => Ok(Num(device.recharge)),
            ("setrechargerate", [Num(rate)]) => {
                device.recharge = *rate;
                Ok(Empty)
            }
            ("setpoweredstate", [v]) => {
                device.powered = v.truth();
                Ok(Empty)
            }
            ("playaudio", [Num(slot), Text(clip)]) if i >= 8 => {
                device.sound = Some((*slot, clip.clone()));
                Ok(Empty)
            }
            ("stopaudio", [Num(slot)]) if device.sound.as_ref().is_some_and(|(s, _)| s == slot) => {
                device.sound = None;
                Ok(Empty)
            }
            ("playthread", [Num(slot), Text(name)]) if name.eq_ignore_ascii_case("ambient") => {
                device.ambient = Some(*slot);
                Ok(Empty)
            }
            ("pausethread" | "stopthread", [Num(slot)]) if device.ambient == Some(*slot) => {
                device.ambient = None;
                Ok(Empty)
            }
            ("setenergylevel", [Num(0.)]) => {
                device.clear_energy = true;
                Ok(Empty)
            }
            ("playthread" | "playaudio", [_, _])
            | ("stopthread" | "pausethread" | "stopaudio", [_]) => Ok(Empty),
            _ => Err(err()),
        }
    }
}

#[cfg(test)]
pub(super) fn fixture() -> Arc<Scripts> {
    let mut defs = Definitions::default();
    defs.survey
        .add(
            "fixture",
            br#"
        datablock StaticShapeData(GeneratorLarge){className=Generator;};
        datablock StaticShapeData(StationInventory){className=Station;};
        datablock StaticShapeData(SensorLargePulse){className=Sensor; sensorData=SensorLgPulseObj;};
        datablock StaticShapeData(SensorMediumPulse){className=Sensor; sensorData=SensorMedPulseObj;};
    "#,
        )
        .unwrap();
    defs.callbacks(
        r#"
        function SimGroup::clearPower(%g){%g.powerCount=0;}
        function SimGroup::powerInit(%g,%n){%g.powerCount=%n+2;}
        function StaticShapeData::onDisabled(%d,%o,%p){}
        function StaticShapeData::onEnabled(%d,%o,%p){}
        function Generator::onDisabled(%d,%o,%p){%o.getGroup().powerCount--;}
        function Generator::onEnabled(%d,%o,%p){%o.getGroup().powerCount++;}
        function GameBase::isPowered(%o){return %o.getGroup().powerCount>0;}
    "#,
    )
    .unwrap();
    Scripts::read(&defs).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        collision::V,
        combat::{Combat, Weapon},
        Inventory, INSTALLER,
    };
    use std::path::Path;
    #[test]
    fn mission_power_calls_preserve_order_and_inherited_count() {
        let layout = Layout {
            groups: vec![(0, Default::default())],
            ..Default::default()
        };
        let code = fixture();
        for (startup, count) in [
            (vec![PowerStartup::Clear, PowerStartup::Init(3.)], 5.),
            (vec![PowerStartup::Init(3.), PowerStartup::Clear], 0.),
        ] {
            let mut grid = Grid::new(&layout, &code);
            grid.startup = startup;
            grid.sync(&code, 0, None).unwrap();
            assert_eq!(
                grid.state.fields.get(FIRST_GROUP, "powerCount"),
                Some(&Val::Num(count))
            );
        }
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn persistent_power_matches_snapshots_and_releases_the_visitor() {
        let (mut inv, settings) = Inventory::load_game(Path::new(INSTALLER)).unwrap();
        let c = settings.station.as_ref().unwrap();
        for map in ["raindance", "titan", "archipelago", "dangerouscrossing"]
            .into_iter()
            .chain(crate::script::ctf::NAV_MAPS.iter().copied())
        {
            let terrain = inv.terrain(map).unwrap();
            let startup = terrain.ctf.as_ref().unwrap().power_startup();
            assert_eq!(startup, &[PowerStartup::Clear, PowerStartup::Init(0.)]);
            let mut grid =
                crate::station::Stations::new(&terrain, &crate::Mesh::default(), Some(c)).grid;
            let layout = terrain.station_groups;
            let lamps: Vec<_> = (0..layout.stations.len())
                .map(|i| c.indicator(&layout.path(i)).unwrap())
                .collect();
            // Include multi-generator changes and a return to the initial state.
            for disabled in (0..=255usize).chain([0, 255, 0]) {
                grid.sync(&c.grid, disabled as u8, None).unwrap();
                for (index, instance) in terrain.instances.iter().enumerate() {
                    let sources = instance.power_sources;
                    let count = (sources & !(disabled as u8)).count_ones();
                    let expected = sources != 0 && settings.alarm_modes & (1 << count) != 0;
                    assert_eq!(
                        grid.alarms()[index / 32] & (1 << (index % 32)) != 0,
                        expected,
                        "{map} interior {index} mask {disabled}"
                    );
                }
                for (index, table) in lamps.iter().enumerate() {
                    let expected = table[disabled / 32] & (1 << (disabled % 32)) != 0;
                    assert_eq!(
                        grid.lights()[index / 32] & (1 << (index % 32)) != 0,
                        expected
                    );
                    assert_eq!(grid.pad(index).1, expected, "{map} {index} mask {disabled}");
                    assert_eq!(
                        grid.state.devices[index + 8].powered,
                        expected,
                        "{map} light {index} mask {disabled}"
                    );
                }
            }
        }
        // Only the mission's initial supply changes. All generators go offline.
        let file = inv.resources.get_mut("scripts/defaultgame.cs").unwrap();
        let source = String::from_utf8(file.clone()).unwrap();
        let edited = source.replace("MissionGroup.powerInit(0);", "MissionGroup.powerInit(3);");
        assert_ne!(edited, source);
        *file = edited.into_bytes();
        let altered = inv.terrain("raindance").unwrap();
        let mut powered =
            crate::station::Stations::new(&altered, &crate::Mesh::default(), Some(c)).grid;
        powered.sync(&c.grid, 255, None).unwrap();
        assert!(!powered.state.pads.is_empty());
        assert!(powered.state.pads.iter().all(|p| p.1));
        inv.resources
            .insert("scripts/defaultgame.cs".into(), source.into_bytes());
        let layout = inv.terrain("raindance").unwrap().station_groups;
        let mut grid = Grid::new(&layout, &c.grid);
        grid.sync(&c.grid, 0, None).unwrap();
        let mut combat = Combat::new(Default::default(), settings.clone());
        combat.status.health = 0.33;
        combat.status.weapon = Weapon::Chain;
        let (session, _) = c
            .scripts
            .start(
                &combat,
                crate::station::service::Access::offline(false),
                grid.pad(0).0,
                V::default(),
                V::default(),
                V::default(),
            )
            .unwrap()
            .service
            .unwrap();
        let session = c.scripts.activate(&mut combat, session).unwrap();
        assert!(session.repair > 0. && session.concealed && session.mounted.is_none());
        let occupant = Some((0, &session, &combat));
        assert!(grid.sync(&c.grid, 2, occupant).unwrap().is_none());
        let exit = grid.sync(&c.grid, 3, occupant).unwrap().unwrap();
        assert!(!exit.concealed);
        assert_eq!(exit.repair, 0.);
        assert_eq!(exit.mounted, Some(Weapon::Chain));
        for (weapons, expected) in [
            (vec![Weapon::Disc], Some(Weapon::Disc)),
            (vec![Weapon::Targeter], None),
            (vec![], None),
        ] {
            let mut grid = Grid::new(&layout, &c.grid);
            grid.sync(&c.grid, 0, None).unwrap();
            combat.weapons = weapons;
            let exit = grid
                .sync(&c.grid, 3, Some((0, &session, &combat)))
                .unwrap()
                .unwrap();
            assert_eq!(exit.mounted, expected);
        }
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn changed_power_events_persist_and_roll_back_on_failure() {
        let mut files = std::collections::BTreeMap::new();
        Inventory::visit_scripts(Path::new(INSTALLER), |path, data| {
            if Definitions::selected(path) {
                files.insert(path.to_owned(), data.to_vec());
            }
        })
        .unwrap();
        let source = String::from_utf8(files["scripts/power.cs"].clone()).unwrap();
        let mut load = |change: &str| {
            let edited = source.replace("updatePowerCount(-1);", change);
            assert_ne!(edited, source);
            files.insert("scripts/power.cs".into(), edited.into_bytes());
            Scripts::read(&Definitions::load(&files).unwrap()).unwrap()
        };
        let edited = load("updatePowerCount(-2);");
        let broken = load("updatePowerCount(-2); failAfterNotification();");
        // Give the first affected interior a different decision from its
        // siblings in the same group. A shared mask cannot represent this.
        let custom = source.replace(
            "if(%powerCount > 0)",
            "if(%powerCount > 0 || %this.keepNormal)",
        );
        assert_ne!(custom, source);
        files.insert("scripts/power.cs".into(), custom.into_bytes());
        let modified = Scripts::read(&Definitions::load(&files).unwrap()).unwrap();
        let shared = Layout {
            field_sources: vec![],
            groups: vec![(
                0,
                crate::interior::power::SupplyGroup {
                    permanent: false,
                    sources: 1,
                },
            )],
            stations: vec![],
            interiors: vec![0; 35],
            turrets: vec![],
            sensors: vec![],
        };
        let mut live = Grid::new(&shared, &modified);
        for i in 0..35 {
            live.state.fields.put(
                FIRST_INTERIOR + i,
                "keepNormal",
                Val::Num(u8::from(i == 0) as f32),
            );
        }
        live.sync(&modified, 0, None).unwrap();
        live.sync(&modified, 1, None).unwrap();
        assert_eq!(live.alarms(), &[u32::MAX - 1, 7]);
        live.sync(&modified, 0, None).unwrap();
        assert_eq!(live.alarms(), &[0, 0]);
        let layout = Layout {
            field_sources: vec![],
            groups: vec![(
                0,
                crate::interior::power::SupplyGroup {
                    permanent: false,
                    sources: 3,
                },
            )],
            stations: vec![0, 0],
            interiors: vec![0],
            turrets: vec![],
            sensors: vec![],
        };
        let mut grid = Grid::new(&layout, &edited);
        grid.sync(&edited, 0, None).unwrap();
        assert_eq!(grid.pad(0).0.count, 2.);
        assert!(grid
            .sync(&broken, 1, None)
            .err()
            .unwrap()
            .contains("failafternotification"));
        assert_eq!(grid.state.disabled, 0);
        assert_eq!(grid.alarms(), &[0]);
        assert_eq!(grid.pad(0).0.count, 2.);
        grid.sync(&edited, 1, None).unwrap();
        assert!(!grid.pad(0).1 && !grid.pad(1).1);
        assert_eq!(grid.alarms(), &[1]);
        grid.sync(&edited, 0, None).unwrap();
        assert_eq!(grid.alarms(), &[0]);
        // The enabled callback adds one to the persisted zero, rather than
        // re-initializing both intact generators.
        assert_eq!(grid.pad(1).0.count, 1.);
        grid.sync(&edited, 0, None).unwrap();
        assert_eq!(grid.pad(1).0.count, 1.);
    }
}
