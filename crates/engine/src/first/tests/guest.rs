//! A player elsewhere, with the keys and the pages of the original.
use super::{
    net::Pair,
    screen::{
        button, click, drag, failures, far, hold, input, menu, messages, named, pages, send,
        steered, wait,
    },
    *,
};
use crate::{
    draw::{Event, Kind},
    first::{
        client,
        collision::{dot, minus},
        local::may_join,
        net::{log_packets, parse, port::loss, search::State},
        program::Program,
        screen,
        world::World,
    },
    matrix::Vector,
};
use std::net::{Ipv4Addr, UdpSocket};

/// The pair, after the player has joined and stands on the ground.
fn joined() -> Pair {
    let mut pair = Pair::new("Raindance");
    pair.player.vm.set_global("PCFG::Name", "Guest");
    let script = format!(
        "$Pref::PlayGameMode = \"JOIN\"; $Server::Address = \"IP:{}\"; JoinGame();",
        pair.address()
    );
    pair.player.vm.eval_text(&script);
    let begins = pair.wait_until(30., |pair| pages(&pair.player) == ["playgui"]);
    assert!(begins, "{:?}", pages(&pair.player));
    let is_body = |pair: &Pair| {
        let world = &pair.player.vm.host;
        world
            .local
            .steered(world)
            .is_some_and(|id| world.is_a(id, "Player"))
    };
    assert!(!is_body(&pair));
    pair.wait(1.);
    pair.hold("button0", 0.2);
    assert!(pair.wait_until(30., is_body));
    let warm_up: f64 = pair.server.global("Server::warmupTime").parse().unwrap();
    pair.wait(warm_up);

    pair
}

