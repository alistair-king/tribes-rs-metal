//! Convert script values once at startup. Invalid required fields stop loading.
mod ammo;
pub(crate) mod equipment;
pub mod force_field;
use crate::combat::WeaponTable;
pub use equipment::CounterFont;
fn read_gun(image: &Data, weapon: Weapon, ammo: u32) -> Result<Gun, String> {
    let defs = image.0;
    let projectile = Data(defs, image.symbol("projectile")?);
    let (dry, wet, life) = if weapon == Weapon::Missile {
        let speed = projectile.positive("muzzleVelocity")?;
        (speed, speed, projectile.positive("lifetimeMS")? / 1000.)
    } else if weapon.ballistic() {
        let speed = projectile.positive("muzzleVelocity")?;
        (speed, speed, crate::combat::GRENADE_LIFE)
    } else {
        (
            projectile.positive("dryVelocity")?,
            if weapon == Weapon::Plasma && projectile.number("wetVelocity", -1., 10000.)? == -1. {
                0.
            } else {
                projectile.positive("wetVelocity")?
            },
            projectile.positive("lifetimeMS")? / 1000.,
        )
    };
    let linear = !weapon.ballistic();
    Ok(Gun {
        bounce: if weapon.ballistic() || weapon == Weapon::Blaster {
            Some(Bounce {
                elasticity: projectile.fraction("grenadeElasticity")?,
                friction: projectile.fraction("grenadeFriction")?,
                arming: projectile.number("armingDelayMS", 0., 1e6)? as f32 / 1000.,
            })
        } else {
            None
        },
        explode_on_expiry: linear
            && defs
                .survey
                .optional_field(projectile.1, "explodeOnDeath")?
                .is_some()
            && projectile.flag("explodeOnDeath")? != 0,
        explode_on_water: linear && projectile.flag("explodeOnWaterImpact")? != 0,
        reflect_angle: if linear
            && projectile
                .0
                .survey
                .optional_field(projectile.1, "reflectOnWaterImpactAngle")?
                .is_some()
        {
            projectile.number("reflectOnWaterImpactAngle", 0., 90.)? as f32
        } else {
            0.
        },
        ammo,
        dry,
        wet,
        life,
        inherit: projectile.fraction("velInheritFactor")?,
    })
}
fn read_graph(
    inv: &Inventory,
    image: &Data,
    weapon: Weapon,
    sounds: &mut Vec<StateSound>,
) -> Result<crate::image_state::Graph, String> {
    let defs = image.0;
    let bind = |name: &str, event| {
        // The lance callback replaces channel zero with its hit or miss audio.
        // Avoid replaying the Fire state's dry clip on the next frame.
        if weapon == Weapon::Lance && event == crate::combat::FIRE {
            return Ok(0);
        }
        let sound = StateSound::read(defs, name, event, weapon)?;
        inv.asset(&sound.path).map_err(|e| e.to_string())?;
        sounds.push(sound);
        // Weapon images with at most 32 states each. Zero means silence.
        Ok(sounds.len() as u32)
    };
    if weapon == Weapon::Missile {
        crate::image_state::Graph::seeker(&defs.survey, image.1, bind)
    } else if matches!(weapon, Weapon::Elf | Weapon::Targeter) {
        crate::image_state::Graph::sustained(&defs.survey, image.1, bind)
    } else {
        crate::image_state::Graph::read(&defs.survey, image.1, bind)
    }
}
pub(crate) mod tr2;

fn target_tracer(marker: &Data) -> Result<Tracer, String> {
    let [r, g, b] =
        crate::interior::vector::<3>(marker.text("beamColor")?).map_err(|e| e.to_string())?;
    Ok(Tracer {
        color: [r, g, b, 1.],
        length: marker.positive("maxRifleRange")?,
        width: marker.positive("startBeamWidth")?,
        min_pixels: 1.,
        cross_size: marker.positive("pulseSpeed")?,
        cross_cos: marker.positive("pulseLength")?,
        ..Default::default()
    })
}

fn lance_tracer(shock: &Data) -> Result<Tracer, String> {
    Ok(Tracer {
        width: shock.positive("startWidth[0]")?,
        length: shock.positive("boltLength")?,
        color: [1.; 4],
        min_pixels: 1.,
        cross_size: shock.positive("boltSpeed[0]")?,
        cross_cos: shock.positive("texWrap[0]")?,
        ..Default::default()
    })
}

fn capacity(armour: &Data, image: &Data) -> Result<u32, String> {
    let Some(resource) = image.ammunition()? else {
        return Ok(0);
    };
    let ammo = armour.number(&format!("max[{resource}]"), 0., 65535.)?;
    if ammo.fract() != 0. {
        return Err(format!("non-integral ammo for {}", image.1));
    }
    Ok(ammo as u32)
}
fn damage_profile(
    defs: &Definitions,
    name: &str,
    image: &Data,
    gravity: f32,
    kinds: [f32; shield::LAVA + 1],
) -> Result<crate::targets::Profile, String> {
    use shield::{CRASH, EXPLOSION, GROUND, LAVA, MINE, SATCHEL, SHRIKE};
    let data = Data(defs, name);
    let mine_id = kinds[MINE];
    let satchel_id = kinds[SATCHEL];
    let explosion_id = kinds[EXPLOSION];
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
    let mut scale = [0.; shield::EXPLOSION];
    for (out, id) in scale.iter_mut().zip(kinds) {
        *out = data.number(&format!("damageScale[{id}]"), 0., 100.)? as f32;
    }
    let optional_scale = |id: f32| {
        let key = format!("damageScale[{id}]");
        defs.survey
            .optional_field(name, &key)?
            .map(|_| data.number(&key, 0., 100.).map(|n| n as f32))
            .transpose()
    };
    Ok(crate::targets::Profile {
        ammo: capacity(&data, image)?,
        mass: data.positive("mass")?,
        heat_up: data.positive("heatIncreasePerSec")?,
        heat_down: data.positive("heatDecayPerSec")?,
        movement: Some(Armour::read(&data)?),
        braking: data.positive("runForce")? / data.positive("mass")?,
        gravity,
        head: data.fraction("boxNormalHeadPercentage")?,
        torso: data.fraction("boxNormalTorsoPercentage")?,
        capacity: data.positive("maxEnergy")?,
        recharge: data.positive("rechargeRate")?,
        size: crate::collision::V(x, y, z),
        health: data.positive("maxDamage")?,
        satchel: data.number(&format!("damageScale[{satchel_id}]"), 0., 100.)? as f32,
        mine: data.number(&format!("damageScale[{mine_id}]"), 0., 100.)? as f32,
        ground: optional_scale(kinds[GROUND])?,
        crash: optional_scale(kinds[CRASH])?,
        lava: optional_scale(kinds[LAVA])?,
        shrike: optional_scale(kinds[SHRIKE])?,
        sentry: optional_scale(kinds[shield::SENTRY])?,
        aa: optional_scale(kinds[shield::AA])?,
        turret_plasma: optional_scale(kinds[shield::TURRET_PLASMA])?,
        turret_missile: optional_scale(kinds[shield::TURRET_MISSILE])?,
        turret_elf: optional_scale(kinds[shield::TURRET_ELF])?,
        landspike: optional_scale(kinds[shield::LANDSPIKE])?,
        spider: optional_scale(kinds[shield::SPIDER])?,
        explosion: data.number(&format!("damageScale[{explosion_id}]"), 0., 100.)? as f32,
        scale,
    })
}
impl Settings {
    pub fn counter_font(&self) -> Option<(CounterFont, &[u8])> {
        let font = &self.equipment.as_ref()?.font;
        Some((font.metrics, &font.png))
    }
}
pub(crate) mod field;
pub(crate) mod item_liquid;
pub(crate) mod pack;
pub(crate) mod pack_transfer;
pub(crate) mod pack_use;
pub(crate) mod purchase;
pub(crate) mod satchel;
pub(crate) mod sensor;
pub use pack::{Pack, SensorKind};
pub(crate) mod elf;
pub(crate) mod energy;
mod favourites;
pub(crate) mod ground;
pub(crate) mod jet;
pub(crate) mod shield;
pub(crate) mod turret;
#[derive(Debug)]
pub(crate) struct HandGrenade {
    pub standard: ThrownItem,
    pub concussion: ThrownItem,
    pub flash: ThrownItem,
    pub camera: ThrownItem,
    pub mine: ThrownItem,
    pub mine_scripts: MineScripts,
    pub camera_shape: String,
    pub camera_add: crate::script::runtime::Program,
    pub camera_recharge: f32,
    pub control: crate::combat::control::Scripts,
    pub camera_voice: u32,
    pub camera_destroy_voice: u32,
    pub camera_fx: sensor::Explosion,
    pub camera_hull: sensor::Hull,
    pub camera_destroy: crate::script::runtime::Program,
    pub sticky: crate::script::runtime::Program,
    pub check_camera: crate::script::runtime::Program,
    pub max_whiteout: f32,
    pub whiteout_decrement: f32,
    pub damage_flash_decrement: f32,
    pub flash_voice: u32,
    pub detonate_flash: crate::script::runtime::Program,
    pub bursts: [Burst; 7],
    pub offsets: [[f32; 2]; 2],
    pub shape: String,
    pub wave: Wave,
}
#[derive(Debug)]
pub(crate) struct ThrownItem {
    pub name: String,
    pub liquid: item_liquid::Rules,
    pub collision: crate::script::runtime::Program,
    pub use_item: crate::script::runtime::Program,
    pub detonate: Option<(crate::combat::radius::Projectile, Blast)>,
    pub mass: f32,
    pub friction: f32,
    pub elasticity: f32,
}
pub(crate) fn hand_use(
    defs: &Definitions,
    item: &str,
) -> Result<(crate::script::runtime::Program, f32), String> {
    let thrown = Data(defs, Data(defs, item).symbol("thrownItem")?);
    let program = crate::script::runtime::Program::datablock_with_objects(
        defs,
        1,
        item,
        "onUse",
        &[("Game", 4, "DefaultGame"), ("", 7, thrown.1)],
        &[],
    )?;
    Ok((program, thrown.positive("mass")?))
}
struct HandEffects {
    offsets: [[f32; 2]; 2],
    bursts: [Burst; 5],
}
impl HandEffects {
    fn read(thrown: &Data, gravity: f32, sound: &str) -> Result<Self, String> {
        let defs = thrown.0;
        let land = Data(defs, thrown.symbol("explosion")?);
        let wet = Data(defs, thrown.symbol("underwaterExplosion")?);
        let offsets = |fx: &Data| -> Result<[f32; 2], String> {
            if !fx.symbol("soundProfile")?.eq_ignore_ascii_case(sound) {
                return Err("unbound hand grenade sound".into());
            }
            let mut offsets = [0.; 2];
            for (i, offset) in offsets.iter_mut().enumerate() {
                let sub = Data(defs, fx.symbol(&format!("subExplosion[{i}]"))?);
                for key in ["emitter[0]", "emitter[1]"] {
                    if !sub.symbol(key)?.eq_ignore_ascii_case(fx.symbol(key)?) {
                        return Err("unbound sub-explosion emitter".into());
                    }
                }
                *offset = sub.positive("offset")?;
            }
            Ok(offsets)
        };
        let smoke = Burst::read(&wet, 0, gravity, None)?;
        let sparks = Burst::read(&wet, 1, gravity, None)?;
        let bubbles = Burst::read(&wet, 2, gravity, Some(smoke.duration.max(sparks.duration)))?;
        Ok(Self {
            offsets: [offsets(&land)?, offsets(&wet)?],
            bursts: [
                Burst::read(&land, 0, gravity, None)?,
                Burst::read(&land, 1, gravity, None)?,
                smoke,
                sparks,
                bubbles,
            ],
        })
    }
}
impl HandGrenade {
    fn read(
        defs: &Definitions,
        kind: f64,
        inv: &Inventory,
        types: [f64; shield::GROUND],
        gravity: f32,
        mortar_wave: &Data,
        sounds: &mut Vec<StateSound>,
    ) -> Result<Self, String> {
        let data = |item| {
            Data(defs, item)
                .symbol("thrownItem")
                .map(|name| Data(defs, name))
        };
        let thrown = data("Grenade")?;
        let concussion = data("ConcussionGrenade")?;
        let flash = data("FlashGrenade")?;
        let flash_fx = Data(defs, flash.symbol("explosion")?);
        if !flash_fx
            .text("explosionShape")?
            .eq_ignore_ascii_case("disc_explosion.dts")
            || flash_fx.flag("faceViewer")? == 0
        {
            return Err("unsupported whiteout shape".into());
        }
        sounds.push(StateSound::read(
            defs,
            flash_fx.symbol("soundProfile")?,
            0,
            Weapon::Grenade,
        )?);
        let whiteout_decrement = match defs.globals.get("$sb::wodec") {
            Some(Value::Number(v)) if *v > 0. && *v <= 1. => *v as f32,
            _ => return Err("invalid $SB::WODec".into()),
        };
        let damage_flash_decrement = match defs.globals.get("$sb::dfdec") {
            Some(Value::Number(v)) if *v > 0. && *v <= 1. => *v as f32,
            _ => return Err("invalid $SB::DFDec".into()),
        };
        let flash_voice = sounds.len() as u32;
        let mine = data("Mine")?;
        let mine_scripts = MineScripts::read(defs, &mine, sounds)?;
        let camera = data("CameraGrenade")?;
        let camera_shape = camera.text("shapeFile")?.to_ascii_lowercase();
        if camera.flag("sticky")? == 0
            || !Data(defs, "TurretDeployedCamera")
                .text("shapeFile")?
                .eq_ignore_ascii_case(&camera_shape)
        {
            return Err("unsupported camera configuration".into());
        }
        sounds.push(StateSound::read(
            defs,
            "CameraGrenadeAttachSound",
            0,
            Weapon::Grenade,
        )?);
        let camera_voice = sounds.len() as u32;
        let turret = Data(defs, "TurretDeployedCamera");
        let destroyed = turret.positive("destroyedLevel")?;
        if destroyed != turret.positive("disabledLevel")?
            || destroyed != turret.positive("maxDamage")?
            || turret.flag("renderWhenDestroyed")? != 0
        {
            return Err("unsupported camera damage profile".into());
        }
        let camera_fx = sensor::Explosion::from_data(inv, Data(defs, turret.symbol("explosion")?))?;
        sounds.push(camera_fx.sound.clone());
        let rules = |item, d: &Data| -> Result<ThrownItem, String> {
            let sticky = d.1 == camera.1;
            if !sticky
                && d.1 != mine.1
                && (d.number("radiusDamageType", 0., 65535.)? != kind
                    || d.text("shapeFile")? != thrown.text("shapeFile")?)
            {
                return Err("unsupported grenade type or model".into());
            }
            let (use_item, mass) = hand_use(defs, item)?;
            Ok(ThrownItem {
                name: d.1.to_ascii_lowercase(),
                liquid: item_liquid::Rules::read(d, inv)?,
                collision: crate::script::runtime::Program::datablock(defs, 7, d.1, "onCollision")?,
                use_item,
                mass,
                friction: d.fraction("friction")?,
                elasticity: d.fraction("elasticity")?,
                detonate: if sticky || d.1 == flash.1 || d.1 == mine.1 {
                    None
                } else {
                    Some((
                        crate::combat::radius::Projectile::hand(defs, d.1, kind as f32)?,
                        Blast {
                            radius: d.positive("damageRadius")?,
                            damage: if defs.survey.optional_field(d.1, "indirectDamage")?.is_some()
                            {
                                d.number("indirectDamage", 0., 1e6)? as f32
                            } else {
                                0.
                            },
                            kick: d.positive("kickBackStrength")?,
                        },
                    ))
                },
            })
        };
        let fx = Data(defs, concussion.symbol("explosion")?);
        let wave = Data(defs, fx.symbol("shockwave")?);
        for key in ["texture[0]", "texture[1]"] {
            if !wave.text(key)?.eq_ignore_ascii_case(mortar_wave.text(key)?) {
                return Err("unmapped concussion wave texture".into());
            }
        }
        let sound = Data(defs, fx.symbol("soundProfile")?);
        let launcher = Data(defs, "GrenadeExplosionSound");
        if !sound
            .text("filename")?
            .eq_ignore_ascii_case(launcher.text("filename")?)
            || !sound
                .symbol("description")?
                .eq_ignore_ascii_case(launcher.symbol("description")?)
        {
            return Err("unmapped concussion audio profile".into());
        }
        let HandEffects {
            offsets,
            bursts: [dry_smoke, dry_sparks, smoke, sparks, bubbles],
        } = HandEffects::read(&thrown, gravity, "GrenadeExplosionSound")?;
        Ok(Self {
            standard: rules("Grenade", &thrown)?,
            concussion: rules("ConcussionGrenade", &concussion)?,
            flash: rules("FlashGrenade", &flash)?,
            max_whiteout: flash.positive("maxWhiteout")?,
            whiteout_decrement,
            damage_flash_decrement,
            flash_voice,
            camera: rules("CameraGrenade", &camera)?,
            mine: rules("Mine", &mine)?,
            mine_scripts,
            camera_shape,
            camera_add: crate::script::runtime::Program::load(defs, "TurretDeployedCamera::onAdd")?,
            camera_recharge: Data(defs, "TurretDeployedCamera").positive("rechargeRate")?,
            control: {
                let turret = Data(defs, "TurretDeployedCamera");
                let barrel = Data(defs, "DeployableCameraBarrel");
                crate::combat::control::Scripts::read(
                    defs,
                    turret.flag("canControl")? != 0,
                    turret.number("cameraDefaultFov", 1., 179.)? as f32,
                    [
                        barrel.positive("degPerSecPhi")?,
                        barrel.positive("degPerSecTheta")?,
                    ],
                    [
                        turret.number("thetaMin", 0., 180.)? as f32,
                        turret.number("thetaMax", 0., 180.)? as f32,
                    ],
                )?
            },
            camera_voice,
            camera_destroy_voice: sounds.len() as u32,
            camera_fx,
            camera_hull: sensor::Hull::from_shape(turret, inv, types, destroyed, 0)?,
            camera_destroy: crate::combat::camera::destruction(defs)?,
            sticky: crate::script::runtime::Program::load(
                defs,
                "CameraGrenadeThrown::onStickyCollision",
            )?,
            check_camera: crate::script::runtime::Program::load(
                defs,
                "CameraGrenadeThrown::checkCameraDeploy",
            )?,
            detonate_flash: crate::script::runtime::Program::load(defs, "detonateFlashGrenade")?,
            wave: Wave::read(&wave, false)?,
            offsets,
            bursts: [
                dry_smoke,
                dry_sparks,
                smoke,
                sparks,
                bubbles,
                Burst::read(&fx, 0, gravity, None)?,
                Burst::read(&fx, 1, gravity, None)?,
            ],
            shape: thrown.text("shapeFile")?.to_ascii_lowercase(),
        })
    }
}
#[derive(Debug)]
pub(crate) struct Flare {
    pub toss: StateSound,
    pub burn: StateSound,
    pub use_item: crate::script::runtime::Program,
    pub capacity: [u8; 3],
    pub speed: f32,
    pub inherit: f32,
    pub gravity: f32,
    pub drag: f32,
    pub elasticity: f32,
    pub friction: f32,
    pub trail: Trail,
}
impl Flare {
    fn read(missile: &Data, gravity: f32) -> Result<Self, String> {
        let defs = missile.0;
        let p = Data(defs, "FlareGrenadeProj");
        let count = |name| {
            Data(defs, name)
                .number("max[FlareGrenade]", 0., 255.)
                .map(|n| n as u8)
        };
        let toss = StateSound::read(defs, "GrenadeThrowSound", 0, Weapon::Grenade)?;
        let burn = StateSound::read(defs, p.symbol("sound")?, 0, Weapon::Grenade)?;
        if toss.looping || !burn.looping {
            return Err("invalid flare sound loop flags".into());
        }
        Ok(Self {
            toss,
            burn,
            use_item: crate::script::runtime::Program::bound_callback(
                defs,
                1,
                "FlareGrenade",
                "FlareGrenade::onUse",
                &[("Game", 4, "DefaultGame")],
            )?,
            capacity: [
                count("LightMaleHumanArmor")?,
                count("MediumMaleHumanArmor")?,
                count("HeavyMaleHumanArmor")?,
            ],
            speed: p.positive("muzzleVelocity")?,
            inherit: p.fraction("velInheritFactor")?,
            gravity: gravity * p.positive("gravityMod")?,
            drag: p.fraction("drag")?,
            elasticity: p.fraction("grenadeElasticity")?,
            friction: p.fraction("grenadeFriction")?,
            trail: Trail::read(&p, gravity)?,
        })
    }
}
#[derive(Debug)]
pub struct ClientTone {
    pub path: String,
    pub volume: f32,
    pub looping: bool,
    pub(crate) name: &'static str,
}
impl ClientTone {
    fn read(defs: &Definitions, name: &'static str) -> Result<Self, String> {
        let profile = Data(defs, name);
        let description = Data(defs, profile.text("description")?);
        let path = format!("audio/{}", profile.text("filename")?.to_ascii_lowercase());
        if !path.starts_with("audio/fx/")
            || path.contains("..")
            || !path.ends_with(".wav")
            || description.flag("is3D")? != 0
        {
            return Err(format!("invalid client tone {name}"));
        }
        Ok(Self {
            path,
            name,
            volume: description.fraction("volume")?,
            looping: description.flag("isLooping")? != 0,
        })
    }
}
impl Settings {
    pub fn concussion_wave(&self) -> Wave {
        self.grenade
            .as_ref()
            .map_or(Wave::default(), |cfg| cfg.wave)
    }
    pub fn client_tones(&self) -> &[ClientTone] {
        self.seeker.as_ref().map_or(&[], |r| &r.tones)
    }
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct TerrainAvoidance {
    pub turn: f32,
    pub scan: f32,
    pub clearance: f32,
    pub radius: f32,
}
impl TerrainAvoidance {
    fn read(p: &Data) -> Result<Self, String> {
        // Stock register validation bounds, in degrees/s and world units.
        Ok(Self {
            turn: (p.number("terrainAvoidanceSpeed", 0., 2000.)? as f32).to_radians(),
            scan: p.number("terrainScanAhead", 0., 200.)? as f32,
            clearance: p.number("terrainHeightFail", 0., f32::MAX as f64)? as f32,
            radius: p.number("terrainAvoidanceRadius", 0., f32::MAX as f64)? as f32,
        })
    }
}
#[derive(Debug)]
pub(crate) struct Seeker {
    pub flight: Flight,
    pub tones: [ClientTone; 4],
    pub callbacks: [crate::script::runtime::Program; 4],
    pub flare: Flare,
    pub trails: [Trail; 3],
    pub models: [String; 2],
    pub shape: String,
    pub wet: crate::fire::Binding,
    pub wet_slot: usize,
    pub blast: Blast,
    pub near: f32,
    pub far: f32,
    pub cosine: f32,
    pub heat: f32,
    pub time: f32,
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct Flight {
    pub terrain: TerrainAvoidance,
    pub range: f32,
    pub cosine: f32,
    pub speed: f32,
    pub acceleration: f32,
    pub turn: f32,
    pub fuse: f32,
    pub delay: f32,
}
impl Flight {
    fn read(p: &Data) -> Result<Self, String> {
        Ok(Self {
            terrain: TerrainAvoidance::read(p)?,
            speed: if p.0.survey.optional_field(p.1, "maxVelocity")?.is_some() {
                p.positive("maxVelocity")?
            } else {
                p.positive("muzzleVelocity")?
            },
            acceleration: if p.0.survey.optional_field(p.1, "acceleration")?.is_some() {
                p.positive("acceleration")?
            } else {
                0.
            },
            turn: p.positive("turningSpeed")?.to_radians(),
            fuse: p.positive("proximityRadius")?,
            delay: if p.flag("useFlechette")? != 0 {
                p.positive("flechetteDelayMs")? / 1000.
            } else {
                0.
            },
            range: p.number("flareDistance", 0., f32::MAX as f64)? as f32,
            cosine: (p.number("flareAngle", 0., 180.)? as f32)
                .to_radians()
                .cos(),
        })
    }
}
impl Seeker {
    pub(crate) fn meets_heat(&self, heat: f32) -> bool {
        heat >= self.heat
    }

