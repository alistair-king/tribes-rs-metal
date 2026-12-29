//! How a player of the first game walks, skis, jumps and jets. Follows the
//! original program, see `docs/original-executable.md`. How fast and how
//! strong comes from the data block, as `ArmorData.cs` sets it.
use super::{
    collision::{along, cut, dot, Contact, Near, Size, Solids},
    world::World,
};
use crate::matrix::{self, Vector};

/// Seconds. Everything below happens once in this time.
pub const TICK: f32 = 0.032;
/// How far a player moves between two looks at what is there, in metres:
/// usually, and after touching something.
const STEP: f32 = 0.3;
const SMALL_STEP: f32 = 0.075;
/// How often a way can change in one tick.
const TRIES: usize = 3;
/// A push has to end a little above the surface.
const APART: f32 = 1e-4;
/// How steep a wall and how flat a floor has to be for a step.
const STEEP: f32 = 0.707;
/// The part of half of the height that a player can climb at once.
const HIGHEST_STEP: f32 = 0.6;
/// Energy to start with the jet. It goes on until `minJetEnergy`.
const START_ENERGY: f32 = 5.;
/// Ticks after the last good contact in which a player can still jump, and in
/// which the jet only pushes up.
const JUMP_TICKS: u32 = 8;
/// Ticks in the air after which a player can't crouch.
const CROUCH_TICKS: u32 = 32;
/// What stays of the grip in each tick without contact, and the smallest.
const GRIP_LEFT: f32 = 0.6;
const LEAST_GRIP: f32 = 0.1;
const STEEPEST_LOOK: f32 = 1.535_889_7;

/// The values of a `PlayerData` block that movement needs.
#[derive(Clone, Debug, Default)]
pub struct Armor {
    pub size: Size,
    forward: f32,
    backward: f32,
    sideways: f32,
    ground_force: f32,
    traction: f32,
    pub mass: f32,
    density: f32,
    jet_force: f32,
    jet_speed: f32,
    jet_sideways: f32,
    jet_drain: f32,
    jet_energy: f32,
    max_energy: f32,
    jump_impulse: f32,
    jump_surface: f32,
    damage_speed: f32,
    damage_scale: f32,
    can_crouch: bool,
}
impl Armor {
    pub fn read(world: &World, data: u32) -> Self {
        let number = |field: &str| world.number(data, field);
        Self {
            size: Size(["boxWidth", "boxDepth", "boxNormalHeight"].map(number)),
            forward: number("maxForwardSpeed"),
            backward: number("maxBackwardSpeed"),
            sideways: number("maxSideSpeed"),
            ground_force: number("groundForce"),
            traction: number("groundTraction"),
            mass: number("mass").max(f32::MIN_POSITIVE),
            density: number("density"),
            jet_force: number("jetForce"),
            jet_speed: number("maxJetForwardVelocity"),
            jet_sideways: number("maxJetSideForceFactor"),
            jet_drain: number("jetEnergyDrain"),
            jet_energy: number("minJetEnergy"),
            max_energy: number("maxEnergy"),
            jump_impulse: number("jumpImpulse"),
            jump_surface: number("jumpSurfaceMinDot"),
            damage_speed: number("minDamageSpeed"),
            damage_scale: number("damageScale"),
            can_crouch: world.flag(data, "canCrouch"),
        }
    }
}

/// What the player wants during one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Move {
    /// To the right and forward, from -1 to 1.
    pub way: [f32; 2],
    /// Radians to the left and up.
    pub turn: [f32; 2],
    pub jet: bool,
    pub jump: bool,
    pub crouch: bool,
    /// Holds the button for the weapon.
    pub fire: bool,
}

/// What stays the same during a tick, for moving.
struct Surroundings<'a> {
    armor: &'a Armor,
    near: Near<'a>,
}
/// Something that stands in the way.
struct Meeting {
    /// Seconds of the tick that had passed at the last free place, and here.
    start: f32,
    touch: f32,
    at: Vector,
    contacts: Vec<Contact>,
}

