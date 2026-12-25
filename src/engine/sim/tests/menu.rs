//! Starting without a mission, as a player does.
use super::{
    bases::is_true,
    interface::{click, number},
    play::ticks,
    scene::shoot,
    *,
};
use crate::engine::sim::scene::Scene;

#[test]
#[ignore = "requires the local installer"]
fn a_player_hosts_from_the_menu() {
    let user = folder("menu");
    let prefs = user.0.join("user/base/prefs");
    std::fs::create_dir_all(&prefs).unwrap();
    std::fs::write(
        prefs.join("clientPrefs.cs"),
        "$pref::AcceptedEULA = true; $pref::SkipIntro = true;\n\
         $pref::Player0 = \"Tester\\tHuman Male\\tbeagle\\tMale1\\t1\";\n\
         $pref::Player::Count = 1; $pref::Player::Current = 0;\n",
    )
    .unwrap();
    let mut vm = boot::boot(&installed(), &user.0.join("user"), &["-nologin"]).unwrap();
    boot::run(&mut vm, 1000);
    let mut scene = Scene::default();
    let mut show = |vm: &mut Vm<Sim>, name| {
        shoot(&mut scene, vm, 1., name);
        ticks(vm, 4);
    };
    show(&mut vm, "menu-1");
    assert!(is_true(
        &mut vm,
        "Canvas.getContent() == TrainingGui.getId()"
    ));
    // The second tab of the launch bar, then the one for hosting.
    let bar = number(&mut vm, "LaunchTabView.getId()");
    let second = vm.placed(bar).size[0] / 4;
    click(&mut vm, bar, Some([second, 12]));
    show(&mut vm, "menu-2");
    assert!(is_true(&mut vm, "Canvas.getContent() == GameGui.getId()"));
    let tabs = number(&mut vm, "GM_TabView.getId()");
    click(&mut vm, tabs, Some([200, 12]));
    show(&mut vm, "menu-3");
    assert!(is_true(&mut vm, "GM_HostPane.isVisible()"));
    let start = number(&mut vm, "GMH_StartGameBtn.getId()");
    click(&mut vm, start, None);
    ticks(&mut vm, 60);
    show(&mut vm, "menu-4");
    assert!(is_true(&mut vm, "$missionRunning"));
}
