# Hunters task scheduling

Static observations from the base installer executable identified in [move evidence](move-evidence.md). Addresses are hexadecimal PE virtual addresses. No runtime trace of a Windows match has been captured.

- The function at 475020 returns one move through its output parameters at 475111–475119. Calls at 4751e6 and 475858 in alternative control-object paths lead to 46e0c0. The offline adapter provisionally runs one task pass per 32 ms move while the bot lives. Physics retains its 8 ms step. The number of passes on a live server remains unverified.
- The loop at 46e0f0 visits tasks in registration order. The signed comparison at 46e10e keeps the first maximum even when all scores are zero. Changing winners calls retire and assume before the monitor check at 46e16a.
- Construction at 47d090 initializes periods to 30 and counters to zero. The setWeightFreq handler at 47cee0 triples the integer argument and clamps to at least one. The setMonitorFreq handler at 47cf80 only applies the lower bound. Neither rewrites a running countdown.
- Weight at 47d130 uses the common slicer at 9a7558. At 47d2f0 the decremented counter must be negative to spend one positive credit and reset to the period. With no credit, refill by elapsed simulation milliseconds divided by the slicer period, capped at 40. Only a counter below −50 can run during refill. The time source at 4392f0 also backs getSimTime at 5c3d50.
- scripts/ai.cs calls AISlicerInit (476f40), which supplies 30 ms to 47d2a0 with two starting credits. The constructor and AISlicerReset use a separate 22 ms default through 47d2e0. The local match models the initialized budget for one opponent.
- Assume at 47d1e0 clears the monitor countdown. Monitor at 47d190 runs when the decremented counter is zero or negative and reloads the period. Skipped updates must preserve navigation goals.
