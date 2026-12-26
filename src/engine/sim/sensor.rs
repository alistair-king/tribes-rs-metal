//! Sensors: which team sees which target, and what jams the view. Each target
//! gets a new look about once a second, as in the original.
use super::{
    shape::{Health, Shape},
    space::{center, forward},
    targets::Sensed,
    Sim,
};
use crate::engine::{
    matrix::Vector,
    vm::{number::to_float, Objects, Vm},
};

/// A full round of all targets takes this many ticks.
const ROUND: usize = 32;
const BLOCKING: [&str; 3] = ["ShapeBase", "Terrain", "Interior"];

/// The teams that see a target, by what their best sensor can cope with.
#[derive(Default)]
struct Seen {
    plain: u32,
    passive_jammed: u32,
    cloaked: u32,
    active_jammed: u32,
}

impl Vm<Sim> {
    /// Look at the next few targets.
    pub(super) fn tick_sensors(&mut self) {
        let used = self.host.targets.watched().len();
        for _ in 0..used / ROUND + 1 {
            let Some(id) = self.host.targets.next_watched() else {
                return;
            };
            self.look_at(id);
        }
    }
    /// Where a sensor looks from, or what it looks at.
    fn spot(&mut self, object: u32) -> Vector {
        if self.host.is_a(object, "Player") {
            self.eye(object).position
        } else {
            center(self.world_box(object))
        }
    }
    fn look_at(&mut self, id: usize) {
        let Some(watched) = self.host.targets.watched_at(id) else {
            return;
        };
        let object = watched.object;
        let place = self.spot(object);
        let mut seen = Seen::default();
        // Hidden by a jammer, and whether that is an enemy's.
        let (mut hidden, mut jammed) = (false, false);
        for other in self.host.targets.watched() {
            let Some(sensor) = self.host.find(&other.sensor) else {
                continue;
            };
            let is_on = |vm: &Self, name| vm.host.is_on(sensor, name);
            let jams = is_on(self, "jams");
            if other.object == object {
                hidden |= jams;
                continue;
            }
            let works = |shape: &Shape| shape.health == Health::Enabled;
            if !self.host.shapes.get(&other.object).is_some_and(works) {
                continue;
            }
            let team = 1u32.wrapping_shl(other.group);
            let decided = watched.decided & team != 0;
            if decided && !jams {
                continue;
            }
            let from = self.spot(other.object);
            let way: Vector = std::array::from_fn(|i| place[i] - from[i]);
            let far = way.iter().map(|n| n * n).sum::<f32>().sqrt();
            let blocked = |vm: &mut Self| vm.is_view_blocked(from, place, &[object, other.object]);
            let mut clear = None;
            if !decided && is_on(self, "detects") {
                let mask = if is_on(self, "detectsActiveJammed") {
                    &mut seen.active_jammed
                } else if is_on(self, "detectsCloaked") {
                    &mut seen.cloaked
                } else if is_on(self, "detectsPassiveJammed") {
                    &mut seen.passive_jammed
                } else {
                    &mut seen.plain
                };
                if *mask & team == 0 && self.is_in_range(sensor, other.object, object, way, far) {
                    if is_on(self, "detectsUsingLOS") {
                        clear = Some(!blocked(self));
                    }
                    if clear != Some(false) {
                        *mask |= team;
                    }
                }
            }
            let own = other.group == watched.group;
            let only_group = is_on(self, "jamsOnlyGroup");
            let settled = match own {
                true => hidden,
                false => hidden && jammed || jammed && only_group,
            };
            if !jams || settled || far > self.host.number(sensor, "jamRadius") {
                continue;
            }
            if is_on(self, "jamsUsingLOS") && clear != Some(true) && blocked(self) {
                continue;
            }
            if own {
                hidden = true;
            } else {
                // The original really does undo the own team's jammer here.
                (hidden, jammed) = (!only_group, true);
            }
        }
        let shape = self.host.shapes.get(&object);
        let (cloaked, quiet) = shape.map_or((false, false), |s| (s.cloaked, s.passive_jammed));
        let mut visible = seen.active_jammed;
        if !hidden {
            visible |= seen.cloaked;
            if !cloaked {
                visible |= seen.passive_jammed;
                if !quiet {
                    visible |= seen.plain;
                }
            }
        }
        let sensed = Sensed { visible, jammed };
        self.host.targets.sensed(id, sensed);
        if jammed {
            self.force_uncloak(object, "jammed");
        }
    }
    /// Range, speed and field of view.
    fn is_in_range(
        &mut self,
        sensor: u32,
        watcher: u32,
        object: u32,
        way: Vector,
        far: f32,
    ) -> bool {
        let n = |vm: &Self, name| vm.host.number(sensor, name);
        if far > n(self, "detectRadius") {
            return false;
        }
        let slowest = n(self, "detectMinVelocity");
        if slowest > 0. && self.host.shape(object).body.velocity.length() < slowest {
            return false;
        }
        if !self.host.is_on(sensor, "detectsFOVOnly") {
            return true;
        }
        let ahead = forward(self.eye(watcher).rotation);
        let along = (0..3).map(|i| way[i] * ahead[i]).sum::<f32>() / far.max(f32::EPSILON);
        let mut angle = n(self, "detectFOV");
        if self.host.is_on(sensor, "useObjectFOV") {
            angle = self.host.field_of_view(watcher);
            // Something too small to notice does not count.
            let [low, high] = self.world_box(object);
            let size = (0..3).map(|i| (high[i] - low[i]).powi(2)).sum::<f32>() * 0.25;
            let across = far * (angle * 0.5).to_radians().tan();
            let share = 100. * size.sqrt() / across.max(f32::EPSILON);
            if share < n(self, "detectFOVPercent") {
                return false;
            }
        }
        along >= (angle * 0.5).to_radians().cos()
    }
    fn is_view_blocked(&mut self, from: Vector, to: Vector, pair: &[u32; 2]) -> bool {
        let mask = self.types(&BLOCKING);
        let mounts = pair.iter().filter_map(|id| Some(self.host.mount(*id)?.0));
        let exempt: Vec<_> = pair.iter().copied().chain(mounts).collect();
        self.cast(from, to, mask, &exempt).is_some()
    }
    fn force_uncloak(&mut self, id: u32, reason: &str) {
        if self.host.shapes.get(&id).is_some_and(|s| s.cloaked) {
            self.notify_data(id, "onForceUncloak", &[reason.into()]);
        }
    }
}
impl Sim {
    fn field_of_view(&self, id: u32) -> f32 {
        let data = self.reference(id, "dataBlock");
        data.map_or(0., |d| to_float(&self.text(d, "cameraDefaultFov")) as f32)
    }
}
