//! The mods in tests/mods, installed and played as a person would.
use super::{
    copy, folder,
    play::{ask, host, host_mode, press, wait_for_match, ME},
    *,
};

const CLIENT: &str = "LocalClientConnection";

fn mods() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mods")
}
/// Install a mod, start a match with it and spawn.
fn play(name: &str, install: impl FnOnce(&Path), more: &[&str]) -> (Vm<Sim>, Folder) {
    let user = folder(name);
    install(&user.0.join("user").join(name));
    let mut vm = host(&user, "Katabatic", more);
    vm.seed_random(1);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    boot::run(&mut vm, 1000);
    (vm, user)
}

/// One pull of the trigger with whatever weapon is in hand.
fn fire(vm: &mut Vm<Sim>) {
    vm.eval_text(&format!("$me = {ME}; $me.lastProjectile = \"\";"));
    vm.input("mouse", "button0", 1.);
    play::ticks(vm, 2);
    vm.input("mouse", "button0", 0.);
}

fn check_railgun(vm: &mut Vm<Sim>) {
    check(
        vm,
        &[(
            &format!("$me = {ME}; return $me.getMountedImage(0).getName() SPC $me.inv[RailAmmo];"),
            "RailgunImage 5",
        )],
    );
    boot::run(vm, 3000);
    // An opponent 30 m ahead, on open ground.
    vm.eval_text(
        "$ground = containerRayCast(\"100 100 900\", \"100 100 -900\", $TypeMasks::TerrainObjectType);
         $spot = getWords($ground, 1, 2) SPC getWord($ground, 3) + 60;
         $me.setTransform($spot SPC \"0 0 1 0\"); $mvPitch = 0;
         $foe = new Player() { dataBlock = LightMaleHumanArmor; };
         $foe.setTransform(vectorAdd($spot, \"0 30 0\")); $foe.team = 2;",
    );
    fire(vm);
    check(
        vm,
        &[
            (
                "return $me.lastProjectile.getDatablock().getName() SPC $me.inv[RailAmmo];",
                "RailProjectile 4",
            ),
            // Only a direct hit does damage, and it is more than a disc does.
            ("return $foe.getState();", "Dead"),
        ],
    );
}

#[test]
#[ignore = "requires the local installer"]
fn a_new_weapon_works() {
    let copied = |to: &Path| copy(&mods().join("railgun"), to);
    let (mut vm, _user) = play("railgun", copied, &["-mod", "railgun"]);
    check_railgun(&mut vm);
}

#[test]
#[ignore = "requires the local installer"]
fn a_packed_mod_works() {
    let packed = |to: &Path| {
        std::fs::create_dir_all(to).unwrap();
        let status = std::process::Command::new("/usr/bin/zip")
            .args(["-q", "-r"])
            .arg(to.join("railgun.vl2"))
            .arg("scripts")
            .current_dir(mods().join("railgun"))
            .status();
        assert!(status.unwrap().success());
    };
    let (mut vm, _user) = play("packed", packed, &["-mod", "packed"]);
    check_railgun(&mut vm);
}

#[test]
#[ignore = "requires the local installer"]
fn one_shot_can_become_three() {
    let copied = |to: &Path| copy(&mods().join("shotgun"), to);
    let (mut vm, _user) = play("shotgun", copied, &["-mod", "shotgun"]);
    vm.eval_text(&format!(
        "$me = {ME}; $me.setInventory(Disc, 1); $me.setInventory(DiscAmmo, 10); $me.use(Disc);
         $mvPitch = -1.2;"
    ));
    boot::run(&mut vm, 2000);
    fire(&mut vm);
    let [left] = ask(&mut vm, "$me.getInventory(DiscAmmo)");
    assert_eq!(left, 7.);
    let shots = vm.host.ids();
    let shots = shots.filter(|id| &*vm.host.class(*id).name == "LinearProjectile");
    assert_eq!(shots.count(), 3);
}

#[test]
#[ignore = "requires the local installer"]
fn a_new_mode_works() {
    let user = folder("newmode");
    copy(&mods().join("newmode"), &user.0.join("user/newmode"));
    let mut vm = host_mode(&user, "Katabatic", "Arena", &["-mod", "newmode"]);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    check(
        &mut vm,
        &[(
            "return Game.class SPC $CurrentMissionType;",
            "ArenaGame Arena",
        )],
    );
    // Three kills by team 1 end the match.
    for kills in 1..=3 {
        vm.eval_text(&format!(
            "$foe = new Player() {{ dataBlock = LightMaleHumanArmor; }}; $foe.team = 2;
             $victim = new ScriptObject() {{ team = 2; player = $foe; }};
             {CLIENT}.team = 1;
             Game.onClientKilled($victim, {CLIENT}, $DamageType::Disc, 0, \"\");"
        ));
        check(&mut vm, &[("return $teamScore[1];", &kills.to_string())]);
    }
    check(&mut vm, &[("return $missionRunning;", "0")]);
}

#[test]
#[ignore = "requires the local installer"]
fn a_new_control_shows_kills() {
    let copied = |to: &Path| copy(&mods().join("hud"), to);
    let (mut vm, _user) = play("hud", copied, &["-mod", "hud"]);
    let before = super::scene::picture(&mut vm, "hud-mod");
    check(&mut vm, &[("return ModKillText.getValue();", "Kills: 0")]);
    vm.eval_text(&format!(
        "$foe = new Player() {{ dataBlock = LightMaleHumanArmor; }}; $foe.team = 2;
         $victim = new ScriptObject() {{ team = 2; player = $foe; sex = Male; }};
         Game.displayDeathMessages($victim, {CLIENT}, $DamageType::Disc, 0);"
    ));
    play::ticks(&mut vm, 2);
    check(&mut vm, &[("return ModKillText.getValue();", "Kills: 1")]);
    let after = super::scene::picture(&mut vm, "hud-mod");
    assert!(before.pixels != after.pixels);
}

#[test]
#[ignore = "requires the local installer"]
fn a_new_vehicle_works() {
    let copied = |to: &Path| copy(&mods().join("vehicle"), to);
    let (mut vm, _user) = play("vehicle", copied, &["-mod", "vehicle"]);
    // What it does not say comes from the stock Shrike.
    check(
        &mut vm,
        &[
            ("return Raptor.maxDamage SPC ScoutFlyer.maxDamage;", "3 1.4"),
            ("return Raptor.explosion.getName();", "RaptorExplosion"),
            ("return Raptor.mass == ScoutFlyer.mass;", "1"),
        ],
    );
    vm.eval_text(&format!(
        "$me = {ME}; $car = Raptor.create(1);
         $car.setTransform(vectorAdd($me.getPosition(), \"0 0 80\"));
         MissionCleanup.add($car);
         Armor::onCollision($me.getDatablock(), $me, $car, 0);"
    ));
    check(&mut vm, &[("return $me.getObjectMount() == $car;", "1")]);
    vm.input("keyboard", "e", 1.);
    boot::run(&mut vm, 1000);
    let [speed] = ask(&mut vm, "vectorLen($car.getVelocity())");
    assert!(speed > 10., "{speed}");
    // It takes more than a Shrike does.
    vm.eval_text("$car.applyDamage(2);");
    check(&mut vm, &[("return $car.getDamageState();", "Enabled")]);
    vm.eval_text(
        "$car.getDatablock().damageObject($car, 0, $car.getPosition(), 9, $DamageType::Mortar);",
    );
    boot::run(&mut vm, 1000);
    check(&mut vm, &[("return isObject($car);", "0")]);
}
