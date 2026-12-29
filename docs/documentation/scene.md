# What is seen and heard

## `sim/scene.rs`

`Scene::draw(vm, part, size, seconds)` fills a `Feed` with one frame. `part` says how far time is between the last two steps, from 0 to 1. `Play::frame` calls `draw_after`, which also takes how much time passed in the game: a long pause counts for less there, and scripts change the pace. `remember(vm)` notes all places before a step, so that the scene can blend.

The order within a view: sky, terrain, objects, water, force fields, then everything transparent from far to near, effects, weather, the rings of the sun, and last the tint when under water. Marks on surfaces come before the effects.

| File | Subject |
|---|---|
| `scene/ground.rs` | Sky, clouds, terrain, buildings, water |
| `scene/shapes.rs` | Models with their skins and moving parts |
| `scene/shots.rs`, `scene/fields.rs` | Tracers, bolts and beams; force fields |
| `scene/weather.rs` | Rain, snow, lightning |
| `scene/effects.rs`, `scene/effects/` | Particles, explosions, rings, debris and what emits them |
| `scene/pictures.rs`, `scene/windows.rs` | Finding pictures by name; smaller views inside the interface |
| `scene/ahead.rs` | Unpacking pictures on another thread before they are needed |

`Scene::read_ahead` runs for every frame, for about 0.3 ms at most unless a single file takes longer. It looks at the texts in the fields of new datablocks and objects. Any that names a shape or a picture goes to the thread `pictures`. `find_picture` takes what is ready and unpacks the rest itself, so the thread never changes what is shown. A browser has no threads, so there `Ahead::ask` unpacks the file itself, usually one for each frame of the game.

Effects learn about explosions from `Sim::blasts`. They remember the last number they saw, so nothing is shown twice.

`scene/shadows.rs` finds what casts a shadow (`Caster`), draws its outline with `outline` into the picture `SHADES`, and puts it on the faces below, cut to the shadow's box by `inside`. `scene/shields.rs` draws a ball for each `Shape.shield` that was hit within the datablock's `shieldEffectLifetimeMS`. `scene/lights.rs` collects the lights of shots, items and images into `View.lights`, nearest first. 

`scene/decals.rs` keeps flat marks for `$pref::Decal::decalTimeout`. They arrive as a `Blast` whose data is a `DecalData`, from `scar` in `projectile.rs` and from `leave_tracks` in `sound/steps.rs`. Dust of feet is a `Blast` with a `Dust`: an emitter in another colour. `scene/stations.rs` draws the light of `StationFXPersonal` and `StationFXVehicle` from strips (`curtain`), and `tick_glow` in `field.rs` deletes them. `scene/flares.rs` draws the rings of the sun. Reflections are the mode `REFLECTS` of a `Draw`, with the seventh picture of the sky's list as its second texture. A building with an alarm (`Sim::alarms`) uses the other lightmap of each `interior::Piece`.

Marks over beacons belong to the interface: `gui/beacons.rs` paints them for `GameTSCtrl`.

## `crates/frame`

The border between the engine and a system. It has no idea what a player is. `draw.rs` in the engine passes it on and adds `place`, which makes a matrix.

- `Feed`: new pictures and vertex buffers, a list of `Draw`, one or more `View`s, and the `Speaker`. A picture or buffer is sent once and used by number after that. `drop_buffer` and `drop_picture` give one back, and its number is used again.
- `Draw`: which vertices, which texture, where, in which colour, how blended, and `mode` bits such as `LIT`, `FOG` or `BAKED`.
- `Game`: the trait with `event` and `frame` that `Play` implements.
- `Event`: a key with the name that scripts use, a button, a motion and so on.
- `Platform`: what else the engine asks of a system. `boot` puts it into `Vm::platform`. Each method has an answer for a system that can't, and `NoPlatform` uses only these.
- `speaker.rs`: the clips, voices and music that should be heard.

| `Platform` | Gives |
|---|---|
| `screen`, `set_mode` | Sizes of the screen, and another size for the window |
| `set_menu` | A menu of the game in the menu bar. What the player chooses arrives as the event `Choice` |
| `graphics` | Names of the graphics driver |
| `local_time` | Date and time as Windows wrote them |
| `networks` | Addresses that reach everyone near |
| `new_rsa_key` | A key for a new account |
| `work_quietly` | Less priority for a thread |

## `crates/mac`

`Mac` implements `Platform`. `keys.rs` knows the key codes of a Mac, `sent.rs` and `sound.rs` the layouts of `native/`.

- `run(title, game)` opens the window and returns when it closes. `picture(feed, width, height)` draws without a window, for the tests. `time(game, seconds, size, count)` runs a game that way and returns how long each frame took. `sim/tests/speed.rs` uses it.

Structs that cross into C are `#[repr(C)]` and have the same layout in `crates/mac/native/scene.h`. The C compiler checks the sizes there.

`Shades` holds up to 64 views from the light. They are drawn before the other views, each into its own part of one picture with the number `SHADES`.

## `sim/sound.rs`

`Sounds` keeps a voice for everything that plays, by handle, as scripts see it. `sound(profile, place)` starts one, and `Place` is flat, at a point or with an object. `keep_sound` is for sounds that last as long as a state does, such as an engine. `sound/steps.rs` adds footsteps, landings and jets.

With each frame `Ears::listen` (`sound/ears.rs`) works out how loud every voice is and from which side. The result is a `Speaker`: voices, echo and music. A voice that is missing from the next frame stops.

## `crates/mac/native`

macOS asks for no frames while a window is hidden. A timer in `scene.m` then keeps the game going, 30 times a second. The same happens during a frame that takes longer than 0.1 s, such as the first one of a mission. Pictures and buffers come only once, so `scene.m` loads them in every step, drawn or not.

| File | Does |
|---|---|
| `scene.m`, `scene.metal` | Window, events, Metal and the shaders. `passInto:` keeps samples and depths out of memory. If Metal reports that a frame was too much for that, the next ones store them. |
| `sound.m` | Mixes the voices, plays music and reports its end. The voices have a queue of their own, because the audio system can make it wait. If that falls behind, it skips to the newest list |
| `network.c` | Lists the addresses that reach everyone in the networks of this Mac |
| `keys.c` | New RSA keys, made by the Security framework of macOS |
| `thread.c` | Gives a thread the cores that save power |

`mainMenu` in `scene.m` makes the menu bar. Its switches arrive as the event `Show`. The `Meter` in `times.rs` counts for both games and knows what is on, and `Painter::diagnostics` draws it after everything else. `scene.m` reports the milliseconds of each frame as `Time`, without the waiting for the screen or the graphics chip, and `times.rs` makes a table of each second. The scripts have a display of their own, `show("frameCounter()")`, but that is a dialog: while it is open, Return and Escape don't reach the menu below.

`build.rs` compiles them into one library and names the Apple frameworks to link.
