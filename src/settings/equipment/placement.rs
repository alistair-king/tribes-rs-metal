//! Held deployment checks and release-time placement. Script methods select the tests, report
//! the reason and call onDeploy. The engine supplies spatial queries.
use super::*;
use crate::{
    collision::{World, INTERIOR, PLAYER_MASK, STATIC, TERRAIN, UP},
    combat::Combat,
    movement::{DeployError, EYE},
    station::Placed,
};
pub(crate) struct Scene<'a> {
    pub deploy: bool,
    pub world: &'a World,
    pub combat: &'a Combat,
    pub stations: &'a [Placed],
    pub pos: V,
    pub yaw: f32,
    pub pitch: f32,
}
pub(crate) struct PlacedItem {
    pub team: u8,
    pub charges: u32,
    pub turret: Option<usize>,
    pub removed: bool,
    pub point: V,
    pub axis: V,
}
struct Attempt<'a> {
    scene: Scene<'a>,
    host: Host,
    search: StationSearch<'a>,
    station: bool,
    turret: Option<usize>,
    terrain: bool,
    rotation: Option<(V, V)>,
    reason: Option<f32>,
    messages: Vec<Vec<Val>>,
}
const SENSOR: u32 = 9;
const NO_SURFACE: u32 = 97;
const SURFACE: u32 = 98;
const GAME: u32 = 99;
const OUTDOOR: u32 = 100;
const CEILING: u32 = OUTDOOR + crate::combat::turrets::DEPLOYED.len() as u32 - 1;
const FIRST_PEER: u32 = 200;
const FIRST_TURRET: u32 = 1000;
// Read only the original centred, non-pulsing deployment control.
#[derive(Debug)]
pub(crate) struct Indicator {
    pub bitmap: String,
    pub extent: [f32; 2],
    pub opacity: f32,
}
impl Indicator {
    pub(super) fn read(gui: &[&str]) -> Result<Self, String> {
        let field = super::gui_fields(gui, "HudPulsingBitmap", "deploySensor")?;
        let extent = crate::interior::vector::<2>(field("extent")?)
            .map_err(|_| "invalid indicator extent")?;
        let opacity = field("opacity")?
            .parse::<f32>()
            .map_err(|_| "invalid indicator opacity")?;
        let path = field("bitmap")?.to_ascii_lowercase();
        if !extent.iter().all(|v| (1.0..=1024.).contains(v))
            || !(0.0..=1.).contains(&opacity)
            || !path.starts_with("gui/")
            || path.contains("..")
            || field("autoCenter")? != "1"
            || field("pulse")? != "0"
        {
            return Err("unsupported deployment indicator".into());
        }
        Ok(Self {
            bitmap: format!("textures/{path}.png"),
            extent,
            opacity,
        })
    }
}

