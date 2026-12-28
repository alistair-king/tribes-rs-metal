//! The object store behind the scripts: objects, groups, names, fields and
//! timed events. It follows the original engine's rules for IDs, namespaces
//! and callback order, which stock scripts depend on.
//!
//! Classes carry data here. What a player or a projectile does in the world
//! is added on top of this in later phases.
mod account;
mod animation;
mod blast;
mod bot;
mod browse;
mod calls;
mod camera;
mod classes;
mod connection;
mod contact;
mod data;
mod deploy;
mod field;
mod goals;
pub mod gui;
mod image;
mod input;
mod item;
mod listing;
mod lock;
mod login;
mod methods;
mod mirror;
mod mount;
mod net;
mod platform;
mod player;
mod projectile;
mod recorder;
pub mod scene;
mod search;
mod sensor;
mod serve;
mod shape;
mod sound;
mod space;
mod storm;
mod sums;
mod targets;
mod trust;
mod turret;
mod vehicle;
mod zoom;

use super::boot::TICK;
use super::hash::Table;
use super::vm::{number::to_int, Creation, Level, Objects, Vm, MAX_STEPS};
use crate::clock::Instant;
use calls::Calls;
use classes::{Class, Classes, Field};
use data::{Data, Kind};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

/// Scheduled calls that run in one tick at most.
const MOST_EVENTS: usize = 10_000;

pub const ROOT: u32 = u32::MAX;
/// Bits of `$TypeMasks`.
const PLAYER: u32 = 0x4000;
const CORPSE: u32 = 0x10_0000;
const FIRST_ID: u32 = 3;
/// Groups and sets that exist before any script runs.
const BUILT_IN: [(&str, &str); 18] = [
    ("SimSet", "ActiveActionMapSet"),
    ("SimSet", "GhostAlwaysSet"),
    ("SimSet", "LightSet"),
    ("SimSet", "WayPointSet"),
    ("SimSet", "ClientTargetSet"),
    ("SimSet", "ServerTargetSet"),
    ("SimSet", "FlareSet"),
    ("SimSet", "MissileSet"),
    ("SimSet", "CommandTargetSet"),
    ("SimSet", "ScopeSensorVisibleSet"),
    ("SimGroup", "ActionMapGroup"),
    ("SimGroup", "ClientGroup"),
    ("SimGroup", "GuiGroup"),
    ("SimGroup", "GuiDataGroup"),
    ("SimGroup", "TCPGroup"),
    ("SimGroup", "ClientConnectionGroup"),
    ("SimGroup", DATABLOCKS),
    ("ActionMap", input::GLOBAL),
];
const DATABLOCKS: &str = "DataBlockGroup";
/// Classes whose objects call `onAdd` and `onRemove` on their datablock.
const ANNOUNCED: [&str; 7] = [
    "Player",
    "Item",
    "StaticShape",
    "FlyingVehicle",
    "WheeledVehicle",
    "HoverVehicle",
    "ForceFieldBare",
];
/// Classes, besides datablocks and controls, whose names are namespaces.
const NAMED: [&str; 4] = ["TCPObject", "EditManager", "AITask", "AIObjective"];

pub struct Object {
    pub name: Rc<str>,
    class: usize,
    /// Where method lookup starts.
    namespace: Rc<str>,
    pub group: Option<u32>,
    /// Members in order, for groups and sets.
    pub members: Vec<u32>,
    /// Sets other than `group` that hold this object.
    sets: Vec<u32>,
    /// Built-in fields that were set, by slot and array index.
    fields: Table<(usize, usize), Data>,
    /// Fields scripts added, by lower-case name.
    dynamic: BTreeMap<Box<str>, Rc<str>>,
    /// Scripts can find an object only once it is registered.
    registered: bool,
    /// Declared with `datablock` instead of `new`.
    datablock: bool,
    /// Entry in the target list, or -1.
    target: i32,
    /// Its type bits, and the `Sim::kinds` for which they hold.
    kind: Cell<(u32, u32)>,
}

/// Something to run later. It is dropped if its object is deleted first.
struct Event {
    target: u32,
    name: Rc<str>,
    args: Vec<Rc<str>>,
    method: bool,
}

