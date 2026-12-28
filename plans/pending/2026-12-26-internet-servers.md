# Joining servers on the Internet

Date: 2026-12-26. Status: stages 1 to 3 approved on 26 December 2026, stages 1 to 3 done. Stage 5 done: the user has an account. Stage 4: a match to its end and the change of map worked, step 3 is open. Follows phase 9 of [the multiplayer plan](2026-12-25-recordings-and-multiplayer.md).

## Purpose

Join a server that somebody runs for the original game, and play there. [The research](../../docs/internet-servers.md) says what that needs. Stages 1 to 3 stay on this Mac. **Stage 4 is the first that contacts anyone, and needs its own approval.**

## Stages

### Stage 1: The check of the files

1. Our player answers `CRCChallengeEvent`.
2. Our server asks, and calls `dataBlocksDone` only after a right answer.

```text
on question(seed, sequence, textures):
    for each ShapeBaseData in 0..2047 that has a shape:
        crc, size = add shape file (and its textures, if asked)
    answer(crc + size, size, sequence)
```

→ Check: our player passes at our server, and fails if one shape file differs. The function of the original program gives the same number for the same files in the CPU emulator.

**Done on 26 December 2026.** `sums_over_files_are_like_the_original` holds the numbers from the emulator, with and without textures. `players_with_other_files_have_to_go` plays both ways to be refused. On the way we found that `getFileCRC` was wrong, which the missions of all recordings show.

### Stage 2: The login

1. RSA, SHA-1 and RC4, from known libraries where one fits.
2. The player's side of the six commands. The answer only goes out if our own text came back.
3. Read `public.store` and `private.store`, ask for the password, keep neither in logs nor recordings.

→ Check: a small server for tests with a made-up key and account lets us in. It refuses a wrong password, a changed certificate and an answer that is too late.

**Done on 26 December 2026.** `a_player_proves_an_account` goes the whole way with a server of ours whose script does what the research describes. `a_server_that_cheats_gets_no_answer` and `accounts_open_with_their_password` cover refusals. Changed certificates and late answers are for the server to refuse, so there is nothing to test in our player.

### Stage 3: Strangers

1. Limits for everything that a server can send. Broken packets by the million must not crash or fill the memory.
2. A list of the script functions that a server may call, compared with the original.
3. Join any address, but only after the player typed it or chose it and confirmed.

→ Check: a test with random and damaged packets, and a review of the result.

**Done on 26 December 2026.** [What protects the player](../../docs/internet-servers.md#servers-that-mean-harm) lists the measures and their gaps. The review was our own, since no independent reviewer was available. It found the lobby's button, for which `texts_of_a_server_never_run` stands.

### Stage 4: First contact

1. The user asks TribesNext whether they mind.
2. Join one server whose owner agreed, or one that the user runs with the original program.
3. Compare score, places and chat with what others there see.

→ Check: a whole match without being dropped.

**What it needed:**

1. An account. **Done** on 27 December 2026 (see below).
2. The agreement of a server's owner. **Done** on 27 December 2026: the admin of Wilderzone agreed on Discord, as the user told us, as long as we don't exploit the server or interfere with its operation. We use "Wilderzone V12 Bots", where only bots play. One join at a time, by the user, with `-log`. We study a failure here before the next attempt.

**First joins on 27 December 2026.** The user joined "PyroLAN Tribes 2" twice and "Fission Core | CTF" once. The login was accepted, the mission loaded, and nothing was unreadable.

**To the end of a map on 28 December 2026.** The user played on the bots server until the map ended, and the next map loaded without a problem. That meets the check. This is the user's report: there is no log, so errors that don't show in the game would have gone unnoticed. Still open: step 3.

Asking a server for its name and map worked with all 35 servers on 27 December 2026.

### Stage 5: Making an account

Approved on 27 December 2026, on this Mac only.

1. Describe how the patch does it, without copying code.
2. Our own version behind the original's window, `WONStartCreateAccount`.
3. A service for tests that signs, refuses, cheats and stays silent.

→ Check: a new account opens in a new game, and no failure damages the files. **Done.** `a_player_makes_an_account`, `failed_accounts_leave_nothing_wrong` and `the_account_service_has_its_peace` stand for it.

4. TribesNext agreed on 27 December 2026, as long as nobody floods or exploits the server. The program can make accounts since version 0.2.42. The user made one in the login window on the same day.

### Later

Filters of the list of servers, fetching an account by name, clans, protocol 52, and players of the original game on our servers.

## Risks

| Risk | What we do |
|---|---|
| Our program bothers TribesNext | No automatic attempts, a pause between them, and no tests with the real service |
| Something works with our copies and not with the original | Stage 4 starts with one server whose owner knows |
| A difference in movement looks like cheating | Tell the owner beforehand |
| A new server demands protocol 52 | Read that patch when it happens |

## Open questions

1. Is there an installed Tribes 2 with your account, so with `public.store` and `private.store`? Without one, stage 4 needs a new account from TribesNext.
2. Can you run the original program with the patch on some Windows computer? It would be the best test of stages 1 and 2, with nobody else involved.
