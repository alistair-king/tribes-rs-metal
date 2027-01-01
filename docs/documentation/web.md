# In a browser

`crates/web` runs the engine in a browser, with Tribes 2 or [Starsiege: Tribes](#starsiege-tribes). It can be played alone or with bots, but not with others. The [plan](../../plans/pending/2026-12-27-web-port.md) says what comes next.

## How it works

The engine runs in a web worker. Scripts expect to read a file at once, and only a worker can do that. `worker.rs` and `player.rs` are what JavaScript calls: `add_file` puts a file of the game in place, and `Player` is the game. A file is any object with `read(bytes, offset)` that answers immediately.

`build.rs` gives the program 8 MB of stack, as much as on a Mac, because scripts call scripts.

What a browser doesn't have:

| Missing | What happens |
|---|---|
| Threads | The engine unpacks pictures itself, one at a time and ahead. Account and server list give no answer |
| UDP and TCP | Sockets fail to open. A game with yourself and bots needs none |
| The same rounding | Sine, tangent and others differ from the Mac's in the last digit |

## Playing

Build the page as below, serve it and open `http://localhost:8000`:

```sh
python3 -m http.server 8000 --bind 127.0.0.1 -d target/web
```

Choose the game at the top and its installer once, then click **Play**. The address takes some additions:

| Address | What it does |
|---|---|
| `index.html?options=-mission Katabatic CTF -bot 4` | The same options as on a Mac, here a match against bots |
| `index.html?game=first` | Starsiege: Tribes. Without it the page shows the game of the last visit |
| `index.html?speed` | Switches on **Show the speed** |
| `index.html?full` | Switches on **Draw every pixel** |
| `index.html?fullscreen` | Switches on **Full screen** |

The last three are also on the start page, below **Play**, and the browser remembers what is chosen there:

| Option | What it does |
|---|---|
| **Full screen** | Fills the screen from the click on **Play** or **Watch** on. Hold Escape to leave it |
| **Draw every pixel** | Sharper on a large screen, but slower. Otherwise the page draws at most 3072×1800 pixels, and the browser stretches them |
| **Show the speed** | Shows once a second how fast frames come |

`index.html` draws the start page like a window of Tribes 2, only with CSS, and `first.css` turns it into a menu of [Starsiege: Tribes](#starsiege-tribes). It brings none of the game's pictures and fonts, because we may not pass them on. Once the game is unpacked, `welcome` reads two of them from the player's copy: the background that `console_start.cs` is about to choose, and the title in the font of the game's windows. The page gets plain pixels, because the background files have a wrong gamma, which the game ignores and a browser would not. If that fails, the page stays plain.

Only a page may lock the mouse and open an audio device, so the work is split:

| File | What it does |
|---|---|
| `worker.js` | Runs the engine for each frame, passes on what the player did since the last one, and saves what the game wrote |
| `input.js` | Keys, mouse and wheel. `keys.rs` turns the browser's names of keys into those of scripts |
| `sound.js` | Plays the list of voices with Web Audio, and the music |

- A browser frees the mouse on Escape and keeps the key to itself. The page then tells the game about it, so that the menu opens.
- Escape also leads out of the full screen, but the game needs it for its menu. `choices.js` asks the browser to leave the key to the page: [Firefox](https://groups.google.com/a/mozilla.org/g/dev-platform/c/UKCVUBRrWQk) and Safari have `keyboardLock` for that, [Chrome](https://developer.chrome.com/blog/better-full-screen-mode) has `navigator.keyboard.lock`. In a browser without either, the menu opens and the full screen ends. The click that leads back into the game brings it back.
- To lock the mouse, a browser wants a click shortly before. If it refuses, the page asks for one. That click doesn't reach the game. So whoever leaves the menu with Escape has to click once. With the option **Full screen**, Firefox needs no click, but it does in the full screen of the browser itself.
- Shortcuts with Command stay with the browser. All other keys go to the game. The page asks before it closes, because Ctrl+W is one of them in some browsers.
- While the page is hidden the game stands still, and so does the sound. It doesn't catch up later.
- The scripts save all settings only when the game quits. The page does the same when it hides or closes, except while a recording plays. In Chrome a tenth of a second between the question whether to leave and the answer was enough. If the browser closes without asking, the last changes can be lost. A recording that is being made is lost.
- Rooms sound a little different from the Mac, which brings its own echoes. The page makes them from noise.

Not there yet: other players, new accounts, and choosing a resolution or the full screen in the game's own settings (use the start page for that).

## Recordings, maps, mods and settings

Drop them on the start page, or choose them there. The page looks at what is inside:

| What | Where it goes |
|---|---|
| `.rec`, also in a folder or a `.zip` | `user/base/recordings/`. If the name is taken, the new one gets a number |
| `.vl2` alone, at the top of a `.zip`, or in a folder `base` | `user/base/`, as a map pack. One with the same name is replaced |
| A folder with `scripts`, `missions` and the like or with archives in it, also in a `.zip` | `user/NAME/`, as a mod. An older version goes, but its settings and recordings stay |
| `NAME/prefs/*.cs` and nothing of the above | `user/NAME/prefs/`, as settings |

A folder that only holds map packs therefore looks like a mod. Choose the `.vl2` files themselves instead.

**Save my settings** gives a `.zip` with the `prefs` folders. Unpacked into `user/` it also works on a Mac, and the page takes a `.zip` made from those folders. It can contain passwords that you typed into the game, such as the one of a server that you host. Settings are scripts, so only take those of people whose mods you would run.

**Watch** plays a recording without a mod, as `tribes play` does. It is grey if the map isn't there. Recordings made here are only in the browser, so **Save** those that you want to keep.

| File | What it does |
|---|---|
| `parcel.rs` | `Parcel` holds what the player chose. `sort` says where each file goes, and `copy` hands it over in pieces |
| `shelf.rs` | `list` finds everything that is there, `settings` packs the settings |
| `things.rs` | What `worker.js` calls of both |
| `store.js` | `add`, `removeThing` and `fileAt` change the storage |
| `shelf.js` | The list on the page, and what is chosen or dropped |

The first two run without a browser, so `cargo test -p tribes-web` tests them.

## Starsiege: Tribes

`games.js` holds what the page says for each game, and where its file can be downloaded. Turning to the other one starts a new worker with the name `first` or `second`, and everything else follows from that name: `is_first` in Rust, and the folder in the storage. Tribes 2 was here first and stays at the top, and the other game has all its files in `first/`. Dropping a `.zip` as the installer or a `.exe` chooses the game, too.

`Player` runs either the `Play` of Tribes 2 or the `Program` of the first game. `index.js` writes the name of the game to `data-game` of the page, and everything in `first.css` depends on that. Once the game is unpacked, the page shows the picture behind its main menu, and moves below the name in it.

**HUD size** on the page is what the menu **HUD Size** is on a Mac.

What the page takes for this game, sorted by `first.rs`:

| What | Where it goes |
|---|---|
| `.rec` | `user/recordings/` |
| `.mis`, `.dsc`, `.ted` and `.vol` | `user/base/missions/`, as maps. A map without its `.dsc` isn't in the menu of the game |
| A folder or `.zip` with `.cs` files, or such a file alone | `user/config/`, where the game looks for scripts of players |
| `ClientPrefs.cs` and others that the game writes | `user/base/config/`, as settings |

**Save my settings** packs both `config` folders, because a script can hold keys. Unpacked into `user/first/` it also works on a Mac. We have only tried a small script for skiing, no large pack of the time. Mods for this game can't be brought yet.

`node crates/web/tests/first.mjs original/tribes_fullgame.zip cache/Tribes-1.11-117987817` does for this game what `import.mjs` does for Tribes 2. All 361 files are the same as on the Mac. It types a name into the menu, starts Raindance, walks, turns, flies, listens, and looks for a setting after a new start. Then it brings a script for skiing, a recording and a map, uses them, and takes the settings out and in again. On 30 December 2026 this ran at 120 frames a second at 960×600, with 1.6 ms of work in the worker for each (Firefox 157 without a window). We haven't run it in Chrome, Safari or Zen.

## Pictures

`crates/gpu` draws the same `Feed` as `crates/mac`, but with WebGPU, through the library `wgpu`. `scene.wgsl` follows `scene.metal` line by line. Two things work differently:

- WebGPU makes no smaller copies of a picture for things far away. `mips.wgsl` draws them.
- Making those copies takes a pass for each, and `wgpu` says that the graphics card is lost once thousands of them wait together. So `pictures.rs` hands over 64 pictures at a time.
- Each draw gets its view and its own values as constants, from two buffers in which every item starts at a multiple of 256 bytes.

On a Mac `wgpu` uses Metal, so the engine's tests draw each of their more than 230 pictures of both games with both renderers. No colour differs by more than 4 of 255, and that only in nine pixels of one picture, where see-through things overlap. The tests allow 4. The game for the Mac doesn't contain `wgpu`; only the tests use it.

In a browser, `screen.rs` draws on a canvas that the page has handed to the worker. If the graphics card forgets everything, for example after a driver has crashed, it starts again on the same canvas and the scene sends all pictures once more. `sight.rs` is the view from a fixed place. The canvas has one pixel for each of the screen's, also on screens with twice as many, but at most 3072×1800 in all. Beyond that the browser stretches it. **Draw every pixel** lifts this limit.

## The files of the game

A player chooses the installer once. `store.js` keeps everything in the browser's private storage (OPFS), and nothing leaves the computer.

1. `Import` in `worker.rs` unpacks one file at a time with `install::Unpacker`, the same code as on a Mac. The page writes each to `game/`.
2. The file `complete` comes last. Without it the game doesn't count as there. If anything goes wrong, all of `game/` is removed.
3. `mount` gives the engine all files of `game/` and `user/`. Reading one takes a part of it with `FileReaderSync`.
4. `keep` writes what the game changed to `user/`. The browser puts a new file in place of the old one only when it is complete. What fails stays in the memory of the worker and is tried again when the page hides, the game ends or there may be more room.
5. `add` first puts everything that the player brings into `new/`, then the list `new/ready` of what goes where. Only then `settle` removes the older version of a mod and moves the files. If the page closes in the middle, the next `mount` goes on with the list. Without a complete list, `new/` is removed. So a mod needs room for both versions for a moment.
6. Removing the game leaves `user/`. The page then says how much that is, and can remove it too.

The browser may delete all this if it needs room. `index.js` asks it not to, but it can refuse. Then the player has to choose the installer again, and settings are lost.

## Build and test

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.131 --locked --root target/tools
crates/web/build.sh
cargo build --release -p tribes-web --examples
node crates/web/tests/probe.mjs cache/GameData-564721416 Katabatic 0
node crates/web/tests/sight.mjs cache/GameData-564721416
node crates/web/tests/import.mjs original/tribes2gsi.exe cache/GameData-564721416 [RECORDING]
node crates/web/tests/speed.mjs original/tribes2gsi.exe cache/GameData-564721416 1920x1200 2400 Sanctuary 16
```

`tools/publish-web.sh` builds the page from what is committed, leaves out what only tests need, and puts it on the branch `gh-pages`, which GitHub Pages serves. The branch keeps no earlier pages. Pages lets browsers keep files for ten minutes, and there is no setting for it.

`build.sh` puts the page into `target/web`, and all but the HTML files into a folder there that is named after their contents. When a page is loaded again, browsers ask only for the page itself and may take the rest from their memory, so a new build needs new addresses. `probe.mjs` serves it to Firefox without a window, and gives it the files of the game from this computer. Both play the match of `probe.rs` with the same keys, and the test compares what every player does in each of 1,200 ticks. Set `FIREFOX` if it isn't in `/Applications`. The last number is how many bots play.

Without bots, no number may differ by more than 0.001. With bots, small differences grow, because bots answer each other. The test then only says when the two went apart.

`sight.mjs` looks at Katabatic, Archipelago and DustToDust in Firefox and with Metal, at 960×600, at 1920×1200, and again at 960×600 after the graphics card has forgotten everything. It leaves the pictures in `target/pictures-web`. In Katabatic and Archipelago no colour differs by more than 2 of 255. In DustToDust 2 to 4 single pixels near the horizon differ by up to 22, where rounding decides which of two small things is in front. The test allows one in 100,000.

Solid things have to be written with full alpha. Zen showed the page through the canvas wherever the first layer of the ground had no weight, although wgpu asks for an opaque canvas. Firefox does the same. Pictures that a test reads from the page don't show this, so the tests of the engine check the alpha.

`import.mjs` uses the page like a player, gives it half an installer and a whole one, starts Firefox again and compares all 134 files with those on this computer. Then it plays Katabatic on the real page: it walks, turns, jumps, listens, opens the menu with Escape, keeps a setting, leaves, and looks for the setting after a new start, once after quitting and once after closing the page. Then it brings a mod, a map pack and a recording, uses them, takes the settings out and in again, and removes everything. The recording has to be one whose map comes with the game; without one that part is left out. The mouse is only locked in pretence, and so is the full screen, because browsers refuse both to a window that nobody sees. It also checks what the page says without WebGPU. Unpacking took 4 seconds alone and 11 next to other work, with 278 MB of memory. Loading Katabatic from the storage took 0.8 seconds.

Without a window, Firefox needs two settings for WebGPU, which `browser.mjs` makes in a profile of its own. A Firefox with a window has not been tested.

`node crates/web/tests/storage.mjs` needs no game. It makes writing fail as in a full storage, and moving fail between two files, and looks at what is left. It passed in Firefox and in Chrome for Testing, but not yet in Safari.

With `HAND=PORT` a person opens the page in any browser instead, at `http://127.0.0.1:PORT/probe.html?hand`. It goes from one job to the next by itself, also to those of the next test with the same port, and asks for a click before it plays with sound. In the end `import.mjs` removes the game from that browser. The two refusals without WebGPU are left out.

Safari 26.6.2 passed all of this on 28 December 2026, on macOS 26.6.2:

- The match in Katabatic differs from the Mac's by at most 0.0001, first at tick 93, as in Firefox. A tick takes 0.42 ms.
- Up to 0.034% of all colours differ by more than 3 of 255, along edges. Safari rounds positions differently.
- Unpacking takes 3 seconds and 278 MB. Loading Katabatic from the storage takes 1 second.
- It draws about 60 frames a second, where Firefox draws 120. The worker is busy for 3 to 4 ms with each, so the engine is not what limits it. Safari holds pages at about 60 unless **Prefer Page Rendering Updates near 60fps** is [switched off among its feature flags](https://www.macrumors.com/how-to/enable-smoother-120hz-browsing-in-safari/). We have not tried that.

Chrome for Testing 159.0.8154.112 passed it too, on the same day and Mac. Its pictures and the match are as close to the Mac's as Firefox's, a tick takes 0.64 ms, and it draws 120 frames a second at 1920×1200, with 3 to 4 ms of work in the worker. Unpacking takes 3 seconds, loading Katabatic from the storage 1 second.

Use another port for each browser, or close the page of the last one. Two pages with the same port take jobs from each other.

Results on 27 December 2026 with Firefox 152 on the same Mac:

| Match | Largest difference | A tick here | A tick in Firefox | Loading in Firefox | Memory |
|---|---|---|---|---|---|
| Katabatic | 0.0001 | 0.31 ms | 0.55 ms | 2.2–3.1 s | 100 MB |
| Sanctuary | 0.0001 | 0.16 ms | 0.30 ms | 3.2 s | 99 MB |
| Katabatic, 4 bots | above 0.001 from tick 140 | 0.95 ms | 1.58 ms | 4.0 s | 104 MB |

A tick may take 32 ms. The files came from a server on the same computer, so loading says little about a real visit. One of 14 runs got no answer from Firefox. We don't know why, and it didn't happen again.

Looking at Katabatic from the storage with Firefox 157, at 1920×1200 and with 600 frames:

| | Half of them | 95 of 100 | Longest |
|---|---|---|---|
| The worker is busy | 3 ms | 4 ms | 16 ms |
| From one frame to the next | 8.3 ms | 9.1 ms | 17.2 ms |

It loaded in 0.8 s and needed 244 MB, without what the graphics card holds. The canvas of this test is on no page, so the table doesn't say how fast frames reach the screen. Nothing moves in this view except the sky. The times in `sight.mjs` are worse, because there each file comes from a server.

Without a pause between them, 200 frames took Firefox 8.2 ms each at 960×600, 8.6 at 1920×1200 and 9.3 at 3456×2000. In a window of its own, the worker drew 120 a second up to 3456×2160. At 4112×2410, the whole screen of a MacBook Pro with small text, a frame takes 12 ms in both Firefox and Zen. That was too long for 120 a second, which is why the page draws at most 3072×1800 pixels. Later the graphics became faster, see below, but that size is still at the edge. The number in the corner hides this: it counts frames that are drawn, and they wait in line. On that screen a new size took up to 460 ms to arrive with all pixels, and 14 to 26 ms with the limit (Firefox 157).

Neither proves that all of them arrived on the screen. Zen 1.27.1b, a browser made from Firefox, also drew about 120 a second for 45 seconds at 2400×1508, and in short samples most looks found a new frame. The page shows its own numbers in the corner.

The snow in Katabatic is slow by itself: the mission lets it fall at 0.25 to 1.5 metres a second. It says little about how fast the page is.

A match in Katabatic with 8 bots, at 2632×1556 in Firefox without a window, was drawn 117 to 120 times a second for 35 seconds, with 3 to 4 ms of work in the worker. The first frame takes about 0.25 s, because everything in view loads for it.

`speed.mjs` times a recording, or a mission with bots, in Firefox and then with Metal and wgpu on the Mac. Each frame is 1/120 s of the game after the one before, however long it takes, so all three go through the same moments. These are the milliseconds for the first 20 seconds of the longest recording, without the first 60 frames (Firefox 157 without a window, M1 Pro, 28 December 2026, one run each):

| At 1920×1200 | Firefox | Metal | wgpu on the Mac |
| --- | --- | --- | --- |
| Processor, half of the frames | 2.8 | 1.7 | 1.9 |
| Processor, 99 of 100 | 10.0 | 5.3 | 5.4 |
| Processor, longest | 37 | 13 | 28 |
| Longer than 16.7 | 1 of 2,340 | 0 | 2 |

At 4112×2410 the processor needs as long as before. The canvas is on no page here, so this doesn't show how fast frames reach a screen. For the graphics chip, `speed.mjs` shows with Metal what the chip reports, and with wgpu how long the program waits, so don't compare the two. When a program waits for both, a frame of 4112×2410 from the start of a match without bots takes this long (half of 400 frames, in milliseconds):

| | Metal | wgpu before | wgpu now |
| --- | --- | --- | --- |
| Sanctuary | 2.9 | 4.3 | 3.2 |
| Katabatic | 3.0 | 4.5 | 3.35 |

Before, `scene.wgsl` looked up the settings of its draw in a list, for each pixel. Now each draw gets them as constants (`var<uniform>`), as with Metal. Without a pause between them, frames of Katabatic at that size went from 10.8 to 8.2 ms in Firefox and from 9.9 to 8.3 in Chrome 159. At 1920×1200 the processor is the limit, so nothing changed there. The checks that wgpu puts into shaders cost 0.25 ms or less, and memory for samples that never leaves the chip changed nothing.

Before pictures were unpacked ahead, 5 frames in the first 16 seconds of that recording took 16 or longer, and the longest 54. That was counted with extra timers in the engine.
