//! The players that are connected to a server, and their teams.
use super::{
    command,
    functions::{id_text, text_of, truth, FAILED},
    inventory, local, observer,
    player::Move,
    space,
    world::{self, Fields, World, MANAGER},
};
use crate::vm::{number::to_int, Creation, Native, Objects, Value, Vm};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

pub(super) const FIRST: u32 = 2049;

/// What a player chooses before joining.
#[derive(Clone, Default)]
pub struct Person {
    pub name: Rc<str>,
    pub is_female: bool,
    pub voice: Rc<str>,
}
#[derive(Default)]
pub struct Client {
    pub(super) id: u32,
    pub(super) person: Person,
    address: Rc<str>,
    pub(super) team: i32,
    pub(super) skin: Rc<str>,
    /// The body of the player.
    pub(super) owned: Option<u32>,
    /// What the keys of the player move.
    pub(super) control: Option<u32>,
    pub(super) camera: Option<u32>,
    /// How the camera moves.
    pub(super) view: observer::View,
    has_data: bool,
    pub(super) screen: i32,
    /// What a station offers, and what its list marks as affordable.
    pub(super) shopping: BTreeSet<u32>,
    pub(super) buying: BTreeSet<u32>,
    pub(super) score: (Rc<str>, i32),
    /// The player sees the scores.
    pub(super) shows_scores: bool,
    pub(super) fields: Fields,
    /// Calls from the server that wait for the player's program.
    pub calls: Vec<Vec<Rc<str>>>,
    /// Lines of text for the player, each with its kind and its sender.
    pub messages: Vec<(i32, u32, Rc<str>)>,
    /// What the commander wants, and how many orders there were.
    pub(super) order: Option<command::Order>,
    pub(super) commands: u32,
    /// Another client whose orders count more.
    pub(super) leader: Option<u32>,
    /// The server is ready to show its objects.
    wants_objects: bool,
    /// The computer plays, so there is no program to tell anything.
    pub(super) is_bot: bool,
}

