# Play the first Tribes

28 December 2026

Starsiege: Tribes (1998) also keeps its rules in scripts. This plan runs those original scripts in our engine, as we do for Tribes 2. The same program plays both games, depending on which game's files it finds. Work happens on the branch `tribes-1`, and Tribes 2 must stay as it is.

## What is in the installer

Looked at on 28 December 2026. `original/tribes_fullgame.zip` holds the game's folder with its files ready to use, so there is no installer to take apart.

| Part | Found | What it means for us |
|---|---|---|
| Archives | 90 `.vol` and 45 `.ted` files, nothing in them compressed | New, but small. A trial script already reads them all |
| Scripts | 80 files, 27,600 lines | An older form of the same language. Our parser takes 28 files as they are |
| Engine functions | Scripts call 389 that are named in the original program | Most of the work |
| Missions | 46, as scripts with `instant` objects | Come with the language |
| Models | 209 `.dts`, versions 5 to 8 | Another format than in Tribes 2. A new reader that fills our `Model` |
| Buildings | `.dis`, `.dig`, `.dil` | Another format. A new reader that fills our `Interior` |
| Ground | `.ted`, with heights, materials and light | A new reader that fills our terrain |
| Pictures | 3,425 with 8 bits and a separate palette | A new reader |
| Screens | 76 `.gui` files, binary | A new reader, and older kinds of controls |
| Recordings | 15 | Evidence for the network messages, later |

The language differs in a few ways: `::` inside any name, blocks such as `PlayerData larmor { … };` and `instant Turret "x" { … };`, lists in braces as values, numbered texts (`IDGUI_MAIN_MENU = 00100100, "…";`), and old console lines such as `bind` and `focusClient`.

## What we can reuse

- **As it is:** window, Metal, WebGPU, sound output, key input, files and mods, the script machine behind the parser, the loop that runs the game, and the ways of testing.
- **With another reader in front:** drawing and collision of models, buildings and ground.
- **As a pattern only:** players, weapons, vehicles, turrets, bots, screens and network. Names and rules differ. The first game calls `GameBase::getPosition(%obj)`, not `%obj.getPosition()`, and has other movement values, such as `jetForce` and `groundTraction`.

## Structure

```
crates/engine/src/
  vm/                one machine, two forms of the language
  first/             volume, palette, material, ground; the mission, its scene and the camera
  model/first.rs     reads a shape into the same `Model`
  interior/first.rs  reads a building
```

```
game = detect(folder)            # Scripts.vol means the first game, scripts.vl2 the second
files = Vfs::open(folder, game)  # .vol or .vl2
vm = Vm::new(game.language)
register(shared functions); register(game's own functions)
vm.exec(game.first_script)       # console.cs in both
```

Readers return the types that drawing and collision already use. Code of the two games only meets in `detect`, in `register` and in the parser. If a shared part would need many questions about which game it is, the first game gets its own.

## Steps

- [x] 1. **Files.** Find the game in the ZIP or in a folder; read volumes, palettes and pictures. *Check:* all 8,547 entries can be listed and read, all pictures decode, and some match what a public tool shows.
- [x] 2. **Language.** *Check:* all game scripts and missions parse, a list explains each exception, and the tests of Tribes 2 don't change.
- [x] 3. **A map to look at.** Ground, sky, buildings and models on a mission, with a free camera. *Check:* every mission loads; pictures of three maps for you to compare with your memory.
- [x] 4. **Walk, ski and jet.** Movement and collision from the original program and the values in `ArmorData.cs`. *Check:* speeds and heights computed by the original code, run in the emulator, match ours.
- [x] 5. **The game's rules.** Data blocks, items, weapons, damage, turrets, stations, vehicles, flags. *Check:* a server without a window plays Capture the Flag by the original scripts, with no unknown function. In five parts:
  - [x] 1. **The server.** *Check:* every mission starts by `console.cs` and `server.cs`; players join, spawn with the gear of the scripts, die, come back, and the next mission loads.
  - [x] 2. **Things in the world.** Items, flags, power, stations and damage. *Check:* a player takes a flag home and scores, and buys at a station.
  - [x] 3. **Weapons.** Projectiles and explosions. *Check:* every weapon does the damage that its data block says.
  - [x] 4. **Turrets, sensors, vehicles and moving things.** *Check:* turrets shoot at the other team, and lifts and doors move.
  - [x] 5. **Bots and a whole match.** *Check:* the one of step 5.
