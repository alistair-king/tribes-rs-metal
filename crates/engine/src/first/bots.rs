//! The players that the computer moves: their orders, whom they fight and how
//! well. Follows the original program, see `docs/original-executable.md`.
use super::{
    client,
    functions::{id_text, number, text_of, FAILED},
    player::Move,
    ray,
    sensors::{self, angles, distance, middle},
    shots, weapons,
    world::{self, World},
};
use crate::{
    matrix::{self, Vector},
    vfs,
    vm::{number::to_int, Level, Native, Value, Vm},
};
use std::{
    f32::consts::{PI, TAU},
    rc::Rc,
};

/// Ticks in a second, as scripts give the time between calls.
const TICKS: f32 = 32.;
/// Orders with these bits come from the bot itself.
const OWN_ORDER: i32 = 0x5d65_8000;
const OWN_BITS: i32 = 0x7fff_8000;
/// Orders without a number get the next one that is a multiple of this.
const NUMBERS: i32 = 100;
/// Metres across the ground at which a place is reached.
const REACHED: f32 = 1.2;
/// Those who only walk stop this close.
const CLOSE: f32 = 1.;
/// How a bot stays beside whom it follows.
const BESIDE: Vector = [3., 3., 0.];
/// Ticks between two looks at one of the enemies.
const LOOK_AGAIN: u32 = 5;
/// Radians in a tick for looking up and down, as least and usual, and from
/// which angle on.
const PITCH: [f32; 3] = [0.03, 0.084, 0.168];
/// How exactly a bot has to aim before it fires, at players and at paint.
const AIMED: f32 = 0.08;
const AIMED_WELL: f32 = 0.001;
/// Bots don't miss up to the first distance, and beyond the second they miss
/// as their skill says.
const SURE: [f32; 2] = [1.7, 22.];
/// Whoever attacks stays this far away.
const KEEP_AWAY: f32 = 17.;
/// Ticks for which a bot holds the button.
const HOLD: i32 = 24;

#[derive(Default)]
pub(super) struct Bot {
    name: Rc<str>,
    client: u32,
    body: u32,
    skill: Skill,
    orders: Vec<Order>,
    /// The number of the order that says where to go, and whether the last
    /// one was the end.
    current: i32,
    is_done: bool,
    is_going_back: bool,
    /// Looks for enemies itself.
    is_automatic: bool,
    /// The only one to attack, by the client.
    attack: Option<u32>,
    /// The place of the order for whom to fight in this tick.
    target: Option<usize>,
    /// The client at whom it aimed in the last tick.
    aims_at: Option<u32>,
    last_look: Option<u32>,
    doing: Doing,
    /// Ticks since the last decision, and since the last look.
    waited: i32,
    looked: u32,
    trigger: Trigger,
    /// Grows with each tick, for the circle around the target.
    circle: u8,
    /// Ticks between two calls of the scripts, and since the last one.
    period: [i32; 2],
    has_died: bool,
    calls: [Option<Rc<str>>; 3],
}
#[derive(Clone, Copy, Default)]
enum Doing {
    #[default]
    Nothing,
    Walking,
    Attacking,
    Fighting,
}
/// What scripts set with `AI::setVar`.
struct Skill {
    /// From 0 to 100.
    iq: f32,
    path: i32,
    /// If this isn't negative, bots notice others up to there.
    spot: f32,
    beside: Vector,
    /// 0 is to go to the target, 1 to go on along the way.
    mode: i32,
    windup: i32,
    /// How much of the time the button is down.
    fires: f32,
    /// Up to where a clever and a dumb one hit at all, and how well the clever
    /// one still does so there.
    ranges: [f32; 2],
    far: f32,
}
impl Default for Skill {
    fn default() -> Self {
        Self {
            iq: 0.,
            path: 0,
            spot: -1.,
            beside: BESIDE,
            mode: 0,
            windup: 6,
            fires: 0.17,
            ranges: [145., 55.],
            far: 0.2,
        }
    }
}
impl Skill {
    fn part(&self) -> f32 {
        (self.iq * 0.01).clamp(0., 1.)
    }
    /// Between what a dumb and a clever one does.
    fn between(&self, dumb: f32, clever: f32) -> f32 {
        dumb + (clever - dumb) * self.part()
    }
    fn sight(&self) -> f32 {
        if self.spot < 0. {
            self.between(50., 150.)
        } else {
            self.spot
        }
    }
    fn is_hit(&self, far: f32, dice: f32) -> bool {
        let range = self.between(self.ranges[1], self.ranges[0]);
        let part = (far / range.max(f32::MIN_POSITIVE)).clamp(0., 1.);
        dice < self.part() * (1. + (self.far - 1.) * part)
    }
    /// How fast to walk to something that is this far away.
    fn pace(&self, far: f32) -> f32 {
        let pace = self.between(0.4, 1.);
        if far >= 1.7 {
            return pace;
        }
        if far <= 0.2 {
            return 0.;
        }
        let least = (pace / 3.).min(0.25);
        least + (pace - least) * (far - 0.2) / 1.5
    }
    fn set(&mut self, name: &str, value: &str) {
        let whole = to_int(value) as i32;
        let value = (number(value), matrix::numbers(value));
        match &*name.to_ascii_lowercase() {
            "iq" => self.iq = value.0,
            "pathtype" => self.path = whole,
            "spotdist" => self.spot = value.0,
            "seekoff" => self.beside = value.1,
            "attackmode" => self.mode = whole,
            "triggerwindup" => self.windup = whole,
            "triggerpct" => self.fires = value.0,
            "smartguyweaponrange" => self.ranges[0] = value.0,
            "dumbguyweaponrange" => self.ranges[1] = value.0,
            "smartguyminaccuracy" => self.far = value.0,
            _ => (),
        }
    }
}
#[derive(Default)]
struct Trigger {
    held: i32,
    left: i32,
}
impl Trigger {
    fn pass(&mut self, windup: i32) {
        if self.left > 0 {
            self.held = (self.held + 1).min(windup);
            self.left -= 1;
        } else {
            self.held = 0;
        }
    }
    fn pull(&mut self, skill: &Skill, dice: f32) -> bool {
        self.left = HOLD;
        self.held < skill.windup || dice < skill.fires
    }
}

