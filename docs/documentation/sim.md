# Objects and rules

`Sim` (`crates/engine/src/sim.rs`) holds every object that scripts can see, and the state of what these objects do. `Vm<Sim>` is the whole game. Most functions here are methods of `Vm<Sim>`, because they may call scripts.

## The parts of an object

An `Object` has a name, a class, a namespace, the group it is in, its members if it is a group, and its fields. Built-in fields are in `fields`, typed by the class. Fields that scripts invent are in `dynamic`, as text.

The classes, their parents, type bits, fields and defaults come from `classes.tsv`, the engine calls from `calls.tsv` and the first variables from `globals.tsv`. We read all three from the original program.

What an object does in the world is kept beside it, by ID: `shapes`, `shots`, `turrets`, `vehicles`, `bots`, `fields` and so on. `Vm::delete` clears them all.

| Method of `Sim` | Does |
|---|---|
| `find(text)` | An ID or name to an ID. The newest object with a name wins |
| `is_a(id, class)` | Also true for parents of its class |
| `text`, `number`, `floats`, `reference(id, field)` | Read a field as text, number, several numbers or object |
| `set(id, field, value)` | Write one without calling scripts |
| `transform(id)`, `position(id)` | Where it is |

## One step

`Vm::tick` runs every 32 ms:

1. Take the player's keys (`input.rs`) and let bots think (`bot.rs`). Both give the same kind of `Move`.
2. Loop over all active objects in order of their ID. `tick_object` sends each to the code for its class. A new shot moves at once, right after whoever fired it.
3. Sensors, tasks, weather and sounds.
4. `advance(32)`: run everything that `schedule` made due, up to `MOST_EVENTS` calls or `MAX_STEPS` steps. The rest waits for the next tick.

## Files

| File | Subject |
|---|---|
| `calls.rs`, `classes.rs`, `data.rs` | The tables above, and how each type of field converts text |
| `../hash.rs` | `Table`, a hash table with a quick hash, for keys that nobody from outside chooses |
| `methods.rs`, `platform.rs`, `search.rs` | Calls on objects, groups, time and files; the machine; searches in the world |
| `connection.rs` | Commands between server and client scripts, which share one program |
| `space.rs` | Where things are. `cast(from, to, mask, exempt)` finds the first hit, `inside(box, mask)` lists what is in a box |
| `shape.rs` | What all shapes share: damage, energy, repair, cloak |
| `player.rs`, `contact.rs` | Moving on foot; collisions, triggers, liquids, the mission area |
| `image.rs`, `lock.rs` | Weapons and packs: the state machine from the datablock; locking on |
| `projectile.rs`, `projectile/` | Shots, beams and guided missiles |
| `turret.rs`, `sensor.rs`, `targets.rs` | Turrets, who sees whom, the target list |
| `vehicle.rs`, `vehicle/`, `mount.rs` | Vehicles that fly, hover or roll, and who sits in them |
| `login.rs` | The account for servers on the Internet: opens it with the password, and answers the `t2csri_` commands of a server. `Account` holds the keys, `Login` what one connection has said so far |
| `account.rs`, `account.cs` | Makes an account: `Service` finds the signed address of the service and asks it in a thread of its own, and `WONLoginResult` waits for the answer. `Key` is an RSA key that macOS makes (`native/keys.c`). The script shortens the original's window. The service is known only while the login window is there, and tests have one of their own |
| `trust.rs` | Protection from servers of strangers: the question before joining one (`may_join`, `connectAnyway`), the limits (`is_flooded`), and texts that must not run as code (`is_foreign`) |
| `sums.rs` | Sums over the files of shapes, which show whether a player has the same ones as the server. `file_sum` keeps the sum of each file, and `shapes_sum` joins them for one question |
| `item.rs`, `deploy.rs`, `field.rs`, `storm.rs` | Things that lie around, room for deployables, force fields and zones, lightning |
| `bot.rs`, `bot/` | Computer players: tasks, steps, senses, aiming, walking. `fit_leap` finds where a leap between two cells has no wall in its way, once for each leap |
| `goals.rs`, `camera.rs`, `zoom.rs`, `animation.rs` | Tasks and waypoints, observer cameras, zoom, sequences |
| `blast.rs` | Notes explosions and splashes for the scene |
| `net.rs`, `serve/`, `mirror/`, `browse.rs`, `listing.rs` | Playing over a network, see below |

## Showing a game that runs elsewhere

With `Sim::mirrored` set, `tick` calls `tick_mirror` in `mirror.rs` instead. No rule of the game runs then. Objects come from messages, and players, vehicles and shots only move on until the next message.

| File | What it does |
|---|---|
| `mirror.rs` | `play_recording`, one tick, the recorded player's own moves and their corrections. `keep_on_path` in `mirror/objects.rs` compares the player's place with every other message too |
| `mirror/objects.rs` | What a message says about an object: place, damage, sequences, weapons, targets |
| `mirror/data.rs` | `Sim::fill` puts the values of a message into the fields that have the same names in scripts |
| `mirror/events.rs` | Commands, sounds, tasks, lightning and the colours of teams. A command calls `clientCmdNAME` of the client scripts |
| `projectile/mirrored.rs` | Shots fly on by our own rules, and messages say where they end. Hits on moving things are the server's to tell, unless the datablock has `doDynamicClientHits` |
| `mirror/demo.rs` | The calls of the stock Recordings screen: `playDemo`, `stopDemoPlayback` and others |

