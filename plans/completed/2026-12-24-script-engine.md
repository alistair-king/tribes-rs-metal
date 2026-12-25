# Turning the game into a scriptable engine

Date: 2026-12-24. Status: complete since 25 December 2026. Based on commit `cc09b5e`.

## Purpose

Today Rust owns the game and calls selected stock functions. We want the reverse: Rust provides an engine, and TorqueScript decides which weapons, armours, vehicles, rules, game modes and interface exist. Stock Tribes 2 then becomes just the default set of scripts, and a mod is another set layered on top.

**Definition of done:** a mod folder can add a weapon, a vehicle, an armour, a HUD element and a game mode, or replace the stock rules, with no Rust changes.

## The approach

Build the new engine beside the current game, get one thin playable slice working early, then move features across group by group. The existing commands keep working until their replacement passes the same checks. We do not extend the ~80 per-callback `Native` hosts. They are deleted as each group moves.

We follow the stock boot path instead of imitating it. This gives us several features for free:

- `startup.cs` already parses `-mod` and calls `setModPaths`.
- `console_end.cs` already runs every `scripts/autoexec/*.cs`.
- `CreateServer` already loads every `scripts/*Game.cs`, so a new game mode is just a file.
- `loadMissionStage2` creates `Game` from the mission type and runs the `.mis` file as script.

### Size of the job

Measured with a text scan of the installer scripts. It includes some false matches and misses names that scripts also define, so treat these as rough.

| Surface | Count |
|---|---|
| Script files reached by a CTF/Hunters server | 106 |
| Engine functions those files call | about 140 |
| Engine methods those files call | about 240 (about 200 without AI and admin) |
| Object classes used in mission files | 29 |
| GUI files / control classes | 136 / 112 |

The engine surface is finite. Binding each call once per class replaces repeating it in many hosts.

## Architecture

```text
installer, mod folders, .vl2 ──> vfs ──> vm <──> sim (objects, datablocks, events)
                                                  │
                                         classes (Player, Item, Projectile...)
                                                  │
                              world/physics ──────┴────> scene feed ──> Metal, audio
                                                  └────> gui control tree
```

| Module (`src/engine/`) | Responsibility |
|---|---|
| `vfs` | Ordered mounts, last mount wins, case-insensitive paths, `findFirstFile` |
| `vm` | Lexer, full parser, interpreter, namespaces, packages, built-in functions |
| `sim` | Object registry, IDs and names, groups, dynamic fields, datablocks, event queue |
| `classes/*` | One file per engine class: typed fields, methods, tick, callbacks raised |
| `connection` | `commandToClient`/`commandToServer`, tagged strings, control object |
| `scene` | Generic list of models, effects and sounds for the renderer |
| `gui` | Control tree built from `.gui` files (phase 6) |

Dependencies point one way: `vfs` and `vm` know nothing about Tribes, and `sim` knows nothing about Metal.

### Core rules

1. There is one VM and one object registry per process. An object keeps its ID and fields until deleted.
2. Script errors log a console warning and carry on, as in Torque. They never stop a callback or a match.
3. The last definition wins for functions. Redeclaring a datablock updates it.
4. No Rust code names a specific weapon, pack, armour, turret or map. Behaviour depends on engine class and datablock fields.
5. An unsupported engine call returns an empty string and is counted in a coverage report, so gaps are visible but not fatal.

### Pseudocode

```text
boot(args):
    vfs.mount(installer archives); vfs.mount(user data)
    console.exec("startup.cs", args)        # script handles -mod, autoexec, CreateServer

call(object, method, args):
    for ns in object.namespace_chain():     # name, class, superClass, className, engine parents
        if f = functions[ns::method]:  return interpret(f, [object] + args)
        if n = natives[ns::method]:    return n(engine, object, args)
    warn("unknown command"); return ""

schedule(ms, object, method, args):
    events.push(now + ms, object, method, args)   # any function, any arguments

tick():
    events.run_due()                        # skip events whose object was deleted
    for object in sim.ticking(): object.class.tick(engine, object)
    scene.publish()

projectile hit:
    call(projectile.datablock, "onCollision", projectile, target, modifier, point, normal)
```

Scripts re-enter the engine freely (`damage` calls `damageObject`, which calls `applyDamage`), so class code must not hold an object borrowed while calling script. Objects are looked up by ID before and after each call. Settle this in phase 3, because it is hard to retrofit.

