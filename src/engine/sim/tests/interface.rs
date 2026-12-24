//! The stock interface, used with mouse and keyboard as a player would.
use super::{
    bases::is_true,
    play::{join, ticks},
    scene::picture,
    *,
};

/// Starting with `-host` leaves the player without a name.
fn named(name: &str) -> (Vm<Sim>, Folder) {
    let (mut vm, user) = join(name);
    vm.eval_text("LocalClientConnection.name = addTaggedString(Tester);");
    (vm, user)
}
/// Click the middle of a control, or a place in it.
fn click(vm: &mut Vm<Sim>, id: u32, place: Option<[i32; 2]>) {
    let rect = vm.placed(id);
    let place = place.unwrap_or(rect.size.map(|n| n / 2));
    vm.point([rect.at[0] + place[0], rect.at[1] + place[1]]);
    assert!(vm.press(0, true), "{id} is out of reach");
    vm.press(0, false);
}
fn number(vm: &mut Vm<Sim>, code: &str) -> u32 {
    let text = vm.eval_text(&format!("return {code};"));
    text.parse().unwrap_or_else(|_| panic!("{code} is {text}"))
}
/// Press a key as `Play` does: the interface comes first.
fn key(vm: &mut Vm<Sim>, action: &str) {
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
    picture(&mut vm, "inventory");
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