struct Order {
    number: i32,
    what: What,
    /// It is near enough to look for.
    is_near: bool,
    /// What the scripts were told.
    is_visible: bool,
    was_visible: bool,
    is_over: bool,
    calls: [Option<Rc<str>>; 4],
}
#[derive(Clone, Copy)]
enum What {
    /// Places to go to, or a client to stay with.
    Go(Vector),
    Follow(u32),
    /// Clients to fight, or whose target laser to shoot at, or just a place.
    Fight(u32),
    Painted(u32),
    Shoot(Vector),
}
impl What {
    fn is_way(self) -> bool {
        matches!(self, Self::Go(_) | Self::Follow(_))
    }
    /// The client that it is about, for orders to shoot.
    fn about(self) -> Option<u32> {
        match self {
            Self::Go(_) | Self::Follow(_) => None,
            Self::Fight(client) | Self::Painted(client) => Some(client),
            Self::Shoot(_) => Some(0),
        }
    }
    /// As scripts choose kinds of orders.
    fn bit(self) -> i64 {
        match self {
            Self::Go(_) => 1,
            Self::Follow(_) => 2,
            _ => 4,
        }
    }
}
/// Places in `Order::calls`. Ways only have the first.
const ACQUIRED: usize = 0;
const DIED: usize = 1;
const LOST: usize = 2;
const REGAINED: usize = 3;

/// A function of the scripts, and what it gets.
type Call = (Rc<str>, Vec<Rc<str>>);

