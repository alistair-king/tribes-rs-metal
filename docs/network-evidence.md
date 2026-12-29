# Network messages of the original

How we know the layouts in [`src/network/wire.txt`](../src/network/wire.txt), how well they are checked, and what is still a guess. The format of moves and corrections has [its own page](move-evidence.md).

## Sources

- **The program.** We read the disassembly of the reader of every datablock and object class. It is the program from the base installer, SHA-256 `7ad1d40a…e7f8f9`. It speaks protocol 51.
- **19 recordings** (`.rec`) of real matches, 12 in protocol 51 and 7 in 48. They hold what one player's game received. They contain names and chat of real people, so they are not in this repository.
- **Torque3D** for the table of letter counts behind compressed text. The table in the program is the same.

We have no program that speaks protocol 48. Its differences were found by comparing recordings only.

## Checks

**Every packet ends where it should.** A packet has at most 7 spare bits at its end. If one field is a bit too long or short, the rest of the packet is nonsense. A mistake also spoils later packets, because they depend on what earlier ones created.

| Protocol | Recordings | Packets | Not read to the end |
|---|---|---|---|
| 51 | 12 | 228,453 | 0 |
| 48 | 7 | 157,751 | 0 |

33 of the packets were empty or repeated and are counted as read, though we skip them as the original does.

**The original stops at the same bit.** We ran the program's own readers in a CPU emulator (Unicorn 2.1.4) on the same bits as ours. Calls that don't receive the bit stream were replaced by stand-ins.

| Input | Classes | Messages | Same end |
|---|---|---|---|
| Messages from the protocol 51 recordings, up to 1,200 of each class | 86 | 26,201 | 26,200 |
| Random bits | 91 | 6,731 | 6,681 |

The one real message without a result, a `Player`, made a stand-in fail. In the random runs, 21 failed the same way. The other 29 are `WheeledVehicle`, and here we were wrong. The original skips the brakes and wheels only if the connection controls the vehicle itself (`0x615980`, `0x615a70`), and no flag in the message says so. A driver's connection controls the player, who passes the steering on, so the wheels still come. We took the flag `controlled` for it, which is set for a driver too. A recording whose player drives a mobile base showed this: from there on, 23,048 of its 26,260 packets couldn't be read. Now all can.

`tests/traces/readers.txt` keeps some of the random runs as a test. The tools for the emulator were one-off and are not in the repository.

**What these checks can't show.** They prove how many bits each field has. They don't prove its meaning or scale. Names come from the fields that scripts can see, or from what the program does with the value.

**Writing.** We read every server packet of the 19 recordings and write it again with the same table. All of them read back as the same values, apart from places and directions that end up one step to the side. At least 98% of the packets in each recording also have exactly the original's length. Three rules came out of this comparison:

- Numbers are cut off, not rounded.
- A packet that names no place of its own sends all places exactly.
- The first event of a packet always has its full number, even if it follows the last one.

## The file

| Part | Content |
|---|---|
| Header | `\x11Tribes2 Recording`, then three 32-bit numbers: protocol and version 4, length in ms, size of the first picture |
| First picture | Shared texts, datablocks, the 512 targets, waiting events, all objects and the values scripts keep for the HUD |
| Blocks, one DEFLATE stream | 16 bits for kind and size, then the content. Kind 0 is a packet from the server, 1 says that the game sent one, 2 is a move, 3 the view |

Protocol 48 puts the time in front of each block. **Its moves can't serve as a clock.** While the connection stalls, the game makes none. In one recording that adds up to 111 seconds. The times end within 15 ms of the length in the header. Protocol 51 has no times, so we count moves. They end up to 2.5 s before the header's length, and we can't tell where the missing time was.

Blocks of kind 2 and 3 hold a few bytes that the original never fills: a number and a count behind the move, and what is left of its last word. They are whatever was in memory.

**The connection in the first picture.** The 38 numbers called `link` have the order of Torque's `ConnectionProtocol`: the last packet from the server when each of our last 32 was sent, the last packet received, the last of ours that was answered, the last one sent, which ones arrived, the number of the connection, and up to where the server knows what arrived. In all 19 recordings, `notices` is the difference between the last one sent and the last one answered. `trip` is the time there and back in milliseconds, 27 to 361, and the part that gets lost. The comparison with Torque is from memory, the numbers are from the files.

`missionCRC` was called `time` here before. It stays the same in two recordings of the same mission. `cameraSpeed` was called `cameraFov`. It is 10 in all 19, which is no angle that players use, and the first view block has the real one.

## Differences of protocol 48

- Four more datablock classes, at 8, 28, 29 and 56, and one more object class, at 51. None occurs in the recordings, so their names are unknown. `GravityEvent` doesn't exist.
- Numbers of shared texts have 16 bits instead of 10. Skins are always such a number.
- `LinearProjectile` sends directions with 10 and 11 bits instead of 14 and 15.
- `NetStringEvent` has no flag before its text, and `PlayerData` no `noFrictionOnSki`.
- The first picture stores its texts and targets differently and says nothing about the state of the controlled object.