pub struct Sim {
    objects: Table<u32, Object>,
    /// Several objects can share a name. The newest one is found.
    names: HashMap<Box<str>, Vec<u32>>,
    next: u32,
    /// Goes up when something happens that can change the types of others.
    kinds: u32,
    classes: Rc<Classes>,
    calls: Rc<Calls>,
    /// Milliseconds of game time.
    pub time: u32,
    started: Instant,
    /// In order of time, then of scheduling.
    events: BTreeMap<(u32, u32), Event>,
    /// When each pending event is due.
    due: Table<u32, u32>,
    last_event: u32,
    files: Table<u32, methods::TextFile>,
    connections: BTreeMap<u32, connection::Connection>,
    targets: targets::Targets,
    goals: Table<u32, goals::Goal>,
    screen: gui::Screen,
    zoom: zoom::Zoom,
    weather: storm::Weather,
    sounds: sound::Sounds,
    shapes: Table<u32, shape::Shape>,
    triggers: Table<u32, contact::Trigger>,
    fields: Table<u32, field::Field>,
    /// Physical zones that are switched off.
    idle_zones: BTreeSet<u32>,
    /// Buildings with an alarm on.
    alarms: BTreeSet<u32>,
    /// How long the light of stations has shown, in ticks.
    glows: Table<u32, u32>,
    turrets: Table<u32, turret::Turret>,
    vehicles: Table<u32, vehicle::Vehicle>,
    bots: Table<u32, bot::Bot>,
    /// What bots choose between.
    tasks: Table<u32, bot::Task>,
    minds: bot::Minds,
    /// State of the dice for turrets that miss.
    dice: u32,
    /// The last player who hit the ground hard, and how fast.
    jolt: Option<(u32, f32)>,
    shots: Table<u32, projectile::Shot>,
    /// The latest explosions, for the scene.
    blasts: blast::Blasts,
    /// Fired in this tick and not moved yet.
    launched: Vec<u32>,
    space: space::Space,
    search: search::Search,
    input: input::Input,
    /// The game runs elsewhere, and messages say what happens in it.
    mirrored: bool,
    /// Who moves the spine, which depends on who looks.
    spines: animation::Spines,
    mirror: Option<Box<mirror::Mirror>>,
    /// Milliseconds of the recording that plays. Scripts ask for it while the
    /// mirror is in use.
    playing: Option<u32>,
    /// The line to the server. Scripts ask for it then, too.
    line: Option<net::Line>,
    net: net::Net,
    /// Writes down what the player at this computer is told.
    recorder: Option<recorder::Recorder>,
    /// Recordings that could not be saved yet, with their paths.
    unsaved: Vec<(Rc<str>, Vec<u8>)>,
    /// Scheduled calls that did not come to an end, so that each is told once.
    endless: BTreeSet<Rc<str>>,
    login: login::Login,
    trust: trust::Trust,
    /// A server that the player waits for.
    joining: Option<mirror::Joining>,
    browse: browse::Browse,
    listing: listing::Listing,
    /// For the server, once the mirror is free.
    outbox: Vec<mirror::Outgoing>,
    /// Objects that every player should know, wherever they are.
    always_scoped: BTreeSet<u32>,
    /// A script wants to stop the recording during its tick.
    stops: bool,
    /// A script asked the game to close.
    pub quit: bool,
    /// The frame rate stands above everything else on screen.
    pub shows_rate: bool,
    /// Rows of the table of times. Empty while it is off.
    pub frame_times: Vec<[String; 3]>,
    /// Options for a server that takes our place after that.
    pub successor: Option<Vec<String>>,
}

impl Default for Sim {
    fn default() -> Self {
        Self {
            objects: Table::default(),
            names: HashMap::new(),
            next: FIRST_ID,
            kinds: 1,
            classes: Classes::load().into(),
            calls: Calls::load().into(),
            time: 0,
            started: Instant::now(),
            events: BTreeMap::new(),
            due: Table::default(),
            last_event: 0,
            files: Table::default(),
            connections: BTreeMap::new(),
            targets: Default::default(),
            goals: Table::default(),
            screen: Default::default(),
            zoom: Default::default(),
            weather: Default::default(),
            sounds: Default::default(),
            shapes: Table::default(),
            triggers: Table::default(),
            fields: Table::default(),
            idle_zones: BTreeSet::new(),
            alarms: BTreeSet::new(),
            glows: Table::default(),
            turrets: Table::default(),
            vehicles: Table::default(),
            bots: Table::default(),
            tasks: Table::default(),
            minds: Default::default(),
            dice: 1,
            jolt: None,
            shots: Table::default(),
            blasts: Default::default(),
            launched: Vec::new(),
            space: Default::default(),
            search: Default::default(),
            input: Default::default(),
            mirrored: false,
            spines: Default::default(),
            mirror: None,
            playing: None,
            line: None,
            net: Default::default(),
            recorder: None,
            unsaved: Vec::new(),
            endless: BTreeSet::new(),
            login: Default::default(),
            trust: Default::default(),
            joining: None,
            browse: browse::Browse::default(),
            listing: listing::Listing::default(),
            outbox: Vec::new(),
            always_scoped: BTreeSet::new(),
            stops: false,
            quit: false,
            shows_rate: false,
            frame_times: Vec::new(),
            successor: None,
        }
    }
}

