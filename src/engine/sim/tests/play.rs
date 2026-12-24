//! Playing: input, movement, damage and searches.
use super::*;

/// Answer every tick with a line per object, and let time pass.
fn ticks(vm: &mut Vm<Sim>, count: u32) {
    boot::run(vm, count * boot::TICK);
}

/// The order of calls and the limits follow the original's code.
#[test]
fn damage_repair_and_energy_follow_the_datablock() {
    let (mut vm, _dir) = machine("damage");
    vm.eval_text(
        "function Wall::onDamage(%d, %o) { $log = $log @ \"d\"; }
         function Wall::onDisabled(%d, %o, %was) { $log = $log @ \"D\" @ %was; }
         function Wall::onDestroyed(%d, %o, %was) { $log = $log @ \"X\" @ %was; }
         function Wall::onEnabled(%d, %o, %was) { $log = $log @ \"E\" @ %was; }
         function log() { %l = $log; $log = \"\"; return %l; }
         datablock StaticShapeData(Wall) { maxDamage = 2; maxEnergy = 10; repairRate = 0.25; };
         datablock StaticShapeData(Rock) { maxDamage = 2; isInvincible = true; };
         new StaticShape(W) { dataBlock = Wall; };
         new StaticShape(R) { dataBlock = Rock; };",
    );
    check(
        &mut vm,
        &[
            ("W.applyDamage(0.5); W.applyDamage(-1); return W.getDamageLevel() SPC log();", "0.5 d"),
            ("W.applyDamage(9); return W.getDamagePercent() SPC W.getDamageState() SPC log();", "1 Enabled d"),
            ("return W.setDamageState(Destroyed) SPC W.setDamageState(Gone) SPC log();", "1 0 DEnabledXEnabled"),
            ("return W.isDestroyed() SPC W.isDisabled() SPC W.isEnabled();", "1 0 0"),
            ("W.setDamageState(Enabled); return log();", "EDestroyed"),
            ("R.applyDamage(1); return R.getDamageLevel();", "0"),
            // A kit cannot hold more than there is to repair.
            ("W.setDamageLevel(0.6); W.applyRepair(5); W.setEnergyLevel(99); return W.getEnergyLevel();", "10"),
            ("W.setEnergyLevel(3); W.setRechargeRate(2); log();", ""),
        ],
    );
    ticks(&mut vm, 1);
    check(
        &mut vm,
        &[(
            "return W.getDamageLevel() SPC W.getEnergyLevel() SPC log();",
            "0.35 5 d",
        )],
    );
    ticks(&mut vm, 5);
    check(
        &mut vm,
        &[(
            "return W.getDamageLevel() SPC W.getEnergyPercent() SPC log();",
            "0 1 dd",
        )],
    );
}

#[test]
fn bound_keys_call_functions_and_make_moves() {
    let (mut vm, _dir) = machine("keys");
    vm.eval_text(
        "function go(%v) { $mvForwardAction = %v; }
         function turn(%v) { $mvYaw += %v; }
         function fire(%v) { $mvTriggerCount0++; }
         new ActionMap(Walk); new ActionMap(Menu);
         Walk.bind(keyboard, \"E\", go);
         Walk.bind(mouse0, xaxis, \"SDI\", \"-0.1 0.1\", 0.5, turn);
         Walk.bind(mouse, button0, fire);
         Menu.bindCmd(keyboard, e, \"$menu = 1;\", \"$menu = 2;\");",
    );
    assert!(!vm.input("keyboard", "e", 1.), "nothing is active yet");
    vm.eval_text("Walk.push();");
    assert!(vm.input("keyboard0", "e", 1.));
    assert_eq!(vm.next_move().axes, [0., 1., 0.]);
    // The release goes to the map that saw the press.
    vm.eval_text("Menu.push();");
    vm.input("keyboard", "e", 0.);
    assert_eq!(vm.next_move().axes, [0.; 3]);
    vm.input("keyboard", "e", 1.);
    vm.input("keyboard", "e", 0.);
    check(
        &mut vm,
        &[
            ("return $menu;", "2"),
            (
                "return Walk.getBinding(go) SPC Walk.getCommand(keyboard, e);",
                "keyboard\te go",
            ),
            (
                "return Walk.isInverted(mouse, xaxis) SPC Walk.getScale(mouse, xaxis);",
                "1 0.5",
            ),
        ],
    );
    vm.input("mouse", "xaxis", 0.05);
    vm.input("mouse", "xaxis", 2.);
    let turned = vm.next_move().yaw;
    assert!((turned + 1.).abs() < 1e-3, "{turned}");
    assert_eq!(vm.next_move().yaw, 0., "a turn is used once");
    // A click shorter than a tick still fires.
    vm.input("mouse", "button0", 1.);
    vm.input("mouse", "button0", 0.);
    assert!(vm.next_move().triggers[0]);
    assert!(!vm.next_move().triggers[0]);
    vm.input("mouse", "button0", 1.);
    assert!(vm.next_move().triggers[0] && vm.next_move().triggers[0]);
}

#[test]
fn searches_find_boxes_in_order() {
    let (mut vm, _dir) = machine("search");
    vm.eval_text(
        "datablock PlayerData(Body) { boundingBox = \"2 2 4\"; };
         function player(%name, %at) {
            %p = new Player() { dataBlock = Body; };
            %p.setName(%name); %p.setTransform(%at); return %p;
         }
         player(A, \"0 10 0\"); player(B, \"0 20 0\"); player(C, \"0 -5 0\");
         $P = $TypeMasks::PlayerObjectType;
         function find(%r) {
            InitContainerRadiusSearch(\"0 0 2\", %r, $P);
            while ((%o = containerSearchNext()) != 0)
               %found = %found @ %o.getName() @ containerSearchCurrDist() @
                  \"/\" @ containerSearchCurrRadDamageDist() @ \" \";
            return %found;
         }
         function hit(%from, %to, %not) {
            %h = containerRayCast(%from, %to, $P, %not);
            return %h == 0 ? \"none\" : getWord(%h, 0).getName() SPC getWords(%h, 1, 6);
         }",
    );
    check(
        &mut vm,
        &[
            ("return A.getWorldBox() SPC A.getWorldBoxCenter();", "-1 9 0 1 11 4 0 10 2"),
            ("return find(12);", "C5/3 A10/8 "),
            ("return hit(\"0 0 1\", \"0 30 1\", 0);", "A 0 9 1 0 -1 0"),
            ("return hit(\"0 0 1\", \"0 30 1\", A);", "B 0 19 1 0 -1 0"),
            ("return hit(\"0 0 5\", \"0 30 5\", 0);", "none"),
            ("return ContainerBoxEmpty($P, \"0 13 0\", 1) SPC ContainerBoxEmpty($P, \"0 12 0\", 1.5);", "1 0"),
            ("A.delete(); return find(12);", "C5/3 "),
        ],
    );
}

/// Host a game and wait until the local player can press a key.
fn host(user: &Folder, mission: &str, more: &[&str]) -> Vm<Sim> {
    let prefs = user.0.join("user/base/prefs");
    std::fs::create_dir_all(&prefs).unwrap();
    std::fs::write(
        prefs.join("clientPrefs.cs"),
        "$pref::AcceptedEULA = true; $pref::SkipIntro = true;\n\
         $pref::Player0 = \"Tester\\tHuman Male\\tbeagle\\tMale1\\t1\";\n",
    )
    .unwrap();
    let mut args = vec!["-nologin", "-host", "-mission", mission, "CTF"];
    args.extend(more);
    let mut vm = boot::boot(&installed(), &user.0.join("user"), &args).unwrap();
    boot::run(&mut vm, 3000);
    vm
}
fn press(vm: &mut Vm<Sim>, device: &str, key: &str) {
    assert!(vm.input(device, key, 1.), "{key} is not bound");
    ticks(vm, 2);
    vm.input(device, key, 0.);
    ticks(vm, 2);
}
fn wait_for_match(vm: &mut Vm<Sim>) {
    for _ in 0..60 {
        if &*vm.global("MatchStarted") == "1" {
            return;
        }
        boot::run(vm, 1000);
    }
    panic!("the match never started");
}
fn ask<const N: usize>(vm: &mut Vm<Sim>, code: &str) -> [f32; N] {
    crate::engine::matrix::numbers(&vm.eval_text(&format!("return {code};")))
}
const ME: &str = "LocalClientConnection.player";

/// Only keys go in. Everything else is up to the stock scripts.
#[test]
#[ignore = "requires the local installer"]
fn a_player_joins_and_moves_through_stock_scripts() {
    let user = folder("join");
    let mut vm = host(&user, "Katabatic", &[]);
    check(
        &mut vm,
        &[
            ("return Canvas.getContent().getName();", "PlayGui"),
            ("return LocalClientConnection.camera.mode;", "justJoined"),
        ],
    );
    // This spawn point has room to run.
    vm.seed_random(1);
    press(&mut vm, "mouse", "button0");
    check(
        &mut vm,
        &[
            ("return LocalClientConnection.team;", "1"),
            (
                "return LocalClientConnection.getControlObject().getClassName();",
                "Camera",
            ),
        ],
    );
    wait_for_match(&mut vm);
    check(
        &mut vm,
        &[
            (
                "return LocalClientConnection.getControlObject().getClassName();",
                "Player",
            ),
            ("return LocalClientConnection.player.getState();", "Move"),
            (
                "return LocalClientConnection.player.getEnergyLevel();",
                "60",
            ),
        ],
    );

    // Run straight ahead. The light armour's top speed is 15 m/s.
    let from: [f32; 3] = ask(&mut vm, &format!("{ME}.getPosition()"));
    let ahead: [f32; 3] = ask(&mut vm, &format!("{ME}.getForwardVector()"));
    assert!(vm.input("keyboard", "e", 1.));
    boot::run(&mut vm, 640);
    let to: [f32; 3] = ask(&mut vm, &format!("{ME}.getPosition()"));
    let ran = (0..2).map(|i| (to[i] - from[i]) * ahead[i]).sum::<f32>();
    assert!((3.0..10.).contains(&ran), "ran {ran} m");
    vm.input("keyboard", "e", 0.);

    // The jets cost 0.8 of energy a tick while 0.256 comes back. The first
    // tick's recharge is lost, as the player starts with full energy.
    boot::run(&mut vm, 2000);
    let [energy] = ask(&mut vm, &format!("{ME}.getEnergyLevel()"));
    assert!(vm.input("mouse", "button1", 1.));
    ticks(&mut vm, 20);
    let [after] = ask(&mut vm, &format!("{ME}.getEnergyLevel()"));
    assert!(
        (energy - after - 20. * 0.8 + 19. * 0.256).abs() < 0.01,
        "{energy} to {after}"
    );
    let [_, _, rise] = ask(&mut vm, &format!("{ME}.getVelocity()"));
    assert!(rise > 2., "rose at {rise} m/s");
    vm.input("mouse", "button1", 0.);
}

/// Every spawn must be on something, in every stock mission that has CTF.
#[test]
#[ignore = "requires the local installer"]
fn players_spawn_on_the_ground_everywhere() {
    let dir = folder("everywhere");
    let mut missions = missions(&mut serve(&dir, "Katabatic", "CTF", &[]));
    missions.retain(|(_, mode)| mode == "CTF");
    assert!(missions.len() > 10, "{missions:?}");
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for worker in 0..4 {
            let (next, wrong, missions) = (&next, &wrong, &missions);
            let user = folder(&format!("everywhere{worker}"));
            scope.spawn(move || loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((name, _)) = missions.get(i) else {
                    break;
                };
                if let Some(problem) = settle(&user, name, &[]) {
                    wrong.lock().unwrap().push(format!("{name}: {problem}"));
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{wrong:#?}");
}
/// Join and see whether the player comes to rest where the scripts put them.
fn settle(user: &Folder, mission: &str, mods: &[&str]) -> Option<String> {
    let mut vm = host(user, mission, mods);
    press(&mut vm, "mouse", "button0");
    boot::run(&mut vm, 1000);
    let before: [f32; 3] = ask(&mut vm, &format!("{ME}.getPosition()"));
    boot::run(&mut vm, 2000);
    let after: [f32; 3] = ask(&mut vm, &format!("{ME}.getPosition()"));
    let [speed] = ask(&mut vm, &format!("VectorLen({ME}.getVelocity())"));
    let state = vm.eval_text(&format!("return {ME}.getState();"));
    let rests = &*state == "Move" && speed < 1. && (before[2] - after[2]).abs() < 3.;
    (!rests).then(|| format!("{state}, {before:?} to {after:?} at {speed} m/s"))
}
/// A mod's own armour, game rules and spawn code run through the same calls.
#[test]
#[ignore = "requires the local installer"]
fn players_join_a_modded_game() {
    let user = folder("modded");
    assert_eq!(settle(&user, "Katabatic", &["-mod", "Classic"]), None);
}

/// The timing follows the original: a look at every period, and a new contact
/// after a quarter of a second.
#[test]
fn triggers_and_contacts_call_scripts() {
    let (mut vm, _dir) = machine("contact");
    vm.eval_text(
        "function log(%text) { $log = $log @ %text @ \" \"; }
         function read() { %l = $log; $log = \"\"; return trim(%l); }
         function Zone::onEnterTrigger(%d, %t, %o) { log(\"in\" @ %o.getName()); }
         function Zone::onLeaveTrigger(%d, %t, %o) { log(\"out\" @ %t.getNumObjects()); }
         function Zone::onTickTrigger(%d, %t) { log(\"tick\" @ %t.getObject(0).getName()); }
         function Body::onCollision(%d, %o, %other) { log(\"body\"); }
         function Thing::onCollision(%d, %o, %other) { log(\"thing\" @ %other.getName()); }
         function Body::onLeaveMissionArea(%d, %o) { log(\"left\"); }
         function Body::onEnterMissionArea(%d, %o) { log(\"back\"); }
         datablock TriggerData(Zone) { tickPeriodMS = 100; };
         datablock PlayerData(Body) { boundingBox = \"1 1 2\"; maxDamage = 1; };
         datablock ItemData(Thing) { mass = 1; };
         setGravity(0);
         new MissionArea(MissionArea) { area = \"-100 -100 200 200\"; };
         new Trigger(T) { dataBlock = Zone; polyhedron = \"0 0 0 9 0 0 0 9 0 0 0 9\"; };
         new Player(P) { dataBlock = Body; };
         P.setTransform(\"-5 0 0\");",
    );
    ticks(&mut vm, 2);
    let mut then = |code: &str, count, expected| {
        vm.eval_text(code);
        ticks(&mut vm, count);
        check(&mut vm, &[("return read();", expected)]);
    };
    then("", 0, "");
    then("P.setTransform(\"5 5 5\");", 1, "inP");
    then("", 4, "");
    then("", 1, "tickP");
    then("P.setTransform(\"-5 0 0\");", 5, "out0");
    then("P.setTransform(\"5 5 5\");", 1, "inP");
    then("P.setTransform(\"-150 0 0\");", 5, "left out0");
    then("P.setTransform(\"0 0 20\");", 1, "back");
    // The item stays where it is without gravity.
    then(
        "new Item(I) { dataBlock = Thing; static = true; position = \"0 0 21\"; };",
        1,
        "body thingP",
    );
    then("", 7, "");
    then("", 1, "body thingP");
    then("I.hide(true);", 20, "");
    then("I.hide(false); I.setCollisionTimeout(P);", 15, "");
    then("", 1, "body thingP");
    // Nothing is left behind when an object goes.
    then("P.setTransform(\"5 5 5\");", 1, "inP");
    then("P.delete();", 5, "out0");
}

#[test]
fn players_do_not_run_through_each_other() {
    let (mut vm, _dir) = machine("bump");
    vm.eval_text(
        "function Body::onImpact(%d, %o, %other, %vec, %len) { $hit = %other.getName() SPC %vec SPC %len; }
         function Body::onCollision(%d, %o, %other) { $met = $met @ %o.getName(); }
         datablock PlayerData(Body) {
            boundingBox = \"1 1 2\"; maxDamage = 1; minImpactSpeed = 5;
            horizMaxSpeed = 100; horizResistSpeed = 100;
         };
         setGravity(0);
         new Player(A) { dataBlock = Body; }; new Player(B) { dataBlock = Body; };
         A.setTransform(\"0 0 0\"); B.setTransform(\"3 0 0\"); A.setVelocity(\"20 0 0\");",
    );
    ticks(&mut vm, 10);
    check(
        &mut vm,
        &[
            ("return A.getPosition() SPC A.getVelocity();", "2 0 0 0 0 0"),
            (
                "return $hit SPC $met;",
                "B -20.000000 0.000000 0.000000 20.000000 AB",
            ),
            // The dead are walked over, and looted.
            (
                "B.applyDamage(1); $met = \"\"; return B.getType() & $TypeMasks::PlayerObjectType;",
                "0",
            ),
            ("A.setVelocity(\"5 0 0\");", ""),
        ],
    );
    ticks(&mut vm, 10);
    let [x] = ask(&mut vm, "getWord(A.getPosition(), 0)");
    assert!(x > 3., "stopped at {x}");
    assert!(!vm.global("met").is_empty());
}

fn join(name: &str) -> (Vm<Sim>, Folder) {
    let user = folder(name);
    let mut vm = host(&user, "Katabatic", &[]);
    vm.seed_random(1);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    boot::run(&mut vm, 1000);
    (vm, user)
}

/// Items fall, come to rest and are picked up, all by the stock scripts' rules.
#[test]
#[ignore = "requires the local installer"]
fn items_land_and_are_picked_up() {
    let (mut vm, _user) = join("items");
    vm.eval_text(&format!(
        "function pos() {{ return {ME}.getPosition(); }}
         $gun = new Item() {{ dataBlock = Chaingun; }};
         $gun.setTransform(VectorAdd(pos(), \"2 0 3\"));
         $gun.setVelocity(\"3 0 0\"); {ME}.decInventory(Chaingun, 1);"
    ));
    boot::run(&mut vm, 6000);
    let speed = ask::<1>(&mut vm, "VectorLen($gun.getVelocity())")[0];
    let [x, y, z] = ask(&mut vm, "$gun.getPosition()");
    let gap = ask::<3>(
        &mut vm,
        &format!("getWords(containerRayCast(\"{x} {y} {z}\", \"{x} {y} -100\", $TypeMasks::TerrainObjectType | $TypeMasks::InteriorObjectType | $TypeMasks::StaticShapeObjectType), 1, 3)"),
    );
    let low = ask::<6>(&mut vm, "$gun.getWorldBox()")[2];
    assert_eq!(speed, 0.);
    assert!((low - gap[2]).abs() < 0.6, "{x} {y} {low} above {gap:?}");
    // It slid before it stopped.
    let [from] = ask(&mut vm, "getWord(pos(), 0)");
    assert!((2.2..12.).contains(&(x - from)), "{from} to {x}");
    vm.eval_text(&format!("{ME}.setTransform($gun.getPosition());"));
    ticks(&mut vm, 3);
    check(
        &mut vm,
        &[(
            "return isObject($gun) SPC LocalClientConnection.player.getInventory(Chaingun);",
            "0 1",
        )],
    );
}

/// `Armor::onImpact` sets the damage. The engine only reports the speed.
#[test]
#[ignore = "requires the local installer"]
fn falls_hurt_and_kill() {
    let (mut vm, _user) = join("falls");
    vm.eval_text(&format!("$me = {ME};"));
    let mut fall = |speed: f32| {
        vm.eval_text(&format!(
            "$me.setDamageLevel(0); $me.setVelocity(\"0 0 -{speed}\");"
        ));
        ticks(&mut vm, 5);
        ask::<1>(&mut vm, "$me.getDamageLevel()")[0]
    };
    assert_eq!(fall(20.), 0.);
    let hurt = fall(60.);
    assert!((0.05..0.5).contains(&hurt), "{hurt}");
    fall(60.);
    vm.eval_text("$me.applyDamage(0.6);");
    check(
        &mut vm,
        &[
            ("return $me.getState();", "Dead"),
            (
                "return ($me.getType() & $TypeMasks::CorpseObjectType) != 0;",
                "1",
            ),
        ],
    );
}

/// Touching the enemy's flag takes it and touching your own does not.
#[test]
#[ignore = "requires the local installer"]
fn flags_can_be_taken() {
    let (mut vm, _user) = join("flags");
    vm.eval_text(&format!(
        "function touch(%flag) {{ {ME}.setTransform(%flag.getPosition()); }} touch($TeamFlag[1]);"
    ));
    ticks(&mut vm, 3);
    check(
        &mut vm,
        &[("return $TeamFlag[1].isHome SPC $TeamFlag[1].carrier;", "1 ")],
    );
    vm.eval_text("touch($TeamFlag[2]);");
    ticks(&mut vm, 3);
    check(
        &mut vm,
        &[
            (
                "return $TeamFlag[2].carrier == LocalClientConnection.player;",
                "1",
            ),
            (
                "return LocalClientConnection.player.holdingFlag == $TeamFlag[2];",
                "1",
            ),
            ("return $TeamFlag[2].isHidden();", "1"),
        ],
    );
}
