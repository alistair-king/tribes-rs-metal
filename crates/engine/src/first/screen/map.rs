//! The map of the commander: what it shows, how it moves, and the orders that
//! the player gives on it and in the lists beside it.
use super::{find, gauges::MENU_LINE, lists::LINE, of_class, Rect};
use crate::{
    draw::{CTRL, SHIFT},
    first::{
        chat, command,
        functions::text_of,
        world::{State, World, MANAGER},
    },
    vm::{number::to_int, Native, Vm},
};
use std::{collections::BTreeSet, rc::Rc};

pub(super) const MAP: &str = "FearGui::TSCommander";
pub(super) const PAGE: &str = "FearGui::FGCommandView";
pub(super) const MENU: &str = "FearGui::FGChatMenu";
pub(super) const PLAYERS: &str = "FearGui::CommandTeamCtrl";
pub(super) const TURRETS: &str = "FearGui::CommandTurretCtrl";
pub(super) const ITEMS: &str = "FearGui::CommandItemCtrl";
/// The lists beside the map.
pub(super) const LISTS: [&str; 3] = [PLAYERS, TURRETS, ITEMS];
pub(super) const CAMERA: &str = "FearGui::CMDObserve";
const CURRENT: &str = "FearGui::FGCurrentCommand";
/// The menu of the page, and the numbers of its controls.
const CHAT: &str = "CommandChatMenu";
const TABS: [(u32, Tab); 3] = [
    (140_115, Tab::Players),
    (140_116, Tab::Turrets),
    (140_117, Tab::Items),
];
const ZOOM: u32 = 140_211;
const REPORT: u32 = 140_213;
const NO_REPORT: u32 = 140_214;
const CENTER: u32 = 140_216;
const TAKE_CONTROL: u32 = 160_243;
/// How often the map can be twice as large.
const MOST_ZOOM: f32 = 4.;
/// Seconds that it takes to get there.
const GLIDE: f64 = 0.25;
/// Pixels around the mouse where things are selected, and where orders find
/// them.
const NEAR: f32 = 3.;
const TARGET: f32 = 4.;
/// Things on the map have numbers after those of the players.
const FIRST_MARK: usize = 128;

/// What the lists show, and what can be selected on the map.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Tab {
    #[default]
    Players,
    Turrets,
    Items,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Player,
    Object,
    Sensor,
    Vehicle,
    Turret,
}
impl Kind {
    fn tab(self) -> Tab {
        match self {
            Self::Player => Tab::Players,
            Self::Vehicle | Self::Turret => Tab::Turrets,
            Self::Object | Self::Sensor => Tab::Items,
        }
    }
}
/// Something that the team of the player knows of.
pub(super) struct Mark {
    /// The client or the object.
    pub id: u32,
    /// What orders call it.
    number: usize,
    pub kind: Kind,
    pub at: [f32; 2],
    pub data: u32,
    pub is_own: bool,
    pub name: Rc<str>,
    /// None, some or much.
    pub harm: usize,
    /// It has power and works.
    pub works: bool,
}

/// The middle in metres, and how often it is twice as large.
#[derive(Clone, Copy, Default)]
struct View {
    middle: [f32; 2],
    zoom: f32,
}
#[derive(Default)]
pub struct Map {
    /// Where the view goes, where it comes from and when it left.
    view: Option<View>,
    from: View,
    since: f64,
    pub(super) selected: BTreeSet<u32>,
    pub(super) tab: Tab,
    /// The picture and the text of an order that needs a place.
    order: Option<(i32, Rc<str>)>,
    /// Where the mouse began to select.
    pub(super) corner: Option<[i32; 2]>,
    /// The player wants to see what others see.
    watches: bool,
}
impl Map {
    fn now(&self, time: f64) -> View {
        let to = self.view.unwrap_or_default();
        let part = ((time - self.since) / GLIDE).clamp(0., 1.) as f32;
        let mix = |a: f32, b: f32| a + (b - a) * part;
        View {
            middle: [0, 1].map(|i| mix(self.from.middle[i], to.middle[i])),
            zoom: mix(self.from.zoom, to.zoom),
        }
    }
    fn glide(&mut self, to: View, time: f64) {
        (self.from, self.since) = (self.now(time), time);
        self.view = Some(to);
    }
    /// Go there without delay.
    fn set(&mut self, to: View) {
        (self.from, self.view) = (to, Some(to));
    }
}

