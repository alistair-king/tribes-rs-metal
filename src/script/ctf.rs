//! Offline Capture the Flag objective callbacks, isolated from other mode packages.
use super::events::{Action, Events};
use super::mission::FlagMount;
use super::{
    lex,
    load::body_end,
    mission::{field, group},
    runtime::{Fields, Native, Program, Val},
    Definitions,
};
use crate::collision::V;
use std::sync::Arc;
use std::{collections::BTreeMap, path::Path};
use Val::*;
mod actors;
mod ai;
pub(super) use ai::POLL_MS;
pub(super) fn range_goal(center: V, at: V, min: f32, max: f32) -> (V, f32) {
    let d = center - at;
    let flat = V(d.0, d.1, 0.);
    let axis = if flat.length() > 0. {
        flat * (1. / flat.length())
    } else {
        V(1., 0., 0.)
    };
    (at + axis * ((min + max) * 0.5), (max - min) * 0.5)
}
// AI client constructor at 0x46c967 initializes +0x89cc.
pub(super) const DETECT_MS: f32 = 6000.;
pub(super) mod chat;
pub(super) mod hud;
pub(super) mod inventory;
mod live;
pub mod voice;
pub use live::markers::Objective;
pub(super) mod nav;
pub(in crate::script) mod score;
pub(super) mod spawn;
mod turret;
pub(crate) use live::{Live, PulseContact};
pub(crate) const NAV_MAPS: &[&str] = &[
    "katabatic",
    "riverdance",
    "minotaur",
    "tombstone",
    "dusttodust",
    "beggarsrun",
    "sanctuary",
];
pub(crate) fn is_mission(bytes: &[u8]) -> bool {
    super::mission::supports(bytes, "CTF")
}
pub(crate) fn observer(bytes: &[u8]) -> Result<([f32; 3], f32), String> {
    let text = String::from_utf8_lossy(bytes);
    let tokens = lex(&text)?;
    for camera in super::mission::object_bodies(&tokens, "Camera")? {
        if field(camera, "dataBlock")?.eq_ignore_ascii_case("Observer") {
            let eye =
                crate::interior::vector(field(camera, "position")?).map_err(|e| e.to_string())?;
            let rotation = crate::shape::mission_rotation(field(camera, "rotation")?)
                .map_err(|e| e.to_string())?;
            let [x, y, _] = crate::shape::rotate(rotation, [0., 1., 0.]);
            return Ok((eye, x.atan2(y)));
        }
    }
    Err("missing observer camera".into())
}
const INVENTORY: u32 = 9;
const TRIGGER: u32 = 7000;
const GENERATOR: u32 = 8;
const BODY: u32 = 6000;
const LAST_BODY: u32 = BODY + crate::targets::LIMIT as u32 - 1;
const PEER: u32 = 5000;
const GAME: u32 = 1;
const ROOT: u32 = 2;
const DATA: u32 = 3;
const STAND_DATA: u32 = 4;
const PLAYER: u32 = 5;
const CLIENT: u32 = 6;
const ARMOUR: u32 = 7;
#[derive(Default, Clone)]
struct Host {
    weapon_requested: Option<u32>,
    items: Arc<inventory::Items>,
    chat: chat::Queue,
    power: Vec<crate::station::PowerStartup>,
    ai: ai::Scene,
    actors: Vec<actors::Peer>,
    stations: BTreeMap<u32, inventory::Pad>,
    sensors: Vec<(u32, u32, crate::Shape)>,
    sensor_data: BTreeMap<u32, (u32, String)>,
    turrets: BTreeMap<u32, turret::Mount>,
    generators: BTreeMap<u32, V>,
    repair_points: BTreeMap<u32, V>,
    damage_fraction: BTreeMap<u32, f32>,
    generator_states: BTreeMap<u32, (u8, crate::settings::static_damage::Condition)>,
    search: Vec<u32>,
    groups: spawn::Groups,
    colors: Vec<(u8, i32, String)>,
    masks: BTreeMap<(String, u8), i32>,
    loading: bool,
    children: BTreeMap<u32, Vec<u32>>,
    parent: BTreeMap<u32, u32>,
    blocks: BTreeMap<u32, u32>,
    transforms: BTreeMap<u32, String>,
    targets: BTreeMap<u32, BTreeMap<String, Val>>,
    markers: BTreeMap<u32, String>,
    next: u32,
    timers: Events,
    eval: Vec<Option<String>>,
    models: BTreeMap<u32, crate::Shape>,
    cycle: bool,
    mounted: bool,
    aim: V,
    velocity: V,
    bounds: String,
    center: V,
    releases: BTreeMap<u32, V>,
    area: [f32; 4],
    timeout: Option<u32>,
    seed: u32,
    dead: bool,
    image: Option<(String, Val, String)>,
    hidden: BTreeMap<u32, bool>,
    threads: BTreeMap<u32, (Val, bool)>,
    clips: BTreeMap<u32, String>,
    clock_sent: u64,
    requests: Vec<(Option<u32>, String, Vec<Val>)>,
    team: u32,
}
impl Host {
    fn path_distance(&self, feet: V, target: V) -> f32 {
        nav::path_distance(self.ai.graph.as_deref(), feet, target)
    }
    fn objective_asset(&self, id: u32) -> bool {
        self.blocks.contains_key(&id)
            || self.generators.contains_key(&id)
            || self.sensor_data.contains_key(&id)
            || self.turrets.contains_key(&id)
    }
    fn alloc(&mut self) -> u32 {
        self.next += 1;
        self.next
    }
    // The script searches the flag's immediate group. A nearby stand in a
    // different group is not a sibling.
    fn collect(
        &mut self,
        mut t: &[&str],
        team: u32,
        f: &mut Fields,
        depth: u32,
    ) -> Result<(), String> {
        if depth > 64 {
            return Err("CTF mission group nesting limit".into());
        }
        let parent = self.alloc();
        while let Some(i) = t.iter().position(|w| *w == "new") {
            t = &t[i..];
            let class = t.get(1).ok_or("missing mission class")?;
            let start = t
                .iter()
                .position(|w| *w == "{")
                .ok_or("missing object body")?;
            let end = start + body_end(&t[start..])?;
            let object_name = if start == 5 {
                t[3].trim_matches('"')
            } else {
                ""
            };
            let body = &t[start + 1..end];
            t = &t[end + 1..];
            if class.eq_ignore_ascii_case("SimGroup") {
                self.collect(body, team, f, depth + 1)?;
                continue;
            }
            let Ok(block) = field(body, "dataBlock") else {
                continue;
            };
            let objective_fields = |f: &mut Fields, id: u32| {
                for key in ["missionTypesList", "isUnderTerrain"] {
                    if let Ok(value) = field(body, key) {
                        f.put(id, key, Text(value.into()));
                    }
                }
            };
            if class.eq_ignore_ascii_case("Turret") {
                let id = self.alloc();
                self.turrets.insert(id, turret::Mount::read(block, body)?);
                f.put(
                    id,
                    "needsNoPower",
                    Num(field(body, "needsNoPower")
                        .is_ok_and(|s| s == "1" || s.eq_ignore_ascii_case("true"))
                        as u8 as f32),
                );
                f.put(id, "team", Num(team as f32));
                f.put(
                    id,
                    "nameTag",
                    Text(field(body, "nameTag").unwrap_or("").into()),
                );
                self.ai.name(id, object_name);
                objective_fields(f, id);
                continue;
            }
            if class.eq_ignore_ascii_case("StaticShape")
                && (block.eq_ignore_ascii_case("SensorLargePulse")
                    || block.eq_ignore_ascii_case("SensorMediumPulse"))
            {
                let vector =
                    |key| crate::interior::vector(field(body, key)?).map_err(|e| e.to_string());
                let id = self.alloc();
                let data = self.alloc();
                self.ai.name(id, object_name);
                objective_fields(f, id);
                self.sensor_data.insert(id, (data, block.into()));
                f.put(id, "team", Num(team as f32));
                f.put(
                    id,
                    "nameTag",
                    Text(field(body, "nameTag").unwrap_or("").into()),
                );
                self.sensors.push((
                    id,
                    team,
                    crate::Shape {
                        file: block.into(),
                        position: vector("position")?,
                        scale: vector("scale")?,
                        rotation: crate::shape::mission_rotation(field(body, "rotation")?)
                            .map_err(|e| e.to_string())?,
                    },
                ));
                continue;
            }
            if block.eq_ignore_ascii_case("GeneratorLarge") {
                let [x, y, z] =
                    crate::interior::vector(field(body, "position")?).map_err(|e| e.to_string())?;
                let id = self.alloc();
                self.generators.insert(id, V(x, y, z));
                f.put(
                    id,
                    "nameTag",
                    Text(field(body, "nameTag").unwrap_or("").into()),
                );
                self.ai.name(id, object_name);
                objective_fields(f, id);
                f.put(id, "team", Num(team as f32));
                continue;
            }
            let data = match block.to_ascii_lowercase().as_str() {
                "flag" if class.eq_ignore_ascii_case("item") => DATA,
                "exteriorflagstand" => STAND_DATA,
                "stationinventory" => INVENTORY,
                _ => continue,
            };
            let id = self.alloc();
            if data == INVENTORY {
                self.stations.insert(id, Default::default());
                f.put(
                    id,
                    "nameTag",
                    Text(field(body, "nameTag").unwrap_or("").into()),
                );
                f.put(id, "trigger", Object(TRIGGER + id));
            }
            self.ai.name(id, object_name);
            objective_fields(f, id);
            self.parent.insert(id, parent);
            self.children.entry(parent).or_default().push(id);
            self.blocks.insert(id, data);
            f.put(id, "team", Num(team as f32));
            for key in ["resetPos", "respawnTime"] {
                if let Ok(value) = field(body, key) {
                    f.put(id, key, Text(value.into()));
                }
            }
            let pos = field(body, "position")?;
            let point = crate::interior::vector(pos).map_err(|e| e.to_string())?;
            self.models.insert(
                id,
                crate::Shape {
                    position: point,
                    rotation: crate::shape::mission_rotation(field(body, "rotation")?)
                        .map_err(|e| e.to_string())?,
                    scale: crate::interior::vector(field(body, "scale")?)
                        .map_err(|e| e.to_string())?,
                    file: String::new(),
                },
            );
            let [x, y, z, a] =
                crate::interior::vector(field(body, "rotation")?).map_err(|e| e.to_string())?;
            self.transforms
                .insert(id, format!("{pos} {x} {y} {z} {}", a.to_radians()));
        }
        Ok(())
    }
}
impl Native for Host {
    fn script_call(&mut self, name: &str, args: &[Val]) {
        if let ("shapebase::cycleweapon", [Object(id), ..]) = (name, args) {
            if (BODY..=LAST_BODY).contains(id) {
                self.actors[(*id - BODY) as usize].purchased = true;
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
        if (id == PLAYER || (BODY..=LAST_BODY).contains(&id))
            && args.is_empty()
            && matches!(
                name,
                "getenergypercent" | "getdamagepercent" | "gettransform"
            )
        {
            if let Some(value) = fields.get(id, name) {
                return Ok(value.clone());
            }
        }
        if name == "getworldboxcenter" && args.is_empty() {
            if let Some(shape) = self
                .turrets
                .get(&id)
                .map(|t| &t.base)
                .or_else(|| self.sensors.iter().find(|s| s.0 == id).map(|s| &s.2))
            {
                let [x, y, z] = shape.position;
                return Ok(crate::script::runtime::vector_text(V(x, y, z)));
            }
        }
        if let Some((data, _)) = self.sensor_data.get(&id) {
            match (name, args) {
                ("getdatablock", []) => return Ok(Object(*data)),
                ("getclassname", []) => return Ok(Text("StaticShape".into())),
                ("getcontrollingclient", []) => return Ok(Num(0.)),
                _ => {}
            }
        }
        if let Some(turret) = self.turrets.get_mut(&id) {
            match (name, args) {
                ("schedule", [Num(delay), Text(method)])
                    if turret.deployed && method.eq_ignore_ascii_case("delete") =>
                {
                    return self.timers.schedule(*delay, Action::CtfDeleteTurret(id))
                }
                ("getdatablock", []) => return Ok(Object(turret.data)),
                ("getcontrollingclient", []) => return Ok(Num(0.)),
                ("getclassname", []) => return Ok(Text("Turret".into())),
                ("isenabled", []) => return Ok(Num(turret.enabled as u8 as f32)),
                ("ispowered", []) => return Ok(Num(turret.powered as u8 as f32)),
                ("cleartarget", []) => {
                    turret.target = None;
                    return Ok(Empty);
                }
                ("getmuzzlepoint", [Num(0.)]) => return Ok(Vector(turret.muzzle)),
                ("getmountedimage", [Num(0.)]) => return Ok(Object(turret.image)),
                ("isvalidtarget", [Object(other)]) => {
                    return Ok(Num(turret.valid.contains(other) as u8 as f32))
                }
                ("settargetobject", [Object(other)]) => {
                    turret.target = Some(*other);
                    return Ok(Empty);
                }
                _ => {}
            }
            if let ("mountimage", [image, Num(0.), _]) = (name, args) {
                turret.barrel = image.text()?;
                return Ok(Num(1.));
            }
        }
        if matches!(name, "getclassname" | "getname") && args.is_empty() {
            if let Some((_, block)) = self.sensor_data.values().find(|(data, _)| *data == id) {
                return Ok(Text(if name == "getclassname" {
                    "StaticShapeData".into()
                } else {
                    block.clone()
                }));
            }
            if let Some(t) = self.turrets.values().find(|t| t.data == id) {
                return Ok(Text(if name == "getclassname" {
                    "TurretData".into()
                } else {
                    t.block.clone()
                }));
            }
        }
        if let Some(item) = self.items.name(id) {
            match name {
                "getclassname" if item.eq_ignore_ascii_case("MineDeployed") => {
                    return Ok(Text("ItemData".into()))
                }
                "getname" => return Ok(Text(item.into())),
                "getid" => return Ok(Object(id)),
                "oninventory" => return Ok(Empty),
                _ => {}
            }
        }
        if (id == ARMOUR || (inventory::SUIT..=12).contains(&id)) && name == "oninventory" {
            return Ok(Empty);
        }
        if (BODY..BODY + self.actors.len() as u32).contains(&id) {
            let actor = &mut self.actors[(id - BODY) as usize];
            match (name, args) {
                ("getdatablock", []) => {
                    return Ok(Object(
                        inventory::SUIT + actor.suit.unwrap_or(actor.state.armour) as u32,
                    ))
                }
                ("getarmorsize", []) => {
                    return Ok(Text(
                        inventory::SIZES[actor.suit.unwrap_or(actor.state.armour)].into(),
                    ))
                }
                ("setarmor", [Text(size)]) => {
                    actor.suit = Some(
                        inventory::SIZES
                            .iter()
                            .position(|s| s.eq_ignore_ascii_case(size))
                            .ok_or("invalid AI armour")?,
                    );
                    return Ok(Empty);
                }
                _ => {}
            }
        }
        if id == PLAYER || (BODY..BODY + self.actors.len() as u32).contains(&id) {
            match (name, args) {
                ("getclassname", []) => return Ok(Text("Player".into())),
                ("setimageammo", [slot, amount]) => {
                    fields.put(id, &format!("imageAmmo[{}]", slot.text()?), amount.clone());
                    return Ok(Empty);
                }
                ("getmountedimage", [slot]) => {
                    let Some(key) = inventory::mount_key(fields, slot) else {
                        return Ok(Num(0.));
                    };
                    return Ok(fields
                        .get(id, key)
                        .and_then(|v| self.items.image(v))
                        .unwrap_or(Num(0.)));
                }
                ("mountimage", [Text(image), slot]) => {
                    let Some(key) = inventory::mount_key(fields, slot) else {
                        return Ok(Num(0.));
                    };
                    let item = Text(self.items.field(image, "item").text()?.to_ascii_lowercase());
                    if key == "selectedWeapon" {
                        self.weapon_requested = Some(id);
                    }
                    fields.put(id, key, item);
                    return Ok(Num(1.));
                }
                ("getmountslot", [image]) => {
                    for (key, slot) in inventory::SLOTS {
                        if let Some(Text(item)) = fields.get(id, key) {
                            if self.items.field(item, "image") == *image {
                                return fields
                                    .global_value(slot)
                                    .cloned()
                                    .ok_or("missing inventory slot".into());
                            }
                        }
                    }
                    return Ok(Num(-1.));
                }
                ("unmountimage", [slot]) => {
                    if let Some(key) = inventory::mount_key(fields, slot) {
                        fields.put(id, key, Empty);
                        return Ok(Num(1.));
                    }
                }
                _ => {}
            }
        }
        if id >= ai::FIRST && name == "setweight" {
            if let [weight] = args {
                fields.put(id, "taskWeight", weight.clone());
                return Ok(Empty);
            }
        }
        if id >= ai::FIRST && name == "delete" {
            fields.take_object(id);
        }
        // Equip publishes the local panels together once the script has
        // finished assigning slots, amounts and the mounted image.
        if id == CLIENT || (PEER..PEER + self.actors.len() as u32).contains(&id) {
            match (name, args) {
                ("clearbackpackicon", []) | ("setinventoryhuditem", [_, _, _]) => return Ok(Empty),
                ("setbackpackhuditem" | "setweaponshudammo" | "setinventoryhudamount", [_, _])
                | ("setammohudcount", [_]) => return Ok(Empty),
                ("setweaponshuditem", [_, _, _]) => return Ok(Empty),
                _ => {}
            }
        }
        if (PEER..PEER + self.actors.len() as u32).contains(&id) {
            match (name, args) {
                ("settargetobject", [Object(asset), range, Text(action)])
                    if action.eq_ignore_ascii_case("Repair")
                        && self.repair_points.contains_key(asset) =>
                {
                    self.ai.objects.insert(id, *asset);
                    self.ai.repair_ranges.insert(id, range.number()?);
                    return Ok(Empty);
                }
                ("settargetobject", [Num(-1.)]) => {
                    self.ai.repair_ranges.remove(&id);
                    self.ai.objects.remove(&id);
                    return Ok(Empty);
                }
                ("settargetobject", [Object(mine)]) if self.ai.mines.contains_key(mine) => {
                    self.ai.objects.insert(id, *mine);
                    return Ok(Empty);
                }
                ("getsensorgroup", []) => {
                    return Ok(Num(self.actors[(id - PEER) as usize].state.team as f32))
                }
                // Stock AI client constructor at 0x46c967 initialises +0x89cc.
                ("getdetectperiod", []) => return Ok(Num(DETECT_MS)),
                ("clearstep", []) => {
                    self.ai.goals.remove(&id);
                    self.ai.idle.remove(&id);
                    self.ai.engaging.remove(&id);
                    return Ok(Empty);
                }
                ("haslostoclient" | "getclientlostime", [Text(other)]) => {
                    if let Some(other) = self.named_receiver(other) {
                        return self.call_method(id, name, &[Object(other)], fields);
                    }
                }
                ("haslostoclient", [Object(other)]) => {
                    return Ok(Num(self.ai.visible.contains(&(id, *other)) as u8 as f32))
                }
                ("getclientlostime", [Object(other)]) => {
                    return Ok(Num(self
                        .ai
                        .seen
                        .get(&(id, *other))
                        .map_or(i32::MAX as f32, |when| {
                            self.timers.now_ms().saturating_sub(*when) as f32
                        })))
                }
                ("setweaponinfo", [Text(projectile), preferred, range, ..]) => {
                    fields.put(id, "weaponProjectile", Text(projectile.clone()));
                    fields.put(id, "weaponPreferred", preferred.clone());
                    fields.put(id, "weaponRange", range.clone());
                    return Ok(Empty);
                }

                // Offline practice has no difficulty selector. Use midpoint skill.
                ("getskilllevel", []) => return Ok(Num(0.5)),
                ("getvictimcorpse", []) => {
                    return Ok(self
                        .ai
                        .victims
                        .get(&id)
                        .map_or(Num(-1.), |(body, _)| Object(*body)))
                }
                ("getvictimtime", []) => {
                    return Ok(Num(self
                        .ai
                        .victims
                        .get(&id)
                        .map_or(0., |(_, ms)| *ms as f32)))
                }
                ("getengagetarget", []) => {
                    return Ok(self.ai.targets.get(&id).copied().map_or(Num(-1.), Object))
                }
                ("setengagetarget" | "stepengage", [target]) => {
                    let other = target.number()? as u32;
                    if other == CLIENT || (PEER..PEER + self.actors.len() as u32).contains(&other) {
                        self.ai.targets.insert(id, other);
                        if name == "stepengage" {
                            self.ai.idle.remove(&id);
                            self.ai.goals.remove(&id);
                            self.ai.engaging.insert(id);
                        }
                    } else {
                        self.ai.targets.remove(&id);
                        self.ai.engaging.remove(&id);
                    }
                    return Ok(Empty);
                }
                ("isaicontrolled", []) => {
                    return Ok(Num(
                        u8::from(!self.actors[(id - PEER) as usize].human) as f32
                    ))
                }
                ("aimat", [_, _]) => return Ok(Num(0.)),
                ("getstepname", []) => {
                    return Ok(Text(
                        if self.ai.engaging.contains(&id) {
                            "AIStepEngage"
                        } else if self.ai.idle.contains(&id) {
                            "AIStepIdlePatrol"
                        } else {
                            "AIStepMove"
                        }
                        .into(),
                    ))
                }
                ("steprangeobject", [station, _, low, high]) => {
                    self.ai.engaging.remove(&id);
                    let target = station.number()? as u32;
                    let at = self
                        .ai
                        .mines
                        .get(&target)
                        .copied()
                        .or_else(|| self.stations.get(&target).map(|s| s.trigger))
                        .or_else(|| self.repair_points.get(&target).copied())
                        .ok_or("missing range object")?;
                    let actor = self.actors[(id - PEER) as usize].state;
                    self.ai.goals.insert(
                        id,
                        range_goal(actor.center, at, low.number()?, high.number()?),
                    );
                    return Ok(Empty);
                }
                ("getstepstatus", []) if self.ai.engaging.contains(&id) => {
                    let active = self
                        .ai
                        .targets
                        .get(&id)
                        .is_some_and(|other| self.ai.visible.contains(&(id, *other)));
                    return Ok(Text(if active { "InProgress" } else { "Finished" }.into()));
                }
                ("getstepstatus", []) => {
                    let actor = self.actors[(id - PEER) as usize].state;
                    let done = self.ai.goals.get(&id).is_none_or(|(p, r)| {
                        let d = *p - actor.center;
                        d.0.hypot(d.1) <= *r
                    });
                    return Ok(Text(if done { "Finished" } else { "InProgress" }.into()));
                }
                ("stop", []) => {
                    self.ai.engaging.remove(&id);
                    self.ai.goals.remove(&id);
                    return Ok(Empty);
                }
                ("stepidle", [_]) => {
                    self.ai.engaging.remove(&id);
                    self.ai.idle.insert(id);
                    self.ai.goals.remove(&id);
                    return Ok(Empty);
                }
                ("stepmove", [pos, tolerance]) => {
                    self.ai.engaging.remove(&id);
                    self.ai.idle.remove(&id);
                    self.ai.goals.insert(
                        id,
                        (super::runtime::position_operand(pos)?, tolerance.number()?),
                    );
                    return Ok(Empty);
                }
                ("getpathdistance", [pos]) => {
                    if matches!(pos, Empty) || matches!(pos,Text(s) if s.is_empty()) {
                        return Ok(Num(-1.));
                    }
                    let target = super::runtime::position_operand(pos)
                        .map_err(|e| format!("{e} for path to {pos:?}"))?;
                    let actor = self.actors[(id - PEER) as usize].state;
                    if target == actor.center {
                        return Ok(Num(0.));
                    }
                    let feet = actor.center - V(0., 0., actor.half.2);
                    return Ok(Num(self.path_distance(feet, target)));
                }
                ("addtask", [Text(task)]) if task.ends_with("task") => {
                    let handle = self.ai.task(task)?;
                    self.ai
                        .defaults
                        .entry(id)
                        .or_default()
                        .insert(task.clone(), handle);
                    return Ok(Object(handle));
                }
                ("addtask", [Text(task)])
                    if task.eq_ignore_ascii_case("AITouchObject")
                        || task.eq_ignore_ascii_case("AIDefendLocation")
                        || task.eq_ignore_ascii_case("AIRepairObject") =>
                {
                    return Ok(Object(self.ai.task(task)?))
                }
                ("removetask", [Object(task)]) if *task >= ai::FIRST => {
                    if let Some(callback) = self.ai.on_remove(*task) {
                        callback.run(self, fields, &[Object(*task), Object(id)])?;
                    }
                    self.ai.idle.remove(&id);
                    self.ai.goals.remove(&id);
                    fields.take_object(*task);
                    return self.ai.call(*task, "delete", &[]);
                }
                _ => {}
            }
        }
        if id >= ai::FIRST && name == "sortbyweight" {
            self.ai.sort(id, fields)?;
            return Ok(Empty);
        }
        self.call(Some(id), name, args)
    }
    fn named_receiver(&self, name: &str) -> Option<u32> {
        if let Some(id) = self.items.id(name) {
            return Some(id);
        }
        let id = name.parse().ok()?;
        (id == CLIENT
            || (PEER..PEER + self.actors.len() as u32).contains(&id)
            || self.stations.contains_key(&id))
        .then_some(id)
    }
    fn method_table(&self, id: u32) -> u32 {
        if (BODY..BODY + self.actors.len() as u32).contains(&id) {
            PLAYER
        } else if let Some(item) = self.items.name(id) {
            self.items
                .field(item, "classname")
                .text()
                .ok()
                .and_then(|name| inventory::class(&name))
                .unwrap_or(id)
        } else if id >= ai::FIRST {
            self.ai.table(id)
        } else {
            id
        }
    }
    fn lookup(&self, k: &str) -> Result<Val, String> {
        match k {
            _ if k.starts_with("$deathmessage") || k.starts_with("$damagetypetext[") => Ok(Empty),
            _ if k.starts_with("$objectiveq[") => Ok(Empty),
            _ if k.starts_with("ai") && k.ends_with("task") => Ok(Text(k.into())),
            _ if k.starts_with("aio") => Ok(Text(k.into())),
            "$host::tournamentmode" | "$host::usecustomskins" => Ok(Empty),
            _ if k.starts_with("$chattable[") || k.starts_with("$aimsgthread") => Ok(Empty),
            "$host::floodprotectionenabled" | "$aidisablechatresponse" => Ok(Empty),
            "spamreset" | "spammessagetimeout" => Ok(Text(k.into())),
            "generatorlarge"
            | "sensormediumpulse"
            | "sensorlargepulse"
            | "stationinventory"
            | "turretbaselarge"
            | "stationvehicle"
            | "solarpanel"
            | "sentryturret"
            | "turretdeployedwallindoor"
            | "turretdeployedfloorindoor"
            | "turretdeployedceilingindoor"
            | "turretdeployedoutdoor"
            | "deployedstationinventory"
            | "deployedmotionsensor"
            | "deployedpulsesensor"
            | "audioclosest3d"
            | "scoutvehicle"
            | "assaultvehicle"
            | "mobilebasevehicle"
            | "scoutflyer"
            | "bomberflyer"
            | "hapcflyer"
            | "weight"
            | "level"
            | "bump"
            | "objective"
            | "aidefendlocation"
            | "airepairobject"
            | "itemdataname"
            | "aitouchobject"
            | "armor"
            | "flagimage"
            | "flagreturn"
            | "resetdontscoretimer"
            | "showstalematetargets"
            | "beginstalemate"
            | "hidestalematetargets"
            | "eval" => Ok(Text(k.into())),
            k if deployment_key(k) => Ok(Text(k.into())),
            "$host::timelimit" | "$countdownstarted" | "$previousmissiontype" => Ok(Empty),
            "count" => Ok(Text(k.into())),
            "spawnsphere"
            | "simgroup"
            | "$matchstarted"
            | "$typemasks::gamebaseobjecttype"
            | "$typemasks::itemobjecttype"
            | "$typemasks::staticshapeobjecttype"
            | "$typemasks::vehicleobjecttype" => self.groups.lookup(k),
            "$testcheats" => Ok(Num(0.)),
            "laserrifle" | "targetinglaser" | "energypack" => Ok(Text(k.into())),
            "ammopack" => Ok(Object(inventory::AMMO)),
            "$typemasks::terrainobjecttype" => Ok(Num(crate::collision::TERRAIN as f32)),
            "$typemasks::interiorobjecttype" => Ok(Num(crate::collision::INTERIOR as f32)),
            "$typemasks::playerobjecttype" => Ok(Num(crate::collision::PLAYER_MASK as f32)),
            _ if k.starts_with("$aiequipmentset[") || k.starts_with("$invbanlist[") => Ok(Empty),
            "$currentmissiontype" => Ok(Text("CTF".into())),
            "$missiontypedisplayname" => Ok(Text("Capture the Flag".into())),
            "$missiondisplayname" | "$servername" => Ok(Empty),
            "$missionrunning" => Ok(Num(1.)),
            "$logechoenabled" => Ok(Empty),
            _ if k.starts_with("$flagreturntimer[") => Ok(Empty),
            "ctfgame" => Ok(Object(GAME)),
            _ if self.items.id(k).is_some() => Ok(Text(k.into())),
            _ => Err(format!("unknown CTF identifier {k}")),
        }
    }
    fn field(&self, o: &Val, k: &str) -> Result<Val, String> {
        if let Object(id) = o {
            if let Some(name) = self.items.name(*id) {
                return Ok(self.items.field(name, k));
            }
        }
        match (o, k) {
            (Text(item), key) if self.items.id(item).is_some() => Ok(self.items.field(item, key)),
            (Object(BODY..=LAST_BODY), "thrownchargeid") => Ok(Empty),
            (Object(PLAYER | BODY..=LAST_BODY), key)
                if key.starts_with("inv[") || key.starts_with("weaponslot") =>
            {
                Ok(Empty)
            }
            (Object(id), "iscorpse") if self.ai.drops.contains_key(id) => Ok(Num(0.)),
            (Object(id), "sourceobject") if self.ai.mines.contains_key(id) => Ok(Object(PLAYER)),
            (Object(id), _) if *id >= ai::FIRST => Ok(self.ai.field(*id, k)),
            (Object(id), "resetpos" | "respawntime")
                if self.blocks.contains_key(id) || self.children.contains_key(id) =>
            {
                Ok(Empty)
            }
            (Object(id), "missiontypeslist" | "isunderterrain") if self.objective_asset(*id) => {
                Ok(Empty)
            }
            (Object(id @ BODY..=LAST_BODY), "position") => {
                let s = self.actors[(*id - BODY) as usize].state;
                Ok(super::runtime::vector_text(s.center - V(0., 0., s.half.2)))
            }
            (Object(id), "position") if self.models.contains_key(id) => {
                let transform = self.transforms.get(id).ok_or("missing flag position")?;
                Ok(Text(
                    transform
                        .split_whitespace()
                        .take(3)
                        .collect::<Vec<_>>()
                        .join(" "),
                ))
            }
            (Object(ARMOUR | inventory::SUIT..=inventory::AMMO), key)
                if key.starts_with("max[") =>
            {
                Ok(Num(0.))
            }
            (Object(inventory::SUIT..=12), "classname") => Ok(Text("Armor".into())),
            (Object(ARMOUR), "classname") => Ok(Text("Armor".into())),
            (Object(id), _) if (*id >= PEER && *id < PEER + self.actors.len() as u32) => Ok(Empty),
            (Object(PLAYER), "team") => Ok(Num(self.team as f32)),
            (
                Object(id),
                "lastprojectile" | "soiledbyenemyrepair" | "wasdisabled" | "lastdamagedbyteam",
            ) if self.stations.contains_key(id)
                || self.sensor_data.contains_key(id)
                || self.turrets.contains_key(id)
                || self.generators.contains_key(id) =>
            {
                Ok(Empty)
            }
            (Object(CLIENT), _)
            | (Object(PLAYER | BODY..=LAST_BODY), "holdingflag")
            | (Object(GAME), "stalemateschedule") => Ok(Empty),
            (Object(id), "isteamskinned") if self.blocks.contains_key(id) => Ok(Empty),
            _ => Err(format!("unknown CTF field {o:?}.{k}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        let name = class.text()?;
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "aiobjective" | "aiobjectiveq" | "cannedchatitem"
        ) || (name.eq_ignore_ascii_case("simset")
            && fields
                .get("__name")
                .is_some_and(|v| v.text().is_ok_and(|s| s.starts_with("AI"))))
        {
            return self.ai.create(&name, fields);
        }
        if matches!(
            class.text()?.to_ascii_lowercase().as_str(),
            "simset" | "simgroup"
        ) {
            return self.groups.create(class, fields);
        }
        if !class.text()?.eq_ignore_ascii_case("MissionMarker")
            || !fields
                .get("datablock")
                .ok_or("missing marker type")?
                .text()?
                .eq_ignore_ascii_case("FlagMarker")
        {
            return Err("invalid CTF marker".into());
        }
        let id = self.alloc();
        self.markers.insert(
            id,
            fields
                .get("position")
                .ok_or("missing waypoint position")?
                .text()?,
        );
        Ok(Object(id))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "isobject", [Object(id @ ai::MINE..)]) => {
                return Ok(Num(self.ai.mines.contains_key(id) as u8 as f32))
            }
            (Some(id), "getworldboxcenter", []) if self.ai.mines.contains_key(&id) => {
                return Ok(Vector(self.ai.mines[&id]))
            }
            (Some(id), "getdatablock", []) if self.ai.mines.contains_key(&id) => {
                return Ok(Object(
                    self.items
                        .id("MineDeployed")
                        .ok_or("missing mine datablock")?,
                ))
            }
            (None, "isobject", [Object(id @ ai::LOOT..)]) => {
                return Ok(Num(self.ai.drops.contains_key(id) as u8 as f32))
            }
            (Some(id), "ishidden", []) if self.ai.drops.contains_key(&id) => return Ok(Num(0.)),
            (Some(id), "getworldboxcenter", []) if self.ai.drops.contains_key(&id) => {
                return Ok(Vector(self.ai.drops[&id].0))
            }
            (Some(id), "getdatablock", []) if self.ai.drops.contains_key(&id) => {
                return Ok(Object(
                    self.items
                        .id(self.ai.drops[&id].1)
                        .ok_or("missing dropped item datablock")?,
                ))
            }
            (None, "containerraycast", [from, to, mask, Num(0.)])
                if mask.number()? as u32
                    == crate::collision::TERRAIN | crate::collision::INTERIOR =>
            {
                let ray = (
                    super::runtime::as_vector(from)?,
                    super::runtime::as_vector(to)?,
                );
                return Ok(Num(self.ai.blocked.contains(&ray) as u8 as f32));
            }
            (Some(id @ ai::FIRST..), key, args) => return self.ai.call(id, key, args),
            (Some(id), "gettype" | "getclassname", [])
                if id == CLIENT || (PEER..PEER + self.actors.len() as u32).contains(&id) =>
            {
                return Ok(if name == "gettype" {
                    Num(0.)
                } else {
                    Text("GameConnection".into())
                })
            }
            (Some(CLIENT), "getcontrolobject", []) => return Ok(Object(PLAYER)),
            (Some(id), "getcontrolobject", [])
                if (PEER..PEER + self.actors.len() as u32).contains(&id) =>
            {
                return Ok(Object(BODY + id - PEER))
            }
            (Some(CLIENT), "isaicontrolled", []) => return Ok(Num(0.)),
            (None, "addtaggedstring", [Text(tag)]) if tag.starts_with("Chat") => {
                return Ok(self.chat.intern(tag))
            }
            (None, "addtaggedstring", [value]) => return Ok(value.clone()),
            (None, "gettaggedstring", [Text(tag)]) if tag.starts_with('#') => {
                return self.chat.resolve(tag)
            }
            (None, "removetaggedstring", [_])
            | (None, "cannedchatitems.add", [_])
            | (None, "servercmdplayanim", _) => {}
            (None, "schedule", [Num(ms), Object(GAME), Text(method), Num(left)])
                if method.eq_ignore_ascii_case("notifyMatchEnd") =>
            {
                return self
                    .timers
                    .schedule(*ms, Action::MatchWarning(*left as u32));
            }
            (None, "schedule", [ms, Num(0.), Text(method), thread])
                if method.eq_ignore_ascii_case("AIProcessMessageTable") =>
            {
                return self
                    .timers
                    .schedule(ms.number()?, Action::CtfRadio(thread.number()? as u32))
            }
            (Some(id @ (CLIENT | PEER)), "schedule", [delay, Text(method)])
                if matches!(method.as_str(), "spamreset" | "spammessagetimeout") =>
            {
                return self.timers.schedule(
                    delay.number()?,
                    Action::CtfChatTimer(id, method == "spamreset"),
                );
            }
            (None, "commandtoclient", [Object(CLIENT | PEER), Text(cmd), ..])
                if cmd.eq_ignore_ascii_case("ChatMessage") =>
            {
                self.requests
                    .push((None, "chatmessage".into(), args.to_vec()));
            }
            (None, "commandtoclient", [Object(CLIENT), Text(cmd), args @ ..])
                if cmd.eq_ignore_ascii_case("CannedChatMessage") =>
            {
                self.chat.radio.push(args.to_vec())
            }
            (None, "playtargetaudio", [Object(body), Text(clip), Text(description), _])
                if description.eq_ignore_ascii_case("AudioClosest3d") =>
            {
                self.chat.audio.insert(*body, clip.to_ascii_lowercase());
            }
            (None, "schedule", [Num(ms), Object(client), Text(command), args @ ..])
                if (PEER..PEER + self.actors.len() as u32).contains(client) =>
            {
                return self
                    .chat
                    .schedule(&mut self.timers, *ms, *client, command, args)
            }
            (Some(GAME), "aichoosegameobjective", [Object(id)])
                if (PEER..PEER + self.actors.len() as u32).contains(id) =>
            {
                self.ai.pending.push(*id)
            }
            (None, "aigetpathdistance", [from, to]) => {
                return Ok(Num(self.path_distance(
                    super::runtime::position_operand(from)?,
                    super::runtime::position_operand(to)?,
                )))
            }
            (None, "aihumanhascontrol", _) => return Ok(Num(0.)),
            (None, "aireleasehumancontrol", _) => {}
            (None, "missioncleanup.add", [Object(ai::FIRST..)]) => {}
            (None, "nametoid", [Text(path)]) if self.ai.find(path).is_some() => {
                return Ok(Object(self.ai.find(path).unwrap()))
            }
            (None, "isobject", [Text(name)]) => {
                return Ok(Num(
                    (self.ai.find(name).is_some() || self.named_receiver(name).is_some()) as u8
                        as f32,
                ))
            }
            (Some(inventory::AMMO), "getname", []) => return Ok(Text("AmmoPack".into())),
            (Some(INVENTORY), "getname", []) => return Ok(Text("StationInventory".into())),
            (Some(id), "isdisabled", []) if self.stations.contains_key(&id) => {
                return Ok(Num(self.stations[&id].disabled as u8 as f32))
            }
            (Some(id), "isenabled", []) if self.stations.contains_key(&id) => {
                return Ok(Num(!self.stations[&id].disabled as u8 as f32))
            }
            (Some(id), "ispowered", []) if self.stations.contains_key(&id) => {
                return Ok(Num(self.stations[&id].powered as u8 as f32))
            }
            (Some(id), "getworldboxcenter", [])
                if id >= TRIGGER && self.stations.contains_key(&(id - TRIGGER)) =>
            {
                return Ok(super::runtime::vector_text(
                    self.stations[&(id - TRIGGER)].trigger,
                ))
            }
            (Some(id), "getname", []) if self.objective_asset(id) => return Ok(self.ai.label(id)),
            (Some(id), "setname", [Text(name)]) if self.objective_asset(id) => {
                self.ai.name(id, name)
            }
            (Some(id), "getworldboxcenter", []) if self.blocks.contains_key(&id) => {
                return Ok(crate::script::runtime::vector_text(
                    crate::script::runtime::position_operand(&Text(self.transforms[&id].clone()))?,
                ))
            }
            (None, "error", [_]) => {}
            (None, "aislicerinit" | "installnavthreats" | "navdetectforcefields", []) => {
                self.requests.push((id, name.into(), args.to_vec()))
            }
            (None, "detag" | "gettaggedstring", [v]) => return Ok(v.clone()),
            (Some(GAME), "setupclienthuds", [Object(CLIENT)]) => {} // Loaded once by settings::equipment::weapons.
            (None, "commandtoclient", _) | (Some(CLIENT), "setcontrolobject", _) => {
                self.requests.push((id, name.into(), args.to_vec()))
            }
            (
                None,
                "schedule",
                [Num(ms), Object(CLIENT), Text(method), Object(CLIENT), Text(tag)],
            ) if method.eq_ignore_ascii_case("updateScoreHudThread")
                && tag.eq_ignore_ascii_case("scoreScreen") =>
            {
                return self.timers.schedule(*ms, Action::CtfScores)
            }
            (None, "getsimtime", []) => return Ok(Num(self.timers.now_ms() as f32)),
            (Some(GAME), "getid", []) => return Ok(Object(GAME)),
            (None, "aisystemenabled", [on]) => self.ai.enabled = on.truth(),
            (None, "clientgroup.getcount", []) => {
                return Ok(Num(if self.loading {
                    0.
                } else {
                    1. + self.actors.len() as f32
                }))
            }
            (Some(10000..), _, _)
            | (None, "nametoid" | "setsensorgroupcount", _)
            | (None, "missioncleanup.add", [Object(10000..)]) => {
                return self.groups.call(id, name, args)
            }
            (None, "setsensorgroupcolor", [Num(team), mask, Text(color)]) => {
                self.colors.push((*team as u8, mask.bits()?, color.clone()))
            }
            (
                None,
                "setsensorgroupalwaysvismask"
                | "setsensorgroupfriendlymask"
                | "settargetfriendlymask",
                [Num(team), mask],
            ) => {
                self.masks.insert((name.into(), *team as u8), mask.bits()?);
            }
            (Some(ROOT), "clearpower", []) => self.power.push(crate::station::PowerStartup::Clear),
            (Some(ROOT), "powerinit", [count]) => self
                .power
                .push(crate::station::PowerStartup::Init(count.number()?)),

            (None, "schedule", [Num(ms), Num(0.), Text(method), Num(team)])
                if method.eq_ignore_ascii_case("checkVehicleCamping") =>
            {
                return self.timers.schedule(*ms, Action::CtfCamp(*team as u32))
            }
            (None, "initcontainerradiussearch", [point, Num(radius), Num(mask)]) => {
                self.radius(point, *radius, *mask as u32)?
            }
            (None, "containersearchnext", []) => {
                return Ok(self.search.pop().map_or(Num(0.), Object))
            }
            (None, "clientgroup.getobject", [Empty]) => return Ok(Object(CLIENT)),
            (None, "clientgroup.getobject", [Num(i)])
                if *i >= 0. && *i <= self.actors.len() as f32 =>
            {
                return Ok(Object(if *i == 0. {
                    CLIENT
                } else {
                    PEER + *i as u32 - 1
                }))
            }
            (Some(id), "ishidden" | "getdamagepercent", [])
                if self.generators.contains_key(&id)
                    || self.turrets.contains_key(&id)
                    || self.sensor_data.contains_key(&id)
                    || self.stations.contains_key(&id) =>
            {
                return Ok(Num(if name == "ishidden" {
                    0.
                } else {
                    self.damage_fraction.get(&id).copied().unwrap_or_default()
                }))
            }
            (Some(id), "getdamagestate", []) if self.generators.contains_key(&id) => {
                return Ok(self
                    .generator_states
                    .get(&id)
                    .copied()
                    .unwrap_or_default()
                    .1
                    .value())
            }
            (Some(id), "getworldboxcenter", []) if self.generators.contains_key(&id) => {
                return Ok(crate::script::runtime::vector_text(self.generators[&id]))
            }
            (Some(GENERATOR), "getname", []) => return Ok(Text("GeneratorLarge".into())),
            (Some(id), "getdatablock", []) if self.generators.contains_key(&id) => {
                return Ok(Object(GENERATOR))
            }
            (None, "defaultgame::gameover", [Object(GAME)]) => {
                self.requests.push((id, name.into(), args.to_vec()))
            }
            (None, "echo", _) => {}
            (None, "findnextcyclemission", []) => return Ok(Text("Current".into())),
            (None, "loadmission", [Text(m), Text(mode)]) if m == "Current" && mode == "CTF" => {
                self.cycle = true
            }
            (Some(id @ BODY..=LAST_BODY), key, args) => {
                return self
                    .actors
                    .get_mut((id - BODY) as usize)
                    .ok_or("missing flag actor")?
                    .call(id, key, args)
            }
            (None, "istargetvisible", [Object(target), _]) => {
                return Ok(Num((*target != PLAYER || !self.ai.concealed) as u8 as f32))
            }
            (None, "gettargetsensorgroup", [Num(id)])
                if self.turrets.contains_key(&(*id as u32)) =>
            {
                return Ok(Num(self.turrets[&(*id as u32)].team as f32))
            }
            (None, "gettargetsensorgroup", [Num(id)]) if (*id as u32) >= BODY => {
                return Ok(Num(self
                    .actors
                    .get(*id as usize - BODY as usize)
                    .ok_or("unknown actor sensor")?
                    .state
                    .team as f32))
            }
            (Some(id), "setcollisiontimeout", [Object(actor @ BODY..=LAST_BODY)]) => {
                self.actors
                    .get_mut((*actor - BODY) as usize)
                    .ok_or("missing thrower")?
                    .timeout = Some(id)
            }
            (Some(PLAYER), "geteyevector", []) => return Ok(Vector(self.aim)),
            (Some(PLAYER), "getvelocity", []) => return Ok(Vector(self.velocity)),
            (Some(PLAYER), "getworldboxcenter", []) => {
                return Ok(super::runtime::vector_text(self.center))
            }
            (Some(PLAYER), "getworldbox", []) => return Ok(Text(self.bounds.clone())),
            (None, "getrandom", [Num(max)]) => {
                return super::runtime::random_to(&mut self.seed, *max)
            }
            (None, "getrandom", []) => return Ok(super::runtime::random_unit(&mut self.seed)),
            (Some(id), "applyimpulse", [_, v]) if self.blocks.get(&id) == Some(&DATA) => {
                let impulse = self.releases.entry(id).or_default();
                *impulse = *impulse + super::runtime::as_vector(v)?
            }
            (Some(id), "setcollisiontimeout", [Object(PLAYER)]) => self.timeout = Some(id),
            (None, "aithrowobject", [Object(_)]) => {}
            (Some(PLAYER), "getdatablock", []) => return Ok(Object(ARMOUR)),
            (Some(PLAYER), "ismounted", []) => return Ok(Num(self.mounted as u8 as f32)),
            (Some(PLAYER), "getstate", []) => {
                return Ok(Text(if self.dead { "Dead" } else { "Move" }.into()))
            }
            (Some(PLAYER), "mountimage", [image, slot, _, skin]) => {
                self.image = Some((image.text()?, slot.clone(), skin.text()?))
            }
            (Some(PLAYER), "unmountimage", [slot])
                if self.image.as_ref().is_some_and(|i| &i.1 == slot) =>
            {
                self.image = None
            }
            (None, "gettargetsensorgroup", [Num(id)]) if *id == PLAYER as f32 => {
                return Ok(Num(self.team as f32))
            }
            (None, "parent::onadd", [Object(STAND_DATA), Object(_)]) => {}
            (Some(id), "playthread", [thread, Text(sequence)])
                if self.blocks.get(&id) == Some(&STAND_DATA) =>
            {
                self.clips.insert(id, sequence.clone());
                self.threads.insert(id, (thread.clone(), true));
            }
            (Some(id), "setthreaddir", [thread, dir]) => {
                if self.threads.get(&id).map(|t| &t.0) != Some(thread) {
                    return Err("uninitialized stand thread".into());
                }
                self.threads.insert(id, (thread.clone(), dir.truth()));
            }
            (Some(id), "hide", [hidden]) => {
                self.hidden.insert(id, hidden.truth());
            }
            (Some(id), "settransform", [v]) => {
                self.transforms.insert(id, v.text()?);
            }
            (None, "isobject", [v]) => return Ok(Num(matches!(v, Object(_)) as u8 as f32)),
            (None, "cancel", [v]) if v.text()?.is_empty() => {}
            (None, "cancel", [v]) => return self.timers.cancel(v),
            (Some(GAME), "schedule", [Num(ms), method, args @ ..]) => {
                let event = match (method.text()?.to_ascii_lowercase().as_str(), args) {
                    ("resetdontscoretimer", [Num(team)]) => Action::CtfTouch(*team as u32),
                    ("showstalematetargets", []) => Action::CtfShow,
                    ("hidestalematetargets", []) => Action::CtfHide,
                    ("boundaryloseflag", [Object(player)]) => Action::CtfBoundary(*player),
                    ("beginstalemate", []) => Action::CtfBegin,
                    ("checktimelimit", []) => Action::MatchClock,
                    ("flagreturnfade", [Object(flag)]) => Action::CtfFade(*flag),
                    ("flagreturn", [Object(flag)]) => Action::CtfReturn(*flag),
                    _ => return Err(format!("unsupported CTF schedule {method:?} {args:?}")),
                };
                return self.timers.schedule(*ms, event);
            }
            (None, "schedule", [Num(ms), Num(0.), Text(method), Text(code)])
                if method.eq_ignore_ascii_case("eval") =>
            {
                let i = self
                    .eval
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(self.eval.len());
                let handle = self.timers.schedule(
                    *ms,
                    Action::CtfEval(i.try_into().map_err(|_| "CTF timer overflow")?),
                )?;
                if i == self.eval.len() {
                    self.eval.push(None)
                }
                self.eval[i] = Some(code.clone());
                return Ok(handle);
            }
            (None, "messageteam", [team, packet @ ..]) if team.number()? == self.team as f32 => {
                let mut args = vec![Object(CLIENT)];
                args.extend_from_slice(packet);
                self.requests.push((None, "messageclient".into(), args));
            }
            (None, "messageteamexcept", [Object(other), packet @ ..])
                if other
                    .checked_sub(PEER)
                    .and_then(|i| self.actors.get(i as usize))
                    .is_some_and(|p| p.state.team as u32 == self.team) =>
            {
                let mut args = vec![Object(CLIENT)];
                args.extend_from_slice(packet);
                self.requests.push((None, "messageclient".into(), args));
            }
            (
                None,
                "messageclient" | "messageteam" | "messageteamexcept" | "messageall" | "logecho",
                _,
            )
            | (Some(_), "startfade" | "setvelocity", _) => {
                // Packets are consumed after stepping all timers in the frame.
                // The last local clock sync supersedes any earlier one.
                if matches!((name,args),("messageclient",[Object(CLIENT),Text(tag),..])|("messageall",[Text(tag),..]) if tag.eq_ignore_ascii_case("MsgSystemClock"))
                {
                    self.clock_sent = self.timers.now_ms();
                }
                self.requests.push((id, name.into(), args.to_vec()))
            }
            (None, "isdemo", []) => return Ok(Num(0.)),
            (Some(id), "gettransform", []) => {
                return Ok(Text(
                    self.transforms.get(&id).ok_or("missing transform")?.clone(),
                ))
            }
            (Some(id), "getgroup", []) => {
                return Ok(Object(*self.parent.get(&id).ok_or("missing parent")?))
            }
            (Some(id), "getcount", []) => {
                return Ok(Num(
                    self.children.get(&id).ok_or("missing group")?.len() as f32
                ))
            }
            (Some(id), "getobject", [Num(i)]) => {
                return Ok(Object(
                    *self
                        .children
                        .get(&id)
                        .and_then(|v| v.get(*i as usize))
                        .ok_or("missing child")?,
                ))
            }
            (Some(id), "getclassname", []) => {
                return Ok(Text(
                    if self.blocks.get(&id) == Some(&DATA) {
                        "Item"
                    } else {
                        "StaticShape"
                    }
                    .into(),
                ))
            }
            (Some(id), "getdatablock", []) => {
                return Ok(Object(*self.blocks.get(&id).ok_or("missing block")?))
            }
            (Some(id), "ishidden", []) if self.blocks.get(&id) == Some(&DATA) => {
                return Ok(Num(
                    self.hidden.get(&id).copied().unwrap_or(false) as u8 as f32
                ))
            }
            (Some(id), "getdamagestate", []) if self.blocks.get(&id) == Some(&DATA) => {
                return Ok(Text("Enabled".into()))
            }
            (Some(DATA), "getname", []) => return Ok(Text("Flag".into())),
            (Some(STAND_DATA), "getname", []) => return Ok(Text("ExteriorFlagStand".into())),
            (Some(id), "gettarget", []) => return Ok(Num(id as f32)),
            (Some(id), "scopewhensensorvisible", [v]) => {
                self.targets
                    .entry(id)
                    .or_default()
                    .insert(name.into(), v.clone());
            }
            (
                None,
                "settargetskin"
                | "settargetname"
                | "settargetalwaysvismask"
                | "settargetrendermask"
                | "settargetsensorgroup",
                [Num(id), v],
            ) => {
                self.targets
                    .entry(*id as u32)
                    .or_default()
                    .insert(name.into(), v.clone());
            }
            (None, "gettargetrendermask", [Num(id)]) => {
                return Ok(self
                    .targets
                    .get(&(*id as u32))
                    .and_then(|m| m.get("settargetrendermask"))
                    .cloned()
                    .unwrap_or(Num(0.)))
            }
            (None, "missioncleanup.add", [Object(id)]) if self.markers.contains_key(id) => {}
            (None, "createtarget", [Object(id), label, _, _, _, team, _])
                if self.markers.contains_key(id) || self.turrets.contains_key(id) =>
            {
                let target = self.targets.entry(*id).or_default();
                target.insert("settargetname".into(), label.clone());
                target.insert("settargetsensorgroup".into(), team.clone());
                return Ok(Num(*id as f32));
            }
            _ => return Err(format!("unknown CTF operation {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
fn setup(defs: &Definitions, bytes: &[u8]) -> Result<(Host, Fields), String> {
    let text = String::from_utf8_lossy(bytes);
    let tokens = lex(&text)?;
    let teams = group(&tokens, "Teams")?;
    let mut h = Host {
        area: crate::interior::vector(field(
            super::mission::object_bodies(&tokens, "MissionArea")?
                .first()
                .ok_or("missing MissionArea")?,
            "area",
        )?)
        .map_err(|e| e.to_string())?,
        // The first 32 target slots belong to sensor groups.
        next: 31,
        ..Default::default()
    };
    let mut f = Fields::default();
    f.put(
        ROOT,
        "CTF_scoreLimit",
        Text(field(&tokens, "CTF_scoreLimit")?.into()),
    );
    for key in ["$flagslot", "$activatethread"] {
        let Some(super::Value::Number(n)) = defs.globals.get(key) else {
            return Err(format!("missing {key}"));
        };
        f.global(key, Num(*n as f32));
    }
    defs.init_death_messages(&mut f)?;
    Program::objects(defs, "ctfPreferences", &[])?.run(&mut h, &mut f, &[])?;
    h.groups.index(&tokens, &mut f)?;
    f.put(GAME, "class", Text("CTFGame".into()));
    f.put(PLAYER, "client", Object(CLIENT));
    f.put(CLIENT, "player", Object(PLAYER));
    f.put(CLIENT, "target", Object(PLAYER));
    f.put(CLIENT, "sex", Text("Male".into()));
    f.put(CLIENT, "name", Text("Local".into()));
    f.put(CLIENT, "nameBase", Text("Local".into()));
    f.put(
        ROOT,
        "musicTrack",
        Text(field(&tokens, "musicTrack")?.into()),
    );
    for team in 1..=2 {
        h.collect(group(teams, &format!("Team{team}"))?, team, &mut f, 0)?;
    }
    if !h.generators.is_empty() {
        let (super::Value::Text(name) | super::Value::Symbol(name)) =
            defs.survey.field("GeneratorLarge", "className")?
        else {
            return Err("missing generator class".into());
        };
        f.put(GENERATOR, "className", Text(name.clone()));
    }
    let add =
        Program::objects_with_deferred(defs, "ExteriorFlagStand::onAdd", &[], &["parent::onadd"])?;
    for (id, block) in h.blocks.clone() {
        if block == STAND_DATA {
            add.run(&mut h, &mut f, &[Object(STAND_DATA), Object(id)])?;
        }
    }
    turret::init(defs, &mut h, &mut f)?;
    ai::prepare(defs, &mut h, &mut f, teams)?;
    let parents = h.children.keys().copied().collect();
    h.children.insert(ROOT, parents);
    let mut objects = vec![
        ("Game", GAME, "CTFGame DefaultGame"),
        ("MissionGroup", ROOT, "SimGroup"),
        ("", DATA, "Flag"),
        ("", STAND_DATA, "SimObject"),
        ("", INVENTORY, "StationInventory SimObject"),
    ];
    objects.extend(
        h.children
            .keys()
            .filter(|&&id| id != ROOT)
            .map(|&id| ("", id, "SimGroup")),
    );
    objects.extend(h.blocks.keys().map(|&id| ("", id, "GameBase SimObject")));
    objects.extend(h.groups.receivers());
    h.loading = true;
    Program::objects_with_deferred(
        defs,
        "CTFGame::missionLoadDone",
        &objects,
        &[
            ".powerinit",
            ".clearpower",
            "aislicerinit",
            "installnavthreats",
            "navdetectforcefields",
            ".assignclientteam",
        ],
    )?
    .run_with_budget(&mut h, &mut f, &[Object(GAME)], 100_000)?;
    h.loading = false;
    chat::install(defs, &mut h, &mut f)?;
    inventory::init(defs, &mut f)?;
    h.items = Arc::new(inventory::Items::load(defs, &mut f)?);
    Ok((h, f))
}
fn definitions(files: &BTreeMap<String, Vec<u8>>) -> Result<Definitions, String> {
    let mut defs = Definitions::load(files)?;
    defs.death_messages(files)?;
    for (file, bytes) in files {
        if (file == "scripts/markers.cs" && !defs.survey.blocks.contains_key("flagmarker"))
            || (file.starts_with("scripts/turrets/") && !defs.order.contains(file))
            || (file == "scripts/turret.cs" && !defs.survey.blocks.contains_key("turretbaselarge"))
        {
            defs.survey.add(file, bytes)?;
        }
    }
    defs.selected_callbacks(
        &String::from_utf8_lossy(&files["scripts/weapturretcode.cs"]),
        &["SentryTurret::onAdd"],
    )?;
    defs.selected_callbacks(
        &String::from_utf8_lossy(&files["scripts/turret.cs"]),
        &["TurretData::selectTarget"],
    )?;
    defs.hud_table(
        &String::from_utf8_lossy(&files["scripts/hud.cs"]),
        "Inventory",
        "ctfInventoryHud",
    )?;
    for (path, entry) in [
        ("scripts/serverdefaults.cs", "chatDefaults"),
        ("scripts/message.cs", "chatLimits"),
    ] {
        defs.table_assignments(&String::from_utf8_lossy(&files[path]), entry, |key| {
            let key = key.to_ascii_lowercase();
            key.starts_with("$spam_")
                || matches!(
                    key.as_str(),
                    "$host::maxmessagelen" | "$host::floodprotectionenabled"
                )
        })?;
    }
    defs.table_assignments(
        &String::from_utf8_lossy(&files["scripts/aiinventory.cs"]),
        "ctfEquipment",
        |k| matches!(k, "$EquipConfigIndex" | "$AIEquipmentSet"),
    )?;
    defs.table_assignments(
        &String::from_utf8_lossy(
            files
                .get("scripts/serverdefaults.cs")
                .ok_or("missing server defaults")?,
        ),
        "ctfPreferences",
        |k| k.eq_ignore_ascii_case("$Host::TimeLimit"),
    )?;
    defs.table_assignments(
        &String::from_utf8_lossy(files.get("scripts/ai.cs").ok_or("missing ai.cs")?),
        "practiceWeights",
        |k| {
            k.to_ascii_lowercase().starts_with("$aiweight")
                || k.eq_ignore_ascii_case("$AIClientMinLOSTime")
                || k.eq_ignore_ascii_case("$AIClientLOSTimeout")
        },
    )?;
    defs.table_assignments(
        &String::from_utf8_lossy(
            files
                .get("scripts/aidefaulttasks.cs")
                .ok_or("missing aidefaulttasks.cs")?,
        ),
        "practiceTaskWeights",
        |k| {
            k.to_ascii_lowercase().starts_with("$aiweight")
                || k.eq_ignore_ascii_case("$AITauntChat")
        },
    )?;
    for (file, names) in [
        (
            "scripts/aidefaulttasks.cs",
            vec![
                "AIEngageTurretTask::weight",
                "AIEngageTurretTask::assume",
                "AIEngageTurretTask::monitor",
                "AIEngageTurretTask::retire",
                "AIEngageTask::weight",
                "AIEngageTask::assume",
                "AIEngageTask::monitor",
                "AIEngageTask::retire",
                "AIEngageWhoWillWin",
                "AIPickupItemTask::weight",
                "AIPickupItemTask::monitor",
                "AIPickupItemTask::assume",
                "AIPickupItemTask::retire",
                "AIDetectMineTask::weight",
                "AIDetectMineTask::monitor",
                "AIDetectMineTask::assume",
                "AIDetectMineTask::retire",
                "AITauntCorpseTask::weight",
                "AITauntCorpseTask::assume",
                "AITauntCorpseTask::monitor",
                "AITauntCorpseTask::retire",
            ],
        ),
        (
            "scripts/vehicles/vehicle.cs",
            vec![
                "clearVehicleCount",
                "SimGroup::setupPositionMarkers",
                "SimObject::setupPositionMarkers",
            ],
        ),
        (
            "scripts/ai.cs",
            vec![
                "AIInit",
                "AIInitObjectives",
                "AIClientIsAlive",
                "AIFindClosestEnemy",
                "AIFindClosestEnemyPilot",
                "AIFindClosestEnemyToLoc",
                "SimGroup::AIMissionInit",
                "GameBase::AIMissionInit",
                "SimObject::AIMissionInit",
                "Flag::AIMissionInit",
                "StationInventory::AIMissionInit",
            ],
        ),
        (
            "scripts/server.cs",
            vec!["EndCountdown", "serverCmdSuicide"],
        ),
        ("scripts/player.cs", vec!["Player::scriptKill"]),
        (
            "scripts/defaultgame.cs",
            vec![
                "notifyMatchEnd",
                "UpdateClientTimes",
                "DefaultGame::onClientDamaged",
            ],
        ),
        ("scripts/cannedchatitems.cs", vec!["installChatItem"]),
        ("scripts/chatmenuhud.cs", vec!["serverCmdCannedChat"]),
        (
            "scripts/message.cs",
            vec![
                "chatMessageAll",
                "chatMessageTeam",
                "chatMessageClient",
                "GameConnection::spamReset",
                "GameConnection::spamMessageTimeout",
                "cannedChatMessageTeam",
                "cannedChatMessageAll",
                "cannedChatMessageClient",
                "spamAlert",
                "teamRepairMessage",
            ],
        ),
        (
            "scripts/aichat.cs",
            vec![
                "AIRespondToEvent",
                "AIMessageThreadTemplate",
                "AIEndMessageThread",
                "AIProcessMessageTable",
                "AIFindCommanderAI",
                "AIPlayAnimSound",
                "AIPlay3DSound",
            ],
        ),
        (
            "scripts/aictf.cs",
            vec![
                "CTFGame::onAIRespawn",
                "CTFGame::onAIDamaged",
                "CTFGame::AIInit",
                "CTFGame::AIflagCap",
                "CTFGame::AIplayerTouchEnemyFlag",
                "CTFGame::AIplayerTouchOwnFlag",
                "CTFGame::AIplayerDroppedFlag",
                "CTFGame::AIflagReset",
            ],
        ),
        (
            "scripts/aiobjectives.cs",
            vec![
                "AIChooseObjective",
                "AIORepairObject::weight",
                "AIORepairObject::assignClient",
                "AIORepairObject::unassignClient",
                "AIRepairObject::initFromObjective",
                "AIRepairObject::weight",
                "AIRepairObject::assume",
                "AIRepairObject::monitor",
                "AIRepairObject::retire",
                "AIODefendLocation::weight",
                "AIODefendLocation::assignClient",
                "AIODefendLocation::unassignClient",
                "AIDefendLocation::initFromObjective",
                "AIDefendLocation::assume",
                "AIDefendLocation::monitor",
                "AIDefendLocation::weight",
                "AIAddTableObjective",
                "AIOTouchObject::weight",
                "AIODefault::QuickWeight",
                "AIODefault::weight",
                "ClientHasAffinity",
                "AIOTouchObject::assignClient",
                "AIOTouchObject::unassignClient",
                "AITouchObject::initFromObjective",
                "AITouchObject::assume",
                "AITouchObject::monitor",
                "AITouchObject::weight",
                "AIClearObjective",
                "AIUnassignClient",
            ],
        ),
        (
            "scripts/weapons.cs",
            vec![
                "Weapon::onUse",
                "Weapon::onInventory",
                "Ammo::onInventory",
                "HandInventory::onInventory",
            ],
        ),
        ("scripts/item.cs", vec!["ItemData::onInventory"]),
        ("scripts/pack.cs", vec!["Pack::onInventory"]),
        (
            "scripts/defaultgame.cs",
            vec![
                "DefaultGame::WeaponOnUse",
                "DefaultGame::WeaponOnInventory",
                "DefaultGame::playerSpawned",
                "DefaultGame::equip",
            ],
        ),
        (
            "scripts/aiinventory.cs",
            vec![
                "AIMustUseRegularInvStation",
                "AINeedEquipment",
                "AIBuyInventory",
                "AIProcessBuyInventory",
                "AICouldUseItem",
                "AICanPickupWeapon",
                "AIChooseObjectWeapon",
                "AIChooseEngageWeapon",
                "AIEngageOutofAmmo",
                "AIEngageWeaponRating",
                "AIFindSameArmorEquipSet",
                "AIFindClosestInventories",
                "AIFindClosestInventory",
            ],
        ),
        (
            "scripts/aiobjectivebuilder.cs",
            vec![
                "LoadObjectives",
                "Flag::AIobjectiveInit",
                "Generator::AIobjectiveInit",
                "TurretData::AIobjectiveInit",
                "Sensor::AIobjectiveInit",
                "StationInventory::AIobjectiveInit",
                "AIgeneratorObjectiveInit",
                "AIturretObjectiveInit",
                "AIsensorObjectiveInit",
                "AIinventoryObjectiveInit",
                "createDefaultRepair",
                "createDefaultDefend",
                "createDefaultMortar",
                "createDefaultAttack",
                "AIflagObjectiveInit",
                "assignName",
                "addAIObjective",
                "AIObjectiveExists",
            ],
        ),
        (
            "scripts/hud.cs",
            vec![
                "serverCmdMessageSent",
                "serverCmdTeamMessageSent",
                "serverCmdShowHud",
                "serverCmdHideHud",
                "updateScoreHudThread",
            ],
        ),
        (
            "scripts/scorescreen.cs",
            vec![
                "ScoreScreen::loadHud",
                "ScoreScreen::addLine",
                "setScoreHudHeader",
                "setScoreHudSubheader",
            ],
        ),
        (
            "scripts/controldefaults.cs",
            vec![
                "suicide",
                "toggleScoreScreen",
                "useTargetingLaser",
                "cycleWeaponAxis",
                "useFirstWeaponSlot",
                "useSecondWeaponSlot",
                "useThirdWeaponSlot",
                "useFourthWeaponSlot",
                "useFifthWeaponSlot",
                "useSixthWeaponSlot",
            ],
        ),
        (
            "scripts/gamebase.cs",
            vec![
                "SimGroup::objectiveInit",
                "SimObject::objectiveInit",
                "GameBase::objectiveInit",
            ],
        ),
        (
            "scripts/defaultgame.cs",
            vec![
                "DefaultGame::missionLoadDone",
                "DefaultGame::clientMissionDropReady",
                "DefaultGame::sendClientTeamList",
                "DefaultGame::recalcTeamRanks",
                "DefaultGame::populateTeamRankArray",
                "DefaultGame::updateScoreHud",
                "DefaultGame::startMatch",
                "DefaultGame::removeFromTeamRankArray",
                "DefaultGame::testTurretKill",
                "DefaultGame::testTeamKill",
                "DefaultGame::testSuicide",
                "DefaultGame::awardScoreTeamkill",
                "DefaultGame::awardScoreSuicide",
                "DefaultGame::awardScoreDeath",
                "DefaultGame::checkTimeLimit",
                "DefaultGame::clearDeployableMaxes",
                "DefaultGame::clearTeamRankArray",
            ],
        ),
        (
            "scripts/item.cs",
            vec!["Flag::onCollision", "Flag::onThrow"],
        ),
        (
            "scripts/inventory.cs",
            vec![
                "serverCmdThrowFlag",
                "ShapeBase::throwObject",
                "ShapeBase::use",
                "ShapeBase::clearInventory",
                "ShapeBase::getInventory",
                "ShapeBase::setInventory",
                "ShapeBase::maxInventory",
                "ShapeBase::hasInventory",
                "ShapeBase::hasAmmo",
                "ShapeBase::cycleWeapon",
                "ShapeBase::selectWeaponSlot",
                "serverCmdSelectWeaponSlot",
                "serverCmdCycleWeapon",
            ],
        ),
        (
            "scripts/staticshape.cs",
            vec![
                "ExteriorFlagStand::onAdd",
                "ExteriorFlagStand::onFlagTaken",
                "ExteriorFlagStand::onFlagReturn",
            ],
        ),
    ] {
        let missing: Vec<_> = names
            .into_iter()
            .filter(|name| !defs.functions.contains_key(&name.to_ascii_lowercase()))
            .collect();
        if !missing.is_empty() {
            defs.selected_callbacks(&String::from_utf8_lossy(&files[file]), &missing)?;
        }
    }
    for path in ["scripts/defaultgame.cs", "scripts/ctfgame.cs"] {
        let source =
            String::from_utf8_lossy(files.get(path).ok_or_else(|| format!("missing {path}"))?);
        defs.selected_callbacks(
            &source,
            if path == "scripts/defaultgame.cs" {
                &[
                    "DefaultGame::activatePackages",
                    "DefaultGame::setUpTeams",
                    "SimGroup::setTeam",
                    "DefaultGame::claimSpawn",
                    "DefaultGame::pickPlayerSpawn",
                    "DefaultGame::pickTeamSpawn",
                    "DefaultGame::selectSpawnSphere",
                    "DefaultGame::selectSpawnZone",
                    "DefaultGame::selectSpawnFacing",
                ]
            } else {
                &[]
            },
        )?;
        defs.packages.collect(&source)?;
    }
    chat::register(&mut defs, &files["scripts/cannedchatitems.cs"])?;
    defs.select_packages("CTFGame", "DefaultGame::activatePackages")?;
    Ok(defs)
}
fn collision(defs: &Definitions) -> Result<Program, String> {
    Program::objects_with_deferred(
        defs,
        "Flag::onCollision",
        &[
            ("Game", GAME, "CTFGame DefaultGame"),
            ("MissionGroup", ROOT, "SimGroup"),
            ("", STAND_DATA, "ExteriorFlagStand"),
        ],
        &[
            "defaultgame::gameover",
            "findnextcyclemission",
            "loadmission",
        ],
    )
}
fn exercise(p: &Program, mut h: Host, mut f: Fields, team: u32) -> Result<f32, String> {
    h.team = team;
    f.put(CLIENT, "team", Num(team as f32));
    let flag = |t| {
        f.global_value(&format!("$TeamFlag[{t}]"))
            .cloned()
            .ok_or("missing team flag")
    };
    let own = flag(team)?;
    let enemy = flag(3 - team)?;
    let touch = |h: &mut Host, f: &mut Fields, flag: Val| {
        p.run(h, f, &[Object(DATA), flag, Object(PLAYER)])
    };
    h.mounted = true;
    touch(&mut h, &mut f, enemy.clone())?;
    if h.image.is_some() {
        return Err("mounted pickup".into());
    }
    h.mounted = false;
    h.dead = true;
    touch(&mut h, &mut f, enemy.clone())?;
    if h.image.is_some() {
        return Err("dead pickup".into());
    }
    h.dead = false;
    touch(&mut h, &mut f, own.clone())?;
    if h.image.is_some() {
        return Err("invalid pickup".into());
    }
    touch(&mut h, &mut f, enemy.clone())?;
    if h.image.is_none() || f.get(PLAYER, "holdingFlag") != Some(&enemy) {
        return Err("missing pickup".into());
    }
    let Object(id) = enemy else {
        return Err("invalid flag".into());
    };
    let stand = if let Some(Object(stand)) = f.get(id, "stand") {
        Some(*stand)
    } else {
        None
    };
    if h.hidden.get(&id) != Some(&true)
        || f.get(id, "carrier") != Some(&Object(PLAYER))
        || stand.is_some_and(|s| h.threads.get(&s).map(|t| t.1) != Some(false))
    {
        return Err("incorrect flag or stand state after pickup".into());
    }
    touch(&mut h, &mut f, own)?;
    if stand.is_some_and(|s| h.threads.get(&s).map(|t| t.1) != Some(true)) {
        return Err("stand did not reset".into());
    }
    if h.image.is_some()
        || !f.get(id, "isHome").is_some_and(Val::truth)
        || h.hidden.get(&id) != Some(&false)
        || f.get(CLIENT, "flagCaps") != Some(&Num(1.))
    {
        return Err("capture failed".into());
    }
    f.global_value(&format!("$TeamScore[{team}]"))
        .ok_or("missing team score")?
        .number()
}
pub fn check(path: &Path) -> Result<Vec<String>, String> {
    let inv = crate::Inventory::load(path).map_err(|e| e.to_string())?;
    verify(&inv.resources)
}
fn verify(files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<String>, String> {
    let defs = definitions(files)?;
    let contact = collision(&defs)?;
    let mut lines = vec![];
    for name in [
        "archipelago",
        "dangerouscrossing_nef",
        "raindance_nef",
        "titan",
    ]
    .into_iter()
    .chain(NAV_MAPS.iter().copied())
    {
        let bytes = files
            .get(&format!("missions/{name}.mis"))
            .ok_or_else(|| format!("missing {name}"))?;
        let (h, f) = setup(&defs, bytes).map_err(|e| format!("{name} {e}"))?;
        #[cfg(test)]
        ai::check_queues(name, &h, &f);
        #[cfg(test)]
        turret::check(name, &h, &f);
        #[cfg(test)]
        for team in 1..=2 {
            let Some(Object(group)) = f.global_value(&format!("$teams[{team}]")) else {
                panic!("missing team")
            };
            assert_eq!(
                f.global_value(&format!("$VehicleTotalCount[{},ScoutFlyer]", group + 1)),
                Some(&Num(0.))
            );
        }
        #[cfg(test)]
        actors::check_selection(&defs, h.clone(), f.clone(), name)
            .map_err(|e| format!("{name} {e}"))?;
        for team in 1..=2 {
            let Some(Object(id)) = f.global_value(&format!("$TeamFlag[{team}]")) else {
                return Err(format!("missing {name} flag {team}"));
            };
            let Some(Object(marker)) = f.get(*id, "waypoint") else {
                return Err("missing marker".into());
            };
            if h.markers.get(marker) != h.transforms.get(id)
                || !f.get(*id, "isHome").is_some_and(Val::truth)
            {
                return Err("invalid flag home".into());
            }
            let score = exercise(&contact, h.clone(), f.clone(), team)
                .map_err(|e| format!("{name} team {team} {e}"))?;
            let target = h.targets.get(id).ok_or("missing flag target")?;
            lines.push(format!(
                "{name} team {team} {} ({}) at {} stand {} turrets {} capture score {score}",
                target
                    .get("settargetname")
                    .ok_or("missing team name")?
                    .text()?,
                target
                    .get("settargetskin")
                    .ok_or("missing team skin")?
                    .text()?,
                h.transforms[id],
                f.get(*id, "stand").is_some_and(Val::truth),
                h.turrets
                    .keys()
                    .filter(|id| f.get(**id, "team") == Some(&Num(team as f32)))
                    .count()
            ));
        }
    }
    Ok(lines)
}

#[test]
#[ignore = "requires local base game installer"]
fn ctf_scripted_captures() {
    let mut files = crate::Inventory::load(Path::new(crate::INSTALLER))
        .unwrap()
        .resources;
    let lines = verify(&files).unwrap();
    assert_eq!(lines.len(), 2 * (4 + NAV_MAPS.len()));
    assert!(lines.iter().all(|l| l.ends_with("capture score 101")));
    assert!(lines
        .iter()
        .any(|l| l.starts_with("katabatic team 1 Starwolf (swolf)") && l.contains("stand true")));
    assert!(lines
        .iter()
        .any(|l| l.starts_with("archipelago team 1 Blood Eagle (beagle)")
            && l.contains("stand false")));
    let vehicle = files.get_mut("scripts/vehicles/vehicle.cs").unwrap();
    let original = String::from_utf8(vehicle.clone()).unwrap();
    let edited=original.replace("ScoutFlyer]        = 0;","ScoutFlyer]        = 7;").replace("function SimGroup::setupPositionMarkers(%group, %create)\r\n{","function SimGroup::setupPositionMarkers(%group, %create)\r\n{ %group.walked = %create;");
    *vehicle = edited.into_bytes();
    let defs = definitions(&files).unwrap();
    let (mission, f) = setup(&defs, &files["missions/katabatic.mis"]).unwrap();
    for id in mission.children.keys() {
        assert!(f.get(*id, "walked").is_some_and(Val::truth));
    }
    let Some(Object(team)) = f.global_value("$teams[1]") else {
        panic!("missing team")
    };
    let mut fields = crate::settings::vehicle::mission_fields();
    fields.import_globals(&f, "$VehicleTotalCount[");
    assert_eq!(
        fields.global_value(&format!("$VehicleTotalCount[{},ScoutFlyer]", team + 1)),
        Some(&Num(7.))
    );
    assert_eq!(fields.global_value("$teams[1]"), None);
    files.insert("scripts/vehicles/vehicle.cs".into(), original.into_bytes());
    let source = files.get_mut("scripts/ctfgame.cs").unwrap();
    let seed = b"$teamScore[%i] = 0;";
    let start = source.windows(seed.len()).position(|w| w == seed).unwrap();
    source[start + seed.len() - 2] = b'7';
    let defs = definitions(&files).unwrap();
    let (host, fields) = setup(&defs, &files["missions/archipelago.mis"]).unwrap();
    assert_eq!(host.colors.len(), 96);
    assert_eq!(fields.get(GAME, "numteams"), Some(&Num(2.)));
    for team in 1..=2 {
        assert_eq!(
            fields.global_value(&format!("$teamScore[{team}]")),
            Some(&Num(7.))
        );
    }
    let source = files.get_mut("scripts/ctfgame.cs").unwrap();
    source[start + seed.len() - 2] = b'0';
    let key = b"SCORE_PER_TEAM_FLAG_CAP";
    let start = source.windows(key.len()).position(|w| w == key).unwrap();
    let index = source[start..]
        .windows(4)
        .position(|w| w == b"100;")
        .unwrap();
    // Edit both demo and retail entries independently so the selected branch matters.
    source[start + index] = b'2';
    let second = start + index + 4;
    let idx = source[second..]
        .windows(key.len())
        .position(|w| w == key)
        .unwrap()
        + second;
    let value = source[idx..].windows(4).position(|w| w == b"100;").unwrap() + idx;
    source[value] = b'3';
    let defs = definitions(&files).unwrap();
    let (host, fields) = setup(&defs, &files["missions/archipelago.mis"]).unwrap();
    assert_eq!(
        exercise(&collision(&defs).unwrap(), host, fields, 2).unwrap(),
        301.
    );
}

pub(super) fn deployment_key(key: &str) -> bool {
    matches!(
        key,
        "turretindoordeployable"
            | "turretoutdoordeployable"
            | "pulsesensordeployable"
            | "motionsensordeployable"
            | "inventorydeployable"
            | "deployedcamera"
            | "minedeployed"
            | "targetbeacon"
            | "markerbeacon"
    )
}

// Compile the two NavHud visibility transitions once for both view modes.
struct NavTarget(bool);
impl Native for NavTarget {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "target" => Ok(Text(key.into())),
            "playgui" => Ok(Object(1)),
            _ => Err(format!("unknown target HUD variable {key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "navhud.ismarkertypevisible", [Text(t)]) if t == "target" => {
                Ok(Num(u8::from(self.0) as f32))
            }
            (None, "navhud.setmarkertypevisible", [Text(t), v]) if t == "target" => {
                self.0 = v.truth();
                Ok(Empty)
            }
            _ => Err(format!("unknown target HUD call {name}")),
        }
    }
}
impl NavTarget {
    fn transitions(controls: &str) -> Result<[u32; 2], String> {
        let mut defs = Definitions::default();
        defs.selected_callbacks(controls, &["toggleHudTargets"])?;
        let program = Program::load(&defs, "toggleHudTargets")?;
        let mut result = [0; 2];
        for (i, next) in result.iter_mut().enumerate() {
            let mut fields = Fields::default();
            let mut host = Self(i != 0);
            program.run(&mut host, &mut fields, &[Num(1.)])?;
            let visible = fields
                .get(1, "beaconsvisible")
                .ok_or("missing PlayGui.beaconsVisible")?
                .truth();
            if visible != host.0 {
                return Err("inconsistent NavHud target visibility".into());
            }
            *next = visible.into();
        }
        Ok(result)
    }
}

#[repr(C)]
pub struct BeaconStyle {
    visible: u32,
    next: [u32; 2],
    key: u32,
    icons: [u32; 2],
    period: f32,
    width: f32,
    offset: f32,
    colors: [[[f32; 4]; 2]; 2],
    names: [[u8; 32]; 2],
}
impl BeaconStyle {
    fn read(tokens: &[&str], inv: &crate::Inventory) -> Result<Self, String> {
        let get = crate::settings::equipment::gui_fields(tokens, "GameTSCtrl", "PlayGui")?;
        let number = |key: &str| {
            get(key)?
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.)
                .ok_or_else(|| format!("invalid PlayGui.{key}"))
        };
        let image = |key: &str| {
            let path = format!("textures/{}.png", get(key)?);
            crate::PLAYER_PATHS[..crate::PLAYER_IMAGES]
                .iter()
                .position(|p| p.eq_ignore_ascii_case(&path))
                .map(|i| i as u32)
                .ok_or_else(|| format!("missing {path}"))
        };
        let line = |kind: &str, edge: &str| -> Result<[f32; 4], String> {
            get(&format!("{kind}BeaconLine{edge}Color"))?
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "invalid beacon colour")?
                .try_into()
                .map_err(|_| "invalid beacon channels".into())
        };
        let source =
            String::from_utf8_lossy(inv.asset("scripts/server.cs").map_err(|e| e.to_string())?);
        let server = super::lex(&source)?;
        let controls = String::from_utf8_lossy(
            inv.asset("scripts/controldefaults.cs")
                .map_err(|e| e.to_string())?,
        );
        let names = server
            .windows(5)
            .find(|w| {
                w[0].trim_matches('\'')
                    .eq_ignore_ascii_case("setBeaconNames")
            })
            .ok_or("missing beacon names")?;
        let label = |s: &str| {
            let mut bytes = [0; 32];
            for (dst, src) in bytes[..31].iter_mut().zip(s.trim_matches('"').bytes()) {
                *dst = src
            }
            bytes
        };
        Ok(Self {
            visible: (get("beaconsVisible")? == "1").into(),
            next: NavTarget::transitions(&controls)?,
            key: super::controls::keyboard_binding(&super::lex(&controls)?, "placeBeacon")?
                .to_ascii_lowercase()
                .into(),
            icons: [
                image("beaconBaseTextureName")?,
                image("beaconTargetTextureName")?,
            ],
            period: number("beaconTargetPeriod")? * 0.001,
            width: number("beaconLineWidth")?,
            offset: number("beaconTextYOffset")?,
            colors: [
                [line("enemy", "Begin")?, line("enemy", "End")?],
                [line("friend", "Begin")?, line("friend", "End")?],
            ],
            names: [label(names[2]), label(names[4])],
        })
    }
}

/// Player IFF style shared by live play and the recording viewer.
#[repr(C)]
pub struct PlayerMarker {
    image: u32,
    elevation: f32,
    minimum: f32,
    distance: f32,
    colors: [[u8; 4]; 2],
    beacon: BeaconStyle,
}
impl PlayerMarker {
    pub fn read(inv: &crate::Inventory) -> Result<Self, String> {
        let gui = inv.asset("gui/playgui.gui").map_err(|e| e.to_string())?;
        let source = String::from_utf8_lossy(gui);
        let tokens = super::lex(&source)?;
        let get = crate::settings::equipment::gui_fields(&tokens, "HudNavDisplay", "navHud")?;
        let number = |key: &str| {
            get(key)?
                .parse::<f32>()
                .map_err(|_| format!("invalid navHud.{key}"))
        };
        let name = tokens
            .windows(6)
            .find(|w| w[..5] == ["markerImageNames", "[", "0", "]", "="])
            .ok_or("missing player marker")?[5]
            .trim_matches('"');
        let path = format!("textures/{name}.png");
        let image = crate::PLAYER_PATHS[..crate::PLAYER_IMAGES]
            .iter()
            .position(|p| p.eq_ignore_ascii_case(&path))
            .ok_or("missing marker asset")? as u32;

        // Run the original colour registration loop alone. Replays have no
        // live mission to initialise, and must not start a second match.
        let mut defs = Definitions::default();
        defs.selected_callbacks(
            &String::from_utf8_lossy(
                inv.resources
                    .get("scripts/defaultgame.cs")
                    .ok_or("missing defaultgame.cs")?,
            ),
            &["DefaultGame::missionLoadDone"],
        )?;
        let code: Vec<_> = defs
            .functions
            .get("defaultgame::missionloaddone")
            .ok_or("missing missionLoadDone")?
            .iter()
            .map(String::as_str)
            .collect();
        let color = code
            .iter()
            .position(|s| s.eq_ignore_ascii_case("setSensorGroupColor"))
            .ok_or("missing sensor colours")?;
        let start = code[..color]
            .iter()
            .rposition(|s| s.eq_ignore_ascii_case("for"))
            .ok_or("missing sensor loop")?;
        let brace = start
            + code[start..color]
                .iter()
                .position(|s| *s == "{")
                .ok_or("missing sensor block")?;
        let mut body = vec!["(", ")", "{"];
        body.extend_from_slice(&code[start..=brace + super::load::body_end(&code[brace..])?]);
        body.push("}");
        let mut host = Host::default();
        Program::link(
            &defs,
            "sensor colours".into(),
            super::function::Function::parse(&body)?,
        )?
        .run(&mut host, &mut Fields::default(), &[])?;
        let rgba = |group: u32| -> Result<[u8; 4], String> {
            let (_, _, value) = host
                .colors
                .iter()
                .rev()
                .find(|(viewer, mask, _)| *viewer == 1 && mask & (1 << group) != 0)
                .ok_or("missing sensor colour")?;
            value
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "invalid sensor colour")?
                .try_into()
                .map_err(|_| "invalid sensor channels".into())
        };
        Ok(Self {
            image,
            elevation: number("playerEyeZOffset")?,
            minimum: number("minMarkerScale")?,
            distance: number("markerScaleDistance")?,
            colors: [rgba(2)?, rgba(1)?],
            beacon: BeaconStyle::read(&tokens, inv)?,
        })
    }
}

#[test]
#[ignore = "requires local installer"]
fn player_marker_style() {
    let inv = crate::Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
    let style = PlayerMarker::read(&inv).unwrap();
    assert_eq!(style.beacon.next, [1, 0]);
    assert_eq!(style.beacon.key, u32::from(b'h'));
    assert!(style.beacon.names[0].starts_with(b"Target Beacon"));
    assert_eq!(style.colors, [[255, 0, 0, 255], [0, 255, 0, 255]]);
    assert_eq!(
        crate::PLAYER_PATHS[style.image as usize],
        "textures/small_triangle.png"
    );
}
