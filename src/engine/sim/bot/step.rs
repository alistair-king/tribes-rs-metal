//! Steps: longer orders that a task gives once and then watches, such as
//! fighting someone or guarding a place.
use super::{
    flat, unit,
    walk::{Mode, EXPRESS},
    Sim, Status, SOLID, UP,
};
use crate::{
    collision::V,
    engine::{
        nav::Graph,
        sim::space::{array, v},
        vm::Vm,
    },
};

const EYE: V = V(0., 0., 1.6);
/// How close an escort comes, and when it follows again.
const BESIDE: f32 = 10.;
const BEHIND: f32 = 16.;
/// Standing this long, an escort begins to look around.
const BORED: u32 = 5000;
/// Close enough to a place on a round, or to a place to shoot from.
const THERE: f32 = 8.;
/// How far around to look for places.
const AROUND: f32 = 65.;
/// Places that are tried for a view.
const TRIES: usize = 32;

pub(super) enum Step {
    Escort {
        client: u32,
        near: bool,
        wait: i32,
        still_since: u32,
        look_at: u32,
    },
    Engage(Engage),
    Range(Range),
    Idle(Idle),
    Jet {
        goal: V,
    },
}
pub(super) struct Engage {
    pub client: u32,
    /// Ticks until it runs to another side, and that it still stands.
    circle: i32,
    stand: i32,
    chosen: bool,
    side: V,
    /// Ticks until it checks the way to the target.
    check: i32,
    clear: bool,
    /// Places to look for someone it lost.
    search: Option<Vec<V>>,
    search_until: u32,
}
pub(super) struct Range {
    pub object: u32,
    pub shot: Option<u32>,
    pub near: f32,
    pub far: f32,
    pub beside: Option<V>,
    spot: Option<V>,
    check: i32,
    stood: V,
}
pub(super) struct Idle {
    pub home: V,
    places: Option<Vec<V>>,
    spot: V,
    /// Until when it stands there, and when it looks elsewhere.
    until: Option<u32>,
    look_at: u32,
}

impl Step {
    pub fn escort(client: u32) -> Self {
        Self::Escort {
            client,
            near: false,
            wait: 0,
            still_since: 0,
            look_at: 0,
        }
    }
    pub fn engage(client: u32) -> Self {
        Self::Engage(Engage {
            client,
            circle: 0,
            stand: 0,
            chosen: false,
            side: V::default(),
            check: 0,
            clear: false,
            search: None,
            search_until: 0,
        })
    }
    pub fn range(object: u32, shot: Option<u32>, [near, far]: [f32; 2], beside: Option<V>) -> Self {
        let near = near.min(far).max(0.);
        Self::Range(Range {
            object,
            shot,
            near,
            far: far.max(1.),
            beside,
            spot: None,
            check: 0,
            stood: V::default(),
        })
    }
    pub fn idle(home: V) -> Self {
        Self::Idle(Idle {
            home,
            places: None,
            spot: home,
            until: None,
            look_at: 0,
        })
    }
    pub fn name(&self) -> &'static str {
        match self {
            Self::Escort { .. } => "AIStepEscort",
            Self::Engage(_) => "AIStepEngage",
            Self::Range(_) => "AIStepRangeObject",
            Self::Idle(_) => "AIStepIdlePatrol",
            Self::Jet { .. } => "AIStepJet",
        }
    }
}

