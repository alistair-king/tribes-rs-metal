//! The stock interface, used with mouse and keyboard as a player would.
use super::{
    bases::is_true,
    play::{join, ticks},
    scene::{picture, shoot},
    *,
};
use crate::{
    draw::{Event, Game, Kind, Picture},
    play::Play,
    sim::scene::Scene,
};

/// Starting with `-host` leaves the player without a name.
fn named(name: &str) -> (Vm<Sim>, Folder) {
    let (mut vm, user) = join(name);
    vm.eval_text("LocalClientConnection.name = addTaggedString(Tester);");
    (vm, user)
}
/// Click the middle of a control, or a place in it.
pub(super) fn click(vm: &mut Vm<Sim>, id: u32, place: Option<[i32; 2]>) {
    let rect = vm.placed(id);
    let place = place.unwrap_or(rect.size.map(|n| n / 2));
    vm.point([rect.at[0] + place[0], rect.at[1] + place[1]]);
    assert!(vm.press(0, true), "{id} is out of reach");
    vm.press(0, false);
}
pub(super) fn number(vm: &mut Vm<Sim>, code: &str) -> u32 {
    let text = vm.eval_text(&format!("return {code};"));
    text.parse().unwrap_or_else(|_| panic!("{code} is {text}"))
}
/// Press a key as `Play` does: the interface comes first.
pub(super) fn key(vm: &mut Vm<Sim>, action: &str) {
    if !vm.key(action) {
        vm.input("keyboard", action, 1.);
        vm.input("keyboard", action, 0.);
    }
}

#[test]
#[ignore = "requires the local installer"]
fn the_player_changes_equipment() {
    let (mut vm, _user) = join("inventory-screen");
    key(&mut vm, "numpadenter");
    ticks(&mut vm, 8);
    let first = picture(&mut vm, "inventory");
    // It also appears when it opens again.
    key(&mut vm, "numpadenter");
    ticks(&mut vm, 8);
    let closed = picture(&mut vm, "inventory-closed");
    key(&mut vm, "numpadenter");
    ticks(&mut vm, 8);
    let again = picture(&mut vm, "inventory-again");
    let middle = |p: &Picture| {
        let row = (p.height / 2 * p.width) as usize * 4;
        p.pixels[row..row + p.width as usize * 4].to_vec()
    };
    let changed = |a: &Picture, b: &Picture| {
        let (a, b) = (middle(a), middle(b));
        a.iter()
            .zip(&b)
            .filter(|(a, b)| a.abs_diff(**b) > 24)
            .count()
    };
    assert!(changed(&closed, &again) > 4 * changed(&first, &again).max(100));
    let armor = "$Hud['inventoryScreen'].data[0, 1]";
    let id = number(&mut vm, armor);
    check(&mut vm, &[(&format!("return {armor}.getText();"), "Scout")]);
    click(&mut vm, id, None);
    picture(&mut vm, "inventory-open");
    // The first row of the open list.
    let height = vm.placed(id).size[1];
    let [x, y] = vm.placed(id).at;
    vm.point([x + 40, y + height + 12]);
    vm.press(0, true);
    vm.press(0, false);
    ticks(&mut vm, 8);
    let chosen = vm.eval_text(&format!("return {armor}.getText();"));
    assert!(&*chosen != "Scout" && !chosen.is_empty(), "{chosen}");
    check(
        &mut vm,
        &[("return LocalClientConnection.favorites[0];", &chosen)],
    );
}

/// Saving with the button and with the return key. The names are still there
/// when the screen opens again, and so is the page of the list.
#[test]
#[ignore = "requires the local installer"]
fn equipment_gets_another_name() {
    let (mut vm, _user) = join("inventory-names");
    let open = |vm: &mut Vm<Sim>| {
        key(vm, "numpadenter");
        ticks(vm, 8);
    };
    let part = |a, b| format!("$Hud['inventoryScreen'].staticData[{a}, {b}]");
    let tab = |vm: &mut Vm<Sim>, i| {
        let id = number(vm, &part(0, i));
        vm.button_text(id).to_string()
    };
    open(&mut vm);
    for (i, name, saves) in [(1, "First", "button"), (3, "Third", "button")] {
        let id = number(&mut vm, &part(0, i));
        click(&mut vm, id, None);
        ticks(&mut vm, 8);
        let id = number(&mut vm, &part(1, 1));
        click(&mut vm, id, None);
        key(&mut vm, "end");
        for _ in 0..16 {
            key(&mut vm, "backspace");
        }
        for letter in name.chars() {
            assert!(vm.typed(letter));
        }
        if saves == "button" {
            let id = number(&mut vm, &part(1, 0));
            click(&mut vm, id, None);
        } else {
            key(&mut vm, "return");
        }
        ticks(&mut vm, 8);
        let saved = format!("return $pref::FavNames[{}];", i - 1);
        check(&mut vm, &[(&*saved, name)]);
        assert_eq!(tab(&mut vm, i), name.to_uppercase());
    }
    open(&mut vm);
    assert!(!is_true(&mut vm, "InventoryScreen.isAwake()"));
    open(&mut vm);
    assert_eq!([tab(&mut vm, 1), tab(&mut vm, 3)], ["FIRST", "THIRD"]);

    vm.eval_text(
        "$Hud['inventoryScreen'].staticData[0, 0].onSelect(1, \"Favorites 11 - 20\", true);",
    );
    let second = tab(&mut vm, 1);
    assert_ne!(second, "FIRST");
    open(&mut vm);
    open(&mut vm);
    assert_eq!(tab(&mut vm, 1), second);
}

