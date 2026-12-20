//! Local vehicle contact. TorqueScript chooses a seat before mountObject
//! transfers control. Commit the staged effects only after both callbacks run.
use super::{Data, Fields, Instance, Native, Program, Val, DATA};
use crate::{
    collision::{World, V},
    combat::Weapon,
    script::runtime::{as_vector, vector_text},
    Shape,
};
use Val::*;
const PLAYER: u32 = 1000;
const CLIENT: u32 = 1001;
const ARMOUR: u32 = 1002;
const PACK: u32 = 1003;
const PARAM: u32 = 1004;
const WEAPON: u32 = 1005;

#[derive(Debug)]
pub(crate) struct Pilot {
    pub flight: super::flight::Flight,
    pub loops: [u32; 2],
    pub crash: [(f32, u32); 2],
    contact: Program,
    mount: Program,
    leave: Program,
    unmount: Program,
    remount: Program,
    reset_notice: Program,
    sounds: std::collections::BTreeMap<String, String>,
    pub seat: Shape,
    pub eye: Shape,
    fields: Fields,
    pack_slot: f32,
}
#[derive(Default, Clone, Copy)]
pub(crate) struct Contact {
    pub feet: V,
    pub profile: usize,
    pub weapon: crate::combat::Weapon,
    pub unarmed: bool,
    pub first: Option<Weapon>,
    pub large: bool,
    pub pack_on: bool,
    pub in_station: bool,
    pub occupied: bool,
}
#[derive(Default)]
pub(crate) struct Entry {
    pub node: Option<u32>,
    pub eye: V,
    pub seat: V,
    pub position: Option<V>,
    pub impulse: V,
    pub restored: Option<Weapon>,
    pub remount: Option<u32>,
    pub released: bool,
    pub triggers: std::collections::BTreeMap<u32, bool>,
    pub pose: String,
    pub control: bool,
    pub active: Option<u32>,
    pub commands: Vec<Vec<Val>>,
    pub sound: Option<String>,
    pub message: Option<Vec<Val>>,
    pub stop_pack: bool,
    pub forward: V,
    pub reset: Option<u32>,
    pub fields: Fields,
}
struct Host<'a> {
    instance: &'a Instance,
    input: Contact,
    seat: V,
    pack: f32,
    result: Entry,
    world: Option<&'a World>,
    rotation: [f32; 4],
}
impl Pilot {
    pub(super) fn read(
        data: Data,
        inv: &crate::Inventory,
        sounds: &mut Vec<crate::settings::StateSound>,
    ) -> Result<Self, String> {
        let defs = data.0;
        let file = data.text("shapeFile")?.to_ascii_lowercase();
        let mut fields = Fields::default();
        fields.put(
            DATA,
            "className",
            Text(
                defs.survey.blocks[&data.1.to_ascii_lowercase()][0]
                    .class
                    .clone(),
            ),
        );
        for key in [
            "minMountDist",
            "numMountPoints",
            "lightOnly",
            "mountPose[0]",
            "cantTeamSwitch",
        ] {
            fields.put(
                DATA,
                key,
                match defs.survey.optional_field(data.1, key)? {
                    None => Empty,
                    Some(super::Value::Number(n)) => Num(*n as f32),
                    Some(super::Value::Symbol(s) | super::Value::Text(s)) => Text(s.clone()),
                    _ => return Err(format!("invalid pilot field {key}")),
                },
            );
        }
        let link = |name| {
            Program::objects_with_deferred(
                defs,
                name,
                &[("", DATA, "ScoutFlyer VehicleData")],
                &["findaiemptyseat", "stoprepairing", "resetobservefollow"],
            )
        };
        let mut loops = [0; 2];
        for (voice, key) in loops.iter_mut().zip(["engineSound", "jetSound"]) {
            *voice = crate::settings::StateSound::vehicle(inv, defs, data.symbol(key)?, sounds)?;
            if !sounds[*voice as usize - 1].looping {
                return Err(format!("expected looping {}", key));
            }
        }
        let mut crash = [(0., 0); 2];
        for (entry, prefix) in crash.iter_mut().zip(["hard", "soft"]) {
            entry.0 = data.positive(&format!("{prefix}ImpactSpeed"))?;
            entry.1 = crate::settings::StateSound::vehicle(
                inv,
                defs,
                data.symbol(&format!("{prefix}ImpactSound"))?,
                sounds,
            )?;
        }
        Ok(Self {
            crash,
            loops,
            flight: super::flight::Flight::read(&data)?,
            contact: link("Armor::onCollision")?,
            mount: link("Armor::onMount")?,
            leave: link("Armor::doDismount")?,
            unmount: Program::objects_with_deferred(
                defs,
                "Armor::onUnmount",
                &[
                    ("", DATA, "ScoutFlyer VehicleData"),
                    ("", PLAYER, "ShapeBase"),
                ],
                &[
                    ".use",
                    "findaiemptyseat",
                    "stoprepairing",
                    "resetobservefollow",
                ],
            )?,
            remount: link("Player::setMountVehicle")?,
            reset_notice: link("Player::resetSitMessage")?,
            sounds: ["MountVehicleSound", "UnmountVehicleSound"]
                .into_iter()
                .map(|name| {
                    let path = Data(defs, name).text("filename")?.to_ascii_lowercase();
                    Ok::<_, String>((name.to_ascii_lowercase(), path))
                })
                .collect::<Result<_, _>>()?,
            pack_slot: crate::settings::pack::backpack_slot(defs)?,
            fields,
            seat: inv.shape_node(&file, "Mount0").map_err(|e| e.to_string())?,
            eye: inv.shape_node(&file, "Eye").map_err(|e| e.to_string())?,
        })
    }
    pub fn enter(
        &self,
        instance: &Instance,
        body: &Shape,
        input: Contact,
    ) -> Result<Entry, String> {
        let mut fields = self.fields.clone();
        let vehicle = instance.object;
        let [x, y, z] = body
            .mounted(&self.seat)
            .map_err(|e| e.to_string())?
            .position;
        let mut host = Host {
            instance,
            seat: V(x, y, z),
            input,
            pack: self.pack_slot,
            world: None,
            rotation: body.rotation,
            result: Entry {
                seat: V(x, y, z),
                ..Default::default()
            },
        };
        fields.put(PLAYER, "client", Object(CLIENT));
        // Armor::onUnmount requests slot zero if the previous image is missing.
        fields.put(
            PLAYER,
            "weaponSlotCount",
            Num(input.first.is_some() as u8 as f32),
        );
        fields.put(
            PLAYER,
            "weaponSlot[0]",
            input.first.map_or(Empty, |w| Text(w.item().into())),
        );
        if !input.unarmed {
            fields.put(PLAYER, &format!("inv[{}]", input.weapon.item()), Num(1.));
        }
        fields.put(PLAYER, "vehicleTurret", Empty);
        fields.put(vehicle, "shield", Empty);
        fields.put(vehicle, "team", Num(1.));
        fields.put(
            CLIENT,
            "armor",
            Text(
                (*["Light", "Medium", "Heavy"]
                    .get(host.input.profile)
                    .ok_or("unknown armour")?)
                .into(),
            ),
        );
        fields.put(CLIENT, "observeCount", Num(0.));
        fields.put(PLAYER, "mountVehicle", Num(1.));
        fields.put(
            PLAYER,
            "inStation",
            Num(u8::from(host.input.in_station) as f32),
        );
        fields.put(PACK, "isLarge", Num(u8::from(host.input.large) as f32));
        fields.put(
            vehicle,
            "mountable",
            Num(u8::from(instance.mountable) as f32),
        );
        for key in ["noSitMessage", "repairing", "lastVehicle"] {
            fields.put(PLAYER, key, Empty);
        }
        for key in ["noEnemyControl", "lastPilot", "turretObject"] {
            fields.put(vehicle, key, Empty);
        }
        self.contact.run(
            &mut host,
            &mut fields,
            &[Object(ARMOUR), Object(PLAYER), Object(vehicle), Empty],
        )?;
        if let Some(node) = host.result.node {
            let [x, y, z] = body.mounted(&self.eye).map_err(|e| e.to_string())?.position;
            host.result.eye = V(x, y, z);
            let [x, y, z] = crate::shape::rotate(body.rotation, [0., 1., 0.]);
            host.result.forward = V(x, y, z);
            self.mount.run(
                &mut host,
                &mut fields,
                &[
                    Object(ARMOUR),
                    Object(PLAYER),
                    Object(vehicle),
                    Num(node as f32),
                ],
            )?;
        }
        host.result.fields = fields;
        Ok(host.result)
    }
    pub fn exit(
        &self,
        instance: &Instance,
        body: &Shape,
        entry: &Entry,
        world: &World,
        mass: f32,
        forced: bool,
    ) -> Result<Entry, String> {
        let mut fields = entry.fields.clone();
        fields.put(ARMOUR, "mass", Num(mass));
        let node = entry.node.ok_or("player is not mounted")?;
        let mut host = Host {
            instance,
            seat: entry.seat,
            input: Contact {
                feet: entry.seat,
                ..Default::default()
            },
            pack: self.pack_slot,
            result: Entry {
                control: entry.control,
                ..Default::default()
            },
            world: Some(world),
            rotation: body
                .mounted(&self.seat)
                .map_err(|e| e.to_string())?
                .rotation,
        };
        self.leave.run(
            &mut host,
            &mut fields,
            &[Object(ARMOUR), Object(PLAYER), Num(u8::from(forced) as f32)],
        )?;
        if !host.result.released || host.result.control {
            return Err("vehicle control was not released".into());
        }
        self.unmount.run(
            &mut host,
            &mut fields,
            &[
                Object(ARMOUR),
                Object(PLAYER),
                Object(instance.object),
                Num(node as f32),
            ],
        )?;
        host.result.fields = fields;
        Ok(host.result)
    }
    pub fn reset_notice(&self, entry: &mut Entry) -> Result<bool, String> {
        self.reset_notice
            .run(&mut (), &mut entry.fields, &[Object(PLAYER)])?;
        Ok(!entry
            .fields
            .get(PLAYER, "noSitMessage")
            .is_some_and(Val::truth))
    }
    pub fn sound(&self, entry: &Entry) -> Option<String> {
        self.sounds.get(entry.sound.as_ref()?).cloned()
    }
    pub fn reenable(&self, entry: &mut Entry) -> Result<bool, String> {
        self.remount
            .run(&mut (), &mut entry.fields, &[Object(PLAYER), Num(1.)])?;
        Ok(entry
            .fields
            .get(PLAYER, "mountVehicle")
            .is_some_and(Val::truth))
    }
}
impl Native for Host<'_> {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "flyingvehicledata"
            | "wheeledvehicledata"
            | "hovervehicledata"
            | "unmountvehiclesound"
            | "mountvehiclesound" => Ok(Text(key.into())),
            _ => Err(format!("unknown pilot name {key}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Object(PLAYER), k) if k.starts_with("inv[") => Ok(Num(0.)),
            (Empty, "lastpilot") | (Object(PARAM), "item") => Ok(Empty),
            (Object(WEAPON), "item") => Ok(Text(self.input.weapon.item().into())),
            _ => Err(format!("unknown pilot field {obj:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        let vehicle = self.instance.object;
        match (id, name, args) {
            (Some(PLAYER), "ismounted", []) => {
                return Ok(Num(
                    u8::from(self.world.is_some() && !self.result.released) as f32
                ))
            }
            (Some(PLAYER), "getobjectmount" | "getcontrolobject", []) => {
                return Ok(Object(vehicle))
            }
            (Some(PLAYER), "getdatablock", []) => return Ok(Object(ARMOUR)),
            (None, "isobject", [Empty]) => return Ok(Num(0.)),
            (None, "matrixmulvector", [_, vector]) => {
                let V(x, y, z) = as_vector(vector)?;
                let [a, b, c] = crate::shape::rotate(self.rotation, [x, y, z]);
                return Ok(vector_text(V(a, b, c)));
            }
            (Some(PLAYER), "checkdismountpoint", [a, b]) => {
                let (a, b) = (as_vector(a)?, as_vector(b)?);
                let world = self.world.ok_or("no dismount scene")?;
                return Ok(Num(u8::from(
                    world.cast(a, b - a).is_none()
                        && world.cast(b, crate::collision::UP * 2.3).is_none(),
                ) as f32));
            }
            (Some(PLAYER), "unmount", []) => self.result.released = true,
            (Some(PLAYER), "setcontrolobject", [Num(0.)]) => self.result.control = false,
            (Some(PLAYER), "setpilot", [Num(0.)]) => {}
            (Some(PLAYER), "playaudio", [Num(0.), Text(sound)]) => {
                self.result.sound = Some(sound.clone())
            }
            (Some(PLAYER), "applyimpulse", [_, impulse]) => {
                self.result.impulse = as_vector(impulse)?
            }
            (Some(PLAYER), "use", [Text(item)]) => {
                self.result.restored =
                    Some(Weapon::from_item(item).ok_or("unknown restored weapon")?)
            }
            (Some(PLAYER), "schedule", [Num(delay), Text(method), Num(1.)])
                if method.eq_ignore_ascii_case("setMountVehicle")
                    && (1. ..=60000.).contains(delay) =>
            {
                self.result.remount = Some(*delay as u32)
            }
            (Some(i), "setimagetrigger", [Num(slot), value])
                if i == vehicle && self.instance.mounted_images.contains_key(&(*slot as u32)) =>
            {
                self.result.triggers.insert(*slot as u32, value.truth());
            }
            (Some(PLAYER), "getstate", []) => return Ok(Text("Move".into())),
            (Some(PLAYER), "gettransform", []) => return Ok(vector_text(self.input.feet)),
            (Some(CLIENT), "isaicontrolled", []) => return Ok(Num(0.)),
            (Some(i), "getdatablock", []) if i == vehicle => return Ok(Object(DATA)),
            (Some(i), "getdamagestate", []) if i == vehicle => return Ok(Text("Enabled".into())),
            (Some(i), "getmountnodeobject", [Num(0.)]) if i == vehicle => {
                return Ok(Num(u8::from(self.input.occupied) as f32))
            }
            (Some(i), "getslottransform", [Num(0.)]) if i == vehicle => {
                return Ok(vector_text(self.seat))
            }
            (Some(i), "getmountedimage", [Num(slot)]) if i == vehicle => {
                return Ok(
                    if self.instance.mounted_images.contains_key(&(*slot as u32)) {
                        Object(PARAM)
                    } else {
                        Num(0.)
                    },
                )
            }
            (Some(i), "getname", []) if i == PARAM || i == WEAPON => return Ok(Object(i)),
            (Some(PLAYER), "getmountedimage", [Num(slot)]) if *slot == self.pack => {
                return Ok(Object(PACK))
            }
            (Some(PLAYER), "getmountedimage", [Num(0.)]) => {
                return Ok(
                    if self.input.unarmed
                        || (self.result.released && self.result.restored.is_none())
                    {
                        Num(0.)
                    } else {
                        Object(WEAPON)
                    },
                )
            }
            (Some(PLAYER), "schedule", [Num(ms), Text(method)])
                if method.eq_ignore_ascii_case("resetSitMessage") =>
            {
                self.result.reset = Some(*ms as u32)
            }
            (None, "messageclient", [Object(CLIENT), _, Text(_)]) => {
                self.result.message = Some(args.to_vec())
            }
            (None, "commandtoclient", [Object(CLIENT), cmd @ ..]) => {
                self.result.commands.push(cmd.to_vec())
            }
            (Some(i), "mountobject", [Object(PLAYER), Num(node)]) if i == vehicle => {
                self.result.node = Some(*node as u32)
            }
            (Some(i), "playaudio", [Num(0.), Text(sound)]) if i == vehicle => {
                self.result.sound = Some(sound.clone())
            }
            (Some(PLAYER), "settransform", [pos]) => {
                if self.result.released {
                    self.result.position = Some(as_vector(pos)?);
                }
            }
            (Some(PLAYER), "setactionthread", [Text(pose), ..]) => self.result.pose = pose.clone(),
            (Some(PLAYER), "unmountimage", [Num(0.)]) => {}
            (Some(PLAYER), "setcontrolobject", [Object(i)]) if *i == vehicle => {
                self.result.control = true
            }
            (Some(CLIENT), "setobjectactiveimage", [Object(i), Num(slot)]) if *i == vehicle => {
                self.result.active = Some(*slot as u32)
            }
            (Some(i), "gettarget", []) if i == vehicle => {
                return Ok(Num(self.instance.target as f32))
            }
            (Some(CLIENT), "getsensorgroup", []) => return Ok(Num(1.)),
            (None, "settargetsensorgroup", [Num(_), Num(_)]) => {}
            (Some(PLAYER), "getimagetrigger", [Num(slot)]) if *slot == self.pack => {
                return Ok(Num(u8::from(self.input.pack_on) as f32))
            }
            (Some(PLAYER), "setimagetrigger", [Num(slot), Num(0.)]) if *slot == self.pack => {
                self.result.stop_pack = true
            }
            (None, "$aivehicleset.add", [Object(i)]) if *i == vehicle => {}
            _ => return Err(format!("unknown pilot call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