impl Vm<Sim> {
    pub(super) fn begin(&mut self, id: u32, step: Step) {
        let bot = self.host.bot(id);
        let legs = &mut bot.legs;
        match &step {
            Step::Escort { .. } => {
                legs.tolerance = 4.;
                legs.reserve = [0.05, 0.15];
            }
            Step::Engage(_) => {
                legs.tolerance = 2.;
                legs.reserve = [0.3, 0.2];
            }
            Step::Range(_) => legs.tolerance = 0.25,
            Step::Idle(_) => legs.tolerance = 4.,
            Step::Jet { goal } => legs.go(*goal, EXPRESS),
        }
        if let Step::Engage(engage) = &step {
            self.fight_client(id, Some(engage.client));
        }
        let bot = self.host.bot(id);
        bot.step = Some(step);
        bot.status = Status::InProgress;
    }
    pub(super) fn fight_client(&mut self, id: u32, client: Option<u32>) {
        let bot = self.host.bot(id);
        if client.is_none() || bot.foe != client {
            bot.fight.reset();
        }
        bot.foe = client;
    }
    pub(super) fn run_step(&mut self, id: u32, body: u32) {
        if self.host.bot(id).status != Status::InProgress && !self.is_ranging(id) {
            return;
        }
        let Some(mut step) = self.host.bot(id).step.take() else {
            return;
        };
        let status = match &mut step {
            Step::Escort { .. } => self.escort(id, &mut step),
            Step::Engage(engage) => self.close_in(id, body, engage),
            Step::Range(range) => self.approach(id, body, range),
            Step::Idle(idle) => self.patrol(id, idle),
            Step::Jet { goal } => {
                let bot = self.host.bot(id);
                bot.legs.go(*goal, EXPRESS);
                if flat(*goal - bot.now.feet).length() < 2. {
                    Status::Finished
                } else {
                    Status::InProgress
                }
            }
        };
        let bot = self.host.bot(id);
        bot.step = Some(step);
        bot.status = status;
    }
    /// Someone in range goes on checking whether that is still so.
    fn is_ranging(&mut self, id: u32) -> bool {
        let bot = self.host.bot(id);
        matches!(bot.step, Some(Step::Range(_))) && bot.status == Status::Finished
    }

    fn escort(&mut self, id: u32, step: &mut Step) -> Status {
        let Step::Escort {
            client,
            near,
            wait,
            still_since,
            look_at,
        } = step
        else {
            return Status::Failed;
        };
        let friend = Some(*client).filter(|client| self.host.get(*client).is_some());
        let friend = friend.and_then(|client| self.host.control(client));
        let Some(friend) = friend.filter(|friend| self.host.is_alive(*friend)) else {
            return Status::Failed;
        };
        let now = self.host.time;
        let place = v(self.host.position(friend));
        let rides = self.host.mount(friend).is_some() || self.host.is_a(friend, "Vehicle");
        let bot = self.host.bot(id);
        let straight = (place - bot.now.feet).length();
        let far = bot.legs.remaining(bot.now.feet, 20.).max(straight);
        *wait -= 1;
        if *wait <= 0 {
            *wait = 5;
            bot.legs.goal = place;
        }
        let stands = bot.legs.mode == Mode::Stop;
        if far < BESIDE || (far < BEHIND && *near) {
            *near |= far < BESIDE;
            if !stands {
                bot.legs.set_mode(Mode::Stop);
                *still_since = now;
            }
        } else {
            *near = false;
            let mode = if rides { Mode::Mount } else { EXPRESS };
            bot.legs.set_mode(mode);
        }
        if stands && now - *still_since > BORED && now > *look_at {
            *look_at = now + 2000 + (self.chance() * 3000.) as u32;
            let eye = self.host.bot(id).now.eye;
            let offset = V(self.stray(10.), self.stray(10.), self.stray(1.5));
            self.glance(id, eye + offset, 3000);
        } else if stands && now - *still_since <= BORED {
            self.glance(id, place + EYE, 500);
        }
        Status::InProgress
    }

