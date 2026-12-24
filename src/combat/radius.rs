//! Run projectiles.cs against a snapshot. A failed search or callback must
//! never apply only the first few targets' damage or impulses.
pub(crate) mod vehicle;
use super::{vehicle::Class, Combat, Weapon};
use crate::settings::Blast;
use crate::{
    collision::{World, PLAYER_MASK, STATIC, UP, V},
    script::{
        runtime::{as_vector, Fields, Native, Program, Val},
        Definitions,
    },
};

const SOURCE_DATA: u32 = 0x1000;
const SOURCE: u32 = 1;
const ARMOR: u32 = 2;
const SENSOR: u32 = 3;
const FIRST: u32 = 4;

use crate::targets::DamageableItem;
const SATCHEL: u32 = 0x1005;
const MINE: u32 = 0x1004;
const STATION: u32 = 0x100a;
const TURRET: u32 = 0x1009;
const CAMERA: u32 = 0x1003;
const GENERATOR: u32 = 0x1001;
const ABSENT_OWNER: u32 = 0x1002;
const FLYING: u32 = 0x1006;
const HOVER: u32 = 0x1007;
const WHEELED: u32 = 0x1008;
// Client of the body with the same offset from FIRST.
const CLIENTS: u32 = 0x2000;
const RECEIVERS: &[(&str, u32, &str)] = &[
    ("", ARMOR, "Armor"),
    ("", FLYING, "GameBaseData"),
    ("", HOVER, "GameBaseData"),
    ("", WHEELED, "GameBaseData"),
    ("", SATCHEL, "GameBaseData"),
    ("", MINE, "GameBaseData"),
    ("", STATION, "GameBaseData"),
    ("", TURRET, "GameBaseData"),
    ("", CAMERA, "GameBaseData"),
    ("", SENSOR, "GameBaseData"),
    ("", GENERATOR, "GameBaseData"),
];

#[derive(Debug)]
pub(crate) struct Projectile {
    name: String,
    enabled: bool,
    kind: f32,
    program: Program,
}
impl Projectile {
    pub(crate) fn hand(defs: &Definitions, name: &str, kind: f32) -> Result<Self, String> {
        Ok(Self {
            name: name.into(),
            enabled: true,
            kind,
            program: Program::objects_with_deferred(
                defs,
                "detonateGrenade",
                RECEIVERS,
                &[".damageobject", ".applyconcussion"],
            )?,
        })
    }
    pub(crate) fn load(
        defs: &Definitions,
        name: &str,
        enabled: bool,
        kind: f32,
    ) -> Result<Self, String> {
        Ok(Self {
            name: name.into(),
            enabled,
            kind,
            program: Program::datablock_with_objects(
                defs,
                SOURCE_DATA,
                name,
                "onExplode",
                RECEIVERS,
                &[".damageobject"],
            )?,
        })
    }
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self {
            name: "Fixture".into(),
            enabled: true,
            kind: 1.,
            program: Program::test(
                r#"(%data,%shot,%p,%mod){
            InitContainerRadiusSearch(%p,%data.damageRadius,$TypeMasks::PlayerObjectType | $TypeMasks::StaticShapeObjectType);
            while ((%obj=containerSearchNext())!=0){
                if (!calcExplosionCoverage(%p,%obj,$TypeMasks::InteriorObjectType | $TypeMasks::TerrainObjectType)) continue;
                %obj.getDataBlock().damageObject(%obj,%shot.sourceObject,%p,%data.indirectDamage,%data.radiusDamageType,"0 0 1",0,%shot);
                %obj.applyImpulse(%p,VectorScale(VectorNormalize(VectorSub(%obj.getWorldBoxCenter(),%p)),%data.kickBackStrength));
            }
        }"#,
            ),
        }
    }
}
pub(super) struct Impact {
    pub slot: usize,
    pub owner: Option<usize>,
    pub point: V,
    pub cover_offset: V,
    pub blast: Blast,
}

