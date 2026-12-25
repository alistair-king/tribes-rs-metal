# Changelog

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
