//! Players on foot and by jet: `Player::updateMove`, `updatePos`, `step` and
//! `findContact` of the original, in the same order and with the same numbers.
use crate::collision::{
    prism::{clip, sides, Face, Prism},
    World, UP, V,
};

/// Seconds in a tick, as far as players are concerned.
pub(crate) const STEP: f32 = 1. / 32.;
/// From here on a player swims.
const SWIMS: f32 = 0.9;
/// Below this share the vertical jets are the same as in the air.
const WET_JETS: f32 = 0.25;
/// Less liquid does not slow anybody down.
const WET: f32 = 0.1;
/// Ticks after touching the ground in which a jump still works, and after which
/// the jets push sideways.
const LEAVES: u32 = 8;
/// How far below the feet the ground counts.
const REACH: f32 = 0.03;
/// Leaves a player at rest just above the ground.
const REST: f32 = 0.002;
/// Speed away from whatever was hit, and distance kept from it.
const BOUNCE: f32 = 0.01;
const GAP: f32 = 0.01;
const TRIES: usize = 5;
/// Faces steeper than this can be a step.
const STEEP: f32 = 0.173;
/// Room for faces next to the way.
const MARGIN: V = V(0.1, 0.1, 0.1);
/// Falling faster than this looks like it.
const FALLS: f32 = -10.;
/// A player who moves this fast has recovered.
const RECOVERED: f32 = 1.3;
/// Getting up takes this many times as long as going down.
pub(crate) const GETTING_UP: u32 = 4;

/// The script values of an armour, and its mass with everything it carries.
#[derive(Clone, Copy)]
pub(crate) struct Armour {
    /// The box around it, with the feet in the middle below.
    pub size: V,
    pub mass: f32,
    pub drag: f32,
    pub density: f32,
    pub step: f32,
    /// Skiing keeps the speed along the wanted direction.
    pub free_ski: bool,

    pub run_force: f32,
    pub run_drain: f32,
    pub min_run: f32,
    pub run_cos: f32,
    /// Forward, backward and sideways.
    pub speeds: [f32; 3],
    pub wet_speeds: [f32; 3],

    pub jump_force: f32,
    pub jump_drain: f32,
    pub min_jump: f32,
    pub jump_cos: f32,
    pub jump_delay: u32,
    /// Jumps get weaker between these upward speeds, and stop at the second.
    pub jump_speeds: [f32; 2],

    pub jet_force: f32,
    pub wet_jet_force: f32,
    pub wet_lift: f32,
    pub jet_drain: f32,
    pub wet_jet_drain: f32,
    pub min_jet: f32,
    pub jet_speed: f32,
    /// The most of the force that goes sideways.
    pub jet_share: f32,

    /// Where the air starts to hold back, how much, and the limit.
    pub horiz: [f32; 3],
    pub up: [f32; 3],
    pub impact: f32,
    pub recover_delay: u32,
    pub recover_scale: f32,
}

#[derive(Clone, Default)]
pub(crate) struct Body {
    /// Position of the feet.
    pub pos: V,
    pub velocity: V,
    /// The slope underfoot, if one can run on it.
    pub support: Option<V>,
    /// The last slope that one could jump from, and the ticks since then.
    pub jump_normal: V,
    pub since_ground: u32,
    pub jump_wait: u32,
    pub jumped: bool,
    pub jetting: bool,
    pub falling: bool,
    /// Ticks left after a hard landing: going down, and then getting up.
    pub recover: Option<(u32, u32)>,
}
/// What the player asks for. `forward` and `right` run from -1 to 1.
#[derive(Clone, Copy, Default)]
pub(crate) struct Push {
    pub yaw: f32,
    pub forward: f32,
    pub right: f32,
    pub jump: bool,
    pub jet: bool,
    /// A script holds the player in place.
    pub held: bool,
    pub dead: bool,
}
/// The liquid around a player. `coverage` is 0 when dry and 1 when submerged.
#[derive(Clone, Copy, Default)]
pub(crate) struct Medium {
    pub coverage: f32,
    pub density: f32,
    pub viscosity: f32,
}
/// What pulls at a player.
#[derive(Clone, Copy)]
pub(crate) struct Around {
    /// Upwards, so usually negative.
    pub gravity: f32,
    pub force: V,
    /// What the zones that are entered leave of the speed.
    pub slow: f32,
    pub medium: Medium,
}
/// The faces that can matter in this tick.
pub(crate) struct Obstacles<'a> {
    pub world: &'a World,
    /// Those of other players.
    pub others: &'a [Face],
    /// Only these types can be steps.
    pub fixed: u32,
}
impl Obstacles<'_> {
    /// For a movement, only those that can matter for it.
    fn near(&self, low: V, high: V, way: Option<V>) -> Vec<Face> {
        let mut faces = self.world.walls(low, high, way);
        faces.extend(self.others.iter().cloned());
        faces
    }
}
#[derive(Default)]
pub(crate) struct Met {
    pub touched: Vec<u32>,
    /// Hard hits, with the velocity that they took away.
    pub impacts: Vec<(Option<u32>, V)>,
}

