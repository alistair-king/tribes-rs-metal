//! The original screens.
use super::*;
use crate::{
    draw::{Event, Game, Kind},
    first::{
        chat, keys, local,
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

#[test]
#[ignore = "requires the first game"]
fn a_page_shows_what_is_behind_the_menu() {
    let picture = crate::first::screen::background(&installed(), &nobody()).unwrap();
    assert_eq!([picture.width, picture.height], [640, 480]);
    let bright = picture.pixels.iter().filter(|n| **n > 100).count();
    assert!(bright > picture.pixels.len() / 4 + 10_000, "{bright}");
}

/// The menu of the original, opened by its first script.
pub(super) fn menu() -> (Program, PathBuf) {
    let user = somebody();
    let mut program = Program::start(&installed(), &user, &[]).unwrap();
    program.advance(0.1);
    (program, user)
}
pub(super) fn pages(program: &Program) -> Vec<String> {
    let pages = program.vm.host.pages();
    pages.iter().map(|name| name.to_lowercase()).collect()
}
pub(super) fn input(kind: Kind, name: &'static str, code: u32, down: u32) -> Event {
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
pub(super) fn send(program: &mut Program, kind: Kind, name: &'static str, code: u32, down: u32) {
    screen::event(&mut program.vm, &input(kind, name, code, down));
}
/// Press the left button on the middle of a control.
pub(super) fn click(program: &mut Program, id: u32) {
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
pub(super) fn button(program: &Program, pictures: &str) -> u32 {
    let front = *program.vm.host.screens.open.last().unwrap();
    let family = program.vm.host.family(front);
    let has = |id: &u32| {
        let found = program.vm.host.screens.at(*id).field("pictures");
        found.eq_ignore_ascii_case(pictures)
    };
    family.into_iter().find(has).expect(pictures)
}
pub(super) fn write(program: &mut Program, text: &str) {
    for letter in text.chars() {
        send(program, Kind::Text, "", letter.into(), 1);
    }
}
pub(super) fn load(program: &mut Program, page: &str) {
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
pub(super) fn wait(program: &mut Program, seconds: f64) {
    for _ in 0..(seconds * 60.).round() as u32 {
        program.frame(1. / 60., [960., 600.]);
    }
}
pub(super) fn hold(program: &mut Program, name: &'static str, seconds: f64) {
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
pub(super) fn steered(program: &Program) -> u32 {
    let world = &program.vm.host;
    let client = world.server.client_by_id(world.local.client().unwrap());
    client.unwrap().control.unwrap()
}
pub(super) fn far(a: Vector, b: Vector) -> f32 {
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
    let is_known = |line: &&str| line.starts_with("Missing file");
    let new: Vec<_> = warnings.filter(|line| !is_known(line)).collect();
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

/// Every sound that the scripts name must be there, and a match must be heard.
#[test]
#[ignore = "requires the first game"]
fn a_match_is_heard() {
    let (mut program, user) = menu();
    program
        .vm
        .eval_text("AddPlayerConfig(\"Somebody\"); $PCFG::Voice = \"male1\";");
    let body = host(&mut program);
    let world = &program.vm.host;
    let all: Vec<_> = world.all_data("SoundData").collect();
    let files = all
        .iter()
        .map(|id| world.text(*id, "wavFileName").to_owned());
    let mut missing: Vec<_> = files
        .filter(|file| !program.vm.files.is_file(file))
        .collect();
    missing.sort();
    println!("{} sounds, missing: {missing:?}", all.len());
    assert!(all.len() > 100);

    let run = |program: &mut Program, code: String| program.vm.eval_text(&code);
    let playing = |program: &Program| -> Vec<String> {
        let playing = program.vm.host.sounds.playing();
        playing.into_iter().map(str::to_lowercase).collect()
    };
    // What was heard at any time in between.
    let hear = |program: &mut Program, seconds: f64| {
        let mut heard = std::collections::BTreeSet::new();
        for _ in 0..(seconds / 0.032) as usize {
            program.frame(0.032, [960., 600.]);
            heard.extend(playing(program));
        }
        heard
    };
    wait(&mut program, 1.);
    program.event(input(Kind::Key, "w", 0, 1));
    let steps = hear(&mut program, 1.5);
    println!("walks: {steps:?}");
    program.event(input(Kind::Key, "w", 0, 0));
    program.event(input(Kind::Button, "button1", 1, 1));
    let jets = hear(&mut program, 0.5);
    println!("jets: {jets:?}");
    program.event(input(Kind::Button, "button1", 1, 0));
    let falls = hear(&mut program, 2.);
    println!("falls: {falls:?}");
    run(
        &mut program,
        format!("Player::setItemCount({body}, DiscLauncher, 1); Player::setItemCount({body}, DiscAmmo, 9); Player::mountItem({body}, DiscLauncher, 0);"),
    );
    hear(&mut program, 1.5);
    program.event(input(Kind::Button, "button0", 0, 1));
    let shoots = hear(&mut program, 1.);
    println!("shoots: {shoots:?}");
    program.event(input(Kind::Button, "button0", 0, 0));
    let client = program.vm.host.local.client().unwrap();
    run(
        &mut program,
        format!("playVoice({client}, \"hello\"); messageAll(0, \"~wflag1.wav\");"),
    );
    let says = hear(&mut program, 0.3);
    println!("says: {says:?}");
    assert!(steps.len() > 1 && !jets.is_empty() && shoots.len() > 2);
    assert!(says.contains("flag1.wav") && says.contains("male1.whello.wav"));
    run(&mut program, format!("remoteKill({client});"));
    let dies = hear(&mut program, 1.);
    println!("dies: {dies:?}");
    assert!(dies.contains("player_death.wav"));
    let _ = std::fs::remove_dir_all(user);
}

/// The buttons for keys on the page with the settings.
fn key_button(program: &Program, title: &str) -> u32 {
    let world = &program.vm.host;
    let mut all = world.controls().into_iter();
    let found = all.find(|(id, class, _, _)| {
        *class == "FearGui::CFGButton" && &*world.screens.at(*id).text == title
    });
    found.unwrap().0
}
fn open_settings(program: &mut Program) {
    load(program, "Options");
}
/// A changed key must work, and still be there after a restart.
#[test]
#[ignore = "requires the first game"]
fn a_changed_key_stays() {
    let (mut program, user) = menu();
    let earlier = program.warnings().len();
    open_settings(&mut program);
    shoot(&mut program, "settings-keys");
    // The buttons of all pages have the keys that the game starts with.
    let shown = |program: &Program, title: &str| {
        let button = key_button(program, title);
        let control = program.vm.host.screens.at(button);
        let key = keys::key_of(&program.vm.host, &screen::wanted(control));
        key.map(|key| {
            let (beside, name) = key.label();
            format!("{}{name}", beside.join("+"))
        })
    };
    let titles = [
        "Forward",
        "JetPack",
        "Jump",
        "Drop Weapon",
        "Throw Mine",
        "Vote Yes",
    ];
    let names = titles.map(|title| shown(&program, title));
    let expected = ["W", "R Button", "Space", "I_Ctrl.BMPW", "M", "I_Ctrl.BMPY"];
    assert_eq!(names, expected.map(|name| Some(name.to_owned())));
    // Another key for one of them, which takes it from something else.
    let press = |program: &mut Program, key: &'static str, modifiers: u32| {
        for down in [1, 0] {
            let mut event = input(Kind::Key, key, 0, down);
            // Shift itself is no longer held when it goes up.
            event.modifiers = if key == "lshift" { 0 } else { modifiers };
            program.event(event);
        }
    };
    let forward = key_button(&program, "Forward");
    click(&mut program, forward);
    press(&mut program, "s", 0);
    // Texts get their width from the first picture.
    for _ in 0..2 {
        shoot(&mut program, "settings-changed");
    }
    assert_eq!(shown(&program, "Forward").as_deref(), Some("S"));
    assert_eq!(shown(&program, "Backward"), None);
    // Escape keeps the old one.
    click(&mut program, forward);
    press(&mut program, "escape", 0);
    assert_eq!(shown(&program, "Forward").as_deref(), Some("S"));
    // A key that stands beside others can also be one by itself.
    let jump = key_button(&program, "Jump");
    click(&mut program, jump);
    press(&mut program, "lshift", crate::draw::SHIFT);
    assert_eq!(shown(&program, "Jump").as_deref(), Some("Lshift"));
    let run = |program: &mut Program, code: &str| program.vm.eval_text(code);
    run(
        &mut program,
        "Control::setValue(IDCTG_OPTS_CFG_MOUSE_SENSITIVE, 0.5); OptionsMovement::updateMouse(); $pref::sfx2dVolume = 0.25;",
    );
    let warnings: Vec<_> = program.warnings().into_iter().skip(earlier).collect();
    assert!(warnings.is_empty(), "{warnings:#?}");
    program.close();

    let mut program = Program::start(&installed(), &user, &[]).unwrap();
    program.advance(0.1);
    assert_eq!(&*program.vm.global("pref::sfx2dVolume"), "0.25");
    let sensitivity = run(
        &mut program,
        "return Client::getMouseSensitivity(\"playMap.sae\");",
    );
    assert_eq!(&*sensitivity, "0.002100");
    program.vm.eval_text("AddPlayerConfig(\"Somebody\");");
    let body = host(&mut program);
    wait(&mut program, 1.);
    let start = program.vm.host.place(body);
    let ahead = |program: &Program| start.inverse().point(program.vm.host.place(body).position)[1];
    hold(&mut program, "s", 1.);
    assert!(ahead(&program) > 3., "{}", ahead(&program));
    let before = ahead(&program);
    hold(&mut program, "w", 1.);
    assert!((ahead(&program) - before).abs() < 2.);
    // The keys that the game came with.
    open_settings(&mut program);
    run(
        &mut program,
        "Control::performClick(IDCTG_OPTS_CTRL_CFG_DEFAULTS);",
    );
    assert_eq!(shown(&program, "Forward").as_deref(), Some("W"));
    run(
        &mut program,
        "Control::performClick(IDCTG_OPTS_CTRL_CFG_REVERT);",
    );
    assert_eq!(shown(&program, "Forward").as_deref(), Some("S"));
    let _ = std::fs::remove_dir_all(user);
}
/// Every page of the settings must show.
#[test]
#[ignore = "requires the first game"]
fn settings_have_pages() {
    let (mut program, user) = menu();
    open_settings(&mut program);
    let world = &program.vm.host;
    let all = world.controls().into_iter();
    let items: Vec<_> = all
        .filter(|(_, class, ..)| *class == "FearGui::FGMenuItem")
        .collect();
    let mut count = 0;
    for (id, ..) in items {
        let name = program.vm.host.screens.at(id).text.to_string();
        if !program.vm.host.members(Some(id)).is_empty() {
            continue;
        }
        click(&mut program, id);
        let name = name.replace([' ', '.'], "");
        shoot(
            &mut program,
            &format!("settings-page-{}", name.to_lowercase()),
        );
        count += 1;
    }
    assert_eq!(count, 11);
    let _ = std::fs::remove_dir_all(user);
}
/// Press the mouse where it is, or drag it from one place to another.
pub(super) fn point(program: &mut Program, at: [f32; 2]) {
    let [x, y] = at;
    let event = Event {
        x,
        y,
        ..input(Kind::Motion, "", 0, 0)
    };
    screen::event(&mut program.vm, &event);
}
pub(super) fn drag(program: &mut Program, code: u32, from: [f32; 2], to: [f32; 2]) {
    point(program, from);
    send(program, Kind::Button, "button", code, 1);
    point(program, to);
    send(program, Kind::Button, "button", code, 0);
}
pub(super) fn named(program: &Program, name: &str) -> u32 {
    let mut all = program.vm.host.controls().into_iter();
    let found = all.find(|(_, class, own, _)| **own == *name || *class == name);
    found.unwrap_or_else(|| panic!("no control {name}")).0
}
pub(super) fn messages(program: &Program) -> Vec<&str> {
    let all = program.vm.host.local.chat.messages.iter();
    all.map(|(_, text)| &**text).collect()
}
/// What a match says that it can't do.
pub(super) fn failures(program: &Program, earlier: usize) -> Vec<&str> {
    let warnings = program.warnings().into_iter().skip(earlier);
    warnings
        .filter(|line| !line.starts_with("Missing file"))
        .collect()
}

/// Buy at a station with the original page alone.
#[test]
#[ignore = "requires the first game"]
fn a_station_sells_on_its_page() {
    let (mut program, user, body) = match_begun();
    let earlier = program.warnings().len();
    let count = |program: &mut Program, item: &str| {
        let code = format!("return Player::getItemCount({body}, {item});");
        program.vm.eval_text(&code).to_string()
    };
    let row = |program: &Program, list: u32, item: &str| {
        let line = screen::shop::row_of(&program.vm.host, list, item)?;
        let area = program.vm.host.area(list);
        let high = program.vm.host.screens.at(list).list.high.unwrap();
        let down = line as i32 * high + high / 2;
        Some([area.at[0] as f32 + 30., (area.at[1] + down) as f32])
    };
    // Far from a station, nothing is for sale.
    hold(&mut program, "i", 0.2);
    assert_eq!(pages(&program), ["cmdinventorygui"]);
    let [has, sells] = ["InventoryList", "BuyList"].map(|name| named(&program, name));
    assert!(row(&program, has, "Chaingun").is_some());
    assert!(program.vm.host.screens.at(sells).list.lines.is_empty());
    shoot(&mut program, "shop-empty");
    hold(&mut program, "i", 0.2);
    assert_eq!(pages(&program), ["playgui"]);

    let world = &program.vm.host;
    let team = world.base(body).unwrap().team;
    let is_station = |id: &u32| {
        let data = world.data(*id).map(|data| world.name(data));
        data.as_deref() == Some("InventoryStation") && world.base(*id).unwrap().team == team
    };
    let station = world.all(&["StaticShape"]).find(is_station).unwrap();
    let place = world.place(station);
    let turned = world.base(station).unwrap().rotation;
    let base = program.vm.host.base_mut(body).unwrap();
    (base.position, base.velocity) = (place.point([0., -3., 0.5]), [0.; 3]);
    base.rotation = turned;
    hold(&mut program, "w", 1.);
    wait(&mut program, 2.);
    if pages(&program) != ["cmdinventorygui"] {
        hold(&mut program, "i", 0.2);
    }
    wait(&mut program, 0.5);
    shoot(&mut program, "shop");
    // Sell a weapon with its button, and buy another one with two clicks.
    let at = row(&program, has, "Chaingun").unwrap();
    drag(&mut program, 0, at, at);
    wait(&mut program, 0.6);
    let model = &program.vm.host.screens.models[&named(&program, "ItemView")];
    assert_ne!(model.file, "logo.dts");
    let sell = button(&program, "BTN_Sell");
    click(&mut program, sell);
    wait(&mut program, 0.2);
    assert_eq!(count(&mut program, "Chaingun"), "0");
    assert!(row(&program, has, "Chaingun").is_none());
    let at = row(&program, sells, "PlasmaGun").unwrap();
    for _ in 0..2 {
        drag(&mut program, 0, at, at);
    }
    wait(&mut program, 0.6);
    assert_eq!(count(&mut program, "PlasmaGun"), "1");
    // Everything that the player has can be marked, and bought again later.
    let mark = named(&program, "MarkFavoritesButton");
    click(&mut program, mark);
    shoot(&mut program, "shop-bought");
    assert!(program.vm.host.screens.favorites.len() > 2);
    program
        .vm
        .eval_text(&format!("Player::setItemCount({body}, PlasmaGun, 0);"));
    let again = named(&program, "BuyFavoritesButton");
    click(&mut program, again);
    wait(&mut program, 0.2);
    assert_eq!(count(&mut program, "PlasmaGun"), "1");
    let failed = failures(&program, earlier);
    assert!(failed.is_empty(), "{failed:#?}");
    let _ = std::fs::remove_dir_all(user);
}

/// Order a bot and oneself around on the map with the original page alone.
#[test]
#[ignore = "requires the first game"]
fn orders_are_given_on_the_map() {
    let (mut program, user, body) = match_begun();
    let start = program.vm.host.place(body);
    let place = matrix::print(&start.point([2., 5., 0.5]));
    program.vm.eval_text(&format!(
        "AI::spawn(Helper, larmor, \"{place}\", \"0 0 0\", Helper, male1); $Test::id = AI::getId(Helper); GameBase::setTeam($Test::id, GameBase::getTeam({body}));"
    ));
    let helper: u32 = program.vm.global("Test::id").parse().unwrap();
    let own = program.vm.host.local.client().unwrap();
    let earlier = program.warnings().len();
    hold(&mut program, "c", 0.2);
    assert_eq!(pages(&program), ["commandgui"]);
    wait(&mut program, 0.5);
    shoot(&mut program, "map");
    let list = named(&program, "FearGui::CommandTeamCtrl");
    let line = |program: &Program, client: u32| {
        let lines = screen::map_lines(&program.vm.host);
        let line = lines.iter().position(|id| *id == client).unwrap();
        let high = program.vm.host.screens.at(list).list.high.unwrap();
        let [x, y] = program.vm.host.area(list).at;
        [x as f32 + 40., (y + line as i32 * high + high / 2) as f32]
    };
    let map = program
        .vm
        .host
        .area(named(&program, "FearGui::TSCommander"));
    let on_map = |part: [f32; 2]| [0, 1].map(|i| map.at[i] as f32 + map.size[i] as f32 * part[i]);
    let order = |program: &mut Program, client: u32, key: &'static str, to: [f32; 2]| {
        let at = line(program, client);
        drag(program, 0, at, at);
        wait(program, 0.6);
        hold(program, key, 0.1);
        drag(program, 0, on_map(to), on_map(to));
        wait(program, 0.2);
    };
    let known = |program: &Program, client: u32| {
        let client = program.vm.host.server.client_by_id(client).unwrap();
        let order = client.order.as_ref();
        order.map(|order| (order.icon, order.point, order.is_accepted))
    };
    order(&mut program, helper, "d", [0.25, 0.75]);
    let (icon, point, is_accepted) = known(&program, helper).unwrap();
    assert_eq!((icon, is_accepted), (2, false));
    assert!((240..272).contains(&point[0]), "{point:?}");
    assert!((240..272).contains(&point[1]), "{point:?}");
    assert!(messages(&program).contains(&"Cmd. to Helper: Defend waypoint"));
    shoot(&mut program, "map-order");
    // The player gives an order to nobody else, and it counts at once.
    order(&mut program, own, "a", [0.5, 0.25]);
    assert!(matches!(known(&program, own), Some((1, _, true))));
    assert!(messages(&program).contains(&"Somebody: Attack enemy forces"));
    // Look closer, and move the map with the right button.
    let zoom = button(&program, "MO_Zoom");
    click(&mut program, zoom);
    let middle = on_map([0.5, 0.5]);
    for _ in 0..2 {
        drag(&mut program, 0, middle, middle);
        wait(&mut program, 0.4);
    }
    click(&mut program, zoom);
    let far = on_map([0.9, 0.9]);
    drag(&mut program, 1, middle, far);
    let center = button(&program, "MO_Center");
    click(&mut program, center);
    wait(&mut program, 2.);
    shoot(&mut program, "map-close");
    // What the camera of the page shows.
    let camera = named(&program, "TVButton");
    click(&mut program, camera);
    wait(&mut program, 0.5);
    let steered_now = steered(&program);
    assert!(program.vm.host.is_a(steered_now, "ObserverCamera"));
    shoot(&mut program, "map-camera");
    for (name, pictures) in [("turrets", "CMDP_Controllables"), ("items", "CMDP_Objects")] {
        let tab = button(&program, pictures);
        click(&mut program, tab);
        wait(&mut program, 0.2);
        shoot(&mut program, &format!("map-{name}"));
    }
    hold(&mut program, "c", 0.2);
    assert_eq!(pages(&program), ["playgui"]);
    assert_eq!(steered(&program), body);
    // The compass points there, until the player is done with it.
    let way = gauges::way(&program.vm.host).unwrap();
    assert!(way[0].hypot(way[1]) > 10.);
    shoot(&mut program, "display-order");
    let done = "remoteEval(2048, CStatus, 0, \"Objective complete\");";
    program.vm.eval_text(done);
    wait(&mut program, 0.2);
    assert!(known(&program, own).is_none());
    assert!(messages(&program).contains(&"Somebody: Objective complete"));
    let failed = failures(&program, earlier);
    assert!(failed.is_empty(), "{failed:#?}");
    let _ = std::fs::remove_dir_all(user);
}
#[test]
#[ignore = "requires the first game"]
fn objectives_can_be_read() {
    let (mut program, user, _) = match_begun();
    let earlier = program.warnings().len();
    hold(&mut program, "o", 0.2);
    assert_eq!(pages(&program), ["cmdobjectivesgui"]);
    shoot(&mut program, "objectives");
    let page = named(&program, "FearGui::FGHCommandObjectivePage");
    assert!(program.vm.host.screens.at(page).rect.size[1] > 100);
    let failed = failures(&program, earlier);
    assert!(failed.is_empty(), "{failed:#?}");
    let _ = std::fs::remove_dir_all(user);
}
/// The scripts of the game say which part of the data arrived.
#[test]
#[ignore = "requires the first game"]
fn the_bar_grows_while_a_mission_arrives() {
    let (mut program, user) = menu();
    load(&mut program, "Loading");
    for (done, position) in [(0., 0.), (0.5, 37.), (1., 75.)] {
        let call = format!("dataGotBlock(\"PlayerData 1\", {done});");
        program.vm.eval_text(&call);
        let bar = named(&program, "ProgressSlider");
        assert_eq!(program.vm.host.screens.at(bar).position, position);
        shoot(&mut program, &format!("loading-{position}"));
        let text = named(&program, "ProgressText");
        assert!(program.vm.host.screens.at(text).rect.size[1] > 0);
    }
    let _ = std::fs::remove_dir_all(user);
}

/// A Mac with a small screen, which remembers what it was asked for.
struct Desk;
type Shown = (Vec<([i32; 2], bool)>, Vec<usize>);
static SHOWN: std::sync::Mutex<Shown> = std::sync::Mutex::new((Vec::new(), Vec::new()));
impl crate::draw::Platform for Desk {
    fn screen(&self) -> Option<crate::draw::Screen> {
        Some(crate::draw::Screen {
            whole: [2560, 1600],
            open: [2560, 1600],
            sizes: vec![[1280, 800], [2560, 1600], [1680, 1050], [1024, 768]],
        })
    }
    fn set_mode(&self, size: [i32; 2], full: bool) {
        SHOWN.lock().unwrap().0.push((size, full));
    }
    fn set_menu(&self, title: &str, items: &[&str], chosen: usize) {
        assert_eq!((title, items.len()), ("HUD Size", 5));
        SHOWN.lock().unwrap().1.push(chosen);
    }
}
/// Sizes are chosen on the page of the original, and the rest in the menu of
/// the Mac.
#[test]
#[ignore = "requires the first game"]
fn the_window_and_the_hud_have_sizes() {
    const WINDOW: [f32; 2] = [1920., 1200.];
    let modes = || std::mem::take(&mut SHOWN.lock().unwrap().0);
    let marks = || std::mem::take(&mut SHOWN.lock().unwrap().1);
    let (mut program, user) = menu();
    program.vm.platform = &Desk;
    // The settings of a new player want the whole screen with 640x480.
    program.frame(0.02, WINDOW);
    assert_eq!(modes(), [([2560, 1600], true)]);
    assert_eq!(marks(), [0]);
    program.vm.eval_text("AddPlayerConfig(\"Somebody\");");
    host(&mut program);
    program.frame(0., WINDOW);

    // Only the page of the match changes, and the crosshair stays in the middle.
    let page = |program: &Program| program.vm.host.screens.size;
    assert_eq!(page(&program), [768, 480]);
    shoot(&mut program, "hud-large");
    let tell = |program: &mut Program, kind, code, down, x| {
        let event = Event {
            x,
            ..input(kind, "", code, down)
        };
        program.event(event);
    };
    let still = program.frame(0., WINDOW).draws.len();
    tell(&mut program, Kind::Choice, 2, 0, 0.);
    program.frame(0., WINDOW);
    assert_eq!((page(&program), marks()), ([1229, 768], vec![2]));
    for code in [0, 1] {
        tell(&mut program, Kind::Show, code, 1, 0.);
    }
    for _ in 0..51 {
        program.frame(0.02, WINDOW);
        tell(&mut program, Kind::Time, 0, 0, 2.25);
    }
    let meter = &program.vm.host.screens.meter;
    assert_eq!(meter.table[1][1], "20.0");
    let rate = program.vm.global("ConsoleWorld::FrameRate");
    // An average that still knows the faster pictures before.
    assert!(rate.starts_with("50.") && rate.ends_with(" fps"), "{rate}");
    shoot(&mut program, "hud-small");
    tell(&mut program, Kind::Choice, 0, 0, 0.);
    shoot(&mut program, "hud-large-meter");
    for code in [0, 1] {
        tell(&mut program, Kind::Show, code, 0, 0.);
    }
    let after = program.frame(0., WINDOW).draws.len();
    assert!(after.abs_diff(still) < 20, "{still} and then {after} draws");
    tell(&mut program, Kind::Choice, 4, 0, 0.);
    program.frame(0., WINDOW);
    assert_eq!(page(&program), [1920, 1200]);

    // A usual page is as large as before, and the match keeps its size.
    open_settings(&mut program);
    program.frame(0., WINDOW);
    assert_eq!(page(&program), [768, 480]);
    let page = named(&program, "FearGui::FGMenuItem");
    let items = program.vm.host.controls().into_iter();
    let mut items = items.filter(|(_, class, ..)| *class == "FearGui::FGMenuItem");
    let video = items.find(|(id, ..)| {
        let text = &program.vm.host.screens.at(*id).text;
        text.to_lowercase().contains("video")
    });
    click(&mut program, video.map_or(page, |found| found.0));
    shoot(&mut program, "settings-sizes");
    let shown = "Control::getValue(IDCTG_OPTS_VID_RES)";
    assert_eq!(program.vm.eval_text(shown).to_string(), "2560x1600");
    let list = "FGCombo::findEntry(IDCTG_OPTS_VID_RES, \"1680x1050\")";
    assert_eq!(program.vm.eval_text(list).to_string(), "1");
    let choose = format!("FGCombo::setSelected(IDCTG_OPTS_VID_RES, {list});");
    program.vm.eval_text(&choose);
    program.vm.eval_text("OptionsVideo::onApply();");
    program.frame(0., WINDOW);
    assert_eq!(modes(), [([1680, 1050], true)]);
    // The settings are there the next time.
    program.close();
    let mut program = Program::start(&installed(), &user, &[]).unwrap();
    program.vm.platform = &Desk;
    marks();
    program.frame(0., WINDOW);
    assert_eq!(marks(), [4]);
    assert_eq!(modes()[0].0, [1680, 1050]);
    let _ = std::fs::remove_dir_all(user);
}

/// As players of 1999 wrote them: jump again and again while a key is down.
pub(super) const SKI: &str = r#"
function Ski::start() { $Ski::on = true; Ski::jump(); }
function Ski::stop() { $Ski::on = false; }
function Ski::jump()
{
   if(!$Ski::on)
      return;
   postAction(2048, IDACTION_MOVEUP, 1);
   $Ski::count++;
   schedule("Ski::jump();", 0.05);
}
editActionMap("playMap.sae");
bindCommand(keyboard0, make, "space", TO, "Ski::start();");
bindCommand(keyboard0, break, "space", TO, "Ski::stop();");
"#;
/// How often a body leaves the ground while the key is down.
pub(super) fn jumps(heights: &[f32]) -> usize {
    let lowest = |w: &&[f32]| w[1] < w[0] - 0.001 && w[2] > w[1] + 0.001;
    heights.windows(3).filter(lowest).count()
}
#[test]
#[ignore = "requires the first game"]
fn players_can_install_a_script_for_skiing() {
    let user = somebody();
    let folder = user.join("config/ski");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("ski.cs"), SKI).unwrap();
    // A file of a pack doesn't replace one of the game.
    std::fs::write(folder.join("item.cs"), "$wrong = true;").unwrap();
    std::fs::write(folder.join("../autoexec.cs"), r#"exec("ski\\ski.cs");"#).unwrap();
    let mut program = Program::start(&installed(), &user, &[]).unwrap();
    program.advance(0.1);
    program.vm.eval_text("AddPlayerConfig(\"Somebody\");");
    let body = host(&mut program);
    let mut heights = Vec::new();
    program.event(input(Kind::Key, "space", 0, 1));
    for _ in 0..200 {
        program.frame(0.032, [960., 600.]);
        heights.push(program.vm.host.place(body).position[2]);
    }
    program.event(input(Kind::Key, "space", 0, 0));
    wait(&mut program, 0.1);
    assert!(jumps(&heights) >= 2, "{} jumps", jumps(&heights));
    let count = |program: &Program| program.vm.global("Ski::count").parse::<u32>().unwrap();
    let before = count(&program);
    assert!(before > 50, "{before}");
    wait(&mut program, 1.);
    assert_eq!(count(&program), before);
    assert_eq!(&*program.vm.global("wrong"), "");
    let answer = program
        .vm
        .eval_text("postAction(2048, IDACTION_NONSENSE, 1)");
    assert_eq!(answer.to_string(), "False");
    let _ = std::fs::remove_dir_all(user);
}
