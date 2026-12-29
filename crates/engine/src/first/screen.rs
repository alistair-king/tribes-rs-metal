//! The screens of the first game: menus, dialogs and the display in a match.
//! Its files hold trees of controls, and its scripts decide what they do.
//! Every control is an object of the world. What only screens need is here.
mod art;
mod commander;
pub mod file;
mod functions;
pub(super) mod gauges;
mod helpers;
mod input;
mod lists;
mod map;
mod markup;
mod paint;
mod server_info;
pub(super) mod servers;
pub(super) mod settings;
pub(super) mod shop;

use super::world::{self, World};
use crate::times::Meter;
use crate::vm::{Level, Vm};
use file::{Field, Stored};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

pub use art::{background, Art};
pub(super) use functions::register;
pub use input::event;
pub(super) use paint::{draw, Scenery, Window};
#[cfg(test)]
pub(super) use settings::wanted;

/// The players in the list beside the map.
#[cfg(test)]
pub(super) fn map_lines(world: &World) -> Vec<u32> {
    let lines = map::lines(world, map::PLAYERS).into_iter();
    lines.map(|(mark, _)| mark.id).collect()
}
/// Where the map shows a place.
#[cfg(test)]
pub(super) fn map_spot(world: &World, place: [f32; 2]) -> [f32; 2] {
    map::plan(world).unwrap().to_window(place)
}

/// Bits of `flags`.
const VISIBLE: u32 = 1;
/// The screen is gone when another one takes its place.
const TEMPORARY: u32 = 2;
/// The size that all screens were made for.
pub const USUAL: [i32; 2] = [640, 480];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Rect {
    pub at: [i32; 2],
    pub size: [i32; 2],
}
impl Rect {
    fn holds(&self, at: [i32; 2]) -> bool {
        (0..2).all(|i| (self.at[i]..self.at[i] + self.size[i]).contains(&at[i]))
    }
    fn both(&self, other: Self) -> Self {
        let at = [0, 1].map(|i| self.at[i].max(other.at[i]));
        let end = |i: usize| (self.at[i] + self.size[i]).min(other.at[i] + other.size[i]);
        Self {
            at,
            size: [0, 1].map(|i| (end(i) - at[i]).max(0)),
        }
    }
}

pub(super) struct Control {
    pub class: &'static str,
    pub fields: BTreeMap<&'static str, Field>,
    /// From the corner of the control around it.
    pub rect: Rect,
    pub is_visible: bool,
    pub is_active: bool,
    pub text: Rc<str>,
    /// Of a button that stays down.
    pub is_on: bool,
    /// Of a gauge or a slider.
    pub position: f32,
    pub list: lists::List,
    /// How many places a slider has, if it doesn't stop everywhere.
    pub steps: u32,
    /// The letters that are selected in a text, the cursor being the second.
    pub chosen: [usize; 2],
    /// Pixels that are out of sight at the top.
    pub scrolled: i32,
    /// Seconds since it appeared, for what moves or waits.
    pub age: f64,
}
impl Control {
    fn new(stored: &mut Stored) -> Self {
        let fields = std::mem::take(&mut stored.fields);
        let number = |field: &str| match fields.get(field) {
            Some(Field::Number(n)) => *n as i32,
            _ => 0,
        };
        let text = match fields.get("text") {
            Some(Field::Text(text)) => text.as_str().into(),
            _ => "".into(),
        };
        Self {
            class: stored.class,
            rect: Rect {
                at: [number("x"), number("y")],
                size: [number("width"), number("height")],
            },
            is_visible: number("flags") as u32 & VISIBLE != 0,
            is_active: number("active") != 0,
            is_on: number("isOn") != 0,
            text,
            fields,
            position: 0.,
            steps: 0,
            list: lists::List::default(),
            chosen: [0; 2],
            scrolled: 0,
            age: 0.,
        }
    }
    pub fn number(&self, field: &str) -> u32 {
        match self.fields.get(field) {
            Some(Field::Number(n)) => *n,
            _ => 0,
        }
    }
    pub fn field(&self, field: &str) -> &str {
        match self.fields.get(field) {
            Some(Field::Text(text)) => text,
            _ => "",
        }
    }
    fn is(&self, class: &str) -> bool {
        self.class == class
    }
    fn is_text_list(&self) -> bool {
        self.class.ends_with("TextList")
    }
    fn is_combo(&self) -> bool {
        self.class.ends_with("ComboBox")
    }
    fn is_scroll(&self) -> bool {
        self.class.ends_with("ScrollCtrl")
    }
    fn is_edit(&self) -> bool {
        self.fields.contains_key("most")
    }
    fn is_slider(&self) -> bool {
        self.fields.contains_key("range")
    }
    /// Where a slider begins, and how far it goes.
    fn ends(&self) -> [f32; 2] {
        match self.steps {
            0 | 1 => ["start", "range"].map(|field| f32::from_bits(self.number(field))),
            steps => [0., steps as f32 - 1.],
        }
    }
    fn is_formatted(&self) -> bool {
        self.is("FearGuiFormattedText")
    }
    /// A button that remembers whether it is on.
    fn stays(&self) -> bool {
        self.is(BUTTON) && (self.number("group") != 0 || self.number("isCheck") != 0)
    }
}
/// The list of servers that know the servers of the game.
const MASTERS: &str = "FearGui::MasterServerList";
pub(super) const BUTTON: &str = "FearGui::FGUniversalButton";

