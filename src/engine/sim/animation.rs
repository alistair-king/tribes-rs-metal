//! Sequences that shapes play: up to four that scripts choose, and for
//! players one for the body and one for the arm.
use super::{
    methods::{add_rows, this, truth, Row},
    Sim,
};
use crate::engine::{
    matrix::{Transform, Vector},
    model::{Model, Pose},
    vm::{
        number::{to_float, to_int},
        Vm,
    },
};
use std::rc::Rc;

const SLOTS: usize = 4;
/// As in the original, sequences advance by this many seconds in a tick.
const STEP: f32 = 1. / 32.;
/// Ticks that a body keeps a new sequence at least.
const SETTLE_TICKS: i32 = 4;
/// Ticks without ground before a player counts as flying.
const AIR_TICKS: u32 = 30;
/// Falling faster than this has its own sequence.
const FALL_SPEED: f32 = -10.;
/// Getting up after a landing looks like the landing itself, only backwards
/// and slower.
const RISE_PACE: f32 = 0.25;
/// Slower than this is standing.
const WALK_SPEED: f32 = 0.1;
/// Sequences the engine picks by itself. Scripts choose the others.
const OWN: [&str; 8] = ["root", "run", "back", "side", "fall", "jet", "jump", "land"];
const LAND: usize = 7;

#[derive(Clone, Copy, PartialEq)]
enum Play {
    Runs,
    Pauses,
    Stops,
}
#[derive(Clone, Copy)]
pub(super) struct Thread {
    pub sequence: usize,
    /// Part of the sequence that is over.
    pub at: f32,
    play: Play,
    forward: bool,
    /// Of the usual speed.
    pace: f32,
    ended: bool,
}
impl Thread {
    fn new(sequence: usize) -> Self {
        Self {
            sequence,
            at: 0.,
            play: Play::Runs,
            forward: true,
            pace: 1.,
            ended: false,
        }
    }
    fn is_over(&self) -> bool {
        if self.forward {
            self.at >= 1.
        } else {
            self.at <= 0.
        }
    }
    /// The result is the number of the moment that passed, if there was one.
    fn advance(&mut self, model: &Model) -> Option<u32> {
        let from = self.at;
        let sequence = &model.sequences[self.sequence];
        let step = STEP * self.pace / sequence.duration.max(0.001);
        self.at += if self.forward { step } else { -step };
        self.at = if sequence.cyclic {
            self.at.rem_euclid(1.)
        } else {
            self.at.clamp(0., 1.)
        };
        let (low, high) = if self.forward {
            (from, self.at)
        } else {
            (self.at, from)
        };
        // At the end of a cycle it goes on from the start.
        let passed = |at: f32| {
            if low <= high {
                at > low && at <= high
            } else {
                at > low || at <= high
            }
        };
        let mut moments = sequence.moments.iter();
        moments.find(|(at, _)| passed(*at)).map(|(_, foot)| *foot)
    }
}
/// Parts of a player that stay at rest for a server and in first person, so
/// that view and weapon do not sway.
const SPINE: [&str; 6] = [
    "Bip01 Pelvis",
    "Bip01 Spine",
    "Bip01 Spine1",
    "Bip01 Spine2",
    "Bip01 Neck",
    "Bip01 Head",
];
/// Whose spines are at rest.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Spines {
    /// The game goes by these.
    #[default]
    AllStill,
    /// A picture shows everyone else as they move.
    StillFor(Option<u32>),
}

/// What a player's body does.
#[derive(Clone, Copy)]
struct Action {
    thread: Thread,
    /// What servers call the sequence.
    number: usize,
    own: bool,
    /// Play to the end first.
    waits: bool,
    /// Stay at the end.
    holds: bool,
    /// Moves the spine for the player itself as well.
    bends: bool,
    settle: i32,
}
#[derive(Clone, Copy, Default)]
struct Fade {
    /// Seconds until it starts, how long it takes and what is over of it.
    wait: f32,
    time: f32,
    elapsed: f32,
    out: bool,
}
#[derive(Default)]
pub(super) struct Animation {
    threads: [Option<Thread>; SLOTS],
    action: Option<Action>,
    /// After a hard landing, and whether the player already gets up.
    landed: Option<bool>,
    arm: Option<usize>,
    arm_number: Option<usize>,
    fade: Option<Fade>,
    /// The foot that touches the ground in this tick, 1 for the left one.
    pub step: Option<u32>,
    /// Ticks since the feet touched something.
    pub airborne: u32,
}
impl Animation {
    /// Whether the player goes down after a landing, or up again.
    #[cfg(test)]
    pub(super) fn landing(&self) -> Option<bool> {
        let action = self.action.filter(|action| action.number == LAND)?;
        Some(action.thread.forward)
    }
    /// How much of the shape shows, from 0 to 1.
    pub(super) fn opacity(&self) -> f32 {
        self.fade.map_or(1., |fade| {
            let part = if fade.elapsed < fade.wait {
                0.
            } else if fade.time > 0. {
                ((fade.elapsed - fade.wait) / fade.time).min(1.)
            } else {
                1.
            };
            if fade.out {
                1. - part
            } else {
                part
            }
        })
    }
}

