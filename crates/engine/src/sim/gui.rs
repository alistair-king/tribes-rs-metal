//! The interface: a tree of controls that scripts and `.gui` files build. This
//! file has what all controls share, and the canvas that shows them.
use super::{
    methods::{add_rows, this, truth, Row},
    Sim, ROOT,
};
use crate::vm::{number::to_int, Objects, Vm};
use std::{collections::HashMap, rc::Rc};

pub mod art;
mod beacons;
mod browser;
mod chat;
mod controls;
pub mod display;
mod edit;
mod events;
mod hud;
mod icons;
mod layout;
mod lists;
mod log;
mod look;
pub mod map;
mod markers;
mod meters;
pub mod paint;
mod popup;
mod rich;
mod scroll;
mod shell;
mod slots;
mod tabs;
mod tree;
pub mod views;
mod window;

pub use layout::Rect;

/// What a control remembers besides its fields.
struct Control {
    active: bool,
    awake: bool,
    /// The text on it, or in it.
    text: Rc<str>,
    /// The field `text` when `text` was last set. Only another one counts, or a
    /// screen that opens again would forget what scripts put there.
    given: Rc<str>,
    /// For buttons that stay down.
    on: bool,
    /// What `variable` held when they last agreed.
    seen: Rc<str>,
}
impl Default for Control {
    fn default() -> Self {
        Self {
            active: true,
            awake: false,
            text: "".into(),
            given: "".into(),
            on: false,
            seen: "".into(),
        }
    }
}

