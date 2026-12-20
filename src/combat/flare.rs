//! Local players and practice targets share the throw bindings.
use super::{Combat, World, UP, V};
use crate::{
    fire::Lock,
    script::runtime::{as_vector, Fields, Native, Val},
    settings::Flare,
    targets::LIMIT,
    trail::Smoke,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Flares {
    active: [Option<Flight>; 32],
    spent: [u32; LIMIT],
    pub(super) report: Option<V>,
    pub sparks: Smoke,
}
struct Flight {
    p: V,
    v: V,
    remaining_ms: u32,
}

#[derive(Default)]
struct Item {
    created: bool,
    velocity: V,
    position: Option<V>,
    impulse: Option<V>,
    ignore_owner: bool,
    fuse_ms: Option<u32>,
    flash: bool,
    camera: bool,
}
struct Throw {
    item: Option<Item>,
    center: V,
    half: V,
    aim: V,
    now: f32,
    available: u32,
    sound: Option<V>,
    spawn: Option<(V, V)>,
    delete: Option<u32>,
    registered: bool,
    cleanup: bool,
}
const ITEM: u32 = 1;
pub(crate) const OWNER: u32 = 2;
const PROJECTILE: u32 = 3;
const THROWN_DATA: u32 = 7;
impl Native for Throw {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            "flaregrenadeproj" | "grenadethrowsound" => Ok(Val::Text(name.into())),
            _ => Err(format!("unknown flare name {name}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match obj {
            Val::Object(ITEM) if key == "thrownitem" => Ok(Val::Object(THROWN_DATA)),
            Val::Object(OWNER) if key.starts_with("lastthrowtime[") => Ok(Val::Empty),
            _ => Err(format!("unknown throw field {obj:?}.{key}")),
        }
    }
    fn create(&mut self, class: Val, f: BTreeMap<&str, Val>) -> Result<Val, String> {
        if let Some(item) = &mut self.item {
            if item.created
                || !class.text()?.eq_ignore_ascii_case("Item")
                || f.get("datablock") != Some(&Val::Object(THROWN_DATA))
                || f.get("sourceobject") != Some(&Val::Object(OWNER))
            {
                return Err("invalid thrown item".into());
            }
            item.created = true;
            return Ok(Val::Object(PROJECTILE));
        }
        if self.spawn.is_some()
            || !class.text()?.eq_ignore_ascii_case("FlareProjectile")
            || !f.get("datablock").is_some_and(
                |v| matches!(v,Val::Text(s) if s.eq_ignore_ascii_case("FlareGrenadeProj")),
            )
            || f.get("sourceobject") != Some(&Val::Object(OWNER))
        {
            return Err(format!("invalid flare projectile {f:?}"));
        }
        self.spawn = Some((
            as_vector(f.get("initialposition").ok_or("missing position")?)?,
            as_vector(f.get("initialdirection").ok_or("missing direction")?)?,
        ));
        Ok(Val::Object(PROJECTILE))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        if let Some(item) = &mut self.item {
            use Val::*;
            match (id, name, args) {
                (
                    None,
                    "schedule",
                    [Num(ms), Object(PROJECTILE), Text(method), Object(PROJECTILE), Object(OWNER)],
                ) if method.eq_ignore_ascii_case("deployMineCheck")
                    && (1. ..=60000.).contains(ms) =>
                {
                    item.fuse_ms = Some(*ms as u32);
                    return Ok(Num(1.));
                }
                (Some(THROWN_DATA), "schedule", [Num(ms), Text(method), Object(PROJECTILE)])
                    if item.camera
                        && method.eq_ignore_ascii_case("checkCameraDeploy")
                        && ms.is_finite()
                        && *ms >= 1. =>
                {
                    item.fuse_ms = Some(*ms as u32);
                    return Ok(Num(1.));
                }
                (Some(OWNER), "getvelocity", []) => return Ok(Vector(item.velocity)),
                (Some(PROJECTILE), "getdatablock", []) => return Ok(Object(THROWN_DATA)),
                (Some(PROJECTILE), "settransform", [p]) => {
                    item.position = Some(as_vector(p)?);
                    return Ok(Empty);
                }
                (Some(PROJECTILE), "applyimpulse", [p, v])
                    if Some(as_vector(p)?) == item.position =>
                {
                    item.impulse = Some(as_vector(v)?);
                    return Ok(Empty);
                }
                (Some(PROJECTILE), "setcollisiontimeout", [Object(OWNER)]) => {
                    item.ignore_owner = true;
                    return Ok(Empty);
                }
                (None, "$aigrenadeset.add", [Object(PROJECTILE)]) => {
                    self.registered = true;
                    return Ok(Empty);
                }
                (
                    None,
                    "schedule",
                    [Num(delay), Object(PROJECTILE), Text(method), Object(PROJECTILE)],
                ) if method.eq_ignore_ascii_case(if item.flash {
                    "detonateFlashGrenade"
                } else {
                    "detonateGrenade"
                }) && delay.is_finite()
                    && *delay >= 0. =>
                {
                    item.fuse_ms = Some(*delay as u32);
                    return Ok(Num(1.));
                }
                _ => {}
            }
        }
        match (id, name, args) {
            (Some(OWNER), "decinventory", [Val::Object(ITEM), Val::Num(n)])
                if n.fract() == 0. && *n >= 0. && *n <= self.available as f32 =>
            {
                self.available -= *n as u32;
                return Ok(Val::Num(self.available as f32));
            }
            (Some(OWNER), "geteyevector", []) => return Ok(Val::Vector(self.aim)),
            (Some(OWNER), "getworldbox", []) => {
                let V(x, y, z) = self.center - self.half;
                let V(a, b, c) = self.center + self.half;
                return Ok(Val::Text(format!("{x} {y} {z} {a} {b} {c}")));
            }
            (None, "flareset.add", [Val::Object(PROJECTILE)]) => self.registered = true,
            (None, "missioncleanup.add", [Val::Object(PROJECTILE)]) => self.cleanup = true,
            (None, "clientgroup.getcount", []) => return Ok(Val::Num(1.)),
            (None, "clientgroup.getobject", [Val::Num(0.)]) => return Ok(Val::Object(5)),
            (Some(5), "play3d", [Val::Text(profile), at])
                if profile.eq_ignore_ascii_case("GrenadeThrowSound") =>
            {
                self.sound = Some(as_vector(at)?)
            }
            (None, "getsimtime", []) => return Ok(Val::Num(self.now)),
            (Some(PROJECTILE), "schedule", [Val::Num(ms), Val::Text(method)])
                if method.eq_ignore_ascii_case("delete") && *ms > 0. && ms.is_finite() =>
            {
                self.delete = Some(*ms as u32)
            }
            _ => {
                return Err(format!(
                    "unsupported throw operation {id:?} {name} {args:?}"
                ))
            }
        }
        Ok(Val::Empty)
    }
}
pub(crate) struct HandUse {
    pub center: V,
    pub half: V,
    pub aim: V,
    pub velocity: V,
    pub available: u32,
    pub now: u32,
    pub kind: super::hand::Kind,
}
pub(crate) struct Launch {
    pub position: V,
    pub velocity: V,
    pub fuse_ms: u32,
    pub available: u32,
    pub sound: Option<V>,
}
impl HandUse {
    pub fn run(
        self,
        program: &crate::script::runtime::Program,
        mass: f32,
        fields: &mut Fields,
    ) -> Result<Option<Launch>, String> {
        use super::hand::Kind;
        let Self {
            center,
            half,
            aim,
            velocity,
            available,
            now,
            kind,
        } = self;
        let mut host = Throw {
            center,
            half,
            aim,
            available,
            now: now as f32,
            item: Some(Item {
                flash: kind == Kind::Flash,
                camera: kind == Kind::Camera,
                velocity,
                ..Default::default()
            }),
            sound: None,
            spawn: None,
            delete: None,
            registered: false,
            cleanup: false,
        };
        program.run(&mut host, fields, &[Val::Object(ITEM), Val::Object(OWNER)])?;
        let item = host.item.unwrap();
        if !item.created {
            return Ok(None);
        }
        // AI notification is optional. The flash callback only schedules detonation.
        if !host.cleanup || !item.ignore_owner {
            return Err("incomplete grenade registration".into());
        }
        Ok(Some(Launch {
            position: item.position.ok_or("missing grenade transform")?,
            velocity: item.impulse.ok_or("missing grenade impulse")? * (1. / mass),
            fuse_ms: item.fuse_ms.ok_or("missing grenade fuse")?,
            sound: host.sound,
            available: host.available,
        }))
    }
}
impl Combat {
    // One voice for the last scripted throw and one for the nearest live burn.
    pub fn flare_audio(&mut self, eye: V, yaw: f32) -> [f32; 4] {
        let Some(r) = self.settings.seeker.as_ref() else {
            return [0.; 4];
        };
        let set = &mut self.tracking.flares;
        let (s, c) = yaw.sin_cos();
        let right = V(c, -s, 0.);
        let spatial = |p: V, sound: &crate::settings::StateSound| {
            let d = p - eye;
            (sound.gain(d.length()), super::stereo_pan(d, right))
        };
        let (throw_gain, throw_pan) = set
            .report
            .take()
            .map(|p| spatial(p, &r.flare.toss))
            .unwrap_or_default();
        let (burn_gain, burn_pan) = set
            .active
            .iter()
            .flatten()
            .map(|f| spatial(f.p, &r.flare.burn))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or_default();
        [throw_gain, throw_pan, burn_gain, burn_pan]
    }
    pub fn throw_target_flare(&mut self) -> Result<(), String> {
        let Some(Lock::Object(crate::fire::Target::Armour(i))) = self
            .tracking
            .locked
            .filter(|g| matches!(g, Lock::Object(crate::fire::Target::Armour(_))))
            .or_else(|| {
                self.tracking
                    .guidance
                    .iter()
                    .flatten()
                    .find(|g| matches!(g, Lock::Object(crate::fire::Target::Armour(_))))
                    .copied()
            })
        else {
            return Ok(());
        };
        let Some((armour, _, velocity)) = self.range.shooter(i) else {
            return Ok(());
        };
        let Some((_, center, half)) = self.range.live_boxes().find(|t| t.0 == i) else {
            return Ok(());
        };
        let Some(r) = self.settings.seeker.as_ref() else {
            return Ok(());
        };
        let capacity = u32::from(r.flare.capacity[armour]);
        let available = capacity.saturating_sub(self.tracking.flares.spent[i]);
        let left = self.launch_flare(
            [center, half],
            UP,
            velocity,
            available,
            &mut Fields::default(),
        )?;
        self.tracking.flares.spent[i] = capacity - left;
        Ok(())
    }
    pub(super) fn throw_grenade(
        &mut self,
        name: &str,
        feet: V,
        aim: V,
        velocity: V,
        fields: &mut Fields,
    ) -> Result<(), String> {
        let cfg = self
            .settings
            .grenade
            .as_ref()
            .ok_or("missing grenade data")?;
        let half = self.settings.damage.profiles[self.player_profile].size * 0.5;
        use super::hand::Kind;
        let kind = match name {
            "grenade" => Kind::Standard,
            "concussiongrenade" => Kind::Concussion,
            "flashgrenade" => Kind::Flash,
            "mine" => Kind::Mine,
            "cameragrenade" => Kind::Camera,
            _ => return Err(format!("unsupported grenade {name}")),
        };
        let cfg = kind.rules(cfg);
        let available = self.stock.items[name];
        if available == 0 || self.grenades.full() {
            return Ok(());
        }
        let Some(launch) = (HandUse {
            center: feet + UP * half.2,
            half,
            aim,
            velocity,
            available,
            now: self.time_ms,
            kind,
        })
        .run(&cfg.use_item, cfg.mass, fields)?
        else {
            return Ok(());
        };
        let state = self
            .grenades
            .spawn(kind, launch.position, launch.velocity, launch.fuse_ms);
        *state = fields.take_object(PROJECTILE);
        self.tracking.flares.report = launch.sound;
        let mut stock = self.stock.clone();
        stock.items.insert(name.into(), launch.available);
        self.sync_stock(stock);
        Ok(())
    }
    pub(super) fn throw_player_flare(
        &mut self,
        feet: V,
        aim: V,
        velocity: V,
        fields: &mut Fields,
    ) -> Result<(), String> {
        let half = self.settings.damage.profiles[self.player_profile].size * 0.5;
        let available = self.stock.items["flaregrenade"];
        let left =
            self.launch_flare([feet + UP * half.2, half], aim, velocity, available, fields)?;
        let mut stock = self.stock.clone();
        stock.items.insert("flaregrenade".into(), left);
        self.sync_stock(stock);
        Ok(())
    }
    fn launch_flare(
        &mut self,
        [center, half]: [V; 2],
        aim: V,
        velocity: V,
        available: u32,
        fields: &mut Fields,
    ) -> Result<u32, String> {
        let Some(r) = self.settings.seeker.as_ref() else {
            return Ok(available);
        };
        let cfg = &r.flare;
        let set = &mut self.tracking.flares;
        let Some(slot) = set.active.iter().position(Option::is_none) else {
            return Ok(available);
        };
        if available == 0 {
            return Ok(0);
        }
        let mut host = Throw {
            item: None,
            center,
            half,
            aim,
            sound: None,
            now: self.time_ms as f32,
            available,
            spawn: None,
            delete: None,
            registered: false,
            cleanup: false,
        };
        cfg.use_item
            .run(&mut host, fields, &[Val::Object(ITEM), Val::Object(OWNER)])?;
        if let Some((p, direction)) = host.spawn {
            if !host.registered || !host.cleanup {
                return Err("unregistered flare".into());
            }
            set.active[slot] = Some(Flight {
                p,
                v: direction * cfg.speed + velocity * cfg.inherit,
                remaining_ms: host.delete.ok_or("missing flare deletion")?,
            });
            set.sparks.start(slot, &cfg.trail);
        }
        set.report = host.sound;
        Ok(host.available)
    }
    pub(super) fn step_flares(&mut self, world: &World, dt: f32, elapsed: u32) {
        let Some(r) = self.settings.seeker.as_ref() else {
            return;
        };
        let cfg = &r.flare;
        let set = &mut self.tracking.flares;

        set.sparks.age(dt);
        for (i, slot) in set.active.iter_mut().enumerate() {
            let Some(f) = slot else { continue };
            f.remaining_ms = f.remaining_ms.saturating_sub(elapsed);
            if f.remaining_ms == 0 {
                *slot = None;
                for g in &mut self.tracking.guidance {
                    if let Some(Lock::Flare { index, original }) = *g {
                        if index == i {
                            *g = Some(Lock::Object(original));
                        }
                    }
                }
                continue;
            }
            let origin = f.p;
            f.v = f.v * (1. - cfg.drag * dt) - UP * (cfg.gravity * dt);
            if let Some((p, n)) = world.cast_normal(origin, f.v * dt) {
                f.v = f.v.planar(n) * (1. - cfg.friction) - n * (f.v.dot(n) * cfg.elasticity);
                f.p = p + n * 0.002;
            } else {
                f.p = origin + f.v * dt;
            }
            set.sparks.emit(&cfg.trail, i, origin, f.p, dt, false);
        }
    }
}
impl Flares {
    pub(crate) fn position(&self, i: usize) -> Option<V> {
        self.active[i].as_ref().map(|f| f.p)
    }
    #[cfg(test)]
    pub(super) fn place_test_flare(&mut self, index: usize, p: V, remaining_ms: u32) {
        self.active[index] = Some(Flight {
            p,
            v: V::default(),
            remaining_ms,
        });
    }
    pub(super) fn consume(&mut self, index: usize) {
        self.active[index] = None;
    }
    pub(super) fn divert(
        &self,
        guidance: &[Option<Lock>],
        cfg: &Flare,
        p: V,
        v: V,
    ) -> Option<usize> {
        // The stock seeker scans the flare set without a scenery ray.
        // A flare already targeted by a missile is ineligible.
        self.active
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                let d = f.as_ref()?.p - p;
                if !in_cone(d, v, cfg.range, cfg.cosine)
                    || guidance
                        .iter()
                        .any(|lock| matches!(lock,Some(Lock::Flare{index,..}) if *index==i))
                {
                    return None;
                }
                Some((i, d.length()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|a| a.0)
    }
}
fn in_cone(d: V, v: V, range: f32, cosine: f32) -> bool {
    let distance = d.length();
    distance > 0. && distance <= range && cosine < 1. && v.dot(d) > cosine * distance * v.length()
}
#[test]
fn flare_cone_uses_forward_direction_and_range() {
    let v = UP * 60.;
    assert!(in_cone(UP * 10., v, 10., 0.9));
    assert!(!in_cone(UP * 10.1, v, 10., 0.9));
    assert!(!in_cone(UP * -1., v, 10., 0.9));
    assert!(!in_cone(V(2., 0., 1.), v, 10., 0.9));
    assert!(!in_cone(UP, v, 10., 1.));
    assert!(!in_cone(V(1., 0., 0.), v, 10., 0.));
    assert!(in_cone(V(1., 0., 0.), v, 10., -0.5));
}

#[test]
fn staged_item_requires_cleanup_and_collision_timeout() {
    let input = HandUse {
        center: UP,
        half: UP,
        aim: UP,
        velocity: V::default(),
        available: 1,
        now: 1000,
        kind: super::hand::Kind::Standard,
    };
    let program=crate::script::runtime::Program::test("(%data,%player){ %drop = new Item(){dataBlock=%data.thrownItem; sourceObject=%player;}; MissionCleanup.add(%drop); }");
    assert!(
        matches!(input.run(&program,1.,&mut Fields::default()),Err(e) if e.contains("incomplete grenade registration"))
    );
}