impl Sim {
    pub fn get(&self, id: u32) -> Option<&Object> {
        self.objects.get(&id).filter(|o| o.registered)
    }
    pub fn class(&self, id: u32) -> &Class {
        self.classes.get(self.objects[&id].class)
    }
    pub fn is_a(&self, id: u32, class: &str) -> bool {
        self.classes.is_a(self.objects[&id].class, class)
    }
    /// Type bits, which searches filter by. A datablock can add its own, such
    /// as a generator's.
    pub fn type_mask(&self, id: u32) -> u32 {
        let kind = &self.objects[&id].kind;
        let mask = match kind.get() {
            (at, mask) if at == self.kinds => mask,
            _ => {
                let mask = self.find_type(id);
                kind.set((self.kinds, mask));
                mask
            }
        };
        // A dead player is a corpse.
        let dead = |s: &shape::Shape| s.health != shape::Health::Enabled;
        if mask & PLAYER != 0 && self.shapes.get(&id).is_some_and(dead) {
            return mask & !PLAYER | CORPSE;
        }
        mask
    }
    /// The type of the class and of the datablock.
    fn find_type(&self, id: u32) -> u32 {
        let data = self.reference(id, "dataBlock");
        let extra = data.map_or(0, |id| to_int(&self.text(id, "dynamicType")));
        self.class(id).mask | extra
    }
    /// A field of this object has changed, or whether others can refer to it.
    fn forget_type(&mut self, id: u32) {
        let object = &self.objects[&id];
        object.kind.set((0, 0));
        // Anything can serve as a datablock if it has this field.
        if object.dynamic.contains_key("dynamictype") || self.is_a(id, "SimDataBlock") {
            self.kinds += 1;
        }
    }
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        let mut ids: Vec<_> = self.objects.keys().copied().collect();
        ids.sort_unstable();
        ids.into_iter().filter(|id| self.objects[id].registered)
    }
    /// Look for `path`, such as `Teams/team1`, below a group.
    fn below(&self, group: u32, path: &str) -> Option<u32> {
        let (name, rest) = match path.split_once('/') {
            Some((name, rest)) => (name, Some(rest)),
            None => (path, None),
        };
        let named = |id: &&u32| self.objects[id].name.eq_ignore_ascii_case(name);
        let members = &self.objects[&group].members;
        let id = *members.iter().find(named).filter(|_| !name.is_empty())?;
        match rest {
            Some(rest) => self.below(id, rest),
            None => Some(id),
        }
    }
    fn rename(&mut self, id: u32, name: &str) {
        let old = std::mem::replace(
            &mut self.objects.get_mut(&id).unwrap().name,
            name.trim().into(),
        );
        self.forget_name(id, &old);
        if self.objects[&id].registered && !name.is_empty() {
            let key = name.trim().to_ascii_lowercase().into();
            self.names.entry(key).or_default().push(id);
        }
    }
    fn forget_name(&mut self, id: u32, name: &str) {
        let key = name.to_ascii_lowercase();
        if let Some(ids) = self.names.get_mut(&*key) {
            ids.retain(|other| *other != id);
        }
    }

    /// A built-in field's element, if the index fits. As in the original, an
    /// array needs an index and a single value refuses anything but 0.
    fn element(&self, id: u32, name: &str, index: &str) -> Option<(Rc<Field>, Option<usize>)> {
        let field = self.class(id).field(name)?.clone();
        let element = match index {
            "" if field.count == 1 => Some(0),
            "" => None,
            index => Some(to_int(index) as usize).filter(|i| *i < field.count),
        };
        Some((field, element))
    }
    pub fn text(&self, id: u32, name: &str) -> Rc<str> {
        if self.class(id).field(name).is_some() {
            return self.text_at(id, name, "");
        }
        self.text_at(id, &name.to_ascii_lowercase(), "")
    }
    fn text_at(&self, id: u32, name: &str, index: &str) -> Rc<str> {
        let object = &self.objects[&id];
        let Some((field, element)) = self.element(id, name, index) else {
            let value = match index {
                "" => object.dynamic.get(name),
                index => object.dynamic.get(&*dynamic_name(name, index)),
            };
            return value.cloned().unwrap_or_default();
        };
        let Some(element) = element else {
            return "".into();
        };
        match object.fields.get(&(field.slot, element)) {
            // A deleted object leaves an empty reference.
            Some(Data::Object(id)) => match self.get(*id) {
                Some(object) if object.name.is_empty() => id.to_string().into(),
                Some(object) => object.name.clone(),
                None => "".into(),
            },
            Some(data) => field.kind.print(data),
            None => field.default(element),
        }
    }
    /// The object a field such as `dataBlock` refers to.
    pub fn reference(&self, id: u32, name: &str) -> Option<u32> {
        let field = self.class(id).field(name)?;
        match self.objects[&id].fields.get(&(field.slot, 0)) {
            Some(Data::Object(id)) => Some(*id).filter(|id| self.get(*id).is_some()),
            _ => None,
        }
    }
    pub fn set(&mut self, id: u32, name: &str, value: &str) {
        self.set_at(id, &name.to_ascii_lowercase(), "", value);
    }
    fn set_at(&mut self, id: u32, name: &str, index: &str, value: &str) {
        self.screen.changed(id);
        if ["datablock", "dynamictype"].contains(&name) {
            self.forget_type(id);
            // It may be about to get the field.
            self.kinds += u32::from(name == "dynamictype");
        }
        let Some((field, element)) = self.element(id, name, index) else {
            let object = self.objects.get_mut(&id).unwrap();
            let name = dynamic_name(name, index);
            if value.is_empty() {
                object.dynamic.remove(&name);
            } else {
                object.dynamic.insert(name, value.into());
            }
            return;
        };
        let Some(element) = element else { return };
        let data = match field.kind {
            Kind::Object => self.find(value).map(Data::Object),
            kind => Some(kind.parse(value, &field.words)),
        };
        let object = self.objects.get_mut(&id).unwrap();
        match data {
            Some(data) => object.fields.insert((field.slot, element), data),
            None => object.fields.remove(&(field.slot, element)),
        };
    }

    pub fn add_member(&mut self, set: u32, id: u32) {
        let class = self.objects[&set].class;
        if set == id || !self.classes.is_a(class, "SimSet") {
            return;
        }
        if self.classes.is_a(class, "SimGroup") {
            if self.objects[&id].group == Some(set) {
                return;
            }
            if let Some(old) = self.objects[&id].group {
                self.remove_member(old, id);
            }
            self.objects.get_mut(&id).unwrap().group = Some(set);
        } else if self.objects[&set].members.contains(&id) {
            return;
        } else {
            self.objects.get_mut(&id).unwrap().sets.push(set);
        }
        self.objects.get_mut(&set).unwrap().members.push(id);
    }
    pub fn remove_member(&mut self, set: u32, id: u32) {
        if let Some(set) = self.objects.get_mut(&set) {
            set.members.retain(|member| *member != id);
        }
        if let Some(object) = self.objects.get_mut(&id) {
            object.sets.retain(|other| *other != set);
            object.group = object.group.filter(|group| *group != set);
        }
    }

    fn insert(&mut self, class: usize, name: &str, datablock: bool) -> u32 {
        let id = self.next;
        self.next = id.wrapping_add(1);
        self.objects.insert(
            id,
            Object {
                name: name.into(),
                class,
                namespace: self.classes.get(class).name.clone(),
                group: None,
                members: Vec::new(),
                sets: Vec::new(),
                fields: Table::default(),
                dynamic: BTreeMap::new(),
                registered: false,
                datablock,
                target: -1,
                kind: Cell::default(),
            },
        );
        id
    }

    fn post(&mut self, delay: u32, event: Event) -> u32 {
        self.last_event += 1;
        let at = self.time.saturating_add(delay);
        self.events.insert((at, self.last_event), event);
        self.due.insert(self.last_event, at);
        self.last_event
    }
    fn forget_events(&mut self, target: u32) {
        self.events.retain(|(_, number), event| {
            let keep = event.target != target;
            if !keep {
                self.due.remove(number);
            }
            keep
        });
    }
    fn cancel(&mut self, event: u32) {
        if let Some(at) = self.due.remove(&event) {
            self.events.remove(&(at, event));
        }
    }
}

