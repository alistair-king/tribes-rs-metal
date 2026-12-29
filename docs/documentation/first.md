# The first Tribes

Starsiege: Tribes (1998) has the same kinds of files as Tribes 2, in older forms, and its rules are scripts too. So far the engine can read its files and scripts, open its menu, run a server, and join one in the local network. It also plays recordings. The [plan](../../plans/completed/2026-12-28-first-tribes.md) lists the steps and what we found out on the way.

`tribes -1 MISSION` goes through these parts:

```text
unpack ──> vfs ──> vm (older language) ──> server ──> world ──> scene ──> draw
           volume                                     objects   ground, palette, materials,
                                                                model/first, interior/first
                                                        world ──> walker ──> player ──> collision
                                                                                        ground, walls, shapes
```

## From files to objects

- **`first/unpack.rs`**: `Unpacker` gives one file of the ZIP file after the other, which is how a [browser](web.md#starsiege-tribes) takes them. `game_data(zip, cache)` takes the folder with the game out of the ZIP file, once, and returns where it is. If the ZIP file has the patch to version 1.11, the new files in it come along. What only changes a file is left out: that is the program itself, `scripts.vol`, where only the wish for the same models is new, and `Raindance.MIS`. `is_game(folder)` tells whether a folder holds the first game. Seven of the new missions (such as `OlympusMons`) have a mistake in the file with their description (`.dsc`), a semicolon too many. We report that and go on without it. We didn't check what the original does.
- **`first/volume.rs`**: `directory(file)` lists what a `.vol` or `.ted` file holds. `Vfs::mount_volume(name)` adds a volume to the game's files, as the scripts of the game do.
- **`vm`**: `Vm::language` is `First` if `Vfs::is_first()` says so. The parser then takes blocks such as `instant Turret "x" { … };`, and `exec("Item")` means `Item.cs`.
- **`first/world.rs`**: `World` holds the objects of a mission as a class and a table of texts. Things with a place in the world also have a `Base`: position, team, power, damage and energy. `callback` runs a function of the scripts for an object: by its name on the map, its data block, its class name or its class, whichever exists first. `missions(game, user)` lists all missions.

## The server

- **`first/server.rs`**: `start(game, user, mission)` runs `console.cs` as `Tribes.exe -dedicated MISSION` would, and the scripts do the rest. `start` keeps to this Mac. `host` does the same for others in the local network, with more options of the command line, and `keep_running` lets it run. `net::own_address` says where it listens: `$Host::BindAddress`, or everywhere. `advance(vm, seconds)` lets time pass in steps of 32 ms and runs what `schedule` planned. `Server` keeps the time, these calls, the clients and the scores.
- **`first/client.rs`**: `join(vm, person)` and `leave(vm, client)` tell the scripts about a player. `remote` runs a `remote…` function as a player's program would. `Client` holds the team, the body, what the player steers, and the messages and calls that wait for the player's program. For players elsewhere, see [below](#network).
- **`first/inventory.rs`**: `Gear` is what a player carries and holds. Items have functions by their own name, by their class name, or as `Item::…`.
- **`first/base.rs`**: the `GameBase::` functions: place, team, power, damage and energy. `hurt` tells the scripts about damage, and `explode` does so for everything around.
- **`first/space.rs`**: `tick(vm)` is one step of 32 ms for everything that is there: players, loose items, touches, areas, the border of the mission, energy, repairs and animations. It calls the scripts, which decide what follows. `throw` lets a player lose an item.
- **`first/posture.rs`**: `Posture` says where hand and eyes of a player are at each angle up and down, for aiming and for the view. `straighten` keeps the back upright in a pose, as the original does.
- **`first/effects.rs`**: `Effects` remembers for a moment what only shows: explosions, smoke and laser beams. The simulation adds them, `tick` drops the old ones, and `scene/effects.rs` draws them. They have random numbers of their own, so that they change nothing in the match.
- **`first/weapons.rs`**: what is mounted goes from one `Phase` to the next: ready, fire, reload, spin up and so on. `tick` moves all of them on, `trigger` presses or releases, and `aim` says where a shot starts and where it goes. Images without a projectile call `onFire`, `onActivate` and the like in the scripts instead.
- **`first/shots.rs`**: `fire` makes a projectile from its data block, and `tick` moves all that are on their way. `strike` handles a hit and `explode` an explosion. Beams (ELF gun, repair gun, target laser) stay with their weapon: `point` turns them and `release` ends them. A laser hits at once and leaves no object.
- **`first/moving.rs`**: lifts and doors. A `Route` holds the points of a path and where it is on it. `tick` moves all of them on, with what stands on them, and calls the scripts at each point. `put` moves one thing among the `Solids`.
- **`first/command.rs`**: orders. `Order` holds who gave it, the place or target, and whether it was accepted. `give` and `answer` follow the rules of the original, `steps` and `place` change between metres and places on the map, and `tick` keeps the numbers of things that can be targets and follows those that move.
- **`first/sensors.rs`**: `tick` looks for one player or vehicle after the other, and one fixed thing, and writes into `Base::seen_by` which teams see it. `is_free` tells whether nothing is between two places. `angles` and `turned` change a direction into angles and back.
- **`first/turrets.rs`**: `tick` lets each turret `guard` by itself, or lets a player `steer` it. `Barrel` is what it remembers: its angles, how far it is open and when it can fire again.
- **`first/vehicles.rs`**: `tick` flies all vehicles and takes along who sits in them. `Flight` holds speed, lean and the next shot. `mount` puts a player into a seat or lets them out, and `fits` tells whether there is room at a place. `Base::wish` is what the keys of whoever steers it want.
- **`first/bots.rs`**: the `AI::` functions. `tick` lets each `Bot` think: `look_around` chooses whom to fight, `goal` says where to go, and `act` does it. `Skill` holds what `AI::setVar` sets. A bot is also a `Client`, and it goes when its body does. `space.rs` passes on the gravity, which a bot needs to lob a mortar shell at a place that someone paints with a targeting laser.
- **`first/observer.rs`**: the camera of those who only watch. `View` says whether it flies or circles an object, and `tick` moves every camera that someone steers.
- **`first/ray.rs`**: `cast(world, from, to, except)` returns the first `Hit` on a line: the ground, a building, a shape, a player or an item. `cast_to` does the same with only some of the loose things. `view` says where an object looks from and in which direction.
- **`first/functions.rs`**: `register` adds all functions of the engine that the scripts of a server call. The rest is about objects, groups, texts, vectors and files. Functions that only matter for a screen do nothing.

## What is seen

- **`first/palette.rs`**: `Palettes::read` reads a `.ppl` file, `picture(bytes, palettes)` turns a picture with one byte for each pixel into colours, and `Kind` says how it is blended. `Palettes::haze` is what things far away turn into.
- **`first/materials.rs`**: `read` reads a list of pictures or plain colours (`.dml`). The ground, the sky, shapes and buildings all use it.
- **`first/ground.rs`**: `read(list, block)` gives heights, one `Square` for each 8 metres and the light at each corner. `Square::uv` turns and flips the picture. `lzh.rs` unpacks the data.
- **`model/first.rs`**: reads shapes (`.dts`, versions 5 to 8) into the `Model` that Tribes 2 uses. `Model::read` chooses the reader by the first four bytes. Each level of detail becomes a part of its own. Of the sequences it reads name, length, whether they repeat, and how they move nodes. `Model::pose` applies that. Sequences also show, hide and replace parts and materials. How far one walks over the ground is `Sequence::travel`.
- **`interior/first.rs`**: `index` reads which files belong to a building (`.dis`). `looks` puts form (`.dig`), light (`.dil`) and materials together to triangles and sheets of light. A mission can replace the light of single surfaces.
- **`first/scene.rs`**: `Scene::load` reads ground and sky of a mission. `follow` takes over which objects are there now, where they are and how their animations stand, and reads each new shape or building once. `unload` gives everything back. `Scene::draw(feed, eye, size)` lists what a camera sees: the ring of the sky, nine copies of the ground, buildings and shapes, and last whatever is see-through, from far to near.
- **`first/scene/figures.rs`**: players. `Figure` keeps the animation of one player: `Doing` says what the player does, `Rows` holds the list of animations of the armor, `advance` chooses and moves on, and `pose` puts body and look together. `Held` does the same for a weapon in the hand. The names of skins replace `base.` in the names of materials.
- **`first/scene/windows.rs`**: `fill_windows` draws the mission or a shape into parts of a page: the map from above, a camera, and the turning shape.
- **`first/scene/effects.rs`**: shots, tracers, trails, beams, lightning, smoke and explosions, with their light. What isn't a shape is a `Band` of four corners that only exists for one frame.
- **`first/viewer.rs`**: `Viewer` walks or flies through a mission, and `F` changes between them. It implements `Game`, as `Play` does for Tribes 2. `warnings` lists what a mission needs and doesn't get.

## How a player moves

- **`first/player.rs`**: `Player::tick(wish, armor, solids, gravity)` moves a player by one tick of 32 ms. `Move` is what the player wants, and `Armor::read` takes the values from a `PlayerData` block. `damage` says what a hard landing costs, and `touched` what the player ran into.
- **`first/collision.rs`**: `Solids::load` collects what stops a player, except items and shapes with `disableCollision`. `Solids::near` picks what is close, and `Near::touch(feet)` returns a `Contact` for each surface. Against the ground and shapes the player counts as a ball, against buildings as a box.
- **`first/walls.rs`**: `Walls::touch` cuts the box by the tree of a building and tells which surfaces the pieces inside of walls belong to. `interior::first::walls` reads the tree.
- **`first/walker.rs`**: `Walker` runs the ticks for the window and shows places between them. It runs `Player::onAdd` of the scripts, which sets how fast energy comes back.

The [notes on the original program](../original-executable.md#how-players-of-the-first-tribes-move) describe the rules.

`sight.rs` (which part of the world a camera sees) and `Mesh::triangles` serve both games.

## The screens

`Program` in **`first/program.rs`** is the player's side: `start(game, user, options)` runs `console.cs` as `Tribes.exe` would, and the scripts open the menu. It is a `Game`, so a window gives it events and asks it for pictures. Usual pages are laid out for 640 × 480 and enlarged to the window. The page of a match is laid out for the size in `$pref::HudSize`, which the menu **HUD Size** of the Mac sets, because more pixels made it smaller in the original. `Screens::sizes` has both. `setFSResolution` keeps the wish of the player, and `set_mode` carries it out once there is a window. Player and server share one script engine, as in the original when you host yourself. `advance` runs both in steps of 32 ms, and `draw_world` shows places between two of them. `watch(name)` starts a recording as the menu does, `reload` gives a graphics card that has forgotten everything its pictures again, and `save` writes the settings without quitting. A browser needs these three. Functions for drivers, disc music and old internet services do nothing.

Between the player and the server:

- **`first/local.rs`**: the player's end of the connection. `connect` of the scripts works for `LOOPBACK`, this machine, and for `IP:` and an address, in the local network (see [below](#network)) or on the internet. `net::log_packets` writes all packets of such a connection to a new file, one line each: milliseconds since 1970, `from` or `to`, the address and the bytes. `step` passes calls and messages on in both directions and opens the page that the server wants (`show_page`). `act` does what an action of a key means, and scripts reach it with `postAction`, `steer` hands the keys to the server's player or camera, and `eye` says where to look from. Leaving runs `deleteServer`, which removes everything that the server made (`world::begin_server` and `end_server`).
- **`first/keys.rs`**: `Keys` holds the key maps that the scripts make with `newActionMap`, `bindAction` and `bindCommand`. `event` finds the binding, in the map for playing or the one for the other pages. A key that isn't bound goes to the page. For the settings, `key_of` finds the key that does something, `set_key` and `free` change it, and `save` writes the maps as a script.
- **`first/sounds.rs`**: `Sounds` holds what plays now. Scripts start sounds with `playSound` and `playVoice`; `tick` lets them end, and `listen` works out how loud each one is and from which side. `first/sounds/watch.rs` compares objects with the tick before to find what makes a sound: animations, jets, weapons, lifts, vehicles, turrets and shots. `first/sounds/floor.rs` says what the feet stand on, which decides the sound of a step.

`SETTINGS` in `program.rs` has what the original program starts with. `config.cs` and `ClientPrefs.cs` replace it with what the player chose, and `Program::close` runs `onExit`, which saves both.

The pages are in **`first/screen/`**, with the state in `first/screen.rs`:

- **`screen.rs`**: `Control` is one part of a page, and `Screens` holds them all, the open page, its dialogs, and what the mouse is over or holds. `show` opens a page and calls `onClose` and `onOpen` of the scripts. `push` and `hide` are for dialogs. `find` gets the control that a script means by number, by the name of the number, or by name.
- **`file.rs`**: `read(bytes)` takes a `.gui` file apart.
- **`functions.rs`**: `Control::`, `TextList::`, `FGCombo::` and the other functions that scripts call.
- **`helpers.rs`**: the few things that the original program itself does on a page, such as adding a player.
- **`settings.rs`**: the page with the settings: the menu at the left, the buttons that wait for a new key, and going back to the old ones.
- **`input.rs`**: `event(vm, event)` passes on mouse and keys. `act` runs what a control does.
- **`lists.rs`**: lists, combo boxes and scroll bars.
- **`markup.rs`**: `lay_out(text, width, fonts, picture)` breaks texts with marks such as `<f1>` into lines.
- **`art.rs`**: `Art` reads pictures, lists of pictures and fonts, with the colours of the page's palette.
- **`paint.rs`**: `draw(vm, art, feed, scale)` draws the page and its dialogs. It returns the `Window`s, the parts that show something of the mission.
- **`shop.rs`**: the lists of what you have and what is for sale, the turning shape (`Model`), and favourites.
- **`servers.rs`**: the list of servers. `opened` runs what the last program saved, `tick` hears from the servers, `sort` orders the list by the settings, and `pressed` selects, sorts or marks a favorite. `save` writes `config/GameServerList.cs`, which is a script, so the texts of others are escaped.
- **`server_info.rs`**: the dialog about one server. `fill` puts into it what is known.
- **`map.rs`**: the state of the commander's page. `plan` says which part of the mission shows, `marks` what is on it, and `lines` what the lists beside it show. `pressed`, `released` and `drag` are the mouse, and `message` the buttons.
- **`commander.rs`**: draws the metal around the pages, the map with its marks and orders, the lists, the menu and the objectives.
- **`gauges.rs`**: the display in a match. `levels` and `weapons` say what the bars and the list of weapons show. The rest draws health, energy, weapons, compass, clock, crosshair, marks over players, chat, scores and menus of keys.

**`first/chat.rs`** holds the state behind the chat: lines, the line you write, the text in the middle, and the menus that keys open. `press` gives them a key first.

## Recordings

- **`first/recording.rs`**: `Recording::open(file)` reads a `.rec` file of the first game. `blocks()` goes through packets, moves and changes of the view, each with its time. `Link::receive(bytes)` turns a packet into a `Packet`: the events in their order, what the server says to this player (`view`), and the objects that came, changed or went.
- **`first/wire.txt`** has the layout of every message. `network/wire.rs` reads it like the table of Tribes 2, and `network/wire/first.rs` has what is special. `Known::protocol` is `wire::FIRST` for these messages.

**`first/mirror.rs`** plays them. `playDemo` starts a `Mirror`: a match whose rules run on another server, so nothing is decided here (`World::is_mirror`). `advance` takes all blocks up to the present time and then lets everything go on for one tick, as it probably will.

- **`net/data.rs`** turns the datablocks of the server back into fields as scripts write them. Nobody sends their names, so they are called by class and number, such as `ItemData 21`.
- **`mirror/objects.rs`** makes, changes and removes the objects of the world. `Told` in `moving.rs`, `turrets.rs` and `vehicles.rs` is what a message says about a lift, a turret or a vehicle.
- **`mirror/events.rs`** handles what is said once: names, teams, scores, chat, orders, sounds, and calls of the scripts.
- **`mirror/own.rs`** is about the player who recorded. The server says where they were some moves ago. `view` starts from there and repeats the moves since then with `space::guess` or `vehicles::guess`.

`local::turn_smoothly` lets the view turn between two ticks. In a match of your own, the mouse shows at once, so it isn't needed there.

Other players go on with their last move until the next message. If they are elsewhere then, they glide there in eight ticks (`Glide`), with their angles. Passengers and the camera are placed last, so that they go along.

What is missing: the page of the commander doesn't show enemies that only the server's sensors see and that are too far away to be sent as objects. You can't pause or jump.

## Network

A server of the first game waits for others when its scripts make a `FearCSDelegate`. For now it only hears programs on the same computer (`Net::address`), and in tests none at all unless they say so. Both ends only ever talk to addresses in the local network (`network::is_near`).

- **`first/net/line.rs`**: `Line` is one connection, without a socket. It numbers packets, says which ones arrived, repeats what must arrive, and notices silence. `ask`, `asked`, `welcome` and `refuse` are for joining, `leave` for the end. `receive` returns `Arrival`: news, the fate of our packets, and what to answer.
- **`first/net/letter.rs`**: `Letter` is what a player says about themselves to join. `mistake` tells whether the versions fit. `RELEASE` is the version that we say we are, `OLDEST` the one that our servers ask for. `write_welcome` and `read_welcome` settle whether both sides use the wider messages of 1.40. The answer is in `Known::is_1_40`, and `wire.txt` marks a number that depends on it with `j`.
- **`first/net/packet.rs`**: what is inside. `Body` is a packet of a server, `Request` one of a player. Both can be read and written.
- **`first/net/link.rs`**: events. `Order` puts those that arrive into the right order. `Post` keeps those that leave until they arrived, and `fill` writes as many as fit into a packet.
- **`first/net/port.rs`**: `Port` is the socket.
- **`first/net/host.rs`**: `Host` has a `Guest` for each player elsewhere. `listen` runs before each tick: it lets players in and does what they want, one move for each tick. `speak` runs after it.
- **`first/net/masters.rs`**: `Masters` asks a master server for its list. `names` reads the setting and replaces the masters that are gone. `step` looks up the address in a thread, asks, repeats, and goes on to the next master if one is silent. `hear` reads the packets. `begin` does nothing within 30 seconds of the last list. `Port::trust` allows an address outside the local network, and only `Search` uses it.
- **`first/net/search.rs`**: finding servers, without a connection. `answer` is what a server says when asked. `Search` asks (`begin`, `call`), reads the answers (`listen`) and keeps the `Server`s. It asks three times and gives up after that. Times are whole ticks, so a ping is a multiple of 32 ms.
- **`first/net/seen.rs`**: `Seen` is what one player knows of the objects, and what they see, steer and carry. `write` puts what differs into a packet, the most urgent first. `settle` hears whether it arrived; if not, that part is unknown again. A mission begins with `start`: first everything that is always in sight, then the rest.
- **`first/net/facts.rs`**: `Teller` answers what a layout of `wire.txt` asks about an object. `mirror/objects.rs` and `mirror/own.rs` read the same values. `stamp` is for what players can follow by themselves, such as a grenade in flight, so that it isn't sent all the time.
- **`first/net/news.rs`**: `News` posts events when something changed: teams, people, scores, orders, objectives, names, messages. Data blocks come once. `paths` are the ways of lifts, `heard` the sounds of scripts.
- **`first/net/data.rs`**: data blocks as messages (`record`) and back (`fields`).
- **`first/net/models.rs`**: whether players have the same models as the server. `prepare` calculates the checksums that the scripts of a server ask for, before the first player gets the data blocks, and keeps them in the field `checksum`. `mark` and `unmarked` put the wish in front of a name and take it away. `mistake` compares the checksum of a server with the player's own files. `Mirror` then leaves. Recordings aren't checked. In `wire.txt`, `@checksum` stands for a checksum that only follows a marked name.
- Shots that ended, and vehicles and mines that blew up, stay in `World::remains` for two seconds, so that players elsewhere still hear how they ended.
- **`first/net/call.rs`**: `Call` is the way to a server. A `Mirror` takes its messages from there, or from a recording. Moves are sent again until the server knows them. An item that the player uses goes with the next move, as in the original.
- `Pace` in **`first/net.rs`** decides when to send and how much. Both sides agree on it.
- **`network/wire/write.rs`** and **`write/first.rs`** write single messages, the exact opposite of `wire.rs` and `wire/first.rs`.

The [notes on the original program](../original-executable.md#the-network-of-the-first-tribes) describe the packets.

## Tests

`first/tests/net.rs` sends packets over a line that loses up to 40 % of them, doubles and delays them, and lets two programs find each other over real sockets on this computer.


`first/tests.rs` needs the ZIP file. It plays on Raindance in `first/tests/play.rs`: a flag taken home, a purchase at a station, things dropped and picked up, landings, explosions, areas, each weapon fired at another player, every lift and door of all missions, turrets that shoot at one team and not at the other, and vehicles that are bought, flown, crashed and left. It starts all missions as a server and lets two players join, spawn, die and come back. It reads every file of each kind, loads all missions, compares the light of the ground with the sun, checks that stations stand on floors and that players land at all 2,370 places where they can start, and saves pictures as `target/pictures/first-*.ppm`.

`first/tests/screen.rs` reads all screens, clicks every button of nine pages and compares where it leads with its script, and goes from the first start to the page where a match begins. It hosts a match by the menu, walks, fires, visits the lobby, leaves, checks that nothing of the server remains, and hosts again. It also waits for the next mission, and flies and circles with the camera. It compares the gauges with the server, fires every weapon and looks for its traces, and lets bots stand, run and die for pictures (`first-weapon-*.ppm`, `first-bots-*.ppm`). For sound, it looks for the file of every `SoundData` and listens to steps, jets, shots, voices and a death. It buys and sells at a station with the mouse, gives orders on the map, watches through a camera and reads the objectives (`first-shop*.ppm`, `first-map*.ppm`). For the settings, it opens all eleven pages, changes keys, starts the program again and walks with the new key.

`first/tests/training.rs` plays all eight training missions from the menu to the page with the summary and back to the menu. `Trainee` stands in for a person: it holds keys and turns the view, finds its way through buildings (`route`, `travel`), fights the bots that it sees, buys at stations, sends its men across the map and flies the three vehicles. No objective is set by the test. There are two aids: it picks weapons with the script command that the keys run, and in missions 5 to 8 it lifts the server's limit of 25 minutes, because it is slower than a person. Warnings that the original scripts cause themselves are listed in `KNOWN`.

Two files hold numbers that the original program worked out in an emulator. `walks.txt` has 56 random walks on made-up ground and in buildings of the game, and `balls.txt` has 300 balls next to triangles. To compare with other walks, name a file in `WALKS`.

```sh
cargo test -p tribes-engine --lib -- --include-ignored first::
```
