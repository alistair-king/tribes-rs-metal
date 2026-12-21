//! Vehicle and player liquid callbacks use the same mission liquid IDs.
//! The scripts own the damage amounts, schedule handles and cancellation.
use super::{Combat, Hit, UP, V};
use crate::{
    script::{
        events::{Action, Events},
        runtime::{as_vector, Fields, Native, Program, Val},
        Definitions,
    },
    settings::shield::LAVA,
    LiquidType,
};
use Val::*;

const DATA: u32 = 1;
const ENTITY: u32 = 2;

#[derive(Debug)]
pub(super) struct Scripts {
    enter: [Program; 3],
    leave: [Program; 3],
    damage: Program,
}
impl Scripts {
    fn callbacks(&self, profile: usize) -> Callbacks<'_> {
        Callbacks {
            enter: &self.enter[profile],
            leave: &self.leave[profile],
            damage: &self.damage,
        }
    }

    pub(super) fn load(defs: &Definitions) -> Result<Self, String> {
        let bind = |method: &str| {
            let link = |block: &str| {
                Program::datablock_with_objects(
                    defs,
                    DATA,
                    block,
                    method,
                    &[("", ENTITY, "Player")],
                    &[".damageobject"],
                )
            };
            Ok::<_, String>([
                link("LightMaleHumanArmor")?,
                link("MediumMaleHumanArmor")?,
                link("HeavyMaleHumanArmor")?,
            ])
        };
        Ok(Self {
            enter: bind("onEnterLiquid")?,
            leave: bind("onLeaveLiquid")?,
            damage: Program::objects_with_deferred(
                defs,
                "Player::liquidDamage",
                &[],
                &[".damageobject"],
            )?,
        })
    }
}

#[derive(Default)]
pub(super) struct Session {
    inside: Option<LiquidType>,
    events: Events,
    fields: Fields,
}

enum Subject<'a> {
    Player(&'a mut Combat),
    Vehicle(&'a mut VehicleState),
}

struct Host<'a> {
    subject: Subject<'a>,
    events: &'a mut Events,
}
impl Native for Host<'_> {
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Object(ENTITY), "ldamageschedule") => Ok(Empty),
            (Object(DATA), "nummountpoints") if matches!(self.subject, Subject::Vehicle(_)) => {
                Ok(Num(0.))
            }
            _ => Err(format!("unbound liquid field {obj:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (&mut self.subject, id, name, args) {
            (Subject::Vehicle(v), Some(ENTITY), "setheat", [Num(value)]) if value.is_finite() => {
                v.heat = value.clamp(0., 1.);
                Ok(Empty)
            }
            (Subject::Vehicle(v), Some(ENTITY), "getdamagestate", []) => Ok(Text(
                if v.destroyed { "Destroyed" } else { "Enabled" }.into(),
            )),
            (Subject::Vehicle(_), Some(ENTITY), "getdatablock", []) => Ok(Object(DATA)),
            (
                Subject::Vehicle(v),
                Some(DATA),
                "damageobject",
                [Object(ENTITY), Num(0.), point, Num(amount), Num(kind)],
            ) if amount.is_finite() && *amount >= 0. => {
                let V(x, y, z) = as_vector(point)?;
                v.hits.push(VehicleHit {
                    amount: *amount,
                    kind: *kind,
                    point: [x, y, z],
                });
                Ok(Empty)
            }
            (Subject::Player(combat), Some(ENTITY), "getstate", []) => Ok(Text(
                if combat.status.health <= 0. {
                    "Dead"
                } else {
                    "Move"
                }
                .into(),
            )),
            (
                _,
                Some(ENTITY),
                "schedule",
                [Num(ms), Text(method), Object(DATA), Num(amount), Num(kind)],
            ) if method.eq_ignore_ascii_case("liquidDamage") => self.events.schedule(
                *ms,
                Action::LiquidDamage {
                    amount: *amount,
                    kind: *kind,
                },
            ),
            (_, None, "cancel", [handle]) => self.events.cancel(handle),
            // Route the original damageObject call through the shared armour
            // transaction so shield, cloak and death callbacks see this hit.
            (
                Subject::Player(combat),
                Some(DATA),
                "damageobject",
                [Object(ENTITY), Num(0.), point, Num(amount), Num(kind)],
            ) if *kind == combat.settings.damage.armour.kinds[LAVA]
                && *amount >= 0.
                && amount.is_finite() =>
            {
                combat.armour_hit(
                    Hit {
                        slot: LAVA,
                        owner: None,
                        point: as_vector(point)?,
                        amount: *amount,
                        momentum: V::default(),
                    },
                    None,
                );
                Ok(Empty)
            }
            _ => Err(format!("unbound liquid operation {id:?}.{name} {args:?}")),
        }
    }
}