/// The part of the window that shows the map, and how large it is there.
#[derive(Clone, Copy)]
pub(super) struct Plan {
    pub area: Rect,
    view: View,
    /// For each metre.
    pub pixels: f32,
}
impl Plan {
    fn middle(&self) -> [f32; 2] {
        [0, 1].map(|i| self.area.at[i] as f32 + self.area.size[i] as f32 * 0.5)
    }
    pub fn to_window(self, at: [f32; 2]) -> [f32; 2] {
        let [x, y] = self.middle();
        let [east, north] = [0, 1].map(|i| (at[i] - self.view.middle[i]) * self.pixels);
        [x + east, y - north]
    }
    fn to_world(self, at: [i32; 2]) -> [f32; 2] {
        let middle = self.middle();
        let [right, down] = [0, 1].map(|i| (at[i] as f32 - middle[i]) / self.pixels);
        [self.view.middle[0] + right, self.view.middle[1] - down]
    }
    /// The corners in the south west and in the north east.
    pub fn corners(&self) -> [[f32; 2]; 2] {
        let half = self.area.size.map(|n| n as f32 * 0.5 / self.pixels);
        [-1., 1.].map(|side| [0, 1].map(|i| self.view.middle[i] + side * half[i]))
    }
}
/// The map on the open page.
pub(super) fn plan(world: &World) -> Option<Plan> {
    let id = of_class(world, MAP)?;
    let around = world
        .group(id)
        .filter(|id| world.screens.get(*id).is_some());
    let area = world.area(id);
    let area = around.map_or(area, |around| area.both(world.area(around)));
    let [start, size] = command::area(world)?;
    let map = &world.screens.map;
    let view = match map.view {
        Some(_) => map.now(world.local.time),
        None => View {
            middle: [0, 1].map(|i| start[i] + size[i] * 0.5),
            zoom: 0.,
        },
    };
    let fit = [0, 1].map(|i| area.size[i].max(1) as f32 / size[i]);
    let pixels = fit[0].min(fit[1]) * view.zoom.exp2();
    Some(Plan { area, view, pixels })
}
/// Nothing beyond the area of the mission shows.
fn bounded(world: &World, plan: &Plan, mut view: View) -> View {
    let [start, size] = command::area(world).unwrap_or_default();
    let pixels = plan.pixels * (view.zoom - plan.view.zoom).exp2();
    for i in 0..2 {
        let half = plan.area.size[i] as f32 * 0.5 / pixels;
        let room = (size[i] * 0.5 - half).max(0.);
        let middle = start[i] + size[i] * 0.5;
        view.middle[i] = view.middle[i].clamp(middle - room, middle + room);
    }
    view
}

