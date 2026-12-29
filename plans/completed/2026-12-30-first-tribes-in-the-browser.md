# Starsiege: Tribes in the browser

Date: 2026-12-30. Status: done in 0.3.34. Follows the [browser port](../pending/2026-12-27-web-port.md) and [the first Tribes](2026-12-28-first-tribes.md).

## Purpose

The page plays Tribes 2. The same program also has Starsiege: Tribes, so the page should offer both, each with the player's own copy.

## Steps

| Step | Done when |
|---|---|
| 1. The engine unpacks the ZIP file one file at a time, and the page keeps it beside Tribes 2 | All files in Firefox are the same as on the Mac, and both games can be there at once |
| 2. The page runs either game | A match on the real page: walk, jet, shoot, hear it, Escape, and settings that survive |
| 3. Recordings, scripts, maps and settings for this game | A dropped recording plays, the script for skiing works, settings leave and come back |
| 4. Publish | All checks pass, and the live page has the same files |

## Decisions

- One page with a choice at the top, not two pages. Whoever drops the other game's file gets that game.
- Tribes 2 stays where it is in the browser's storage, so nobody has to unpack it again. The first game gets the folder `first/`.
- Scripts matter more than maps here: without one there is no comfortable skiing.
- No playing with others, as with Tribes 2 in the browser.

## What we found

- The first version ran at 15 to 40 frames a second and then stopped. This game brings over 300 small pictures at once, and `wgpu` calls the graphics card lost when too much waits together. The page then loaded everything again, and lost it again. The engine's tests now draw this game with both renderers, too, which shows such mistakes without a browser.
- The game writes its settings to `base/config`, but scripts of players go to `config`. **Save my settings** needs both.

Not tested: Chrome, Safari and Zen, large packs of scripts, and a person at the real page.
