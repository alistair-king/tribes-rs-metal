//! Playing: input, movement, damage and searches.
use super::*;

/// Answer every tick with a line per object, and let time pass.
pub(super) fn ticks(vm: &mut Vm<Sim>, count: u32) {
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
pub(super) fn host(user: &Folder, mission: &str, more: &[&str]) -> Vm<Sim> {
    host_mode(user, mission, "CTF", more)
}
pub(super) fn host_mode(user: &Folder, mission: &str, mode: &str, more: &[&str]) -> Vm<Sim> {
    let mut args = vec!["-nologin", "-host", "-mission", mission, mode];
    args.extend(more);
    start(user, &args)
}
/// Start as someone who has played before.
pub(super) fn start(user: &Folder, args: &[&str]) -> Vm<Sim> {
    let prefs = user.0.join("user/base/prefs");
    std::fs::create_dir_all(&prefs).unwrap();
    std::fs::write(
        prefs.join("clientPrefs.cs"),
        "$pref::AcceptedEULA = true; $pref::SkipIntro = true;\n\
         $pref::Player0 = \"Tester\\tHuman Male\\tbeagle\\tMale1\\t1\";\n\
         $pref::Player::Count = 1; $pref::Player::Current = 0;\n",
    )
    .unwrap();
    let mut vm = boot::boot(&crate::mac::Mac, &installed(), &user.0.join("user"), args).unwrap();
    boot::run(&mut vm, 3000);
    vm
}
pub(super) fn press(vm: &mut Vm<Sim>, device: &str, key: &str) {
    assert!(vm.input(device, key, 1.), "{key} is not bound");
    ticks(vm, 2);
    vm.input(device, key, 0.);
    ticks(vm, 2);
}
pub(super) fn wait_for_match(vm: &mut Vm<Sim>) {
    for _ in 0..60 {
        if &*vm.global("MatchStarted") == "1" {
            return;
        }
        boot::run(vm, 1000);
    }
    panic!("the match never started");
}
pub(super) fn ask<const N: usize>(vm: &mut Vm<Sim>, code: &str) -> [f32; N] {
    crate::engine::matrix::numbers(&vm.eval_text(&format!("return {code};")))
}
pub(super) const ME: &str = "LocalClientConnection.player";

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
            (
                "return A.getPosition() SPC A.getVelocity();",
                "1.98787 0 0 -0.0100002 0 0",
            ),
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

pub(super) fn join(name: &str) -> (Vm<Sim>, Folder) {
    join_on(name, "Katabatic")
}
pub(super) fn join_on(name: &str, mission: &str) -> (Vm<Sim>, Folder) {
    let user = folder(name);
    let mut vm = host(&user, mission, &[]);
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
            (
                "return LocalClientConnection.player.getMountedImage($FlagSlot).getName();",
                "FlagImage",
            ),
            ("$before = $TeamScore[1]; return $TeamFlag[2].isHome;", "0"),
        ],
    );
    // Carrying it home is a capture, and the flag goes back.
    vm.eval_text("touch($TeamFlag[1]);");
    ticks(&mut vm, 10);
    check(
        &mut vm,
        &[
            ("return $TeamScore[1] - $before;", "100"),
            (
                "return $TeamFlag[2].isHome SPC $TeamFlag[2].isHidden();",
                "1 0",
            ),
            (
                "return LocalClientConnection.player.getMountedImage($FlagSlot);",
                "0",
            ),
        ],
    );
}