/// The team of the player.
fn team(world: &World) -> Option<i32> {
    let client = world.server.client_by_id(world.local.client()?)?;
    Some(client.team)
}
/// The mark of a player who is alive and that the team knows of.
fn player(world: &World, id: u32, team: i32) -> Option<Mark> {
    let client = world.server.client_by_id(id)?;
    let body = client.owned?;
    let base = world.base(body)?;
    let data = base.data.filter(|_| !base.gear.is_dead())?;
    let harm = base.damage / world.max_damage(data).max(f32::MIN_POSITIVE);
    let [x, y, _] = world.place(body).position;
    command::knows(world, team, body).then(|| Mark {
        id,
        number: (id - MANAGER) as usize,
        kind: Kind::Player,
        at: [x, y],
        data,
        is_own: client.team == team,
        name: client.person.name.clone(),
        harm: ((harm * 3.) as usize).min(2),
        works: true,
    })
}
fn object(world: &World, id: u32, place: usize, team: i32) -> Option<Mark> {
    let base = world.base(id)?;
    let data = base.data?;
    let kind = match &*world.class(id) {
        "Sensor" => Kind::Sensor,
        "Turret" => Kind::Turret,
        "Flier" => Kind::Vehicle,
        _ => Kind::Object,
    };
    let name = match &*base.map_name {
        "" => world.text(data, "description").into(),
        _ => base.map_name.clone(),
    };
    let [x, y, _] = world.place(id).position;
    command::knows(world, team, id).then(|| Mark {
        id,
        number: FIRST_MARK + place,
        kind,
        at: [x, y],
        data,
        is_own: base.team == team,
        name,
        harm: match base.state {
            State::Enabled => 0,
            State::Disabled => 1,
            State::Destroyed => 2,
        },
        works: base.is_active && base.state == State::Enabled,
    })
}
/// Everything that the team of the player knows of.
pub(super) fn marks(world: &World) -> Vec<Mark> {
    let Some(team) = team(world) else {
        return Vec::new();
    };
    let clients = world.server.clients.iter();
    let players = clients.filter_map(|client| player(world, client.id, team));
    let marks = world.server.marks.iter().enumerate();
    let marks = marks.filter_map(|(place, id)| object(world, (*id)?, place, team));
    players.chain(marks).collect()
}
/// The lines of a list beside the map, each with how far inside it stands.
pub(super) fn lines(world: &World, class: &str) -> Vec<(Mark, i32)> {
    let tab = match class {
        PLAYERS => Tab::Players,
        TURRETS => Tab::Turrets,
        _ => Tab::Items,
    };
    let mut all = marks(world);
    all.retain(|mark| mark.is_own && mark.kind.tab() == tab);
    if tab != Tab::Players {
        return all.into_iter().map(|mark| (mark, 0)).collect();
    }
    let leader = |mark: &Mark| world.server.client_by_id(mark.id)?.leader;
    // Those whose commander has no body stand by themselves.
    let is_top =
        |mark: &Mark| leader(mark).is_none_or(|leader| !all.iter().any(|other| other.id == leader));
    let tops: Vec<_> = all
        .iter()
        .filter(|mark| is_top(mark))
        .map(|mark| mark.id)
        .collect();
    let (next, mut rest): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|mark| tops.contains(&mark.id));
    let mut next: Vec<_> = next.into_iter().rev().map(|mark| (mark, 0)).collect();
    let mut lines = Vec::new();
    while let Some((mark, depth)) = next.pop() {
        let under = |other: &mut Mark| leader(other) == Some(mark.id);
        let squad: Vec<_> = rest.extract_if(.., under).collect();
        next.extend(squad.into_iter().rev().map(|mark| (mark, depth + 1)));
        lines.push((mark, depth));
    }
    lines
}

/// Whether a button that stays down is on.
fn is_on(vm: &Vm<World>, number: u32) -> bool {
    let button = find(vm, &number.to_string());
    button.is_some_and(|id| vm.host.screens.at(id).is_on)
}
fn switch_off(vm: &mut Vm<World>, number: u32) {
    if let Some(id) = find(vm, &number.to_string()) {
        vm.host.screens.at_mut(id).is_on = false;
    }
}
/// Players of the own team that are selected.
fn receivers(world: &World) -> Vec<u32> {
    let selected = &world.screens.map.selected;
    let own = |id: &&u32| {
        let client = world.server.client_by_id(**id);
        client.is_some_and(|client| Some(client.team) == team(world))
    };
    selected.iter().filter(own).copied().collect()
}
/// The place on the map that is nearest to the mouse, if it is near enough.
fn nearest(marks: &[Mark], plan: Plan, at: [i32; 2], most: f32) -> Option<&Mark> {
    let far = |mark: &Mark| {
        let [x, y] = plan.to_window(mark.at);
        (x - at[0] as f32).abs().max((y - at[1] as f32).abs())
    };
    let near = marks.iter().filter(|mark| far(mark) <= most);
    near.min_by(|a, b| far(a).total_cmp(&far(b)))
}

