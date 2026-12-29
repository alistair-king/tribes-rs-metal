//! How players move their bodies, and what their weapons do in their hands.
//! Follows the original program, see `docs/original-executable.md`.
use super::{Placed, Posed, Scene, Thing};
use crate::{
    draw::Feed,
    first::{
        collision::dot,
        effects::stem,
        functions::truth,
        inventory::SLOTS,
        posture, sounds,
        weapons::{Phase, MOUNTS},
        world::World,
    },
    matrix::{self, Rotation, Transform, Vector},
    model::Model,
    vm::Vm,
};
use std::rc::Rc;

/// Numbers of the list of animations in the data block of a player.
const STAND: usize = 0;
const WALK: std::ops::RangeInclusive<usize> = 1..=4;
const CROUCH: usize = 8;
const CREEP: std::ops::RangeInclusive<usize> = 10..=13;
const FALL: usize = 14;
const JET: usize = 19;
const SIT: usize = 23;
const PILOT: usize = 22;
const ANIMATIONS: usize = 51;
/// The place on the body where the jets are.
const FLAME: usize = 3;
/// So many of the first places are hands.
const HANDS: usize = 2;
/// Faster down than this is a fall, in metres per second.
const FALLING: f32 = -10.;
/// The least speed in the direction of an animation to choose it.
const LEAST: f32 = 0.35;
/// How far an animation can be from its own speed.
const RATES: [f32; 2] = [0.66, 1.5];
/// Seconds to change from one animation to the next.
const CHANGE: f32 = 0.12;
/// Seconds until the choice is made again.
const CHOICE: f32 = 0.065;

/// One of the animations in the data block.
struct Row {
    /// Its number in the shape.
    sequence: Option<usize>,
    is_backward: bool,
    /// Whether the player looks up and down meanwhile, for each `Seen`.
    looks: [bool; 3],
    priority: i32,
    length: f32,
    is_cyclic: bool,
    /// Metres in a second that the feet walk, in the axes of the body.
    speed: Vector,
}
impl Row {
    fn read(text: &str, model: &Model) -> Self {
        let mut words = text.split('\t');
        let mut word = || words.next().unwrap_or_default();
        let sequence = model.find_sequence(word());
        word(); // the sound
        let is_backward = word().starts_with('-');
        let looks = [0; 3].map(|_| truth(word()));
        word(); // if it is a signal to others
        let priority = word().parse().unwrap_or(0);
        let found = sequence.map(|i| &model.sequences[i]);
        let length = found.map_or(0., |sequence| sequence.duration);
        let way = if is_backward { -1. } else { 1. };
        let travel = found.map_or([0.; 3], |sequence| sequence.travel);
        Self {
            sequence,
            is_backward,
            looks,
            priority,
            length,
            is_cyclic: found.is_some_and(|sequence| sequence.cyclic),
            speed: travel.map(|n| n * way / length.max(f32::MIN_POSITIVE)),
        }
    }
    fn has_ended(&self, at: f32) -> bool {
        if self.is_backward {
            at <= 0.01
        } else {
            at >= 0.99
        }
    }
}
/// The animations of one kind of armor.
pub(super) struct Rows(Vec<Row>);
impl Rows {
    fn read(world: &World, data: u32, model: &Model) -> Self {
        let text = |i| world.text(data, &format!("animData{i}"));
        Self((0..ANIMATIONS).map(|i| Row::read(text(i), model)).collect())
    }
    /// The one whose feet go where the player goes, or else `still`.
    fn along(&self, way: Vector, choices: std::ops::RangeInclusive<usize>, still: usize) -> usize {
        let mut best = (LEAST, still);
        for i in choices {
            let speed = self.0[i].speed;
            let size = dot(speed, speed).sqrt();
            if size > 0.1 && dot(way, speed) / size > best.0 {
                best = (dot(way, speed) / size, i);
            }
        }
        best.1
    }
}

