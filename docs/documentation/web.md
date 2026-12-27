# In a browser

`crates/web` runs the engine in a browser. There is no picture or sound yet, so it can't be played. The [plan](../../plans/pending/2026-12-27-web-port.md) says what comes next.

## How it works

The engine runs in a web worker. Scripts expect to read a file at once, and only a worker can do that. `worker.rs` is what JavaScript calls: `add_file` puts a file of the game in place, and `Match` plays. A file is any object with `read(bytes, offset)` that answers immediately.

`build.rs` gives the program 8 MB of stack, as much as on a Mac, because scripts call scripts.

What a browser doesn't have:

| Missing | What happens |
|---|---|
| Threads | The engine unpacks pictures when it needs them. Account and server list give no answer |
| UDP and TCP | Sockets fail to open. A game with yourself and bots needs none |
| The same rounding | Sine, tangent and others differ from the Mac's in the last digit |

## The files of the game

A player chooses the installer once. `store.js` keeps everything in the browser's private storage (OPFS), and nothing leaves the computer.

1. `Import` in `worker.rs` unpacks one file at a time with `install::Unpacker`, the same code as on a Mac. The page writes each to `game/`.
2. The file `complete` comes last. Without it the game doesn't count as there. If anything goes wrong, all of `game/` is removed.
3. `mount` gives the engine all files of `game/` and `user/`. Reading one takes a part of it with `FileReaderSync`.
4. `keep` writes what the game changed to `user/`.

The browser may delete all this if it needs room. `index.js` asks it not to, but it can refuse. Then the player has to choose the installer again, and settings are lost.

`index.html` is the page for players. To look at it, build it as below and open `http://localhost:8000` after this:

```sh
python3 -m http.server 8000 --bind 127.0.0.1 -d target/web
```

## Build and test

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.131 --locked --root target/tools
crates/web/build.sh
cargo build --release -p tribes-web --example probe
node crates/web/tests/probe.mjs cache/GameData-564721416 Katabatic 0
node crates/web/tests/import.mjs original/tribes2gsi.exe cache/GameData-564721416
```

`build.sh` puts the page into `target/web`. `probe.mjs` serves it to Firefox without a window, and gives it the files of the game from this computer. Both play the match of `probe.rs` with the same keys, and the test compares what every player does in each of 1,200 ticks. Set `FIREFOX` if it isn't in `/Applications`. The last number is how many bots play.

Without bots, no number may differ by more than 0.001. With bots, small differences grow, because bots answer each other. The test then only says when the two went apart.

`import.mjs` uses the page like a player, gives it half an installer and a whole one, starts Firefox again and compares all 134 files with those on this computer. Then it plays from them and looks for the settings. Unpacking took 4 seconds alone and 11 next to other work, with 278 MB of memory. Loading Katabatic from the storage took 0.8 seconds.

Only Firefox has been tested. Safari and Chromium should have everything this needs, but nobody has tried.

Results on 27 December 2026 with Firefox 152 on the same Mac:

| Match | Largest difference | A tick here | A tick in Firefox | Loading in Firefox | Memory |
|---|---|---|---|---|---|
| Katabatic | 0.0001 | 0.31 ms | 0.55 ms | 2.2–3.1 s | 100 MB |
| Sanctuary | 0.0001 | 0.16 ms | 0.30 ms | 3.2 s | 99 MB |
| Katabatic, 4 bots | above 0.001 from tick 140 | 0.95 ms | 1.58 ms | 4.0 s | 104 MB |

A tick may take 32 ms. The files came from a server on the same computer, so loading says little about a real visit. One of 14 runs got no answer from Firefox. We don't know why, and it didn't happen again.
