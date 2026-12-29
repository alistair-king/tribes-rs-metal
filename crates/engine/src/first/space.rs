//! What happens on a mission by itself, tick by tick: players and loose things
//! move and touch others, triggers notice them, and animations end. Follows
//! the original program, see `docs/original-executable.md`.
use super::{
    base, bots,
    collision::{along, dot, Size, Solids},
    command, effects,
    functions::id_text,
    moving,
    player::{Armor, Move, Player, TICK},
    posture::Posture,
    sensors, shots, turrets, vehicles, weapons,
    world::{self, World},
};
use crate::{
    matrix::{self, Transform, Vector},
    model::Model,
    vm::{Level, Vm},
};
use std::{
    collections::{BTreeMap, HashMap},
    f32::consts::{PI, TAU},
    rc::Rc,
};

/// Seconds until the same two objects can touch again.
const TOUCH_AGAIN: f64 = 1.;
/// Seconds after the last contact until something counts as gone.
const TRIGGER_LEAVE: f64 = 0.25;
/// Seconds in which nobody can catch what they threw.
const THROWN: f64 = 1.;
/// Radians in a second.
const TURNING: f32 = 3.;
/// Damage that repairs take away in a second, without this value.
const REPAIR: f32 = 0.1;
/// Of the repair rate, in each tick.
const AUTO_REPAIR: f32 = 0.008;
/// Metres between two looks at what is there: usually, and after a contact.
const STEP: f32 = 0.3;
const SMALL_STEP: f32 = 0.09;
/// How often the way of a loose thing can change in one tick.
const TRIES: usize = 3;
/// A push has to end a little above the surface.
const APART: f32 = 1e-4;
/// Loose things of a data block without these values.
const FRICTION: f32 = 1.;
const ELASTICITY: f32 = 0.2;
/// Animations at the same time.
const SLOTS: usize = 3;
/// The kind of damage from a hard landing, in the scripts.
const LANDING: i32 = 0;

