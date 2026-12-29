mod app;

use std::{
    collections::BTreeMap,
    env, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};
use tribes_engine::{
    boot,
    first::{self, program::Program, server, unpack, viewer::Viewer, world},
    install,
    network::recording::{self, Block, Recording},
    play::Play,
    prefs,
    vfs::Vfs,
    vm::Level,
    INSTALLER,
};
use tribes_mac::Mac;

/// Files of the player that belong to the first game.
const FIRST_USER: &str = "user/first";
/// Everything after the command goes to the original start script.
const HELP: &str = "\
Usage: tribes [-1 | -2] ...        the first Tribes, or Tribes 2 (the default)

Tribes 2:
       tribes [game] [options]     play in a window
       tribes server [options]     run a server without graphics for a moment
                                   and list the engine calls a mod still lacks
       tribes play FILE            watch a recording
       tribes recording FILE       show what a recording holds

The first Tribes:
       tribes -1 [options]         play in a window. -log FILE works here, too
       tribes -1 missions          list the missions
       tribes -1 MISSION           walk through one of them
       tribes -1 -dedicated MISSION
                                   run a server for others in the local network

Options of Tribes 2, among others:
  -mission NAME TYPE   skip the menu, such as -mission Katabatic CTF
  -bot NUMBER          play against this many bots, up to 16
  -mod NAME            load the mod in user/NAME on top of the base game
  -online              log in with a TribesNext account
  -log FILE            write all network packets to a new file";

fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            if app::is_app() {
                app::report(&e);
            }
            ExitCode::FAILURE
        }
    }
}
fn start() -> io::Result<()> {
    let mut args: Vec<_> = env::args().skip(1).collect();
    if app::is_app() {
        match app::begin(args)? {
            Some(more) => args = more,
            None => return Ok(()),
        }
    }
    match args.first().map(String::as_str) {
        // It was a word before there was a switch.
        Some("-1" | "first") => return start_first(&args[1..]),
        Some("-2") => drop(args.remove(0)),
        _ => {}
    }
    match args.first().map(String::as_str) {
        Some("server") => check_server(&args[1..]),
        Some("game") => play(&args[1..], None),
        Some("play") => match &args[1..] {
            [file, options @ ..] => play(options, Some(Path::new(file))),
            _ => Err(io::Error::other(HELP)),
        },
        Some("recording") => match &args[1..] {
            [file] => show_recording(Path::new(file)),
            _ => Err(io::Error::other(HELP)),
        },
        Some("help" | "-h" | "--help") => {
            println!("{HELP}");
            Ok(())
        }
        Some(other) if !other.starts_with('-') => {
            Err(io::Error::other(format!("unknown command {other}\n{HELP}")))
        }
        _ => play(&args, None),
    }
}

fn start_first(args: &[String]) -> io::Result<()> {
    match args {
        [command] if command == "missions" => list_first_missions(),
        [mission] if !mission.starts_with(['-', '+']) => explore(mission),
        [option, mission, others @ ..] if option == "-dedicated" => serve_first(mission, others),
        [other, ..] if !other.starts_with(['-', '+']) => Err(io::Error::other(HELP)),
        options => play_first(options),
    }
}

