# Tribes 2 in Rust

![Dangerous Crossings](docs/images/dangerous-crossings.png)

This project brings Tribes 2, a game from 2001 for Windows and Linux, to the Mac with Apple Silicon and to the browser. It isn't a remake. The original game kept its rules in scripts written in TorqueScript, and we run those same scripts. Rust only provides the engine below them: files, the script language, objects, movement, collision, graphics and sound.

This has a useful side effect. Whoever changes the scripts changes the game, so mods work here for the same reason the stock game does. See the [modding guide](docs/modding.md).

This repository contains no game files, only the engine. This is an unofficial fan project. It isn't connected to the makers or owners of Tribes 2, and you need your own copy of the game.
 [TribesNext](https://www.tribesnext.com) is the community project that keeps the original game playable online. We aren't part of it.

## What works

- The menus, the HUD, the inventory and score screens, the command map and the chat
- Every weapon, pack, vehicle, turret and station of the stock scripts
- All stock game modes and missions, alone or with bots
- Playback of `.rec` recordings of the original game, with its own Recordings screen, and making new ones
- Tribes Next account registration.
- Net play.
- Mac specific screen resolutions, etc.
- Achieves almost solid 120fps on the M1 Pro, at native screen panel resolution.

Most of this works on the Mac and in the browser. These differ:

| | Mac | Browser |
|---|---|---|
| Alone or with bots, mods, recordings | Yes | Yes |
| With others, local or on the Internet | Yes | Not yet |
| New TribesNext accounts | Yes | Not yet |
| Resolution and full screen | In the game's settings | On the start page |

[PROGRESS.md](PROGRESS.md) has the full list of gaps.

## Install

This is for the Mac version. The one for the browser is [further below](#in-a-browser).

### Download the app

You need a Mac with Apple Silicon and macOS 14 or later. We only tested macOS 26. You also need your own copy of a game: `tribes2gsi.exe`, the installer of Tribes 2, or `tribes_fullgame.zip` for the first Tribes.

1. Download the ZIP file from the [latest release](https://github.com/alistair-king/tribes2-rs/releases/latest), open it, and move **Tribes** to your Applications folder.
2. Open it. macOS refuses the first time, because we have no paid account at Apple that vouches for the app. Click **Done**.
3. Open **System Settings > Privacy & Security**, scroll down to the message about Tribes, and click **Open Anyway**. macOS asks once more, and then never again for this version.
4. Choose a game, and then the file with your copy of it. The app unpacks it once, which takes about 610 MB for Tribes 2. The file is only read, never run.

Only allow this for a file from the release page. If you'd rather not, build the program yourself as described below.

Your settings, mods and recordings are in `~/Library/Application Support/Tribes2-rs/user/`. **Show Files in Finder** in the menu **Tribes** opens the folder above it. Where this page says `original/`, `cache/` or `user/`, the app means the folders there. To uninstall it, delete the app and that folder.

The options below work with the app, too. In the Terminal, write this instead of `target/release/tribes`:

```sh
/Applications/Tribes.app/Contents/MacOS/tribes
```

### Build it yourself

You need a Mac with Apple Silicon, the Xcode command line tools (`xcode-select --install`) and a current [Rust](https://www.rust-lang.org/tools/install). We build with Rust 1.100. `Cargo.toml` takes the place of a requirements file. The build downloads the few libraries it lists by itself.

1. Put the installer of the base game at `original/tribes2gsi.exe`. Only this installer has been tested. It is read, never run.
2. Build:

```sh
cargo build --release
```

The first start unpacks the installer into `cache/`, which takes about 610 MB.

## Play

If you built the program, start it from the root of the repository, because it looks for `original/`, `cache/` and `user/` there. A switch in front of everything else chooses the game:

```sh
target/release/tribes       # Tribes 2, the same as with -2
target/release/tribes -1    # the first Tribes, see below
target/release/tribes help  # all commands
```

The first time, it shows the licence of the game and asks whether you accept it. Then the original menu opens. **LAN GAME**, then **HOST**, starts a game of your own, with bots if you like.

To skip the menu, name a mission and a game type:

```sh
target/release/tribes -mission Katabatic CTF
```

To play against bots, add how many you want, up to 16:

```sh
target/release/tribes -mission DustToDust Hunters -bot 4
```

Bots need a map with a navigation file. For Hunters those are AgentsOfFortune, Casern_Cavite, DustToDust, Escalade, Fracas, SunDried, Talus and Underhill. In the menu, choose **HOST** and switch on the bots. Maps without such a file turn grey. The sliders there set how good the bots are.

To play a mod, put it in `user/NAME`. Classic is already there:

```sh
target/release/tribes -mission Katabatic CTF -mod Classic
```

Keep `-mod` at the end. The original start script skips the word after the name of the mod.

To see which engine calls a mod uses that we haven't written yet, let a server run for a few seconds without graphics:

```sh
target/release/tribes server -mission Katabatic CTF -mod Classic
```

The output ends like this. Errors and warnings of the scripts come before it.

```text
Katabatic CTF with Classic;base: running, 2218 objects
Calls so far to engine functions that are still to be written:
     6 navigationgraph.installthreat
     4 staticshape.setpersistent
     2 item.scopewhensensorvisible
```

To play with others in your local network, one player opens **LAN GAME**, then **HOST**, and starts a game. The others open **LAN GAME**, then **JOIN**, choose the game in the list and click **JOIN GAME**. macOS may ask whether the program or your terminal may find devices in the local network and accept connections. Both have to be allowed.

The list only finds games on port 28000, as in the original. For another port, press Insert in the list and enter the address. A server outside the local network can be joined in the same way. The game asks you before it joins one.

After a login with `-online`, the list shows the servers that TribesNext knows. The game asks each of them for its name, map and players, so they see the address of your connection, but not your name. It reads TribesNext's list at most once a minute. **CHANGE FILTER** has no effect on this list yet. If a connection fails, start with `-log FILE` as well. That writes every packet from and to the server to a new file. It contains the chat and the names of others, so keep it to yourself.

Games that you host are for the local network only. `$Host::BindAddress` in `user/base/prefs/serverPrefs.cs` can limit a server to one address of your Mac, and `$Host::Password` sets a password.

A server without a window runs until you press Ctrl+C. From the menu, choose **DEDICATED** under **ADVANCED OPTIONS** in **HOST**. The game then closes, and the server goes on in the terminal that you started it from. To start one directly:

```sh
target/release/tribes -dedicated -nologin -mission Katabatic CTF
```

Copies on the same Mac find each other in the same way. Each one with a window needs a `user` folder of its own.

Servers on the Internet usually want a TribesNext account. Copy `public.store` and `private.store` from the GameData folder of a Tribes 2 where you have logged in to `user/`, and start with the login window:

```sh
target/release/tribes -online
```

Without an account, choose **CREATE NEW ACCOUNT** in that window. TribesNext agreed that this program may ask for one. They allow about one new account a week for each connection, so check the name before you submit. Use a password that you use nowhere else, because the connection isn't encrypted. The account goes to `user/public.store` and `user/private.store`. Keep a copy of both.

To log in, only the program on your Mac uses the password, and it sends nothing to TribesNext. To make an account, it sends values made from the password, but not the password itself. Scripts of mods can read what you type there, so only use mods that you trust.

To watch a recording of the original game, wherever the file is:

```sh
target/release/tribes play FILE.rec
```

Space pauses. The plus and minus keys of the number pad change the speed, from 1/16 to 16 times. Tab shows the time, and Escape leads back to the list. The mouse pointer stays free, so you can use the menu bar. Files in `user/base/recordings/` appear in that list. Open it from the menu of the **LAUNCH** button.

You see what the recorded player saw. You can't jump to another time or look around by yourself. The mission of the recording must be installed, otherwise the ground is missing and the view keeps falling.

To make one, press F3 during a game and F4 to stop. It ends by itself when you leave the game or close the window. The files are `user/base/recordings/demo000.rec`, `demo001.rec` and so on. The recording is written when it ends, so a crash loses it. Like the original's, it holds the names and the chat of everyone in the game. Think of that before you give it to others.

To see what a recording holds without playing it:

```sh
target/release/tribes recording FILE.rec
```

It prints the protocol, length and mission, and how many packets could be read.

### The first Tribes

Support for Starsiege: Tribes from 1998 has just begun. Its original menu opens, and "Host game" takes you into a match on your own Mac by the original scripts. You can walk, ski, jet and shoot there, and the next mission follows. You see the display, other players, shots and explosions, and you hear them. `I` opens the inventory, `C` the commander's map and `O` the objectives. Keys and settings that you change under OPTIONS are saved in `user/first/`. All eight training missions can be played to their end. RECORDINGS in the menu plays the 15 recordings that come with the game, and Escape ends one. You can also play with others in your local network, see below. Put `tribes_fullgame.zip` into `original/`, then:

```sh
target/release/tribes -1              # open the original menu
target/release/tribes -1 missions     # list the missions
target/release/tribes -1 Raindance    # walk through one
target/release/tribes -1 -dedicated Raindance    # run a server for others
```

`-1` has to come first. Without it, or with `-2`, you get Tribes 2.

In a mission, the mouse turns you, `W` `A` `S` `D` walk, the space bar jumps, the right mouse button is the jet, and `X` crouches. To ski, hold the space bar while you go downhill. `F` changes between walking and flying: there the space bar and `C` go up and down, and Shift makes it five times as fast. Escape gives the mouse back, and a click takes it again. The [plan](plans/completed/2026-12-28-first-tribes.md) says how it was made and what is still missing.

To play with others, one of you chooses "Host game" or runs the server above, which has no window and runs until you press Ctrl+C. The others open "Join game" and click REFRESH ALL. "Join game" also asks a master server on the internet for its list, unless `$pref::lanOnly` is true, and you can join the servers on it. They see the address of your connection and the name of your player. We joined "x64 Base" for the first time on 29 December 2026, alone and for a minute, so a full match with others is still untested. Servers that you host aren't announced there, so only computers in the same local network find them. If joining fails, start with `tribes -1 -log FILE`. That writes every packet from and to the server that you join to a new file. It contains the chat and the names of others, so keep it to yourself. So far we have tested this with several programs on one Mac, but not between two computers, and not with a player who uses the original program. macOS may ask whether the program can accept connections.

If nobody else should be able to join, write `$Host::BindAddress = "127.0.0.1";` into `user/first/config/local.cs` and add `+exec local.cs` to the command. The same file can set `$Server::HostName`, `$Server::Password` and `$Server::Port`.

#### Your own scripts

As in 1999, scripts of players go into the folder `config`, here `user/first/config/`. The game runs `autoexec.cs` from there at each start, after your settings. That file starts the others, such as `exec("ski.cs");`, or `exec("pack\\file.cs");` for one in a folder. This `ski.cs` jumps again and again while you hold the space bar:

```
function Ski::start() { $Ski::on = true; Ski::jump(); }
function Ski::stop() { $Ski::on = false; }
function Ski::jump()
{
   if(!$Ski::on)
      return;
   postAction(2048, IDACTION_MOVEUP, 1);
   schedule("Ski::jump();", 0.05);
}
editActionMap("playMap.sae");
bindCommand(keyboard0, make, "space", TO, "Ski::start();");
bindCommand(keyboard0, break, "space", TO, "Ski::stop();");
```

The game saves the key with your settings. If you remove the script, choose a key for jumping again under OPTIONS. Large packs of the time use more functions of the original, and we haven't tried any yet. The console names each function that is missing.

## In a browser

The page runs the same engine and the same scripts. You need a browser with WebGPU. We tested Firefox, Chrome and Safari on a Mac with Apple Silicon, and nothing on other systems yet.

To build it, you need Rust and two more tools once:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.131 --locked --root target/tools
```

Then build the page and serve it on your own computer:

```sh
crates/web/build.sh
python3 -m http.server 8000 --bind 127.0.0.1 -d target/web
```

Open `http://localhost:8000` and drop `tribes2gsi.exe` on the page. It unpacks the game into the storage of your browser, which takes about 610 MB, and nothing leaves your computer. After that, **Play** is enough. The page can remove everything again.

The start page also takes recordings, map packs, mods and saved settings, and has options for full screen and sharpness. [web.md](docs/documentation/web.md) explains them all.

## Settings

Keys, mouse, sound and graphics are set in the options of the game. The scripts save them in `user/base/prefs/`. Delete `clientPrefs.cs` there to start afresh.

## Frame rate

Choose the resolution and full screen under **VIDEO** in **SETTINGS**, and click **APPLY CHANGES**. The list has the sizes of your own screen, in pixels. The game starts with them the next time. **Interface** makes menus and HUD smaller or larger. Start with `-w` for a window or `-f` for full screen.

Choose **Diagnostics > Show FPS** in the menu bar, or press ⌘F. The key also works while the game holds the mouse. The number appears at the top of the screen until you switch it off or quit. It can't exceed the refresh rate of the screen, because the game makes one frame for each refresh.

**Show Frame Times** (⌘T) says how much room is left. The table below the compass changes once a second:

| Row | What it says |
|---|---|
| Between frames | At 120 Hz this is 8.3 ms. If the slowest is about 16.7, the screen showed a frame twice. |
| Processor | Work on a frame: the game, its scripts, and the list of what to draw. Waiting doesn't count. |
| Graphics chip | Drawing it. The chip slows down to save power when it has little to do, so a low load can look slower than it is. |

If one of the last two goes above the time between two refreshes, that is what held a frame up.

In the first Tribes, the sizes are under **OPTIONS > Video**, and **APPLY** sets them. The menus of the Mac work there, too, with the number above the table. **HUD Size** in the menu bar (⌘1 to ⌘5) says for how many pixels the display of a match is laid out: 640 x 480 is the largest, and 1600 x 1200 leaves the most room to see. Menus keep their size.

## How the project is laid out

| Folder | What is in it |
|---|---|
| `crates/engine/` | The engine: script language, files, objects and their rules, network, scene and sound. It needs no Mac |
| `crates/mac/` | The window, graphics, sound and networks of the Mac, in Rust, Objective-C, C and Metal |
| `crates/web/` | The version for browsers: the start page, and what runs the engine there. See [web.md](docs/documentation/web.md) |
| `crates/gpu/` | Graphics for browsers, with WebGPU |
| `crates/frame/` | What the engine and the others tell each other: pictures, sounds and keys, only as data |
| `src/` | The program for the Mac, and what is different in the app (`app.rs`) |
| `tools/release.sh` | Packs the app for a release |
| `tests/mods/` | Small mods that define what "fully scriptable" means |
| `docs/` | The [modding guide](docs/modding.md), a [page for each module](docs/documentation/README.md), and what we learned from the original program |
| `plans/` | Plans, finished and unfinished |
| `original/`, `cache/`, `user/` | The installer, its unpacked files, and your settings and mods. Not part of the repository |

## Test

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --release                     # without game files
cargo test --release -- --ignored        # with the installer
```

The tests of the browser version are in [web.md](docs/documentation/web.md#build-and-test).

Tests with the installer play real matches without a window. Some save pictures in `target/pictures/`.

To see how long frames take, run this while the Mac has nothing else to do. It prints the milliseconds for each part of the work.

```sh
SPEED=1 cargo test --release --lib speed_of -- --ignored --nocapture --test-threads=1
```

## Licence

The code is under the [MIT licence](LICENSE). Parts of it follow the Torque engines, see [THIRD-PARTY.md](THIRD-PARTY.md). The licence doesn't cover Tribes 2 itself or what the screenshots show of it. Those belong to their owners.