type Row = (&'static str, usize, usize, Native<World>);

pub(super) const TABLE: &[Row] = &[
    ("spawn", 3, 6, |vm, a| text_of(spawn(vm, a).is_some())),
    ("getId", 1, 1, |vm, a| {
        let bot = named(&vm.host, &a[0]);
        bot.map_or("False".into(), |bot| bot.client.into())
    }),
    ("getTarget", 1, 1, |vm, a| {
        let Some(bot) = named(&vm.host, &a[0]) else {
            return "False".into();
        };
        bot.aims_at.map_or(FAILED.into(), Value::from)
    }),
    ("getObject", 1, 1, |vm, a| {
        let bot = named(&vm.host, &a[0]);
        bot.map_or(FAILED.into(), |bot| bot.body.into())
    }),
    ("getCount", 0, 0, |vm, _| vm.host.bots.len().into()),
    ("actionResult", 1, 1, |_, _| "Done".into()),
    ("setVar", 3, 3, |vm, a| {
        each(vm, &a[0], |bot| bot.skill.set(&a[1], &a[2]))
    }),
    ("setAutomaticTargets", 1, 1, |vm, a| {
        each(vm, &a[0], |bot| bot.is_automatic = true)
    }),
    ("setScriptedTargets", 1, 1, |vm, a| {
        each(vm, &a[0], |bot| {
            bot.is_automatic = false;
            bot.orders
                .retain(|order| order.number & OWN_BITS != OWN_ORDER);
        })
    }),
    ("attack", 2, 2, |vm, a| {
        let client = to_int(&a[1]);
        each(vm, &a[0], |bot| {
            bot.attack = Some(client).filter(|client| *client != 0);
        })
    }),
    ("directiveWaypoint", 2, 3, |vm, a| {
        order(vm, a, What::Go(matrix::numbers(&a[1])))
    }),
    ("directiveFollow", 2, 4, |vm, a| {
        let args = [&a[..2], a.get(3..).unwrap_or_default()].concat();
        order(vm, &args, What::Follow(to_int(&a[1])))
    }),
    ("directiveTarget", 2, 3, |vm, a| {
        order(vm, a, What::Fight(to_int(&a[1])))
    }),
    ("directiveTargetLaser", 2, 4, |vm, a| {
        order(vm, a, What::Painted(to_int(&a[1])))
    }),
    ("directiveTargetPoint", 2, 3, |vm, a| {
        order(vm, a, What::Shoot(matrix::numbers(&a[1])))
    }),
    ("directiveRemove", 2, 2, |vm, a| {
        each(vm, &a[0], |bot| {
            let is_meant = |order: &Order| is_like(&a[1], &order.number.to_string());
            bot.orders.retain(|order| !is_meant(order));
        })
    }),
    ("directiveCallback1", 2, 4, |vm, a| set_call(vm, a, 0)),
    ("directiveCallback2", 2, 4, |vm, a| set_call(vm, a, 1)),
    ("directiveCallback3", 2, 4, |vm, a| set_call(vm, a, 2)),
    ("directiveCallback4", 2, 4, |vm, a| set_call(vm, a, 3)),
    ("callbackDied", 2, 2, |vm, a| {
        each(vm, &a[0], |bot| bot.calls[KILLED] = name_of(&a[1]))
    }),
    ("callbackPeriodic", 2, 3, |vm, a| {
        let ticks = (number(&a[1]) * TICKS) as i32;
        each(vm, &a[0], |bot| {
            bot.period = [ticks; 2];
            if let Some(name) = a.get(2) {
                bot.calls[PERIODIC] = name_of(name);
            }
        })
    }),
    ("callWithId", 2, usize::MAX, |vm, a| {
        for client in matching(&vm.host, &a[0]) {
            let mut args = vec![id_text(client)];
            args.extend_from_slice(&a[2..]);
            run(vm, &a[1], &args);
        }
        "True".into()
    }),
    ("delete", 1, 1, |vm, a| {
        for client in matching(&vm.host, &a[0]) {
            if let Some(body) = bot(&mut vm.host, client).map(|bot| bot.body) {
                world::delete(vm, body);
            }
        }
        "True".into()
    }),
];
/// Places in `Bot::calls`.
const KILLED: usize = 0;
const PERIODIC: usize = 2;

fn run(vm: &mut Vm<World>, function: &str, args: &[Rc<str>]) {
    let (class, name) = function.rsplit_once("::").unwrap_or(("", function));
    vm.call_in(class, name, args);
}
fn name_of(function: &Rc<str>) -> Option<Rc<str>> {
    Some(function.clone()).filter(|name| !name.is_empty())
}
fn named<'a>(world: &'a World, name: &str) -> Option<&'a Bot> {
    let mut bots = world.bots.iter();
    bots.find(|bot| bot.name.eq_ignore_ascii_case(name))
}
fn bot(world: &mut World, client: u32) -> Option<&mut Bot> {
    world.bots.iter_mut().find(|bot| bot.client == client)
}
/// Whether a name fits a pattern with `*` and `?`, whatever the case.
fn is_like(pattern: &str, name: &str) -> bool {
    vfs::matches(&pattern.to_ascii_lowercase(), &name.to_ascii_lowercase())
}
/// The clients of all bots that a name with `*` means. What others see as the
/// name counts too.
fn matching(world: &World, pattern: &str) -> Vec<u32> {
    let is_meant = |bot: &&Bot| {
        let client = world.server.client_by_id(bot.client);
        let shown = client.map_or("", |client| &client.person.name);
        is_like(pattern, &bot.name) || is_like(pattern, shown)
    };
    let bots = world.bots.iter().filter(is_meant);
    bots.map(|bot| bot.client).collect()
}
fn each(vm: &mut Vm<World>, pattern: &str, change: impl Fn(&mut Bot)) -> Value {
    for client in matching(&vm.host, pattern) {
        if let Some(bot) = bot(&mut vm.host, client) {
            change(bot);
        }
    }
    "True".into()
}
/// What the scripts call the bot of a client.
pub(super) fn name(world: &World, client: u32) -> Option<Rc<str>> {
    let mut bots = world.bots.iter();
    Some(bots.find(|bot| bot.client == client)?.name.clone())
}
/// Whether the computer moves this player.
pub(super) fn is_bot(world: &World, body: u32) -> bool {
    world.bots.iter().any(|bot| bot.body == body)
}
/// A bot goes with its body.
pub(super) fn forget(world: &mut World, body: u32) {
    if let Some(place) = world.bots.iter().position(|bot| bot.body == body) {
        let bot = world.bots.swap_remove(place);
        let clients = &mut world.server.clients;
        clients.retain(|client| client.id != bot.client);
    }
}

