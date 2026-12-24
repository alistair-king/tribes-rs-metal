use super::*;
use crate::script::Faults;

#[test]
fn first_fault_is_kept_and_later_work_continues() {
    let mut faults = Faults::default();
    assert_eq!(faults.note(Ok(1)), Some(1));
    assert_eq!(faults.note::<()>(Err("first".into())), None);
    assert_eq!(faults.note(Ok(2)), Some(2));
    assert_eq!(faults.note::<()>(Err("second".into())), None);
    assert_eq!(faults.finish(), Err("first".into()));
    assert_eq!(Faults::default().finish(), Ok(()));
}

#[test]
#[ignore = "requires the local installer"]
fn ctf_survives_script_errors() {
    let (inv, settings) = game();
    let mut sim = ctf(&inv, &settings, "dangerouscrossing");
    sim.advance(0.008, Default::default());
    assert!(!sim.combat().callback_error);
    // A failing script timer every tick, not just once.
    for _ in 0..50 {
        sim.ctf_live().inject_fault();
        sim.advance(0.008, Default::default());
    }
    assert!(sim.combat().callback_error, "the fault was not raised");
    let flags = sim.ctf_live().flag_homes();
    for (flag, notice) in [(1, "took"), (0, "captured")] {
        sim.ctf_live().inject_fault();
        let line = sim.touch(flags[flag]);
        assert!(line.contains(notice), "{notice}: {line:?}");
    }
    assert_eq!(sim.ctf_live().local_stat("flagCaps"), 1.);
}

#[test]
#[ignore = "requires the local installer"]
fn hunters_survives_script_errors() {
    let (inv, settings) = game();
    let (terrain, sky, mode) = inv.hunters("rimehold").unwrap();
    let mut mesh = inv.interiors(&terrain.instances).unwrap();
    inv.append_shapes(&mut mesh, &terrain.fixtures).unwrap();
    let mut sim = Simulation::new(&terrain, &mesh, settings);
    sim.append_vehicle_scene(&inv, &mut mesh, &terrain).unwrap();
    sim.set_mission_water(&sky);
    sim.start_hunters(mode).unwrap();
    let start = sim.hunters_live().inject_fault();
    let before: Vec<_> = sim.combat().range.roster().map(|a| a.center).collect();
    for _ in 0..200 {
        sim.hunters_live().inject_fault();
        sim.advance(0.032, Default::default());
    }
    assert!(sim.combat().callback_error, "the fault was not raised");
    // The match clock and the bots both kept going.
    assert!(sim.hunters_live().inject_fault() - start >= 6000.);
    assert!(sim
        .combat()
        .range
        .roster()
        .zip(before)
        .any(|(a, b)| (a.center - b).length() > 2.));
}

#[test]
#[ignore = "requires the local installer"]
fn tr2_survives_script_errors() {
    let (inv, mut settings) = game();
    let terrain = inv.terrain("treasureisland").unwrap();
    terrain.configure_player(&inv, &mut settings).unwrap();
    let mut mesh = inv.interiors(&terrain.instances).unwrap();
    inv.append_shapes(&mut mesh, &terrain.fixtures).unwrap();
    let mut sim = Simulation::new(&terrain, &mesh, settings);
    sim.set_target_armour(&inv.armour(sim.settings()).unwrap());
    assert!(sim.place(terrain.start_eye));
    let start = sim.tr2_live().inject_fault();
    for _ in 0..200 {
        sim.tr2_live().inject_fault();
        sim.advance(0.032, Default::default());
    }
    assert!(sim.combat().callback_error, "the fault was not raised");
    // Script time matches real time, so no failed tick was replayed or skipped.
    let elapsed = sim.tr2_live().inject_fault() - start;
    assert!((6300..=6500).contains(&elapsed), "{elapsed}");
}