fn select(vm: &mut Vm<World>, ids: Vec<u32>, adds: bool) {
    let map = &mut vm.host.screens.map;
    if !adds {
        map.selected.clear();
    }
    for id in ids {
        // A second time takes it away again.
        if !map.selected.insert(id) && adds {
            map.selected.remove(&id);
        }
    }
    if map.watches {
        watch(vm);
    }
}
fn zoom(vm: &mut Vm<World>, plan: Plan, by: f32) {
    let world = &mut vm.host;
    let to = (plan.view.zoom + by).clamp(0., MOST_ZOOM);
    let at = plan.to_world(world.screens.pointer);
    // What is under the mouse stays there.
    let part = (plan.view.zoom - to).exp2();
    let middle = [0, 1].map(|i| at[i] + (plan.view.middle[i] - at[i]) * part);
    let to = bounded(world, &plan, View { middle, zoom: to });
    world.screens.map.glide(to, world.local.time);
}
/// The mouse was pressed on the map.
pub(super) fn pressed(vm: &mut Vm<World>, is_right: bool) {
    let Some(plan) = plan(&vm.host) else { return };
    let world = &vm.host;
    if is_on(vm, ZOOM) {
        let is_gliding = world.local.time - world.screens.map.since < GLIDE;
        if !is_gliding || world.screens.map.view.is_none() {
            zoom(vm, plan, if is_right { -1. } else { 1. });
        }
        return;
    }
    if is_right {
        return;
    }
    switch_off(vm, CENTER);
    let world = &vm.host;
    let at = world.screens.pointer;
    let marks = marks(world);
    if world.screens.map.order.is_some() {
        let found = nearest(&marks, plan, at, TARGET);
        let place = plan.to_world(at);
        order(vm, found, place);
        return;
    }
    let tab = world.screens.map.tab;
    let own = marks.into_iter();
    let own: Vec<_> = own
        .filter(|mark| mark.is_own && mark.kind.tab() == tab)
        .collect();
    let found = nearest(&own, plan, at, NEAR).map(|mark| mark.id);
    let adds = world.screens.modifiers & SHIFT != 0;
    select(vm, found.into_iter().collect(), adds);
    vm.host.screens.map.corner = Some(at);
    set_text(vm, "");
}
/// The mouse was let go: everything in the rectangle is selected.
pub(super) fn released(vm: &mut Vm<World>) {
    let Some(corner) = vm.host.screens.map.corner.take() else {
        return;
    };
    let world = &vm.host;
    let at = world.screens.pointer;
    let Some(plan) = plan(world).filter(|_| corner != at) else {
        return;
    };
    let tab = world.screens.map.tab;
    let inside = |mark: &Mark| {
        let place = plan.to_window(mark.at);
        (0..2).all(|i| {
            let ends = [corner[i].min(at[i]) as f32, corner[i].max(at[i]) as f32];
            (ends[0]..=ends[1]).contains(&place[i])
        })
    };
    let all = marks(world).into_iter();
    let found = all.filter(|mark| mark.is_own && mark.kind.tab() == tab && inside(mark));
    let found: Vec<_> = found.map(|mark| mark.id).collect();
    let chosen = &world.screens.map.selected;
    let new: Vec<_> = found
        .into_iter()
        .filter(|id| !chosen.contains(id))
        .collect();
    select(vm, new, true);
}
/// The right button moves the map.
pub(super) fn drag(vm: &mut Vm<World>, by: [i32; 2]) {
    let Some(plan) = plan(&vm.host).filter(|_| !is_on(vm, ZOOM)) else {
        return;
    };
    switch_off(vm, CENTER);
    let [x, y] = by.map(|n| n as f32 / plan.pixels);
    let [east, north] = plan.view.middle;
    let view = View {
        middle: [east - x, north + y],
        ..plan.view
    };
    let view = bounded(&vm.host, &plan, view);
    vm.host.screens.map.set(view);
}
/// Let the map follow what is selected, and open the menu for orders.
pub(super) fn tick(vm: &mut Vm<World>, id: u32) {
    match vm.host.screens.at(id).class {
        MENU => {
            let world = &mut vm.host;
            let has_players = !receivers(world).is_empty();
            if let Some(menu) = world.object(CHAT) {
                chat::keep_open(world, menu, has_players);
            }
        }
        MAP if is_on(vm, CENTER) => {
            let selected = &vm.host.screens.map.selected;
            let all = marks(&vm.host).into_iter();
            let places: Vec<_> = all
                .filter(|mark| selected.contains(&mark.id))
                .map(|mark| mark.at)
                .collect();
            let Some(plan) = plan(&vm.host).filter(|_| !places.is_empty()) else {
                return;
            };
            let middle = [0, 1].map(|i| {
                let all = places.iter().map(|place| place[i]);
                let low = all.clone().fold(f32::MAX, f32::min);
                (low + all.fold(f32::MIN, f32::max)) * 0.5
            });
            let view = View {
                middle,
                ..vm.host.screens.map.view.unwrap_or(plan.view)
            };
            let view = bounded(&vm.host, &plan, view);
            let time = vm.host.local.time;
            vm.host.screens.map.glide(view, time);
        }
        class @ (PLAYERS | TURRETS | ITEMS) => {
            let world = &mut vm.host;
            let count = lines(world, class).len() as i32;
            let control = world.screens.at_mut(id);
            control.rect.size[1] = count * control.list.high.unwrap_or(LINE);
        }
        _ => {}
    }
}
/// The page with the map is gone.
pub(super) fn closed(vm: &mut Vm<World>, page: u32) {
    if vm.host.screens.at(page).class != PAGE {
        return;
    }
    if let Some(menu) = vm.host.object(CHAT) {
        chat::keep_open(&mut vm.host, menu, false);
    }
    if let Some(id) = of_class(&vm.host, CAMERA) {
        vm.host.screens.at_mut(id).is_visible = false;
    }
    let map = &mut vm.host.screens.map;
    (map.order, map.corner) = (None, None);
    if std::mem::take(&mut map.watches) {
        ask(vm, "SCOM", &["-1".into()]);
    }
}