/// Images call their scripts in the original's order.
#[test]
fn images_follow_their_states() {
    let (mut vm, _dir) = machine("images");
    vm.eval_text(
        "function Gun::onMount(%d, %o, %slot) { $log = $log @ \"M\" @ %slot @ %o.getImageState(%slot); }
         function Gun::onUnmount(%d, %o, %slot) { $log = $log @ \"U\" @ %slot; }
         function Gun::onFire(%d, %o, %slot) { $log = $log @ \"F\"; }
         function log() { %l = $log; $log = \"\"; return %l; }
         function gun() { return P.getImageState(0) SPC log(); }
         datablock PlayerData(Body) { mass = 90; maxEnergy = 60; };
         datablock ShapeBaseImageData(GunA) {
            className = Gun; mass = 10;
            stateName[0] = \"Ready\"; stateTransitionOnTriggerDown[0] = \"Fire\";
            stateTransitionOnNoAmmo[0] = \"Empty\";
            stateName[1] = \"Fire\"; stateScript[1] = \"onFire\"; stateTimeoutValue[1] = 0.25;
            stateFire[1] = true;
            stateTransitionOnTimeout[1] = \"Ready\"; stateAllowImageChange[1] = false;
            stateName[2] = \"Empty\"; stateTransitionOnAmmo[2] = \"Ready\";
         };
         datablock ShapeBaseImageData(GunB) : GunA { usesEnergy = true; minEnergy = 5; };
         datablock ShapeBaseImageData(Loop) {
            stateName[0] = \"A\"; stateName[1] = \"B\";
            stateTransitionOnTimeout[0] = \"B\"; stateTransitionOnTimeout[1] = \"A\";
         };
         new Player(P) { dataBlock = Body; };",
    );
    assert_eq!(complaints(&vm), [""; 0]);
    check(
        &mut vm,
        &[
            ("return P.mountImage(GunA, 0) SPC gun();", "0 Empty M0Empty"),
            ("return (P.getMountedImage(0) == GunA.getId()) SPC P.getMountSlot(GunB) SPC P.isImageMounted(GunA);", "1 -1 1"),
            // Ammunition is only noticed in the next tick, a trigger at once.
            ("P.setImageAmmo(0, true); return gun();", "Empty "),
            ("P.setImageTrigger(0, true); return gun();", "Fire F"),
            ("P.mountImage(GunB, 0); return P.getPendingImage(0) == GunB.getId();", "1"),
            ("return P.isImageFiring(0) SPC P.getImageState(3) SPC gun();", "1 Error Fire "),
            ("P.setVelocity(\"0 0 0\"); P.applyImpulse(\"0 0 0\", \"100 0 0\"); return P.getVelocity();", "1 0 0"),
        ],
    );
    ticks(&mut vm, 7);
    check(&mut vm, &[("return gun();", "Fire ")]);
    // The change waits for a state that allows it.
    ticks(&mut vm, 1);
    check(&mut vm, &[("return gun();", "Empty U0M0Empty")]);
    vm.eval_text("P.setEnergyLevel(50);");
    ticks(&mut vm, 1);
    check(
        &mut vm,
        &[
            ("return gun();", "Ready "),
            (
                "return P.unmountImage(0) SPC P.unmountImage(0) SPC log();",
                "1 0 U0",
            ),
            ("P.mountImage(Loop, 1); return P.isImageMounted(Loop);", "1"),
        ],
    );
}

/// Hits, bounces and blasts with round numbers.
#[test]
fn shots_fly_bounce_and_explode() {
    let (mut vm, _dir) = machine("shots");
    vm.eval_text(
        "function ProjectileData::onCollision(%d, %p, %o, %mod, %pos, %n) {
            $log = $log @ \"C\" @ %o.getName() SPC %mod SPC %pos SPC %n @ \" \";
         }
         function ProjectileData::onExplode(%d, %p, %pos, %mod) { $log = $log @ \"X\" @ %pos SPC %mod; }
         function log() { %l = $log; $log = \"\"; return %l; }
         function fire(%class, %data, %from, %way) {
            return $shot = new (%class)() { dataBlock = %data; initialPosition = %from;
               initialDirection = %way; sourceObject = Me; };
         }
         datablock PlayerData(Body) { boundingBox = \"2 2 4\"; };
         datablock LinearProjectileData(Slug) { dryVelocity = 100; wetVelocity = 50; lifetimeMS = 320; };
         datablock LinearProjectileData(Skip) : Slug {
            explodeOnWaterImpact = true; reflectOnWaterImpactAngle = 15; explodeOnDeath = true;
         };
         datablock GrenadeProjectileData(Ball) { muzzleVelocity = 10; lifetimeMS = 3200; };
         new Player(Me) { dataBlock = Body; }; new Player(You) { dataBlock = Body; };
         Me.setTransform(\"0 0 500\"); You.setTransform(\"0 20 500\");",
    );
    assert_eq!(complaints(&vm), [""; 0]);
    vm.eval_text("fire(LinearProjectile, Slug, \"0 0 502\", \"0 1 0\");");
    ticks(&mut vm, 5);
    check(&mut vm, &[("return log();", "")]);
    ticks(&mut vm, 1);
    let log = vm.eval_text("return log();").to_string();
    assert!(log.starts_with("CYou 1.000000 "), "{log}");
    let numbers: Vec<f32> = log
        .split([' ', 'X'])
        .filter_map(|word| word.parse().ok())
        .collect();
    let [_, x, y, _, nx, ny, nz, _, after, _, strength] = numbers[..] else {
        panic!("{log}");
    };
    assert!(
        x.abs() < 0.01 && y == 19. && [nx, ny, nz] == [0., -1., 0.],
        "{log}"
    );
    assert!((after - 18.99).abs() < 1e-4 && strength == 1., "{log}");
    // Without a hit it only disappears.
    vm.eval_text("fire(LinearProjectile, Slug, \"0 0 502\", \"1 0 0\");");
    ticks(&mut vm, 10);
    check(&mut vm, &[("return isObject($shot);", "1")]);
    ticks(&mut vm, 1);
    check(&mut vm, &[("return isObject($shot) SPC log();", "0 ")]);

    // Water sends a flat shot up again. A steep one goes off.
    vm.eval_text(
        "new WaterBlock(Sea) { position = \"-1000 -1000 0\"; scale = \"2000 2000 100\"; };
         fire(LinearProjectile, Skip, \"0 0 101\", \"0 10 -1\");",
    );
    ticks(&mut vm, 12);
    let [y, z] = ask(&mut vm, "getWords(log(), 1, 2)");
    assert!((z - 102.2).abs() < 0.1 && (y - 31.8).abs() < 0.2, "{y} {z}");
    vm.eval_text("fire(LinearProjectile, Skip, \"0 0 101\", \"0 0 -1\");");
    ticks(&mut vm, 2);
    let [z] = ask(&mut vm, "getWord(log(), 2)");
    assert!((z - 100.01).abs() < 1e-3, "{z}");

    // A grenade falls until something stops it.
    vm.eval_text("fire(GrenadeProjectile, Ball, \"0 200 500\", \"0 1 0\");");
    ticks(&mut vm, 31);
    let [y, z] = ask(&mut vm, "getWords($shot.getPosition(), 1, 2)");
    assert!((y - 209.77).abs() < 0.01, "{y}");
    assert!((500. - z - 0.5 * 9.81 * 0.992 * 1.024).abs() < 0.02, "{z}");

    // Hits have names, and an explosion reaches around low cover.
    check(
        &mut vm,
        &[
            (
                "You.setTransform(\"0 20 500\"); return You.getDamageLocation(\"0.5 20.5 501\") SPC You.getDamageLocation(\"0 19.5 503.9\");",
                "legs front_right head middle_middle",
            ),
            ("Me.setTransform(\"0 0 500\"); You.setTransform(\"0 25 500\");", ""),
            ("return calcExplosionCoverage(\"0 10 502\", Me, $TypeMasks::PlayerObjectType);", "1"),
            ("return calcExplosionCoverage(\"0 30 502\", Me, $TypeMasks::PlayerObjectType);", "0"),
            ("return calcExplosionCoverage(\"0 30 503.9\", Me, $TypeMasks::PlayerObjectType);", "1"),
        ],
    );
}

/// The mouse button fires, and the stock scripts spend the ammunition.
#[test]
#[ignore = "requires the local installer"]
fn weapons_fire_through_stock_scripts() {
    let (mut vm, _user) = join("weapons");
    let mut first_shot = |weapon: &str, class: &str| {
        vm.eval_text(&format!(
            "$me = {ME}; $me.setInventory({weapon}, 1);
             $me.setInventory({weapon}Ammo, 10); $me.use({weapon});
             $me.lastProjectile = \"\";"
        ));
        boot::run(&mut vm, 2000);
        let state = "return $me.getMountedImage(0).getName() SPC $me.getImageState(0);";
        assert_eq!(&*vm.eval_text(state), format!("{weapon}Image Ready"));
        vm.input("mouse", "button0", 1.);
        let mut waited = 0;
        while vm.eval_text("return $me.lastProjectile;").is_empty() {
            assert!(waited < 60, "{weapon} never fired");
            ticks(&mut vm, 1);
            waited += 1;
        }
        let shot = vm.eval_text("return $me.lastProjectile.getClassName();");
        assert_eq!(&*shot, class);
        let place = "$me.lastProjectile.getPosition()";
        let from = ask::<3>(&mut vm, place);
        ticks(&mut vm, 1);
        let to = ask::<3>(&mut vm, place);
        let moved: f32 = (0..3).map(|i| (to[i] - from[i]).powi(2)).sum();
        ticks(&mut vm, 31);
        vm.input("mouse", "button0", 0.);
        let [left] = ask(&mut vm, &format!("$me.getInventory({weapon}Ammo)"));
        boot::run(&mut vm, 2000);
        (waited, moved.sqrt() / 0.032, 10. - left)
    };
    // The disc and the grenade leave in the tick of the click. A disc launcher
    // needs 1.75 s for the next shot and a grenade launcher 0.9 s.
    let (waited, speed, spent) = first_shot("Disc", "LinearProjectile");
    assert!((speed - 90.).abs() < 0.1, "{speed}");
    assert_eq!((waited, spent), (1, 1.));
    let (waited, speed, spent) = first_shot("GrenadeLauncher", "GrenadeProjectile");
    assert!((speed - 47.).abs() < 0.5, "{speed}");
    assert_eq!((waited, spent), (1, 2.));
    // The barrel spins up for half a second. Then it fires every 0.15 s.
    let (waited, speed, spent) = first_shot("Chaingun", "TracerProjectile");
    assert!((speed - 425.).abs() < 0.5, "{speed}");
    assert_eq!((waited, spent), (17, 7.));
}

/// Scripts hear once that a sequence is over, and a rider goes along.
#[test]
#[ignore = "requires the local installer"]
fn sequences_end_and_riders_follow() {
    let (mut vm, _user) = join("sequences");
    vm.eval_text(
        "function Pad::onEndSequence(%d, %o, %slot) { $heard = $heard @ %slot; }
         function Pad::onMount(%d, %o, %on, %node) { $heard = $heard @ \"M\" @ %on.getName() @ %node; }
         function Pad::onUnmount(%d, %o, %on, %node) { $heard = $heard @ \"U\" @ %node; }
         datablock StaticShapeData(Pad) { shapeFile = \"station_inv_human.dts\"; };
         new StaticShape(P) { dataBlock = Pad; };
         new StaticShape(Q) { dataBlock = Pad; }; new StaticShape(R) { dataBlock = Pad; };",
    );
    check(
        &mut vm,
        &[
            (
                "return P.playThread(1, \"no such\") SPC P.playThread(4, \"activate\");",
                "0 0",
            ),
            (
                "return P.playThread(1, \"activate1\") SPC P.stopThread(2);",
                "1 0",
            ),
        ],
    );
    ticks(&mut vm, 3);
    check(&mut vm, &[("return $heard;", "")]);
    boot::run(&mut vm, 4000);
    check(
        &mut vm,
        &[
            ("return $heard;", "1"),
            // Backwards it ends again.
            ("$heard = \"\"; return P.setThreadDir(1, false);", "1"),
        ],
    );
    boot::run(&mut vm, 4000);
    check(
        &mut vm,
        &[
            ("return $heard;", "1"),
            ("$heard = \"\"; P.mountObject(Q, 0); P.mountObject(R, 3); return $heard;", "MP0MP3"),
            ("return P.getMountedObjectCount() SPC (P.getMountedObject(0) == R.getId());", "2 1"),
            ("return (P.getMountNodeObject(0) == Q.getId()) SPC (Q.getObjectMount() == P.getId());", "1 1"),
            ("P.setTransform(\"5 6 700\"); return Q.isMounted();", "1"),
        ],
    );
    ticks(&mut vm, 1);
    let [z] = ask(&mut vm, "getWord(Q.getPosition(), 2)");
    assert!((z - 700.).abs() < 5., "{z}");
    check(
        &mut vm,
        &[(
            "$heard = \"\"; P.unmountObject(Q); P.delete(); return $heard SPC R.isMounted();",
            "U0U3 0",
        )],
    );
}

/// Shooting the ground hurts and kills in the end. A click brings you back.
#[test]
#[ignore = "requires the local installer"]
fn blasts_kill_and_a_click_respawns() {
    let (mut vm, _user) = join("blasts");
    vm.eval_text(&format!(
        "$me = {ME}; $me.setInventory(Disc, 1); $me.setInventory(DiscAmmo, 15); $me.use(Disc);
         $ground = containerRayCast(\"100 100 900\", \"100 100 -900\", $TypeMasks::TerrainObjectType);
         $me.setTransform(getWords($ground, 1, 2) SPC getWord($ground, 3) + 1); $mvPitch = 1.5;"
    ));
    boot::run(&mut vm, 2000);
    vm.input("mouse", "button0", 1.);
    let mut harm = Vec::new();
    while &*vm.eval_text("return $me.getState();") != "Dead" {
        assert!(harm.len() < 400, "still alive");
        let [now] = ask(&mut vm, "$me.getDamageLevel()");
        if harm.last() != Some(&now) {
            harm.push(now);
        }
        ticks(&mut vm, 1);
    }
    vm.input("mouse", "button0", 0.);
    // The first blast must not be enough. Light armour holds 0.66.
    assert!(harm.len() > 1 && harm[1] > 0.3 && harm[1] < 0.6, "{harm:?}");
    let client = "LocalClientConnection";
    let view = format!(
        "return $me.getDamageLevel() SPC {client}.getControlObject().getClassName()
            SPC {client}.camera.mode SPC {client}.waitRespawn;"
    );
    check(&mut vm, &[(&view, "0.66 Camera playerDeath 1")]);
    // The scripts ignore clicks for two seconds.
    let alive = format!("return isObject({ME});");
    press(&mut vm, "mouse", "button0");
    check(&mut vm, &[(&alive, "0")]);
    boot::run(&mut vm, 2500);
    press(&mut vm, "mouse", "button0");
    boot::run(&mut vm, 500);
    let back = format!(
        "return ({ME} != $me) SPC {ME}.getState() SPC {ME}.getDamageLevel()
            SPC ({client}.getControlObject() == {ME}) SPC {client}.suicides;"
    );
    check(&mut vm, &[(&back, "1 Move 0 1 1")]);
    // The body stays for a while and then goes.
    check(&mut vm, &[("return isObject($me);", "1")]);
    boot::run(&mut vm, 23_000);
    check(&mut vm, &[("return isObject($me);", "0")]);
}

/// Fields, zones and sensors on a map of their own.
fn site(name: &str) -> (Vm<Sim>, Folder) {
    let (mut vm, dir) = machine(name);
    vm.eval_text(
        "datablock PlayerData(Body) {
            boundingBox = \"1 1 2\"; maxDamage = 1; cameraDefaultFov = 90;
         };
         datablock ForceFieldBareData(Door) { fadeMS = 100; teamPermiable = true; };
         datablock SensorData(Eye) { detectRadius = 50; };
         function body(%team, %at) {
            %p = new Player() { dataBlock = Body; };
            %p.setTarget(allocTarget(\"\", \"\", \"\", \"\", %team, 0, 1));
            %p.setTransform(%at); return %p;
         }
         setGravity(0);",
    );
    (vm, dir)
}

#[test]
fn closed_fields_stop_the_other_team() {
    let (mut vm, _dir) = site("field");
    vm.eval_text(
        "new ForceFieldBare(F) { dataBlock = Door; position = \"-5 0 -5\"; scale = \"10 0.5 10\"; };
         F.setTarget(allocTarget(\"\", \"\", \"\", \"\", 1, 0, 1));
         function ray() {
            return containerRayCast(\"0 -3 0\", \"0 3 0\", $TypeMasks::ForceFieldObjectType) != 0;
         }
         function run(%team) {
            $p = body(%team, \"0 -2 0\"); $p.setVelocity(\"0 10 0\");
         }",
    );
    check(&mut vm, &[("return ray();", "0")]);
    vm.eval_text("F.close();");
    ticks(&mut vm, 2);
    check(&mut vm, &[("return ray();", "0")]);
    ticks(&mut vm, 3);
    check(&mut vm, &[("return ray();", "1")]);
    for (team, passes) in [(1, true), (2, false)] {
        vm.eval_text(&format!("run({team});"));
        ticks(&mut vm, 20);
        let [y] = ask(&mut vm, "getWord($p.getPosition(), 1)");
        assert_eq!(y > 1., passes, "team {team} at {y}");
        vm.eval_text("$p.delete();");
    }
    // Whoever is inside while it closes can be found.
    vm.eval_text("F.open(); $p = body(2, \"0 0.2 0\");");
    ticks(&mut vm, 5);
    vm.eval_text("F.close();");
    check(
        &mut vm,
        &[("return $p.isInForceField() == nameToID(F);", "1")],
    );
}

#[test]
fn zones_slow_players_down() {
    let (mut vm, _dir) = site("zone");
    vm.eval_text(
        "new PhysicalZone(Z) {
            velocityMod = 0.5; appliedForce = \"0 0 0\"; position = \"-5 0 -5\";
            polyhedron = \"0 0 0 10 0 0 0 10 0 0 0 10\";
         };
         $p = body(1, \"0 -0.7 0\"); $p.setVelocity(\"0 8 0\");",
    );
    // Its box is that of its block, not of the point where it is placed.
    assert_eq!(ask(&mut vm, "Z.getWorldBox()"), [-5., 0., -5., 5., 10., 5.]);
    ticks(&mut vm, 1);
    let [speed] = ask(&mut vm, "vectorLen($p.getVelocity())");
    assert!((speed - 4.).abs() < 0.01, "{speed}");
    // Inside there is nothing more to it.
    vm.eval_text("$p.setVelocity(\"0 8 0\");");
    ticks(&mut vm, 1);
    let [speed] = ask(&mut vm, "vectorLen($p.getVelocity())");
    assert!((speed - 8.).abs() < 0.01, "{speed}");
    let again = "$p.setTransform(\"0 -0.7 0\"); $p.setVelocity(\"0 8 0\");";
    vm.eval_text(&format!("Z.deactivate(); {again}"));
    ticks(&mut vm, 1);
    let [speed] = ask(&mut vm, "vectorLen($p.getVelocity())");
    assert!((speed - 8.).abs() < 0.01, "{speed}");
}

#[test]
fn sensors_see_unless_something_jams_them() {
    let (mut vm, _dir) = site("sensor");
    vm.eval_text(
        "datablock SensorData(Jammer) { detects = false; jams = true; jamRadius = 10; };
         $eye = body(1, \"0 0 0\"); setTargetSensorData($eye.getTarget(), Eye);
         $foe = body(2, \"0 30 0\"); $friend = body(2, \"0 34 0\");
         function Body::onForceUncloak(%d, %o, %why) { $why = %why; }
         function seen() { return isTargetVisible($foe.getTarget(), 1); }",
    );
    let mut then = |code: &str, expected| {
        vm.eval_text(code);
        ticks(&mut vm, 64);
        check(&mut vm, &[("return seen();", expected)]);
    };
    then("", "1");
    then("$foe.setTransform(\"0 60 0\");", "0");
    then("$foe.setTransform(\"0 30 0\");", "1");
    then("$foe.setPassiveJammed(true);", "0");
    then("Eye.detectsPassiveJammed = true;", "1");
    then("$foe.setCloaked(true);", "0");
    then("$foe.setCloaked(false);", "1");
    then("setTargetSensorData($friend.getTarget(), Jammer);", "0");
    then("$friend.setTransform(\"0 60 0\");", "1");
    // A body in between, and what scripts decide themselves.
    then("$wall = body(1, \"0 15 0\");", "0");
    then("setTargetAlwaysVisMask($foe.getTarget(), 2);", "1");
    // An enemy jammer uncovers cloaked players.
    vm.eval_text(
        "$foe.setCloaked(true); $wall.setTransform(\"0 32 0\");
         setTargetSensorData($wall.getTarget(), Jammer);",
    );
    ticks(&mut vm, 64);
    check(
        &mut vm,
        &[
            ("return $why;", "jammed"),
            ("return $foe.canCloak();", "jammed"),
            ("return $eye.canCloak();", "true"),
        ],
    );
}
