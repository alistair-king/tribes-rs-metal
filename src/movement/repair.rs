//! RepairGunImage callbacks own selection and rates. Keep the engine's beam,
//! image flags and object fields together until all calls for a step succeed.
use super::{RepairFrame, Simulation, DT, ENERGY_INTERVAL};
use crate::{
    collision::{self, World, INTERIOR, PLAYER_MASK, STATIC, UP, V},
    combat::Combat,
    image_state::{Cursor, Graph},
    script::{
        runtime::{as_vector, Fields, Native, Program, Val},
        Definitions,
    },
    settings::Repair,
};
use std::collections::BTreeMap;

const PLAYER: u32 = 1;
const CLIENT: u32 = 2;
const GUN: u32 = 3;
const BEAM: u32 = 4;
const GAME: u32 = 5;
const CLEANUP: u32 = 6;
const WALL: u32 = 7;
const PACK: u32 = 8;
const WEAPON: u32 = 9;
const PROJECTILE: u32 = FIXTURE_END + 1;
// Object IDs refer to the same slots across validation and repair calls.
const GENERATOR: u32 = 16;
const GENERATOR_END: u32 = GENERATOR + u8::BITS - 1;
const SENSORS_PER_KIND: u32 = 32;
const SENSOR_END: u32 = SENSOR + 2 * SENSORS_PER_KIND - 1;
const PRACTICE_END: u32 = PRACTICE + crate::targets::LIMIT as u32 - 1;
const FIXTURE: u32 = 256;
const FIXTURE_END: u32 = FIXTURE + u16::MAX as u32;
const SENSOR: u32 = 32;
const PRACTICE: u32 = 128;
const TARGET_CLIENT: u32 = 160;

