# Changelog

## 0.3.36 — 2027-01-01

### Added

- In the browser, the page that asks for a game has a button to get the right file. For Tribes 2 it downloads `tribes2gsi.exe` directly. For Starsiege: Tribes it opens the download page at Gamepressure, whose links to the file itself expire.

## 0.3.35 — 2026-12-30

### Changed

- In the browser, the start page of Starsiege: Tribes looks like the menus of that game, and its tab comes first.

## 0.3.34 — 2026-12-30

### Added

- Starsiege: Tribes can be played in the browser, too. Choose it at the top of the page and drop `tribes_fullgame.zip` on it. The page also takes scripts, recordings, maps and saved settings for it, and has the choice of the **HUD size**. Tribes 2 and its settings stay where they are.

### Changed

- Starsiege: Tribes draws neighbouring parts of the ground with the same picture together, and WebGPU draws the letters of a text together.

### Fixed

- WebGPU lost the graphics card when hundreds of pictures arrived at once, loaded everything again and lost it again.
- In the browser, a page that was hidden while a lost graphics card came back could stop the game.

## 0.3.33 — 2026-12-29

### Added

- Tribes 2 can be played in the browser without building anything, at [alistair-king.github.io/tribes2-rs](https://alistair-king.github.io/tribes2-rs/). `tools/publish-web.sh` publishes the page.
- The page links to its source code and to the licences of its libraries.

## 0.3.32 — 2026-12-29

### Added

- An app for players without Rust, under [Releases](https://github.com/alistair-king/tribes2-rs/releases). It asks which game to play and for your own copy of it, and keeps its files in `~/Library/Application Support/Tribes2-rs/`. `tools/release.sh` packs it.
- **Show Files in Finder** in the menu of the program opens the folder with your settings, mods and recordings.

## 0.3.31 — 2026-12-29

### Added

- `tribes -1` starts the first Tribes and `tribes -2` starts Tribes 2, which stays the default. The switch comes first, before all other words. `tribes first` still works.

## 0.3.30 — 2026-12-29

### Added

- The first Tribes: scripts can use `postAction` to do what a key does. Scripts for skiing need it. The README shows how to install one.

### Fixed

- The first Tribes: a file in a folder inside `user/first/config/` no longer replaces a file of the game with the same name. Scripts reach it by its path, as in the original.

## 0.3.29 — 2026-12-29

### Added

- The first Tribes: **Video** in the options lists the real sizes of your screen, not only "640x480". The chosen one also counts for a window, and is used again the next time.
- The first Tribes: the menu **HUD Size** of the Mac makes the HUD of a match smaller, as more pixels did in the original. Menus stay as large as they are. The settings remember the choice.
- The first Tribes: **Diagnostics > Show FPS** and **Show Frame Times** work, and scripts can read `$ConsoleWorld::FrameRate` and `$ConsoleWorld::msecsPerFrame`.

## 0.3.28 — 2026-12-29

### Fixed

- The first Tribes: the bar on the loading page grows while the data of a server arrives. It always looked empty, because we took "0.45 of it" as 0.45 percent. The text below it, such as "Pingback satellite uplink check...", was missing, too.

## 0.3.27 — 2026-12-29

### Added

- The first Tribes: the program now speaks version 1.40, too. Many servers on the internet refused us with "requires version 1.30", and one asked for 1.40. Servers with the messages of 1.11 and 1.30 work as before, because the server says which ones it uses. Our own servers let programs from 1.11 on join.

### Fixed

- The first Tribes: a server can have more than 255 data blocks of one kind, if both sides speak 1.40. Large mods need that.

## 0.3.26 — 2026-12-29

### Changed

- The first Tribes: every server in the "Join game" list can be joined, not only "x64 Base". The server sees the address of your connection, and your player's name.

## 0.3.25 — 2026-12-29

### Added

- The first Tribes: the program now speaks version 1.11, which servers on the internet ask for. The real "x64 Base" refused us because we said that we are 1.0, as the original 1.8 does.
- The first Tribes: a server of version 1.11 can ask that players have the same models as it has, with `validateShape` and `validateMaterials` in a data block. We calculate the checksum from the player's own files, and leave with the message of the original if it differs. Our own servers can ask for it, too.
- The first Tribes: if the ZIP file has the official patch to 1.11 (`tribes18to111.exe`), its 26 new missions are unpacked, too. The game unpacks once more into a new folder, `cache/Tribes-1.11-…`. The old folder `cache/Tribes-…` isn't used any more.
- The first Tribes: ground with blocks of 64 or 128 squares, which the missions of the patch have.

### Changed

- The first Tribes: our servers refuse programs that say they are older than 1.11, as the original does. That includes our own versions before this one.

### Fixed

- The first Tribes: if a mission has no light of its own for a building, the building with the usual light is used, as in the original. Before, it was missing.

On 29 December 2026 this version joined the real "x64 Base". We could read all 527 data packets of those 54 seconds. The server didn't ask for the same models, so that part is only tested between our own programs.

## 0.3.24 — 2026-12-29

### Fixed

- The first Tribes: JOIN GAME, REFRESH ALL and the buttons of the server details did nothing when the list was opened through the menu. The original scripts write the name of that page in another case there.

## 0.3.23 — 2026-12-29

### Added

- The first Tribes: the console says when the program asks a server to let us join. If the server doesn't answer, "Connecting to server" shows for 48 seconds before an error appears.

## 0.3.22 — 2026-12-29

### Added

- The first Tribes: the internet server "x64 Base" can be joined, because its owner agreed. All others stay blocked. This is only tested between our own programs, not on the real server yet.
- `tribes first -log FILE` writes all packets from and to a joined server to a new file.

## 0.3.21 — 2026-12-29

### Added

- The first Tribes: "Join game" can list servers on the internet. It asks the master server of today's players, `t1m1.pu.net`, whose admin agreed. It asks at most once in 30 seconds. `$pref::lanOnly = true;` switches it off. These servers can't be joined yet, and servers that you host aren't announced. So far this is only tested with a stand-in, not with the real master.

### Changed

- The first Tribes: at most 20 servers are asked at once, and 10 for details, as in the original.

### Fixed

- The first Tribes: joining a server could take up to 48 seconds if its first answer got lost.

## 0.3.20 — 2026-12-29

### Added

- The first Tribes, step 9, part 5: finding servers. "Join game" lists the servers in the local network, with the columns, sorting, favorites and server details of the original. This completes the plan.
- `tribes first -dedicated MISSION` runs a server of the first Tribes without a window. Options of the original, such as `+exec FILE`, work too.

### Changed

- The first Tribes: whoever hosts a game can now be found and joined by others in the local network. `$Host::BindAddress` limits that. Walking through a mission with `tribes first MISSION` stays closed.

## 0.3.19 — 2026-12-29

### Added

- The first Tribes, step 9, part 4: playing on the server of another program, from the original menu and with all of its pages. Tests walk, jump, fly, shoot, talk, shop, buy and fly a vehicle, give orders on the map, die, take a flag home, go on to the next mission and leave, also with one in six packets lost. Another test has a player who hosts and one who joins. For now, only programs on the same Mac can connect.

### Fixed

- The first Tribes: the menus for chat and orders were empty from the second match on, and after watching a recording.

## 0.3.18 — 2026-12-29

### Added

- The first Tribes, step 9, part 3: a player from another program gets the whole match: data blocks, people, teams, scores, objectives, orders, messages and sounds, and everything on the mission that is near enough to be seen. A test joins a server on all 46 missions and compares both worlds. Another one fires ten weapons next to a player elsewhere, with and without lost packets, and goes on to the next mission.
- Recordings of the first Tribes: stations, turrets and vehicles explode when they are destroyed. Turrets, sensors and vehicles are on the commander's map if the player can also see them.

### Fixed

- Recordings of the first Tribes: lifts and doors that never moved were at the wrong place, orders that a player hadn't accepted yet looked accepted, and on many missions tiny numbers for the haze were read as huge ones.
- The first Tribes: after a recording or a match on another server, some pages of the menu could be missing, as the files that both used were gone.

## 0.3.17 — 2026-12-29

### Added

- The first Tribes, step 9, parts 1 and 2: our programs can connect to each other. All messages of the 15 recordings can be written again and read back the same. A player joins with `connect("IP:127.0.0.1:28001")`, and the server can refuse because of the version, the password or too many players. Lost and doubled packets don't matter, and both sides notice when the other one is gone. The server doesn't show its world to such players yet. For now, only programs on the same Mac can connect.

## 0.3.16 — 2026-12-29

### Fixed

- Recordings of the first Tribes: a player whom you watch, and the vehicle that you ride in, no longer jerk. A player moved twice when a message about them came and was pulled back by the next one. Passengers and the camera didn't follow when a vehicle or player was moved to its right place.

## 0.3.15 — 2026-12-29

### Fixed

- Recordings of the first Tribes no longer jerk when the player turns. The view only turned in the steps of the game, 31 times a second, while everything else moved in every frame.

## 0.3.14 — 2026-12-29

### Added

- The first Tribes, step 8, part 2: RECORDINGS in its menu plays the 15 recordings that come with the game, with everything that the player saw and heard: the display, zooming, the view from behind, the commander's map and the pages. Escape ends one. A test plays all 15 to their end.

## 0.3.13 — 2026-12-29

### Added

- The first Tribes, step 8, part 1: recordings can be read. All 39,065 packets of the 15 recordings that come with the game are understood to their last bit. They can't be watched yet.

## 0.3.12 — 2026-12-29

### Added

- The first Tribes, step 7: all eight training missions can be played to their end. A test does so for each of them, from the menu and back to it.

### Fixed

- Bots of the first Tribes fire mortars at a place that you paint with the targeting laser.
- Scripts of the first Tribes no longer count bots among the players. Before, the bots of the weapons training couldn't be hurt.
- Scripts find a bot whether its name is written with upper or lower case letters, as in the original.
- Empty lines on the objectives page of the first Tribes leave a gap.

## 0.3.11 — 2026-12-28

### Added

- The first Tribes, step 6, part 5: the pages for the inventory, the objectives and the commander. At a station you buy and sell with the mouse, and keep favourites. What you select turns in front of you.
- The commander's map of the first Tribes. It shows the mission from above, with your team, what its sensors see, and their range. You zoom, move the map, select players and give them orders. An order shows on the compass, with the distance.
- Cameras and turrets can be watched from the commander's page.

### Fixed

- Pages in a match of the first Tribes use the colours of the mission, as in the original.
- Text in the middle of the screen no longer keeps the mouse from the buttons under it.

## 0.3.10 — 2026-12-28

### Added

- The first Tribes, step 6, part 4: sound. You hear steps, jets, weapons, explosions, turrets, vehicles, lifts, machines and voices, from their direction and with their distance.
- The settings of the first Tribes. You can change keys, mouse, sound and full screen on the original pages. They are saved when you quit, and the volume starts at full, as in the original.

### Fixed

- `export` of the first Tribes saves something: its scripts leave out the `$` of the variables.

## 0.3.9 — 2026-12-28

### Added

- The first Tribes, step 6, part 3: the display in a match. It shows health, energy, weapons with their ammunition, compass, clock, crosshair, marks over players, chat, scores and the menus that open with Tab and `V`. You can write to others and zoom.
- Players of the first Tribes can be seen, with their skins and weapons. They run, crouch, jet, look up and down, fall and die with the original animations.
- Weapons of the first Tribes show what they do: tracers, trails, smoke, lasers, lightning and explosions, with their light.

### Changed

- Players of the first Tribes see from where their head is, and shots start at the hand in the pose of aiming. Before, both came from the shape at rest.

### Fixed

- Shapes of the first Tribes no longer slide away when an animation moves the box around them.

## 0.3.8 — 2026-12-28

### Added

- The first Tribes, step 6, part 2: from the menu into a match. "Host game" starts a server on your own Mac and lets you join it, all by the original scripts. You look around with the camera, fire to get on your feet, and then walk, jet, use weapons with the original keys, open the lobby with Escape, go back or leave. The next mission follows by itself. Other players, shots and the display aren't drawn yet.
- The camera of those who only watch flies or circles a player, as the scripts say.

### Changed

- Players of the first Tribes see, aim and fire from the height of their eyes and hands. Before, all of that started at their feet, also for bots.

## 0.3.7 — 2026-12-28

### Added

- The first Tribes, step 6, part 1: the menus. `tribes first` runs the original start script, which opens the original menu with its own pictures and fonts. You can add a player, choose a mission and read its briefing. "Host game" gets as far as the loading page. On the options page the tabs are empty, and the server list and chat do nothing yet.

### Changed

- `tribes first` opens the menu. `tribes first missions` lists the missions.

## 0.3.6 — 2026-12-28

### Added

- The first Tribes, step 5, part 5: bots. They walk along their ways, look for enemies, aim as well as their `iq` says, and fight. In a test, a match of Capture the Flag with bots runs by the original scripts until a team wins and the next map starts.

### Changed

- Players of the first Tribes die when their damage reaches the maximum. Before, only `Player::kill` did that.

## 0.3.5 — 2026-12-28

### Added

- The first Tribes, step 5, part 4: turrets, sensors, vehicles and moving things. Turrets open, aim ahead of enemies that their team sees, and fire. That includes the rocket turret with its guided missiles and the ELF turret. Lifts carry players, and doors and force fields open. Players buy vehicles at a station, get in, fly, fire, take passengers, crash and get out. All of this works on the server and in the tests, and is not drawn in the window yet.

### Changed

- Scripts of the first Tribes compare as the original does: numbers as numbers and texts as texts, without a difference between upper and lower case. Force fields and some doors never opened before because of this.
- `getObjectType` returns the usual spelling of a class, however a script wrote it.

## 0.3.4 — 2026-12-28

### Added

- The first Tribes, step 5, part 3: weapons. All weapons of the players fire, reload, spin and run out as their data blocks say, and bullets, plasma, discs, grenades, mortars and lasers do the damage that is written there. The ELF gun drains, the repair gun repairs, and mines and hand grenades go off. They work on the server and in the tests. In the window you can't fire yet.

### Changed

- What players of the first Tribes carry now adds to their mass, so they accelerate less.
- Explosions of the first Tribes: only other players, buildings, shapes and the ground protect a player. Everything else is also protected by loose things.

## 0.3.3 — 2026-12-28

### Added

- The first Tribes, step 5, part 2: things in the world. Players take flags home and score, buy at stations, drop things and pick them up, get hurt by hard landings and explosions, and enter areas that call the scripts. Energy, repairs and the animations that scripts wait for run too. Weapons, turrets, moving things and bots are still missing.

### Changed

- In the scripts of the first Tribes, `"True"` also counts as true on both sides of `&&` and `||`, not only alone in a condition.

## 0.3.2 — 2026-12-28

### Added

- The first Tribes, step 5, part 1: missions start as a server by the game's own `console.cs` and `server.cs`. In the tests, players join, get a team, spawn with what the scripts give them, die, come back and go on to the next mission, on all 46 missions. A match can't be played yet: weapons, turrets, stations, moving things and bots follow in the next parts.

### Changed

- `tribes first MISSION` starts the mission through that server too, so what the scripts write goes to `user/first`.

## 0.3.1 — 2026-12-28

### Added

- The first Tribes, step 4: `tribes first MISSION` starts on foot. You walk, crouch, jump, ski and jet in light armor, and the ground, buildings and shapes stop you. The rules come from the original program and the values from its scripts. `F` changes to the free camera and back.

## 0.3.0 — 2026-12-28

### Added

- The first Tribes, step 1: its game folder is found and unpacked from `original/tribes_fullgame.zip`, and its volumes, palettes, pictures and ground can be read.
- The first Tribes, step 2: the script machine reads the older form of the language. All missions and all scripts that the game runs are valid.
- The first Tribes, step 3: `tribes first MISSION` flies through a mission with a free camera, and `tribes first` lists all 46. It shows the ground, the sky, buildings with their light, and everything with a shape. Nothing moves yet, and nothing stops the camera.

## 0.2.77 — 2026-12-28

### Changed

- When a player drives a vehicle on wheels, such as the mobile base, everything that the server says is read. Before, the rest of a recording or match fell apart from that moment: players dropped out of vehicles, and objects were missing or in wrong places.

## 0.2.76 — 2026-12-28

### Changed

- What the game draws in a second is called frames, no longer pictures: in the table of **Show Frame Times**, in the speed that the browser shows, and in the documentation.

## 0.2.75 — 2026-12-28

### Changed

- In a browser, a page that closed while it noted down how to install a mod could no longer start the game. Such a note is now thrown away, and the older version of the mod stays.
- In a browser, a file that couldn't be deleted is tried again later, as those that couldn't be written.
- An account at TribesNext is only asked for if there is room to save it. If saving it fails all the same, it stays in memory, and submitting again saves it without asking for another.

## 0.2.74 — 2026-12-28

### Changed

- In a browser, no mod can take the place of `base`. An archive called `base.zip` with scripts in it was taken for one, and deleted the player's maps.
- In a browser, a mod only replaces its older version once all of it has arrived. If the page closes in between, the next start finishes the rest. A mod with a damaged map pack is refused.
- In a browser, settings are replaced at once or not at all. A full storage left an empty file. What couldn't be saved is tried again later.
- Leaving the game while TribesNext makes an account waits for it and keeps it. Before the account is asked for, leaving cancels it.
- Cancelling an attempt to join a server tells it so. It could have kept a player standing there for a minute.
- **Quit** in the Dock and logging out save the settings too.

## 0.2.73 — 2026-12-28

### Added

- The window with a server's info, and the one for writing mail, look like the original's and have their close button. Players can move them by the title and resize them at the right edge, the lower edge and the corner. Without the button, the server window stayed open for good, because the game remembers that it was open.

## 0.2.72 — 2026-12-28

### Changed

- Grenades, mortars, debris and smoke fall with the gravity that the server sets. On servers with the Classic scripts they fell too slowly, so explosions happened below the end of the trail.
- Triangles and names disappear when a player dies, and don't show for cloaked players.
- As in the original, triangles need a clear line of sight and don't show beyond the visible distance. Marks that always show, such as those of flag carriers, still do.

## 0.2.71 — 2026-12-28

### Changed

- In a browser, the full screen also comes back when the player leaves the game's menu with a click in it.

## 0.2.70 — 2026-12-28

### Changed

- The project is called `tribes2-rs` now, because it isn't only for the Mac. The README covers the browser version too.

## 0.2.69 — 2026-12-28

### Added

- The start page in a browser has options for the full screen, for drawing every pixel and for showing the speed. The browser remembers them.

## 0.2.68 — 2026-12-28

### Added

- The start page in a browser takes recordings, map packs and mods, dropped or chosen, and lists them. Recordings can be watched and saved from there, and one says if its map is missing.
- A list next to **Play** chooses the mod, and the browser remembers it.
- **Save my settings** puts all settings into a file, which the page and a Mac can take back.

### Changed

- When the game ends, it calls `onExit`, as the original does. The scripts save all settings there. Before, only screens that save by themselves did, also on a Mac.
- The page in a browser saves files as soon as the game writes them, and all settings when it hides or closes.

## 0.2.67 — 2026-12-28

### Added

- Before the game is unpacked, the start page in a browser links to TribesNext, and says that the player can remove the unpacked game again.

## 0.2.66 — 2026-12-28

### Changed

- Once the game is unpacked, the start page in a browser shows the background with which the game is about to open, and its title in the game's own letters. Both come from the player's copy.

## 0.2.65 — 2026-12-28

### Changed

- The start page in a browser looks like the windows of the game. While the game loads, a bar shows that something happens.
- The licence on that page has its quotation marks. They were shown as unknown characters.

## 0.2.64 — 2026-12-28

### Changed

- A new name for a set of equipment stays on its tab when the inventory opens again. The old name came back until the next start, on the Mac and in browsers.
- The loading screen no longer shows the words "Map Name" and "Mission Type" before it knows them.

## 0.2.63 — 2026-12-28

### Changed

- In a browser the graphics card needs about a quarter less time for a large picture. On large screens the game is sharper: it may have 3072×1800 pixels, up from 2560×1600.

## 0.2.62 — 2026-12-28

### Added

- `crates/web/tests/speed.mjs` times the same recording or match in a browser and on the Mac, with Metal and with wgpu.

### Changed

- In a browser the game hardly stops any more when an explosion or a weapon first comes into view. Its pictures are unpacked before they are needed, as on the Mac.
- The list of the sky's pictures is read once and not for every picture, on the Mac as well.

## 0.2.61 — 2026-12-28

### Added

- The tests for browsers can run in any browser that a person opens, with `HAND=PORT`. Safari 26.6.2 and Chrome 159 pass them.

## 0.2.60 — 2026-12-28

### Changed

- After a new build of the page for browsers, loading it again is enough. Browsers went on with the old engine, because its address was the same.

## 0.2.59 — 2026-12-28

### Changed

- In a browser, parts of the ground no longer look like dark holes. They were see-through, so the page behind the game showed.

## 0.2.58 — 2026-12-27

### Added

- The game can be played in a browser, alone or with bots: with the keyboard, the mouse, sound and music. Settings stay in the browser.

### Removed

- The page for browsers no longer shows a mission from a fixed place, only the tests do.

## 0.2.57 — 2026-12-27

### Added

- The page for browsers shows how fast pictures come.

### Changed

- The page for browsers draws at most 2560×1600 pixels and stretches them. On a whole large screen, pictures came up to half a second late.

## 0.2.56 — 2026-12-27

### Added

- `crates/gpu` draws with WebGPU. The tests draw all their pictures with it and with Metal, and compare them.
- The page for browsers shows Katabatic from a fixed place once the game is unpacked.

## 0.2.55 — 2026-12-27

### Added

- A page unpacks the installer into the storage of a browser. The game loads from there and keeps its settings there.

### Changed

- The installer is read in pieces, not all at once, so that a browser has room for it.

## 0.2.54 — 2026-12-27

### Added

- `crates/web`: the engine runs in a browser, without pictures or sound. A test plays the same match there and natively, and compares every tick.

### Changed

- All files go through `disk.rs` and all clocks through `clock.rs`. On a Mac they use the same calls as before. In a browser, files are in memory or read in parts from what the page provides.

## 0.2.53 — 2026-12-27

### Changed

- The engine is a crate of its own, `crates/engine`, and contains nothing that needs a Mac. It also compiles for Linux, but there is no window, graphics or sound for Linux. `crates/mac` has the code for macOS, `crates/frame` the data between the two, and `src/main.rs` connects them. All commands stay the same.

## 0.2.52 — 2026-12-27

### Changed

- The engine asks for everything that only a system can do through one trait, `Platform`: the screen, the size of the window, the local time, the addresses of networks, new keys and the priority of threads. All code for macOS is in `src/mac`, and the data that both sides share is in `src/frame`.

## 0.2.51 — 2026-12-27

### Added

- Small Rust libraries read pictures and archives: `flate2`, `crc32fast`, `png`, `zune-jpeg`, `sha1_smol` and `getrandom`.

### Changed

- Pictures, archives and logins no longer use macOS. This is the first step to an engine that doesn't need a Mac. JPEG pictures differ from before by 0.6 of 255 on average, and eight grey pictures are no longer made lighter.

### Removed

- `native/texture.c` and `native/inflate.c`.

## 0.2.50 — 2026-12-27

### Changed

- Flags in Hunters have their cloth again, in red, blue, yellow and green. They were black, because macOS drops the colour of a pixel with an alpha of 0. In this game, alpha can also say how much a surface shines. 67 pictures were affected.
- Players and flags wear their team's colours, also in recordings. Before, everyone had the plain skin, because the name of a skin came with an internal number.

## 0.2.49 — 2026-12-27

### Changed

- The inventory screen appears every time. Before, it only did the first time, and later the HUD disappeared without it. Scripts hide a dialog before they close it, and the original draws an open dialog all the same.
- An action has one key, as in the original: a new one replaces the old one, and the settings show it. Before, all keys stayed, and the settings showed the oldest. If your saved keys have several for one action, the last one counts.

## 0.2.48 — 2026-12-27

### Added

- **Interface** in **SETTINGS** makes menus and HUD smaller or larger, without changing the resolution. It takes the place of the bit depth, which a Mac doesn't have.

### Changed

- The game starts with the resolution and the full screen of the settings. The original's options `-f` and `-w` start it in full screen or in a window once. Before, it always began in a window of 1280 × 800.
- The green button of the window counts as a change of **FULL SCREEN**.

## 0.2.47 — 2026-12-27

### Changed

- **SETTINGS** offers the sizes that macOS knows for your screen, instead of eight fixed ones.
- The chosen size counts in full screen too. The game draws that many pixels, and macOS enlarges the picture. Before, full screen ignored it.
- A size now means pixels in a window as well, so 2560 × 1600 on a Retina screen is what 1280 × 800 was before.

## 0.2.46 — 2026-12-27

### Changed

- `setPowerAudioProfiles` no longer shows up as an unknown command. The original keeps the two sounds and never plays them (`0x6884f0`), so nothing is missing.

## 0.2.45 — 2026-12-27

### Added

- `-log FILE` writes all packets from and to a server to a new file, to find out why a connection fails. The file contains the chat and the names of others, so don't share it.
- The terminal says when a server sends something that we can't read.

### Changed

- Closing the window tells the server that you leave. Before, your player stayed there until the server gave up waiting.

## 0.2.44 — 2026-12-27

### Changed

- The menu shows the servers on TribesNext's list after a login with `-online`. In the first real search, all 35 answered.

## 0.2.43 — 2026-12-27

### Added

- The menu can show the servers on the list that TribesNext keeps. It reads the list at most once a minute, and servers on it are only asked about themselves. This is switched off for now, because it contacts the servers of strangers.

### Removed

- Email, chat and the browser for tribes, whose service has closed. The check for email showed an error a few seconds after each login.

## 0.2.42 — 2026-12-27

### Added

- Start with `-online` and choose **CREATE NEW ACCOUNT** to make an account at TribesNext, who agreed to this. The program waits a minute between attempts, never tries again by itself, and forgets the service once the login window closes.

## 0.2.41 — 2026-12-27

### Added

- The original's window for a new account can make one the way TribesNext does. It is switched off: the program doesn't know the address or the key of the real service, so **CREATE NEW ACCOUNT** only says that it can't do this yet. We tested it with a service of our own.

## 0.2.40 — 2026-12-27

### Changed

- Players collide with the solid parts of a building, as in the original, and no longer with the walls that are drawn. That includes walls that can't be seen.
- Bumps into buildings end where they did in the original more often, above all at slanted walls. In our recordings about 4% are still off by more than 2 mm, down from 13%.

## 0.2.39 — 2026-12-27

### Changed

- Vehicles move properly in recordings and in network games. Messages hold a vehicle's speed itself, but we took the number for speed times mass, so vehicles all but stopped after each message and then jumped.
- Vehicles steered by others go on turning between messages.
- Our server sends the speed and the spin of a vehicle as the original does. Together with an older version of this program, vehicles in network games move wrongly. The same goes for recordings of vehicles from matches that an older version hosted.

## 0.2.38 — 2026-12-27

### Changed

- The recorded player stays on the path of the recording. Before, playback could drift away by many metres, for example against a wall that the player had walked around.
- Squares of the terrain are cut in two along alternating diagonals, as in the original. All of them were cut the same way, so players, bots and vehicles touched slightly wrong ground everywhere. The drawn ground follows.
- The keys in some recordings no longer act two or three moves early.

## 0.2.37 — 2026-12-27

### Changed

- Sounds no longer hold up the picture. Starting and stopping them could take 30 ms, which made recordings skip once most sounds could be heard.
- At most 60 raindrops or snowflakes start again in one picture, so a fast view through rain no longer stutters.
- A second recording no longer crashes the game when explosions or debris of the first were still flying.

## 0.2.36 — 2026-12-27

### Changed

- Recordings have their sounds back: weapons, jets, engines, machines, rain, wind and animals. Two links in the messages of a server had the wrong names, so most sounds played without a volume.
- Explosions and debris of players, vehicles, turrets and buildings are no longer swapped in recordings.
- An `AudioEmitter` starts with the values of the original, such as full volume and endless repeats.
- Together with an older version of this program, the player who joins loses most sounds, and explosions and debris are swapped. The same goes for recordings of matches that an older version hosted.

## 0.2.35 — 2026-12-27

### Changed

- The mouse pointer stays visible and free while a recording plays, so the menu bar can be reached.

## 0.2.34 — 2026-12-27

### Added

- **Diagnostics > Show Frame Times** (⌘T): a table with the time between pictures, and what the processor and the graphics chip needed for them, on average and at worst in the last second.

## 0.2.33 — 2026-12-27

### Added

- A menu **Diagnostics** in the menu bar of the Mac, with **Show FPS** (⌘F).
- The first menu, with the name of the game, has **Quit** (⌘Q). The key worked before, but there was no menu.

## 0.2.32 — 2026-12-27

### Changed

- The graphics chip needs about a third less time for most pictures.
- The window no longer keeps the samples and depths of a picture, which took about 250 MB at full screen.

### Removed

- The drawing mode `CUTOUT`, which nothing used.

## 0.2.31 — 2026-12-27

### Added

- Another thread unpacks pictures before they are needed. Until now the game stopped for up to 66 ms when a weapon, an explosion or a building first came into view.

### Changed

- Names of fields and classes, shadows, skins and the ways of bots take much less time, with the same matches as before. With 16 bots on Katabatic, about 20 of 1,140 pictures come late at 120 a second, instead of 303.
- Animated pictures load each frame once, however often it is shown.

## 0.2.30 — 2026-12-27

### Added

- A test that plays the same match twice and compares where everything is. It prints a number to compare with other versions.

### Changed

- The game remembers the type of each object instead of looking it up for every search along a line. Listing what is seen takes about half as long, with the same matches as before.

## 0.2.29 — 2026-12-27

### Added

- A measurement of how long pictures take, without a window: `SPEED=1 cargo test --release --lib speed_of -- --ignored --nocapture --test-threads=1`. The game itself hasn't changed.
- A [plan](plans/completed/2026-12-27-performance.md) for making it faster, with the first results.

## 0.2.28 — 2026-12-26

### Added

- Servers outside the local network can be joined by their address, after a question that you answer with **Yes**. No real one has been tried.
- Limits for what a server can send. If it makes far more than a game needs, or never confirms our answers, you leave it with a message.
- Tests with a million packets of noise, and with whole games in which one side gets damaged packets or extreme values.

### Changed

- A button no longer runs a text that came from a server as code. The original's lobby would, when you confirm to kick a player whose number is really a piece of script.
- `$LoginPassword` is emptied when you join a server, so that no script can read the password from then on.

## 0.2.27 — 2026-12-26

### Added

- `tribes -online` shows the login window. It opens a TribesNext account from `user/public.store` and `user/private.store`, which you copy from the GameData folder of a Tribes 2 where you have logged in. Nothing is sent to TribesNext.
- A server that asks for such an account gets the proof that it is yours. Only servers in the local network can be joined so far.
- The first library from elsewhere, `num-bigint`, for numbers with thousands of bits.

## 0.2.26 — 2026-12-26

### Added

- A server asks each player for a sum over the files of shapes, and a player answers. Real servers do this, and don't let anyone go on without an answer. Someone with other files is dropped within two minutes. `$Host::CRCTextures` includes the textures.
- If a shape differs from the server's, the player's game says which one and leaves.

### Changed

- `getFileCRC` returns the same number as in the original.
- Versions before this one can't join a server of this version.

## 0.2.25 — 2026-12-26

### Added

- [What it takes to join servers on the Internet](docs/internet-servers.md), and a plan for it. Nothing connects to them yet.

### Changed

- A server's question about our files is read to its end. One flag was missing, so messages after it in the same packet could have been lost.

## 0.2.24 — 2026-12-26

### Added

- **DEDICATED** in the menu works. The game closes, and a server with the chosen mission, bots and mod goes on in the same terminal.

## 0.2.23 — 2026-12-26

### Changed

- Scripts that a server's message calls can ask for the address, the ping and the loss of the connection.
- Settings from a failed attempt to join no longer apply to the next one.

## 0.2.22 — 2026-12-26

### Changed

- Scripts that a recorded message calls can tell that a recording plays, and how far it is.
- Scripts that a server's message calls can change the connection and mark targets. This used to be ignored.
- When a recording of a game on another computer can't start, the game says so instead of reporting success.
- Missions that share a terrain file but differ in its holes or the size of its squares each look as they should.
- After a long pause, clouds and effects no longer jump ahead of the game.
- A packet that arrives after a sign of life with the same number is sent again, and not lost for good.

## 0.2.21 — 2026-12-26

### Added

- `tribes server` also says how many functions of the original engine are here, and lists those that do nothing or only a part.

### Changed

- Settings with accented letters no longer get lost at the start, and accepting the licence again keeps your own player. Files are replaced at once, so a failure leaves the old one.
- Playing one mission after another no longer fills the memory with old terrain and buildings.
- A lost packet no longer makes a server forget which objects a player knows, and packets of the last mission no longer count for the next.
- A late or invalid request to join no longer throws out a player who is in the game.
- Scripts that schedule themselves without end no longer freeze the game. The console names them.
- Explosions, smoke, rain and moving clouds pause and slow down together with a recording.
- When a recording can't be saved, the game says so, keeps it, and tries again later.

## 0.2.20 — 2026-12-26

### Changed

- Players move their legs again in a game that starts after the menu has shown a warrior.

## 0.2.19 — 2026-12-26

### Changed

- Leaving a game with bots no longer locks up. Bots can also be kicked.

## 0.2.18 — 2026-12-26

### Changed

- In third person, your own body no longer jerks back and forth as you move.

## 0.2.17 — 2026-12-26

### Changed

- Sliders move one at a time, and what belongs to them follows at once: the number of bots, the volumes, gamma and the speed of the mouse.

## 0.2.16 — 2026-12-26

### Added

- `-bot NUMBER` starts the mission of the command line with that many bots, as in `-mission DustToDust Hunters -bot 4`. With 0 there are none.

### Changed

- Bots rarely get stuck any more. They look for the opening in a wall or a ceiling before they fly through it, start flights from the right floor, finish their patrols, and leave a station before they fight.

## 0.2.15 — 2026-12-26

### Added

- The MIT licence, and the notices of the Torque engines in `THIRD-PARTY.md`.

## 0.2.14 — 2026-12-26

### Changed

- Joining a server over a network that loses packets no longer hangs at the loading screen. A lost message could go out again together with a later one that has the same number, and one of them vanished.
- The jets of a vehicle no longer cut out for its pilot when energy is low, so the vehicle doesn't jump when the server's answer arrives.
- Several tests can unpack the installer at the same time.

## 0.2.13 — 2026-12-26

### Added

- Bullet marks on the ground and on buildings, footprints, and the dust or snow that feet throw up. The option for decals works.
- Inventory stations and vehicle pads light up when they hand something out.
- Bases without power show their alarm lighting. `setAlarmMode` works, also on servers elsewhere.
- Armour, items and vehicles reflect the sky, where the map names a picture for that. The option for environment maps works.
- Rings in the lens when looking towards the sun, for maps and mods that bring their pictures.

### Changed

- The light of a station is deleted when it is over. It used to stay for the whole match.

## 0.2.12 — 2026-12-26

### Added

- Players, vehicles and items cast shadows on the ground and on buildings. The slider in the options works: outlines, round shadows or none.
- Shields light up when they take a hit, also in recordings and on servers elsewhere.
- Marks over the beacons and target lasers of one's own team, with the distance and where to point the weapon in hand. `setBeaconNames` works.
- Players go down after a hard landing and get up again.
- Weapons and packs move as their states say: recoil, reloading, spinning barrels and muzzle flashes. Servers send which sequence belongs to a state.
- Shots, items and carried things light up what is near them, as their datablocks say.

## 0.2.11 — 2026-12-26

### Changed

- Enemies are red again in recordings and on servers elsewhere: their arrows, flags and health bars were white. Red is also what teams see before a script sets a colour.
- Waypoints have the colours of the player's team while a camera shows the game.

## 0.2.10 — 2026-12-26

### Changed

- The ground no longer sticks through buildings in recordings and on servers elsewhere. Only the first of its holes was used.
- The launch menu shows words instead of numbers.

## 0.2.9 — 2026-12-26

### Changed

- The ground, buildings and other things no longer stay missing in the window after a slow start. A step that wasn't drawn threw away what it had loaded.
- The dialog for a new warrior no longer covers a recording that is started from the command line.

## 0.2.8 — 2026-12-26

### Added

- Making recordings, with F3 and F4 as in the original. It works in a game on this Mac and on a server elsewhere, and goes on through a change of mission. The files have the original's format.
- `startRecord`, `stopRecord` and an honest `isRecordingDemo` for scripts.

### Changed

- When a recording starts, moves that the server hadn't answered yet count for the first correction, as they do in a running game.

## 0.2.7 — 2026-12-26

### Added

- Hosting and joining in a local network from the original menus. The list shows name, ping, mission and players, and the window about a server shows teams and scores. Favorites, searching by name and entering an address work too.
- `$Host::BindAddress` chooses the address where a server listens.

### Changed

- Programs now listen on all addresses of the Mac, not only for copies on the same one. They ignore everyone outside the local network.
- With `-dedicated` no window opens, and the server runs by itself.
- A game goes on while its window is hidden, as others may play in it.
- Tab stops in formatted text count from the left edge, not from the margin.

## 0.2.6 — 2026-12-26

### Added

- Pilots and gunners of a game over the network steer without delay. Their program computes the vehicle or turret at once and corrects it when the server answers.
- The sliders for packet rate and size in the options work, with the original's limits. By default a server now sends 16 packets of 240 bytes a second, as in the original, and not 31 of 450. While a mission loads it sends faster.
- `setSimulatedNetParams` also delays what a player sends, not only what the server sends.

### Changed

- Turrets in recordings and over the network tilt their barrels correctly. The number in the message counts from the lowest to the highest tilt of that turret, not from 0 to 180 degrees.

## 0.2.5 — 2026-12-26

### Added

- Several copies of the game can play together on one Mac. A dedicated or hosted game listens on its port, and another copy joins with `JoinGame("IP:127.0.0.1:28000");` in the console. Loading, teams, weapons, vehicles, flags, scores, chat, the change to the next mission and leaving go through the stock scripts and the original's own messages. For now the port only answers programs on the same Mac, and `connect` refuses every other address.
- The script calls `setNetPort`, `allowConnections`, `disableCyclingConnections`, `getPing`, `getPacketLoss`, `setSimulatedNetParams`, `clearPaths`, `setMissionCRC`, `activateGhosting`, `resetGhosting`, `transmitDataBlocks`, `sendTargetsToClient`, `scopeToClient`, `clearScopeToClient` and `setScopeAlways` do their work. A server can have a password, and calls `onDrop` with the reason when a player goes.

### Changed

- Vehicles of a recording have the right density if it isn't in the message. They took the default of vehicles instead of the one for all shapes.

## 0.2.4 — 2026-12-26

### Added

- Recordings of the original game play from beginning to end, with `tribes play FILE` or from the original's Recordings screen. Weapons, shots, explosions, chat, scores, sounds, the HUD and the command map all work. Space pauses, and plus and minus on the number pad change the speed.
- The script calls `playTargetAudio`, `renameFile` and `getFileModifyTime`, and the variables `$timeScale` and `$globalActionMapOnly`.

### Changed

- The upper body stands still when you look through a player's eyes, as in the original, unless a sequence says otherwise. The weapon in view sways less.
- The command map lists teammates and equipment that are out of sight. Teammates always have their marker.
- Particles that name one picture through `animTexName` or `textureName` no longer show as white squares.
- White diamonds no longer float where a mission has its markers.
- Words of a target's name that begin with `_` are left out of labels.

## 0.2.3 — 2026-12-25

### Changed

- Players run, jump, ski and jet by the original's own rules, step for step. Before, the feel was tuned by hand. In recordings of real matches we now usually end up exactly where the original server had the player. Expect small differences from version 0.2.2, most of all when you jet sideways: that costs more height now, as it did in the original.
- Players are boxes, as in the original, and no longer three spheres. They no longer sink into some floors and slopes.
- Bots climb and cross gaps in a way that suits the exact jets.
- An observer who circles something stays 4 m away, not 4.5 m, and keeps off walls as in the original.

### Added

- A first version of `tribes play FILE`, which shows a recording. It is unfinished: weapons, chat and scores are missing or wrong.

### Removed

- The comparison with the hand-tuned movement of the first engine, `tests/traces/movement.txt`. Real recordings took its place.

## 0.2.2 — 2026-12-25

### Added

- `tribes recording FILE` reads a recording of the original game to its end and says what it holds. Protocols 48 and 51 are supported. It doesn't play recordings yet.
- The layout of every network message of the original, in `src/network/wire.txt`, with [the evidence](docs/network-evidence.md).

## 0.2.1 — 2026-12-25

### Added

- `$fps::real` holds the frame rate. Type `metricsMain.setVisible(true);` in the console to show it during a match.

### Changed

- The key left of the 1 on a US keyboard opens and closes the console. Before, it did nothing, because the scripts call it `grave` or `tilde`.
- Scripts can bind punctuation by the original's other names too, such as `minus` and `comma`.
- Keys in `GlobalActionMap` work while a menu or a text field is open, as in the original engine.

## 0.2.0 — 2026-12-25

The game now runs from its original scripts. The first engine, which called selected script functions from Rust, is gone.

### Added

- An engine that runs all stock scripts from `console_start.cs` on: TorqueScript with packages and namespaces, the original class tree, datablocks and layered files with archives.
- Mods. Put them in `user/NAME` and start with `-mod NAME`. The Classic mod runs.
- The original interface: menus, warrior setup, hosting, HUD, inventory, scores, chat, command map, key settings.
- Every stock weapon, pack, vehicle, turret, station and game mode, and bots, through the stock scripts.
- Sound, music, particles, explosions, debris and weather from the scripts' datablocks.
- `tribes server`, which runs without graphics and lists the engine calls that a mod still lacks.
- Eight test mods, a modding guide, module documentation and this changelog.

### Changed

- `tribes` without a command opens the original menu. Before, it listed the contents of the installer.
- `tribes game` is the same as `tribes`. Without `-mission` it no longer starts Katabatic by itself.
- Weapon states last whole steps of 32 ms, as in the original. A pause between shots can be up to 96 ms longer than before.

### Removed

- The first engine with its commands `view`, `ctf`, `inventory`, `play`, `inspect-rec` and `check-*`.
- Playback of `.rec` recordings, and the reader for them. Both were part of the first engine.
- The local match in two windows (`--host-local`, `--join-local`). Multiplayer gets its own plan.
- The developer examples `scripts` and `kork`.

The last commit that still has all of these is `0542038`.

## 0.1.0 — 2026-12-17 to 2026-12-24

The first engine: offline matches, a map viewer and playback of recordings. See the [development log](docs/development-log.md).