impl Combat {
    pub(super) fn step_liquid(&mut self, feet: V, elapsed: u32) -> Result<(), String> {
        let profile = self.player_profile;
        let half = self.settings.damage.profiles[profile].size.2 * 0.5;
        let coverage = self.water.coverage(feet + UP * half, half);
        let current = (coverage > 0.).then_some(self.water.kind);
        if self.liquid.inside == current && self.liquid.events.next().is_none() {
            return Ok(());
        }
        let damage = self.settings.damage.clone();
        let Some(scripts) = &damage.armour.liquid else {
            return Ok(());
        };
        let mut session = std::mem::take(&mut self.liquid);
        let result = session.step(
            Subject::Player(self),
            scripts.callbacks(profile),
            current,
            coverage,
            elapsed,
        );
        self.liquid = session;
        result
    }
}

struct Callbacks<'a> {
    enter: &'a Program,
    leave: &'a Program,
    damage: &'a Program,
}

impl Session {
    fn step(
        &mut self,
        subject: Subject<'_>,
        scripts: Callbacks<'_>,
        current: Option<LiquidType>,
        coverage: f32,
        mut elapsed: u32,
    ) -> Result<(), String> {
        let mut host = Host {
            subject,
            events: &mut self.events,
        };
        // Process an observed exit before a timer due on this step.
        if let Some(old) = self.inside.filter(|_| self.inside != current) {
            scripts.leave.run(
                &mut host,
                &mut self.fields,
                &[Object(DATA), Object(ENTITY), Num(old as u8 as f32)],
            )?;
        }
        // Dispatch at the scheduled instant and carry the fractional tick
        // forward so repeating calls do not accumulate rounding delay.
        while let Some(remaining) = host.events.remaining() {
            let dt = elapsed.min(remaining);
            elapsed -= dt;
            let due = host.events.advance(dt).collect::<Vec<_>>();
            if due.is_empty() {
                break;
            }
            for event in due {
                let Action::LiquidDamage { amount, kind } = event else {
                    return Err("unexpected liquid event".into());
                };
                scripts.damage.run(
                    &mut host,
                    &mut self.fields,
                    &[Object(ENTITY), Object(DATA), Num(amount), Num(kind)],
                )?;
            }
        }
        if let Some(kind) = current.filter(|_| self.inside != current) {
            scripts.enter.run(
                &mut host,
                &mut self.fields,
                &[
                    Object(DATA),
                    Object(ENTITY),
                    Num(coverage),
                    Num(kind as u8 as f32),
                ],
            )?;
        }
        self.inside = current;
        Ok(())
    }
}

pub mod vehicle;
use vehicle::{VehicleHit, VehicleState};