pub(crate) fn load(defs: &Definitions) -> Result<Program, String> {
    Program::objects_with_deferred(defs, "RadiusExplosion", RECEIVERS, &[".damageobject"])
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Player,
    Practice(usize),
    Vehicle(usize, Class),
    Sensor(usize, usize),
    Turret(usize),
    Pulse(usize),
    Station(usize),
    Camera(usize),
    Item(DamageableItem),
    Generator(u8, V),
}
impl Target {
    fn data(self) -> u32 {
        match self {
            Self::Item(DamageableItem::Beacon(_)) => SENSOR,
            Self::Item(DamageableItem::Mine(_)) => MINE,
            Self::Item(DamageableItem::Satchel) => SATCHEL,
            Self::Vehicle(_, Class::Flying) => FLYING,
            Self::Vehicle(_, Class::Hover) => HOVER,
            Self::Vehicle(_, Class::Wheeled) => WHEELED,
            Self::Turret(_) => TURRET,
            Self::Station(_) => STATION,
            Self::Camera(_) => CAMERA,
            Self::Pulse(_) | Self::Sensor(..) => SENSOR,
            Self::Generator(..) => GENERATOR,
            _ => ARMOR,
        }
    }
    fn mask(self) -> u32 {
        match self {
            Self::Item(DamageableItem::Beacon(_)) => STATIC,
            Self::Item(_) => crate::collision::ITEM_MASK | crate::collision::DAMAGEABLE_ITEM_MASK,
            Self::Vehicle(..) => crate::collision::VEHICLE_MASK,
            Self::Turret(_) | Self::Camera(_) => crate::collision::TURRET_MASK,
            Self::Station(_) | Self::Pulse(_) | Self::Sensor(..) | Self::Generator(..) => STATIC,
            _ => PLAYER_MASK,
        }
    }
}
struct Body {
    target: Target,
    center: V,
    distance: f32,
}
#[derive(Debug, PartialEq)]
enum Effect {
    Damage(Target, f32, V),
    Impulse(Target, V),
    Concussion(Target, f32, f32, bool),
}
struct Scene<'a> {
    world: &'a World,
    ignore: u8,
    origin: V,
    kind: f32,
    bodies: Vec<Body>,
    projectile: Option<(&'a Projectile, Blast)>,
    owner: u32,
    cover_offset: V,
    search: Option<(f32, u32)>,
    next: usize,
    current: Option<f32>,
    destroyed: bool,
    delete_ms: Option<u32>,
    effects: Vec<Effect>,
    team_damage: bool,
    /// Player bodies only.
    teams: Vec<(Target, u8)>,
}
impl<'a> Scene<'a> {
    fn new(world: &'a World, ignore: u8, origin: V, kind: f32) -> Self {
        Self {
            world,
            ignore,
            origin,
            kind,
            bodies: vec![],
            projectile: None,
            owner: SOURCE,
            cover_offset: V::default(),
            search: None,
            next: 0,
            current: None,
            destroyed: false,
            delete_ms: None,
            effects: vec![],
            team_damage: false,
            teams: vec![],
        }
    }
    fn add(&mut self, target: Target, center: V, local: V, half: V) {
        let distance = V(
            (local.0.abs() - half.0).max(0.),
            (local.1.abs() - half.1).max(0.),
            (local.2.abs() - half.2).max(0.),
        )
        .length();
        self.bodies.push(Body {
            target,
            center,
            distance,
        });
    }
    fn body(&self, id: u32) -> Result<&Body, String> {
        id.checked_sub(FIRST)
            .and_then(|i| self.bodies.get(i as usize))
            .ok_or_else(|| format!("unknown blast target {id}"))
    }
    fn execute(self, program: &Program, blast: Blast) -> Result<Vec<Effect>, String> {
        let args = [
            Val::Object(SOURCE),
            Val::Vector(self.origin),
            Val::Num(blast.radius),
            Val::Num(blast.damage),
            Val::Num(blast.kick),
            Val::Object(SOURCE),
            Val::Num(self.kind),
        ];
        self.run(program, &args)
    }
    fn run(mut self, program: &Program, args: &[Val]) -> Result<Vec<Effect>, String> {
        self.evaluate(program, args)?;
        Ok(self.effects)
    }
    fn evaluate(&mut self, program: &Program, args: &[Val]) -> Result<(), String> {
        // Two script loops per body. Bound even a malformed scene independently
        // of the normal per-callback limit.
        let budget = 8192 + 256 * self.bodies.len().min(128);
        program.run_with_budget(self, &mut Fields::default(), args, budget)?;
        Ok(())
    }
}
impl Native for Scene<'_> {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            "$teamdamage" => Ok(Val::Num(u8::from(self.team_damage) as f32)),
            "destroyed" | "flyingvehicledata" | "hovervehicledata" => Ok(Val::Text(name.into())),
            _ => crate::collision::type_mask(name)
                .map(|mask| Val::Num(mask as f32))
                .ok_or_else(|| format!("unknown explosion symbol {name}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        if *obj == Val::Object(SOURCE_DATA) {
            if let Some((data, blast)) = self.projectile {
                return Ok(Val::Num(match key {
                    "hasdamageradius" => u8::from(data.enabled) as f32,
                    "damageradius" => blast.radius,
                    "indirectdamage" => blast.damage,
                    "kickbackstrength" => blast.kick,
                    "radiusdamagetype" => data.kind,
                    _ => return Err(format!("unknown projectile field {key}")),
                }));
            }
        }
        match (obj, key) {
            (Val::Object(id), "client") => {
                let known = self
                    .body(*id)
                    .is_ok_and(|b| self.teams.iter().any(|(t, _)| *t == b.target));
                Ok(if known {
                    Val::Object(CLIENTS + id)
                } else {
                    Val::Empty
                })
            }
            (Val::Object(id), "team") if *id >= CLIENTS => {
                let target = self.body(id - CLIENTS)?.target;
                let team = self.teams.iter().find(|(t, _)| *t == target);
                Ok(team.map_or(Val::Empty, |(_, n)| Val::Num(f32::from(*n))))
            }
            (Val::Object(id), "name") if *id >= CLIENTS => Ok(Val::Empty),
            (Val::Object(SOURCE), "sourceobject") => Ok(Val::Object(self.owner)),
            (Val::Object(GENERATOR), "classname") => Ok(Val::Text("Generator".into())),
            (Val::Object(SOURCE), "theclient")
            | (
                Val::Object(STATION | SENSOR | GENERATOR | CAMERA | TURRET | MINE | SATCHEL),
                "shouldapplyimpulse",
            ) => Ok(Val::Empty),
            (Val::Object(FLYING | HOVER | WHEELED), "classname" | "shouldapplyimpulse") => {
                Ok(Val::Empty)
            }
            (Val::Object(ARMOR), "classname") => Ok(Val::Text("Armor".into())),
            (Val::Object(SATCHEL), "classname") => Ok(Val::Empty),
            (Val::Object(MINE), "classname") => Ok(Val::Text("Weapon".into())),
            (Val::Object(TURRET), "classname") => Ok(Val::Text("TurretBase".into())),
            (Val::Object(CAMERA), "classname") => Ok(Val::Text("CameraTurret".into())),
            (Val::Object(STATION), "classname") => Ok(Val::Text("Station".into())),
            (Val::Object(SENSOR), "classname") => Ok(Val::Text("Sensor".into())),
            _ => Err(format!("unsupported blast field {obj:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            // The friendly concussion notice has no HUD route yet.
            (None, "messageclient", [..]) => {}
            (None, "gettaggedstring", [tag]) => return Ok(tag.clone()),
            (None, "initcontainerradiussearch", [Val::Vector(p), Val::Num(r), Val::Num(mask)])
                if *p == self.origin && *r >= 0. =>
            {
                self.search = Some((*r, *mask as u32));
                self.next = 0;
                self.current = None;
            }
            (None, "containersearchnext", []) => {
                let (radius, mask) = self.search.ok_or("missing radius search")?;
                self.current = None;
                while let Some(b) = self.bodies.get(self.next) {
                    let id = FIRST + self.next as u32;
                    self.next += 1;
                    if mask & b.target.mask() != 0 && b.distance <= radius {
                        self.current = Some(b.distance);
                        return Ok(Val::Object(id));
                    }
                }
                return Ok(Val::Num(0.));
            }
            (None, "containersearchcurrraddamagedist", []) => {
                return Ok(Val::Num(self.current.ok_or("no current target")?))
            }
            (
                None,
                "calcexplosioncoverage",
                [Val::Vector(p), Val::Object(target), Val::Num(mask)],
            ) => {
                let body = self.body(*target)?;
                // A surface contact lies on the wall. Offset just the visibility
                // ray, keeping the actual impact position for the script.
                let start = *p + self.cover_offset;
                let delta = body.center - start;
                let visible = self
                    .world
                    .cast_masked(start, delta * 0.999, self.ignore, *mask as u32)
                    .is_none();
                return Ok(Val::Num(u8::from(visible) as f32));
            }
            (Some(FLYING), "getclassname", []) => return Ok(Val::Text("FlyingVehicleData".into())),
            (Some(HOVER), "getclassname", []) => return Ok(Val::Text("HoverVehicleData".into())),
            (Some(WHEELED), "getclassname", []) => {
                return Ok(Val::Text("WheeledVehicleData".into()))
            }
            (Some(ARMOR), "getclassname", []) => return Ok(Val::Text("PlayerData".into())),
            (Some(MINE | SATCHEL), "getclassname", []) => return Ok(Val::Text("ItemData".into())),
            (Some(CAMERA | TURRET), "getclassname", []) => {
                return Ok(Val::Text("TurretData".into()))
            }
            (Some(STATION | SENSOR | GENERATOR), "getclassname", []) => {
                return Ok(Val::Text("StaticShapeData".into()))
            }
            (
                Some(ARMOR),
                "applyconcussion",
                [Val::Num(dist), Val::Num(radius), Val::Object(owner), Val::Object(obj)],
            ) if *owner == self.owner => {
                self.effects.push(Effect::Concussion(
                    self.body(*obj)?.target,
                    *dist,
                    *radius,
                    owner == obj,
                ));
            }
            (Some(obj), "ismounted", []) => {
                self.body(obj)?;
                return Ok(Val::Num(0.));
            }
            (Some(obj), "getworldboxcenter", []) => return Ok(Val::Vector(self.body(obj)?.center)),
            (Some(SOURCE), "getposition", []) => return Ok(Val::Vector(self.origin)),
            (Some(SOURCE), "setdamagestate", [Val::Text(state)])
                if state.eq_ignore_ascii_case("Destroyed") =>
            {
                self.destroyed = true
            }
            (Some(SOURCE), "schedule", [Val::Num(delay), Val::Text(method)])
                if method.eq_ignore_ascii_case("delete") && *delay >= 0. && delay.is_finite() =>
            {
                self.delete_ms = Some(*delay as u32)
            }
            (Some(SOURCE), "getdatablock", []) => return Ok(Val::Object(SOURCE_DATA)),
            (Some(SOURCE_DATA), "getname", []) => {
                return Ok(Val::Text(
                    self.projectile
                        .map_or("GeneratorLarge", |(d, _)| d.name.as_str())
                        .into(),
                ))
            }
            (Some(obj), "getdatablock", []) => {
                return Ok(Val::Object(self.body(obj)?.target.data()))
            }
            (
                Some(data),
                "damageobject",
                [Val::Object(obj), Val::Object(owner), Val::Vector(p), Val::Num(amount), Val::Num(kind), momentum, _, Val::Object(SOURCE)],
            ) if *p == self.origin
                && *owner == self.owner
                && *kind == self.kind
                && amount.is_finite()
                && *amount >= 0.
                && data == self.body(*obj)?.target.data() =>
            {
                self.effects.push(Effect::Damage(
                    self.body(*obj)?.target,
                    *amount,
                    as_vector(momentum)?,
                ));
            }
            (Some(obj), "applyimpulse", [Val::Vector(p), vector]) if *p == self.origin => {
                let impulse = as_vector(vector)?;
                if !impulse.length().is_finite() {
                    return Err("invalid explosion impulse".into());
                }
                self.effects
                    .push(Effect::Impulse(self.body(obj)?.target, impulse));
            }
            _ => return Err(format!("unsupported blast call {id:?}.{name} {args:?}")),
        }
        Ok(Val::Empty)
    }
}

impl Combat {
    pub(super) fn generator_blast(
        &mut self,
        world: &World,
        bit: u8,
        point: V,
        eye: V,
        velocity: &mut V,
        blast: Blast,
    ) {
        let Some(g) = &self.settings.generator else {
            return;
        };
        let mut scene = Scene::new(world, bit, point, g.explosion_type);
        self.populate(&mut scene, eye, false);
        let effects = match scene.execute(&g.radius_explosion, blast) {
            Ok(effects) => effects,
            Err(e) => {
                eprintln!("generator blast: {e}");
                return;
            }
        };
        self.apply_explosion(effects, None, point, velocity);
    }
    fn populate(&self, scene: &mut Scene<'_>, eye: V, local_shot: bool) {
        let point = scene.origin;
        scene.team_damage = self.settings.damage.armour.team_damage;
        scene.teams = vec![(Target::Player, self.range.team(None))];
        for (i, v) in self.tracking.vehicles.iter().enumerate() {
            if v.deleted() {
                continue;
            }
            scene.add(
                Target::Vehicle(i, v.class),
                v.center,
                v.local(v.center - point),
                v.half,
            );
        }
        for (i, center, half) in self.item_boxes() {
            scene.add(Target::Item(i), center, center - point, half);
        }
        for (i, t) in self.fixtures.iter().enumerate().filter(|(_, t)| t.intact()) {
            scene.add(
                if t.station().is_some() {
                    Target::Station(i)
                } else if t.sensor() {
                    Target::Pulse(i)
                } else {
                    Target::Turret(i)
                },
                t.center,
                t.local(t.center - point),
                t.half,
            );
        }
        for (i, camera) in self.grenades.cameras.iter().enumerate() {
            let body = &camera.body;
            if body.intact() {
                let center = body.center();
                scene.add(
                    Target::Camera(i),
                    center,
                    body.local(center - point),
                    body.hull.half,
                );
            }
        }
        for (k, group) in self.sensors.iter().enumerate() {
            for (i, s) in group.iter().enumerate().filter(|(_, s)| s.intact()) {
                let center = s.center();
                scene.add(
                    Target::Sensor(k, i),
                    center,
                    s.local(center - point),
                    s.hull.half,
                );
            }
        }
        for (i, center, half) in self.range.live_boxes() {
            scene.add(Target::Practice(i), center, center - point, half);
            scene
                .teams
                .push((Target::Practice(i), self.range.team(Some(i))));
        }
        let half = self.player_size() * 0.5;

        let center = eye + UP * (half.2 - self.eye_height());
        if local_shot {
            // Keep the established disc-jump reference point for the shooter.
            let anchor = eye - UP * 0.8;
            scene.add(Target::Player, anchor, anchor - point, V::default());
        } else {
            scene.add(Target::Player, center, center - point, half);
        }
    }
    fn shot_scene<'a>(
        &self,
        world: &'a World,
        eye: V,
        impact: &Impact,
        data: &'a Projectile,
    ) -> Scene<'a> {
        let Impact {
            slot: _,
            owner,
            point,
            cover_offset,
            blast,
        } = *impact;
        let mut scene = Scene::new(world, 0, point, data.kind);
        scene.projectile = Some((data, blast));
        scene.cover_offset = cover_offset;
        self.populate(&mut scene, eye, owner.is_none());
        for &(bit, center, half) in &world.generators {
            if self.generators.destroyed & bit == 0 {
                scene.add(Target::Generator(bit, center), center, center - point, half);
            }
        }
        let shooter = owner.map_or(Target::Player, Target::Practice);
        scene.owner = scene
            .bodies
            .iter()
            .position(|b| b.target == shooter)
            .map_or(ABSENT_OWNER, |i| FIRST + i as u32);
        scene
    }
    /// A disc fired by the first practice actor.
    #[cfg(test)]
    pub(crate) fn teammate_blast(&mut self, world: &World, point: V, eye: V) {
        let shot = self.settings.damage.projectiles[Weapon::Disc as usize]
            .as_ref()
            .unwrap();
        let impact = Impact {
            slot: Weapon::Disc as usize,
            owner: Some(0),
            point,
            cover_offset: UP * 0.05,
            blast: self.settings.tuning.disc,
        };
        let scene = self.shot_scene(world, eye, &impact, shot);
        let program = &shot.program;
        let args = [
            Val::Object(SOURCE_DATA),
            Val::Object(SOURCE),
            Val::Vector(point),
            Val::Num(1.),
        ];
        let effects = scene.run(program, &args).unwrap();
        self.apply_explosion(effects, Some(&impact), point, &mut V::default());
    }
    pub(crate) fn hand_blast(
        &mut self,
        world: &World,
        eye: V,
        velocity: &mut V,
        point: V,
        cfg: &crate::settings::ThrownItem,
    ) -> Result<(bool, u32), String> {
        let (data, blast) = cfg.detonate.as_ref().ok_or("missing radius callback")?;
        let impact = Impact {
            slot: Weapon::Grenade as usize,
            owner: None,
            point,
            cover_offset: V::default(),
            blast: *blast,
        };
        let mut scene = self.shot_scene(world, eye, &impact, data);
        scene.evaluate(&data.program, &[Val::Object(SOURCE)])?;
        let delay = scene.delete_ms.ok_or("missing thrown item cleanup")?;
        let destroyed = scene.destroyed;
        self.apply_explosion(scene.effects, Some(&impact), point, velocity);
        Ok((destroyed, delay))
    }
    pub(in crate::combat) fn turret_blast(
        &mut self,
        world: &World,
        eye: V,
        velocity: &mut V,
        (id, team, slot): (u32, u8, usize),
        point: V,
        cover_offset: V,
    ) {
        let Some((_, blast)) = self
            .settings
            .turret_images
            .iter()
            .find(|b| b.slot == slot)
            .and_then(|b| b.explosion.as_ref())
        else {
            return;
        };
        let impact = Impact {
            slot,
            point,
            cover_offset,
            owner: Some(super::Hit::turret_owner(team)),
            blast: *blast,
        };
        let before = self.status.health;
        let peers: Vec<_> = self
            .range
            .live_ids()
            .map(|i| (i, self.range.damage_fraction(i)))
            .collect();
        self.projectile_blast(world, eye, velocity, impact);
        let kind = self.settings.damage.armour.kinds[slot];
        if self.status.health < before {
            self.turret_hits.push((id, None, kind))
        }
        for (i, damage) in peers {
            if self.range.damage_fraction(i) > damage {
                self.turret_hits.push((id, Some(i), kind))
            }
        }
    }
    pub(super) fn projectile_blast(
        &mut self,
        world: &World,
        eye: V,
        velocity: &mut V,
        impact: Impact,
    ) {
        let point = impact.point;
        let Some(data) = self
            .settings
            .damage
            .projectiles
            .get(impact.slot)
            .and_then(Option::as_ref)
            .or_else(|| {
                self.settings
                    .turret_images
                    .iter()
                    .find(|b| b.slot == impact.slot)?
                    .explosion
                    .as_ref()
                    .map(|(p, _)| p)
            })
        else {
            return;
        };
        let scene = self.shot_scene(world, eye, &impact, data);
        let args = [
            Val::Object(SOURCE_DATA),
            Val::Object(SOURCE),
            Val::Vector(point),
            Val::Num(1.),
        ];
        match scene.run(&data.program, &args) {
            Ok(effects) => self.apply_explosion(effects, Some(&impact), point, velocity),
            Err(e) => {
                self.callback_error = true;
                eprintln!("projectile blast: {e}")
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn test_blast(&mut self, world: &World, weapon: Weapon, point: V, blast: Blast) {
        self.projectile_blast(
            world,
            UP * 500.,
            &mut V::default(),
            Impact {
                slot: weapon as usize,
                point,
                blast,
                cover_offset: V::default(),
                owner: None,
            },
        );
    }
    pub(super) fn mine_blast(
        &mut self,
        world: &World,
        eye: V,
        velocity: &mut V,
        point: V,
        blast: Blast,
    ) -> Result<(), String> {
        self.item_blast(
            world,
            eye,
            velocity,
            point,
            blast,
            crate::settings::shield::MINE,
        )
    }
    pub(super) fn item_blast(
        &mut self,
        world: &World,
        eye: V,
        velocity: &mut V,
        point: V,
        blast: Blast,
        slot: usize,
    ) -> Result<(), String> {
        let cfg = &self
            .settings
            .grenade
            .as_ref()
            .ok_or("missing item explosion")?
            .mine_scripts;
        let kind = self.settings.damage.armour.kinds[slot];
        let mut scene = Scene::new(world, 0, point, kind);
        self.populate(&mut scene, eye, false);
        for &(bit, center, half) in &world.generators {
            if self.generators.destroyed & bit == 0 {
                scene.add(Target::Generator(bit, center), center, center - point, half);
            }
        }
        scene.owner = FIRST
            + scene
                .bodies
                .iter()
                .position(|b| b.target == Target::Player)
                .ok_or("missing mine owner")? as u32;
        let args = [
            Val::Object(SOURCE),
            Val::Vector(point),
            Val::Num(blast.radius),
            Val::Num(blast.damage),
            Val::Num(blast.kick),
            Val::Object(scene.owner),
            Val::Num(kind),
        ];
        let effects = scene.run(&cfg.radius, &args)?;
        self.apply_damage(effects, slot, None, point, velocity);
        Ok(())
    }
    fn apply_explosion(
        &mut self,
        effects: Vec<Effect>,
        impact: Option<&Impact>,
        point: V,
        velocity: &mut V,
    ) {
        let source = impact.map_or(crate::settings::shield::EXPLOSION, |i| i.slot);
        self.apply_damage(
            effects,
            source,
            impact.and_then(|i| i.owner),
            point,
            velocity,
        )
    }
    fn apply_damage(
        &mut self,
        effects: Vec<Effect>,
        source: usize,
        owner: Option<usize>,
        point: V,
        velocity: &mut V,
    ) {
        let hit = |amount, momentum| super::Hit {
            slot: source,
            owner,
            amount,
            point,
            momentum,
        };
        for effect in effects {
            match effect {
                Effect::Damage(Target::Vehicle(i, _), amount, v) => {
                    self.hit_vehicle(i, hit(amount, v))
                }
                Effect::Damage(Target::Item(i), amount, v) => self.hit_item(i, hit(amount, v)),
                Effect::Damage(
                    Target::Station(i) | Target::Turret(i) | Target::Pulse(i),
                    amount,
                    v,
                ) => self.hit_fixture(i, hit(amount, v)),
                Effect::Damage(Target::Camera(i), amount, v) => self.grenades.cameras[i]
                    .body
                    .hit(hit(amount, v), self.time_ms),
                Effect::Damage(Target::Sensor(k, i), amount, v) => {
                    self.sensors[k][i].hit(hit(amount, v), self.time_ms)
                }
                Effect::Damage(Target::Generator(bit, center), amount, v) => {
                    self.generators.receive(
                        &self.settings,
                        bit,
                        center,
                        hit(amount, v),
                        self.range.team(owner),
                        self.time_ms,
                    )
                }
                Effect::Damage(Target::Practice(i), amount, v) => {
                    self.range
                        .hit(&self.settings.damage, i, hit(amount, v), self.time_ms)
                }
                Effect::Damage(Target::Player, amount, v) => self.armour_hit(hit(amount, v), None),
                Effect::Impulse(Target::Player, v) => {
                    *velocity = *velocity + v * (1. / self.settings.tuning.armour.mass)
                }
                Effect::Impulse(Target::Practice(i), v) if self.range.human.is_some() => {
                    self.range.apply_impulse(&self.settings.damage, i, v)
                }
                // Stationary and patrolling practice targets have no dynamic body.
                Effect::Concussion(target, dist, radius, own) => {
                    let index = match target {
                        Target::Player => None,
                        Target::Practice(i) => Some(i),
                        _ => continue,
                    };
                    if let Err(e) = self.concuss(index, dist, radius, own) {
                        self.callback_error = true;
                        eprintln!("Concussion callback failed {e}");
                    }
                }
                Effect::Impulse(_, _) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BLAST: Blast = Blast {
        radius: 10.,
        damage: 1.,
        kick: 100.,
    };
    fn mixed(world: &World) -> Scene<'_> {
        let mut scene = Scene::new(world, 1, V::default(), 3.);
        for (target, p) in [
            (Target::Sensor(1, 2), V(0., 3., 0.)),
            (Target::Practice(0), V(-12., 0., 0.)),
            (Target::Player, V(6., 0., 0.)),
        ] {
            scene.add(target, p, p, V(1., 1., 1.));
        }
        scene
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn projectile_callbacks_control_blast_and_identify_the_shooter() {
        let mut files = std::collections::BTreeMap::new();
        crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |path, b| {
            if Definitions::selected(path) {
                files.insert(path.to_owned(), b.to_vec());
            }
        })
        .unwrap();
        let path = "scripts/projectiles.cs";
        let source = String::from_utf8(files[path].clone()).unwrap();
        let w = World::empty();
        let mut run = |script: &str, enabled: bool, owner: u32| {
            files.insert(path.to_owned(), script.as_bytes().to_vec());
            let defs = Definitions::load(&files).unwrap();
            let data = Projectile::load(&defs, "DiscProjectile", enabled, 3.).unwrap();
            let mut scene = mixed(&w);
            scene.projectile = Some((&data, BLAST));
            scene.owner = owner;
            scene
                .run(
                    &data.program,
                    &[
                        Val::Object(SOURCE_DATA),
                        Val::Object(SOURCE),
                        Val::Vector(V::default()),
                        Val::Num(1.),
                    ],
                )
                .unwrap()
        };
        let player = FIRST + 2;
        assert!(run(&source, false, player).is_empty());
        let edited = source
            .replace("%data.indirectDamage,", "%data.indirectDamage * 0.5,")
            .replace("%data.kickBackStrength,", "%data.kickBackStrength * 3,")
            .replace(
                "if(%amount > 0)",
                "if(%amount > 0 && %targetObject == %sourceObject)",
            );
        assert_eq!(
            run(&edited, true, player),
            vec![
                Effect::Damage(Target::Player, 0.28, V(1., 0., 0.)),
                Effect::Impulse(Target::Player, V(150., 0., 0.))
            ]
        );
        assert_eq!(
            run(&edited, true, FIRST + 1),
            vec![Effect::Impulse(Target::Player, V(150., 0., 0.))]
        );
        let override_script = format!(
            "{source}\nfunction DiscProjectile::onExplode(%data,%proj,%pos,%mod){{return;}}"
        );
        assert!(run(&override_script, true, player).is_empty());
    }

    #[test]
    fn mine_search_uses_item_masks_and_nearest_box_distance() {
        let w = World::empty();
        let mut scene = mixed(&w);
        let center = V(10.25, 0., 0.);
        scene.add(
            Target::Item(DamageableItem::Mine(7)),
            center,
            center,
            V(0.5, 0.5, 0.2),
        );
        let program = Program::test(
            r#"(%src,%p,%r,%damage,%kick,%owner,%kind){
          InitContainerRadiusSearch(%p,%r,$TypeMasks::ItemObjectType);
          %item=containerSearchNext();
          if(containerSearchNext()!=0) unexpected();
          InitContainerRadiusSearch(%p,%r,$TypeMasks::DamagableItemObjectType);
          if(containerSearchNext()!=%item) unexpected();
          %item.getDataBlock().damageObject(%item,%owner,%p,containerSearchCurrRadDamageDist(),%kind,"0 0 1",0,%src);
        }"#,
        );
        assert_eq!(
            scene.execute(&program, BLAST).unwrap(),
            vec![Effect::Damage(
                Target::Item(DamageableItem::Mine(7)),
                9.75,
                UP
            )]
        );
    }
    #[test]
    fn radius_search_respects_masks_and_resets_cursor() {
        let w = World::empty();
        let program = Program::test(
            r#"(%src,%p,%r,%damage,%kick,%owner,%kind){
       InitContainerRadiusSearch(%p,%r,$TypeMasks::PlayerObjectType);
       %player=containerSearchNext();
       if(containerSearchNext()!=0) unexpected();
       InitContainerRadiusSearch(%p,%r,$TypeMasks::StaticShapeObjectType);
       %sensor=containerSearchNext();
       %sensor.getDataBlock().damageObject(%sensor,%owner,%p,containerSearchCurrRadDamageDist(),%kind,"0 0 1",0,%src);
       %player.applyImpulse(%p,VectorSub("2 3 4", "0 1 2"));
    }"#,
        );
        assert_eq!(
            mixed(&w).execute(&program, BLAST).unwrap(),
            vec![
                Effect::Damage(Target::Sensor(1, 2), 2., UP),
                Effect::Impulse(Target::Player, V(2., 2., 2.))
            ]
        );
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn generator_impulse_uses_box_distance_and_commits_after_return() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut c = Combat::new(Default::default(), settings);
        let world = World::empty();
        let profile = &c.settings.damage.profiles[c.player_profile];
        let half = profile.size * 0.5;
        let eye = V(5. + half.0, 0., crate::movement::EYE - half.2);
        let mut velocity = V::default();
        let before = c.status.health;
        let mass = c.settings.tuning.armour.mass;
        c.generator_blast(&world, 1, V::default(), eye, &mut velocity, BLAST);
        assert!(c.status.health < before);
        assert!((velocity.0 * mass - 50.).abs() < 0.001);
        let after = (c.status.health, velocity);
        c.settings.generator.as_mut().unwrap().radius_explosion = Program::test(
            r#"(%src,%p,%r,%damage,%kick,%owner,%kind){
             InitContainerRadiusSearch(%p,%r,$TypeMasks::PlayerObjectType);
             %obj=containerSearchNext();
             %obj.applyImpulse(%p,"10 0 0");
             %obj.getDataBlock().damageObject(%obj,%owner,%p,1,%kind,"0 0 1",0,%src);
             unsupported();
        }"#,
        )
        .into();
        c.generator_blast(&world, 1, V::default(), eye, &mut velocity, BLAST);
        assert_eq!((c.status.health, velocity), after);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn radius_explosion_runs_stock_and_edited_loops() {
        let mut files = std::collections::BTreeMap::new();
        crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |path, b| {
            if Definitions::selected(path) {
                files.insert(path.to_owned(), b.to_vec());
            }
        })
        .unwrap();
        let path = "scripts/projectiles.cs";
        let source = String::from_utf8(files[path].clone()).unwrap();
        let mut compile = |s: &str| {
            files.insert(path.to_owned(), s.as_bytes().to_vec());
            load(&Definitions::load(&files).unwrap()).unwrap()
        };
        let stock = compile(&source);
        let mut w = World::empty();
        let effects = mixed(&w).execute(&stock, BLAST).unwrap();
        assert_eq!(effects.len(), 3);
        assert!(
            matches!(effects[0],Effect::Damage(Target::Sensor(1,2),n,_) if (n-0.824).abs()<1e-5)
        );
        assert_eq!(
            effects[1],
            Effect::Damage(Target::Player, 0.56, V(1., 0., 0.))
        );
        assert_eq!(effects[2], Effect::Impulse(Target::Player, V(50., 0., 0.)));
        let edited = compile(
            &source
                .replace("%amount > 0", "%amount > 0.7")
                .replace("%impulse * (1.0 -", "%impulse * 2 * (1.0 -"),
        );
        assert_eq!(
            mixed(&w).execute(&edited, BLAST).unwrap(),
            vec![
                Effect::Damage(Target::Sensor(1, 2), 0.824, UP),
                Effect::Impulse(Target::Player, V(100., 0., 0.))
            ]
        );
        let broken =
            compile(&source.replace("%targetObject.applyImpulse(", "%targetObject.unsupported("));
        assert!(mixed(&w)
            .execute(&broken, BLAST)
            .unwrap_err()
            .contains("unsupported"));
        w.insert(V(2., -1., -1.), V(2., 1., -1.), V(2., 0., 1.));
        assert_eq!(mixed(&w).execute(&stock, BLAST).unwrap(), &effects[..1]);
        let open = compile(&source.replace("$TypeMasks::InteriorObjectType", "0"));
        assert_eq!(mixed(&w).execute(&open, BLAST).unwrap(), effects);

        let mut full = Scene::new(&w, 1, V::default(), 3.);
        for i in 0..64 + crate::targets::LIMIT + 1 {
            let target = match i {
                0..64 => Target::Sensor(i / 32, i % 32),
                64 => Target::Player,
                _ => Target::Practice(i - 65),
            };
            let p = V(0., 0., 3.);
            full.add(target, p, p, V(1., 1., 1.));
        }
        assert_eq!(
            full.execute(&stock, BLAST).unwrap().len(),
            64 + 2 * (crate::targets::LIMIT + 1)
        );
    }
}
