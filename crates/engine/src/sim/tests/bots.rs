//! Computer players that the stock scripts direct.
use crate::nav::Graph;

use super::{
    bases::{is_true, join, join_mode},
    folder,
    interface::{click, number},
    play::{ask, host_mode, press, ticks, wait_for_match},
};

/// Bots that only do what a test asks for.
pub(super) const PUPPETS: &str = "
    function puppet(%name, %team, %place) {
       %b = aiConnect(%name, %team, 0.8, true);
       cancel(%b.objectiveThread); %b.clearTasks(); %b.stop(); %b.clearStep();
       %b.player.setTransform(%place); %b.player.setVelocity(\"0 0 0\");
       return %b;
    }
    function front(%object, %far) {
       return vectorAdd(%object.getPosition(),
          vectorScale(%object.getForwardVector(), %far));
    }
    AISystemEnabled(true);";

/// Seconds of play until something is so.
fn seconds_until(vm: &mut crate::vm::Vm<super::Sim>, most: usize, what: &str) -> usize {
    for second in 0..most {
        if is_true(vm, what) {
            return second;
        }
        ticks(vm, 31);
    }
    vm.eval_text(TELL);
    let tasks = vm.eval_text("return everyone();");
    panic!("not after {most} seconds: {what}; {tasks}");
}
const TELL: &str = "function everyone() {
           for (%i = 0; %i < ClientGroup.getCount(); %i++) {
              %c = ClientGroup.getObject(%i);
              %all = %all NL %c.nameBase SPC %c.team SPC %c.getTaskName()
                 SPC %c.objective.description SPC %c.getStepName() SPC %c.player.getState()
                 SPC %c.player.getPosition() SPC %c.player.getDamagePercent()
                 SPC %c.player.getMountedImage(0).getName() SPC %c.deaths;
           }
           return %all;
         }";

#[test]
#[ignore = "requires the local installer"]
fn bots_find_their_way_through_a_base() {
    // Rooms, stairs, a shaft to jet up and an outside between them. Stations
    // look at the wall behind them.
    for mission in ["Katabatic", "Sanctuary"] {
        let (mut vm, _user) = join(&format!("ways{mission}"), mission);
        vm.eval_text(PUPPETS);
        vm.eval_text(
            "$flag = $TeamFlag[1].getPosition();
             $station = front(first(StationInventory, 1), -2.5);
             $down = puppet(Down, 1, $flag); $down.stepMove($station, 0.5);
             $up = puppet(Up, 1, $station); $up.stepMove($flag, 0.5);",
        );
        assert!(is_true(&mut vm, "AIGetPathDistance($flag, $station) > 30"));
        // One can jump past its goal while the other is still on the way.
        vm.eval_text(
            "function watch() {
                $there[0] |= vectorDist($down.player.getPosition(), $station) < 2.5;
                $there[1] |= vectorDist($up.player.getPosition(), $flag) < 2.5;
                schedule(100, 0, watch);
             }
             watch();",
        );
        seconds_until(&mut vm, 60, "$there[0] && $there[1]");
    }
}

#[test]
#[ignore = "requires the local installer"]
fn bots_fight_each_other() {
    // About one duel in ten drags on, so one alone says little.
    let duel = |later: u32| {
        let (mut vm, _user) = join(&format!("duel{later}"), "Katabatic");
        vm.eval_text(PUPPETS);
        vm.eval_text(
            "$a = puppet(A, 1, \"0 0 150\"); $b = puppet(B, 2, \"30 0 150\");
             function deaths() { return $a.deaths + $b.deaths; }",
        );
        // Another start makes another duel.
        ticks(&mut vm, 100 + later);
        vm.eval_text("$a.stepEngage($b); $b.stepEngage($a);");
        (0..180).any(|_| {
            ticks(&mut vm, 31);
            is_true(&mut vm, "deaths() > 0")
        })
    };
    let ended = std::thread::scope(|scope| {
        let duels = [1, 2, 3, 4, 5].map(|n| scope.spawn(move || duel(n)));
        duels.map(|duel| duel.join().unwrap())
    });
    assert!(
        ended.iter().filter(|ended| **ended).count() > 2,
        "{ended:?}"
    );
}

#[test]
#[ignore = "requires the local installer"]
fn stock_bots_play_for_the_flag() {
    let (mut vm, _user) = join("match", "Katabatic");
    vm.eval_text("aiConnectMultiple(6, 0.7, 0.9, -1); AISystemEnabled(true);");
    ticks(&mut vm, 300);
    vm.eval_text(
        "function idle() {
           for (%i = 0; %i < ClientGroup.getCount(); %i++) {
              %c = ClientGroup.getObject(%i);
              if (%c.isAIControlled() && !isObject(%c.objective)) %n++;
           }
           return %n + 0;
         }",
    );
    let [bots, idle] = ask(&mut vm, "ClientGroup.getCount() - 1 SPC idle()");
    assert_eq!([bots, idle], [6., 0.]);
    seconds_until(&mut vm, 180, "$TeamScore[1] + $TeamScore[2] > 0");
}