/// What a server says about the action of a player.
pub(super) struct Acted {
    pub number: usize,
    pub holds: bool,
    pub bends: bool,
    pub at: f32,
    pub over: bool,
}
/// A sequence as a server describes it.
#[derive(Default)]
pub(super) struct Played {
    pub sequence: usize,
    /// 0 for playing, 1 for stopped and 2 for paused.
    pub state: u32,
    pub forward: bool,
    pub at_end: bool,
}
impl Animation {
    pub(super) fn played(&self, slot: usize) -> Option<Played> {
        let thread = self.threads.get(slot)?.as_ref()?;
        Some(Played {
            sequence: thread.sequence,
            state: match thread.play {
                Play::Runs => 0,
                Play::Stops => 1,
                Play::Pauses => 2,
            },
            forward: thread.forward,
            at_end: thread.ended,
        })
    }
    /// What a script chose for the body. Clients know the rest by themselves.
    pub(super) fn acted(&self) -> Option<Acted> {
        let action = self.action.filter(|action| !action.own)?;
        Some(Acted {
            number: action.number,
            holds: action.holds,
            bends: action.bends,
            at: action.thread.at,
            over: action.thread.is_over(),
        })
    }
    /// The number of the sequence that moves the arms.
    pub(super) fn arm_number(&self) -> Option<usize> {
        self.arm_number
    }
    /// Whether it disappears, and in how many seconds. None if nothing changes.
    pub(super) fn fading(&self) -> Option<(bool, f32)> {
        let fade = self.fade?;
        let runs = fade.elapsed >= fade.wait && fade.elapsed < fade.wait + fade.time;
        runs.then_some((fade.out, fade.time))
    }
    pub(super) fn receive(&mut self, slot: usize, played: Played) {
        let Some(thread) = self.threads.get_mut(slot) else {
            return;
        };
        let known = thread.filter(|t| t.sequence == played.sequence);
        let mut new = known.unwrap_or_else(|| Thread::new(played.sequence));
        new.play = [Play::Runs, Play::Stops, Play::Pauses][played.state.min(2) as usize];
        if new.forward != played.forward {
            (new.forward, new.ended) = (played.forward, false);
        }
        if played.at_end {
            new.at = if new.forward { 1. } else { 0. };
        } else if new.play == Play::Stops {
            new.at = 0.;
        }
        *thread = Some(new);
    }
    /// Whether it disappears, and in how many seconds.
    pub(super) fn receive_fade(&mut self, fade: Option<(bool, f32)>) {
        self.fade = fade.map(|(out, time)| Fade {
            time,
            out,
            ..Fade::default()
        });
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Vm<Sim> {
    pub(super) fn shape_model(&mut self, id: u32) -> Option<Rc<Model>> {
        let file = self.shape_file(id);
        self.model(&file)
    }
    /// The model of an object the way it looks now.
    pub(super) fn pose(&mut self, id: u32) -> Option<(Rc<Model>, Pose)> {
        let model = self.shape_model(id)?;
        let shape = self.host.shapes.get(&id);
        let mut running: Vec<(usize, f32)> = Vec::new();
        let mut arm = None;
        if let Some(shape) = shape {
            let threads = shape.animation.threads.iter().flatten();
            running.extend(threads.map(|t| (t.sequence, t.at)));
            let action = shape.animation.action.map(|a| a.thread);
            running.extend(action.map(|t| (t.sequence, t.at)));
            arm = shape.animation.arm.map(|arm| (arm, shape.pitch));
        }
        if let Some((arm, pitch)) = arm {
            // The arm looks up at the start of its sequence.
            let data = self.host.reference(id, "dataBlock")?;
            let low = self.host.number(data, "minLookAngle");
            let high = self.host.number(data, "maxLookAngle");
            let at = (pitch - low) / (high - low).max(0.01);
            running.push((arm, at.clamp(0., 1.)));
        }
        for (name, at) in self.host.turret_pose(id) {
            running.extend(model.find_sequence(name).map(|sequence| (sequence, at)));
        }
        for (name, at) in self.host.wheel_pose(id) {
            running.extend(model.find_sequence(&name).map(|sequence| (sequence, at)));
        }
        running.retain(|(sequence, _)| *sequence < model.sequences.len());
        let action = self.host.shapes.get(&id).and_then(|s| s.animation.action);
        let still = match self.host.spines {
            Spines::AllStill => true,
            Spines::StillFor(viewer) => viewer == Some(id),
        };
        let still = still && !action.is_some_and(|action| action.bends);
        let still = still && self.host.is_a(id, "Player");
        let spine = SPINE.iter().filter(|_| still);
        let spine: Vec<_> = spine.filter_map(|name| model.find_node(name)).collect();
        let pose = model.pose_with(&running, &spine);
        Some((model, pose))
    }
    /// A named node of an object, in the object's own space.
    pub(super) fn node(&mut self, id: u32, name: &str) -> Option<Transform> {
        let (model, pose) = self.pose(id)?;
        Some(pose.nodes[model.find_node(name)?])
    }

    /// All nodes whose names start like this.
    pub(super) fn nodes(&mut self, id: u32, name: &str) -> Vec<Transform> {
        let Some((model, pose)) = self.pose(id) else {
            return Vec::new();
        };
        let nodes = model.nodes.iter().zip(&pose.nodes);
        let like = |own: &str| {
            own.get(..name.len())
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        };
        let found = nodes.filter(|(node, _)| like(&node.name));
        found.map(|(_, place)| *place).collect()
    }

    pub(super) fn tick_animation(&mut self, id: u32) {
        let shape = self.host.shape(id);
        if let Some(fade) = &mut shape.animation.fade {
            fade.elapsed += STEP;
        }
        if shape.animation.threads.iter().all(Option::is_none) {
            return;
        }
        let Some(model) = self.shape_model(id) else {
            return;
        };
        for slot in 0..SLOTS {
            if self.host.get(id).is_none() {
                return;
            }
            let thread = &mut self.host.shape(id).animation.threads[slot];
            let Some(thread) = thread.as_mut().filter(|t| t.play == Play::Runs) else {
                continue;
            };
            let Some(sequence) = model.sequences.get(thread.sequence) else {
                continue;
            };
            // The end is noticed one tick after it is reached.
            if !sequence.cyclic && !thread.ended && thread.is_over() {
                thread.ended = true;
                self.notify_data(id, "onEndSequence", &[slot.to_string().into()]);
            } else if !thread.ended {
                thread.advance(&model);
            }
        }
    }

    fn set_action(&mut self, id: u32, name: &str, forward: bool, waits: bool, holds: bool) -> bool {
        let Some(model) = self.shape_model(id) else {
            return false;
        };
        let Some(sequence) = model.find_sequence(name) else {
            return false;
        };
        let action = &mut self.host.shape(id).animation.action;
        let known = action.is_some_and(|a| a.thread.sequence == sequence);
        if !known {
            let mut thread = Thread::new(sequence);
            thread.forward = forward;
            thread.at = if forward { 0. } else { 1. };
            *action = Some(Action {
                thread,
                number: number_of(&model, sequence),
                own: OWN.iter().any(|own| own.eq_ignore_ascii_case(name)),
                waits: waits || holds,
                holds,
                bends: false,
                settle: SETTLE_TICKS,
            });
        }
        true
    }
    /// Servers number the sequences of a player: first those the engine picks
    /// by itself, then the others in the order of the model.
    fn numbered_sequence(&mut self, id: u32, number: usize) -> Option<usize> {
        let model = self.shape_model(id)?;
        numbered(&model).nth(number).flatten()
    }
    pub(super) fn receive_action(
        &mut self,
        id: u32,
        number: usize,
        [holds, bends]: [bool; 2],
        at: f32,
    ) {
        if let Some(sequence) = self.numbered_sequence(id, number) {
            let mut thread = Thread::new(sequence);
            thread.at = at;
            self.host.shape(id).animation.action = Some(Action {
                thread,
                number,
                own: number < OWN.len(),
                waits: true,
                holds,
                bends,
                settle: SETTLE_TICKS,
            });
        }
    }
    /// Without a number it is the one that every player starts with, which
    /// servers do not mention.
    pub(super) fn receive_arm(&mut self, id: u32, number: Option<usize>) {
        let arm = match number {
            Some(number) => self.numbered_sequence(id, number),
            None => self.shape_model(id).and_then(|m| m.find_sequence("look")),
        };
        self.host.shape(id).animation.arm = arm;
    }
    /// The body of a player follows its movement unless a script chose a
    /// sequence that still plays.
    pub(super) fn tick_body(&mut self, id: u32, jets: bool, jumped: bool) {
        if jumped {
            self.set_action(id, "jump", true, true, false);
        }
        self.land(id);
        let Some(model) = self.shape_model(id) else {
            return;
        };
        let action = &mut self.host.shape(id).animation.action;
        let mut done = true;
        let (mut scripted, mut step) = (false, None);
        if let Some(action) = action {
            let cyclic = |s: usize| model.sequences.get(s).is_some_and(|s| s.cyclic);
            let over = action.thread.is_over() && !cyclic(action.thread.sequence);
            done = false;
            if (!action.waits || over) && !action.holds {
                action.settle -= 1;
                done = action.settle <= 0;
            }
            scripted = !action.own;
            if action.thread.sequence < model.sequences.len() {
                step = action.thread.advance(&model);
            }
        }
        self.host.shape(id).animation.step = step;
        if done && scripted {
            self.notify_data(id, "animationDone", &[]);
        }
        let moves = self.host.shape(id).body.recover.is_none();
        if done && moves && self.host.get(id).is_some() && self.host.is_alive(id) {
            self.pick_action(id, &model, jets);
        }
    }
    /// Go down after a hard landing, and up again.
    fn land(&mut self, id: u32) {
        let shape = self.host.shape(id);
        let now = shape.body.recover.map(|(_, up)| up == 0);
        if std::mem::replace(&mut shape.animation.landed, now) == now {
            return;
        }
        if now == Some(false) {
            shape.animation.action = None;
            self.set_action(id, "land", true, true, false);
            return;
        }
        let action = &mut self.host.shape(id).animation.action;
        if let Some(action) = action.as_mut().filter(|a| a.number == LAND) {
            match now {
                Some(_) => (action.thread.forward, action.thread.pace) = (false, RISE_PACE),
                None => action.waits = false,
            }
        }
    }
    fn pick_action(&mut self, id: u32, model: &Model, jets: bool) {
        let place = self.host.transform(id);
        let shape = self.host.shape(id);
        let mounted = shape.mount.is_some();
        if mounted && shape.animation.action.is_some_and(|a| !a.own) {
            return;
        }
        let crate::collision::V(x, y, z) = shape.body.velocity;
        let airborne = shape.animation.airborne;
        let (mut name, mut forward) = ("root", true);
        if mounted {
        } else if airborne > 0 && z < FALL_SPEED {
            name = "fall";
        } else if airborne >= AIR_TICKS {
            name = if jets { "jet" } else { "root" };
        } else {
            let own = crate::engine::matrix::transpose(place.rotation);
            let velocity = crate::engine::matrix::apply(own, [x, y, z]);
            let mut most = WALK_SPEED;
            for way in ["run", "back", "side"] {
                let Some(sequence) = model.find_sequence(way) else {
                    continue;
                };
                let travel: Vector = model.sequences[sequence].travel;
                let far = travel.iter().map(|n| n * n).sum::<f32>().sqrt();
                if far == 0. {
                    continue;
                }
                let speed: f32 = (0..3).map(|i| velocity[i] * travel[i] / far).sum();
                if speed > most {
                    (most, name, forward) = (speed, way, true);
                } else if way == "side" && -speed > most {
                    (most, name, forward) = (-speed, way, false);
                }
            }
        }
        self.set_action(id, name, forward, false, false);
        // Walking to the other side uses the same sequence backwards.
        if let Some(action) = &mut self.host.shape(id).animation.action {
            action.thread.forward = forward;
        }
    }
}

fn numbered(model: &Model) -> impl Iterator<Item = Option<usize>> {
    let own = OWN.map(|name| model.find_sequence(name));
    let others = (0..model.sequences.len()).filter(move |i| !own.contains(&Some(*i)));
    own.into_iter().chain(others.map(Some))
}
fn number_of(model: &Model, sequence: usize) -> usize {
    let mut all = numbered(model);
    all.position(|own| own == Some(sequence)).unwrap_or(0)
}
fn thread<'a>(vm: &'a mut Vm<Sim>, a: &[Rc<str>]) -> Option<&'a mut Thread> {
    let slot = to_int(&a[1]) as usize;
    let threads = &mut vm.host.shape(this(a)).animation.threads;
    threads.get_mut(slot)?.as_mut()
}
fn seconds(text: &str) -> f32 {
    (to_float(text) as f32 * 0.001).max(0.)
}

