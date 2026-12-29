# Internet servers of the first Tribes

2026-12-29

"Join game" of the first Tribes should also show the servers on the internet. The masters that came with the game are gone. The admin of today's master, `t1m1.pu.net` (UDP port 28000), agreed on 29 December 2026 that we ask it for its list.

## Steps

- [x] 1. **Get the list.** *Check:* a stand-in on this Mac stays silent, another one sends its list in two packets and loses one. All servers arrive, and a second refresh within 30 seconds asks nobody again.
- [x] 2. **Ask gently.** At most 20 servers at once for a sign of life and 10 for details, as in the original. *Check:* 45 stand-ins, never more than 20 questions at a time.
- [x] 3. **Only what was allowed.** Only the master and the servers that it names can be reached on the internet. *Check:* tests, and programs tied to this Mac, ask no real master.
- [x] 4. **The real list.** The owner of this project opens the page and clicks REFRESH ALL. *Check:* servers show up with their names. Done on 29 December 2026: 50 servers in the saved list.
- [x] 5. **Version 1.11.** The first try on the real server ended with "requires version 1.11 or higher". Say that we are 1.11, understand marked models and their checksums, and unpack the missions of the patch. *Check:* our server marks a flag, a weapon, an armor, a shot and an explosion, and the player gets in. With a wrong checksum the player leaves with the message of the original.
- [ ] 6. **A real server.** The owner of "x64 Base" (`16.58.93.213:28001`) agreed that we join. `-log FILE` writes down what both sides say. *Check:* the owner of this project joins by hand, walks, shoots and leaves. First join on 29 December 2026 with 0.3.25: 54 seconds on Raindance, alone on the server. All 527 data packets could be read, and all models and buildings were there. Still to be confirmed: shooting, a longer match, and other players.
- [ ] 7. **Versions 1.30 and 1.40.** Several servers refused 1.11 with "requires version 1.30", one asked for 1.40. Speak 1.40, and the older messages if the server does. *Check:* our own programs play with each other in both forms, also on a bad line (done). The owner of this project joins a server that asked for 1.30 and one that asked for 1.40. On 29 December 2026, five servers let 0.3.27 in, one of which had asked for 1.30 before. All use the older messages, and everything that they sent could be read. On one of them the objects of the mission arrived, too. No server with the messages of 1.40 yet.

## Decisions

- We only say that we are a version whose messages we can read and write. 1.50 is not one of them.
- The checksums always come from the player's real files. If a server has other models, we don't get in, as with the original.
- Servers of ours aren't announced to the master. The answer of the admin didn't cover that.
- At first only "x64 Base" could be joined. The owner of this project lifted that on 29 December 2026, after the first join: these servers are public, mostly empty, and one player who joins by hand is no burden.
- No automatic tests against the master or the servers that it names.
