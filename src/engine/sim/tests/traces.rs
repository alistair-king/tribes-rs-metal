//! How fast weapons fire, compared with what the first engine of this project
//! recorded in tests/traces. Its ticks were 8 ms long, ours are 32 ms.
use super::{
    folder,
    play::{ask, host, press, ticks, wait_for_match, ME},
    *,
};

/// The start of a trace: on the same spot, with the same view.
fn start(name: &str) -> (Vm<Sim>, Folder) {
    let user = folder(name);
    let mut vm = host(&user, "DangerousCrossing_nef", &[]);
    vm.seed_random(1);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    boot::run(&mut vm, 1000);
    vm.eval_text(&format!("$me = {ME};"));
    (vm, user)
}
fn saved(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/traces");
    std::fs::read_to_string(path.join(format!("{name}.txt"))).unwrap()
}

#[test]
#[ignore = "requires the local installer"]
fn weapons_match_the_old_engine() {
    let (mut vm, _user) = start("trace-weapons");
    vm.eval_text("$mvPitch = -1.2;");
    let old = saved("weapons");
    vm.eval_text("$me.setInventory(EnergyPack, 1, true);");
    for line in old.lines() {
        let name = line.split(' ').next().unwrap();
        let (weapon, ammo) = match name {
            "Disc" => ("Disc", "DiscAmmo"),
            "Chain" => ("Chaingun", "ChaingunAmmo"),
            "Grenade" => ("GrenadeLauncher", "GrenadeLauncherAmmo"),
            "Mortar" => ("Mortar", "MortarAmmo"),
            "Plasma" => ("Plasma", "PlasmaAmmo"),
            "Blaster" => ("Blaster", ""),
            "Rifle" => ("SniperRifle", ""),
            other => panic!("{other}"),
        };
        vm.eval_text(&format!(
            "$me.setInventory({weapon}, 1); $me.setInventory({weapon}, 1, true); $me.use({weapon});"
        ));
        if !ammo.is_empty() {
            vm.eval_text(&format!("$me.setInventory({ammo}, 50, true);"));
        }
        boot::run(&mut vm, 2500);
        vm.eval_text("$me.setEnergyLevel(60); $me.lastProjectile = \"\";");
        vm.input("mouse", "button0", 1.);
        let (mut shots, mut last) = (Vec::new(), String::new());
        for tick in 0..200 {
            ticks(&mut vm, 1);
            let shot = vm.eval_text("return $me.lastProjectile;").to_string();
            if shot != last && !shot.is_empty() {
                shots.push(tick * 32);
                last = shot;
            }
        }
        vm.input("mouse", "button0", 0.);
        let then: Vec<u32> = line.split(' ').filter_map(|w| w.parse().ok()).collect();
        let then: Vec<_> = then[..then.len() - 1]
            .iter()
            .map(|t| (t - 125) * 8)
            .collect();
        // States last whole ticks now, so a pause is a little longer.
        let pause = |times: &[u32]| times[1] - times[0];
        let (now, was) = (pause(&shots[1..]), pause(&then));
        assert!(
            (was..=was + 3 * boot::TICK).contains(&now),
            "{name}: {now} ms, was {was} ms"
        );
    }
}

#[test]
#[ignore = "requires the local installer"]
fn a_disc_jump_matches_the_old_engine() {
    let old = saved("damage");
    let numbers =
        |line: &str| -> Vec<f32> { line.split(' ').filter_map(|w| w.parse().ok()).collect() };
    let old: Vec<_> = old.lines().map(numbers).collect();
    let (mut vm, _user) = start("trace-damage");
    vm.eval_text(
        "$me.setInventory(Disc, 1); $me.setInventory(DiscAmmo, 15); $me.use(Disc);
         $me.setTransform(\"-178.029 9.119 85.6 0 0 1 0\"); $mvPitch = 1.5;",
    );
    boot::run(&mut vm, 2500);
    vm.input("mouse", "button0", 1.);
    ticks(&mut vm, 1);
    vm.input("mouse", "button0", 0.);
    ticks(&mut vm, 3);
    let [damage, x, y, z]: [f32; 4] = ask(&mut vm, "$me.getDamageLevel() SPC $me.getVelocity()");
    let (rise, hurt) = (old[13][6], 0.66 - old[13][8]);
    assert!((z / rise - 1.).abs() < 0.05, "{z}, was {rise}");
    // The disc now starts at the muzzle, ahead of the player, so it also
    // pushes back. The original counts the distance from the centre of the box
    // less its shortest side, which the old engine did not.
    assert!(x.hypot(y) > 5., "{x} {y}");
    assert!(damage > hurt && damage < 0.5, "{damage}, was {hurt}");
}
#[test]
#[ignore = "requires the local installer"]
fn a_capture_scores_like_the_old_engine() {
    let (mut vm, _user) = start("trace-capture");
    for flag in [2, 1] {
        vm.eval_text(&format!(
            "$me.setTransform($TeamFlag[{flag}].getPosition());"
        ));
        ticks(&mut vm, 10);
    }
    let old = saved("capture");
    for line in old.lines().skip(2) {
        let (key, value) = line.split_once(' ').unwrap();
        check(
            &mut vm,
            &[(&format!("return LocalClientConnection.{key};"), value)],
        );
    }
}