impl Armour {
    fn bounds(&self, at: V) -> (V, V) {
        let half = V(self.size.0 * 0.5, self.size.1 * 0.5, 0.);
        (at - half, at + half + UP * self.size.2)
    }
}
fn unit(v: V) -> V {
    let length = v.length();
    if length > 0. {
        v * (1. / length)
    } else {
        v
    }
}

impl Body {
    /// One tick.
    pub fn tick(
        &mut self,
        a: &Armour,
        push: Push,
        around: Around,
        obstacles: &Obstacles,
        energy: &mut f32,
    ) -> Met {
        self.get_up();
        let mut met = Met::default();
        let ground = self.contact(a, obstacles, &mut met.touched);
        self.accelerate(a, push, around, ground, energy);
        self.travel(a, push, around.slow, obstacles, &mut met);
        met
    }
    fn get_up(&mut self) {
        self.recover = match self.recover {
            Some((0, 0)) => None,
            Some((0, up)) => Some((up, 0)),
            Some((left, up)) => {
                let done = up == 0 && self.velocity.length() > RECOVERED;
                (!done).then_some((left - 1, up))
            }
            None => None,
        };
    }
    /// The flattest face under the feet.
    fn contact(&self, a: &Armour, obstacles: &Obstacles, touched: &mut Vec<u32>) -> Option<V> {
        let (low, high) = a.bounds(self.pos);
        let low = low - UP * REACH;
        let high = V(high.0, high.1, self.pos.2 + REACH);
        let planes = sides(low, high);
        let mut best: Option<V> = None;
        for face in obstacles.near(low, high, None) {
            if clip(&face, &planes).is_empty() {
                continue;
            }
            touched.extend(face.owner);
            if face.normal.2 >= 0. && best.is_none_or(|best| face.normal.2 > best.2) {
                best = Some(face.normal);
            }
        }
        best
    }
    fn accelerate(
        &mut self,
        a: &Armour,
        push: Push,
        around: Around,
        ground: Option<V>,
        energy: &mut f32,
    ) {
        let medium = around.medium;
        let moves = !push.dead && !push.held && self.recover.is_none();
        let (sin, cos) = push.yaw.sin_cos();
        let mut wish = V::default();
        let mut speed = 0.;
        if moves {
            wish = V(cos, -sin, 0.) * push.right + V(sin, cos, 0.) * push.forward;
            let [forward, backward, side] = if medium.coverage >= SWIMS {
                a.wet_speeds
            } else {
                a.speeds
            };
            let along = if push.forward > 0. { forward } else { backward };
            speed = (along * push.forward.abs()).max(side * push.right.abs());
        }
        let mut change = UP * (around.gravity * STEP);
        self.support = ground.filter(|n| n.2 > a.run_cos);
        let jumps_from = ground.filter(|n| n.2 > a.jump_cos);
        if let Some(n) = jumps_from {
            self.jump_normal = n;
        }

        if let Some(n) = self.support {
            // The ground carries, so that a player can rest on it.
            let into = -change.dot(n);
            if into > 0. {
                change = change + n * (into + REST);
                if change.length() < 0.0001 {
                    change = V::default();
                }
            }
            let mut run = V::default();
            if *energy >= a.min_run {
                *energy -= a.run_drain;
                run = wish;
            }
            // Along the slope, without turning to the side.
            let length = run.length();
            if length != 0. {
                let side = run.cross(UP) * (1. / length);
                let up = n - side * side.dot(n);
                run = run - up * run.dot(up);
                let length = run.length();
                if length != 0. {
                    run = run * (speed / length);
                }
            }
            let now = self.velocity + change;
            let mut wanted = run - now;
            if a.free_ski && self.recover.is_none() && push.jump {
                let length = run.length();
                wanted = V::default();
                if length != 0. {
                    let way = run * (1. / length);
                    let along = now.dot(way);
                    wanted = if along > length { way * along } else { run } - now;
                }
            }
            let mut most = a.run_force / a.mass * STEP;
            if self.recover.is_some() {
                most *= a.recover_scale;
            }
            let length = wanted.length();
            if length > most {
                wanted = wanted * (most / length);
            }
            change = change + wanted;
        }

        self.jetting = moves && push.jet && *energy >= a.min_jet;
        if self.jetting {
            change = change + self.jet(a, wish, medium.coverage, energy) * (STEP / a.mass);
        }
        self.jump(
            a,
            push,
            moves,
            wish,
            jumps_from.is_some(),
            &mut change,
            energy,
        );

        change = change + around.force * (STEP / a.mass);
        let mut v = self.velocity + change;
        let fast = v.0.hypot(v.1);
        let [resists, factor, most] = a.horiz;
        if fast > resists {
            let kept = fast.min(most);
            let scale = (kept - factor * STEP * (kept - resists)) / fast;
            (v.0, v.1) = (v.0 * scale, v.1 * scale);
        }
        let [resists, factor, most] = a.up;
        if v.2 > resists {
            v.2 = v.2.min(most);
            v.2 -= factor * STEP * (v.2 - resists);
        }
        if medium.coverage >= WET {
            let lift = medium.density / a.density * medium.coverage;
            let still = v.0 * v.0 <= 0.0001 && v.1 * v.1 <= 0.0001 && v.2 * v.2 <= 0.0001;
            if lift != 0. && (lift > 1. || !still || self.support.is_none()) {
                v.2 -= lift * around.gravity * STEP;
            }
            v = v - v * (a.drag * medium.viscosity * medium.coverage * STEP);
        }
        if push.held {
            (v.0, v.1) = (0., 0.);
        }
        self.velocity = v;
        self.falling = self.support.is_none() && v.2 < FALLS;
    }
    fn jet(&self, a: &Armour, wish: V, coverage: f32, energy: &mut f32) -> V {
        let (force, drain) = if coverage >= SWIMS {
            (a.wet_jet_force, a.wet_jet_drain)
        } else {
            (a.jet_force, a.jet_drain)
        };
        *energy -= drain;
        let mut thrust = UP * force;
        if wish.length() > 0. && self.since_ground >= LEAVES {
            let way = unit(wish);
            let along = self.velocity.dot(way);
            let share = if along <= 0. {
                1.
            } else if along > a.jet_speed {
                0.
            } else {
                1. - along / a.jet_speed
            };
            let share = share.min(a.jet_share);
            thrust = way * (share * force) + UP * ((1. - share) * force);
        }
        if coverage > WET_JETS {
            thrust.2 *= a.jet_force / a.wet_jet_force * a.wet_lift;
        }
        thrust
    }
    #[allow(clippy::too_many_arguments)]
    fn jump(
        &mut self,
        a: &Armour,
        push: Push,
        moves: bool,
        wish: V,
        ground: bool,
        change: &mut V,
        energy: &mut f32,
    ) {
        let ready = moves && self.jump_wait == 0 && *energy >= a.min_jump;
        let [weaker, most] = a.jump_speeds;
        self.jumped = false;
        if push.jump && ready && self.since_ground < LEAVES {
            let rises = self.velocity.2;
            if rises <= most {
                let scale = if rises <= weaker {
                    1.
                } else {
                    1. - (rises - weaker) / (most - weaker)
                };
                let way = unit(wish);
                let along = way.dot(self.jump_normal);
                let impulse = a.jump_force / a.mass;
                if along > 0. {
                    let push = way * (impulse * along);
                    (change.0, change.1) = (change.0 + push.0, change.1 + push.1);
                }
                change.2 += self.jump_normal.2 * impulse * scale;
                self.jump_wait = a.jump_delay;
                *energy -= a.jump_drain;
                self.since_ground = LEAVES;
                self.jumped = true;
            }
        } else if ground {
            self.since_ground = 0;
        } else {
            self.since_ground += 1;
        }
        self.jump_wait = self.jump_wait.saturating_sub(1);
    }

