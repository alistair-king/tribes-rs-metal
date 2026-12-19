//! Convert script values once at startup. Invalid required fields stop loading.
mod ammo;
pub(crate) mod field;
pub(crate) mod pack;
pub(crate) mod sensor;
pub use pack::{Pack, SensorKind};
mod energy;
mod favourites;
pub(crate) mod ground;
mod jet;
pub(crate) mod shield;
use crate::{
    combat::Weapon,
    invalid,
    script::{Definitions, Value},
    Inventory,
};
pub use favourites::Loadout;
use std::{collections::BTreeMap, io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tuning {
    pub(crate) armour: Armour,
    pub(crate) guns: [Gun; 4],
    pub(crate) gravity: f32,

    pub(crate) reflect: f32,
    pub(crate) bounce: [Bounce; 2],
    pub(crate) disc: Blast,
    pub(crate) grenade: Blast,
    pub(crate) mortar: Blast,
    pub(crate) mortar_depth: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bounce {
    pub(crate) elasticity: f32,
    pub(crate) friction: f32,
    pub(crate) arming: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Underwater {
    pub density: f32,
    pub drag: f32,
    pub forward: f32,
    pub backward: f32,
    pub side: f32,
    pub jet: f32,
    pub vertical: f32,
    pub drain: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Armour {
    pub underwater: Underwater,
    pub camera_distance: f32,
    pub mass: f32,
    pub health: f32,
    pub capacity: f32,
    pub recharge: f32,
    pub drain: f32,
    pub min_jet: f32,
    pub forward: f32,
    pub backward: f32,
    pub side: f32,
    pub run: f32,
    pub jump: f32,
    pub jet: f32,
    pub tilt: f32,
    pub jet_speed: f32,
    pub run_angle: f32,
    pub jump_angle: f32,
    pub horiz_max: f32,
    pub horiz_resist: f32,
    pub horiz_factor: f32,
    pub up_max: f32,
    pub up_resist: f32,
    pub up_factor: f32,
    pub impact: f32,
    pub damage_scale: f32,
}
impl Armour {
    fn read(a: &Data) -> Result<Self, String> {
        let mass = a.number("mass", 1., 10000.)?;
        let acceleration = |key| Ok::<_, String>((a.number(key, 0., 1e6)? / mass) as f32);
        Ok(Armour {
            underwater: Underwater {
                density: a.positive("density")?,
                drag: a.positive("drag")?,
                forward: a.positive("maxUnderwaterForwardSpeed")?,
                backward: a.positive("maxUnderwaterBackwardSpeed")?,
                side: a.positive("maxUnderwaterSideSpeed")?,
                jet: acceleration("underwaterJetForce")?,
                vertical: a.positive("underwaterVertJetFactor")?,
                drain: a.positive("underwaterJetEnergyDrain")?,
            },
            camera_distance: a.number("cameraMaxDist", 0.1, 32.)? as f32,
            mass: mass as f32,
            health: a.positive("maxDamage")?,
            capacity: a.positive("maxEnergy")?,
            recharge: a.positive("rechargeRate")?,
            drain: a.positive("jetEnergyDrain")?,
            min_jet: a.positive("minJetEnergy")?,
            forward: a.positive("maxForwardSpeed")?,
            backward: a.positive("maxBackwardSpeed")?,
            side: a.positive("maxSideSpeed")?,
            run: acceleration("runForce")?,
            jump: acceleration("jumpForce")?,
            jet: acceleration("jetForce")?,
            tilt: a.fraction("maxJetHorizontalPercentage")?,
            jet_speed: a.positive("maxJetForwardSpeed")?,
            run_angle: a.number("runSurfaceAngle", 0., 90.)? as f32,
            jump_angle: a.number("jumpSurfaceAngle", 0., 90.)? as f32,
            horiz_max: a.positive("horizMaxSpeed")?,
            horiz_resist: a.positive("horizResistSpeed")?,
            horiz_factor: a.fraction("horizResistFactor")?,
            up_max: a.positive("upMaxSpeed")?,
            up_resist: a.positive("upResistSpeed")?,
            up_factor: a.fraction("upResistFactor")?,
            impact: a.positive("minImpactSpeed")?,
            damage_scale: a.positive("speedDamageScale")?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gun {
    pub ammo: u32,
    pub dry: f32,
    pub wet: f32,
    pub inherit: f32,
    pub life: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Blast {
    pub radius: f32,
    pub damage: f32,
    pub kick: f32,
}

#[derive(Clone, Debug)]
pub struct StateSound {
    pub path: String,
    pub looping: bool,
    pub volume: f32,
    pub near: f32,
    pub far: f32,
    pub event: u32,
    pub weapon: Weapon,
}

impl StateSound {
    // AudioDescription specifies the endpoints. The native rolloff curve
    // is unverified, so use linear amplitude between those distances.
    pub(crate) fn gain(&self, distance: f32) -> f32 {
        self.volume * ((self.far - distance) / (self.far - self.near)).clamp(0., 1.)
    }

    pub(crate) fn read(
        defs: &Definitions,
        name: &str,
        event: u32,
        weapon: Weapon,
    ) -> Result<Self, String> {
        let profile = Data(defs, name);
        let description = Data(defs, profile.symbol("description")?);
        let path = format!("audio/{}", profile.text("filename")?.to_ascii_lowercase());
        if (!path.starts_with("audio/fx/weapons/")
            && !path.starts_with("audio/fx/explosions/")
            && !path.starts_with("audio/fx/powered/"))
            || !path.ends_with(".wav")
            || path.contains("..")
        {
            return Err(format!("unsupported spatial sound {path}"));
        }
        let near = description.positive("minDistance")?;
        let far = description.positive("maxDistance")?;
        if near >= far || description.flag("is3D")? == 0 {
            return Err(format!("invalid 3D sound range for {name}"));
        }
        Ok(Self {
            near,
            far,
            path,
            looping: description.flag("isLooping")? != 0,
            volume: description.fraction("volume")?,
            event,
            weapon,
        })
    }
}

#[derive(Debug)]
pub(crate) struct ProjectileSounds {
    pub flight: [StateSound; 4],
    pub impacts: [StateSound; 7],
}

impl ProjectileSounds {
    fn read(projectiles: [&Data; 4], inv: &Inventory) -> Result<Self, String> {
        use Weapon::*;
        let bind = |weapon: Weapon, field: Option<&str>| {
            let p = projectiles[weapon as usize];
            let profile = match field {
                None => p.symbol("sound")?,
                Some(key) => Data(p.0, p.text(key)?).symbol("soundProfile")?,
            };
            let sound = StateSound::read(p.0, profile, 0, weapon)?;
            if sound.looping != field.is_none() {
                return Err(format!("unexpected looping flag on {profile}"));
            }
            inv.asset(&sound.path).map_err(|e| e.to_string())?;
            Ok(sound)
        };
        let dry = |w| bind(w, Some("explosion"));
        let wet = |w| bind(w, Some("underwaterExplosion"));
        Ok(Self {
            flight: [
                bind(Disc, None)?,
                bind(Chain, None)?,
                bind(Grenade, None)?,
                bind(Mortar, None)?,
            ],
            impacts: [
                dry(Disc)?,
                dry(Chain)?,
                dry(Grenade)?,
                dry(Mortar)?,
                wet(Disc)?,
                wet(Grenade)?,
                wet(Mortar)?,
            ],
        })
    }

    pub fn impact_index(weapon: Weapon, wet: bool) -> usize {
        match (weapon, wet) {
            (Weapon::Disc, true) => 4,
            (Weapon::Grenade, true) => 5,
            (Weapon::Mortar, true) => 6,
            _ => weapon as usize,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Acoustic {
    Water(f32),
    Stone(f32),
    Hall(f32),
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub(crate) jets: Option<std::sync::Arc<[jet::Jet; 3]>>,
    pub(crate) sensor_fx: Option<sensor::Explosion>,
    pub(crate) sensor_packs: [Option<pack::SensorPack>; 2],
    pub(crate) jammer: Option<pack::Jammer>,
    pub(crate) cloak: Option<pack::Cloak>,
    pub(crate) shield: Option<std::sync::Arc<shield::Shield>>,
    pub(crate) toss: Option<pack::Toss>,
    pub(crate) loadouts: std::sync::Arc<Vec<Loadout>>,
    pub(crate) field_orders: std::sync::Arc<[Vec<Loadout>; 3]>,
    pub(crate) station: Option<crate::station::Config>,
    pub(crate) generator: Option<Generator>,
    pub(crate) repair: Option<Repair>,
    pub alarm_modes: u32,
    pub(crate) rain: Option<RainData>,
    audio_rooms: BTreeMap<String, Acoustic>,
    pub(crate) base_loops: BTreeMap<String, (String, f32)>,
    pub(crate) ground: std::sync::Arc<ground::Ground>,
    pub(crate) projectile_sounds: Option<std::sync::Arc<ProjectileSounds>>,
    pub sounds: std::sync::Arc<Vec<StateSound>>,
    pub tracer: Tracer,
    tracer_textures: [String; 2],
    pub mortar_wave: [Wave; 2],
    pub(crate) wave_textures: [String; 2],
    pub(crate) debris: Option<std::sync::Arc<ShapeDebris>>,
    pub(crate) casing: Option<std::sync::Arc<Casing>>,
    pub(crate) bullet_impact: Option<std::sync::Arc<BulletImpact>>,
    pub(crate) land_grenade: Option<std::sync::Arc<LandGrenade>>,
    pub(crate) submerged_grenade: Option<std::sync::Arc<[Burst; 4]>>,
    pub(crate) mortar_bursts: Option<std::sync::Arc<[Burst; 4]>>,
    pub(crate) player_water: Option<std::sync::Arc<PlayerWater>>,
    pub(crate) water_entry: Option<std::sync::Arc<[WaterEntry; 4]>>,
    pub(crate) mortar_blast_duration: [f32; 2],
    pub(crate) mortar_trail: Option<std::sync::Arc<Trail>>,
    pub(crate) trail: Option<std::sync::Arc<Trail>>,
    pub(crate) armour_assets: std::sync::Arc<[[String; 12]; 3]>,
    pub(crate) damage: std::sync::Arc<crate::targets::Damage>,
    pub(crate) tuning: Tuning,
    pub(crate) graphs: std::sync::Arc<[crate::image_state::Graph; 4]>,
    pub(crate) callbacks: std::sync::Arc<[crate::fire::Binding; 4]>,
}
impl Inventory {
    pub fn load_game(path: &Path) -> io::Result<(Self, Settings)> {
        let mut files = BTreeMap::new();
        let mut duplicate = None;
        let inv = Self::scan(path, &mut |name, bytes| {
            if (Definitions::selected(name)
                || favourites::CLIENT.contains(&name)
                || pack::FILES.contains(&name))
                && files.insert(name.to_owned(), bytes.to_vec()).is_some()
            {
                duplicate = Some(name.to_owned());
            }
        })?;
        if let Some(name) = duplicate {
            return Err(invalid(&format!("ambiguous script {name}")));
        }
        let settings = Definitions::load(&files)
            .and_then(|defs| {
                let mut settings = Settings::read(&defs, &inv)?;
                settings.sensor_fx = Some(sensor::Explosion::read(&inv, &files)?);
                settings.toss = Some(pack::Toss::read(&defs, &files)?);
                settings.loadouts = favourites::read(&defs, &files, &settings.tuning)?.into();
                settings.field_orders =
                    favourites::field_orders(&defs, &files, &settings.loadouts)?.into();
                Ok(settings)
            })
            .map_err(|e| invalid(&e))?;
        Ok((inv, settings))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct StationFx {
    pub nodes: [String; 2],
    pub texture: String,
    pub delay: f32,
    pub fade: f32,
    pub life: f32,
    pub trail: f32,
    pub radius: [f32; 2],
    pub angle: f32,
    pub segments: usize,
    pub height: f32,
}
impl StationFx {
    pub fn read(defs: &Definitions, name: &str) -> Result<Self, String> {
        let d = Data(defs, name);
        let segments = d.number("numArcSegments", 1., 64.)?;
        let life = d.positive("lifetime")?;
        let fade = d.number("fadeDelay", 0., life as f64)? as f32;
        if segments.fract() != 0. || fade >= life {
            return Err("invalid station effect".into());
        }
        Ok(Self {
            nodes: [
                d.text("leftNodeName")?.into(),
                d.text("rightNodeName")?.into(),
            ],
            texture: d.text("texture[0]")?.to_ascii_lowercase(),
            delay: d.number("delay", 0., 10.)? as f32,
            life,
            fade,
            trail: d.positive("trailFadeTime")?,
            radius: [d.positive("leftRadius")?, d.positive("rightRadius")?],
            angle: (d.number("numDegrees", 0., 360.)? as f32).to_radians(),
            segments: segments as usize,
            height: d.positive("height")?,
        })
    }
}

struct Data<'a>(&'a Definitions, &'a str);
impl<'a> Data<'a> {
    fn number(&self, key: &str, min: f64, max: f64) -> Result<f64, String> {
        match self.0.survey.field(self.1, key)? {
            Value::Number(n) if (min..=max).contains(n) => Ok(*n),
            value => Err(format!("invalid {}.{key}: {value:?}", self.1)),
        }
    }
    fn positive(&self, key: &str) -> Result<f32, String> {
        Ok(self.number(key, 1e-6, 1e6)? as f32)
    }
    fn fraction(&self, key: &str) -> Result<f32, String> {
        Ok(self.number(key, 0., 1.)? as f32)
    }
    fn text(&self, key: &str) -> Result<&'a str, String> {
        match self.0.survey.field(self.1, key)? {
            Value::Text(s) => Ok(s),
            _ => Err(format!("expected text in {}.{key}", self.1)),
        }
    }
    fn symbol(&self, key: &str) -> Result<&'a str, String> {
        match self.0.survey.field(self.1, key)? {
            Value::Symbol(s) => Ok(s),
            _ => Err(format!("expected reference in {}.{key}", self.1)),
        }
    }
    fn color(&self, i: usize) -> Result<[f32; 4], String> {
        self.rgba(&format!("colors[{i}]"))
    }
    fn flag(&self, key: &str) -> Result<u32, String> {
        match self.0.survey.field(self.1, key)? {
            Value::Number(1.) => Ok(1),
            Value::Number(0.) => Ok(0),
            Value::Symbol(s) if s.eq_ignore_ascii_case("true") => Ok(1),
            Value::Symbol(s) if s.eq_ignore_ascii_case("false") => Ok(0),
            _ => Err(format!("invalid boolean {}.{key}", self.1)),
        }
    }
    fn rgba(&self, key: &str) -> Result<[f32; 4], String> {
        let mut color = [0.; 4];
        let mut values = self.text(key)?.split_whitespace();
        for c in &mut color {
            *c = values
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|n| (0.0..=1.0).contains(n))
                .ok_or("invalid effect color")?;
        }
        if values.next().is_some() {
            return Err("invalid effect color length".into());
        }
        Ok(color)
    }
    fn color_curve(&self) -> Result<([[f32; 4]; 3], f32), String> {
        let colors = [self.color(0)?, self.color(1)?, self.color(2)?];
        if self.fraction("times[0]")? != 0. || self.fraction("times[2]")? != 1. {
            return Err("unsupported color curve".into());
        }
        Ok((colors, self.number("times[1]", 0.001, 0.999)? as f32))
    }
    fn drag(&self) -> Result<f32, String> {
        // Several original smoke definitions use the alternate spelling.
        let key = if self.0.survey.field(self.1, "dragCoefficient").is_ok() {
            "dragCoefficient"
        } else {
            "dragCoeffiecient"
        };
        Ok(self.number(key, 0., 100.)? as f32)
    }
    fn blast(&self) -> Result<Blast, String> {
        Ok(Blast {
            radius: self.positive("damageRadius")?,
            damage: self.positive("indirectDamage")?,
            kick: self.positive("kickBackStrength")?,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Trail {
    pub model: String,
    pub texture: String,
    pub period: f32,
    pub offset: f32,
    pub jitter: f32,
    pub speed: f32,
    pub spread: f32,
    pub theta: [f32; 2],
    pub spin: [f32; 2],
    pub life: f32,
    pub variance: f32,
    pub acceleration: f32,
    pub inherited: f32,
    pub along_velocity: f32,
    pub colors: Vec<[f32; 4]>,
    pub sizes: Vec<f32>,
    pub times: Vec<f32>,
}

#[derive(Clone, Debug)]
pub(crate) struct Burst {
    pub particles: Trail,
    pub duration: f32,
    pub drag: f32,
    pub oriented: bool,
}

#[derive(Debug)]
pub(crate) struct WaterEntry {
    pub bubbles: Option<Trail>,
    pub bubble_time: Option<f32>,
    pub mist: Option<Burst>,
    pub droplets: Burst,
    pub texture: String,
    pub segments: u32,
    pub interval: f32,
    pub duration: f32,
    pub life: f32,
    pub angle: f32,
    pub speed: f32,
    pub acceleration: f32,
    pub radius: f32,
    pub wrap: f32,
    pub times: [f32; 4],
    pub colors: [[f32; 4]; 4],
}
#[derive(Debug)]
pub(crate) struct PlayerWater {
    pub entry: WaterEntry,
    pub wake: [Burst; 3],
    pub minimum: f32,
    pub min_cosine: f32,
    pub epsilon: f32,
    pub frequency: f32,
}
impl PlayerWater {
    fn read(a: &Data, gravity: f32) -> Result<Self, String> {
        let wake = |index| {
            let emitter = Data(a.0, a.symbol(&format!("splashEmitter[{index}]"))?);
            // Movement supplies the duration for these continuous emitters.
            Burst::emitter(emitter, gravity, Some(0.))
        };
        Ok(Self {
            entry: WaterEntry::read(a, gravity)?,
            wake: [wake(0)?, wake(1)?, wake(2)?],
            minimum: a.positive("splashVelocity")?,
            min_cosine: (a.number("splashAngle", 0., 90.)? as f32)
                .to_radians()
                .cos(),
            epsilon: a.positive("splashVelEpsilon")?,
            frequency: a.positive("splashFreqMod")? * 0.001,
        })
    }
}

impl WaterEntry {
    fn read(m: &Data, gravity: f32) -> Result<Self, String> {
        let splash = Data(m.0, m.symbol("splash")?);
        let bubbles = if m.0.survey.field(m.1, "bubbleEmitter").is_ok() {
            Some(Trail::emitter(
                &Data(m.0, m.symbol("bubbleEmitter")?),
                gravity,
                String::new(),
            )?)
        } else {
            None
        };
        let bubble_time = if m.0.survey.field(m.1, "bubbleEmitTime").is_ok() {
            Some(m.positive("bubbleEmitTime")?)
        } else {
            None
        };
        let mist = if splash.0.survey.field(splash.1, "emitter[1]").is_ok() {
            Some(Burst::read(&splash, 1, gravity, None)?)
        } else {
            None
        };
        let segments = splash.number("numSegments", 3., 128.)?;
        let times = [
            splash.fraction("times[0]")?,
            splash.fraction("times[1]")?,
            splash.fraction("times[2]")?,
            splash.fraction("times[3]")?,
        ];
        if segments.fract() != 0.
            || times[0] != 0.
            || times[3] != 1.
            || times.windows(2).any(|t| t[0] >= t[1])
        {
            return Err("invalid splash geometry or color curve".into());
        }
        Ok(Self {
            bubbles,
            bubble_time,
            mist,
            droplets: Burst::read(&splash, 0, gravity, None)?,
            texture: splash.text("texture")?.to_ascii_lowercase(),
            segments: segments as u32,
            interval: 1. / splash.number("ejectionFreq", 1e-6, 100.)? as f32,
            duration: splash.number("lifetimeMS", 1., 10000.)? as f32 * 0.001,
            life: splash.number("ringLifetime", 0.001, 10.)? as f32,
            angle: (splash.number("ejectionAngle", 0., 90.)? as f32).to_radians(),
            speed: splash.number("velocity", 0., 100.)? as f32,
            acceleration: splash.number("acceleration", -100., 100.)? as f32,
            radius: splash.number("startRadius", 0., 100.)? as f32,
            wrap: splash.number("texWrap", 0., 100.)? as f32,
            times,
            colors: [
                splash.color(0)?,
                splash.color(1)?,
                splash.color(2)?,
                splash.color(3)?,
            ],
        })
    }
}

#[derive(Debug)]
pub(crate) struct ShapeDebris {
    pub mesh: std::sync::Arc<crate::Mesh>,
    pub speed: f32,
    pub variance: f32,
    pub life: f32,
    pub spin: [f32; 2],
    pub bounces: u8,
    pub elasticity: f32,
    pub friction: f32,
    pub radius: f32,
    pub pieces: Vec<std::ops::Range<usize>>,
}
impl ShapeDebris {
    fn read(inv: &Inventory, shape: &Data) -> Result<Self, String> {
        let d = Data(shape.0, shape.symbol("debris")?);
        let speed = d.positive("velocity")?;
        let min = d.number("minSpinSpeed", 0., 3600.)?;
        let count = d.number("numBounces", 1., 32.)?;
        if count.fract() != 0.
            || d.flag("staticOnMaxBounce")? == 0
            || d.flag("explodeOnMaxBounce")? != 0
            || d.flag("useRadiusMass")? == 0
        {
            return Err("unsupported debris response".into());
        }
        d.number("bounceVariance", 0., 0.)?;
        d.number("lifetimeVariance", 0., 0.)?;
        let (mesh, pieces) = inv
            .debris_model(shape.text("debrisShapeName")?)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            mesh: std::sync::Arc::new(mesh),
            pieces,
            speed,
            variance: d.number("velocityVariance", 0., speed as f64)? as f32,
            life: d.positive("lifetime")?,
            spin: [min as f32, d.number("maxSpinSpeed", min, 3600.)? as f32].map(f32::to_radians),
            bounces: count as u8,
            elasticity: d.fraction("elasticity")?,
            friction: d.fraction("friction")?,
            radius: d.positive("baseRadius")?,
        })
    }
}

#[derive(Debug)]
pub(crate) struct Casing {
    pub enabled: bool,
    pub mesh: std::sync::Arc<crate::Mesh>,
    pub radius: f32,
    pub muzzle: [f32; 3],
    pub offset: [f32; 3],
    pub direction: [f32; 3],
    pub variance: f32,
    pub speed: f32,
    pub life: f32,
    pub spin: [f32; 2],
    pub bounces: u8,
    pub elasticity: f32,
    pub friction: f32,
    pub fade: bool,
    pub settle: bool,
    pub snap: bool,
}
impl Casing {
    fn read(inv: &Inventory, image: &Data, fire: usize) -> Result<Self, String> {
        let shell = Data(image.0, image.symbol("casing")?);
        let min = shell.number("minSpinSpeed", 0., 3600.)?;
        let count = shell.number("numBounces", 0., 32.)?;
        let vector =
            |name: &str| crate::interior::vector::<3>(image.text(name)?).map_err(|e| e.to_string());
        let direction = vector("shellExitDir")?;
        let (mesh, radius, muzzle) = inv
            .casing_model(shell.text("shapeName")?, image.text("shapeFile")?)
            .map_err(|e| e.to_string())?;
        if count.fract() != 0. || direction.iter().all(|v| *v == 0.) {
            return Err("invalid casing parameters".into());
        }
        Ok(Self {
            enabled: image.flag(&format!("stateEjectShell[{fire}]"))? != 0,
            mesh: std::sync::Arc::new(mesh),
            radius,
            muzzle,
            offset: vector("shellExitOffset")?,
            direction,
            variance: (image.number("shellExitVariance", 0., 180.)? as f32).to_radians(),
            speed: image.positive("shellVelocity")?,
            life: shell.positive("lifetime")?,
            spin: [min as f32, shell.number("maxSpinSpeed", min, 3600.)? as f32]
                .map(f32::to_radians),
            bounces: count as u8,
            elasticity: shell.fraction("elasticity")?,
            friction: shell.fraction("friction")?,
            fade: shell.flag("fade")? != 0,
            settle: shell.flag("staticOnMaxBounce")? != 0,
            snap: shell.flag("snapOnMaxBounce")? != 0,
        })
    }
}

#[derive(Debug)]
pub(crate) struct Decal {
    pub texture: String,
    pub size: [f32; 2],
}
#[derive(Debug)]
pub(crate) struct BulletImpact {
    pub smoke: Burst,
    pub sparks: Burst,
    pub decals: Vec<Decal>,
}
impl BulletImpact {
    fn read(projectile: &Data, gravity: f32) -> Result<Self, String> {
        let explosion = Data(projectile.0, projectile.text("explosion")?);
        let mut decals = Vec::new();
        for i in 0..32 {
            let key = format!("decalData[{i}]");
            if i > 0 && projectile.0.survey.field(projectile.1, &key).is_err() {
                break;
            }
            let decal = Data(projectile.0, projectile.symbol(&key)?);
            decals.push(Decal {
                texture: decal.text("textureName")?.to_ascii_lowercase(),
                size: [decal.positive("sizeX")?, decal.positive("sizeY")?],
            });
        }
        Ok(Self {
            smoke: Burst::read(&explosion, 0, gravity, None)?,
            sparks: Burst::read(&explosion, 1, gravity, None)?,
            decals,
        })
    }
}

#[derive(Debug)]
pub(crate) struct LandGrenade {
    pub bursts: [Burst; 3],
    pub debris: Debris,
}

#[derive(Debug)]
pub(crate) struct Debris {
    pub trail: Trail,
    pub drag: f32,
    pub count: usize,
    pub theta: [f32; 2],
    pub speed: f32,
    pub spread: f32,
    pub life: f32,
    pub variance: f32,
    pub bounces: u8,
    pub elasticity: f32,
    pub friction: f32,
}

impl LandGrenade {
    fn read(blast: &Data, gravity: f32) -> Result<Self, String> {
        let d = Data(blast.0, blast.symbol("debris")?);
        let e = Data(d.0, d.symbol("emitters[0]")?);
        let p = Data(e.0, e.text("particles")?);
        let count = blast.number("debrisNum", 0., 32.)?;
        let bounces = d.number("numBounces", 0., 16.)?;
        if count.fract() != 0. || bounces.fract() != 0. {
            return Err("fractional debris or bounce count".into());
        }
        let speed = blast.number("debrisVelocity", 0., 100.)?;
        let life = d.number("lifetime", 0.001, 10.)?;
        let min = blast.number("debrisThetaMin", 0., 180.)?;
        Ok(Self {
            bursts: [
                Burst::read(blast, 0, gravity, None)?,
                Burst::read(blast, 1, gravity, None)?,
                Burst::read(blast, 2, gravity, None)?,
            ],
            debris: Debris {
                trail: Trail::emitter(&e, gravity, String::new())?,
                drag: p.drag()?,
                count: count as usize,
                theta: [
                    min as f32,
                    blast.number("debrisThetaMax", min, 180.)? as f32,
                ]
                .map(f32::to_radians),
                speed: speed as f32,
                spread: blast.number("debrisVelocityVariance", 0., speed)? as f32,
                life: life as f32,
                variance: d.number("lifetimeVariance", 0., life)? as f32,
                bounces: bounces as u8,
                elasticity: d.fraction("elasticity")?,
                friction: d.fraction("friction")?,
            },
        })
    }
}

impl Burst {
    fn read(
        explosion: &Data,
        index: usize,
        gravity: f32,
        fallback: Option<f32>,
    ) -> Result<Self, String> {
        let e = Data(explosion.0, explosion.symbol(&format!("emitter[{index}]"))?);
        Self::emitter(e, gravity, fallback)
    }
    fn emitter(e: Data, gravity: f32, fallback: Option<f32>) -> Result<Self, String> {
        let p = Data(e.0, e.text("particles")?);
        let oriented = matches!(e.0.survey.field(e.1,"orientParticles"),Ok(Value::Symbol(v)) if v.eq_ignore_ascii_case("true"))
            || matches!(
                e.0.survey.field(e.1, "orientParticles"),
                Ok(Value::Number(1.))
            );

        Ok(Self {
            particles: Trail::emitter(&e, gravity, String::new())?,
            duration: match fallback {
                Some(life) if e.0.survey.field(e.1, "lifetimeMS").is_err() => life,
                _ => e.number("lifetimeMS", 1., 10000.)? as f32 / 1000.,
            },
            drag: p.drag()?,
            oriented,
        })
    }
}

impl Trail {
    fn read(projectile: &Data, gravity: f32) -> Result<Self, String> {
        let e = Data(projectile.0, projectile.symbol("baseEmitter")?);
        Self::emitter(
            &e,
            gravity,
            projectile.text("projectileShapeName")?.to_ascii_lowercase(),
        )
    }
    fn emitter(e: &Data, gravity: f32, model: String) -> Result<Self, String> {
        let p = Data(e.0, e.text("particles")?);
        let mut colors = Vec::new();
        let mut sizes = Vec::new();
        let mut times = Vec::new();
        for i in 0..4 {
            let time = p.fraction(&format!("times[{i}]"))?;
            if (i == 0 && time != 0.) || times.last().is_some_and(|&prev| prev >= time) {
                return Err("invalid particle curve".into());
            }
            times.push(time);
            colors.push(p.color(i)?);
            sizes.push(p.number(&format!("sizes[{i}]"), 0., 100.)? as f32);
            if time == 1. {
                break;
            }
        }
        if times.last() != Some(&1.) {
            return Err("incomplete particle curve".into());
        }
        let period = e.number("ejectionPeriodMS", 1., 10000.)?;
        let life = p.number("lifetimeMS", 1., 10000.)?;
        let theta = e.number("thetaMin", 0., 180.)?;
        let spin = if p.0.survey.field(p.1, "spinRandomMin").is_err()
            && p.0.survey.field(p.1, "spinRandomMax").is_err()
        {
            [0.; 2]
        } else {
            let min = p.number("spinRandomMin", -3600., 3600.)?;
            [min as f32, p.number("spinRandomMax", min, 3600.)? as f32].map(f32::to_radians)
        };
        let speed = e.number("ejectionVelocity", 0., 100.)?;
        Ok(Self {
            model,
            texture: p.text("textureName")?.to_ascii_lowercase(),
            offset: if e.0.survey.field(e.1, "ejectionOffset").is_ok() {
                e.number("ejectionOffset", 0., 100.)? as f32
            } else {
                0.
            },
            period: period as f32 * 0.001,
            jitter: e.number("periodVarianceMS", 0., period - 1.)? as f32 * 0.001,
            speed: speed as f32,
            spread: e.number("velocityVariance", 0., speed)? as f32,
            theta: [theta as f32, e.number("thetaMax", theta, 180.)? as f32].map(f32::to_radians),
            spin,
            life: life as f32 * 0.001,
            variance: p.number("lifetimeVarianceMS", 0., life - 1.)? as f32 * 0.001,
            acceleration: -gravity * p.number("gravityCoefficient", -10., 10.)? as f32,
            inherited: p.fraction("inheritedVelFactor")?,
            along_velocity: if p.0.survey.field(p.1, "constantAcceleration").is_ok() {
                p.number("constantAcceleration", -100., 100.)? as f32
            } else {
                0.
            },
            colors,
            sizes,
            times,
        })
    }
}

/// Render parameters shared with Metal. AppKit fills in the drawable height.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Tracer {
    pub color: [f32; 4],
    pub length: f32,
    pub width: f32,
    pub min_pixels: f32,
    pub cross_size: f32,
    pub cross_cos: f32,
    pub render_cross: u32,
    pub alpha: u32,
    pub viewport_height: f32,
}
const _: () = assert!(std::mem::size_of::<Tracer>() == 48);

impl Inventory {
    pub fn tracer_tiles(&self, settings: &Settings) -> io::Result<Vec<u8>> {
        let mut pixels = vec![0; 2 * 256 * 256 * 4];
        for (tile, name) in pixels
            .as_chunks_mut::<{ 256 * 256 * 4 }>()
            .0
            .iter_mut()
            .zip(&settings.tracer_textures)
        {
            self.decode_texture(&format!("textures/{name}.png"), tile)?;
        }
        Ok(pixels)
    }
}

/// Static terrain shockwave parameters, shared with the Metal vertex stage.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct Wave {
    pub segments: u32,
    pub rows: u32,
    pub life: f32,
    pub middle: f32,
    pub velocity: f32,
    pub acceleration: f32,
    pub width: f32,
    pub height: f32,
    pub wrap: f32,
    pub curve: f32,
    underwater: u32,
    padding: f32,
    pub colors: [[f32; 4]; 3],
}
impl Wave {
    fn read(d: &Data, underwater: bool) -> Result<Self, String> {
        let count = |key, min| -> Result<u32, String> {
            let n = d.number(key, min, 256.)?;
            if n.fract() != 0. {
                return Err(format!("invalid shockwave {key}"));
            }
            Ok(n as u32)
        };
        let (colors, middle) = d.color_curve()?;
        Ok(Self {
            segments: count("numSegments", 3.)?,
            rows: count("numVertSegments", 1.)?,
            life: d.number("lifetimeMS", 1., 10000.)? as f32 / 1000.,
            middle,
            velocity: d.number("velocity", 0., 1000.)? as f32,
            acceleration: d.number("acceleration", -1000., 1000.)? as f32,
            width: d.number("width", 0.01, 100.)? as f32,
            height: d.number("height", 0., 100.)? as f32,
            wrap: d.number("texWrap", 0.01, 100.)? as f32,
            curve: d.fraction("verticalCurve")?,
            underwater: u32::from(underwater),
            padding: 0.,
            colors,
        })
    }
}
#[derive(Clone, Debug)]
pub(crate) struct RainData {
    pub list: String,
    pub path: String,
    pub volume: f32,
    pub size: [f32; 2],
    pub front_radius: f32,
    pub height_divisor: f32,
    pub speed: [f32; 2],
    pub top_fraction: f32,
}
impl RainData {
    fn read(defs: &Definitions) -> Result<Self, String> {
        let rain = Data(defs, "Rain");
        let profile = Data(defs, rain.text("soundProfile")?);
        let description = Data(defs, profile.symbol("description")?);
        let path = format!("audio/{}", profile.text("filename")?.to_ascii_lowercase());
        if !path.starts_with("audio/fx/environment/")
            || path.contains("..")
            || !path.ends_with(".wav")
            || description.flag("isLooping")? == 0
            || description.flag("is3D")? != 0
            || rain.flag("type")? != 0
        {
            return Err("unsupported rain profile".into());
        }
        Ok(Self {
            list: rain.text("materialList")?.to_ascii_lowercase(),
            path,
            volume: description.fraction("volume")?,
            size: [rain.positive("sizeX")?, rain.positive("sizeY")?],
            front_radius: rain.number("frontRadiusPer", 0.01, 1.)? as f32,
            height_divisor: rain.positive("divHeightVal")?,
            speed: [
                rain.positive("topBoxSpeed")?,
                rain.positive("frontBoxSpeed")?,
            ],
            top_fraction: rain.fraction("topBoxDrawPer")?,
        })
    }
}
impl Settings {
    pub fn water_effect(&self, sky: &crate::Sky) -> f32 {
        match sky
            .water_audio
            .as_ref()
            .and_then(|name| self.audio_rooms.get(&name.to_ascii_lowercase()))
        {
            Some(Acoustic::Water(level)) => *level,
            _ => 0.,
        }
    }

    pub(crate) fn indoor_effect(&self, name: &str) -> Option<[f32; 2]> {
        match self.audio_rooms.get(name)? {
            Acoustic::Stone(level) => Some([*level, 0.]),
            Acoustic::Hall(level) => Some([0., *level]),
            Acoustic::Water(_) => None,
        }
    }

    pub fn loadouts(&self) -> &[Loadout] {
        &self.loadouts
    }
    pub fn debris_mesh(&self) -> io::Result<(std::sync::Arc<crate::Mesh>, usize)> {
        self.debris
            .as_ref()
            .map(|d| (d.mesh.clone(), d.pieces.len()))
            .ok_or_else(|| invalid("missing debris definition"))
    }
    pub fn casing_mesh(&self) -> io::Result<std::sync::Arc<crate::Mesh>> {
        self.casing
            .as_ref()
            .map(|c| c.mesh.clone())
            .ok_or_else(|| invalid("missing casing definition"))
    }
    pub fn read(defs: &Definitions, inv: &Inventory) -> Result<Self, String> {
        let mut audio_rooms = BTreeMap::new();
        let mut base_loops = BTreeMap::new();
        for (name, blocks) in &defs.survey.blocks {
            if blocks.iter().any(|b| {
                b.file == "scripts/environmentals.cs"
                    && b.class.eq_ignore_ascii_case("AudioProfile")
            }) {
                let profile = Data(defs, name);
                let path = format!("audio/{}", profile.text("filename")?.to_ascii_lowercase());
                if path.starts_with("audio/fx/environment/base_")
                    && path.ends_with(".wav")
                    && !path.contains("..")
                {
                    let description = Data(defs, profile.symbol("description")?);
                    if description.flag("isLooping")? != 0 && description.flag("is3D")? == 0 {
                        base_loops.insert(name.clone(), (path, description.fraction("volume")?));
                    }
                }
            }
            if blocks
                .iter()
                .any(|b| b.class.eq_ignore_ascii_case("AudioEnvironment"))
            {
                let room = Data(defs, name);
                if room.flag("useRoom")? == 0 {
                    continue;
                }
                let preset = match room.symbol("room")?.to_ascii_uppercase().as_str() {
                    "UNDERWATER" => Acoustic::Water,
                    "STONEROOM" => Acoustic::Stone,
                    "AUDITORIUM" => Acoustic::Hall,
                    _ => continue,
                };
                audio_rooms.insert(name.clone(), preset(room.fraction("effectVolume")?));
            }
        }
        let a = Data(defs, "LightMaleHumanArmor");
        let armour = Armour::read(&a)?;
        let gravity = match defs.globals.get("$defaultgravity") {
            Some(Value::Number(v)) if (-1000. ..0.).contains(v) => -*v as f32,
            _ => return Err("missing or invalid $DefaultGravity".into()),
        };
        let disc = Data(defs, "DiscImage");
        let chain = Data(defs, "ChaingunImage");
        let mortar = Data(defs, "MortarImage");
        let heavy = Data(defs, "HeavyMaleHumanArmor");
        let grenade = Data(defs, "GrenadeLauncherImage");
        let capacity = |armour: &Data, image: &Data| -> Result<u32, String> {
            let ammo = armour.number(&format!("max[{}]", image.symbol("ammo")?), 0., 65535.)?;
            if ammo.fract() != 0. {
                return Err(format!("non-integral ammo for {}", image.1));
            }
            Ok(ammo as u32)
        };
        let gun = |image: &Data, weapon: Weapon| -> Result<Gun, String> {
            let projectile = Data(defs, image.symbol("projectile")?);
            let (dry, wet, life) = if weapon.ballistic() {
                let speed = projectile.positive("muzzleVelocity")?;
                (speed, speed, crate::combat::GRENADE_LIFE)
            } else {
                (
                    projectile.positive("dryVelocity")?,
                    projectile.positive("wetVelocity")?,
                    projectile.positive("lifetimeMS")? / 1000.,
                )
            };
            Ok(Gun {
                ammo: capacity(if weapon == Weapon::Mortar { &heavy } else { &a }, image)?,
                dry,
                wet,
                life,
                inherit: projectile.fraction("velInheritFactor")?,
            })
        };
        let d = Data(defs, disc.symbol("projectile")?);
        let m = Data(defs, mortar.symbol("projectile")?);
        let g = Data(defs, grenade.symbol("projectile")?);
        // Use the middle, normal-speed layer for our single billboard.
        let explosion = Data(defs, m.text("explosion")?);
        let underwater = Data(defs, m.text("underwaterExplosion")?);
        let wet_grenade = Data(defs, g.text("underwaterExplosion")?);
        let dust = Burst::read(&wet_grenade, 0, gravity, None)?;
        let smoke = Burst::read(&wet_grenade, 1, gravity, None)?;
        let sparks = Burst::read(&wet_grenade, 2, gravity, None)?;
        // No explicit bubble cutoff. Use the longest sibling emitter duration.
        let duration = dust.duration.max(smoke.duration).max(sparks.duration);
        let bubbles = Burst::read(&wet_grenade, 3, gravity, Some(duration))?;
        let submerged_grenade = Some(std::sync::Arc::new([dust, smoke, sparks, bubbles]));
        let wave = Data(defs, explosion.symbol("shockwave")?);
        let wet_wave = Data(defs, underwater.symbol("shockwave")?);
        let mortar_wave = [Wave::read(&wave, false)?, Wave::read(&wet_wave, true)?];
        for key in ["texture[0]", "texture[1]"] {
            if !wave.text(key)?.eq_ignore_ascii_case(wet_wave.text(key)?) {
                return Err("different underwater wave textures".into());
            }
        }
        let duration = |effect: &Data, expected: &str| -> Result<f32, String> {
            let layer = Data(defs, effect.symbol("subExplosion[1]")?);
            let name = layer.text("explosionShape")?.to_ascii_lowercase();
            if name != expected {
                return Err(format!("unsupported mortar animation {name}"));
            }
            let seconds = inv
                .asset(&format!("shapes/{name}"))
                .and_then(crate::shape::mortar_clip_duration)
                .map_err(|e| e.to_string())?;
            Ok(seconds / layer.number("playSpeed", 0.1, 10.)? as f32)
        };
        let mortar_blast_duration = [
            duration(&explosion, "mortar_explosion.dts")?,
            duration(&underwater, "disc_explosion.dts")?,
        ];
        let bullet = Data(defs, chain.symbol("projectile")?);
        let types = [
            d.number("radiusDamageType", 0., 65535.)?,
            bullet.number("directDamageType", 0., 65535.)?,
            g.number("radiusDamageType", 0., 65535.)?,
            m.number("radiusDamageType", 0., 65535.)?,
        ];
        let Some(Value::Number(explosion_id)) = defs.globals.get("$damagetype::explosion") else {
            return Err("missing explosion damage type".into());
        };
        let sensor_types = [types[0], types[1], types[2], types[3], *explosion_id];
        let profile = |name: &str, image: &Data| -> Result<crate::targets::Profile, String> {
            let data = Data(defs, name);
            let Value::Text(bounds) = defs.survey.field(name, "boundingBox")? else {
                return Err(format!("invalid {name}.boundingBox"));
            };
            let dims = bounds
                .split_whitespace()
                .map(str::parse::<f32>)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| format!("invalid {name}.boundingBox"))?;
            let [x, y, z] = dims[..] else {
                return Err(format!("expected three dimensions in {name}.boundingBox"));
            };
            if !dims.iter().all(|n| (0.1..=10.).contains(n)) {
                return Err(format!("invalid dimensions in {name}"));
            }
            let mut scale = [0.; 4];
            for (out, id) in scale.iter_mut().zip(types) {
                *out = data.number(&format!("damageScale[{id}]"), 0., 100.)? as f32;
            }
            Ok(crate::targets::Profile {
                ammo: capacity(&data, image)?,
                size: crate::collision::V(x, y, z),
                health: data.positive("maxDamage")?,
                explosion: data.number(&format!("damageScale[{explosion_id}]"), 0., 100.)? as f32,
                scale,
            })
        };
        let damage = std::sync::Arc::new(crate::targets::Damage::read(
            defs,
            [
                profile("LightMaleHumanArmor", &disc)?,
                profile("MediumMaleHumanArmor", &chain)?,
                profile("HeavyMaleHumanArmor", &grenade)?,
            ],
            bullet.positive("directDamage")?,
        )?);
        let mut sounds = Vec::new();
        let mut graph = |image: &Data, weapon| {
            crate::image_state::Graph::read(&defs.survey, image.1, |name, event| {
                let sound = StateSound::read(defs, name, event, weapon)?;
                inv.asset(&sound.path).map_err(|e| e.to_string())?;
                sounds.push(sound);
                // Four images with at most 32 states each. Zero means silence.
                Ok(sounds.len() as u32)
            })
        };
        let graphs = std::sync::Arc::new([
            graph(&disc, Weapon::Disc)?,
            graph(&chain, Weapon::Chain)?,
            graph(&grenade, Weapon::Grenade)?,
            graph(&mortar, Weapon::Mortar)?,
        ]);
        let callback = |image: &Data, weapon: Weapon, class: &str| {
            crate::fire::Binding::load(defs, image.1, graphs[weapon as usize].fire_slot, class)
        };
        let callbacks = std::sync::Arc::new([
            callback(&disc, Weapon::Disc, "LinearProjectile")?,
            callback(&chain, Weapon::Chain, "TracerProjectile")?,
            callback(&grenade, Weapon::Grenade, "GrenadeProjectile")?,
            callback(&mortar, Weapon::Mortar, "GrenadeProjectile")?,
        ]);
        let tuning = Tuning {
            armour,
            gravity,
            guns: [
                gun(&disc, Weapon::Disc)?,
                gun(&chain, Weapon::Chain)?,
                gun(&grenade, Weapon::Grenade)?,
                gun(&mortar, Weapon::Mortar)?,
            ],

            reflect: d.number("reflectOnWaterImpactAngle", 0., 90.)? as f32,
            bounce: [
                Bounce {
                    elasticity: g.fraction("grenadeElasticity")?,
                    friction: g.fraction("grenadeFriction")?,
                    arming: g.positive("armingDelayMS")? / 1000.,
                },
                Bounce {
                    elasticity: m.fraction("grenadeElasticity")?,
                    friction: m.fraction("grenadeFriction")?,
                    arming: m.positive("armingDelayMS")? / 1000.,
                },
            ],
            mortar: m.blast()?,
            mortar_depth: m.positive("depthTolerance")?,
            disc: d.blast()?,
            grenade: g.blast()?,
        };
        let assets = |name: &str| -> Result<[String; 12], String> {
            let Value::Text(dts) = defs.survey.field(name, "shapeFile")? else {
                return Err(format!("missing {name} shape"));
            };
            let mut constructors=defs.survey.blocks.values().flatten().filter(|b|b.class.eq_ignore_ascii_case("TSShapeConstructor") &&
                matches!(b.fields.get("baseshape"),Some(Value::Text(path)) if path.eq_ignore_ascii_case(dts)));
            let constructor = constructors
                .next()
                .ok_or_else(|| format!("missing constructor for {dts}"))?;
            if constructors.next().is_some() {
                return Err(format!("ambiguous constructor for {dts}"));
            }
            let sequence_path = |label: &str| {
                constructor
                    .fields
                    .iter()
                    .find_map(|(key, value)| {
                        let Value::Text(spec) = value else {
                            return None;
                        };
                        let (path, sequence) = spec.split_once(' ')?;
                        (key.starts_with("sequence") && sequence.eq_ignore_ascii_case(label))
                            .then(|| path.to_ascii_lowercase())
                    })
                    .ok_or_else(|| format!("missing {label} clip for {dts}"))
            };
            Ok([
                dts.to_ascii_lowercase(),
                sequence_path("root")?,
                sequence_path("run")?,
                sequence_path("side")?,
                sequence_path("back")?,
                sequence_path("look")?,
                sequence_path("ski")?,
                sequence_path("jump")?,
                sequence_path("standjump")?,
                sequence_path("jet")?,
                sequence_path("fall")?,
                sequence_path("land")?,
            ])
        };
        Ok(Self {
            tracer: Tracer {
                color: bullet.rgba("tracerColor")?,
                length: bullet.positive("tracerLength")?,
                width: bullet.positive("tracerWidth")?,
                min_pixels: bullet.number("tracerMinPixels", 0., 1024.)? as f32,
                cross_size: bullet.positive("crossSize")?,
                cross_cos: bullet.fraction("crossViewAng")?,
                render_cross: bullet.flag("renderCross")?,
                alpha: bullet.flag("tracerAlpha")?,
                viewport_height: 0.,
            },
            tracer_textures: [
                bullet.text("tracerTex[0]")?.to_ascii_lowercase(),
                bullet.text("tracerTex[1]")?.to_ascii_lowercase(),
            ],
            mortar_wave,
            wave_textures: [
                wave.text("texture[0]")?.to_ascii_lowercase(),
                wave.text("texture[1]")?.to_ascii_lowercase(),
            ],
            debris: Some(std::sync::Arc::new(ShapeDebris::read(
                inv,
                &Data(defs, "GeneratorLarge"),
            )?)),
            casing: Some(std::sync::Arc::new(Casing::read(
                inv,
                &chain,
                graphs[Weapon::Chain as usize].fire_slot,
            )?)),
            bullet_impact: Some(std::sync::Arc::new(BulletImpact::read(&bullet, gravity)?)),
            land_grenade: Some(std::sync::Arc::new(LandGrenade::read(
                &Data(defs, g.text("explosion")?),
                gravity,
            )?)),
            submerged_grenade,
            mortar_bursts: Some(std::sync::Arc::new([
                Burst::read(&explosion, 0, tuning.gravity, None)?,
                Burst::read(&explosion, 1, tuning.gravity, None)?,
                Burst::read(&underwater, 0, tuning.gravity, Some(mortar_wave[1].life))?,
                Burst::read(&underwater, 1, tuning.gravity, None)?,
            ])),
            player_water: Some(std::sync::Arc::new(PlayerWater::read(&a, gravity)?)),
            water_entry: Some(std::sync::Arc::new([
                WaterEntry::read(&d, gravity)?,
                WaterEntry::read(&bullet, gravity)?,
                WaterEntry::read(&g, gravity)?,
                WaterEntry::read(&m, gravity)?,
            ])),
            mortar_blast_duration,
            mortar_trail: Some(std::sync::Arc::new(Trail::read(&m, tuning.gravity)?)),
            trail: Some(std::sync::Arc::new(Trail::read(&g, tuning.gravity)?)),
            jets: Some(std::sync::Arc::new([
                jet::Jet::read(defs, "LightMaleHumanArmor")?,
                jet::Jet::read(defs, "MediumMaleHumanArmor")?,
                jet::Jet::read(defs, "HeavyMaleHumanArmor")?,
            ])),
            armour_assets: std::sync::Arc::new([
                assets("LightMaleHumanArmor")?,
                assets("MediumMaleHumanArmor")?,
                assets("HeavyMaleHumanArmor")?,
            ]),
            damage,
            tuning,
            repair: Some(Repair::read(defs)?),
            sensor_fx: None,
            sensor_packs: [
                Some(pack::SensorPack::read(
                    defs,
                    "MotionSensorDeployable",
                    inv,
                    sensor_types,
                )?),
                Some(pack::SensorPack::read(
                    defs,
                    "PulseSensorDeployable",
                    inv,
                    sensor_types,
                )?),
            ],
            jammer: Some(pack::Jammer::read(defs)?),
            cloak: Some(pack::Cloak::read(defs)?),
            shield: Some(std::sync::Arc::new(shield::Shield::read(
                defs,
                types,
                *explosion_id,
            )?)),
            toss: None,
            loadouts: Default::default(),
            field_orders: Default::default(),
            station: Some(crate::station::Config::read(
                defs,
                inv,
                Data(defs, "StationInventory").text("shapeFile")?,
                Data(defs, "StationInventory").flag("doesRepair")? != 0,
            )?),
            generator: Some(Generator::read(defs, types)?),
            alarm_modes: crate::interior::power::alarm_modes(defs)?,
            rain: Some(RainData::read(defs)?),
            audio_rooms,
            base_loops,
            ground: std::sync::Arc::new(ground::Ground::read(&a, inv)?),
            projectile_sounds: Some(std::sync::Arc::new(ProjectileSounds::read(
                [&d, &bullet, &g, &m],
                inv,
            )?)),
            sounds: std::sync::Arc::new(sounds),
            graphs,
            callbacks,
        })
    }
}

// Snapshot of the pre-interpreter simulation, only for portable tests.
#[cfg(test)]
pub(crate) fn baseline() -> Settings {
    Settings {
        trail: None,
        tracer: Default::default(),
        tracer_textures: Default::default(),
        mortar_wave: [Wave::default(); 2],
        wave_textures: Default::default(),
        debris: None,
        casing: None,
        bullet_impact: None,
        land_grenade: None,
        submerged_grenade: None,
        mortar_bursts: None,
        player_water: None,
        water_entry: None,
        mortar_blast_duration: [0.9, 1.2],
        mortar_trail: None,
        tuning: BASELINE,
        jets: None,
        armour_assets: Default::default(),
        damage: std::sync::Arc::new(crate::targets::Damage::fixture()),
        repair: None,
        sensor_fx: None,
        sensor_packs: [None, None],
        jammer: None,
        cloak: None,
        shield: None,
        toss: None,
        loadouts: Default::default(),
        field_orders: Default::default(),
        station: None,
        generator: None,
        alarm_modes: 1,
        rain: None,
        audio_rooms: Default::default(),
        base_loops: Default::default(),
        ground: Default::default(),
        projectile_sounds: None,
        sounds: Default::default(),
        graphs: std::sync::Arc::new(crate::image_state::fixtures()),
        callbacks: std::sync::Arc::new(std::array::from_fn(|_| crate::fire::fixture())),
    }
}
#[cfg(test)]
pub(crate) const BASELINE: Tuning = Tuning {
    gravity: 20.,
    armour: Armour {
        camera_distance: 3.,
        underwater: Underwater {
            density: 10.,
            drag: 0.275,
            forward: 11.,
            backward: 10.,
            side: 10.,
            jet: 39.315,
            vertical: 1.5,
            drain: 0.6,
        },
        mass: 90.,
        health: 0.66,
        capacity: 60.,
        recharge: 0.256,
        drain: 0.8,
        min_jet: 1.,
        forward: 15.,
        backward: 13.,
        side: 13.,
        run: 55.2,
        jump: 8.3,
        jet: 26.21,
        tilt: 0.8,
        jet_speed: 30.,
        run_angle: 70.,
        jump_angle: 80.,
        horiz_max: 68.,
        horiz_resist: 33.,
        horiz_factor: 0.35,
        up_max: 80.,
        up_resist: 25.,
        up_factor: 0.3,
        impact: 45.,
        damage_scale: 0.004,
    },
    guns: [
        Gun {
            ammo: 15,
            dry: 90.,
            wet: 50.,
            inherit: 0.5,
            life: 5.,
        },
        Gun {
            ammo: 100,
            dry: 425.,
            wet: 100.,
            inherit: 1.,
            life: 3.,
        },
        Gun {
            ammo: 10,
            dry: 47.,
            wet: 47.,
            inherit: 0.5,
            life: 10.,
        },
        Gun {
            ammo: 10,
            dry: 63.7,
            wet: 63.7,
            inherit: 0.5,
            life: 10.,
        },
    ],

    reflect: 15.,
    bounce: [
        Bounce {
            elasticity: 0.35,
            friction: 0.2,
            arming: 1.,
        },
        Bounce {
            elasticity: 0.15,
            friction: 0.4,
            arming: 2.,
        },
    ],
    mortar: Blast {
        radius: 20.,
        damage: 1.,
        kick: 2500.,
    },
    mortar_depth: 10.,
    disc: Blast {
        radius: 7.5,
        damage: 0.5,
        kick: 1750.,
    },
    grenade: Blast {
        radius: 15.,
        damage: 0.4,
        kick: 1500.,
    },
};

#[test]
#[ignore = "requires the local base game installer"]
fn original_settings_match_previous_gameplay() {
    let (_, settings) = Inventory::load_game(Path::new(crate::INSTALLER)).unwrap();
    assert_eq!(settings.tuning, BASELINE);
    let bank = settings.projectile_sounds.as_ref().unwrap();
    for (i, s) in bank.flight.iter().enumerate() {
        assert!(s.looping);
        assert_eq!(s.weapon as usize, i);
        assert_eq!((s.near, s.far), (5., 20.));
    }
    for (i, s) in bank.impacts.iter().enumerate() {
        assert!(!s.looping);
        assert_eq!(ProjectileSounds::impact_index(s.weapon, i >= 4), i);
        assert_eq!(s.path.ends_with("_uw.wav"), i >= 4);
        assert_eq!(
            (s.near, s.far),
            match s.weapon {
                Weapon::Chain => (5., 30.),
                Weapon::Mortar => (50., 250.),
                _ => (20., 150.),
            }
        );
    }
    assert!((settings.mortar_blast_duration[0] - 0.9).abs() < 1e-5);
    assert!((settings.mortar_blast_duration[1] - 1.2).abs() < 1e-5);
    assert_eq!(
        settings.graphs.each_ref().map(|g| g.cycle),
        [1.75, 0.15, 0.9, 2.8]
    );
}

#[derive(Clone, Debug)]
pub(crate) struct Generator {
    pub file: String,
    pub energy: f32,
    pub cost: f32,
    pub recharge: f32,
    pub disabled: f32,
    pub destroyed: f32,
    pub blast: Blast,
    pub sound: StateSound,
    pub hum: StateSound,
    pub shield: [f32; 4],
    pub hull: [f32; 4],
}
impl Generator {
    fn read(defs: &Definitions, types: [f64; 4]) -> Result<Self, String> {
        let data = Data(defs, "GeneratorLarge");
        if data.flag("isShielded")? != 1
            || !data.symbol("className")?.eq_ignore_ascii_case("generator")
        {
            return Err("unsupported generator profile".into());
        }
        let mut shield = [0.; 4];
        let mut hull = [0.; 4];
        for (i, id) in types.into_iter().enumerate() {
            shield[i] = data.positive(&format!("shieldDamageScale[{id}]"))?;
            hull[i] = data.number(&format!("damageScale[{id}]"), 0., 100.)? as f32;
        }
        let effect = Data(defs, data.symbol("explosion")?);
        if effect.text("explosionShape")? != "disc_explosion.dts" {
            return Err("unsupported generator explosion".into());
        }
        let destroyed = data.positive("destroyedLevel")?;
        if destroyed <= data.positive("disabledLevel")? || destroyed > data.positive("maxDamage")? {
            return Err("invalid generator damage levels".into());
        }
        let hum = StateSound::read(defs, data.symbol("humSound")?, 0, Weapon::Disc)?;
        if !hum.looping {
            return Err("expected looping generator hum".into());
        }
        Ok(Self {
            hum,
            destroyed,
            blast: Blast {
                radius: data.positive("expDmgRadius")?,
                damage: data.positive("expDamage")?,
                kick: data.positive("expImpulse")?,
            },
            sound: StateSound::read(defs, effect.symbol("soundProfile")?, 0, Weapon::Disc)?,
            file: data.text("shapeFile")?.to_ascii_lowercase(),
            energy: data.positive("maxEnergy")?,
            cost: data.positive("energyPerDamagePoint")?,
            recharge: data.positive("rechargeRate")?,
            disabled: data.positive("disabledLevel")?,
            shield,
            hull,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Repair {
    pub pack_file: String,
    pub file: String,
    pub textures: [String; 2],
    pub sounds: [String; 2],
    pub beam: [f32; 4],
    pub range: f32,
    pub object: f32,
    pub player: f32,
    pub cutoff: f32,
    pub activate: f32,
    pub drain: f32,
    pub scan: f32,
    pub release: f32,
}
impl Repair {
    fn read(defs: &Definitions) -> Result<Self, String> {
        let pack = Data(defs, "RepairPackImage");
        let gun = Data(defs, pack.symbol("gun")?);
        let beam = Data(defs, "DefaultRepairBeam");
        let state = |name: &str, field: &str| -> Result<f32, String> {
            let n = (0..32)
                .find(|i| {
                    gun.text(&format!("stateName[{i}]"))
                        .is_ok_and(|v| v.eq_ignore_ascii_case(name))
                })
                .ok_or_else(|| format!("missing repair state {name}"))?;
            gun.positive(&format!("state{field}[{n}]"))
        };
        let sound = |name: &str| -> Result<String, String> {
            let path = Data(defs, name).text("filename")?.to_ascii_lowercase();
            if !path.starts_with("fx/packs/") || path.contains("..") || !path.ends_with(".wav") {
                return Err("unsupported repair sound".into());
            }
            Ok(format!("audio/{path}"))
        };
        let segments = beam.number("numSegments", 1., 64.)? as f32;
        if segments.fract() != 0. {
            return Err("invalid repair segments".into());
        }
        Ok(Self {
            pack_file: favourites::pack_shape(defs, "RepairPack")?,
            file: gun.text("shapeFile")?.to_ascii_lowercase(),
            textures: [
                beam.text("textures[0]")?.to_ascii_lowercase(),
                beam.text("textures[1]")?.to_ascii_lowercase(),
            ],
            sounds: [
                sound(pack.symbol("stateSound[1]")?)?,
                sound(beam.symbol("sound")?)?,
            ],
            beam: [
                beam.positive("beamWidth")?,
                segments,
                beam.positive("texRepeat")?,
                beam.positive("blurFreq")?,
            ],
            range: beam.positive("beamRange")?,
            object: gun.positive("repairFactorObject")?,
            player: gun.positive("repairFactorPlayer")?,
            cutoff: gun.positive("cutOffEnergy")?,
            activate: state("Activate", "TimeoutValue")?,
            drain: state("Repair", "EnergyDrain")?,
            scan: state("Validate", "EnergyDrain")?,
            release: state("Deactivate", "TimeoutValue")?,
        })
    }
}