## Two pairs we had swapped

A later message of `GrenadeProjectile` and `EnergyProjectile` can hold a place with a speed, and a place with a direction. Both pairs have the same size, so the checks above can't tell them apart. In recordings the second one always has length 1, and the program hands it to the function that makes the explosion (`0x634590`). So the second pair is the explosion.

## Not confirmed

- **Never seen in a recording:** `Trigger`, `Shockwave`, `Splash`, `FireballAtmosphere`, `HoverVehicle` and `AudioSampleEnvironment`. `WheeledVehicle` occurs only in protocol 48. All but `Trigger` were confirmed with random bits. `Trigger` comes from reading the code alone.
- **Lights of buildings** that scripts can switch have flags in `InteriorInstance`. We don't read them. No building in the recordings has any. A mission with such lights would stop the reader with an error.
- **Names that are guesses:** which of `pinged` and `jammed` is which, and `timer` in the first picture.

## How a player connects

From reading the code between `0x5c0630` and `0x5c28d4`. Each message is one UDP packet. The first byte is its kind. All numbers after it have 32 bits. Every packet of a running game starts with a set bit, and these kinds are even, so they can't be confused.

| Kind | From | Content |
|---|---|---|
| 26 | player | protocol 51, the player's number, password, a flag for a login |
| 28 | server | the player's number, why not |
| 30 | server | protocol 51, the server's number, the player's number, a flag for a login |
| 32 | player | the server's number, the player's number, protocol 51, a flag for a login, a count and that many texts |
| 34 | server | the server's number, the player's number, why not |
| 36 | server | the server's number, the player's number, protocol 51, the number of the connection |
| 38 | both | the server's number, the player's number, why it ends |

If a flag for a login is set, 16 bits with a size follow, and then the login itself. We only know the way without one, as on a local network. The texts of kind 32 are what `connect` got after the password. The lowest bit of both numbers together, with exclusive or, is the second bit of every later packet.

## How a player finds a server

Four more messages work without a connection. Each starts with its number, a byte of flags and a key of 32 bits, and the answer repeats both. All of this is from the code at `0x5c7000` to `0x5cb160`.

| Number | Message | Then |
|---|---|---|
| 14 | Is there a server? | |
| 16 | Yes | `VER5`, protocol, oldest understood protocol, version of the program (25034), name of the server up to 24 letters |
| 18 | What goes on there? | |
| 20 | This | Mods, game type, mission, flags, players, most players, bots (a byte each), megahertz (16 bits), description, and a longer text with teams and scores |

- Texts are packed like all others. With 2 in the flags they aren't, and start with their length in a byte. The long text always is plain, with 16 bits for its length.
- The flags of the game, from the lowest bit: dedicated, password, Linux, tournament, no aliases, team damage, pure, long view.
- To search the local network, a program sends message 14 to everyone at port 28000. Each server that answers is asked again by itself, which gives its ping.
- A question is repeated after 800 ms, four times at most. Ten servers are asked for a sign of life at once, and two for details.
- With 1 in the flags, some servers don't answer. That depends on a state at `0x5c0180` that we don't know. Ours always answers.
- The original sends to `255.255.255.255`. On a Mac with several networks that can fail, so we send to the address for everyone in each network.

No recording has these messages, so nothing but the code confirms them.

## What a server sends, and when

From the recordings, unless it says otherwise. Our server does the same.

