//! Native operations for a thrown camera and its deployed turret.
use super::{Combat, UP, V};
use crate::{
    script::runtime::{as_vector, vector_text, Fields, Native, Val},
    settings::HandGrenade,
};
use std::collections::BTreeMap;
const ITEM: u32 = 3;
const DATA: u32 = 7;
const OWNER: u32 = 2;
const CLIENT: u32 = 5;
const GROUP: u32 = 8;
const TURRET: u32 = 9;
fn count_key(team: u32) -> String {
    format!("$teamdeployedcount[{team},deployedcamera]")
}
pub(crate) struct Mounted {
    pub body: super::sensors::Sensor,
    pub angles: Option<[f32; 2]>,
    pub powered: bool,
    pub barrel: String,
    pub sensor_group: Option<u32>,
}
struct Host {
    team: u32,
    hull: crate::settings::sensor::Hull,
    target_id: u32,
    contact: Option<(V, V)>,
    velocity: V,
    schedule: Option<(bool, u32)>,
    mount: Option<Mounted>,
    deployed: bool,
    grouped: bool,
    sound: bool,
    messages: Vec<Vec<Val>>,
}
impl Native for Host {
    fn lookup(&self, k: &str) -> Result<Val, String> {
        match k {
            "deployablecamerabarrel" | "deployedcamera" | "cameragrenadeattachsound" => {
                Ok(Val::Text(k.into()))
            }
            _ => Err(format!("unknown camera name {k}")),
        }
    }
    fn create(&mut self, class: Val, f: BTreeMap<&str, Val>) -> Result<Val, String> {
        if !class.text()?.eq_ignore_ascii_case("turret")
            || self.mount.is_some()
            || f.get("owner") != Some(&Val::Object(CLIENT))
            || f.get("team") != Some(&Val::Num(self.team as f32))
            || !f
                .get("datablock")
                .ok_or("missing camera data")?
                .text()?
                .eq_ignore_ascii_case("TurretDeployedCamera")
        {
            return Err(format!("invalid camera object {f:?}"));
        }
        let p = as_vector(f.get("position").ok_or("missing camera position")?)?;
        let [x, y, z, degrees] =
            crate::interior::vector(&f.get("rotation").ok_or("missing camera rotation")?.text()?)
                .map_err(|_| "invalid camera rotation")?;
        let axis = V(x, y, z);
        let (s, c) = degrees.to_radians().sin_cos();
        // Torque axis-angle rotations are clockwise.
        let normal = UP * c + UP.cross(axis) * s + axis * (axis.dot(UP) * (1. - c));
        self.mount = Some(Mounted {
            body: super::sensors::Sensor::new(p, normal, self.hull.clone()),
            angles: None,
            barrel: String::new(),
            powered: f.get("needsnopower").is_some_and(Val::truth),
            sensor_group: None,
        });
        Ok(Val::Object(TURRET))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            // The host already allocated the turret. It has no shield or energy drain.
            (None, "parent::onadd", [Object(DATA), Object(TURRET)]) => {}
            (Some(TURRET), "mountimage", [Text(name), Num(0.), Num(1.)]) => {
                self.mount.as_mut().ok_or("missing turret")?.barrel = name.clone()
            }
            (Some(TURRET), "setrechargerate", [Num(n)]) if *n >= 0. => {}
            (Some(ITEM), "getvelocity", []) => return Ok(vector_text(self.velocity)),
            (Some(ITEM), "getlaststickypos", []) => {
                return Ok(vector_text(self.contact.ok_or("no camera contact")?.0))
            }
            (Some(ITEM), "getlaststickynormal", []) => {
                return Ok(vector_text(self.contact.ok_or("no camera normal")?.1))
            }
            (Some(DATA), "schedule", [Num(ms), Text(method), Object(ITEM)])
                if method.eq_ignore_ascii_case("checkCameraDeploy")
                    && ms.is_finite()
                    && *ms >= 1. =>
            {
                self.schedule = Some((false, *ms as u32));
                return Ok(Num(1.));
            }
            (None, "cancel", [Num(1.)]) => self.schedule = None,
            (Some(ITEM), "schedule", [Num(ms), Text(method)])
                if method.eq_ignore_ascii_case("delete") && ms.is_finite() && *ms >= 0. =>
            {
                self.schedule = Some((true, *ms as u32))
            }
            (None, "nametoid", [Text(path)])
                if path.eq_ignore_ascii_case("MissionCleanup/Deployables") =>
            {
                return Ok(Object(GROUP))
            }
            (Some(GROUP), "add", [Object(TURRET)]) => self.grouped = true,
            (Some(TURRET), "gettarget", []) if self.mount.is_some() => {
                return Ok(Num(self.target_id as f32))
            }
            (None, "settargetsensorgroup", [Num(target), Num(group)])
                if *target == self.target_id as f32 && *group >= 0. && group.fract() == 0. =>
            {
                self.mount
                    .as_mut()
                    .ok_or("missing camera target")?
                    .sensor_group = Some(*group as u32)
            }
            (Some(TURRET), "playaudio", [_, Text(sound)])
                if sound.eq_ignore_ascii_case("CameraGrenadeAttachSound") =>
            {
                self.sound = true
            }
            (Some(TURRET), "deploy", []) => self.deployed = true,
            (Some(TURRET), "playthread", [_, Text(thread)])
                if thread.eq_ignore_ascii_case("ambient") => {}
            (None, "messageclient", [Object(CLIENT), ..]) => self.messages.push(args.to_vec()),
            _ => return Err(format!("unsupported camera call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
impl Combat {
    pub(super) fn camera_callback(
        &mut self,
        cfg: &HandGrenade,
        fields: &mut Fields,
        contact: Option<(V, V)>,
        velocity: V,
    ) -> Result<(bool, u32), String> {
        use Val::*;
        let team = u32::from(self.range.team(None));
        let key = count_key(team);
        let mut host = Host {
            team,
            hull: cfg.camera_hull.clone(),
            target_id: self.grenades.cameras.len() as u32 + 1,
            contact,
            velocity,
            schedule: None,
            mount: None,
            grouped: false,
            deployed: false,
            sound: false,
            messages: vec![],
        };
        fields.put(ITEM, "sourceobject", Object(OWNER));
        fields.put(OWNER, "client", Object(CLIENT));
        fields.put(OWNER, "team", Num(team as f32));
        fields.put(CLIENT, "handle", Num(1.));
        let count = self.grenades.cameras.len();
        fields.global(&key, Num(count as f32));
        let program = if contact.is_some() {
            &cfg.sticky
        } else {
            &cfg.check_camera
        };
        program.run(&mut host, fields, &[Object(DATA), Object(ITEM)])?;
        let event = host
            .schedule
            .ok_or("camera callback did not schedule follow-up")?;
        if host.mount.is_some() {
            let mut turret = Fields::default();
            turret.put(DATA, "rechargerate", Num(cfg.camera_recharge));
            cfg.camera_add
                .run(&mut host, &mut turret, &[Object(DATA), Object(TURRET)])?;
        }
        if let Some(mount) = host.mount {
            if mount.sensor_group != Some(team)
                || !host.grouped
                || !host.deployed
                || fields.global_value(&key) != Some(&Num((count + 1) as f32))
            {
                return Err("incomplete camera deployment".into());
            }
            if host.sound {
                self.grenades.attach_report = Some(mount.body.point);
            }
            self.grenades.cameras.push(mount);
        }
        if !host.messages.is_empty() {
            if let Some(s) = &self.settings.equipment {
                self.pack_notice = s.client_notice(&host.messages)?;
            }
        }
        Ok(event)
    }
}

use crate::script::{
    events::{Action, Events},
    runtime::Program,
    Definitions,
};
pub(crate) fn destruction(defs: &Definitions) -> Result<Program, String> {
    Program::datablock(defs, DATA, "TurretDeployedCamera", "onDestroyed")
}
struct Cleanup(Events);
impl Native for Cleanup {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            "deployedcamera" => Ok(Val::Text(name.into())),
            _ => Err(format!("unknown camera destruction identifier {name}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "isobject", [v]) => Ok(Val::Num(matches!(v, Val::Object(_)) as u8 as f32)),
            (Some(TURRET), "schedule", [Val::Num(ms), Val::Text(method)])
                if method.eq_ignore_ascii_case("delete") =>
            {
                self.0.schedule(*ms, Action::Delete)
            }
            _ => Err(format!("unsupported camera cleanup {id:?} {name} {args:?}")),
        }
    }
}
impl Combat {
    pub(super) fn camera_explosions(&mut self, eye: V) -> Result<(), String> {
        use Val::*;
        let Some(cfg) = self.settings.grenade.clone() else {
            return Ok(());
        };
        let fx = &cfg.camera_fx;
        for i in (0..self.grenades.cameras.len()).rev() {
            if self.grenades.cameras[i].body.intact() {
                continue;
            }
            let count = self.grenades.cameras.len();
            let team = self.grenades.cameras[i]
                .sensor_group
                .ok_or("missing sensor group")?;
            let key = count_key(team);
            let mut fields = Fields::default();
            fields.global(&key, Num(count as f32));
            fields.put(TURRET, "team", Num(team as f32));
            fields.put(TURRET, "lastprojectile", Empty);
            let mut host = Cleanup(Events::default());
            cfg.camera_destroy.run(
                &mut host,
                &mut fields,
                &[Object(DATA), Object(TURRET), Text("Enabled".into())],
            )?;
            if fields.global_value(&key) != Some(&Num((count - 1) as f32))
                || host.0.next() != Some(Action::Delete)
            {
                return Err("incomplete camera destruction".into());
            }
            if self.remote.index == Some(i) {
                self.camera_command(true)?
            } else if let Some(index) = &mut self.remote.index {
                if *index > i {
                    *index -= 1;
                }
            }
            let mut camera = self.grenades.cameras.remove(i);
            camera.body.events = host.0;
            let p = camera.body.center();
            self.grenades.retired.push(camera);
            if self
                .grenades
                .destroy_report
                .is_none_or(|old| (old - eye).length() > (p - eye).length())
            {
                self.grenades.destroy_report = Some(p)
            }
            let slot = self.status.effects[32..]
                .iter_mut()
                .max_by(|a, b| a[3].total_cmp(&b[3]))
                .unwrap();
            *slot = [
                p.0,
                p.1,
                p.2,
                -fx.duration,
                fx.duration,
                fx.size[0],
                fx.size[1],
                7.,
            ];
        }
        Ok(())
    }
}
