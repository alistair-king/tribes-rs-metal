//! Every stock weapon, pack and grenade, through the stock scripts.
use super::{
    folder,
    play::{ask, host, press, ticks, wait_for_match, ME},
    *,
};

/// Join and stand on a flat place in the air, facing north. `$foe` stands
/// `far` metres ahead.
fn duel(name: &str, far: f32) -> (Vm<Sim>, Folder) {
    let user = folder(name);
    let mut vm = host(&user, "Katabatic", &[]);
    vm.seed_random(1);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    boot::run(&mut vm, 1000);
    vm.eval_text(&format!(
        "$me = {ME}; $client = LocalClientConnection;
         $spot = \"100 100 400\"; setGravity(0);
         function reset() {{
            $me.setTransform($spot SPC \"0 0 1 0\"); $me.setVelocity(\"0 0 0\");
            $me.setEnergyLevel(60); $me.setDamageLevel(0);
         }}
         function arm(%weapon, %ammo) {{
            $me.setInventory(%weapon, 1, true);
            if (%ammo !$= \"\") $me.setInventory(%ammo, 5, true);
            $me.use(%weapon); $me.lastProjectile = \"\";
         }}
         $foeClient = new ScriptObject() {{ team = 2; name = addTaggedString(\"Foe\"); }};
         $foe = new Player() {{ dataBlock = LightMaleHumanArmor; }};
         $foe.setTransform(vectorAdd($spot, \"0 {far} 0\")); $foe.team = 2;
         $foe.setTarget(allocTarget('Foe', '', '', '', 2, 0, 1));
         $foe.setRechargeRate(0.256); $foe.setEnergyLevel(60);
         $mvPitch = 0; reset();"
    ));
    (vm, user)
}
fn arm(vm: &mut Vm<Sim>, weapon: &str, ammo: &str) {
    vm.eval_text(&format!("arm({weapon}, \"{ammo}\");"));
    boot::run(vm, 2500);
    vm.eval_text("reset();");
}
/// Hold the trigger for some ticks.
fn hold(vm: &mut Vm<Sim>, count: u32) {
    vm.input("mouse", "button0", 1.);
    ticks(vm, count);
    vm.input("mouse", "button0", 0.);
}

fn number(vm: &mut Vm<Sim>, code: &str) -> f32 {
    let [n] = ask(vm, code);
    n
}
fn words(vm: &mut Vm<Sim>, code: &str) -> String {
    vm.eval_text(&format!("return {code};")).to_string()
}

#[test]
#[ignore = "requires the local installer"]
fn direct_shots_hurt_as_much_as_the_scripts_say() {
    let (mut vm, _user) = duel("direct", 8.);
    vm.eval_text("$me.setInventory(EnergyPack, 1, true);");
    // Face to face, as a shock lance does more damage from behind.
    vm.eval_text("$foe.setTransform(vectorAdd($spot, \"0 8 0\") SPC \"0 0 1 3.1416\");");
    for (weapon, projectile, kind, scale) in [
        ("Blaster", "EnergyBolt", "Blaster", 1.),
        // To the head, with full energy.
        ("SniperRifle", "BasicSniperShot", "Laser", 1.3),
        ("ShockLance", "BasicShocker", "ShockLance", 1.),
    ] {
        arm(&mut vm, weapon, "");
        vm.eval_text("$foe.setDamageLevel(0);");
        hold(&mut vm, 2);
        ticks(&mut vm, 20);
        let hurt = number(&mut vm, "$foe.getDamageLevel()");
        let full = number(
            &mut vm,
            &format!(
                "{projectile}.directDamage * LightMaleHumanArmor.damageScale[$DamageType::{kind}]"
            ),
        );
        let ratio = hurt / full / scale;
        assert!((0.95..1.001).contains(&ratio), "{weapon}: {hurt} of {full}");
    }
    let state = words(&mut vm, "$foe.getState()");
    assert_eq!(state, "Move");
}

/// Launch a missile at something warm that moves sideways.
fn launch_missile(vm: &mut Vm<Sim>) {
    arm(vm, "MissileLauncher", "MissileLauncherAmmo");
    // It takes half a second to lock on to something hot.
    for tick in 1..20 {
        vm.eval_text("$foe.setHeat(1);");
        ticks(vm, 1);
        let locked = number(vm, "$me.getLockedTarget() == $foe") == 1.;
        assert_eq!(locked, tick >= 16, "{tick}");
    }
    hold(vm, 2);
    vm.eval_text("$foe.setVelocity(\"15 0 0\");");
}

#[test]
#[ignore = "requires the local installer"]
fn a_missile_follows_warm_enemies() {
    let (mut vm, _user) = duel("missile", 100.);
    launch_missile(&mut vm);
    assert!(number(&mut vm, "$me.getInventory(MissileLauncherAmmo)") == 4.);
    ticks(&mut vm, 90);
    assert!(number(&mut vm, "$foe.getDamageLevel()") > 0.3);
    // Nothing locks on to a friend.
    vm.eval_text(
        "setTargetSensorGroup($foe.getTarget(), 1); $foe.setDamageLevel(0);
                  $foe.setTransform(\"100 200 400\"); $foe.setVelocity(\"0 0 0\"); reset();",
    );
    for _ in 0..30 {
        vm.eval_text("$foe.setHeat(1);");
        ticks(&mut vm, 1);
    }
    assert_eq!(number(&mut vm, "$me.isLocked()"), 0.);
}

#[test]
#[ignore = "requires the local installer"]
fn a_flare_draws_a_missile_away() {
    let (mut vm, _user) = duel("flare", 100.);
    launch_missile(&mut vm);
    vm.eval_text(
        "$flare = new FlareProjectile() {
            dataBlock = FlareGrenadeProj; initialPosition = \"90 170 400\";
            initialDirection = \"-1 0 0\"; sourceObject = $foe; sourceSlot = 0;
         };
         FlareSet.add($flare);",
    );
    ticks(&mut vm, 90);
    assert_eq!(number(&mut vm, "$foe.getDamageLevel()"), 0.);
}

#[test]
#[ignore = "requires the local installer"]
fn beams_work_while_the_trigger_is_held() {
    let (mut vm, _user) = duel("beams", 15.);
    arm(&mut vm, "ELFGun", "");
    vm.input("mouse", "button0", 1.);
    ticks(&mut vm, 30);
    let energy = number(&mut vm, "$foe.getEnergyLevel()");
    assert!((30.0..45.).contains(&energy), "{energy}");
    vm.input("mouse", "button0", 0.);
    ticks(&mut vm, 60);
    let rate = number(&mut vm, "$foe.getRechargeRate()");
    assert!((rate - 0.256).abs() < 1e-4, "{rate}");
    assert_eq!(number(&mut vm, "isObject($me.lastProjectile)"), 0.);

    arm(&mut vm, "TargetingLaser", "");
    hold(&mut vm, 10);
    let shot = words(&mut vm, "$me.lastProjectile.getClassName()");
    assert_eq!(shot, "TargetProjectile");

    // The repair pack puts a gun in the player's hands. It reaches 10 m.
    vm.eval_text(
        "$foe.setTransform(vectorAdd($spot, \"0 8 0\")); $foe.setDamageLevel(0.4);
         $me.setInventory(RepairPack, 1, true); $me.use(Backpack);",
    );
    boot::run(&mut vm, 1500);
    let gun = words(&mut vm, "$me.getMountedImage(0).getName()");
    assert_eq!(gun, "RepairGunImage");
    vm.eval_text("reset();");
    hold(&mut vm, 60);
    let damage = number(&mut vm, "$foe.getDamageLevel()");
    assert!((0.28..0.36).contains(&damage), "{damage}");
    ticks(&mut vm, 20);
    let rate = number(&mut vm, "$foe.getRepairRate()");
    assert!(rate.abs() < 1e-6, "{rate}");
}

/// Change the pack for another one and turn it on.
fn wear(vm: &mut Vm<Sim>, old: &str, new: &str) {
    vm.eval_text(&format!(
        "$me.setInventory({old}, 0); $me.setInventory({new}, 1, true);
         reset(); $me.use(Backpack);"
    ));
}

#[test]
#[ignore = "requires the local installer"]
fn packs_change_the_player() {
    let (mut vm, _user) = duel("packs", 15.);
    let rate = number(&mut vm, "$me.getRechargeRate()");
    vm.eval_text("$me.setInventory(EnergyPack, 1, true);");
    ticks(&mut vm, 2);
    let boost = number(&mut vm, "$me.getRechargeRate()") - rate;
    let expected = number(&mut vm, "EnergyPackImage.rechargeRateBoost");
    assert!((boost - expected).abs() < 1e-4, "{boost}");

    wear(&mut vm, "EnergyPack", "CloakingPack");
    ticks(&mut vm, 20);
    assert_eq!(words(&mut vm, "$me.isCloaked()"), "1");
    assert!(number(&mut vm, "$me.getEnergyLevel()") < 58.);

    // Damage costs energy behind a shield.
    wear(&mut vm, "CloakingPack", "ShieldPack");
    ticks(&mut vm, 10);
    assert_eq!(words(&mut vm, "$me.isCloaked()"), "0");
    let before = number(&mut vm, "$me.getEnergyLevel()");
    vm.eval_text("$me.damage($foe, $me.getPosition(), 0.1, $DamageType::Disc);");
    assert_eq!(number(&mut vm, "$me.getDamageLevel()"), 0.);
    assert!(number(&mut vm, "$me.getEnergyLevel()") < before - 1.);

    wear(&mut vm, "ShieldPack", "SensorJammerPack");
    ticks(&mut vm, 20);
    assert!(number(&mut vm, "$me.getEnergyLevel()") < 60.);
}

/// Put both players on level ground, 6 m apart.
fn land(vm: &mut Vm<Sim>) {
    vm.eval_text(
        "function ground(%x, %y) {
            return containerRayCast(%x SPC %y SPC 900, %x SPC %y SPC -900,
                                    $TypeMasks::TerrainObjectType);
         }
         function level(%x, %y) {
            for (%i = -8; %i <= 8; %i += 4) for (%j = -8; %j <= 8; %j += 4)
               if (getWord(ground(%x + %i, %y + %j), 6) < 0.995) return false;
            // The turrets of a base would join in.
            InitContainerRadiusSearch(getWords(ground(%x, %y), 1, 3), 200,
                                      $TypeMasks::TurretObjectType);
            return containerSearchNext() == 0;
         }
         function land() {
            for (%x = -400; %x < 400; %x += 16) for (%y = -400; %y < 400; %y += 16)
               if (level(%x, %y)) return getWords(ground(%x, %y), 1, 3);
         }
         $spot = vectorAdd(land(), \"0 0 0.1\"); setGravity(-20); reset();
         $foe.setTransform(vectorAdd($spot, \"0 6 0.3\")); $foe.setVelocity(\"0 0 0\");",
    );
    boot::run(vm, 1000);
    assert_eq!(number(vm, "vectorLen($me.getVelocity()) < 0.1"), 1.);
}

#[test]
#[ignore = "requires the local installer"]
fn a_satchel_charge_waits_for_its_owner() {
    let (mut vm, _user) = duel("satchel", 15.);
    land(&mut vm);
    vm.eval_text("$me.setInventory(SatchelCharge, 1, true); $me.use(Backpack);");
    ticks(&mut vm, 60);
    assert_eq!(words(&mut vm, "$me.thrownChargeId.armed"), "0");
    ticks(&mut vm, 120);
    assert_eq!(words(&mut vm, "$me.thrownChargeId.armed"), "1");
    vm.eval_text(
        "$charge = $me.thrownChargeId;
         $foe.setTransform(vectorAdd($charge.getPosition(), \"0 0 1\"));
         $me.setTransform(vectorAdd($me.getPosition(), \"0 0 60\")); $me.use(Backpack);",
    );
    ticks(&mut vm, 30);
    assert_eq!(words(&mut vm, "$foe.getState()"), "Dead");
    assert_eq!(words(&mut vm, "$me.getState()"), "Move");
    ticks(&mut vm, 40);
    assert_eq!(words(&mut vm, "isObject($charge)"), "0");
}

#[test]
#[ignore = "requires the local installer"]
fn hand_weapons_go_off() {
    let (mut vm, _user) = duel("hand", 15.);
    land(&mut vm);
    let mut results = Vec::new();
    for kind in ["Grenade", "ConcussionGrenade", "FlashGrenade"] {
        vm.eval_text(&format!(
            "$me.setInventory({kind}, 5, true); $me.setDamageLevel(0); $foe.setDamageLevel(0);
             reset(); $foe.setTransform(vectorAdd($spot, \"0 6 0.3\"));
             $foe.setVelocity(\"0 0 0\"); $me.throwStrength = 0; $me.use({kind});"
        ));
        let (mut white, mut speed) = (0f32, 0f32);
        for _ in 0..200 {
            ticks(&mut vm, 1);
            white = white.max(number(&mut vm, "$me.getWhiteOut()"));
            speed = speed.max(number(&mut vm, "vectorLen($foe.getVelocity())"));
        }
        assert_eq!(number(&mut vm, &format!("$me.getInventory({kind})")), 4.);
        results.push((number(&mut vm, "$foe.getDamageLevel()"), white, speed));
        vm.eval_text(&format!("$me.setInventory({kind}, 0);"));
    }
    let [grenade, concussion, flash] = results[..] else {
        unreachable!()
    };
    assert!(grenade.0 > 0.1, "{grenade:?}");
    assert!(concussion.0 == 0. && concussion.2 > 15., "{concussion:?}");
    assert!(flash.0 == 0. && flash.1 > 0.2, "{flash:?}");

    // A mine arms once it lies still, and goes off when someone comes near.
    vm.eval_text(
        "$foe.setTransform(vectorAdd($me.getPosition(), \"0 60 60\")); $foe.setDamageLevel(0);
         $me.setInventory(Mine, 5, true); $me.use(Mine);",
    );
    ticks(&mut vm, 20);
    vm.eval_text(
        "InitContainerRadiusSearch($me.getPosition(), 40, $TypeMasks::ItemObjectType);
         while (($i = containerSearchNext()) != 0)
            if ($i.getDatablock().getName() $= MineDeployed) $mine = $i;
         $me.setTransform(vectorAdd($me.getPosition(), \"0 -30 40\"));",
    );
    ticks(&mut vm, 250);
    assert_eq!(words(&mut vm, "$mine.armed SPC $mine.boom"), "1 ");
    vm.eval_text("$foe.setTransform(vectorAdd($mine.getPosition(), \"1.5 0 0.5\"));");
    ticks(&mut vm, 15);
    assert_eq!(words(&mut vm, "$mine.boom"), "1");
    assert!(number(&mut vm, "$foe.getDamageLevel()") > 0.2);
}

/// Make a shot of our own and see where it ends.
#[test]
#[ignore = "requires the local installer"]
fn bolts_bounce_and_bombs_do_not() {
    let (mut vm, _user) = duel("bounce", 15.);
    land(&mut vm);
    vm.eval_text(
        "function shoot(%class, %data) {
            return new (%class)() {
                dataBlock = %data; initialDirection = \"0 0.7071 -0.7071\";
                initialPosition = vectorAdd($spot, \"4 0 2\");
                sourceObject = $me; sourceSlot = 0;
            };
         }
         package Log {
            function ProjectileData::onExplode(%d, %p, %pos, %mod) {
               $ends[%p] = %pos; Parent::onExplode(%d, %p, %pos, %mod);
            }
         };
         activatePackage(Log);
         $bolt = shoot(EnergyProjectile, EnergyBolt);",
    );
    ticks(&mut vm, 8);
    let height = "getWord($bolt.getPosition(), 2) - getWord($spot, 2)";
    let up = number(&mut vm, height);
    ticks(&mut vm, 1);
    assert_eq!(words(&mut vm, "$ends[$bolt]"), "");
    assert!(number(&mut vm, height) > up, "it did not bounce");

    vm.eval_text("$bomb = shoot(BombProjectile, BomberBomb);");
    ticks(&mut vm, 60);
    let [_, _, high]: [f32; 3] = ask(&mut vm, "vectorSub($ends[$bomb], $spot)");
    assert!(high.abs() < 0.5, "{high}");
}
