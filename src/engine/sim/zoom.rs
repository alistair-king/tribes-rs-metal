//! The angle that the player sees from left to right. Scripts ask for one, and
//! the view gets there bit by bit.
use super::{
    methods::{add_rows, Row},
    Sim,
};
use crate::engine::vm::{number::to_float, Vm};
use std::ops::RangeInclusive;

/// Scripts read the angle of the moment here.
const GLOBAL: &str = "cameraFov";
const ANGLES: RangeInclusive<f32> = 1.0..=179.;
/// Milliseconds for a quarter turn.
const SLOWEST: f32 = 2000.;

pub(super) struct Zoom {
    wanted: f32,
    /// Milliseconds for a quarter turn. 0 is at once.
    time: f32,
}
impl Default for Zoom {
    fn default() -> Self {
        Self {
            wanted: 90.,
            time: 0.,
        }
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
fn angle(text: &str) -> f32 {
    (to_float(text) as f32).clamp(*ANGLES.start(), *ANGLES.end())
}

impl Vm<Sim> {
    pub(super) fn field_of_view(&self) -> f32 {
        to_float(&self.global(GLOBAL)) as f32
    }
    /// Take over the angle that somebody else saw.
    pub(super) fn show_width(&mut self, width: f32) {
        self.host.zoom.wanted = width.clamp(*ANGLES.start(), *ANGLES.end());
        self.set_global(GLOBAL, f64::from(self.host.zoom.wanted));
    }
    /// Get closer to what the script wants.
    pub(super) fn zoom(&mut self, seconds: f32) {
        let (now, Zoom { wanted, time }) = (self.field_of_view(), &self.host.zoom);
        if now == *wanted {
            return;
        }
        let step = match *time {
            0. => f32::MAX,
            time => 90. * seconds * 1000. / time,
        };
        let next = now + (wanted - now).clamp(-step, step);
        self.set_global(GLOBAL, f64::from(next));
    }
}

const CALLS: &[Row] = &[
    ("", "setFov", |vm, a| {
        vm.host.zoom.wanted = angle(&a[0]);
        ().into()
    }),
    ("", "setDefaultFov", |vm, a| {
        // Someone who looks closer does not notice.
        if vm.field_of_view() == vm.host.zoom.wanted {
            vm.host.zoom.wanted = angle(&a[0]);
        }
        ().into()
    }),
    ("", "setZoomSpeed", |vm, a| {
        vm.host.zoom.time = (to_float(&a[0]) as f32).trunc().clamp(0., SLOWEST);
        ().into()
    }),
];
