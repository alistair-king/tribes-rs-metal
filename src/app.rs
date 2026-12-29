//! What is different if the program is in an app that players downloaded: its
//! files are in the library of the user, and it asks in windows.
use std::{
    env, fs, io,
    io::IsTerminal,
    path::{Path, PathBuf},
    process::Command,
};
use tribes_mac::dialogs;

/// In `~/Library/Application Support`.
const FOLDER: &str = "Tribes2-rs";
/// Words in front of a file that the player names.
const BEFORE_FILES: [&str; 3] = ["play", "recording", "-log"];

/// Whether this is the program inside of an app.
pub fn is_app() -> bool {
    let program = env::current_exe().and_then(fs::canonicalize);
    program.is_ok_and(|program| is_inside_app(&program))
}
fn is_inside_app(program: &Path) -> bool {
    let folder = program.parent();
    folder.is_some_and(|folder| folder.ends_with("Contents/MacOS"))
}
/// Go to the folder of the player, and ask which game to start if nobody said
/// it. None if the player wants to leave.
pub fn begin(mut args: Vec<String>) -> io::Result<Option<Vec<String>>> {
    let here = env::current_dir()?;
    for i in 1..args.len() {
        if BEFORE_FILES.contains(&&*args[i - 1]) {
            args[i] = here.join(&args[i]).to_string_lossy().into_owned();
        }
    }
    let home = env::var_os("HOME").ok_or_else(|| io::Error::other("there is no home folder"))?;
    let folder = PathBuf::from(home)
        .join("Library/Application Support")
        .join(FOLDER);
    fs::create_dir_all(folder.join("user"))?;
    env::set_current_dir(folder)?;
    if !args.is_empty() {
        return Ok(Some(args));
    }
    let text = "Both need your own copy of the game.";
    let buttons = ["Tribes 2", "Tribes (1998)", "Quit"];
    let game = match dialogs::ask("Which game do you want to play?", text, "", &buttons) {
        0 => "-2",
        1 => "-1",
        _ => return Ok(None),
    };
    Ok(Some(vec![game.into()]))
}
/// Tell the player why the program ends, if there is no Terminal.
pub fn report(error: &io::Error) {
    if !io::stderr().is_terminal() {
        dialogs::ask("Tribes can't go on", &error.to_string(), "", &["Quit"]);
    }
}
/// Ask for the file with the game if it isn't there yet, and unpack it.
pub fn unpack(
    file: &Path,
    game: &str,
    unpack: impl Fn() -> io::Result<PathBuf> + Send,
) -> io::Result<PathBuf> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let chosen = if file.is_file() {
        None
    } else {
        let text = format!("Choose {name}, your copy of {game}.");
        let chosen = dialogs::file(&text);
        Some(chosen.ok_or_else(|| io::Error::other(format!("{game} needs the file {name}.")))?)
    };
    dialogs::wait(&format!("Getting {game} ready..."), move || {
        let Some(chosen) = chosen else {
            return unpack();
        };
        fs::create_dir_all(file.parent().unwrap())?;
        let result = fs::copy(&chosen, file).and_then(|_| unpack());
        result.map_err(|e| {
            // The next start asks again.
            let _ = fs::remove_file(file);
            io::Error::other(format!("{} isn't {name}: {e}", chosen.display()))
        })
    })
}
pub fn accepts(licence: &str) -> bool {
    let text = "Tribes 2 comes with this licence. Do you accept it?";
    dialogs::ask("Licence of the game", text, licence, &["Accept", "Quit"]) == 0
}
/// A server has no window of its own, so this one can stop it.
pub fn run_server(options: &[String]) -> io::Result<()> {
    let program = env::current_exe()?;
    let mut server = Command::new(program).arg("game").args(options).spawn()?;
    let text = "Others can join while this window is open.";
    dialogs::ask("Your server is running", text, "", &["Stop the server"]);
    server.kill()?;
    server.wait().map(drop)
}

#[test]
fn an_app_is_known_by_its_folders() {
    let is_app = |path: &str| is_inside_app(Path::new(path));
    assert!(is_app("/Applications/Tribes.app/Contents/MacOS/tribes"));
    assert!(!is_app("/somewhere/tribes2-rs/target/release/tribes"));
}
