//! Shooting. Scripts name the target and choose the weapon. The original
//! goes through six stages for each shot, and how long they take and how far
//! it misses depends on the bot's skill.
use super::{senses::Foe, unit, Sim, UP};
use crate::{
    collision::V,
    engine::{
        sim::space::{array, v},
        vm::{Objects, Vm},
    },
};
use std::rc::Rc;

const TRIGGER: usize = 0;
/// What `setTargetObject` can ask for.
pub(super) const KINDS: [&str; 10] = [
    "Destroy",
    "Repair",
    "Laze",
    "Mortar",
    "Missile",
    "MissileNoLock",
    "AttackMode1",
    "AttackMode2",
    "AttackMode3",
    "AttackMode4",
];
const LAZE: usize = 2;
/// How long it looks at a target after losing it, in milliseconds.
const STARE: u32 = 1500;
/// For this long it knows where someone went who left its view.
const FRESH: u32 = 2500;
/// Ticks between two calls of `AIProcessEngagement`.
const PROCESS_TICKS: i32 = 6;
/// Ticks between two looks at what is flying towards it.
const THREAT_TICKS: i32 = 15;
/// It looks this many seconds ahead.
const FORESIGHT: f32 = 4.;
/// Ticks that a dodge lasts, and how long it takes to begin.
pub(super) const DODGE: i32 = 45;
const SLOWNESS: f32 = 30.;
/// The part of the distance that a shot misses by, for no skill and always.
const MISS: f32 = 0.2;
const LEAST_MISS: f32 = 0.04;
/// After this long it has got used to a target's movement.
const PRACTICE: f32 = 3000.;
/// Flares this close to a target draw a missile.
const FLARE_REACH: f32 = 10.;
const FLARES: &str = "FlareSet";
/// What can stop a shot on its way.
const SHIELDS: [&str; 5] = ["Terrain", "Interior", "ForceField", "Player", "Vehicle"];