    fn close_in(&mut self, id: u32, body: u32, engage: &mut Engage) -> Status {
        let bot = self.host.bot(id);
        let Some(foe) = bot.now.foe else {
            bot.legs.set_mode(Mode::Stop);
            return Status::Finished;
        };
        let (facts, skill) = (bot.now, bot.skill);
        let (seen, _, known) = self.sight(id, engage.client);
        if seen && !facts.indoors && !foe.indoors {
            engage.search = None;
            self.circle(id, engage);
            return Status::InProgress;
        }
        engage.circle = 0;
        let spot = if known == V::default() {
            foe.feet
        } else {
            known
        };
        engage.check -= 1;
        if engage.check <= 0 {
            engage.check = 10;
            let middle = self.center(body);
            engage.clear = self.is_clear(middle, foe.feet + EYE, &SOLID, &[]);
        }
        let now = self.host.time;
        let arrived = (facts.feet - spot).length() < 3.;
        if engage.clear {
            engage.search = None;
        } else if engage.search.is_none() && arrived {
            // Nobody is where the target was last seen.
            engage.search = Some(self.places_near(spot, 10, AROUND));
            engage.search_until = now + 3000;
        }
        if let Some(places) = &mut engage.search {
            let goal = self.host.bot(id).legs.goal;
            if (facts.feet - goal).length() < 3. || now > engage.search_until + 15_000 {
                if places.is_empty() {
                    return Status::Failed;
                }
                if now > engage.search_until {
                    let pick = (self.chance() * places.len() as f32) as usize;
                    let place = places.swap_remove(pick.min(places.len() - 1));
                    engage.search_until = now + 1000 + (self.chance() * 2000.) as u32;
                    self.host.bot(id).legs.go(place, EXPRESS);
                }
            }
            return Status::InProgress;
        }
        // Stations take the weapon away until one leaves them.
        let armed = self.host.mounted(body, 0).is_some();
        let near = engage.clear && foe.far < 15. && skill > 0. && armed;
        let bot = self.host.bot(id);
        bot.legs.goal = spot;
        let mode = if near { Mode::Stop } else { EXPRESS };
        bot.legs.set_mode(mode);
        Status::InProgress
    }
    /// Fight in the open: run from one side of the target to another, and
    /// rise above it when there is energy to spare.
    fn circle(&mut self, id: u32, engage: &mut Engage) {
        let bot = self.host.bot(id);
        let (facts, skill, reach) = (bot.now, bot.skill, bot.fight.weapon.near);
        let (low, margin) = (bot.legs.reserve[0], bot.legs.reserve[1]);
        let Some(foe) = facts.foe else { return };
        let slow = 1. - skill;
        engage.circle -= 1;
        let above = facts.feet.2 - foe.feet.2;
        let rises = bot.legs.mode == Mode::Rise;
        let mut again = engage.circle <= 0 || !engage.chosen;
        if rises {
            again |= facts.energy < 0.2 || above > 15. || facts.energy < low;
        } else if facts.energy > 0.5
            && facts.energy - foe.energy > 0.3
            && facts.energy > low + margin
            && foe.far < 45.
            && flat(facts.velocity).length() > 5.
            && above < 15.
            && skill >= 0.3
        {
            bot.legs.set_mode(Mode::Rise);
            return;
        }
        let there = flat(facts.feet - engage.side).length() < reach.max(8.) * 0.25 + 2.;
        if !rises && there && !again {
            // It hesitates before it runs again. Good ones hardly do.
            bot.legs.set_mode(Mode::Stop);
            if engage.stand < 0 {
                engage.stand = (400. * slow.powi(3) * self.chance()) as i32;
            }
            engage.stand -= 1;
            again = engage.stand <= 0;
        }
        if again {
            engage.circle = 70 + (400. * slow * slow) as i32;
            engage.stand = -1;
            engage.chosen = true;
            engage.side = self.side_of(foe.feet, id);
            self.host.bot(id).legs.go(engage.side, EXPRESS);
        }
    }
    /// A place beside the target, at the distance the weapon needs, that is
    /// reached with the smaller turn.
    fn side_of(&mut self, target: V, id: u32) -> V {
        let bot = self.host.bot(id);
        let (feet, velocity) = (bot.now.feet, flat(bot.now.velocity));
        let away = unit(flat(feet - target));
        let side = V(away.1, -away.0, 0.);
        let reach = bot.fight.weapon.near;
        let ends = [target + side * reach, target - side * reach];
        if velocity.length() < 1. {
            return ends[usize::from(self.chance() < 0.5)];
        }
        let turn = |end: V| super::agree(end - feet, velocity);
        if turn(ends[0]) >= turn(ends[1]) {
            ends[0]
        } else {
            ends[1]
        }
    }

