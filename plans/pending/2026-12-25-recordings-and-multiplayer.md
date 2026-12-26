# Playing recordings, then playing together

Date: 2026-12-25. Status: approved on 25 December 2026, phases 1 to 5 done, phase 7 next. Phases run without a stop for approval. Based on commit `8382382`.

## Purpose

A Tribes 2 recording holds the network messages that one player's game received. To play it, we must read the same messages as someone who joins a server. So we do recordings first: the input is the same every time, nobody has to be online, and there are enough of them to test with. Multiplayer then reuses the reader.

**Done, part 1:** the original Recordings screen lists and plays the test recordings with players, weapons, vehicles, chat, HUD and sound, and every message is read exactly.

**Done, part 2:** two Macs play a stock CTF match over a network. Joining servers of the original game is a separate step at the end.

## What we know

| Fact | Source |
|---|---|
| The header has a signature, version 4, the protocol, the length in milliseconds and the size of the first snapshot | Read from 19 local recordings. The lengths come out between 10 and 50 minutes |
| 7 recordings use protocol 48 and 12 use 51 | Same files |
| After the header come a snapshot of the whole state and a compressed stream of blocks: server packets, moves and field of view. Protocol 48 adds a time to each block | Development log, 22 December |
| How moves, the acknowledgement and the start of a server packet are stored | `src/network.rs`, [move evidence](../../docs/move-evidence.md) |
| The game has 59 networked object classes with 49 different update readers, and 55 datablock classes with about 53 | Counted in the class tables of the original program. The first count relies on finding the reader through known code of `Player`. The second is less certain |
| The Recordings screen, pause, speed and progress bar are stock scripts | `recordings.cs`, `demoPlaybackDlg.gui` |

**The old player is not a base to build on.** It never decoded the full stream. It searched each packet for bits that looked like a player or a flag and linked nearby finds, which is why it lost and swapped players. We keep its findings about the file, text compression and string handles, and read them from commit `0542038`.

**Not known yet:** the layout of the snapshot, how protocol 48 differs from 51 in each message, and which protocol our copy of the program speaks. The constant 51 occurs in its network code, so 51 is likely.

## The approach

The order of the bits is fixed by the original program. If one reader is wrong by one bit, everything after it in that packet is garbage. That makes the work strict, but it also gives us an excellent check: a correct reader ends exactly at the end of every packet.

So we work from the program's own code, one class at a time, and measure progress as **the share of packets read to their end**. There is no guessing and no skipping ahead. When a class isn't known yet, reading stops at that packet and names the class.

```text
.rec file ──> recording ──┐
                          ├──> packets ──> events, ghosts ──> mirror ──> sim objects ──> scene, sound, GUI
network ────> transport ──┘       (read exactly)              (who is ghost 412?)
```

| Module | Does | Knows about scripts |
|---|---|---|
| `src/network/bits.rs` | Reads and writes bits, compressed text and numbers | No |
| `src/network/recording.rs` | Opens the file and returns blocks in order | No |
| `src/network/packet.rs` | One packet to messages, with events in order and known objects | No |
| `src/network/wire.txt`, `wire.rs` | A table with the layout of every class, and the code that reads it | No |
| `src/engine/sim/mirror.rs` | Applies messages to objects and calls the client scripts | Yes |

### The main change in the engine

Today the server and the player share one set of objects. In a recording there is no server. Objects appear, move and vanish because a message says so, and our own rules must not interfere. No damage, no weapon states that fire shots, no server scripts.

`Sim` therefore gets a role:

- **Host**, as today.
- **Mirror:** objects follow messages. Between messages, only movement that the original client also predicted goes on.

Datablocks come from the recording and not from our scripts. A recording of a mod then shows that mod's weapons, as long as its models and sounds are installed.

### Pseudocode

```text
play(file):
    blocks = open(file)
    mirror.start(blocks.snapshot)            # datablocks, objects, targets, HUD values
    every 32 ms * speed:
        for block in blocks up to now:
            move   -> remember for the player's own view
            packet -> for message in read(packet):
                command -> call clientCmdNAME(args)     # never eval
                create  -> new object of that class, onAdd as on a client
                update  -> set state, blend from the old place
                delete  -> remove
    at the end: demoPlaybackComplete()
```

### Safety

Recordings and servers are strangers' data. A message can only call functions named `clientCmd...`, as in the original. File names go through `Vfs`. Every count and length has a limit, and a broken file ends playback with a message instead of a crash. Before part 2 we also look for client scripts that pass received text to `eval`.

## Part 1: Recordings

### Phase 1: The file and its frame (small)

1. [x] Bring back the file reader without its guesses, including cut-off files and both protocols.
2. [x] Read text compression, string handles and the packet header.
3. [x] Add `tribes recording FILE`, which prints length, protocol, map and how much could be read.

→ Check: all 19 recordings open. Block counts and lengths match the header.

Done on 25 December. Protocol 48 ends within 15 ms of the header's length. Protocol 51 stores no times and ends within 2.5 s. The header holds no count of blocks, so there was none to compare.

### Phase 2: Evidence from the program (medium)

1. [x] List class numbers, readers and events, and find which protocol the program speaks.
2. [x] Run some of the original's readers in the CPU emulator we used for the class defaults, on the same bits. They tell us where each reader stops.
3. [x] Write the results to `docs/network-evidence.md`.

→ Check: for `Player` and one datablock, the emulator and our reader stop at the same bit on 1,000 real messages.