#[derive(Clone, Debug)]
pub struct Player {
    /// The feet.
    pub position: Vector,
    pub velocity: Vector,
    /// Radians to the left and up.
    pub turned: [f32; 2],
    pub energy: f32,
    /// Energy in a second.
    pub recharge: f32,
    pub is_jetting: bool,
    pub is_crouching: bool,
    /// It stood on something at the end of the last tick.
    pub has_contact: bool,
    /// Damage from hitting something too fast during the last tick.
    pub damage: f32,
    /// The objects that the player ran into or stood on in the last tick.
    pub touched: Vec<u32>,
    /// How well the feet hold, from 0 to 1.
    grip: f32,
    /// Slow enough to stand still on a slope.
    rests: bool,
    /// Where the last surface that is good to jump from faces, and the ticks
    /// since then.
    jump_normal: Vector,
    jump_ticks: u32,
    pub air_ticks: u32,
}
impl Player {
    pub fn new(position: Vector, armor: &Armor) -> Self {
        Self {
            position,
            velocity: [0.; 3],
            turned: [0.; 2],
            energy: armor.max_energy,
            recharge: 0.,
            is_jetting: false,
            is_crouching: false,
            has_contact: false,
            damage: 0.,
            touched: Vec::new(),
            grip: 0.,
            rests: false,
            jump_normal: [0.; 3],
            jump_ticks: 100,
            air_ticks: 0,
        }
    }
    /// Whether it stands on something, or for how many ticks it hasn't.
    pub fn set_contact(&mut self, has_contact: bool, air_ticks: u32) {
        self.has_contact = has_contact;
        (self.air_ticks, self.jump_ticks) = (air_ticks, air_ticks);
    }
    /// Look further to the left and up.
    pub fn turn(&mut self, [left, up]: [f32; 2]) {
        self.turned[0] = (self.turned[0] + left).rem_euclid(std::f32::consts::TAU);
        self.turned[1] = (self.turned[1] + up).clamp(-STEEPEST_LOOK, STEEPEST_LOOK);
    }
    /// To the right, forward and up, without looking up or down.
    fn axes(&self) -> matrix::Rotation {
        matrix::from_euler([0., 0., self.turned[0]])
    }

