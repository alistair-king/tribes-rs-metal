//! Flag possession requests emitted by the offline match scripts.
use super::*;
use crate::script::tr2::mission::{FLAG, FLAG_DATA};

#[derive(Clone, Default)]
pub(super) struct Binding {
    render: i32,
    visible: i32,
    scoped: bool,
    damage: Vec<(V, f32, f32)>,
    flash: f32,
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
            | (Object(FLAG), "dropper" | "carrier" | "specialpass" | "droppername") => Ok(Empty),
            _ => Err(format!("unknown spawn field {obj:?}.{key}")),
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
            (None, "settargetsensorgroup", _) => {
                return self
                    .scene
                    .as_mut()
                    .ok_or("missing scene")?
                    .call(id, name, args)
            }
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
            (Some(PLAYER), "damage", [Num(0.), Vector(p), Num(amount), Num(kind)]) => {
                self.flag.damage.push((*p, *amount, *kind))
            }
            (
                None,
                "messageall" | "messageteam" | "messageteamexcept" | "logecho"
                | "flagbonus.evaluate",
                _,
            ) => self.hud.push((name.into(), args.to_vec())),
            (Some(GAME), "schedule", [Num(ms), Text(method), params @ ..]) => {
                let action = match (method.to_lowercase().as_str(), params) {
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
    let mut host = h.clone();
    let mut fields = f.clone();
    Program::datablock_with_objects(
        defs,
        FLAG_DATA,
        "TR2Flag1",
        "onCollision",
        &[
            ("Game", GAME, "TR2Game DefaultGame"),
            ("MissionGroup", 10, "SimGroup"),
            ("MissionArea", 11, "MissionArea"),
            ("", FLAG, "Item ShapeBase"),
        ],
        &[
            ".flagreturn",
            ".dropflag",
            ".goalcollision",
            ".observeobject",
        ],
    )?
    .run(
        &mut host,
        &mut fields,
        &[Object(FLAG_DATA), Object(FLAG), Object(PLAYER)],
    )?;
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
        return Err("missing goalie possession state".into());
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
    let updates = Updates::read(&defs).unwrap();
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
    Updates::read(&edited)
        .unwrap()
        .advance(&mut h, &mut f, pos, 7000)
        .unwrap();
    assert_eq!(f.global_value("$teamScore[1]"), Some(&Num(4.)));
}