/// `%object.name[3]` and `%object.name3` are the same added field.
fn dynamic_name(name: &str, index: &str) -> Box<str> {
    format!("{name}{}", index.to_ascii_lowercase()).into()
}

impl Objects for Sim {
    /// Find by ID, name, or a path such as `MissionGroup/Teams/team1`.
    fn find(&self, text: &str) -> Option<u32> {
        if let Some(path) = text.strip_prefix('/') {
            return self.below(ROOT, path);
        }
        let (first, rest) = match text.split_once('/') {
            Some((first, rest)) => (first, Some(rest)),
            None => (text, None),
        };
        // Only the first digit counts, so that the result of a ray cast, which
        // starts with an ID, works as an object.
        let number = first.starts_with(|c: char| c.is_ascii_digit());
        // `-1` finds nothing, which scripts rely on after a failed search.
        let id = if number {
            Some(to_int(first)).filter(|id| self.get(*id).is_some())
        } else {
            let ids = self.names.get(&*first.to_ascii_lowercase());
            ids.and_then(|ids| ids.last().copied())
        }?;
        match rest {
            Some(rest) => self.below(id, rest),
            None => Some(id),
        }
    }
    fn namespace(&self, id: u32) -> Rc<str> {
        self.objects[&id].namespace.clone()
    }
    fn field(vm: &mut Vm<Self>, id: u32, name: &str, index: &str) -> Rc<str> {
        vm.host.text_at(id, name, index)
    }
    fn set_field(vm: &mut Vm<Self>, id: u32, name: &str, index: &str, value: &str) {
        vm.host.set_at(id, name, index, value);
    }