/// Who sees a player: the player, the same from outside, or somebody else.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Seen {
    Inside,
    Outside,
    Others,
}
/// What a player does at the moment that shows.
#[derive(Clone, Copy, Default)]
struct Doing {
    /// In metres per second and the axes of the body.
    velocity: Vector,
    is_jetting: bool,
    is_crouching: bool,
    /// The seat in a vehicle.
    seat: Option<i32>,
    /// What a script asked for last, and how often it did.
    asked: (i32, u32),
    is_dead: bool,
    /// Radians.
    pitch: f32,
}
impl Doing {
    fn choose(&self, rows: &Rows) -> usize {
        match self.seat {
            Some(1) => return PILOT,
            Some(_) => return SIT,
            None => (),
        }
        if self.is_jetting {
            JET
        } else if self.velocity[2] <= FALLING {
            FALL
        } else if self.is_crouching {
            rows.along(self.velocity, CREEP, CROUCH)
        } else {
            rows.along(self.velocity, WALK, STAND)
        }
    }
}

/// One animation of a weapon.
#[derive(Default)]
struct Thread {
    sequence: Option<usize>,
    /// From 0 to 1.
    at: f32,
    is_on: bool,
}
impl Thread {
    fn advance(&mut self, model: &Model, seconds: f32) {
        let Some(sequence) = self.sequence.map(|i| &model.sequences[i]) else {
            return;
        };
        if self.is_on && sequence.duration > 0. {
            self.at += seconds / sequence.duration;
            self.at = if sequence.cyclic {
                self.at.rem_euclid(1.)
            } else {
                self.at.min(1.)
            };
        }
    }
    fn running(&self) -> Option<(usize, f32)> {
        Some((self.sequence?, self.at))
    }
}
#[derive(Default)]
struct Held {
    item: u32,
    phase: Phase,
    /// One for what it does, one that turns, and one that never ends.
    threads: [Thread; 3],
}
impl Held {
    fn new(item: u32, model: &Model) -> Self {
        let thread = |name, is_on| Thread {
            sequence: model.find_sequence(name),
            at: 0.,
            is_on,
        };
        Self {
            item,
            phase: Phase::Activate,
            threads: [
                thread("activation", true),
                thread("spin", false),
                thread("ambient", true),
            ],
        }
    }
    /// `part` is how much of the time to spin up or down is over.
    fn advance(&mut self, model: &Model, phase: Phase, part: f32, seconds: f32) {
        use Phase::*;
        let [act, spin, _] = &mut self.threads;
        if self.phase != phase {
            self.phase = phase;
            // What repeats stops at its beginning, anything else goes on.
            let repeats = act.sequence.is_some_and(|i| model.sequences[i].cyclic);
            if repeats {
                (act.at, act.is_on) = (0., false);
            }
            let name = match phase {
                Activate => "activation",
                Fire => "fire",
                Reload => "reload",
                NoAmmo => "noammo",
                Ready => "ready",
                Idle | SpinUp | SpinDown => "",
            };
            if let Some(sequence) = model.find_sequence(name) {
                *act = Thread {
                    sequence: Some(sequence),
                    at: 0.,
                    is_on: true,
                };
            }
        }
        let speed = match phase {
            Fire | Ready => 1.,
            SpinUp => part,
            SpinDown => 1. - part,
            Activate | Reload | NoAmmo | Idle => 0.,
        };
        spin.is_on = speed > 0.;
        for (thread, speed) in self.threads.iter_mut().zip([1., speed, 1.]) {
            thread.advance(model, seconds * speed);
        }
    }
    fn running(&self) -> Vec<(usize, f32)> {
        self.threads.iter().filter_map(Thread::running).collect()
    }
}

