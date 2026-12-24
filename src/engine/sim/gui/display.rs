//! The window as scripts see it.
use super::super::{methods::Row, Sim};
use super::layout::int;
use crate::engine::{
    draw,
    vm::{Value, Vm},
};
use std::rc::Rc;

/// Scripts compare this name with those of old drivers.
const DEVICE: &str = "OpenGL";
/// Sizes that the settings offer. Wider ones than in the original fit today's
/// screens.
const SIZES: [[i32; 2]; 8] = [
    [640, 480],
    [800, 600],
    [1024, 768],
    [1152, 864],
    [1280, 800],
    [1440, 900],
    [1600, 1000],
    [1920, 1080],
];

/// A size for the window that the player chose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub size: [i32; 2],
    pub full: bool,
}

impl Vm<Sim> {
    /// A change that scripts asked for since the last call.
    pub fn new_mode(&mut self) -> Option<Mode> {
        self.host.screen.mode.take()
    }
}
fn show(vm: &mut Vm<Sim>, size: [i32; 2], full: bool) -> Value {
    if size.iter().any(|n| *n <= 0) {
        return false.into();
    }
    vm.set_global("pref::Video::displayDevice", DEVICE);
    let text = format!("{} {} 32", size[0], size[1]);
    vm.set_global("pref::Video::resolution", text);
    vm.set_global("pref::Video::fullScreen", i32::from(full));
    vm.host.screen.mode = Some(Mode { size, full });
    true.into()
}
/// Width, height and perhaps depth before the choice of the whole screen.
fn choose(vm: &mut Vm<Sim>, a: &[Rc<str>], full: usize) -> Value {
    let full = match a.get(full) {
        Some(full) => super::truth(full),
        None => is_full(vm),
    };
    let size = [0, 1].map(|i| a.get(i).map_or(0, |n| int(n)));
    show(vm, size, full)
}
fn is_full(vm: &Vm<Sim>) -> bool {
    super::truth(&vm.global("pref::Video::fullScreen"))
}
/// The next size in a direction.
fn walk(vm: &mut Vm<Sim>, by: isize) -> Value {
    let now = vm.host.screen.size[0];
    let near = SIZES.iter().position(|size| size[0] >= now);
    let i = near.unwrap_or(SIZES.len() - 1).saturating_add_signed(by);
    let full = is_full(vm);
    match SIZES.get(i) {
        Some(size) => show(vm, *size, full),
        None => false.into(),
    }
}

pub(super) const CALLS: &[Row] = &[
    ("", "getDisplayDeviceList", |_, _| DEVICE.into()),
    ("", "setDisplayDevice", |vm, a| match a.len() {
        1 => true.into(),
        _ => choose(vm, &a[1..], 3),
    }),
    ("", "getResolutionList", |_, _| {
        let sizes = SIZES.map(|[w, h]| format!("{w} {h} 32"));
        sizes.join("\t").into()
    }),
    ("", "getResolution", |vm, _| {
        let [w, h] = vm.host.screen.size;
        format!("{w} {h} 32").into()
    }),
    ("", "getDesktopResolution", |_, _| {
        // Without a screen every size is as good as another.
        let [w, h] = draw::screen().unwrap_or([i32::from(i16::MAX); 2]);
        format!("{w} {h} 32").into()
    }),
    ("", "getVideoDriverInfo", |_, _| "Apple\tMetal\t\t".into()),
    ("", "isDeviceFullScreenOnly", |_, _| false.into()),
    ("", "isFullScreen", |vm, _| is_full(vm).into()),
    ("", "setScreenMode", |vm, a| choose(vm, a, 3)),
    ("", "setResolution", |vm, a| choose(vm, a, usize::MAX)),
    ("", "setRes", |vm, a| choose(vm, a, usize::MAX)),
    ("", "nextResolution", |vm, _| walk(vm, 1)),
    ("", "prevResolution", |vm, _| walk(vm, -1)),
    ("", "toggleFullScreen", |vm, _| {
        let (size, full) = (vm.host.screen.size, is_full(vm));
        show(vm, size, !full)
    }),
];
