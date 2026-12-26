//! Computer players. Scripts decide what they do: tasks weigh themselves and
//! give orders such as "go there" or "fight that one". The orders are carried
//! out here, with the timing and the rules of the original, and end up as the
//! same kind of move that a person's keys make.
mod aim;
mod calls;
mod senses;
mod step;
mod tasks;
mod walk;

use super::{
    input::Move,
    space::{array, v},
    Sim,
};
use crate::{
    collision::V,
    engine::{
        matrix::Vector,
        nav::{straighten, Gates, Graph, Searches},
        vm::{Level, Objects, Vm},
    },
};
use aim::{Fight, Prey};
use senses::{Facts, Sight};
use std::{collections::HashMap, f32::consts::TAU, rc::Rc};
use step::Step;
use tasks::Slicer;
pub(super) use tasks::Task;
use walk::Legs;

const CLIENTS: &str = "ClientGroup";
const GRAVITY: f32 = 20.;
const UP: V = V(0., 0., 1.);
/// Metres up to which the length of a way is worked out exactly.
const NEARBY: f32 = 20.;
const JUMP: usize = 2;
const JET: usize = 3;
/// What nobody sees or walks through.
const SOLID: [&str; 2] = ["Terrain", "Interior"];

pub(super) struct Bot {
    /// From 0 to 1.
    skill: f32,
    tasks: Vec<u32>,
    task: Option<u32>,
    /// When the current task began.
    task_since: u32,
    step: Option<Step>,
    status: Status,
    /// What it knows about the other players.
    sights: Vec<Sight>,
    /// The next one to look for, and how many ticks until then.
    watch: (usize, i32),
    watch_period: u32,
    blind_until: u32,
    /// The player to fight, by client.
    foe: Option<u32>,
    /// The thing to shoot at, repair or point out.
    prey: Option<Prey>,
    /// A client it killed, the corpse, and when.
    victim: Option<(u32, u32, u32)>,
    fight: Fight,
    legs: Legs,
    /// Pressed in this tick.
    keys: [bool; 6],
    look: V,
    look_until: u32,
    /// The turret that it works from a vehicle.
    turret: Option<u32>,
    pilot: Pilot,
    now: Facts,
}
impl Default for Bot {
    fn default() -> Self {
        Self {
            skill: 0.5,
            tasks: Vec::new(),
            task: None,
            task_since: 0,
            step: None,
            status: Status::Finished,
            sights: Vec::new(),
            watch: (0, 0),
            watch_period: 6000,
            blind_until: 0,
            foe: None,
            prey: None,
            victim: None,
            fight: Fight::default(),
            legs: Legs::default(),
            keys: [false; 6],
            look: V::default(),
            look_until: 0,
            turret: None,
            pilot: Pilot::default(),
            now: Facts::default(),
        }
    }
}
/// How the current step is going.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Status {
    InProgress,
    Failed,
    Finished,
}
/// Orders for flying.
struct Pilot {
    goal: V,
    aim: V,
    speed: f32,
    /// How far to tilt up and down, and by how much in one tick.
    tilt: [f32; 3],
}
impl Default for Pilot {
    fn default() -> Self {
        Self {
            goal: V::default(),
            aim: V::default(),
            speed: 1.,
            tilt: [-0.25, 0.1, 0.05],
        }
    }
}

/// What all bots share.
pub(super) struct Minds {
    /// Bots only move while a match runs.
    enabled: bool,
    /// Spread the work of weighing tasks and of choosing targets over time.
    weighing: Slicer,
    fighting: Slicer,
    /// Nothing until it was looked for.
    graph: Option<Option<Rc<Graph>>>,
    searches: Searches,
    /// Places to leap from and to, by cells, once somebody needed them.
    leaps: HashMap<[u32; 2], [V; 2]>,
    gates: Gates,
}
impl Default for Minds {
    fn default() -> Self {
        Self {
            enabled: true,
            weighing: Slicer::default(),
            fighting: Slicer::default(),
            graph: None,
            searches: Searches::default(),
            leaps: HashMap::new(),
            gates: Gates::default(),
        }
    }
}
impl Minds {
    /// Another mission has another terrain.
    pub(super) fn forget_map(&mut self) {
        self.graph = None;
        self.searches = Searches::default();
        self.leaps.clear();
        self.gates = Gates::default();
    }
    fn forget_gates(&mut self) {
        self.searches = Searches::default();
        self.gates = Gates::default();
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    calls::register(vm);
    tasks::register(vm);
}

fn flat(p: V) -> V {
    V(p.0, p.1, 0.)
}
fn unit(p: V) -> V {
    let length = p.length();
    if length < 1e-3 {
        V(0., 1., 0.)
    } else {
        p * (1. / length)
    }
}
/// How much two directions agree on the map, from -1 to 1.
fn agree(a: V, b: V) -> f32 {
    let (a, b) = (flat(a), flat(b));
    let size = a.length() * b.length();
    if size < 1e-6 {
        1.
    } else {
        a.dot(b) / size
    }
}
/// The shorter way round from one heading to another.
fn turn_to(from: f32, to: f32) -> f32 {
    let turn = (to - from).rem_euclid(TAU);
    if turn > TAU / 2. {
        turn - TAU
    } else {
        turn
    }
}

impl Sim {
    fn bot(&mut self, id: u32) -> &mut Bot {
        self.bots.entry(id).or_default()
    }
    /// The living player that a client is, unless it steers something else.
    fn player_of(&self, client: u32) -> Option<u32> {
        let body = self.control(client)?;
        (self.is_a(body, "Player") && self.is_alive(body)).then_some(body)
    }
}

impl Vm<Sim> {
    fn center(&mut self, id: u32) -> V {
        let [low, high] = self.world_box(id);
        (v(low) + v(high)) * 0.5
    }
    /// From 0 up to 1.
    fn chance(&mut self) -> f32 {
        (f64::from(self.next_random()) / 2_147_483_648.) as f32
    }
    fn stray(&mut self, most: f32) -> f32 {
        (self.chance() * 2. - 1.) * most
    }
    /// Whether nothing of this kind is between two places.
    fn is_clear(&mut self, from: V, to: V, kinds: &[&str], exempt: &[u32]) -> bool {
        let mask = self.types(kinds);
        self.cast(array(from), array(to), mask, exempt).is_none()
    }