#[derive(Default)]
pub struct Screens {
    pub(super) controls: HashMap<u32, Control>,
    /// The page, and the dialogs above it.
    pub(super) open: Vec<u32>,
    /// The script's object for the window.
    pub(super) window: Option<u32>,
    pub(super) size: [i32; 2],
    /// What `size` is on usual pages, and in a match.
    sizes: [[i32; 2]; 2],
    /// The picture of the pointer, and whether it shows.
    pub(super) cursor: Rc<str>,
    pub shows_cursor: bool,
    pub(super) pointer: [i32; 2],
    /// The control that the mouse is over, that it was pressed on and that gets
    /// the keys.
    pub(super) over: Option<u32>,
    pub(super) held: Option<u32>,
    pub(super) focus: Option<u32>,
    /// What the right button was pressed on.
    pub(super) pushed: Option<u32>,
    /// Shift and others, when the last event came.
    pub(super) modifiers: u32,
    /// What was clicked last, which line of it and when.
    clicked: Option<(u32, u32, f64)>,
    pub(super) map: map::Map,
    /// The shapes on pages.
    pub(super) models: HashMap<u32, shop::Model>,
    /// The numbers of the items that the player marked.
    pub(super) favorites: BTreeSet<u32>,
    /// The combo box whose list is open.
    pub(super) unfolded: Option<u32>,
    /// The button that waits for a key.
    pub(super) waiting: Option<u32>,
    pub wants_to_quit: bool,
    /// Whether the window has the whole screen, and whether it should.
    pub(super) is_full: bool,
    pub(super) wants_full: Option<bool>,
    /// The size in pixels that the player chose.
    pub(super) wants_size: Option<[i32; 2]>,
    pub(super) meter: Meter,
    /// Sounds of buttons, for whoever plays them.
    pub sounds: Vec<&'static str>,
}
impl Screens {
    pub(super) fn forget(&mut self, id: u32) {
        self.controls.remove(&id);
        self.models.remove(&id);
        self.open.retain(|open| *open != id);
        for kept in [
            &mut self.over,
            &mut self.held,
            &mut self.pushed,
            &mut self.focus,
            &mut self.unfolded,
            &mut self.waiting,
            &mut self.window,
        ] {
            kept.take_if(|kept| *kept == id);
        }
    }
    pub(super) fn get(&self, id: u32) -> Option<&Control> {
        self.controls.get(&id)
    }
    /// Every function here is for a control that exists.
    pub(super) fn at(&self, id: u32) -> &Control {
        &self.controls[&id]
    }
    fn at_mut(&mut self, id: u32) -> &mut Control {
        self.controls.get_mut(&id).unwrap()
    }
    /// A line of a control was clicked. True for the second time in a row.
    fn is_double(&mut self, id: u32, line: u32) -> bool {
        /// Seconds between two clicks.
        const SOON: f64 = 0.5;
        let time = self.at(id).age;
        let known = self.clicked.take();
        let is_double = known.is_some_and(|(control, before, then)| {
            (control, before) == (id, line) && time - then < SOON
        });
        self.clicked = (!is_double).then_some((id, line, time));
        is_double
    }
}
impl World {
    /// The names of the controls on the page and its dialogs, and whether each
    /// one shows.
    pub fn controls(&self) -> Vec<(u32, &'static str, Rc<str>, bool)> {
        let mut all = Vec::new();
        let mut next: Vec<_> = self
            .screens
            .open
            .iter()
            .rev()
            .map(|id| (*id, true))
            .collect();
        while let Some((id, shows)) = next.pop() {
            let control = self.screens.at(id);
            let shows = shows && control.is_visible;
            all.push((id, control.class, self.name(id), shows));
            let members = self.members(Some(id)).iter().rev();
            next.extend(members.map(|member| (*member, shows)));
        }
        all
    }
    /// The name of the page, such as `MainMenuGui`, and of the dialogs.
    pub fn pages(&self) -> Vec<Rc<str>> {
        self.screens.open.iter().map(|id| self.name(*id)).collect()
    }
    /// Where a control is in the window.
    pub(super) fn area(&self, id: u32) -> Rect {
        let mut rect = self.screens.at(id).rect;
        for around in self.groups(id) {
            let Some(control) = self.screens.get(around) else {
                break;
            };
            rect.at = [0, 1].map(|i| rect.at[i] + control.rect.at[i]);
            rect.at[1] -= control.scrolled;
        }
        rect
    }
    /// The page or dialog that a control is on.
    fn root_of(&self, id: u32) -> u32 {
        let groups = self.groups(id);
        groups
            .take_while(|group| self.screens.controls.contains_key(group))
            .last()
            .unwrap_or(id)
    }
    /// Neither the control nor anything around it is hidden.
    #[cfg(test)]
    pub(super) fn is_seen(&self, id: u32) -> bool {
        let mut all = [id].into_iter().chain(self.groups(id));
        all.all(|id| self.screens.get(id).is_none_or(|it| it.is_visible))
    }
    /// All controls of a page.
    pub(super) fn family(&self, root: u32) -> Vec<u32> {
        let mut all = vec![root];
        let mut next = 0;
        while let Some(id) = all.get(next) {
            all.extend(self.members(Some(*id)));
            next += 1;
        }
        all
    }
}
/// The open page has the mission behind it.
pub(super) fn shows_world(world: &World) -> bool {
    let page = world.screens.open.first();
    page.is_some_and(|page| world.screens.at(*page).class == "SimGui::TSControl")
}
/// The open page has views of the mission, or is one.
pub(super) fn needs_world(world: &World) -> bool {
    let page = world.screens.open.first();
    page.is_some_and(|page| world.screens.at(*page).class == map::PAGE) || shows_world(world)
}
/// The first control of a class on the page.
fn of_class(world: &World, class: &str) -> Option<u32> {
    let family = world.family(*world.screens.open.first()?);
    let mut family = family.into_iter();
    family.find(|id| world.screens.get(*id).is_some_and(|it| it.is(class)))
}
const SAY: &str = "FearGui::FearGuiChat";
/// Let the player type something for the others.
pub(super) fn say(vm: &mut Vm<World>) {
    if let Some(id) = of_class(&vm.host, SAY) {
        let screens = &mut vm.host.screens;
        screens.at_mut(id).is_visible = true;
        screens.focus = Some(id);
    }
}
/// How many lines the display of the chat has.
pub(super) fn chat_lines(world: &World) -> u32 {
    let display = of_class(world, "FearGui::FearGuiChatDisplay");
    let lines = display.map_or(0, |id| world.screens.at(id).number("lines"));
    world.local.chat.lines.unwrap_or(lines)
}
/// A text on the page gets the keys.
pub(super) fn is_typing(world: &World) -> bool {
    let focus = world.screens.focus;
    focus.is_some_and(|id| world.screens.at(id).is_edit())
}
/// The control that scripts mean: by its number, by the name of that number or
/// by its own name.
pub(super) fn find(vm: &Vm<World>, text: &str) -> Option<u32> {
    let world = &vm.host;
    let number = text.trim().parse().ok();
    let tag = number.or_else(|| vm.number_named(text));
    let mut all: Vec<_> = world.screens.controls.keys().copied().collect();
    all.sort_unstable();
    if let Some(tag) = tag.filter(|tag| *tag != 0) {
        let tagged = |id: &u32| world.screens.at(*id).number("tag") == tag;
        return all.into_iter().find(tagged);
    }
    let named = |id: &u32| world.name(*id).eq_ignore_ascii_case(text);
    all.into_iter().find(named).filter(|_| !text.is_empty())
}