/// How far a place is from the line between two others.
fn off(way: &[Vector], place: Vector) -> f32 {
    let [step, to] = [way[1], place].map(|end| minus(end, way[0]));
    let part = dot(step, to) / dot(step, step).max(1e-9);
    let part = part.clamp(0., 1.);
    far(to, step.map(|n| n * part))
}
/// Another player joins, plays a while and leaves, with the keys and the pages
/// of the original.
fn plays(one_of: u32) {
    loss::ONE_OF.set(one_of);
    let mut pair = joined();
    // Walk, and be where the server thinks.
    let place = |pair: &Pair| {
        let here = pair.server.host.place(pair.body()).position;
        let there = pair.player.vm.host.place(steered(&pair.player)).position;
        [here, there]
    };
    let start = place(&pair);
    assert!(far(start[0], start[1]) < 0.01, "{start:?}");
    let (mut here, mut there) = (Vec::new(), Vec::new());
    for (key, seconds) in [
        ("w", 1.),
        ("space", 0.1),
        ("a", 0.7),
        ("button1", 1.),
        ("s", 1.),
    ] {
        for down in [1, 0] {
            pair.press(key, down);
            for _ in 0..(if down == 1 { seconds } else { 0.3 } / 0.032) as u32 {
                pair.wait(0.033);
                let [a, b] = place(&pair);
                here.push(a);
                there.push(b);
            }
        }
    }
    for _ in 0..100 {
        pair.wait(0.033);
        here.push(place(&pair)[0]);
    }
    // The player went where the server went a little later.
    let wrong = there.iter().map(|b| {
        let ways = here.windows(2).map(|way| off(way, *b));
        ways.fold(f32::MAX, f32::min)
    });
    let wrong = wrong.fold(0., f32::max);
    // Without packets, the server later does two moves at once, and cuts corners.
    let most = if one_of == 0 { 0.05 } else { 0.25 };
    assert!(wrong < most, "{wrong}");
    let now = place(&pair);
    assert!(far(now[0], now[1]) < 0.01, "{now:?}");
    let way = here.iter().map(|a| far(*a, start[0])).fold(0., f32::max);
    assert!((3. ..60.).contains(&way), "{way}");

    // Shoot.
    pair.hold("1", 0.1);
    pair.wait(1.);
    let energy = |pair: &Pair| pair.server.host.base(pair.body()).unwrap().energy;
    let before = energy(&pair);
    pair.hold("button0", 0.2);
    assert!(energy(&pair) < before, "no shot");

    // Talk. The answer of the server comes back.
    pair.player.vm.eval_text("say(0, \"Hello from here\");");
    let comes = pair.wait_until(5., |pair| {
        messages(&pair.player).contains(&"Guest: Hello from here")
    });
    assert!(comes);

    // The pages.
    for (key, page) in [
        ("i", "cmdinventorygui"),
        ("c", "commandgui"),
        ("o", "cmdobjectivesgui"),
    ] {
        for wanted in [page, "playgui"] {
            pair.hold(key, 0.1);
            let opens = pair.wait_until(5., |pair| pages(&pair.player) == [wanted]);
            assert!(opens, "{page} {:?}", pages(&pair.player));
        }
    }

    // Take the flag of the others, and bring it home.
    let team = pair.server.host.base(pair.body()).unwrap().team;
    let flag = |pair: &Pair, own: bool| {
        let world = &pair.server.host;
        let is = |id: &u32| {
            let base = world.base(*id).unwrap();
            let data = base.data.map(|data| world.name(data));
            data.as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case("flag"))
                && (base.team == team) == own
        };
        let found = world.all(&["Item"]).find(is).expect("a flag");
        world.place(found).position
    };
    let slots = |world: &World, id: u32| {
        world
            .base(id)
            .unwrap()
            .gear
            .mounted
            .iter()
            .flatten()
            .count()
    };
    for own in [false, true] {
        let at = flag(&pair, own);
        let body = pair.body();
        let before = [
            slots(&pair.server.host, body),
            slots(&pair.player.vm.host, steered(&pair.player)),
        ];
        assert_eq!(before[0], before[1]);
        pair.server.host.base_mut(body).unwrap().position = [at[0], at[1], at[2] + 0.5];
        let count = if own { before[0] - 1 } else { before[0] + 1 };
        // Whatever gets lost only comes later.
        let arrives = pair.wait_until(5., |pair| {
            let there = steered(&pair.player);
            [
                slots(&pair.server.host, body),
                slots(&pair.player.vm.host, there),
            ] == [count; 2]
        });
        assert!(arrives, "flag, own: {own}");
    }
    let score = |vm: &Vm<World>| vm.host.server.scores[&team].clone();
    assert_eq!(score(&pair.server).1, 1);
    let arrives = pair.wait_until(5., |pair| score(&pair.server) == score(&pair.player.vm));
    assert!(arrives, "the score");

    // The next mission.
    let old = pair.server.global("missionName");
    pair.server.eval_text("Server::nextMission();");
    let ends = pair.wait_until(5., |pair| pages(&pair.player) == ["cmdobjectivesgui"]);
    assert!(ends, "{:?}", pages(&pair.player));
    let begins = pair.wait_until(60., |pair| pages(&pair.player) == ["playgui"]);
    assert!(begins, "{:?}", pages(&pair.player));
    assert_ne!(pair.server.global("missionName"), old);
    // The page may be there before the last words about the mission.
    let arrives = pair.wait_until(5., |pair| {
        let [here, there] = [&pair.server, &pair.player.vm].map(|vm| {
            let camera = vm.host.all(&["ObserverCamera"]).next();
            camera.map(|id| vm.host.place(id).position)
        });
        let name = pair.player.vm.global("ServerMission");
        let is_near = here.zip(there).is_some_and(|(a, b)| far(a, b) < 0.01);
        name == pair.server.global("missionName") && is_near
    });
    assert!(arrives, "the mission");
    pair.compare();

    // And back to the menu.
    pair.hold("escape", 0.1);
    assert_eq!(pages(&pair.player), ["lobbygui"]);
    let end = button(&pair.player, "BTN_Disconnect");
    click(&mut pair.player, end);
    // If the goodbye gets lost, the silence tells it after 48 seconds.
    assert!(pair.wait_until(60., |pair| pair.guests().is_empty()));
    assert!(!pair.player.vm.host.is_mirror);
}
#[test]
#[ignore = "requires the first game"]
fn a_player_from_elsewhere_plays() {
    plays(0);
}
#[test]
#[ignore = "requires the first game"]
fn a_player_from_elsewhere_plays_on_a_bad_line() {
    plays(6);
}
/// What a team on the server has of a data block.
fn find(world: &World, data: &str, team: i32) -> u32 {
    let is_it = |id: &u32| {
        let block = world.data(*id).map(|data| world.name(data));
        block.as_deref() == Some(data) && world.base(*id).unwrap().team == team
    };
    world.all(&["StaticShape"]).find(is_it).expect(data)
}
impl Pair {
    fn asks(&mut self, item: &str) -> String {
        let script = format!("return Player::getItemCount({}, {item});", self.body());
        self.server.eval_text(&script).to_string()
    }
    /// Walk into a station. The last one has to be done with the player.
    fn enter(&mut self, data: &str) {
        self.wait(2.);
        let body = self.body();
        let world = &mut self.server.host;
        let station = find(world, data, world.base(body).unwrap().team);
        let (place, turned) = (world.place(station), world.base(station).unwrap().rotation);
        let base = world.base_mut(body).unwrap();
        (base.position, base.velocity) = (place.point([0., -3., 0.5]), [0.; 3]);
        base.rotation = turned;
        self.wait(0.5);
        self.hold("w", 1.);
        self.wait(2.5);
    }
}
#[test]
#[ignore = "requires the first game"]
fn a_player_from_elsewhere_buys_and_flies() {
    let mut pair = joined();
    let earlier = pair.player.warnings().len();
    pair.enter("InventoryStation");
    if pages(&pair.player) != ["cmdinventorygui"] {
        pair.hold("i", 0.2);
    }
    pair.wait(0.5);
    // Rows are as high as they are drawn.
    wait(&mut pair.player, 0.02);
    let row = |pair: &Pair, list: &str, item: &str| {
        let world = &pair.player.vm.host;
        let list = named(&pair.player, list);
        // Only the server has the names.
        let mut items = pair.server.host.all_data("ItemData");
        let number = items.position(|id| *pair.server.host.name(id) == *item)? as i32;
        let lines = &world.screens.at(list).list.lines;
        let line = lines.iter().position(|line| line.id == number)?;
        let area = world.area(list);
        let high = world.screens.at(list).list.high.unwrap();
        let down = line as i32 * high + high / 2;
        Some([area.at[0] as f32 + 30., (area.at[1] + down) as f32])
    };
    let at = row(&pair, "InventoryList", "Chaingun").expect("a chaingun");
    drag(&mut pair.player, 0, at, at);
    pair.wait(0.6);
    let sell = button(&pair.player, "BTN_Sell");
    click(&mut pair.player, sell);
    pair.wait(0.5);
    assert_eq!(pair.asks("Chaingun"), "0");
    assert!(row(&pair, "InventoryList", "Chaingun").is_none());
    let at = row(&pair, "BuyList", "PlasmaGun").expect("a plasma gun");
    for _ in 0..2 {
        drag(&mut pair.player, 0, at, at);
    }
    pair.wait(0.6);
    assert_eq!(pair.asks("PlasmaGun"), "1");
    assert!(row(&pair, "InventoryList", "PlasmaGun").is_some());
    pair.hold("i", 0.1);

    // Buy a vehicle, and fly it.
    for team in 0..2 {
        pair.server
            .set_global(&format!("TeamEnergy{team}"), "100000");
    }
    pair.enter("VehicleStation");
    if pages(&pair.player) != ["cmdinventorygui"] {
        pair.hold("i", 0.2);
    }
    pair.wait(0.5);
    // Rows are as high as they are drawn.
    wait(&mut pair.player, 0.02);
    let at = row(&pair, "BuyList", "ScoutVehicle").expect("a scout");
    for _ in 0..2 {
        drag(&mut pair.player, 0, at, at);
    }
    pair.wait(3.5);
    pair.hold("i", 0.1);
    let scout = pair.server.host.all(&["Flier"]).next().expect("a vehicle");
    let on = pair.server.host.place(scout).point([0., 0., 1.5]);
    let body = pair.body();
    let base = pair.server.host.base_mut(body).unwrap();
    (base.position, base.velocity) = (on, [0.; 3]);
    pair.wait(1.);
    let steered = steered(&pair.player);
    assert!(pair.player.vm.host.is_a(steered, "Flier"));
    let place = |pair: &Pair| {
        [(&pair.server.host, scout), (&pair.player.vm.host, steered)]
            .map(|(world, id)| world.place(id).position)
    };
    let start = place(&pair);
    pair.hold("button1", 2.);
    pair.hold("w", 2.);
    pair.wait(0.5);
    let now = place(&pair);
    assert!(far(now[0], start[0]) > 20., "{start:?} {now:?}");
    assert!(far(now[0], now[1]) < 5., "{now:?}");
    pair.hold("space", 0.1);
    pair.wait(1.);
    let is_body = |pair: &Pair| {
        let world = &pair.player.vm.host;
        world.is_a(super::screen::steered(&pair.player), "Player")
    };
    assert!(is_body(&pair));
    let mut failed = failures(&pair.player, earlier);
    // The server also sends it while the page is closed.
    failed.retain(|line| !line.contains("EnergyDisplayText"));
    assert!(failed.is_empty(), "{failed:#?}");
}
/// The player gives an order on the map, dies, and starts again.
#[test]
#[ignore = "requires the first game"]
fn a_player_from_elsewhere_leads_and_dies() {
    let mut pair = joined();
    let earlier = pair.player.warnings().len();
    let body = pair.body();
    let place = pair.server.host.place(body).point([2., 5., 0.5]);
    let [x, y, z] = place;
    pair.server.eval_text(&format!(
        "AI::spawn(Helper, larmor, \"{x} {y} {z}\", \"0 0 0\", Helper, male1); $Test::id = AI::getId(Helper); GameBase::setTeam($Test::id, GameBase::getTeam({body}));"
    ));
    let helper: u32 = pair.server.global("Test::id").parse().unwrap();
    pair.wait(0.5);
    pair.hold("c", 0.2);
    pair.wait(0.5);
    // Rows are as high as they are drawn.
    wait(&mut pair.player, 0.02);
    let list = named(&pair.player, "FearGui::CommandTeamCtrl");
    let world = &pair.player.vm.host;
    let lines = screen::map_lines(world);
    let line = lines.iter().position(|id| *id == helper).expect("a helper");
    let high = world.screens.at(list).list.high.unwrap();
    let [x, y] = world.area(list).at;
    let at = [x as f32 + 40., (y + line as i32 * high + high / 2) as f32];
    let map = world.area(named(&pair.player, "FearGui::TSCommander"));
    let to = [0.25, 0.75];
    let to = [0, 1].map(|i| map.at[i] as f32 + map.size[i] as f32 * to[i]);
    drag(&mut pair.player, 0, at, at);
    pair.wait(0.6);
    pair.hold("d", 0.1);
    drag(&mut pair.player, 0, to, to);
    pair.wait(0.5);
    let worlds = [&pair.server.host, &pair.player.vm.host];
    let [here, there] = worlds.map(|world| {
        let client = world.server.client_by_id(helper).unwrap();
        let order = client.order.as_ref().expect("an order");
        (order.icon, order.point, order.is_accepted)
    });
    assert_eq!(here, there);
    assert_eq!((here.0, here.2), (2, false));
    // The camera of the page follows somebody.
    let camera = named(&pair.player, "TVButton");
    click(&mut pair.player, camera);
    pair.wait(0.5);
    let watched = steered(&pair.player);
    assert!(pair.player.vm.host.is_a(watched, "ObserverCamera"));
    pair.hold("c", 0.2);
    pair.wait(0.5);
    assert_eq!(pages(&pair.player), ["playgui"]);
    let own = steered(&pair.player);
    assert!(pair.player.vm.host.is_a(own, "Player"));

    pair.player.vm.eval_text("kill();");
    pair.wait(1.);
    let is_dead = |world: &World, id| world.base(id).unwrap().gear.is_dead();
    assert!(is_dead(&pair.server.host, body));
    assert!(is_dead(&pair.player.vm.host, own));
    pair.wait(5.);
    pair.hold("button0", 0.1);
    pair.wait(1.);
    let new = steered(&pair.player);
    assert!(new != own && !is_dead(&pair.player.vm.host, new));
    assert_ne!(pair.body(), body);
    pair.compare();
    let failed = failures(&pair.player, earlier);
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Two players who both use the original menu. One of them has the server.
#[test]
#[ignore = "requires the first game"]
fn who_hosts_plays_too() {
    let (mut own, first) = menu();
    let (mut other, second) = menu();
    own.vm.host.net.address = Some(Ipv4Addr::LOCALHOST);
    own.vm.host.net.port = Some(0);
    own.vm.set_global("PCFG::Name", "Host");
    other.vm.set_global("PCFG::Name", "Guest");
    super::screen::load(&mut own, "CreateServer");
    let start = button(&own, "BTN_Host");
    click(&mut own, start);
    let both = |own: &mut Program, other: &mut Program, seconds: f64| {
        for _ in 0..(seconds * 30.) as u32 {
            wait(own, 1. / 30.);
            wait(other, 1. / 30.);
        }
    };
    both(&mut own, &mut other, 1.);
    let address = own.vm.host.net.host.as_ref().unwrap().address().unwrap();
    other.vm.eval_text(&format!(
        "$Pref::PlayGameMode = \"JOIN\"; $Server::Address = \"IP:{address}\"; JoinGame();"
    ));
    both(&mut own, &mut other, 5.);
    for program in [&mut own, &mut other] {
        assert_eq!(pages(program), ["playgui"]);
        hold(program, "button0", 0.1);
    }
    let warm_up: f64 = own.vm.global("Server::warmupTime").parse().unwrap();
    both(&mut own, &mut other, warm_up + 2.);
    // Both are on both computers, in different teams.
    let people = |program: &Program| {
        let clients = program.vm.host.server.clients.iter();
        let people = clients.map(|c| (c.id, c.person.name.to_string(), c.team));
        people.collect::<Vec<_>>()
    };
    let known = people(&own);
    assert_eq!(known, people(&other));
    assert_eq!(known.len(), 2);
    assert_ne!(known[0].2, known[1].2);
    let guest = own
        .vm
        .host
        .server
        .clients
        .iter()
        .find(|c| c.id == client::FIRST + 1);
    let guest = guest.unwrap().owned.expect("a body");
    let [a, b] = [(&own, guest), (&other, steered(&other))];
    let [a, b] = [a, b].map(|(program, id)| program.vm.host.place(id).position);
    assert!(far(a, b) < 0.01, "{a:?} {b:?}");
    // Each reads what the other one says.
    for (name, by_host) in [("Host", true), ("Guest", false)] {
        let program = if by_host { &mut own } else { &mut other };
        program.vm.eval_text(&format!("say(0, \"I am {name}\");"));
        both(&mut own, &mut other, 0.5);
        let text = format!("{name}: I am {name}");
        for program in [&own, &other] {
            assert!(messages(program).contains(&&*text), "{text}");
        }
    }
    // The end of the server is the end for its guests.
    hold(&mut own, "escape", 0.1);
    let end = button(&own, "BTN_Disconnect");
    click(&mut own, end);
    both(&mut own, &mut other, 1.);
    assert!(other.vm.host.mirror.is_none() && !other.vm.host.is_mirror);
    assert!(
        !pages(&other).contains(&"playgui".to_owned()),
        "{:?}",
        pages(&other)
    );
    for folder in [first, second] {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// Look for servers on the page of the original, and join the one there is.
#[test]
#[ignore = "requires the first game"]
fn a_server_is_found_and_joined() {
    let mut pair = Pair::new("Raindance");
    pair.server
        .set_global("Server::HostName", "Ours \"); quit();//");
    let port = pair.address().port();
    let player = &mut pair.player;
    player.vm.host.net.address = Some(Ipv4Addr::LOCALHOST);
    player.vm.set_global("Server::Port", port.to_string());
    // As NEXT on the page before does, which writes the name in another case.
    player
        .vm
        .eval_text("$pref::PlayGameMode = \"JOIN\"; ConnectGui::ChooseGame();");
    assert_ne!(player.vm.host.pages()[0].as_ref(), "JoinGameGui");
    let find = |player: &Program, tag: u32| {
        let screens = &player.vm.host.screens;
        let front = *screens.open.last().unwrap();
        let family = player.vm.host.family(front);
        let mut family = family.into_iter();
        family
            .find(|id| screens.at(*id).number("tag") == tag)
            .unwrap()
    };
    // Nobody is selected yet.
    let [join, info] = [140_006, 140_018].map(|tag| find(player, tag));
    let can = |pair: &Pair| [join, info].map(|id| pair.player.vm.host.screens.at(id).is_active);
    let refresh = find(player, 140_017);
    let list = find(player, 140_016);
    assert_eq!(can(&pair), [false; 2]);
    click(&mut pair.player, refresh);
    let known = |pair: &Pair| {
        let servers = &pair.player.vm.host.net.search.servers;
        servers.len() == 1 && servers[0].state == State::Known
    };
    assert!(pair.wait_until(5., known));
    pair.wait(0.1);
    shoot(&mut pair.player, "servers");
    let server = pair.player.vm.host.net.search.servers[0].clone();
    assert_eq!(server.address, format!("IP:127.0.0.1:{port}"));
    assert_eq!(server.name, "Ours \"); quit();//");
    assert_eq!([&*server.mission, &*server.mods], ["Raindance", "base"]);
    assert_eq!((server.players, server.has_password), (0, false));
    let said = "Currently showing 1 servers, and 0 players.";
    let mut console = pair.player.vm.console.iter();
    assert!(console.any(|(_, line)| line.ends_with(said)));

    // The first line stands below the headings, and the name is in the fourth
    // column.
    let area = pair.player.vm.host.area(list);
    let mut press = |x: i32, y: i32| {
        let event = Event {
            x: (area.at[0] + x) as f32,
            y: (area.at[1] + y) as f32,
            ..input(Kind::Motion, "", 0, 0)
        };
        let player = &mut pair.player;
        screen::event(&mut player.vm, &event);
        send(player, Kind::Button, "button0", 0, 1);
        send(player, Kind::Button, "button0", 0, 0);
    };
    press(200, 28);
    // A favorite stays when the list begins anew.
    press(20, 28);
    assert_eq!(can(&pair), [true; 2]);
    let player = &mut pair.player;
    assert_eq!(*player.vm.global("Server::Address"), server.address);
    assert!(player.vm.host.net.search.servers[0].is_favorite);
    click(player, info);
    shoot(player, "server-info");
    let name = find(player, 140_500);
    assert_eq!(*player.vm.host.screens.at(name).text, *server.name);
    let family = player.vm.host.family(player.vm.host.screens.open[1]);
    let again = |id: &u32| player.vm.host.screens.at(*id).number("message") == 140_043;
    let again = family.into_iter().find(again).unwrap();
    click(player, again);
    assert!(player.vm.host.net.search.is_busy());
    player.vm.eval_text("GuiPopDialog(MainWindow, 0);");

    // What gets saved is a script, and the name of the server isn't.
    player.vm.host.net.search.servers.clear();
    player.vm.eval_text("exec(\"GameServerList.cs\");");
    let saved = player.vm.host.net.search.servers.clone();
    assert_eq!(saved.len(), 1);
    assert_eq!(
        [&saved[0].name, &saved[0].mission],
        [&server.name, &server.mission]
    );
    assert!(saved[0].is_favorite && !player.vm.host.screens.wants_to_quit);

    click(player, join);
    let begins = pair.wait_until(30., |pair| pages(&pair.player) == ["playgui"]);
    assert!(begins, "{:?}", pages(&pair.player));
}
/// Only a server that the player keeps stays in the list without an answer.
#[test]
#[ignore = "requires the first game"]
fn a_silent_server_leaves_the_list() {
    let (mut player, _user) = menu();
    let port = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = port.local_addr().unwrap();
    player
        .vm
        .set_global("Server::Port", address.port().to_string());
    let kept = format!("addGameServer(\"IP:{address}\", \"Kept\", \"N/A\", \"-1\", \"TRUE\");");
    for (script, count) in [("", 0), (&*kept, 1)] {
        player.vm.eval_text(script);
        player.vm.eval_text("rebuildServerList();");
        assert_eq!(player.vm.host.net.search.servers.len(), 1);
        player.advance(8.);
        let servers = &player.vm.host.net.search.servers;
        assert_eq!(servers.len(), count);
        assert!(servers.iter().all(|server| server.state == State::Silent));
    }
}

/// A master names some servers, in two packets of which one gets lost. The
/// second time comes too soon, so it isn't asked again.
#[test]
#[ignore = "requires the first game"]
fn a_master_names_servers() {
    let open = || {
        let port = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        port.set_nonblocking(true).unwrap();
        port
    };
    let port_of = |port: &UdpSocket| port.local_addr().unwrap().port();
    let take = |port: &UdpSocket| {
        let mut questions = Vec::new();
        let mut buffer = [0; 100];
        while let Ok((size, from)) = port.recv_from(&mut buffer) {
            questions.push((buffer[..size].to_vec(), from));
        }
        questions
    };
    let (mut player, _user) = menu();
    let silent = open();
    let master = open();
    let mut servers: Vec<_> = (0..45).map(|_| open()).collect();
    let [first, second] = [port_of(&silent), port_of(&master)];
    player.vm.set_global(
        "Server::MasterAddressN0",
        format!("IP:127.0.0.1:{first} 127.0.0.1:{second}"),
    );
    // Nobody is in the local network.
    let nobody = open();
    player
        .vm
        .set_global("Server::Port", port_of(&nobody).to_string());
    player.vm.eval_text("rebuildServerList();");
    let tell = |ports: &[u16], packet: u8, question: &[u8]| {
        let mut bytes = vec![0x10, 6, packet, 2, question[4], question[5], 0, 0];
        if packet == 1 {
            bytes.extend(b"\x04Test\x05Hello");
        }
        bytes.extend((ports.len() as u16).to_be_bytes());
        for port in ports {
            bytes.extend([6, 127, 0, 0, 1]);
            bytes.extend(port.to_le_bytes());
        }
        bytes
    };
    let ports: Vec<_> = servers.iter().map(port_of).collect();
    let (mut asked, mut most, mut names) = (Vec::new(), 0, 0);
    let mut calls = 0;
    for _ in 0..600 {
        player.advance(0.032);
        names += take(&silent).len();
        for (question, from) in take(&master) {
            asked.push(question[2]);
            let answers: &[u8] = match question[2] {
                0xff => &[1],
                2 => &[2],
                _ => panic!("{question:?}"),
            };
            for packet in answers {
                let ports = if *packet == 1 {
                    &ports[..30]
                } else {
                    &ports[30..]
                };
                master
                    .send_to(&tell(ports, *packet, &question), from)
                    .unwrap();
            }
        }
        let mut now = 0;
        for server in &mut servers {
            for (question, from) in take(server) {
                assert_eq!(question[..4], [0x10, 3, 0xff, 0]);
                now += 1;
                let mut answer = vec![0x10, 4, 0xff, 0xf0, question[4], question[5], 32, 3];
                // Another version, so nothing more is asked.
                answer.extend([9, 0]);
                answer.extend([0; 30]);
                server.send_to(&answer, from).unwrap();
            }
        }
        calls += now;
        most = most.max(now);
    }
    // The first master was asked three times, the second one for each packet.
    assert_eq!((names, &asked[..]), (3, &[0xff, 2][..]));
    assert_eq!(calls, 45);
    assert!(most <= 20, "{most}");
    assert_eq!(player.vm.host.net.search.masters.listed.len(), 45);
    assert_eq!(&*player.vm.global("pref::MSMOTD"), "Hello");
    assert!(!player.vm.host.net.search.is_busy());

    player.vm.eval_text("rebuildServerList();");
    player.advance(1.);
    assert_eq!((take(&silent).len(), take(&master).len()), (0, 0));
    assert!(servers.iter().any(|server| !take(server).is_empty()));
    player.advance(30.);
    player
        .vm
        .eval_text("$pref::lanOnly = true; rebuildServerList();");
    player.advance(5.);
    assert_eq!((take(&silent).len(), take(&master).len()), (0, 0));
}
/// Tests and players who keep to this Mac never ask a real master.
#[test]
#[ignore = "requires the first game"]
fn nobody_else_is_asked() {
    let (mut player, _user) = menu();
    assert!(!player.vm.global("Server::MasterAddressN0").is_empty());
    player.vm.eval_text("rebuildServerList();");
    assert!(!player.vm.host.net.search.masters.is_busy());
}

/// On the internet, only a server whose owner agreed. The log has both sides.
#[test]
#[ignore = "requires the first game"]
fn only_agreed_servers_are_joined() {
    for (address, is_fine) in [
        ("IP:16.58.93.213:28001", true),
        ("IP:16.58.93.213:28002", false),
        ("IP:192.0.2.1:28001", false),
        ("IP:127.0.0.1:28001", true),
    ] {
        assert_eq!(may_join(&parse(address).unwrap()), is_fine, "{address}");
    }
    let mut pair = Pair::new("Raindance");
    let log = std::env::temp_dir().join(format!("tribes-log-{}", std::process::id()));
    log_packets(&mut pair.player.vm, &log).unwrap();
    pair.player.vm.eval_text("connect(\"IP:192.0.2.1:28001\");");
    assert!(pair.player.vm.host.net.call.is_none());
    assert_eq!(std::fs::read(&log).unwrap(), b"");

    let address = pair.address();
    let script = format!("connect(\"IP:{address}\");");
    pair.player.vm.eval_text(&script);
    assert!(pair.wait_until(30., |pair| pair.player.vm.host.is_mirror));
    let said = format!("Asking IP:{address} to let us join.");
    let mut console = pair.player.vm.console.iter();
    assert!(console.any(|(_, line)| *line == said));
    let text = std::fs::read_to_string(&log).unwrap();
    for way in ["from", "to"] {
        assert!(text.contains(&format!(" {way} {address} ")), "{way}");
    }
    assert!(log_packets(&mut pair.player.vm, &log).is_err());
    std::fs::remove_file(&log).unwrap();
}
