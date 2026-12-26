//! Getting somewhere: along the graph's paths, over gaps with the jet pack,
//! and loose again after getting stuck.
use super::{agree, aim::DODGE, flat, unit, Sim, CLIENTS, GRAVITY, JET, JUMP, SOLID, UP};
use crate::{
    collision::V,
    engine::{
        nav::{straighten, Graph, Link, Way},
        sim::space::v,
        vm::{Objects, Vm},
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Mode {
    #[default]
    Stop,
    Walk,
    /// Rise above the fight.
    Rise,
    /// Walk, and jump and jet where there is room for it.
    Express,
    /// Walk to a vehicle and jump on.
    Mount,
    Stuck,
}
pub(super) const EXPRESS: Mode = Mode::Express;
/// The numbers that scripts use for them.
pub(super) const MODES: [Mode; 5] = [
    Mode::Stop,
    Mode::Walk,
    Mode::Rise,
    Mode::Express,
    Mode::Mount,
];

/// Path ends count as reached this close, unless told otherwise.
pub(super) const TOLERANCE: f32 = 0.25;
pub(super) const LEAST_TOLERANCE: f32 = 0.1;
/// How much longer than that the way there may be.
const DETOUR: f32 = 1.5;
/// Slow down this close to a corner.
const CORNER: f32 = 4.;
const SLOW: f32 = 0.4;
/// Run at full speed and jump when it goes straight on for this long.
const OPEN: f32 = 30.;
/// Straight enough for that.
const STRAIGHT: f32 = 0.9;
/// Bots worse than this do not jump along.
const LEAST_JUMPER: f32 = 0.25;
/// Falling faster than this wants jets.
const FALL: f32 = -20.;
/// Stuck means less than a metre in this many milliseconds.
const PATIENCE: u32 = 2000;
/// After this long it jumps, and twice as long it jets.
const HOP: u32 = 500;
/// How long it tries to get loose, in ticks.
const LOOSE_TICKS: i32 = 40;
/// Another goal this near to the old one can wait for its path.
const SAME_GOAL: f32 = 2.;
const PLAN_TICKS: i32 = 15;
const REPLAN_TICKS: i32 = 150;
/// How far from its path it may get.
const ASTRAY: [f32; 2] = [5., 20.];
/// Another floor begins this far above or below.
const STOREY: f32 = 3.;
/// In the open, a corner this close may be behind.
const PASSED: f32 = 25.;
/// How close to a corner is there, indoors and in the open.
const REACHED: [f32; 2] = [0.8, 3.];
/// Metres to rise above an edge before moving over it.
const CLEARANCE: f32 = 1.5;
/// Energy to start with, as a share, on top of what the height takes.
const LIFT_OFF: f32 = 0.2;
/// Half as wide as a body, and the heights at which it is checked for walls.
const WIDTH: f32 = 0.5;
const LEVELS: [f32; 2] = [0.6, 2.2];
/// Metres to look ahead for the next one.
const AHEAD: f32 = 60.;
/// Ticks after which a flight has failed.
const FLIGHT_TICKS: i32 = 250;
/// Metres a second off its course that don't matter on the way up.
const DRIFT: f32 = 1.5;
/// Metres a second over a gap: the most while still climbing, and then the
/// least.
const CRUISE: f32 = 5.;
/// Slower than this, a long way over takes more energy than there is.
const FAST: f32 = 15.;
/// People this close are in the way.
const CROWDED: f32 = 2.5;

/// The share of energy to start a flight with.
fn energy_for(from: V, to: &Way, [lift, drain]: [f32; 2]) -> f32 {
    let climb = (to.point.2 - from.2).max(0.) + CLEARANCE + to.over;
    let gap = flat(to.point - from).length();
    // It still rises after the jets go off.
    let time = ((climb + gap * 0.6) / (lift * 0.5 + lift * lift / (2. * GRAVITY))).sqrt();
    (LIFT_OFF + time * drain).min(0.95)
}

struct Flight {
    from: V,
    to: Way,
    /// It has left the ground.
    up: bool,
    ticks: i32,
    /// It is higher than the edge, so only the landing is left.
    clear: bool,
    /// Ticks that the jets have not lifted it.
    held: i32,
    /// It met a ceiling on its way up.
    under: bool,
    /// Ticks back on the ground.
    stood: i32,
}
pub(super) struct Legs {
    pub mode: Mode,
    /// Where to in this tick, and how fast, from 0 to 1.
    pub toward: V,
    pub speed: f32,
    pub goal: V,
    pub tolerance: f32,
    /// Energy to keep, and how much more before using the jets again.
    pub reserve: [f32; 2],
    /// Ticks for which it gets out of the way. Late ones are the reaction.
    pub evade: i32,
    pub evade_to: V,
    path: Vec<Way>,
    /// Where the path begins.
    start: V,
    next: usize,
    planned: Option<V>,
    plan_in: i32,
    flight: Option<Flight>,
    jets: bool,
    /// There is energy to use them.
    burning: bool,
    /// Where it was when it last got ahead, and when.
    progress: (V, u32),
    loose: i32,
    /// It got stuck, so the next path does not cut corners.
    careful: bool,
    /// The last flight caught on something, so rise straight up first.
    upright: bool,
    loose_to: V,
}
impl Default for Legs {
    fn default() -> Self {
        Self {
            mode: Mode::Stop,
            toward: V::default(),
            speed: 0.,
            goal: V::default(),
            tolerance: TOLERANCE,
            reserve: [0., 0.1],
            evade: 0,
            evade_to: V::default(),
            path: Vec::new(),
            start: V::default(),
            next: 0,
            planned: None,
            plan_in: 0,
            flight: None,
            jets: false,
            burning: false,
            progress: (V::default(), 0),
            loose: 0,
            careful: false,
            upright: false,
            loose_to: V::default(),
        }
    }
}
impl Legs {
    pub fn set_mode(&mut self, mode: Mode) {
        // Getting loose comes first.
        if self.mode != Mode::Stuck || mode == Mode::Stop {
            self.mode = mode;
        }
    }
    pub fn go(&mut self, goal: V, mode: Mode) {
        self.goal = goal;
        self.set_mode(mode);
    }
    /// Stay where one sits.
    pub fn halt(&mut self) {
        self.speed = 0.;
        self.flight = None;
        self.planned = None;
    }
    /// Another mission begins.
    pub fn forget(&mut self) {
        *self = Self {
            tolerance: self.tolerance,
            reserve: self.reserve,
            ..Self::default()
        };
    }
    pub fn is_flying(&self) -> bool {
        self.jets || self.flight.is_some()
    }
    /// How far it still is, as far as that matters.
    pub fn remaining(&self, feet: V, most: f32) -> f32 {
        let planned = self.planned.is_some_and(|goal| goal == self.goal);
        let ways = self.path.get(self.next..).filter(|_| planned);
        let (mut at, mut far) = (feet, 0.);
        for way in ways.unwrap_or(&[]) {
            far += (way.point - at).length();
            at = way.point;
            if far > most {
                return most;
            }
        }
        (far + (self.goal - at).length()).min(most)
    }
    /// What the next flight will need, unless it is far away.
    fn energy_ahead(&self, feet: V, thrust: [f32; 2]) -> f32 {
        let (mut at, mut far) = (feet, 0.);
        for way in self.path.iter().skip(self.next) {
            if way.jets {
                return energy_for(at, way, thrust);
            }
            far += (way.point - at).length();
            at = way.point;
            if far > AHEAD {
                break;
            }
        }
        0.
    }
    /// Use the jets down to the reserve, then wait until there is more.
    fn has_power(&mut self, energy: f32, low: f32, margin: f32) -> bool {
        self.burning = if self.burning {
            energy > low + 0.02
        } else {
            energy > low + margin.max(0.05)
        };
        self.burning
    }
    fn aim(&mut self, place: V, speed: f32) {
        (self.toward, self.speed) = (place, speed);
    }
}

impl Vm<Sim> {
    pub(super) fn walk(&mut self, id: u32, body: u32) {
        let now = self.host.time;
        let bot = self.host.bot(id);
        let facts = bot.now;
        let legs = &mut bot.legs;
        legs.speed = 0.;
        let burnt = std::mem::take(&mut legs.jets);
        let evading = (1..=DODGE).contains(&legs.evade);
        legs.evade = (legs.evade - 1).max(0);
        if evading {
            legs.flight = None;
            legs.aim(legs.evade_to, 1.);
            bot.keys[JUMP] = true;
            bot.keys[JET] = facts.energy > 0.05;
            return;
        }
        match legs.mode {
            Mode::Stop => {
                legs.flight = None;
                legs.progress = (facts.feet, now);
            }
            Mode::Rise => {
                legs.aim(legs.goal, 1.);
                legs.jets = facts.energy > 0.05;
                legs.progress = (facts.feet, now);
                bot.keys[JUMP] = facts.grounded;
                bot.keys[JET] = legs.jets;
            }
            Mode::Stuck => self.get_loose(id),
            _ => self.follow_path(id, body, burnt),
        }
        let bot = self.host.bot(id);
        if facts.velocity.2 < FALL {
            bot.keys[JET] = true;
        }
        self.avoid_people(id, body);
    }

    fn plan_path(&mut self, id: u32, body: u32) {
        let bot = self.host.bot(id);
        let (feet, legs) = (bot.now.feet, &mut bot.legs);
        let goal = legs.goal;
        legs.plan_in -= 1;
        let before = legs.path[..legs.next.min(legs.path.len())].last();
        let start = before.map_or(legs.start, |way| way.point);
        let (indoors, grounded) = (bot.now.indoors, bot.now.grounded);
        let astray = legs.path.get(legs.next).is_some_and(|way| {
            let along = way.point - start;
            let part = (feet - start).dot(along) / along.dot(along).max(1e-6);
            let off = start + along * part.clamp(0., 1.) - feet;
            let fell = indoors && grounded && off.2.abs() > STOREY;
            fell || flat(off).length() > ASTRAY[usize::from(!indoors)]
        });
        let moved = legs.planned.map(|old| (old - goal).length());
        let far = (goal - feet).length();
        // Someone far away can move further before it matters.
        let wait = match moved {
            None => false,
            Some(0.) => !astray && legs.plan_in > 0,
            Some(moved) if moved < SAME_GOAL.max(far * 0.05) => legs.plan_in > 0,
            Some(_) => legs.plan_in > REPLAN_TICKS - PLAN_TICKS,
        };
        if legs.flight.is_some() || (moved.is_some() && !bot.now.grounded) || wait {
            // The last piece leads to the goal wherever it is by now.
            if let Some(last) = legs.path.last_mut() {
                last.point = goal;
            }
            return;
        }
        let tight = !std::mem::take(&mut legs.careful);
        let path = self.graph().and_then(|graph| {
            let closed = self.closed_gates(Some(body));
            let minds = &mut self.host.minds;
            let ends = [feet, goal];
            let route = minds.searches.route(&graph, &minds.gates, &closed, ends)?;
            let fitted = route
                .into_iter()
                .map(|(cells, link)| self.fit_leap(&graph, cells, link));
            let links: Vec<_> = fitted.collect();
            Some(straighten(feet, goal, &links, tight))
        });
        let straight = Way {
            point: goal,
            jets: false,
            over: 0.,
        };
        let legs = &mut self.host.bot(id).legs;
        legs.path = path.unwrap_or_else(|| vec![straight]);
        (legs.start, legs.next) = (feet, 0);
        legs.planned = Some(goal);
        legs.plan_in = REPLAN_TICKS;
    }

    /// The file only says which cells a leap joins. Find places in them with
    /// nothing in the way.
    fn fit_leap(&mut self, graph: &Graph, cells: [u32; 2], link: Link) -> Link {
        let Link::Leap { ends, jets, over } = link else {
            return link;
        };
        if !cells.iter().any(|cell| graph.is_indoor(*cell)) {
            return link;
        }
        let ends = match self.host.minds.leaps.get(&cells) {
            Some(ends) => *ends,
            None => {
                let [from, to] = cells.map(|cell| graph.places(cell));
                let pairs = from.iter().flat_map(|a| to.iter().map(|b| [*a, *b]));
                let mut pairs: Vec<_> = pairs.collect();
                pairs.sort_by(|a, b| {
                    let far = |[a, b]: &[V; 2]| (*b - *a).length();
                    far(a).total_cmp(&far(b))
                });
                pairs.insert(0, ends);
                let free = pairs.into_iter().find(|ends| self.can_fly(*ends, over));
                let ends = free.unwrap_or(ends);
                self.host.minds.leaps.insert(cells, ends);
                ends
            }
        };
        Link::Leap { ends, jets, over }
    }
    /// Whether a body fits through on its way up, over and down.
    fn can_fly(&mut self, [from, to]: [V; 2], over: f32) -> bool {
        let top = from.2.max(to.2) + over;
        let side = unit(flat(to - from)).cross(UP) * WIDTH;
        LEVELS.iter().all(|level| {
            let up = |p: V, height: f32| V(p.0, p.1, height + level);
            let way = [up(from, from.2), up(from, top), up(to, top), up(to, to.2)];
            way.windows(2).all(|part| {
                [side, side * -1.]
                    .iter()
                    .all(|side| self.is_clear(part[0] + *side, part[1] + *side, &SOLID, &[]))
            })
        })
    }

    fn follow_path(&mut self, id: u32, body: u32, burnt: bool) {
        self.plan_path(id, body);
        let now = self.host.time;
        let bot = self.host.bot(id);
        let (facts, skill) = (bot.now, bot.skill);
        let (feet, legs) = (facts.feet, &mut bot.legs);
        if legs.flight.is_some() {
            return self.fly_over(id, burnt);
        }
        let left = flat(legs.goal - feet).length();
        let mounts = legs.mode == Mode::Mount;
        // Around a corner it is further than it looks. Scripts ask how far it
        // is to walk, and wait for that.
        let near = legs.remaining(feet, OPEN) < legs.tolerance + DETOUR;
        if left < legs.tolerance && near && (legs.goal.2 - feet.2).abs() < 3. && !mounts {
            legs.set_mode(Mode::Stop);
            return;
        }
        if mounts && left < 3. {
            legs.aim(legs.goal, 1.);
            bot.keys[JUMP] = facts.grounded;
            return;
        }
        // Skip the corners that are behind.
        let reach = REACHED[usize::from(!facts.indoors)];
        while legs.next + 1 < legs.path.len() {
            let way = legs.path[legs.next];
            let gap = way.point - feet;
            let onward = legs.path[legs.next + 1].point - way.point;
            let near = flat(gap).length();
            // In the open it may fly past a corner.
            let passed = !facts.indoors && near < PASSED && flat(onward).dot(gap) < 0.;
            // A flight can't begin on the floor below.
            let below = legs.path[legs.next + 1].jets && gap.2 > STOREY;
            if below || !passed && (near > reach || gap.2.abs() > 4.) {
                break;
            }
            legs.next += 1;
            let next = legs.path[legs.next];
            if next.jets {
                legs.flight = Some(Flight {
                    from: way.point,
                    to: next,
                    up: false,
                    ticks: 0,
                    clear: false,
                    held: 0,
                    under: false,
                    stood: 0,
                });
                return self.fly_over(id, burnt);
            }
        }
        let next = legs.path.get(legs.next).map_or(legs.goal, |way| way.point);
        let corner = flat(next - feet).length();
        let after = legs.path.get(legs.next + 1);
        let straight = after
            .is_none_or(|after| agree(next - feet, after.point - next) > STRAIGHT && !after.jets);
        let rest = legs.remaining(feet, OPEN + 1.);
        let near_goal = legs.tolerance.max(1.);
        let slows = !straight && corner < CORNER || left < near_goal * 2. && left < CORNER;
        legs.aim(next, if slows { SLOW } else { 1. });

        let open = straight && rest > OPEN && corner > 10. && !facts.indoors && !facts.wet;
        let [low, margin] = legs.reserve;
        let express = legs.mode == Mode::Express && open;
        let running = agree(facts.velocity, next - feet) > 0.7;
        let powered = legs.has_power(
            facts.energy,
            low.max(legs.energy_ahead(feet, facts.thrust)),
            margin,
        );
        legs.jets = express && powered && running;
        bot.keys[JUMP] = open && facts.grounded && skill >= LEAST_JUMPER;
        bot.keys[JET] = legs.jets;
        // Swim up.
        if facts.wet && next.2 > feet.2 {
            bot.keys[JET] = true;
        }

        let (place, since) = legs.progress;
        if flat(feet - place).length() > 1. {
            legs.progress = (feet, now);
        } else if now - since > PATIENCE {
            legs.progress = (feet, now);
            legs.mode = Mode::Stuck;
            legs.loose = LOOSE_TICKS;
            legs.careful = true;
            let to = V(self.stray(1.), self.stray(1.), 0.);
            self.host.bot(id).legs.loose_to = feet + unit(to) * 4.;
            return;
        }
        // Something low is in the way: hop over it.
        let held = now.saturating_sub(since);
        if held > HOP && facts.grounded || held > HOP * 2 {
            bot.keys[JUMP] = true;
            bot.keys[JET] = held > HOP * 2;
        }
        let ahead = unit(flat(next - feet)) * 30.;
        let eye = facts.eye;
        self.look_along(id, eye + ahead);
    }
    /// Look where it goes, unless something else has its attention.
    fn look_along(&mut self, id: u32, place: V) {
        let now = self.host.time;
        let bot = self.host.bot(id);
        if now >= bot.look_until {
            bot.look = place;
        }
    }

    /// Jump away from a wall that is in the way, then plan again.
    fn get_loose(&mut self, id: u32) {
        let now = self.host.time;
        let bot = self.host.bot(id);
        let facts = bot.now;
        let legs = &mut bot.legs;
        legs.loose -= 1;
        legs.aim(legs.loose_to, 1.);
        bot.keys[JUMP] = facts.grounded;
        bot.keys[JET] = facts.energy > 0.25;
        if legs.loose <= 0 {
            legs.mode = Mode::Express;
            legs.planned = None;
            legs.flight = None;
            legs.progress = (facts.feet, now);
        }
    }

    /// Cross a gap or reach a higher floor with the jet pack.
    fn fly_over(&mut self, id: u32, burnt: bool) {
        let now = self.host.time;
        let bot = self.host.bot(id);
        let facts = bot.now;
        let (feet, velocity) = (facts.feet, facts.velocity);
        let legs = &mut bot.legs;
        let Some(mut flight) = legs.flight.take() else {
            return;
        };
        flight.ticks += 1;
        legs.progress = (feet, now);
        let to = flight.to.point;
        let gap = flat(to - feet).length();
        let speed = flat(velocity).length();
        let top = to.2.max(flight.from.2) + CLEARANCE + flight.to.over;
        let eye = facts.eye;
        if !flight.up && facts.grounded && (flight.from - feet).2 > STOREY {
            // It fell to another floor. There may be a better way from here.
            legs.planned = None;
            return;
        }
        if !flight.up {
            // Wait until there is enough energy for the climb, and until it
            // no longer runs somewhere else.
            let needs = [feet, flight.from].map(|from| energy_for(from, &flight.to, facts.thrust));
            let needs = needs[0].max(needs[1]);
            let slides = speed > 3. && agree(velocity, to - feet) < 0.8;
            if (facts.energy < needs || slides) && flight.ticks < FLIGHT_TICKS {
                let back = flight.from;
                let away = flat(back - feet).length() > 0.5 && !slides;
                legs.aim(back, if away { SLOW } else { 0. });
                legs.flight = Some(flight);
                return self.look_along(id, eye + unit(flat(to - feet)) * 30.);
            }
            flight.up = true;
        }
        if !flight.clear && facts.energy < 0.04 && velocity.2 < 0. {
            // That was not enough. Rest and try again another way.
            flight.up = false;
            legs.upright = !legs.upright;
        }
        let height = feet.2 - to.2;
        // A ceiling may leave less room than that.
        flight.held = if burnt && velocity.2.abs() < 0.5 {
            flight.held + 1
        } else {
            0
        };
        flight.clear |= feet.2 > top - 0.4 || flight.held > 3;
        // It slid back below the edge.
        flight.clear &= height > -0.5 || gap < 0.8 && height > -STOREY;
        flight.stood = if facts.grounded { flight.stood + 1 } else { 0 };
        let there = facts.grounded && gap < 3. && height.abs() < 1.;
        let failed = flight.stood > 5 && !burnt && (height < -1. || flight.clear)
            || flight.ticks > FLIGHT_TICKS;
        if flight.up && there || failed {
            legs.upright = !there && flight.up != legs.upright;
            if there && legs.next + 1 < legs.path.len() {
                legs.next += 1;
            } else if !there {
                legs.planned = None;
            }
            legs.aim(to, SLOW);
            return;
        }
        // Where it would get to without any more thrust.
        let rise = velocity.2.max(0.);
        let peak = feet.2 + rise * rise / (2. * GRAVITY);
        // Stay in front of an edge until it is below.
        // Under a ceiling, the way up is further on.
        flight.under |= flight.held > 3 && height < -1.;
        let far = flat(to - flight.from).length() > 8.;
        let steers = flight.clear || flight.under || far && gap > 6. && !legs.upright;
        let way = match (steers, far && !legs.upright) {
            (true, _) => flat(to - feet) * 1.5,
            (_, true) => V::default(),
            _ => flat(flight.from - feet) * 1.5,
        };
        let pace = way.length();
        let pace = match flight.clear {
            // It would come down in front of the edge otherwise.
            true if gap > REACHED[0] => {
                let along = flat(velocity).dot(unit(way));
                pace.clamp(CRUISE, FAST).max(along.min(pace))
            }
            true => pace,
            false => pace.min(CRUISE),
        };
        let way = unit(way) * pace;
        let push = way - flat(velocity);
        // The least step to the side takes most of the lift away.
        let lifts = !(flight.clear && gap < CRUISE) && push.length() < DRIFT;
        let speed = if lifts { 0. } else { push.length() / 3. };
        legs.aim(feet + push, speed.min(1.));
        let jets = if !flight.clear {
            peak < top
        } else {
            // Only jets steer in the air, so use them if it would land short.
            let fall = (velocity.2.powi(2) + 2. * GRAVITY * height.max(0.)).sqrt();
            let time = (velocity.2 + fall) / GRAVITY;
            let along = flat(velocity).dot(unit(flat(to - feet)));
            let short = along * time < gap - 0.5;
            let hard = velocity.2 < -8. && height < 8.;
            short && peak < to.2 + CLEARANCE * 2. || hard
        };
        legs.flight = Some(flight);
        legs.jets = jets && facts.energy > 0.02;
        bot.keys[JUMP] = facts.grounded;
        bot.keys[JET] = bot.legs.jets;
        self.look_along(id, eye + unit(flat(to - feet)) * 30.);
    }

    /// Step aside for whoever is in the way.
    fn avoid_people(&mut self, id: u32, body: u32) {
        let bot = self.host.bot(id);
        let (feet, legs) = (bot.now.feet, &bot.legs);
        let way = flat(legs.toward - feet);
        if legs.speed <= 0. || way.length() < CROWDED || !bot.now.grounded {
            return;
        }
        let group = self.host.find(CLIENTS).expect("a built-in group");
        let clients = self.host.objects[&group].members.clone();
        for client in clients {
            let Some(other) = self.host.player_of(client).filter(|other| *other != body) else {
                continue;
            };
            let gap = v(self.host.position(other)) - feet;
            if gap.length() < CROWDED && agree(gap, way) > 0.5 {
                let side = unit(way).cross(UP);
                let side = if side.dot(gap) > 0. { side * -1. } else { side };
                self.host.bot(id).legs.toward = feet + unit(unit(way) + side) * 4.;
                return;
            }
        }
    }
}
