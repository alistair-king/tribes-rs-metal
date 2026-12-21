//! The projectile owns the script fields, timer and two audio channels.
//! Targets retain their energy and recharge between contacts.
use super::{Data, StateSound};
use crate::{
    collision::V,
    combat::{Hit, Weapon},
    image_state::Graph,
    script::{
        events::{Action, Events},
        runtime::{Fields, Native, Program, Val},
    },
};

const DATA: u32 = 1;
const SHOT: u32 = 2;
const TARGET: u32 = 3;
const PLAYER: u32 = 4;
const ARMOUR: u32 = 5;

const VICTIM_CLIENT: u32 = 7;
const LOCAL_CLIENT: u32 = 8;

#[derive(Debug)]
pub(crate) struct Rules {
    zap: Program,
    unzap: Program,
    check: Program,
    pub range: f32,
    pub end: crate::fire::Deconstruct,
    fields: Fields,
    sounds: Vec<(String, u32)>,
}
impl Rules {
    pub(super) fn read(
        arc: &Data,
        graph: &Graph,
        sounds: &mut Vec<StateSound>,
    ) -> Result<Self, String> {
        let defs = arc.0;
        let class = Data(defs, &graph.name).symbol("projectileType")?;
        let scene = |name: &str| Program::scene(defs, name, &[(DATA, arc.1)], &[(SHOT, class)]);
        let mut fields = Fields::default();
        for key in ["drainEnergy", "drainHealth", "directDamageType"] {
            fields.put(DATA, key, Val::Num(arc.number(key, 0., 65535.)? as f32));
        }
        fields.put(SHOT, "sourceObject", Val::Object(PLAYER));
        fields.put(PLAYER, "client", Val::Object(LOCAL_CLIENT));
        fields.put(TARGET, "client", Val::Object(VICTIM_CLIENT));
        fields.put(LOCAL_CLIENT, "team", Val::Num(1.));
        fields.put(TARGET, "zapSound", Val::Empty);
        fields.global("$teamDamage", Val::Num(0.));
        let mut bind = |name: &str| -> Result<_, String> {
            sounds.push(StateSound::read(defs, name, 0, Weapon::Elf)?);
            Ok((name.to_ascii_lowercase(), sounds.len() as u32))
        };
        let mut profiles = vec![bind(arc.symbol("fireSound")?)?];
        if defs.survey.optional_field(arc.1, "wetFireSound")?.is_some() {
            profiles.push(bind(arc.symbol("wetFireSound")?)?);
        }
        for name in ["ELFGunFireSound", "ELFHitTargetSound"] {
            if !profiles.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
                profiles.push(bind(name)?);
            }
        }
        Ok(Self {
            range: arc.positive("beamRange")?,
            zap: scene("ELFProjectileData::zapTarget")?,
            unzap: scene("ELFProjectileData::unzapTarget")?,
            check: scene("ELFProjectile::checkELFStatus")?,
            end: crate::fire::Deconstruct::read(defs, graph)?,
            fields,
            sounds: profiles,
        })
    }
    pub fn sound(&self, name: &str) -> Result<u32, String> {
        self.sounds
            .iter()
            .find(|s| s.0 == name)
            .map(|s| s.1)
            .ok_or_else(|| format!("unknown ELF audio {name}"))
    }
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct Power {
    pub level: f32,
    pub rate: f32,
    capacity: f32,
    base: f32,
}
impl Power {
    pub fn new(capacity: f32, base: f32) -> Self {
        Self {
            level: capacity,
            rate: base,
            capacity,
            base,
        }
    }
    pub fn fraction(&self) -> f32 {
        self.level / self.capacity
    }
    pub fn restore_rate(&mut self) {
        self.rate = self.base;
    }
    pub fn reset(&mut self) {
        self.level = self.capacity;
        self.rate = self.base;
    }
    pub fn tick(&mut self, dt: f32) {
        self.level = (self.level + self.rate * dt / crate::movement::ENERGY_INTERVAL)
            .clamp(0., self.capacity)
    }
}

