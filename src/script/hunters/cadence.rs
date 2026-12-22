//! AITask callback counters and the shared AI slicer. See docs/hunters-ai-evidence.md.
#[derive(Clone)]
pub(super) struct Clock {
    pub(super) due: bool,
    weight_period: i32,
    weight_left: i32,
    monitor_period: i32,
    monitor_left: i32,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            due: false,
            weight_period: 30,
            monitor_period: 30,
            weight_left: 0,
            monitor_left: 0,
        }
    }
}

#[derive(Clone)]
pub(super) struct Slicer {
    last_ms: u32,
    credit: f32,
}

impl Default for Slicer {
    fn default() -> Self {
        Self {
            last_ms: 0,
            credit: 2.,
        }
    }
}

impl Clock {
    pub(super) fn set_weight_freq(&mut self, value: i32) {
        self.weight_period = value.saturating_mul(3).max(1);
    }

    pub(super) fn set_monitor_freq(&mut self, value: i32) {
        self.monitor_period = value.max(1);
    }

    pub(super) fn schedule(&mut self, budget: &mut Slicer, now: u32) {
        self.due = self.weight(budget, now);
    }

    fn weight(&mut self, budget: &mut Slicer, now: u32) -> bool {
        self.weight_left -= 1;
        if budget.credit > 0. {
            if self.weight_left >= 0 {
                return false;
            }
            budget.credit -= 1.;
        } else {
            let elapsed = now.wrapping_sub(budget.last_ms);
            budget.credit = (budget.credit + elapsed as f32 / 30.).min(40.);
            budget.last_ms = now;
            // Refill benefits subsequent tasks. Allow a severely overdue callback anyway.
            if self.weight_left >= -50 {
                return false;
            }
        }
        self.weight_left = self.weight_period;
        true
    }

    pub(super) fn monitor(&mut self, activated: bool) -> bool {
        if activated {
            self.monitor_left = 0;
        }
        self.monitor_left -= 1;
        if self.monitor_left > 0 {
            return false;
        }
        self.monitor_left = self.monitor_period;
        true
    }
}

#[test]
fn task_counter_boundaries() {
    let mut clock = Clock::default();
    let mut budget = Slicer::default();
    clock.set_weight_freq(2);
    clock.set_monitor_freq(2);
    assert!(clock.weight(&mut budget, 0));
    clock.set_weight_freq(0);
    for _ in 0..6 {
        assert!(!clock.weight(&mut budget, 0));
    }
    assert!(clock.weight(&mut budget, 0));
    assert!(clock.monitor(true));
    assert!(!clock.monitor(false));
    assert!(clock.monitor(false));
    assert!(clock.monitor(true));
    clock.set_monitor_freq(-1);
    assert!(!clock.monitor(false));
    assert!(clock.monitor(false));
    assert!(clock.monitor(false));
}

#[test]
fn shared_budget_delays_and_bounds_work() {
    let mut budget = Slicer::default();
    let mut clocks = vec![Clock::default(); 4];
    assert!(clocks[0].weight(&mut budget, 0));
    assert!(clocks[1].weight(&mut budget, 0));
    assert!(!clocks[2].weight(&mut budget, 30));
    assert!(clocks[3].weight(&mut budget, 30));
    for _ in 1..50 {
        assert!(!clocks[2].weight(&mut budget, 30));
    }
    assert!(clocks[2].weight(&mut budget, 30));
    assert!(!clocks[0].weight(&mut budget, 3000));
    assert_eq!(budget.credit, 40.);
}