/// Play in a window. Without a mission or a recording, it starts with the menu.
fn play(options: &[String], recording: Option<&Path>) -> io::Result<()> {
    let game = second_game()?;
    let user = Path::new("user");
    prepare_player(&game, user)?;
    let mut options = options.to_vec();
    let log = take_log(&mut options)?;
    let mut vm = boot::boot(&Mac, &game, user, &boot::complete(&options))?;
    for (_, line) in &vm.console {
        eprintln!("{line}");
    }
    vm.echo = true;
    if let Some(file) = log {
        let result = vm.log_packets(Path::new(&file));
        result.map_err(|e| io::Error::other(format!("{file}: {e}")))?;
    }
    if let Some(file) = recording {
        vm.watch(file);
    }
    if options.iter().any(|option| option == "-dedicated") {
        eprintln!("The server runs until you press Ctrl+C.");
        boot::run_server(&mut vm);
        return Ok(());
    }
    let mut play = Play::new(vm);
    let result = tribes_mac::run("Tribes 2", &mut play);
    let successor = play.close();
    result?;
    match successor {
        Some(options) if app::is_app() => app::run_server(&options),
        Some(options) => Err(become_server(&options)),
        None => Ok(()),
    }
}
/// The file after `-log`, an option that the originals don't know.
fn take_log(options: &mut Vec<String>) -> io::Result<Option<String>> {
    let Some(i) = options.iter().position(|option| option == "-log") else {
        return Ok(None);
    };
    let file = options.drain(i..options.len().min(i + 2)).nth(1);
    file.map(Some).ok_or_else(|| io::Error::other(HELP))
}
fn first_game() -> io::Result<PathBuf> {
    let archive = Path::new(first::ARCHIVE);
    let unpack = || unpack::game_data(archive, Path::new("cache"));
    match app::is_app() {
        true => app::unpack(archive, "Tribes", unpack),
        false => unpack(),
    }
}
fn second_game() -> io::Result<PathBuf> {
    let installer = Path::new(INSTALLER);
    let unpack = || install::game_data(installer, Path::new("cache"));
    match app::is_app() {
        true => app::unpack(installer, "Tribes 2", unpack),
        false => unpack(),
    }
}
fn list_first_missions() -> io::Result<()> {
    for mission in world::missions(&first_game()?, Path::new(FIRST_USER))? {
        println!("{mission}");
    }
    Ok(())
}
/// Start the first game as its own program does.
fn play_first(options: &[String]) -> io::Result<()> {
    let mut options = options.to_vec();
    let log = take_log(&mut options)?;
    let options: Vec<_> = options.iter().map(String::as_str).collect();
    let mut program = Program::start(&first_game()?, Path::new(FIRST_USER), &options)?;
    for line in program.warnings() {
        eprintln!("{line}");
    }
    if let Some(file) = log {
        let result = first::net::log_packets(&mut program.vm, Path::new(&file));
        result.map_err(|e| io::Error::other(format!("{file}: {e}")))?;
    }
    program.vm.echo = true;
    program.vm.platform = &Mac;
    let result = tribes_mac::run("Tribes", &mut program);
    program.close();
    result
}
/// Run a server of the first game without a window.
fn serve_first(mission: &str, options: &[String]) -> io::Result<()> {
    let options: Vec<_> = options.iter().map(String::as_str).collect();
    let mut vm = server::host(&first_game()?, Path::new(FIRST_USER), mission, &options)?;
    for (_, line) in &vm.console {
        println!("{line}");
    }
    vm.echo = true;
    eprintln!("The server runs until you press Ctrl+C.");
    server::keep_running(&mut vm);
    Ok(())
}
/// Walk through a mission of the first game, or look at it from the air.
fn explore(mission: &str) -> io::Result<()> {
    let mut viewer = Viewer::open(&first_game()?, Path::new(FIRST_USER), mission)?;
    for line in &viewer.warnings {
        eprintln!("{line}");
    }
    println!(
        "W A S D to walk, space to jump, the right mouse button for the jet, X to crouch.\n\
         F to fly instead, with space and C for up and down and Shift for faster.\n\
         Escape gives the mouse back."
    );
    tribes_mac::run("Tribes", &mut viewer)
}
/// Start over with other options, in the same terminal. Only returns if that
/// fails.
fn become_server(options: &[String]) -> io::Error {
    use std::os::unix::process::CommandExt;
    match env::current_exe() {
        Ok(program) => Command::new(program).arg("game").args(options).exec(),
        Err(e) => e,
    }
}
/// Show the licence once and give the player a name to start with.
fn prepare_player(game: &Path, user: &Path) -> io::Result<()> {
    use std::io::Write;
    let file = user.join("base/prefs/clientPrefs.cs");
    let settings = prefs::read(&file)?;
    if prefs::has_accepted(&settings) {
        return Ok(());
    }
    let licence = std::fs::read(game.join("base/EULA.txt"))?;
    // Windows had letters of its own for these.
    let letter = |byte: &u8| match byte {
        0x91 | 0x92 => '\'',
        0x93 | 0x94 => '"',
        0x96 | 0x97 => '-',
        byte => char::from(*byte),
    };
    let licence: String = licence.iter().map(letter).collect();
    let accepts = match app::is_app() {
        true => app::accepts(&licence),
        false => {
            println!("{licence}");
            print!("Do you accept this licence? Type yes to continue: ");
            io::stdout().flush()?;
            let mut answer = String::new();
            io::stdin().read_line(&mut answer)?;
            answer.trim().eq_ignore_ascii_case("yes")
        }
    };
    if !accepts {
        return Err(io::Error::other("the licence was not accepted"));
    }
    prefs::accept(&file, settings)
}
/// Run a dedicated server without graphics, let a few
/// seconds pass and list the engine calls that are still missing.
fn check_server(options: &[String]) -> io::Result<()> {
    let game = second_game()?;
    let mut args = vec!["-dedicated", "-nologin"];
    args.extend(options.iter().map(String::as_str));
    let mut vm = boot::boot(&Mac, &game, Path::new("user"), &args)?;
    boot::run(&mut vm, 5_000);
    println!(
        "{} {} with {}: {}, {} objects",
        vm.global("CurrentMission"),
        vm.global("CurrentMissionType"),
        vm.files.mods(),
        if &*vm.global("missionRunning") == "1" {
            "running"
        } else {
            "not running"
        },
        vm.host.ids().count(),
    );
    let mistakes = vm.console.iter().filter(|(level, _)| *level != Level::Info);
    for (_, line) in mistakes {
        println!("{line}");
    }
    let all = vm.compatibility();
    println!(
        "Of the original engine's functions, {} are here, {} are not needed on a Mac today, \
         and {} are missing. These do nothing, or only a part:",
        all.done, all.ignored, all.missing
    );
    for gap in all.gaps {
        let name = format!("{} {}", gap.class, gap.name);
        println!("{:>8} {}  ({})", gap.state, name.trim(), gap.note);
    }
    println!("Calls so far to engine functions that are still to be written:");
    for (name, count, original) in vm.coverage() {
        let note = if original {
            ""
        } else {
            "  (not in the original either)"
        };
        println!("{count:6} {name}{note}");
    }
    Ok(())
}