/// What the engine needs to know to move things.
#[derive(Default)]
pub(super) struct Space {
    /// The ground of this mission.
    land: u32,
    pub(super) gravity: Vector,
    /// When two objects touched last.
    touched: HashMap<(u32, u32), f64>,
    /// Who is inside of each trigger.
    inside: BTreeMap<(u32, u32), Visit>,
    /// Whom the sensors looked for last.
    looked: [usize; 2],
    /// The bot that looked for enemies last.
    thought: usize,
}
/// What counts of a shape without drawing it.
#[derive(Default)]
pub(super) struct Look {
    pub bounds: [Vector; 2],
    radius: f32,
    /// The length of the first sequence.
    pub first: f32,
    /// Their lengths, for those that end.
    pub sequences: HashMap<String, Option<f32>>,
    /// Where things can be mounted, by name, also without the number at its
    /// end. No animation counts here.
    pub nodes: HashMap<String, Transform>,
    pub aim: Option<Aim>,
    /// Of players that stand and crouch.
    pub postures: [Option<Posture>; 2],
}
/// How the barrel of a turret goes up and down.
pub(super) struct Aim {
    /// The lowest and the highest angle, in radians.
    pub limits: [f32; 2],
    /// Where its end is at angles from one to the other.
    ends: [Vector; AIMS],
}
const AIMS: usize = 9;
impl Aim {
    fn of(model: &Model) -> Option<Self> {
        let is_named = |name: &str, other: &str| name.eq_ignore_ascii_case(other);
        let sequence = |name| model.sequences.iter().position(|s| is_named(&s.name, name));
        let muzzle = "dummy muzzle";
        let muzzle = model
            .nodes
            .iter()
            .position(|node| is_named(&node.name, muzzle))?;
        let elevate = sequence("elevate")?;
        // It only aims once it is open.
        let mut running: Vec<_> = sequence("power")
            .map(|open| (open, 1.))
            .into_iter()
            .collect();
        running.push((elevate, 0.));
        let last = running.len() - 1;
        let ends: [Transform; AIMS] = std::array::from_fn(|i| {
            running[last].1 = i as f32 / (AIMS - 1) as f32;
            model.pose(&running).nodes[muzzle]
        });
        let up = |at: &Transform| sensors::angles(matrix::apply(at.rotation, [0., 1., 0.]))[1];
        Some(Self {
            limits: [up(&ends[0]), up(&ends[AIMS - 1])],
            ends: ends.map(|at| at.position),
        })
    }
    /// The end of the barrel at an angle.
    pub fn end(&self, angle: f32) -> Vector {
        let [low, high] = self.limits;
        let part = if high > low {
            (angle - low) / (high - low)
        } else {
            0.
        };
        let at = part.clamp(0., 1.) * (AIMS - 1) as f32;
        let i = (at as usize).min(AIMS - 2);
        let [a, b] = [self.ends[i], self.ends[i + 1]];
        std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * (at - i as f32))
    }
}
struct Visit {
    until: f64,
    /// The next time to tell the scripts about it.
    next: f64,
}
/// How a player moves.
pub(super) struct Body {
    pub player: Player,
    armor: Armor,
    /// Without what the player carries.
    mass: f32,
    /// The data block that `armor` comes from.
    data: Option<u32>,
    is_outside: bool,
    look: Rc<Look>,
}
impl Body {
    /// Look somewhere else while sitting.
    pub fn look(&mut self, more: [f32; 2]) {
        self.player.turn(more);
    }
    /// Where the eyes are and where they look, with the feet at a place. `more`
    /// is how much farther up.
    pub fn eye(&self, feet: Transform, more: f32) -> Transform {
        let pitch = self.pitch() + more;
        let tilt = matrix::from_euler([pitch, 0., 0.]);
        let eye = self.posture().map(|posture| posture.eye(pitch));
        Transform {
            position: feet.point(eye.unwrap_or_default()),
            rotation: matrix::multiply(feet.rotation, tilt),
        }
    }
    /// How the back, the head and the hands are held. Not everyone can crouch.
    pub fn posture(&self) -> Option<&Posture> {
        let [stands, crouches] = &self.look.postures;
        let crouches = crouches.as_ref().filter(|_| self.player.is_crouching);
        crouches.or(stands.as_ref())
    }
    /// How far up the player looks.
    pub fn pitch(&self) -> f32 {
        self.player.turned[1]
    }
}

/// Let one tick pass.
pub(super) fn tick(vm: &mut Vm<World>) {
    let mut space = std::mem::take(&mut vm.host.space);
    if let Err(e) = space.refresh(vm) {
        vm.print(Level::Warning, e.to_string());
    }
    moving::tick(vm);
    bots::tick(vm, &mut space.thought, -space.gravity[2]);
    weapons::tick(vm);
    for (id, by) in vehicles::tick(vm) {
        space.touch(vm, id, by);
        space.touch(vm, by, id);
    }
    space.move_players(vm);
    space.move_items(vm);
    command::tick(&mut vm.host);
    sensors::tick(&mut vm.host, &mut space.looked);
    turrets::tick(vm);
    shots::tick(vm, space.gravity);
    effects::tick(&mut vm.host);
    space.triggers(vm);
    space.pass_time(vm);
    vm.host.space = space;
}

