//! Objects of a mission, as far as it takes to look at one. The scripts with
//! the data blocks and the mission itself run in the script machine.
use super::ground::{self, Ground};
use crate::{
    invalid,
    matrix::{self, Transform, Vector},
    vfs::Vfs,
    vm::{number::to_float, Creation, Level, Objects, Vm},
};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::Path,
    rc::Rc,
};

/// The volumes that `console.cs` opens and a mission needs.
const VOLUMES: [&str; 2] = ["scripts.vol", "entities.vol"];
/// The scripts with data blocks, in the order of `server.cs`. That file does
/// much more, which has to wait for the rules of the game.
const SCRIPTS: [&str; 20] = [
    "Marker",
    "Trigger",
    "NSound",
    "BaseExpData",
    "BaseDebrisData",
    "BaseProjData",
    "ArmorData",
    "Mission",
    "Item",
    "Player",
    "Vehicle",
    "Turret",
    "Beacon",
    "StaticShape",
    "Station",
    "Moveable",
    "Sensor",
    "Mine",
    "AI",
    "InteriorLight",
];

/// What has a shape in its data block.
const SHAPES: [&str; 5] = ["StaticShape", "Turret", "Sensor", "Item", "Moveable"];

/// Where an object keeps how much energy comes back in a second.
pub(super) const RECHARGE: &str = "rechargerate";

#[derive(Default)]
pub struct World {
    objects: BTreeMap<u32, Object>,
    names: HashMap<String, u32>,
    last: u32,
}
struct Object {
    class: Rc<str>,
    group: Option<u32>,
    fields: BTreeMap<String, Rc<str>>,
}
impl World {
    /// All objects of these classes, in the order of the mission.
    pub fn all<'a>(&'a self, classes: &'a [&str]) -> impl Iterator<Item = u32> + 'a {
        let known = |object: &Object| classes.iter().any(|c| object.class.eq_ignore_ascii_case(c));
        let found = self.objects.iter().filter(move |(_, object)| known(object));
        found.map(|(id, _)| *id)
    }
    pub fn text(&self, id: u32, field: &str) -> &str {
        let object = self.objects.get(&id);
        object
            .and_then(|object| object.fields.get(&field.to_ascii_lowercase()))
            .map_or("", |text| text)
    }
    pub fn floats<const N: usize>(&self, id: u32, field: &str) -> [f32; N] {
        crate::matrix::numbers(self.text(id, field))
    }
    pub fn number(&self, id: u32, field: &str) -> f32 {
        self.floats::<1>(id, field)[0]
    }
    pub fn place(&self, id: u32) -> Transform {
        Transform {
            position: self.floats(id, "position"),
            rotation: matrix::from_euler(self.floats(id, "rotation")),
        }
    }
    /// Players pick it up instead of running into it.
    pub fn is_item(&self, id: u32) -> bool {
        self.objects[&id].class.eq_ignore_ascii_case("Item")
    }
    /// The data block of an object.
    pub fn data(&self, id: u32) -> Option<u32> {
        self.find(self.text(id, "dataBlock"))
    }
    /// A field that is true or false.
    pub fn flag(&self, id: u32, field: &str) -> bool {
        let text = self.text(id, field);
        text.eq_ignore_ascii_case("true") || to_float(text) != 0.
    }
}
impl Objects for World {
    fn find(&self, text: &str) -> Option<u32> {
        let named = self.names.get(&text.to_ascii_lowercase()).copied();
        let numbered = || text.parse().ok().filter(|id| self.objects.contains_key(id));
        named.or_else(numbered)
    }
    fn namespace(&self, id: u32) -> Rc<str> {
        self.objects[&id].class.clone()
    }
    fn field(vm: &mut Vm<Self>, id: u32, name: &str, index: &str) -> Rc<str> {
        vm.host.text(id, &format!("{name}{index}")).into()
    }
    fn set_field(vm: &mut Vm<Self>, id: u32, name: &str, index: &str, value: &str) {
        if let Some(object) = vm.host.objects.get_mut(&id) {
            object.fields.insert(format!("{name}{index}"), value.into());
        }
    }
    fn create(vm: &mut Vm<Self>, request: &Creation) -> Option<u32> {
        let world = &mut vm.host;
        world.last += 1;
        let object = Object {
            class: request.class.into(),
            group: None,
            fields: BTreeMap::new(),
        };
        world.objects.insert(world.last, object);
        // Only data blocks are looked up by name so far.
        if request.datablock {
            let name = request.name.to_ascii_lowercase();
            world.names.insert(name, world.last);
        }
        Some(world.last)
    }
    fn add(vm: &mut Vm<Self>, id: u32, group: Option<u32>) -> bool {
        if let Some(object) = vm.host.objects.get_mut(&id) {
            object.group = group;
        }
        true
    }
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
/// Run the scripts that a mission needs and then the mission.
pub fn load(game: &Path, user: &Path, mission: &str) -> io::Result<Vm<World>> {
    let mut vm = Vm::new(World::default(), Vfs::open(game, user)?);
    vm.register("GameBase", "setRechargeRate", 2, 2, |vm, args| {
        if let Some(id) = vm.host.find(&args[0]) {
            World::set_field(vm, id, RECHARGE, "", &args[1]);
        }
        ().into()
    });
    for volume in VOLUMES {
        vm.files.mount_volume(volume)?;
    }
    for script in SCRIPTS {
        vm.exec(script, false);
    }
    if !vm.exec(&format!("{mission}.mis"), false) {
        return Err(invalid(&format!("no mission {mission}")));
    }
    for id in vm.host.all(&["SimVolume"]).collect::<Vec<_>>() {
        let name = vm.host.text(id, "fileName").to_owned();
        if let Err(e) = vm.files.mount_volume(&name) {
            vm.print(Level::Warning, format!("{name}: {e}"));
        }
    }
    Ok(vm)
}