#[derive(Clone, Copy)]
pub(super) struct Prey {
    pub object: u32,
    pub range: f32,
    pub kind: usize,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Stage {
    #[default]
    ChooseWeapon,
    OutOfRange,
    Reload,
    FindPoint,
    Aim,
    Fire,
}
/// What the scripts said about the weapon in hand.
pub(super) struct Weapon {
    pub shot: Option<u32>,
    pub name: Rc<str>,
    pub near: f32,
    pub far: f32,
    /// Ticks to keep the trigger pressed.
    pub trigger: i32,
    /// The least energy for a shot, as a share.
    pub energy: f32,
    pub error: f32,
}
impl Default for Weapon {
    fn default() -> Self {
        Self {
            shot: None,
            name: "".into(),
            near: 20.,
            far: 75.,
            trigger: 0,
            energy: 0.,
            error: 1.,
        }
    }
}
#[derive(Default)]
pub(super) struct Fight {
    pub weapon: Weapon,
    stage: Stage,
    wait: i32,
    /// Ticks to hesitate with a weapon that is ready.
    hesitate: i32,
    /// Shots before it thinks about another weapon.
    keep: i32,
    /// The trigger is down, and for how many more ticks.
    firing: bool,
    left: i32,
    /// A script pressed the trigger for this many ticks.
    pub hold: i32,
    image: Option<u32>,
    process: i32,
    threat: Option<u32>,
    look_out: i32,
    /// The prey can be seen, and is near enough.
    check: i32,
    pub in_sight: bool,
    pub in_range: bool,
}
impl Fight {
    /// Start again with another target.
    pub fn reset(&mut self) {
        self.stage = Stage::ChooseWeapon;
        self.firing = false;
        self.left = 0;
        self.hold = -1;
        (self.in_sight, self.in_range) = (false, false);
    }
}

fn boolean(yes: bool) -> Rc<str> {
    if yes { "true" } else { "false" }.into()
}

impl Vm<Sim> {
    pub(super) fn engage(&mut self, id: u32, body: u32) {
        self.process(id);
        if self.host.get(id).is_none() || self.host.player_of(id) != Some(body) {
            return;
        }
        let image = self.host.mounted(body, 0);
        let bot = self.host.bot(id);
        if bot.fight.image != image {
            bot.fight.hold = -1;
        }
        bot.fight.image = image;
        bot.fight.hold = (bot.fight.hold - 1).max(-1);
        if bot.fight.hold >= 0 {
            bot.keys[TRIGGER] = true;
        }
        let (foe, prey, facts) = (bot.now.foe, bot.now.prey, bot.now);
        self.check_prey(id, facts.eye);
        let (point, far) = match (foe, prey) {
            (Some(foe), _) => {
                let point = self.expected(id, &foe);
                let way = point - facts.feet;
                (point, way.0.hypot(way.1))
            }
            (_, Some(prey)) => prey,
            _ => return,
        };
        let now = self.host.time;
        let bot = self.host.bot(id);
        bot.keys[TRIGGER] = false;
        bot.look_until = now + STARE;
        if let Some(foe) = foe {
            self.watch_shots(id);
            let client = self.host.bot(id).foe.unwrap_or(0);
            let (seen, lost, _) = self.sight(id, client);
            if !seen && lost > self.host.bot(id).watch_period {
                return;
            }
            self.shoot(id, body, point, far, Some(foe));
        } else {
            self.shoot(id, body, point, far, None);
        }
    }
    /// Let the scripts throw grenades, lay mines and so on.
    fn process(&mut self, id: u32) {
        let now = self.host.time;
        let bot = self.host.bots.entry(id).or_default();
        let slicer = &mut self.host.minds.fighting;
        if !slicer.turn(&mut bot.fight.process, PROCESS_TICKS, now) {
            return;
        }
        let (target, kind) = match (bot.foe, bot.prey) {
            (Some(foe), _) => (foe as i32, "player"),
            (_, Some(prey)) if prey.kind == 0 => (prey.object as i32, "object"),
            _ => (-1, "none"),
        };
        let dodges = (1..DODGE).contains(&bot.legs.evade);
        let threat = bot.fight.threat.filter(|_| dodges);
        let threat = threat.map_or(-1, |id| id as i32);
        let args = [
            id.to_string().into(),
            target.to_string().into(),
            kind.into(),
            threat.to_string().into(),
        ];
        self.call("AIProcessEngagement", &args);
    }
    /// Where it believes its target to be. Less able bots are behind.
    fn expected(&mut self, id: u32, foe: &Foe) -> V {
        let client = self.host.bot(id).foe.unwrap_or(0);
        let (seen, lost, place) = self.sight(id, client);
        if !seen && lost < FRESH {
            return place;
        }
        let late = match self.host.bot(id).skill {
            s if s >= 0.9 => 0,
            s if s >= 0.7 => 1,
            s if s >= 0.3 => 2,
            _ => 3,
        };
        foe.trail[late]
    }
    fn check_prey(&mut self, id: u32, eye: V) {
        let bot = self.host.bot(id);
        bot.fight.check -= 1;
        if bot.fight.check > 0 {
            return;
        }
        bot.fight.check = 10;
        let Some(((middle, far), prey)) = bot.now.prey.zip(bot.prey) else {
            (bot.fight.in_sight, bot.fight.in_range) = (false, false);
            return;
        };
        let in_range = far <= prey.range;
        let clear = in_range && {
            let mask = self.types(&super::SOLID);
            let hit = self.cast(array(eye), array(middle), mask, &[prey.object]);
            hit.is_none()
        };
        let fight = &mut self.host.bot(id).fight;
        (fight.in_sight, fight.in_range) = (clear, in_range);
    }
    /// Look out for what the target fired, and dodge it.
    fn watch_shots(&mut self, id: u32) {
        let bot = self.host.bot(id);
        bot.fight.look_out -= 1;
        let (client, facts, skill) = (bot.foe.unwrap_or(0), bot.now, bot.skill);
        // Stock weapons leave their last shot on the client.
        let shot = self.host.find(&self.host.text(client, "projectile"));
        let shot = shot.filter(|shot| self.host.is_a(*shot, "Projectile"));
        let Some(shot) = shot else { return };
        let fight = &self.host.bot(id).fight;
        if fight.threat == Some(shot) && fight.look_out > 0 {
            return;
        }
        self.host.bot(id).fight.look_out = THREAT_TICKS;
        let Some(data) = self.host.reference(shot, "dataBlock") else {
            return;
        };
        let Some((spot, time)) = self.landing(shot) else {
            return;
        };
        let there = facts.feet + facts.velocity * time;
        let radius = self.host.number(data, "damageRadius").max(2.);
        if (spot - there).length() < radius {
            self.evade(id, spot, DODGE + (SLOWNESS * (1. - skill)) as i32);
            self.host.bot(id).fight.threat = Some(shot);
        }
    }