fn ask(vm: &mut Vm<World>, name: &str, args: &[Rc<str>]) {
    let mut all = vec![MANAGER.to_string().into(), name.into()];
    all.extend_from_slice(args);
    vm.call("remoteEval", &all);
}
fn set_text(vm: &mut Vm<World>, text: &str) {
    if let Some(id) = of_class(&vm.host, CURRENT) {
        let text = text.split('~').next().unwrap_or_default();
        vm.host.screens.at_mut(id).text = text.into();
    }
}
/// Send the order that waits to everybody who is selected.
fn order(vm: &mut Vm<World>, mark: Option<&Mark>, place: [f32; 2]) {
    let (target, name) = match mark {
        None => ("waypoint".into(), "".into()),
        Some(mark) => {
            let side = if mark.is_own { "friendly" } else { "enemy" };
            let kind = match mark.kind {
                Kind::Player => "player",
                Kind::Object => "static",
                Kind::Sensor => "sensor",
                Kind::Vehicle => "vehicle",
                Kind::Turret => "turret",
            };
            (format!("{side} {kind}"), mark.name.clone())
        }
    };
    vm.set_global("CommandTarget", target);
    vm.set_global("CommandTargetName", name);
    // Some orders get their text from what they are about.
    if let Some((_, text)) = vm.host.screens.map.order.clone() {
        if text.starts_with('*') {
            vm.call_in("Commander", "StarCommand", &[text]);
        }
    }
    let Some((icon, text)) = vm.host.screens.map.order.take() else {
        return;
    };
    let mut args: Vec<Rc<str>> = vec![icon.to_string().into(), text];
    let name = match mark {
        Some(mark) => {
            args.push(mark.number.to_string().into());
            "IssueTargCommand"
        }
        None => {
            let steps = command::steps(&vm.host, place);
            args.extend(steps.map(|n| n.to_string().into()));
            "IssueCommand"
        }
    };
    args.extend(receivers(&vm.host).iter().map(|id| id.to_string().into()));
    ask(vm, name, &args);
}
/// The mouse was pressed in a list beside the map.
pub(super) fn pressed_list(vm: &mut Vm<World>, id: u32) {
    let world = &vm.host;
    let control = world.screens.at(id);
    let class = control.class;
    let high = control.list.high.unwrap_or(LINE);
    let down = world.screens.pointer[1] - world.area(id).at[1];
    let lines = lines(world, class);
    let line = usize::try_from(down / high).unwrap_or_default();
    let Some((mark, _)) = lines.get(line) else {
        return;
    };
    if world.screens.map.order.is_some() {
        order(vm, Some(mark), mark.at);
        return;
    }
    let modifiers = world.screens.modifiers;
    if vm.host.screens.is_double(id, mark.id) {
        if class == TURRETS {
            take_control(vm, mark);
        } else if class == PLAYERS {
            let world = &vm.host;
            let squad = lines.iter().map(|(other, _)| other.id);
            let squad =
                squad.filter(|other| *other == mark.id || command::leads(world, mark.id, *other));
            let squad = squad.collect();
            select(vm, squad, false);
        }
        return;
    }
    let place_of = |id: &u32| lines.iter().position(|(mark, _)| mark.id == *id);
    let chosen = &vm.host.screens.map.selected;
    let first = chosen.iter().filter_map(place_of).min();
    match first.filter(|_| modifiers & SHIFT != 0) {
        Some(first) => {
            let ends = [first.min(line), first.max(line)];
            let range = &lines[ends[0]..=ends[1]];
            let range = range.iter().map(|(mark, _)| mark.id).collect();
            select(vm, range, false);
        }
        None => select(vm, vec![mark.id], modifiers & CTRL != 0),
    }
}
/// The mouse was pressed in the menu with the orders.
pub(super) fn pressed_menu(vm: &mut Vm<World>, id: u32) {
    let at = vm.host.screens.pointer;
    let line = (at[1] - vm.host.area(id).at[1]) / MENU_LINE;
    let menu = vm.host.object(CHAT);
    let menu = menu.and_then(|menu| vm.host.local.chat.menus.get(&menu));
    let Some(menu) = menu.filter(|menu| menu.is_open()) else {
        return;
    };
    let entry = usize::try_from(line - 1).ok();
    let entry = entry.and_then(|entry| menu.entries().get(entry));
    if let Some(key) = entry.map(|entry| entry.key) {
        chat::press(vm, key);
    }
}
fn take_control(vm: &mut Vm<World>, mark: &Mark) {
    let place = mark.number - FIRST_MARK;
    ask(vm, "CmdrMountObject", &[place.to_string().into()]);
}
/// A button of the page sends its number. True if that is all that happens.
pub(super) fn message(vm: &mut Vm<World>, number: u32) -> bool {
    if let Some((_, tab)) = TABS.iter().find(|(list, _)| *list == number) {
        vm.host.screens.map.tab = *tab;
        for (list, _) in TABS {
            if let Some(id) = find(vm, &list.to_string()) {
                vm.host.screens.at_mut(id).is_visible = list == number;
            }
        }
        return true;
    }
    match number {
        TAKE_CONTROL => {
            let selected = &vm.host.screens.map.selected;
            let mut all = marks(&vm.host).into_iter();
            let is_it = |mark: &Mark| {
                mark.is_own && mark.kind.tab() == Tab::Turrets && selected.contains(&mark.id)
            };
            if let Some(mark) = all.find(is_it) {
                take_control(vm, &mark);
            }
        }
        REPORT => {
            let world = &vm.host;
            let Some(own) = world.local.client() else {
                return true;
            };
            let mut selected = receivers(world).into_iter();
            let is_free = |id: &u32| *id != own && !command::leads(world, own, *id);
            if let Some(id) = selected.find(is_free) {
                ask(vm, "SelectCommander", &[id.to_string().into()]);
            }
        }
        NO_REPORT => ask(vm, "SelectCommander", &["-1".into()]),
        _ => return false,
    }
    true
}
/// Look through the eyes of the first player that is selected.
fn watch(vm: &mut Vm<World>) {
    if let Some(id) = receivers(&vm.host).first() {
        ask(vm, "SCOM", &[id.to_string().into()]);
    }
}

pub(super) const TABLE: &[(&str, usize, usize, Native<World>)] =
    &[("setIssueCommand", 2, 2, |vm, a| {
        set_text(vm, &a[1]);
        let icon = to_int(&a[0]) as i32;
        let is_wanted = icon != -1 && !receivers(&vm.host).is_empty();
        vm.host.screens.map.order = is_wanted.then(|| (icon, a[1].clone()));
        ().into()
    })];
pub(super) const CLIENT: &[(&str, usize, usize, Native<World>)] = &[
    ("toggleCmdObserver", 1, 1, |vm, a| {
        let is_wanted = crate::first::functions::truth(&a[0]);
        let watched = std::mem::replace(&mut vm.host.screens.map.watches, is_wanted);
        if let Some(id) = of_class(&vm.host, CAMERA) {
            vm.host.screens.at_mut(id).is_visible = is_wanted;
        }
        if is_wanted {
            watch(vm);
        } else if watched {
            ask(vm, "SCOM", &["-1".into()]);
        }
        text_of(true)
    }),
    ("cmdObservePlayer", 1, 1, |vm, a| {
        let watches = vm.host.screens.map.watches;
        if watches {
            ask(vm, "SCOM", &[a[0].clone()]);
        }
        text_of(watches)
    }),
];