    fn create(vm: &mut Vm<Self>, request: &Creation) -> Option<u32> {
        let classes = vm.host.classes.clone();
        let class = classes.find(request.class);
        let kind = if request.datablock {
            "datablock"
        } else {
            "SimObject"
        };
        let base = if request.datablock {
            "SimDataBlock"
        } else {
            "SimObject"
        };
        let Some(class) = class.filter(|class| classes.is_a(*class, base)) else {
            let text = format!("Unable to instantiate non-{kind} class {}.", request.class);
            vm.print(Level::Error, text);
            return None;
        };
        // Declaring a datablock again changes the one that exists.
        if let Some(old) = vm.host.find(request.name).filter(|_| request.datablock) {
            if vm.host.objects[&old].class == class {
                return Some(old);
            }
            let text = format!(
                "Cannot re-declare data block {} with a different class.",
                request.name
            );
            vm.print(Level::Error, text);
            return None;
        }
        let id = vm
            .host
            .insert(class, request.name.trim(), request.datablock);
        if let Some(name) = request.parent {
            match vm.host.find(name).map(|id| &vm.host.objects[&id]) {
                Some(parent) => {
                    // Built-in fields only carry over within one class.
                    let same = parent.class == class;
                    let fields = if same {
                        parent.fields.clone()
                    } else {
                        Table::default()
                    };
                    let dynamic = parent.dynamic.clone();
                    let object = vm.host.objects.get_mut(&id).unwrap();
                    (object.fields, object.dynamic) = (fields, dynamic);
                }
                None => {
                    let text = format!("Unable to find parent object {name} for {}.", request.name);
                    vm.print(Level::Error, text);
                }
            }
        }
        Some(id)
    }

    fn add(vm: &mut Vm<Self>, id: u32, group: Option<u32>) -> bool {
        if vm.host.objects[&id].registered {
            return true;
        }
        if !vm.register_object(id) {
            let object = vm.host.objects.remove(&id);
            let name = object.map(|o| o.name).unwrap_or_default();
            vm.print(
                Level::Error,
                format!("Register object failed for object {name}."),
            );
            return false;
        }
        // A callback may already have deleted it or chosen its group.
        if vm.host.get(id).is_some_and(|o| o.group.is_none()) {
            let group = group.or_else(|| {
                let instant = vm.host.find(&vm.global("instantGroup"))?;
                Some(instant).filter(|id| vm.host.is_a(*id, "SimGroup"))
            });
            let group = group.unwrap_or(ROOT);
            vm.host.add_member(group, id);
            vm.regrouped(id, group);
        }
        vm.host.get(id).is_some()
    }
}