    fn read(
        image: &Data,
        p: &Data,
        g: &crate::image_state::Graph,
        gravity: f32,
    ) -> Result<Self, String> {
        let fire = g.fire_slot()?;
        let mut extra = g.scripts().filter(|s| *s != fire);
        let wet_slot = extra.next().ok_or("missing seeker alternate fire")?;
        if extra.next().is_some() || image.flag("isSeeker")? == 0 {
            return Err("invalid seeker image".into());
        }
        Ok(Self {
            tones: [
                ClientTone::read(p.0, "sSearchingTone")?,
                ClientTone::read(p.0, "sLockedTone")?,
                ClientTone::read(p.0, "sMissileLockWarningTone")?,
                ClientTone::read(p.0, "sMissileHomingWarningTone")?,
            ],
            callbacks: [
                crate::script::runtime::Program::load(p.0, "GameConnection::onTrackingTarget")?,
                crate::script::runtime::Program::load(p.0, "GameConnection::onTargetLocked")?,
                crate::script::runtime::Program::load(p.0, "GameConnection::onLockWarning")?,
                crate::script::runtime::Program::load(p.0, "GameConnection::onHomeWarning")?,
            ],
            flight: Flight::read(p)?,
            flare: Flare::read(p, gravity)?,
            trails: [
                Trail::read(p, gravity)?,
                Trail::emitter(
                    &Data(p.0, p.symbol("delayEmitter")?),
                    gravity,
                    String::new(),
                )?,
                Trail::emitter(&Data(p.0, p.symbol("puffEmitter")?), gravity, String::new())?,
            ],
            models: [
                p.text("casingShapeName")?.to_ascii_lowercase(),
                p.text("projectileShapeName")?.to_ascii_lowercase(),
            ],
            shape: image.text("shapeFile")?.to_ascii_lowercase(),
            wet: crate::fire::Binding::load(image.0, image.1, wet_slot, "SeekerProjectile")?,
            wet_slot,
            blast: p.blast()?,
            near: image.positive("minTargetingDistance")?,
            far: image.positive("seekRadius")?,
            cosine: image.positive("maxSeekAngle")?.to_radians().cos(),
            heat: image.fraction("minSeekHeat")?,
            time: image.positive("seekTime")?,
        })
    }
}
pub(crate) mod mission;
pub(crate) mod static_damage;
pub(crate) mod vehicle;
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
    pub(crate) guns: WeaponTable<Gun>,
    pub(crate) gravity: f32,

    pub(crate) disc: Blast,
    pub(crate) grenade: Blast,
    pub(crate) mortar: Blast,
    pub(crate) plasma: Blast,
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
    pub repair_rate: f32,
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
#[derive(Debug, Default, Clone)]
pub(crate) struct ArmourAssets {
    pub motion: [String; 12],
    pub deaths: std::collections::BTreeMap<String, String>,
}
pub(crate) fn armour_assets(defs: &Definitions, name: &str) -> Result<ArmourAssets, String> {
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
    let deaths = constructor
        .fields
        .iter()
        .filter_map(|(key, v)| {
            let Value::Text(spec) = v else { return None };
            let (file, label) = spec.split_once(' ')?;
            let label = label.trim().to_ascii_lowercase();
            (key.starts_with("sequence") && label.starts_with("death"))
                .then(|| (label, file.to_ascii_lowercase()))
        })
        .collect();
    Ok(ArmourAssets {
        deaths,
        motion: [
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
        ],
    })
}
impl Armour {
    pub(crate) fn from_script(defs: &Definitions, name: &str) -> Result<Self, String> {
        Self::read(&Data(defs, name))
    }

