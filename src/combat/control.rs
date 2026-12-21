//! Synchronous offline commander-map requests. The server script decides
//! whether a request changes control. Publish only after the client responds.
use super::{camera::Mounted, Combat, V};
use crate::script::{
    runtime::{Fields, Native, Program, Val},
    Definitions,
};
use std::collections::BTreeMap;
const CLIENT: u32 = 1;
const PLAYER: u32 = 2;
const CAMERA: u32 = 3;
const DATA: u32 = 4;
const BARREL: u32 = 5;
const OBSERVER: u32 = 6;
const IMAGE: u32 = 7;
const ACTION: u32 = 8;
const TREE: u32 = 9;
const SHAPE: u32 = 8192;
const TURRET: u32 = 32;
#[derive(Debug)]
pub(crate) struct Scripts {
    request: Program,
    server: Program,
    response: Program,
    escape: Program,
    release: Program,
    reset: Program,
    allowed: bool,
    fov: f32,
    rates: [f32; 2],
    limits: [f32; 2],
}
impl Scripts {
    pub fn read(
        defs: &Definitions,
        allowed: bool,
        fov: f32,
        rates: [f32; 2],
        limits: [f32; 2],
    ) -> Result<Self, String> {
        if limits[0] > limits[1] {
            return Err("inverted camera tilt limits".into());
        }
        let client = |name| {
            Program::objects_with_deferred(
                defs,
                name,
                &[
                    ("CommanderTV", 10, "GuiControl"),
                    ("CommanderMapGui", 11, "GuiControl"),
                    ("ControlActionMap", ACTION, "ActionMap"),
                ],
                &["clientcmdsethudmode", "addmessagehudline"],
            )
        };
        Ok(Self {
            request: Program::load(defs, "CommanderTree::controlObject")?,
            server: Program::load(defs, "serverCmdControlObject")?,
            response: client("clientCmdControlObjectResponse")?,
            escape: Program::load(defs, "processControlObjectEscape")?,
            release: Program::objects_with_deferred(
                defs,
                "serverCmdResetControlObject",
                &[],
                &[".setweaponshudactive"],
            )?,
            reset: client("clientCmdControlObjectReset")?,
            allowed,
            fov,
            rates: rates.map(f32::to_radians),
            limits: [
                (90. - limits[1]).to_radians(),
                (90. - limits[0]).to_radians(),
            ],
        })
    }
}
#[derive(Clone, Default)]
pub(crate) struct Remote {
    pub index: Option<usize>,
    pending: [f32; 2],
    fields: Fields,
    map: bool,
}
struct Host<'a> {
    team: u8,
    target: Option<&'a Mounted>,
    id: u32,
    active: bool,
    alive: bool,
    unarmed: bool,
    server: Option<Vec<Val>>,
    client: Vec<Vec<Val>>,
    control: Option<u32>,
    map: bool,
    notice: String,
    hud: Vec<Val>,
    restore: Option<Val>,
}
impl Native for Host<'_> {
    fn lookup(&self, k: &str) -> Result<Val, String> {
        use Val::*;
        match k {
            "$matchstarted" => Ok(Num(1.)),
            "$typemasks::shapebaseobjecttype" => Ok(Num(SHAPE as f32)),
            "$typemasks::turretobjecttype" => Ok(Num(TURRET as f32)),
            // The stock escape callback misspells ServerResponseTimeout. Its
            // fallback is cancelled by the synchronous reply before the next tick.
            "$scheduledescapetask" | "$serverresonsetimeout" | "$playeriscontrollingobject" => {
                Ok(Empty)
            }
            "clientcmdcontrolobjectreset" | "keyboard" | "escape" | "playgui" => Ok(Text(k.into())),
            _ => Err(format!("unknown camera control variable {k}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if class.text()?.eq_ignore_ascii_case("actionmap")
            && fields.get("__name") == Some(&Val::Object(ACTION))
        {
            self.map = true;
            Ok(Val::Object(ACTION))
        } else {
            Err(format!("unsupported control object {class:?} {fields:?}"))
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "commandtoserver", _) => self.server = Some(args.to_vec()),
            (None, "commandtoclient", [Object(CLIENT), rest @ ..]) => {
                self.client.push(rest.to_vec())
            }
            (None, "gettargetobject", [Num(n)]) if *n == self.id as f32 => {
                return Ok(if self.target.is_some() {
                    Object(CAMERA)
                } else {
                    Num(-1.)
                })
            }
            (Some(CAMERA), "gettype", []) => return Ok(Num((SHAPE | TURRET) as f32)),
            (Some(CAMERA), "getdatablock", []) => return Ok(Object(DATA)),
            (Some(CAMERA), "getdamagestate", []) => return Ok(Text("Enabled".into())),
            (Some(CAMERA), "ispowered", []) => {
                return Ok(Num(u8::from(self.target.is_some_and(|t| t.powered)) as f32))
            }
            (Some(CAMERA), "getcontrollingclient", []) => {
                return Ok(if self.active { Object(CLIENT) } else { Num(0.) })
            }
            (None, "gettargetsensorgroup", [Num(n)]) if *n == self.id as f32 => {
                return Ok(Num(
                    self.target.and_then(|t| t.sensor_group).unwrap_or(0) as f32
                ))
            }
            (Some(CLIENT), "getsensorgroup", []) => return Ok(Num(self.team.into())),
            (Some(PLAYER), "ismounted" | "ispilot" | "isweaponoperator", []) => return Ok(Num(0.)),
            (Some(PLAYER), "isdestroyed", []) => return Ok(Num(u8::from(!self.alive) as f32)),
            (Some(CLIENT), "setcontrolobject", [Object(obj)]) => self.control = Some(*obj),
            (Some(CAMERA), "getmountedimage", [Num(0.)]) => return Ok(Object(BARREL)),
            (Some(BARREL), "getname", []) => {
                return Ok(Text(self.target.ok_or("missing camera")?.barrel.clone()))
            }
            (None, "isobject", [v]) => {
                return Ok(Num(u8::from(match v {
                    Object(ACTION) => self.map,
                    Object(_) => true,
                    _ => false,
                }) as f32))
            }
            (None, "addtaggedstring", [t]) => return Ok(t.clone()),
            (Some(ACTION), "bindcmd", [Text(_), Text(_), Text(cmd), _])
                if cmd.eq_ignore_ascii_case("processControlObjectEscape();") => {}
            (None, "clientcmdsethudmode", _) => self.hud = args.to_vec(),
            (None, "canvas.setcontent", _) => {}
            (None, "addmessagehudline", [Text(line)]) => {
                self.notice = line.replace("\u{3}", "").replace('\r', "")
            }
            (None, "schedule", [_, Num(0.), Text(method)])
                if method.eq_ignore_ascii_case("clientcmdcontrolobjectreset") =>
            {
                return Ok(Num(1.))
            }
            (None, "cancel", [Num(1.)]) => {}
            (Some(ACTION), "delete", []) => self.map = false,
            (Some(PLAYER), "getmountedimage", [Num(0.)]) => {
                return Ok(if self.unarmed { Empty } else { Object(IMAGE) })
            }
            (Some(CLIENT), "setweaponshudactive", [item]) => self.restore = Some(item.clone()),
            _ => {
                return Err(format!(
                    "unsupported camera control call {id:?}.{name} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}
impl Combat {
    fn control_request(&mut self, index: Option<usize>) -> Result<(), String> {
        use Val::*;
        let s = &self
            .settings
            .grenade
            .as_ref()
            .ok_or("missing camera scripts")?
            .control;
        let mut next = self.remote.clone();
        let mut h = Host {
            team: self.range.team(None),
            target: index.and_then(|i| self.grenades.cameras.get(i)),
            id: index.map_or(0, |i| i as u32 + 1),
            active: index == self.remote.index,
            alive: self.status.health > 0.,
            unarmed: self.unarmed,
            server: None,
            client: vec![],
            control: None,
            map: next.map,
            notice: String::new(),
            hud: vec![],
            restore: None,
        };
        let f = &mut next.fields;
        f.put(
            CLIENT,
            "player",
            if h.alive { Object(PLAYER) } else { Num(0.) },
        );
        f.put(CLIENT, "camera", Object(OBSERVER));
        f.put(CLIENT, "comcam", Empty);
        f.put(IMAGE, "item", Text(self.status.weapon.item().into()));
        f.put(DATA, "cancontrol", Num(u8::from(s.allowed) as f32));
        f.put(11, "open", Num(0.));
        if index.is_some() {
            let id = h.id;
            s.request.run(&mut h, f, &[Object(TREE), Num(id as f32)])?;
        } else {
            s.escape.run(&mut h, f, &[])?;
        }
        match h.server.take().as_deref() {
            Some([Text(cmd), target]) if cmd.eq_ignore_ascii_case("ControlObject") => {
                s.server.run(&mut h, f, &[Object(CLIENT), target.clone()])?
            }
            Some([Text(cmd)]) if cmd.eq_ignore_ascii_case("ResetControlObject") => {
                s.release.run(&mut h, f, &[Object(CLIENT)])?
            }
            other => return Err(format!("unexpected camera request {other:?}")),
        };
        for packet in std::mem::take(&mut h.client) {
            let Some((Text(cmd), args)) = packet.split_first() else {
                return Err("missing camera reply".into());
            };
            match cmd.to_ascii_lowercase().as_str() {
                "controlobjectresponse" | "controlobjectresonse" => {
                    s.response.run(&mut h, f, args)?;
                }
                "controlobjectreset" => {
                    s.reset.run(&mut h, f, args)?;
                }
                "removereticle" => {}
                _ => return Err(format!("unknown camera command {cmd}")),
            }
        }
        if !h.notice.is_empty() {
            self.pack_notice.line = h.notice;
        }
        if let Some(obj) = h.control {
            let controlling = f
                .global_value("$PlayerIsControllingObject")
                .is_some_and(Val::truth);
            if controlling != (obj == CAMERA) || h.map != controlling {
                return Err("inconsistent camera acknowledgement".into());
            }
            if h.alive {
                if let Some(e) = &self.settings.equipment {
                    let mut visibility = e.display.enter_args(&h.hud)?;
                    if !controlling {
                        e.icons.select(self.worn_pack, &mut visibility)?;
                        if let Some(item) = h.restore {
                            e.weapons.restore_active(item, &mut self.weapon_hud)?;
                        }
                    }
                    self.visibility = visibility;
                }
            }
            next.pending = [0.; 2];
            next.map = h.map;
            next.index = if controlling { index } else { None };
            self.remote = next;
        }
        Ok(())
    }
    pub fn camera_view(
        &mut self,
        dt: f32,
        delta: [f32; 2],
        eye: [f32; 3],
        geometry: [f32; 2],
    ) -> Option<(u32, [f32; 6])> {
        let i = self.remote.index?;
        let cam = self.grenades.cameras.get_mut(i)?;
        let s = &self.settings.grenade.as_ref()?.control;
        let n = cam.body.normal;
        let [x, y, z] = eye;
        let toward = V(x, y, z) - cam.body.point;
        let angles = cam.angles.get_or_insert_with(|| {
            let d = if n.2.abs() > 0.8 { toward } else { n };
            [d.0.atan2(d.1), d.2.atan2(d.0.hypot(d.1))]
        });
        let [yaw, pitch] = turn(
            angles,
            &mut self.remote.pending,
            delta,
            dt,
            s.rates,
            s.limits,
        );
        let V(a, b, c) = lens_position(cam.body.point, n, [yaw, pitch], geometry);
        Some((i as u32 + 1, [a, b, c, yaw, pitch, s.fov]))
    }
    pub fn camera_command(&mut self, release: bool) -> Result<(), String> {
        let count = self.grenades.cameras.len();
        let current = self.remote.index;
        if current.is_some() {
            self.control_request(None)?;
        }
        if !release && (count > 1 || current.is_none()) {
            self.control_request(Some(
                current.map_or(count.saturating_sub(1), |i| (i + 1) % count),
            ))?;
        }
        Ok(())
    }
}
#[test]
#[ignore = "local game"]
fn remote_camera_control() {
    let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let mut c = Combat::new(Default::default(), s);
    c.camera_command(false).unwrap();
    assert_eq!(c.remote.index, None);
    assert!(
        c.pack_notice.line.contains("failed to find"),
        "{}",
        c.pack_notice.line
    );
    c.grenades.cameras.push(Mounted {
        body: super::sensors::Sensor::new(
            V::default(),
            super::UP,
            c.settings.grenade.as_ref().unwrap().camera_hull.clone(),
        ),
        angles: None,
        powered: true,
        barrel: "DeployableCameraBarrel".into(),
        sensor_group: Some(1),
    });
    c.grenades.cameras[0].powered = false;
    c.camera_command(false).unwrap();
    assert!(c.remote.index.is_none() && c.pack_notice.line.contains("not powered"));
    c.grenades.cameras[0].powered = true;
    c.grenades.cameras[0].sensor_group = Some(2);
    c.camera_command(false).unwrap();
    assert!(c.remote.index.is_none() && c.pack_notice.line.contains("enemy"));
    c.grenades.cameras[0].sensor_group = Some(1);
    c.camera_command(false).unwrap();
    assert_eq!(c.remote.index, Some(0));
    assert!(!c.visibility.visible("retcenterhud"));
    let (_, view) = c
        .camera_view(0.1, [0.1, 0.], [0., 5., 0.], [0.1, 0.16])
        .unwrap();
    assert_eq!(view[5], 150.);
    assert_eq!(view[3], 0.1);
    c.camera_command(true).unwrap();
    assert!(c.visibility.visible("retcenterhud"));
    assert_eq!(c.remote.index, None);
    assert!(!c.remote.map);
    assert!(!c
        .remote
        .fields
        .global_value("$ScheduledEscapeTask")
        .unwrap()
        .truth());
    c.grenades.cameras.push(Mounted {
        body: super::sensors::Sensor::new(
            V(3., 2., 1.),
            super::UP,
            c.settings.grenade.as_ref().unwrap().camera_hull.clone(),
        ),
        angles: None,
        powered: true,
        barrel: "DeployableCameraBarrel".into(),
        sensor_group: Some(1),
    });
    c.camera_command(false).unwrap();
    assert_eq!(c.remote.index, Some(1));
    c.camera_command(false).unwrap();
    assert_eq!(c.remote.index, Some(0));
    assert_eq!(
        c.camera_view(0., [0.; 2], [0.; 3], [0.1, 0.16]).unwrap().1,
        view
    );
    c.status.health = 0.;
    c.camera_command(true).unwrap();
    assert_eq!(c.remote.index, None);
    c.camera_command(false).unwrap();
    assert!(c.remote.index.is_none() && c.pack_notice.line.contains("dead people"));
}

fn turn(
    angles: &mut [f32; 2],
    pending: &mut [f32; 2],
    delta: [f32; 2],
    dt: f32,
    rates: [f32; 2],
    limits: [f32; 2],
) -> [f32; 2] {
    for k in 0..2 {
        let max = rates[k] * dt.clamp(0., 0.1);
        // Consume each mouse delta once and cap the backlog after a large swipe.
        pending[k] = (pending[k] + delta[k]).clamp(-rates[k] * 0.25, rates[k] * 0.25);
        let step = pending[k].clamp(-max, max);
        angles[k] += step;
        pending[k] -= step;
    }
    let pitch = angles[1].clamp(limits[0], limits[1]);
    if pitch != angles[1] {
        pending[1] = 0.;
        angles[1] = pitch;
    }
    *angles
}
fn lens_position(p: V, n: V, [yaw, pitch]: [f32; 2], [pivot, lens]: [f32; 2]) -> V {
    let (sn, cs) = yaw.sin_cos();
    let (v, h) = pitch.sin_cos();
    let direction = V(sn * h, cs * h, v);
    // Allow clearance for the corners of the remote view's 150-degree near plane.
    let forward = direction * lens;
    let depth = pivot + forward.dot(n);
    p + n * (pivot + (0.10 - depth).max(0.)) + forward
}
#[test]
fn pan_limits_follow_elapsed_time_and_release_at_the_stop() {
    let mut angles = [0.; 2];
    let mut pending = [0.; 2];
    for step in 0..4 {
        let delta = if step == 0 { [0.2, 1.] } else { [0., 0.] };
        turn(
            &mut angles,
            &mut pending,
            delta,
            0.05,
            [1., 2.],
            [-0.15, 0.15],
        );
    }
    assert_eq!(angles, [0.2, 0.15]);
    turn(
        &mut angles,
        &mut pending,
        [0., -0.1],
        0.05,
        [1., 2.],
        [-0.15, 0.15],
    );
    assert!((angles[1] - 0.05).abs() < 0.0001);
    let wall = V(0., -1., 0.);
    let lens = lens_position(V::default(), wall, [0., 0.], [0.1, 0.16]);
    assert!(lens.dot(wall) >= 0.099);
}