/// What another server says about a player who moves by themselves.
pub(super) struct Stance {
    pub position: Vector,
    pub velocity: Vector,
    /// Radians to the left and up.
    pub turned: [f32; 2],
    pub has_contact: bool,
    /// Ticks since the last contact.
    pub air_ticks: u32,
    pub energy: f32,
}
pub(super) fn stand(vm: &mut Vm<World>, id: u32, stance: &Stance) {
    let mut space = std::mem::take(&mut vm.host.space);
    if let Some(mut body) = space.body(vm, id) {
        body.player.turned = stance.turned;
        body.player
            .set_contact(stance.has_contact, stance.air_ticks);
        let base = vm.host.base_mut(id).unwrap();
        base.position = stance.position;
        base.velocity = stance.velocity;
        base.rotation = [0., 0., stance.turned[0]];
        base.energy = stance.energy;
        base.body = Some(body);
    }
    vm.host.space = space;
}
/// Guess what a player does in a tick, until the server says it.
pub(super) fn guess(vm: &mut Vm<World>, id: u32, wish: &Move) {
    let mut space = std::mem::take(&mut vm.host.space);
    let solids = vm.host.solids.clone();
    let body = solids.and_then(|solids| Some((space.body(vm, id)?, solids)));
    if let Some((mut body, solids)) = body {
        space.step(&mut vm.host, id, &mut body, wish, &solids);
        vm.host.base_mut(id).unwrap().body = Some(body);
    }
    vm.host.space = space;
}
/// One tick of what another server decides, without the players.
pub(super) fn mirror(vm: &mut Vm<World>) {
    let mut space = std::mem::take(&mut vm.host.space);
    if let Err(e) = space.refresh(vm) {
        vm.print(Level::Warning, e.to_string());
    }
    moving::tick(vm);
    weapons::tick(vm);
    vehicles::tick(vm);
    for id in vm.host.all(&["Item", "Mine"]).collect::<Vec<_>>() {
        let turns = vm.host.flag(id, "rotates");
        let base = vm.host.base_mut(id).unwrap();
        if turns {
            base.rotation[2] = (base.rotation[2] + TURNING * TICK).rem_euclid(TAU);
        } else if !base.is_resting {
            space.fall(vm, id);
        }
    }
    shots::tick(vm, space.gravity);
    effects::tick(&mut vm.host);
    for id in vm.host.objects_with_base().collect::<Vec<_>>() {
        if let Some(data) = vm.host.data(id) {
            space.animate(vm, id, data);
        }
    }
    vm.host.space = space;
}

impl Space {
    fn refresh(&mut self, vm: &mut Vm<World>) -> std::io::Result<()> {
        let Some(land) = vm.host.all(&["SimTerrain"]).next() else {
            *self = Self::default();
            vm.host.solids = None;
            return Ok(());
        };
        if self.land != land {
            vm.host.looks.clear();
            *self = Self {
                land,
                gravity: vm.host.floats(land, "contGravity"),
                ..Self::default()
            };
            vm.host.solids = Some(Solids::load(vm)?.into());
        } else if vm.host.is_changed {
            let solids = vm.host.solids.take();
            if let Some(mut solids) = solids.and_then(Rc::into_inner) {
                solids.refresh(vm);
                vm.host.solids = Some(solids.into());
            }
        }
        if std::mem::take(&mut vm.host.is_changed) {
            for (id, file) in world::things(vm) {
                if vm.host.base(id).is_some() {
                    let look = look(vm, &file);
                    let base = vm.host.base_mut(id).unwrap();
                    base.bounds = look.bounds;
                    base.radius = look.radius;
                }
            }
        }
        Ok(())
    }
    /// Tell the scripts that something was touched, but not all the time.
    fn touch(&mut self, vm: &mut Vm<World>, id: u32, by: u32) {
        let now = vm.host.server.time;
        let is_there = |id| vm.host.base(id).is_some();
        if !is_there(id) || !is_there(by) {
            return;
        }
        let until = self.touched.entry((id, by)).or_insert(f64::MIN);
        if now > *until {
            *until = now + TOUCH_AGAIN;
            world::callback(vm, id, "onCollision", &[id_text(by)]);
        }
    }

    /// How a player moves, made anew for other armor.
    fn body(&mut self, vm: &mut Vm<World>, id: u32) -> Option<Box<Body>> {
        let base = vm.host.base_mut(id)?;
        if base.gear.is_mounted() {
            return None;
        }
        let data = base.data;
        let old = base.body.take();
        if old.as_ref().is_some_and(|old| old.data == data) {
            return old;
        }
        let position = base.position;
        let armor = Armor::read(&vm.host, data?);
        let look = look_of(vm, data?);
        let mut body = Body {
            player: Player::new(position, &armor),
            mass: armor.mass,
            armor,
            data,
            is_outside: false,
            look,
        };
        if let Some(old) = old {
            body.is_outside = old.is_outside;
            body.player.turned = old.player.turned;
        }
        Some(Box::new(body))
    }

