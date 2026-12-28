//! The original screens.
use super::*;
use crate::{
    draw::{Event, Game, Kind},
    first::{
        chat, local,
        program::Program,
        screen::{self, file, gauges},
        shots,
    },
    matrix::{self, Vector},
};

#[test]
#[ignore = "requires the first game"]
fn all_screens_can_be_read() {
    let volumes = volumes();
    let (mut count, mut controls, mut failed) = (0, 0, Vec::new());
    for (name, bytes) in volumes.values().flatten() {
        if !name.ends_with(".gui") {
            continue;
        }
        count += 1;
        match file::read(bytes) {
            Ok(screen) => controls += screen.count(),
            Err(_) => failed.push(name.as_str()),
        }
    }
    println!("{count} screens with {controls} controls");
    // Older than the last version of the game, which can't read them either.
    let old = [
        "buysell.gui",
        "editaddr.gui",
        "gameshell.gui",
        "multisetup.gui",
        "singleplayer.gui",
        "tempchat.gui",
    ];
    assert_eq!(failed, old);
    assert_eq!(count, 76);
    let menu = file::read(&volumes["gui.vol"]["mainmenu.gui"]).unwrap();
    assert_eq!(menu.class, "FearGui::MMShellBorder");
    assert_eq!(menu.text("bitmap"), "DarkLogo.bmp");
}

