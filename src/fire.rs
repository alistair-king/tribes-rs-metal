//! Offline native bindings for the player weapon callback.
//! Effects stay local to a call until its returned projectile is validated.
use crate::script::events::{Action, Events, Recloak};
use crate::{
    collision::{type_mask, World, V},
    combat::Combat,
    script::runtime::{as_vector, vector_text},
    script::{
        runtime::{Fields, Native, Program, Val},
        Definitions, Value,
    },
};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(crate) struct Binding {
    code: Program,
    ammo: Option<String>,
    energy: Option<(f32, f32)>,
    projectile: String,
    class: String,
    spread: f32,
    delete_last: bool,
    lance: Option<LanceFields>,
    mount_timeout: Option<f32>,
}
#[derive(Debug)]
struct LanceFields {
    hit: f32,
    miss: f32,
    extension: f32,
    impulse: f32,
    damage: f32,
    kind: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Target {
    Local,
    Armour(usize),
    Vehicle(usize),
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Lock {
    Object(Target),
    Position(V),
    Flare { index: usize, original: Target },
}
const TARGET: u32 = 7;
const TARGET_DATA: u32 = 8;
const DATA: u32 = 9;
const IMAGE: u32 = 1;
const PLAYER: u32 = 2;
const PROJECTILE: u32 = 3;
const LOCAL_CLIENT: u32 = 6;
const PREVIOUS: u32 = 4;
const ARMOUR: u32 = 5;

/// The held image owns one projectile until its scripted exit deletes it.
#[derive(Debug)]
pub(crate) struct Deconstruct {
    pub slot: usize,
    code: Program,
}
impl Deconstruct {
    pub fn read(defs: &Definitions, graph: &crate::image_state::Graph) -> Result<Self, String> {
        let fire = graph.fire_slot()?;
        let mut ends = graph.scripts().filter(|&s| s != fire);
        let end_slot = ends.next().ok_or("missing held image teardown")?;
        if ends.next().is_some() {
            return Err("unexpected held image script".into());
        }
        let Value::Text(method) = defs
            .survey
            .field(&graph.name, &format!("stateScript[{end_slot}]"))?
        else {
            return Err("invalid teardown callback".into());
        };
        Ok(Self {
            slot: end_slot,
            code: Program::datablock(defs, IMAGE, &graph.name, method)?,
        })
    }
    pub fn run(&self, active: &mut bool, delete_last: bool) -> Result<(), String> {
        let mut host = Lifetime { active: *active };
        let mut fields = Fields::default();
        fields.put(
            IMAGE,
            "deleteLastProjectile",
            Val::Num(u8::from(delete_last) as f32),
        );
        fields.put(
            PLAYER,
            "lastProjectile",
            if host.active {
                Val::Object(PROJECTILE)
            } else {
                Val::Empty
            },
        );
        self.code.run(
            &mut host,
            &mut fields,
            &[Val::Object(IMAGE), Val::Object(PLAYER), Val::Num(0.)],
        )?;
        if host.active {
            return Err("teardown left a live projectile".into());
        }
        *active = host.active;
        Ok(())
    }
}
struct Lifetime {
    active: bool,
}
impl Native for Lifetime {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "isobject", [v]) => Ok(Val::Num(u8::from(
                *v == Val::Object(PROJECTILE) && self.active,
            ) as f32)),
            (Some(PROJECTILE), "delete", []) => {
                self.active = false;
                Ok(Val::Empty)
            }
            _ => Err(format!("unsupported teardown call {name}")),
        }
    }
}
#[derive(Default)]
pub(crate) struct FireContext<'a> {
    pub side: crate::movement::CtfTeam,
    // Explicit script returns can commit player state before creating a projectile.
    pub early_return: Option<(f32, Recloak)>,
    pub slot: u32,
    pub next_gun: Option<Val>,
    pub scheduled: Option<(u32, String)>,
    pub scene: Option<(&'a Combat, &'a World)>,
    pub contact: Option<crate::targets::Contact>,
    pub damage: Option<f32>,
    pub impulse: V,
    pub max_energy: f32,
    pub has_energy_pack: bool,
    pub has_target: bool,
    pub target_team: Option<u32>,
    pub lock: Option<Lock>,
    pub guidance: Option<Lock>,
    pub sound: Option<String>,
}