    /// Let a player move for one tick.
    fn step(&self, world: &mut World, id: u32, body: &mut Body, wish: &Move, solids: &Solids) {
        let recharge = world.number(id, world::RECHARGE);
        let time = world.server.time;
        let base = world.base_mut(id).unwrap();
        body.armor.mass = body.mass + base.gear.load;
        let player = &mut body.player;
        player.position = base.position;
        player.velocity = base.velocity;
        player.turned[0] = base.rotation[2];
        player.energy = base.energy;
        player.recharge = recharge;
        player.tick(wish, &body.armor, solids, self.gravity);
        base.position = player.position;
        base.velocity = player.velocity;
        base.rotation = [0., 0., player.turned[0]];
        base.energy = player.energy;
        if player.is_jetting {
            base.gear.jetted = time;
        }
    }
    fn move_players(&mut self, vm: &mut Vm<World>) {
        let Some(solids) = vm.host.solids.clone() else {
            return;
        };
        let mut touched = Vec::new();
        let mut hurt = Vec::new();
        let players: Vec<_> = vm.host.all(&["Player"]).collect();
        for id in &players {
            let Some(mut body) = self.body(vm, *id) else {
                continue;
            };
            let base = vm.host.base(*id).unwrap();
            let wish = if base.control == 0 || base.gear.is_dead() {
                Move::default()
            } else {
                base.wish
            };
            if !base.waits || base.control == 0 {
                self.step(&mut vm.host, *id, &mut body, &wish, &solids);
            }
            let player = &body.player;
            if player.damage > 0. {
                hurt.push((*id, player.damage));
            }
            touched.extend(player.touched.iter().map(|thing| (*thing, *id)));
            vm.host.base_mut(*id).unwrap().body = Some(body);
        }
        for (id, damage) in hurt {
            let Some(base) = vm.host.base(id) else {
                continue;
            };
            let (place, owner) = (base.position, base.owner);
            base::hurt(
                vm,
                id,
                LANDING,
                damage,
                place,
                [[0., 0., 1.], [0.; 3]],
                owner,
            );
        }
        for (thing, player) in touched {
            self.touch(vm, thing, player);
            self.touch(vm, player, thing);
        }
        for (i, a) in players.iter().enumerate() {
            for b in &players[i + 1..] {
                if meet(vm.host.bounds(*a), vm.host.bounds(*b)) {
                    self.touch(vm, *a, *b);
                    self.touch(vm, *b, *a);
                }
            }
        }
        for id in players {
            check_area(vm, id);
        }
    }