impl Vm<Sim> {
    /// Create the root group and built-in sets, and offer the engine calls.
    pub fn start_sim(&mut self) {
        let classes = self.host.classes.clone();
        for class in classes.iter() {
            if let Some(parent) = class.parent {
                self.link(&class.name, &classes.get(parent).name);
            }
        }
        methods::register(self);
        platform::register(self);
        login::register(self);
        account::register(self);
        trust::register(self);
        connection::register(self);
        targets::register(self);
        gui::register(self);
        search::register(self);
        shape::register(self);
        animation::register(self);
        mount::register(self);
        image::register(self);
        contact::register(self);
        item::register(self);
        goals::register(self);
        zoom::register(self);
        sound::register(self);
        storm::register(self);
        player::register(self);
        camera::register(self);
        input::register(self);
        field::register(self);
        lock::register(self);
        projectile::register(self);
        turret::register(self);
        deploy::register(self);
        vehicle::register(self);
        bot::register(self);
        mirror::register(self);
        serve::register(self);
        browse::register(self);
        self.host.next = ROOT;
        self.add_built_in("SimGroup", "RootGroup");
        self.host.next = FIRST_ID;
        for (class, name) in BUILT_IN {
            let id = self.add_built_in(class, name);
            self.host.add_member(ROOT, id);
        }
    }
    fn add_built_in(&mut self, class: &str, name: &str) -> u32 {
        let class = self.host.classes.find(class).expect("a built-in class");
        let id = self.host.next;
        self.host.insert_registered(class, name);
        id
    }

    fn register_object(&mut self, id: u32) -> bool {
        let is = |vm: &Self, class| vm.host.is_a(id, class);
        let name = self.host.objects[&id].name.clone();
        self.host.objects.get_mut(&id).unwrap().registered = true;
        self.host.forget_type(id);
        self.host.rename(id, &name);
        let class = self.host.class(id).name.clone();

        if is(self, "GameBaseData") {
            let kind = self.host.text(id, "className");
            if !name.is_empty() {
                if kind.is_empty() || kind.eq_ignore_ascii_case(&class) {
                    self.link(&name, &class);
                } else {
                    self.link(&kind, &class);
                    self.link(&name, &kind);
                }
                self.host.objects.get_mut(&id).unwrap().namespace = name.clone();
            }
            if kind.is_empty() {
                self.host.set(id, "className", &class);
            }
        } else if is(self, "TSShapeConstructor") {
            let file = self.host.text(id, "baseShape");
            self.host.space.forget_shape(&file);
        } else if is(self, "ScriptObject") {
            // The object's own name is not a namespace, unlike in later Torque.
            let kind = self.host.text(id, "class");
            let parent = self.host.text(id, "superClass");
            if !kind.is_empty() {
                if parent.is_empty() {
                    self.link(&kind, "ScriptObject");
                } else {
                    self.link(&kind, &parent);
                    self.link(&parent, "ScriptObject");
                }
                self.host.objects.get_mut(&id).unwrap().namespace = kind;
            }
        } else if is(self, "GuiControl") || NAMED.iter().any(|class| is(self, class)) {
            if !name.is_empty() {
                self.link(&name, &class);
                self.host.objects.get_mut(&id).unwrap().namespace = name.clone();
            }
            if is(self, "GuiControl") {
                self.notify(id, "onAdd", &[]);
            }
        }
        if self.host.objects.get(&id).is_some_and(|o| o.datablock) {
            let group = self.host.find(DATABLOCKS).expect("a built-in group");
            self.host.add_member(group, id);
        }
        if is(self, "SceneObject") {
            self.host.place(id);
        }
        if self.host.get(id).is_some() && is(self, "GameBase") && !self.host.mirrored {
            let Some(data) = self.host.reference(id, "dataBlock") else {
                self.unregister(id);
                return false;
            };
            let object: Rc<str> = id.to_string().into();
            self.notify(data, "onNewDataBlock", std::slice::from_ref(&object));
            if ANNOUNCED.iter().any(|class| is(self, class)) {
                self.notify(data, "onAdd", &[object]);
            }
            if self.host.get(id).is_some() && is(self, "Turret") {
                self.first_barrel(id);
            }
            if self.host.get(id).is_some() && is(self, "Projectile") {
                self.launch(id);
            }
        }
        true
    }
    /// Call a script method if there is one. The engine never complains about
    /// a callback nobody wrote.
    pub fn notify(&mut self, id: u32, name: &str, args: &[Rc<str>]) -> Rc<str> {
        if self.host.get(id).is_some() && self.has_method(id, name) {
            self.call_method(id, name, args)
        } else {
            "".into()
        }
    }
    /// Give an object another datablock.
    pub fn set_datablock(&mut self, id: u32, data: u32) {
        self.host.set(id, "dataBlock", &data.to_string());
        self.notify(data, "onNewDataBlock", &[id.to_string().into()]);
    }