#[derive(Debug)]
pub(crate) struct Scripts {
    pub sounds: Vec<crate::settings::StateSound>,
    pack_slot: f32,
    pack: Graph,
    pack_callbacks: BTreeMap<usize, Program>,
    pack_unmount: Program,
    graph: Graph,
    callbacks: BTreeMap<usize, Program>,
    mount: Program,
    unmount: Program,
}
impl Scripts {
    pub(crate) fn load<'a>(
        defs: &Definitions,
        gun: &'a str,
        pack: &'a str,
        method: impl Fn(&'a str, usize) -> Result<&'a str, String>,
    ) -> Result<Self, String> {
        let bind = |name: &str, method: &str| {
            Program::objects(
                defs,
                &format!("{name}::{method}"),
                &[
                    (gun, GUN, gun),
                    (pack, PACK, pack),
                    ("DefaultRepairBeam", BEAM, "RepairProjectileData"),
                    ("Game", GAME, "OfflineGame"),
                    ("MissionCleanup", CLEANUP, "SimGroup"),
                ],
            )
        };
        let mut sounds = Vec::new();
        let mut register = |name: &str, event: u32| {
            sounds.push(crate::settings::StateSound::read(
                defs,
                name,
                event,
                crate::combat::Weapon::Disc,
            )?);
            Ok(sounds.len() as u32)
        };
        let pack_graph = Graph::sustained(&defs.survey, pack, &mut register)?;
        let mut pack_callbacks = BTreeMap::new();
        for i in pack_graph.scripts() {
            pack_callbacks.insert(i, bind(pack, method(pack, i)?)?);
        }
        let graph = Graph::sustained(&defs.survey, gun, register)?;
        let mut callbacks = BTreeMap::new();
        for i in graph.scripts() {
            callbacks.insert(i, bind(gun, method(gun, i)?)?);
        }
        Ok(Self {
            sounds,
            pack_slot: crate::settings::pack::backpack_slot(defs)?,
            pack: pack_graph,
            pack_callbacks,
            pack_unmount: bind(pack, "onUnmount")?,
            graph,
            callbacks,
            mount: bind(gun, "onMount")?,
            unmount: bind(gun, "onUnmount")?,
        })
    }
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        let noop = || Program::test("(%g,%p,%slot){}");
        let mut survey = crate::script::Survey::default();
        survey.add("test",br#"datablock TestImage(Tool){
            stateName[0]="Activate";stateTimeoutValue[0]=0.25;stateTransitionOnTimeout[0]="Ready";
            stateName[1]="Ready";stateTransitionOnTriggerDown[1]="Scan";stateTransitionOnNoAmmo[1]="Ready";
            stateName[2]="Scan";stateScript[2]="check";stateTransitionOnLoaded[2]="Heal";
            stateTimeoutValue[2]=0.2;stateTransitionOnTimeout[2]="Scan";stateEnergyDrain[2]=3;
            stateName[3]="Heal";stateScript[3]="apply";stateFire[3]=true;stateEnergyDrain[3]=9;
            stateTimeoutValue[3]=0.2;stateTransitionOnTimeout[3]="Heal";stateTransitionOnTriggerUp[3]="Stop";
            stateName[4]="Stop";stateScript[4]="stop";stateTimeoutValue[4]=0.2;stateTransitionOnTimeout[4]="Ready";
        };"#).unwrap();
        survey
            .add(
                "pack",
                br#"datablock TestImage(Pack){
            stateName[0]="Idle";stateTransitionOnTriggerDown[0]="On";
            stateName[1]="On";stateScript[1]="start";stateTransitionOnTriggerUp[1]="Off";
            stateName[2]="Off";stateScript[2]="stop";stateTransitionOnTimeout[2]="Idle";
        };"#,
            )
            .unwrap();
        Self {
            sounds:vec![],pack_slot:2.,pack:Graph::scripted(&survey,"Pack").unwrap(),

            pack_unmount:Program::test("(%g,%p,%slot){%p.unmountImage(0);}"),
            pack_callbacks:BTreeMap::from([
            (1,Program::test("(%g,%p,%slot){%p.mountImage(%g.gun,0);}")),
            (2,Program::test("(%g,%p,%slot){%p.unmountImage(0);}")),
            ]),
            graph:Graph::scripted(&survey,"Tool").unwrap(),
            mount:noop(),unmount:noop(),
            callbacks:BTreeMap::from([
            (2,Program::test("(%g,%p,%slot){%p.setImageLoaded(%slot,%p.getEnergyLevel()>%g.cutOffEnergy);}")),
            (3,Program::test("(%g,%p,%slot){%p.setRepairRate(%g.repairFactorPlayer);}")),
            (4,Program::test("(%g,%p,%slot){%p.setRepairRate(0);%p.setImageLoaded(%slot,false);}")),
            ])
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct Session {
    fields: Fields,
    image: Image,
    cursor: Cursor,
    pack: Option<Cursor>,
}
impl super::RepairTool {
    pub(super) fn equipped(&self) -> bool {
        self.session.image.mounted
    }
}
#[derive(Default, Clone)]
struct Image {
    mounted: bool,
    pack_trigger: bool,
    loaded: bool,
    mask: u32,
    trigger: bool,
    rate: Option<(u32, f32)>,
    beam: Option<u32>,
    serial: u32,
}
struct Host<'a> {
    source: Option<usize>,
    config: &'a Repair,
    combat: &'a Combat,
    world: &'a World,
    eye: V,
    aim: V,
    image: &'a mut Image,
    contact: Option<(u32, f32)>,
    done: Option<(u32, Val)>,
    output: crate::settings::equipment::PackOutput,
}
fn sensor(id: u32) -> (usize, usize) {
    (
        ((id - SENSOR) / SENSORS_PER_KIND) as usize,
        ((id - SENSOR) % SENSORS_PER_KIND) as usize,
    )
}
fn generator(id: u32) -> u8 {
    1 << (id - GENERATOR)
}
fn kind(id: u32) -> u32 {
    match id {
        PLAYER | PRACTICE..=PRACTICE_END => PLAYER_MASK,
        GENERATOR..=GENERATOR_END | SENSOR..=SENSOR_END => STATIC,
        FIXTURE..=FIXTURE_END => collision::TURRET_MASK,
        WALL => INTERIOR,
        _ => 0,
    }
}
impl Host<'_> {
    fn energy(&self) -> f32 {
        self.source
            .and_then(|i| self.combat.range.repair_power(i))
            .unwrap_or(self.combat.energy)
    }
    fn damage(&self, id: u32) -> Option<f32> {
        let c = self.combat;
        match id {
            FIXTURE..=FIXTURE_END => c
                .fixtures
                .get((id - FIXTURE) as usize)
                .map(|t| t.state.damage),
            PLAYER => match self.source {
                Some(i) => c.range.damage_level(&c.settings.damage, i),
                None => Some((c.settings.tuning.armour.health - c.status.health).max(0.)),
            },
            GENERATOR..=GENERATOR_END => Some(c.generators.damage_level(generator(id))),
            SENSOR..=SENSOR_END => {
                let (k, i) = sensor(id);
                c.sensors[k]
                    .get(i)
                    .filter(|s| s.intact())
                    .map(|s| s.damage_level())
            }
            PRACTICE..=PRACTICE_END => c
                .range
                .damage_level(&c.settings.damage, (id - PRACTICE) as usize),
            _ => None,
        }
    }
    fn cast(&mut self, start: V, end: V, mask: u32) -> Val {
        self.image.mask |= mask;
        let Some(h) = self
            .combat
            .ray_cast_from(self.world, start, end - start, mask, self.source)
        else {
            return Val::Num(0.);
        };
        let id = if let Some(i) = h.fixture {
            FIXTURE + i as u32
        } else if let Some((k, i)) = h.sensor {
            SENSOR + k as u32 * SENSORS_PER_KIND + i as u32
        } else if let Some(i) = h.target {
            PRACTICE + i as u32
        } else if h.generator != 0 {
            GENERATOR + h.generator.trailing_zeros()
        } else {
            WALL
        };
        if id != WALL {
            self.contact = Some((id, (h.point - self.eye).length()));
        }
        Val::Ray(id, h.point, h.normal)
    }
}
impl Native for Host<'_> {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            "$weaponslot" => Ok(Val::Num(0.)),
            "look" | "repairprojectile" | "player" => Ok(Val::Text(name.into())),
            _ => collision::type_mask(name)
                .map(|m| Val::Num(m as f32))
                .ok_or_else(|| format!("unknown repair symbol {name}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        use Val::*;
        match (obj, key) {
            (Object(PACK), "gun") => Ok(Object(GUN)),
            (Object(GUN), "cutoffenergy") => Ok(Num(self.config.cutoff)),
            (Object(GUN), "repairfactorplayer") => Ok(Num(self.config.player)),
            (Object(GUN), "repairfactorobject") => Ok(Num(self.config.object)),
            (Object(BEAM), "beamrange") => Ok(Num(self.config.range)),
            (Object(PLAYER), "team") => Ok(Num(self.combat.range.team(self.source) as f32)),
            (Object(id @ FIXTURE..=FIXTURE_END), "team") => Ok(Num(self.combat.fixtures
                [(*id - FIXTURE) as usize]
                .team as f32)),
            (Object(id @ GENERATOR..=GENERATOR_END), "team") => Ok(Num(
                self.combat.generators.teams[(*id - GENERATOR) as usize].unwrap_or(0) as f32,
            )),
            (Object(id @ PRACTICE..=PRACTICE_END), "team") => {
                Ok(Num(
                    self.combat.range.team(Some((*id - PRACTICE) as usize)) as f32
                ))
            }
            (Object(SENSOR..=SENSOR_END), "team") => {
                Ok(Num(self.combat.range.team(self.source) as f32))
            }
            (Object(PLAYER), "client") => Ok(Object(CLIENT)),
            (
                Object(PLAYER),
                "repairprojectile" | "lastprojectile" | "repairing" | "repairingrate"
                | "selfrepairing" | "errmsgsent",
            ) => Ok(Num(0.)),
            (Object(PRACTICE..=PRACTICE_END), "client") => Ok(Object(TARGET_CLIENT)),
            (Object(TARGET_CLIENT), "name") => Ok(Text("Practice".into())),
            (Object(id), "notrepairable") if kind(*id) != 0 => Ok(Num(0.)),
            _ => Err(format!("unsupported repair field {obj:?}.{key}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        use Val::*;
        let Some(Object(target)) = fields.get("targetobject") else {
            return Err("missing repair target".into());
        };
        if !class.text()?.eq_ignore_ascii_case("RepairProjectile")
            || fields.get("datablock") != Some(&Object(BEAM))
            || fields.get("sourceobject") != Some(&Object(PLAYER))
            || fields.get("sourceslot") != Some(&Num(0.))
            || self.image.beam.is_some()
            || self.damage(*target).is_none()
        {
            return Err("invalid repair projectile".into());
        }
        self.image.beam = Some(*target);
        self.image.serial += 1;
        Ok(Object(PROJECTILE + self.image.serial))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "isdemo", []) | (Some(CLIENT), "isaicontrolled", []) => return Ok(Num(0.)),
            (None, "isobject", [v]) => {
                return Ok(Num(u8::from(match v {
                    Object(id) if *id >= PROJECTILE => {
                        self.image.beam.is_some() && *id == PROJECTILE + self.image.serial
                    }
                    Object(GUN | PACK | WEAPON) => true,
                    Object(id) => self.damage(*id).is_some(),
                    _ => false,
                }) as f32))
            }
            (Some(PLAYER), "getenergylevel", []) => return Ok(Num(self.energy())),
            (Some(PLAYER), "ispilot", []) => return Ok(Num(0.)),
            (Some(PLAYER), "setarmthread", [Text(_)]) => {}
            (Some(PLAYER), "getmountedimage", [Num(0.)]) => {
                return Ok(Object(if self.image.mounted { GUN } else { WEAPON }))
            }
            (Some(GUN), "getname", []) => return Ok(Text(self.config.scripts.graph.name.clone())),
            (Some(WEAPON), "getname", []) => {
                return Ok(Text(
                    self.combat.settings.graphs[self.combat.status.weapon as usize]
                        .name
                        .clone(),
                ))
            }
            (Some(PLAYER), "mountimage", [Object(GUN), Num(0.)]) => self.image.mounted = true,
            (Some(PLAYER), "unmountimage", [Num(0.)]) => self.image.mounted = false,
            (Some(PLAYER), "getmuzzlepoint", [Num(0.)]) => return Ok(Vector(self.eye)),
            (Some(PLAYER), "getmuzzlevector", [Num(0.)]) => return Ok(Vector(self.aim)),
            (Some(PLAYER), "setimageammo", [Num(0.), Num(1.)]) => {}
            (Some(PLAYER), "setimageloaded", [Num(0.), v]) => self.image.loaded = v.truth(),
            (Some(PLAYER), "setimagetrigger", [Num(slot), v]) => {
                if *slot == 0. {
                    self.image.trigger = v.truth()
                } else if *slot == self.config.scripts.pack_slot {
                    self.image.pack_trigger = v.truth()
                } else {
                    return Err("unknown image slot".into());
                }
            }
            (None, "containerraycast", [from, to, Num(mask), Object(PLAYER)]) => {
                return Ok(self.cast(as_vector(from)?, as_vector(to)?, *mask as u32))
            }
            (Some(id @ FIXTURE..=FIXTURE_END), "gettype", [])
                if !self.combat.fixtures[(id - FIXTURE) as usize].turret() =>
            {
                return Ok(Num(STATIC as f32))
            }
            (Some(id), "gettype", []) => return Ok(Num(kind(id) as f32)),
            (Some(id), "getdamagelevel", []) => {
                return self
                    .damage(id)
                    .map(Num)
                    .ok_or("invalid repair object".into())
            }
            (Some(id @ FIXTURE..=FIXTURE_END), "getgamename" | "getclassname", []) => {
                if !self.combat.fixtures[(id - FIXTURE) as usize].turret() {
                    return Ok(Text(
                        if name == "getgamename"
                            && self.combat.fixtures[(id - FIXTURE) as usize]
                                .station()
                                .is_some()
                        {
                            "Station"
                        } else if name == "getgamename" {
                            "Sensor"
                        } else {
                            "StaticShape"
                        }
                        .into(),
                    ));
                }
                return Ok(Text("Turret".into()));
            }
            (Some(id), "getclassname", []) => {
                return Ok(Text(
                    if kind(id) == PLAYER_MASK {
                        "Player"
                    } else {
                        "StaticShape"
                    }
                    .into(),
                ))
            }
            (Some(id), "getgamename", []) if kind(id) == STATIC => {
                return Ok(Text(
                    if id < SENSOR { "Generator" } else { "Sensor" }.into(),
                ))
            }
            (None, "gettaggedstring", [v]) => return Ok(v.clone()),
            (Some(id), "getrepairrate", []) => {
                return Ok(Num(self
                    .image
                    .rate
                    .filter(|(t, _)| *t == id)
                    .map_or(0., |(_, r)| r)))
            }
            (Some(id), "setrepairrate", [Num(rate)])
                if (0.0..=1e6).contains(rate) && kind(id) != 0 =>
            {
                if self.image.rate.is_some_and(|(t, _)| t != id) {
                    return Err("multiple repair rates".into());
                }
                self.image.rate = (*rate > 0.).then_some((id, *rate));
            }
            (Some(id), "delete", []) if id == PROJECTILE + self.image.serial => {
                self.image.beam = None
            }
            (Some(CLEANUP), "add", [Object(id)]) if *id == PROJECTILE + self.image.serial => {}
            (None, "messageclient", [Object(CLIENT), Text(_), ..]) => {
                self.output.messages.push(args.to_vec());
            }
            (Some(GAME), "objectrepaired", [Object(id), name]) => {
                self.done = Some((*id, name.clone()))
            }
            (None, "commandtoclient", [Object(CLIENT), Text(cmd)]) => {
                self.output.commands.push(cmd.clone());
            }
            _ => return Err(format!("unsupported repair call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}

impl Host<'_> {
    fn callback(&mut self, program: &Program, fields: &mut Fields) -> Result<(), String> {
        program.run(
            self,
            fields,
            &[Val::Object(GUN), Val::Object(PLAYER), Val::Num(0.)],
        )?;
        Ok(())
    }
    fn advance(
        &mut self,
        fields: &mut Fields,
        cursor: &mut Cursor,
        fire: bool,
    ) -> Result<f32, String> {
        let scripts = &self.config.scripts;
        self.image.trigger = fire;
        let cost = scripts.graph.advance_scripted(
            cursor,
            DT,
            self.energy() >= self.config.minimum,
            self.image.loaded,
            fire,
            |slot| {
                self.image.mask = 0;
                self.callback(&scripts.callbacks[&slot], fields)?;
                Ok((self.image.loaded, self.image.trigger))
            },
        )?;
        // Keep occlusion and the displayed endpoint current between timed script calls.
        if self.image.beam.is_some() && self.contact.is_none() {
            self.cast(
                self.eye,
                self.eye + self.aim * self.config.range,
                self.image.mask,
            );
        }
        Ok(cost)
    }
}

enum Change {
    Trigger(bool),
    RemovePack,
    ReplaceGun,
}
impl Host<'_> {
    fn pack_callback(&mut self, program: &Program, fields: &mut Fields) -> Result<(), String> {
        let slot = self.config.scripts.pack_slot;
        program.run(
            self,
            fields,
            &[Val::Object(PACK), Val::Object(PLAYER), Val::Num(slot)],
        )?;
        Ok(())
    }
    fn change(
        &mut self,
        change: Change,
        fields: &mut Fields,
        pack: &mut Cursor,
    ) -> Result<(), String> {
        let scripts = &self.config.scripts;
        let before = self.image.mounted;
        match change {
            Change::Trigger(down) => {
                self.image.pack_trigger = down;
                scripts
                    .pack
                    .advance_scripted(pack, 0., true, false, down, |slot| {
                        self.pack_callback(&scripts.pack_callbacks[&slot], fields)?;
                        Ok((false, self.image.pack_trigger))
                    })?;
            }
            Change::RemovePack => self.pack_callback(&scripts.pack_unmount, fields)?,
            Change::ReplaceGun => self.image.mounted = false,
        }
        // Commit the resulting slot change only after both image callbacks succeed.
        if before != self.image.mounted {
            let entry = if self.image.mounted {
                &scripts.mount
            } else {
                &scripts.unmount
            };
            self.callback(entry, fields)?;
        }
        Ok(())
    }
}
fn repair_asset(c: &mut Combat, world: &World, id: u32, amount: f32) -> Option<f32> {
    match id {
        FIXTURE..=FIXTURE_END => c.fixtures.get_mut((id - FIXTURE) as usize)?.repair(amount),
        GENERATOR..=GENERATOR_END => {
            let bit = generator(id);
            let (_, center, _) = world.generators.iter().find(|g| g.0 == bit)?;
            c.generators
                .repair(c.settings.generator.as_ref()?, bit, *center, amount)
        }
        _ => None,
    }
}
impl Session {
    pub(crate) fn audio(
        &mut self,
        scripts: &Scripts,
        delta: V,
        right: V,
        out: &mut [crate::EmitterFrame],
    ) {
        let active = scripts.graph.sound(self.cursor);
        let shot = std::mem::take(&mut self.cursor.pending_sound);
        let mut pack_active = 0;
        let mut pack_shot = 0;
        if let Some(pack) = &mut self.pack {
            pack_active = scripts.pack.sound(*pack);
            pack_shot = std::mem::take(&mut pack.pending_sound);
        }
        let pan = crate::combat::stereo_pan(delta, right);
        for (index, (voice, clip)) in out.iter_mut().zip(&scripts.sounds).enumerate() {
            let id = index as u32 + 1;
            let playing = if clip.looping {
                active == id || pack_active == id
            } else {
                shot == id || pack_shot == id
            };
            let volume = if self.image.mounted {
                clip.gain(delta.length())
            } else {
                0.
            };
            *voice = crate::EmitterFrame {
                volume: if clip.looping && !playing { 0. } else { volume },
                pan,
                looping: clip.looping as u32,
                start: (playing && volume > 0.) as u32,
            };
        }
    }
    fn credit(
        &self,
        live: &mut crate::script::ctf::Live,
        c: &Combat,
        source: Option<usize>,
        done: Option<(u32, Val)>,
    ) -> Result<(), String> {
        let id = done
            .as_ref()
            .map(|v| v.0)
            .or_else(|| self.image.rate.map(|v| v.0));
        if let Some(id) = id {
            let object = match id {
                FIXTURE..=FIXTURE_END => c.fixtures.get((id - FIXTURE) as usize).map(|t| t.id),
                GENERATOR..=GENERATOR_END => live.generator_id(generator(id)),
                _ => None,
            };
            if let Some(object) = object {
                let soiled = self
                    .fields
                    .get(id, "soiledByEnemyRepair")
                    .is_some_and(Val::truth);
                live.repair_asset(
                    object,
                    source,
                    self.fields.get(id, "repairedBy") == Some(&Val::Object(CLIENT)),
                    soiled,
                    done.map(|v| v.1),
                )?;
            }
        }
        Ok(())
    }

    // Use the same pack trigger, image graph, script callbacks and contact check as local fire.
    pub(crate) fn service(
        &mut self,
        live: &mut crate::script::ctf::Live,
        c: &mut Combat,
        world: &World,
        i: usize,
        eye: V,
        aim: V,
    ) -> Result<Option<V>, String> {
        self.service_step(c, world, eye, aim, true, Some((live, i)))
    }

    // Replay uses the recorded trigger and ignores scoring. Only the
    // original image callbacks can set a rate and change equipment health.
    pub(crate) fn replay(
        &mut self,
        c: &mut Combat,
        world: &World,
        eye: V,
        aim: V,
        fire: bool,
    ) -> Option<V> {
        c.settings.repair.as_ref()?;
        // A recording move spans four live simulation steps. Run the
        // same state timeouts and repair integration as live players.
        let steps = (crate::network::MOVE_MS as f32 / (1000. * DT)).round() as usize;
        let mut point = None;
        for _ in 0..steps {
            match self.service_step(c, world, eye, aim, fire, None) {
                Ok(hit) => point = hit,
                Err(err) => {
                    eprintln!("Replay repair callback failed {err}");
                    *self = Self::default();
                    return None;
                }
            }
        }
        point
    }

    fn service_step(
        &mut self,
        c: &mut Combat,
        world: &World,
        eye: V,
        aim: V,
        fire: bool,
        bot: Option<(&mut crate::script::ctf::Live, usize)>,
    ) -> Result<Option<V>, String> {
        let config = c.settings.repair.as_ref().ok_or("missing repair image")?;
        let mut host = Host {
            source: bot.as_ref().map(|(_, i)| *i),
            config,
            combat: c,
            world,
            eye,
            aim,
            image: &mut self.image,
            contact: None,
            done: None,
            output: Default::default(),
        };
        if !host.image.mounted {
            let pack = self
                .pack
                .get_or_insert_with(|| config.scripts.pack.start(false));
            host.change(Change::Trigger(true), &mut self.fields, pack)?;
            if !host.image.mounted {
                return Ok(None);
            }
            self.cursor = config.scripts.graph.start(false);
        }
        let cost = host.advance(&mut self.fields, &mut self.cursor, fire)?;
        // Recorded damage from other shooters can be missing from the
        // preview. Draw the attempted repair on a visible equipment hit,
        // without inventing any damage or overriding the scripted rate.
        let replay = bot.is_none() && fire;
        if replay && host.contact.is_none() && host.image.mask != 0 {
            host.cast(eye, eye + aim * config.range, host.image.mask);
        }
        let Host { done, contact, .. } = host;
        if let Some((live, i)) = bot {
            self.credit(live, c, Some(i), done)?;
            c.range.drain_repair(i, cost);
        }
        if let Some((id, rate)) = self.image.rate {
            if self.image.beam == Some(id)
                && contact.is_some_and(|(hit, _)| hit == id)
                && repair_asset(c, world, id, rate * DT / ENERGY_INTERVAL).is_some()
            {
                return Ok(contact.map(|(_, distance)| eye + aim * distance));
            }
        }
        Ok(if replay {
            contact.map(|(_, distance)| eye + aim * distance)
        } else {
            None
        })
    }
}
impl Simulation {
    pub fn toggle_repair(&mut self) {
        if self.worn_pack() == Some(crate::settings::Pack::Repair) {
            self.toggle_pack();
        }
    }
    pub(super) fn repair_trigger(&self) -> bool {
        self.repair.session.image.pack_trigger
    }
    pub fn equip_repair(&mut self) {
        self.set_repair_trigger(true);
    }
    pub(super) fn set_repair_trigger(&mut self, down: bool) {
        if self.worn_pack() == Some(crate::settings::Pack::Repair) && self.combat.status.health > 0.
        {
            self.change_repair(Change::Trigger(down));
        }
    }
    pub(super) fn stow_repair(&mut self) {
        if self.repair.session.pack.is_some() {
            let mounted = self.repair.equipped();
            if self.worn_pack() == Some(crate::settings::Pack::Repair) {
                self.change_repair(Change::ReplaceGun);
            } else {
                self.change_repair(Change::RemovePack);
            }
            self.repair = Default::default();
            self.wait_for_release |= mounted;
        }
    }
    fn change_repair(&mut self, change: Change) {
        let Some(config) = &self.combat.settings.repair else {
            return;
        };
        let mut next = self.repair.session.clone();
        let pack = next
            .pack
            .get_or_insert_with(|| config.scripts.pack.start(false));
        let mut host = Host {
            source: None,
            config,
            combat: &self.combat,
            world: &self.world,
            eye: self.pos + UP * self.combat.eye_height(),
            aim: UP,
            image: &mut next.image,
            contact: None,
            done: None,
            output: Default::default(),
        };
        if let Err(e) = host.change(change, &mut next.fields, pack) {
            eprintln!("repair image change: {e}");
            return;
        }
        let output = host.output;
        if self.repair.equipped() != next.image.mounted {
            if next.image.mounted {
                next.cursor = config.scripts.graph.start(false);
                self.combat.release_trigger();
            } else {
                // The repair sight belongs to this mount. A station can
                // stow it without immediately mounting another weapon.
                self.combat.weapon_hud.reticle = None;
                self.wait_for_release = true;
            }
            self.repair = Default::default();
        }
        self.repair.session = next;
        self.sync_weapon_hud();
        self.combat.publish_pack_output(output);
    }
    pub(super) fn apply_repair(&mut self, fire: bool, aim: V) {
        let tool = &mut self.repair;
        tool.frame = RepairFrame::default();
        if !tool.equipped() {
            return;
        }
        let Some(config) = &self.combat.settings.repair else {
            return;
        };
        let mut next = tool.session.clone();
        let mut host = Host {
            source: None,
            config,
            combat: &self.combat,
            world: &self.world,
            eye: self.pos + UP * self.combat.eye_height(),
            aim,
            image: &mut next.image,
            contact: None,
            done: None,
            output: Default::default(),
        };
        let cost = match host.advance(&mut next.fields, &mut next.cursor, fire) {
            Ok(cost) => cost,
            Err(e) => {
                eprintln!("repair callback: {e}");
                self.stow_repair();
                return;
            }
        };
        let Host {
            done,
            contact,
            output,
            ..
        } = host;
        if let Some(live) = &mut self.ctf {
            if let Err(e) = next.credit(live, &self.combat, None, done) {
                eprintln!("CTF repair failed {e}");
                self.combat.callback_error = true;
            }
        }
        self.combat.publish_pack_output(output);
        tool.session = next;
        tool.held = fire;
        let image = &tool.session.image;
        self.combat.energy = (self.combat.energy - cost).max(0.);
        let Some((id, rate)) = image.rate else {
            return;
        };
        let distance = if id == PLAYER {
            0.
        } else {
            let Some((target, distance)) = contact else {
                return;
            };
            if target != id || image.beam != Some(id) {
                return;
            }
            distance
        };
        let amount = rate * DT / ENERGY_INTERVAL;
        let c = &mut self.combat;
        let (target, fraction) = match id {
            PLAYER => {
                let maximum = c.settings.tuning.armour.health;
                c.status.health = (c.status.health + amount).min(maximum);
                (-1, Some(c.status.health / maximum))
            }
            GENERATOR..=GENERATOR_END => (
                1 + (id - GENERATOR) as i32,
                repair_asset(c, &self.world, id, amount),
            ),
            SENSOR..=SENSOR_END => {
                let (k, i) = sensor(id);
                (
                    9 + k as i32,
                    c.sensors[k].get_mut(i).and_then(|s| s.repair(amount)),
                )
            }
            FIXTURE..=FIXTURE_END => (
                if c.fixtures[(id - FIXTURE) as usize].station().is_some() {
                    13
                } else if c.fixtures[(id - FIXTURE) as usize].sensor() {
                    10
                } else {
                    12
                },
                repair_asset(c, &self.world, id, amount),
            ),
            PRACTICE..=PRACTICE_END => (
                11,
                c.range
                    .repair(&c.settings.damage, (id - PRACTICE) as usize, amount),
            ),
            _ => return,
        };
        if let Some(fraction) = fraction {
            tool.frame = RepairFrame {
                target,
                distance,
                fraction,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the local base game installer"]
    fn stock_and_edited_repair_callbacks() {
        let mut files = BTreeMap::new();
        crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |name, b| {
            if Definitions::selected(name) || name == "scripts/inventory.cs" {
                files.insert(name.to_owned(), b.to_vec());
            }
        })
        .unwrap();
        let path = "scripts/packs/repairpack.cs";
        let source = String::from_utf8(files[path].clone()).unwrap();
        let (_, stock) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut make = |script: &str| {
            files.insert(path.to_owned(), script.as_bytes().to_vec());
            let mut defs = Definitions::load(&files).unwrap();
            defs.callbacks(&String::from_utf8(files["scripts/inventory.cs"].clone()).unwrap())
                .unwrap();
            let mut settings = crate::settings::baseline();
            settings.equipment = stock.equipment.clone();
            settings.pack_use = Some(
                crate::settings::pack_use::Scripts::read(&defs)
                    .unwrap()
                    .into(),
            );
            settings.repair = Some(Repair::read(&defs).unwrap());
            let mut world = World::empty();
            world.insert(V(-20., -20., 0.), V(20., -20., 0.), V(0., 20., 0.));
            let mut sim = Simulation::from_world(world, settings);
            sim.combat.worn_pack = Some(crate::settings::Pack::Repair);
            sim.equip_repair();
            for _ in 0..35 {
                sim.repair_step(false, UP);
            }
            sim
        };
        // The pack script decides whether to mount, and a fault after the
        // native request must leave the previous slot untouched.
        let mount = "%obj.mountImage(RepairGunImage, $WeaponSlot);";
        assert!(source.contains(mount));
        let denied = make(&source.replace(mount, "return;"));
        assert!(denied.repair_frame().is_none());
        let mut failed = make(&source.replace(mount, &format!("{mount} %obj.unavailable();")));
        assert!(failed.repair_frame().is_none());
        assert!(!failed.repair.session.image.pack_trigger);
        assert_eq!(failed.take_hud_notice(), Default::default());

        let mut idle = make(&source);
        assert_eq!(
            idle.take_hud_notice(),
            ("Repair pack activated.".into(), None)
        );
        idle.repair_step(true, UP);
        assert_eq!(idle.take_hud_notice().0, "No target to repair.");
        for _ in 0..60 {
            idle.repair_step(true, UP);
            assert_eq!(idle.take_hud_notice(), Default::default());
        }

        let mut healed = make(&source.replace("Repairing self.", "Restoring armour."));
        healed.combat.damage(0.0001);
        healed.repair_step(true, UP);
        assert_eq!(healed.take_hud_notice().0, "Restoring armour.");
        for _ in 0..24 {
            healed.repair_step(true, UP);
        }
        assert_eq!(healed.take_hud_notice().0, "Repairs completed on self.");

        let mut toggle = make(
            &source
                .replace(
                    "%obj.setImageAmmo(%slot,true);",
                    "%obj.setImageAmmo(%slot,true); %obj.testMounted = 1;",
                )
                .replace(
                    "%obj.setImageTrigger($BackpackSlot, false);",
                    "%obj.setImageTrigger($BackpackSlot, false); %obj.testMounted = 0;",
                ),
        );
        assert_eq!(
            toggle.repair.session.fields.get(PLAYER, "testMounted"),
            Some(&Val::Num(1.))
        );
        toggle.combat.damage(0.2);
        toggle.repair_step(true, UP);
        assert!(toggle.repair.session.image.rate.is_some());
        toggle.toggle_repair();
        assert!(toggle.repair_frame().is_none() && toggle.wait_for_release);
        assert!(toggle.repair.session.image.rate.is_none());
        assert_eq!(
            toggle.repair.session.fields.get(PLAYER, "testMounted"),
            Some(&Val::Num(0.))
        );
        toggle.toggle_repair();
        assert!(toggle.repair_frame().is_some());
        let ammo = toggle.combat.status.ammo;
        let mut input = crate::movement::Input {
            fire: true,
            select: Some(toggle.combat.status.weapon),
            ..Default::default()
        };
        toggle.advance(0.016, input);
        assert!(toggle.repair_frame().is_none());
        input.select = None;
        toggle.advance(0.016, input);
        assert_eq!(toggle.combat.status.ammo, ammo);
        toggle.advance(0.016, Default::default());
        toggle.advance(0.016, input);
        assert_eq!(toggle.combat.status.ammo, ammo - 1);

        let mut removed = make(&source);
        removed.combat.damage(0.2);
        removed.repair_step(true, UP);
        assert!(removed.repair.session.image.rate.is_some());
        removed.change_repair(Change::RemovePack);
        assert!(removed.repair_frame().is_none());
        assert!(removed.repair.session.image.rate.is_none());
        assert!(!removed.repair.session.image.pack_trigger);

        let mut s = make(&source);
        s.combat.damage(0.2);
        let before = s.combat.status.health;
        let r = s.combat.settings.repair.as_ref().unwrap().clone();
        s.combat.energy = r.cutoff;
        s.repair_step(true, UP);
        assert_eq!(s.combat.status.health, before);
        s.combat.energy = 30.;
        for _ in 0..23 {
            s.repair_step(true, UP);
            assert_eq!(s.combat.status.health, before);
        }
        s.repair_step(true, UP);
        let gain = s.combat.status.health - before;
        assert!((gain - r.player * DT / ENERGY_INTERVAL).abs() < 1e-6);
        assert_eq!(s.repair.frame.target, -1);
        s.combat.energy = r.minimum - 0.01;
        s.repair_step(true, UP);
        assert_eq!(s.repair.frame.target, 0);
        assert!(s.repair.session.image.rate.is_none());
        let mut edited = make(
            &source
                .replace("<= %this.cutOffEnergy", "< %this.cutOffEnergy")
                .replace(
                    " + RepairGunImage.repairFactorPlayer",
                    " + 2 * RepairGunImage.repairFactorPlayer",
                ),
        );
        edited.combat.damage(0.2);
        edited.combat.energy = r.cutoff;
        edited.repair_step(true, UP);
        assert!((edited.combat.status.health - before - 2. * gain).abs() < 1e-6);

        let mut faster = make(
            &source
                .replace("stateTimeoutValue[3] = 0.2", "stateTimeoutValue[3] = 0.04")
                .replace("stateEnergyDrain[3] = 3", "stateEnergyDrain[3] = 6"),
        );
        faster.combat.damage(0.2);
        faster.combat.energy = r.cutoff;
        faster.repair_step(true, UP);
        assert!((r.cutoff - faster.combat.energy - 6. * DT).abs() < 1e-6);
        faster.combat.energy = 30.;
        for _ in 0..3 {
            faster.repair_step(true, UP);
            assert_eq!(faster.repair.frame.target, 0);
        }
        faster.repair_step(true, UP);
        assert_eq!(faster.repair.frame.target, -1);

        let mut broken = make(&source.replace(
            "startRepairing(%obj, true);",
            "startRepairing(%obj, true); %obj.unavailable();",
        ));
        broken.combat.damage(0.2);
        let energy = broken.combat.energy;
        broken.repair_step(true, UP);
        assert_eq!(
            (broken.combat.status.health, broken.combat.energy),
            (before, energy)
        );
        assert!(broken.repair_frame().is_none() && broken.wait_for_release);

        let mut s = make(&source);
        let a = V(0., 1., 0.);
        let b = V(1., 0., 0.);
        let mut target = make(&source);
        let c = &mut target.combat;
        assert!(c.range.place(
            &target.world,
            &c.settings.damage,
            a * 5. + UP * 6.,
            UP * -1.,
            0
        ));
        target.repair_step(true, a);
        assert_eq!(target.take_hud_notice().0, "Target is not damaged.");
        let c = &mut target.combat;
        c.range.bullet(&c.settings.damage, 0);
        for _ in 0..24 {
            target.repair_step(true, a);
        }
        assert_eq!(target.take_hud_notice().0, "Repairing Practice.");
        let c = &mut target.combat;
        assert_eq!(c.range.repair(&c.settings.damage, 0, 1.), Some(1.));
        for _ in 0..25 {
            target.repair_step(true, a);
        }
        assert_eq!(target.take_hud_notice().0, "Repairs completed.");
        assert!(target.repair.session.image.beam.is_none());

        for (i, aim) in [a, b].into_iter().enumerate() {
            let c = &mut s.combat;
            assert!(c.range.place(
                &s.world,
                &c.settings.damage,
                aim * 5. + UP * 6.,
                UP * -1.,
                0
            ));
            c.range.bullet(&c.settings.damage, i);
            if i == 1 {
                for _ in 0..23 {
                    s.repair_step(true, aim);
                    assert_eq!(s.repair.frame.target, 0);
                    assert_eq!(s.repair.session.image.beam, Some(PRACTICE));
                }
            }
            s.repair_step(true, aim);
            assert_eq!(s.repair.frame.target, 11, "target {i}");
            assert_eq!(s.take_hud_notice().0, "Repairing Practice.");
            assert_eq!(s.repair.session.image.beam, Some(PRACTICE + i as u32));
            assert!((s.repair.frame.fraction - (0.75 + gain)).abs() < 1e-6);
        }
        s.repair_step(true, b);
        assert_eq!(s.repair.frame.target, 11);
        assert!((s.repair.frame.fraction - (0.75 + 2. * gain)).abs() < 1e-6);
        s.world.insert(V(2., -3., 0.), V(2., 3., 0.), V(2., 0., 5.));
        s.repair_step(true, b);
        assert_eq!(s.repair.frame.target, 0);
        for _ in 0..23 {
            s.repair_step(true, b);
            assert_eq!(s.repair.frame.target, 0);
        }
        assert!(s.repair.session.image.beam.is_none());
        assert_eq!(s.take_hud_notice().0, "Repair target no longer in range.");
        s.repair_step(true, a);
        assert_eq!(s.repair.frame.target, 11);
        s.repair_step(false, a);
        assert!(s.repair.session.image.beam.is_none() && s.repair.session.image.rate.is_none());
    }
}

#[test]
#[ignore = "requires local installer"]
fn fixed_turret_repair() {
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let terrain = inv.terrain("titan").unwrap();
    let mut sim = Simulation::from_world(World::empty(), settings);
    sim.ctf = terrain.ctf;
    sim.ctf.as_ref().unwrap().install_turrets(&mut sim.combat);
    let index = sim
        .combat
        .fixtures
        .iter()
        .position(|t| t.team == 1)
        .unwrap();
    sim.ctf_tick();
    let origin = sim.combat.fixtures[index].center;
    for _ in 0..80 {
        sim.combat.hit_fixture(
            index,
            crate::combat::Hit {
                slot: crate::combat::Weapon::Disc as usize,
                owner: Some(0),
                amount: 0.2,
                point: origin,
                momentum: V::default(),
            },
        );
        if !sim.combat.fixtures[index].enabled() {
            break;
        }
    }
    assert!(sim.combat.fixtures[index].intact() && !sim.combat.fixtures[index].enabled());
    sim.ctf
        .as_mut()
        .unwrap()
        .fire_turrets(&mut sim.combat, &sim.world, 0.008)
        .unwrap();
    let t = &mut sim.combat.fixtures[index];
    let before = t.state.damage;
    sim.pos = t.center - UP * (sim.combat.eye_height() + 6.);
    sim.combat.worn_pack = Some(crate::settings::Pack::Repair);
    sim.equip_repair();
    for _ in 0..35 {
        sim.repair_step(false, UP);
    }
    for _ in 0..50 {
        sim.repair_step(true, UP);
    }
    assert_eq!(sim.repair.frame.target, 12);
    assert!(sim.combat.fixtures[index].state.damage < before);
    for _ in 0..1600 {
        sim.combat.energy = sim.combat.settings.tuning.armour.capacity;
        sim.repair_step(true, UP);
        if sim.ctf.as_ref().unwrap().local_stat("turretRepairs") > 0. {
            break;
        }
    }
    assert!(!sim.combat.callback_error);
    assert_eq!(sim.combat.fixtures[index].state.damage, 0.);
    assert_eq!(sim.ctf.as_ref().unwrap().local_stat("turretRepairs"), 1.);
    // A partial repair of an opposing asset suppresses a later destruction bonus.
    sim.repair_step(false, UP);
    let enemy = sim
        .combat
        .fixtures
        .iter()
        .position(|t| t.team == 2)
        .unwrap();
    let center = sim.combat.fixtures[enemy].center;
    sim.combat.fixtures[enemy].state.damage = 0.5;
    sim.pos = center - UP * (sim.combat.eye_height() + 6.);
    for _ in 0..50 {
        sim.repair_step(false, UP);
    }
    for _ in 0..50 {
        sim.repair_step(true, UP);
    }
    assert!(sim.combat.fixtures[enemy].state.damage < 0.5);
    sim.repair_step(false, UP);
    sim.combat.hit_fixture(
        enemy,
        crate::combat::Hit {
            slot: crate::combat::Weapon::Disc as usize,
            owner: None,
            amount: 100.,
            point: center,
            momentum: V::default(),
        },
    );
    assert!(!sim.combat.fixtures[enemy].intact());
    sim.ctf
        .as_mut()
        .unwrap()
        .fire_turrets(&mut sim.combat, &sim.world, 0.008)
        .unwrap();
    assert_eq!(sim.ctf.as_ref().unwrap().local_stat("turretDestroys"), 0.);
}

#[test]
#[ignore = "requires local installer"]
fn ctf_generator_repair() {
    use crate::settings::static_damage::Condition;
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let terrain = inv.terrain("archipelago").unwrap();
    let mut mesh = inv.interiors(&terrain.instances).unwrap();
    inv.append_generators(&mut mesh, &terrain, &settings)
        .unwrap();
    let mut sim = Simulation::new(&terrain, &mesh, settings);
    let assign = |s: &mut Simulation| {
        s.ctf
            .as_ref()
            .unwrap()
            .assign_generator_teams(&mut s.combat)
    };
    assign(&mut sim);
    let i = sim
        .combat
        .generators
        .teams
        .iter()
        .position(|t| *t == Some(1))
        .unwrap();
    let bit = 1 << i;
    let [x, y, z, _] = terrain.generators[i];
    assert!(sim.place([x, y - 6., z + 1.5]));
    assign(&mut sim);
    let aim = V(0., 1., 0.);
    sim.combat.worn_pack = Some(crate::settings::Pack::Repair);
    sim.equip_repair();
    sim.ctf_tick();
    for _ in 0..35 {
        sim.repair_step(false, aim);
    }
    // The second repair restores chip damage without another disable.
    for disable in [true, false] {
        let center = V(x, y, z);
        for time in 0..100 {
            sim.combat.generators.receive(
                &sim.combat.settings,
                bit,
                center,
                crate::combat::Hit {
                    slot: crate::combat::Weapon::Disc as usize,
                    owner: Some(0),
                    amount: 0.1,
                    point: center,
                    momentum: V::default(),
                },
                2,
                time,
            );
            if !disable || sim.combat.generators.condition(bit) != Condition::Enabled {
                break;
            }
        }
        assert!(sim.combat.generators.damage_level(bit) > 0.);
        assert_eq!(
            sim.combat.generators.condition(bit),
            if disable {
                Condition::Disabled
            } else {
                Condition::Enabled
            }
        );
        sim.ctf_tick();
        for _ in 0..1800 {
            sim.combat.energy = sim.combat.settings.tuning.armour.capacity;
            sim.repair_step(true, aim);
            if sim.combat.generators.damage_level(bit) == 0.
                && sim.repair.session.image.rate.is_none()
            {
                break;
            }
        }
        for _ in 0..35 {
            sim.repair_step(false, aim);
        }
        sim.ctf_tick();
        assert!(!sim.combat.callback_error);
        assert_eq!(sim.combat.generators.damage_level(bit), 0.);
        assert_eq!(sim.ctf.as_ref().unwrap().local_stat("genRepairs"), 1.);
    }
}

#[test]
#[ignore = "requires local installer"]
fn ctf_pulse_repair() {
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let t = inv.terrain("titan").unwrap();
    let mut sim = Simulation::new(&t, &crate::Mesh::default(), settings);
    let i = sim
        .combat
        .fixtures
        .iter()
        .position(|s| s.sensor() && s.team == 1)
        .unwrap();
    let center = sim.combat.fixtures[i].center;
    for _ in 0..100 {
        sim.combat.hit_fixture(
            i,
            crate::combat::Hit {
                owner: Some(0),
                slot: crate::combat::Weapon::Disc as usize,
                point: center,
                amount: 0.1,
                momentum: V::default(),
            },
        );
        if !sim.combat.fixtures[i].enabled() {
            break;
        }
    }
    assert!(sim.combat.fixtures[i].intact() && !sim.combat.fixtures[i].enabled());
    sim.stations.sync_power(&sim.combat).unwrap();
    sim.ctf_tick();
    let aim = V(0., 1., 0.);
    sim.pos = center - aim * 7. - UP * sim.combat.eye_height();
    sim.combat.worn_pack = Some(crate::settings::Pack::Repair);
    sim.equip_repair();
    for _ in 0..35 {
        sim.repair_step(false, aim);
    }
    for _ in 0..1600 {
        sim.combat.energy = sim.combat.settings.tuning.armour.capacity;
        sim.repair_step(true, aim);
        if sim.ctf.as_ref().unwrap().local_stat("sensorRepairs") > 0. {
            break;
        }
    }
    assert!(!sim.combat.callback_error);
    assert_eq!(sim.combat.fixtures[i].state.damage, 0.);
    assert_eq!(sim.ctf.as_ref().unwrap().local_stat("sensorRepairs"), 1.);
}

#[test]
#[ignore = "requires local installer"]
fn ctf_station_damage() {
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let t = inv.terrain("archipelago").unwrap();
    let mut mesh = inv.interiors(&t.instances).unwrap();
    inv.append_stations(&mut mesh, &t, &settings).unwrap();
    let mut sim = Simulation::new(&t, &mesh, settings);
    assert_eq!(
        sim.combat
            .fixtures
            .iter()
            .filter(|f| f.station().is_some())
            .count(),
        12
    );
    for team in [1, 2] {
        let i = sim
            .combat
            .fixtures
            .iter()
            .position(|f| f.team == team && f.station().is_some())
            .unwrap();
        let body = &sim.combat.fixtures[i];
        let pad = body.station().unwrap();
        let pos = body.position;
        let [x, y, z] = pos;
        let eye = V(x, y, z + 2.);
        let contact = sim
            .combat
            .sweep(&sim.world, eye, UP * (-4.), None, None)
            .unwrap();
        assert_eq!(contact.fixture, Some(i));
        if team == 1 {
            assert!(sim.place([x, y - 3., z + 1.8]));
            for _ in 0..60 {
                sim.advance(
                    0.008,
                    super::Input {
                        forward: 1.,
                        ..Default::default()
                    },
                );
                if sim.station_status().1 {
                    break;
                }
            }
            assert!(sim.station_status().1);
        }
        assert!(sim.stations.station_sound(pos).is_some());
        let hit = crate::combat::Hit {
            point: contact.point,
            owner: (team == 1).then_some(0),
            slot: crate::combat::Weapon::Disc as usize,
            amount: 0.05,
            momentum: V::default(),
        };
        for _ in 0..100 {
            sim.combat.hit_fixture(i, hit);
            if !sim.combat.fixtures[i].enabled() {
                break;
            }
        }
        assert!(sim.combat.fixtures[i].intact() && !sim.combat.fixtures[i].enabled());
        sim.stations.sync_power(&sim.combat).unwrap();
        sim.ctf_tick();
        let mut stages = [0; 16];
        sim.fixture_damage(&mut [0; 120], &mut stages);
        assert_ne!(stages[pad / 2] >> ((pad % 2) * 4) & 15, 0);
        assert_eq!(sim.station_lights()[0], 0xfff ^ (1 << pad));
        assert!(sim.stations.station_sound(pos).is_none());
        let mut wrecks = [0u32];
        sim.station_wrecks(&mut wrecks);
        assert_eq!(wrecks[0], 0);
        if team == 1 {
            sim.advance(0.008, Default::default());
            assert!(!sim.station_status().1);
        }
        if team == 2 {
            sim.combat.hit_fixture(
                i,
                crate::combat::Hit {
                    amount: 100.,
                    ..hit
                },
            );
            sim.ctf_tick();
            assert!(!sim.combat.fixtures[i].intact() && !sim.combat.callback_error);
            assert_eq!(sim.ctf.as_ref().unwrap().local_stat("iStationDestroys"), 1.);
            sim.station_wrecks(&mut wrecks);
            assert_eq!(wrecks[0], 1 << pad);
            continue;
        }
        sim.pos = eye - UP * sim.combat.eye_height();
        sim.combat.worn_pack = Some(crate::settings::Pack::Repair);
        sim.equip_repair();
        let aim = UP * (-1.);
        for _ in 0..35 {
            sim.repair_step(false, aim);
        }
        for _ in 0..1600 {
            sim.combat.energy = sim.combat.settings.tuning.armour.capacity;
            sim.repair_step(true, aim);
            if sim.ctf.as_ref().unwrap().local_stat("stationRepairs") > 0. {
                break;
            }
        }
        assert_eq!(sim.combat.fixtures[i].state.damage, 0.);
        assert_eq!(sim.ctf.as_ref().unwrap().local_stat("stationRepairs"), 1.);
        sim.stations.sync_power(&sim.combat).unwrap();
        assert!(sim.stations.station_sound(pos).is_some());
        sim.fixture_damage(&mut [0; 120], &mut stages);
        assert_eq!(stages, [0; 16]);
        assert_eq!(sim.station_lights()[0], 0xfff);
    }
}