fn spawn(vm: &mut Vm<World>, a: &[Rc<str>]) -> Option<u32> {
    if named(&vm.host, &a[0]).is_some() {
        let text = format!("An AI named {} already exists!", a[0]);
        vm.print(Level::Warning, text);
        return None;
    }
    let turned = a.get(3).cloned().unwrap_or_else(|| "0 0 0".into());
    let body = client::spawn(vm, &[a[1].clone(), a[2].clone(), turned])?;
    let voice = a.get(5).cloned().unwrap_or_else(|| "male1".into());
    let is_male = voice.get(..4) == Some("male");
    let person = client::Person {
        name: a.get(4).unwrap_or(&a[0]).clone(),
        is_female: !is_male,
        voice,
    };
    let client = client::add_bot(&mut vm.host, person, body);
    vm.host.bots.push(Bot {
        name: a[0].clone(),
        client,
        body,
        calls: [
            Some("AI::onDroneKilled".into()),
            None,
            Some("AI::onPeriodic".into()),
        ],
        ..Bot::default()
    });
    Some(body)
}
/// Give an order. One with the same number is replaced.
fn order(vm: &mut Vm<World>, a: &[Rc<str>], what: What) -> Value {
    let wanted = a.get(2).map_or(0, |order| to_int(order) as i32);
    each(vm, &a[0], |bot| {
        if what.about() != Some(bot.client) {
            bot.order(wanted, what);
        }
    })
}
fn set_call(vm: &mut Vm<World>, a: &[Rc<str>], which: usize) -> Value {
    let pattern = a.get(2).map_or("", |pattern| pattern);
    let kinds = a.get(3).map_or(0xffff, |kinds| i64::from(to_int(kinds)));
    each(vm, &a[0], |bot| {
        for order in &mut bot.orders {
            let is_meant = pattern.is_empty() || is_like(pattern, &order.number.to_string());
            if is_meant && order.what.bit() & kinds != 0 {
                order.calls[which] = name_of(&a[1]);
            }
        }
    })
}

/// All bots think and move on.
pub(super) fn tick(vm: &mut Vm<World>, turn: &mut usize, gravity: f32) {
    let bots: Vec<_> = vm.host.bots.iter().map(|bot| bot.client).collect();
    if bots.is_empty() {
        return;
    }
    // Only one of them looks for new enemies at a time.
    *turn = (*turn + 1) % bots.len();
    find_enemies(&mut vm.host, bots[*turn]);
    for client in bots {
        let mut dice = || vm.next_random() as f32 / i32::MAX as f32;
        let dice: [f32; 5] = std::array::from_fn(|_| dice());
        let Some(place) = vm.host.bots.iter().position(|bot| bot.client == client) else {
            continue;
        };
        let mut bot = std::mem::take(&mut vm.host.bots[place]);
        let body = bot.body;
        let shot = weapons::shot(&vm.host, body);
        let speed = shot.map_or(0., |shot| shots::speed(&vm.host, shot));
        let mut thought = Thought {
            world: &vm.host,
            at: middle(&vm.host, body),
            speed,
            gravity,
            dice,
            wish: Move::default(),
            calls: Vec::new(),
        };
        bot.think(&mut thought);
        let (wish, calls) = (thought.wish, thought.calls);
        vm.host.bots[place] = bot;
        if let Some(base) = vm.host.base_mut(body) {
            base.wish = wish;
        }
        for (function, args) in calls {
            run(vm, &function, &args);
        }
    }
}
/// Keep the orders to fight up to date with who is there.
fn find_enemies(world: &mut World, client: u32) {
    let teams = world.all(&["TeamGroup"]).count();
    let own = world.server.client_by_id(client).map(|own| own.team);
    let others = world
        .server
        .clients
        .iter()
        .filter(|other| other.id != client);
    let is_enemy = |other: &&client::Client| teams <= 1 || Some(other.team) != own;
    let enemies: Vec<_> = others.filter(is_enemy).map(|other| other.id).collect();
    let Some(bot) = bot(world, client).filter(|bot| bot.is_automatic) else {
        return;
    };
    let number = |enemy: u32| enemy as i32 | OWN_ORDER;
    bot.orders.retain(|order| {
        order.number & OWN_BITS != OWN_ORDER || enemies.iter().any(|id| number(*id) == order.number)
    });
    for enemy in enemies {
        let is_known = |order: &Order| order.number == number(enemy);
        if !bot.orders.iter().any(is_known) {
            bot.order(number(enemy), What::Fight(enemy));
        }
    }
}