    pub fn delete(&mut self, id: u32) {
        if id != ROOT && self.host.get(id).is_some() {
            self.unregister(id);
            self.host.objects.remove(&id);
        }
    }
    fn unregister(&mut self, id: u32) {
        if self.host.recorder.as_ref().is_some_and(|r| r.is_of(id)) {
            self.stop_recording();
        }
        self.lose_guest(id);
        self.stop_asking(id);
        if self.host.mirrored && self.host.find(connection::SERVER) == Some(id) {
            self.end_mirror();
            if self.host.get(id).is_none() {
                return;
            }
        }
        if self.host.is_a(id, "GuiControl") {
            self.notify(id, "onRemove", &[]);
        } else if !self.host.mirrored && ANNOUNCED.iter().any(|class| self.host.is_a(id, class)) {
            if let Some(data) = self.host.reference(id, "dataBlock") {
                self.notify(data, "onRemove", &[id.to_string().into()]);
            }
        }
        // The callback may have deleted the object itself.
        if self.host.get(id).is_none() {
            return;
        }
        self.end_projectile(id);
        self.leave_triggers(id);
        self.release(id);
        if self.host.is_a(id, "SimGroup") {
            // Newest first, as in the original.
            let mut members = self.host.objects[&id].members.clone();
            members.sort_unstable();
            for member in members.into_iter().rev() {
                self.delete(member);
            }
        }
        let Some(object) = self.host.objects.get_mut(&id) else {
            return;
        };
        object.registered = false;
        let name = object.name.clone();
        let sets: Vec<_> = object.sets.iter().copied().chain(object.group).collect();
        for member in object.members.clone() {
            self.host.remove_member(id, member);
        }
        for set in sets {
            self.host.remove_member(set, id);
        }
        self.host.forget_type(id);
        self.host.forget_name(id, &name);
        methods::close(self, id);
        self.host.connections.remove(&id);
        self.host.always_scoped.remove(&id);
        self.host.targets.release(id);
        self.host.goals.remove(&id);
        self.host.sounds.forget(id);
        self.host.screen.forget(id);
        self.host.displace(id);
        self.host.shapes.remove(&id);
        self.host.shots.remove(&id);
        self.host.fields.remove(&id);
        self.host.turrets.remove(&id);
        self.host.vehicles.remove(&id);
        self.host.bots.remove(&id);
        self.host.tasks.remove(&id);
        self.host.idle_zones.remove(&id);
        self.host.alarms.remove(&id);
        self.host.glows.remove(&id);
        self.host.input.forget(id);
        self.host.forget_events(id);
    }

