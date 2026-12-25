# Network messages and recordings

`src/network/` turns the bits that a Tribes 2 server sent into named values. It knows nothing about scripts or pictures. `sim/mirror` makes a game from the values, and `tribes recording FILE` counts them. How we know the formats is in [network-evidence.md](../network-evidence.md).

```text
file.rec ── recording ──> start ───> Connection, with everything known at the start
                 └──────> blocks ──> Connection::receive ──> Packet { view, events, objects }
                                            │
                              wire.rs reads what wire.txt describes, using bits.rs
```

## `recording.rs`

- `Recording::open(file)` and `Recording::parse(bytes)` read a `.rec` file. `Recording::head(bytes)` only looks up version and length. It has `protocol`, `length_ms` and `cut`, which says that the file ends too early. What is there can still be used.
- `start(wheels)` gives a `Connection` and a `Record` with the state at the start.
- `blocks()` iterates over `(time in ms, Block)`. A `Block` is a `Packet`, `Sent`, a `Move` or a `View`. Always use this time and don't count moves: in protocol 48 they stop while the connection stalls.
- `wheels(files)` looks up how many wheels a model has. A message about a wheeled vehicle can't be read without it.

## `packet.rs`

`Connection::receive(bytes)` reads one packet. It gives `None` if the packet is empty, repeated or older than the last one.

- `view`: what the recorded player's own view needs, such as damage flash and corrections of the place.
- `events`: in the order in which they must be carried out. One that arrives too early waits.
- `objects`: the number of each object with `Change::New`, `Update` or `Delete`.

After an error, later packets may fail too, because objects are missing.

## `wire.txt` and `wire.rs`

The table has one layout for each class, and the lists that give classes their numbers. The start of the file explains the notation. `wire::read` follows a layout and returns a `Record`, a list of names and values. Ask it with `int`, `flag`, `float`, `text` and `place`. A few things depend on more than the bits. They are steps with an `@` and live in `Reading::code`.

`Known` is what earlier messages said: datablocks, the class of each object, and the place from which others are measured.

## `bits.rs`

`Reader` reads numbers, directions, places and compressed text. `letters.txt` says how common each letter is, from which the code for compressed text follows.

## `network.rs`, `game.rs`, `view.rs`, `effects.rs`

The older code for moves, their acknowledgement and corrections. It is kept, with its tests, because it can also write. It overlaps with the table and will be merged when we write packets. The evidence is in [move-evidence.md](../move-evidence.md).

## Tests

`message_tests.rs` uses made-up packets, and random bits on which the original program stopped at known places. To check real recordings too, name their folder:

```sh
TRIBES_RECORDINGS=~/Downloads cargo test --release recor -- --include-ignored
```

This also plays the first minute of each and compares the player's places with the server's. `TRIBES_RECORDING_SECONDS=300` plays five minutes.