/// What a bot knows and decides in a tick.
struct Thought<'a> {
    world: &'a World,
    /// The middle of its body.
    at: Vector,
    /// How fast its shots are.
    speed: f32,
    /// What pulls them down.
    gravity: f32,
    dice: [f32; 5],
    wish: Move,
    calls: Vec<Call>,
}
impl Thought<'_> {
    /// The body of a client, alive or not.
    fn body(&self, client: u32) -> Option<u32> {
        self.world.server.client_by_id(client)?.owned
    }
    fn is_alive(&self, body: u32) -> bool {
        let base = self.world.base(body);
        base.is_some_and(|base| !base.gear.is_dead())
    }
    /// The middle of a player, or of the vehicle around.
    fn place(&self, body: u32) -> Vector {
        middle(self.world, carrier(self.world, body))
    }
    fn sees(&self, own: u32, other: u32) -> bool {
        let [from, to] = [own, other].map(|id| ray::view(self.world, id, None)[0]);
        sensors::is_free(self.world, from, to, [own, other])
    }
}
fn carrier(world: &World, body: u32) -> u32 {
    let base = world.base(body);
    let mount = base.and_then(|base| base.gear.mount);
    mount.map_or(body, |(vehicle, _)| vehicle)
}

impl Bot {
    fn order(&mut self, wanted: i32, what: What) {
        let number = if wanted > 0 {
            wanted
        } else {
            // Those of the bot itself don't count.
            let numbers = self.orders.iter().map(|order| order.number);
            let last = numbers.filter(|n| *n < OWN_ORDER / 2).max();
            last.map_or(NUMBERS, |last| (last + NUMBERS * 3 / 2) / NUMBERS * NUMBERS)
        };
        let targets = [
            "onTargetLOSAcquired",
            "onTargetDied",
            "onTargetLOSLost",
            "onTargetLOSRegained",
        ];
        let calls = targets.map(|name| (!what.is_way()).then(|| format!("AI::{name}").into()));
        self.orders.retain(|order| order.number != number);
        let place = self.orders.partition_point(|order| order.number < number);
        let new = Order {
            number,
            what,
            is_near: false,
            is_visible: false,
            was_visible: false,
            is_over: false,
            calls,
        };
        self.orders.insert(place, new);
        if what.is_way() {
            self.is_done = false;
        }
    }

    fn think(&mut self, now: &mut Thought) {
        self.trigger.pass(self.skill.windup);
        self.target = None;
        self.aims_at = None;
        if now.is_alive(self.body) {
            if self.attack.is_none() {
                self.look_around(now);
            }
            let goal = self.goal(now);
            self.act(now, goal);
        }
        self.circle = self.circle.wrapping_add(1);
        if !now.is_alive(self.body) && !std::mem::replace(&mut self.has_died, true) {
            let args = vec![self.name.clone()];
            now.calls
                .extend(self.calls[KILLED].clone().map(|call| (call, args)));
            // So the scripts can make another one with its name.
            self.name = format!("Corpse{} {}", self.body, self.name).into();
        }
        let [period, left] = &mut self.period;
        if *period >= TICKS as i32 {
            *left -= 1;
            if *left <= 0 {
                *left = *period;
                let args = vec![self.name.clone()];
                now.calls
                    .extend(self.calls[PERIODIC].clone().map(|call| (call, args)));
            }
        }
    }
    /// Tell the scripts about an order.
    fn tell(&self, now: &mut Thought, order: usize, which: usize) {
        let order = &self.orders[order];
        if let Some(call) = &order.calls[which] {
            let mut args = vec![self.name.clone()];
            args.extend(order.what.about().map(id_text));
            now.calls.push((call.clone(), args));
        }
    }