## What we keep, adapt and retire

| Keep | Adapt | Retire, group by group |
|---|---|---|
| Archive and compression readers | Parser: add missing syntax | `script/load.rs` file list |
| Terrain, interior and material loaders | Collision: hits return object IDs | `events.rs` `Action` enum |
| Metal shaders and audio output | Weapon image state graph: remove named cases | The `Native` hosts and `Program` linking |
| Movement solver and its tuning | DTS loading: generic nodes, sequences, mounts | `Weapon`, `Pack` and armour enums |
| Move codec and network evidence | Bot navigation: becomes engine methods | `script/ctf`, `hunters`, `tr2` modules |
| Tests, as expected results | `PlayerFrame`: becomes the scene feed | Mission and asset whitelists |

## Phases

Each phase ends with a check that can pass or fail. Sizes are relative.

### Phase 0: Safety net (small)

Done 2026-12-24. Details are in the development log.

1. [x] Stop one script error from removing CTF, Hunters or TR2. Each failing callback is now isolated, so the rest of the tick also runs. The two-human match no longer ends either.
2. [x] Read `$TeamDamage` from one source, `$Host::TeamDamageOn`. The old `1` in the blast and flash code turned out not to change damage. It only skipped the friendly-hit notice, which still has no HUD route.
3. [x] Save reference traces in `tests/traces/`: movement, seven weapons, a disc jump and a flag capture. Two runs match exactly. ELF, shocklance, missile and targeting laser need a target, so their existing tests cover them.
4. [x] Add the test mods with the reason each one fails, in `src/baseline/mods.rs`.
5. [x] Try generic loading on all 244 models.

Result of item 5: 230 models load their geometry through the general path. Animation sequences parse for all 235 models in format 19 or newer. Phase 4 needs these gaps closed:

| Gap | Models |
|---|---|
| Formats 15 to 18 | `disc_explosion`, `grenade_projectile`, `mortar_projectile`, `plasmabolt`, `octahedron`, `chaingun_shot`, `borg3`, `borg11` |
| Animated scale | `disc` |
| No static geometry or materials | `effect_plasma_explosion`, `heavy_male_dead`, `bombers_eye`, `turret_muzzlepoint` |
| Empty file | `xorg2` |

This checked that the data can be read, not that every animation plays correctly. Playback is still written per model.

### Phase 1: Files and mods (small)

Build `vfs` with installer, folder and `.vl2` mounts plus `setModPaths`. Script writes go only to the user data folder.

→ Check: a file in a mod replaces the stock copy, `findFirstFile` sees both layers, and paths such as `../` are refused.

**Done.** The installer is unpacked once into `cache/`, using the file names in its own setup script. This gives the original `GameData` layout, including the Classic mod, so the engine only needs to mount folders and `.vl2` files.

Decisions:

- Priority, highest first: mods in `setModPaths` order, then `base`. Within a mod, the user's folder beats the original install. Within a folder, loose files beat `.vl2` files, and later archive names beat earlier ones. Torque's released source confirms that loose files beat archives. Archive name order is an assumption, which only affects three stock textures.
- Scripts write to the first mod's folder in the user's data, never to the unpacked game.
- The commands people play with still use the old loader. Phase 3 connects the new one.

### Phase 2: Virtual machine (medium)

Complete the syntax, value conversion, number formatting, precedence, live packages, `eval`, `call`, `exec` and built-in functions. Functions resolve when called, not when linked. Remove the small instruction and depth limits, keeping one generous guard against endless loops.

→ Check: every stock script parses, or has a documented reason. A behaviour table agrees with KorkScript, and with the original executable where they might differ.

**Done.** All 516 stock scripts, GUI files and missions parse, plus the 522 seen with Classic active. Every file under `scripts/` except autoexec also runs from start to finish, for both. What fails is only what phase 3 onwards provides: engine classes and their methods.

- The installer contains the original executable unencrypted, so the behaviour table follows that. It differs from later Torque: numbers print with six digits, integers are unsigned, and `datablock A(B) : C` puts the parent outside the brackets. KorkScript follows later Torque, so we read its source but did not run it for comparison.
- [`src/engine/calls.tsv`](../../src/engine/calls.tsv) lists 1,268 functions and methods found in the executable, with argument counts. This replaces the estimate above and is the checklist for phases 3 to 6.
- Moved to phase 3: matrix functions, `FileObject`, `schedule` and time, because they belong with objects.
- Two deliberate differences. A function that ends without `return` gives an empty string, where Torque leaks whatever text it handled last. A package applies to every call, where Torque can skip it for call sites that have already run.