pub(crate) struct Input {
    pub origin: V,
    pub aim: V,
    pub ammo: u32,
    pub seed: u32,
    pub time_ms: u32,
    pub previous: bool,
    pub cloaked: bool,
    pub energy: f32,
}
#[derive(Debug)]
pub(crate) struct Fired {
    pub origin: V,
    pub direction: V,
    pub ammo: u32,
    pub seed: u32,
    pub light_start: f32,
    pub damage_factor: Option<f32>,
    pub energy_percentage: Option<f32>,
    pub energy: f32,
    pub recloak: Recloak,
}

impl Binding {
    pub fn load(
        defs: &Definitions,
        image: &str,
        index: usize,
        expected: &str,
    ) -> Result<Self, String> {
        let field = |key: &str| defs.survey.field(image, key);
        let symbol = |key: &str| match field(key)? {
            Value::Symbol(s) => Ok(s.to_owned()),
            _ => Err(format!("expected {image}.{key} reference")),
        };
        let Value::Text(method) = field(&format!("stateScript[{index}]"))? else {
            return Err(format!("invalid Fire callback for {image}"));
        };
        let lance = if expected == "ShockLanceProjectile" {
            let data = symbol("projectile")?;
            let read = |obj: &str, key: &str| match defs.survey.field(obj, key)? {
                Value::Number(v) if (0. ..=1e6).contains(v) => Ok(*v as f32),
                _ => Err(format!("invalid {obj}.{key}")),
            };
            Some(LanceFields {
                hit: read(image, "hitEnergy")?,
                miss: read(image, "missEnergy")?,
                extension: read(&data, "extension")?,
                impulse: read(&data, "impulse")?,
                damage: read(&data, "directDamage")?,
                kind: read(&data, "radiusDamageType")?,
            })
        } else {
            None
        };
        let class = if lance.is_some()
            && defs
                .survey
                .optional_field(image, "projectileType")?
                .is_none()
        {
            expected.to_string()
        } else {
            symbol("projectileType")?
        };
        if !class.eq_ignore_ascii_case(expected) {
            return Err(format!("unsupported projectile type {class}"));
        }
        let blocks = &defs.survey.blocks[&image.to_ascii_lowercase()];
        let code = Program::datablock(defs, IMAGE, image, method)?;
        let spread = match field("projectileSpread") {
            Ok(Value::Number(n)) if (0. ..=1.).contains(n) => *n as f32,
            Err(_) if !blocks[0].fields.contains_key("projectilespread") => 0.,
            _ => return Err(format!("invalid {image}.projectileSpread")),
        };
        let delete_last = match defs.survey.optional_field(image, "deleteLastProjectile")? {
            Some(Value::Symbol(name)) if name.eq_ignore_ascii_case("true") => true,
            Some(Value::Number(1.)) => true,
            None | Some(Value::Number(0.)) => false,
            Some(Value::Symbol(name)) if name.eq_ignore_ascii_case("false") => false,
            _ => return Err(format!("invalid {image}.deleteLastProjectile")),
        };
        let mut mount_timeout = None;
        for key in ["useMountEnergy", "useCapacitor"] {
            if let Ok(v) = field(key) {
                if !matches!(v, Value::Number(0.))
                    && !matches!(v,Value::Symbol(s) if s.eq_ignore_ascii_case("false"))
                {
                    if key != "useMountEnergy"
                        || !matches!(v, Value::Number(1.))
                            && !matches!(v,Value::Symbol(s) if s.eq_ignore_ascii_case("true"))
                    {
                        return Err(format!("unsupported {image}.{key}"));
                    }
                    match field("fireTimeout")? {
                        Value::Number(n) if (1. ..=60000.).contains(n) => {
                            mount_timeout = Some(*n as f32)
                        }
                        _ => return Err(format!("invalid {image}.fireTimeout")),
                    }
                }
            }
        }
        let energy = crate::settings::image_energy(defs, image)?;
        let binding = Self {
            code,
            mount_timeout,
            class,
            spread,
            delete_last,
            lance,
            ammo: if energy.is_none() {
                Some(symbol("ammo")?)
            } else {
                None
            },
            energy,
            projectile: symbol("projectile")?,
        };
        // Reject unsupported native calls on the active path at startup.
        binding
            .invoke(Input {
                origin: V::default(),
                aim: V(0., 1., 0.),
                ammo: u32::MAX,
                seed: 1,
                time_ms: 0,
                previous: false,
                cloaked: false,
                energy: energy.map_or(0., |(min, cost)| min.max(cost)),
            })
            .map_err(|e| format!("{image} {method}: {e}"))?;
        Ok(binding)
    }
    pub fn minimum(&self) -> f32 {
        self.energy.map_or(0., |v| v.0)
    }
    pub fn delete_last(&self) -> bool {
        self.delete_last
    }
    pub fn available(&self, ammo: u32, energy: f32) -> bool {
        self.energy.map_or(ammo > 0, |(min, _)| energy >= min)
    }
    pub fn uses_energy(&self) -> bool {
        self.energy.is_some()
    }
    pub fn invoke(&self, input: Input) -> Result<Option<Fired>, String> {
        self.invoke_with(input, &mut FireContext::default())
    }
    pub fn invoke_with(
        &self,
        input: Input,
        context: &mut FireContext,
    ) -> Result<Option<Fired>, String> {
        context.early_return = None;
        let mut fields = Fields::default();
        fields.put(
            PLAYER,
            "hasenergypack",
            Val::Num(u8::from(context.has_energy_pack) as f32),
        );
        fields.put(ARMOUR, "maxenergy", Val::Num(context.max_energy));
        for (k, v) in [
            ("ammo", self.ammo.clone().map_or(Val::Empty, Val::Text)),
            ("projectile", Val::Text(self.projectile.clone())),
            ("projectiletype", Val::Text(self.class.clone())),
            ("projectilespread", Val::Num(self.spread)),
            ("usesenergy", Val::Num(u8::from(self.uses_energy()) as f32)),
            (
                "usemountenergy",
                Val::Num(u8::from(self.mount_timeout.is_some()) as f32),
            ),
            (
                "firetimeout",
                self.mount_timeout.map_or(Val::Empty, Val::Num),
            ),
            ("usecapacitor", Val::Empty),
            (
                "minenergy",
                self.energy.map_or(Val::Empty, |(min, _)| Val::Num(min)),
            ),
            (
                "fireenergy",
                self.energy.map_or(Val::Empty, |(_, cost)| Val::Num(cost)),
            ),
            (
                "deletelastprojectile",
                Val::Num(u8::from(self.delete_last) as f32),
            ),
        ] {
            fields.put(IMAGE, k, v);
        }
        for (k, v) in [
            ("client", Val::Num(0.)),
            ("team", Val::Num(context.side as u8 as f32)),
            ("station", Val::Empty),
            ("respawncloakthread", Val::Empty),
            ("deletelastprojectile", Val::Num(0.)),
            (
                "lastprojectile",
                if input.previous {
                    Val::Object(PREVIOUS)
                } else {
                    Val::Empty
                },
            ),
        ] {
            fields.put(PLAYER, k, v);
        }
        if let Some(l) = &self.lance {
            fields.put(IMAGE, "projectile", Val::Object(DATA));
            fields.put(IMAGE, "hitenergy", Val::Num(l.hit));
            fields.put(IMAGE, "missenergy", Val::Num(l.miss));
            fields.put(DATA, "extension", Val::Num(l.extension));
            fields.put(DATA, "impulse", Val::Num(l.impulse));
            fields.put(DATA, "directdamage", Val::Num(l.damage));
            fields.put(PROJECTILE, "sourceobject", Val::Object(PLAYER));
        }
        let mut frame = Frame {
            scene: context.scene,
            contact: None,
            damage: None,
            impulse: V::default(),
            binding: self,
            slot: context.slot,
            scheduled: None,
            has_target: context.has_target,
            target_team: None,
            lock: context.lock,
            guidance: None,
            missile: self.class.eq_ignore_ascii_case("SeekerProjectile"),
            sound: None,
            damage_factor: None,
            energy_percentage: None,
            input,
            spawn: None,
            registered: false,
            events: Default::default(),
        };
        let result = self.code.run(
            &mut frame,
            &mut fields,
            &[
                Val::Object(IMAGE),
                Val::Object(PLAYER),
                Val::Num(context.slot as f32),
            ],
        )?;
        context.next_gun = fields.get(PLAYER, "nextWeaponFire").cloned();
        context.scheduled = frame.scheduled;
        context.sound = frame.sound;
        context.target_team = frame.target_team;
        context.guidance = frame.guidance;
        context.contact = frame.contact;
        context.damage = frame.damage;
        context.impulse = frame.impulse;
        let recloak = Recloak {
            events: frame.events,
            handle: fields.get(PLAYER, "recloak").cloned(),
        };
        match result {
            Some(Val::Empty) => {
                context.early_return = Some((frame.input.energy, recloak));
                Ok(None)
            }
            // A wrapper may notify AI and fall through after its parent registers the shot.
            None | Some(Val::Object(PROJECTILE)) if frame.registered => {
                let (origin, direction) = frame.spawn.ok_or("missing projectile")?;
                let light_start = match fields.get(IMAGE, "lightstart") {
                    Some(Val::Num(n)) => *n,
                    _ => frame.input.time_ms as f32,
                };
                Ok(Some(Fired {
                    origin,
                    direction,
                    ammo: frame.input.ammo,
                    energy: frame.input.energy,
                    seed: frame.input.seed,
                    light_start,
                    damage_factor: frame.damage_factor,
                    energy_percentage: frame.energy_percentage,
                    recloak,
                }))
            }
            _ => Err("expected a registered projectile or early return".into()),
        }
    }
}

