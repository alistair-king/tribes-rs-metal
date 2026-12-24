//! Checks that pin down today's behaviour before the engine rework.
//! See plans/pending/2026-12-24-script-engine.md, phase 0.
mod faults;
mod mods;
mod team_damage;
mod traces;

use crate::{
    movement::{CtfTeam, Simulation},
    settings::Settings,
    Inventory, INSTALLER,
};
use std::{collections::BTreeMap, path::Path};

type Files = BTreeMap<String, Vec<u8>>;

pub(crate) fn game() -> (Inventory, Settings) {
    Inventory::load_game(Path::new(INSTALLER)).unwrap()
}
fn scripts() -> (Inventory, Files) {
    Inventory::script_files(Path::new(INSTALLER), false).unwrap()
}
/// One local player on team 1, without practice opponents.
pub(crate) fn ctf(inv: &Inventory, settings: &Settings, map: &str) -> Simulation {
    let terrain = inv.terrain(map).unwrap();
    let mut mesh = inv.interiors(&terrain.instances).unwrap();
    inv.append_shapes(&mut mesh, &terrain.fixtures).unwrap();
    inv.append_generators(&mut mesh, &terrain, settings)
        .unwrap();
    inv.append_stations(&mut mesh, &terrain, settings).unwrap();
    let mut sim = Simulation::new(&terrain, &mesh, settings.clone());
    sim.start_ctf_on(CtfTeam::One, true).unwrap();
    sim
}
