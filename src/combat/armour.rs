//! Armour callbacks share one transaction across shield, health and cloak changes.
use super::{Combat, Hit, DEATH};
use crate::{
    collision::V,
    script::{
        events::{Action, Recloak},
        runtime::{Fields, Native, Program, Val},
        Definitions,
    },
    settings::shield::{Shield, EXPLOSION, GROUND, LAVA},
    targets::Damage,
};

const DATA: u32 = 1;
const TARGET: u32 = 2;
const CLIENT: u32 = 3;
const OTHER: u32 = 4;
const OTHER_CLIENT: u32 = 5;
const GAME: u32 = 6;

#[derive(Debug)]
pub(crate) struct Scripts {
    pub(super) liquid: Option<super::liquid::Scripts>,
    damage: [Program; 3],
    impact: [Program; 3],
    pub(crate) kinds: [f32; LAVA + 1],
    pub(crate) team_damage: bool,
}
impl Scripts {
    pub(crate) fn load(defs: &Definitions, kinds: [f64; LAVA + 1]) -> Result<Self, String> {
        Self::for_profiles(
            defs,
            kinds.map(|n| n as f32),
            [
                "LightMaleHumanArmor",
                "MediumMaleHumanArmor",
                "HeavyMaleHumanArmor",
            ],
        )
    }
    pub(crate) fn for_profiles(
        defs: &Definitions,
        kinds: [f32; LAVA + 1],
        names: [&str; 3],
    ) -> Result<Self, String> {
        let bind = |method: &str| {
            let load = |name: &str| {
                Program::datablock_with_objects(
                    defs,
                    DATA,
                    name,
                    method,
                    &[("Game", GAME, "OfflineGame")],
                    &["playpain"],
                )
            };
            Ok::<_, String>([load(names[0])?, load(names[1])?, load(names[2])?])
        };
        Ok(Self {
            liquid: Some(super::liquid::Scripts::load(defs)?),
            damage: bind("damageObject")?,
            impact: bind("onImpact")?,
            kinds,
            team_damage: defs.team_damage(),
        })
    }
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self {
            liquid: None,
            damage: std::array::from_fn(|_| {
                Program::test("(%d,%t,%s,%p,%n,%k,%v,%c){%t.applyDamage(%n * %d.damageScale[%k]);}")
            }),
            impact: std::array::from_fn(|_| {
                Program::test("(%d,%t,%s,%v,%speed){%t.applyDamage(%speed * %d.speedDamageScale);}")
            }),
            kinds: std::array::from_fn(|i| i as f32),
            team_damage: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct MatchState {
    pub now: Option<u32>,
    pub invincible: bool,
    pub goal: bool,
    pub delay: Option<Val>,
}
struct Frame<'a> {
    team_damage: bool,
    match_state: MatchState,
    teams: [u8; 2],
    shield: Option<&'a Shield>,
    profile: usize,
    hit: Hit,
    kind: f32,
    health: f32,
    maximum: f32,
    applied: f32,
    energy: f32,
    shield_flash: bool,
    flash: f32,
    cloaked: bool,
    pending: Recloak,
    time: u32,
}
impl Native for Frame<'_> {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            "$teamdamage" => Ok(Val::Num(u8::from(self.team_damage) as f32)),
            _ => Err(format!("unknown armour symbol {name}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "isobject", [obj]) => return Ok(Num(u8::from(matches!(obj, Object(_))) as f32)),
            (None, "getsimtime", []) => return Ok(Num(self.time as f32)),
            (Some(TARGET), "getposition", []) => return Ok(Vector(self.hit.point)),
            (Some(TARGET), "getstate", []) => {
                return Ok(Text(if self.health <= 0. { "Dead" } else { "Move" }.into()))
            }
            (Some(TARGET), "ismounted", []) => return Ok(Num(0.)),
            (Some(TARGET), "getownerclient", []) => return Ok(Object(CLIENT)),
            (Some(OTHER), "getownerclient", [])
                if self.hit.slot == EXPLOSION || self.hit.turret_team().is_some() =>
            {
                return Ok(Num(0.))
            }
            (Some(OTHER), "getownerclient", []) => return Ok(Object(OTHER_CLIENT)),
            (Some(OTHER), "getclassname", []) => {
                return Ok(Text(
                    if self.hit.turret_team().is_some() {
                        "Turret"
                    } else if self.hit.slot == EXPLOSION {
                        "StaticShape"
                    } else {
                        "Player"
                    }
                    .into(),
                ))
            }
            (Some(OTHER), "gettarget", []) if self.hit.turret_team().is_some() => {
                return Ok(Num(OTHER as f32))
            }
            (None, "gettargetsensorgroup", [Num(id)]) if *id == OTHER as f32 => {
                return Ok(Num(self.teams[1] as f32))
            }
            (Some(OTHER), "gettarget", []) => return Ok(Num(-1.)),
            (Some(CLIENT), "getsensorgroup", []) => return Ok(Num(self.teams[0].into())),
            (Some(OTHER_CLIENT), "getsensorgroup", []) => return Ok(Num(self.teams[1].into())),
            (Some(TARGET), "getenergylevel", []) => return Ok(Num(self.energy)),
            (Some(TARGET), "setenergylevel", [Num(n)]) if n.is_finite() && *n <= self.energy => {
                self.energy = n.max(0.)
            }
            (Some(TARGET), "playshieldeffect", [_]) => self.shield_flash = true,
            (Some(TARGET), "getdamageflash", []) => return Ok(Num(self.flash)),
            (Some(TARGET), "setdamageflash", [Num(n)]) if n.is_finite() => self.flash = *n,
            (Some(TARGET), "getdamagepercent", []) => {
                return Ok(Num(1. - self.health / self.maximum))
            }
            (Some(TARGET), "applydamage", [Num(n)])
                if *n >= 0. && (self.applied + *n).is_finite() =>
            {
                self.applied += *n;
                self.health = (self.health - *n).max(0.);
            }
            (Some(TARGET), "iscloaked", []) => return Ok(Num(u8::from(self.cloaked) as f32)),
            (Some(TARGET), "setcloaked", [value]) => self.cloaked = value.truth(),
            (Some(TARGET), "schedule", [Num(ms), Text(method), value])
                if method.eq_ignore_ascii_case("setcloaked") =>
            {
                return self
                    .pending
                    .events
                    .schedule(*ms, Action::Cloak(value.truth()))
            }
            (Some(TARGET), "getdamagelocation", [_]) => return Ok(Empty),
            // Offline mode has no scoring, separate body parts or pain voices.
            (Some(GAME), "onclientdamaged", [Object(CLIENT), _, _, _])
            | (Some(GAME), "onclientkilled", [Object(CLIENT), _, _, _, _])
            | (Some(TARGET), "setmomentumvector", [_])
            | (Some(TARGET), "blowup", [])
            | (None, "playpain", [Object(TARGET)]) => {}
            _ => return Err(format!("unsupported armour call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
impl<'a> Frame<'a> {
    fn new(damage: &Damage, profile: usize, health: f32, hit: Hit, time: u32) -> Self {
        Self {
            team_damage: damage.armour.team_damage,
            match_state: Default::default(),
            teams: [1, 2],
            shield: None,
            profile,
            hit,
            kind: damage.armour.kinds[hit.slot],
            health,
            maximum: damage.profiles[profile].health,
            applied: 0.,
            energy: 0.,
            shield_flash: false,
            flash: 0.,
            cloaked: false,
            pending: Default::default(),
            time,
        }
    }
    fn run(
        &mut self,
        damage: &Damage,
        range: &crate::targets::Range,
        target: Option<usize>,
        station: bool,
        impact_scale: Option<f32>,
    ) -> Result<(), String> {
        use Val::*;
        let mut fields = Fields::default();
        if let Some(shield) = self.shield {
            shield.bind(&mut fields, DATA, self.profile, &damage.armour.kinds);
        }
        let profile = &damage.profiles[self.profile];
        let scale = match self.hit.slot {
            slot if damage.armour.kinds[slot] != self.kind => None,
            crate::settings::shield::MINE => Some(profile.mine),
            crate::settings::shield::SATCHEL => Some(profile.satchel),
            GROUND => profile.ground,
            crate::settings::shield::CRASH => profile.crash,
            LAVA => profile.lava,
            crate::settings::shield::SHRIKE => profile.shrike,
            crate::settings::shield::SENTRY => profile.sentry,
            crate::settings::shield::AA => profile.aa,
            crate::settings::shield::TURRET_PLASMA => profile.turret_plasma,
            crate::settings::shield::TURRET_MISSILE => profile.turret_missile,
            crate::settings::shield::TURRET_ELF => profile.turret_elf,
            crate::settings::shield::LANDSPIKE => profile.landspike,
            crate::settings::shield::SPIDER => profile.spider,
            EXPLOSION => Some(profile.explosion),
            slot => Some(profile.scale[slot]),
        };
        fields.put(
            DATA,
            &format!("damageScale[{}]", self.kind),
            scale.map_or(Empty, Num),
        );
        fields.put(
            GAME,
            "goalJustScored",
            Num(u8::from(self.match_state.goal) as f32),
        );
        fields.put(
            TARGET,
            "invincible",
            Num(u8::from(self.match_state.invincible) as f32),
        );
        fields.put(
            TARGET,
            "isShielded",
            Num(u8::from(self.shield.is_some()) as f32),
        );
        fields.put(
            TARGET,
            "station",
            if station {
                Text("station".into())
            } else {
                Empty
            },
        );
        self.teams = [
            range.team(target),
            self.hit
                .turret_team()
                .unwrap_or_else(|| range.team(self.hit.owner)),
        ];
        fields.put(OTHER, "team", Num(self.teams[1] as f32));
        fields.put(OTHER, "owner", Empty);
        fields.put(CLIENT, "team", Num(self.teams[0].into()));
        fields.put(OTHER_CLIENT, "team", Num(self.teams[1].into()));
        let h = self.hit;
        let kind = self.kind;
        if let Some(scale) = impact_scale {
            fields.put(DATA, "speedDamageScale", Num(scale));
            damage.armour.impact[self.profile].run(
                self,
                &mut fields,
                &[
                    Object(DATA),
                    Object(TARGET),
                    Num(0.),
                    Vector(h.momentum),
                    Num(h.amount),
                ],
            )?;
        } else {
            let source = if matches!(h.slot, GROUND | LAVA | crate::settings::shield::CRASH) {
                Num(0.)
            } else if h.slot != EXPLOSION && h.owner == target {
                Object(TARGET)
            } else {
                Object(OTHER)
            };
            damage.armour.damage[self.profile].run(
                self,
                &mut fields,
                &[
                    Object(DATA),
                    Object(TARGET),
                    source,
                    Vector(h.point),
                    Num(h.amount),
                    Num(kind),
                    Vector(h.momentum),
                    Empty,
                ],
            )?;
        }
        if let Some(delay) = fields.get(TARGET, "delayRoleChangeTime") {
            self.match_state.delay = Some(delay.clone());
        }
        self.pending.handle = fields.get(TARGET, "recloak").cloned();
        Ok(())
    }
}

impl Damage {
    pub(crate) fn practice_hit(
        &self,
        range: &crate::targets::Range,
        index: usize,
        profile: usize,
        health: f32,
        hit: Hit,
        event: (u32, f32),
    ) -> Result<f32, String> {
        let (time, kind) = event;
        let mut frame = Frame::new(self, profile, health, hit, time);
        frame.kind = kind;
        frame.run(self, range, Some(index), false, None)?;
        Ok(frame.applied)
    }
}

impl Combat {
    pub(crate) fn ground_impact(&mut self, point: V, delta: V, excess: f32) {
        self.armour_hit(
            Hit {
                point,
                momentum: delta,
                slot: GROUND,
                amount: excess,
                owner: None,
            },
            Some(self.settings.tuning.armour.damage_scale),
        );
    }
    #[cfg(test)]
    pub fn damage(&mut self, amount: f32) {
        self.armour_hit(
            Hit {
                slot: GROUND,
                owner: None,
                amount,
                point: V::default(),
                momentum: V::default(),
            },
            None,
        );
    }
    pub(crate) fn armour_hit(&mut self, hit: Hit, impact_scale: Option<f32>) {
        self.apply_hit(hit, impact_scale, None);
    }
    pub(crate) fn sourceless_damage(&mut self, point: V, amount: f32, kind: f32, flash: f32) {
        self.damage_flash = flash;
        // Like ground damage, the script sends a null source object.
        self.apply_hit(
            Hit {
                slot: GROUND,
                owner: None,
                amount,
                point,
                momentum: V::default(),
            },
            None,
            Some(kind),
        );
    }
    fn apply_hit(&mut self, hit: Hit, impact_scale: Option<f32>, kind: Option<f32>) {
        let damage = &self.settings.damage;
        let mut frame = Frame::new(
            damage,
            self.player_profile,
            self.status.health,
            hit,
            self.time_ms,
        );
        if let Some(kind) = kind {
            frame.kind = kind;
        }
        frame.match_state = self.match_state.clone();
        frame.time = self.match_state.now.unwrap_or(self.time_ms);
        frame.maximum = self.settings.tuning.armour.health;
        frame.energy = self.energy;
        frame.flash = self.damage_flash;
        frame.cloaked = self.cloak == Some(0);
        if self.shield_active() {
            frame.shield = self.settings.shield.as_deref();
        }
        if let Err(e) = frame.run(damage, &self.range, None, self.in_station, impact_scale) {
            self.callback_error = true;
            eprintln!("armour hit: {e}");
            return;
        }
        self.match_state = frame.match_state.clone();
        if frame.shield.is_some() {
            self.energy = frame.energy;
            if frame.shield_flash {
                self.shield_flash = 1.;
            }
        }
        self.damage_flash = frame.flash;
        let died = self.status.health > 0. && frame.health == 0.;
        self.status.health = frame.health;
        if died {
            let kind = frame.kind;
            self.unmount_energy_pack();
            self.station_cloaked = false;
            self.client_killed(kind, hit);
            self.stop_elf();
            self.stop_targeter();
            self.status.events |= DEATH;
        } else if frame.pending.events.next().is_some() {
            self.cloak = frame.pending.events.remaining();
            self.recloak = frame.pending;
        } else if frame.cloaked != (self.cloak == Some(0)) {
            self.cloak = frame.cloaked.then_some(0);
            self.recloak = Default::default();
        }
        self.update_shield(0., None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the local base game installer"]
    fn ground_self_enemy_and_failed_callbacks() {
        let mut files = std::collections::BTreeMap::new();
        crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |name, bytes| {
            if Definitions::selected(name) {
                files.insert(name.to_owned(), bytes.to_vec());
            }
        })
        .unwrap();
        let path = "scripts/player.cs";
        let source = String::from_utf8(files[path].clone()).unwrap();
        let mut make = |script: String| {
            files.insert(path.to_string(), script.into_bytes());
            let defs = Definitions::load(&files).unwrap();
            let mut c = Combat::default();
            let damage = std::sync::Arc::get_mut(&mut c.settings.damage).unwrap();
            let crate::script::Value::Number(id) = defs.globals["$damagetype::ground"] else {
                panic!()
            };
            let mut kinds = std::array::from_fn(|i| i as f64);
            kinds[GROUND] = id;
            damage.armour = Scripts::load(&defs, kinds).unwrap();
            c
        };
        let mut c = make(source.clone());
        let before = c.status.health;
        c.ground_impact(V::default(), V(0., 0., -10.), 10.);
        assert!(
            (before - c.status.health - 10. * c.settings.tuning.armour.damage_scale).abs() < 1e-5
        );
        let hit = Hit {
            slot: 0,
            amount: 0.2,
            owner: Some(0),
            point: V::default(),
            momentum: V::default(),
        };
        let mut floor = crate::collision::World::empty();
        floor.insert(V(-10., -10., 0.), V(10., -10., 0.), V(0., 10., 0.));
        for (script, expected) in [
            (source.clone(), 0.),
            (source.replace("if(!$teamDamage &&", "if(false &&"), 0.2),
        ] {
            let mut friendly = make(script);
            assert!(friendly.range.place_on_team(
                &floor,
                &friendly.settings.damage,
                V(0., 0., 5.),
                V(0., 0., -1.),
                0,
                1
            ));
            friendly.armour_hit(hit, None);
            assert!((before - friendly.status.health - expected).abs() < 1e-5);
        }
        let mut c = make(source.replace(
            "%targetTeam = %targetClient.team;",
            "%targetTeam = %targetClient.team + 1;",
        ));
        c.armour_hit(hit, None);
        assert_eq!(c.status.health, before);
        c.armour_hit(Hit { owner: None, ..hit }, None);
        assert!((before - c.status.health - 0.2).abs() < 1e-5);

        let mut c = make(source.replace(
            "%targetObject.applyDamage(%amount);",
            "%targetObject.applyDamage(%amount / 2);",
        ));
        c.armour_hit(hit, None);
        assert!((before - c.status.health - 0.1).abs() < 1e-5);
        let mut c =
            make(source.replace("playPain( %targetObject );", "%targetObject.unavailable();"));
        c.settings.shield = Some(Shield::fixture().into());
        c.mount_shield();
        c.toggle_shield();
        c.energy = 0.5;
        c.cloak = Some(0);
        c.armour_hit(hit, None);
        assert_eq!((c.status.health, c.energy, c.cloak), (before, 0.5, Some(0)));
        assert!(c.shield_active() && c.recloak.events.next().is_none());
        assert_eq!(c.damage_flash, 0.);
    }

    #[test]
    fn indexed_scale_default_and_callback_control_absorption() {
        let callback = || {
            Program::test(
                r#"(%data,%targetObject,%source,%position,%amount,%damageType,%mom,%client){
            %s=%data.shieldDamageScale[%damageType];
            if(%s $= "") %s=2;
            %e=%targetObject.getEnergyLevel();
            %cost=%s * %amount * %data.energyPerDamagePoint;
            if(%cost <= %e){
                %e-=%cost;
                %targetObject.setEnergyLevel(%e);
                %targetObject.playShieldEffect("0 0 1");
                return 0;
            }
            %targetObject.setEnergyLevel(0);
            %targetObject.applyDamage(%amount / 3);
        }"#,
            )
        };

        let mut damage = Damage::fixture();
        damage.armour.damage = std::array::from_fn(|_| callback());
        let shield = Shield::fixture();
        let run = |profile, slot, energy, amount| {
            let hit = Hit {
                slot,
                amount,
                owner: None,
                point: V::default(),
                momentum: V::default(),
            };
            let mut frame = Frame::new(&damage, profile, 1., hit, 0);
            frame.shield = Some(&shield);
            frame.energy = energy;
            frame
                .run(&damage, &Default::default(), None, false, None)
                .unwrap();
            (frame.energy, frame.applied, frame.shield_flash)
        };
        assert_eq!(run(0, 0, 10., 0.5), (0., 0., true));
        assert_eq!(run(1, 0, 10., 0.5), (7.5, 0., true));
        assert_eq!(run(1, 1, 5., 0.75), (0., 0.25, false));
    }
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_damage() {
    let (mut inv, mut settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let source = inv.resources.get_mut("scripts/tr2packages.cs").unwrap();
    let key = b"%targetObject.delayRoleChangeTime = getSimTime();";
    let pos = source.windows(key.len()).position(|x| x == key).unwrap();
    source.splice(
        pos..pos + key.len(),
        b"%targetObject.delayRoleChangeTime = getSimTime() - 7;"
            .iter()
            .copied(),
    );
    let mut terrain = inv.terrain("treasureisland").unwrap();
    terrain.configure_player(&inv, &mut settings).unwrap();
    let mut c = Combat::new(Default::default(), settings);
    let mut live = terrain.tr2.take().unwrap();
    live.tick(&mut c, V::default(), 0).unwrap();
    let mut floor = crate::collision::World::empty();
    floor.insert(V(-10., -10., 0.), V(10., -10., 0.), V(0., 10., 0.));
    assert!(c.range.place_on_team(
        &floor,
        &c.settings.damage,
        V(0., 0., 10.),
        V(0., 0., -1.),
        0,
        1
    ));
    let mut hit = Hit {
        slot: 0,
        amount: 0.1,
        owner: Some(0),
        point: V::default(),
        momentum: V::default(),
    };
    let start = c.status.health;
    c.match_state.goal = true;
    c.armour_hit(hit, None);
    assert!(c.match_state.delay.is_none());
    c.match_state.goal = false;
    c.armour_hit(hit, None);
    assert_eq!(
        c.match_state.delay,
        Some(Val::Num(c.match_state.now.unwrap() as f32 - 7.))
    );
    assert_eq!(c.status.health, start);
    hit.owner = None;
    c.match_state.invincible = true;
    c.armour_hit(hit, None);
    assert_eq!(c.status.health, start);
    c.match_state.invincible = false;
    c.armour_hit(hit, None);
    assert!(c.status.health < start);
    assert!(!c.callback_error);
}
