//! The objects of the first game. Each one is in a group, and scripts reach it
//! by its number, or by its name and the names of its groups.
use super::{
    bots, collision,
    ground::{self, Ground},
    inventory, local, mirror, moving,
    player::Move,
    screen, server, shots, space, turrets, vehicles,
};
use crate::{
    interior::{self, first::Index},
    invalid,
    matrix::{self, Transform, Vector},
    vfs::Vfs,
    vm::{
        number::{to_float, to_int},
        Creation, Level, Objects, Vm,
    },
};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::Path,
    rc::Rc,
};

/// The manager of all objects. Clients also know the server by this number.
pub const MANAGER: u32 = 2048;
/// Numbers of data blocks, far away from those that scripts write down.
const FIRST_DATA: u32 = 1 << 24;
const FIRST_OBJECT: u32 = 8193;

/// What has a shape in its data block.
pub(super) const SHAPES: [&str; 7] = [
    "StaticShape",
    "Turret",
    "Sensor",
    "Item",
    "Moveable",
    "Mine",
    "Flier",
];
/// What has a place, a team and calls from the engine.
const BASES: [&str; 11] = [
    "StaticShape",
    "Turret",
    "Sensor",
    "Item",
    "Moveable",
    "Marker",
    "Trigger",
    "Player",
    "Mine",
    "Flier",
    "ObserverCamera",
];
/// Groups own what is in them. A set only refers to it.
const GROUPS: [&str; 4] = ["SimGroup", "TeamGroup", "DropPointGroup", "SimPath"];

/// Where an object keeps how much energy comes back in a second.
pub(super) const RECHARGE: &str = "rechargerate";

pub(super) type Fields = BTreeMap<String, Rc<str>>;

#[derive(Default)]
pub struct World {
    objects: BTreeMap<u32, Object>,
    /// Objects outside of any group.
    top: Vec<u32>,
    /// Data blocks in the order of the scripts.
    data: Vec<Object>,
    data_names: HashMap<String, u32>,
    last: u32,
    /// Where scripts put objects that have no group. None is the top.
    pub(super) instant: Option<u32>,
    pub(super) server: server::Server,
    pub(super) bots: Vec<bots::Bot>,
    pub(super) screens: screen::Screens,
    pub(super) local: local::Local,
    /// Objects after this one belong to the server in the same program.
    before_server: Option<u32>,
    pub(super) space: space::Space,
    /// The shapes that were needed, by their files.
    pub(super) looks: HashMap<String, Rc<space::Look>>,
    pub(super) effects: super::effects::Effects,
    pub(super) sounds: super::sounds::Sounds,
    pub(super) net: super::net::Net,
    /// Objects that are gone, and since when. Players elsewhere still have to
    /// hear how they ended.
    remains: BTreeMap<u32, (f64, Object)>,
    pub(super) solids: Option<Rc<collision::Solids>>,
    /// Something that players can run into is new, gone or somewhere else.
    pub(super) is_changed: bool,
    /// Another server decides what happens here, so its scripts don't run.
    pub(super) is_mirror: bool,
    /// What it says. It isn't here while it is at work.
    pub(super) mirror: Option<Box<mirror::Mirror>>,
}
struct Object {
    class: Rc<str>,
    name: Rc<str>,
    group: Option<u32>,
    members: Vec<u32>,
    fields: Fields,
    base: Option<Box<Base>>,
}
impl Object {
    fn new(class: &str, name: &str, base: Option<Base>) -> Self {
        Self {
            class: class.into(),
            name: name.into(),
            group: None,
            members: Vec::new(),
            fields: Fields::new(),
            base: base.map(Box::new),
        }
    }
}
/// What the engine itself knows about an object with a place.
#[derive(Default)]
pub(super) struct Base {
    pub position: Vector,
    /// Angles around the axes.
    pub rotation: Vector,
    pub team: i32,
    /// The name on the map. Scripts also use it as a namespace.
    pub map_name: Rc<str>,
    pub data: Option<u32>,
    /// The clients who own and who steer it, or 0.
    pub owner: u32,
    pub control: u32,
    /// Whether it makes power itself.
    pub is_generator: bool,
    /// How many generators it gets power from.
    pub power: u32,
    pub state: State,
    pub is_active: bool,
    pub damage: f32,
    /// Damage that goes away in a second.
    pub repair_rate: f32,
    /// Damage that is still to be repaired at once.
    pub repairs: f32,
    pub energy: f32,
    /// The animations by their slots.
    pub threads: [Thread; 3],
    pub is_target: bool,
    /// What a player carries.
    pub gear: inventory::Gear,
    pub velocity: Vector,
    /// The size of the shape.
    pub bounds: [Vector; 2],
    pub radius: f32,
    /// Who threw it, and when.
    pub thrown: Option<(u32, f64)>,
    /// It lies still until something moves it.
    pub is_resting: bool,
    pub body: Option<Box<space::Body>>,
    /// What the keys of the player who steers it want.
    pub wish: Move,
    /// The player who steers it is behind, so it doesn't move.
    pub waits: bool,
    /// The teams that see it, one bit for each.
    pub seen_by: u32,
    /// Something near it jams sensors.
    pub is_jammed: bool,
    pub barrel: Option<turrets::Barrel>,
    pub flight: Option<Box<vehicles::Flight>>,
    /// The way of a lift or a door.
    pub route: Option<Box<moving::Route>>,
    /// The client who gets the credit for what it does.
    pub credit: u32,
    /// How it flies, for what comes out of a weapon.
    pub shot: Option<Box<shots::Shot>>,
}
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum State {
    #[default]
    Enabled,
    Disabled,
    Destroyed,
}
/// An animation that a script plays.
#[derive(Default)]
pub(super) struct Thread {
    pub sequence: Rc<str>,
    pub is_playing: bool,
    pub is_backward: bool,
    /// From 0 to 1.
    pub position: f32,
}
fn is_one_of(class: &str, all: &[&str]) -> bool {
    all.iter().any(|known| class.eq_ignore_ascii_case(known))
}