    /// The bits of `$TypeMasks::<name>ObjectType` for each name.
    fn types(&self, names: &[&str]) -> u32 {
        let bits = |name| to_int(&self.global(&format!("TypeMasks::{name}ObjectType")));
        names.iter().fold(0, |mask, name| mask | bits(name))
    }
    /// One step of the simulation: what moves, then what is due.
    pub fn tick(&mut self) {
        self.listen();
        self.tick_joining();
        self.tick_browse();
        if self.host.mirrored {
            return self.tick_mirror();
        }
        self.show_control();
        let client = self.host.find(connection::CLIENT);
        let steered = client.and_then(|id| self.host.control(id));
        let mut moves = HashMap::new();
        let mut own = input::Move::default();
        if let Some(id) = steered {
            let input = self.next_move();
            own = input;
            moves.insert(id, input);
            self.pass_on(id, &mut moves);
        }
        self.tick_bots(&mut moves);
        let mut steps = self.guest_steps();
        self.host.launched.clear();
        self.forget_blasts();
        for id in self.host.active() {
            if let Some(steps) = steps.remove(&id) {
                for step in steps {
                    self.tick_object(id, Some(step));
                }
            } else {
                self.tick_object(id, moves.remove(&id));
            }
            // A shot moves for the first time right after whoever fired it.
            for shot in std::mem::take(&mut self.host.launched) {
                self.tick_projectile(shot);
            }
        }
        self.tick_sensors();
        self.tick_goals();
        self.tick_weather();
        self.tick_sounds();
        self.advance(TICK);
        self.tell_guests();
        self.tell_tape(&own);
    }
    fn tick_object(&mut self, id: u32, input: Option<input::Move>) {
        // Something earlier in this tick may have deleted it.
        if self.host.get(id).is_none() {
            return;
        }
        if self.host.is_a(id, "Trigger") {
            return self.tick_trigger(id);
        }
        if self.host.is_a(id, "ForceFieldBare") {
            return self.tick_field(id);
        }
        if self.host.is_a(id, "Projectile") {
            return self.tick_projectile(id);
        }
        if self.host.is_a(id, "StationFXPersonal") || self.host.is_a(id, "StationFXVehicle") {
            return self.tick_glow(id);
        }
        if let Some(input) = input {
            // Others go on from this, so it has to be what really happens.
            let shape = self.host.shape(id);
            shape.step = if shape.move_disabled {
                input::Move::default()
            } else {
                input
            };
        }
        self.tick_shape(id, input.as_ref());
        if self.host.get(id).is_none() {
            return;
        }
        if self.host.is_a(id, "Vehicle") {
            return self.tick_vehicle(id, input.as_ref());
        }
        if !self.host.is_a(id, "Player") {
            self.follow(id);
        }
        if self.host.is_a(id, "Player") {
            self.tick_player(id, input.unwrap_or_default());
        } else if self.host.is_a(id, "Item") {
            self.tick_item(id);
        } else if self.host.is_a(id, "Turret") {
            self.tick_turret(id, input.as_ref());
        } else if let Some(input) = input.filter(|_| self.host.is_a(id, "Camera")) {
            self.tick_camera(id, input);
        }
    }
    /// Move game time forward and run what becomes due, in order.
    pub fn advance(&mut self, milliseconds: u32) {
        let end = self.host.time.saturating_add(milliseconds);
        let (mut steps, mut names) = (0, HashMap::<_, usize>::new());
        while let Some((&(at, number), _)) = self.host.events.first_key_value() {
            if at > end || self.host.quit {
                break;
            }
            let run: usize = names.values().sum();
            if run >= MOST_EVENTS || steps >= MAX_STEPS {
                let most = names.iter().max_by_key(|(_, count)| **count);
                let (name, count) = most.expect("a call");
                self.warn_of_endless(name, *count, run);
                break;
            }
            let event = self.host.events.remove(&(at, number)).unwrap();
            self.host.due.remove(&number);
            // Those left over from the last time come late.
            self.host.time = self.host.time.max(at);
            if self.host.get(event.target).is_none() {
                continue;
            }
            if event.method {
                self.notify(event.target, &event.name, &event.args);
            } else {
                self.call(&event.name, &event.args);
            }
            steps += self.steps_of_last_call();
            *names.entry(event.name).or_default() += 1;
        }
        self.host.time = end;
    }
    /// Calls that schedule themselves again at once would never let time pass.
    fn warn_of_endless(&mut self, name: &Rc<str>, count: usize, all: usize) {
        if self.host.endless.insert(name.clone()) {
            let text = format!(
                "Scheduled calls don't come to an end: {count} of the last {all} ran {name}. \
                 The rest waits for the next tick."
            );
            self.print(Level::Error, text);
        }
    }

    /// Which of the original's functions this engine has.
    pub fn compatibility(&self) -> calls::Compatibility {
        let mut result = calls::Compatibility::default();
        for (class, name) in self.host.calls.names() {
            let has = self
                .ancestry(class)
                .any(|above| self.has_native(above, name));
            if !has {
                result.missing += 1;
                continue;
            }
            match calls::gap(class, name) {
                None => result.done += 1,
                Some(gap) if gap.state == "ignored" => result.ignored += 1,
                Some(gap) => result.gaps.push(gap),
            }
        }
        result
            .gaps
            .sort_by_key(|gap| (gap.state, gap.class, gap.name));
        result
    }
    /// Calls that did nothing, most frequent first. True if the original
    /// engine has them, so they are still to be written. The rest are mistakes
    /// in the scripts, or functions a script file would have defined.
    pub fn coverage(&self) -> Vec<(&str, u32, bool)> {
        let missing = self.missing.iter();
        let mut rows: Vec<_> = missing
            .map(|(name, count)| (&**name, *count, self.is_original(name)))
            .collect();
        rows.sort_by_key(|(_, count, known)| (!known, std::cmp::Reverse(*count)));
        rows
    }
    /// `name` is `function`, `namespace::function` or `namespace.method`.
    fn is_original(&self, name: &str) -> bool {
        let has = |class: &str, name| self.host.calls.arguments(class, name).is_some();
        match name.rsplit_once(['.', ':']) {
            None => has("", name),
            Some((namespace, method)) => self
                .ancestry(namespace.trim_end_matches(':'))
                .any(|class| has(class, method)),
        }
    }
}

impl Sim {
    fn insert_registered(&mut self, class: usize, name: &str) {
        let id = self.insert(class, "", false);
        self.objects.get_mut(&id).unwrap().registered = true;
        self.rename(id, name);
    }
}

#[cfg(test)]
mod tests;
