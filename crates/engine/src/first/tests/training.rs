//! The training missions, from the menu to their end.
use super::{screen::*, *};
use crate::{
    draw::{Game, Kind as Input},
    first::{
        local,
        player::TICK,
        program::Program,
        ray,
        screen::{map_lines, map_spot, shop},
    },
    matrix::{add, Vector},
};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, BinaryHeap, HashSet},
};

const MISSIONS: [&str; 8] = [
    "1_Welcome",
    "2_Weapons",
    "3_Vehicle",
    "4_Commander_TargetLaser",
    "5_CTF",
    "6_Towers",
    "7_Retrieval",
    "8_Destroy",
];

/// Choose a mission in the list with the mouse, and start it.
fn train(mission: &str) -> (Program, PathBuf) {
    let (mut program, user) = menu();
    program.vm.eval_text("AddPlayerConfig(\"Somebody\");");
    load(&mut program, "Training");
    let list = named(&program, "TrainingMissionTextList");
    wait(&mut program, 0.1);
    let area = program.vm.host.area(list);
    let line = MISSIONS.iter().position(|name| *name == mission).unwrap() as i32;
    let high = area.size[1] / MISSIONS.len() as i32;
    let at = [area.at[0] + 20, area.at[1] + line * high + high / 2].map(|n| n as f32);
    drag(&mut program, 0, at, at);
    let play = button(&program, "BTN_Playgame2");
    click(&mut program, play);
    assert_eq!(&*program.vm.global("missionName"), mission);
    (program, user)
}

/// The original scripts fill in a field of a page that isn't open yet, call
/// functions of matches with objectives, and cheer with a sound that isn't in
/// the files. The scheduler is gone with the server when they delete it.
const KNOWN: [&str; 5] = [
    "Control::setValue - invalid control EnergyDisplayText.",
    "Unknown command staticshape::objectivedestroyed.",
    "Unknown command turret::objectivedestroyed.",
    "Could not play male2.wcheer4.wav: entity not found",
    "deleteObject: Object \"ConsoleScheduler\" doesn't exist",
];

/// How often it may die on the way to something.
const TRIES: u32 = 20;