impl World {
    /// All objects of these classes, in the order of the mission.
    pub fn all<'a>(&'a self, classes: &'a [&str]) -> impl Iterator<Item = u32> + 'a {
        let known = |object: &Object| is_one_of(&object.class, classes);
        let found = self.objects.iter().filter(move |(_, object)| known(object));
        found.map(|(id, _)| *id)
    }
    fn get(&self, id: u32) -> Option<&Object> {
        match id.checked_sub(FIRST_DATA) {
            Some(i) => self.data.get(i as usize),
            None => self.objects.get(&id),
        }
    }
    fn get_mut(&mut self, id: u32) -> Option<&mut Object> {
        match id.checked_sub(FIRST_DATA) {
            Some(i) => self.data.get_mut(i as usize),
            None => self.objects.get_mut(&id),
        }
    }
    pub fn text(&self, id: u32, field: &str) -> &str {
        let object = self.get(id);
        object
            .and_then(|object| object.fields.get(&field.to_ascii_lowercase()))
            .map_or("", |text| text)
    }
    pub fn floats<const N: usize>(&self, id: u32, field: &str) -> [f32; N] {
        matrix::numbers(self.text(id, field))
    }
    pub fn number(&self, id: u32, field: &str) -> f32 {
        self.floats::<1>(id, field)[0]
    }
    /// A number of a data block that doesn't have to give it.
    pub(super) fn number_or(&self, data: u32, field: &str, usual: f32) -> f32 {
        match self.text(data, field) {
            "" => usual,
            _ => self.number(data, field),
        }
    }
    /// The damage that a shape can take.
    pub(super) fn max_damage(&self, data: u32) -> f32 {
        self.number_or(data, "maxDamage", 1.)
    }
    pub fn place(&self, id: u32) -> Transform {
        let [position, rotation] = match self.base(id) {
            Some(base) => [base.position, base.rotation],
            None => ["position", "rotation"].map(|field| self.floats(id, field)),
        };
        Transform {
            position,
            rotation: matrix::from_euler(rotation),
        }
    }
    /// Players pick it up instead of running into it.
    pub fn is_item(&self, id: u32) -> bool {
        self.is_a(id, "Item")
    }
    pub(super) fn is_a(&self, id: u32, class: &str) -> bool {
        let object = self.get(id);
        object.is_some_and(|object| object.class.eq_ignore_ascii_case(class))
    }
    pub(super) fn class(&self, id: u32) -> Rc<str> {
        self.get(id)
            .map_or("".into(), |object| object.class.clone())
    }
    pub(super) fn name(&self, id: u32) -> Rc<str> {
        self.get(id).map_or("".into(), |object| object.name.clone())
    }
    pub(super) fn set_name(&mut self, id: u32, name: &str) {
        if let Some(object) = self.get_mut(id) {
            object.name = name.into();
        }
    }
    /// Everything that the engine can move, and where it is.
    pub(super) fn moving_places(&self) -> HashMap<u32, Transform> {
        let ids = self
            .objects
            .iter()
            .filter(|(_, object)| object.base.is_some());
        ids.map(|(id, _)| (*id, self.place(*id))).collect()
    }
    pub(super) fn base(&self, id: u32) -> Option<&Base> {
        self.objects.get(&id)?.base.as_deref()
    }
    pub(super) fn base_mut(&mut self, id: u32) -> Option<&mut Base> {
        self.objects.get_mut(&id)?.base.as_deref_mut()
    }
    /// Everything that has a place, a team and damage.
    pub(super) fn objects_with_base(&self) -> impl Iterator<Item = u32> + '_ {
        let all = self.objects.iter();
        all.filter(|(_, object)| object.base.is_some())
            .map(|(id, _)| *id)
    }
    /// The data block of an object.
    pub fn data(&self, id: u32) -> Option<u32> {
        self.base(id)?.data
    }
    pub fn find_data(&self, name: &str) -> Option<u32> {
        self.data_names.get(&name.to_ascii_lowercase()).copied()
    }
    /// All data blocks of a class, in the order of the scripts.
    pub(super) fn all_data<'a>(&'a self, class: &'a str) -> impl Iterator<Item = u32> + 'a {
        let blocks = self.data.iter().zip(FIRST_DATA..);
        let blocks = blocks.filter(move |(block, _)| block.class.eq_ignore_ascii_case(class));
        blocks.map(|(_, id)| id)
    }
    /// All data blocks.
    pub(super) fn data_ids(&self) -> impl Iterator<Item = u32> {
        FIRST_DATA..FIRST_DATA + self.data.len() as u32
    }
    /// Keep a value of the engine itself.
    pub(super) fn set_native(&mut self, id: u32, field: &str, value: Rc<str>) {
        if let Some(object) = self.get_mut(id) {
            object.fields.insert(field.into(), value);
        }
    }
    /// The box around an object.
    pub(super) fn bounds(&self, id: u32) -> [Vector; 2] {
        let place = self.place(id);
        let position = place.position;
        let data = self.data(id);
        let Some(data) = data.filter(|_| self.is_a(id, "Player")) else {
            let own = self.base(id).map_or([[0.; 3]; 2], |base| base.bounds);
            return place.around(own);
        };
        let size = |field| self.number(data, field);
        let [x, y] = ["boxWidth", "boxDepth"].map(|field| size(field) * 0.5);
        [
            matrix::add(position, [-x, -y, 0.]),
            matrix::add(position, [x, y, size("boxNormalHeight")]),
        ]
    }
    /// A field that is true or false.
    pub fn flag(&self, id: u32, field: &str) -> bool {
        is_true(self.text(id, field))
    }

    /// Find an object as the original does: by its number, or by its name at
    /// the top. More names after a slash lead into groups.
    pub(super) fn object(&self, text: &str) -> Option<u32> {
        let mut parts = text.trim_ascii_start().split(['/', '\\']);
        let first = parts.next()?;
        let mut found = if first.starts_with(|c: char| c.is_ascii_digit()) {
            let id = to_int(first);
            self.objects.contains_key(&id).then_some(id)?
        } else if first.is_empty() {
            self.member(None, parts.next()?)?
        } else {
            self.member(None, first)?
        };
        for part in parts {
            found = self.member(Some(found), part)?;
        }
        Some(found)
    }
    /// The newest member of a group with this name.
    fn member(&self, group: Option<u32>, name: &str) -> Option<u32> {
        let named = |id: &&u32| self.objects[*id].name.eq_ignore_ascii_case(name);
        let mut members = self.members(group).iter().rev();
        members.find(named).filter(|_| !name.is_empty()).copied()
    }
    pub(super) fn members(&self, group: Option<u32>) -> &[u32] {
        match group {
            Some(id) => self.get(id).map_or(&[], |object| &object.members),
            None => &self.top,
        }
    }
    pub(super) fn is_set(&self, id: u32) -> bool {
        self.is_group(id) || self.is_a(id, "SimSet")
    }
    fn is_group(&self, id: u32) -> bool {
        self.get(id)
            .is_some_and(|object| is_one_of(&object.class, &GROUPS))
            || self.screens.controls.contains_key(&id)
    }
    pub(super) fn group(&self, id: u32) -> Option<u32> {
        self.get(id)?.group
    }
    /// The groups around an object, from the inside out.
    pub(super) fn groups(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::successors(self.group(id), |group| self.group(*group))
    }
    /// A group takes the object away from its old one.
    pub(super) fn put(&mut self, id: u32, into: Option<u32>) {
        if let Some(set) = into.filter(|set| !self.is_group(*set)) {
            let members = &mut self.objects.get_mut(&set).unwrap().members;
            if !members.contains(&id) {
                members.push(id);
            }
            return;
        }
        // A group can't be inside of itself.
        if into == Some(id) || into.is_some_and(|into| self.groups(into).any(|g| g == id)) {
            return;
        }
        let old = self.group(id);
        self.take(id, old);
        self.objects.get_mut(&id).unwrap().group = into;
        match into {
            Some(group) => self.objects.get_mut(&group).unwrap().members.push(id),
            None => self.top.push(id),
        }
    }
    pub(super) fn take(&mut self, id: u32, from: Option<u32>) {
        let members = match from {
            Some(set) => self.objects.get_mut(&set).map(|set| &mut set.members),
            None => Some(&mut self.top),
        };
        if let Some(members) = members {
            members.retain(|member| *member != id);
        }
    }
    /// The number of the team whose group in the mission holds an object.
    fn team_of(&self, id: u32) -> Option<i32> {
        for group in self.groups(id) {
            if self.objects[&group]
                .name
                .eq_ignore_ascii_case("MissionGroup")
            {
                return Some(-1);
            }
            if self.is_a(group, "TeamGroup") {
                let place = self.all(&["TeamGroup"]).position(|team| team == group);
                return place.map(|place| place as i32);
            }
        }
        None
    }
}
pub(super) fn is_true(text: &str) -> bool {
    text.eq_ignore_ascii_case("true") || to_float(text) != 0.
}