#[cfg(test)]
fn volume(kind: LiquidType) -> super::Water {
    super::Water {
        x: -4.,
        y: -4.,
        width: 8.,
        height: 8.,
        bottom: Some(-1.),
        z: 1.,
        kind,
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn check_damage(settings: &crate::settings::Settings, changed: bool) {
    use LiquidType::*;
    let dt = if changed { 75 } else { 50 };
    for kind in [
        Water,
        OceanWater,
        RiverWater,
        StagnantWater,
        QuickSand,
        Lava,
        HotLava,
        CrustyLava,
    ] {
        for profile in 0..3 {
            let mut c = Combat::new(volume(kind), settings.clone());
            c.player_profile = profile;
            let amount = match kind {
                HotLava if changed => 0.02,
                Lava | HotLava | CrustyLava => 0.0325,
                _ => 0.,
            };
            let initial = c.status.health;
            let inside = V::default();
            let outside = UP * 2.;
            c.step_liquid(inside, 8).unwrap();
            assert!(
                (initial - c.status.health - amount).abs() < 1e-5,
                "{kind:?} {profile} {}",
                c.status.health
            );
            if amount == 0. {
                assert_eq!(c.liquid.events.next(), None);
                c.step_liquid(outside, 8).unwrap();
                continue;
            }
            assert_eq!(c.liquid.events.remaining(), Some(dt));
            c.step_liquid(inside, dt - 1).unwrap();
            assert!((initial - c.status.health - amount).abs() < 1e-5);
            c.step_liquid(inside, 1).unwrap();
            assert!((initial - c.status.health - 2. * amount).abs() < 1e-5);
            c.step_liquid(outside, dt).unwrap();
            assert_eq!(c.liquid.events.next(), None);
            c.step_liquid(outside, 500).unwrap();
            assert!((initial - c.status.health - 2. * amount).abs() < 1e-5);
            c.step_liquid(inside, 8).unwrap();
            assert!((initial - c.status.health - 3. * amount).abs() < 1e-5);
            for _ in 0..50 {
                c.step_liquid(inside, 8).unwrap();
            }
            assert!((initial - c.status.health - (3 + 400 / dt) as f32 * amount).abs() < 1e-5);
            assert!(!c.callback_error);
        }
    }
}

#[test]
#[ignore = "local installer"]
fn liquid_damage() {
    let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    check_damage(&s, false);
    let mut c = Combat::new(volume(LiquidType::Lava), s);
    let world = super::World::empty();
    for _ in 0..160 {
        c.tick(
            0.008,
            &world,
            UP * crate::movement::EYE,
            &mut V::default(),
            UP,
        );
    }
    assert_eq!(c.status.health, 0.);
    assert!(c.status.events & super::DEATH != 0);
    assert_eq!(c.liquid.events.next(), None);
    assert!(!c.callback_error);
}

#[test]
fn script_controls_cancellation_and_repeat_deadlines() {
    let mut c = Combat {
        water: volume(LiquidType::Water),
        ..Default::default()
    };
    let scripts = Scripts {
        enter: std::array::from_fn(|_| {
            Program::test(
                r#"(%data,%obj,%coverage,%kind){
            %obj.lDamageSchedule=%obj.schedule(11,"liquidDamage",%data,%coverage,%kind);
        }"#,
            )
        }),
        leave: std::array::from_fn(|_| {
            Program::test(
                r#"(%data,%obj,%kind){
            if(%kind==0) cancel(%obj.lDamageSchedule);
        }"#,
            )
        }),
        damage: Program::test(
            r#"(%obj,%data,%n,%kind){
            %obj.lDamageSchedule=%obj.schedule(11,"liquidDamage",%data,%n,%kind);
        }"#,
        ),
    };
    let mut session = Session::default();
    let mut step = |kind, dt| {
        session
            .step(
                Subject::Player(&mut c),
                scripts.callbacks(0),
                kind,
                0.25,
                dt,
            )
            .unwrap();
        session.events.remaining()
    };
    assert_eq!(step(Some(LiquidType::Water), 8), Some(11));
    assert_eq!(step(Some(LiquidType::Water), 24), Some(9));
    assert_eq!(step(None, 9), None);
    assert_eq!(step(Some(LiquidType::RiverWater), 8), Some(11));
    // The synthetic river callback deliberately leaves its timer active.
    assert_eq!(step(None, 14), Some(8));
}