    /// Let every bot think, and give what it steers the resulting move.
    pub(super) fn tick_bots(&mut self, moves: &mut HashMap<u32, Move>) {
        let Some(group) = self.host.find(CLIENTS) else {
            return;
        };
        for client in self.host.objects[&group].members.clone() {
            let is_bot = self
                .host
                .get(client)
                .is_some_and(|_| self.host.is_a(client, "AIConnection"));
            if !is_bot || !self.host.minds.enabled {
                continue;
            }
            let Some(body) = self.host.control(client) else {
                continue;
            };
            let input = self.decide(client, body);
            // Its own scripts may have given it something else to steer.
            if self.host.get(client).is_some() && self.host.control(client) == Some(body) {
                moves.insert(body, input);
                self.pass_on(body, moves);
            }
        }
    }
    fn decide(&mut self, id: u32, body: u32) -> Move {
        self.host.bot(id).keys = [false; 6];
        if self.host.is_a(body, "Vehicle") {
            self.run_tasks(id);
            self.notify_client(id, "AIPilotVehicle");
            return self.pilot(id, body);
        }
        if !self.host.is_a(body, "Player") || !self.host.is_alive(body) {
            return Move::default();
        }
        self.run_tasks(id);
        // A task can kill its own player.
        if self.host.get(id).is_none() || self.host.player_of(id) != Some(body) {
            return Move::default();
        }
        self.gather(id, body);
        self.run_step(id, body);
        if self.host.bot(id).turret.is_none() {
            self.watch_clients(id, body);
            self.engage(id, body);
        }
        if self.host.get(id).is_none() || self.host.get(body).is_none() {
            return Move::default();
        }
        if self.host.mount(body).is_some() {
            self.sit(id, body);
        } else {
            self.walk(id, body);
        }
        self.make_move(id, body)
    }
    fn notify_client(&mut self, id: u32, function: &str) {
        self.call(function, &[id.to_string().into()]);
    }

    /// A passenger looks ahead.
    fn sit(&mut self, id: u32, body: u32) {
        self.host.bot(id).legs.halt();
        if let Some((mount, _)) = self.host.mount(body) {
            let ahead = v(super::space::forward(self.host.transform(mount).rotation));
            let eye = self.host.bot(id).now.eye;
            let spot = eye + unit(flat(ahead)) * 30.;
            self.glance(id, spot, 1000);
        }
        self.notify_client(id, "AIProcessVehicle");
    }
    /// Look somewhere, unless there is something to fight.
    fn glance(&mut self, id: u32, spot: V, time: u32) -> bool {
        let until = self.host.time + time;
        let bot = self.host.bot(id);
        if bot.foe.is_some() || bot.prey.is_some() {
            return false;
        }
        bot.look = spot;
        bot.look_until = bot.look_until.max(until);
        true
    }

    /// Turn towards what it looks at, and run towards where it goes.
    fn make_move(&mut self, id: u32, body: u32) -> Move {
        let shape = self.host.shape(body);
        let (yaw, pitch) = (shape.yaw, shape.pitch);
        let bot = self.host.bot(id);
        let sight = bot.look - bot.now.eye;
        let ahead = sight.0.hypot(sight.1);
        let mut input = Move {
            triggers: bot.keys,
            ..Move::default()
        };
        if ahead > 0.01 {
            input.yaw = turn_to(yaw, sight.0.atan2(sight.1));
            input.pitch = -sight.2.atan2(ahead) - pitch;
        }
        let way = flat(bot.legs.toward - bot.now.feet);
        if bot.legs.speed > 0. && way.length() > 0.01 {
            let heading = yaw + input.yaw;
            let (right, forward) = (
                V(heading.cos(), -heading.sin(), 0.),
                V(heading.sin(), heading.cos(), 0.),
            );
            let (x, y) = (way.dot(right), way.dot(forward));
            // The longer of the two axes is pushed all the way.
            let scale = bot.legs.speed / x.abs().max(y.abs());
            input.axes = [x * scale, y * scale, 0.];
        }
        input
    }