- [x] 6. **Screens and sound.** Main menu, options, in-game display, inventory, commander map. *Check:* start the game, choose a map, play, and quit, only with the original screens. Approved on 28 December 2026. In five parts:
  - [x] 1. **Menus.** Read the `.gui` files, draw their controls, and pass on mouse and keys. *Check:* the files are read to the last byte; the main menu opens by `console.cs`, and every button leads where its script says. (70 of the 76 files are read. The other six are older than the program, which has no use for them. Films don't play and are skipped.)
  - [x] 2. **From the menu into a match.** The player's program and the server run together, as in the original. *Check:* "Host game" with a chosen map ends in a match with the player in it, who can walk, shoot and leave. (Keys that you change and other settings aren't saved yet; that belongs to part 4.)
  - [x] 3. **The display in a match, and what weapons look like.** Health, energy, weapon, compass, chat, scores; players with their animations; explosions, tracers and beams. *Check:* each gauge shows what the server knows; pictures to compare. (There was no picture of the original program at hand, so they were only compared with what its code and files say.)
  - [x] 4. **Settings, keys and sound.** *Check:* a changed key works and is still there after a restart; every sound that scripts play is found. (The pages for filters and columns belong to the server list and stay empty. Graphics detail and gamma are saved but change nothing. The music isn't in the installer.)
  - [x] 5. **Inventory, objectives and the commander map.** *Check:* buy at a station and give an order, only with the original screens. (The map is drawn live from above, where the original makes a picture when it opens. Squads can't be folded, and the mouse pointer doesn't change over the map.)
- [x] 7. **Training missions and bots.** *Check:* all eight training missions can be finished. Approved on 29 December 2026. (A test plays them with keys and mouse; a person hasn't yet. For missions 5 to 8 it lifts the server's time limit, because it is slow.)
- [x] 8. **Recordings.** *Check:* the 15 supplied recordings are read to the last bit, as for Tribes 2. Approved on 29 December 2026.
  - [x] 1. **Read them.** *Check:* the one of step 8, and the values of the datablocks agree with the scripts.
  - [x] 2. **Play them.** *Check:* all 15 play to their end from the original menu, without errors.
- [x] 9. **Playing with others.** First only between our own programs on this Mac. Approved on 29 December 2026. Servers of other people are not contacted: that needs the permission of their owner and a new approval. The messages are those of the original, as far as its program and the recordings show them. In five parts:
  - [x] 1. **Writing messages.** The other half of the reader from step 8. *Check:* all messages of the 15 recordings are written again, and read back the same.
  - [x] 2. **The connection.** Joining, numbers and confirmations, lost and doubled packets, silence, leaving. *Check:* two ends talk over a line that loses, doubles and mixes up packets, and nothing important is missing. A wrong version, a wrong password and a full server are refused.
  - [x] 3. **What the server tells each player.** Datablocks, players, scores and objects. *Check:* on every mission, what arrives is what the server has.
  - [x] 4. **Playing.** Moves go to the server; the own player goes on at once and is corrected. *Check:* a second program joins from the original menu, walks, shoots, takes a flag, sees the next mission, and leaves.
  - [x] 5. **Servers.** A server without a window, and finding servers on the local network. *Check:* start one from the command line, find it in the original list and join it.

Each step ends with all tests, for both games, and a commit. Step 3 is the first point where there is something to see, and step 5 the first where it is a game.

## Findings

- **Files.** All 8,547 entries are read. Of the 3,425 pictures, 146 name palette 0, which no file has. They are parts of the display in a match, and use the main palette. All others decode. The marks between the parts of a ground block are for the editor.
- **Ground.** The rule for turned and flipped pictures was found by matching the edges of neighbours. With it, 2,500 random pairs on Raindance have no visible seam.
- **Language.** Four scripts in `scripts.vol` and most of `ted.vol` are for a console that was gone before the game came out. Nothing runs them. How it calculates and compares is now read from the program, see [the notes](../../docs/original-executable.md#how-the-first-tribes-calculates-and-compares).
- **Light in buildings.** `.dil` files have no public description. Their layout is known now, and tested on all 1,636.
  A building on a mission can have a small `.dil` file of its own. It only replaces the surfaces whose light differs there, and names them by where their light starts in the whole file. This holds for all 1,110 such files.
- **Shapes and buildings.** All 209 shapes and 733 of 736 buildings are read. The other three name a file that the game doesn't have. For 37 shapes the stored size is wrong, but they look whole.
- **Missions.** All 46 load, and no picture, shape or building that they name is missing. Only the scripts of the training missions ask for functions that come with step 5.
- **Sun and ground.** The light stored for the ground fits the sun of the mission in the 44 missions compared: 0.05 off on average, on a scale from 0 to 1, and 0.14 if the rows ran the other way. The rest should be shadows, which the comparison leaves out.
- **Turns.** Of 296 stations, generators and panels that stand on the floor of a turned building, 293 do so with our direction, and 110 with the opposite one.
- **Triangles of the ground.** The program cuts each square as we draw it: 1,500 random places have the same height and slope.
- **Movement.** The rules are in [the notes on the program](../../docs/original-executable.md#how-players-of-the-first-tribes-move). In 217 of 222 random walks, every tick is within a millimetre of what the original code computes. The other five end up to four centimetres apart. At all 2,370 places where players can start, they land on something.
- **Missing in the movement.** Nobody can jump during the landing animation in the original. This waits for animations. So far only light armor is used.
- **Rules in scripts.** Deathmatch missions replace the function that hands out the starting gear, so players there begin with only a blaster. This and the training missions work without any code of ours for them.
- **Unknown functions.** None is left on the way through all missions. `getObjectByTargetIndex` (map of the commander) and `BanList::add` are still missing. No test calls them.
- **The whole match.** The test puts its player at the flags instead of walking there, as bots of the original never take flags. Six bots fight around them.
- **`True` in conditions.** Stations only work if `"True"` counts on both sides of `&&`, as they ask `%thread == 1 && GameBase::isActive(%this)`. The program does the same: a text `True` counts as 1 wherever it needs a number.
- **Things in the world.** The rules are in [the notes on the program](../../docs/original-executable.md#things-in-the-world-of-the-first-tribes). Players don't block each other yet.
- **Weapons.** The rules are in [the notes on the program](../../docs/original-executable.md#weapons-of-the-first-tribes). The tests fire each weapon at another player and compare the damage, the kind of damage and who gets the credit with the data blocks. What they look like is in [another part of the notes](../../docs/original-executable.md#shots-and-explosions-of-the-first-tribes).
- **Turrets, sensors, lifts and vehicles.** The rules are in the notes on the program, for [lifts and doors](../../docs/original-executable.md#lifts-and-doors-of-the-first-tribes), [sensors and turrets](../../docs/original-executable.md#sensors-and-turrets-of-the-first-tribes) and [vehicles](../../docs/original-executable.md#vehicles-of-the-first-tribes). On a mission the plasma, ELF, rocket and indoor turrets hurt an enemy, and leave their own team and anyone alone while they are switched off. Vehicles are bought at a station of Raindance. The box around a vehicle doesn't turn with it yet.
- **Not compared with the original yet.** Joining goes by our reading of the program and by its scripts. Nobody ran the original server next to ours.
- **Writing messages.** All 39,065 packets of the recordings are written again and read back the same, 88 % of them bit for bit. In the others, only bits without a meaning differ, such as an empty list that could also be left out.
- **The connection.** With 0, 10 and 40 % of the packets lost, both ends agree on which ones arrived. Two programs on this Mac join, get refused, leave, and throw each other out over real sockets.
- **What the server tells each player.** On all 46 missions, the program that joins ends up with the same data blocks, people, scores, scenery and objects as the server. Of 388 data blocks in a recording, ours are the same up to rounding, except for eleven fields: some differ between versions, and some the original never sets. With one of six packets lost, every explosion in the test still arrives. With one of three lost, joining can fail and some explosions are missing.
- **Finding servers.** A server that the built program ran from the command line, tied to 127.0.0.1, was found in the original list by a second program, which then joined it. The call to the whole local network has not been tried, because that would have left this Mac.
- **Not done.** Lists of servers on the internet: nobody has given permission. On the page of the list, the filters, the choice of columns and their widths are missing. So are bans (`BanList`).
- **Playing on another server.** Where the player's own program puts them is where the server puts them a moment later, within five centimetres. When a message of the server came, no correction was larger than two centimetres, except where the test itself moved the player.
- **Guessed so far.** What the original sends for a place on the commander's map has two numbers whose meaning we don't know. We send the values that are most common in the recordings.
- **Left out so far.** Lamps that a mission adds (`SimLight`), snow and rain, stars, the lens flare, flying debris, shadows, marks of bullets, and the shield around a player that is hit.

## Risks

- **The network is the most uncertain.** It is older than that of Tribes 2 and we found no public description. Steps 1 to 7 don't need it.
- **Movement** decides whether it feels like Tribes, and exists only in the original program. It was built with another compiler (Borland), so our notes on the Tribes 2 program don't carry over.
- **Versions.** Players today use later community versions. We don't know yet which version is in the ZIP, or whether its messages match theirs.
- **Rights.** The licence in the ZIP forbids copying, reverse engineering and derived works. We don't pass on any of its files, and players bring their own copy. Whether step 4 onwards is acceptable is the owner's decision.

## Decisions

- One program for both games. A second repository would mean fixing everything twice.
- Later: the first game in the browser, the mission editor, IRC chat, and the intro film (`.smk`, a closed format).
- Public [notes on the model, building and ground formats](https://gist.github.com/jamesu/9d25c16d5d11b402f9dc75d11df76177) have no licence. They serve as a hint, checked against the files, and no code or text is copied. They leave out the light of buildings (`.dil`).