    /// Move, slide along whatever is in the way and climb steps.
    fn travel(
        &mut self,
        a: &Armour,
        push: Push,
        mut slow: f32,
        obstacles: &Obstacles,
        met: &mut Met,
    ) {
        let (mut at, mut left, mut step) = (self.pos, STEP, a.step);
        let mut tries = 0;
        while tries < TRIES {
            let speed = self.velocity.length();
            if speed == 0. {
                break;
            }
            let end = at + self.velocity * left;
            let way = end - at;
            let short = way.0.abs() < a.size.0 && way.1.abs() < a.size.1 && way.2.abs() < a.size.2;
            if short && slow == 1. {
                let (low, high) = a.bounds(end);
                let planes = sides(low, high);
                let mut faces = obstacles.near(low, high, None).into_iter();
                if faces.all(|face| clip(&face, &planes).is_empty()) {
                    at = end;
                    break;
                }
            }
            // A zone changes the speed, but not how far this step goes.
            self.velocity = self.velocity * std::mem::replace(&mut slow, 1.);
            let (low, high) = a.bounds(at);
            let least = |a: V, b: V| V(a.0.min(b.0), a.1.min(b.1), a.2.min(b.2));
            let most = |a: V, b: V| V(a.0.max(b.0), a.1.max(b.1), a.2.max(b.2));
            let faces = obstacles.near(
                least(low, low + way - MARGIN),
                most(high, high + way + MARGIN),
                Some(self.velocity),
            );
            let hits = Prism::new(low, high, way, self.velocity).hits(&faces);
            if hits.list.is_empty() || hits.time >= 1. {
                at = end;
                break;
            }
            let time = left * hits.time;
            at = at + self.velocity * time;
            left -= time;
            self.falling = false;
            at = at - self.velocity * (GAP / speed).min(time);
            tries += 1;

            let climbs = hits.height < at.2 + a.step
                && hits.list.iter().any(|hit| hit.normal.2.abs() < STEEP)
                && self.climb(a, &mut at, &mut step, left, obstacles);
            if climbs {
                continue;
            }
            let squarest = hits
                .list
                .iter()
                .reduce(|a, b| if b.square > a.square { b } else { a });
            let hit = squarest.expect("a hit");
            met.touched.extend(hit.owner);
            let into = -self.velocity.dot(hit.normal);
            if into > a.impact {
                met.impacts.push((hit.owner, hit.normal * into));
                if !push.dead && !push.held && self.recover.is_none() {
                    let (hard, hardest) = (into - a.impact, a.impact * 0.9);
                    let down = if hard < hardest {
                        1 + (a.recover_delay as f32 * hard / hardest).floor() as u32
                    } else {
                        a.recover_delay
                    };
                    self.recover = Some((down, down * GETTING_UP));
                }
            }
            self.velocity = self.velocity + hit.normal * (into + BOUNCE);
        }
        if tries == TRIES {
            (at, self.velocity) = (self.pos, V::default());
        }
        self.pos = at;
    }
    /// Stand on top of what is ahead, if it is low enough.
    fn climb(
        &self,
        a: &Armour,
        at: &mut V,
        step: &mut f32,
        left: f32,
        obstacles: &Obstacles,
    ) -> bool {
        let (low, high) = a.bounds(*at + self.velocity * left);
        let high = high + UP * (a.step + GAP);
        let planes = sides(low, high);
        let faces = obstacles.world.walls(low, high, None).into_iter();
        let points = faces
            .filter(|face| face.mask & obstacles.fixed != 0)
            .flat_map(|face| clip(&face, &planes));
        let top = points.map(|p| p.2 + GAP).fold(at.2 - GAP, f32::max);
        let height = top - at.2;
        if height <= 0. || height >= *step {
            return false;
        }
        at.2 = top;
        *step -= height;
        true
    }
}