/// The body of a player from one picture to the next.
#[derive(Default)]
pub(super) struct Figure {
    number: usize,
    at: f32,
    /// What it changes from, and how much of that is left.
    before: Option<(usize, f32)>,
    change: f32,
    /// Seconds until it can choose something else.
    wait: f32,
    /// How often scripts asked for something, and if that still runs.
    asked: u32,
    is_asked: bool,
    held: [Option<Held>; SLOTS],
    flame: f32,
    /// The animation has just begun.
    is_new: bool,
}
impl Figure {
    /// The feet that touch the ground after `before`, 1 is the right one.
    fn steps(&self, model: &Model, rows: &Rows, before: f32) -> Vec<u32> {
        let row = &rows.0[self.number];
        let Some(sequence) = row.sequence.map(|i| &model.sequences[i]) else {
            return Vec::new();
        };
        let (from, to) = match row.is_backward {
            true => (self.at, before),
            false => (before, self.at),
        };
        let passes = |at: f32| match from <= to {
            true => at > from && at <= to,
            false => at > from || at <= to,
        };
        let moments = sequence.moments.iter().filter(|(at, _)| passes(*at));
        moments.map(|(_, foot)| *foot).collect()
    }
    fn start(&mut self, rows: &Rows, number: usize) {
        self.is_new = true;
        self.before = Some((self.number, self.at));
        self.change = CHANGE;
        self.number = number;
        // The first and the last moment of a sequence can be the same.
        let from_end = rows.0[number].is_backward || number == CROUCH;
        self.at = if from_end { 0.99 } else { 0.01 };
    }
    fn advance(&mut self, rows: &Rows, doing: &Doing, seconds: f32) {
        let row = &rows.0[self.number];
        if doing.asked.1 != self.asked {
            self.asked = doing.asked.1;
            let wanted = usize::try_from(doing.asked.0).ok();
            let wanted = wanted.filter(|i| *i < ANIMATIONS);
            let is_better = |i: &usize| !self.is_asked || rows.0[*i].priority > row.priority;
            if let Some(number) = wanted.filter(is_better) {
                self.start(rows, number);
                self.is_asked = true;
            }
        }
        self.change = (self.change - seconds).max(0.);
        self.wait -= seconds;
        let row = &rows.0[self.number];
        if self.is_asked {
            // The dead stay as they fell.
            self.is_asked = doing.is_dead || !row.has_ended(self.at);
        }
        if !self.is_asked && !doing.is_dead && self.wait <= 0. {
            self.wait = CHOICE;
            let wanted = doing.choose(rows);
            if wanted != self.number {
                self.start(rows, wanted);
            }
        }
        let row = &rows.0[self.number];
        let size = dot(row.speed, row.speed).sqrt();
        let is_walking = WALK.contains(&self.number) || CREEP.contains(&self.number);
        let rate = if is_walking && size > 0.1 {
            let speed = dot(doing.velocity, doing.velocity).sqrt();
            (speed / size).clamp(RATES[0], RATES[1])
        } else {
            1.
        };
        let step = seconds * rate / row.length.max(f32::MIN_POSITIVE);
        self.at += if row.is_backward { -step } else { step };
        self.at = if row.is_cyclic && !self.is_asked {
            self.at.rem_euclid(1.)
        } else {
            self.at.clamp(0., 1.)
        };
    }
    fn pose(&self, model: &Model, rows: &Rows, doing: &Doing, seen: Seen) -> Posed {
        let looks = posture::looks(model, doing.is_crouching, doing.pitch);
        let pose = |(number, at): (usize, f32)| {
            let row = &rows.0[number];
            let body = row.sequence.map(|i| (i, at));
            // The later one counts where both move something.
            let is_looking = row.looks[seen as usize];
            let running = if is_looking {
                [body, looks]
            } else {
                [looks, body]
            };
            let running: Vec<_> = running.into_iter().flatten().collect();
            let mut pose = model.pose(&running);
            if is_looking {
                posture::straighten(model, &mut pose.nodes, seen == Seen::Inside);
            }
            pose
        };
        let mut now = pose((self.number, self.at));
        if let Some(before) = self.before.filter(|_| self.change > 0.) {
            let old = pose(before);
            let part = 1. - self.change / CHANGE;
            for (new, old) in now.nodes.iter_mut().zip(old.nodes) {
                *new = matrix::blend(old, *new, part);
            }
        }
        Rc::new(now)
    }
}

