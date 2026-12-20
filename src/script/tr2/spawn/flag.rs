//! Flag possession requests emitted by the offline match scripts.
use super::*;
use crate::script::tr2::mission::{FLAG, FLAG_DATA};

#[derive(Clone, Copy)]
struct Motion {
    velocity: V,
    aim: V,
    size: V,
    terrain: f32,
}
#[derive(Clone, Default)]
pub(super) struct Binding {
    render: i32,
    visible: i32,
    scoped: bool,
    damage: Vec<(V, f32, f32)>,
    flash: f32,
    pub(super) messages: Vec<Option<Vec<Val>>>,
    pub(super) ignore_owner: bool,
    motion: Option<Motion>,
    image: Option<(String, i32)>,
}
impl Binding {
    pub fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (
                Object(GAME),
                "addflagtrail" | "goaljustscored" | "updatecarrierhealth" | "hotpotatothread",
            )
            | (Object(PLAYER), "inspawnbuilding" | "flagthrowstart")
            | (Object(CLIENT), "outofbounds")
            | (
                Object(FLAG),
                "inliquid" | "droppervelocity" | "athome" | "stand" | "dropper" | "carrier"
                | "specialpass" | "droppername",
            ) => Ok(Empty),
            _ => Err(format!("unknown spawn field {obj:?}.{key}")),
        }
    }
}
impl Motion {
    fn live(world: &crate::collision::World, pos: V, velocity: V, aim: V, size: V) -> Self {
        let terrain = world
            .cast_masked(
                pos + V(0., 0., 512.),
                V(0., 0., -2048.),
                0,
                crate::collision::TERRAIN,
            )
            .map_or(pos.2, |(p, _, _)| p.2);
        Self {
            terrain,
            velocity,
            aim,
            size,
        }
    }
}
impl Inventory {
    pub(super) fn flag_call(
        &mut self,
        id: Option<u32>,
        name: &str,
        args: &[Val],
    ) -> Result<Val, String> {
        match (id, name, args) {
            (Some(FLAG_DATA), "getname", []) => return Ok(Text("TR2Flag1".into())),
            (Some(PLAYER), "getspeed", []) => {
                return Ok(Num(self
                    .flag
                    .motion
                    .ok_or("missing motion")?
                    .velocity
                    .length()))
            }
            (Some(PLAYER), "getvelocity", []) => {
                return Ok(crate::script::runtime::vector_text(
                    self.flag.motion.ok_or("missing player velocity")?.velocity,
                ))
            }
            (Some(PLAYER), "geteyevector", []) => {
                return Ok(Vector(self.flag.motion.ok_or("missing player aim")?.aim))
            }
            (Some(PLAYER), "getworldbox", []) => {
                let size = self.flag.motion.ok_or("missing player size")?.size;
                let V(x, y, z) = self.position - V(size.0, size.1, 0.) * 0.5;
                let V(a, b, c) = V(x, y, z) + size;
                return Ok(Text(format!("{x} {y} {z} {a} {b} {c}")));
            }
            (None, "getterrainheight", [_]) => {
                return Ok(Num(self.flag.motion.ok_or("missing terrain")?.terrain))
            }
            (Some(PLAYER), "unmountimage", [slot])
                if self
                    .flag
                    .image
                    .as_ref()
                    .is_some_and(|(_, n)| Some(*n) == slot.bits().ok()) =>
            {
                self.flag.image = None
            }
            (None, "gettargetsensorgroup", [Num(id)]) if self.target == Some(*id as u32) => {
                return Ok(Num(self.sensor_group.ok_or("missing sensor group")?.into()))
            }
            (None, "addtr2flagsmoke", [Object(FLAG)]) => {
                self.hud.push((name.into(), args.to_vec()))
            }
            (Some(PLAYER), "getstate", []) => {
                return Ok(Text(
                    if self.damage >= self.profiles[&self.armour].0 {
                        "Dead"
                    } else {
                        "Move"
                    }
                    .into(),
                ))
            }
            (Some(PLAYER), "ismounted", []) => return Ok(Num(0.)),
            (Some(PLAYER), "getdamagelevel", []) => return Ok(Num(self.damage)),
            (Some(PLAYER), "gettarget", []) => {
                return Ok(Num(self.target.ok_or("missing player target")? as f32))
            }
            (Some(PLAYER), "scopewhensensorvisible", [v]) => self.flag.scoped = v.truth(),
            (Some(PLAYER), "mountimage", [Text(image), slot, _, _]) => {
                self.flag.image = Some((image.to_lowercase(), slot.bits()?))
            }
            (None, "gettargetrendermask", [Num(id)]) if self.target == Some(*id as u32) => {
                return Ok(Num(self.flag.render as f32))
            }
            (None, "settargetrendermask", [Num(id), mask]) if self.target == Some(*id as u32) => {
                self.flag.render = mask.bits()?
            }
            (None, "settargetalwaysvismask", [Num(id), mask])
                if self.target == Some(*id as u32) =>
            {
                self.flag.visible = mask.bits()?
            }
            (None, "settargetsensorgroup" | "settargetrendermask", _) => {
                return self
                    .scene
                    .as_mut()
                    .ok_or("missing scene")?
                    .call(id, name, args)
            }
            (Some(CLIENT), "getcontrolobject", []) => return Ok(Object(PLAYER)),
            (None, "schedule", [Num(ms), Num(0.), Text(method), args @ ..])
                if method.eq_ignore_ascii_case("messageAll") =>
            {
                let index = self
                    .flag
                    .messages
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(self.flag.messages.len());
                let action = Action::GoalMessage(
                    u8::try_from(index).map_err(|_| "too many queued messages")?,
                );
                let handle = self
                    .scene
                    .as_mut()
                    .ok_or("missing scene")?
                    .updates
                    .schedule(*ms, action)?;
                if index == self.flag.messages.len() {
                    self.flag.messages.push(None);
                }
                self.flag.messages[index] = Some(args.to_vec());
                return Ok(handle);
            }
            (None, "gettaggedstring", [s]) => return Ok(s.clone()),
            (None, "serverplay2d", [_]) => self.hud.push((name.into(), args.to_vec())),
            (None, "isdemo", []) => return Ok(Num(0.)),
            (None, "cancel", [v]) if v.text()?.is_empty() => {}
            (None, "cancel", [handle]) => {
                return self
                    .scene
                    .as_mut()
                    .ok_or("missing scene")?
                    .updates
                    .cancel(handle)
            }
            (Some(PLAYER), "setdamageflash", [Num(n)]) => self.flag.flash = *n,
            (Some(PLAYER), "damage", [Num(0.), p, Num(amount), Num(kind)]) => self
                .flag
                .damage
                .push((crate::script::runtime::as_vector(p)?, *amount, *kind)),
            (None, "messageall" | "messageteam" | "messageteamexcept" | "logecho", _) => {
                self.hud.push((name.into(), args.to_vec()))
            }
            (Some(GAME), "schedule", [Num(ms), Text(method), params @ ..]) => {
                let action = match (method.to_lowercase().as_str(), params) {
                    ("aftergoal", [team]) => Action::AfterGoal(team.number()? as u8),
                    ("aftergoal1", [team]) => Action::GoalCrowd(team.number()? as u8),
                    ("resetthefield", [team]) => Action::ResetField(team.number()? as u8),
                    ("flagreturnfade", [Object(FLAG)]) => Action::FlagFade,
                    ("flagreturn", [Object(FLAG)]) => Action::FlagReturn,
                    ("updateflagtransform", []) => Action::FlagTransform,
                    ("updatecarrierhealth", [Object(PLAYER)]) => Action::CarrierHealth,
                    ("hotpotato", [Object(PLAYER), first]) => Action::HotPotato(first.truth()),
                    ("awardpointspertimeslice", []) => Action::PossessionPoints,
                    _ => return Err(format!("unknown match timer {method}")),
                };
                return self
                    .scene
                    .as_mut()
                    .ok_or("missing scene")?
                    .updates
                    .schedule(*ms, action);
            }
            _ => {
                return Err(format!(
                    "unsupported spawn operation {id:?}.{name} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}
pub(in crate::script::tr2) fn touch(
    defs: &Definitions,
    h: &mut Inventory,
    f: &mut Fields,
) -> Result<(), String> {
    collide(defs, h, f, PLAYER)
}
pub(in crate::script::tr2) fn collide(
    defs: &Definitions,
    h: &mut Inventory,
    f: &mut Fields,
    other: u32,
) -> Result<(), String> {
    // A stationary diagnostic player stands at the supplied surface.
    h.flag.motion = Some(Motion {
        terrain: h.position.2,
        velocity: V::default(),
        aim: V(h.yaw.sin(), h.yaw.cos(), 0.),
        size: V::default(),
    });
    let result = run_collision(&collision(defs, h)?, h, f, other);
    h.flag.motion = None;
    result
}
pub(super) fn collision(defs: &Definitions, h: &Inventory) -> Result<Program, String> {
    let mut receivers = h
        .bonuses()
        .ok_or("missing TR2 bonus objects")?
        .flag_receivers()?;
    receivers.extend([
        ("Game", GAME, "TR2Game DefaultGame"),
        ("MissionGroup", 10, "SimGroup"),
        ("MissionArea", 11, "MissionArea"),
        ("", FLAG, "Item ShapeBase"),
        ("", PLAYER, "Player ShapeBase"),
    ]);
    Program::datablock_with_objects(
        defs,
        FLAG_DATA,
        "TR2Flag1",
        "onCollision",
        &receivers,
        &[".dropflag", ".observeobject"],
    )
}
fn run_collision(
    program: &Program,
    h: &mut Inventory,
    f: &mut Fields,
    other: u32,
) -> Result<(), String> {
    let mut host = h.clone();
    let mut fields = f.clone();
    fields.put(PLAYER, "invincible", Num(u8::from(host.invincible) as f32));
    program.run(
        &mut host,
        &mut fields,
        &[Object(FLAG_DATA), Object(FLAG), Object(other)],
    )?;
    host.invincible = fields.get(PLAYER, "invincible").is_some_and(Val::truth);
    *h = host;
    *f = fields;
    Ok(())
}
pub(in crate::script::tr2) fn exercise(
    defs: &Definitions,
    h: &mut Inventory,
    f: &mut Fields,
) -> Result<(), String> {
    touch(defs, h, f)?;
    if f.get(FLAG, "carrier") != Some(&Object(PLAYER))
        || f.get(PLAYER, "holdingFlag") != Some(&Object(FLAG))
        || !h.invincible
        || h.flag.image.is_none()
        || !h.flag.scoped
        || h.flag.visible == 0
    {
        return Err(format!(
            "missing goalie possession state {:?} {:?} {} {:?} {} {}",
            f.get(FLAG, "carrier"),
            f.get(PLAYER, "holdingFlag"),
            h.invincible,
            h.flag.image,
            h.flag.scoped,
            h.flag.visible
        ));
    }
    Ok(())
}
#[test]
#[ignore = "requires the local base game installer"]
fn tr2_flag_possession() {
    let mut files = super::super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
    let defs = super::super::load(&files).unwrap();
    let scene =
        super::super::mission::Scene::read(&files["missions/treasureisland.mis"], 1).unwrap();
    let (mut h, mut f) = run(&defs, 1, 5000, None, false, None, Some(scene.clone())).unwrap();
    let updates = Updates::read(&defs, &h).unwrap();
    let pos = h.position;
    updates.advance(&mut h, &mut f, pos, 5000).unwrap();
    f.put(CLIENT, "outOfBounds", Num(1.));
    touch(&defs, &mut h, &mut f).unwrap();
    assert!(h.flag.image.is_none());
    f.put(CLIENT, "outOfBounds", Num(0.));
    touch(&defs, &mut h, &mut f).unwrap();
    assert_eq!(h.flag.image, Some(("tr2flagimage".into(), 3)));
    h.hud.clear();
    h.damage = h.profiles[&h.armour].0 * 0.5;
    updates.advance(&mut h, &mut f, pos, 5699).unwrap();
    assert!(!h.hud.iter().any(|(n, _)| n == "messageteam"));
    updates.advance(&mut h, &mut f, pos, 5700).unwrap();
    assert_eq!(
        h.hud
            .iter()
            .filter(|(n, args)| n == "messageteam" && args.get(3) == Some(&Num(0.5)))
            .count(),
        3
    );
    assert_eq!(f.get(FLAG, "carrier"), Some(&Object(PLAYER)));
    updates.advance(&mut h, &mut f, pos, 6999).unwrap();
    assert_eq!(f.global_value("$teamScore[1]"), Some(&Num(0.)));
    updates.advance(&mut h, &mut f, pos, 7000).unwrap();
    assert_eq!(f.global_value("$teamScore[1]"), Some(&Num(1.)));
    updates.advance(&mut h, &mut f, pos, 21999).unwrap();
    assert!(h.flag.damage.is_empty());
    assert_eq!(f.global_value("$TeamScorePossession[1]"), Some(&Num(8.)));
    updates.advance(&mut h, &mut f, pos, 22000).unwrap();
    assert_eq!(h.flag.damage, vec![(pos, 0.12, 203.)]);
    assert_eq!(h.flag.flash, 0.1);
    let source = files.get_mut("scripts/tr2game.cs").unwrap();
    let key = b"$TR2::PointsPerTimeSlice = 1";
    let i = source.windows(key.len()).position(|s| s == key).unwrap();
    source[i + key.len() - 1] = b'4';
    let edited = super::super::load(&files).unwrap();
    let (mut h, mut f) = run(&edited, 1, 5000, None, false, None, Some(scene)).unwrap();
    touch(&edited, &mut h, &mut f).unwrap();
    Updates::read(&edited, &h)
        .unwrap()
        .advance(&mut h, &mut f, pos, 7000)
        .unwrap();
    assert_eq!(f.global_value("$teamScore[1]"), Some(&Num(4.)));
}

pub(in crate::script::tr2) fn exercise_pass(
    defs: &Definitions,
    h: &mut Inventory,
    f: &mut Fields,
    updates: &Updates,
) -> Result<(), String> {
    let pass = Pass::read(defs)?;
    let pos = h.position;
    pass.start.run(h, f, &[Object(CLIENT), Empty])?;
    updates.advance(h, f, pos, h.now + 600)?;
    let crate::script::Value::Text(bounds) = defs.survey.field(&h.armour, "boundingBox")? else {
        return Err("missing pass bounds".into());
    };
    let [x, y, z] = crate::interior::vector(bounds).map_err(|_| "invalid pass bounds")?;
    pass.end.run(h, f, &[Object(CLIENT), Empty])?;
    pass.release(
        h,
        f,
        Motion {
            aim: V(0., 1., 0.),
            velocity: V(4., 0., 0.),
            terrain: pos.2,
            size: V(x, y, z),
        },
    )?;
    if h.flag.image.is_some()
        || !h.flag.ignore_owner
        || h.flag.scoped
        || f.get(FLAG, "carrier").is_some_and(Val::truth)
        || h.call(Some(FLAG), "getspeed", &[])?.number()? <= 0.
    {
        return Err("incomplete flag pass".into());
    }
    Ok(())
}

pub(super) struct Pass {
    start: Program,
    end: Program,
    release: Program,
}
impl Pass {
    pub(super) fn read(defs: &Definitions) -> Result<Self, String> {
        Ok(Self {
            start: Program::load(defs, "serverCmdStartFlagThrowCount")?,
            end: Program::load(defs, "serverCmdEndFlagThrowCount")?,
            release: Program::named_scene(
                defs,
                "serverCmdThrowFlag",
                &[(FLAG_DATA, "TR2Flag1")],
                &[(PLAYER, "Player"), (FLAG, "Item")],
                &[
                    ("Game", GAME, "TR2Game DefaultGame"),
                    ("MissionGroup", 10, "SimGroup"),
                ],
                &[".boundaryloseflag", ".observeobject", "addtr2flagsmoke"],
            )?,
        })
    }
    fn release(&self, h: &mut Inventory, f: &mut Fields, motion: Motion) -> Result<(), String> {
        let mut host = h.clone();
        let mut fields = f.clone();
        host.flag.motion = Some(motion);

        self.release
            .run(&mut host, &mut fields, &[Object(CLIENT)])?;
        host.flag.motion = None;
        *h = host;
        *f = fields;
        Ok(())
    }
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_flag_pass() {
    let files = super::super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
    let defs = super::super::load(&files).unwrap();
    let scene =
        super::super::mission::Scene::read(&files["missions/treasureisland.mis"], 1).unwrap();
    let (mut h, mut f) = run(&defs, 1, 5000, None, false, None, Some(scene)).unwrap();
    let updates = Updates::read(&defs, &h).unwrap();
    let pos = crate::script::runtime::as_vector(&h.call(Some(FLAG), "getposition", &[]).unwrap())
        .unwrap();
    updates.advance(&mut h, &mut f, pos, 5000).unwrap();
    touch(&defs, &mut h, &mut f).unwrap();
    let pass = Pass::read(&defs).unwrap();
    pass.start
        .run(&mut h, &mut f, &[Object(CLIENT), Empty])
        .unwrap();
    updates.advance(&mut h, &mut f, pos, 5600).unwrap();
    pass.end
        .run(&mut h, &mut f, &[Object(CLIENT), Empty])
        .unwrap();
    pass.release(
        &mut h,
        &mut f,
        Motion {
            aim: V(0., 1., 0.),
            velocity: V(4., 0., 0.),
            terrain: pos.2,
            size: V(2., 2., 4.),
        },
    )
    .unwrap();
    assert!(h.flag.image.is_none());
    assert!(h.flag.ignore_owner);
    let v = h.call(Some(FLAG), "getvelocity", &[]).unwrap();
    let v = crate::script::runtime::as_vector(&v).unwrap();
    assert!(
        (v - V(26.88, 52.834133, 17.173334)).length() < 0.002,
        "{v:?}"
    );
    touch(&defs, &mut h, &mut f).unwrap();
    assert!(h.flag.image.is_none());
    h.call(Some(FLAG), "setvelocity", &[Vector(V::default())])
        .unwrap();
    for now in [6000, 10000, 15000, 17999] {
        updates.advance(&mut h, &mut f, pos, now).unwrap();
        assert!(!f.get(FLAG, "isHome").unwrap().truth());
    }
    updates.advance(&mut h, &mut f, pos, 18000).unwrap();
    assert!(f.get(FLAG, "isHome").unwrap().truth());
    assert_eq!(
        h.call(Some(FLAG), "gettransform", &[]).unwrap(),
        f.get(FLAG, "originalPosition").unwrap().clone()
    );
    assert_eq!(f.global_value("$teamscore[1]"), Some(&Num(0.)));
}

impl Live {
    pub(crate) fn mission_object(&self, position: [f32; 3], file: &str) -> Option<u32> {
        self.initial
            .0
            .scene
            .as_ref()?
            .mission_object(&self.defs, position, file)
    }
    pub(crate) fn flag_pose(&self) -> [f32; 8] {
        self.current
            .as_ref()
            .and_then(|(h, _)| h.scene.as_ref())
            .map_or([0.; 8], |s| s.flag_pose())
    }
    // Bring the low-frequency match callbacks up to the input/contact time.
    fn sync_flag(&mut self, pos: V, c: &crate::combat::Combat) -> Result<(), String> {
        let (h, f) = self.current.as_mut().ok_or("no active player")?;
        h.damage = (c.settings.tuning.armour.health - c.status.health).max(0.);
        h.energy = c.energy;
        self.updates.advance(
            h,
            f,
            pos,
            h.now
                .checked_add(self.elapsed)
                .ok_or("match clock overflow")?,
        )?;
        self.elapsed = 0;
        Ok(())
    }
    pub(crate) fn flag_key(
        &mut self,
        down: bool,
        world: &crate::collision::World,
        pos: V,
        velocity: V,
        aim: V,
        c: &crate::combat::Combat,
    ) -> Result<(), String> {
        if !self
            .current
            .as_ref()
            .is_some_and(|(h, _)| h.flag.image.is_some())
            || c.status.health <= 0.
        {
            return Ok(());
        }
        self.sync_flag(pos, c)?;
        let (h, f) = self.current.as_mut().unwrap();
        for command in self.gauge.key(down)? {
            match command.as_str() {
                "startflagthrowcount" => {
                    self.pass.start.run(h, f, &[Object(CLIENT), Empty])?;
                }
                "endflagthrowcount" => {
                    self.pass.end.run(h, f, &[Object(CLIENT), Empty])?;
                }
                "throwflag" => {
                    h.hud.clear();
                    self.pass.release(
                        h,
                        f,
                        Motion::live(world, pos, velocity, aim, c.player_size()),
                    )?;
                    self.gauge.message(h)?;
                }
                _ => return Err(format!("unknown flag command {command}")),
            }
        }
        Ok(())
    }
    pub(crate) fn flag_step(
        &mut self,
        world: &crate::collision::World,
        pos: V,
        c: &mut crate::combat::Combat,
        ms: u32,
        velocity: V,
        aim: V,
    ) -> Result<(), String> {
        let (h, f) = self.current.as_mut().ok_or("no TR2 player")?;
        for (point, amount, kind) in h.flag.damage.drain(..) {
            c.flag_damage(point, amount, kind, h.flag.flash);
        }
        if c.status.health <= 0. {
            return Ok(());
        }
        let home = f.get(FLAG, "isHome").is_some_and(Val::truth);
        let scene = h.scene.as_mut().ok_or("missing TR2 scene")?;
        let (overlap, other) = scene.flag_step(
            world,
            ms as f32 * 0.001,
            self.gravity,
            home,
            pos,
            c.player_size(),
        );
        let player = overlap && !h.flag.ignore_owner;
        h.flag.ignore_owner = overlap;
        if let Some(id) = if player { Some(PLAYER) } else { other } {
            self.sync_flag(pos, c)?;
            let (h, f) = self.current.as_mut().unwrap();
            h.hud.clear();
            h.flag.motion = Some(Motion::live(world, pos, velocity, aim, c.player_size()));
            run_collision(&self.contact, h, f, id)?;
            h.flag.motion = None;
            self.gauge.message(h)?;
            c.match_state.goal = f.get(GAME, "goalJustScored").is_some_and(Val::truth);
            c.match_state.invincible = h.invincible;
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Carry {
    node: u32,
    offset: [f32; 3],
    home: crate::Shape,
}
impl Carry {
    pub fn read(defs: &Definitions, h: &Inventory, f: &Fields) -> Result<Self, String> {
        use crate::script::Value;
        let home = h
            .scene
            .as_ref()
            .ok_or("missing flag scene")?
            .home_flag(defs, f)?;
        let read = |key| defs.survey.field("TR2FlagImage", key);
        let Value::Number(n) = read("mountPoint")? else {
            return Err("missing flag mount".into());
        };
        if !(0. ..=31.).contains(n) || n.fract() != 0. {
            return Err("invalid flag mount".into());
        }
        let Value::Text(offset) = read("offset")? else {
            return Err("missing flag offset".into());
        };
        let Value::Text(file) = read("shapeFile")? else {
            return Err("missing flag shape".into());
        };
        if !home.file.eq_ignore_ascii_case(file) {
            return Err("distinct carry model needs a separate mesh".into());
        }
        Ok(Self {
            node: *n as u32,
            home,
            offset: crate::interior::vector(offset).map_err(|_| "invalid flag offset")?,
        })
    }
}
impl Live {
    pub(crate) fn carried_pose(
        &self,
        rig: &crate::shape::armour::AimRig,
        view: &crate::movement::ChaseView,
    ) -> Option<[f32; 8]> {
        use crate::shape::{armour::compose_rotation, axis_rotation, rotate};
        let image = self.current.as_ref()?.0.flag.image.as_ref()?;
        if image.0 != "tr2flagimage" {
            return None;
        }
        let index = *rig.mounts.get(&self.carry.node)?;
        if index >= view.pose.count as usize {
            return None;
        }
        let [a, b, c, d, x, y, z, _] = view.pose.bones[index];
        let bone = [a, b, c, d];
        let yaw = axis_rotation([0., 0., 1.], (-view.body[10]).atan2(view.body[9])).ok()?;
        let q = compose_rotation(yaw, bone).ok()?;
        let local = rotate(bone, self.carry.offset);
        let attachment = rotate(yaw, [x + local[0], y + local[1], z + local[2]]);
        // Cancel the baked home transform before applying the animated mount.
        let [a, b, c, d] = self.carry.home.rotation;
        let q = compose_rotation(q, [-a, -b, -c, d]).ok()?;
        let pivot = rotate(q, self.carry.home.position);
        let [x, y, z] = std::array::from_fn(|i| view.body[i] + attachment[i] - pivot[i]);
        Some([q[0], q[1], q[2], q[3], x, y, z, 1.])
    }
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_catch_bonus() {
    let mut files = super::super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
    let initial =
        super::super::mission::Scene::read(&files["missions/treasureisland.mis"], 1).unwrap();
    let scenario = |defs: &Definitions, speed: f32| {
        let scene = initial.clone();
        let (mut h, mut f) = run(defs, 1, 5000, None, false, None, Some(scene)).unwrap();
        let pos =
            crate::script::runtime::as_vector(&h.call(Some(FLAG), "getposition", &[]).unwrap())
                .unwrap();
        Updates::read(defs, &h)
            .unwrap()
            .advance(&mut h, &mut f, pos, 5000)
            .unwrap();
        h.flag.motion = Some(Motion {
            velocity: V(0., speed, 0.),
            aim: V(0., 1., 0.),
            size: V(2., 2., 4.),
            terrain: pos.2,
        });
        run_collision(&collision(defs, &h).unwrap(), &mut h, &mut f, PLAYER).unwrap();
        h.hud.clear();
        Updates::read(defs, &h)
            .unwrap()
            .advance(&mut h, &mut f, pos, 6500)
            .unwrap();
        let tiger=h.hud.iter().any(|(key,args)|key=="play2d" && matches!(args.as_slice(),[Text(name)] if name.eq_ignore_ascii_case("NounTigerSound")));
        assert_eq!(tiger, speed > 0.);
        f.get(GAME, "currentBonus").unwrap().number().unwrap()
    };
    let defs = super::super::load(&files).unwrap();
    assert_eq!(scenario(&defs, 0.), 0.);
    assert_eq!(scenario(&defs, 90.), 3.);
    let mut changed = files.remove("scripts/tr2nouns.cs").unwrap();
    let key = b"$NounList[0,3,0]";
    let start = changed.windows(key.len()).position(|w| w == key).unwrap();
    let i = changed[start..]
        .windows(10)
        .position(|w| w == b"value = 3;")
        .unwrap();
    changed[start + i + 8] = b'9';
    files.insert("scripts/tr2nouns.cs".into(), changed);
    let defs = super::super::load(&files).unwrap();
    assert_eq!(scenario(&defs, 90.), 9.);
}
