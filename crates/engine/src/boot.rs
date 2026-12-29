//! Starts the game the way the original executable does: hand the command line
//! to `console_start.cs` and let the scripts do the rest.
use super::{draw::Platform, sim::Sim, vfs::Vfs, vm::from_bytes, vm::Vm};
use crate::clock::Instant;
use std::{io, path::Path, thread, time::Duration};

const BOOT_SCRIPT: &str = "console_start.cs";
/// The simulation runs in steps of 32 ms, as in the original.
pub const TICK: u32 = 32;
/// A server that is later than this doesn't try to catch up.
const LONGEST_DELAY: Duration = Duration::from_millis(250);

/// The boot script reads `-bot NUMBER`, but nothing in the original uses it.
/// It counts for the mission of the command line, and not for later ones.
const BOT_OPTION: &str = r#"
    package BotOption {
        function CreateServer(%mission, %type) {
            deactivatePackage(BotOption);
            if ($CmdLineBotCount !$= "" && $mission !$= "") {
                $Host::BotsEnabled = $CmdLineBotCount > 0;
                $Host::BotCount = $CmdLineBotCount;
                %ways = "terrains/" @ %mission @ ".nav";
                if ($Host::BotsEnabled && !isFile(%ways))
                    warn(%mission SPC "has no" SPC %ways @ ", so the scripts allow no bots there.");
            }
            CreateServer(%mission, %type);
        }
    };
    activatePackage(BotOption);
"#;

/// Changes the window for a new account, once the boot script has made it.
const NEW_ACCOUNT: &str = include_str!("sim/account.cs");
/// Takes the pages out of the menu whose service has closed.
const CLOSED_SERVICES: &str = include_str!("sim/closed.cs");
/// Adds the size of the interface to the settings.
const INTERFACE_SIZE: &str = include_str!("sim/interface.cs");

/// The options that a player gave, with those that nobody wants to type.
pub fn complete(options: &[String]) -> Vec<&str> {
    let given = |name| options.iter().any(|option| option == name);
    let mut args = Vec::new();
    if !given("-online") {
        args.push("-nologin");
    }
    if given("-mission") && !given("-host") {
        args.push("-host");
    }
    args.extend(options.iter().map(String::as_str));
    args
}
/// Run the boot script. `args` are the original's options, for example
/// `-dedicated -mission Katabatic CTF` or `-mod Classic`. Put `-mod` last: the
/// boot script skips the option after the mod's name.
pub fn boot(
    platform: &'static dyn Platform,
    game: &Path,
    user: &Path,
    args: &[&str],
) -> io::Result<Vm<Sim>> {
    let mut vm = Vm::new(Sim::default(), Vfs::open(game, user)?);
    vm.platform = platform;
    vm.start_sim();
    vm.set_global("Game::argc", args.len() as u32 + 1);
    vm.set_global("Game::argv0", "Tribes2.exe");
    for (i, arg) in args.iter().enumerate() {
        vm.set_global(&format!("Game::argv{}", i + 1), *arg);
    }
    vm.eval_text(BOT_OPTION);
    let source = from_bytes(&vm.files.read_root(BOOT_SCRIPT)?);
    if !vm.exec_source(BOOT_SCRIPT, &source, false) {
        return Err(io::Error::other("the boot script has a syntax error"));
    }
    vm.eval_text(NEW_ACCOUNT);
    vm.eval_text(CLOSED_SERVICES);
    vm.eval_text(INTERFACE_SIZE);
    Ok(vm)
}
/// Run a server in real time and without a window, until scripts quit.
pub fn run_server(vm: &mut Vm<Sim>) {
    keep_time(Duration::from_millis(TICK.into()), || {
        vm.tick();
        !vm.host.quit
    });
}
/// Do something once in every tick, as long as it wants to go on.
pub fn keep_time(tick: Duration, mut step: impl FnMut() -> bool) {
    let mut due = Instant::now();
    while step() {
        due += tick;
        let now = Instant::now();
        if now > due + LONGEST_DELAY {
            // Loading took a while. Don't hurry through what was missed.
            due = now;
        }
        thread::sleep(due.saturating_duration_since(now));
    }
}
/// Let game time pass.
pub fn run(vm: &mut Vm<Sim>, milliseconds: u32) {
    for _ in 0..milliseconds.div_ceil(TICK) {
        if vm.host.quit {
            break;
        }
        vm.tick();
    }
}