    fn shoot(&mut self, id: u32, body: u32, point: V, far: f32, foe: Option<Foe>) {
        let bot = self.host.bot(id);
        let (skill, facts, flies) = (bot.skill, bot.now, bot.legs.is_flying());
        let slow = 1. - skill;
        let fight = &mut bot.fight;
        // The trigger stays down while it takes aim again.
        let held = fight.firing && fight.left > 0;
        let needs = fight.weapon.energy;
        if fight.stage != Stage::Aim && fight.stage != Stage::FindPoint && !held {
            bot.look = point;
        }
        match fight.stage {
            Stage::ChooseWeapon => {
                fight.firing = false;
                fight.keep -= 1;
                if fight.keep > 0 {
                    fight.stage = Stage::Reload;
                    fight.wait = 45;
                    fight.hesitate = (slow * 20.) as i32;
                    return;
                }
                fight.keep = (slow * 10.) as i32;
                let old = fight.weapon.name.clone();
                self.choose_weapon(id, body, far, foe.is_some());
                if self.host.get(id).is_none() {
                    return;
                }
                let fight = &mut self.host.bot(id).fight;
                if fight.weapon.far < far {
                    (fight.stage, fight.wait) = (Stage::OutOfRange, 30);
                    return;
                }
                (fight.stage, fight.wait) = (Stage::Reload, 60);
                fight.hesitate = (slow * 20.) as i32;
                if fight.weapon.name != old {
                    fight.hesitate *= 3;
                }
            }
            Stage::OutOfRange => {
                fight.wait -= 1;
                if fight.weapon.far >= far || fight.wait <= 0 {
                    fight.stage = Stage::ChooseWeapon;
                }
            }
            Stage::Reload => {
                fight.wait -= 1;
                if fight.wait <= 0 || (needs > 0. && flies) {
                    fight.stage = Stage::ChooseWeapon;
                    return;
                }
                if held {
                    self.press_trigger(id);
                }
                let steady = facts.velocity.length() < 6. + 300. * skill.powi(3);
                let ready = self.host.is_image_ready(body, 0);
                if ready && steady && facts.energy >= needs {
                    let fight = &mut self.host.bot(id).fight;
                    fight.hesitate -= 1;
                    if fight.hesitate <= 0 {
                        fight.stage = Stage::FindPoint;
                    }
                }
            }
            Stage::FindPoint | Stage::Aim => {
                if held {
                    self.press_trigger(id);
                }
                let fight = &mut self.host.bot(id).fight;
                fight.wait -= 1;
                if fight.wait <= 0 && fight.stage == Stage::Aim || (needs > 0. && flies) {
                    fight.stage = Stage::ChooseWeapon;
                    return;
                }
                if fight.stage == Stage::FindPoint {
                    let Some(aim) = self.find_point(id, body, point, foe) else {
                        self.host.bot(id).fight.stage = Stage::ChooseWeapon;
                        return;
                    };
                    let bot = self.host.bot(id);
                    bot.look = aim;
                    (bot.fight.stage, bot.fight.wait) = (Stage::Aim, 15);
                }
                let stage = if self.can_hit(id, body, foe) {
                    Stage::Fire
                } else {
                    Stage::FindPoint
                };
                self.host.bot(id).fight.stage = stage;
            }
            Stage::Fire => {
                if !fight.firing {
                    fight.left = fight.weapon.trigger;
                }
                fight.firing = true;
                self.press_trigger(id);
                let fight = &mut self.host.bot(id).fight;
                (fight.stage, fight.wait) = if fight.left > 0 {
                    (Stage::FindPoint, 15)
                } else {
                    (Stage::ChooseWeapon, 60)
                };
            }
        }
    }
    fn press_trigger(&mut self, id: u32) {
        let bot = self.host.bot(id);
        bot.fight.left -= 1;
        bot.keys[TRIGGER] = true;
    }
    fn choose_weapon(&mut self, id: u32, body: u32, far: f32, person: bool) {
        let bot = self.host.bot(id);
        let (facts, flies, prey) = (bot.now, bot.legs.is_flying(), bot.prey);
        let foe = bot.foe.unwrap_or(0);
        let target = match (person, prey) {
            (true, _) => foe,
            (_, Some(prey)) => prey.object,
            _ => return,
        };
        let target_body = if person {
            self.host.player_of(foe)
        } else {
            Some(target)
        };
        let wet = facts.wet || target_body.is_some_and(|id| self.host.shape(id).liquid.is_some());
        let place = if wet {
            "water"
        } else if facts.indoors {
            "indoors"
        } else {
            "outdoors"
        };
        let mut args: Vec<Rc<str>> = vec![
            id.to_string().into(),
            target.to_string().into(),
            format!("{far:.6}").into(),
        ];
        if let Some(prey) = prey.filter(|_| !person) {
            args.push(KINDS[prey.kind].into());
        }
        args.extend([boolean(!flies), place.into()]);
        let function = if person {
            "AIChooseEngageWeapon"
        } else {
            "AIChooseObjectWeapon"
        };
        self.call(function, &args);
        debug_assert!(self.host.get(body).is_some() || self.host.get(id).is_none());
    }
    /// Where to aim so that a shot meets the target, more or less.
    fn find_point(&mut self, id: u32, body: u32, point: V, foe: Option<Foe>) -> Option<V> {
        let shot = self.host.bot(id).fight.weapon.shot;
        let shot = shot.filter(|shot| self.host.get(*shot).is_some())?;
        let is_seeker = self.host.is_a(shot, "SeekerProjectileData");
        let flare = foe
            .filter(|_| is_seeker)
            .and_then(|_| self.flare_near(point));
        let target = flare.unwrap_or(point);
        let from = v(self.muzzle(body, 0).position);
        let own = self.host.shape(body).body.velocity * self.host.number(shot, "velInheritFactor");
        let moving = foe
            .filter(|_| flare.is_none())
            .map_or(V::default(), |foe| foe.velocity);
        let way = array(target - from);
        let ahead = self.lead_shot(shot, way, array(moving - own))?;
        let aim = from + unit(v(ahead)) * (target - from).length();
        let speed = self.host.bot(id).now.velocity.length();
        let marks = self.host.bot(id).prey.is_some_and(|p| p.kind == LAZE);
        let misses = foe.is_some() || (speed > 4. && !marks);
        Some(if misses {
            self.miss_by(id, from, aim, shot, foe)
        } else {
            aim
        })
    }
    fn flare_near(&mut self, point: V) -> Option<V> {
        let set = self.host.find(FLARES)?;
        let flares = self.host.objects[&set].members.iter();
        let places = flares.map(|flare| v(self.host.position(*flare)));
        places
            .filter(|place| (*place - point).length() < FLARE_REACH)
            .min_by(|a, b| {
                let far = |p: V| (p - point).length();
                far(*a).total_cmp(&far(*b))
            })
    }
    fn miss_by(&mut self, id: u32, from: V, aim: V, shot: u32, foe: Option<Foe>) -> V {
        let bot = self.host.bot(id);
        let part = (1. - bot.skill) * MISS + LEAST_MISS;
        let mut most = (aim - from).length() * part * bot.fight.weapon.error;
        let now = self.host.time;
        let since = foe.and_then(|foe| foe.moving_since);
        if let Some(since) = since.filter(|_| !self.host.is_on(shot, "isBallistic")) {
            most *= 1. - ((now - since) as f32 / PRACTICE).min(1.);
        }
        let ahead = unit(aim - from);
        let right = unit(ahead.cross(UP));
        let up = right.cross(ahead);
        let (x, y) = (self.stray(most), self.stray(most));
        aim + right * x + up * y
    }
    /// Whether the way to where it aims is free, or a blast there would do.
    fn can_hit(&mut self, id: u32, body: u32, foe: Option<Foe>) -> bool {
        let bot = self.host.bot(id);
        let (from, to, skill) = (bot.now.eye, bot.look, bot.skill);
        let target = foe
            .map(|foe| foe.player)
            .or(bot.prey.map(|prey| prey.object));
        let shot = bot.fight.weapon.shot;
        let mask = self.types(&SHIELDS);
        let own = self.host.ship(body);
        let Some(hit) = self.cast(array(from), array(to), mask, &own) else {
            return true;
        };
        if Some(hit.object) == target {
            return true;
        }
        let Some(shot) = shot.filter(|shot| self.host.get(*shot).is_some()) else {
            return false;
        };
        // A good bot knows that a lobbed shot goes over things.
        if self.host.is_on(shot, "isBallistic") && skill >= 0.7 {
            return true;
        }
        let blast = self.host.number(shot, "damageRadius").min(10.);
        self.host.is_on(shot, "hasDamageRadius") && (v(hit.point) - to).length() < blast
    }
}
impl Vm<Sim> {
    /// Where a shot will end, and in how many seconds, as far as that shows.
    fn landing(&mut self, shot: u32) -> Option<(V, f32)> {
        let (from, velocity) = self.host.shot_motion(shot)?;
        let to = from + velocity * FORESIGHT;
        let mask = self.types(&["Terrain", "Interior"]);
        let end = self.cast(array(from), array(to), mask, &[]);
        let end = end.map_or(to, |hit| v(hit.point));
        Some((end, (end - from).length() / velocity.length().max(1.)))
    }
}