### Phase 3: Objects and headless boot (large)

Build `sim`, `SimObject` to `ScriptObject`, all datablock classes, the namespace chain and the event queue. Boot `startup.cs` in dedicated mode with local stand-ins for the retired login service, then load a mission.

→ Check: `CreateServer` completes. Every object in the `.mis` file exists with its fields, all 84 missions have a recorded result, and the coverage report lists missing calls by frequency.

**Done.** The original boot script starts a dedicated server, and all 84 mission files load in all 133 mission and mode combinations they name, with stock scripts and with Classic. A separate reader compared 15,499 objects and 123,588 fields with the files and found no differences. The `tweak` and `timer` mods pass. Try it with `cargo run --release -- server -mission Katabatic CTF -mod Classic`.

- We did not have to write the datablock classes by hand. [`classes.tsv`](../../src/engine/sim/classes.tsv) holds all 287 classes with parents, 1,428 fields and defaults. [`docs/original-executable.md`](../../docs/original-executable.md) explains how they were read.
- "Loads" means the mission starts and its scripts run. Nothing moves, collides or is powered yet, because calls such as `setRechargeRate` and `allocTarget` belong to phases 4 and 5. The `server` command lists what is missing.
- Three calls in stock scripts fail in the original too: `findNexus` on a group, and `getDataBlock` on a water block and on a static shape.
- Matrix functions moved to phase 4, where something uses them. `SimObject::save` and `dump` are only used by the editor and debugging, so they wait as well.
- `-mod` must be the last option. The original boot script skips the option after the mod's name.

### Phase 4: First playable slice (large)

One CTF map with one human: `GameConnection`, `Camera`, `Player`, `Item`, `Trigger`, `StaticShape`, weapon images, and linear, tracer and grenade projectiles. Add the generic scene feed so the slice is visible, using a simple HUD.

→ Check: spawn, move, fire, take damage, die, respawn and capture a flag, all through stock scripts. Traces match phase 0 or the difference is explained. **The weapon and package test mods pass here.** This is the main go/no-go point.

**Done.** Stage 1, joining and moving, is done. The stock client and server scripts run together, load a mission, show the play screen, join a team, spawn a player and start the match. Only key presses go in. A test does this on every stock mission that has CTF, and once with Classic. Stage 2, contact, is done too. Items fall, bounce and rest, players pick them up and take the enemy's flag, triggers report who enters and leaves, players block each other, and falls hurt through `Armor::onImpact`. Stage 3, combat, is done. Weapon images and linear, tracer and grenade projectiles work, and so do damage, death, respawn and capturing a flag. Stage 4, animation, is done: sequences tell scripts when they end, bodies and arms move, and objects can be mounted on others. Stage 5, the scene, is done: `tribes game` plays the slice in a window. Stage 6 passed the go/no-go check:

- `railgun`, `shotgun`, `newmode` and the packed railgun pass, installed as a player would install them.
- Movement matches the old engine to 1 cm over ten seconds with the same inputs. Weapon pauses, a disc jump and capture scores match or are explained in the development log.

Decisions:

- Walking, jumping and jetting keep the tuned solver of the old game, now shared in `movement::body`. Its numbers come from the scripts' armour datablocks.
- The solver had one mistake, corrected with the vehicles (25 December 2026): above 25 m/s a player on the ground had no friction and slid on without pressing anything. The original brakes at any speed. This also changes the old game, which shares the solver.
- Energy follows the original instead of the old game. `rechargeRate` is added in every tick, also while jetting, and the jets work again as soon as there is enough energy.
- Fixed shapes and buildings collide by their geometry, everything else as a box.
- A new native renderer, `native/scene.m`, draws generic lists. The old view stays with the old engine until phase 7.
- One reader, `engine::model`, loads all shape formats. This closes the format gaps that phase 0 listed.

### Phase 5: Remaining gameplay classes (large)

Move one group at a time, deleting its old hosts in the same change:

1. Remaining projectiles, packs, grenades and mines (done, except that the old hosts remain)
2. Power, generators, stations, sensors and force fields (done, except that the old hosts remain)
3. Turrets and deployables (done, except that the old hosts remain)
4. Vehicles (done, except that the old hosts remain)
5. Bots and navigation (done, except that the old hosts remain)
6. Hunters and TR2, then DM, Siege, CnH, DnD, Bounty, Rabbit and Team Hunters (done, except that the old hosts remain)

