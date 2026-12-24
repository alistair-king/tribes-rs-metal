//! Stage damageObject and any resulting onDamage together. The offline host
//! delivers the level change after damageObject returns.
#[cfg(test)]
use super::Definitions;
use super::{Blast, Data};
use crate::{
    collision::V,
    combat::Hit,
    script::runtime::{Fields, Native, Program, Val},
};
use std::sync::Arc;

const DATA: u32 = 1;
const OBJECT: u32 = 2;
const SOURCE: u32 = 3;
const CLIENT: u32 = 4;
const SOURCE_DATA: u32 = 5;
const GAME: u32 = 6;

#[derive(Debug)]
pub(crate) struct Rules {
    damage: Program,
    impact: Option<Program>,
    changed: Program,
    fields: Fields,
    kinds: Vec<f32>,
    explosion: f32,
    team_damage: bool,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) enum Condition {
    #[default]
    Enabled,
    Disabled,
    Destroyed,
}
impl Condition {
    fn parse(name: &str) -> Result<Self, String> {
        match name.to_ascii_lowercase().as_str() {
            "enabled" => Ok(Self::Enabled),
            "disabled" => Ok(Self::Disabled),
            "destroyed" => Ok(Self::Destroyed),
            _ => Err(format!("unknown damage state {name}")),
        }
    }
    pub(crate) fn value(self) -> Val {
        Val::Text(
            match self {
                Self::Enabled => "Enabled",
                Self::Disabled => "Disabled",
                Self::Destroyed => "Destroyed",
            }
            .into(),
        )
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct State {
    pub last_team: Option<u8>,
    pub last_client: Option<Attacker>,
    pub damage: f32,
    pub energy: f32,
    pub condition: Condition,
    pub blast: Option<Blast>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Attacker {
    Local,
    Peer(usize),
}
impl Attacker {
    pub(crate) fn other_perspective(self) -> Self {
        match self {
            Self::Local => Self::Peer(0),
            Self::Peer(0) => Self::Local,
            other => other,
        }
    }
}
struct Frame {
    state: State,
    center: V,
    origin: V,
    team: Option<u32>,
    source_team: f32,
    time: u32,
    maximum: f32,
    explosion: f32,
    team_damage: bool,
}
impl Native for Frame {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            "$teamdamage" => Ok(Val::Num(u8::from(self.team_damage) as f32)),
            _ => Ok(Condition::parse(name)?.value()),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "getsimtime", []) => return Ok(Num(self.time as f32)),
            (None, "isobject", [v]) => return Ok(Num(u8::from(matches!(v, Object(_))) as f32)),
            (Some(SOURCE), "getownerclient", []) if self.source_team == 0. => return Ok(Empty),
            (Some(SOURCE), "getownerclient", []) => return Ok(Object(CLIENT)),
            (Some(SOURCE), "getclassname", []) if self.source_team == 0. => {
                return Ok(Text("StaticShape".into()))
            }
            (Some(SOURCE), "gettarget", []) => return Ok(Num(SOURCE as f32)),
            (None, "gettargetsensorgroup", [Num(id)]) if *id == SOURCE as f32 => {
                return Ok(Num(self.source_team))
            }
            (Some(CLIENT), "getsensorgroup", []) => return Ok(Num(self.source_team)),
            (Some(OBJECT), "getmountnodeobject", [Num(_)]) => return Ok(Num(0.)),
            (None, "gettargetsensorgroup", [Num(_)]) => {
                return Ok(Num(self.team.map_or(-1., |t| t as f32)))
            }
            (Some(SOURCE), "getdatablock", []) => return Ok(Object(SOURCE_DATA)),
            (Some(OBJECT), "getdatablock", []) => return Ok(Object(DATA)),
            (Some(OBJECT), "gettarget", []) => {
                return Ok(Num(if self.team.is_some() {
                    OBJECT as f32
                } else {
                    -1.
                }))
            }
            (None, "istargetfriendly", [Num(id), Num(team)]) if *id == OBJECT as f32 => {
                return Ok(Num(
                    u8::from(self.team.is_some_and(|t| t as f32 == *team)) as f32
                ))
            }
            (Some(OBJECT), "isenabled", []) => {
                return Ok(Num(
                    u8::from(self.state.condition == Condition::Enabled) as f32
                ))
            }
            (Some(OBJECT), "getenergylevel", []) => return Ok(Num(self.state.energy)),
            (Some(OBJECT), "setenergylevel", [Num(n)])
                if n.is_finite() && *n <= self.state.energy =>
            {
                self.state.energy = n.max(0.)
            }
            (Some(OBJECT), "playshieldeffect", [_]) => {}
            (Some(OBJECT), "getdamagelevel", []) => return Ok(Num(self.state.damage)),
            (Some(OBJECT), "applydamage", [Num(n)])
                if *n >= 0. && (self.state.damage + *n).is_finite() =>
            {
                self.state.damage += n
            }
            (Some(OBJECT), "getdamagestate", []) => return Ok(self.state.condition.value()),
            (Some(OBJECT), "getposition", []) => return Ok(Vector(self.origin)),
            (Some(OBJECT), "playaudio", [Num(_), Empty]) => {}
            (Some(OBJECT), "getworldboxcenter", []) => return Ok(Vector(self.center)),
            (Some(OBJECT), "setdamagestate", [Text(s)]) => {
                self.state.condition = Condition::parse(s)?
            }
            (Some(OBJECT), "setdamagelevel", [Num(n)]) if (0.0..=self.maximum).contains(n) => {
                self.state.damage = *n
            }
            (
                None,
                "radiusexplosion",
                [Object(OBJECT), Vector(p), Num(radius), Num(damage), Num(kick), Object(OBJECT), Num(kind)],
            ) if *kind == self.explosion
                && *p == self.center
                && self.state.blast.is_none()
                && *radius > 0.
                && [radius, damage, kick]
                    .into_iter()
                    .all(|x| (0.0..=1e6).contains(x)) =>
            {
                self.state.blast = Some(Blast {
                    radius: *radius,
                    damage: *damage,
                    kick: *kick,
                });
            }
            _ => {
                return Err(format!(
                    "unsupported static shape call {id:?}.{name} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}

impl Rules {
    pub(super) fn read(data: &Data, types: &[f64], explosion: f32) -> Result<Arc<Self>, String> {
        let Data(defs, name) = *data;
        let mut fields = Fields::default();
        let flag = |key: &str| -> Result<bool, String> {
            Ok(defs.survey.optional_field(name, key)?.is_some() && data.flag(key)? != 0)
        };
        for key in [
            "noIndividualDamage",
            "noDamageInSiege",
            "deployedObject",
            "isShielded",
        ] {
            fields.put(DATA, key, Val::Num(u8::from(flag(key)?) as f32));
        }
        for key in [
            "disabledLevel",
            "destroyedLevel",
            "maxDamage",
            "expDmgRadius",
            "expDamage",
            "expImpulse",
            "energyPerDamagePoint",
            "minImpactSpeed",
            "speedDamageScale",
        ] {
            let value = if defs.survey.optional_field(name, key)?.is_some() {
                Val::Num(data.number(key, 0., 1e6)? as f32)
            } else {
                Val::Empty
            };
            fields.put(DATA, key, value);
        }
        if flag("isShielded")? {
            data.positive("energyPerDamagePoint")?;
        }
        for id in types {
            for base in ["damageScale", "shieldDamageScale"] {
                let key = format!("{base}[{id}]");
                let value = if defs.survey.optional_field(name, &key)?.is_none() {
                    Val::Empty
                } else if base == "shieldDamageScale" {
                    Val::Num(data.positive(&key)?)
                } else {
                    Val::Num(data.number(&key, 0., 100.)? as f32)
                };
                fields.put(DATA, &key, value);
            }
        }
        fields.put(GAME, "class", Val::Text("DefaultGame".into()));
        let bind = |method| {
            Program::datablock_with_objects(
                defs,
                DATA,
                name,
                method,
                &[("Game", GAME, "DefaultGame")],
                &["radiusexplosion"],
            )
        };
        Ok(Arc::new(Self {
            damage: bind("damageObject")?,
            impact: if defs
                .survey
                .blocks
                .get(&name.to_ascii_lowercase())
                .is_some_and(|v| {
                    v.len() == 1 && v[0].class.eq_ignore_ascii_case("FlyingVehicleData")
                }) {
                Some(bind("onImpact")?)
            } else {
                None
            },
            changed: bind("onDamage")?,
            fields,
            kinds: types.iter().map(|n| *n as f32).collect(),
            explosion,
            team_damage: defs.team_damage(),
        }))
    }
    pub(crate) fn update(
        &self,
        state: State,
        center: V,
        team: Option<u32>,
        action: Change,
        time: u32,
    ) -> Result<State, String> {
        use Val::*;
        let mut fields = self.fields.clone();
        let mut host = Frame {
            state,
            center,
            origin: center,
            team,
            source_team: 0.,
            time,
            maximum: fields
                .get(DATA, "maxdamage")
                .ok_or("missing maximum")?
                .number()?,
            explosion: self.explosion,
            team_damage: self.team_damage,
        };
        fields.put(OBJECT, "respawnTime", Empty);
        match action {
            Change::Impact { origin, delta } => {
                host.origin = origin;
                self.impact.as_ref().ok_or("unbound vehicle impact")?.run(
                    &mut host,
                    &mut fields,
                    &[
                        Object(DATA),
                        Object(OBJECT),
                        Num(0.),
                        Vector(delta),
                        Num(delta.length()),
                    ],
                )?;
            }
            Change::Hit(hit) | Change::TeamHit(hit, _) => {
                let kind = *self
                    .kinds
                    .get(hit.slot)
                    .ok_or("unsupported static damage type")?;
                if !hit.amount.is_finite() || hit.amount <= 0. {
                    return Err("invalid hit".into());
                }
                let generator = hit.slot == super::shield::EXPLOSION;
                let source_team = if let Some(team) = hit.turret_team() {
                    f32::from(team)
                } else if generator {
                    0.
                } else if let Change::TeamHit(_, team) = action {
                    f32::from(team)
                } else if hit.owner.is_some() {
                    2.
                } else {
                    1.
                };
                host.source_team = source_team;

                fields.put(
                    SOURCE,
                    "client",
                    if generator || hit.turret_team().is_some() {
                        Empty
                    } else {
                        Object(CLIENT)
                    },
                );
                fields.put(SOURCE, "team", Num(source_team));
                fields.put(CLIENT, "team", Num(source_team));
                fields.put(SOURCE_DATA, "catagory", Empty);
                self.damage.forward(
                    &mut host,
                    &mut fields,
                    &[
                        Object(DATA),
                        Object(OBJECT),
                        if hit.slot == super::shield::LAVA {
                            Num(0.)
                        } else {
                            Object(SOURCE)
                        },
                        Vector(hit.point),
                        Num(hit.amount),
                        Num(kind),
                    ],
                )?;
                // The script can keep the earlier attacker across disabled hits.
                if let Some(team) = fields.get(OBJECT, "lastDamagedByTeam") {
                    host.state.last_team = Some(team.number()? as u8);
                }
                if let Some(by) = fields.get(OBJECT, "lastDamagedBy") {
                    host.state.last_client = if *by == Object(CLIENT) {
                        Some(hit.owner.map_or(Attacker::Local, Attacker::Peer))
                    } else {
                        None
                    };
                }
            }
            Change::Repair(amount) if amount.is_finite() && amount > 0. => {
                host.state.damage = (state.damage - amount).max(0.)
            }
            _ => return Err("invalid repair".into()),
        }
        if host.state.damage != state.damage {
            self.changed
                .run(&mut host, &mut fields, &[Object(DATA), Object(OBJECT)])?;
        }
        Ok(host.state)
    }
}
pub(crate) enum Change {
    Hit(Hit),
    TeamHit(Hit, u8),
    Impact { origin: V, delta: V },
    Repair(f32),
}

#[cfg(test)]
impl Rules {
    pub(crate) fn fixture(generator: bool) -> Arc<Self> {
        let mut fields = Fields::default();
        for (key, n) in [
            ("maxDamage", if generator { 1.5 } else { 0.6 }),
            ("disabledLevel", if generator { 1. } else { 0.4 }),
            ("destroyedLevel", if generator { 1.5 } else { 0.6 }),
            ("expDmgRadius", 7.),
            ("expDamage", 1.),
            ("expImpulse", 10.),
        ] {
            fields.put(DATA, key, Val::Num(n));
        }
        let damage = if generator {
            Program::test(
                r#"(%d,%obj,%source,%p,%n,%type){
                %unit=5;
                if(%type==3) %unit=10;
                %energy=%obj.getEnergyLevel()-%n*%unit;
                if(%energy>=0) %obj.setEnergyLevel(%energy);
                else{
                    %obj.setEnergyLevel(0);
                    %n= -%energy/%unit;
                    if(%type==3) %n*=0.5;
                    %obj.applyDamage(%n);
                }
            }"#,
            )
        } else {
            Program::test("(%d,%obj,%source,%p,%n,%type){%obj.applyDamage(%n);}")
        };
        Arc::new(Self {
            team_damage: false,
            fields,
            damage,
            impact: None,
            explosion: 1.,
            kinds: vec![0., 1., 2., 3., 4., 5., 6., 7., 8., 9., 10.],
            changed: Program::test(
                r#"(%data,%unit){
            %level=%unit.getDamageLevel();
            if (%level >= %data.destroyedLevel) {
                %unit.setDamageState(Destroyed);
                %unit.setDamageLevel(%data.maxDamage);
            } else if (%level >= %data.disabledLevel) %unit.setDamageState(Disabled);
            else %unit.setDamageState(Enabled);
        }"#,
            ),
        })
    }
    pub(crate) fn fixture_with_callback(defs: &Definitions, explosion: f32) -> Arc<Self> {
        let mut rules = Self::fixture(true);
        let r = Arc::get_mut(&mut rules).unwrap();
        r.changed = Program::datablock_with_deferred(
            defs,
            DATA,
            "GeneratorLarge",
            "onDamage",
            &["radiusexplosion"],
        )
        .unwrap();
        r.explosion = explosion;
        rules
    }
    pub(crate) fn scales(&self) -> Vec<f32> {
        self.kinds
            .iter()
            .map(|n| {
                self.fields
                    .get(DATA, &format!("damageScale[{n}]"))
                    .unwrap()
                    .number()
                    .unwrap()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::Value;
    fn hit(slot: usize, amount: f32, enemy: bool) -> Change {
        Change::Hit(Hit {
            slot,
            owner: enemy.then_some(0),
            point: V(1., 2., 3.),
            momentum: V::default(),
            amount,
        })
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn stock_and_edited_static_damage() {
        let mut files = std::collections::BTreeMap::new();
        crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |path, b| {
            if Definitions::selected(path) {
                files.insert(path.to_owned(), b.to_vec());
            }
        })
        .unwrap();
        let statics = "scripts/staticshape.cs";
        let game = "scripts/defaultgame.cs";
        let source = String::from_utf8(files[statics].clone()).unwrap();
        let mode = String::from_utf8(files[game].clone()).unwrap();
        let mut load = |script: &str, game_source: &str, name: &str| {
            files.insert(statics.into(), script.as_bytes().to_vec());
            files.insert(game.into(), game_source.as_bytes().to_vec());
            let defs = Definitions::load(&files).unwrap();
            let ids = [
                "disc",
                "bullet",
                "grenade",
                "mortar",
                "plasma",
                "blaster",
                "laser",
                "elf",
                "shocklance",
                "missile",
                "explosion",
            ]
            .map(|key| {
                let Value::Number(n) = defs.globals[&format!("$damagetype::{key}")] else {
                    panic!()
                };
                n
            });
            Rules::read(
                &Data(&defs, name),
                &ids,
                ids[super::super::shield::EXPLOSION] as f32,
            )
            .unwrap()
        };
        let stock = load(&source, &mode, "GeneratorLarge");
        let apply = |rules: &Rules, state, team, change| {
            rules
                .update(state, V::default(), team, change, 125)
                .unwrap()
        };
        let full = State {
            energy: 50.,
            ..Default::default()
        };
        let first = apply(&stock, full, None, hit(0, 1., false));
        assert_eq!((first.damage, first.energy), (0., 20.));
        let overflow = apply(&stock, first, None, hit(3, 0.5, false));
        assert_eq!(overflow.energy, 0.);
        assert!((overflow.damage - (0.5 - 20. / 90.) * 2.).abs() < 1e-5);
        let friendly = apply(&stock, overflow, Some(1), hit(1, 2., false));
        assert!((friendly.damage - 0.8).abs() < 1e-5);
        assert_eq!(friendly.condition, Condition::Enabled);
        let disabled = apply(&stock, friendly, Some(1), hit(1, 0.2, true));
        assert_eq!(disabled.condition, Condition::Disabled);
        let protected = apply(&stock, disabled, Some(1), hit(1, 2., false));
        assert_eq!(protected.damage, disabled.damage);
        let wreck = apply(&stock, disabled, Some(1), hit(1, 2., true));
        assert_eq!((wreck.condition, wreck.damage), (Condition::Destroyed, 1.5));
        assert!(wreck.blast.is_some());

        let changed = load(
            &source.replace("%amount *= %damageScale;", "%amount *= %damageScale / 2;"),
            &mode,
            "GeneratorLarge",
        );
        let reduced = apply(&changed, first, None, hit(3, 0.5, false));
        assert!((reduced.damage - overflow.damage / 2.).abs() < 1e-5);
        let start = mode
            .find("function DefaultGame::allowsProtectedStatics")
            .unwrap();
        let mut edited_mode = mode[..start].to_string();
        edited_mode.push_str(&mode[start..].replacen("return false;", "return true;", 1));
        let immune = load(&source, &edited_mode, "GeneratorLarge");
        let result = apply(&immune, full, None, hit(3, 3., false));
        assert_eq!((result.damage, result.energy), (0., 50.));

        let broken = load(
            &source.replace(
                "%targetObject.applyDamage(%amount);",
                "%targetObject.applyDamage(%amount); %targetObject.unsupported();",
            ),
            &mode,
            "GeneratorLarge",
        );
        let err = broken
            .update(first, V::default(), None, hit(3, 0.5, false), 125)
            .unwrap_err();
        assert!(err.contains("unsupported static shape call"), "{err}");

        for name in ["DeployedMotionSensor", "DeployedPulseSensor"] {
            let rules = load(&source, &mode, name);
            let damaged = apply(&rules, State::default(), Some(1), hit(0, 0.5, false));
            assert_eq!(damaged.condition, Condition::Disabled);
            assert!((damaged.damage - 0.575).abs() < 1e-5);
            let fixed = apply(&rules, damaged, Some(1), Change::Repair(0.2));
            assert_eq!(fixed.condition, Condition::Enabled);
            let wreck = apply(
                &rules,
                fixed,
                Some(1),
                hit(super::super::shield::EXPLOSION, 1., false),
            );
            assert_eq!(wreck.condition, Condition::Destroyed);
            assert!(wreck.blast.is_none());
            let edited = load(
                &source.replace(
                    "%damage >= %this.disabledLevel",
                    "%damage >= %this.disabledLevel * 2",
                ),
                &mode,
                name,
            );
            let same_hit = apply(&edited, State::default(), Some(1), hit(0, 0.5, false));
            assert_eq!(same_hit.damage, damaged.damage);
            assert_eq!(same_hit.condition, Condition::Enabled);
        }
    }
}