/// The speed of a laser's shot.
const LIGHT: f32 = 1e6;
/// From the hand to the eye: to the left, and up.
const HAND: [f32; 2] = [0.45, 0.25];
/// How the shots of a weapon fly.
#[derive(Clone, Copy)]
struct Arm {
    speed: f32,
    falls: bool,
    is_exact: bool,
}
impl Arm {
    /// Where to aim to hit something that moves.
    fn ahead(self, from: Vector, base: &world::Base) -> Vector {
        let middle = (base.bounds[0][2] + base.bounds[1][2]) / 2.;
        let up = match (self.falls, &base.body) {
            (true, _) => 0.2,
            (false, Some(_)) => 1.2,
            (false, None) => middle,
        };
        let to = add(base.position, [0., 0., up]);
        let time = far(from, to) / self.speed;
        let fall = if self.falls { 10. * time * time } else { 0. };
        add(add(to, base.velocity.map(|n| n * time)), [0., 0., fall])
    }
}
const MORTAR: Arm = Arm {
    speed: 74.16,
    falls: true,
    is_exact: false,
};
const DISC: Arm = Arm {
    speed: 65.,
    falls: false,
    is_exact: true,
};
const CHAINGUN: Arm = Arm {
    speed: 425.,
    falls: false,
    is_exact: false,
};
/// Plays with keys and mouse, as a person would.
struct Trainee {
    program: Program,
    user: PathBuf,
    held: BTreeSet<&'static str>,
    /// Whether it shoots at enemies on its way.
    fights: bool,
    deaths: u32,
    /// How many warnings there were before the mission.
    earlier: usize,
}
impl Trainee {
    fn begin(mission: &str) -> Self {
        let (program, user) = train(mission);
        let mut new = Self {
            earlier: program.warnings().len(),
            held: BTreeSet::new(),
            fights: false,
            deaths: 0,
            program,
            user,
        };
        new.wait(1.);
        assert_eq!(pages(&new.program), ["playgui"]);
        new
    }
    fn wait(&mut self, seconds: f64) {
        self.program.advance(seconds);
    }
    fn tick(&mut self) {
        self.wait(f64::from(TICK));
    }
    /// Shoot at enemies on the way.
    fn goes_to_war(&mut self) {
        self.fights = true;
        // This player is slow, and the server would end the match after 25
        // minutes.
        self.program.vm.eval_text("$Server::timeLimit = 0;");
    }
    /// The mission is won: the page with the objectives opens, and then the menu.
    fn finish(mut self) {
        for page in ["cmdobjectivesgui", "connectgui"] {
            for _ in 0..30 {
                if pages(&self.program) == [page] {
                    break;
                }
                self.wait(1.);
            }
            assert_eq!(pages(&self.program), [page]);
            self.see(&format!("end-{page}"));
        }
        let mut failures = failures(&self.program, self.earlier);
        failures.retain(|line| !KNOWN.contains(line));
        assert_eq!(failures, [""; 0]);
    }
    fn number(&self, name: &str) -> f32 {
        self.program.vm.global(name).parse().unwrap_or(0.)
    }
    fn body(&self) -> Option<u32> {
        self.program.vm.host.local.body(&self.program.vm.host)
    }
    fn place(&self) -> Vector {
        let world = &self.program.vm.host;
        world.place(steered(&self.program)).position
    }
    fn hold(&mut self, name: &'static str, is_down: bool) {
        if self.held.contains(name) == is_down {
            return;
        }
        if is_down {
            self.held.insert(name);
        } else {
            self.held.remove(name);
        }
        let kind = if name.starts_with("button") {
            Input::Button
        } else {
            Input::Key
        };
        let code = u32::from(name == "button1");
        self.program
            .event(input(kind, name, code, u32::from(is_down)));
    }
    fn let_go(&mut self) {
        for name in self.held.clone() {
            self.hold(name, false);
        }
    }
    /// Turn the view towards a place with the mouse. True if it is there.
    fn look(&mut self, to: Vector) -> bool {
        let eye = local::eye(&self.program.vm.host, |_| None).unwrap().eye;
        let ahead = eye.point([0., 1., 0.]);
        let angles = |to: Vector| {
            let [x, y, z] = [0, 1, 2].map(|i| to[i] - eye.position[i]);
            [(-x).atan2(y), z.atan2(x.hypot(y))]
        };
        let (now, wanted) = (angles(ahead), angles(to));
        let turn = std::f32::consts::TAU;
        let left = (wanted[0] - now[0] + turn * 1.5).rem_euclid(turn) - turn * 0.5;
        let up = wanted[1] - now[1];
        for (number, by) in [(local::action::YAW, left), (local::action::PITCH, up)] {
            local::act(&mut self.program.vm, number, by.clamp(-0.5, 0.5));
        }
        left.abs().max(up.abs()) < 0.02
    }
    /// A click brings a dead player back to the start.
    fn come_back(&mut self) {
        self.let_go();
        self.deaths += 1;
        for _ in 0..10 {
            self.wait(1.);
            self.hold("button0", true);
            self.wait(0.2);
            self.let_go();
            self.wait(0.2);
            if self.is_alive() {
                break;
            }
        }
        assert!(self.is_alive(), "stays dead");
    }
    /// The first solid thing on a way.
    fn wall(&self, from: Vector, to: Vector) -> Option<f32> {
        let world = &self.program.vm.host;
        ray::cast_to(world, from, to, 0, &[]).map(|hit| hit.part)
    }
    /// Whether a body fits through there.
    fn is_open(&self, from: Vector, to: Vector) -> bool {
        let [x, y] = [0, 1].map(|i| to[i] - from[i]);
        let long = x.hypot(y).max(0.01);
        let aside = [-y / long * 0.6, x / long * 0.6];
        [-1., 0., 1.].iter().all(|side| {
            [0.7, 2.2].iter().all(|up| {
                let more = [aside[0] * side, aside[1] * side, *up];
                self.wall(add(from, more), add(to, more)).is_none()
            })
        })
    }
    /// Where someone comes down.
    fn floor(&self, at: Vector) -> Option<Vector> {
        const DEEP: f32 = 150.;
        let from = add(at, [0., 0., 0.5]);
        let part = self.wall(from, add(from, [0., 0., -DEEP]))?;
        Some(add(from, [0., 0., -DEEP * part]))
    }
    /// A way to a place over floors and stairs, and with jets, in steps.
    fn route(&self, to: Vector, close: f32) -> Option<Vec<Vector>> {
        const STEP: f32 = 2.;
        /// More than this isn't a step any more.
        const HIGH: f32 = 1.2;
        let key = |at: Vector| [at[0] / STEP, at[1] / STEP, at[2] / 1.5].map(|n| n.round() as i32);
        let start = self.floor(self.place())?;
        // Things may hang above the floor.
        let to = self
            .floor(to)
            .filter(|floor| to[2] - floor[2] < 3.)
            .unwrap_or(to);
        let mut open = BinaryHeap::from([(Reverse(0), 0)]);
        // Each place, where it was reached from, and how far that was.
        let mut places = vec![(start, 0, 0.)];
        let mut known = HashSet::new();
        while let Some((_, i)) = open.pop() {
            let (at, _, before) = places[i];
            if !known.insert(key(at)) {
                continue;
            }
            if far(at, to) < close {
                let mut way = vec![at];
                let mut i = i;
                while i != 0 {
                    i = places[i].1;
                    way.push(places[i].0);
                }
                way.reverse();
                return Some(way);
            }
            if known.len() > 60_000 {
                break;
            }
            for turn in 0..8 {
                let (y, x) = (turn as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                let long = if turn % 2 == 0 {
                    STEP
                } else {
                    STEP * std::f32::consts::SQRT_2
                };
                // Along the floor, up and down slopes, and with jets.
                for slope in [0., 1.2, -1.2, 2., -2.] {
                    let next = add(at, [x * long, y * long, slope]);
                    if !self.is_open(at, next) {
                        continue;
                    }
                    let Some(floor) = self.floor(next) else {
                        continue;
                    };
                    // It is hard to walk up steep ground.
                    let steep = ((floor[2] - at[2]) / long - 0.5).max(0.);
                    let sum = before + long + steep * 20.;
                    places.push((floor, i, sum));
                    let rest = (sum + far(floor, to) * 1.5) * 100.;
                    open.push((Reverse(rest as i64), places.len() - 1));
                    break;
                }
                for rise in [4., 9., 15., 24., 33.] {
                    let above = add(at, [0., 0., rise]);
                    let next = add(above, [x * long, y * long, 0.]);
                    if self
                        .wall(add(at, [0., 0., 1.]), add(above, [0., 0., 2.3]))
                        .is_some()
                    {
                        break;
                    }
                    if !self.is_open(above, next) {
                        continue;
                    }
                    let Some(floor) = self.floor(next) else {
                        break;
                    };
                    let up = floor[2] - at[2];
                    if up < HIGH {
                        break;
                    }
                    let sum = before + long + up.max(0.) * 3. + (-up).max(0.) * 0.2;
                    places.push((floor, i, sum));
                    let rest = (sum + far(floor, to) * 1.5) * 100.;
                    open.push((Reverse(rest as i64), places.len() - 1));
                    break;
                }
            }
        }
        None
    }
    /// Go to a place, whatever is in between, until something is done.
    fn travel(
        &mut self,
        to: Vector,
        close: f32,
        seconds: f32,
        is_done: impl Fn(&Self) -> bool,
    ) -> bool {
        let mut way = Vec::new();
        let mut next = 0;
        let (mut waits, mut tries) = (0., 0);
        let mut clock = seconds;
        while clock > 0. {
            clock -= TICK;
            if is_done(self) {
                self.let_go();
                return true;
            }
            if !self.is_alive() {
                self.come_back();
                way.clear();
                continue;
            }
            if pages(&self.program) != ["playgui"] {
                // A station has been touched.
                self.let_go();
                hold(&mut self.program, "i", 0.2);
            }
            if self.fights && self.threat().is_some() {
                self.fight();
                way.clear();
                continue;
            }
            let at = self.place();
            if next >= way.len() || waits > 4. {
                self.let_go();
                if waits > 4. {
                    // Something is in the way.
                    self.hold(["a", "s", "d"][tries % 3], true);
                    self.wait(0.7);
                    self.let_go();
                    // Out of there takes energy.
                    self.wait(4.);
                    clock -= 4.7;
                    (tries, waits) = (tries + 1, 0.);
                    way.clear();
                    continue;
                }
                let floor = self.floor(at).unwrap_or(at);
                if at[2] - floor[2] > 1. && self.speed()[2].abs() > 0.5 {
                    // Come down first.
                    self.hold("button1", self.speed()[2] < -10.);
                    self.tick();
                    continue;
                }
                let Some(new) = self.route(to, close) else {
                    return false;
                };
                let is_here = new.len() < 2;
                (way, next, waits) = (new, 0, 0.);
                if is_here {
                    // Walk right into it, or back for another try.
                    self.look([to[0], to[1], at[2] + 1.6]);
                    let key = if tries % 3 == 2 { "s" } else { "w" };
                    self.hold(key, true);
                    self.wait(0.5);
                    self.let_go();
                    clock -= 0.5;
                    tries += 1;
                    next = 1;
                    continue;
                }
            }
            // Skip what is behind.
            let flat = |a: Vector, b: Vector| (a[0] - b[0]).hypot(a[1] - b[1]);
            let goal = way[next];
            if flat(at, goal) < 1.2 && (at[2] - goal[2]).abs() < 2.5 {
                next += 1;
                waits = 0.;
                continue;
            }
            waits += TICK;
            let speed = self.speed();
            let up = goal[2] - at[2];
            let is_on_ground = self.floor(at).is_some_and(|floor| at[2] - floor[2] < 0.4);
            let energy = self
                .program
                .vm
                .host
                .base(self.body().unwrap())
                .unwrap()
                .energy;
            let is_stuck = waits > 1. && energy > 5.;
            let climbs = up > 1.2 || is_stuck && up > -1.;

            let rests = up > 3. && is_on_ground && energy < 59.;
            let fast = if up > 12. { 20. } else { 9. };
            self.look([goal[0], goal[1], at[2] + 1.6]);
            let jets = !rests && (climbs && speed[2] < fast || speed[2] < -12. && up > -8.);
            let way_now = [goal[0] - at[0], goal[1] - at[1]];
            let away = way_now[0].hypot(way_now[1]).max(0.1);
            let now = (speed[0] * way_now[0] + speed[1] * way_now[1]) / away;
            let aside = (speed[1] * way_now[0] - speed[0] * way_now[1]) / away;
            // Up first, and then across.
            let wanted = if up > 1.2 {
                0.
            } else if is_on_ground {
                9.
            } else {
                6.
            };
            self.hold("w", !rests && now < wanted - 1.);
            self.hold("s", now > wanted + 3.);
            self.hold("d", aside > 2.);
            self.hold("a", aside < -2.);
            self.hold("space", jets && is_on_ground);
            self.hold("button1", jets || !is_on_ground && up > -1. && now < 3.);
            self.tick();
        }
        self.let_go();
        false
    }
    fn speed(&self) -> Vector {
        let world = &self.program.vm.host;
        world.base(self.body().unwrap()).unwrap().velocity
    }
    /// Walk and jet to a place, and stop there. True if it got as close as
    /// that in time.
    fn go(&mut self, to: Vector, close: f32, seconds: f32) -> bool {
        /// Farther away than any platform is wide.
        const BESIDE: f32 = 14.;
        /// How far the player can climb from.
        const LEAP: f32 = 50.;
        let (mut climbs, mut retreats, mut stuck, mut stands) = (false, false, 0., 0.);
        for _ in 0..(seconds / TICK) as u32 {
            if !self.is_alive() {
                self.come_back();
                continue;
            }
            if self.fights && self.threat().is_some() {
                self.fight();
                continue;
            }
            let body = self.body().unwrap();
            let at = self.place();
            let world = &self.program.vm.host;
            let base = world.base(body).unwrap();
            let (speed, energy) = (base.velocity, base.energy);
            let full = world.number(world.data(body).unwrap(), "maxEnergy");
            let below = [at[0], at[1], at[2] - 0.8];
            let is_on_ground = ray::cast(world, at, below, body).is_some();
            let way = [to[0] - at[0], to[1] - at[1]];
            let away = way[0].hypot(way[1]);
            // Towards the place.
            let now = (speed[0] * way[0] + speed[1] * way[1]) / away.max(0.1);
            let is_slow = speed[0].hypot(speed[1]) < 3.;
            stands = if is_slow && is_on_ground {
                stands + TICK
            } else {
                0.
            };
            if far(at, to) < close && stands > 0.2 {
                self.let_go();
                return true;
            }
            if away > 0.5 {
                self.look([to[0], to[1], at[2] + 1.6]);
            }
            let mut ahead = 0;
            let mut jumps = false;
            let jets;
            climbs &= at[2] < to[2] + 4. && energy > 1.;
            if climbs {
                // A run-up and a jump take it farther.
                let is_ready = away < BESIDE + 6. || now > 9.;
                jumps = is_ready && is_on_ground;
                jets = is_ready || !is_on_ground;
                ahead = if away < BESIDE && now > 2. {
                    -1
                } else {
                    i32::from(!is_ready && is_on_ground)
                };
            } else if at[2] < to[2] - close.max(1.) && away < LEAP {
                jets = speed[2] < -14. && energy > 2.;
                retreats = away < BESIDE + 3. && (retreats || away < BESIDE);
                if retreats {
                    ahead = -1;
                } else {
                    climbs = is_on_ground && energy > full - 1.;
                }
            } else {
                let wanted = away * 0.8;
                ahead = i32::from(now < wanted - 1.) - i32::from(now > wanted + 3.);
                let is_held_up = ahead == 1 && is_slow && is_on_ground;
                stuck = if is_held_up { stuck + TICK } else { 0. };
                let is_low = at[2] < to[2] + 12.;
                jets = energy > 2. && (speed[2] < -14. || stuck > 0.3)
                    || !is_on_ground && ahead != 0 && is_low && energy > 2.;
            }
            self.hold("w", ahead == 1);
            self.hold("s", ahead == -1);
            self.hold("button1", jets);
            self.hold("space", jumps);
            self.tick();
        }
        self.let_go();
        false
    }
    /// Walk straight ahead to a station until its page opens.
    fn enter(&mut self, station: Vector) {
        for _ in 0..(8. / TICK) as u32 {
            if pages(&self.program) == ["cmdinventorygui"] {
                break;
            }
            self.look(add(station, [0., 0., 1.5]));
            self.hold("w", true);
            self.tick();
        }
        self.let_go();
        self.wait(0.5);
        assert_eq!(pages(&self.program), ["cmdinventorygui"]);
        self.see("page");
    }
    /// Lists know how high their lines are once they are drawn.
    fn see(&mut self, name: &str) {
        shoot(&mut self.program, &format!("train-{name}"));
    }
    /// Buy something from the list on the page, with two clicks.
    fn buy(&mut self, item: &str) {
        let list = named(&self.program, "BuyList");
        let world = &self.program.vm.host;
        let line = shop::row_of(world, list, item)
            .unwrap_or_else(|| panic!("{item} isn't for sale")) as i32;
        let area = world.area(list);
        let high = world.screens.at(list).list.high.unwrap();
        let row = |program: &Program| {
            let [x, y] = program.vm.host.area(list).at;
            [x as f32 + 30., (y + line * high + high / 2) as f32]
        };
        // Move the bar beside the list until the line can be seen.
        let mut bar = [area.at[0] + area.size[0] + 9, area.at[1] + 30].map(|n| n as f32);
        let low = area.at[1] as f32 + 250.;
        while row(&self.program)[1] > low {
            assert!(bar[1] < low, "{item} is out of reach");
            let next = [bar[0], bar[1] + 10.];
            drag(&mut self.program, 0, bar, next);
            bar = next;
        }
        let at = row(&self.program);
        for _ in 0..2 {
            drag(&mut self.program, 0, at, at);
        }
        self.wait(0.5);
    }
    /// Back from a page to the match.
    fn close(&mut self) {
        hold(&mut self.program, "i", 0.2);
        self.wait(0.5);
        assert_eq!(pages(&self.program), ["playgui"]);
    }
    /// Send someone to a place, with the list and the map.
    fn send(&mut self, client: u32, to: [f32; 2]) {
        let world = &self.program.vm.host;
        let lines = map_lines(world);
        let line = lines.iter().position(|id| *id == client).unwrap() as i32;
        let list = named(&self.program, "FearGui::CommandTeamCtrl");
        let high = world.screens.at(list).list.high.unwrap();
        let [x, y] = world.area(list).at;
        let row = [x + 40, y + line * high + high / 2].map(|n| n as f32);
        let spot = map_spot(world, to);
        drag(&mut self.program, 0, row, row);
        self.wait(0.6);
        hold(&mut self.program, "a", 0.1);
        drag(&mut self.program, 0, spot, spot);
        self.wait(0.2);
    }
    /// The nearest place on the ground from which something can be seen, but
    /// not that close to it.
    fn vantage(&self, target: u32, [least, most]: [f32; 2], but: &[Vector]) -> Vector {
        let world = &self.program.vm.host;
        let (own, body) = (self.place(), self.body().unwrap());
        let to = world.bounds(target);
        let to: Vector = std::array::from_fn(|i| (to[0][i] + to[1][i]) * 0.5);
        let solids = world.solids.as_ref().unwrap();
        let spots = (0..3600).filter_map(|i| {
            let (angle, wide) = ((i % 60) as f32 * 0.1047, (i / 60) as f32 * 5. + least);
            if wide > most {
                return None;
            }
            let spot = [to[0] + angle.cos() * wide, to[1] + angle.sin() * wide];
            let (ground, _) = solids.ground(spot)?;
            let eye = [spot[0], spot[1], ground + 1.8];
            // The hand is beside the eye.
            let around = [[0., 0.], [0.5, 0.], [-0.5, 0.], [0., 0.5], [0., -0.5]];
            let sees = around.iter().all(|[x, y]| {
                let down = if x + y == 0. { 0. } else { -0.5 };
                let hit = ray::cast(world, add(eye, [*x, *y, down]), to, body);
                hit.is_none_or(|hit| hit.object == target)
            });
            let spot = [spot[0], spot[1], ground];
            let is_new = but.iter().all(|old| far(*old, spot) > 8.);
            (sees && is_new).then_some(spot)
        });
        spots
            .min_by(|a, b| far(*a, own).total_cmp(&far(*b, own)))
            .expect("somewhere to stand")
    }
    /// Sit down in the vehicle that is there.
    fn board(&mut self) -> bool {
        for _ in 0..(20. / TICK) as u32 {
            let world = &self.program.vm.host;
            if world.base(self.body().unwrap()).unwrap().gear.is_mounted() {
                self.let_go();
                return true;
            }
            let Some(vehicle) = world.all(&["Flier"]).next() else {
                break;
            };
            let (to, at) = (world.place(vehicle).position, self.place());
            self.look([to[0], to[1], at[2] + 1.6]);
            self.hold("w", true);
            self.hold("button1", at[2] < to[2] + 1.);
            self.tick();
        }
        self.let_go();
        false
    }
    /// Fly a vehicle to a place at that height, and get out above it.
    fn fly(&mut self, to: Vector, height: f32, seconds: f32) -> bool {
        let start = self.place();
        let (mut is_out, mut comes_down) = (false, false);
        for _ in 0..(seconds / TICK) as u32 {
            let world = &self.program.vm.host;
            let Some((vehicle, _)) = world.base(self.body().unwrap()).unwrap().gear.mount else {
                return false;
            };
            let base = world.base(vehicle).unwrap();
            let (at, speed, [pitch, bank, yaw]) = (base.position, base.velocity, base.rotation);
            let way = [to[0] - at[0], to[1] - at[1]];
            let away = way[0].hypot(way[1]);
            let now = speed[0].hypot(speed[1]);
            if away < 6. && now < 2. {
                break;
            }
            let turn = std::f32::consts::TAU;
            let left = ((-way[0]).atan2(way[1]) - yaw + turn * 1.5).rem_euclid(turn) - turn * 0.5;
            let is_near = away < 15.;
            // Point down to where it goes, at the end.
            let below = at[2] - to[2] - 3.;
            let world = &self.program.vm.host;
            let sees = ray::cast(world, at, add(to, [0., 0., 8.]), vehicle).is_none();
            comes_down |= away < 300. && sees;
            let dives = if comes_down && below > 0. && !is_near {
                -below.atan2(away)
            } else {
                0.
            };
            // A pad may have a roof, so straight ahead at first.
            is_out |= far(at, start) > 70.;
            let left = if is_out { left } else { 0. };
            let height = if is_out { height } else { start[2] + 2. };
            let leans = if is_near {
                0.
            } else {
                -(left * 1.5).clamp(-0.5, 0.5)
            };
            local::act(
                &mut self.program.vm,
                local::action::YAW,
                (bank - leans).clamp(-0.2, 0.2),
            );
            local::act(
                &mut self.program.vm,
                local::action::PITCH,
                (dives - pitch).clamp(-0.2, 0.2),
            );
            // Up first, then across, and down at the end.
            let is_high = at[2] > height - 10. || dives < 0.;
            let wanted = if left.abs() > 0.6 || !is_high && away > 60. {
                0.
            } else {
                away * 0.4
            };
            self.hold("w", now < wanted - 1.);
            self.hold("s", now > wanted + 2.);
            let floor = if away > 40. && dives == 0. {
                height
            } else {
                to[2] + 1.
            };
            self.hold("button1", at[2] < floor || is_near && speed[2] < -5.);
            self.tick();
        }
        self.let_go();
        self.hold("space", true);
        self.wait(0.1);
        self.let_go();
        self.wait(1.);
        true
    }
    /// A living bot, by its name.
    fn bot(&mut self, name: &str) -> Option<u32> {
        let id = self.program.vm.call_in("AI", "getId", &[name.into()]);
        let id = id.to_string().parse().ok()?;
        let world = &self.program.vm.host;
        let id = world.server.client_by_id(id)?.owned?;
        world
            .base(id)
            .is_some_and(|base| !base.gear.is_dead())
            .then_some(id)
    }
    /// Where to go for a clear shot at a place, if it isn't clear from here.
    fn clear_spot(&self, to: Vector, falls: bool) -> Option<Vector> {
        let world = &self.program.vm.host;
        let (body, at) = (self.body()?, self.place());
        let is_clear = |from: Vector| {
            // Eye and hand.
            let up = if falls { 20. } else { 0. };
            let to = add(to, [0., 0., up]);
            [
                [0., 0., 1.6],
                [0.5, 0., 1.3],
                [-0.5, 0., 1.3],
                [0., 0.5, 1.3],
                [0., -0.5, 1.3],
            ]
            .iter()
            .all(|more| {
                let hit = ray::cast(world, add(from, *more), to, body);
                hit.is_none_or(|hit| hit.part > 0.93)
            })
        };
        let ring = (0..320).map(|i| {
            let (angle, wide) = ((i % 20) as f32 * 0.314, (i / 20) as f32 * 0.7 + 1.5);
            add(at, [angle.cos() * wide, angle.sin() * wide, 0.])
        });
        let is_floor = |spot: &Vector| {
            let [top, low] = [0.5, -0.5].map(|by| add(*spot, [0., 0., by]));
            let way = [add(at, [0., 0., 0.8]), add(*spot, [0., 0., 0.8])];
            ray::cast(world, top, low, body).is_some()
                && ray::cast(world, way[0], way[1], body).is_none()
        };
        if is_clear(at) {
            return None;
        }
        ring.filter(is_floor).find(|spot| is_clear(*spot))
    }
    /// Aim ahead of something that moves, and fire once the weapon points
    /// there.
    fn shoot_at(&mut self, id: u32, arm: Arm) {
        let world = &self.program.vm.host;
        let own = world.base(self.body().unwrap()).unwrap();
        // A laser does more damage with more energy.
        let is_ready = arm.speed < LIGHT || own.energy > 59.;
        let eye = local::eye(world, |_| None).unwrap().eye.position;
        let to = arm.ahead(eye, world.base(id).unwrap());
        // Shots start at the hand. Those of exact weapons go to what the eye
        // sees, which may be far behind the target.
        let away = far(eye, to).max(1.);
        let ahead: Vector = std::array::from_fn(|i| (to[i] - eye[i]) / away);
        let end = add(eye, ahead.map(|n| n * 1200.));
        let seen = ray::cast(world, eye, end, self.body().unwrap());
        let seen = seen.filter(|_| arm.is_exact);
        let part = (1. - away / seen.map_or(1e6, |hit| hit.part * 1200.)).max(0.);
        let left = [-ahead[1], ahead[0], 0.].map(|n| n * HAND[0] * part);
        let is_there = self.look(add(add(to, left), [0., 0., HAND[1] * part]));
        self.hold("button0", is_there && is_ready);
        self.tick();
    }
    /// Shoot at a bot until it is gone, from where it can be seen. True if that
    /// was in time.
    fn shoot_down(&mut self, name: &str, arm: Arm, seconds: f32) -> bool {
        for tick in 0..(seconds / TICK) as u32 {
            let Some(id) = self.bot(name) else {
                self.let_go();
                return true;
            };
            if tick % 60 == 0 {
                let world = &self.program.vm.host;
                let eye = local::eye(world, |_| None).unwrap().eye.position;
                let to = arm.ahead(eye, world.base(id).unwrap());
                if let Some(spot) = self.clear_spot(to, arm.falls) {
                    self.let_go();
                    self.go(spot, 0.6, 4.);
                }
            }
            self.shoot_at(id, arm);
        }
        self.let_go();
        false
    }
    /// The nearest enemy that can be seen and is near.
    fn threat(&self) -> Option<u32> {
        let world = &self.program.vm.host;
        let body = self.body()?;
        let eye = local::eye(world, |_| None)?.eye.position;
        let team = world.base(body)?.team;
        let place = |id: u32| add(world.place(id).position, [0., 0., 1.2]);
        let enemies = world.all(&["Player"]).filter(|id| {
            let base = world.base(*id).unwrap();
            let to = place(*id);
            base.team != team
                && !base.gear.is_dead()
                && far(eye, to) < 110.
                && ray::cast(world, eye, to, body).is_some_and(|hit| hit.object == *id)
        });
        enemies.min_by(|a, b| far(place(*a), eye).total_cmp(&far(place(*b), eye)))
    }
    /// Shoot at enemies while stepping from side to side, until none is left.
    fn fight(&mut self) {
        for tick in 0..(30. / TICK) as u32 {
            let Some(enemy) = self.threat() else {
                break;
            };
            if tick == 0 {
                self.program.vm.eval_text("use(\"Chaingun\");");
            }
            let is_left = tick / 25 % 2 == 0;
            self.hold("a", is_left);
            self.hold("d", !is_left);
            self.shoot_at(enemy, CHAINGUN);
            if !self.is_alive() {
                break;
            }
        }
        self.let_go();
    }
    /// Shoot something that doesn't move, from afar, until that is done. False if
    /// the player dies before.
    fn destroy(
        &mut self,
        target: u32,
        (weapon, arm): (&str, Arm),
        reach: [f32; 2],
        is_done: impl Fn(&Self) -> bool,
    ) -> bool {
        if !self.is_alive() {
            self.come_back();
        }
        let deaths = self.deaths;
        let mut spots = Vec::new();
        while !is_done(self) {
            if spots.len() == 12 || !self.is_alive() {
                return false;
            }
            // Always from somewhere else.
            let spot = self.vantage(target, reach, &spots);
            spots.push(spot);
            self.travel(spot, 2., 300., |game| {
                is_done(game)
                    || game.deaths > deaths
                    || game.is_alive() && far(game.place(), spot) < 2.5
            });
            self.program.vm.eval_text(&format!("use(\"{weapon}\");"));
            for _ in 0..(7. / TICK) as u32 {
                if !self.is_alive() || self.deaths > deaths {
                    return is_done(self);
                }
                if is_done(self) || self.threat().is_some() {
                    break;
                }
                self.shoot_at(target, arm);
            }
            self.let_go();
        }
        true
    }
    fn is_alive(&self) -> bool {
        let world = &self.program.vm.host;
        let base = self.body().and_then(|body| world.base(body));
        base.is_some_and(|base| !base.gear.is_dead())
    }
}
impl Drop for Trainee {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.user);
    }
}
#[test]
#[ignore = "requires the first game"]
fn training_1_ends() {
    let mut game = Trainee::begin("1_Welcome");
    game.wait(286.);
    let switch = [-16.86, -28.15, 156.];
    let steps = [
        [-58.6, -139.4, 105.2],
        [-86.4, -104.9, 117.4],
        [-83.7, -66.9, 132.5],
        [-61.1, -38.3, 145.7],
        switch,
    ];
    for to in steps {
        let there = game.go(to, 4., 60.);
        game.wait(8.);
        assert!(there, "stands at {:?} instead of {to:?}", game.place());
    }
    game.go(switch, 1.5, 20.);
    for _ in 0..60 {
        game.look([switch[0], switch[1], switch[2] + 1.6]);
        game.hold("w", true);
        game.tick();
    }
    game.let_go();
    game.finish();
}

