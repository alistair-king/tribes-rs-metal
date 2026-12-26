//! What a bot chooses between. Each task is a namespace in the scripts. It
//! weighs itself now and then, and the heaviest one runs.
use super::Sim;
use crate::engine::{
    sim::methods::{add_rows, this, Row},
    vm::{number::to_int, Vm},
};
use std::rc::Rc;

/// Ticks between two calls of `weight` or `monitor`, until a script says so.
const PERIOD: i32 = 30;
/// Credit that a slicer can save up.
const MOST_CREDIT: f32 = 40.;
/// Waiting this many ticks too long is enough to run without credit.
const STARVED: i32 = -50;

pub(in crate::engine::sim) struct Task {
    weight: i32,
    weigh_every: i32,
    weigh_in: i32,
    watch_every: i32,
    watch_in: i32,
}
impl Default for Task {
    fn default() -> Self {
        Self {
            weight: 0,
            weigh_every: PERIOD,
            weigh_in: 0,
            watch_every: PERIOD,
            watch_in: 0,
        }
    }
}

impl Task {
    pub(super) fn weight(&self) -> i32 {
        self.weight
    }
}

/// Hands out turns, so that many bots do not all think in the same tick.
pub(super) struct Slicer {
    /// Milliseconds that earn one turn.
    pace: u32,
    credit: f32,
    last: u32,
}
impl Default for Slicer {
    fn default() -> Self {
        Self::new(30, 0)
    }
}
impl Slicer {
    pub fn new(pace: u32, now: u32) -> Self {
        Self {
            pace,
            credit: 2.,
            last: now,
        }
    }
    pub fn reset(&mut self, now: u32) {
        *self = Self::new(self.pace, now);
    }
    /// Count down and tell whether it is this one's turn.
    pub fn turn(&mut self, wait: &mut i32, period: i32, now: u32) -> bool {
        *wait -= 1;
        if self.credit <= 0. {
            let earned = now.saturating_sub(self.last) as f32 / self.pace as f32;
            self.credit = (self.credit + earned).min(MOST_CREDIT);
            self.last = now;
            if *wait >= STARVED {
                return false;
            }
        } else if *wait >= 0 {
            return false;
        }
        self.credit -= 1.;
        *wait = period;
        true
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Vm<Sim> {
    fn tell(&mut self, task: u32, what: &str, client: u32) {
        self.notify(task, what, &[client.to_string().into()]);
    }
    /// Weigh all tasks, change to the heaviest and let it watch.
    pub(super) fn run_tasks(&mut self, id: u32) {
        let now = self.host.time;
        let mut best: Option<(i32, u32)> = None;
        for task in self.host.bot(id).tasks.clone() {
            // The script of another task can have removed this one.
            let Some(entry) = self.host.tasks.get_mut(&task) else {
                continue;
            };
            let period = entry.weigh_every;
            let slicer = &mut self.host.minds.weighing;
            if slicer.turn(&mut entry.weigh_in, period, now) {
                self.tell(task, "weight", id);
            }
            let weight = self.host.tasks.get(&task).map(|task| task.weight);
            if let Some(weight) = weight.filter(|w| best.is_none_or(|(old, _)| *w > old)) {
                best = Some((weight, task));
            }
        }
        if self.host.get(id).is_none() {
            return;
        }
        let old = self.host.bot(id).task;
        if let Some((_, task)) = best.filter(|(_, task)| old != Some(*task)) {
            if let Some(old) = old {
                self.tell(old, "retire", id);
            }
            if let Some(entry) = self.host.tasks.get_mut(&task) {
                entry.watch_in = 0;
            }
            self.tell(task, "assume", id);
            if self.host.get(id).is_none() {
                return;
            }
            let bot = self.host.bot(id);
            // `assume` may have cleared the tasks.
            if bot.tasks.contains(&task) {
                (bot.task, bot.task_since) = (Some(task), now);
            }
        }
        let current = self.host.bot(id).task;
        let entry = current.and_then(|task| self.host.tasks.get_mut(&task));
        if let (Some(task), Some(entry)) = (current, entry) {
            entry.watch_in -= 1;
            if entry.watch_in <= 0 {
                entry.watch_in = entry.watch_every;
                self.tell(task, "monitor", id);
            }
        }
    }
    pub(super) fn add_task(&mut self, id: u32, name: &str) -> u32 {
        let class = self.host.classes.find("AITask").expect("a class");
        let task = self.host.insert(class, name, false);
        self.register_object(task);
        self.host.tasks.insert(task, Task::default());
        self.host.bot(id).tasks.push(task);
        self.tell(task, "init", id);
        task
    }
    pub(super) fn remove_task(&mut self, id: u32, task: u32) {
        if self.host.bot(id).task == Some(task) {
            self.tell(task, "retire", id);
            self.host.bot(id).task = None;
        }
        self.host.bot(id).tasks.retain(|other| *other != task);
        self.delete(task);
    }
    /// Tasks go without a word, unlike when one is removed.
    pub(super) fn clear_tasks(&mut self, id: u32) {
        let bot = self.host.bot(id);
        bot.task = None;
        for task in std::mem::take(&mut bot.tasks) {
            self.delete(task);
        }
    }
}

fn entry<'a>(vm: &'a mut Vm<Sim>, a: &[Rc<str>]) -> &'a mut Task {
    vm.host.tasks.entry(this(a)).or_default()
}

const CALLS: &[Row] = &[
    ("AITask", "setWeight", |vm, a| {
        entry(vm, a).weight = to_int(&a[1]) as i32;
        ().into()
    }),
    ("AITask", "getWeight", |vm, a| {
        entry(vm, a).weight.to_string().as_str().into()
    }),
    // Counted in threes, unlike the other one.
    ("AITask", "setWeightFreq", |vm, a| {
        let every = (to_int(&a[1]) as i32).saturating_mul(3).max(1);
        entry(vm, a).weigh_every = every;
        ().into()
    }),
    ("AITask", "setMonitorFreq", |vm, a| {
        entry(vm, a).watch_every = (to_int(&a[1]) as i32).max(1);
        ().into()
    }),
    ("AITask", "reWeight", |vm, a| {
        entry(vm, a).weigh_in = 0;
        ().into()
    }),
    ("AITask", "reMonitor", |vm, a| {
        entry(vm, a).watch_in = 0;
        ().into()
    }),
    ("AIObjectiveQ", "sortByWeight", |vm, a| {
        let queue = this(a);
        let mut members = vm.host.objects[&queue].members.clone();
        let weight = |id: &u32| to_int(&vm.host.text(*id, "weightLevel1")) as i32;
        members.sort_by_key(|id| std::cmp::Reverse(weight(id)));
        vm.host.objects.get_mut(&queue).unwrap().members = members;
        ().into()
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_are_shared_out() {
        let mut slicer = Slicer::new(30, 0);
        let mut waits = [0; 10];
        let mut turns = 0;
        for tick in 1..=300 {
            for wait in &mut waits {
                turns += u32::from(slicer.turn(wait, 5, tick * 32));
            }
        }
        // One for each 30 ms, however many ask.
        assert!((300..340).contains(&turns), "{turns}");
        let mut waits = [0];
        let mut slicer = Slicer::new(30, 0);
        let count = (1..=60).filter(|tick| slicer.turn(&mut waits[0], 5, tick * 32));
        assert_eq!(count.count(), 10);
    }
}