impl Scene {
    /// Show a player with everything that hangs on it.
    pub(super) fn follow_player(
        &mut self,
        vm: &mut Vm<World>,
        feed: &mut Feed,
        id: u32,
        mut at: Transform,
        inside: bool,
        seconds: f32,
    ) {
        let world = &vm.host;
        let Some((base, data)) = world.base(id).zip(world.data(id)) else {
            return;
        };
        // What the mouse did since the last tick shows at once.
        if base.gear.is_gone {
            return;
        }
        let is_own = world.local.steered(world) == Some(id);
        let [left, up] = if is_own {
            world.local.turned()
        } else {
            [0.; 2]
        };
        if is_own {
            let [x, y, z] = base.rotation;
            at.rotation = matrix::from_euler([x, y, z + left]);
        }
        let turned = matrix::transpose(at.rotation);
        let player = base.body.as_ref().map(|body| &body.player);
        let doing = Doing {
            velocity: matrix::apply(turned, base.velocity),
            is_jetting: player.is_some_and(|player| player.is_jetting),
            is_crouching: player.is_some_and(|player| player.is_crouching),
            seat: base.gear.mount.map(|(_, seat)| seat),
            asked: base.gear.animation,
            is_dead: base.gear.is_dead(),
            pitch: base.body.as_ref().map_or(0., |body| body.pitch()) + up,
        };
        let file = format!("{}.dts", stem(world.text(data, "shapeFile")));
        let flame = format!("{}.dts", stem(world.text(data, "flameShapeName")));
        let seen = if inside {
            Seen::Inside
        } else if is_own {
            Seen::Outside
        } else {
            Seen::Others
        };
        let skin = crate::first::client::skin(world, base.owner);
        let Some(thing) = self.dressed(vm, feed, &file, &skin) else {
            return;
        };
        let Some(model) = &thing.model else { return };
        let rows = self.rows.entry(data);
        let rows = rows
            .or_insert_with(|| Rows::read(&vm.host, data, model).into())
            .clone();
        let mut figure = self.figures.remove(&id).unwrap_or_else(|| Figure {
            // What was asked for long ago is over.
            asked: if doing.is_dead { 0 } else { doing.asked.1 },
            ..Figure::default()
        });
        let before = (figure.number, figure.at);
        figure.advance(&rows, &doing, seconds);
        let steps = match before.0 == figure.number && !doing.is_dead {
            true => figure.steps(model, &rows, before.1),
            false => Vec::new(),
        };
        for foot in steps {
            sounds::step(vm, id, data, foot);
        }
        if std::mem::take(&mut figure.is_new) {
            let row = vm.host.text(data, &format!("animData{}", figure.number));
            let name = row.split('\t').nth(1).unwrap_or_default();
            let sound = vm.host.find_data(name);
            sounds::play(vm, sound, sounds::Place::With(id));
        }
        let pose = figure.pose(model, &rows, &doing, seen);
        // What the hands hold points exactly where the player looks.
        let aims = !doing.is_dead && rows.0[figure.number].looks[seen as usize];
        let aims = aims.then(|| matrix::from_euler([doing.pitch, 0., 0.]));
        self.follow_held(
            vm,
            feed,
            id,
            at,
            inside,
            seconds,
            &mut figure,
            &thing,
            &pose,
            aims,
        );
        if doing.is_jetting && !inside {
            if let Some(flame) = self.thing(vm, feed, &flame) {
                figure.flame += seconds;
                self.burn(at, &thing, &pose, &flame, figure.flame);
            }
        } else {
            figure.flame = 0.;
        }
        if !inside {
            self.things.push(Placed::new(at, thing, pose));
        }
        self.figures.insert(id, figure);
    }
    fn burn(&mut self, at: Transform, body: &Thing, pose: &Posed, flame: &Rc<Thing>, time: f32) {
        let Some(model) = &flame.model else { return };
        let Some(first) = model.sequences.first() else {
            return;
        };
        let Some(node) = body.node(MOUNTS[FLAME]) else {
            return;
        };
        let part = time / first.duration.max(f32::MIN_POSITIVE);
        let part = if first.cyclic {
            part.rem_euclid(1.)
        } else {
            part.min(1.)
        };
        let posed = model.pose(&[(0, part)]).into();
        self.things
            .push(Placed::new(at.then(pose.nodes[node]), flame.clone(), posed));
    }
    #[allow(clippy::too_many_arguments)]
    fn follow_held(
        &mut self,
        vm: &mut Vm<World>,
        feed: &mut Feed,
        id: u32,
        at: Transform,
        inside: bool,
        seconds: f32,
        figure: &mut Figure,
        body: &Thing,
        pose: &Posed,
        aims: Option<Rotation>,
    ) {
        for slot in 0..SLOTS {
            let world = &vm.host;
            let mounted = world.base(id).and_then(|b| b.gear.mounted[slot].as_ref());
            let Some(mounted) = mounted else {
                figure.held[slot] = None;
                continue;
            };
            let (item, phase, left) = (mounted.item, mounted.phase, mounted.left);
            let Some(image) = world.find_data(world.text(item, "imageType")) else {
                continue;
            };
            let point = world.number(image, "mountPoint") as usize;
            let Some(node) = MOUNTS.get(point).and_then(|name| body.node(name)) else {
                continue;
            };
            let own = Transform {
                position: world.floats(image, "mountOffset"),
                rotation: matrix::from_euler(world.floats(image, "mountRotation")),
            };
            let field = match phase {
                Phase::SpinDown => "spinDownTime",
                _ => "spinUpTime",
            };
            let time = world.number_or(image, field, 2.).max(f32::MIN_POSITIVE);
            let shows = !inside
                || match world.text(image, "firstPerson") {
                    "" => true,
                    text => truth(text),
                };
            let file = format!("{}.dts", stem(world.text(image, "shapeFile")));
            let Some(thing) = self.thing(vm, feed, &file) else {
                continue;
            };
            let Some(model) = &thing.model else { continue };
            let held = figure.held[slot].take().filter(|held| held.item == item);
            let mut held = held.unwrap_or_else(|| Held::new(item, model));
            held.advance(model, phase, 1. - (left / time).clamp(0., 1.), seconds);
            let posed = model.pose(&held.running()).into();
            figure.held[slot] = Some(held);
            if shows {
                let mut hand = pose.nodes[node];
                if let Some(aims) = aims.filter(|_| point < HANDS) {
                    hand.rotation = aims;
                }
                let at = at.then(hand).then(own);
                self.things.push(Placed::new(at, thing.clone(), posed));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Rows {
        let row = |speed: Vector, priority| Row {
            sequence: Some(0),
            is_backward: false,
            looks: [true; 3],
            priority,
            length: 1.,
            is_cyclic: true,
            speed,
        };
        let mut rows: Vec<_> = (0..ANIMATIONS).map(|_| row([0.; 3], 3)).collect();
        rows[1] = row([0., 5., 0.], 3);
        rows[2] = row([0., -3., 0.], 3);
        rows[3] = row([-2., 0., 0.], 3);
        rows[4] = row([2., 0., 0.], 3);
        rows[30] = row([0.; 3], 4);
        rows[30].is_cyclic = false;
        Rows(rows)
    }

    #[test]
    fn lists_of_scripts_are_understood() {
        let model = Model::default();
        let row = Row::read("side left\tnone\t-1\ttrue\tfalse\ttrue\tfalse\t3", &model);
        assert!(row.is_backward);
        assert_eq!((row.looks, row.priority), ([true, false, true], 3));
    }
    #[test]
    fn feet_go_where_the_player_goes() {
        let rows = rows();
        let doing = |velocity| Doing {
            velocity,
            ..Doing::default()
        };
        assert_eq!(doing([0.1, 0.2, 0.]).choose(&rows), STAND);
        assert_eq!(doing([1., 4., 0.]).choose(&rows), 1);
        assert_eq!(doing([1., -4., 0.]).choose(&rows), 2);
        assert_eq!(doing([-3., 1., 0.]).choose(&rows), 3);
        assert_eq!(doing([0., 9., -12.]).choose(&rows), FALL);
        let jets = Doing {
            is_jetting: true,
            ..doing([0., 9., -12.])
        };
        assert_eq!(jets.choose(&rows), JET);
    }
    #[test]
    fn the_dead_stay_down() {
        let (rows, mut figure) = (rows(), Figure::default());
        let mut doing = Doing {
            velocity: [0., 10., 0.],
            ..Doing::default()
        };
        figure.advance(&rows, &doing, 0.1);
        assert_eq!(figure.number, 1);
        // Never faster than half more than its own speed.
        assert!((figure.at - 0.16).abs() < 1e-4, "{}", figure.at);
        doing.asked = (30, 1);
        doing.is_dead = true;
        for _ in 0..30 {
            figure.advance(&rows, &doing, 0.1);
        }
        assert_eq!((figure.number, figure.at), (30, 1.));
    }
}
