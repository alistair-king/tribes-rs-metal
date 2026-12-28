//! Games to time pictures of. They go the same way on a Mac and in a browser.
use crate::probe::Probe;
use std::{io, path::Path};
use tribes_engine::{boot, disk, play::Play, prefs};
use tribes_frame::NoPlatform;

/// Seconds from one picture to the next, whatever the real time does.
pub const SECONDS: f64 = 1. / 120.;

/// A match that others play. `user` has to be new.
pub fn fight(game: &Path, user: &Path, mission: &str, bots: &str) -> io::Result<Play> {
    Ok(Play::new(Probe::start(game, user, mission, bots)?.vm))
}
/// A recording from its beginning. `user` has to be new.
pub fn watch(game: &Path, user: &Path, file: &Path) -> io::Result<Play> {
    disk::make_folder(user)?;
    prefs::accept(&user.join("base/prefs/clientPrefs.cs"), String::new())?;
    let mut vm = boot::boot(&NoPlatform, game, user, &["-nologin"])?;
    vm.watch(file);
    Ok(Play::new(vm))
}