    fn move_items(&mut self, vm: &mut Vm<World>) {
        let now = vm.host.server.time;
        let items: Vec<_> = vm.host.all(&["Item", "Mine"]).collect();
        for id in items {
            if vm.host.flag(id, "hidden") {
                continue;
            }
            let turns = vm.host.flag(id, "rotates");
            let Some(base) = vm.host.base_mut(id) else {
                continue;
            };
            base.thrown.take_if(|(_, time)| *time + THROWN < now);
            let thrower = base.thrown.map(|(thrower, _)| thrower);
            if turns {
                base.rotation[2] = (base.rotation[2] + TURNING * TICK).rem_euclid(TAU);
            } else if !base.is_resting {
                self.fall(vm, id);
            }
            let bounds = vm.host.bounds(id);
            let data = vm.host.data(id);
            let feels = data.map_or(0., |data| vm.host.number(data, "triggerRadius"));
            let middle: Vector = std::array::from_fn(|i| (bounds[0][i] + bounds[1][i]) * 0.5);
            let players = vm.host.all(&["Player"]).filter(|player| {
                Some(*player) != thrower
                    && is_alive(&vm.host, *player)
                    && (meet(bounds, vm.host.bounds(*player))
                        || distance(middle, vm.host.bounds(*player)) < feels)
            });
            for player in players.collect::<Vec<_>>() {
                self.touch(vm, id, player);
            }
        }
    }
    /// Loose things fall, bounce and come to rest.
    fn fall(&self, vm: &mut Vm<World>, id: u32) {
        let Some(solids) = vm.host.solids.clone() else {
            return;
        };
        let data = vm.host.data(id);
        let value = |field, usual| data.map_or(usual, |data| vm.host.number_or(data, field, usual));
        let friction = value("friction", FRICTION);
        let elasticity = value("elasticity", ELASTICITY);
        let base = vm.host.base_mut(id).unwrap();
        let [low, high] = base.bounds;
        // The box doesn't turn, and its lowest point is where feet would be.
        let side = |axis: usize| high[axis].max(-low[axis]);
        let size = Size([side(0), side(1), high[2] - low[2]]);
        let before = base.velocity;
        base.velocity = along(base.velocity, self.gravity, TICK);
        let mut hit = false;
        let mut left = TICK;
        let mut step = STEP;
        let mut speed = matrix::add(before, base.velocity).map(|n| n * 0.5);
        for _ in 0..TRIES {
            let way = speed.map(|n| n * left);
            let count = (dot(way, way).sqrt() / step).ceil();
            let feet = matrix::add(base.position, [0., 0., low[2]]);
            let near = solids.near(matrix::add(feet, way), way, size);
            let part = way.map(|n| n / count);
            let mut blocked = false;
            for i in 0..count as usize {
                let next = matrix::add(base.position, part);
                let contacts = near.touch(matrix::add(next, [0., 0., low[2]]));
                for contact in &contacts {
                    let into = dot(base.velocity, contact.normal);
                    if contact.distance >= 0. && into < 0. {
                        base.velocity =
                            bounce(base.velocity, contact.normal, [friction, elasticity]);
                        blocked = true;
                    }
                }
                if blocked {
                    left *= 1. - i as f32 / count;
                    break;
                }
                base.position = next;
            }
            hit |= blocked;
            if !blocked {
                let slow = self.gravity.map(f32::abs).into_iter().fold(0., f32::max) * TICK * 2.;
                base.is_resting = hit && base.velocity.iter().all(|n| n.abs() < slow);
                return;
            }
            speed = base.velocity;
            step = SMALL_STEP;
        }
        base.velocity = [0.; 3];
        base.is_resting = true;
    }

    fn triggers(&mut self, vm: &mut Vm<World>) {
        let now = vm.host.server.time;
        let triggers: Vec<_> = vm.host.all(&["Trigger"]).collect();
        for id in &triggers {
            let data = vm.host.data(*id);
            let rate = data.map_or(0., |data| vm.host.number(data, "rate"));
            let back = vm.host.place(*id).inverse();
            let [x, y, z, east, north, up] = vm.host.floats(*id, "boundingBox");
            let own = [[x, y, z], [east, north, up]];
            let players = vm.host.all(&["Player"]);
            let players: Vec<_> = players
                .filter(|player| meet(own, back.around(vm.host.bounds(*player))))
                .collect();
            for player in players {
                let key = (*id, player);
                let until = now + TRIGGER_LEAVE;
                if let Some(visit) = self.inside.get_mut(&key) {
                    visit.until = until;
                    continue;
                }
                let next = now + f64::from(rate);
                self.inside.insert(key, Visit { until, next });
                world::callback(vm, *id, "onEnter", &[id_text(player)]);
            }
        }
        let is_there = |id| vm.host.base(id).is_some();
        self.inside
            .retain(|(trigger, player), _| is_there(*trigger) && is_there(*player));
        for (id, player) in self.inside.keys().copied().collect::<Vec<_>>() {
            let visit = self.inside.get_mut(&(id, player)).unwrap();
            if visit.until <= now {
                self.inside.remove(&(id, player));
                world::callback(vm, id, "onLeave", &[id_text(player)]);
            } else if visit.next <= now {
                let data = vm.host.data(id);
                let rate = data.map_or(0., |data| vm.host.number(data, "rate"));
                visit.next = now + f64::from(rate);
                world::callback(vm, id, "onContact", &[id_text(player)]);
            }
        }
    }