/// The name of a screen without its folder and ending.
fn stem(file: &str) -> &str {
    let name = file.rsplit(['\\', '/']).next().unwrap();
    name.split('.').next().unwrap()
}
fn load(vm: &mut Vm<World>, file: &str) -> Option<u32> {
    let bytes = vm.files.read(file);
    let screen = match bytes.and_then(|bytes| file::read(&bytes)) {
        Ok(screen) => screen,
        Err(e) => {
            let text = format!("Could not load gui: {file} ({e})");
            vm.print(Level::Warning, text);
            return None;
        }
    };
    let id = build(vm, screen, None);
    let size = vm.host.screens.size;
    let size = if size == [0; 2] { USUAL } else { size };
    resize(&mut vm.host, id, Rect { at: [0; 2], size });
    Some(id)
}
fn build(vm: &mut Vm<World>, mut stored: Stored, around: Option<u32>) -> u32 {
    let mut control = Control::new(&mut stored);
    // Some texts and variables come from elsewhere.
    if control.text.is_empty() {
        if let Some(text) = vm.numbered_text(control.number("textTag")) {
            control.text = text.clone();
        }
    }
    let variable = control.field("variable");
    let value = (!variable.is_empty()).then(|| variable_of(vm, variable));
    let id = vm.host.put_control(control.class, &stored.name, around);
    vm.host.screens.controls.insert(id, control);
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        functions::set_value(vm, id, &value);
    }
    for member in stored.members {
        build(vm, member, Some(id));
    }
    id
}
fn variable_of(vm: &Vm<World>, name: &str) -> Rc<str> {
    vm.global(name.trim_start_matches('$'))
}
/// Give a control another place. What is inside follows its rules.
pub(super) fn resize(world: &mut World, id: u32, rect: Rect) {
    let control = world.screens.at_mut(id);
    let old = std::mem::replace(&mut control.rect, rect).size;
    let more = [0, 1].map(|i| rect.size[i] - old[i]);
    if more == [0; 2] {
        return;
    }
    for member in world.members(Some(id)).to_vec() {
        let control = world.screens.at(member);
        let mut inner = control.rect;
        for (i, rule) in ["acrossRule", "downRule"].into_iter().enumerate() {
            match control.number(rule) {
                1 => inner.size[i] = (inner.size[i] + more[i]).max(0),
                2 => inner.at[i] += more[i],
                3 => inner.at[i] = (rect.size[i] - inner.size[i]) / 2,
                _ => {}
            }
        }
        resize(world, member, inner);
    }
}
/// The window has another size.
pub fn set_sizes(world: &mut World, sizes: [[i32; 2]; 2]) {
    if world.screens.sizes == sizes {
        return;
    }
    world.screens.sizes = sizes;
    fit(world);
}
/// Give the open page and its dialogs the size that belongs to it.
fn fit(world: &mut World) {
    let size = match world.screens.sizes[usize::from(shows_world(world))] {
        [0, 0] => USUAL,
        size => size,
    };
    let old = std::mem::replace(&mut world.screens.size, size);
    if old != [0; 2] {
        // The mouse stays where it is in the window.
        let at = world.screens.pointer;
        world.screens.pointer = [0, 1].map(|i| at[i] * size[i] / old[i]);
    }
    for id in world.screens.open.clone() {
        resize(world, id, Rect { at: [0; 2], size });
    }
}
/// Call a script function if there is one.
fn call_if_known(vm: &mut Vm<World>, class: &str, name: &str) {
    call_if_there(vm, class, name, &[]);
}
fn call_if_there(vm: &mut Vm<World>, class: &str, name: &str, args: &[Rc<str>]) {
    if !class.is_empty() && vm.has_in(class, name) {
        vm.call_in(class, name, args);
    }
}
/// Show another page. All dialogs close.
pub(super) fn show(vm: &mut Vm<World>, file: &str) -> bool {
    let name = format!("{}Gui", stem(file));
    let old = vm.host.screens.open.first().copied();
    let is_temporary = |vm: &Vm<World>, id: u32| {
        let flags = vm.host.screens.get(id).map(|page| page.number("flags"));
        flags.is_some_and(|flags| flags & TEMPORARY != 0)
    };
    // A page that stays in memory still has what the player chose.
    let known = vm.host.object(&name);
    let known = known.filter(|id| vm.host.screens.controls.contains_key(id));
    let known = known.filter(|id| Some(*id) != old || !is_temporary(vm, *id));
    let Some(new) = known.or_else(|| load(vm, file)) else {
        return false;
    };
    while vm.host.screens.open.len() > 1 {
        hide(vm);
    }
    if let Some(old) = old {
        settings::closed(vm, old);
        map::closed(vm, old);
        call_if_known(vm, &vm.host.name(old), "onClose");
    }
    let world = &mut vm.host;
    world.set_name(new, &name);
    world.screens.open = vec![new];
    (world.screens.over, world.screens.held) = (None, None);
    (world.screens.focus, world.screens.unfolded) = (None, None);
    fit(world);
    // Its script may open yet another page.
    if let Some(old) = old.filter(|old| *old != new && is_temporary(vm, *old)) {
        world::delete(vm, old);
    }
    helpers::opened(vm, new);
    servers::opened(vm, new);
    call_if_known(vm, &name, "onOpen");
    true
}
/// Open a dialog above everything else.
pub(super) fn push(vm: &mut Vm<World>, file: &str) -> bool {
    let Some(new) = load(vm, file) else {
        return false;
    };
    let screens = &mut vm.host.screens;
    screens.open.push(new);
    (screens.over, screens.held, screens.unfolded) = (None, None, None);
    // The first text can be typed at once.
    let family = vm.host.family(new);
    let mut edits = family.into_iter().filter(|id| {
        let control = vm.host.screens.at(*id);
        control.is_edit() && control.is_active
    });
    vm.host.screens.focus = edits.next();
    server_info::fill(vm);
    true
}
/// Close the highest dialog.
pub(super) fn hide(vm: &mut Vm<World>) -> bool {
    if vm.host.screens.open.len() < 2 {
        return false;
    }
    let id = vm.host.screens.open.pop().unwrap();
    world::delete(vm, id);
    true
}
/// Let time pass for what waits on the page.
pub fn advance(vm: &mut Vm<World>, seconds: f64) {
    let Some(page) = vm.host.screens.open.first().copied() else {
        return;
    };
    for id in vm.host.family(page) {
        let Some(control) = vm.host.screens.controls.get_mut(&id) else {
            // A timer opened another page.
            return;
        };
        let before = control.age;
        control.age += seconds;
        match control.class {
            shop::HAS | shop::SELLS | shop::VIEW => shop::tick(&mut vm.host, id, seconds),
            servers::SERVERS => servers::fit(&mut vm.host, id),
            _ => map::tick(vm, id),
        }
        let control = vm.host.screens.at(id);
        // Films don't play yet, so they are over at once.
        if control.is("FearGui::SmackerCtrl") && before == 0. && seconds > 0. {
            input::act(vm, id);
            continue;
        }
        if !control.is("SimGui::TimerCtrl") {
            continue;
        }
        let [start, step] = ["start", "step"].map(|field| f32::from_bits(control.number(field)));
        let ticks = |age: f64| match (age - f64::from(start)) / f64::from(step.max(0.05)) {
            past if past < 0. => 0,
            past => past as u64 + 1,
        };
        if ticks(control.age) > ticks(before) {
            input::act(vm, id);
        }
    }
}