#[derive(Default, Clone)]
pub(crate) struct Projector {
    pub active: bool,
    pub target: Option<usize>,
    pub segment: [f32; 8],
    pub one_shot: u32,
    fields: Fields,
    events: Events,
    voices: [u32; 2],
}
impl Projector {
    pub fn sound(&self) -> u32 {
        if self.voices[0] != 0 {
            self.voices[0]
        } else {
            self.one_shot
        }
    }
    #[cfg(test)]
    pub fn remaining(&self) -> Option<u32> {
        self.events.remaining()
    }
    pub fn hit_sound(&self) -> u32 {
        self.voices[1]
    }
    pub fn start(&mut self, rules: &Rules) {
        *self = Self {
            active: true,
            fields: rules.fields.clone(),
            ..Self::default()
        };
    }
    pub fn start_turret(&mut self, rules: &Rules, team: u8) {
        self.start(rules);
        self.fields.put(LOCAL_CLIENT, "team", Val::Num(team.into()));
    }
    pub fn end(&mut self, rules: &Rules, delete_last: bool) -> Result<(), String> {
        rules.end.run(&mut self.active, delete_last)?;
        self.segment = [0.; 8];
        Ok(())
    }
    pub fn contact(
        &mut self,
        rules: &Rules,
        power: &mut Power,
        position: V,
        destroyed: bool,
        team: u8,
        event: Contact,
    ) -> Result<Output, String> {
        if let Contact::Elapsed(ms) = event {
            if self.events.remaining().is_none_or(|due| due > ms) {
                self.events.advance(ms).for_each(drop);
                return Ok(Output::default());
            }
        }
        let mut fields = self.fields.clone();
        fields.put(VICTIM_CLIENT, "team", Val::Num(team.into()));
        let mut host = Host {
            rules,
            power: *power,
            position,
            destroyed,
            deleted: false,
            events: self.events.clone(),
            voices: self.voices,
            output: Output::default(),
        };
        let (program, first, second) = match event {
            Contact::Acquire => (&rules.zap, DATA, SHOT),
            Contact::Release => (&rules.unzap, DATA, SHOT),
            Contact::Check => (&rules.check, SHOT, DATA),
            Contact::Elapsed(ms) => {
                if host.events.advance(ms).next() != Some(Action::ElfStatus) {
                    return Err("unexpected projectile event".into());
                }
                (&rules.check, SHOT, DATA)
            }
        };
        program.run(
            &mut host,
            &mut fields,
            &[
                Val::Object(first),
                Val::Object(second),
                Val::Object(TARGET),
                Val::Object(PLAYER),
            ],
        )?;
        *power = host.power;
        self.fields = fields;
        self.events = host.events;
        self.voices = host.voices;
        if host.deleted {
            self.active = false;
            self.target = None;
            self.segment = [0.; 8];
        }
        Ok(host.output)
    }
}
pub(crate) enum Contact {
    Acquire,
    Release,
    Check,
    Elapsed(u32),
}
#[derive(Default)]
pub(crate) struct Output {
    pub hit: Option<Hit>,
    pub shield: bool,
}
struct Host<'a> {
    rules: &'a Rules,
    power: Power,
    position: V,
    destroyed: bool,
    deleted: bool,
    events: Events,
    voices: [u32; 2],
    output: Output,
}
impl Native for Host<'_> {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        if name == "checkelfstatus" || self.rules.sound(name).is_ok() {
            Ok(Val::Text(name.to_owned()))
        } else {
            Err(format!("unbound ELF symbol {name}"))
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "isobject", [Object(TARGET)]) => return Ok(Num(1.)),
            (Some(TARGET), "getrechargerate", []) => return Ok(Num(self.power.rate)),
            (Some(TARGET), "setrechargerate", [Num(v)]) if v.is_finite() => self.power.rate = *v,
            (Some(TARGET), "getenergylevel", []) => return Ok(Num(self.power.level)),
            (Some(TARGET), "getposition", []) => return Ok(Vector(self.position)),
            (Some(TARGET), "getdatablock", []) => return Ok(Object(ARMOUR)),
            (Some(TARGET), "getdamagestate", []) => {
                return Ok(Text(
                    if self.destroyed {
                        "Destroyed"
                    } else {
                        "Enabled"
                    }
                    .into(),
                ))
            }
            (Some(TARGET), "isdestroyed", []) => return Ok(Num(u8::from(self.destroyed) as f32)),
            (Some(TARGET), "playshieldeffect", [_]) => self.output.shield = true,
            (
                Some(ARMOUR),
                "damageobject",
                [Object(TARGET), Object(PLAYER), Vector(point), Num(amount), Num(_)],
            ) if *amount >= 0. && amount.is_finite() => {
                self.output.hit = Some(Hit {
                    slot: Weapon::Elf as usize,
                    owner: None,
                    point: *point,
                    amount: *amount,
                    momentum: V::default(),
                });
            }
            (
                Some(SHOT),
                "schedule",
                [Num(delay), Text(callback), Object(DATA), Object(TARGET), Object(PLAYER)],
            ) if callback == "checkelfstatus" && self.events.next().is_none() => {
                return self.events.schedule(*delay, Action::ElfStatus)
            }
            (None, "cancel", [event]) => return self.events.cancel(event),
            (Some(SHOT), "delete", []) => self.deleted = true,
            (Some(actor @ (PLAYER | TARGET)), "playaudio", [Num(_), Text(profile)]) => {
                self.voices[usize::from(actor == TARGET)] = self.rules.sound(profile)?
            }
            (Some(actor @ (PLAYER | TARGET)), "stopaudio", [Num(_)]) => {
                self.voices[usize::from(actor == TARGET)] = 0
            }
            _ => return Err(format!("unsupported ELF call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
