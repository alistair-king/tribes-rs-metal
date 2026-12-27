//! Starting without a mission, as a player does.
use super::{
    bases::is_true,
    interface::{click, number},
    play::{ask, ticks},
    scene::shoot,
    *,
};
use crate::engine::sim::scene::{interface_scale, Scene};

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
    let mut vm = boot::boot(
        &crate::mac::Mac,
        &installed(),
        &user.0.join("user"),
        &["-nologin"],
    )
    .unwrap();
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

/// Drag the thumb of a slider to a part of its width.
fn drag(vm: &mut Vm<Sim>, slider: &str, part: f32) {
    let id = number(vm, &format!("{slider}.getId()"));
    let rect = vm.placed(id);
    let y = rect.at[1] + rect.size[1] / 2;
    let at = |part: f32| [rect.at[0] + (rect.size[0] as f32 * part) as i32, y];
    vm.point(at(0.5));
    assert!(vm.press(0, true), "{slider} is out of reach");
    vm.point(at(part));
    vm.press(0, false);
    // Painting is when controls look at their variables.
    shoot(&mut Scene::default(), vm, 1., "sliders");
}

#[test]
#[ignore = "requires the local installer"]
fn sliders_move_one_at_a_time() {
    let user = folder("sliders");
    let mut vm = super::play::start(&user, &["-nologin"]);
    vm.eval_text("LaunchGame(\"HOST\"); $Host::MaxPlayers = 64;");
    ticks(&mut vm, 10);
    if !is_true(&mut vm, "GMH_BotsEnabledTgl.getValue()") {
        let toggle = number(&mut vm, "GMH_BotsEnabledTgl.getId()");
        click(&mut vm, toggle, None);
    }
    let others = "GMH_BotMinSlider.getValue() SPC GMH_BotMaxSlider.getValue()";
    let before = ask::<2>(&mut vm, others);
    for (part, count) in [(1., 16.), (0., 1.)] {
        drag(&mut vm, "GMH_MinCombatantSlider", part);
        assert_eq!(ask(&mut vm, "$Host::BotCount"), [count]);
        let shown = format!("GMH_BotCountText.getValue() $= \"({count})\"");
        assert!(is_true(&mut vm, &shown), "{count}");
        assert_eq!(ask(&mut vm, others), before);
    }
    // The worst bots can't be better than the best ones.
    drag(&mut vm, "GMH_BotMaxSlider", 0.);
    assert_eq!(ask(&mut vm, others), [0., 0.]);

    vm.eval_text(
        "Canvas.pushDialog(OptionsDlg);
         OP_MasterVolumeSlider.setValue(0.8); OP_GuiVolumeSlider.setValue(0.6);",
    );
    ticks(&mut vm, 10);
    let tab = number(&mut vm, "OP_SoundTab.getId()");
    click(&mut vm, tab, None);
    assert!(is_true(&mut vm, "OP_SoundPane.isVisible()"));
    vm.eval_text("OP_MusicVolumeSlider.setActive(true);");
    drag(&mut vm, "OP_MusicVolumeSlider", 0.);
    let volumes = "OP_MusicVolumeSlider.getValue() SPC OP_MasterVolumeSlider.getValue()
                   SPC OP_GuiVolumeSlider.getValue()";
    assert_eq!(ask(&mut vm, volumes), [0., 0.8, 0.6]);
}

