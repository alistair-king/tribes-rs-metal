//! Starts the game the way the original executable does: hand the command line
//! to `console_start.cs` and let the scripts do the rest.
use super::{sim::Sim, vfs::Vfs, vm::from_bytes, vm::Vm};
use std::{io, path::Path};

const BOOT_SCRIPT: &str = "console_start.cs";
/// The simulation runs in steps of 32 ms, as in the original.
pub const TICK: u32 = 32;

/// Run the boot script. `args` are the original's options, for example
/// `-dedicated -mission Katabatic CTF` or `-mod Classic`. Put `-mod` last: the
/// boot script skips the option after the mod's name.
pub fn boot(game: &Path, user: &Path, args: &[&str]) -> io::Result<Vm<Sim>> {
    let mut vm = Vm::new(Sim::default(), Vfs::open(game, user)?);
    vm.start_sim();
    vm.set_global("Game::argc", args.len() as u32 + 1);
    vm.set_global("Game::argv0", "Tribes2.exe");
    for (i, arg) in args.iter().enumerate() {
        vm.set_global(&format!("Game::argv{}", i + 1), *arg);
    }
    let source = from_bytes(&vm.files.read_root(BOOT_SCRIPT)?);
    if !vm.exec_source(BOOT_SCRIPT, &source, false) {
        return Err(io::Error::other("the boot script has a syntax error"));
    }
    Ok(vm)
}
/// Let game time pass.
pub fn run(vm: &mut Vm<Sim>, milliseconds: u32) {
    for _ in 0..milliseconds.div_ceil(TICK) {
        if vm.host.quit {
            break;
        }
        vm.advance(TICK);
    }
}