/// The menu of the original, opened by its first script.
fn menu() -> (Program, PathBuf) {
    let user = somebody();
    let mut program = Program::start(&installed(), &user, &[]).unwrap();
    program.advance(0.1);
    (program, user)
}
fn pages(program: &Program) -> Vec<String> {
    let pages = program.vm.host.pages();
    pages.iter().map(|name| name.to_lowercase()).collect()
}
fn input(kind: Kind, name: &'static str, code: u32, down: u32) -> Event {
    Event {
        kind,
        name,
        code,
        down,
        modifiers: 0,
        x: 0.,
        y: 0.,
    }
}
fn send(program: &mut Program, kind: Kind, name: &'static str, code: u32, down: u32) {
    screen::event(&mut program.vm, &input(kind, name, code, down));
}
/// Press the left button on the middle of a control.
fn click(program: &mut Program, id: u32) {
    let area = program.vm.host.area(id);
    let [x, y] = [0, 1].map(|i| (area.at[i] + area.size[i] / 2) as f32);
    let event = Event {
        x,
        y,
        ..input(Kind::Motion, "", 0, 0)
    };
    screen::event(&mut program.vm, &event);
    send(program, Kind::Button, "button0", 0, 1);
    send(program, Kind::Button, "button0", 0, 0);
}
/// The button with these pictures on the page or dialog in front.
fn button(program: &Program, pictures: &str) -> u32 {
    let front = *program.vm.host.screens.open.last().unwrap();
    let family = program.vm.host.family(front);
    let has = |id: &u32| {
        let found = program.vm.host.screens.at(*id).field("pictures");
        found.eq_ignore_ascii_case(pictures)
    };
    family.into_iter().find(has).expect(pictures)
}
fn write(program: &mut Program, text: &str) {
    for letter in text.chars() {
        send(program, Kind::Text, "", letter.into(), 1);
    }
}
fn load(program: &mut Program, page: &str) {
    let command = format!("GuiLoadContentCtrl(MainWindow, \"gui\\\\{page}.gui\");");
    program.vm.eval_text(&command);
    while program.vm.host.screens.open.len() > 1 {
        program.vm.eval_text("GuiPopDialog(MainWindow, 0);");
    }
}
fn opens_dialog(command: &str, number: u32) -> bool {
    let commands = ["guipushdialog", "onquit"];
    (110_000..120_000).contains(&number) || commands.iter().any(|name| command.contains(name))
}
#[test]
#[ignore = "requires the first game"]
fn buttons_lead_where_their_scripts_say() {
    let (mut program, user) = menu();
    assert_eq!(pages(&program), ["mainmenugui"]);
    let start = [
        "MainMenu",
        "PlayerSetup",
        "Connect",
        "CreateServer",
        "training",
        "JoinGame",
        "Recordings",
        "Options",
        "IRCChat",
    ];
    // Scripts of their own say where these lead.
    let known = [
        ("switchtochat();", "irclogingui"),
        ("onquit();", "exitgui"),
        ("quickstart();", "playersetupgui"),
    ];
    let mut count = 0;
    for page in start {
        load(&mut program, page);
        let root = program.vm.host.screens.open[0];
        for i in 0..program.vm.host.family(root).len() {
            load(&mut program, page);
            let root = program.vm.host.screens.open[0];
            let Some(id) = program.vm.host.family(root).get(i).copied() else {
                continue;
            };
            let control = program.vm.host.screens.at(id);
            let is_seen = program.vm.host.is_seen(id);
            if control.class != screen::BUTTON || !control.is_active || !is_seen {
                continue;
            }
            let command = control.field("command").to_lowercase();
            let number = control.number("message");
            let message = program.vm.numbered_text(number);
            let file = message.filter(|text| text.ends_with(".gui"));
            let named = file.map(|file| file.to_lowercase()).or_else(|| {
                let start = command.find("mainwindow, \"")? + 13;
                let end = command[start..].find('"')?;
                Some(command[start..start + end].to_owned())
            });
            let named = named.map(|file| {
                let name = file.rsplit('\\').next().unwrap();
                name.replace(".gui", "gui")
            });
            let known = known.iter().find(|(script, _)| command.ends_with(script));
            let known = known.map(|(_, page)| (*page).to_owned());
            click(&mut program, id);
            let now = pages(&program);
            // Dialogs have no name.
            let is_dialog = opens_dialog(&command, number);
            let Some(expected) = named.or(known) else {
                continue;
            };
            let is_there = match is_dialog {
                true => now.len() == 2 && now[0] == page.to_lowercase() + "gui",
                false => now.contains(&expected),
            };
            assert!(
                is_there,
                "{page}: {command} {number} leads to {now:?}, not {expected}"
            );
            count += 1;
        }
    }
    println!("{count} buttons lead to a page or a dialog");
    assert!(count > 35);
    let _ = std::fs::remove_dir_all(user);
}
/// As someone does who starts the game for the first time.
#[test]
#[ignore = "requires the first game"]
fn a_new_player_gets_to_the_missions() {
    let (mut program, user) = menu();
    shoot(&mut program, "main-menu");
    let play = button(&program, "BTN_PlayGame");
    click(&mut program, play);
    assert_eq!(program.vm.host.screens.open.len(), 2);
    let done = button(&program, "BTN_Done");
    assert!(!program.vm.host.screens.at(done).is_active);
    write(&mut program, "Somebody");
    assert!(program.vm.host.screens.at(done).is_active);
    shoot(&mut program, "new-player");
    click(&mut program, done);
    assert_eq!(pages(&program), ["playersetupgui"]);
    assert_eq!(&*program.vm.global("PCFG::Name0"), "Somebody");
    shoot(&mut program, "player-setup");
    let next = button(&program, "BTN_Next");
    click(&mut program, next);
    assert_eq!(pages(&program), ["connectgui"]);
    let host = button(&program, "RAD_HostMulti");
    click(&mut program, host);
    assert_eq!(&*program.vm.global("pref::PlayGameMode"), "HOST");
    let next = button(&program, "BTN_Next");
    click(&mut program, next);
    assert_eq!(pages(&program), ["createservergui"]);
    shoot(&mut program, "create-server");
    let _ = std::fs::remove_dir_all(user);
}
#[test]
#[ignore = "requires the first game"]
fn the_menu_can_be_left() {
    let (mut program, user) = menu();
    let quit = button(&program, "SBB_CmdQuit");
    click(&mut program, quit);
    let cancel = button(&program, "BTN_Cancel");
    click(&mut program, cancel);
    assert_eq!(pages(&program), ["mainmenugui"]);
    click(&mut program, quit);
    let yes = button(&program, "BTN_OK");
    click(&mut program, yes);
    assert!(program.vm.host.screens.wants_to_quit);
    let _ = std::fs::remove_dir_all(user);
}
/// Let time pass as a window does.
fn wait(program: &mut Program, seconds: f64) {
    for _ in 0..(seconds * 60.).round() as u32 {
        program.frame(1. / 60., [960., 600.]);
    }
}
fn hold(program: &mut Program, name: &'static str, seconds: f64) {
    let kind = match name {
        "button0" => Kind::Button,
        _ => Kind::Key,
    };
    for down in [1, 0] {
        program.event(input(kind, name, 0, down));
        wait(program, seconds * f64::from(down));
    }
}
/// What the keys move.
fn steered(program: &Program) -> u32 {
    let world = &program.vm.host;
    let client = world.server.client_by_id(world.local.client().unwrap());
    client.unwrap().control.unwrap()
}
fn far(a: Vector, b: Vector) -> f32 {
    let far = (0..3).map(|i| (a[i] - b[i]).powi(2));
    far.sum::<f32>().sqrt()
}
/// The new player looks around first. A shot puts it on its feet, and then all
/// wait for the match to begin.
fn enter(program: &mut Program) -> u32 {
    assert_eq!(pages(program), ["playgui"]);
    assert!(program.vm.host.is_a(steered(program), "ObserverCamera"));
    hold(program, "button0", 0.1);
    let warm_up: f64 = program.vm.global("Server::warmupTime").parse().unwrap();
    wait(program, warm_up + 1.);
    let body = steered(program);
    assert!(program.vm.host.is_a(body, "Player"));
    body
}
fn host(program: &mut Program) -> u32 {
    load(program, "CreateServer");
    let host = button(program, "BTN_Host");
    click(program, host);
    assert_eq!(pages(program), ["loadinggui"]);
    wait(program, 1.);
    enter(program)
}
fn match_begun() -> (Program, std::path::PathBuf, u32) {
    let (mut program, user) = menu();
    program.vm.eval_text("AddPlayerConfig(\"Somebody\");");
    let body = host(&mut program);
    (program, user, body)
}
#[test]
#[ignore = "requires the first game"]
fn a_match_from_the_menu_and_back() {
    let (mut program, user, mut body) = match_begun();
    for round in 0..2 {
        shoot(&mut program, &format!("match-{round}"));
        let place = |program: &Program| program.vm.host.place(body).position;
        let energy = |program: &Program| program.vm.host.base(body).unwrap().energy;
        let start = place(&program);
        let eye = local::eye(&program.vm.host, |_| None).unwrap();
        assert!((1.5..2.).contains(&(eye.eye.position[2] - start[2])));
        hold(&mut program, "w", 1.);
        let walked = far(place(&program), start);
        assert!((3. ..30.).contains(&walked), "walked {walked}");
        // The blaster needs energy.
        hold(&mut program, "1", 0.1);
        wait(&mut program, 1.);
        let before = energy(&program);
        hold(&mut program, "button0", 0.2);
        assert!(energy(&program) < before, "no shot");

        hold(&mut program, "escape", 0.1);
        assert_eq!(pages(&program), ["lobbygui"]);
        let back = button(&program, "BTN_ReturnToGame");
        click(&mut program, back);
        wait(&mut program, 0.1);
        assert_eq!(pages(&program), ["playgui"]);
        hold(&mut program, "escape", 0.1);
        shoot(&mut program, "lobby");
        let end = button(&program, "BTN_Disconnect");
        click(&mut program, end);
        wait(&mut program, 0.1);
        let world = &program.vm.host;
        assert!(world.all(&["Player", "SimTerrain"]).next().is_none());
        assert_eq!(world.all_data("ItemData").count(), 0);
        assert!(world.server.clients.is_empty());
        if round == 0 {
            body = host(&mut program);
        }
    }
    let _ = std::fs::remove_dir_all(user);
}
#[test]
#[ignore = "requires the first game"]
fn the_next_mission_follows() {
    let (mut program, user, old) = match_begun();
    let first = program.vm.global("missionName");
    program.vm.eval_text("Server::nextMission();");
    wait(&mut program, 1.);
    assert_eq!(pages(&program), ["cmdobjectivesgui"]);
    assert!(program.vm.host.base(old).is_none());
    // Eighteen seconds for the scores.
    wait(&mut program, 19.);
    assert_ne!(program.vm.global("missionName"), first);
    enter(&mut program);
    shoot(&mut program, "next");
    let _ = std::fs::remove_dir_all(user);
}
#[test]
#[ignore = "requires the first game"]
fn who_only_watches_flies_or_circles() {
    let (mut program, user, body) = match_begun();
    let id = program.vm.host.local.client().unwrap();
    let place = |program: &Program| program.vm.host.place(steered(program)).position;
    let target = program.vm.host.place(body).position;
    program.vm.eval_text(&format!(
        "Client::setControlObject({id}, Client::getObserverCamera({id}));
        Observer::setFlyMode({id}, \"{} {} 200\", \"0 0 0\", true, true);",
        target[0], target[1]
    ));
    let start = place(&program);
    hold(&mut program, "w", 1.);
    let flown = far(place(&program), start);
    assert!((9.5..10.6).contains(&flown), "flew {flown}");

    program.vm.eval_text(&format!(
        "Observer::setOrbitObject({id}, {body}, 5, 5, 15);"
    ));
    let middle = |program: &Program| {
        let [low, high] = program.vm.host.bounds(body);
        std::array::from_fn(|i| (low[i] + high[i]) * 0.5)
    };
    wait(&mut program, 0.1);
    assert!((far(place(&program), middle(&program)) - 5.).abs() < 0.01);
    // Back, but not further than the script allows.
    hold(&mut program, "s", 2.);
    assert!((far(place(&program), middle(&program)) - 15.).abs() < 0.01);
    let _ = std::fs::remove_dir_all(user);
}
/// The gauges must show what the server knows.
#[test]
#[ignore = "requires the first game"]
fn gauges_show_what_the_server_knows() {
    let (mut program, user, body) = match_begun();
    // The menus had their own.
    let earlier = program.warnings().len();
    shoot(&mut program, "display");
    let levels = |program: &Program| gauges::levels(&program.vm.host).unwrap();
    assert_eq!(levels(&program), [1., 1.]);
    let data = program.vm.host.data(body).unwrap();
    let most = program.vm.host.number(data, "maxDamage");
    program.vm.eval_text(&format!(
        "GameBase::setDamageLevel({body}, {});",
        most * 0.75
    ));
    program.vm.host.base_mut(body).unwrap().energy = 20.;
    let [energy, health] = levels(&program);
    assert!((health - 0.25).abs() < 0.01, "{health}");
    let full = program.vm.host.number(data, "maxEnergy");
    assert!(
        (energy - 20. / full).abs() < 0.001 && energy < 1.,
        "{energy}"
    );
    // Weapons and their ammunition come from the scripts.
    let shown = gauges::weapons(&program.vm.host);
    let carried = |program: &mut Program, item: &str| {
        let count = program.vm.call_in(
            "Player",
            "getItemCount",
            &[body.to_string().into(), item.into()],
        );
        count.parse::<i32>().unwrap()
    };
    for (icon, item, ammo) in [
        ("blaster", "Blaster", None),
        ("chain", "Chaingun", Some("BulletAmmo")),
        ("disk", "DiscLauncher", Some("DiscAmmo")),
    ] {
        assert!(carried(&mut program, item) > 0, "{item}");
        let row = shown.iter().find(|row| row.icon.eq_ignore_ascii_case(icon));
        let row = row.unwrap_or_else(|| panic!("{icon} is missing in {shown:?}"));
        assert_eq!(
            row.ammo,
            ammo.map(|ammo| carried(&mut program, ammo)),
            "{item}"
        );
    }
    assert_eq!(shown.iter().filter(|row| row.is_current).count(), 1);
    // What the player says comes back as a line of the chat.
    let press = |program: &mut Program, name| hold(program, name, 0.1);
    press(&mut program, "t");
    for letter in "hello <there>".chars() {
        program.event(Event {
            code: letter as u32,
            ..input(Kind::Text, "", 0, 1)
        });
    }
    wait(&mut program, 0.1);
    shoot(&mut program, "display-say");
    press(&mut program, "return");
    let (kind, text) = program.vm.host.local.chat.messages.last().unwrap().clone();
    assert_eq!((kind, &*text), (2, "Somebody: hello <there>"));
    // Tab opens the scores and the menu of the server, and closes them.
    press(&mut program, "tab");
    assert_eq!(pages(&program).len(), 2);
    wait(&mut program, 0.2);
    shoot(&mut program, "display-scores");
    let id = chat::open(&program.vm.host).unwrap();
    let count = |program: &Program| program.vm.host.local.chat.menus[&id].entries().len();
    assert!(count(&program) > 1);
    press(&mut program, "tab");
    assert_eq!(pages(&program), ["playgui"]);
    assert!(chat::open(&program.vm.host).is_none());
    assert!(!program.vm.host.screens.shows_cursor);
    // The menu of things to say is the player's own.
    press(&mut program, "v");
    shoot(&mut program, "display-menu");
    assert!(chat::open(&program.vm.host).is_some());
    press(&mut program, "escape");
    assert!(chat::open(&program.vm.host).is_none());
    // A text in the middle goes away by itself.
    program
        .vm
        .eval_text("remoteCP(2048, \"<jc><f1>Look <f2>here\", 2);");
    hold(&mut program, "e", 0.5);
    program.event(input(Kind::Key, "e", 0, 1));
    press(&mut program, "z");
    wait(&mut program, 0.3);
    shoot(&mut program, "display-zoom");
    let wide = local::eye(&program.vm.host, |_| None).unwrap().wide;
    assert!((wide - 11.25f32.to_radians().tan()).abs() < 1e-4, "{wide}");
    assert!(!program.vm.host.local.chat.center.0.is_empty());
    program.event(input(Kind::Key, "e", 0, 0));
    wait(&mut program, 2.);
    assert!(program.vm.host.local.chat.center.0.is_empty());
    assert_eq!(
        local::eye(&program.vm.host, |_| None).unwrap().wide.round(),
        1.
    );
    // Part of the user's own files, and sounds.
    let warnings = program.warnings().into_iter().skip(earlier);
    let is_known = |line: &&str| line.starts_with("Missing file") || line.contains("command sfx");
    let new: Vec<_> = warnings
        .filter(|line| !is_known(line) && !line.contains("newsfx"))
        .collect();
    assert!(new.is_empty(), "{new:#?}");
    let _ = std::fs::remove_dir_all(user);
}

/// Players, their weapons and what comes out of them must show.
#[test]
#[ignore = "requires the first game"]
fn weapons_look_like_something() {
    let (mut program, user, body) = match_begun();
    let run = |program: &mut Program, code: String| program.vm.eval_text(&code);
    // Seen from outside, standing and on the run.
    run(&mut program, format!("Player::unmountItem({body}, 0);"));
    let toggle = |program: &mut Program| hold(program, "r", 0.1);
    toggle(&mut program);
    wait(&mut program, 1.);
    shoot(&mut program, "body-stands");
    program.event(input(Kind::Key, "e", 0, 0));
    toggle(&mut program);
    let weapons = [
        ("blaster", "Blaster", "", 0.15),
        ("plasma", "PlasmaGun", "PlasmaAmmo", 0.15),
        ("chaingun", "Chaingun", "BulletAmmo", 1.2),
        ("disc", "DiscLauncher", "DiscAmmo", 0.3),
        ("grenade", "GrenadeLauncher", "GrenadeAmmo", 0.7),
        ("laser", "LaserRifle", "", 0.1),
        ("elf", "EnergyRifle", "", 0.4),
        ("mortar", "Mortar", "MortarAmmo", 0.8),
        ("target", "TargetingLaser", "", 0.4),
        ("repair", "RepairGun", "", 0.4),
    ];
    for (name, item, ammo, seconds) in weapons {
        let mut code = format!("Player::setItemCount({body}, {item}, 1);");
        if !ammo.is_empty() {
            code += &format!("Player::setItemCount({body}, {ammo}, 50);");
        }
        run(
            &mut program,
            format!("{code} Player::mountItem({body}, {item}, 0);"),
        );
        wait(&mut program, 1.5);
        program.vm.host.base_mut(body).unwrap().energy = 60.;
        program.event(input(Kind::Button, "button0", 0, 1));
        wait(&mut program, seconds);
        shoot(&mut program, &format!("weapon-{name}"));
        // Something flies, or it left a mark. Repairing needs somebody hurt.
        let world = &program.vm.host;
        let shots = world.all(&shots::CLASSES).count();
        assert!(
            shots + world.effects.all.len() > 0 || name == "repair",
            "{name}"
        );
        program.event(input(Kind::Button, "button0", 0, 0));
        wait(&mut program, 1.);
    }
    let warnings = program.warnings().into_iter();
    let new: Vec<_> = warnings.filter(|line| line.contains("Could not")).collect();
    assert!(new.is_empty(), "{new:#?}");
    let _ = std::fs::remove_dir_all(user);
}

/// Bodies must move as their players do.
#[test]
#[ignore = "requires the first game"]
fn bodies_move_with_their_players() {
    let (mut program, user, body) = match_begun();
    let armors = ["larmor", "mfemale", "harmor", "lfemale"];
    let run = |program: &mut Program, code: String| program.vm.eval_text(&code);
    let start = program.vm.host.place(body);
    let at = |x: f32, y: f32| matrix::print(&start.point([x, y, 0.5]));
    let mut bots = Vec::new();
    for (i, armor) in armors.iter().enumerate() {
        let (x, name) = (i as f32 * 2. - 3., format!("Bot{i}"));
        let place = at(x, 5.);
        run(
            &mut program,
            format!("AI::spawn({name}, {armor}, \"{place}\", \"0 0 0\", {name}, male1);"),
        );
        run(
            &mut program,
            format!("AI::setWeapons({name}); $Test::bot = AI::getObject({name}); GameBase::setTeam(AI::getId({name}), GameBase::getTeam({body}));"),
        );
        bots.push(program.vm.global("Test::bot").to_string());
    }
    wait(&mut program, 1.);
    shoot(&mut program, "bots-stand");
    for (i, x) in [0., 8., -8., 0.].iter().enumerate() {
        let to = at(*x, if i == 0 { 14. } else { 6. });
        run(
            &mut program,
            format!("AI::directiveWaypoint(Bot{i}, \"{to}\", 1024);"),
        );
    }
    wait(&mut program, 0.7);
    shoot(&mut program, "bots-run");
    for bot in &bots[1..3] {
        run(
            &mut program,
            format!("playNextAnim({bot}); Player::kill({bot});"),
        );
    }
    wait(&mut program, 0.6);
    shoot(&mut program, "bots-die");
    wait(&mut program, 2.);
    shoot(&mut program, "bots-dead");
    // The player from outside, on the ground and in the air.
    for bot in &bots {
        run(&mut program, format!("deleteObject({bot});"));
    }
    hold(&mut program, "r", 0.1);
    program.event(input(Kind::Key, "w", 0, 1));
    wait(&mut program, 1.);
    shoot(&mut program, "body-runs");
    program.event(input(Kind::Button, "button1", 1, 1));
    wait(&mut program, 0.6);
    shoot(&mut program, "body-jets");
    // Marks of explosions go away.
    program.event(input(Kind::Button, "button1", 1, 0));
    wait(&mut program, 5.);
    assert!(program.vm.host.effects.all.is_empty());
    let _ = std::fs::remove_dir_all(user);
}
