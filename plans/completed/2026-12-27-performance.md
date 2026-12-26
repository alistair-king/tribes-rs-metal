# Faster pictures

Date: 2026-12-27. Status: completed on 27 December 2026. Stage 2 wasn't needed, and one check of stage 4 isn't met.

## Purpose

Keep 120 pictures a second when a lot happens. That leaves 8.3 ms for each picture. The game step, the list of what is seen and the hand-over to Metal share one thread, so their times add up.

## What we measured

On an M1 Pro, on mains power, drawing 3456 × 2234 pixels into memory without a window. Each run takes 1,200 pictures that are 1/120 s of game time apart, and leaves out the first 60. A step comes with about every fourth picture. "Late" means that the processor alone took more than 8.3 ms. The recordings aren't in this table, because so far they only ran next to another measurement, which spoils the times.

| Milliseconds | Katabatic, no bots | Katabatic, 16 bots | Sanctuary, 16 bots |
|---|---|---|---|
| Step, half are below | 0.9 | 7.9 | 4.3 |
| Step, worst | 1.8 | 34 | 13 |
| List, half are below | 3.9 | 6.4 | 3.1 |
| Hand over, half are below | 0.3 | 0.4 | 0.3 |
| Graphics chip, half are below | 3.5 | 3.6 | 3.3 |
| Graphics chip, 99 % are below | 5.3 | 10.4 | 5.2 |
| Late pictures of 1,140 | 0 | 303 | 75 |

The player stands still after joining, so this is no average of real play. The window itself, its sound and its waiting for the screen are not in these numbers.

Samples of a match with 16 bots and of a recording say where the processor's time goes:

- About half is spent in `Vm::cast`, which finds the first thing on a line. Most calls come from the list of a picture, not from the game. Before each search, `Sim::matching` asks every object of the mission for its type, and `type_mask` looks up `dataBlock` and `dynamicType` by name each time.
- Much of the rest is the same kind of work elsewhere: hashing names, comparing class names in `is_a`, and making short-lived texts.
- We haven't yet seen what the slowest steps with bots do.

## Stages

Each stage ends with the measurement, the whole test suite and a commit.

### Stage 1: Know the type of an object without looking it up

```text
object.type = class mask | dynamicType of its datablock
    looked up again after the object registers or gets a datablock,
    or any datablock appears, goes or changes its dynamicType
type_mask(object) = object.type, or corpse if a dead player
```

→ Check: a test compares the kept type with the looked-up one for every object, during a match with bots and after a script changes `dynamicType`. The same seed gives the same match before and after.

**Done on 27 December 2026.** `the_same_seed_gives_the_same_match` also prints a number for where everything was during 40 seconds. It is the same for the code before and after, on both missions with 16 bots. `types_follow_the_datablock` changes and deletes datablocks. With 16 bots on Katabatic, half of the lists now take less than 3.0 ms and half of the steps less than 4.4 ms, and 104 of 1,140 pictures are late. The first measurements took another seed each time, so small differences mean nothing.

### Stage 2: Look at fewer things on a line

Keep the boxes of movable things in a coarse grid, and ask only those near the line. Only if `cast` is still among the largest costs after stage 1.

→ Check: random lines hit the same object at the same point as the old search does.

**Not needed.** After stage 3, `cast` was a small part of the time. A shadow that would fall out of view no longer searches for the ground, which was most of what remained.

### Stage 3: Cheaper names

Compare fewer class names, and use a faster hash for names that don't come from the network. Names that a server sends keep the present hash, which nobody can slow down on purpose.

→ Check: all tests, and the same match from the same seed.

**Done on 27 December 2026,** with the same matches as before. `hash.rs` has the quick hash. Pictures and skins are found once instead of in every picture.

### Stage 4: The slowest steps

Sample only steps above 8 ms and see what they do. If it is one long job, such as finding ways for bots, spread it over several steps only where the original did so too. The game must not play differently.

→ Check: no step above 8 ms in the three matches. If that can't be had without changing the game, we write down why.

**Done on 27 December 2026.** Two causes, both measured:

- *Pictures that were unpacked when first seen.* In the recordings, one weapon or building coming into view held up a picture by up to 66 ms. `scene/ahead.rs` now unpacks them beforehand on another thread, about 650 pictures or 64 MB on Katabatic. Lists of frames also loaded the same picture many times. The slowest list in two recordings is now 7 ms.
- *Bots that choose goals.* The script `AIReassessObjective` asks for up to 190 distances at once and takes 3 to 11 ms. Finding the cell of a place is now remembered, and searches only ask about force fields where there are some. The original does this work in one step too, and to spread it out would change what the bots know when they choose, so we leave it there.

With 16 bots on Katabatic, half of the steps take less than 2.4 ms and the slowest about 13 ms. About 20 of 1,140 pictures are late, instead of 303. So the check "no step above 8 ms" isn't met there. Building the program as one unit made no difference and took four times as long.

### Stage 5: The graphics chip

See what makes 1 % of the pictures take more than 10 ms in the match with bots. Check whether the window keeps its samples and depths between pictures. They would take about 250 MB at full screen, and Metal can do without.

→ Check: pictures before and after are the same.

**Done on 27 December 2026.** The shader had a mode for discarding pixels that nothing used. Without it, half of the pictures take 2.2 ms instead of 3.5. Samples and depths did stay in memory between pictures, 248 MB at full screen, and no longer do. If Metal says that a picture is too heavy for that, the next ones store them again.

Either change alone leaves all nine test pictures the same to the byte. With both, 1, 11 and 13 bytes differ in three of them, by one step of 255. We don't know why. The slowest pictures didn't change: the worst still takes about 10 ms, and we haven't found out what makes them slow.

A window with Metal's own checks on ran for 20 seconds without a complaint. Nobody has looked at that window yet.

## Result

Milliseconds, measured like the first table but with a fixed seed.

| | Katabatic, no bots | Katabatic, 16 bots | Sanctuary, 16 bots | Recording 0 | Recording 1 |
|---|---|---|---|---|---|
| Step, half are below | 0.4 | 2.5 | 1.5 | 1.6 | 1.6 |
| Step, worst | 0.8 | 13 | 7.8 | 6.5 | 7.6 |
| List, half are below | 1.0 | 1.5 | 1.0 | 1.6 | 1.4 |
| Graphics chip, half are below | 2.2 | 2.2 | 2.1 | 3.7 | 2.3 |
| Graphics chip, 99 % are below | 5.1 | 6.6 | 6.3 | 8.4 | 7.1 |
| Late pictures of 1,140 | 0 | 21 | 1 | 2 | 2 |

The first picture of a mission still takes 0.1 to 0.25 s. It isn't counted here.

## Decisions

- First less work, then perhaps more threads. The step and the list could run on separate threads, but both use the same objects and scripts, so that would touch nearly everything. The measurements say that most of the present work isn't needed.
- No lower quality, and no option to choose it, until these stages are measured.
- Times aren't checked by tests, because they depend on the computer. `src/engine/sim/tests/speed.rs` prints them.