    pub fn tick(&mut self, wish: &Move, armor: &Armor, solids: &Solids, gravity: Vector) {
        self.damage = 0.;
        self.touched.clear();
        let speed = self.wanted_speed(wish, armor);
        let [side, ahead] = wish.way;
        // The player turns after all of this was worked out.
        let axes = self.axes();
        let way = matrix::apply(axes, [side, ahead, 0.]);
        let wanted = matrix::apply(axes, [speed[0], speed[1], 0.]);
        if wish.jump {
            self.jump(way, armor);
        }
        let push = self.jet(wish.jet, way, armor);

        self.turn(wish.turn);
        let more = f64::from(self.recharge) * f64::from(TICK);
        self.energy = cut(f64::from(self.energy) + more).clamp(0., armor.max_energy);
        self.is_crouching =
            armor.can_crouch && wish.crouch && !self.is_jetting && self.air_ticks < CROUCH_TICKS;

        let before = self.velocity;
        let faster = matrix::add(push.map(|n| n / armor.mass), gravity);
        self.velocity = along(self.velocity, faster, TICK);
        if self.has_contact {
            self.walk(wanted, armor);
        } else {
            self.rests = dot(before, before).sqrt() < 0.1;
        }

        let half = f64::from(TICK * 0.5);
        let to: Vector = std::array::from_fn(|i| {
            let speed = f64::from(before[i]) + f64::from(self.velocity[i]);
            cut(speed * half + f64::from(self.position[i]))
        });
        let mut kept = self.grip * GRIP_LEFT;
        if kept < LEAST_GRIP {
            kept = 0.;
        }
        self.grip = 0.;
        let around = Surroundings {
            armor,
            near: solids.near(to, self.velocity.map(|n| n * TICK), armor.size),
        };
        if !self.go(to, &around) {
            self.settle(&around);
        }
        self.grip = self.grip.max(kept).min(1.);
        self.air_ticks = if self.has_contact {
            0
        } else {
            self.air_ticks + 1
        };
        self.jump_ticks += 1;
    }
    /// To the right and forward, in metres per second.
    fn wanted_speed(&self, wish: &Move, armor: &Armor) -> [f32; 2] {
        let [side, ahead] = wish.way;
        let along = if ahead > 0. {
            armor.forward
        } else {
            armor.backward
        };
        let speed = [side * armor.sideways, ahead * along];
        let length = (speed[0] * speed[0] + speed[1] * speed[1]).sqrt();
        let fastest = along.max(armor.sideways);
        let mut by = (fastest / length).min(1.);
        if self.is_crouching {
            by *= 0.5;
        }
        speed.map(|n| n * by)
    }
    /// The same rule as in the original, where a density of 3 or more keeps
    /// those who move from jumping.
    fn jump(&mut self, way: Vector, armor: &Armor) {
        let speed = dot(self.velocity, self.velocity).sqrt();
        let is_heavy = speed >= armor.density && armor.density >= 3.;
        if self.jump_ticks >= JUMP_TICKS || is_heavy {
            return;
        }
        self.jump_ticks = JUMP_TICKS;
        let faster = armor.jump_impulse / armor.mass;
        // Away from a slope only if the player wants to go that way.
        let away = unit(way).map(|way| (way, dot(way, self.jump_normal)));
        if let Some((way, part)) = away.filter(|(_, part)| *part > 0.) {
            self.velocity = along(self.velocity, way, part * faster);
        }
        self.velocity[2] += self.jump_normal[2] * faster;
    }
    /// The force of the jet.
    fn jet(&mut self, wanted: bool, way: Vector, armor: &Armor) -> Vector {
        self.is_jetting = wanted
            && if self.is_jetting {
                self.energy > armor.jet_energy
            } else {
                self.energy >= START_ENERGY
            };
        if !self.is_jetting {
            return [0.; 3];
        }
        self.energy = cut(f64::from(self.energy) - f64::from(armor.jet_drain));
        let up = [0., 0., 1.];
        let Some(way) = unit(way).filter(|_| self.jump_ticks > JUMP_TICKS) else {
            return up.map(|n| n * armor.jet_force);
        };
        // The faster it already goes that way, the more pushes up.
        let part = (1. - dot(self.velocity, way) / armor.jet_speed).clamp(0., 1.);
        let part = part.min(armor.jet_sideways);
        let push = way.map(|n| n * part * armor.jet_force);
        along(push, up, (1. - part) * armor.jet_force)
    }
    /// The ground pulls towards the wanted speed, as far as the grip allows.
    fn walk(&mut self, wanted: Vector, armor: &Armor) {
        let missing = [
            wanted[0] - self.velocity[0],
            wanted[1] - self.velocity[1],
            0.,
        ];
        let length = dot(missing, missing).sqrt();
        let hold = (self.grip * armor.traction).min(1.);
        let most = armor.ground_force / armor.mass * hold * TICK;
        self.rests = length <= most;
        let part = if self.rests { 1. } else { most / length };
        self.velocity = along(self.velocity, missing, part);
    }