struct Frame<'a> {
    slot: u32,
    scheduled: Option<(u32, String)>,
    scene: Option<(&'a Combat, &'a World)>,
    contact: Option<crate::targets::Contact>,
    damage: Option<f32>,
    impulse: V,
    binding: &'a Binding,
    has_target: bool,
    target_team: Option<u32>,
    lock: Option<Lock>,
    guidance: Option<Lock>,
    missile: bool,
    input: Input,
    spawn: Option<(V, V)>,
    sound: Option<String>,
    damage_factor: Option<f32>,
    energy_percentage: Option<f32>,
    registered: bool,
    events: Events,
}
impl Native for Frame<'_> {
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        if *obj == Val::Object(TARGET) && key == "team" {
            if let (Some((combat, _)), Some(index)) =
                (self.scene, self.contact.as_ref().and_then(|c| c.target))
            {
                return Ok(Val::Num(combat.range.team(Some(index)).into()));
            }
        }
        Err(format!("unknown fire field {obj:?}.{key}"))
    }
    fn lookup(&self, name: &str) -> Result<Val, String> {
        if let Some(mask) = type_mask(name) {
            return Ok(Val::Num(mask as f32));
        }
        if name.ends_with("sound") {
            Ok(Val::Text(name.to_owned()))
        } else {
            Err(format!("unbound {name}"))
        }
    }
    fn create(&mut self, class: Val, values: BTreeMap<&str, Val>) -> Result<Val, String> {
        if self.spawn.is_some() || !class.text()?.eq_ignore_ascii_case(&self.binding.class) {
            return Err("unsupported object creation".into());
        }
        let block = if self.binding.lance.is_some() {
            Val::Object(DATA)
        } else {
            Val::Text(self.binding.projectile.clone())
        };
        if values.get("datablock") != Some(&block)
            || values.get("sourceobject") != Some(&Val::Object(PLAYER))
            || values.get("sourceslot") != Some(&Val::Num(self.slot as f32))
            || values.get("vehicleobject").is_some_and(|v| {
                v != &if self.binding.mount_timeout.is_some() {
                    Val::Object(PLAYER)
                } else {
                    Val::Num(0.)
                }
            })
        {
            return Err("unsupported projectile fields".into());
        }
        let (Some(Val::Vector(p)), Some(Val::Vector(v))) = (
            values.get("initialposition"),
            values.get("initialdirection"),
        ) else {
            return Err("missing muzzle transform".into());
        };
        self.damage_factor = values.get("damagefactor").map(Val::number).transpose()?;
        self.spawn = Some((*p, *v));
        Ok(Val::Object(PROJECTILE))
    }
    fn call(&mut self, receiver: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (receiver, name, args) {
            (None, "missileset.add", [Val::Object(PROJECTILE)]) if self.registered => {
                self.missile = true;
                return Ok(Val::Empty);
            }
            (Some(PLAYER), "getcontrollingclient", []) if self.missile => return Ok(Val::Num(0.)),
            (Some(PLAYER), "getlockedtarget" | "gettargetobject", []) => {
                return Ok(if matches!(self.lock, Some(Lock::Object(_))) {
                    Val::Object(TARGET)
                } else {
                    Val::Num(0.)
                })
            }
            (Some(PLAYER), "islocked", []) => {
                return Ok(Val::Num(u8::from(self.lock.is_some()) as f32))
            }
            (Some(PLAYER), "getlockedposition", []) => {
                if let Some(Lock::Position(p)) = self.lock {
                    return Ok(Val::Vector(p));
                }
            }
            (Some(PROJECTILE), "setobjecttarget", [Val::Object(TARGET)])
                if self.missile && matches!(self.lock, Some(Lock::Object(_))) =>
            {
                self.guidance = self.lock;
                return Ok(Val::Empty);
            }
            (Some(PROJECTILE), "setpositiontarget", [v]) if self.missile => {
                self.guidance = Some(Lock::Position(as_vector(v)?));
                return Ok(Val::Empty);
            }
            (Some(PROJECTILE), "setnotarget", [])
            | (Some(PROJECTILE), "setobjecttarget", [Val::Num(0.)])
                if self.missile =>
            {
                self.guidance = None;
                return Ok(Val::Empty);
            }
            _ => (),
        }
        if let (Some(PROJECTILE), "setenergypercentage", [Val::Num(pct)]) = (receiver, name, args) {
            if !(0.0..=1.0).contains(pct) {
                return Err("invalid projectile energy percentage".into());
            }
            self.energy_percentage = Some(*pct);
            return Ok(Val::Empty);
        }
        if let (Some(LOCAL_CLIENT), "play3d", [Val::Text(profile), Val::Vector(_)]) =
            (receiver, name, args)
        {
            self.sound = Some(profile.clone());
            return Ok(Val::Empty);
        }
        if let (Some(PROJECTILE), "settarget", [Val::Num(team)]) = (receiver, name, args) {
            if !self.registered || !(0. ..=65535.).contains(team) || team.fract() != 0. {
                return Err("invalid projectile team".into());
            }
            self.target_team = Some(*team as u32);
            return Ok(Val::Empty);
        }
        if let (Some(PROJECTILE), "hastarget", []) = (receiver, name, args) {
            return Ok(Val::Num(u8::from(self.has_target) as f32));
        }
        if let (Some(PLAYER), "playaudio", [Val::Num(_), Val::Text(sound)]) = (receiver, name, args)
        {
            self.sound = Some(sound.clone());
            return Ok(Val::Empty);
        }
        if let (None, "containerraycast", [start, end, Val::Num(mask), Val::Object(PLAYER)]) =
            (receiver, name, args)
        {
            let origin = as_vector(start)?;
            let delta = as_vector(end)? - origin;
            self.contact = self
                .scene
                .and_then(|(combat, world)| combat.ray_cast(world, origin, delta, *mask as u32));
            return Ok(self
                .contact
                .as_ref()
                .map_or(Val::Num(0.), |c| Val::Ray(TARGET, c.point, c.normal)));
        }
        if let Some(c) = &self.contact {
            match (receiver, name, args) {
                (Some(TARGET), "gettype", []) => {
                    let key = if c.target.is_some() {
                        "$typemasks::playerobjecttype"
                    } else if c.sensor.is_some() {
                        "$typemasks::sensorobjecttype"
                    } else if c.generator != 0 {
                        "$typemasks::generatorobjecttype"
                    } else {
                        "$typemasks::staticobjecttype"
                    };
                    return self.lookup(key);
                }
                (Some(TARGET), "getdatablock", []) => return Ok(Val::Object(TARGET_DATA)),
                (Some(TARGET_DATA), "getclassname", []) => {
                    return Ok(Val::Text(
                        if c.target.is_some() {
                            "PlayerData"
                        } else {
                            "StaticShapeData"
                        }
                        .into(),
                    ))
                }
                (Some(TARGET), "getforwardvector" | "getposition", []) => {
                    let (pos, forward) = self
                        .scene
                        .ok_or("missing world")?
                        .0
                        .range
                        .orientation(c.target.ok_or("missing player")?);
                    return Ok(vector_text(if name == "getposition" {
                        pos
                    } else {
                        forward
                    }));
                }
                (Some(TARGET), "applyimpulse", [_, impulse]) => {
                    self.impulse = as_vector(impulse)?;
                    return Ok(Val::Empty);
                }
                (
                    Some(TARGET_DATA),
                    "damageobject",
                    [Val::Object(TARGET), Val::Object(PLAYER), _, Val::Num(amount), Val::Num(kind)],
                ) if self.registered
                    && self.binding.lance.as_ref().is_some_and(|l| l.kind == *kind)
                    && amount.is_finite()
                    && *amount >= 0. =>
                {
                    self.damage = Some(*amount);
                    return Ok(Val::Empty);
                }
                _ => (),
            }
        }
        let method = match receiver {
            Some(PLAYER) => Some(name),
            None => None,
            _ => return Err(format!("invalid receiver for {name}")),
        };
        let value = match (method, name, args) {
            (Some("getdatablock"), _, []) => Val::Object(ARMOUR),
            (Some("gettransform"), _, []) => Val::Vector(self.input.origin),
            (None, "clientgroup.getcount", []) => Val::Num(1.),
            (None, "clientgroup.getobject", [Val::Num(0.)]) => Val::Object(LOCAL_CLIENT),
            (None, "cancel", [id]) => self.events.cancel(id)?,
            (None, "getsimtime", []) => Val::Num(self.input.time_ms as f32),
            (Some("iscloaked"), _, []) => Val::Num(u8::from(self.input.cloaked) as f32),
            (Some("getenergylevel"), _, []) => Val::Num(self.input.energy),
            (Some("setenergylevel"), _, [Val::Num(level)]) if level.is_finite() => {
                self.input.energy = level.max(0.);
                Val::Empty
            }
            (Some("setcloaked"), _, [Val::Num(0.)]) => {
                self.input.cloaked = false;
                Val::Empty
            }
            (Some("schedule"), _, [Val::Num(delay), Val::Text(method), Val::Num(1.)])
                if method.eq_ignore_ascii_case("setCloaked") && !self.input.cloaked =>
            {
                // Stage the timer until the callback finishes successfully.
                self.events.schedule(*delay, Action::Cloak(true))?
            }
            (Some("getobjectmount"), _, []) if self.binding.mount_timeout.is_some() => Val::Empty,
            (
                None,
                "schedule",
                [Val::Num(ms), Val::Num(0.), Val::Text(callback), Val::Object(PLAYER)],
            ) if self.binding.mount_timeout.is_some()
                && self.scheduled.is_none()
                && (1. ..=60000.).contains(ms)
                && ms.fract() == 0. =>
            {
                self.scheduled = Some((*ms as u32, callback.to_ascii_lowercase()));
                Val::Num(1.)
            }
            (Some("getmuzzlevector"), _, [Val::Num(slot)]) if *slot == self.slot as f32 => {
                Val::Vector(self.input.aim)
            }
            (Some("getmuzzlepoint"), _, [Val::Num(slot)]) if *slot == self.slot as f32 => {
                Val::Vector(self.input.origin)
            }
            (None, "isobject", [v]) => Val::Num(u8::from(matches!(
                v,
                Val::Object(PREVIOUS) | Val::Object(PROJECTILE) | Val::Object(PLAYER)
            )) as f32),
            (None, "$aigrenadeset.add", [Val::Object(PROJECTILE)]) if self.registered => Val::Empty,
            (None, "missioncleanup.add", [Val::Object(PROJECTILE)]) => {
                self.registered = true;
                Val::Empty
            }
            (Some("decinventory"), _, [Val::Text(ammo), Val::Num(n)])
                if Some(ammo) == self.binding.ammo.as_ref() && *n >= 0. && n.fract() == 0. =>
            {
                self.input.ammo = self
                    .input
                    .ammo
                    .checked_sub(*n as u32)
                    .ok_or("insufficient ammo")?;
                Val::Num(self.input.ammo as f32)
            }
            (None, "getrandom", []) => {
                self.input.seed = self
                    .input
                    .seed
                    .wrapping_mul(1664525)
                    .wrapping_add(1013904223);
                Val::Num(self.input.seed as f32 / u32::MAX as f32)
            }
            (None, "matrixcreatefromeuler", [Val::Text(s)]) => {
                let angles = s
                    .split_whitespace()
                    .map(str::parse::<f32>)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "invalid angles")?;
                let [x, y, z] = angles[..] else {
                    return Err("expected three angles".into());
                };
                if !angles.iter().all(|v| v.is_finite()) {
                    return Err("non-finite angle".into());
                }
                Val::Rotation(V(x, y, z))
            }
            (None, "matrixmulvector", [Val::Rotation(a), Val::Vector(v)]) => {
                Val::Vector(rotate(*a, *v))
            }
            _ => return Err(format!("unsupported native call {name}")),
        };
        Ok(value)
    }
}

