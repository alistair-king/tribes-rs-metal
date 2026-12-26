//! Vehicles through the stock scripts, from the pad to the wreck.
use super::{
    bases::{is_true, join},
    play::{ask, ticks},
    *,
};

/// Katabatic gets `$spot`, an open place, and `make`, which puts a new vehicle
/// of team 1 so many metres above it.
pub(super) const FIELD: &str = "
        function height(%x, %y) {
            return getWord(containerRayCast(%x SPC %y SPC 900, %x SPC %y SPC -900,
               $TypeMasks::TerrainObjectType), 3);
         }
         function look() {
         $best = 999;
         for (%x = -400; %x < 400; %x += 40) for (%y = -400; %y < 400; %y += 40) {
            %z = height(%x, %y);
            %off = 0;
            for (%a = -20; %a <= 20 && %off < $best; %a += 20)
               for (%b = -20; %b <= 60; %b += 20)
                  if ((%d = mAbs(height(%x + %a, %y + %b) - %z)) > %off) %off = %d;
            if (%off < $best) { $best = %off; $spot = %x SPC %y SPC %z; }
         }
         }
         look();
         function make(%kind, %up) {
            if (isObject($car)) $car.delete();
            $me.setTransform(vectorAdd($spot, \"0 -30 1\"));
            $car = %kind.create(1);
            $car.setTransform(vectorAdd($spot, \"0 0 \" @ %up) SPC \"0 0 1 0\");
            MissionCleanup.add($car);
         }
         function board(%node) { Armor::onCollision($me.getDatablock(), $me, $car, %node); }";

fn field(name: &str) -> (Vm<Sim>, Folder) {
    let (mut vm, user) = join(name, "Katabatic");
    vm.eval_text(FIELD);
    (vm, user)
}

fn say(vm: &mut Vm<Sim>, code: &str) -> Rc<str> {
    vm.eval_text(&format!("return {code};"))
}
fn hold(vm: &mut Vm<Sim>, key: &str, count: u32) {
    vm.input("keyboard", key, 1.);
    ticks(vm, count);
    vm.input("keyboard", key, 0.);
}

#[test]
#[ignore = "requires the local installer"]
fn a_pad_makes_a_vehicle_for_its_pilot() {
    let (mut vm, _user) = join("pad", "Katabatic");
    vm.eval_text(
        "$pad = first(StationVehiclePad, 1);
         $me.setTransform(vectorAdd($pad.station.getPosition(), \"0 0 1\"));",
    );
    ticks(&mut vm, 30);
    assert!(is_true(&mut vm, "$me.station == $pad.station"));
    vm.eval_text(
        "$client.setVehicleTeleportEnabled(false); commandToServer('buyVehicle', ScoutFlyer);",
    );
    // It comes out some metres up and stays there for its first seconds.
    ticks(&mut vm, 30);
    vm.eval_text("$car = $me.lastVehicle;");
    assert!(is_true(
        &mut vm,
        "$car.getDatablock().getName() $= ScoutFlyer"
    ));
    ticks(&mut vm, 200);
    let [x, y, up] = ask(&mut vm, "vectorSub($car.getPosition(), $pad.getPosition())");
    assert!(x.hypot(y) < 4. && up > 5., "{x} {y} {up}");

    // Whoever walks into it gets in, even on foot.
    vm.eval_text(
        "$box = $car.getWorldBox();
         $me.setTransform(vectorAdd(getBoxCenter($box), \"0 0 3\"));
         $me.setVelocity(\"0 0 -2\");",
    );
    ticks(&mut vm, 40);
    for check in [
        "$me.getObjectMount() == $car",
        "$me.getControlObject() == $car",
        "$car.getControllingClient() == $client.getId()",
        "$car.getMountNodeObject(0) == $me",
        "$me.getMountedImage(0) == 0",
        "$client.getControlObject() == $me",
    ] {
        assert!(is_true(&mut vm, check), "{check}");
    }
    // Jumping leaves it. The pilot gets the weapon back and steers alone.
    hold(&mut vm, "space", 2);
    for check in [
        "!$me.isMounted()",
        "$me.getControlObject() == 0",
        "$car.getControllingClient() == 0",
        "$me.getMountedImage(0) != 0",
        "vectorDist($me.getPosition(), $car.getPosition()) > 2",
    ] {
        assert!(is_true(&mut vm, check), "{check}");
    }
}

#[test]
#[ignore = "requires the local installer"]
fn buyers_are_put_into_their_vehicle() {
    let (mut vm, _user) = join("teleport", "Katabatic");
    vm.eval_text(
        "$pad = first(StationVehiclePad, 1);
         $me.setTransform(vectorAdd($pad.station.getPosition(), \"0 0 1\"));",
    );
    ticks(&mut vm, 30);
    vm.eval_text("commandToServer('buyVehicle', ScoutVehicle);");
    ticks(&mut vm, 150);
    assert!(is_true(&mut vm, "!$me.isMounted()"));
    ticks(&mut vm, 60);
    assert!(is_true(
        &mut vm,
        "$me.getObjectMount() == $me.lastVehicle && $me.isMounted()"
    ));
}

#[test]
#[ignore = "requires the local installer"]
fn every_vehicle_moves_and_turns() {
    let (mut vm, _user) = field("drive");
    // How high each one's middle floats, and its speed after two seconds.
    for (kind, up, height, speed) in [
        ("ScoutFlyer", 5, 4.0..6.5, 28.0..40.),
        ("BomberFlyer", 11, 3.0..6.5, 18.0..30.),
        ("HAPCFlyer", 11, 5.0..12., 14.0..28.),
        ("ScoutVehicle", 5, 1.5..2., 28.0..42.),
        ("AssaultVehicle", 5, 1.8..3.6, 20.0..30.),
        ("MobileBaseVehicle", 5, 2.0..2.6, 7.0..15.),
    ] {
        vm.eval_text(&format!("make({kind}, {up});"));
        ticks(&mut vm, 160);
        let [up] = ask(
            &mut vm,
            "getWord($car.getPosition(), 2) - getWord($spot, 2)",
        );
        assert!(height.contains(&up), "{kind} floats at {up}");
        vm.eval_text("board(0);");
        assert!(is_true(&mut vm, "$me.getObjectMount() == $car"), "{kind}");
        vm.input("keyboard", "e", 1.);
        ticks(&mut vm, 64);
        let [x, y, z] = ask(&mut vm, "$car.getVelocity()");
        assert!(speed.contains(&y) && x.abs() < 1., "{kind} at {x} {y} {z}");
        // The pilot goes along and looks where the vehicle goes.
        assert!(is_true(
            &mut vm,
            "vectorDist($me.getPosition(), $car.getPosition()) < 8
             && vectorDist($me.getVelocity(), $car.getVelocity()) < 1.5"
        ));
        // To the right is clockwise.
        vm.eval_text("$mvYaw = 2.5;");
        ticks(&mut vm, 24);
        let [x, y, _] = ask(&mut vm, "$car.getForwardVector()");
        assert!(x > 0.05 && y > 0., "{kind} looks {x} {y}");
        vm.input("keyboard", "e", 0.);
        vm.eval_text("$me.getDatablock().doDismount($me, true);");
        assert!(is_true(&mut vm, "!$me.isMounted()"));
        // It takes four seconds until one can get in again.
        vm.eval_text("$me.setTransform(vectorAdd($spot, \"0 -30 1\"));");
        ticks(&mut vm, 130);
    }
}

#[test]
#[ignore = "requires the local installer"]
fn gunners_steer_the_turret_of_a_vehicle() {
    let (mut vm, _user) = field("gunner");
    for (kind, up, shots) in [
        (
            "AssaultVehicle",
            3,
            &["AssaultChaingunBullet", "AssaultMortar"][..],
        ),
        (
            "BomberFlyer",
            60,
            &["BomberFusionBolt", "BomberBomb", "BomberTargeter"],
        ),
    ] {
        vm.eval_text(&format!("make({kind}, {up});"));
        ticks(&mut vm, 90);
        vm.eval_text("board(1); $gun = $me.vehicleTurret; $was = $car.getDamageLevel();");
        ticks(&mut vm, 40);
        for check in [
            "$gun.getObjectMount() == $car",
            "$me.getControlObject() == $gun",
            "$gun.getControllingClient() == $client.getId()",
            "$was == 0",
        ] {
            assert!(is_true(&mut vm, check), "{kind}: {check}");
        }
        // The turret turns with the mouse while the vehicle stays.
        let [x, ..] = ask::<3>(&mut vm, "$gun.getMuzzleVector(2)");
        vm.eval_text("$mvYaw = 0.5;");
        ticks(&mut vm, 20);
        let [now, ..] = ask::<3>(&mut vm, "$gun.getMuzzleVector(2)");
        let [turned, ..] = ask::<3>(&mut vm, "$car.getForwardVector()");
        assert!(
            now > x + 0.1 && turned.abs() < 0.05,
            "{kind}: {x} {now} {turned}"
        );
        for (number, shot) in shots.iter().enumerate() {
            vm.eval_text(&format!(
                "$gun.lastProjectile = \"\"; $car.setEnergyLevel(400);
                 commandToServer('setVehicleWeapon', {});",
                number + 1
            ));
            ticks(&mut vm, 40);
            vm.input("mouse", "button0", 1.);
            ticks(&mut vm, 12);
            vm.input("mouse", "button0", 0.);
            let fired = say(&mut vm, "$gun.lastProjectile.getDatablock().getName()");
            assert_eq!(&*fired, *shot, "{kind}");
            ticks(&mut vm, 60);
        }
        hold(&mut vm, "space", 2);
        assert!(is_true(
            &mut vm,
            "$gun.getControllingClient() == 0 && !$me.isMounted()"
        ));
        ticks(&mut vm, 130);
    }
}

#[test]
#[ignore = "requires the local installer"]
fn a_mobile_base_deploys_when_its_driver_leaves() {
    let (mut vm, _user) = field("mpb");
    vm.eval_text("make(MobileBaseVehicle, 4);");
    ticks(&mut vm, 200);
    vm.eval_text("board(0);");
    ticks(&mut vm, 100);
    assert!(!is_true(&mut vm, "$car.deployed"));
    hold(&mut vm, "space", 2);
    vm.eval_text("$me.setTransform(vectorAdd($spot, \"0 -30 1\"));");
    ticks(&mut vm, 400);
    for check in [
        "$car.deployed",
        "$car.station.getObjectMount() == $car",
        "$car.turret.getObjectMount() == $car",
        "$car.turret.getMountedImage(0).getName() $= MissileBarrelLarge",
        // The shield closes when the walls are up.
        "vectorDist($car.shield.getPosition(), $car.getPosition()) < 12",
    ] {
        assert!(is_true(&mut vm, check), "{check}");
    }
    // Getting in again folds it up.
    vm.eval_text("board(0);");
    ticks(&mut vm, 200);
    assert!(is_true(
        &mut vm,
        "!$car.deployed && $me.getObjectMount() == $car"
    ));
    hold(&mut vm, "e", 60);
    let [_, speed, _] = ask(&mut vm, "$car.getVelocity()");
    assert!(speed > 5., "{speed}");
}

#[test]
#[ignore = "requires the local installer"]
fn crashes_wreck_vehicles_and_throw_people_out() {
    let (mut vm, _user) = field("crash");
    vm.eval_text(
        "make(ScoutFlyer, 5); board(0); $car.setEnergyLevel(0); $car.setRechargeRate(0);
         package Watch { function VehicleData::onImpact(%data, %car, %other, %vec, %speed) {
            $impact = %speed; Parent::onImpact(%data, %car, %other, %vec, %speed); } };
         activatePackage(Watch);",
    );
    // There is a hill ahead.
    hold(&mut vm, "e", 160);
    ticks(&mut vm, 30);
    for check in [
        "$impact > 20",
        "!isObject($car)",
        "!$me.isMounted()",
        "$me.getDamageLevel() > 0",
    ] {
        assert!(
            is_true(&mut vm, check),
            "{check}: {}",
            say(&mut vm, "$impact SPC $car.getDamageLevel() SPC $car.getEnergyLevel() SPC $car.getDamageState() SPC $car.getDatablock().destroyedLevel SPC $car.getTransform() SPC $me.getDamageLevel()")
        );
    }

    // Players are run over, and thrown aside.
    vm.eval_text(
        "make(ScoutVehicle, 3);
         $foe = new Player() { dataBlock = LightMaleHumanArmor; };
         $foe.setTransform(vectorAdd($spot, \"0 30 0.1\"));",
    );
    ticks(&mut vm, 40);
    vm.eval_text("$car.setVelocity(\"0 40 0\");");
    ticks(&mut vm, 60);
    assert!(is_true(&mut vm, "$foe.getDamageLevel() > 0.1"));
    assert!(is_true(&mut vm, "getWord($car.getVelocity(), 1) > 5"));
    // On foot one slows down again.
    assert!(is_true(&mut vm, "vectorLen($foe.getVelocity()) < 20"));

    // An impulse beside the middle turns a vehicle, and one that lies on its
    // back is lost.
    vm.eval_text(
        "make(ScoutFlyer, 60);
         $car.applyImpulse(vectorAdd($car.getPosition(), \"3 0 0\"), \"0 100 0\");",
    );
    ticks(&mut vm, 4);
    let [x, y, _] = ask(&mut vm, "$car.getForwardVector()");
    assert!(x < -0.01 && y > 0.5, "{x} {y}");
    vm.eval_text(
        "make(ScoutVehicle, 2); $car.setTransform(vectorAdd($spot, \"0 0 2\") SPC \"0 1 0 3.1\");",
    );
    ticks(&mut vm, 100);
    assert!(is_true(&mut vm, "!isObject($car)"));
}

#[test]
#[ignore = "requires the local installer"]
fn vehicles_stop_shots_with_their_shape() {
    let (mut vm, _user) = field("shape");
    vm.eval_text(
        "make(ScoutFlyer, 6); $at = $car.getPosition();
         function through(%x, %y) {
            %up = vectorAdd($at, %x SPC %y SPC 20); %down = vectorAdd($at, %x SPC %y SPC -5);
            return firstWord(containerRayCast(%up, %down, $TypeMasks::VehicleObjectType)) == $car;
         }",
    );
    assert!(is_true(&mut vm, "through(0, 0)"));
    // The corner of its bounds is empty.
    assert!(is_true(&mut vm, "!through(3.4, 5.5)"));
}