impl Objects for World {
    fn find(&self, text: &str) -> Option<u32> {
        let client = || self.server.client(text).map(|client| client.id);
        self.object(text)
            .or_else(client)
            .or_else(|| self.find_data(text))
    }
    fn namespace(&self, id: u32) -> Rc<str> {
        self.get(id)
            .map_or("".into(), |object| object.class.clone())
    }
    fn field(vm: &mut Vm<Self>, id: u32, name: &str, index: &str) -> Rc<str> {
        let field = format!("{name}{index}");
        match vm.host.server.client_by_id(id) {
            Some(client) => client.fields.get(&field).cloned().unwrap_or("".into()),
            None => vm.host.text(id, &field).into(),
        }
    }
    fn set_field(vm: &mut Vm<Self>, id: u32, name: &str, index: &str, value: &str) {
        let world = &mut vm.host;
        let fields = match world.server.client_mut(id) {
            Some(client) => Some(&mut client.fields),
            None => world.get_mut(id).map(|object| &mut object.fields),
        };
        if let Some(fields) = fields {
            fields.insert(format!("{name}{index}").to_ascii_lowercase(), value.into());
        }
    }
    fn create(vm: &mut Vm<Self>, request: &Creation) -> Option<u32> {
        let world = &mut vm.host;
        // Scripts see the usual spelling, however they wrote it.
        let known = BASES.iter().chain(&GROUPS);
        let mut known = known.filter(|class| request.class.eq_ignore_ascii_case(class));
        let object = Object {
            class: known.next().copied().unwrap_or(request.class).into(),
            name: request.name.into(),
            group: None,
            members: Vec::new(),
            fields: Fields::new(),
            base: is_one_of(request.class, &BASES).then(|| {
                Box::new(Base {
                    team: -1,
                    ..Base::default()
                })
            }),
        };
        if request.datablock {
            let id = FIRST_DATA + world.data.len() as u32;
            let mut object = object;
            if object.class.eq_ignore_ascii_case("ItemData") {
                // Scripts ask for it, and most data blocks don't say it.
                let field = "showinventory".into();
                object.fields.insert(field, "True".into());
            }
            world.data.push(object);
            let name = request.name.to_ascii_lowercase();
            world.data_names.insert(name, id);
            return Some(id);
        }
        world.last = world.last.max(FIRST_OBJECT - 1) + 1;
        let id = world.last;
        world.objects.insert(id, object);
        // The arguments are kinds of networks, each with a port.
        if request.class.eq_ignore_ascii_case("FearCSDelegate") {
            let mut pairs = request.args.windows(2);
            if let Some(pair) = pairs.find(|pair| pair[0].eq_ignore_ascii_case("IP")) {
                let port = pair[1].clone();
                super::net::host::open(vm, &port);
            }
        }
        Some(id)
    }
    fn add(vm: &mut Vm<Self>, id: u32, group: Option<u32>) -> bool {
        if id >= FIRST_DATA {
            return true;
        }
        if vm.host.is_a(id, "SimVolume") {
            let file = vm.host.text(id, "fileName").to_owned();
            if let Err(e) = vm.files.mount_volume(&file) {
                vm.print(Level::Warning, format!("{file}: {e}"));
            }
        }
        let has_base = vm.host.base(id).is_some();
        if has_base && !read_base(vm, id) {
            vm.host.objects.remove(&id);
            return false;
        }
        if has_base {
            callback(vm, id, "onAdd", &[]);
        }
        // Its script may already have deleted it.
        if vm.host.get(id).is_none() {
            return false;
        }
        let group = group.or(vm.host.instant);
        vm.host.put(id, group);
        vm.host.is_changed = true;
        if has_base {
            super::base::join_group(vm, id);
        }
        true
    }
}
/// Take over what the mission says. False if the data block doesn't exist.
fn read_base(vm: &mut Vm<World>, id: u32) -> bool {
    let world = &mut vm.host;
    let name = world.text(id, "dataBlock").to_owned();
    let data = world.find_data(&name);
    if data.is_none() && !name.is_empty() {
        vm.print(Level::Warning, format!("Unknown data block {name}."));
        return false;
    }
    let map_name = world.text(id, "name").into();
    let most = data.map_or(0., |data| world.number(data, "maxEnergy"));
    let [position, rotation] = ["position", "rotation"].map(|field| world.floats(id, field));
    let base = world.base_mut(id).unwrap();
    base.data = data;
    base.map_name = map_name;
    base.energy = most;
    base.position = position;
    base.rotation = rotation;
    true
}
pub(super) fn team_of(vm: &Vm<World>, id: u32) -> Option<i32> {
    vm.host.team_of(id)
}
impl World {
    /// Something that comes out of a weapon. No script sees it begin or end.
    pub(super) fn put_shot(&mut self, class: &str, data: u32, shot: shots::Shot) -> u32 {
        let base = Base {
            team: -1,
            data: Some(data),
            shot: Some(shot.into()),
            ..Base::default()
        };
        let group = self.object("MissionCleanup");
        self.put_object(class, "", Some(base), group)
    }
    /// A control of a screen, last in the one around it.
    pub(super) fn put_control(&mut self, class: &str, name: &str, group: Option<u32>) -> u32 {
        self.put_object(class, name, None, group)
    }
    /// An object that no script sees begin.
    pub(super) fn put_object(
        &mut self,
        class: &str,
        name: &str,
        base: Option<Base>,
        group: Option<u32>,
    ) -> u32 {
        self.last = self.last.max(FIRST_OBJECT - 1) + 1;
        self.objects
            .insert(self.last, Object::new(class, name, base));
        self.put(self.last, group);
        self.last
    }
    /// A data block from another server, new or in place of the old one.
    pub(super) fn put_data(&mut self, class: &str, name: &str, fields: Fields) {
        let object = Object {
            fields,
            ..Object::new(class, name, None)
        };
        if let Some(id) = self.find_data(name) {
            self.data[(id - FIRST_DATA) as usize] = object;
            return;
        }
        let id = FIRST_DATA + self.data.len() as u32;
        self.data.push(object);
        self.data_names.insert(name.to_ascii_lowercase(), id);
    }
    /// A shot is over. Players elsewhere still have to hear how.
    pub(super) fn end_shot(&mut self, id: u32, shot: shots::Shot) {
        if let Some(base) = self.base_mut(id) {
            base.shot = Some(shot.into());
            self.take(id, self.group(id));
            let object = self.objects.remove(&id).unwrap();
            self.leave_remains(id, object);
        }
    }
    /// A beam of a laser that only players elsewhere need as an object.
    pub(super) fn put_flash(&mut self, data: u32, by: u32, ends: [Vector; 2], hits: bool) {
        let base = Base {
            team: -1,
            data: Some(data),
            position: ends[1],
            shot: Some(shots::flash(by, ends, self.server.time).into()),
            is_active: hits,
            ..Base::default()
        };
        self.last = self.last.max(FIRST_OBJECT - 1) + 1;
        let object = Object::new("LaserProjectile", "", Some(base));
        self.leave_remains(self.last, object);
    }
    fn leave_remains(&mut self, id: u32, object: Object) {
        if self.net.host.is_some() {
            self.remains.insert(id, (self.server.time, object));
        }
    }
    /// Forget what was gone long enough. The time starts again with a mission.
    pub(super) fn clear_remains(&mut self, seconds: f64) {
        let now = self.server.time;
        let is_new = |time: f64| (0. ..seconds).contains(&(now - time));
        self.remains.retain(|_, (time, _)| is_new(*time));
    }
    /// Everything that players elsewhere may hear of, with its class.
    pub(super) fn told(&self) -> impl Iterator<Item = (u32, &Rc<str>)> + '_ {
        let there = self.objects.iter().map(|(id, object)| (*id, &object.class));
        let gone = self.remains.iter();
        there.chain(gone.map(|(id, (_, object))| (*id, &object.class)))
    }
    /// The same for one object, and whether it is already gone.
    pub(super) fn told_base(&self, id: u32) -> Option<(&Base, bool)> {
        let gone = || self.remains.get(&id)?.1.base.as_deref();
        let there = self.base(id).map(|base| (base, false));
        there.or_else(|| gone().map(|base| (base, true)))
    }
    pub(super) fn remove_shot(&mut self, id: u32) {
        if self.objects.contains_key(&id) {
            self.take(id, self.group(id));
            self.objects.remove(&id);
        }
    }
}
/// A server starts in the program of a player.
pub(super) fn begin_server(world: &mut World) {
    world.before_server = Some(world.last);
}
/// It ends with all that it had. No script sees that.
pub(super) fn end_server(vm: &mut Vm<World>) {
    let world = &mut vm.host;
    super::net::host::close(world);
    world.remains.clear();
    if let Some(mut mirror) = world.mirror.take() {
        mirror.leave(world);
    }
    let Some(before) = world.before_server.take() else {
        return;
    };
    let is_there = |id: &u32| *id <= before || world.screens.controls.contains_key(id);
    let gone = world.objects.keys().filter(|id| !is_there(id));
    let gone: std::collections::BTreeSet<_> = gone.copied().collect();
    let volumes = world.objects.iter().filter(|(id, _)| gone.contains(id));
    let volumes = volumes.filter(|(_, object)| object.class.eq_ignore_ascii_case("SimVolume"));
    let volumes = volumes.filter_map(|(_, object)| object.fields.get("filename").cloned());
    let volumes: Vec<_> = volumes.collect();
    world.objects.retain(|id, _| !gone.contains(id));
    for object in world.objects.values_mut() {
        object.members.retain(|member| !gone.contains(member));
    }
    world.top.retain(|id| !gone.contains(id));
    world.instant.take_if(|id| gone.contains(id));
    world.data.clear();
    world.data_names.clear();
    world.server = server::Server::default();
    world.bots.clear();
    world.space = space::Space::default();
    world.effects = Default::default();
    (world.is_mirror, world.mirror) = (false, None);

    world.screens.map = Default::default();
    world.sounds.end_match();
    world.solids = None;
    for file in volumes {
        unmount(vm, &file);
    }
}
/// A volume has lost one of its objects. The program and a server can each
/// have one for the same file.
fn unmount(vm: &mut Vm<World>, file: &str) {
    let mut others = vm.host.all(&["SimVolume"]);
    if !others.any(|id| vm.host.text(id, "fileName").eq_ignore_ascii_case(file)) {
        vm.files.unmount_volume(file);
    }
}
/// Delete an object and everything in it.
pub(super) fn delete(vm: &mut Vm<World>, id: u32) {
    if vm.host.is_group(id) {
        while let Some(member) = vm.host.members(Some(id)).last().copied() {
            vm.host.take(member, Some(id));
            delete(vm, member);
        }
    }
    if vm.host.base(id).is_some() {
        callback(vm, id, "onRemove", &[]);
    }
    let world = &mut vm.host;
    let Some(object) = world.objects.get(&id) else {
        return;
    };
    let volume = object.class.eq_ignore_ascii_case("SimVolume");
    let volume = volume.then(|| world.text(id, "fileName").to_owned());
    world.take(id, world.group(id));
    for object in world.objects.values_mut() {
        object.members.retain(|member| *member != id);
    }
    let gone = world.objects.remove(&id);
    // Only what blew up leaves something to see.
    let is_blown = |object: &Object| {
        let base = object.base.as_ref();
        base.is_some_and(|base| base.state == State::Destroyed)
            && is_one_of(&object.class, &["Mine", "Flier"])
    };
    if let Some(object) = gone.filter(is_blown) {
        world.leave_remains(id, object);
    }
    world.server.forget(id);
    world.screens.forget(id);
    bots::forget(world, id);
    world.is_changed = true;
    if world.instant == Some(id) {
        world.instant = None;
    }
    if let Some(file) = volume {
        unmount(vm, &file);
    }
}