→ Check for each group: its installer tests pass on the new engine, its old hosts are gone, and no stock item names are left in its Rust code.

**Change to this phase (25 December 2026):** the old hosts are not deleted group by group. They are one connected body of about 65,000 lines that the old commands and their tests still use. Taking out one group breaks the others, and repairing them would be work on code that phase 7 removes. So the old path stays frozen and goes as a whole in phase 7. Until then the middle part of the check above stays open for every group.

### Phase 6: Interface (large)

Build the GUI control tree, profiles, `Canvas`, `ActionMap` and message callbacks. Start with the controls used by the play HUD, then inventory, scores and menus.

1. Play HUD, chat, inventory, scores and menus (done)
2. Command map, 3D views in menus, client targets, the command tree and key settings (done)

→ Check: the stock HUD and inventory screen come from `.gui` files, and the HUD test mod appears. (Both met by step 1.)

**Done.** Movable frames and the general tree view are left out: only the editors, the debugger and the screens of closed online services use them.

### Phase 7: Cleanup and mod support (medium)

Remove the old `Simulation` path, make the new engine the default, and write the README, changelog, module documentation and a short modding guide.

→ Check: all test mods pass, and a real community mod loads with its missing calls listed.

**Before the old path goes:** the new engine still has no sound, particles, explosions or precipitation. The old one has them, so they must be carried over first, or phase 7 would lose features.

Progress:

- Step 1, sound: done on 25 December 2026.
- Step 2, particles, explosions, shots, debris and weather: done on 25 December 2026.
- Step 3, removal of the first engine, new default and documents: done on 25 December 2026.

**Done.** All test mods pass. Classic, which ships inside the installer, served as the community mod: it loads, and three calls are missing (`installThreat`, `setPersistent`, `scopeWhenSensorVisible`). No mod from outside the installer has been tried.

Replay was dropped, not ported. Its reader worked with the first engine's weapons, poses and settings throughout, so a port would have been a rewrite. The format of moves stays in `src/network.rs`.

### Later: Multiplayer

Ghosting, datablock transfer and prediction get their own plan. Phase 3 keeps server and client roles apart and sends commands through `connection`, so this can follow without another rewrite.

## Test mods

Kept in `tests/mods/` and written by us, so they contain no original game files.

| Mod | Proves | Passes in phase |
|---|---|---|
| `tweak` | Datablock and function overrides, last one wins | 3 |
| `timer` | Package with `Parent::`, custom fields, any `schedule` | 3 |
| `railgun` | New weapon, item, projectile and effects | 4 |
| `shotgun` | Several projectiles per shot | 4 |
| `newmode` | A game mode from one `*Game.cs` file | 4 |
| `packed` | The same mod loaded from a `.vl2` | 4 |
| `vehicle` | New vehicle and explosion | 5 |
| `hud` | `autoexec` script with a new HUD control | 6 |

## Risks

| Risk | Response |
|---|---|
| Two engines at once raises upkeep | Freeze features on the old path; delete hosts group by group |
| Model code is written for specific stock shapes | Phase 0 found the data is readable. A generic animation player is still needed in phase 4 |
| Movement feel changes | Move the solver unchanged and compare traces |
| Torque details are uncertain | Compare with KorkScript and the original; record evidence |
| Script speed with full matches | Measure in phase 4; compile to bytecode only if needed |
| Mods run untrusted code | No shell or network access; file writes stay in the user folder |
| Replay depends on the old simulation | Keep it frozen on the old path until phase 7, then port or drop it |

## Decisions

Defaults in use. Say if any should change:

1. **VM:** extend our Rust parser rather than embed KorkScript. We already parse nearly all stock functions, and this avoids a C++ dependency. KorkScript stays as the comparison tool.
2. **Replay work:** pause it, apart from fixing breakage.
3. **Physics:** keep the present 8 ms solver during the move. Consider the original's 32 ms tick separately, with evidence.
4. **First target:** stock CTF from the base installer. TribesNext patches come later, as another mounted layer.
5. **Scope of mods:** server rules first, client interface mods in phase 6.
6. **Workflow:** the work happens in the `engine-rework` worktree, with a commit at each logical step.

The community mod for the final test was open. We used Classic.