#[derive(Default, Clone)]
pub(crate) struct Preview {
    events: Events,
    handle: Option<Val>,
    sensor: Option<Val>,
    pub trigger: bool,
    pub color: Option<[f32; 3]>,
    pub notice: Notice,
}
impl Preview {
    pub fn remaining(&self) -> Option<u32> {
        self.events.remaining()
    }
    // Spend the exact delay so the next check is relative to its script deadline.
    pub fn due(&mut self, elapsed: &mut u32) -> bool {
        let Some(delay) = self.remaining() else {
            return false;
        };
        let step = delay.min(*elapsed);
        *elapsed -= step;
        self.events.advance(step).next() == Some(Action::DeployCheck)
    }
}
impl Scripts {
    #[cfg(test)]
    pub fn place(
        &self,
        kind: Option<SensorKind>,
        scene: Scene<'_>,
    ) -> Result<Result<PlacedItem, DeployError>, String> {
        self.check(kind, scene, &mut Preview::default(), false)?
            .ok_or("missing placement result".into())
    }
    pub fn check(
        &self,
        kind: Option<SensorKind>,
        scene: Scene<'_>,
        preview: &mut Preview,
        activate: bool,
    ) -> Result<Option<Result<PlacedItem, DeployError>>, String> {
        let c = scene.combat;
        let team = c.range.team(None);
        let mut fields = Fields::default();
        let turret = c.worn_pack.and_then(super::super::Pack::turret);
        let (deployment, reach, min, slope, count) = if let Some(k) = turret {
            // An obstruction can leave surface unset even when the longer
            // terrain/interior ray succeeds. getClassName then returns empty.
            fields.put(DATA, "surface", Val::Object(NO_SURFACE));
            fields.put(DATA, "flatMaxDeployDis", Val::Empty);
            let dep = &self.turrets[k];
            let [max, min, slope] = dep.placement;
            (
                dep,
                max,
                min,
                slope,
                c.deployed_turrets
                    .iter()
                    .filter(|t| t.intact(c) && t.team == team && (t.model == 0) == (k == 0))
                    .count(),
            )
        } else {
            match kind {
                Some(k) => {
                    let i = k as usize;
                    let cfg = c.settings.sensor_packs[i]
                        .as_ref()
                        .ok_or("missing sensor")?;
                    fields.put(DATA, "flatMaxDeployDis", Val::Empty);
                    (
                        &self.sensors[i].deploy,
                        cfg.reach,
                        cfg.clearance,
                        cfg.slope,
                        c.sensors[i]
                            .iter()
                            .filter(|s| s.team == team && s.intact())
                            .count(),
                    )
                }
                None => {
                    let cfg = c
                        .settings
                        .station
                        .as_ref()
                        .and_then(|s| s.field.as_ref())
                        .ok_or("missing station")?;
                    fields.put(DATA, "flatMaxDeployDis", Val::Num(cfg.flat_reach));
                    fields.put(DATA, "flatMinDeployDis", Val::Num(cfg.clearance[0]));
                    (
                        &self.station,
                        cfg.reach,
                        cfg.clearance[1],
                        cfg.slope,
                        scene.stations.iter().filter(|s| s.team == team).count(),
                    )
                }
            }
        };
        fields.put(DATA, "maxDeployDis", Val::Num(reach));
        fields.put(DATA, "minDeployDis", Val::Num(min));
        fields.put(DATA, "maxDepSlope", Val::Num(slope));
        fields.put(DATA, "item", Val::Text(deployment.item.clone()));
        fields.put(DATA, "deployed", Val::Object(DEPLOYED));
        fields.put(DATA, "deploySound", Val::Object(DATA));
        fields.put(DEPLOYED, "className", Val::Text(deployment.class.clone()));
        fields.put(DEPLOYED, "rechargeRate", Val::Num(deployment.recharge));
        fields.put(PLAYER, "client", Val::Object(CLIENT));
        fields.put(PLAYER, "deploySensors", Val::Num(c.sensor_charges as f32));
        fields.put(PLAYER, "team", Val::Num(team.into()));
        fields.put(CLIENT, "team", Val::Num(team.into()));
        fields.put(
            CLIENT,
            "deployPack",
            Val::Num(u8::from(scene.deploy) as f32),
        );
        fields.put(
            PLAYER,
            "deploySensor",
            preview.sensor.clone().unwrap_or(Val::Empty),
        );
        fields.put(
            PLAYER,
            "deployCheckThread",
            preview.handle.clone().unwrap_or(Val::Empty),
        );
        let mut attempt = Attempt {
            search: StationSearch {
                stations: scene.stations,
                found: Vec::new(),
            },
            host: Host {
                slot: self.slot,
                events: preview.events.clone(),
                trigger: activate || preview.trigger,
                yaw: scene.yaw,
                count: count as u32,
                ..Default::default()
            },
            scene,
            turret,
            terrain: false,
            rotation: None,
            station: kind.is_none() && turret.is_none(),
            reason: None,
            messages: Vec::new(),
        };
        let entry = if activate {
            &deployment.activate
        } else {
            &deployment.validate
        };
        entry.run(
            &mut attempt,
            &mut fields,
            &[Val::Object(DATA), Val::Object(PLAYER), Val::Num(self.slot)],
        )?;
        let mut staged = Preview {
            events: std::mem::take(&mut attempt.host.events),
            handle: fields.get(PLAYER, "deployCheckThread").cloned(),
            sensor: fields.get(PLAYER, "deploySensor").cloned(),
            trigger: attempt.host.trigger,
            color: preview.color,
            notice: Default::default(),
        };
        for message in &attempt.messages {
            self.feedback.dispatch(&mut staged, message)?;
        }
        if !attempt.scene.deploy {
            if attempt.host.created || attempt.host.removed {
                return Err("preview changed inventory".into());
            }
            *preview = staged;
            return Ok(None);
        }
        if !attempt.host.created {
            let reason = attempt.reason.ok_or("placement did not report a result")?;
            preview.notice = staged.notice;
            return Ok(Some(Err(if reason == deployment.limit {
                DeployError::Limit
            } else if reason == deployment.missing {
                DeployError::OutOfReach
            } else {
                DeployError::Obstructed
            })));
        }
        let (charges, removed, point, axis) = if let Some((point, axis)) = attempt.rotation {
            if !attempt.host.created
                || !attempt.host.added
                || !attempt.host.started
                || !attempt.host.removed
            {
                return Err("incomplete turret deployment".into());
            }
            (0, true, point, axis)
        } else {
            attempt.host.finish(kind, &fields)?
        };
        Ok(Some(Ok(PlacedItem {
            team: quantity(&fields, SHAPE, "team")? as u8,
            turret: attempt.turret,
            charges,
            removed,
            point,
            axis,
        })))
    }
}
fn point(s: &str) -> Result<V, String> {
    let [x, y, z] = crate::interior::vector(s).map_err(|_| "invalid placement vector")?;
    Ok(V(x, y, z))
}
fn hit(V(x, y, z): V, V(a, b, c): V) -> Val {
    Val::Ray(SURFACE, V(x, y, z), V(a, b, c))
}
impl Native for Attempt<'_> {
    fn script_call(&mut self, name: &str, args: &[Val]) {
        if name == "deployables::displayerrormsg" {
            if let Some(Val::Num(n)) = args.get(3) {
                self.reason = Some(*n);
            }
        }
    }
    fn lookup(&self, name: &str) -> Result<Val, String> {
        if matches!(name, "terrainblock" | "interiorinstance") {
            return Ok(Val::Text(name.into()));
        }
        if name == "game" {
            return Ok(Val::Object(GAME));
        }
        if let Some(i) = crate::combat::turrets::DEPLOYED
            .iter()
            .position(|v| v.eq_ignore_ascii_case(name))
        {
            return Ok(Val::Object(OUTDOOR + i as u32));
        }
        if let Some(mask) = crate::collision::type_mask(name) {
            Ok(Val::Num(mask as f32))
        } else if name == "deployedstationinventory" {
            self.search.lookup(name)
        } else {
            self.host.lookup(name)
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        if *obj == Val::Object(DATA) && matches!(key, "surface" | "surfacept" | "surfacenrm") {
            return Ok(Val::Empty);
        }
        if let Val::Object(id) = *obj {
            if (FIRST_PEER..FIRST_TURRET).contains(&id) && key == "team" {
                return Ok(Val::Num(
                    self.scene
                        .combat
                        .range
                        .team(Some((id - FIRST_PEER) as usize))
                        .into(),
                ));
            }
            if id == GAME && key == "numteams" {
                return Ok(Val::Num(2.));
            }
            if (OUTDOOR..=CEILING).contains(&id) && key == "classname" {
                return Ok(Val::Text("DeployedTurret".into()));
            }
            if id >= FIRST_TURRET && key == "team" {
                return Ok(Val::Num(
                    self.scene
                        .combat
                        .deployed_turrets
                        .get((id - FIRST_TURRET) as usize)
                        .ok_or("unknown deployed turret")?
                        .team as f32,
                ));
            }
        }
        self.search.field(obj, key)
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        let mut fields = fields;
        if let Some(Val::Object(id @ OUTDOOR..=CEILING)) = fields.get("datablock") {
            self.turret = Some((*id - OUTDOOR) as usize);
            fields.insert("datablock", Val::Object(DEPLOYED));
        }
        self.host.create(class, fields)
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        let scene = &self.scene;
        let c = scene.combat;
        match (id, name, args) {
            // serverPlay3D broadcasts to all clients counted by
            // countTurretsAllowed. The local listener mixes the cue once.
            (Some(peer), "play3d", [_, _]) if (FIRST_PEER..FIRST_TURRET).contains(&peer) => {
                Ok(Empty)
            }
            (None, "clientgroup.getcount", []) => Ok(Num((c.range.roster().len() + 1) as f32)),
            (None, "clientgroup.getobject", [Num(i)])
                if *i >= 1. && *i <= c.range.roster().len() as f32 =>
            {
                Ok(Object(FIRST_PEER + (*i as u32 - 1)))
            }
            (Some(NO_SURFACE), "getclassname", []) => Ok(Empty),
            (Some(SURFACE), "getclassname", []) if self.turret.is_some() => Ok(Text(
                if self.terrain {
                    "TerrainBlock"
                } else {
                    "InteriorInstance"
                }
                .into(),
            )),
            (Some(DEPLOYED | OUTDOOR..=CEILING), "getdeploytransform", [Text(p), Text(n)]) => {
                Ok(Text(format!("{p} {n} 0")))
            }
            (Some(SHAPE), "setdeployrotation", [Text(p), Text(n)]) => {
                self.rotation = Some((point(p)?, point(n)?));
                self.host.transform = Some(format!("{p} {n} 0"));
                Ok(Empty)
            }
            (
                Some(DEPLOYED | OUTDOOR..=CEILING),
                "checkdeploypurchase",
                [Text(x), Num(radius), Num(mask)],
            ) => {
                let [x, y, z, a, b, d, _] =
                    crate::interior::vector(x).map_err(|_| "invalid footprint")?;
                let p = V(x, y, z);
                let n = V(a, b, d);
                let u = n.cross(if d.abs() > 0.9 { V(1., 0., 0.) } else { UP });
                let u = u * (radius / u.length().max(1e-6));
                let v = n.cross(u);
                let ok = [u, v, u * (-1.), v * (-1.)].iter().all(|r| {
                    scene
                        .world
                        .cast_masked(p + *r + n * 0.1, n * (-0.2), 0, *mask as u32)
                        .is_some()
                });
                Ok(Num(u8::from(ok) as f32))
            }
            (Some(i), "getdatablock", []) if i >= FIRST_TURRET => Ok(Object(
                OUTDOOR
                    + c.deployed_turrets
                        .get((i - FIRST_TURRET) as usize)
                        .ok_or("unknown deployed turret")?
                        .model as u32,
            )),
            (Some(i), "gettransform", []) if i >= FIRST_TURRET => Ok(Text(format!(
                "{} 0 0 1 0",
                vector(
                    c.deployed_turrets
                        .get((i - FIRST_TURRET) as usize)
                        .ok_or("unknown deployed turret")?
                        .point
                )
                .text()?
            ))),
            // These datablock symbols resolve to object handles in lookup.
            // Return the same value for script comparisons against getName().
            (Some(i @ OUTDOOR..=CEILING), "getname", []) => Ok(Object(i)),
            (Some(DATA), "schedule", [Num(ms), Text(method), Object(PLAYER), Num(slot)])
                if *slot == self.host.slot
                    && method.eq_ignore_ascii_case("testInvalidDeployConditions") =>
            {
                if self.host.events.next().is_some() {
                    return Err("duplicate deployment check".into());
                }
                self.host.events.schedule(*ms, Action::DeployCheck)
            }
            (None, "messageclient", [Object(CLIENT), Text(_), ..]) => {
                self.messages.push(args.to_vec());
                Ok(Empty)
            }
            (Some(PLAYER), "getmountedimage", [Num(slot)]) if *slot == self.host.slot => {
                Ok(Object(DATA))
            }
            (Some(PLAYER), "geteyevector", []) => {
                let (s, co) = scene.yaw.sin_cos();
                let (z, h) = scene.pitch.sin_cos();
                Ok(vector(V(s * h, co * h, z)))
            }
            (Some(PLAYER), "geteyetransform" | "gettransform", []) => {
                let V(x, y, z) = scene.pos;
                let height = if name == "geteyetransform" {
                    z + EYE
                } else {
                    z
                };
                Ok(Text(format!("{x} {y} {height} 0 0 1 {}", scene.yaw)))
            }
            (None, "containerraycast", [Text(start), Text(end), Num(mask), _]) => {
                let start = point(start)?;
                let delta = point(end)? - start;
                if *mask == -1. {
                    Ok(c.sweep(scene.world, start, delta, None, None)
                        .map_or(Num(0.), |h| hit(h.point, h.normal)))
                } else if *mask as u32 == TERRAIN | INTERIOR {
                    let found = scene.world.cast_masked(start, delta, 0, TERRAIN | INTERIOR);
                    self.terrain = found.is_some()
                        && found == scene.world.cast_masked(start, delta, 0, TERRAIN);
                    Ok(found.map_or(Num(0.), |(p, n, _)| hit(p, n)))
                } else {
                    Err("unsupported ray mask".into())
                }
            }
            (None, "initcontainerradiussearch", [p, Num(radius), Num(mask)]) => {
                self.search.found.clear();
                if matches!(p, Empty) {
                    return Ok(Empty);
                }
                let center = point(&p.text()?)?;
                let mask = *mask as u32;
                if mask & STATIC != 0 {
                    self.search.stations_in_range(center, *radius);
                    for (i, t) in c.deployed_turrets.iter().enumerate() {
                        if t.intact(c) && (t.point - center).length() < *radius {
                            self.search.found.push(FIRST_TURRET + i as u32);
                        }
                    }
                    if mask != STATIC
                        && c.sensors
                            .iter()
                            .flatten()
                            .any(|s| s.intact() && (s.point - center).length() < *radius)
                    {
                        self.search.found.push(SENSOR);
                    }
                }
                if mask & PLAYER_MASK != 0 {
                    let profile = c.settings.damage.profiles[c.player_profile].size;
                    let d = center - scene.pos;
                    if d.0.hypot(d.1) < profile.0 * 0.5 + radius
                        && (-radius..profile.2 + radius).contains(&d.2)
                    {
                        self.search.found.push(PLAYER);
                    }
                }
                Ok(Empty)
            }
            (None, "containersearchnext", []) | (Some(DEPLOYED), "getname", []) => {
                self.search.call(id, name, args)
            }
            (Some(station), "getdatablock", []) if station >= FIRST_STATION => {
                self.search.call(id, name, args)
            }
            (Some(DEPLOYED | OUTDOOR..=CEILING), "checkdeploypos", [Text(transform)]) => {
                let [x, y, z, _, _, _, _] = crate::interior::vector(transform)
                    .map_err(|_| "invalid deployment transform")?;
                let clear =
                    !self.station || scene.world.cast(V(x, y, z) + UP * 0.1, UP * 2.).is_none();
                Ok(Num(u8::from(clear) as f32))
            }
            _ => self.host.call(id, name, args),
        }
    }
}