    /// See which of the enemies are there, and choose the nearest one.
    fn look_around(&mut self, now: &mut Thought) {
        let targets = (0..self.orders.len()).filter(|i| !self.orders[*i].what.is_way());
        let targets: Vec<_> = targets.collect();
        for &i in &targets {
            let is_near = match self.orders[i].what {
                What::Fight(client) => now.body(client).is_some_and(|body| {
                    now.is_alive(body) && distance(now.at, now.place(body)) < self.skill.sight()
                }),
                _ => true,
            };
            self.orders[i].is_near = is_near;
            if !is_near {
                self.orders[i].is_visible = false;
                self.orders[i].was_visible = false;
            }
        }
        self.looked += 1;
        if self.looked >= LOOK_AGAIN && !targets.is_empty() {
            self.looked = 0;
            self.look(now, &targets);
        }
        let mut nearest = f32::INFINITY;
        for i in targets {
            let What::Fight(client) = self.orders[i].what else {
                self.target = Some(i);
                continue;
            };
            let body = now.body(client).filter(|body| now.is_alive(*body));
            let Some(body) = body else {
                if !std::mem::replace(&mut self.orders[i].is_over, true) {
                    self.tell(now, i, DIED);
                }
                continue;
            };
            let far = distance(now.at, now.place(body));
            if self.orders[i].is_visible && far < nearest {
                nearest = far;
                self.target = Some(i);
            }
        }
    }
    /// Look at the next one that is near.
    fn look(&mut self, now: &mut Thought, targets: &[usize]) {
        let about = |i: usize| self.orders[i].what.about();
        let last = self.last_look;
        let last = targets
            .iter()
            .position(|i| last.is_some() && about(*i) == last);
        let start = last.map_or(0, |last| last + 1);
        let order = (0..targets.len()).map(|i| targets[(start + i) % targets.len()]);
        let mut order = order.filter(|i| self.orders[*i].is_near);
        let Some(i) = order.next() else {
            return;
        };
        self.last_look = about(i);
        let is_visible = match self.orders[i].what {
            What::Fight(client) => now.body(client).is_some_and(|it| now.sees(self.body, it)),
            _ => {
                self.orders[i].is_visible = true;
                return;
            }
        };
        let (was, before) = (self.orders[i].is_visible, self.orders[i].was_visible);
        self.orders[i].is_visible = is_visible;
        self.orders[i].was_visible |= is_visible;
        match (was, is_visible) {
            (false, true) if before => self.tell(now, i, REGAINED),
            (false, true) => self.tell(now, i, ACQUIRED),
            (true, false) => self.tell(now, i, LOST),
            _ => (),
        }
    }

    /// Where to go to, along the orders for that.
    fn goal(&mut self, now: &mut Thought) -> Option<Vector> {
        for _ in 0..self.orders.len() {
            if self.is_done {
                return None;
            }
            let current = self.orders.iter();
            let current = current
                .clone()
                .position(|order| order.what.is_way() && order.number == self.current);
            let Some(i) = current.or_else(|| self.next_way()) else {
                break;
            };
            let to = match self.orders[i].what {
                What::Follow(client) => {
                    let body = now.body(client);
                    return Some(body.map_or(now.at, |body| {
                        matrix::add(now.place(body), self.skill.beside)
                    }));
                }
                What::Go(to) => to,
                _ => break,
            };
            if (to[0] - now.at[0]).hypot(to[1] - now.at[1]) >= REACHED {
                return Some(to);
            }
            self.tell(now, i, ACQUIRED);
            self.next_way();
        }
        self.is_done = true;
        None
    }
    /// Go on with the next place, as `pathType` says: around, once, or there
    /// and back.
    fn next_way(&mut self) -> Option<usize> {
        const AROUND: i32 = 0;
        const BOTH_WAYS: i32 = 2;
        let ways = (0..self.orders.len()).filter(|i| self.orders[*i].what.is_way());
        let ways: Vec<_> = ways.collect();
        let numbers = ways.iter().map(|i| self.orders[*i].number);
        let here = numbers.clone().position(|number| number == self.current);
        let later = numbers.clone().position(|number| number > self.current);
        let last = ways.len().checked_sub(1)?;
        let next = match here {
            Some(_) if last == 0 => None,
            Some(here) if self.skill.path == BOTH_WAYS => {
                if here == last {
                    self.is_going_back = true;
                } else if here == 0 {
                    self.is_going_back = false;
                }
                Some(if self.is_going_back {
                    here - 1
                } else {
                    here + 1
                })
            }
            Some(here) if self.skill.path == AROUND => Some((here + 1) % ways.len()),
            Some(here) => (here < last).then_some(here + 1),
            None if self.skill.path == BOTH_WAYS => {
                self.is_going_back = later.is_none() || self.is_going_back && later != Some(0);
                match later {
                    None => Some(last),
                    Some(later) if self.is_going_back => Some(later - 1),
                    later => later,
                }
            }
            None => later,
        };
        let Some(next) = next else {
            self.is_done = true;
            return None;
        };
        self.current = self.orders[ways[next]].number;
        Some(ways[next])
    }