#[test]
#[ignore = "requires the local installer"]
fn a_bot_repairs_a_generator() {
    let (mut vm, _user) = join("mend", "Katabatic");
    vm.eval_text(
        "aiConnectMultiple(4, 0.7, 0.9, 1); AISystemEnabled(true);
         $main = first(GeneratorLarge, 1); $main.setDamageLevel(1.2);
         // Four bots have more urgent things to do otherwise.
         function urge() {
            for (%i = 0; %i < $ObjectiveQ[1].getCount(); %i++) {
               %o = $ObjectiveQ[1].getObject(%i);
               if (%o.getName() $= AIORepairObject && %o.targetObjectId == $main)
                  %o.weightLevel1 = 5500;
            }
         }
         urge();",
    );
    let [hurt] = ask(&mut vm, "$main.getDamageLevel()");
    assert!(hurt > 1.);
    seconds_until(&mut vm, 180, "$main.getDamageLevel() < 0.1");
}

#[test]
#[ignore = "requires the local installer"]
fn every_navigation_file_can_be_read() {
    let (vm, _user) = join("graphs", "Katabatic");
    let names = "Abominable AgentsOfFortune BeggarsRun Casern_Cavite DustToDust
        Equinox Escalade Fracas Gauntlet Insalubria Invictus Katabatic Minotaur
        Respite RiverDance Sanctuary SunDried Talus Tombstone Training1 Training2
        Training3 Training4 Training5 Underhill Whiteout";
    for name in names.split_whitespace() {
        let bytes = vm.files.read(&format!("terrains/{name}.nav")).unwrap();
        let graph = Graph::read(&bytes, 8., &vec![0.; 256 * 256]).unwrap();
        assert!(graph.cells() > 100, "{name}");
    }
}

const COUNT: &str = "
    function bots() {
       for (%i = 0; %i < ClientGroup.getCount(); %i++)
          %n += ClientGroup.getObject(%i).isAIControlled();
       return %n + 0;
    }
    function kills() {
       for (%i = 0; %i < ClientGroup.getCount(); %i++)
          %n += ClientGroup.getObject(%i).kills;
       return %n + 0;
    }";

#[test]
#[ignore = "requires the local installer"]
fn an_option_starts_a_game_against_bots() {
    let user = folder("option");
    let mut vm = host_mode(&user, "DustToDust", "Hunters", &["-bot", "3"]);
    // One game in many takes long.
    vm.seed_random(2);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    vm.eval_text(COUNT);
    assert_eq!(ask(&mut vm, "bots() SPC ClientGroup.getCount()"), [3., 4.]);
    seconds_until(&mut vm, 240, "kills() > 0");

    // The settings may ask for bots. This map has no ways for them.
    for (mission, count) in [("DustToDust", "0"), ("Rimehold", "3")] {
        let user = folder(&format!("option{mission}"));
        let mut vm = host_mode(&user, mission, "Hunters", &["-bot", count]);
        vm.eval_text(COUNT);
        assert_eq!(ask(&mut vm, "bots()"), [0.], "{mission}");
        let told = vm
            .console
            .iter()
            .any(|(_, line)| line.contains("allow no bots"));
        assert_eq!(told, mission == "Rimehold");
    }
}

#[test]
#[ignore = "requires the local installer"]
fn the_menu_starts_a_game_against_bots() {
    let user = folder("menubots");
    let mut vm = super::play::start(&user, &["-nologin"]);
    vm.eval_text(
        "LaunchGame(\"HOST\");
         for ($i = 0; $HostTypeName[$i] !$= \"\"; $i++)
            if ($HostTypeName[$i] $= Hunters) GMH_MissionType.setSelected($i);
         GMH_MissionType.onSelect(GMH_MissionType.getSelected(), Hunters);",
    );
    ticks(&mut vm, 10);
    if !is_true(&mut vm, "GMH_BotsEnabledTgl.getValue()") {
        let toggle = number(&mut vm, "GMH_BotsEnabledTgl.getId()");
        click(&mut vm, toggle, None);
    }
    assert!(is_true(&mut vm, "GMH_EnableBotsGroup.isVisible()"));
    // Only maps with ways can be chosen now.
    vm.eval_text(
        "for ($i = 0; $i < GMH_MissionList.rowCount(); $i++) {
            $id = GMH_MissionList.getRowId($i);
            if ($HostMissionFile[$id] $= Rimehold) $without = $id;
            if ($HostMissionFile[$id] $= DustToDust) $with = $id;
         }
         GMH_MissionList.setSelectedById($without);",
    );
    ticks(&mut vm, 4);
    assert!(!is_true(
        &mut vm,
        "GMH_MissionList.getSelectedId() == $without"
    ));
    vm.eval_text("GMH_MissionList.setSelectedById($with);");
    ticks(&mut vm, 4);
    let start = number(&mut vm, "GMH_StartGameBtn.getId()");
    click(&mut vm, start, None);
    ticks(&mut vm, 100);
    vm.eval_text(COUNT);
    assert!(is_true(&mut vm, "$CurrentMissionType $= Hunters"));
    assert_eq!(ask(&mut vm, "bots() - $Host::BotCount"), [0.]);
    assert!(is_true(&mut vm, "bots() > 0"));
}

