//! Turrets and other things that players put down, through the stock scripts.
use super::{
    bases::{is_true, join},
    play::{ask, ticks},
    *,
};

/// `$turret` is the first big turret of team 1, and `$foe` an enemy who hangs
/// in the air in front of it.
fn guard(name: &str) -> (Vm<Sim>, Folder) {
    let (mut vm, user) = join(name, "Katabatic");
    vm.eval_text(
        "list(Turret); $turret = first(TurretBaseLarge, 1); setGravity(0);
         $foe = new Player() { dataBlock = HeavyMaleHumanArmor; };
         $foeClient = new ScriptObject() { team = 2; name = addTaggedString(\"Foe\"); };
         $foe.client = $foeClient; $foeClient.player = $foe;
         $foe.team = 2; $foe.setTarget(allocTarget('Foe', '', '', '', 2, 0, 1));
         function place(%far, %up) {
            $foe.setTransform(vectorAdd($turret.getMuzzlePoint(0), \"0 \" @ %far SPC %up));
            $foe.setVelocity(\"0 0 0\"); $foe.setDamageLevel(0);
         }",
    );
    (vm, user)
}

/// Give the turret another barrel once it has folded up.
fn change_barrel(vm: &mut Vm<Sim>, barrel: &str) {
    vm.eval_text("$foe.setTransform(\"0 0 900\");");
    ticks(vm, 200);
    vm.eval_text(&format!(
        "$turret.unmountImage(0); $turret.mountImage({barrel}, 0, false);
         $turret.setEnergyLevel(150);"
    ));
}

#[test]
#[ignore = "requires the local installer"]
fn every_barrel_hits_who_comes_close() {
    let (mut vm, _user) = guard("barrels");
    for (barrel, far, heat) in [
        ("PlasmaBarrelLarge", 50, 0),
        ("ELFBarrelLarge", 30, 0),
        ("MortarBarrelLarge", 60, 0),
        ("MissileBarrelLarge", 60, 1),
        ("AABarrelLarge", 50, 1),
    ] {
        change_barrel(&mut vm, barrel);
        vm.eval_text(&format!("place({far}, 25); $near = 999; $low = 999;"));
        for _ in 0..200 {
            vm.eval_text(&format!("$foe.setHeat({heat});"));
            ticks(&mut vm, 1);
            vm.eval_text(
                "$foeAt = getBoxCenter($foe.getWorldBox());
                 if (isObject($turret.lastProjectile)) $near = mMin($near,
                    vectorDist($turret.lastProjectile.position, $foeAt));
                 $low = mMin($low, $foe.getEnergyLevel());",
            );
        }
        let hit = match barrel {
            // It bounces off and goes off later.
            "MortarBarrelLarge" => "$near < 3",
            "ELFBarrelLarge" => "$low < 1 && $foe.getDamageLevel() > 0",
            _ => "$foe.getDamageLevel() > 0.2",
        };
        let state = vm.eval_text(
            "return $turret.getTargetObject() SPC $turret.getImageState(0) SPC $near SPC $low
                SPC $foe.getDamageLevel() SPC $foe.getState();",
        );
        assert!(is_true(&mut vm, hit), "{barrel}: {state}");
    }
    // Cold targets are safe from seekers.
    change_barrel(&mut vm, "MissileBarrelLarge");
    vm.eval_text("place(60, 25); $foe.setHeat(0);");
    ticks(&mut vm, 100);
    assert!(is_true(&mut vm, "$turret.getTargetObject() == -1"));
}

#[test]
#[ignore = "requires the local installer"]
fn turrets_need_power_a_clear_view_and_an_enemy() {
    let (mut vm, _user) = guard("guard");
    change_barrel(&mut vm, "PlasmaBarrelLarge");
    let sees = "$turret.getTargetObject() == $foe";
    vm.eval_text("place(50, 25);");
    ticks(&mut vm, 60);
    assert!(is_true(&mut vm, sees));
    vm.eval_text("setTargetSensorGroup($foe.getTarget(), 1);");
    ticks(&mut vm, 20);
    assert!(!is_true(&mut vm, sees));
    vm.eval_text("setTargetSensorGroup($foe.getTarget(), 2);");
    ticks(&mut vm, 60);
    assert!(is_true(&mut vm, sees));
    vm.eval_text(
        "$group = $turret.getGroup(); while ($group.powerCount > 0) $group.updatePowerCount(-1);",
    );
    ticks(&mut vm, 60);
    assert!(!is_true(&mut vm, "$turret.isPowered()"));
    assert!(!is_true(&mut vm, sees));
    vm.eval_text("$group.updatePowerCount(1); place(50, 25);");
    ticks(&mut vm, 60);
    assert!(is_true(&mut vm, sees));
    // Under the ground.
    vm.eval_text("place(50, -60);");
    ticks(&mut vm, 40);
    assert!(!is_true(&mut vm, sees));
    // It folds up again after a while.
    ticks(&mut vm, 200);
    assert!(is_true(&mut vm, "$turret.getImageState(0) $= Dead"));
}

/// Someone at the command map can take over a turret.
#[test]
#[ignore = "requires the local installer"]
fn a_client_steers_a_turret() {
    let (mut vm, _user) = guard("steer");
    change_barrel(&mut vm, "PlasmaBarrelLarge");
    vm.eval_text("serverCmdControlObject($client, $turret.getTarget());");
    ticks(&mut vm, 100);
    assert!(is_true(&mut vm, "$client.getControlObject() == $turret"));
    assert!(is_true(&mut vm, "$turret.getImageState(0) $= Ready"));
    vm.eval_text("$old = $turret.getEyeVector(); $mvYaw = 0.1; $mvPitch = -0.05;");
    ticks(&mut vm, 1);
    vm.eval_text("$new = $turret.getEyeVector(); $shot = $turret.getMuzzleVector(0);");
    // 40 degrees for each radian.
    let [turned, tilted, off] = ask(
        &mut vm,
        "mRadToDeg(mAcos(vectorDot(getWords($old, 0, 1) SPC 0,
            vectorNormalize(getWords($new, 0, 1) SPC 0)))) SPC
         mRadToDeg(mAsin(getWord($new, 2))) SPC vectorDist($new, $shot)",
    );
    assert!((turned - 4.).abs() < 0.1, "{turned}");
    assert!((tilted - 2.).abs() < 0.1, "{tilted}");
    // The shot goes to the middle of the view, from beside it.
    assert!(off < 0.02, "{off}");
    vm.input("mouse", "button0", 1.);
    ticks(&mut vm, 4);
    vm.input("mouse", "button0", 0.);
    assert!(is_true(&mut vm, "isObject($turret.lastProjectile)"));
}

/// The barrel pack swaps the barrel, once the turret has folded up.
#[test]
#[ignore = "requires the local installer"]
fn a_barrel_pack_changes_the_barrel() {
    let (mut vm, _user) = guard("swap");
    let has = "$turret.getMountedImage(0).getName() $= MortarBarrelLarge";
    vm.eval_text(
        "$at = $turret.getWorldBoxCenter();
         $me.setTransform(vectorAdd($at, \"0 -4 0\") SPC \"0 0 1 0\"); $me.setVelocity(\"0 0 0\");
         $drop = getWord($at, 2) - getWord($me.getEyeTransform(), 2);
         $me.setTransform(vectorAdd($at, \"0 -4 \" @ $drop) SPC \"0 0 1 0\");
         $me.setInventory(MortarBarrelPack, 1, true); $me.use(Backpack);",
    );
    ticks(&mut vm, 30);
    assert!(is_true(&mut vm, has));
    assert!(is_true(&mut vm, "$me.getInventory(MortarBarrelPack) == 0"));
}

/// Look at the floor and put something there, as a player does: hold the key
/// for the pack to see whether it fits, and let go to place it.
fn deploy(vm: &mut Vm<Sim>, item: &str) -> String {
    vm.eval_text(&format!(
        "$mvPitch = 0.6 - mAsin(-getWord($me.getEyeVector(), 2));
         $me.setInventory({item}, 1, true); $me.deploySensors = 1; $said = \"\"; $made = 0;"
    ));
    ticks(vm, 1);
    vm.eval_text("$mvPitch = 0; useBackPack(true);");
    ticks(vm, 4);
    vm.eval_text("useBackPack(false);");
    ticks(vm, 4);
    vm.eval_text(
        "$group = nameToID(\"MissionCleanup/Deployables\");
         if ($group != -1) $made = $group.getObject($group.getCount() - 1);
         return $said $= \"\" && isObject($made) ? $made.getDatablock().getName() : $said;",
    )
    .to_string()
}

#[test]
#[ignore = "requires the local installer"]
fn players_deploy_turrets_sensors_and_stations() {
    let (mut vm, _user) = join("deploy", "Katabatic");
    vm.eval_text(
        "function messageClient(%client, %type, %text) { $said = $said @ getTaggedString(%text); }
         $station = first(StationInventory, 1); $inside = $station.getPosition();
         function spot(%middle, %size, %kind) {
            for (%i = 0; %i < 4000; %i++) {
               %x = getWord(%middle, 0) + (getRandom() - 0.5) * %size;
               %y = getWord(%middle, 1) + (getRandom() - 0.5) * %size;
               %z = getWord(%middle, 2);
               %hit = containerRayCast(%x SPC %y SPC %z + 2, %x SPC %y SPC %z - 700, -1);
               if (getWord(%hit, 6) > 0.995 && %hit.getClassName() $= %kind)
                  return getWords(%hit, 1, 3);
            }
         }
         function place(%foe, %from) {
            for (%i = 0; %i < 8; %i++) {
               %to = vectorAdd(%from, 25 * mCos(%i) SPC 25 * mSin(%i) SPC 10);
               if (!containerRayCast(%from, %to, -1, $made)) %foe.setTransform(%to);
            }
         }
         function stand(%spot) {
            $me.setTransform(%spot SPC \"0 0 1 0\"); $me.setVelocity(\"0 0 0\");
         }",
    );
    let outside = "stand(spot(\"0 0 800\", 600, TerrainBlock));";
    for (item, made) in [
        ("MotionSensorDeployable", "DeployedMotionSensor"),
        ("PulseSensorDeployable", "DeployedPulseSensor"),
        ("InventoryDeployable", "DeployedStationInventory"),
        ("TurretOutdoorDeployable", "TurretDeployedOutdoor"),
    ] {
        vm.eval_text(outside);
        ticks(&mut vm, 20);
        assert_eq!(deploy(&mut vm, item), made);
        assert!(is_true(&mut vm, "$me.getMountedImage(2) == 0"));
        assert!(is_true(
            &mut vm,
            "vectorDist($made.position, $me.position) < 5"
        ));
    }
    // The new turret looks after its team without any power.
    vm.eval_text(
        "$foeClient = new ScriptObject() { team = 2; name = addTaggedString(\"Foe\"); };
         $foe = new Player() { dataBlock = HeavyMaleHumanArmor; };
         $foe.client = $foeClient; $foeClient.player = $foe;
         $foe.team = 2; $foe.setTarget(allocTarget('Foe', '', '', '', 2, 0, 1));
         setGravity(0); $from = vectorAdd($made.position, \"0 0 1\");
         place($foe, $from);",
    );
    ticks(&mut vm, 200);
    assert!(is_true(&mut vm, "$made.getTargetObject() == $foe"));
    assert!(is_true(&mut vm, "$foe.getDamageLevel() > 0.1"));
    vm.eval_text("$foe.delete(); setGravity(-20);");

    // The other kind only holds on to buildings.
    let only = deploy(&mut vm, "TurretIndoorDeployable");
    assert!(only.contains("on a solid surface"), "{only}");
    // Not every place on this floor of the base has enough of it ahead. A wall
    // there gets the turret instead, and then no other may be near.
    let placed = (0..10).any(|_| {
        vm.eval_text(
            "if (isObject($made)) $made.delete();
             do $spot = spot($inside, 16, InteriorInstance);
             while (mAbs(getWord($spot, 2) - getWord($inside, 2)) > 0.5);
             stand($spot);",
        );
        ticks(&mut vm, 20);
        deploy(&mut vm, "TurretIndoorDeployable") == "TurretDeployedFloorIndoor"
    });
    assert!(placed);
}