    /// Whether it is time to decide again. Clever ones do so more often.
    fn is_due(&mut self) -> bool {
        self.waited += 1;
        let is_due = self.waited >= 50 + self.skill.between(0., -47.) as i32;
        if is_due {
            self.waited = 0;
        }
        is_due
    }
    fn act(&mut self, now: &mut Thought, goal: Option<Vector>) {
        match self.doing {
            Doing::Nothing => {
                if self.is_due() {
                    let has_way = self.orders.iter().any(|order| order.what.is_way());
                    self.doing = if !self.is_done && has_way {
                        Doing::Walking
                    } else if self.attack.is_some() {
                        Doing::Attacking
                    } else if self.target.is_some() {
                        Doing::Fighting
                    } else {
                        Doing::Nothing
                    };
                }
            }
            Doing::Walking => {
                if let Some(goal) = goal {
                    self.walk(now, goal);
                }
                if self.attack.is_some() && self.is_due() && self.enemy(now).is_some() {
                    self.doing = Doing::Attacking;
                } else if self.target.is_some() {
                    self.doing = Doing::Fighting;
                } else if goal.is_none() {
                    self.doing = Doing::Nothing;
                }
            }
            Doing::Attacking => match self.enemy(now) {
                Some(body) => {
                    self.aims_at = self.attack;
                    self.fight(now, body, goal);
                }
                None => self.doing = Doing::Nothing,
            },
            Doing::Fighting => {
                let target = self.target.map(|i| self.orders[i].what);
                match target {
                    Some(What::Fight(client)) => {
                        self.aims_at = Some(client);
                        if let Some(body) = now.body(client) {
                            self.fight(now, body, goal);
                        }
                    }
                    Some(What::Painted(client)) => self.shoot_at_paint(now, client, goal),
                    Some(What::Shoot(at)) => {
                        self.aim(now, at, AIMED);
                    }
                    _ => self.doing = Doing::Nothing,
                }
            }
        }
    }
    /// The one that `AI::attack` names, if the bot can see them.
    fn enemy(&self, now: &Thought) -> Option<u32> {
        let body = now.body(self.attack?)?;
        let is_near = distance(now.at, now.place(body)) <= self.skill.sight();
        (now.is_alive(body) && is_near && now.sees(self.body, body)).then_some(body)
    }

    /// How far a place is to the left, and what the bot turns towards it.
    fn turn(&self, now: &mut Thought, to: Vector) -> f32 {
        let to = std::array::from_fn(|i| to[i] - now.at[i]);
        let faces = now
            .world
            .base(self.body)
            .map_or(0., |base| base.rotation[2]);
        let left = (angles(to)[0] - faces + PI).rem_euclid(TAU) - PI;
        // Slower at the end, but not too slow.
        let rate = self.skill.between(0.05, 0.07);
        let turn = (left.abs() * 0.5).clamp(rate * 0.1, rate).min(left.abs());
        now.wish.turn[0] = turn.copysign(left);
        left
    }
    /// Turn towards a place and walk there.
    fn walk(&self, now: &mut Thought, to: Vector) {
        let far = distance(now.at, to);
        if far > CLOSE {
            let left = self.turn(now, to);
            self.go(now, left, far);
        }
    }
    /// Go to a place while looking somewhere else.
    fn sidle(&self, now: &mut Thought, to: Vector) {
        let turn = now.wish.turn[0];
        let left = self.turn(now, to) - turn;
        now.wish.turn[0] = turn;
        self.go(now, left, distance(now.at, to));
    }
    fn go(&self, now: &mut Thought, left: f32, far: f32) {
        let pace = self.skill.pace(far);
        now.wish.way = [-left.sin() * pace, left.cos() * pace];
    }
    /// Point the weapon at a place, and fire once it does so. Returns whether
    /// it does.
    fn aim(&mut self, now: &mut Thought, at: Vector, exact: f32) -> bool {
        if self.turn(now, at).abs() >= exact {
            return false;
        }
        let way = std::array::from_fn(|i| at[i] - now.at[i]);
        let body = now
            .world
            .base(self.body)
            .and_then(|base| base.body.as_ref());
        let up = angles(way)[1] - body.map_or(0., |body| body.pitch());
        let [least, usual, from] = PITCH;
        let turn = (up.abs() / from).min(1.) * usual;
        now.wish.turn[1] = turn.max(least).min(up.abs()).copysign(up);
        let is_aimed = up.abs() < exact;
        if is_aimed {
            now.wish.fire = self.trigger.pull(&self.skill, now.dice[0]);
        }
        is_aimed
    }