// Provisional Euler convention. The source supplies the angles, not the
// original engine's matrix order or random number generator.
fn rotate(a: V, V(x, y, z): V) -> V {
    let (s, c) = a.0.sin_cos();
    let (y, z) = (c * y - s * z, s * y + c * z);
    let (s, c) = a.1.sin_cos();
    let (x, z) = (c * x + s * z, c * z - s * x);
    let (s, c) = a.2.sin_cos();
    V(c * x - s * y, s * x + c * y, z)
}

#[cfg(test)]
pub(crate) fn fixture() -> Binding {
    let source = r#"(%image,%player,%index) {
        %shot = new (%image.projectileType)() {
            dataBlock = %image.projectile;
            sourceObject = %player;
            sourceSlot = %index;
            vehicleObject = 0;
            initialPosition = %player.getMuzzlePoint(%index);
            initialDirection = %player.getMuzzleVector(%index);
        };
        MissionCleanup.add(%shot);
        %player.decInventory(%image.ammo,1);
        return %shot;
    }"#;
    Binding {
        code: Program::test(source),
        ammo: Some("test".into()),
        energy: None,
        projectile: "ball".into(),
        class: "test".into(),
        spread: 0.,
        delete_last: false,
        lance: None,
        mount_timeout: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input() -> Input {
        Input {
            origin: V(1., 2., 3.),
            aim: V(0., 1., 0.),
            ammo: 4,
            seed: 77,
            time_ms: 16,
            previous: false,
            cloaked: false,
            energy: 0.,
        }
    }
    fn script(source: &str) -> Binding {
        Binding {
            code: Program::test(source),
            ..fixture()
        }
    }
    #[test]
    fn staged_energy_is_visible_inside_the_callback() {
        let callback=script("(%a,%b,%c){ %b.setEnergyLevel(%b.getEnergyLevel()-1.5); if(%b.getEnergyLevel() == 2.5) return; unknown(); }");
        let mut ctx = FireContext::default();
        assert!(callback
            .invoke_with(
                Input {
                    energy: 4.,
                    ..input()
                },
                &mut ctx
            )
            .unwrap()
            .is_none());
        assert_eq!(ctx.early_return.as_ref().unwrap().0, 2.5);
        assert!(callback
            .invoke_with(
                Input {
                    energy: 5.,
                    ..input()
                },
                &mut ctx
            )
            .is_err());
        assert!(ctx.early_return.is_none());
    }
    #[test]
    fn short_circuit_and_return_stop_execution() {
        let callback=script("(%a,%b,%c){ if (false && unknown()) invalid(); else if (!%b.client) return; unsupported(); }");
        assert!(callback.invoke(input()).unwrap().is_none());
    }
    #[test]
    fn rejects_unbound_native_calls_and_invalid_syntax() {
        let callback = script("(%a,%b,%c){ %b.decInventory(%a.ammo, 1); unknown(); }");
        assert!(callback.invoke(input()).unwrap_err().contains("unknown"));
        for source in ["(%x){ if (true) {", "(%x){ break; }", "(%x,%X){}"] {
            assert!(
                crate::script::function::Function::parse(&crate::script::lex(source).unwrap())
                    .is_err()
            );
        }
    }
    #[test]
    fn staged_shot_needs_enough_inventory() {
        let callback = fixture();
        let shot = callback.invoke(input()).unwrap().unwrap();
        assert_eq!(shot.ammo, 3);
        assert_eq!(shot.direction, input().aim);
        assert_eq!(shot.origin, input().origin);
        assert!(callback.invoke(Input { ammo: 0, ..input() }).is_err());
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn original_callbacks_dispatch_and_spread() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (i, callback) in settings.callbacks.iter().enumerate() {
            if i == crate::combat::Weapon::Targeter as usize {
                let mut ctx = FireContext::default();
                let fired = callback
                    .invoke_with(
                        Input {
                            energy: 30.,
                            ..input()
                        },
                        &mut ctx,
                    )
                    .unwrap()
                    .unwrap();
                assert_eq!(ctx.target_team, Some(1));
                assert_eq!(fired.energy, 30.);
                continue;
            }
            if i == crate::combat::Weapon::Elf as usize
                || i == crate::combat::Weapon::Lance as usize
            {
                let mut ctx = FireContext::default();
                let fired = callback
                    .invoke_with(
                        Input {
                            energy: 30.,
                            ..input()
                        },
                        &mut ctx,
                    )
                    .unwrap()
                    .unwrap();
                assert_eq!(fired.energy, 30.);
                assert_eq!(
                    ctx.sound.as_deref(),
                    Some(if i == crate::combat::Weapon::Lance as usize {
                        "shocklancemisssound"
                    } else {
                        "elffirewetsound"
                    })
                );
                continue;
            }
            if i == crate::combat::Weapon::Rifle as usize {
                let mut ctx = FireContext {
                    max_energy: 60.,
                    ..Default::default()
                };
                let shot = |ctx: &mut FireContext| {
                    callback
                        .invoke_with(
                            Input {
                                energy: 30.,
                                ..input()
                            },
                            ctx,
                        )
                        .unwrap()
                };
                assert!(shot(&mut ctx).is_none());
                assert_eq!(ctx.sound.as_deref(), Some("sniperrifledryfiresound"));
                ctx.has_energy_pack = true;
                let fired = shot(&mut ctx).unwrap();
                assert_eq!(ctx.sound.as_deref(), Some("sniperriflefiresound"));
                assert_eq!(
                    (fired.energy, fired.energy_percentage, fired.damage_factor),
                    (0., Some(0.5), Some(0.25))
                );
                continue;
            }
            if callback.uses_energy() {
                assert_eq!(i, crate::combat::Weapon::Blaster as usize);
                assert!(callback
                    .invoke(Input {
                        energy: 3.99,
                        ..input()
                    })
                    .unwrap()
                    .is_none());
                for energy in [4., 20., 20.01] {
                    let shot = callback
                        .invoke(Input {
                            energy,
                            ammo: 0,
                            cloaked: true,
                            ..input()
                        })
                        .unwrap()
                        .unwrap();
                    assert_eq!(shot.energy, energy - 4.);
                    assert_eq!(shot.ammo, 0);
                    assert_eq!(
                        shot.recloak.events.remaining(),
                        (energy > 20.).then_some(500)
                    );
                }
                continue;
            }
            for (energy, expected) in [(20., None), (20.01, Some(500))] {
                let shot = callback
                    .invoke(Input {
                        cloaked: true,
                        energy,
                        ..input()
                    })
                    .unwrap()
                    .unwrap();
                assert_eq!(shot.recloak.events.remaining(), expected, "weapon {i}");
                if expected.is_some() {
                    let mut pending = shot.recloak;
                    assert!(pending.handle.is_some());
                    let mut pack = crate::settings::equipment::Session::mount(
                        &settings.cloak.as_ref().unwrap().active,
                        0,
                    )
                    .unwrap();
                    let mut pool = 30.;
                    assert_eq!(
                        pack.advance(0., true, &mut pool, false, &mut Default::default())
                            .unwrap(),
                        Some(true)
                    );
                    assert_eq!(
                        pack.advance(0., false, &mut pool, false, &mut pending)
                            .unwrap(),
                        Some(false)
                    );
                    assert!(pending.handle.is_none());
                    assert_eq!(pending.events.advance(501).count(), 0);
                }
                assert_eq!(shot.ammo, 3);
            }
            let shot = callback.invoke(input()).unwrap().unwrap();
            assert_eq!(shot.ammo, 3);
            assert_eq!(shot.origin, input().origin);
            assert_eq!(shot.light_start, 16.);
            assert!((shot.direction.length() - 1.).abs() < 1e-5);
            let repeat = callback
                .invoke(Input {
                    previous: true,
                    seed: shot.seed,
                    ammo: 3,
                    ..input()
                })
                .unwrap()
                .unwrap();
            assert_eq!(repeat.ammo, 2);
            if i == crate::combat::Weapon::Chain as usize {
                assert_ne!(shot.direction, input().aim);
                assert_ne!(repeat.direction, shot.direction);
                assert_eq!(
                    callback.invoke(input()).unwrap().unwrap().direction,
                    shot.direction
                );
            } else {
                assert_eq!(shot.direction, input().aim);
                assert_eq!(repeat.seed, input().seed);
            }
        }
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn plasma_image_routes_submerged_shots_before_the_callback() {
        use crate::{combat::FIRE, image_state::Graph, Inventory};
        let mut files = BTreeMap::new();
        Inventory::scan(std::path::Path::new(crate::INSTALLER), &mut |path, data| {
            if Definitions::selected(path) {
                files.insert(path.to_owned(), data.to_vec());
            }
        })
        .unwrap();
        let exercise = |files: &BTreeMap<String, Vec<u8>>, wet| {
            let defs = Definitions::load(files).unwrap();
            let graph = Graph::read(&defs.survey, "PlasmaImage", |name, _| {
                Ok(u32::from(name.eq_ignore_ascii_case("PlasmaFireWetSound")))
            })
            .unwrap();
            let callback = Binding::load(
                &defs,
                &graph.name,
                graph.fire_slot().unwrap(),
                "LinearFlareProjectile",
            )
            .unwrap();
            let mut cursor = graph.start(true);
            cursor.wet = wet;
            let event = graph.advance(&mut cursor, 0.008, true, true, false);
            if event & FIRE == 0 {
                assert_eq!(graph.sound(cursor), 1);
                return None;
            }
            let shot = callback
                .invoke(Input { ammo: 5, ..input() })
                .unwrap()
                .unwrap();
            Some(shot.ammo)
        };
        assert_eq!(exercise(&files, false), Some(4));
        assert_eq!(exercise(&files, true), None);
        let data = files.get_mut("scripts/weapons/plasma.cs").unwrap();
        let key = b"stateTransitionOnWet[8]";
        let offset = data.windows(key.len()).position(|s| s == key).unwrap();
        let start = offset
            + data[offset..]
                .windows(9)
                .position(|s| s == b"\"WetFire\"")
                .unwrap();
        data.splice(start..start + 9, b"\"Fire\"".iter().copied());
        assert_eq!(exercise(&files, true), Some(4));
    }
}
