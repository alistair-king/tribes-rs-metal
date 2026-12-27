# The interface

`src/engine/sim/gui` shows the original `.gui` files, which are scripts that create controls. A control is an ordinary object. What it looks like and does depends on its class and its profile, which are also set by scripts.

`Screen`, in `gui.rs`, holds the state of all controls and the canvas: the content, the dialogs above it and what has the keyboard. One pixel of the interface covers one or more of the window: `scale` in `scene.rs` keeps the interface near 800 lines, so that text stays readable on a sharp screen.

| File | Subject |
|---|---|
| `layout.rs` | Places and sizes. `placed(id)` gives a control's rectangle on the screen |
| `events.rs` | `point`, `press`, `key`, `typed`: from the mouse and keyboard to a control. Each returns whether the interface used the event |
| `paint.rs` | `paint(vm, feed, art, scale, places)` draws all that is visible. Each class has a function here or in its own file |
| `look.rs`, `art.rs` | Profiles; pictures and fonts |
| `controls.rs`, `edit.rs`, `lists.rs`, `scroll.rs`, `tabs.rs`, `popup.rs`, `meters.rs`, `log.rs` | Text and buttons, entry fields, lists, scrolling, tabs, menus, sliders, the console |
| `rich.rs`, `chat.rs` | Text with tags such as `<color:ff0000>`; messages |
| `shell.rs` | The green and blue frames of the menus |
| `hud.rs`, `slots.rs`, `markers.rs` | Gauges, compass and clock; weapons and items; marks over players |
| `map.rs`, `icons.rs`, `tree.rs`, `views.rs` | The command map, and views of the world or of a model inside other controls |
| `display.rs` | Resolution and full screen, as scripts see them. `offered` picks the sizes of `draw::screen` that have the shape of the screen. Sizes are pixels. In full screen only the width counts, and `measure` in `scene.m` finds the height |

## Where keys go

1. A key in `GlobalActionMap`, such as the one for the console, skips this step. `Play` offers any other key to `Vm::key`. A dialog, an entry field or a control with a shortcut may take it.
2. If nobody does, `Vm::input` looks it up in the active `ActionMap` objects, from the newest to `GlobalActionMap`.
3. The script function bound to it sets variables such as `$mvForwardAction`. `next_move` reads them in the next step.