    /// Energy, repairs and animations.
    fn pass_time(&mut self, vm: &mut Vm<World>) {
        let shapes = [
            "StaticShape",
            "Turret",
            "Sensor",
            "Moveable",
            "Player",
            "Flier",
        ];
        for id in vm.host.all(&shapes).collect::<Vec<_>>() {
            // A script of another object can delete this one.
            let Some(data) = vm.host.data(id) else {
                continue;
            };
            repair(vm, id, data);
            if !vm.host.is_a(id, "Player") {
                let recharge = vm.host.number(id, world::RECHARGE);
                let most = vm.host.number(data, "maxEnergy");
                if let Some(base) = vm.host.base_mut(id) {
                    base.energy = (base.energy + recharge * TICK).min(most).max(0.);
                }
            }
            self.animate(vm, id, data);
        }
    }
    fn animate(&mut self, vm: &mut Vm<World>, id: u32, data: u32) {
        let plays = |base: &world::Base| base.threads.iter().any(|thread| thread.is_playing);
        if !vm.host.base(id).is_some_and(plays) {
            return;
        }
        let look = look_of(vm, data);
        for slot in 0..SLOTS {
            let Some(base) = vm.host.base_mut(id) else {
                return;
            };
            let thread = &mut base.threads[slot];
            let name = thread.sequence.to_ascii_lowercase();
            // Those that start again never end.
            let Some(Some(length)) = look.sequences.get(&name) else {
                continue;
            };
            if !thread.is_playing {
                continue;
            }
            let part = if *length > 0. { TICK / length } else { 1. };
            let is_over = if thread.is_backward {
                thread.position = (thread.position - part).max(0.);
                thread.position == 0.
            } else {
                thread.position = (thread.position + part).min(1.);
                thread.position == 1.
            };
            if is_over {
                thread.is_playing = false;
                world::callback(vm, id, "onEndSequence", &[id_text(slot as u32)]);
            }
        }
    }
}

/// The shape of a data block.
pub(super) fn look_of(vm: &mut Vm<World>, data: u32) -> Rc<Look> {
    let file = vm.host.text(data, "shapeFile").to_ascii_lowercase();
    look(vm, &format!("{file}.dts"))
}
pub(super) fn look(vm: &mut Vm<World>, file: &str) -> Rc<Look> {
    if let Some(look) = vm.host.looks.get(file) {
        return look.clone();
    }
    let model = vm.files.read(file).and_then(|bytes| Model::read(&bytes));
    let look = model.map_or_else(
        |_| Look::default(),
        |model| {
            let sequences = model.sequences.iter().map(|sequence| {
                let name = sequence.name.to_ascii_lowercase();
                (name, (!sequence.cyclic).then_some(sequence.duration))
            });
            let names = model
                .nodes
                .iter()
                .map(|node| node.name.to_ascii_lowercase());
            let mut nodes: HashMap<_, _> = names.zip(model.pose(&[]).nodes).collect();
            // Each level of detail has its own hands and eyes, named after its
            // size. Those of the best one count.
            let size = |name: &str| {
                let short = name.trim_end_matches(|c: char| c.is_ascii_digit());
                let size = name[short.len()..].parse::<u32>().ok()?;
                Some((size, short.to_owned(), nodes[name]))
            };
            let mut sizes: Vec<_> = nodes.keys().filter_map(|name| size(name)).collect();
            sizes.sort_by_key(|(size, ..)| std::cmp::Reverse(*size));
            for (_, short, at) in sizes {
                nodes.entry(short).or_insert(at);
            }
            Look {
                aim: Aim::of(&model),
                postures: [false, true].map(|crouches| Posture::of(&model, crouches)),
                bounds: model.bounds,
                radius: model.radius,
                first: model.sequences.first().map_or(0., |s| s.duration),
                sequences: sequences.collect(),
                nodes,
            }
        },
    );
    let look = Rc::new(look);
    vm.host.looks.insert(file.into(), look.clone());
    look
}
fn is_alive(world: &World, player: u32) -> bool {
    world.base(player).is_some_and(|base| !base.gear.is_dead())
}
/// From a place to a box.
fn distance(from: Vector, [low, high]: [Vector; 2]) -> f32 {
    let away: Vector = std::array::from_fn(|i| from[i] - from[i].clamp(low[i], high[i]));
    dot(away, away).sqrt()
}
fn bounce(velocity: Vector, normal: Vector, [friction, elasticity]: [f32; 2]) -> Vector {
    let into = -dot(velocity, normal);
    let mut velocity = along(velocity, normal, into + APART);
    // What is left goes along the surface.
    let speed = dot(velocity, velocity).sqrt();
    let part = if speed > into * friction {
        into * friction / speed
    } else {
        1.
    };
    velocity = velocity.map(|n| n * (1. - part));
    along(velocity, normal, (into + APART) * elasticity)
}
/// Repairs that were ordered go as fast as the data block allows. Others go
/// on all the time.
fn repair(vm: &mut Vm<World>, id: u32, data: u32) {
    let fastest = vm.host.number_or(data, "repairRate", REPAIR) * TICK;
    let Some(base) = vm.host.base_mut(id) else {
        return;
    };
    let mut damage = base.damage;
    if base.repairs != 0. {
        let now = base.repairs.min(fastest);
        damage -= now;
        base.repairs -= now;
        if damage < 0. {
            base.repairs = 0.;
        }
    }
    damage -= base.repair_rate.max(0.) * AUTO_REPAIR;
    if base.damage > 0. && damage != base.damage {
        base::set_damage(vm, id, damage.max(0.));
    }
}