/// Where the function for a call of this object is: with the name on the map,
/// the data block, the class name in it, or the class of the engine. The last
/// chance is a function without any of them.
fn function(vm: &Vm<World>, id: u32, name: &str) -> Option<Rc<str>> {
    let world = &vm.host;
    let base = world.base(id)?;
    let data = base.data.map(|data| world.name(data));
    let class_name = base.data.map(|data| world.text(data, "className").into());
    let places = [
        Some(base.map_name.clone()),
        data,
        class_name,
        Some(world.class(id)),
    ];
    let mut places = places.into_iter().flatten().filter(|name| !name.is_empty());
    let found = places.find(|place| vm.has_in(place, name));
    found.or_else(|| vm.has_in("", name).then(|| "".into()))
}
/// Run what the scripts have for an object. None if there is nothing.
pub(super) fn callback(
    vm: &mut Vm<World>,
    id: u32,
    name: &str,
    args: &[Rc<str>],
) -> Option<Rc<str>> {
    if vm.host.is_mirror {
        return None;
    }
    let place = function(vm, id, name)?;
    let mut all: Vec<Rc<str>> = vec![id.to_string().into()];
    all.extend_from_slice(args);
    Some(vm.call_in(&place, name, &all))
}

/// Buildings and everything with a shape, each with its file.
pub(super) fn things(vm: &Vm<World>) -> Vec<(u32, String)> {
    let world = &vm.host;
    let buildings = world.all(&["InteriorShape"]);
    let buildings = buildings.map(|id| (id, world.text(id, "fileName").to_ascii_lowercase()));
    let shapes = world.all(&SHAPES).filter_map(|id| {
        let file = world.text(world.data(id)?, "shapeFile");
        (!file.is_empty()).then(|| (id, format!("{}.dts", file.to_ascii_lowercase())))
    });
    buildings.chain(shapes).collect()
}
/// The files of a building. If a mission doesn't come with its own light for it,
/// as `base2.0.dis`, the usual one is `base2.dis`.
pub(super) fn building(files: &Vfs, file: &str) -> io::Result<Index> {
    let usual = || {
        let (name, number) = file.strip_suffix(".dis")?.rsplit_once('.')?;
        let is_number = number.bytes().all(|letter| letter.is_ascii_digit());
        is_number.then(|| format!("{name}.dis"))
    };
    let usual = Some(file)
        .filter(|file| !files.is_file(file))
        .and_then(|_| usual());
    interior::first::index(&files.read(usual.as_deref().unwrap_or(file))?)
}
/// The ground of the mission and its south west corner.
pub(super) fn ground(vm: &Vm<World>) -> io::Result<(Vector, Ground)> {
    let world = &vm.host;
    let land = world.all(&["SimTerrain"]).next();
    let land = land.ok_or_else(|| invalid("the mission has no ground"))?;
    let list = world.text(land, "tedFileName");
    let block = list.to_ascii_lowercase().replace(".dtf", "#0.dtb");
    let ground = ground::read(&vm.files.read(list)?, &vm.files.read(&block)?)?;
    Ok((world.floats(land, "position"), ground))
}

/// The missions that are there.
pub fn missions(game: &Path, user: &Path) -> io::Result<Vec<String>> {
    let mut files = Vfs::open(game, user)?;
    let first = files.find_first("*.mis");
    let all = std::iter::successors(first, |_| files.find_next());
    let stem = |path: String| {
        let name = path.rsplit('/').next().unwrap_or_default();
        name.rsplit_once('.').map(|(stem, _)| stem.to_owned())
    };
    Ok(all.filter_map(stem).collect())
}