    /// Move in small steps and find a way around what is there. False if there
    /// is none.
    fn go(&mut self, to: Vector, around: &Surroundings) -> bool {
        self.has_contact = false;
        let mut to = to;
        let mut step = STEP;
        let mut start = 0.;
        'tries: for _ in 0..TRIES {
            let way = along(to, self.position, -1.);
            let count = (dot(way, way).sqrt() / step).ceil();
            if count == 0. {
                return true;
            }
            let part = cut(1. / f64::from(count));
            let way = along([0.; 3], way, part);
            for i in 0..count as usize {
                let next = along(self.position, way, 1.);
                let contacts = around.near.touch(next);
                if !contacts.is_empty() {
                    let part = (TICK - start) / count;
                    let meeting = Meeting {
                        touch: start + part * (i + 1) as f32,
                        start: start + part * i as f32,
                        at: next,
                        contacts,
                    };
                    start = meeting.start;
                    if let Some(other) = self.meet(&meeting, around) {
                        to = other;
                        step = SMALL_STEP;
                        continue 'tries;
                    }
                }
                self.position = next;
            }
            return true;
        }
        self.velocity = [0.; 3];
        false
    }
    /// Look once more at the place where the player got stuck.
    fn settle(&mut self, around: &Surroundings) {
        self.has_contact = false;
        for _ in 0..TRIES {
            let contacts = around.near.touch(self.position);
            if contacts.is_empty() {
                return;
            }
            let meeting = Meeting {
                start: 0.,
                touch: 1.,
                at: self.position,
                contacts,
            };
            let Some(other) = self.meet(&meeting, around) else {
                return;
            };
            self.position = other;
        }
        self.velocity = [0.; 3];
    }
    /// Where to go instead. None if nothing really stands in the way.
    fn meet(&mut self, meeting: &Meeting, around: &Surroundings) -> Option<Vector> {
        if let Some((floor, up)) = step(&meeting.contacts, around.armor.size.half()) {
            let [x, y, z] = meeting.at;
            let above = [x, y, z + up + 0.001];
            if around.near.touch(above).is_empty() {
                self.push(floor, around.armor);
                self.position = above;
                let left = TICK - meeting.touch;
                return Some(along(self.position, self.velocity, left));
            }
        }
        let mut pushed = false;
        for contact in &meeting.contacts {
            if contact.object != 0 && !self.touched.contains(&contact.object) {
                self.touched.push(contact.object);
            }
            pushed |= self.push(contact, around.armor);
        }
        pushed.then(|| along(self.position, self.velocity, TICK - meeting.start))
    }
    /// Take away the speed into a surface. False if there is none.
    fn push(&mut self, contact: &Contact, armor: &Armor) -> bool {
        let Contact {
            normal, distance, ..
        } = *contact;
        self.has_contact = true;
        let away = dot(normal, self.velocity);
        if distance < 0. || away >= 0. {
            return false;
        }
        let up = normal[2];
        let is_better = up > self.jump_normal[2] || self.jump_ticks > 1;
        if up > armor.jump_surface && is_better {
            self.jump_normal = normal;
            self.jump_ticks = 0;
        }
        if -away > armor.damage_speed {
            self.damage += (-away - armor.damage_speed) * armor.damage_scale;
        }
        self.velocity = along(self.velocity, normal, APART - away);
        if up > 0. {
            self.grip += up;
            let speed = dot(self.velocity, self.velocity).sqrt();
            if self.rests && speed < up * 0.75 {
                self.velocity = [0.; 3];
            }
        }
        true
    }
}

/// The floor behind something steep, and how far up it is, if a player can
/// climb there without a jump.
fn step(contacts: &[Contact], half: f32) -> Option<(&Contact, f32)> {
    let parts = || contacts.iter().filter(|contact| contact.is_step);
    if !parts().any(|contact| contact.normal[2] <= STEEP) {
        return None;
    }
    let floors = || parts().filter(|contact| contact.normal[2] >= STEEP);
    let up = |contact: &Contact| contact.height.unwrap_or(half - contact.distance);
    let highest = floors().map(up).fold(0., f32::max);
    let floor = floors().max_by(|a, b| a.normal[2].total_cmp(&b.normal[2]))?;
    (highest <= half * HIGHEST_STEP).then_some((floor, highest))
}

/// The direction of a wish, if there is one.
fn unit(way: Vector) -> Option<Vector> {
    let length = dot(way, way).sqrt();
    (length > 0.01).then(|| way.map(|n| n / length))
}
