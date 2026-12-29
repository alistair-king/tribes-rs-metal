# Network messages and recordings

`crates/engine/src/network/` turns the bits that a Tribes 2 server sent into named values. It knows nothing about scripts or pictures. `sim/mirror` makes a game from the values, and `tribes recording FILE` counts them. How we know the formats is in [network-evidence.md](../network-evidence.md).

```text
file.rec ── recording ──> start ───> Connection, with everything known at the start
                 └──────> blocks ──> Connection::receive ──> Packet { view, events, objects }
                                            │
                              wire.rs reads what wire.txt describes, using bits.rs
```

## `recording.rs`

- `Recording::open(file)` and `Recording::parse(bytes)` read a `.rec` file. `Recording::opening(file)` reads only the start, which has the mission. `Recording::head(bytes)` only looks up version and length. It has `protocol`, `length_ms` and `cut`, which says that the file ends too early. What is there can still be used.
- `start(wheels)` gives a `Connection` and a `Record` with the state at the start.
- `blocks()` iterates over `(time in ms, Block)`. A `Block` is a `Packet`, `Sent`, a `Move` or a `View`. Always use this time and don't count moves: in protocol 48 they stop while the connection stalls.
- `Tape` is a recording in the making. `Tape::new(start)` takes the `Record` that `start` would give, `add` appends a `Block`, and `file` returns the bytes of the whole file.
- `wheels(files)` looks up how many wheels a model has. A message about a wheeled vehicle can't be read without it.

## `packet.rs`

`Connection::receive(bytes)` reads one packet. It gives `None` if the packet is empty, repeated or older than the last one.

- `view`: what the recorded player's own view needs, such as damage flash and corrections of the place.
- `events`: in the order in which they must be carried out. One that arrives too early waits.
- `objects`: the number of each object with `Change::New`, `Update` or `Delete`.

`Head` is the start of every packet, with the numbers that say what arrived. `Body` is the rest. Both can be read and written, from a server (`packet` in the table) and from a player (`client`).

After an error, later packets may fail too, because objects are missing.

## `wire.txt` and `wire.rs`

The table has one layout for each class, and the lists that give classes their numbers. The start of the file explains the notation. `wire::read` follows a layout and returns a `Record`, a list of names and values. Ask it with `int`, `flag`, `float`, `text` and `place`. A few things depend on more than the bits. They are steps with an `@` and live in `Reading::code`.

`wire::write`, in `wire/write.rs`, goes the other way with the same table. A `Record` names its values but not the flags in front of groups. The writer looks at the next field: if a group can start with it, the group is written. So the fields must be in the table's order, and those with a `?` may be left out.

`Known` is what earlier messages said: datablocks, the class of each object, and the place from which others are measured.

`wire::build`, in `wire/build.rs`, makes such a record. It walks through a layout and asks for one value after the other. The answer comes from a function of the caller, so this module still knows nothing about the game. The result is a list of units. A unit is what a server can leave out of an update if nothing in it changed.

The first Tribes has a table of its own, `first/wire.txt`. The number `wire::FIRST` as the protocol selects it. See [first.md](first.md#recordings).

## `greeting.rs` and `link.rs`

`greeting.rs` has the messages before and after a game: asking for a place, the answer, the refusal and the goodbye.

`Link` is one side of a connection. `post` takes an event, and `send` puts as many into a packet as fit. If the other side doesn't confirm a packet, its events are sent again. `receive` says which of our packets arrived and which got lost, so the caller can repeat what it told about objects. A packet that comes after a later one isn't read and counts as lost. Up to 30 packets may be on their way. `tag` gives a text its number the first time it is used.

## `query.rs`

The four messages that find servers. `Letter::read` returns nothing for other packets, so `listen` tries it first. A server's answer never gets longer than 1500 bytes. The text with the scores is cut off if necessary.

## `bits.rs`

`Reader` reads numbers, directions, places and compressed text, and `Writer` writes them. `letters.txt` says how common each letter is, from which the code for compressed text follows.

## `network.rs`

`Move` is what a player does in one tick, in the steps in which it is sent. `Sample` is the same as fractions and angles. The evidence is in [move-evidence.md](../move-evidence.md).

## Tests

`message_tests.rs` uses made-up packets, and random bits on which the original program stopped at known places. To check real recordings too, name their folder:

```sh
TRIBES_RECORDINGS=~/Downloads cargo test --release recor -- --include-ignored
```

One of these tests writes every packet of the recordings again and compares. Others do that with the first picture and with all blocks. There the bytes are the same, except for objects, which can say the same in more than one way. This also plays the first minute of each and compares the player's places with the server's. `TRIBES_RECORDING_SECONDS=300` plays five minutes.