#[test]
#[ignore = "requires the local installer"]
fn a_game_against_bots_ends() {
    let user = folder("botsleave");
    let mut vm = host_mode(&user, "DustToDust", "Hunters", &["-bot", "3"]);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    vm.eval_text(COUNT);
    assert_eq!(ask(&mut vm, "bots()"), [3.]);
    // One is thrown out while the others play on.
    vm.eval_text(
        "for ($i = 0; !ClientGroup.getObject($i).isAIControlled(); $i++) {}
         $gone = ClientGroup.getObject($i); $body = $gone.player;
         $players = $HostGamePlayerCount; $gone.drop();",
    );
    ticks(&mut vm, 30);
    assert_eq!(ask(&mut vm, "bots()"), [2.]);
    assert!(is_true(&mut vm, "!isObject($gone)"));
    assert!(is_true(&mut vm, "$HostGamePlayerCount == $players - 1"));
    // The scripts drop bots until none is left.
    vm.eval_text("Disconnect();");
    ticks(&mut vm, 30);
    assert_eq!(ask(&mut vm, "ClientGroup.getCount()"), [0.]);
    assert!(is_true(&mut vm, "!isObject(MissionGroup)"));
}

#[test]
#[ignore = "requires the local installer"]
fn bots_keep_moving() {
    // Doors beside the shortest way, a hole in a ceiling, a patrol that ends
    // behind a corner, and a station that somebody occupies.
    let still = |mission: &str| {
        let (mut vm, _user) = join_mode(&format!("moving{mission}"), mission, "Hunters");
        vm.seed_random(1);
        vm.eval_text(
            "$Host::BotsEnabled = 1; $Host::BotCount = 4;
             initGameBots($CurrentMission, Hunters); AISystemEnabled(true);
             function look() {
                for (%i = 0; %i < ClientGroup.getCount(); %i++) {
                   %c = ClientGroup.getObject(%i);
                   if (!%c.isAIControlled() || !isObject(%c.player)) continue;
                   %at = %c.player.getPosition();
                   if (vectorDist(%at, %c.stood) < 3) {
                      %c.looks++;
                      if (%c.looks > 6) $still += 5;
                   } else {
                      %c.looks = 0;
                      %c.stood = %at;
                   }
                }
             }",
        );
        for _ in 0..60 {
            ticks(&mut vm, 155);
            vm.eval_text("look();");
        }
        let [still] = ask(&mut vm, "$still + 0");
        still
    };
    let missions = ["SunDried", "Escalade", "DustToDust", "Fracas"];
    let seconds = std::thread::scope(|scope| {
        let runs = missions.map(|mission| scope.spawn(move || still(mission)));
        runs.map(|run| run.join().unwrap())
    });
    // Seconds beyond the first thirty in one place, of 1200 in each game.
    assert!(seconds.iter().sum::<f32>() < 100., "{seconds:?}");
}

/// Triangles over players need a clear view, and go when the player dies.
#[test]
#[ignore = "requires the local installer"]
fn the_dead_and_the_hidden_have_no_marks() {
    let (mut vm, _user) = join("marks", "Katabatic");
    vm.eval_text(PUPPETS);
    vm.eval_text(
        "$me = LocalClientConnection.player;
         $foe = puppet(Foe, 2, vectorAdd(front($me, 12), \"0 0 3\")).player;",
    );
    let [me, foe] = ["$me", "$foe"].map(|name| number(&mut vm, name));
    let marked = |vm: &mut crate::vm::Vm<super::Sim>| {
        let eye = vm.eye(me).position;
        [vm.can_be_marked(foe), vm.in_sight(eye, me, foe)]
    };
    assert_eq!(marked(&mut vm), [true, true]);
    vm.eval_text("$foe.setCloaked(true);");
    assert_eq!(marked(&mut vm), [false, true]);
    vm.eval_text("$foe.setCloaked(false); $at = $foe.getPosition();");
    vm.eval_text("$foe.setTransform(vectorAdd($at, \"0 0 -40\"));");
    assert_eq!(marked(&mut vm), [true, false]);
    vm.eval_text("$foe.setTransform($at); $foe.applyDamage(100);");
    assert_eq!(marked(&mut vm), [false, true]);
}
