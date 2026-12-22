# Hunters task scheduling

Static observations from the base installer executable identified in [move evidence](move-evidence.md). Addresses are hexadecimal PE virtual addresses. No runtime trace of a Windows match has been captured.

- The function at 475020 returns one move through its output parameters at 475111–475119. Calls at 4751e6 and 475858 in alternative control-object paths lead to 46e0c0. The offline adapter provisionally runs one task pass per 32 ms move while the bot lives. Physics retains its 8 ms step. The number of passes on a live server remains unverified.
- The loop at 46e0f0 visits tasks in registration order. The signed comparison at 46e10e keeps the first maximum even when all scores are zero. Changing winners calls retire and assume before the monitor check at 46e16a.
- Construction at 47d090 initializes periods to 30 and counters to zero. The setWeightFreq handler at 47cee0 triples the integer argument and clamps to at least one. The setMonitorFreq handler at 47cf80 only applies the lower bound. Neither rewrites a running countdown.
- Weight at 47d130 uses the common slicer at 9a7558. At 47d2f0 the decremented counter must be negative to spend one positive credit and reset to the period. With no credit, refill by elapsed simulation milliseconds divided by the slicer period, capped at 40. Only a counter below −50 can run during refill. The time source at 4392f0 also backs getSimTime at 5c3d50.
- scripts/ai.cs calls AISlicerInit (476f40), which supplies 30 ms to 47d2a0 with two starting credits. The constructor and AISlicerReset use a separate 22 ms default through 47d2e0. The local match shares the initialized budget across the roster.
- Assume at 47d1e0 clears the monitor countdown. Monitor at 47d190 runs when the decremented counter is zero or negative and reloads the period. Skipped updates must preserve navigation goals.

## Navigation without a .nav file

The installed Rimehold mission names two Nexus entrances. The objective is underground. The direct surface path can end on terrain above the hall. For marked entrances, a bounded search uses the scene collision data to find descending paths and keeps vertical levels distinct. The final approach looks for open headroom and tests a jet landing on the objective rim or an intermediate deck. The position, armour, collision and energy integration are the same as in the moving-target simulation.

AIHuntersTask::monitor uses stepMove to request the Nexus, a flag or a health item. AIHuntersTask::weight clears the current health target on a negative getPathDistance. AIFindClosestInventory considers only positive distances. In the absence of a graph, a straight-line estimate was repeatedly returning a positive value even when a bot was making no progress. Track progress separately for each runner. After 15 seconds without half a metre of improvement, return a negative distance for the failed endpoint for up to 30 seconds while within 40 metres of the failure. Goal selection remains with the script. These search and retry thresholds are provisional native heuristics. They have no verified original timing.

The Rimehold route test supplies the initial destination, starting position and flags. It starts at both markers and also 44 metres north of the east marker. It checks movement and an actual increase in score through the installed Nexus collision callback. It does not test selection of a cap task. In the first four-opponent full match the local player gave no movement or firing input. The debrief showed 22 total kills and no bonus score. Trace the surface approaches and task interruptions separately.


After tracing the repeated collisions with the outer wall, search outwards from the entrance to find an approach with open sky. Reverse the approach up to any one-way drop and search from that lower point to the hall. In the subsequent Rimehold four-bot run Bot 4 collected three flags and returned them for six points at tick 9535. The stock debrief at tick 46874 showed seven points and one kill. This verifies one unassisted route under the offline simulation. Repeat from other directions and investigate the quiet second half.

## Approaches to fixed stations

AIFindClosestInventory queries a station origin. AIProcessBuyInventory then issues stepMove to its trigger, which can be at a different height. Once committed, the monitor repeatedly calls AIProcessBuyInventory. Reporting a positive straight-line distance through a floor could occupy a bot for the entire round.

Before arbitration, test the segment to each trigger. When blocked, withhold the direct fallback if either endpoint has overhead cover within 32 m or an authored graph is present and elevation differs by at least 40 m. A route can still supply a distance. For a covered approach, check short indoor segments (up to 4 m, height change up to 2 m) at the current body's centre height. A solid wall there makes that approach unavailable. Recompute after 2 m of movement. These are provisional native navigation heuristics. They can miss alternate entrances and do not establish the original search or timing. The installed tasks still choose the goal, purchase and loadout.

The installer regression exercises the distance binding from below Hidden Chute Room and then at its trigger on Rasp. It checks that the obstructed Rockpile approach on Escalade fails while Bridge Tower remains available. A separate side-entry test verifies repairs using the runner's body width. Human station contact is unchanged.

A release trace over 3,100 steps at 32 ms on each map showed Escalade's third runner leaving the earlier bunker loop. The first runner recovered from 37% to 88% and left. Rasp resumed combat. A separate 3,750-step run on each of the twelve individual maps kept four opponent slots and scripted weapon selection active, including opening and closing the scoreboard. These short runs check playability, not successful deposits from every spawn.

During development a four-opponent Rimehold run with an idle human recorded 8, 30 and 14 flags delivered for 36, 465 and 105 points. It reached the results at step 46,874 and restarted successfully. This run preceded the final probe cache and indoor portal check.