pub(super) struct Screen {
    pub art: art::Art,
    looks: HashMap<u32, Rc<look::Look>>,
    size: [i32; 2],
    content: Option<u32>,
    /// Lowest first, each with its layer.
    dialogs: Vec<(u32, u32)>,
    controls: HashMap<u32, Control>,
    cursor: bool,
    /// What beacons are called, by their kind.
    pub beacons: [Rc<str>; 3],
    /// Milliseconds, for things that blink.
    pub clock: u32,
    mouse: events::Mouse,
    /// Where typing goes.
    focus: Option<u32>,
    slots: HashMap<u32, slots::Slots>,
    scores: HashMap<u32, hud::Score>,
    /// When each clock shows zero, in game time.
    clocks: HashMap<u32, i64>,
    pages: HashMap<u32, Rc<rich::Page>>,
    /// Messages by list, and the list that a control shows.
    vectors: HashMap<u32, Vec<chat::Line>>,
    attached: HashMap<u32, u32>,
    edits: HashMap<u32, edit::Edit>,
    clipboard: Vec<u8>,
    lists: HashMap<u32, lists::List>,
    menus: HashMap<u32, popup::Menu>,
    /// The menu that is open.
    open: Option<popup::Open>,
    tabs: HashMap<u32, tabs::Tabs>,
    votes: HashMap<u32, meters::Votes>,
    maps: HashMap<u32, map::Map>,
    trees: HashMap<u32, tree::Tree>,
    pub models: HashMap<u32, views::Model>,
    /// The pictures of animated icons.
    films: HashMap<Box<str>, Rc<[Rc<str>]>>,
    /// The shift key is down, so a click adds to what is selected.
    pub many: bool,
    /// Kinds of marks that the player switched off.
    hidden_marks: [bool; markers::KINDS.len()],
    /// The task that stays on screen.
    kept_goal: Option<u32>,
    /// What the window should become.
    mode: Option<display::Mode>,
}
impl Default for Screen {
    fn default() -> Self {
        Self {
            beacons: ["Target Beacon", "Marker Beacon", "Bomb Target"].map(Rc::from),
            art: art::Art::default(),
            looks: HashMap::new(),
            size: [640, 480],
            content: None,
            dialogs: Vec::new(),
            controls: HashMap::new(),
            cursor: false,
            clock: 0,
            mouse: events::Mouse::default(),
            focus: None,
            slots: HashMap::new(),
            scores: HashMap::new(),
            clocks: HashMap::new(),
            pages: HashMap::new(),
            vectors: HashMap::new(),
            attached: HashMap::new(),
            edits: HashMap::new(),
            clipboard: Vec::new(),
            lists: HashMap::new(),
            menus: HashMap::new(),
            open: None,
            tabs: HashMap::new(),
            votes: HashMap::new(),
            maps: HashMap::new(),
            trees: HashMap::new(),
            models: HashMap::new(),
            films: HashMap::new(),
            many: false,
            hidden_marks: Default::default(),
            kept_goal: None,
            mode: None,
        }
    }
}
impl Screen {
    /// The player points at things instead of turning.
    pub(super) fn shows_cursor(&self) -> bool {
        self.cursor
    }
    pub(super) fn tick(&mut self, clock: u32) {
        self.clock = clock;
    }
    pub(super) fn content(&self) -> Option<u32> {
        self.content
    }
    /// What is on screen, lowest first.
    fn roots(&self) -> Vec<u32> {
        let dialogs = self.dialogs.iter().map(|(_, id)| *id);
        self.content.into_iter().chain(dialogs).collect()
    }
    fn is_root(&self, id: u32) -> bool {
        self.content == Some(id) || self.dialogs.iter().any(|(_, dialog)| *dialog == id)
    }
    pub(super) fn forget(&mut self, id: u32) {
        self.content = self.content.filter(|content| *content != id);
        self.focus = self.focus.filter(|focus| *focus != id);
        self.dialogs.retain(|(_, dialog)| *dialog != id);
        self.controls.remove(&id);
        self.mouse.forget(id);
        self.looks.remove(&id);
        self.slots.remove(&id);
        self.scores.remove(&id);
        self.clocks.remove(&id);
        self.pages.remove(&id);
        self.vectors.remove(&id);
        self.attached
            .retain(|view, vector| *view != id && *vector != id);
        self.edits.remove(&id);
        self.lists.remove(&id);
        self.menus.remove(&id);
        self.open = self.open.take().filter(|open| open.id != id);
        self.tabs.remove(&id);
        self.votes.remove(&id);
        self.maps.remove(&id);
        self.trees.remove(&id);
        self.models.remove(&id);
    }
    /// A field changed, so the profile it may belong to is out of date.
    pub(super) fn changed(&mut self, id: u32) {
        self.looks.remove(&id);
    }
    fn control(&mut self, id: u32) -> &mut Control {
        self.controls.entry(id).or_default()
    }
    pub(super) fn map(&self, id: u32) -> Option<&map::Map> {
        self.maps.get(&id)
    }
    fn is_awake(&self, id: u32) -> bool {
        self.controls.get(&id).is_some_and(|c| c.awake)
    }
    fn is_active(&self, id: u32) -> bool {
        self.controls.get(&id).is_none_or(|c| c.active)
    }
    fn is_on(&self, id: u32) -> bool {
        self.controls.get(&id).is_some_and(|c| c.on)
    }
    fn shown(&self, id: u32) -> Rc<str> {
        let control = self.controls.get(&id);
        control.map(|c| c.text.clone()).unwrap_or_default()
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    for table in [
        CANVAS,
        CONTROL,
        browser::CALLS,
        controls::CALLS,
        display::CALLS,
        edit::CALLS,
        hud::CALLS,
        lists::CALLS,
        map::CALLS,
        markers::CALLS,
        popup::CALLS,
        rich::CALLS,
        scroll::CALLS,
        slots::CALLS,
        tabs::CALLS,
        tree::CALLS,
        views::CALLS,
    ] {
        add_rows(vm, table);
    }
    for table in &lists::ROWS {
        add_rows(vm, table);
    }
    for table in &lists::PLACES {
        add_rows(vm, table);
    }
    for table in &lists::STYLES {
        add_rows(vm, table);
    }
    for table in &lists::ORDERS {
        add_rows(vm, table);
    }
    for table in &meters::VOTES {
        add_rows(vm, table);
    }
    chat::register(vm);
    for (global, tag) in map::TYPES {
        let tag = vm.add_tag(tag);
        vm.set_global(global, tag);
    }
}

impl Vm<Sim> {
    /// Children wake before the control that holds them.
    fn wake(&mut self, id: u32) {
        for child in self.members(id) {
            self.wake(child);
        }
        if self.host.get(id).is_some() && !self.host.screen.is_awake(id) {
            self.host.screen.control(id).awake = true;
            self.prepare(id);
            self.notify(id, "onWake", &[]);
        }
    }
    fn sleep(&mut self, id: u32) {
        for child in self.members(id) {
            self.sleep(child);
        }
        if self.host.screen.is_awake(id) {
            self.host.screen.control(id).awake = false;
            self.host.screen.mouse.forget(id);
            self.notify(id, "onSleep", &[]);
        }
    }
    /// Scripts hide a dialog before they close it, and don't show it again when
    /// they open it. The original only asks what is inside.
    fn shows(&self, id: u32) -> bool {
        &*self.host.text(id, "visible") == "1" || self.host.screen.is_root(id)
    }
    fn members(&self, id: u32) -> Vec<u32> {
        let object = self.host.get(id);
        object.map(|o| o.members.clone()).unwrap_or_default()
    }
    /// The control that holds another one.
    fn holder(&self, id: u32) -> Option<u32> {
        let group = self.host.get(id)?.group?;
        Some(group).filter(|id| self.host.get(*id).is_some() && self.host.is_a(*id, "GuiControl"))
    }
    /// The highest control that does not leave it to others decides whether the
    /// player points or turns.
    fn update_cursor(&mut self) {
        let roots = self.host.screen.roots().into_iter().rev();
        let mut roots = roots.filter(|id| !truth(&self.host.text(*id, "bypassHideCursor")));
        if let Some(id) = roots.next() {
            self.host.screen.cursor = !truth(&self.host.text(id, "hideCursor"));
        }
    }
    fn close(&mut self, dialog: u32) {
        let dialogs = &mut self.host.screen.dialogs;
        let Some(i) = dialogs.iter().position(|(_, id)| *id == dialog) else {
            return;
        };
        dialogs.remove(i);
        self.sleep(dialog);
        self.update_cursor();
        let top = self.host.screen.roots().last().copied();
        let focus = top.and_then(|top| self.first_tab(top));
        self.focus(focus);
    }
    /// A group that is on screen got another member, or lost it.
    pub(super) fn regrouped(&mut self, id: u32, group: u32) {
        if !self.host.is_a(id, "GuiControl") {
            return;
        }
        self.wrap_content(id, group);
        match self.host.screen.is_awake(group) {
            true => self.wake(id),
            false => self.sleep(id),
        }
    }
}

fn control(vm: &Vm<Sim>, name: &str) -> Option<u32> {
    let id = vm.host.find(name)?;
    Some(id).filter(|id| vm.host.is_a(*id, "GuiControl"))
}

const CANVAS: &[Row] = &[
    ("", "createCanvas", |vm, _| {
        if vm.host.find("Canvas").is_none() {
            let canvas = vm.add_built_in("GuiCanvas", "Canvas");
            vm.host.add_member(ROOT, canvas);
            display::restore(vm);
        }
        true.into()
    }),
    ("GuiCanvas", "setContent", |vm, a| {
        let Some(content) = control(vm, &a[1]) else {
            return ().into();
        };
        let old = vm.host.screen.content.replace(content);
        if let Some(old) = old.filter(|old| *old != content) {
            vm.sleep(old);
        }
        vm.fill_screen(content);
        vm.update_cursor();
        vm.wake(content);
        if vm.host.screen.dialogs.is_empty() {
            let focus = vm.first_tab(content);
            vm.focus(focus);
        }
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
        vm.fill_screen(dialog);
        // The dialog's own `onWake` may choose something else.
        let focus = vm.first_tab(dialog);
        vm.focus(focus);
        vm.update_cursor();
        vm.wake(dialog);
        ().into()
    }),
    ("GuiCanvas", "popDialog", |vm, a| {
        let dialog = match a.get(1) {
            Some(name) => control(vm, name),
            None => vm.host.screen.dialogs.last().map(|(_, id)| *id),
        };
        if let Some(dialog) = dialog {
            vm.close(dialog);
        }
        ().into()
    }),
    ("GuiCanvas", "popLayer", |vm, a| {
        let layer = a.get(1).map_or(0, |layer| to_int(layer));
        let dialogs = vm.host.screen.dialogs.clone();
        for (_, dialog) in dialogs.into_iter().filter(|(other, _)| *other == layer) {
            vm.close(dialog);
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
    ("GuiCanvas", "updateCursorState", |vm, _| {
        vm.update_cursor();
        ().into()
    }),
    ("GuiCanvas", "isCursorOn", |vm, _| {
        vm.host.screen.cursor.into()
    }),
    ("GuiCanvas", "getCursorPos", |vm, _| {
        layout::print(vm.host.screen.mouse.at).into()
    }),
    // Every frame is drawn from scratch, and the Mac draws the pointer.
    ("GuiCanvas", "repaint", |_, _| ().into()),
    ("GuiCanvas", "reset", |_, _| ().into()),
    ("GuiCanvas", "setCursor", |_, _| ().into()),
];

const CONTROL: &[Row] = &[
    ("GuiControl", "isAwake", |vm, a| {
        vm.host.screen.is_awake(this(a)).into()
    }),
    ("GuiControl", "setValue", |vm, a| {
        vm.set_value(this(a), &a[1]);
        ().into()
    }),
    ("GuiControl", "getValue", |vm, a| vm.value(this(a)).into()),
    ("GuiControl", "setVisible", |vm, a| {
        vm.host.set(this(a), "visible", &a[1]);
        ().into()
    }),
    ("GuiControl", "isVisible", |vm, a| {
        vm.host.text(this(a), "visible").into()
    }),
    ("GuiControl", "setActive", |vm, a| {
        vm.host.screen.control(this(a)).active = truth(&a[1]);
        ().into()
    }),
    ("GuiControl", "isActive", |vm, a| {
        vm.host.screen.is_active(this(a)).into()
    }),
    ("GuiControl", "makeFirstResponder", |vm, a| {
        let id = this(a);
        match truth(&a[1]) {
            true => vm.focus(Some(id)),
            false if vm.host.screen.focus == Some(id) => vm.focus(None),
            false => {}
        }
        ().into()
    }),
    ("GuiControl", "setProfile", |vm, a| {
        vm.host.set(this(a), "profile", &a[1]);
        ().into()
    }),
    ("GuiControl", "getPosition", |vm, a| {
        vm.host.text(this(a), "position").into()
    }),
    ("GuiControl", "getExtent", |vm, a| {
        vm.host.text(this(a), "extent").into()
    }),
    ("GuiControl", "getMinExtent", |vm, a| {
        vm.host.text(this(a), "minExtent").into()
    }),
    ("GuiControl", "setPosition", |vm, a| {
        let rect = vm.host.rect(this(a));
        vm.resize(this(a), [layout::int(&a[1]), layout::int(&a[2])], rect.size);
        ().into()
    }),
    ("GuiControl", "setExtent", |vm, a| {
        let rect = vm.host.rect(this(a));
        vm.resize(this(a), rect.at, [layout::int(&a[1]), layout::int(&a[2])]);
        ().into()
    }),
    ("GuiControl", "resize", |vm, a| {
        let [x, y, w, h] = std::array::from_fn(|i| layout::int(&a[i + 1]));
        vm.resize(this(a), [x, y], [w, h]);
        ().into()
    }),
];
