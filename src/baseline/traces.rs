//! Recorded behaviour of the current simulation. The new engine must match
//! these, or the difference must be explained in the development log.
use super::*;
use crate::{collision::V, combat::Weapon, movement::Input};
use std::fmt::Write;

const MAP: &str = "dangerouscrossing";
const STEP: f64 = 0.008;

fn sample(out: &mut String, sim: &Simulation, tick: usize) {
    let (pos, velocity) = sim.motion();
    let c = sim.combat();
    let V(x, y, z) = pos;
    let V(a, b, d) = velocity;
    writeln!(
        out,
        "{tick} pos {x:.3} {y:.3} {z:.3} vel {a:.3} {b:.3} {d:.3} energy {:.3} health {:.4}",
        c.energy, c.status.health
    )
    .unwrap();
}
fn movement(sim: &mut Simulation) -> String {
    let mut out = String::new();
    for tick in 0..1250 {
        // Run, hop, jet, coast, strafe and ski, two seconds each at most.
        let input = Input {
            yaw: 0.4,
            forward: if tick < 750 { 1. } else { 0. },
            right: if (750..1000).contains(&tick) { 1. } else { 0. },
            jump: (250..260).contains(&tick) || tick >= 1000,
            jet: (375..560).contains(&tick),
            ..Default::default()
        };
        sim.advance(STEP, input);
        if tick % 25 == 0 {
            sample(&mut out, sim, tick);
        }
    }
    out
}
fn weapons(sim: &mut Simulation) -> String {
    let mut out = String::new();
    // The other four need a lock or a target in reach, and have their own tests.
    for weapon in [
        Weapon::Disc,
        Weapon::Chain,
        Weapon::Grenade,
        Weapon::Mortar,
        Weapon::Plasma,
        Weapon::Blaster,
        Weapon::Rifle,
    ] {
        sim.arm(weapon);
        let mut ammo = sim.combat().ammo[weapon as usize];
        let mut energy = sim.combat().energy;
        write!(out, "{weapon:?} ticks").unwrap();
        for tick in 0..625 {
            let input = Input {
                pitch: 1.2,
                fire: tick >= 125,
                ..Default::default()
            };
            sim.advance(STEP, input);
            let c = sim.combat();
            let left = c.ammo[weapon as usize];
            // Energy weapons only show a drop, since the pool also recharges.
            if left < ammo || c.energy < energy - 0.5 {
                write!(out, " {tick}").unwrap();
            }
            (ammo, energy) = (left, c.energy);
        }
        writeln!(out, " ammo {ammo}").unwrap();
    }
    out
}
fn damage(sim: &mut Simulation) -> String {
    let mut out = String::new();
    sim.arm(Weapon::Disc);
    for tick in 0..500 {
        // Disc jump: shoot the ground, then record the blast, fall and landing.
        let input = Input {
            pitch: -1.5,
            fire: (125..130).contains(&tick),
            ..Default::default()
        };
        sim.advance(STEP, input);
        if tick % 10 == 0 {
            sample(&mut out, sim, tick);
        }
    }
    out
}
fn capture(sim: &mut Simulation) -> String {
    let homes = sim.ctf_live().flag_homes();
    let mut out = String::new();
    for flag in [1, 0] {
        writeln!(out, "touch {} {:?}", flag + 1, sim.touch(homes[flag])).unwrap();
    }
    for key in ["flagCaps", "flagGrabs", "score"] {
        writeln!(out, "{key} {}", sim.ctf_live().local_stat(key)).unwrap();
    }
    out
}

#[test]
#[ignore = "requires the local installer"]
fn reference_traces() {
    let (inv, settings) = game();
    type Trace = fn(&mut Simulation) -> String;
    let cases = [
        ("movement", movement as Trace),
        ("weapons", weapons),
        ("damage", damage),
        ("capture", capture),
    ];
    for (name, run) in cases {
        let [first, second] = [(); 2].map(|_| {
            let mut sim = ctf(&inv, &settings, MAP);
            let trace = run(&mut sim);
            assert!(!sim.combat().callback_error, "{name}");
            trace
        });
        assert_eq!(first, second, "{name} is not repeatable");
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/traces")
            .join(format!("{name}.txt"));
        if std::env::var_os("UPDATE_TRACES").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &first).unwrap();
        }
        let saved = std::fs::read_to_string(&path).unwrap();
        for (line, (now, then)) in first.lines().zip(saved.lines()).enumerate() {
            assert_eq!(now, then, "{name} line {}", line + 1);
        }
        assert_eq!(first.lines().count(), saved.lines().count(), "{name}");
    }
}
