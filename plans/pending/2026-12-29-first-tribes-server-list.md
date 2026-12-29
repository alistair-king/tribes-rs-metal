# Internet servers of the first Tribes

2026-12-29

"Join game" of the first Tribes should also show the servers on the internet. The masters that came with the game are gone. The admin of today's master, `t1m1.pu.net` (UDP port 28000), agreed on 29 December 2026 that we ask it for its list.

## Steps

- [x] 1. **Get the list.** *Check:* a stand-in on this Mac stays silent, another one sends its list in two packets and loses one. All servers arrive, and a second refresh within 30 seconds asks nobody again.
- [x] 2. **Ask gently.** At most 20 servers at once for a sign of life and 10 for details, as in the original. *Check:* 45 stand-ins, never more than 20 questions at a time.
- [x] 3. **Only what was allowed.** Only the master and the servers that it names can be reached on the internet. *Check:* tests, and programs tied to this Mac, ask no real master.
- [ ] 4. **The real list.** The owner of this project opens the page and clicks REFRESH ALL. *Check:* servers show up with their names.

## Decisions

- Servers of ours aren't announced to the master. The answer of the admin didn't cover that.
- Joining servers on the internet stays blocked. Each owner has to agree first.
- No automatic tests against the master or the servers that it names.