    fn read(a: &Data) -> Result<Self, String> {
        let mass = a.number("mass", 1., 10000.)?;
        let acceleration = |key| Ok::<_, String>((a.number(key, 0., 1e6)? / mass) as f32);
        Ok(Armour {
            repair_rate: a.number("repairRate", 0., 100.)? as f32,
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

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Gun {
    pub bounce: Option<Bounce>,
    pub explode_on_expiry: bool,
    pub explode_on_water: bool,
    pub reflect_angle: f32,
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
    fn vehicle(
        inv: &Inventory,
        defs: &Definitions,
        name: &str,
        sounds: &mut Vec<Self>,
    ) -> Result<u32, String> {
        let sound = Self::read(defs, name, 0, Weapon::Disc)?;
        inv.asset(&sound.path).map_err(|e| e.to_string())?;
        sounds.push(sound);
        Ok(sounds.len() as u32)
    }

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
        let path = format!("audio/{}", profile.text("filename")?.to_ascii_lowercase());
        if (!path.starts_with("audio/fx/weapons/")
            && !path.starts_with("audio/fx/misc/")
            && !path.starts_with("audio/fx/explosions/")
            && !path.starts_with("audio/fx/packs/")
            && !path.starts_with("audio/fx/vehicles/mpb_")
            && !path.starts_with("audio/fx/vehicles/shrike_")
            && !path.starts_with("audio/fx/vehicles/crash_")
            && !path.starts_with("audio/fx/powered/"))
            || !path.ends_with(".wav")
            || path.contains("..")
        {
            return Err(format!("unsupported spatial sound {path}"));
        }
        Self::from_description(defs, profile.reference("description")?, path, event, weapon)
    }
    pub(crate) fn from_description(
        defs: &Definitions,
        name: &str,
        path: String,
        event: u32,
        weapon: Weapon,
    ) -> Result<Self, String> {
        let description = Data(defs, name);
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
    pub flight: [StateSound; 7],
    pub impacts: [StateSound; 11],
}

impl ProjectileSounds {
    fn read(projectiles: [&Data; 8], inv: &Inventory) -> Result<Self, String> {
        use Weapon::*;
        let bind = |weapon: Weapon, field: Option<&str>| {
            let p = projectiles[if weapon == Missile {
                7
            } else {
                weapon as usize
            }];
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
                bind(Plasma, None)?,
                bind(Blaster, None)?,
                bind(Missile, None)?,
            ],
            impacts: [
                dry(Disc)?,
                dry(Chain)?,
                dry(Grenade)?,
                dry(Mortar)?,
                wet(Disc)?,
                wet(Grenade)?,
                wet(Mortar)?,
                dry(Plasma)?,
                dry(Blaster)?,
                dry(Rifle)?,
                dry(Missile)?,
            ],
        })
    }

    pub fn impact_index(weapon: Weapon, wet: bool) -> usize {
        match (weapon, wet) {
            (Weapon::Disc, true) => 4,
            (Weapon::Grenade, true) => 5,
            (Weapon::Mortar, true) => 6,
            (Weapon::Plasma, _) => 7,
            (Weapon::Blaster, _) => 8,
            (Weapon::Rifle, _) => 9,
            (Weapon::Missile, _) => 10,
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
    pub(crate) beacon: Option<(String, sensor::Hull)>,
    pub(crate) sensor_fx: Option<sensor::Explosion>,
    pub(crate) sensor_packs: [Option<pack::SensorPack>; 2],
    pub(crate) jammer: Option<pack::Jammer>,
    pub(crate) cloak: Option<pack::Cloak>,
    pub(crate) energy_pack: Option<std::sync::Arc<energy::Scripts>>,
    pub(crate) shield: Option<std::sync::Arc<shield::Shield>>,
    pub(crate) grenade: Option<std::sync::Arc<HandGrenade>>,
    pub(crate) satchel: Option<std::sync::Arc<satchel::Scripts>>,
    pub(crate) hand_key: Option<std::sync::Arc<crate::combat::hand::Scripts>>,
    pub(crate) pack_use: Option<std::sync::Arc<pack_use::Scripts>>,
    pub(crate) toss: Option<pack::Toss>,
    pub(crate) loadouts: std::sync::Arc<Vec<Loadout>>,
    pub(crate) equipment: Option<std::sync::Arc<equipment::Scripts>>,
    pub(crate) purchases: Option<std::sync::Arc<purchase::Purchases>>,
    pub(crate) field_orders: std::sync::Arc<[Vec<Loadout>; 3]>,
    pub(crate) station: Option<crate::station::Config>,
    pub(crate) generator: Option<Generator>,
    pub(crate) repair: Option<Repair>,
    pub(crate) plasma_shape: String,
    pub(crate) blaster_shape: String,
    pub(crate) rifle_shape: String,
    pub(crate) elf_shape: String,
    pub(crate) elf: Option<std::sync::Arc<elf::Rules>>,
    pub elf_tracer: Tracer,
    pub lance_tracer: Tracer,
    pub target_tracer: Tracer,
    pub(crate) flare_voice: u32,
    pub(crate) mission: Option<std::sync::Arc<mission::Start>>,
    pub(crate) vehicles: std::sync::Arc<BTreeMap<String, VehicleModel>>,
    pub(crate) vehicle_liquid:
        Option<std::sync::Arc<crate::combat::liquid::vehicle::VehicleScripts>>,
    pub(crate) seeker: Option<std::sync::Arc<Seeker>>,
    pub(crate) target_shape: String,
    pub(crate) target_end: Option<std::sync::Arc<crate::fire::Deconstruct>>,
    pub(crate) target_beacon: bool,
    pub(crate) lance_shape: String,
    pub(crate) lance_duration: f32,
    pub(crate) lance_sounds: [u32; 2],
    pub(crate) rifle: Option<std::sync::Arc<crate::combat::rifle::Rules>>,
    pub rifle_tracer: Tracer,
    pub alarm_modes: u32,
    pub(crate) precipitation: BTreeMap<String, RainData>,
    audio_rooms: BTreeMap<String, Acoustic>,
    pub(crate) base_loops: BTreeMap<String, (String, f32)>,
    pub(crate) ground: std::sync::Arc<ground::Ground>,
    pub(crate) projectile_sounds: Option<std::sync::Arc<ProjectileSounds>>,
    pub sounds: std::sync::Arc<Vec<StateSound>>,
    pub tracer: Tracer,
    pub shrike_tracer: Tracer,
    pub sentry_flare: Tracer,
    pub(crate) turret_deploy: Option<StateSound>,
    pub(crate) turret_files: [String; 4],
    pub(crate) turret_packs: [String; 2],
    pub(crate) fixture_hulls: BTreeMap<String, turret::Base>,
    pub turret_wave: Wave,
    pub(crate) turret_images: Vec<std::sync::Arc<turret::Barrel>>,
    pub aa_tracer: Tracer,
    pub landspike_tracer: Tracer,
    pub spider_flare: Tracer,
    pub turret_plasma: Tracer,
    pub(crate) shrike: Bolt,
    pub(crate) shrike_burst: Option<std::sync::Arc<Burst>>,
    pub bolt_tracer: Tracer,
    tracer_textures: [String; 19],
    pub mortar_wave: [Wave; 2],
    pub(crate) wave_textures: [String; 2],
    pub(crate) debris: Option<std::sync::Arc<ShapeDebris>>,
    pub(crate) casing: Option<std::sync::Arc<Casing>>,
    pub(crate) bullet_impact: Option<std::sync::Arc<BulletImpact>>,
    pub(crate) land_grenade: Option<std::sync::Arc<LandGrenade>>,
    pub(crate) submerged_grenade: Option<std::sync::Arc<[Burst; 4]>>,
    pub(crate) mortar_bursts: Option<std::sync::Arc<[Burst; 4]>>,
    pub(crate) player_water: Option<std::sync::Arc<PlayerWater>>,
    pub(crate) water_entry: Option<std::sync::Arc<[WaterEntry; 7]>>,
    pub(crate) mortar_blast_duration: [f32; 2],
    pub(crate) mortar_trail: Option<std::sync::Arc<Trail>>,
    pub(crate) trail: Option<std::sync::Arc<Trail>>,
    pub(crate) armour_assets: std::sync::Arc<[ArmourAssets; 3]>,
    pub(crate) damage: std::sync::Arc<crate::targets::Damage>,
    pub(crate) tuning: Tuning,
    pub(crate) graphs: std::sync::Arc<WeaponTable<crate::image_state::Graph>>,
    pub(crate) callbacks: std::sync::Arc<WeaponTable<crate::fire::Binding>>,
}
impl Inventory {
    pub fn load_game(path: &Path) -> io::Result<(Self, Settings)> {
        Self::game_assets(path, false)
    }
    pub fn load_replay_game(path: &Path) -> io::Result<(Self, Settings)> {
        Self::game_assets(path, true)
    }
    fn game_assets(path: &Path, radio: bool) -> io::Result<(Self, Settings)> {
        let (inv, files) = Self::script_files(path, radio)?;
        let settings = Settings::from_scripts(&inv, &files).map_err(|e| invalid(&e))?;
        Ok((inv, settings))
    }
    pub(crate) fn script_files(
        path: &Path,
        radio: bool,
    ) -> io::Result<(Self, BTreeMap<String, Vec<u8>>)> {
        let mut files = BTreeMap::new();
        let mut duplicate = None;
        let inv = Self::scan_with_radio(path, radio, &mut |name, bytes| {
            if (name == "scripts/hud.cs"
                || name == "scripts/chatmenuhud.cs"
                || name == "scripts/client.cs"
                || Definitions::selected(name)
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
        Ok((inv, files))
    }
}
impl Settings {
    pub(crate) fn from_scripts(
        inv: &Inventory,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, String> {
        let mut defs = Definitions::load(files)?;
        let mut settings = Settings::read(&defs, inv)?;
        settings.sensor_fx = Some(sensor::Explosion::read(inv, files)?);
        for path in ["scripts/inventory.cs", "scripts/hud.cs"] {
            let source = files
                .get(path)
                .ok_or_else(|| format!("missing {path}"))?
                .iter()
                .copied()
                .map(char::from)
                .collect::<String>();
            if path == "scripts/inventory.cs" {
                // Replace the early station and vehicle dependency with the full file.
                defs.functions.remove("shapebase::selectweaponslot");
            }
            defs.callbacks(&source)?;
            if path == "scripts/hud.cs" {
                defs.hud_table(&source, "Backpack", "__backpackHudGlobals")?;
                defs.hud_table(&source, "Inventory", "__inventoryHudGlobals")?;
            }
        }
        let weapons = files
            .get("scripts/weapons.cs")
            .ok_or("missing weapons.cs")?
            .iter()
            .copied()
            .map(char::from)
            .collect::<String>();
        defs.hud_table(&weapons, "Weapons", "__weaponHudGlobals")?;
        let client = files
            .get("scripts/client.cs")
            .ok_or("missing client.cs")?
            .iter()
            .copied()
            .map(char::from)
            .collect::<String>();
        defs.selected_callbacks(&client, &["clientCmdToggleDashHud"])?;
        settings.satchel = Some(
            satchel::Scripts::read(&defs, inv, std::sync::Arc::make_mut(&mut settings.sounds))?
                .into(),
        );
        settings.pack_use = Some(pack_use::Scripts::read(&defs)?.into());
        settings.toss = Some(pack::Toss::read(&defs, inv)?);
        settings.equipment = Some(
            equipment::Scripts::read(&defs, inv, &Definitions::messages(files)?, &settings.graphs)?
                .into(),
        );
        let (mut kits, orders) = favourites::read(&defs, files, &settings.tuning)?;
        let purchases = purchase::Purchases::read(&mut defs, files, orders, &kits)?;
        settings.hand_key = Some(crate::combat::hand::Scripts::read(&defs)?.into());
        let mut field = favourites::field_orders(&defs, &kits)?;
        purchases.preview(&mut kits, &mut field)?;
        settings.loadouts = kits.into();
        settings.field_orders = field.into();
        settings.purchases = Some(std::sync::Arc::new(purchases));
        Ok(settings)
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

#[derive(Debug)]
pub(crate) struct VehicleModel {
    pub smoke: Burst,
    pub duration: f32,
    pub voice: u32,
    pub file: String,
    pub class: crate::combat::vehicle::Class,
    pub rules: std::sync::Arc<static_damage::Rules>,
    pub lifecycle: vehicle::Lifecycle,
    pub destruction: crate::combat::radius::vehicle::Scripts,
    pub center: crate::collision::V,
    pub half: crate::collision::V,
}
impl VehicleModel {
    fn read_all(
        defs: &Definitions,
        inv: &Inventory,
        kinds: &[f64],
        gravity: f32,
        sounds: &mut Vec<StateSound>,
    ) -> Result<BTreeMap<String, Self>, String> {
        use crate::combat::vehicle::Class;
        let mut profiles = BTreeMap::new();
        let mut out = BTreeMap::new();
        for (name, blocks) in &defs.survey.blocks {
            let [block] = blocks.as_slice() else { continue };
            let class = match block.class.to_ascii_lowercase().as_str() {
                "flyingvehicledata" => Class::Flying,
                "hovervehicledata" => Class::Hover,
                "wheeledvehicledata" => Class::Wheeled,
                _ => continue,
            };
            let fx = Data(defs, Data(defs, name).symbol("explosion")?);
            let shape = fx.text("explosionShape")?.to_ascii_lowercase();
            if shape != "disc_explosion.dts" || fx.flag("faceViewer")? == 0 {
                return Err(format!("unsupported vehicle explosion {shape}"));
            }
            let duration = inv
                .asset(&format!("shapes/{shape}"))
                .and_then(crate::shape::explosion_clip_duration)
                .map_err(|e| e.to_string())?
                / fx.number("playSpeed", 0.1, 10.)? as f32;
            let smoke = Burst::read(&fx, 0, gravity, None)?;
            let profile = fx.symbol("soundProfile")?;
            let voice = if let Some(slot) = profiles.get(profile) {
                *slot
            } else {
                let audio = StateSound::read(defs, profile, 0, Weapon::Disc)?;
                inv.asset(&audio.path).map_err(|e| e.to_string())?;
                sounds.push(audio);
                let slot = sounds.len() as u32;
                profiles.insert(profile, slot);
                slot
            };
            let file = Data(defs, name).text("shapeFile")?.to_ascii_lowercase();
            let (center, half) = sensor::bounds(
                inv.asset(&format!("shapes/{file}"))
                    .map_err(|e| e.to_string())?,
            )?;
            out.insert(
                name.clone(),
                Self {
                    file,
                    duration,
                    smoke,
                    voice,
                    rules: static_damage::Rules::read(
                        &Data(defs, name),
                        kinds,
                        kinds[shield::EXPLOSION] as f32,
                    )?,
                    lifecycle: vehicle::Lifecycle::read(Data(defs, name), inv, sounds)?,
                    destruction: crate::combat::radius::vehicle::Scripts::read(
                        defs,
                        name,
                        [
                            Data(defs, name).number("numMountPoints", 0., 64.)? as f32,
                            Data(defs, name).positive("explosionRadius")?,
                            Data(defs, name).positive("explosionDamage")?,
                        ],
                    )?,
                    class,
                    center,
                    half,
                },
            );
        }
        Ok(out)
    }
}
struct Data<'a>(&'a Definitions, &'a str);
pub(crate) fn image_energy(defs: &Definitions, image: &str) -> Result<Option<(f32, f32)>, String> {
    let data = Data(defs, image);
    if defs.survey.optional_field(image, "usesEnergy")?.is_none() || data.flag("usesEnergy")? == 0 {
        return Ok(None);
    }
    Ok(Some((
        data.number("minEnergy", 0., 1e6)? as f32,
        if defs.survey.optional_field(image, "fireEnergy")?.is_some() {
            data.number("fireEnergy", 0., 1e6)? as f32
        } else {
            0.
        },
    )))
}
impl<'a> Data<'a> {
    fn ammunition(&self) -> Result<Option<&'a str>, String> {
        if image_energy(self.0, self.1)?.is_some() {
            Ok(None)
        } else {
            self.symbol("ammo").map(Some)
        }
    }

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
    // Torque accepts both a bare datablock name and a quoted name.
    fn reference(&self, key: &str) -> Result<&'a str, String> {
        match self.0.survey.field(self.1, key)? {
            Value::Symbol(name) | Value::Text(name) => Ok(name),
            _ => Err(format!("expected named reference in {}.{key}", self.1)),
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
        Ok(self.number(key, 0., 1000.)? as f32)
    }
    fn blast(&self) -> Result<Blast, String> {
        Ok(Blast {
            radius: self.positive("damageRadius")?,
            damage: self.positive("indirectDamage")?,
            kick: self.number("kickBackStrength", 0., f32::MAX as f64)? as f32,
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

fn default_gravity(defs: &Definitions) -> Result<f32, String> {
    match defs.globals.get("$defaultgravity") {
        Some(Value::Number(v)) if (-1000. ..0.).contains(v) => Ok(-*v as f32),
        _ => Err("missing or invalid $DefaultGravity".into()),
    }
}

impl Burst {
    pub(crate) fn continuous(defs: &Definitions, name: &str) -> Result<Self, String> {
        let gravity = default_gravity(defs)?;
        let e = Data(defs, name);
        if e.number("lifetimeMS", 0., 10000.)? != 0. {
            return Err(format!("expected continuous emitter {name}"));
        }
        Self::particle_data(e, gravity, 0.)
    }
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
        let duration = match fallback {
            Some(life) if e.0.survey.field(e.1, "lifetimeMS").is_err() => life,
            _ => e.number("lifetimeMS", 1., 10000.)? as f32 / 1000.,
        };
        Self::particle_data(e, gravity, duration)
    }
    fn particle_data(e: Data, gravity: f32, duration: f32) -> Result<Self, String> {
        let p = Data(e.0, e.text("particles")?);
        let oriented = matches!(e.0.survey.field(e.1,"orientParticles"),Ok(Value::Symbol(v)) if v.eq_ignore_ascii_case("true"))
            || matches!(
                e.0.survey.field(e.1, "orientParticles"),
                Ok(Value::Number(1.))
            );

        Ok(Self {
            particles: Trail::emitter(&e, gravity, String::new())?,
            duration,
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
impl Settings {
    pub(crate) fn deployed_bolt_style(&self, outdoor: bool) -> (f32, f32) {
        if outdoor {
            (10., self.landspike_tracer.length)
        } else {
            (11., self.spider_flare.width)
        }
    }
}
impl Tracer {
    fn flare(projectile: &Data) -> Result<Self, String> {
        let [r, g, b] =
            crate::interior::vector(projectile.text("flareColor")?).map_err(|e| e.to_string())?;
        Ok(Self {
            color: [r, g, b, 1.],
            width: projectile.positive("size")?,
            render_cross: projectile.number("numFlares", 1., 128.)? as u32,
            ..Default::default()
        })
    }
    fn read(bullet: &Data) -> Result<Self, String> {
        Ok(Tracer {
            color: bullet.rgba("tracerColor")?,
            length: bullet.positive("tracerLength")?,
            width: bullet.positive("tracerWidth")?,
            min_pixels: bullet.number("tracerMinPixels", 0., 1024.)? as f32,
            cross_size: bullet.positive("crossSize")?,
            cross_cos: bullet.fraction("crossViewAng")?,
            render_cross: bullet.flag("renderCross")?,
            alpha: bullet.flag("tracerAlpha")?,
            viewport_height: 0.,
        })
    }
}
const _: () = assert!(std::mem::size_of::<Tracer>() == 48);

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Bolt {
    pub inherit: f32,
    pub flight: u32,
    pub impact: u32,
    pub dry: f32,
    pub wet: f32,
    pub life: f32,
    pub damage: f32,
}
impl Inventory {
    pub fn tracer_tiles(&self, settings: &Settings) -> io::Result<Vec<u8>> {
        let mut pixels = vec![0; settings.tracer_textures.len() * 256 * 256 * 4];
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
    geometry: u32,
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
            curve: if d.0.survey.optional_field(d.1, "verticalCurve")?.is_some() {
                d.fraction("verticalCurve")?
            } else {
                0.
            },
            underwater: u32::from(underwater),
            geometry: if d.0.survey.optional_field(d.1, "is2D")?.is_some() {
                d.flag("is2D")?
            } else if d.flag("mapToTerrain")? == 0 && d.flag("renderBottom")? != 0 {
                2
            } else {
                return Err("unsupported wave projection".into());
            },
            colors,
        })
    }
}
#[derive(Clone, Debug)]
pub(crate) struct RainData {
    pub list: String,
    pub kind: u32,
    pub audio: Option<(String, f32)>,
    pub size: [f32; 2],
    pub front_radius: f32,
    pub height_divisor: f32,
    pub speed: [f32; 2],
    pub top_fraction: f32,
}
impl RainData {
    fn read(defs: &Definitions, name: &str) -> Result<Self, String> {
        let rain = Data(defs, name);
        let kind = rain.flag("type")?;
        let audio = if defs.survey.optional_field(name, "soundProfile")?.is_some() {
            let profile = Data(defs, rain.text("soundProfile")?);
            let description = Data(defs, profile.symbol("description")?);
            let path = format!("audio/{}", profile.text("filename")?.to_ascii_lowercase());
            if !path.starts_with("audio/fx/environment/")
                || path.contains("..")
                || !path.ends_with(".wav")
                || description.flag("isLooping")? == 0
                || description.flag("is3D")? != 0
            {
                return Err("unsupported rain profile".into());
            }
            Some((path, description.fraction("volume")?))
        } else {
            None
        };
        Ok(Self {
            list: rain.text("materialList")?.to_ascii_lowercase(),
            kind,
            audio,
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

    pub fn favourite_indices(&self) -> std::ops::Range<usize> {
        self.purchases.as_ref().map_or(0..0, |p| p.favourites())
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
        let gravity = default_gravity(defs)?;
        let disc = Data(defs, Weapon::Disc.image());
        let chain = Data(defs, Weapon::Chain.image());
        let mortar = Data(defs, Weapon::Mortar.image());
        let plasma = Data(defs, Weapon::Plasma.image());
        let blaster = Data(defs, Weapon::Blaster.image());
        let rifle = Data(defs, Weapon::Rifle.image());
        let launcher = Data(defs, Weapon::Missile.image());
        let missile = Data(defs, launcher.symbol("projectile")?);
        let targeter = Data(defs, Weapon::Targeter.image());
        let marker = Data(defs, targeter.symbol("projectile")?);
        let lance = Data(defs, Weapon::Lance.image());
        let shock = Data(defs, lance.symbol("projectile")?);
        let elf = Data(defs, Weapon::Elf.image());
        let arc = Data(defs, elf.symbol("projectile")?);
        let beam = Data(defs, rifle.symbol("projectile")?);
        let heavy = Data(defs, "HeavyMaleHumanArmor");
        let grenade = Data(defs, Weapon::Grenade.image());
        let gun = |image: &Data, weapon: Weapon| {
            read_gun(
                image,
                weapon,
                capacity(
                    if matches!(weapon, Weapon::Mortar | Weapon::Missile) {
                        &heavy
                    } else {
                        &a
                    },
                    image,
                )?,
            )
        };
        let d = Data(defs, disc.symbol("projectile")?);
        let m = Data(defs, mortar.symbol("projectile")?);
        let p = Data(defs, plasma.symbol("projectile")?);
        let bolt = Data(defs, blaster.symbol("projectile")?);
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
        let turret_fx = Data(defs, Data(defs, "TurretBaseLarge").symbol("explosion")?);
        let turret_wave = Data(defs, turret_fx.symbol("shockwave")?);
        for key in ["texture[0]", "texture[1]"] {
            if !wave.text(key)?.eq_ignore_ascii_case(turret_wave.text(key)?) {
                return Err("unmapped turret shockwave textures".into());
            }
        }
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
                .and_then(crate::shape::explosion_clip_duration)
                .map_err(|e| e.to_string())?;
            Ok(seconds / layer.number("playSpeed", 0.1, 10.)? as f32)
        };
        let mortar_blast_duration = [
            duration(&explosion, "mortar_explosion.dts")?,
            duration(&underwater, "disc_explosion.dts")?,
        ];
        let bullet = Data(defs, chain.symbol("projectile")?);
        let scout = Data(defs, Data(defs, "ScoutChaingunImage").symbol("projectile")?);
        let sentry = Data(defs, Data(defs, turret::SENTRY).symbol("projectile")?);
        let outdoor = Data(
            defs,
            Data(defs, "DeployableOutdoorBarrel").symbol("projectile")?,
        );
        let indoor = Data(
            defs,
            Data(defs, "DeployableIndoorBarrel").symbol("projectile")?,
        );
        let aa = Data(defs, Data(defs, turret::AA).symbol("projectile")?);
        let turret_plasma = Data(defs, Data(defs, turret::PLASMA).symbol("projectile")?);
        let turret_missile = Data(defs, Data(defs, turret::MISSILE).symbol("projectile")?);
        let turret_elf = Data(defs, Data(defs, turret::ELF).symbol("projectile")?);
        let turret_elf_id = turret_elf.number("directDamageType", 0., 65535.)?;
        let turret_missile_id = turret_missile.number("radiusDamageType", 0., 65535.)?;
        let turret_plasma_id = turret_plasma.number("radiusDamageType", 0., 65535.)?;
        let aa_id = aa.number("directDamageType", 0., 65535.)?;
        let sentry_id = sentry.number("directDamageType", 0., 65535.)?;
        let scout_id = scout.number("directDamageType", 0., 65535.)?;
        let types = [
            d.number("radiusDamageType", 0., 65535.)?,
            bullet.number("directDamageType", 0., 65535.)?,
            g.number("radiusDamageType", 0., 65535.)?,
            m.number("radiusDamageType", 0., 65535.)?,
            p.number("radiusDamageType", 0., 65535.)?,
            bolt.number("directDamageType", 0., 65535.)?,
            beam.number("directDamageType", 0., 65535.)?,
            arc.number("directDamageType", 0., 65535.)?,
            shock.number("radiusDamageType", 0., 65535.)?,
            missile.number("radiusDamageType", 0., 65535.)?,
        ];
        let Some(Value::Number(explosion_id)) = defs.globals.get("$damagetype::explosion") else {
            return Err("missing explosion damage type".into());
        };
        let Some(Value::Number(ground_id)) = defs.globals.get("$damagetype::ground") else {
            return Err("missing ground damage type".into());
        };
        let mine_id = Data(defs, "MineDeployed").number("radiusDamageType", 0., 65535.)?;
        let Some(Value::Number(satchel_id)) = defs.globals.get("$damagetype::satchelcharge") else {
            return Err("missing satchel damage type".into());
        };
        let Some(Value::Number(crash_id)) = defs.globals.get("$damagetype::crash") else {
            return Err("missing crash damage type".into());
        };
        let Some(Value::Number(lava_id)) = defs.globals.get("$damagetype::lava") else {
            return Err("missing lava damage type".into());
        };
        let sensor_types = [
            types[0],
            types[1],
            types[2],
            types[3],
            types[4],
            types[5],
            types[6],
            types[7],
            types[8],
            types[9],
            *explosion_id,
            mine_id,
            *satchel_id,
            scout_id,
            sentry_id,
            aa_id,
            turret_plasma_id,
            turret_missile_id,
            turret_elf_id,
            Data(defs, "FusionBolt").number("directDamageType", 0., 65535.)?,
            Data(defs, "IndoorTurretBolt").number("directDamageType", 0., 65535.)?,
        ];
        let kinds = [
            types[0],
            types[1],
            types[2],
            types[3],
            types[4],
            types[5],
            types[6],
            types[7],
            types[8],
            types[9],
            *explosion_id,
            mine_id,
            *satchel_id,
            scout_id,
            sentry_id,
            aa_id,
            turret_plasma_id,
            turret_missile_id,
            turret_elf_id,
            Data(defs, "FusionBolt").number("directDamageType", 0., 65535.)?,
            Data(defs, "IndoorTurretBolt").number("directDamageType", 0., 65535.)?,
            *ground_id,
            *crash_id,
            *lava_id,
        ];
        let profile = |name: &str, image: &Data| {
            damage_profile(defs, name, image, gravity, kinds.map(|n| n as f32))
        };
        let projectile = |data: &Data, weapon: Weapon| {
            crate::combat::radius::Projectile::load(
                defs,
                data.1,
                data.flag("hasDamageRadius")? != 0,
                types[weapon as usize] as f32,
            )
        };
        let damage = std::sync::Arc::new(crate::targets::Damage {
            armour: crate::combat::armour::Scripts::load(defs, kinds)?,
            projectiles: [
                Some(projectile(&d, Weapon::Disc)?),
                None,
                Some(projectile(&g, Weapon::Grenade)?),
                Some(projectile(&m, Weapon::Mortar)?),
                Some(projectile(&p, Weapon::Plasma)?),
                None,
                None,
                None,
                None,
                Some(projectile(&missile, Weapon::Missile)?),
            ],
            profiles: [
                profile("LightMaleHumanArmor", &disc)?,
                profile("MediumMaleHumanArmor", &chain)?,
                profile("HeavyMaleHumanArmor", &grenade)?,
            ],
            bullet: bullet.positive("directDamage")?,
            blaster: bolt.positive("directDamage")?,
        });
        let mut sounds = Vec::new();
        let mut graph = |image: &Data, weapon| read_graph(inv, image, weapon, &mut sounds);
        let graphs = std::sync::Arc::new([
            graph(&disc, Weapon::Disc)?,
            graph(&chain, Weapon::Chain)?,
            graph(&grenade, Weapon::Grenade)?,
            graph(&mortar, Weapon::Mortar)?,
            graph(&plasma, Weapon::Plasma)?,
            graph(&blaster, Weapon::Blaster)?,
            graph(&rifle, Weapon::Rifle)?,
            graph(&elf, Weapon::Elf)?,
            graph(&lance, Weapon::Lance)?,
            graph(&launcher, Weapon::Missile)?,
            graph(&targeter, Weapon::Targeter)?,
        ]);
        let callback = |image: &Data, weapon: Weapon, class: &str| {
            crate::fire::Binding::load(defs, image.1, graphs[weapon as usize].fire_slot()?, class)
        };
        let callbacks = std::sync::Arc::new([
            callback(&disc, Weapon::Disc, "LinearProjectile")?,
            callback(&chain, Weapon::Chain, "TracerProjectile")?,
            callback(&grenade, Weapon::Grenade, "GrenadeProjectile")?,
            callback(&mortar, Weapon::Mortar, "GrenadeProjectile")?,
            callback(&plasma, Weapon::Plasma, "LinearFlareProjectile")?,
            callback(&blaster, Weapon::Blaster, "EnergyProjectile")?,
            callback(&rifle, Weapon::Rifle, "SniperProjectile")?,
            callback(&elf, Weapon::Elf, "ELFProjectile")?,
            callback(&lance, Weapon::Lance, "ShockLanceProjectile")?,
            callback(&launcher, Weapon::Missile, "SeekerProjectile")?,
            callback(&targeter, Weapon::Targeter, "TargetProjectile")?,
        ]);
        let tuning = Tuning {
            armour,
            gravity,
            guns: [
                gun(&disc, Weapon::Disc)?,
                gun(&chain, Weapon::Chain)?,
                gun(&grenade, Weapon::Grenade)?,
                gun(&mortar, Weapon::Mortar)?,
                gun(&plasma, Weapon::Plasma)?,
                gun(&blaster, Weapon::Blaster)?,
                Gun::default(),
                Gun::default(),
                Gun::default(),
                gun(&launcher, Weapon::Missile)?,
                Gun::default(),
            ],

            mortar: m.blast()?,
            plasma: p.blast()?,
            mortar_depth: m.positive("depthTolerance")?,
            disc: d.blast()?,
            grenade: g.blast()?,
        };
        let assets = |name: &str| armour_assets(defs, name);
        let seeker = Seeker::read(
            &launcher,
            &missile,
            &graphs[Weapon::Missile as usize],
            gravity,
        )?;
        // The base scripts reference a burn loop absent from the supplied archives.
        // Use a dynamic slot so missing audio cannot shift any fixed voices.
        let flare_voice = if inv.asset(&seeker.flare.burn.path).is_ok() {
            sounds.push(seeker.flare.burn.clone());
            sounds.len() as u32
        } else {
            0
        };
        Ok(Self {
            flare_voice,
            mission: Some(mission::Start::load(defs, inv, &mut sounds)?.into()),
            vehicles: VehicleModel::read_all(defs, inv, &kinds, gravity, &mut sounds)?.into(),
            vehicle_liquid: Some(
                crate::combat::liquid::vehicle::VehicleScripts::load(defs)?.into(),
            ),
            seeker: Some(seeker.into()),
            target_shape: targeter.text("shapeFile")?.to_ascii_lowercase(),
            target_end: Some(
                crate::fire::Deconstruct::read(defs, &graphs[Weapon::Targeter as usize])?.into(),
            ),
            target_beacon: marker.flag("beacon")? != 0,
            target_tracer: target_tracer(&marker)?,
            lance_shape: lance.text("shapeFile")?.to_ascii_lowercase(),
            lance_duration: shock.positive("zapDuration")?,
            lance_sounds: {
                let mut bind = |name| -> Result<u32, String> {
                    let sound = StateSound::read(defs, name, 0, Weapon::Lance)?;
                    inv.asset(&sound.path).map_err(|e| e.to_string())?;
                    sounds.push(sound);
                    Ok(sounds.len() as u32)
                };
                [bind("ShockLanceMissSound")?, bind("ShockLanceHitSound")?]
            },
            lance_tracer: lance_tracer(&shock)?,
            elf_shape: elf.text("shapeFile")?.to_ascii_lowercase(),
            elf: Some(elf::Rules::read(&arc, &graphs[Weapon::Elf as usize], &mut sounds)?.into()),
            elf_tracer: Tracer {
                width: arc.positive("mainBeamWidth")?,
                length: arc.positive("beamRange")?,
                color: [1.; 4],
                min_pixels: 1.,
                cross_size: arc.positive("mainBeamSpeed")?,
                cross_cos: arc.positive("mainBeamRepeat")?,
                ..Default::default()
            },
            rifle_shape: rifle.text("shapeFile")?.to_ascii_lowercase(),
            rifle: Some(
                crate::combat::rifle::Rules::load(
                    defs,
                    beam.1,
                    &mut sounds,
                    beam.positive("directDamage")?,
                    types[6] as f32,
                    beam.positive("rifleHeadMultiplier")?,
                    beam.positive("fadeTime")?,
                )?
                .into(),
            ),
            rifle_tracer: {
                let [r, g, b] = crate::interior::vector::<3>(beam.text("beamColor")?)
                    .map_err(|e| e.to_string())?;
                Tracer {
                    color: [r, g, b, 1.],
                    length: beam.positive("maxRifleRange")?,
                    width: beam.positive("startBeamWidth")?,
                    min_pixels: 1.,
                    ..Default::default()
                }
            },
            bolt_tracer: {
                let [width, length, _] =
                    crate::interior::vector::<3>(bolt.text("scale")?).map_err(|e| e.to_string())?;
                if width <= 0. || length <= 0. {
                    return Err("invalid bolt scale".into());
                }
                Tracer {
                    width,
                    length,
                    color: [1.; 4],
                    min_pixels: 1.,
                    cross_size: bolt.positive("crossSize")?,
                    cross_cos: bolt.fraction("crossViewAng")?,
                    render_cross: 1,
                    ..Default::default()
                }
            },
            tracer: Tracer::read(&bullet)?,
            shrike_tracer: Tracer::read(&scout)?,
            landspike_tracer: Tracer::read(&outdoor)?,
            spider_flare: {
                for key in ["flareBaseTexture", "flareModTexture"] {
                    if !indoor.text(key)?.eq_ignore_ascii_case(sentry.text(key)?) {
                        return Err("Spider Clamp requires separate flare texture layers".into());
                    }
                }
                Tracer::flare(&indoor)?
            },
            sentry_flare: Tracer::flare(&sentry)?,
            shrike_burst: Some(std::sync::Arc::new(Burst::read(
                &Data(defs, scout.text("explosion")?),
                0,
                gravity,
                None,
            )?)),
            turret_plasma: {
                for key in ["flareBaseTexture", "flareModTexture"] {
                    if !turret_plasma
                        .text(key)?
                        .eq_ignore_ascii_case(sentry.text(key)?)
                    {
                        return Err("turret plasma requires separate flare textures".into());
                    }
                }
                let [r, g, b] = crate::interior::vector(turret_plasma.text("flareColor")?)
                    .map_err(|e| e.to_string())?;
                let [scale, _, _] = crate::interior::vector(turret_plasma.text("scale")?)
                    .map_err(|e| e.to_string())?;
                Tracer {
                    color: [r, g, b, 1.],
                    width: scale * 0.5,
                    render_cross: turret_plasma.number("numFlares", 1., 128.)? as u32,
                    ..Default::default()
                }
            },
            aa_tracer: {
                // The original AA and Shrike rounds share the same two layers.
                for key in ["tracerTex[0]", "tracerTex[1]"] {
                    if !aa.text(key)?.eq_ignore_ascii_case(scout.text(key)?) {
                        return Err("AA tracer requires separate texture layers".into());
                    }
                }
                Tracer::read(&aa)?
            },
            turret_wave: Wave::read(&turret_wave, false)?,
            turret_packs: [
                favourites::pack_shape(defs, "TurretOutdoorDeployable")?,
                favourites::pack_shape(defs, "TurretIndoorDeployable")?,
            ],
            turret_deploy: Some(StateSound::read(
                defs,
                Data(defs, "TurretOutdoorDeployableImage").symbol("deploySound")?,
                0,
                Weapon::Disc,
            )?),
            turret_files: crate::combat::turrets::DEPLOYED
                .into_iter()
                .map(|name| Data(defs, name).text("shapeFile").map(str::to_lowercase))
                .collect::<Result<Vec<_>, _>>()?
                .try_into()
                .unwrap(),
            fixture_hulls: [
                "TurretBaseLarge",
                "SentryTurret",
                "SensorMediumPulse",
                "SensorLargePulse",
                "StationInventory",
            ]
            .into_iter()
            .chain(crate::combat::turrets::DEPLOYED)
            .map(|name| {
                let data = Data(defs, name);
                Ok((
                    name.to_ascii_lowercase(),
                    turret::Base::read(data, inv, sensor_types, &mut sounds)?,
                ))
            })
            .collect::<Result<_, String>>()?,
            turret_images: [
                (turret::SENTRY, shield::SENTRY),
                (turret::AA, shield::AA),
                (turret::PLASMA, shield::TURRET_PLASMA),
                (turret::MISSILE, shield::TURRET_MISSILE),
                (turret::ELF, shield::TURRET_ELF),
                ("DeployableOutdoorBarrel", shield::LANDSPIKE),
                ("DeployableIndoorBarrel", shield::SPIDER),
            ]
            .into_iter()
            .map(|(name, slot)| {
                turret::Barrel::read(defs, inv, &mut sounds, name, slot).map(std::sync::Arc::new)
            })
            .collect::<Result<_, _>>()?,
            shrike: Bolt {
                inherit: scout.fraction("velInheritFactor")?,
                flight: StateSound::vehicle(inv, defs, scout.symbol("sound")?, &mut sounds)?,
                impact: StateSound::vehicle(
                    inv,
                    defs,
                    Data(defs, scout.text("explosion")?).symbol("soundProfile")?,
                    &mut sounds,
                )?,
                dry: scout.positive("dryVelocity")?,
                wet: scout.positive("wetVelocity")?,
                life: scout.positive("lifetimeMS")? / 1000.,
                damage: scout.positive("directDamage")?,
            },
            tracer_textures: [
                bullet.text("tracerTex[0]")?.to_ascii_lowercase(),
                bullet.text("tracerTex[1]")?.to_ascii_lowercase(),
                bolt.text("texture[0]")?.to_ascii_lowercase(),
                bolt.text("texture[1]")?.to_ascii_lowercase(),
                beam.text("textureName[11]")?.to_ascii_lowercase(),
                beam.text("textureName[1]")?.to_ascii_lowercase(),
                arc.text("textures[0]")?.to_ascii_lowercase(),
                arc.text("textures[1]")?.to_ascii_lowercase(),
                shock.text("texture[0]")?.to_ascii_lowercase(),
                shock.text("texture[1]")?.to_ascii_lowercase(),
                marker.text("textureName[0]")?.to_ascii_lowercase(),
                marker.text("textureName[2]")?.to_ascii_lowercase(),
                marker.text("textureName[1]")?.to_ascii_lowercase(),
                scout.text("tracerTex[0]")?.to_ascii_lowercase(),
                scout.text("tracerTex[1]")?.to_ascii_lowercase(),
                sentry.text("flareBaseTexture")?.to_ascii_lowercase(),
                sentry.text("flareModTexture")?.to_ascii_lowercase(),
                outdoor.text("tracerTex[0]")?.to_ascii_lowercase(),
                outdoor.text("tracerTex[1]")?.to_ascii_lowercase(),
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
                graphs[Weapon::Chain as usize].fire_slot()?,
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
                WaterEntry::read(&p, gravity)?,
                WaterEntry::read(&bolt, gravity)?,
                WaterEntry::read(&beam, gravity)?,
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
            plasma_shape: plasma.text("shapeFile")?.to_ascii_lowercase(),
            blaster_shape: blaster.text("shapeFile")?.to_ascii_lowercase(),
            beacon: {
                let data = Data(defs, "DeployedBeacon");
                let name = data.text("shapeFile")?.to_ascii_lowercase();
                let level = data.positive("destroyedLevel")?;
                Some((
                    name,
                    sensor::Hull::from_shape(data, inv, sensor_types, level, 0)?,
                ))
            },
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
            energy_pack: Some(energy::Scripts::read(defs)?.into()),
            shield: Some(std::sync::Arc::new(shield::Shield::read(defs, kinds)?)),
            grenade: Some(
                HandGrenade::read(
                    defs,
                    types[Weapon::Grenade as usize],
                    inv,
                    sensor_types,
                    gravity,
                    &wave,
                    &mut sounds,
                )?
                .into(),
            ),
            satchel: None,
            hand_key: None,
            pack_use: None,
            toss: None,
            loadouts: Default::default(),
            equipment: None,
            purchases: None,
            field_orders: Default::default(),
            station: Some(crate::station::Config::read(
                defs,
                inv,
                Data(defs, "StationInventory").text("shapeFile")?,
                Data(defs, "StationInventory").flag("doesRepair")? != 0,
                Data(defs, "MobileInvStation").flag("doesRepair")? != 0,
            )?),
            generator: Some(Generator::read(defs, sensor_types, *explosion_id as f32)?),
            alarm_modes: crate::interior::power::alarm_modes(defs)?,
            precipitation: ["Rain", "Snow"]
                .into_iter()
                .map(|name| Ok((name.to_ascii_lowercase(), RainData::read(defs, name)?)))
                .collect::<Result<_, String>>()?,
            audio_rooms,
            base_loops,
            ground: std::sync::Arc::new(ground::Ground::read(&a, inv)?),
            projectile_sounds: Some(std::sync::Arc::new(ProjectileSounds::read(
                [&d, &bullet, &g, &m, &p, &bolt, &beam, &missile],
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
        turret_deploy: None,
        turret_files: Default::default(),
        turret_packs: Default::default(),
        fixture_hulls: Default::default(),
        turret_wave: Wave::default(),
        turret_images: Vec::new(),
        aa_tracer: Default::default(),
        landspike_tracer: Default::default(),
        spider_flare: Default::default(),
        turret_plasma: Default::default(),
        shrike: Default::default(),
        shrike_burst: None,
        shrike_tracer: Default::default(),
        sentry_flare: Default::default(),
        bolt_tracer: Default::default(),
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
        plasma_shape: String::new(),
        blaster_shape: String::new(),
        rifle_shape: String::new(),
        elf_shape: String::new(),
        lance_shape: String::new(),
        target_shape: String::new(),
        flare_voice: 0,
        mission: None,
        vehicles: Default::default(),
        vehicle_liquid: None,
        seeker: None,
        target_end: None,
        target_tracer: Default::default(),
        target_beacon: false,
        lance_sounds: [0; 2],
        lance_duration: 0.,
        lance_tracer: Default::default(),
        elf: None,
        elf_tracer: Default::default(),
        rifle: None,
        rifle_tracer: Default::default(),
        beacon: None,
        sensor_fx: None,
        sensor_packs: [None, None],
        jammer: None,
        cloak: None,
        energy_pack: None,
        shield: None,
        grenade: None,
        satchel: None,
        hand_key: None,
        pack_use: None,
        toss: None,
        loadouts: Default::default(),
        equipment: None,
        purchases: None,
        field_orders: Default::default(),
        station: None,
        generator: None,
        alarm_modes: 1,
        precipitation: Default::default(),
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
        repair_rate: 0.0033,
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
            bounce: None,
            dry: 90.,
            explode_on_expiry: true,
            explode_on_water: true,
            reflect_angle: 15.,
            wet: 50.,
            inherit: 0.5,
            life: 5.,
        },
        Gun {
            ammo: 100,
            bounce: None,
            dry: 425.,
            explode_on_expiry: false,
            explode_on_water: false,
            reflect_angle: 0.,
            wet: 100.,
            inherit: 1.,
            life: 3.,
        },
        Gun {
            ammo: 10,
            bounce: Some(Bounce {
                elasticity: 0.35,
                friction: 0.2,
                arming: 1.0,
            }),
            dry: 47.,
            explode_on_expiry: false,
            explode_on_water: false,
            reflect_angle: 0.,
            wet: 47.,
            inherit: 0.5,
            life: 10.,
        },
        Gun {
            ammo: 10,
            bounce: Some(Bounce {
                elasticity: 0.15,
                friction: 0.4,
                arming: 2.0,
            }),
            dry: 63.7,
            explode_on_expiry: false,
            explode_on_water: false,
            reflect_angle: 0.,
            wet: 63.7,
            inherit: 0.5,
            life: 10.,
        },
        Gun {
            ammo: 20,
            bounce: None,
            dry: 55.,
            explode_on_expiry: false,
            explode_on_water: true,
            reflect_angle: 0.,
            wet: 0.,
            inherit: 0.3,
            life: 3.,
        },
        Gun {
            ammo: 0,
            bounce: Some(Bounce {
                elasticity: 0.998,
                friction: 0.0,
                arming: 0.5,
            }),
            dry: 200.,
            wet: 150.,
            inherit: 0.5,
            life: 3.,
            explode_on_expiry: false,
            explode_on_water: false,
            reflect_angle: 0.,
        },
        Gun {
            ammo: 0,
            bounce: None,
            dry: 0.,
            wet: 0.,
            inherit: 0.,
            life: 0.,
            explode_on_expiry: false,
            explode_on_water: false,
            reflect_angle: 0.,
        },
        Gun {
            ammo: 0,
            bounce: None,
            dry: 0.,
            wet: 0.,
            inherit: 0.,
            life: 0.,
            explode_on_expiry: false,
            explode_on_water: false,
            reflect_angle: 0.,
        },
        Gun {
            ammo: 0,
            bounce: None,
            dry: 0.,
            wet: 0.,
            inherit: 0.,
            life: 0.,
            explode_on_expiry: false,
            explode_on_water: false,
            reflect_angle: 0.,
        },
        Gun {
            ammo: 8,
            bounce: None,
            dry: 10.,
            wet: 10.,
            inherit: 1.,
            life: 6.,
            explode_on_expiry: false,
            explode_on_water: false,
            reflect_angle: 0.,
        },
        Gun {
            ammo: 0,
            bounce: None,
            dry: 0.,
            wet: 0.,
            inherit: 0.,
            life: 0.,
            explode_on_expiry: false,
            explode_on_water: false,
            reflect_angle: 0.,
        },
    ],
    plasma: Blast {
        radius: 4.,
        damage: 0.45,
        kick: 0.,
    },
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
        assert_eq!(
            s.weapon,
            if i == 6 {
                Weapon::Missile
            } else {
                Weapon::ALL[i]
            }
        );
        assert_eq!((s.near, s.far), (5., 20.));
    }
    for (i, s) in bank.impacts.iter().enumerate() {
        assert!(!s.looping);
        assert_eq!(
            ProjectileSounds::impact_index(s.weapon, (4..7).contains(&i)),
            i
        );
        assert_eq!(s.path.ends_with("_uw.wav"), (4..7).contains(&i));
        assert_eq!(
            (s.near, s.far),
            match s.weapon {
                Weapon::Chain
                | Weapon::Blaster
                | Weapon::Rifle
                | Weapon::Elf
                | Weapon::Lance
                | Weapon::Targeter => (5., 30.),
                Weapon::Missile => (50., 250.),
                Weapon::Mortar => (50., 250.),
                _ => (20., 150.),
            }
        );
    }
    assert!((settings.mortar_blast_duration[0] - 0.9).abs() < 1e-5);
    assert!((settings.mortar_blast_duration[1] - 1.2).abs() < 1e-5);
    assert_eq!(
        settings.graphs.each_ref().map(|g| g.cycle),
        [1.75, 0.15, 0.9, 2.8, 0.1 + 0.6, 0.3, 1., 0., 2.5, 2.9, 0.]
    );
}

#[derive(Clone, Debug)]
pub(crate) struct Generator {
    pub radius_explosion: std::sync::Arc<crate::script::runtime::Program>,
    pub rules: std::sync::Arc<static_damage::Rules>,
    pub explosion_type: f32,
    pub maximum: f32,
    pub file: String,
    pub energy: f32,
    pub recharge: f32,
    pub disabled: f32,
    pub sound: StateSound,
    pub hum: StateSound,
}
impl Generator {
    fn read(
        defs: &Definitions,
        types: [f64; shield::GROUND],
        explosion_type: f32,
    ) -> Result<Self, String> {
        let data = Data(defs, "GeneratorLarge");
        if !data.symbol("className")?.eq_ignore_ascii_case("generator") {
            return Err("unsupported generator profile".into());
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
            radius_explosion: crate::combat::radius::load(defs)?.into(),
            rules: static_damage::Rules::read(&data, &types, explosion_type)?,
            explosion_type,
            maximum: data.positive("maxDamage")?,
            hum,
            sound: StateSound::read(defs, effect.symbol("soundProfile")?, 0, Weapon::Disc)?,
            file: data.text("shapeFile")?.to_ascii_lowercase(),
            energy: data.positive("maxEnergy")?,
            recharge: data.positive("rechargeRate")?,
            disabled: data.positive("disabledLevel")?,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Repair {
    pub scripts: std::sync::Arc<crate::movement::repair::Scripts>,
    pub pack_file: String,
    pub file: String,
    pub textures: [String; 2],
    pub sounds: [String; 2],
    pub beam: [f32; 4],
    pub range: f32,
    pub object: f32,
    pub player: f32,
    pub cutoff: f32,
    pub minimum: f32,
}
impl Repair {
    pub(crate) fn read(defs: &Definitions) -> Result<Self, String> {
        let pack = Data(defs, "RepairPackImage");
        let gun = Data(defs, pack.symbol("gun")?);
        let beam = Data(defs, "DefaultRepairBeam");
        if gun.flag("usesEnergy")? != 1 {
            return Err("expected energy image".into());
        }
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
            scripts: crate::movement::repair::Scripts::load(defs, gun.1, pack.1, |name, i| {
                Data(defs, name).text(&format!("stateScript[{i}]"))
            })?
            .into(),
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
            minimum: gun.positive("minEnergy")?,
        })
    }
}

#[test]
#[ignore = "requires the local base game installer"]
fn edited_stock_scripts_control_orders_equipment_and_hud() {
    use crate::{
        collision::{UP, V},
        combat::Combat,
    };
    let mut files = BTreeMap::new();
    let inv = Inventory::scan(Path::new(crate::INSTALLER), &mut |path, data| {
        files.insert(path.to_string(), data.to_vec());
    })
    .unwrap();
    let mut change = |file: &str, old: &str, new: &str| {
        let data = files.get_mut(&format!("scripts/{file}.cs")).unwrap();
        let start = data
            .windows(old.len())
            .position(|w| w == old.as_bytes())
            .unwrap_or_else(|| panic!("missing {file} {old}"));
        data.splice(start..start + old.len(), new.bytes());
    };
    change(
        "item",
        "%obj.applyRepair(0.2);",
        "%obj.applyRepair(0.03 + 0.04);",
    );
    change(
        "inventory",
        "%vec = vectorScale(%eye, 20);",
        "%vec = vectorScale(%eye, 17);",
    );
    change(
        "player",
        "else if ( %amount > 0.1 )",
        "else if ( %amount * 2 >= 0.5 )",
    );
    change(
        "player",
        r#"%targetObject.schedule( 500, "setCloaked""#,
        r#"%targetObject.schedule( 100 + 75, "setCloaked""#,
    );
    change(
        "deployables",
        r#"%item.schedule(25, "testInvalidDeployConditions""#,
        r#"%item.schedule(30 + 7, "testInvalidDeployConditions""#,
    );
    change(
        "client",
        r#"deploySensor.color = "255 0 0";"#,
        r#"deploySensor.color = "123 45 67";"#,
    );
    change(
        "client",
        "'msgDeploySensorRed', clientDeploySensorRed",
        "'msgEditedPlacement', clientDeploySensorRed",
    );
    change(
        "deployables",
        "'msgDeploySensorRed'",
        "'msgEditedPlacement'",
    );
    change(
        "deployables",
        "Item must be placed within reach.%1",
        "Edited placement.%1",
    );
    change(
        "deployables",
        "~wfx/misc/misc.error.wav",
        "~wfx/misc/diagnostic_beep.wav",
    );
    // Reject one weapon in the Assault inventory favourite, leaving an empty slot.
    change(
        "power",
        "if(%powerCount > 0)",
        "if(hasPower(%powerCount++))",
    );
    change(
        "inventoryhud",
        "%inv = $NameToInv[getField(%text,%i)];",
        r#"%inv = $NameToInv[getField(%text,%i)];
 if (%i == 9 && getField(%text,11) $= "Inventory Station" && getField(%text,9) $= "Chaingun") continue;"#,
    );
    change(
        "inventoryhud",
        "%client.player.setInventory( %inv.image.ammo, 400 );",
        "%client.player.setInventory( %inv.image.ammo, 1+2 );",
    );
    change(
        "inventoryhud",
        r#"$InvBanList[DeployInv, "InventoryDeployable"] = 1;"#,
        r#"$InvBanList[DeployInv, "InventoryDeployable"] = 0;"#,
    );
    change(
        "deployables",
        "%plyr.deploySensors--;",
        "%plyr.deploySensors -= 2;",
    );
    change(
        "deployables",
        r#"%obj.schedule(300, "delete");"#,
        r#"%obj.schedule(200+55, "delete");"#,
    );
    change(
        "packs/cloakingpack",
        "stateEnergyDrain[1] = 12;",
        "stateEnergyDrain[1] = 16;",
    );
    change(
        "packs/sensorjammerpack",
        "stateEnergyDrain[1] = 10.5;",
        "stateEnergyDrain[1] = 8;",
    );
    change(
        "packs/cloakingpack",
        "%obj.setCloaked(true);",
        "%obj.setCloaked(false);",
    );
    change(
        "packs/sensorjammerpack",
        "%obj.setJammerFX( true );",
        "%obj.setJammerFX( false );",
    );
    change(
        "defaultgame",
        "function DefaultGame::ObserverOnTrigger(%game, %data, %obj, %trigger, %state)\r\n{\r\n   return true;",
        "function DefaultGame::ObserverOnTrigger(%game, %data, %obj, %trigger, %state) { return %trigger == 2;",
    );
    change(
        "defaultgame",
        "%respawnDelay = 2;",
        "%respawnDelay = 0.375;",
    );
    change(
        "defaultgame",
        "%clVictim.SetInventoryHudClearAll();",
        r#"%clVictim.setInventoryHudItem("Mine",0,0);"#,
    );
    // Exercise a single scripted removal without throwing a physical weapon.
    change(
        "weapons",
        "%obj.client.setWeaponsHudItem(%this.getName(), 0, 1);",
        r#"%obj.client.setWeaponsHudItem(%this.getName(), 0, 1);
        if (%this.getName() $= "Chaingun")
            %obj.client.setWeaponsHudItem(%this.getName(), 0, 0);"#,
    );
    change(
        "weapons",
        r#"$WeaponsHudData[3, bitmapName] = "gui/hud_disc";"#,
        r#"$WeaponsHudData[3, bitmapName] = "gui/hud_chaingun";"#,
    );
    change(
        "hud",
        "inventoryHud.setAmount(%slot, %amount);",
        "inventoryHud.setAmount(%slot, %amount + 2);",
    );
    change(
        "hud",
        "weaponsHud.setVisible(%val);",
        "weaponsHud.setVisible(!%val);",
    );
    change(
        "hud",
        "weaponsHud.setHighLightBitmap(%name);",
        r#"weaponsHud.setHighLightBitmap("gui/hud_new_panel");"#,
    );
    change(
        "hud",
        "ammoHud.setValue(%amount);",
        "ammoHud.setValue(%amount + 7);",
    );
    change(
        "hud",
        "commandToClient(%client, 'updatePackText', %num);",
        "commandToClient(%client, 'updatePackText', %num * 2);",
    );
    change(
        "hud",
        "backpackText.setValue(%num);",
        "backpackText.setValue(%num + 7);",
    );
    change(
        "hud",
        "gui/hud_new_packcloak_armed",
        "gui/hud_new_packshield_armed",
    );
    change(
        "inventoryhud",
        "loadFavorite( %favId, 0 );",
        "loadFavorite( 1, 0 );",
    );
    change(
        "inventoryhud",
        "$pref::FavCurrentSelect = 0;",
        "$pref::FavCurrentSelect = 2;",
    );
    change(
        "hud",
        "function clientCmdSetRepairReticle()",
        r#"function clientCmdSetRepairReticle() { reticleHud.setBitmap("gui/ret_mortor"); reticleFrameHud.setVisible(false); }
        function unusedRepairReticle()"#,
    );
    change(
        "hud",
        r#"reticleHud.setBitmap("gui/ret_disc");"#,
        r#"reticleHud.setBitmap("gui/ret_grenade");"#,
    );
    change(
        "deployables",
        "%item.surfacePt, $InventorySpaceRadius,",
        "%item.surfacePt, $InventorySpaceRadius / 2,",
    );
    change(
        "deployables",
        "vectorScale(%yRot, -0.1)",
        "vectorScale(%yRot,-(1 + 0.5))",
    );
    change(
        "weapons/blaster",
        "grenadeElasticity = 0.998;",
        "grenadeElasticity = 0.25;",
    );
    change(
        "weapons/blaster",
        "grenadeFriction   = 0.0;",
        "grenadeFriction   = 0.5;",
    );
    change(
        "weapons/blaster",
        "armingDelayMS     = 500;",
        "armingDelayMS     = 100;",
    );
    change(
        "projectiles",
        "damageFactor     = %pct * %pct;",
        "damageFactor     = %pct;",
    );
    change(
        "projectiles",
        "%modifier = %data.rifleHeadMultiplier;",
        "%modifier = %data.rifleHeadMultiplier + 0.2;",
    );
    change(
        "projectiles",
        "%oldERate - %data.drainEnergy",
        "%oldERate - 2 * %data.drainEnergy",
    );
    change(
        "projectiles",
        "%oldERate + %data.drainEnergy",
        "%oldERate + 2 * %data.drainEnergy",
    );
    change(
        "projectiles",
        "%this.schedule(32, checkELFStatus",
        "%this.schedule(16, checkELFStatus",
    );
    change(
        "projectiles",
        "%damageMultiplier = 3.0;",
        "%damageMultiplier = 1.5;",
    );
    change(
        "projectiles",
        "%p.setTarget(%obj.team);",
        "%p.setTarget(%obj.team + 2);",
    );
    change(
        "projectiles",
        "%p.setPositionTarget(%obj.getLockedPosition());",
        r#"%p.setPositionTarget(VectorAdd(%obj.getLockedPosition(),"1 2 3"));"#,
    );
    change(
        "weapons/flashgrenade",
        "maxWhiteout = 1.2;",
        "maxWhiteout = 0.75;",
    );
    change(
        "weapons/cameragrenade",
        "$TeamDeployableMax[DeployedCamera]  = 15;",
        "$TeamDeployableMax[DeployedCamera]  = 2;",
    );
    change(
        "weapons/cameragrenade",
        "cameraDefaultFov = 150;",
        "cameraDefaultFov = 95;",
    );
    change(
        "weapturretcode",
        r#"%obj.schedule(500, "delete");"#,
        r#"%obj.schedule(75, "delete");"#,
    );
    change(
        "packs/energypack",
        "datablock ItemData(EnergyPack)\r\n{",
        "datablock ItemData(EnergyPack)\r\n{ isInvincible = true;",
    );
    change(
        "weapons/missilelauncher",
        "flareAngle    = 30;",
        "flareAngle    = 5;",
    );
    change(
        "weapons/missilelauncher",
        "terrainScanAhead              = 25;",
        "terrainScanAhead              = 0;",
    );
    change(
        "vehicles/vehicle",
        "%obj.setRechargeRate(%data.rechargeRate);",
        "%obj.setRechargeRate(2 * %data.rechargeRate);",
    );
    change(
        "server",
        "%timeMS / 2, \"vehicleDeploy\"",
        "240 / 2, \"vehicleDeploy\"",
    );
    change(
        "vehicles/vehicle_mpb",
        "MPB_deploy.wav",
        "MPB_deploy_station.wav",
    );
    change(
        "vehicles/vehicle_mpb",
        "energyPerDamagePoint = 125;",
        "energyPerDamagePoint = 50;",
    );
    change(
        "vehicles/vehicle",
        "schedule(500, 'onAvoidCollisions'",
        "schedule(30 + 7, 'onAvoidCollisions'",
    );
    change(
        "vehicles/vehicle",
        "%coverage * %data.explosionDamage;",
        "%coverage * %data.explosionDamage / 2;",
    );
    change(
        "vehicles/vehicle",
        "%obj.setHeat(0.0);",
        "%obj.setHeat(0.9);",
    );
    change("item", "case 1:", "case 1: %obj.entryCoverage = %coverage;");
    change(
        "player",
        "$DamageHotLava    = 0.0325;",
        "$DamageHotLava    = 0.02;",
    );
    change(
        "player",
        r#"%obj.schedule(50, "liquidDamage""#,
        r#"%obj.schedule(75, "liquidDamage""#,
    );
    change("item", "case 2:", "case 2: %obj.delete();");
    change(
        "packs/satchelcharge",
        "if(%type >=4 && %type <= 6)",
        "if(%type >=5 && %type <= 6)",
    );
    change("weapons/mine", "armTime = 2200;", "armTime = 5400;");
    change(
        "packs/satchelcharge",
        "armDelay = 3000;",
        "armDelay = 1000;",
    );
    change(
        "inventory",
        r#"schedule( 800, %this, "detonateSatchelCharge""#,
        r#"schedule( 400, %this, "detonateSatchelCharge""#,
    );
    change(
        "packs/satchelcharge",
        "maxDamage = 0.6;",
        "maxDamage = 0.3;",
    );
    change(
        "defaultgame",
        "function DefaultGame::WeaponOnUse(%game, %data, %obj)\r\n{\r\n   return true;",
        "function DefaultGame::WeaponOnUse(%game, %data, %obj) { return false;",
    );
    change("weapons/mine", "maxDamage = 0.2;", "maxDamage = 0.1;");
    change(
        "defaultgame",
        "function DefaultGame::ShapeThrowWeapon(%game, %this)\r\n{\r\n   return true;",
        "function DefaultGame::ShapeThrowWeapon(%game, %this) { return false;",
    );
    change(
        "weapons/chaingun",
        "sound = ShrikeBlasterProjectileSound;\r\n\r\n   dryVelocity       = 425.0;",
        "sound = ShrikeBlasterProjectileSound;\r\n\r\n   dryVelocity       = 318.0;",
    );
    change(
        "vehicles/vehicle_shrike",
        "fireTimeout = 125;",
        "fireTimeout = 200;",
    );
    change(
        "vehicles/vehicle_shrike",
        "maneuveringForce = 3000;",
        "maneuveringForce = 1750;",
    );
    change(
        "vehicles/vehicle_shrike",
        "maxSteeringAngle = 5;",
        "maxSteerinAngle = 1.25;",
    );
    change(
        "vehicles/vehicle",
        "if(%vecLen > %data.minImpactSpeed)",
        "if(%vecLen > %data.minImpactSpeed + 4)",
    );
    change(
        "vehicles/vehicle",
        "0.4, $DamageType::Crash",
        "0.125, $DamageType::Crash",
    );
    change(
        "vehicles/vehicle",
        "%zVel = (getRandom() * 100.0) + 50.0;",
        "%zVel = 225.0;",
    );
    change(
        "vehicles/vehicle",
        "%obj.nextWeaponFire = 2;",
        "%obj.nextWeaponFire = 3;",
    );
    change(
        "player",
        "%obj.schedule(4000, \"setMountVehicle\", true);",
        "%obj.schedule(2000 + 50, \"setMountVehicle\", true);",
    );
    change("player", "%itemChance = 1.0;", "%itemChance = 0.0;");
    change(
        "weapturretcode",
        r#"schedule(1500, %gren, "detonateGrenade""#,
        r#"schedule(80, %gren, "detonateGrenade""#,
    );
    change(
        "weapons/flaregrenade",
        "grenade_flare_burn.wav",
        "missile_projectile.wav",
    );
    change(
        "weapturretcode",
        r#"%p.schedule(6000, "delete");"#,
        r#"%p.schedule(80, "delete");"#,
    );
    change(
        "client",
        r#"alxPlay( "sLockedTone""#,
        r#"alxPlay( "sSearchingTone""#,
    );
    change("weapons/shocklance", "hitEnergy  = 15;", "hitEnergy  = 11;");
    change("weapons/blaster", "fireEnergy = 4;", "fireEnergy = 2.5;");
    change("weapons/blaster", "minEnergy = 4;", "minEnergy = 6;");
    change(
        "projectiles",
        "%obj.setEnergyLevel(%energy - %data.fireEnergy);",
        "%obj.setEnergyLevel(%energy - %data.fireEnergy - 1);",
    );
    change(
        "projectiles",
        "AIGrenadeThrown(%p);",
        "AIGrenadeThrown(%p); %obj.decInventory(%data.ammo,1);",
    );
    change(
        "staticshape",
        "function ShapeBaseData::onDestroyed(%data, %obj, %prevState)",
        r#"function ShapeBaseData::onDestroyed(%data,%obj,%prevState){%obj.schedule(123,"delete");}
        function testUnused(%data,%obj,%prevState)"#,
    );
    files
        .get_mut("scripts/power.cs")
        .unwrap()
        .extend_from_slice(b"\nfunction hasPower(%n) { return %n > 2; }\n");
    files
        .get_mut("scripts/deployables.cs")
        .unwrap()
        .extend_from_slice(
            br#"
        function PulseSensorDeployableImage::getInitialRotation(%image,%player) {
            %image.surfacePt = "1 2 3";
            return Parent::getInitialRotation(%image,%player);
        }
    "#,
        );
    let settings = Settings::from_scripts(&inv, &files).unwrap();
    let mut patient = Combat::new(Default::default(), settings.clone());
    patient.status.health -= 0.3;
    let before = patient.status.health;
    patient.use_repair_kit().unwrap();
    for _ in 0..80 {
        patient.tick(
            crate::movement::ENERGY_INTERVAL,
            &crate::collision::World::empty(),
            UP,
            &mut V::default(),
            UP,
        );
    }
    assert!((patient.status.health - before - 0.07).abs() < 0.00001);
    let collected = settings
        .toss
        .as_ref()
        .unwrap()
        .weapons
        .as_ref()
        .unwrap()
        .pickup(Weapon::Disc, &[], Default::default())
        .unwrap()
        .unwrap();
    assert_eq!(collected.order, [Weapon::Disc]);
    assert!(!collected.equip);
    let launch = settings
        .toss
        .as_ref()
        .unwrap()
        .weapons
        .as_ref()
        .unwrap()
        .launch(
            crate::combat::Weapon::Disc,
            pack_transfer::ThrowInput {
                aim: V(0., 1., 0.),
                size: V(1., 1., 2.),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(launch.velocity.1, 17.);
    let training = inv.terrain("training3").unwrap();
    let trace = settings.vehicle_fire_trace(&training, 0).unwrap();
    let mut crash = crate::combat::Combat::new(Default::default(), settings.clone());
    crash.load_vehicles(&training).unwrap();
    crash.pilot_seat = Some((0, 0));
    let [x, y, z] = trace.eye;
    let mut velocity = Default::default();
    let ejected = crash
        .destroyed_vehicle(
            0,
            &crate::collision::World::empty(),
            crate::collision::V(x, y, z),
            &mut velocity,
        )
        .unwrap()
        .ejection
        .unwrap();
    assert!(ejected.forced);
    assert_eq!(ejected.impulse.2, 225.);
    assert_eq!(ejected.damage.unwrap().1, 0.125);
    assert_eq!(settings.shrike.dry, 318.);
    let flight = settings.vehicles["scoutflyer"]
        .lifecycle
        .pilot
        .as_ref()
        .unwrap()
        .flight;
    assert_eq!((flight.thrust, flight.angle), (1750., 1.25));
    let collide = |speed| {
        settings.vehicles["scoutflyer"]
            .rules
            .update(
                Default::default(),
                Default::default(),
                None,
                static_damage::Change::Impact {
                    origin: Default::default(),
                    delta: crate::collision::UP * speed,
                },
                0,
            )
            .unwrap()
    };
    assert_eq!(collide(11.).damage, 0.);
    assert!(collide(15.).damage > 0.);
    assert_eq!(trace.remount_ms, 2050);
    let shots = trace.shots;
    assert_eq!((shots[0].slot, shots[1].slot), (3, 2));
    assert_eq!(shots[1].time_ms - shots[0].time_ms, 208);
    assert!(shots.iter().all(|s| s.time_ms <= 1200));
    let mpb = &settings.vehicles["mobilebasevehicle"];
    let mut globals = vehicle::mission_fields();
    let spawn = mpb
        .lifecycle
        .spawn(
            &inv.terrain("alcatraz").unwrap().vehicles[1],
            1,
            &mut globals,
        )
        .unwrap();
    assert_eq!(spawn.rate, 2.);
    let ready = settings
        .mission
        .as_ref()
        .unwrap()
        .run(&mut globals, 2)
        .unwrap();
    assert_eq!(ready.deployments[0].delay, 120);
    let terrain = inv.terrain("alcatraz").unwrap();
    let [x, y, z] = terrain.vehicles[1].transform.position;
    let mut blast = Combat::new(Default::default(), settings.clone());
    blast.load_vehicles(&terrain).unwrap();
    let health = blast.status.health;
    let removal = blast
        .destroyed_vehicle(
            1,
            &crate::collision::World::empty(),
            V(x, y, z + 1.),
            &mut V::default(),
        )
        .unwrap();
    assert_eq!(removal.avoid, Some(37));
    assert!((health - blast.status.health - 0.25).abs() < 0.001);
    let slot = settings.mission.as_ref().unwrap().voices["mobilebasedeploysound"];
    assert!(settings.sounds[slot as usize - 1]
        .path
        .ends_with("mpb_deploy_station.wav"));
    let state = static_damage::State {
        energy: spawn.energy,
        ..Default::default()
    };
    let hit = crate::combat::Hit {
        slot: Weapon::Missile as usize,
        owner: None,
        amount: 0.8,
        point: V::default(),
        momentum: V::default(),
    };
    let impact = mpb
        .rules
        .update(
            state,
            V::default(),
            None,
            static_damage::Change::Hit(hit),
            0,
        )
        .unwrap();
    assert_eq!(impact.energy, 520.);
    assert_eq!(impact.damage, 0.);
    // Exercise the edited projectile initializer and collision callback together.
    let mut sniper = Combat::new(Default::default(), settings.clone());
    sniper.queued_loadout = 1;
    sniper.queued_repair = false;
    sniper.resupply();
    sniper.select(Weapon::Rifle);
    let mut range = crate::collision::World::empty();
    range.insert(V(-50., -50., 0.), V(50., -50., 0.), V(0., 50., 0.));
    assert!(sniper.range.place(
        &range,
        &sniper.settings.damage,
        V(0., 10., 10.),
        UP * -1.,
        0
    ));
    sniper.energy = sniper.settings.tuning.armour.capacity / 2.;
    for _ in 0..70 {
        sniper.input(true);
        sniper.tick(0.008, &range, UP * 2.1, &mut V::default(), V(0., 1., 0.));
        if sniper.status.events & crate::combat::FIRE != 0 {
            break;
        }
    }
    let damage = sniper
        .range
        .damage_level(&sniper.settings.damage, 0)
        .unwrap();
    assert!((damage - 0.4 * 0.5 * 1.5 * 1.12).abs() < 1e-5, "{damage}");
    // The callback adjusts the live recharge rate once, while its timer drives effects.
    Combat::check_guidance_trace(&settings, true);
    crate::combat::liquid::vehicle::check_vehicle(&settings, true);
    let mut launcher = Combat::new(Default::default(), settings.clone());
    launcher.select(Weapon::Missile);
    launcher.tracking.beacon = Some(V(0., 60., 1.));
    for _ in 0..70 {
        launcher.input(false);
        launcher.tick(0.008, &range, UP, &mut V::default(), V(0., 1., 0.));
    }
    // The edited onTargetLocked callback requests the search tone even with a full lock.
    assert!(launcher.tracking.locked.is_some());
    assert_eq!(launcher.tracking.audio.mask, 1);
    launcher.input(true);
    launcher.tick(0.008, &range, UP, &mut V::default(), V(0., 1., 0.));
    assert_eq!(
        launcher.tracking.guidance[0],
        Some(crate::fire::Lock::Position(V(1., 62., 4.)))
    );
    let mut thrower = Combat::new(Default::default(), settings.clone());
    for _ in 0..110 {
        thrower.tick(0.008, &range, UP, &mut V::default(), UP);
    }
    for down in [true, false] {
        thrower
            .grenade_key(down, V::default(), UP, V::default())
            .unwrap();
    }
    for i in 1..=10 {
        thrower.tick(0.008, &range, UP, &mut V::default(), UP);
        assert_eq!(
            thrower.grenades.instances(thrower.water).count(),
            usize::from(i < 10)
        );
        if i == 10 {
            assert!(thrower.status.health < settings.tuning.armour.health);
        }
    }
    crate::combat::hand::check_concussion(settings.clone(), false);
    crate::combat::hand::check_flash(settings.clone(), 0.75);
    crate::combat::hand::check_camera(settings.clone(), 2, Default::default());
    crate::combat::hand::check_mine(settings.clone(), true, Default::default());
    crate::combat::hand::check_item_liquids(&settings, true);
    crate::combat::liquid::check_damage(&settings, true);
    crate::combat::satchel::check_liquids(&settings, true);
    crate::combat::satchel::check_charge(settings.clone(), 400, 50, 4);
    // Only this in-memory fixture maps the unavailable loop to an existing clip.
    assert_ne!(settings.flare_voice, 0);
    assert!(settings.sounds[settings.flare_voice as usize - 1]
        .path
        .ends_with("missile_projectile.wav"));
    let mut target = Combat::new(Default::default(), settings.clone());
    assert!(target
        .range
        .place(&range, &settings.damage, V(0., 20., 10.), UP * -1., 0));
    target.tracking.locked = Some(crate::fire::Lock::Object(crate::fire::Target::Armour(0)));
    target.throw_target_flare().unwrap();
    for i in 1..=11 {
        target.tick(0.008, &range, UP, &mut V::default(), UP);
        if i == 8 || i == 11 {
            assert_eq!(target.tracking.flares.position(0).is_some(), i == 8)
        }
    }
    let mut laser = Combat::new(Default::default(), settings.clone());
    laser.select(Weapon::Targeter);
    for _ in 0..70 {
        laser.input(true);
        laser.tick(0.008, &range, UP, &mut V::default(), UP * -1.);
    }
    assert_eq!(laser.designator.beacon.unwrap().0, 3);
    let mut lance = Combat::new(Default::default(), settings.clone());
    lance.select(Weapon::Lance);
    let before = lance.energy;
    assert!(lance.range.place(
        &range,
        &lance.settings.damage,
        V(0., 0., 6.),
        V(0., 1., -1.) * std::f32::consts::FRAC_1_SQRT_2,
        2
    ));
    for _ in 0..70 {
        lance.input(true);
        lance.tick(
            0.008,
            &range,
            V(0., 12., 1.),
            &mut V::default(),
            V(0., -1., 0.),
        );
        if lance.energy < before {
            break;
        }
    }
    assert!((lance.energy - before + 11.).abs() < 0.001);
    let expected = 0.45 * 1.5 * lance.settings.damage.profiles[2].scale[Weapon::Lance as usize];
    assert!((lance.range.damage_level(&lance.settings.damage, 0).unwrap() - expected).abs() < 1e-5);
    let mut projector = Combat::new(Default::default(), settings.clone());
    projector.select(Weapon::Elf);
    assert!(projector.range.place(
        &range,
        &projector.settings.damage,
        V(0., 10., 10.),
        UP * -1.,
        0
    ));
    let original = projector.range.power(0).0.rate;
    for _ in 0..70 {
        projector.input(true);
        projector.tick(0.008, &range, UP, &mut V::default(), V(0., 1., 0.));
        if projector.elf.target.is_some() {
            break;
        }
    }
    assert_eq!(projector.elf.target, Some(0));
    assert_eq!(projector.elf.remaining(), Some(16));
    assert!((projector.range.power(0).0.rate - original + 2.).abs() < 0.001);
    projector.input(false);
    projector.tick(0.008, &range, UP, &mut V::default(), V(0., 1., 0.));
    assert_eq!(projector.elf.remaining(), None);
    assert!((projector.range.power(0).0.rate - original).abs() < 0.001);
    let blaster = &settings.callbacks[Weapon::Blaster as usize];
    let shot = |energy| {
        blaster
            .invoke(crate::fire::Input {
                origin: V::default(),
                aim: UP,
                ammo: 0,
                seed: 1,
                time_ms: 0,
                previous: false,
                cloaked: false,
                energy,
            })
            .unwrap()
    };
    assert!(!blaster.available(0, 5.) && shot(5.).is_none());
    assert_eq!(shot(6.).unwrap().energy, 2.5);
    let mut world = crate::collision::World::empty();
    world.insert(V(-10., -10., 0.), V(10., -10., 0.), V(0., 10., 0.));
    let mut shooter = Combat::new(Default::default(), settings.clone());
    shooter.select(Weapon::Blaster);
    for _ in 0..70 {
        shooter.input(true);
        shooter.tick(0.008, &world, UP, &mut V::default(), V(0.6, 0., -0.8));
        if shooter.status.events & crate::combat::FIRE != 0 {
            break;
        }
    }
    let reflected = shooter.status.effects[0];
    assert!(
        (reflected[4] - 60.).abs() < 0.001 && (reflected[6] - 40.).abs() < 0.001,
        "{reflected:?}"
    );
    assert_eq!(
        settings.tuning.guns[Weapon::Blaster as usize]
            .bounce
            .unwrap()
            .arming,
        0.1
    );
    let mut killed = Combat::new(Default::default(), settings.clone());
    killed.damage(10.);
    assert_eq!(killed.status.respawn, 0.375);
    assert_eq!(killed.inventory_panel.count, 3);
    assert_eq!(
        killed.inventory_panel.rows[..3]
            .iter()
            .map(|r| r.icon)
            .collect::<Vec<_>>(),
        [29, 31, 32]
    );
    assert!(!killed.advance_death(374));
    assert_eq!(killed.status.respawn, 0.001);
    assert!(!killed.advance_death(1));
    assert_eq!(killed.status.respawn, 0.);
    // Advance the clock beyond the camera callback's strict time comparison.
    killed.tick(
        0.008,
        &crate::collision::World::empty(),
        V::default(),
        &mut V::default(),
        UP,
    );
    killed.observer_trigger(0, true).unwrap();
    assert!(!killed.advance_death(8));
    killed.observer_trigger(2, true).unwrap();
    assert!(killed.advance_death(8));
    assert_eq!(settings.alarm_modes, 3);
    assert_eq!(settings.purchases.as_ref().unwrap().select(4).unwrap(), 2);
    let mut victim = Combat::new(Default::default(), settings.clone());
    victim.cloak = Some(0);
    victim.in_station = true;
    victim.damage(0.25);
    assert_eq!(victim.cloak, Some(0));
    victim.in_station = false;
    victim.damage(0.2);
    assert_eq!(victim.cloak, Some(0));
    victim.status.health = 0.66;
    victim.damage(0.25);
    assert_eq!(victim.cloak, Some(175));
    let scripts = settings.equipment.as_ref().unwrap();
    assert_eq!(
        victim.inventory_panel.rows.map(|r| r.ammo),
        [7, 0, 5, 3, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(victim.weapon_hud.reticle, Some(9));
    assert_eq!(victim.weapon_hud.frame, Some(true));
    scripts.display.menu(&mut victim.visibility, true).unwrap();
    assert!(victim.visibility.visible("weaponshud"));
    assert!(!victim.visibility.visible("ammohud"));
    scripts.display.menu(&mut victim.visibility, false).unwrap();
    assert!(!victim.visibility.visible("weaponshud"));
    assert!(victim.visibility.visible("ammohud"));
    let panel = scripts.weapons.panel(&victim.weapon_hud);
    assert_eq!(panel.textures, [26, 26, 28]);
    assert_eq!(panel.count, 10);
    assert_eq!(panel.rows[0].icon, 6);
    assert_eq!(panel.rows[3].icon, 33);
    assert_eq!(panel.rows[0].active, 1);
    assert_eq!(victim.weapon_hud.icon(), Some(6));
    assert_eq!(victim.weapon_hud.text, (victim.status.ammo + 7).to_string());
    assert!(victim.carries(crate::combat::Weapon::Chain));
    assert_eq!(
        victim
            .weapon_hud
            .list()
            .map(|(slot, _)| slot)
            .collect::<Vec<_>>(),
        [3, 4, 7, 1, 0, 5, 6, 10, 8, 9]
    );
    victim.ammo[0] = 4;
    victim.sync_hud_ammo();
    assert_eq!(victim.weapon_hud.text, "11");
    victim.ammo[1] = 42;
    victim.sync_hud_ammo();
    assert_eq!(victim.weapon_hud.text, "11");
    victim.sync_weapon_hud(false);
    assert!(victim.weapon_hud.text.is_empty() && victim.weapon_hud.icon().is_none());
    assert_eq!(victim.weapon_hud.reticle, None);
    victim.publish_pack_output(equipment::PackOutput {
        commands: vec!["setRepairReticle".into()],
        ..Default::default()
    });
    assert_eq!(victim.weapon_hud.reticle, Some(11));
    assert_eq!(victim.weapon_hud.frame, Some(false));
    victim.sync_weapon_hud(true);
    assert_eq!(victim.weapon_hud.reticle, Some(9));
    assert_eq!(victim.weapon_hud.frame, Some(true));
    assert!(scripts.quota_reached(Some(1), 15).unwrap());
    assert!(!scripts.quota_reached(Some(1), 14).unwrap());
    assert!(scripts.too_steep(V(0., 1., 0.), 45.).unwrap());
    assert_eq!(scripts.display(2).unwrap(), 11);
    assert_eq!(scripts.display(0).unwrap(), 0);
    for (pack, cost) in [(Pack::Cloak, 4.), (Pack::Jammer, 2.)] {
        let mut user = Combat::new(Default::default(), settings.clone());
        user.worn_pack = Some(pack);
        user.mount_energy_pack();
        user.toggle_energy_pack();
        assert!(user.cloak.is_none() && !user.jamming);
        assert_eq!(
            crate::PLAYER_PATHS[user.pack_icon as usize],
            if pack == Pack::Cloak {
                "textures/gui/hud_new_packshield_armed.png"
            } else {
                "textures/gui/hud_new_packsensjam_armed.png"
            }
        );
        let energy = user.energy;
        user.advance_pack(0.25, None);
        assert_eq!(user.energy, energy - cost);
        user.toggle_energy_pack();
        user.advance_pack(0.25, None);
        assert_eq!(user.energy, energy - cost);
    }
    let mut station = crate::station::Placed {
        team: 2,
        center: V::default(),
        forward: V(1., 0., 0.),
        trigger: None,
        age_ms: 0,
    };
    let field = settings.station.as_ref().unwrap().field.as_ref().unwrap();
    station.advance(field, 1);
    assert!(station.trigger.is_none());
    station.advance(field, (field.opening * 1000.).ceil() as u64);
    let trigger = station.trigger.as_ref().unwrap();
    assert!(trigger.overlaps(V(-1.8, 0., 0.), 0.));
    assert!(!trigger.overlaps(V(-0.4, 0., 0.), 0.));
    let mut world = crate::collision::World::empty();
    world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
    let mut player = Combat::new(Default::default(), settings.clone());
    player.sensor_charges = 2;
    let mut preview = equipment::Preview::default();
    let held = equipment::Scene {
        deploy: false,
        world: &world,
        combat: &player,
        stations: &[],
        pos: V::default(),
        yaw: 0.,
        pitch: 0.,
    };
    assert!(scripts
        .check(Some(SensorKind::Motion), held, &mut preview, true)
        .unwrap()
        .is_none());
    assert!(!preview.trigger);
    assert_eq!(preview.remaining(), Some(37));
    assert_eq!(preview.color, Some([123., 45., 67.]));
    let release = equipment::Scene {
        deploy: true,
        world: &world,
        combat: &player,
        stations: &[],
        pos: V::default(),
        yaw: 0.,
        pitch: 0.,
    };
    assert_eq!(
        scripts
            .check(Some(SensorKind::Motion), release, &mut preview, false)
            .unwrap()
            .unwrap()
            .err(),
        Some(crate::movement::DeployError::OutOfReach)
    );
    assert_eq!(preview.notice.line, "Edited placement.");
    assert_eq!(
        preview.notice.sound.as_deref(),
        Some("fx/misc/diagnostic_beep.wav")
    );
    player.range.side = crate::movement::CtfTeam::Two;
    let place = |kind, x| {
        scripts
            .place(
                kind,
                equipment::Scene {
                    deploy: true,
                    world: &world,
                    combat: &player,
                    stations: std::slice::from_ref(&station),
                    pos: V(x, 0., 0.),
                    yaw: 0.,
                    pitch: -0.7,
                },
            )
            .unwrap()
    };
    assert_eq!(
        place(None, 9.).err(),
        Some(crate::movement::DeployError::Obstructed)
    );
    let placed = place(None, 11.).unwrap();
    assert!(placed.removed);
    assert_eq!(placed.team, 2);
    assert_eq!(place(Some(SensorKind::Pulse), 11.).unwrap().team, 2);
    let mut deletion = scripts.deleted(1, 1, 2).unwrap();
    assert_eq!(deletion.remaining(), Some(123));
    assert_eq!(deletion.advance(123).count(), 1);
    assert_eq!(deletion.remaining(), Some(255 - 123));
    assert_eq!(
        place(Some(SensorKind::Pulse), 11.).unwrap().point,
        V(1., 2., 3.)
    );
    let shot = settings.callbacks[Weapon::Mortar as usize]
        .invoke(crate::fire::Input {
            origin: V::default(),
            aim: UP,
            ammo: 5,
            seed: 1,
            time_ms: 0,
            previous: false,
            cloaked: false,
            energy: 0.,
        })
        .unwrap()
        .unwrap();
    assert_eq!(shot.ammo, 3);
    let motion = place(Some(SensorKind::Motion), 11.).unwrap();
    assert_eq!((motion.charges, motion.removed, motion.axis), (0, true, UP));
    let mut combat = Combat::new(Default::default(), settings);
    combat.initial_favourite().unwrap();
    assert_eq!(combat.queued_loadout, 3);
    combat.queued_repair = false;
    combat.queued_loadout = 14;
    combat.resupply();
    assert_eq!(combat.ammo, [3, 0, 3, 0, 3, 0, 0, 0, 0, 0, 0]);
    assert!(!combat.carries(Weapon::Chain));
    let shop = combat.settings.purchases.as_ref().unwrap();
    let client = combat.active_client.as_deref().unwrap();
    assert_eq!(client.rows[&4].split('\t').next(), Some("EMPTY"));
    let scout = shop.validate(2, Some(client), 2).unwrap().unwrap();
    assert_eq!(scout.rows[&0].split('\t').next(), Some("Scout"));
    assert_eq!(scout.rows.len(), 7);
    assert_eq!(client.rows.len(), 8);
    combat.worn_pack = None;
    combat.supply(true);
    assert_eq!(combat.worn_pack, Some(Pack::Inventory));
    assert!(combat.ammo[0] > 3);
}

#[derive(Debug)]
pub(crate) struct MineScripts {
    pub damage: crate::script::runtime::Program,
    pub deploy: crate::script::runtime::Program,
    pub arm: crate::script::runtime::Program,
    pub check: crate::script::runtime::Program,
    pub explode: crate::script::runtime::Program,
    pub destroyed: crate::script::runtime::Program,
    pub radius: crate::script::runtime::Program,
    pub params: Vec<(&'static str, f32)>,
    pub shape: String,
    pub voices: [u32; 3],
}
impl MineScripts {
    fn read(defs: &Definitions, d: &Data, sounds: &mut Vec<StateSound>) -> Result<Self, String> {
        use crate::script::runtime::Program;
        let mut voice = |name| -> Result<u32, String> {
            sounds.push(StateSound::read(defs, name, 0, Weapon::Grenade)?);
            Ok(sounds.len() as u32)
        };
        let fx = |k| Data(defs, d.symbol(k)?).symbol("soundProfile");
        Ok(Self {
            damage: Program::datablock(defs, 7, d.1, "damageObject")?,
            deploy: Program::objects_with_deferred(
                defs,
                "deployMineCheck",
                &[("Game", 4, "DefaultGame")],
                &["aideploymine"],
            )?,
            arm: Program::load(defs, "armDeployedMine")?,
            check: Program::load(defs, "mineCheckVicinity")?,
            explode: Program::load(defs, "explodeMine")?,
            destroyed: Program::objects_with_deferred(
                defs,
                "MineDeployed::onDestroyed",
                &[],
                &["radiusexplosion"],
            )?,
            radius: crate::combat::radius::load(defs)?,
            params: [
                "armTime",
                "spacing",
                "maxDepCount",
                "maxDamage",
                "proximity",
                "damageRadius",
                "indirectDamage",
                "kickBackStrength",
                "radiusDamageType",
            ]
            .into_iter()
            .map(|k| Ok((k, d.positive(k)?)))
            .collect::<Result<_, String>>()?,
            shape: d.text("shapeFile")?.to_lowercase(),
            voices: [
                voice("MineDeploySound")?,
                voice(fx("explosion")?)?,
                voice(fx("underwaterExplosion")?)?,
            ],
        })
    }
}