    /// Steer a vehicle to where the scripts want it.
    fn pilot(&mut self, id: u32, body: u32) -> Move {
        let place = self.host.transform(body);
        let ahead = v(super::space::forward(place.rotation));
        let at = v(place.position);
        let velocity = self.host.shape(body).body.velocity;
        let steering = self.host.steering(body);
        let bot = self.host.bot(id);
        let mut input = Move {
            triggers: bot.keys,
            ..Move::default()
        };
        let way = bot.pilot.goal - at;
        let far = flat(way).length();
        if bot.pilot.goal == V::default() {
            return input;
        }
        let aim = if bot.pilot.aim == V::default() {
            way
        } else {
            bot.pilot.aim - at
        };
        let turn = turn_to(ahead.0.atan2(ahead.1), aim.0.atan2(aim.1));
        // Lean less the nearer it is to the right direction.
        input.yaw = (turn * 0.5).clamp(-0.6, 0.6) - steering[0];
        let [up, down, step] = bot.pilot.tilt;
        let tilt = ahead.2.atan2(ahead.0.hypot(ahead.1));
        let wanted = way.2.atan2(far.max(1.)).clamp(-down, -up);
        input.pitch = (tilt - wanted).clamp(-step.abs(), step.abs()) * 4. - steering[1];
        let speed = velocity.dot(unit(way)).max(0.);
        // Slow down in time to stop there.
        let cruise = 60. * bot.pilot.speed;
        let push = ((cruise.min(far * 0.5) - speed) * 0.1).clamp(-1., 1.);
        input.axes[1] = if agree(ahead, way) > 0.3 { push } else { 0. };
        input.triggers[JET] = way.2 > 5. && velocity.2 < 4.;
        input
    }

    /// The ways through this mission, if it has any.
    fn graph(&mut self) -> Option<Rc<Graph>> {
        if let Some(graph) = &self.host.minds.graph {
            return graph.clone();
        }
        let graph = self.read_graph().map(Rc::new);
        self.host.minds.graph = Some(graph.clone());
        graph
    }
    fn read_graph(&mut self) -> Option<Graph> {
        let terrain = self.host.terrain()?;
        let mission = self.host.find("NavGraph");
        let named = mission.map(|id| self.host.text(id, "GraphFile"));
        let ground = self.host.text(terrain, "terrainFile");
        let names = [named.unwrap_or_default(), ground];
        let mut paths = names.iter().map(|name| {
            let stem = name.trim_end_matches(".nav").trim_end_matches(".ter");
            format!("terrains/{stem}.nav")
        });
        let (path, bytes) =
            paths.find_map(|path| Some((path.clone(), self.files.read(&path).ok()?)))?;
        let spacing = self.host.number(terrain, "squareSize");
        let graph = Graph::read(&bytes, spacing, &self.terrain_heights(terrain));
        if let Err(why) = &graph {
            self.print(Level::Warning, format!("Cannot use {path}: {why}."));
        }
        graph.ok()
    }
    /// Gates that are closed for a player's team.
    fn closed_gates(&self, player: Option<u32>) -> Vec<u32> {
        let open = player.map_or(vec![], |id| self.host.permeable(id));
        let gates = self.host.minds.gates.ids();
        gates
            .filter(|id| self.host.is_closed(*id) && !open.contains(id))
            .collect()
    }
    /// How far it is to walk. Without a graph this is the straight line, and
    /// climbing counts more.
    fn path_distance(&mut self, player: Option<u32>, from: V, to: V) -> f32 {
        let Some(graph) = self.graph() else {
            let way = to - from;
            return (way.0 * way.0 + way.1 * way.1 + 9. * way.2 * way.2).sqrt();
        };
        let closed = self.closed_gates(player);
        let minds = &mut self.host.minds;
        let ends = [from, to];
        let far = minds.searches.distance(&graph, &minds.gates, &closed, ends);
        let Some(far) = far else {
            return -1.;
        };
        if far > NEARBY {
            return far;
        }
        // The search doesn't cut corners, which matters for short ways.
        let route = minds
            .searches
            .route(&graph, &minds.gates, &closed, ends)
            .unwrap_or_default();
        let links: Vec<_> = route.into_iter().map(|(_, link)| link).collect();
        let mut at = from;
        let steps = straighten(from, to, &links, true).into_iter().map(|way| {
            let step = (way.point - at).length();
            at = way.point;
            step
        });
        steps.sum::<f32>().min(far)
    }
}

fn text(p: V) -> Rc<str> {
    let [x, y, z]: Vector = array(p);
    format!("{x:.6} {y:.6} {z:.6}").into()
}
