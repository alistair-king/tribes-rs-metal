//! Stationary, forced mission deployment. Stage created objects and mounts
//! together so a failed callback cannot expose a partial attachment set.
use super::*;
use crate::{
    collision::{self, V},
    Shape, Terrain,
};
use std::collections::BTreeMap;
const FIRST: u32 = 0x8000;
const INTERIOR: u32 = 0x10000;
pub(super) const STATION_DATA: u32 = 0x7000;
#[derive(Default, Debug)]
pub(crate) struct Equipment {
    pub shapes: Vec<Shape>,
    pub sensor: String,
    pub frozen: bool,
    devices: BTreeMap<u32, Device>,
    pub objects: Vec<(u32, usize)>,
    time: u32,
    started: BTreeMap<u32, u32>,
    hidden: BTreeMap<u32, bool>,
    pub audio: Vec<(V, String)>,
    mounts: BTreeMap<u32, [f32; 3]>,
    image: Option<String>,
    pub trigger: Option<crate::station::trigger::Trigger>,
    pub ready: bool,
    end: Option<(usize, u32, u32, f32)>,
    pub station: Option<u32>,
    shield_transform: Option<String>,
    shield: bool,
    beacon: Option<f32>,
}
#[derive(Clone, Debug)]
struct Device {
    name: String,
    fields: BTreeMap<String, Val>,
    powered: bool,
    damage: f32,
}
pub(crate) struct Scene {
    pub slots: Vec<Shape>,
    origin: [f32; 3],
    rotation: [f32; 4],
    interiors: Vec<(String, [f32; 3])>,
    target: u32,
    body: u32,
    pub command: Deploy,
}
impl Start {
    pub fn prepare(&self, t: &Terrain, command: Deploy) -> Result<Scene, String> {
        let v = &t.vehicles[command.index];
        let s = &v.transform;
        if s.file != "mobilebasevehicle" {
            return Err(format!("unsupported deployment {}", s.file));
        }
        let slots = self
            .slots
            .iter()
            .map(|local| s.mounted(local).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?;
        Ok(Scene {
            slots,
            origin: s.position,
            rotation: s.rotation,
            interiors: t
                .instances
                .iter()
                .map(|i| (i.file.clone(), i.position))
                .collect(),
            target: crate::settings::vehicle::mission_target(command.index as u32),
            body: command.index as u32 + 3,
            command,
        })
    }
    pub fn deploy(
        &self,
        scene: &Scene,
        fields: &mut Fields,
        damage: f32,
        world: &collision::World,
    ) -> Result<Equipment, String> {
        let mut staged = fields.clone();
        staged.bind_objects(&self.data);
        let [x, y, z] = scene.origin;
        staged.put(scene.body, "position", Text(format!("{x} {y} {z}")));
        staged.put(scene.body, "rotation", Text(axis(scene.rotation)));
        staged.put(scene.body, "team", Num(0.));
        staged.put(scene.body, "shield", Empty);
        let mut equipment = Equipment::default();
        let mut host = Host {
            scene,
            world,
            models: &self.models,
            damage,
            result: &mut equipment,
            config: self,
            matches: Vec::new(),
        };
        let [player, force] = scene.command.args.clone();
        let result = self.deploy.run(
            &mut host,
            &mut staged,
            &[Object(1), Object(scene.body), player, force],
        )?;
        if !result.is_some_and(|v| v.truth()) {
            return Err("mobile base deployment declined".into());
        }
        *fields = staged;
        Ok(equipment)
    }
}
fn axis([x, y, z, w]: [f32; 4]) -> String {
    let length = V(x, y, z).length();
    if length < 1e-6 {
        return "0 0 1 0".into();
    }
    format!(
        "{} {} {} {}",
        x / length,
        y / length,
        z / length,
        2. * length.atan2(w)
    )
}
struct Host<'a> {
    scene: &'a Scene,
    world: &'a collision::World,
    models: &'a BTreeMap<String, String>,
    damage: f32,
    result: &'a mut Equipment,
    config: &'a Start,
    matches: Vec<u32>,
}
impl Native for Host<'_> {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        if let Some(mask) = collision::type_mask(name) {
            return Ok(Num(mask as f32));
        }
        match name {
            "staticshape" | "turret" | "beaconobject" | "forcefieldbare" | "friend"
            | "missilebarrellarge" | "stationhumsound" | "mpbdeployedsensor" => {
                Ok(Text(name.into()))
            }
            n if self.config.voices.contains_key(n) => Ok(Text(n.into())),
            _ => Err(format!("unknown deploy name {name}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Object(i), "interiorfile") if *i >= INTERIOR => Ok(Text(
                self.scene.interiors[(*i - INTERIOR) as usize].0.clone(),
            )),
            (Object(i), _) if self.result.devices.contains_key(i) => Ok(self.result.devices[i]
                .fields
                .get(key)
                .cloned()
                .unwrap_or(Empty)),
            (Num(0.), "client") => Ok(Empty),
            _ => Err(format!("unknown deploy field {obj:?}.{key}")),
        }
    }
    fn create(&mut self, class: Val, values: BTreeMap<&str, Val>) -> Result<Val, String> {
        let name = values
            .get("datablock")
            .ok_or("missing deploy data")?
            .text()?
            .to_ascii_lowercase();
        let id = FIRST + self.result.devices.len() as u32;
        if id >= FIRST + 16
            || !matches!(
                class.text()?.as_str(),
                "staticshape" | "turret" | "beaconobject" | "forcefieldbare"
            )
        {
            return Err("invalid deploy creation".into());
        }
        self.result.devices.insert(
            id,
            Device {
                name,
                fields: values.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
                powered: false,
                damage: 0.,
            },
        );
        Ok(Object(id))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        let s = self.scene;
        let transform = |[x, y, z]: [f32; 3], q| Text(format!("{x} {y} {z} {}", axis(q)));
        let body = Some(s.body);
        match (id, name, args) {
            (Some(i), "getvelocity", []) if i == s.body => return Ok(Text("0 0 0".into())),
            (Some(i), "gettransform", []) if i == s.body => {
                return Ok(transform(s.origin, s.rotation))
            }
            (Some(i), "getslottransform", [slot]) if i == s.body => {
                let mount = s
                    .slots
                    .get(slot.number()? as usize)
                    .ok_or("invalid vehicle slot")?;
                return Ok(transform(mount.position, mount.rotation));
            }
            (None, "containerraycast", [a, b, Num(mask), Num(0.)]) => {
                let a = crate::script::runtime::as_vector(a)?;
                let b = crate::script::runtime::as_vector(b)?;
                return Ok(self
                    .world
                    .cast_masked(a, b - a, 0, *mask as u32)
                    .map_or(Num(0.), |(p, n, _)| Ray(INTERIOR, p, n)));
            }
            (None, "initcontainerradiussearch", [Text(pos), Num(radius), Num(mask)]) => {
                let [x, y, z] = crate::interior::vector(pos).map_err(|_| "bad search point")?;
                self.matches.clear();
                if *mask as u32 & collision::INTERIOR != 0 {
                    for (i, (_, [a, b, c])) in s.interiors.iter().enumerate().rev() {
                        if V(x - a, y - b, z - c).length() <= *radius {
                            self.matches.push(INTERIOR + i as u32)
                        }
                    }
                }
            }
            (None, "containersearchnext", []) => {
                return Ok(self.matches.pop().map_or(Num(0.), Object))
            }
            (Some(i), "gettype", []) if i >= INTERIOR => {
                return Ok(Num(collision::INTERIOR as f32))
            }
            (Some(i), "mountobject", [Object(id), slot]) if i == s.body => {
                let dev = self.result.devices.get(id).ok_or("unknown device")?;
                let mut shape = s
                    .slots
                    .get(slot.number()? as usize)
                    .ok_or("invalid mount")?
                    .clone();
                shape.file = self
                    .models
                    .get(&dev.name)
                    .ok_or("missing attachment shape")?
                    .clone();
                self.result.mounts.insert(*id, shape.position);
                self.result.objects.push((*id, slot.number()? as usize));
                self.result.shapes.push(shape);
            }
            (Some(i), "getdatablock", []) if self.result.devices.contains_key(&i) => {
                return Ok(Object(STATION_DATA))
            }
            (Some(STATION_DATA), "createtrigger", [Object(id)]) => {
                self.result.station = Some(*id);
                self.result.trigger = Some(
                    self.config.create.run(
                        s.slots
                            .iter()
                            .map(|slot| {
                                let [x, y, z] = slot.position;
                                format!("{x} {y} {z} {}", axis(slot.rotation))
                            })
                            .collect(),
                    )?,
                );
            }
            (Some(i), "setselfpowered", []) => {
                self.result
                    .devices
                    .get_mut(&i)
                    .ok_or("unknown power receiver")?
                    .powered = true
            }
            (Some(i), "getdamagelevel", []) if i == s.body => return Ok(Num(self.damage)),
            (Some(i), "setdamagelevel", [Num(n)]) => {
                self.result
                    .devices
                    .get_mut(&i)
                    .ok_or("unknown damage receiver")?
                    .damage = *n
            }
            (Some(i), "playthread", [Num(slot), Text(name)]) => {
                if name.eq_ignore_ascii_case("deploy")
                    && (i == s.body || Some(i) == self.result.station)
                {
                    let phase = usize::from(i != s.body);
                    self.result.end = Some((phase, self.config.duration[phase], i, *slot));
                }
                if name.eq_ignore_ascii_case("deploy") {
                    self.result.started.insert(i, self.result.time);
                }
            }
            (Some(i), "playaudio", [Num(_), Text(name)]) => {
                // The base scripts also request StationHumSound without defining it.
                let [x, y, z] = self.result.mounts.get(&i).copied().unwrap_or(s.origin);
                self.result
                    .audio
                    .push((V(x, y, z), name.to_ascii_lowercase()))
            }
            (Some(_), "mountimage", [Text(name), _, _]) => self.result.image = Some(name.clone()),
            (Some(_), "setbeacontype", [Text(_)]) | (Some(_), "setthreaddir", [_, _]) => {}
            (Some(i), "startfade", [Num(0.), Num(0.), hidden]) => {
                self.result.hidden.insert(i, hidden.truth());
            }
            (Some(_), "settarget", [Num(team)]) => self.result.beacon = Some(*team),
            (Some(i), "gettarget", []) if i == s.body => return Ok(Num(s.target as f32)),
            (Some(i), "gettarget", []) if self.result.devices.contains_key(&i) => {
                return Ok(Num(i as f32))
            }
            (Some(_), "setfrozenstate", [v]) if id == body => self.result.frozen = v.truth(),
            (Some(_), "settransform", [Text(matrix)]) => {
                self.result.shield_transform = Some(matrix.clone())
            }
            (Some(_), "close", []) => self.result.shield = false,
            (Some(_), "open", []) => self.result.shield = true,
            (None, "isobject", [v]) => return Ok(Num(u8::from(matches!(v, Object(_))) as f32)),
            (None, "settargetsensordata", [Num(t), Text(name)]) if *t == s.target as f32 => {
                self.result.sensor = name.clone()
            }
            (None, "messageclient", [Empty, _, _]) => {}
            _ => return Err(format!("unsupported deployment {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}

impl Native for Device {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(_), "getcontrollingclient", []) => return Ok(Num(0.)),
            (Some(_), "setpoweredstate", [flag]) => self.powered = flag.truth(),
            (Some(_), "setrechargerate" | "setenergylevel", [Num(value)]) => {
                self.fields.insert(name[3..].into(), Num(*value));
            }
            (Some(_), "cleartarget", []) => {
                self.fields.insert("target".into(), Empty);
            }
            (None, "settargetsensordata", [_, value]) => {
                self.fields.insert("sensordata".into(), value.clone());
            }
            (Some(_), "stopthread" | "pausethread" | "stopaudio", [_]) => {}
            _ => {
                return Err(format!(
                    "unsupported mobile power call {id:?}.{name} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}
impl Equipment {
    pub fn shutdown(&mut self, config: &Start, objects: &[u32]) -> Result<(), String> {
        let mut staged = self.devices.clone();
        for &id in objects {
            let dev = staged.get_mut(&id).ok_or("unknown mounted receiver")?;
            let (code, defaults) = config
                .shutdown
                .get(&dev.name)
                .ok_or("missing power script")?;
            let mut fields = defaults.clone();
            fields.put(id, "target", Num(id as f32));
            fields.put(id, "triggeredBy", Empty);
            code.run(dev, &mut fields, &[Object(STATION_DATA), Object(id)])?;
        }
        self.devices = staged;
        Ok(())
    }
    pub fn remove(&mut self, removed: &crate::combat::radius::vehicle::Removal) {
        self.devices.retain(|id, _| !removed.deleted(Some(*id)));
        if self.station.is_some_and(|id| removed.deleted(Some(id))) {
            self.trigger = None;
        }
    }

    pub fn motion(&self, id: u32) -> (u32, bool) {
        (
            self.started.get(&id).map_or(0, |t| self.time - t),
            self.hidden.get(&id).copied().unwrap_or(false),
        )
    }
    pub fn advance(
        &mut self,
        config: &Start,
        scene: &Scene,
        fields: &mut Fields,
        world: &collision::World,
        mut elapsed: u32,
    ) -> Result<(), String> {
        while let Some((phase, remaining, obj, slot)) = self.end.take() {
            if remaining > elapsed {
                self.end = Some((phase, remaining - elapsed, obj, slot));
                break;
            }
            self.time = self.time.saturating_add(remaining);
            elapsed -= remaining;
            let data = if phase == 0 { 1 } else { STATION_DATA };
            let mut host = Host {
                scene,
                config,
                world,
                models: &config.models,
                result: self,
                damage: 0.,
                matches: Vec::new(),
            };
            config.end[phase].run(&mut host, fields, &[Object(data), Object(obj), Num(slot)])?;
            self.ready = fields
                .get(scene.body, "fullyDeployed")
                .is_some_and(Val::truth)
                && self
                    .station
                    .is_some_and(|id| fields.get(id, "notDeployed").is_some_and(|v| !v.truth()));
        }
        self.time = self.time.saturating_add(elapsed);
        Ok(())
    }
}
