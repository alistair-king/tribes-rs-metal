//! The same inputs as in `src/baseline/traces.rs`, compared with what the old
//! engine recorded in tests/traces. Its ticks were 8 ms long, ours are 32 ms.
use super::{
    folder,
    play::{ask, host, press, ticks, wait_for_match, ME},
    *,
};
use crate::collision::V;

const RATIO: usize = 4;
const TICKS: usize = 312;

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
/// Run, hop, jet, coast, strafe and ski: forward, right, jump and jet in each
/// of our ticks. The saved trace changes keys between ticks, where we cannot.
fn keys(tick: usize) -> [bool; 4] {
    let at = tick * RATIO;
    [
        at < 750,
        (750..1000).contains(&at),
        (250..260).contains(&at) || at >= 1000,
        (375..560).contains(&at),
    ]
}
/// Position, velocity and energy after each of our ticks.
type Trace = Vec<[f32; 7]>;

fn old_movement() -> Trace {
    let (inv, settings) = crate::baseline::game();
    let mut sim = crate::baseline::ctf(&inv, &settings, "dangerouscrossing");
    let run = |tick| {
        let [forward, right, jump, jet] = keys(tick);
        for _ in 0..RATIO {
            let input = crate::movement::Input {
                yaw: 0.4,
                forward: f32::from(u8::from(forward)),
                right: f32::from(u8::from(right)),
                jump,
                jet,
                ..Default::default()
            };
            sim.advance(0.008, input);
        }
        let (V(x, y, z), V(a, b, c)) = sim.motion();
        [x, y, z, a, b, c, sim.combat().energy]
    };
    (0..TICKS).map(run).collect()
}
fn new_movement(vm: &mut Vm<Sim>, start: [f32; 7]) -> Trace {
    let [x, y, z, a, b, c, energy] = start;
    // A moment in the air, so that no ground is left under the feet.
    vm.eval_text("$me.setTransform(\"0 0 600\");");
    ticks(vm, 2);
    vm.eval_text(&format!(
        "$me.setTransform(\"{x} {y} {z} 0 0 1 0.4\"); $me.setVelocity(\"{a} {b} {c}\");
         $me.setEnergyLevel({energy}); $held = 0; $held1 = 0;"
    ));
    let run = |tick| {
        let [forward, right, jump, jet] = keys(tick).map(u32::from);
        vm.eval_text(&format!(
            "$mvForwardAction = {forward}; $mvRightAction = {right};
             $mvTriggerCount2 += ({jump} != $held); $held = {jump};
             $mvTriggerCount3 += ({jet} != $held1); $held1 = {jet};"
        ));
        ticks(vm, 1);
        ask(
            vm,
            "$me.getPosition() SPC $me.getVelocity() SPC $me.getEnergyLevel()",
        )
    };
    (1..TICKS).map(run).collect()
}

#[test]
#[ignore = "requires the local installer"]
fn movement_matches_the_old_engine() {
    let old = old_movement();
    let (mut vm, _user) = start("trace-movement");
    let new = new_movement(&mut vm, old[0]);
    // One energy unit is what a jet uses in about 40 ms.
    let recharge = 0.256;
    let mut jetted = 0.;
    for (tick, (new, old)) in (1..).zip(new.iter().zip(&old[1..])) {
        for i in 0..6 {
            assert!(
                (new[i] - old[i]).abs() < 0.01,
                "{tick}: {new:?}, was {old:?}"
            );
        }
        // The original also recharges during jetting, which the old engine
        // did not. Nothing else may differ.
        let [.., jet] = keys(tick);
        jetted += f32::from(u8::from(jet));
        let (now, most) = (new[6], (old[6] + jetted * recharge).min(60.));
        assert!((now - most).abs() < 0.6, "{tick}: energy {now}, not {most}");
    }
}

#[test]
#[ignore = "requires the local installer"]
fn weapons_match_the_old_engine() {
    let (mut vm, _user) = start("trace-weapons");
    vm.eval_text("$mvPitch = -1.2;");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/traces/weapons.txt");
    let old = std::fs::read_to_string(path).unwrap();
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
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/traces/damage.txt");
    let old = std::fs::read_to_string(path).unwrap();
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
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/traces/capture.txt");
    let old = std::fs::read_to_string(path).unwrap();
    for line in old.lines().skip(2) {
        let (key, value) = line.split_once(' ').unwrap();
        check(
            &mut vm,
            &[(&format!("return LocalClientConnection.{key};"), value)],
        );
    }
}