#[test]
#[ignore = "requires the first game"]
fn training_2_ends() {
    let mut game = Trainee::begin("2_Weapons");
    let bots = [
        ("Nailz", 41., 200., false),
        ("SymLink", 46., 55., false),
        ("Cornboy!", 36., 65., false),
        ("Slacker", 36., 425., false),
        ("GotM*lk?", 46., LIGHT, false),
        ("Skeet", 41., 40., true),
    ];
    for (i, (name, pause, speed, falls)) in bots.into_iter().enumerate() {
        let arm = Arm {
            speed,
            falls,
            is_exact: !matches!(i, 3 | 5),
        };
        game.wait(pause);
        let is_there = game.bot(name).is_some();
        wait(&mut game.program, 0.1);
        shoot(&mut game.program, &format!("train-2-{i}"));
        let is_gone = game.shoot_down(name, arm, 60.);
        assert!(is_there && is_gone, "{name} has to fall");
    }
    game.finish();
}

#[test]
#[ignore = "requires the first game"]
fn training_3_ends() {
    let mut game = Trainee::begin("3_Vehicle");
    let legs = [
        ("ScoutVehicle", [-30.8, 41.3, 114.1], [-522.5, 784., 135.8]),
        (
            "LAPCVehicle",
            [-521.9, 776., 135.2],
            [-1487.5, 1187., 115.4],
        ),
        (
            "HAPCVehicle",
            [-1487.3, 1195., 115.6],
            [-1359., 491., 115.5],
        ),
    ];
    game.wait(16.);
    for (i, (vehicle, station, to)) in legs.into_iter().enumerate() {
        game.enter(station);
        shoot(&mut game.program, &format!("train-3-{i}"));
        game.buy(vehicle);

        game.close();
        game.wait(3.5);
        if i == 2 {
            // The station is between here and the pad.
            for spot in [[-1481., 1199., 115.4], [-1481., 1187., 115.4]] {
                game.go(spot, 1.5, 10.);
            }
        }
        assert!(game.board(), "sits in the {vehicle}");
        shoot(&mut game.program, &format!("train-3b-{i}"));
        let is_there = game.fly(to, [270., 235., 235.][i], 240.);
        assert!(is_there, "the {vehicle} arrives");
        if i == 2 {
            game.go(to, 6., 30.);
        }
        if let Some(beside) = [[-528., 772., 135.8], [-1481., 1199., 115.4]].get(i) {
            game.go(*beside, 1.5, 20.);
            let front = [legs[i + 1].1[0], beside[1], beside[2]];
            game.go(front, 0.8, 10.);
        }
        shoot(&mut game.program, &format!("train-3c-{i}"));
    }
    game.finish();
}