/// Read a recording to its end and say what could be read.
fn show_recording(file: &Path) -> io::Result<()> {
    let recording = Recording::open(file)?;
    let time = |ms: u32| format!("{}:{:06.3}", ms / 60_000, f64::from(ms % 60_000) / 1000.);
    println!("Protocol:  {}", recording.protocol);
    println!("Length:    {}", time(recording.length_ms));
    if recording.cut {
        println!("The file ends too early.");
    }
    let game = second_game()?;
    let wheels = recording::wheels(Vfs::open(&game, Path::new("user"))?);
    let (mut connection, start) = recording.start(wheels).map_err(io::Error::other)?;
    println!("Mission:   {}", start.text("mission").unwrap_or("unknown"));
    let (mut packets, mut moves, mut empty, mut end) = (0, 0, 0, 0);
    let mut faults = BTreeMap::<String, u32>::new();
    for block in recording.blocks() {
        let (now, block) = block?;
        end = now;
        match block {
            Block::Packet(bytes) => {
                packets += 1;
                match connection.receive(bytes) {
                    Ok(Some(_)) => {}
                    Ok(None) => empty += 1,
                    Err(reason) => *faults.entry(reason).or_default() += 1,
                }
            }
            Block::Move(_) => moves += 1,
            _ => {}
        }
    }
    let unread: u32 = faults.values().sum();
    println!("Read to:   {}", time(end));
    println!("Moves:     {moves}");
    println!("Packets:   {packets}, of which {empty} are empty or repeated");
    println!("Not read:  {unread}");
    let mut faults: Vec<_> = faults.into_iter().collect();
    faults.sort_by_key(|fault| std::cmp::Reverse(fault.1));
    for (reason, count) in faults.iter().take(20) {
        println!("{count:>7}  {reason}");
    }
    Ok(())
}