/// Whether two boxes have something in common.
fn meet([low, high]: [Vector; 2], [from, to]: [Vector; 2]) -> bool {
    (0..3).all(|i| from[i] <= high[i] && to[i] >= low[i])
}
/// Tell the scripts when a player leaves the area of the mission.
fn check_area(vm: &mut Vm<World>, id: u32) {
    let area = vm.host.all(&["MissionCenterPos"]).next();
    let Some(area) = area.filter(|_| vm.host.base(id).is_some()) else {
        return;
    };
    let start = ["x", "y"].map(|field| vm.host.number(area, field));
    let size = ["w", "h"].map(|field| vm.host.number(area, field));
    let base = vm.host.base_mut(id).unwrap();
    let is_outside = (0..2).any(|i| {
        let from = base.position[i] - start[i];
        from < 0. || from > size[i]
    });
    let Some(body) = &mut base.body else {
        return;
    };
    if std::mem::replace(&mut body.is_outside, is_outside) != is_outside {
        let name = if is_outside {
            "leaveMissionArea"
        } else {
            "enterMissionArea"
        };
        vm.call_in("Player", name, &[id_text(id)]);
    }
}

/// Give something a push away from a player, forward or anywhere.
pub(super) fn throw(vm: &mut Vm<World>, id: u32, by: u32, force: f32, anywhere: bool) {
    let mut random = || vm.next_random() as f32 / i32::MAX as f32;
    let numbers: [f32; 4] = std::array::from_fn(|_| random());
    let world = &mut vm.host;
    let [low, high] = world.bounds(by);
    let place: Vector = std::array::from_fn(|i| (low[i] + high[i]) * 0.5);
    let way = if anywhere {
        let side = |n: f32| (n * 2. - 1.) * 0.733;
        [side(numbers[0]), side(numbers[1]), 0.5 + numbers[2] * 0.5]
    } else {
        // A little higher than the player looks.
        let look = world.base(by).and_then(|base| base.body.as_ref());
        let look = look.map_or(0., |body| body.pitch());
        let up = look + look.cos() * 0.5;
        let turned = world.place(by).rotation;
        matrix::apply(turned, [0., up.cos(), up.sin()])
    };
    let mass = world.data(id).map_or(1., |data| world.number(data, "mass"));
    let mass = if mass > 0. { mass } else { 1. };
    let own = world.base(by).map_or([0.; 3], |base| base.velocity);
    let time = world.server.time;
    let credit = world.base(by).map_or(0, |base| base.owner);
    if let Some(base) = world.base_mut(id) {
        base.velocity = along(own, way, force / mass);
        base.rotation = [0., 0., numbers[3] * TAU - PI];
        base.position = place;
        base.is_resting = false;
        base.thrown = Some((by, time));
        base.credit = credit;
    }
}