#[test]
#[ignore = "requires the first game"]
fn training_4_ends() {
    let mut game = Trainee::begin("4_Commander_TargetLaser");
    game.wait(51.);
    game.enter([-121.7, 60., 66.2]);
    game.buy("TargetingLaser");
    shoot(&mut game.program, "train-4-0");
    game.close();
    let guards = [2050, 2051];
    let place = |game: &mut Trainee, [x, y]: [f32; 2]| {
        hold(&mut game.program, "c", 0.2);
        game.wait(0.5);
        game.see("map");
        for (guard, beside) in guards.into_iter().zip([0., 5.]) {
            game.send(guard, [x + beside, y - beside]);
        }
        hold(&mut game.program, "c", 0.2);
        assert_eq!(pages(&game.program), ["playgui"]);
        game.wait(60.);
    };
    place(&mut game, [-229.9, 209.5]);
    let world = &game.program.vm.host;
    let targets = world.all(&["StaticShape", "Sensor", "Turret"]);
    let targets: Vec<_> = targets
        .filter(|id| !world.text(*id, "objective").is_empty())
        .collect();
    // Out through the door.
    game.go([-128., 120., 66.], 2., 30.);
    game.program.vm.eval_text("use(\"Targeting Laser\");");
    for (i, id) in targets.into_iter().enumerate() {
        let to = game.program.vm.host.bounds(id);
        let to: Vector = std::array::from_fn(|i| (to[0][i] + to[1][i]) * 0.5);
        if i == 4 {
            place(&mut game, [-335.3, 205.2]);
        }
        let spot = game.vantage(id, [60., 400.], &[]);
        game.go(spot, 2., 60.);
        for tick in 0..(60. / TICK) as u32 {
            if tick == 200 {
                shoot(&mut game.program, &format!("train-4b-{i}"));
            }
            if game.number("numCompleted") as usize > i {
                break;
            }
            let is_seen = game.look(to);
            game.hold("button0", is_seen);
            game.tick();
        }
        game.let_go();
        assert!(
            game.number("numCompleted") as usize > i,
            "target {i} is hit"
        );
    }
    game.finish();
}
#[test]
#[ignore = "requires the first game"]
fn training_5_ends() {
    let mut game = Trainee::begin("5_CTF");
    game.goes_to_war();
    let [own, other] = [[33.9, -1.9, 131.8], [-379., 140.8, 111.]];
    let has_flag = |game: &Trainee| {
        let home = game.program.vm.global("flagAtHome1");
        home.eq_ignore_ascii_case("false")
    };
    // The way to the flag leads past two turrets. Their shields hold off anything
    // but mortars.
    let world = &game.program.vm.host;
    let turrets: Vec<_> = world.all(&["Turret"]).collect();
    for turret in turrets {
        for _ in 0..TRIES {
            if game.travel([54.5, 28.4, 124.], 3., 60., |game| {
                pages(&game.program) == ["cmdinventorygui"]
            }) {
                game.see("5-buy");
                for item in ["HeavyArmor", "Mortar"] {
                    let list = named(&game.program, "BuyList");
                    if shop::row_of(&game.program.vm.host, list, item).is_some() {
                        game.buy(item);
                    }
                }
                hold(&mut game.program, "i", 0.2);
            }
            let is_done = game.destroy(turret, ("Mortar", MORTAR), [105., 200.], |game| {
                let base = game.program.vm.host.base(turret);
                base.is_none_or(|base| base.damage >= 1.)
            });
            if is_done {
                break;
            }
        }
    }
    for i in 0..3 {
        let is_done = |game: &Trainee| game.number("captures") as i32 > i;
        for _ in 0..TRIES {
            if game.travel(other, 2., 300., has_flag)
                && game.travel(own, 2., 300., |game| is_done(game) || !has_flag(game))
                && is_done(&game)
            {
                break;
            }
        }
        assert!(is_done(&game), "capture {i}");
        game.see(&format!("5-{i}"));
    }
    game.finish();
}
#[test]
#[ignore = "requires the first game"]
fn training_6_ends() {
    let mut game = Trainee::begin("6_Towers");
    game.goes_to_war();
    for (i, to) in [
        [-346.2, 116.7, 116.3],
        [-231.3, -223.9, 51.1],
        [-95.2, 279.1, 128.1],
    ]
    .into_iter()
    .enumerate()
    {
        let is_there = game.travel(to, 2., 400., |game| game.number("numCaps") as usize > i);
        assert!(is_there, "tower {i}");
        game.see(&format!("6-{i}"));
    }
    game.finish();
}
#[test]
#[ignore = "requires the first game"]
fn training_7_ends() {
    let mut game = Trainee::begin("7_Retrieval");
    game.goes_to_war();
    let flags = [
        [252.4, -279.2, 179.6],
        [253.6, -256.6, 180.6],
        [235.3, -287.4, 198.1],
    ];
    let stands = [
        [-124.2, -96.2, 158.75],
        [-127.1, -96.1, 158.75],
        [-125.6, -93.3, 158.75],
    ];
    let has_flag = |game: &Trainee| {
        let world = &game.program.vm.host;
        let flag = game.body().map(|body| world.text(body, "hasFlag"));
        flag.is_some_and(|flag| flag.eq_ignore_ascii_case("true") || flag == "1")
    };
    for (i, (flag, stand)) in flags.into_iter().zip(stands).enumerate() {
        let is_done = |game: &Trainee| game.number("captures") as usize > i;
        for _ in 0..TRIES {
            if game.travel(flag, 2., 300., has_flag)
                && game.travel(stand, 2., 300., |game| is_done(game) || !has_flag(game))
                && is_done(&game)
            {
                break;
            }
        }
        assert!(is_done(&game), "flag {i}");
        game.see(&format!("7-{i}"));
    }
    game.finish();
}
#[test]
#[ignore = "requires the first game"]
fn training_8_ends() {
    let mut game = Trainee::begin("8_Destroy");
    game.goes_to_war();
    for (i, to) in [
        [-13.8, -260., 157.7],
        [17.2, -61.7, 137.8],
        [-172.5, 5.6, 112.9],
    ]
    .into_iter()
    .enumerate()
    {
        let world = &game.program.vm.host;
        let is_it = |id: &u32| far(world.place(*id).position, to) < 1.;
        let target = world.all(&["StaticShape"]).find(is_it).unwrap();
        for _ in 0..TRIES {
            let reach = [12., 45.];
            if game.destroy(target, ("Disc Launcher", DISC), reach, |game| {
                game.number("numCompleted") as usize > i
            }) {
                break;
            }
        }
        assert!(game.number("numCompleted") as usize > i, "target {i}");
        game.see(&format!("8-{i}"));
    }
    game.finish();
}
