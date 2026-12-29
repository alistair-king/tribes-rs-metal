# The interface

`crates/engine/src/sim/gui` shows the original `.gui` files, which are scripts that create controls. A control is an ordinary object. What it looks like and does depends on its class and its profile, which are also set by scripts.

`Screen`, in `gui.rs`, holds the state of all controls and the canvas: the content, the dialogs above it and what has the keyboard. One pixel of the interface covers one or more of the window: `scale` in `scene.rs` keeps the interface near 800 lines, so that text stays readable on a sharp screen.

| File | Subject |
|---|---|
| `layout.rs` | Places and sizes. `placed(id)` gives a control's rectangle on the screen |
| `events.rs` | `point`, `press`, `key`, `typed`: from the mouse and keyboard to a control. Each returns whether the interface used the event. An open dialog shows even if its `visible` is off (`shows` in `gui.rs`) |
| `paint.rs` | `paint(vm, feed, art, scale, places)` draws all that is visible. Each class has a function here or in its own file |
| `look.rs`, `art.rs` | Profiles; pictures and fonts |
| `controls.rs`, `edit.rs`, `lists.rs`, `scroll.rs`, `tabs.rs`, `popup.rs`, `meters.rs`, `log.rs` | Text and buttons, entry fields, lists, scrolling, tabs, menus, sliders, the console |
| `rich.rs`, `chat.rs` | Text with tags such as `<color:ff0000>`; messages |
| `shell.rs` | The green and blue frames of the menus |
| `window.rs` | Windows that close, move and resize, such as the one about a server |
| `hud.rs`, `slots.rs`, `markers.rs` | Gauges, compass and clock; weapons and items; marks over players |
| `map.rs`, `icons.rs`, `tree.rs`, `views.rs` | The command map, and views of the world or of a model inside other controls |
| `display.rs` | Resolution and full screen, as scripts see them. `sizes.rs` picks the sizes of `Platform::screen` that have the shape of the screen, for both games. Sizes are pixels. In full screen only the width counts, and `measure` in `scene.m` finds the height. `restore` begins with the size in the settings |

## Where keys go

1. A key in `GlobalActionMap`, such as the one for the console, skips this step. `Play` offers any other key to `Vm::key`. A dialog, an entry field or a control with a shortcut may take it.
2. If nobody does, `Vm::input` looks it up in the active `ActionMap` objects, from the newest to `GlobalActionMap`. Within a map, `bind` gives a function one key and frees its old one.
3. The script function bound to it sets variables such as `$mvForwardAction`. `next_move` reads them in the next step.

## Screen sizes

`sim/interface.cs` adds **Interface** to the settings, stored in `$pref::Video::interfaceSize`: 0 automatic, 1 smaller, 2 larger. `interface_scale` in `scene.rs` turns it into whole steps, and always leaves room for the 640 × 480 of the original.

Milliseconds of the graphics chip per frame, in Katabatic with 16 bots, 1,140 frames without a window on an M1 Pro, one run each on 27 December 2026:

| Pixels | Mean | 99% below |
|---|---|---|
| 1728 × 1085 | 1.1 | 2.5 |
| 3456 × 2170 | 2.4 | 6.4 |
| 4112 × 2582 | 3.1 | 7.9 |

At 120 frames per second there are 8.3 ms for each. Between 25 and 30 frames were late at every size, because the processor needed longer for them. So a smaller size spares the graphics chip, but doesn't remove those.