Chat, scores and the HUD need no code here. The stock client scripts make them from the commands, as they did in the original. At the start they read `$DemoValue0`, `$DemoValue1` and so on, which the recorded player's scripts stored in the file.

`Vm::watch(file)` is behind `tribes play FILE`. It lends the file to the virtual file system under `recordings/`, picks it in the stock screen and starts it there. Nothing is copied, and the screen's DELETE button can't reach a file outside the user's folder.

## Adding an engine call

Most modules end in a table. Each row has the class, or an empty text for a plain function, the name and the code:

```rust
const CALLS: &[Row] = &[
    ("Lightning", "strikeRandomPoint", |vm, a| {
        vm.strike_somewhere(this(a));
        ().into()
    }),
];
```

`a[0]` is the object, and `this(a)` gives its ID. `add_rows` in `register` adds the table, and `calls.tsv` supplies the number of arguments. A name that isn't in `calls.tsv` is refused, because the original doesn't have it either.

`Vm::coverage` lists calls that scripts made and nobody has written: name, count and whether the original had it. `Vm::compatibility` compares all functions of the original with ours. Those that do nothing or only a part are in `gaps.tsv`, with a reason.

## Playing over a network

`net.rs` holds the socket and what both sides share. `Peer` adds the time to a `Link`: when a packet is due, how long an answer takes, and when to give up. Packets go to and come from the local network, which `is_near` decides, and the one server that the player agreed to, `Net::agreed`.

**The server** keeps running the game as before. The connection of a player from outside is a `GameConnection` like that of the local player, with a `Guest` in `Sim::net`.

| File | What it does |
|---|---|
| `serve.rs` | Which objects and datablocks messages can describe, and the numbers of datablocks |
| `serve/host.rs` | Letting players in, their moves and commands, dropping them, and the script calls for all this |
| `serve/guest.rs` | What one player knows. Every tick, `choose` picks the objects the player should know about, and `send` fills a packet with the most urgent changes |
| `serve/objects.rs` | `Teller` describes an object as this player may see it |
| `serve/fields.rs` | The value of a script field in the form of a message |
| `serve/control.rs` | The exact state of what the player steers |
| `serve/news.rs` | Gravity, targets and team colours, sent when they differ from what the player was told |

A `Guest` remembers a stamp for each unit it sent. If the stamp of the unit is different now, the unit goes out again. If a packet is lost, its stamps are forgotten.

**The player's program** is a mirror, as with a recording. `mirror/online.rs` connects, reads the server's packets into the same functions, and sends the moves. A mirror's `Source` says whether a recording or a server feeds it.

`Sim::mirror` is empty while a tick reads messages, and scripts run then. So what they may ask lies outside: `Sim::playing` is the time of a recording, and `Sim::line` the address, ping and loss of the connection. What they tell the server waits as an `Outgoing` until the tick ends. `connect` throws away what waits for an earlier attempt.

`own_move` carries out a move before the server has it. When the exact state comes, `receive_control` sets it and repeats the moves that the server didn't have yet. For players that is `walk_again`, for vehicles `drive_vehicle`, for turrets `steer_turret`. `drive_vehicle` is also the first half of `tick_vehicle` on a server, which adds the triggers, crashes and damage.

`Peer` keeps to the rates that both sides agreed on. `Wishes` reads them from `$pref::Net`.

`listing.rs` reads the list of servers on the Internet and hands them to `browse.rs`. `Net::listed` lets these be asked about themselves, and nothing more. `browse.rs` finds servers. `search` calls to everyone, `tick_browse` asks each server that answered, and `queried` handles what comes in, also when others look for us. Scripts hear of changes through `updateServerBrowser` and `updateServerBrowserStatus`. `gui/browser.rs` turns the result into rows for `GuiServerBrowser`. Its columns show the field that their key says, so a player can order them.

**Making a recording.** `recorder.rs` holds the `Recorder`, which `startRecord` creates, and `Picture`, everything that a recording starts with. There are two ways to fill it:

| Game | Picture | Packets |
|---|---|---|
| On a server elsewhere | `mirror/tape.rs`, from the mirror's objects. It waits for the end of a tick in which no event is missing | As they arrive, unchanged |
| On this computer | `serve/tape.rs`, from the game itself | There are none, so a `Guest` that is only a file gets those that a player elsewhere would get in the player's place. Each of them arrives |

Whatever tells one player something goes through `hearer(id)` or `hearers()`, which include that `Guest`. A new call that sends something to players must use them too, or recordings will lack it. `stop_recording` writes the file. It also runs when the connection goes, on `quit` and when the window closes. A failure at the start or the end goes through `tell_of_failure`, and `demoRecordComplete` only follows a success.

`launchDedicatedServer` leaves the options of the server in `Sim::successor`. Once the window is gone, `main.rs` replaces the program with one that has these options.

In tests, sockets only listen on 127.0.0.1.

`tests/recorder.rs` records matches and plays the files next to what was seen. `tests/net.rs` runs a server and players in one process, each with a `Vm` of its own. `Bad` in `net.rs` makes their network worse: loss, delay, bunches, packets that come twice, and packets that others overtake. Scripts can only set the first two. `a_match_survives_every_network` goes from 1% loss and 30 ms there and back to 20% and 250 ms.