/// Choose DEDICATED, start the game and say yes to the warning. The server that
/// then takes over has to run what was chosen.
#[test]
#[ignore = "requires the local installer"]
fn the_menu_starts_a_dedicated_server() {
    let railgun = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mods/railgun");
    for given in [&["-nologin"][..], &["-nologin", "-mod", "railgun"]] {
        let user = folder(&format!("dedicated{}", given.len()));
        copy(&railgun, &user.0.join("user/railgun"));
        let mut vm = super::play::start(&user, given);
        vm.eval_text(
            "LaunchGame(\"HOST\"); $Host::Dedicated = true; $Host::BotCount = 3;
             for ($i = 0; $HostTypeName[$i] !$= \"\"; $i++)
                if ($HostTypeName[$i] $= Hunters) GMH_MissionType.setSelected($i);
             GMH_MissionType.onSelect(GMH_MissionType.getSelected(), Hunters);",
        );
        ticks(&mut vm, 10);
        if !is_true(&mut vm, "GMH_BotsEnabledTgl.getValue()") {
            let toggle = number(&mut vm, "GMH_BotsEnabledTgl.getId()");
            click(&mut vm, toggle, None);
        }
        vm.eval_text(
            "for ($i = 0; $i < GMH_MissionList.rowCount(); $i++) {
                $id = GMH_MissionList.getRowId($i);
                if ($HostMissionFile[$id] $= DustToDust) GMH_MissionList.setSelectedById($id);
             }",
        );
        ticks(&mut vm, 4);
        for button in ["GMH_StartGameBtn", "MBYesNoButtonYes"] {
            assert!(!vm.host.quit);
            let id = number(&mut vm, &format!("{button}.getId()"));
            click(&mut vm, id, None);
            ticks(&mut vm, 4);
        }
        assert!(vm.host.quit);
        let options = vm.host.successor.take().expect("a server");
        drop(vm);
        let options: Vec<_> = options.iter().map(String::as_str).collect();
        let mut server = boot::boot(
            &crate::mac::Mac,
            &installed(),
            &user.0.join("user"),
            &options,
        )
        .unwrap();
        boot::run(&mut server, 5000);
        let runs = "return $CurrentMission SPC $CurrentMissionType SPC $missionRunning
            SPC $Host::Dedicated SPC ClientGroup.getCount() SPC isObject(RailgunImage);";
        let modded = given.len() - 1;
        let expected = format!("DustToDust Hunters 1 1 3 {}", modded / 2);
        assert_eq!(&*server.eval_text(runs), expected, "{options:?}");
    }
}

/// The first picture asks the window for the size and the screen of the
/// settings.
#[test]
#[ignore = "requires the local installer"]
fn the_settings_decide_about_the_screen() {
    let user = folder("screen");
    let prefs = user.0.join("user/base/prefs");
    std::fs::create_dir_all(&prefs).unwrap();
    let start = |settings: &str, option: &str| {
        let own = "$pref::AcceptedEULA = true; $pref::SkipIntro = true;";
        std::fs::write(prefs.join("clientPrefs.cs"), format!("{own}{settings}")).unwrap();
        let mut vm = boot::boot(
            &crate::mac::Mac,
            &installed(),
            &user.0.join("user"),
            &["-nologin", option],
        )
        .unwrap();
        let mode = vm.new_mode().unwrap();
        (vm, mode)
    };
    let unknown = "$pref::Video::resolution = \"641 481 32\"; $pref::Video::fullScreen = 1;";
    let (mut vm, most) = start(unknown, "-f");
    let list = vm.eval_text("return getResolutionList(OpenGL);");
    let sizes: Vec<_> = list.split('\t').collect();
    let text = |size: [i32; 2]| format!("{} {} 32", size[0], size[1]);
    assert!(most.full);
    assert_eq!(text(most.size), *sizes.last().unwrap());
    let (_, window) = start(unknown, "-w");
    assert!(!window.full && sizes.contains(&&*text(window.size)));
    let known = format!(
        "$pref::Video::resolution = \"{}\"; $pref::Video::fullScreen = 1;",
        sizes[0]
    );
    let (mut vm, least) = start(&known, "-f");
    assert_eq!((text(least.size), least.full), (sizes[0].into(), true));

    // The settings offer the same, and a click on APPLY changes it.
    boot::run(&mut vm, 1000);
    vm.eval_text(
        "Canvas.pushDialog(OptionsDlg); OP_VideoTab.setValue(true); OP_VideoPane.setVisible(true);",
    );
    vm.eval_text("OP_ResMenu.setSelected(1); OptionsDlg.applyGraphicChanges();");
    assert_eq!(text(vm.new_mode().unwrap().size), sizes[1]);
    assert!(!is_true(&mut vm, "OP_BPPMenu.isVisible()"));

    let mut scale = |choice: u32, size| {
        vm.eval_text(&format!("OP_InterfaceMenu.setSelected({choice}); OP_InterfaceMenu.onSelect({choice}, OP_InterfaceMenu.getText());"));
        interface_scale(&vm, size)
    };
    let retina = [3456., 2170.];
    assert_eq!([0, 1, 2].map(|i| scale(i, retina)), [3., 2., 4.]);
    // There is always room for the original's smallest screen.
    assert_eq!([0, 1, 2].map(|i| scale(i, [960., 600.])), [1., 1., 1.]);
    super::scene::picture(&mut vm, "video-settings");
}
