//! Computer players that the stock scripts direct.
use crate::engine::nav::Graph;

use super::{
    bases::{is_true, join},
    play::{ask, ticks},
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
fn seconds_until(vm: &mut crate::engine::vm::Vm<super::Sim>, most: usize, what: &str) -> usize {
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
        for (bot, goal) in [("$down", "$station"), ("$up", "$flag")] {
            let there = format!("vectorDist({bot}.player.getPosition(), {goal}) < 2.5");
            seconds_until(&mut vm, 60, &there);
        }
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