#[test]
#[ignore = "requires the local installer"]
fn the_player_writes_a_message() {
    let (mut vm, _user) = named("chat");
    let count = number(&mut vm, "HudMessageVector.getNumLines()");
    key(&mut vm, "u");
    assert!(is_true(&mut vm, "MessageHud.isVisible()"));
    for letter in "Hullo ".chars() {
        assert!(vm.typed(letter));
    }
    // Put right what went wrong.
    for _ in 0.."ullo ".len() {
        key(&mut vm, "backspace");
    }
    for letter in "ello all".chars() {
        assert!(vm.typed(letter));
    }
    picture(&mut vm, "typing");
    key(&mut vm, "return");
    ticks(&mut vm, 4);
    assert!(!vm.typed('x'), "the box is closed");
    let line = vm.eval_text(&format!("return HudMessageVector.getLineText({count});"));
    assert!(
        line.contains("Tester") && line.ends_with("Hello all"),
        "{line}"
    );
}

#[test]
#[ignore = "requires the local installer"]
fn scores_have_the_players_name() {
    let (mut vm, _user) = named("scores");
    key(&mut vm, "f2");
    ticks(&mut vm, 8);
    picture(&mut vm, "score");
    let line = vm.eval_text("return $Hud['scoreScreen'].data[0, 0].getValue();");
    assert!(line.contains("Tester"), "{line}");
}

#[test]
#[ignore = "requires the local installer"]
fn the_launch_menu_has_words() {
    let (mut vm, _user) = join("launch-menu");
    vm.eval_text(
        "function LaunchToolbarMenu::onSelect(%this, %id, %text) { $picked = %id SPC %text; }
        Canvas.setContent(GameGui);",
    );
    let menu = number(&mut vm, "LaunchToolbarMenu.getId()");
    // The first picture sets the size of the screen.
    picture(&mut vm, "launch-menu");
    click(&mut vm, menu, None);
    picture(&mut vm, "launch-menu");
    // The list lies above, and its last row is the way out.
    click(&mut vm, menu, Some([20, -12]));
    assert_eq!(&*vm.global("picked"), "9 QUIT");
}

/// Every stock screen draws, though not all of them have something to show.
#[test]
#[ignore = "requires the local installer"]
fn all_screens_draw() {
    let (mut vm, _user) = join("screens");
    let screens = [
        "GameGui",
        "LobbyGui",
        "DebriefGui",
        "ChatGui",
        "EmailGui",
        "LoadingGui",
        "TribeAndWarriorBrowserGui",
        "TrainingGui",
        "OptionsDlg",
        "RemapDlg",
        "PickTeamDlg",
        "FilterEditDlg",
        "CreditsGui",
        "RecordingsDlg",
        "CommanderMapGui",
        "MessageBoxYesNoDlg",
        "ConsoleDlg",
    ];
    for name in screens {
        assert!(is_true(&mut vm, &format!("isObject({name})")), "{name}");
        vm.eval_text(&format!("Canvas.setContent({name});"));
        ticks(&mut vm, 2);
        picture(&mut vm, &format!("screen-{name}"));
        // Close what its script opened as well.
        vm.eval_text("for ($i = 0; $i < 8; $i++) Canvas.popDialog();");
    }
}