- **Loading.** The server sends the datablocks, then `GhostingMessageEvent` 3 with the number of objects that are always known, one `GhostAlwaysObjectEvent` for each, and message 0. The player answers with message 1 and the same sequence number. Only then do other objects follow.
- **The check of files.** After the datablocks, a server on the Internet sends `CRCChallengeEvent`: a seed, a number that isn't used, the sequence of the mission and a flag for textures (`0x6a2c30`). It calls `dataBlocksDone` only when the right answer is there (`0x6a2e60`), and drops a player with a wrong one within two minutes. 4 of the 12 recordings with protocol 51 show the question, with the flag off. [Servers on the Internet](internet-servers.md) has the details.
- **The next mission.** Message 2 makes the player forget all objects. Then come `SetMissionCRCEvent`, `PathManagerEvent` to clear the paths, and the loading from message 3 on.
- **Force fields.** `state` is 0 for open, 1 for opening, 2 for closing and 3 for closed. `stateTime` is a whole number of milliseconds. A physical zone goes off with state 1 and on with 2.
- **Zones** always have 8 points, 6 planes and 12 edges, since they are boxes.
- **Triggers** are never sent.
- **Players** are sent again even if nothing about them changed. The recordings have about 337,000 such updates. They matter: the player's program guesses where others go, and guesses wrong if somebody pushes against an obstacle.
- **The speed that a shot has from its shooter** is in the same group as the shooter. If the player doesn't know the shooter, the shot flies without it on the player's screen. In a match of bots this put some shots tens of metres off. Damage isn't affected, since the server decides that.
- **The controlled object's exact state** is in about a quarter of the packets. We send it in every one, which costs space but nothing else.
- **A vehicle's speed** is sent in metres per second, not as momentum. We had read it as momentum. In six recordings with 38,972 pairs of messages, the way between two messages divided by the time is 0.97 to 0.99 times the number at half of them. The spin of vehicles that others steer is also sent without the mass (0.99 to 1.05 times).
- **The exact state of a vehicle** has its angular momentum, which equals the angular speed, since the inertia is always 1. In 172 pairs of messages from recorded pilots, the number sent and the turn that followed agree within about 5%. For each wheel follow how fast it turns, and how far its tyre is bent along and across (`0x6157a0`).
- **The exact state of a turret** is an unknown number, the turn and the tilt, both in degrees (`0x655ce0`). Other players get the turn as a part of 360 degrees and the tilt as a part of the way from `thetaMin` to `thetaMax` (`0x655e40`).
- **Rates.** Both sides start with a packet of 200 bytes every 102 ms. Each says what it wants at most, from `$pref::Net::PacketRateToClient` (1 to 32) and `PacketSize` (200 to 450). The other side takes the slower and smaller of both wishes and says so. The pause is 1024 ms divided by the rate. How often a player sends follows from `PacketRateToServer` (8 to 32) alone. From `0x586650`, `0x587670` and `0x5878a0`.
- **`mass`, `drag`, `density` and `maxEnergy`** are left out if they have the default of `ShapeBaseData`, even in classes with another default. A reader must then set that default. Vehicles start with a density of 4 and are sent without one if a script says 1.
- **`maxSteerinAngle`** is spelled like this in the original. The stock scripts write `maxSteeringAngle`, which does nothing. All recordings agree: every wheeled and hover vehicle has 0.785, every flying one π, and never the number in the script.

The time without an answer after which a player is dropped, and how urgent an object is are our choice. They follow Torque's documented behaviour and were not read from the program.

## Recordings of the first Tribes

The layouts are in [`src/first/wire.txt`](../crates/engine/src/first/wire.txt). We read them in the disassembly of the reader of every class, in the program from the installer.

**The file.** Two 32-bit numbers, of which the first is the player's own number, then blocks until the time `0xffffffff`. A block is the time in milliseconds and a kind. Kind 255 is a packet with a 16-bit size. Kind 1 is what the player did: either a move of 32 bytes, each 32 ms, or an action that only changes the own view, as a number and a value: 220017 looks from behind or through the eyes, 220113 zooms, and 220114 changes how far (`IDACTION_…` in `fear.strings.cs`).

**A packet.** It has no header of its own and no numbers for what arrived. After up to two pairs of rates come three parts, each with a flag in front: events, what the server says to this player, and objects. Text is packed as in Tribes 2, with the same table of letters. How many bits the number of a datablock has depends on how many of its kind the server has announced.

**Checks.** The 15 recordings that come with the game have 39,065 packets. All end where they should, with fewer than 8 bits left. The last byte isn't filled up with zeros, so what is left there says nothing. In one recording, 2,631 values of datablocks agree with the scripts of the installer, and 46 don't. Of those, some come from another version of the scripts, such as a price of 500 instead of 125. The others hold something else than the script's value: projectiles are sent as their kind and number, and the range of a grenade as a speed.

**What the numbers mean.** We played all recordings and compared, at each message, where we had something with where the server has it.

| What | Messages | Half are closer than | 90% are closer than |
| --- | --- | --- | --- |
| The player who recorded, on foot | 11,585 | 0.4 mm | 9 mm |
| The vehicle that they fly | 432 | 4 cm | 57 cm |
| Other players | 337,207 | 4 cm | 77 cm |

- Other players move at the server when their own messages arrive there. So between two messages to us they do one to four ticks, where two would be even. They are as often ahead as behind.
- The rest for vehicles isn't explained yet. There are few of them, all in the recordings where someone flies.
- The speed of bullets comes in steps of 1/16 metre per second. Those of turrets, which stand still, have 49.875 and 79.875 where the scripts say 50 and 80.
- What a player holds is the number of an `ItemData`, not of its image.
- An `ObserverCamera` has five modes: 0 stands still, 1 turns, 2 also moves, 3 circles an object and 4 a place (`0x435124`).

**Not confirmed.** Of the 33 classes of objects and 23 of events that we know, 27 and 17 appear in the recordings. The others are only read from the program. Where scripts have no name for a field, ours is a guess.