    /// Go where a weapon reaches an object, and stand there.
    fn approach(&mut self, id: u32, body: u32, range: &mut Range) -> Status {
        if self.host.get(range.object).is_none() {
            return Status::Failed;
        }
        let middle = self.center(range.object);
        let feet = self.host.bot(id).now.feet;
        let spot = match range.spot {
            Some(spot) => spot,
            None => {
                let near = range.beside.unwrap_or(feet);
                let limits = [range.near, range.far];
                let far_from_it = (feet - middle).length() > range.far;
                let spot = self.place_with_view(middle, limits, near);
                // Very close to something, any side will do.
                let spot = if range.far <= 10. && (spot - middle).length() > 10. {
                    middle
                } else {
                    spot
                };
                range.spot = Some(spot);
                if far_from_it {
                    self.host.bot(id).legs.go(spot, EXPRESS);
                }
                return Status::InProgress;
            }
        };
        range.check -= 1;
        let status = self.host.bot(id).status;
        if range.check > 0 {
            return status;
        }
        range.check = 6;
        let eye = self.host.bot(id).now.eye;
        let far = (eye - middle).length();
        let arrived = (feet - spot).length() < THERE;
        // Closer than asked is fine once it is there.
        let in_range = far <= range.far && (far >= range.near || arrived);
        if in_range && self.reaches(eye, body, range, middle) {
            self.host.bot(id).legs.set_mode(Mode::Stop);
            let still = (range.stood - feet).length() < 0.05;
            range.stood = feet;
            return if still {
                Status::Finished
            } else {
                Status::InProgress
            };
        }
        let bot = self.host.bot(id);
        if arrived && bot.legs.mode == Mode::Stop {
            // It cannot be done from here, so come closer.
            range.far = (range.far - 10.).max(range.near).max(5.);
            range.spot = None;
        }
        bot.legs.go(spot, EXPRESS);
        if (feet - spot).length() < 1. {
            bot.legs.set_mode(Mode::Stop);
        }
        Status::InProgress
    }
    fn reaches(&mut self, eye: V, body: u32, range: &Range, middle: V) -> bool {
        if let Some(shot) = range.shot.filter(|shot| self.host.get(*shot).is_some()) {
            let way = array(middle - eye);
            if self.lead_shot(shot, way, [0.; 3]).is_none() {
                return false;
            }
        }
        let mask = self.types(&["Terrain", "Interior", "ForceField"]);
        let hit = self.cast(array(eye), array(middle), mask, &[body, range.object]);
        hit.is_none_or(|hit| hit.object == range.object)
    }

