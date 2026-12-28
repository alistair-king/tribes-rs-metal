# How the code fits together

These pages explain each part of the program: what goes in, what comes out, and what depends on what. For how to install and play, see the [README](../../README.md). For what the original program does and how we know, see [original-executable.md](../original-executable.md).

```text
installer ── install ──> cache/GameData ──┐
                                          ├── vfs ──> vm <──> sim ──> scene ──> draw ───> crates/mac
user/NAME ────────────────────────────────┘          scripts  objects    └────> speaker ─────┘
```

## Crates

| Crate | Holds | Needs |
|---|---|---|
| `tribes-frame` | Pictures, sounds and events, only as data, and the trait `Platform` | nothing |
| `tribes-engine` | Everything about the game | `tribes-frame` |
| `tribes-mac` | The window, Metal, sound and system calls | `tribes-frame` |
| `tribes` | `src/main.rs`, which connects them | all three |
| `tribes-web` | The engine in a browser, see [web.md](web.md) | `tribes-engine`, `tribes-frame` |

The engine compiles for other systems, but only the Mac has a window for it. This shows whether it still does:

```sh
rustup target add x86_64-unknown-linux-gnu
cargo check -p tribes-engine --target x86_64-unknown-linux-gnu
```

Its tests draw real pictures with `tribes-mac`, so they need a Mac. File names on these pages start in `crates/engine/src`, unless they say otherwise.

## Pages

| Page | Covers |
|---|---|
| [files.md](files.md) | `install`, `vfs`, `archive`: from the installer to one tree of files |
| [vm.md](vm.md) | `vm`: the TorqueScript interpreter |
| [sim.md](sim.md) | `sim`: objects, what they do in each step, and the calls scripts can make |
| [interface.md](interface.md) | `sim/gui`: menus and HUD |
| [scene.md](scene.md) | `sim/scene`, `sim/sound`, `crates/frame` and `crates/mac`: what is seen and heard |
| [web.md](web.md) | `crates/web`: the engine in a browser |
| [network.md](network.md) | `network`: recordings and the messages of the original |
| [first.md](first.md) | `first`, `model/first`, `interior/first`: the first Tribes |
| [shared.md](shared.md) | `collision`, `movement`, `interior`, `terrain`, `spawns`, `model`, `nav`, `matrix`, `audio` |

## One second in the life of the game

1. `main.rs` unpacks the installer if needed and calls `boot::boot`. That runs the original `console_start.cs`, which loads all other scripts.
2. `tribes_mac::run` opens the window. From then on it calls `Play` (`play.rs`) for every event and every picture.
3. `Play` turns real time into steps of 32 ms and calls `Vm::tick` for each. This is the only place where the game changes by itself.
4. Then `Scene::draw` lists everything the player sees and hears. It places things between the last two steps, so motion looks smooth at any frame rate.
5. `scene.m` in `crates/mac/native` draws the list and `sound.m` plays it. Neither knows anything about the game.

## Rules we keep

- **Scripts decide, the engine carries out.** Damage, scores, prices and game modes are never written in Rust. If you find yourself typing the name of a stock weapon in `crates/`, something is wrong.
- **Any script call can delete any object.** Code that calls a script must look objects up again afterwards. That's why most functions take an ID instead of a reference.
- **A mistake in a script never stops the game.** It prints to the console and the call gives empty text.
- **Pictures never change the game.** Particles and explosions have their own dice, so a server without graphics plays the same match.
