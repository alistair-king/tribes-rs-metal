//! What is on screen, as far as scripts can tell: the main window's content,
//! the dialogs above it, and the text and state of controls. Nothing is drawn.
use super::{
    methods::{add_rows, this, truth, Row},
    Sim, ROOT,
};
use crate::engine::vm::{number::to_int, Objects, Vm};
use std::{collections::HashMap, rc::Rc};

#[derive(Default)]
pub(super) struct Screen {
    content: Option<u32>,
    /// Lowest first, each with its layer.
    dialogs: Vec<(u32, u32)>,
    awake: Vec<u32>,
    values: HashMap<u32, Rc<str>>,
    inactive: Vec<u32>,
    cursor: bool,
}
impl Screen {
    /// The player points at things instead of turning.
    pub(super) fn shows_cursor(&self) -> bool {
        self.cursor
    }
    pub(super) fn forget(&mut self, id: u32) {
        self.content = self.content.filter(|content| *content != id);
        self.dialogs.retain(|(_, dialog)| *dialog != id);
        self.awake.retain(|control| *control != id);
        self.inactive.retain(|control| *control != id);
        self.values.remove(&id);
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

/// Children wake before the control that holds them.
fn wake(vm: &mut Vm<Sim>, id: u32) {
    for child in members(vm, id) {
        wake(vm, child);
    }
    if vm.host.get(id).is_some() && !vm.host.screen.awake.contains(&id) {
        vm.host.screen.awake.push(id);
        vm.notify(id, "onWake", &[]);
    }
}
fn sleep(vm: &mut Vm<Sim>, id: u32) {
    for child in members(vm, id) {
        sleep(vm, child);
    }
    let awake = &mut vm.host.screen.awake;
    if let Some(i) = awake.iter().position(|control| *control == id) {
        awake.remove(i);
        vm.notify(id, "onSleep", &[]);
    }
}
fn members(vm: &Vm<Sim>, id: u32) -> Vec<u32> {
    let object = vm.host.get(id);
    object.map(|o| o.members.clone()).unwrap_or_default()
}
fn control(vm: &Vm<Sim>, name: &str) -> Option<u32> {
    let id = vm.host.find(name)?;
    Some(id).filter(|id| vm.host.is_a(*id, "GuiControl"))
}
fn close(vm: &mut Vm<Sim>, dialog: u32) {
    let dialogs = &mut vm.host.screen.dialogs;
    if let Some(i) = dialogs.iter().position(|(_, id)| *id == dialog) {
        dialogs.remove(i);
        sleep(vm, dialog);
    }
}

const CALLS: &[Row] = &[
    ("", "createCanvas", |vm, _| {
        if vm.host.find("Canvas").is_none() {
            let canvas = vm.add_built_in("GuiCanvas", "Canvas");
            vm.host.add_member(ROOT, canvas);
        }
        true.into()
    }),
    ("GuiCanvas", "setContent", |vm, a| {
        let Some(content) = control(vm, &a[1]) else {
            return ().into();
        };
        let old = vm.host.screen.content.replace(content);
        if let Some(old) = old.filter(|old| *old != content) {
            sleep(vm, old);
        }
        wake(vm, content);
        ().into()
    }),
    ("GuiCanvas", "getContent", |vm, _| {
        vm.host.screen.content.map_or((-1).into(), Into::into)
    }),
    ("GuiCanvas", "pushDialog", |vm, a| {
        let Some(dialog) = control(vm, &a[1]) else {
            return ().into();
        };
        let layer = a.get(2).map_or(0, |layer| to_int(layer));
        let dialogs = &mut vm.host.screen.dialogs;
        dialogs.retain(|(_, id)| *id != dialog);
        let above = dialogs.partition_point(|(other, _)| *other <= layer);
        dialogs.insert(above, (layer, dialog));
        wake(vm, dialog);
        ().into()
    }),
    ("GuiCanvas", "popDialog", |vm, a| {
        let dialog = match a.get(1) {
            Some(name) => control(vm, name),
            None => vm.host.screen.dialogs.last().map(|(_, id)| *id),
        };
        if let Some(dialog) = dialog {
            close(vm, dialog);
        }
        ().into()
    }),
    ("GuiCanvas", "popLayer", |vm, a| {
        let layer = a.get(1).map_or(0, |layer| to_int(layer));
        let dialogs = vm.host.screen.dialogs.clone();
        for (_, dialog) in dialogs.into_iter().filter(|(other, _)| *other == layer) {
            close(vm, dialog);
        }
        ().into()
    }),
    ("GuiCanvas", "cursorOn", |vm, _| {
        vm.host.screen.cursor = true;
        ().into()
    }),
    ("GuiCanvas", "cursorOff", |vm, _| {
        vm.host.screen.cursor = false;
        ().into()
    }),
    ("GuiCanvas", "isCursorOn", |vm, _| {
        vm.host.screen.cursor.into()
    }),
    ("GuiCanvas", "repaint", |_, _| ().into()),
    ("GuiCanvas", "reset", |_, _| ().into()),
    ("GuiCanvas", "setCursor", |_, _| ().into()),
    ("GuiControl", "isAwake", |vm, a| {
        vm.host.screen.awake.contains(&this(a)).into()
    }),
    ("GuiControl", "setValue", |vm, a| {
        vm.host.screen.values.insert(this(a), a[1].clone());
        ().into()
    }),
    ("GuiControl", "getValue", |vm, a| {
        let value = vm.host.screen.values.get(&this(a)).cloned();
        value.unwrap_or_default().into()
    }),
    ("GuiControl", "setVisible", |vm, a| {
        vm.host.set(this(a), "visible", &a[1]);
        ().into()
    }),
    ("GuiControl", "isVisible", |vm, a| {
        vm.host.text(this(a), "visible").into()
    }),
    ("GuiControl", "setActive", |vm, a| {
        let inactive = &mut vm.host.screen.inactive;
        inactive.retain(|id| *id != this(a));
        if !truth(&a[1]) {
            inactive.push(this(a));
        }
        ().into()
    }),
    ("GuiControl", "isActive", |vm, a| {
        (!vm.host.screen.inactive.contains(&this(a))).into()
    }),
    // Not built yet, and nothing like the set functions of the same name.
    ("GuiPopUpMenuCtrl", "add", |_, _| ().into()),
    ("GuiPopUpMenuCtrl", "clear", |_, _| ().into()),
    ("GuiTextListCtrl", "clear", |_, _| ().into()),
    ("GuiTreeViewCtrl", "clear", |_, _| ().into()),
    ("ShellFancyTextList", "clear", |_, _| ().into()),
    ("ShellLaunchMenu", "add", |_, _| ().into()),
    ("ShellLaunchMenu", "clear", |_, _| ().into()),
    ("ShellTabGroupCtrl", "clear", |_, _| ().into()),
];
