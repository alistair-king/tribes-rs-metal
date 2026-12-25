# Playing recordings, then playing together

Date: 2026-12-25. Status: proposed, waiting for approval. Based on commit `8382382`.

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
| `src/network/packet.rs`, `events.rs`, `ghosts.rs` | One packet to typed messages | No |
| `src/network/classes/*.rs` | One reader for each family of classes | No |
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

1. [ ] Bring back the file reader without its guesses, including cut-off files and both protocols.
2. [ ] Read text compression, string handles and the packet header.
3. [ ] Add `tribes recording FILE`, which prints length, protocol, map and how much could be read.

→ Check: all 19 recordings open. Block counts and lengths match the header.

### Phase 2: Evidence from the program (medium)

1. [ ] List class numbers, readers and events, and find which protocol the program speaks.
2. [ ] Run some of the original's readers in the CPU emulator we used for the class defaults, on the same bits. They tell us where each reader stops.
3. [ ] Write the results to `docs/network-evidence.md`.

→ Check: for `Player` and one datablock, the emulator and our reader stop at the same bit on 1,000 real messages.

If the emulator can't run them, we go on with the end-of-packet check alone.

### Phase 3: Read everything (large)

1. [ ] The snapshot: datablocks, objects, targets, strings and the stored HUD values.
2. [ ] Events: commands, sounds, datablocks, targets, mission check.
3. [ ] Objects: players and items first, then projectiles, static shapes and turrets, vehicles, and the rest.
4. [ ] The differences of protocol 48.

→ Check: at least 99.9% of packets of each protocol 51 recording are read to the end, and each remaining failure is explained. The same for protocol 48, unless question 1 below is answered otherwise.

### Phase 4: First pictures (medium)

1. [ ] Add the mirror role and load the map without a server.
2. [ ] Show players, flags and the recorded player's own view, moving smoothly.
3. [ ] Start it with `tribes play FILE`.

→ Check: a five-minute stretch plays without an object left over or missing against the list of messages. The recorded player's place matches every correction from the server.

### Phase 5: The full game (large)

1. [ ] Weapons, shots, explosions, vehicles, turrets, stations, damage and deaths.
2. [ ] Chat, scores, HUD, command map, voice and sounds through the client scripts.
3. [ ] The Recordings screen, pause and speed.

→ Check: a test clicks through the screen and plays a recording to its end. Final scores match the last score message. One recording of each protocol is watched by a person.

### Phase 6: Make recordings (small, after part 2)

`startRecord` needs a packet writer, which part 2 builds anyway.

## Part 2: Multiplayer

### Phase 7: Two programs on one Mac (large)

1. [ ] Separate what the server knows from what a client knows, using the mirror role for clients.
2. [ ] Write packets with the same layouts: events, ghosts, corrections. Decide what each player needs to know, and how urgently.
3. [ ] Connect, load the mission, play, leave.

→ Check: whatever our writers write, our readers read back the same. A headless server and two clients play CTF, and all three agree on score, flags and player places.

### Phase 8: Real networks (medium)

1. [ ] Lost, late and repeated packets.
2. [ ] The player's own movement is predicted and corrected.
3. [ ] Hosting and joining from the original menus on a local network.

→ Check: the phase 7 match also finishes with 150 ms delay and 5% loss, simulated on one Mac. Then two Macs play by hand.

### Phase 9: Servers of the original game (unknown size)

Joining these needs the original handshake and today's community login, which we haven't studied. We first check what is allowed and documented, and then plan it. Nothing connects to other people's servers before you agree.

## Risks

| Risk | What we do |
|---|---|
| Rarely used classes never occur in the 19 files | Name them in the evidence as untested |
| Our program speaks 51, and nothing shows how 48 differs | Compare recordings. Finish 51 first |
| Splitting server and client breaks the current game | The host role stays as it is until phase 7. All tests run at every step |
| Maps and mods of a recording aren't installed | Say which file is missing. Don't show a similar map |
| Recordings contain names and chat of real people | They stay outside Git. Tests use small made-up packets, and those that need recordings are skipped without them |

## Questions for you

1. **Protocol 48:** 7 of your 19 recordings need it. Default: finish 51 first, then do 48 in phase 3.
2. **Jumping back and forth:** the original only has pause and speed. The old player could jump. Default: leave it out at first. Jumping back is slow without extra snapshots.
3. **Free camera:** should viewers leave the recorded player's eyes? Far away objects are missing, because the server never sent them. Default: not in part 1.
4. **Part 2's goal:** is playing among copies of this program enough at first, or is joining original servers the real aim? Default: our own first, but with the original's message layouts, so nothing has to be redone.

## Decisions

- 25 December 2026: recordings come first, multiplayer second, in one plan. Agreed with the user.
- The old player is not ported.