    fn fight(&mut self, now: &mut Thought, body: u32, goal: Option<Vector>) {
        let to = now.place(body);
        let mut at = to;
        if now.speed != 0. {
            let velocity = |id| {
                let base = now.world.base(carrier(now.world, id));
                base.map_or([0.; 3], |base| base.velocity)
            };
            let [own, other] = [self.body, body].map(velocity);
            let time = distance(now.at, to) / now.speed;
            at = std::array::from_fn(|i| to[i] + (other[i] - own[i]) * time);
        }
        let miss = self.miss(now, to, now.world.bounds(body));
        self.aim(now, matrix::add(at, miss), AIMED);
        if self.skill.mode == 1 {
            if let Some(goal) = goal {
                self.sidle(now, goal);
            }
        } else if self.skill.mode == 0 {
            let far = distance(now.at, to);
            let flat = (to[0] - now.at[0]).hypot(to[1] - now.at[1]);
            let goal = if flat < KEEP_AWAY {
                let back = KEEP_AWAY / far.max(f32::MIN_POSITIVE);
                std::array::from_fn(|i| to[i] - (to[i] - now.at[i]) * back)
            } else {
                to
            };
            self.sidle(now, goal);
        }
    }
    /// How far beside its target a bot aims. It circles around it.
    fn miss(&mut self, now: &Thought, to: Vector, [low, high]: [Vector; 2]) -> Vector {
        let far = distance(now.at, to);
        let [_, hits, more, angle, jump] = now.dice;
        let mut miss = if self.skill.is_hit(far, hits) {
            1. - self.skill.part()
        } else {
            self.skill.between(2.2, 1.) * (1. + more)
        };
        let angle = f32::from(self.circle) / 256. * TAU + angle * 0.6 - 0.3;
        if jump < 0.001 {
            self.circle = self.circle.wrapping_add(0x70);
        }
        let part = ((far - SURE[0]) / (SURE[1] - SURE[0])).clamp(0., 1.);
        miss *= part * part;
        let up = angle.cos() * miss * (high[2] - low[2]) * 0.5;
        let aside = angle.sin() * miss * (high[0] - low[0]) * 0.5;
        let far = far.max(f32::MIN_POSITIVE);
        let [x, y] = [0, 1].map(|i| (to[i] - now.at[i]) / far);
        [-y * aside, x * aside, up]
    }

    /// Throw something at the place that someone marks with a target laser.
    fn shoot_at_paint(&mut self, now: &mut Thought, client: u32, goal: Option<Vector>) {
        let paint = shots::painted(now.world, client);
        let from = ray::view(now.world, self.body, None)[0];

        let way = paint.and_then(|paint| throw(from, paint, now.speed, now.gravity));
        if let Some(way) = way {
            let at = std::array::from_fn(|i| from[i] + way[i] * 50.);
            self.aim(now, at, AIMED_WELL);
        } else if let Some(goal) = goal.filter(|_| self.skill.mode == 1) {
            self.walk(now, goal);
        }
    }
}

/// The way in which something has to start to come down at a place. Of the two
/// that there are, it takes the higher one.
fn throw(from: Vector, to: Vector, speed: f32, gravity: f32) -> Option<Vector> {
    let way: Vector = std::array::from_fn(|i| to[i] - from[i]);
    let far = way[0].hypot(way[1]);
    let square = speed * speed;
    let root = square * square - gravity * (gravity * far * far + 2. * way[2] * square);
    if speed == 0. || far == 0. || gravity <= 0. || root < 0. {
        return None;
    }
    let up = ((square + root.sqrt()) / (gravity * far)).atan();
    let ahead = up.cos() / far;
    Some([way[0] * ahead, way[1] * ahead, up.sin()])
}
