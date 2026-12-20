//! Offline mission readiness and deferred vehicle deployment.
pub(crate) mod deploy;
use crate::script::{
    runtime::{Fields, Native, Program, Val},
    Definitions,
};
use Val::*;

const GROUP: u32 = 0x4000;
const CLIENT: u32 = 0x4001;
const GAME: u32 = 0x4002;
const DATA: u32 = 0x4003;

#[derive(Debug)]
pub(crate) struct Start {
    pub voices: std::collections::BTreeMap<String, u32>,
    check: Program,
    deploy: Program,
    create: crate::station::trigger::Mobile,
    end: [Program; 2],
    shutdown: std::collections::BTreeMap<String, (Program, Fields)>,
    duration: [u32; 2],
    slots: Vec<crate::Shape>,
    models: std::collections::BTreeMap<String, String>,
    data: Fields,
}

#[derive(Debug, Default)]
pub(crate) struct Ready {
    pub warmup: Option<f32>,
    pub started: bool,
    pub deployments: Vec<Deploy>,
    count: usize,
}

#[derive(Debug)]
pub(crate) struct Deploy {
    pub index: usize,
    pub delay: u32,
    pub args: [Val; 2],
}

impl Start {
    pub fn load(
        defs: &Definitions,
        inv: &crate::Inventory,
        sounds: &mut Vec<super::StateSound>,
    ) -> Result<Self, String> {
        let file = super::Data(defs, "MobileBaseVehicle")
            .text("shapeFile")?
            .to_ascii_lowercase();
        let slots = crate::shape::vehicle_mounts(inv, &file).map_err(|e| e.to_string())?;
        let mut models = std::collections::BTreeMap::new();
        let mut shutdown = std::collections::BTreeMap::new();
        for name in ["MobileInvStation", "MobileTurretBase"] {
            let mut fields = Fields::default();
            crate::station::trigger::Trigger::data(defs, name, deploy::STATION_DATA, &mut fields)?;
            shutdown.insert(
                name.to_ascii_lowercase(),
                (
                    Program::datablock_with_deferred(
                        defs,
                        deploy::STATION_DATA,
                        name,
                        "onLosePowerDisabled",
                        &[
                            "servercmdresetcontrolobject",
                            ".endrepairing",
                            ".selectweaponimage",
                        ],
                    )?,
                    fields,
                ),
            );
            models.insert(
                name.to_ascii_lowercase(),
                super::Data(defs, name)
                    .text("shapeFile")?
                    .to_ascii_lowercase(),
            );
        }
        let mut data = Fields::default();
        for (key, value) in &defs.survey.blocks["mobilebasevehicle"][0].fields {
            if key.starts_with("stationpoints[") {
                let crate::script::Value::Text(point) = value else {
                    return Err("bad station point".into());
                };
                data.put(1, key, Text(point.clone()));
            }
        }
        let duration = |path: &str| -> Result<u32, String> {
            let bytes = inv
                .asset(&format!("shapes/{path}"))
                .map_err(|e| e.to_string())?;
            Ok((crate::shape::station_duration(bytes, b"Deploy")
                .map_err(|e| format!("{path}: {e}"))?
                * 1000.)
                .round() as u32)
        };
        let activation = crate::station::callback::sound(defs, "MobileInvStation")?;
        let mut voices = std::collections::BTreeMap::new();
        for name in [
            "MobileBaseDeploySound",
            "MobileBaseStationDeploySound",
            "MobileBaseTurretDeploySound",
            &activation,
        ] {
            let sound = super::StateSound::read(defs, name, 0, crate::combat::Weapon::Disc)?;
            if sound.looping {
                return Err(format!("expected one-shot for {name}"));
            }
            inv.asset(&sound.path).map_err(|e| e.to_string())?;
            sounds.push(sound);
            voices.insert(name.to_ascii_lowercase(), sounds.len() as u32);
        }
        Ok(Self {
            voices,
            duration: [duration(&file)?, duration(&models["mobileinvstation"])?],
            shutdown,
            create: crate::station::trigger::Mobile::read(defs)?,
            end: [
                Program::datablock(defs, 1, "MobileBaseVehicle", "onEndSequence")?,
                Program::datablock(
                    defs,
                    deploy::STATION_DATA,
                    "MobileInvStation",
                    "onEndSequence",
                )?,
            ],
            check: Program::objects_with_deferred(
                defs,
                "checkMissionStart",
                &[
                    ("ClientGroup", GROUP, "SimGroup"),
                    ("Game", GAME, "DefaultGame"),
                ],
                &["countdown", ".startmatch"],
            )?,
            deploy: Program::datablock_with_deferred(
                defs,
                1,
                "MobileBaseVehicle",
                "vehicleDeploy",
                &["messageclient"],
            )?,
            slots,
            models,
            data,
        })
    }
    pub fn run(&self, fields: &mut Fields, count: usize) -> Result<Ready, String> {
        let mut ready = Ready {
            count,
            ..Default::default()
        };
        fields.global("$CurrentMissionType", Text("Practice".into()));
        fields.put(CLIENT, "isReady", Num(1.));
        self.check.run(&mut ready, fields, &[])?;
        Ok(ready)
    }
}
impl Native for Ready {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(GROUP), "getcount", []) => return Ok(Num(1.)),
            (Some(GROUP), "getobject", [Num(0.)]) => return Ok(Object(CLIENT)),
            (None, "countdown", [Num(ms)]) if *ms >= 0. && ms.is_finite() => {
                self.warmup = Some(*ms)
            }
            (Some(GAME), "startmatch", []) => self.started = true,
            (Some(obj), "getdatablock", []) if (3..3 + self.count as u32).contains(&obj) => {
                return Ok(Object(DATA + obj))
            }
            (Some(data), "schedule", [Num(ms), Text(method), Object(obj), player, force])
                if method.eq_ignore_ascii_case("vehicleDeploy")
                    && (3..3 + self.count as u32).contains(obj)
                    && data == DATA + obj
                    && (0. ..=60000.).contains(ms) =>
            {
                self.deployments.push(Deploy {
                    index: *obj as usize - 3,
                    delay: *ms as u32,
                    args: [player.clone(), force.clone()],
                });
                return Ok(Num(self.deployments.len() as f32));
            }
            _ => return Err(format!("unbound mission call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