    /// Walk from place to place around a home, and look around at each.
    fn patrol(&mut self, id: u32, idle: &mut Idle) -> Status {
        let now = self.host.time;
        let bot = self.host.bot(id);
        let feet = bot.now.feet;
        if idle.home == V::default() {
            idle.home = feet;
            idle.spot = feet;
        }
        if idle.places.is_none() {
            idle.places = Some(self.places_near(idle.home, 25, AROUND));
        }
        let places = idle.places.as_deref().unwrap_or(&[]);
        let Some(until) = idle.until else {
            let bot = self.host.bot(id);
            bot.legs.go(idle.spot, EXPRESS);
            if bot.legs.remaining(feet, 20.) < THERE {
                bot.legs.set_mode(Mode::Stop);
                idle.until = Some(now + 8000 + (self.chance() * 8000.) as u32);
                idle.look_at = now + 2000 + (self.chance() * 3000.) as u32;
            }
            return Status::InProgress;
        };
        if now > until {
            // Come home every now and then.
            idle.spot = if places.len() < 2 {
                let offset = V(self.stray(15.), self.stray(15.), 0.);
                idle.home + offset
            } else if self.chance() < 0.4 {
                idle.home
            } else {
                places[(self.chance() * places.len() as f32) as usize % places.len()]
            };
            idle.until = None;
        } else if now > idle.look_at {
            idle.look_at = now + 2000 + (self.chance() * 3000.) as u32;
            let away = match places.len() {
                0 => V(self.stray(10.), self.stray(10.), 0.),
                n => places[(self.chance() * n as f32) as usize % n] - feet,
            };
            let eye = self.host.bot(id).now.eye;
            let offset = V(self.stray(2.), self.stray(2.), self.stray(2.));
            self.glance(id, eye + unit(flat(away)) * 10. + offset, 3000);
        }
        Status::InProgress
    }

    /// Cells of the graph by distance from a place, as points to stand on.
    fn cells_near(&mut self, place: V, graph: &Graph, most: f32) -> Vec<(f32, V)> {
        let centers = (0..graph.cells()).map(|cell| graph.center(cell));
        let near = centers.map(|center| ((center - place).length(), center));
        let mut near: Vec<_> = near.filter(|(far, _)| *far < most).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near
    }
    fn places_near(&mut self, place: V, count: usize, most: f32) -> Vec<V> {
        let Some(graph) = self.graph() else {
            return Vec::new();
        };
        let near = self.cells_near(place, &graph, most);
        // Spread them, since the nearest ones are all alike.
        let step = near.len().div_ceil(count).max(1);
        near.iter().step_by(step).map(|(_, place)| *place).collect()
    }
    /// The place nearest to `near` from which something can be seen, within
    /// some distance of it. Without one, the thing itself.
    pub(super) fn place_with_view(&mut self, target: V, [low, high]: [f32; 2], near: V) -> V {
        self.pick_place(target, near, |far| far >= low && far <= high, true)
            .unwrap_or(target)
    }
    /// The nearest place within some distance of another that cannot be seen
    /// from a third.
    pub(super) fn hidden_place(&mut self, target: V, range: f32, near: V, from: f32) -> V {
        let found = self.pick_place(target, near, |far| far >= from, false);
        found
            .filter(|place| (*place - near).length() <= range.max(1.))
            .unwrap_or(near)
    }
    fn pick_place(
        &mut self,
        target: V,
        near: V,
        fits: impl Fn(f32) -> bool,
        in_view: bool,
    ) -> Option<V> {
        let there = (near - target).length();
        if fits(there) && self.sees(near, target) == in_view {
            return Some(near);
        }
        let places = match self.graph() {
            Some(graph) => self.cells_near(near, &graph, 600.),
            // On open ground, try the straight way there.
            None => (1..TRIES)
                .map(|i| {
                    let part = i as f32 / TRIES as f32;
                    (there * part, self.on_ground(near + (target - near) * part))
                })
                .collect(),
        };
        let fitting = places
            .into_iter()
            .map(|(_, place)| place)
            .filter(|place| fits((*place - target).length()));
        let fitting: Vec<V> = fitting.take(TRIES).collect();
        fitting
            .into_iter()
            .find(|place| self.sees(*place, target) == in_view)
    }
    fn sees(&mut self, feet: V, target: V) -> bool {
        // Things on the ground have it right below their middle.
        self.is_clear(feet + EYE, target + UP * 0.3, &SOLID, &[])
    }
    fn on_ground(&mut self, place: V) -> V {
        let mask = self.types(&["Terrain"]);
        let (from, to) = (place + UP * 200., place - UP * 400.);
        let hit = self.cast(array(from), array(to), mask, &[]);
        hit.map_or(place, |hit| v(hit.point))
    }
}