type Row = (&'static str, usize, usize, Native<World>);

/// Those that scripts go through. The original keeps bots out of this list.
fn people(world: &World) -> impl Iterator<Item = &Client> {
    world.server.clients.iter().filter(|client| !client.is_bot)
}

pub(super) const TABLE: &[Row] = &[
    ("getNumClients", 0, 0, |vm, _| {
        people(&vm.host).count().into()
    }),
    ("getClientByIndex", 1, 1, |vm, a| {
        let place = to_int(&a[0]) as usize;
        let client = people(&vm.host).nth(place);
        client.map_or("0".into(), |client| client.id.into())
    }),
    ("getNumTeams", 0, 0, |vm, _| {
        vm.host.all(&["TeamGroup"]).count().into()
    }),
    ("getTeamName", 1, 1, |vm, a| {
        team_name(vm, to_int(&a[0]) as i32).into()
    }),
    ("getNumItems", 0, 0, |vm, _| {
        vm.host.all_data("ItemData").count().into()
    }),
    ("getItemData", 1, 1, |vm, a| {
        let place = usize::try_from(to_int(&a[0]) as i32).ok();
        let item = place.and_then(|place| vm.host.all_data("ItemData").nth(place));
        item.map_or("".into(), |item| vm.host.name(item)).into()
    }),
    // By what players call it.
    ("getItemType", 1, 1, |vm, a| {
        let is = |id: &u32| vm.host.text(*id, "description").eq_ignore_ascii_case(&a[0]);
        let place = vm.host.all_data("ItemData").position(|id| is(&id));
        place.map_or(FAILED.into(), |place| place.into())
    }),
    ("spawnPlayer", 3, 3, |vm, a| {
        spawn(vm, a).map_or(FAILED.into(), Value::from)
    }),
    ("startGhosting", 1, 1, |vm, a| {
        with(vm, &a[0], |client| client.wants_objects = true)
    }),
    ("remoteEval", 2, usize::MAX, |vm, a| ask(vm, a)),
    // The player list, which a server only passes on.
    ("setClientScoreHeading", 1, 1, |vm, a| {
        vm.host.server.headings[0] = a[0].clone();
        "True".into()
    }),
    ("setTeamScoreHeading", 1, 1, |vm, a| {
        vm.host.server.headings[1] = a[0].clone();
        "True".into()
    }),
];
pub(super) const CLIENT: &[Row] = &[
    ("setMenuScoreVis", 2, 2, |vm, a| {
        let is_shown = truth(&a[1]);
        with(vm, &a[0], |client| client.shows_scores = is_shown)
    }),
    ("getFirst", 0, 0, |vm, _| {
        let first = people(&vm.host).next();
        first.map_or(FAILED.into(), |client| client.id.into())
    }),
    ("getNext", 1, 1, |vm, a| {
        let id = to_int(&a[0]);
        let mut clients = people(&vm.host);
        clients.find(|client| client.id == id);
        clients
            .next()
            .map_or(FAILED.into(), |client| client.id.into())
    }),
    ("getName", 1, 1, |vm, a| {
        text(vm, &a[0], |client| client.person.name.clone())
    }),
    ("getGender", 1, 1, |vm, a| {
        text(vm, &a[0], |client| {
            if client.person.is_female {
                "Female"
            } else {
                "Male"
            }
            .into()
        })
    }),
    ("getVoiceBase", 1, 1, |vm, a| {
        text(vm, &a[0], |client| client.person.voice.clone())
    }),
    ("getSkinBase", 1, 1, |vm, a| {
        text(vm, &a[0], |client| client.skin.clone())
    }),
    ("setSkin", 2, 2, |vm, a| {
        with(vm, &a[0], |client| client.skin = a[1].clone())
    }),
    ("getTransportAddress", 1, 1, |vm, a| {
        text(vm, &a[0], |client| client.address.clone())
    }),
    ("getTeam", 1, 1, |vm, a| {
        let client = vm.host.server.client(&a[0]);
        client.map_or(-1, |client| client.team).into()
    }),
    ("getOwnedObject", 1, 1, |vm, a| {
        object(vm, &a[0], |client| client.owned)
    }),
    ("getControlObject", 1, 1, |vm, a| {
        object(vm, &a[0], |client| client.control)
    }),
    ("getObserverCamera", 1, 1, |vm, a| {
        object(vm, &a[0], |client| client.camera)
    }),
    ("setOwnedObject", 2, 2, |vm, a| {
        let Some(client) = vm.host.server.client(&a[0]).map(|client| client.id) else {
            return "false".into();
        };
        let new = vm
            .host
            .object(&a[1])
            .filter(|id| vm.host.base(*id).is_some());
        let client = vm.host.server.client_mut(client).unwrap();
        let (id, old) = (client.id, std::mem::replace(&mut client.owned, new));
        if let Some(base) = old.and_then(|old| vm.host.base_mut(old)) {
            base.owner = 0;
        }
        if let Some(base) = new.and_then(|new| vm.host.base_mut(new)) {
            base.owner = id;
        }
        "true".into()
    }),
    ("setControlObject", 2, 2, |vm, a| {
        let Some(client) = vm.host.server.client(&a[0]).map(|client| client.id) else {
            return "false".into();
        };
        let new = vm
            .host
            .object(&a[1])
            .filter(|id| vm.host.base(*id).is_some());
        let client = vm.host.server.client_mut(client).unwrap();
        let (id, old) = (client.id, std::mem::replace(&mut client.control, new));
        if let Some(base) = old.and_then(|old| vm.host.base_mut(old)) {
            base.control = 0;
        }
        // Only one player can steer something.
        let before = new.and_then(|new| vm.host.base_mut(new));
        let before = before.map(|base| std::mem::replace(&mut base.control, id));
        let before = before.filter(|before| *before != id);
        if let Some(other) = before.and_then(|before| vm.host.server.client_mut(before)) {
            other.control = None;
        }
        "true".into()
    }),
    ("setDataFinished", 1, 1, |vm, a| {
        with(vm, &a[0], |client| client.has_data = true)
    }),
    ("getGuiMode", 1, 1, |vm, a| {
        let client = vm.host.server.client(&a[0]);
        client.map_or(-1, |client| client.screen).into()
    }),
    ("setGuiMode", 2, 2, |vm, a| {
        let has_data = vm.host.server.client(&a[0]).is_some_and(|c| c.has_data);
        if !has_data {
            return "False".into();
        }
        let screen = to_int(&a[1]) as i32;
        with(vm, &a[0], |client| {
            if (0..7).contains(&screen) {
                client.screen = screen;
            }
        })
    }),
    ("setScore", 3, 3, |vm, a| {
        let order = to_int(&a[2]) as i32;
        with(vm, &a[0], |client| client.score = (a[1].clone(), order))
    }),
    ("sendMessage", 3, 4, |vm, a| {
        let kind = to_int(&a[1]) as i32;
        let sender = a.get(3).map_or(0, |sender| to_int(sender));
        with(vm, &a[0], |client| {
            if !client.is_bot {
                client.messages.push((kind, sender, a[2].clone()));
            }
        })
    }),
    // Shopping at a station. Without an item, it is about all of them.
    ("setItemShopping", 1, usize::MAX, |vm, a| {
        shop(vm, a, |client| &mut client.shopping, true)
    }),
    ("clearItemShopping", 1, usize::MAX, |vm, a| {
        shop(vm, a, |client| &mut client.shopping, false)
    }),
    ("isItemShoppingOn", 2, 2, |vm, a| {
        let item = inventory::item(vm, &a[1]);
        let client = vm.host.server.client(&a[0]);
        let is_on = client.zip(item);
        text_of(is_on.is_some_and(|(client, item)| client.shopping.contains(&item)))
    }),
    ("setItemBuying", 1, usize::MAX, |vm, a| {
        shop(vm, a, |client| &mut client.buying, true)
    }),
    ("clearItemBuying", 1, usize::MAX, |vm, a| {
        shop(vm, a, |client| &mut client.buying, false)
    }),
];
pub(super) const TEAM: &[Row] = &[
    // Without a line, all of them go.
    ("setObjective", 1, 3, |vm, a| {
        let lines = &mut vm.host.server.objectives;
        let team = to_int(&a[0]) as i32;
        match &a[1..] {
            [line, text] => {
                let lines = lines.entry(team).or_default();
                lines.insert(to_int(line) as i32, text.clone());
            }
            _ => {
                lines.remove(&team);
            }
        }
        "True".into()
    }),
    ("setScore", 3, 3, |vm, a| {
        let score = (a[1].clone(), to_int(&a[2]) as i32);
        let team = to_int(&a[0]) as i32;
        vm.host.server.scores.insert(team, score);
        "True".into()
    }),
];
/// How a player is painted.
pub(super) fn skin(world: &World, client: u32) -> Rc<str> {
    let client = world.server.client_by_id(client);
    client.map_or("base".into(), |client| client.skin.clone())
}
pub(super) fn team_name(vm: &Vm<World>, team: i32) -> Rc<str> {
    match team {
        -1 => "unnamed".into(),
        _ => vm.global(&format!("Server::teamName{team}")),
    }
}
pub(super) type Objectives = BTreeMap<i32, BTreeMap<i32, Rc<str>>>;

/// Something about a client, or an empty text without one.
fn text(vm: &Vm<World>, client: &str, what: impl FnOnce(&Client) -> Rc<str>) -> Value {
    vm.host.server.client(client).map_or("".into(), what).into()
}
fn object(vm: &Vm<World>, client: &str, what: impl FnOnce(&Client) -> Option<u32>) -> Value {
    let object = vm.host.server.client(client).and_then(what);
    object.map_or(FAILED.into(), Value::from)
}
fn with(vm: &mut Vm<World>, client: &str, change: impl FnOnce(&mut Client)) -> Value {
    let client = vm.host.server.client_mut(to_int(client));
    let is_known = client.is_some();
    if let Some(client) = client {
        change(client);
    }
    text_of(is_known)
}
fn shop(
    vm: &mut Vm<World>,
    args: &[Rc<str>],
    list: fn(&mut Client) -> &mut BTreeSet<u32>,
    is_on: bool,
) -> Value {
    let items: Vec<_> = if args.len() == 1 {
        vm.host.all_data("ItemData").collect()
    } else {
        let named = args[1..].iter();
        named.filter_map(|name| inventory::item(vm, name)).collect()
    };
    with(vm, &args[0], |client| {
        let list = list(client);
        for item in items {
            if is_on {
                list.insert(item);
            } else {
                list.remove(&item);
            }
        }
    })
}
pub(super) fn set_team(vm: &mut Vm<World>, id: u32, team: i32) {
    if team < -1 || team >= vm.host.all(&["TeamGroup"]).count() as i32 {
        return;
    }
    let Some(client) = vm.host.server.client_mut(id) else {
        return;
    };
    if std::mem::replace(&mut client.team, team) == team {
        return;
    }
    let owned = client.owned;
    command::forget(&mut vm.host, id);
    if let Some(owned) = owned {
        super::base::set_team(vm, owned, team);
    }
}

/// A body with a data block, a place and angles.
pub(super) fn spawn(vm: &mut Vm<World>, args: &[Rc<str>]) -> Option<u32> {
    let request = Creation {
        class: "Player",
        name: "",
        parent: None,
        args: &[],
        datablock: false,
    };
    let id = World::create(vm, &request)?;
    for (field, value) in ["datablock", "position", "rotation"].iter().zip(args) {
        World::set_field(vm, id, field, "", value);
    }
    let group = vm.host.object("MissionCleanup");
    World::add(vm, id, group).then_some(id)
}
/// Someone on another server.
pub(super) fn known(world: &mut World, id: u32) -> &mut Client {
    let clients = &mut world.server.clients;
    let place = clients.iter().position(|client| client.id == id);
    let place = place.unwrap_or_else(|| {
        let client = Client {
            id,
            team: -1,
            skin: "base".into(),
            ..Client::default()
        };
        clients.push(client);
        clients.len() - 1
    });
    &mut clients[place]
}
fn free_id(world: &World) -> u32 {
    let is_free = |id: &u32| world.server.client_by_id(*id).is_none();
    (FIRST..).find(is_free).unwrap()
}
/// A bot is a client too, but the scripts aren't told that it joins.
pub(super) fn add_bot(world: &mut World, person: Person, body: u32) -> u32 {
    let id = free_id(world);
    let client = Client {
        id,
        person,
        team: -1,
        skin: "base".into(),
        owned: Some(body),
        control: Some(body),
        is_bot: true,
        ..Client::default()
    };
    world.server.clients.insert(0, client);
    let base = world.base_mut(body).unwrap();
    (base.owner, base.control) = (id, id);
    id
}
/// Run a function in the program of a player.
pub(super) fn ask(vm: &mut Vm<World>, args: &[Rc<str>]) -> Value {
    with(vm, &args[0], |client| {
        if !client.is_bot {
            client.calls.push(args[1..].to_vec());
        }
    })
}
/// A player joins from this computer and gets everything at once. Returns the
/// number of the client.
pub fn join(vm: &mut Vm<World>, person: Person) -> u32 {
    let id = arrive(vm, person, local::HERE);
    remote(vm, id, "DataFinished", &[]);
    show_objects(vm);
    id
}
pub(super) fn arrive(vm: &mut Vm<World>, person: Person, address: &str) -> u32 {
    let id = free_id(&vm.host);
    let request = Creation {
        class: "ObserverCamera",
        name: "",
        parent: None,
        args: &[],
        datablock: false,
    };
    let camera = World::create(vm, &request);
    let camera = camera.filter(|camera| World::add(vm, *camera, None));
    let client = Client {
        id,
        person,
        address: address.into(),
        team: -1,
        skin: "base".into(),
        camera,
        ..Client::default()
    };
    // The newest one is the first in the list.
    vm.host.server.clients.insert(0, client);
    vm.call_in("Server", "onClientConnect", &[id_text(id)]);
    id
}
pub fn leave(vm: &mut Vm<World>, id: u32) {
    if vm.host.server.client_by_id(id).is_none() {
        return;
    }
    vm.call_in("Server", "onClientDisconnect", &[id_text(id)]);
    command::forget(&mut vm.host, id);
    let clients = &mut vm.host.server.clients;
    let place = clients.iter().position(|client| client.id == id);
    let client = place.map(|place| clients.remove(place));
    if let Some(camera) = client.and_then(|client| client.camera) {
        world::delete(vm, camera);
    }
}
/// Run a function of the server that players may call.
pub fn remote(vm: &mut Vm<World>, client: u32, name: &str, args: &[Rc<str>]) -> Rc<str> {
    debug_assert!(client != MANAGER);
    let mut all = vec![id_text(client)];
    all.extend_from_slice(args);
    vm.call(&format!("remote{name}"), &all)
}
/// The fire button of someone who only watches, pressed or let go.
pub fn watcher_fires(vm: &mut Vm<World>, client: u32, is_down: bool) {
    let name = if is_down { "triggerDown" } else { "triggerUp" };
    vm.call_in("Observer", name, &[id_text(client)]);
}
/// What the keys of a player want until the next call.
pub fn steer(vm: &mut Vm<World>, client: u32, wish: Move) {
    let controlled = vm.host.server.client_by_id(client).and_then(|c| c.control);
    let base = controlled.and_then(|id| vm.host.base_mut(id));
    if let Some(base) = base {
        (base.wish, base.waits) = (wish, false);
    }
}
/// A player steers a camera instead of a body.
pub(super) fn watches(world: &World, client: u32) -> bool {
    let steered = world.server.client_by_id(client).and_then(|c| c.control);
    steered.is_some_and(|id| world.is_a(id, "ObserverCamera"))
}
/// Do at once what the player wants in this tick, and have time for another
/// move.
pub(super) fn hurry(vm: &mut Vm<World>, client: u32) {
    let steered = vm.host.server.client_by_id(client).and_then(|c| c.control);
    let body = steered.filter(|id| vm.host.is_a(*id, "Player"));
    if let Some(id) = body.filter(|id| !vm.host.base(*id).unwrap().gear.is_dead()) {
        let wish = vm.host.base(id).unwrap().wish;
        space::guess(vm, id, &wish);
    }
}
/// The moves of a player elsewhere didn't come in time. What they steer waits
/// for them.
pub(super) fn hold(world: &mut World, client: u32, waits: bool) {
    let steered = world.server.client_by_id(client).and_then(|c| c.control);
    if let Some(base) = steered.and_then(|id| world.base_mut(id)) {
        if waits {
            base.waits = true;
            // Whoever watches, and turrets, need no moves to go on.
            (base.wish.turn, base.wish.way) = ([0.; 2], [0.; 2]);
        }
    }
}
/// The server is ready to show its objects to a player elsewhere.
pub(super) fn takes_objects(world: &mut World, id: u32) -> bool {
    let client = world.server.client_mut(id);
    client.is_some_and(|client| std::mem::take(&mut client.wants_objects))
}
/// Programs of players on this computer see all objects at once.
pub(super) fn show_objects(vm: &mut Vm<World>) {
    let host = vm.host.net.host.as_ref();
    let clients = vm.host.server.clients.iter_mut();
    // Those elsewhere say it themselves once they have got all.
    let clients = clients.filter(|client| host.is_none_or(|host| !host.has(client.id)));
    let ready = clients.filter_map(|client| {
        let wants = std::mem::take(&mut client.wants_objects);
        wants.then_some(client.id)
    });
    for client in ready.collect::<Vec<_>>() {
        if vm.host.local.client() == Some(client) {
            local::got_objects(vm);
        } else {
            remote(vm, client, "CGADone", &[]);
        }
    }
}