const CALLS: &[Row] = &[
    // Slot and sequence. Without a sequence a paused one goes on.
    ("ShapeBase", "playThread", |vm, a| {
        let slot = to_int(&a[1]) as usize;
        if slot >= SLOTS {
            return false.into();
        }
        let Some(name) = a.get(2) else {
            let thread = thread(vm, a);
            return thread.map(|t| t.play = Play::Runs).is_some().into();
        };
        let model = vm.shape_model(this(a));
        let Some(sequence) = model.and_then(|m| m.find_sequence(name)) else {
            return false.into();
        };
        let thread = &mut vm.host.shape(this(a)).animation.threads[slot];
        let same = |t: &Thread| t.sequence == sequence && t.play == Play::Runs;
        if !thread.as_ref().is_some_and(same) {
            *thread = Some(Thread::new(sequence));
        }
        true.into()
    }),
    ("ShapeBase", "stopThread", |vm, a| {
        let thread = thread(vm, a).filter(|t| t.play != Play::Stops);
        let stop = |t: &mut Thread| (t.play, t.at) = (Play::Stops, 0.);
        thread.map(stop).is_some().into()
    }),
    ("ShapeBase", "pauseThread", |vm, a| {
        let thread = thread(vm, a).filter(|t| t.play != Play::Pauses);
        thread.map(|t| t.play = Play::Pauses).is_some().into()
    }),
    ("ShapeBase", "setThreadDir", |vm, a| {
        let forward = truth(&a[2]);
        let turn = |t: &mut Thread| {
            if t.forward != forward {
                (t.forward, t.ended) = (forward, false);
            }
        };
        thread(vm, a).map(turn).is_some().into()
    }),
    // Sequence, whether to stay at its end, and whether the player's own view
    // moves along.
    ("Player", "setActionThread", |vm, a| {
        let holds = a.get(2).is_some_and(|text| truth(text));
        // Scripts cannot ask for the pose at rest.
        let known = !a[1].eq_ignore_ascii_case(OWN[0]);
        let known = known && vm.set_action(this(a), &a[1], true, true, holds);
        let bends = a.get(3).is_some_and(|text| truth(text));
        if let Some(action) = &mut vm.host.shape(this(a)).animation.action {
            action.bends = if known { bends } else { action.bends };
        }
        known.into()
    }),
    ("Player", "setArmThread", |vm, a| {
        let model = vm.shape_model(this(a));
        let sequence = model.as_ref().and_then(|model| model.find_sequence(&a[1]));
        let animation = &mut vm.host.shape(this(a)).animation;
        if let (Some(model), Some(sequence)) = (model, sequence) {
            animation.arm_number = Some(number_of(&model, sequence));
        }
        let arm = &mut animation.arm;
        let changed = sequence.is_some() && *arm != sequence;
        *arm = sequence.or(*arm);
        changed.into()
    }),
    // Length and delay in milliseconds, and whether it disappears.
    ("ShapeBase", "startFade", |vm, a| {
        vm.host.shape(this(a)).animation.fade = Some(Fade {
            time: seconds(&a[1]),
            wait: seconds(&a[2]),
            elapsed: 0.,
            out: truth(&a[3]),
        });
        ().into()
    }),
    // These only change how something looks.
    ("ShapeBase", "setInvincibleMode", |_, _| ().into()),
    ("ShapeBase", "setMomentumVector", |_, _| ().into()),
];
