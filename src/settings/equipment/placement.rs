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
    pub removed: bool,
    pub point: V,
    pub axis: V,
}
struct Attempt<'a> {
    scene: Scene<'a>,
    host: Host,
    search: StationSearch<'a>,
    station: bool,
    reason: Option<f32>,
    messages: Vec<Vec<Val>>,
}
const SENSOR: u32 = 9;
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
        let (deployment, reach, min, slope, count) = match kind {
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
            station: kind.is_none(),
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
        let (charges, removed, point, axis) = attempt.host.finish(kind, &fields)?;
        Ok(Some(Ok(PlacedItem {
            team: quantity(&fields, SHAPE, "team")? as u8,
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
    Val::Text(format!("1 {x} {y} {z} {a} {b} {c}"))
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
        self.search.field(obj, key)
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        self.host.create(class, fields)
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        let scene = &self.scene;
        let c = scene.combat;
        match (id, name, args) {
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
                    Ok(scene
                        .world
                        .cast_tagged(start, delta)
                        .filter(|h| h.2 == 0)
                        .map_or(Num(0.), |(p, n, _)| hit(p, n)))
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
            (Some(DEPLOYED), "checkdeploypos", [Text(transform)]) => {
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