/// Number of the target of an object, as scripts know it.
fn target(vm: &mut Vm<Sim>, object: &str) -> u32 {
    number(vm, &format!("{object}.getTarget()"))
}
#[test]
#[ignore = "requires the local installer"]
fn the_command_map_shows_and_commands() {
    let (mut vm, _user) = named("command-map");
    key(&mut vm, "c");
    ticks(&mut vm, 12);
    assert!(is_true(&mut vm, "CommanderMapGui.open"));
    picture(&mut vm, "map");
    let own = target(&mut vm, "LocalClientConnection.player");
    assert_eq!(number(&mut vm, "CommanderTree.getNumTargets(Clients)"), 1);
    assert_eq!(number(&mut vm, "CommanderTree.getTarget(Clients, 0)"), own);
    assert!(number(&mut vm, "CommanderTree.getNumTargets(Support)") > 5);
    // The map selects what the player controls when it opens.
    let chosen = "CommanderTree.getSelectedTarget(Clients, 0)";
    assert_eq!(number(&mut vm, chosen), own);

    // A right click on the ground offers a waypoint there.
    let map = number(&mut vm, "nameToID(CommanderMap)");
    let rect = vm.placed(map);
    let ground = [rect.at[0] + 60, rect.at[1] + rect.size[1] / 2];
    right_click(&mut vm, ground);
    assert!(is_true(&mut vm, "CMContextPopup.visible"));
    picture(&mut vm, "map-command");
    key(&mut vm, "w");
    ticks(&mut vm, 1);
    let waypoints = "CommanderTree.getNumTargets(Waypoints)";
    assert_eq!(number(&mut vm, waypoints), 1);
    picture(&mut vm, "map-waypoint");
    // The same place now has the waypoint, which can go again.
    right_click(&mut vm, ground);
    key(&mut vm, "d");
    ticks(&mut vm, 1);
    assert_eq!(number(&mut vm, waypoints), 0);

    // The small window shows a player from behind.
    vm.eval_text(&format!(
        "CommanderMapGui.openCameraControl(true); CommanderTV.watchTarget({own});"
    ));
    ticks(&mut vm, 4);
    assert!(is_true(&mut vm, "CommanderTV.attached"));
    picture(&mut vm, "map-camera");

    // Without shift, a click on nothing selects nothing.
    vm.point(ground);
    vm.press(0, true);
    vm.press(0, false);
    assert_eq!(
        number(&mut vm, "CommanderTree.getNumSelectedTargets(Clients)"),
        0
    );
    // The view gets closer for as long as the key is down.
    vm.eval_text("CommanderMap.followLastSelected(); CommanderMap.cameraMove(in, true);");
    let mut scene = Scene::default();
    for _ in 0..12 {
        scene.draw(&mut vm, 1., [1280., 800.], 0.1);
    }
    vm.eval_text("CommanderMap.cameraMove(in, false);");
    picture(&mut vm, "map-close");
    key(&mut vm, "escape");
    ticks(&mut vm, 4);
    assert!(!is_true(&mut vm, "CommanderMapGui.open"));
}
fn right_click(vm: &mut Vm<Sim>, at: [i32; 2]) {
    vm.point(at);
    vm.press(1, true);
    vm.press(1, false);
    ticks(vm, 1);
}
#[test]
#[ignore = "requires the local installer"]
fn tasks_reach_the_player_and_end() {
    let (mut vm, _user) = named("tasks");
    vm.eval_text(
        "$me = LocalClientConnection; $me.setTargetId(-1);
         $me.setTargetPos(vectorAdd($me.player.position, vectorScale($me.player.getMuzzleVector(0), 60)));
         package Count {
            function ClientTarget::onAdd(%this, %type) { $added = %type; $goal = %this; }
            function ClientTarget::onDie(%this, %type) { $died = %type; }
         };
         activatePackage(Count);
         $me.sendTargetTo($me, true); $goal.setText(\"Over here\");",
    );
    ticks(&mut vm, 4);
    let marked = picture(&mut vm, "task");
    vm.eval_text("navHud.setMarkerTypeVisible(AssignedTask, false);");
    let hidden = picture(&mut vm, "task-hidden");
    assert!(marked.pixels != hidden.pixels);
    check(&mut vm, &[("return $added;", "AssignedTask")]);
    assert!(number(&mut vm, "$goal.getTargetId()") >= 512);
    vm.eval_text("removeClientTargetType($me, \"AssignedTask\");");
    check(&mut vm, &[("return $died;", "AssignedTask")]);
    assert!(!is_true(&mut vm, "isObject($goal)"));
    // Nobody accepts this one, so it goes away.
    vm.eval_text("$me.sendTargetTo($me, false); $goal.addPotentialTask(); $died = \"\";");
    check(&mut vm, &[("return $added;", "PotentialTask")]);
    ticks(&mut vm, 32 * 40);
    check(&mut vm, &[("return $died;", "PotentialTask")]);
}
#[test]
#[ignore = "requires the local installer"]
fn a_menu_shows_the_warrior() {
    let (mut vm, _user) = named("warrior");
    vm.eval_text(
        "Canvas.setContent(TribeAndWarriorBrowserGui);
         new GuiPlayerView(View) { profile = GuiDefaultProfile; extent = \"300 400\"; };
         Canvas.pushDialog(View); View.setModel(\"heavy_male\", \"swolf\");",
    );
    let heavy = picture(&mut vm, "warrior-heavy");
    vm.eval_text("View.setModel(\"bioderm_light\", \"base\");");
    let light = picture(&mut vm, "warrior-light");
    assert!(heavy.pixels != light.pixels);
}

/// Bind another key in the options, save that and load it again.
#[test]
#[ignore = "requires the local installer"]
fn a_new_key_is_kept() {
    let (mut vm, _user) = named("remap");
    vm.eval_text(
        "RemapInputCtrl.mode = \"move\";
         $i = findRemapCmdIndex(\"jump\"); RemapInputCtrl.index = $i;
         Canvas.pushDialog(RemapDlg);",
    );
    assert!(vm.capture("keyboard", "lshift", true), "waits for more");
    assert!(is_true(&mut vm, "RemapInputCtrl.isAwake()"));
    assert!(vm.capture("keyboard", "shift f9", true));
    let bound = "return moveMap.getCommand(keyboard, \"shift f9\");";
    check(
        &mut vm,
        &[
            (bound, "jump"),
            // The old key is free, and the settings show the new one.
            ("return moveMap.getCommand(keyboard, space);", ""),
            ("return moveMap.getBinding(jump);", "keyboard\tshift f9"),
            ("return getField(buildFullMapString($i), 1);", "shift f9"),
        ],
    );
    assert!(!vm.capture("keyboard", "k", true), "the dialog is closed");
    vm.eval_text(
        "moveMap.bind(mouse, yaxis, \"SI\", 0.5, pitch);
         moveMap.bindCmd(keyboard, f11, \"$a = \\\"b\\\";\", \"\");
         saveMapFile(\"mine\");",
    );
    let file = "isMapFile(\"prefs/mine.cs\")";
    assert!(is_true(&mut vm, file));
    vm.eval_text("moveMap.clearMap(); exec(\"prefs/mine.cs\");");
    check(
        &mut vm,
        &[
            (bound, "jump"),
            (
                "return moveMap.getScale(mouse, yaxis) SPC moveMap.isInverted(mouse, yaxis);",
                "0.5 1",
            ),
            ("return moveMap.getCommand(keyboard, f11);", "$a = \"b\";"),
        ],
    );
}
#[test]
#[ignore = "requires the local installer"]
fn the_view_zooms() {
    let (mut vm, _user) = named("zoom");
    vm.eval_text("setZoomSpeed(100); setFov(45);");
    let mut scene = Scene::default();
    let mut angle = |vm: &mut Vm<Sim>, seconds| {
        scene.draw(vm, 1., [640., 400.], seconds);
        vm.eval_text("return $cameraFov;").parse::<f32>().unwrap()
    };
    let start = angle(&mut vm, 0.);
    assert!(start > 80., "{start}");
    assert!((angle(&mut vm, 0.01) - (start - 9.)).abs() < 0.1);
    assert_eq!(angle(&mut vm, 1.), 45.);
}
#[test]
#[ignore = "requires the local installer"]
fn the_console_key_opens_a_console_that_shows_the_frame_rate() {
    let (vm, _folder) = super::play::join("console-key");
    let mut play = Play::new(vm);
    let tap = |play: &mut Play| {
        for down in [1, 0] {
            play.event(Event {
                kind: Kind::Key,
                name: "grave",
                code: 50,
                down,
                modifiers: 0,
                x: 0.,
                y: 0.,
            });
        }
    };
    let open = "$ConsoleActive && ConsoleDlg.isAwake()";
    tap(&mut play);
    assert!(is_true(&mut play.vm, open));
    let entry = number(&mut play.vm, "ConsoleEntry.getId()");
    click(&mut play.vm, entry, None);
    play.vm.eval_text(
        "ConsoleEntry.setValue(\"metricsMain.setVisible(true);\"); ConsoleEntry::eval();",
    );
    // The same key closes it, even from the entry field.
    tap(&mut play);
    assert!(!is_true(&mut play.vm, open));
    assert!(is_true(&mut play.vm, "metricsMain.isVisible()"));
    for _ in 0..30 {
        play.frame(0.02, [1280., 800.]);
    }
    assert_eq!(&*play.vm.global("fps::real"), "50.0");
    shoot(&mut Scene::default(), &mut play.vm, 1., "frame-rate");
}
/// More pictures a second must not make anyone faster.
#[test]
#[ignore = "requires the local installer"]
fn movement_does_not_depend_on_the_frame_rate() {
    // From some milliseconds on: a key (or a turn of the mouse), and how far.
    let moves = [
        (320, "e", 1.),
        (960, "", 200.),
        (1600, "space", 1.),
        (2240, "space", 0.),
        (3200, "", -500.),
        (4800, "e", 0.),
    ];
    let walk = |rate: f64| {
        let (vm, _folder) = super::play::join(&format!("rate-{rate}"));
        let mut play = Play::new(vm);
        play.ask("$from = LocalClientConnection.player.getTransform();");
        let start = play.vm.host.time;
        let mut left = moves.iter().peekable();
        while play.vm.host.time - start < 6400 {
            let now = play.vm.host.time - start;
            while let Some((_, name, far)) = left.next_if(|m| m.0 <= now) {
                let kind = if name.is_empty() {
                    Kind::Motion
                } else {
                    Kind::Key
                };
                play.event(Event {
                    kind,
                    name,
                    code: name.len().max(1) as u32,
                    down: (*far > 0.).into(),
                    modifiers: 0,
                    x: *far,
                    y: 0.,
                });
            }
            play.frame(1. / rate, [640., 400.]);
        }
        let player = "LocalClientConnection.player";
        let place = format!("return {player}.getTransform() SPC {player}.getVelocity();");
        let far = play.ask(&format!(
            "return vectorDist($from, {player}.getTransform());"
        ));
        assert!(far.parse::<f32>().unwrap() > 5., "{far}");
        (play.vm.host.time - start, play.ask(&place))
    };
    let slow = walk(60.);
    assert_eq!(slow, walk(120.));
    assert_eq!(slow, walk(144.));
}
/// The menu of the Mac sends this. Nothing that scripts know may change.
#[test]
#[ignore = "requires the local installer"]
fn the_mac_menu_shows_the_frame_rate_and_times() {
    let (vm, _folder) = super::play::join("rate");
    let mut play = Play::new(vm);
    let state = "Canvas.getContent() SPC Canvas.getCount() SPC Canvas.isCursorOn()";
    let before = play.vm.eval_text(state);
    for _ in 0..30 {
        play.frame(0.02, [1280., 800.]);
    }
    let without = play.frame(0., [1280., 800.]).draws.len();
    assert!(play.frame(0., [1280., 800.]).capture_mouse);
    let send = |play: &mut Play, kind, code, down, x| {
        play.event(Event {
            kind,
            name: "",
            code,
            down,
            modifiers: 0,
            x,
            y: 0.,
        });
    };
    let choose = |play: &mut Play, down| {
        for code in [0, 1] {
            send(play, Kind::Show, code, down, 0.);
        }
    };
    choose(&mut play, 1);
    assert!(play.frame(0., [1280., 800.]).draws.len() > without);
    assert_eq!(play.vm.eval_text(state), before);
    choose(&mut play, 0);
    assert_eq!(play.frame(0., [1280., 800.]).draws.len(), without);
    choose(&mut play, 1);
    for i in 0..51 {
        play.frame(0.02, [1280., 800.]);
        for (code, time) in [(0, 2.25), (1, 3.5)] {
            let slow = if i == 7 { 10. } else { 0. };
            send(&mut play, Kind::Time, code, 0, time + slow);
        }
    }
    assert_eq!(play.vm.host.frame_times[3][2], "13.5");
    shoot(&mut Scene::default(), &mut play.vm, 0., "rate-game");
    play.vm.eval_text("Canvas.setContent(LaunchGui);");
    shoot(&mut Scene::default(), &mut play.vm, 0., "rate-menu");
}

/// The scripts save what the player changed when the game ends.
#[test]
#[ignore = "requires the local installer"]
fn leaving_the_game_saves_the_settings() {
    let user = folder("leave");
    let mut vm = super::mirror::viewer(&user);
    vm.eval_text("$pref::fromTheTest = 5;");
    crate::play::Play::new(vm).close();
    let file = user.0.join("user/base/prefs/clientPrefs.cs");
    let settings = std::fs::read_to_string(file).unwrap().to_lowercase();
    assert!(settings.contains("$pref::fromthetest = 5;"), "{settings}");
}
