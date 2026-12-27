//! The game modes besides CTF. Each test scores by the mode's own rules.
use super::{
    bases::join_mode,
    bots::PUPPETS,
    play::{ask, ticks},
    *,
};

/// Me against an opponent who stands still.
const RIVAL: &str = "
    $foe = puppet(Rival, 2, vectorAdd($me.getPosition(), \"0 0 60\"));
    function hurt(%who, %by) {
       %who.player.damage(%by.player, %who.player.getPosition(), 10, $DamageType::Disc);
    }
    function inGroup(%group, %kind) {
       for (%i = 0; %i < %group.getCount(); %i++) {
          %o = %group.getObject(%i);
          %found = %o.getClassName() $= SimGroup ? inGroup(%o, %kind) : %o;
          if (isObject(%found) && %found.getType() & $TypeMasks::GameBaseObjectType
             && %found.getDatablock().getName() $= %kind)
             return %found;
       }
       return 0;
    }
    function put(%who, %at, %up) {
       %who.setVelocity(\"0 0 0\");
       %who.setTransform(vectorAdd(%at.getPosition(), \"0 0\" SPC %up));
    }";

fn against(mode: &str, mission: &str) -> (Vm<Sim>, Folder) {
    let (mut vm, user) = join_mode(mode, mission, mode);
    vm.eval_text(PUPPETS);
    vm.eval_text(RIVAL);
    ticks(&mut vm, 60);
    (vm, user)
}

#[test]
#[ignore = "requires the local installer"]
fn hunters_collect_flags_for_the_nexus() {
    for (mode, score) in [
        ("Hunters", "$client.flagPoints"),
        ("TeamHunters", "$TeamScore[$client.team]"),
    ] {
        let (mut vm, _user) = against(mode, "DustToDust");
        let [height, below] = ask(
            &mut vm,
            "getTerrainHeight(\"20 30\") SPC getWord(containerRayCast(
                \"20 30 900\", \"20 30 0\", $TypeMasks::TerrainObjectType), 3)",
        );
        assert!(
            height > 0. && (height - below).abs() < 0.01,
            "{height} {below}"
        );
        vm.eval_text("hurt($foe, $client);");
        ticks(&mut vm, 60);
        // Everyone carries one flag of their own, which falls when they die.
        assert_eq!(ask(&mut vm, "$FlagGroup.getCount()"), [1.]);
        vm.eval_text("put($me, $FlagGroup.getObject(0), 0.2);");
        ticks(&mut vm, 60);
        assert_eq!(
            ask(&mut vm, "$FlagGroup.getCount() SPC $client.flagCount"),
            [0., 2.]
        );
        assert_eq!(ask(&mut vm, score), [0.]);
        vm.eval_text("put($me, inGroup(MissionGroup, Nexus), 3);");
        ticks(&mut vm, 60);
        assert_eq!(
            ask(&mut vm, &format!("{score} SPC $client.flagCount")),
            [1., 1.]
        );
    }
}

#[test]
#[ignore = "requires the local installer"]
fn deathmatch_counts_kills() {
    let (mut vm, _user) = against("DM", "Casern_Cavite");
    vm.eval_text("hurt($foe, $client);");
    assert_eq!(
        ask(&mut vm, "$client.score SPC $client.kills SPC $foe.deaths"),
        [1., 1., 1.]
    );
}

#[test]
#[ignore = "requires the local installer"]
fn a_siege_swaps_sides_at_halftime() {
    let (mut vm, _user) = against("Siege", "Gauntlet");
    vm.eval_text(
        "function side() { return Game.offenseTeam SPC Game.firstHalf SPC $MatchStarted; }
         $Host::Siege::Halftime = 3000;
         $first = Game.offenseTeam; $taker = $first == 1 ? $me : $foe.player;",
    );
    ticks(&mut vm, 31 * 15);
    let [first, half, started] = ask(&mut vm, "side()");
    assert_eq!([half, started], [1., 1.]);
    vm.eval_text("put($taker, inGroup(MissionGroup, FlipFlop), 3);");
    ticks(&mut vm, 60);
    assert_eq!(ask(&mut vm, "side()"), [3. - first, 0., 0.]);
    let [taken] = ask(&mut vm, "$TeamScore[$first]");
    assert!(taken > 15000., "{taken}");
    // Three seconds of results and twenty to get ready.
    ticks(&mut vm, 31 * 25);
    assert_eq!(ask(&mut vm, "side()"), [3. - first, 0., 1.]);
    check(
        &mut vm,
        &[(
            "return ($client.getControlObject() == $client.player)
                SPC $client.player.getState() SPC $foe.player.getState();",
            "1 Move Move",
        )],
    );
    // The second team fails in the time the first one took.
    ticks(&mut vm, 31 * 25);
    let [ours, theirs] = ask(&mut vm, "$TeamScore[$first] SPC $TeamScore[3 - $first]");
    assert_eq!([ours, theirs], [taken, 0.]);
    assert!(&*vm.global("CurrentMission") != "Gauntlet");
}

#[test]
#[ignore = "requires the local installer"]
fn held_switches_score() {
    let (mut vm, _user) = against("CnH", "Abominable");
    vm.eval_text("$switch = inGroup(MissionGroup, FlipFlop); put($me, $switch, 3);");
    ticks(&mut vm, 60);
    assert_eq!(ask(&mut vm, "$switch.team SPC $TeamScore[1]"), [1., 0.]);
    // Someone has to hold it for 12 seconds.
    ticks(&mut vm, 31 * 14);
    let [team, own] = ask(&mut vm, "$TeamScore[1] SPC $client.score");
    assert!(team > 0. && own == 1., "{team} {own}");
}

#[test]
#[ignore = "requires the local installer"]
fn destroyed_equipment_scores() {
    let (mut vm, _user) = against("DnD", "Ramparts");
    vm.eval_text(
        "list(StaticShape); $main = first(GeneratorLarge, 2);
         $main.damage($me, $main.getPosition(), 100, $DamageType::Disc);",
    );
    ticks(&mut vm, 60);
    assert_eq!(
        ask(&mut vm, "$client.score SPC $TeamScore[1] SPC $TeamScore[2]"),
        [10., 1., 0.]
    );
}

#[test]
#[ignore = "requires the local installer"]
fn a_bounty_hunter_gets_one_target_at_a_time() {
    let (mut vm, _user) = against("Bounty", "RiverDance");
    vm.eval_text(
        "$other = puppet(Other, 3, vectorAdd($me.getPosition(), \"9 0 60\"));
         $target = $client.objectiveTarget; $later = $target == $foe ? $other : $foe;",
    );
    // On the map and not below it.
    let [height, target] = ask(&mut vm, "getWord($me.getPosition(), 2) SPC $target");
    assert!(height > 0. && target > 0., "{height} {target}");
    vm.eval_text("hurt($target, $client);");
    assert_eq!(ask(&mut vm, "$client.kills"), [1.]);
    // Whoever caught everyone wins the round.
    vm.eval_text("$next = $client.objectiveTarget;");
    assert_eq!(
        ask(&mut vm, "($next == $later) SPC $missionRunning"),
        [1., 1.]
    );
    vm.eval_text("hurt($next, $client);");
    assert_eq!(ask(&mut vm, "$missionRunning"), [0.]);
}

#[test]
#[ignore = "requires the local installer"]
fn the_rabbit_scores_while_it_runs() {
    let (mut vm, _user) = against("Rabbit", "SunDried");
    vm.eval_text("put($me, $AIRabbitFlag, 1);");
    ticks(&mut vm, 60);
    let state = "($AIRabbitFlag.carrier == $me) SPC $client.team SPC $client.score";
    assert_eq!(ask(&mut vm, state), [1., 2., 1.]);
    // A point for each 15 seconds.
    ticks(&mut vm, 31 * 17);
    assert_eq!(ask(&mut vm, state), [1., 2., 2.]);
    vm.eval_text("hurt($client, $foe);");
    ticks(&mut vm, 60);
    assert_eq!(ask(&mut vm, state), [0., 1., 2.]);
    assert_eq!(ask(&mut vm, "$foe.score"), [1.]);
}

#[test]
#[ignore = "requires the local installer"]
fn a_thrown_flag_scores_in_tr2() {
    let (mut vm, _user) = against("TR2", "Haven");
    vm.eval_text(
        "$me.inSpawnBuilding = false; put($me, $TheFlag, 0.5);
         function towards(%goal, %far) {
            %way = vectorSub($TheFlag.originalPosition, $teamGoalPosition[%goal]);
            %way = vectorScale(vectorNormalize(%way), %far);
            return vectorAdd($teamGoalPosition[%goal], %way);
         }",
    );
    ticks(&mut vm, 60);
    assert_eq!(ask(&mut vm, "$me.holdingFlag == $TheFlag"), [1.]);
    // Thrown from far enough away, it then flies between the posts.
    vm.eval_text(
        "Game.currentBonus = 200;
         $me.setTransform(towards(2, 60)); $me.throwObject($TheFlag);
         $from = vectorAdd(towards(2, 30), \"0 0 10\");
         $way = vectorSub($teamGoal[2].getWorldBoxCenter(), $from);
         $TheFlag.setTransform($from); $TheFlag.setVelocity(vectorScale($way, 2));",
    );
    ticks(&mut vm, 31);
    assert_eq!(
        ask(&mut vm, "$TeamScore[1] SPC $TeamScore[2] SPC $client.goals"),
        [200., 0., 1.]
    );
}

/// Flags of a kind share one target, which names the picture on them.
#[test]
#[ignore = "requires the local installer"]
fn hunters_flags_have_their_colours() {
    let (mut vm, _user) = join_mode("flag-colours", "DustToDust", "Hunters");
    vm.eval_text(
        "function flag(%data, %right) {
            %ahead = $me.getForwardVector();
            %side = getWord(%ahead, 1) SPC -getWord(%ahead, 0) SPC 0;
            %at = vectorAdd($me.getPosition(), vectorScale(%ahead, 6));
            %at = vectorAdd(%at, vectorScale(%side, %right));
            %flag = new Item() { dataBlock = %data; static = 1; position = vectorAdd(%at, \"0 0 1\"); };
            %flag.setTarget(%data.target);
            return %flag;
         }",
    );
    let mut flags = Vec::new();
    for (kind, right) in [(1, -2.4), (2, -0.8), (4, 0.8), (8, 2.4)] {
        // Another one of its kind comes later and doesn't take the colour.
        for right in [right, 50.] {
            let id = vm.eval_text(&format!("return flag(HuntersFlag{kind}, {right});"));
            flags.push(id.parse().unwrap());
        }
    }
    ticks(&mut vm, 4);
    let skins: Vec<_> = flags.iter().map(|id| vm.skin(*id)).collect();
    let names = [None, Some("Blue"), Some("Yellow"), Some("Green")];
    let expected: Vec<_> = names.iter().flat_map(|name| [*name; 2]).collect();
    let found: Vec<_> = skins.iter().map(Option::as_deref).collect();
    assert_eq!(found, expected);

    // Count the pixels in which a colour stands out.
    let picture = super::scene::picture(&mut vm, "flags");
    let pixels = picture.pixels.as_chunks::<4>().0;
    let count = |test: fn(i32, i32, i32) -> bool| {
        let own = pixels.iter().map(|p| p.map(i32::from));
        own.filter(|[r, g, b, _]| test(*r, *g, *b)).count()
    };
    assert!(count(|r, g, b| r > 2 * g && r > 2 * b && r > 90 && (g - b).abs() < 20) > 300);
    assert!(count(|r, g, b| b > r + 25 && b > g + 10) > 300);
    assert!(count(|r, g, b| g > r + 15 && g > b + 40) > 300);
}