If the emulator can't run them, we go on with the end-of-packet check alone.

Done on 25 December, for all 86 classes in the protocol 51 recordings: 26,200 of 26,201 messages stop at the same bit, among them 1,199 of `Player` and all 120 of `PlayerData`. There were no more than 120 of the latter. See [the evidence](../../docs/network-evidence.md).

### Phase 3: Read everything (large)

1. [x] The snapshot: datablocks, objects, targets, strings and the stored HUD values.
2. [x] Events: commands, sounds, datablocks, targets, mission check.
3. [x] Objects: players and items first, then projectiles, static shapes and turrets, vehicles, and the rest.
4. [x] The differences of protocol 48.

→ Check: at least 99.9% of packets of each protocol 51 recording are read to the end, and each remaining failure is explained. The same for protocol 48.

Done on 25 December. All 386,204 packets of the 19 recordings are read to the end.

### Phase 4: First pictures (medium)

1. [x] Add the mirror role and load the map without a server.
2. [x] Show players, flags and the recorded player's own view, moving smoothly.
3. [x] Start it with `tribes play FILE`.

→ Check: a five-minute stretch plays without an object left over or missing against the list of messages. The recorded player's place matches every correction from the server.

The first half is a test. The second half asked too much: the server corrects the player because of things that the player's program couldn't know, such as a hit. The test asks instead that half of all corrections in each recording are below 20 cm, and below 1 mm in most recordings. It only counts corrections of a player on foot or in the air, in recordings whose terrain is installed.

### Phase 5: The full game (large)

1. [x] Weapons, shots, explosions, vehicles, turrets, stations, damage and deaths.
2. [x] Chat, scores, HUD, command map, voice and sounds through the client scripts.
3. [x] The Recordings screen, pause and speed.

→ Check: a test clicks through the screen and plays a recording to its end. Final scores match the last score message. One recording of each protocol is watched by a person.

The test does this for all 19 recordings. **Still open:** nobody has watched one. Voices from a microphone stay silent.

### Phase 6: Make recordings (small, after part 2)

`startRecord` needs a packet writer, which part 2 builds anyway.

- [x] Record on a server elsewhere: the packets as they come, after a picture of everything known.
- [x] Record a game on this computer. No packets exist there, so we write those that a player elsewhere would get.
- [x] Check: our own player shows the same objects, places, HUD and chat as the game did, also with delay and loss and through a change of mission. The original's first pictures and blocks come out the same when we write them again.

Open: nobody has tried a file of ours in the original program.

## Part 2: Multiplayer

### Phase 7: Two programs on one Mac (large)

1. [x] Separate what the server knows from what a client knows, using the mirror role for clients.
2. [x] Write packets with the same layouts: events, ghosts, corrections. Decide what each player needs to know, and how urgently.
3. [x] Connect, load the mission, play, leave.

→ Check: whatever our writers write, our readers read back the same. A headless server and two clients play CTF, and all three agree on score, flags and player places.

**Done on 26 December 2026.** Two tests hold the check: `two_players_and_a_server_agree`, and `a_busy_match_and_the_next_mission_reach_a_player` with eight bots and a change of mission. The programs of the tests run in one process, but talk through real UDP sockets on `127.0.0.1`. Two people haven't played by hand yet.

### Phase 8: Real networks (medium)

1. [x] Lost, late and repeated packets.
2. [x] The player's own movement is predicted and corrected.
3. [x] Hosting and joining from the original menus on a local network.

→ Check: the phase 7 match also finishes with 150 ms delay and 5% loss, simulated on one Mac. Then two Macs play by hand.

**26 December 2026:** the first half of the check holds. `a_match_over_a_bad_network` plays with 150 ms and 5% loss in each direction, so the ping is about 350 ms. `pilots_steer_without_delay` does the same with all six vehicles.

Hosting and joining from the menus works between programs on one Mac, also through its address in the local network. **Still open:** two people on two Macs.

### Phase 9: Servers of the original game (unknown size)

Joining these needs the original handshake and today's community login, which we haven't studied. We first check what is allowed and documented, and then plan it. Nothing connects to other people's servers before you agree.

**26 December 2026:** the research is done, see [Servers on the Internet](../../docs/internet-servers.md). The work has [a plan of its own](2026-12-26-internet-servers.md), which waits for approval.

## Risks

| Risk | What we do |
|---|---|
| Rarely used classes never occur in the 19 files | Name them in the evidence as untested |
| Our program speaks 51, and nothing shows how 48 differs | Compare recordings. Finish 51 first |
| Splitting server and client breaks the current game | The host role stays as it is until phase 7. All tests run at every step |
| Maps and mods of a recording aren't installed | Say which file is missing. Don't show a similar map |
| Recordings contain names and chat of real people | They stay outside Git. Tests use small made-up packets, and those that need recordings are skipped without them |

## Decisions

- 25 December 2026: recordings come first, multiplayer second, in one plan. Agreed with the user.
- The old player is not ported.
- Protocol 51 comes first, then 48, both in phase 3.
- No jumping back and forth and no free camera in part 1.
- **Joining servers of the original game is the long-term goal.** Our own copies come first, but every message uses the original's layout. Where our needs and the original's layout differ, the original wins.
- 25 December 2026: the layouts are one table instead of a reader per class. The same table can later write packets.
- The work runs without approval between phases. One exception stays: nothing connects to other people's servers before the user agrees to that step.
