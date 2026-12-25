# Playing the two-window CTF experiment

> **Out of date.** This describes the first engine, which was removed on 25 December 2026. The commands in it no longer exist. It is kept as a record.

Use two Terminal windows and the same release build. Run from the repository root with the original installer in place. Start the first command and wait for “Waiting on localhost” before running the second.

```sh
target/release/tribes ctf dangerouscrossing --host-local 24123
```

```sh
target/release/tribes ctf dangerouscrossing --join-local 24123
```

The host controls team 1 and the joining window controls team 2. Switch focus with Command-Tab. Only the active window accepts keyboard and mouse input. Each window keeps simulating in the background. Escape closes a window when the menu is closed. Close both before restarting. A host waiting in Terminal can be stopped with Ctrl-C.

Use WASD to move, Space to jump or ski, the right mouse button to jet and the left to fire. Select carried weapons with 1–6 or the wheel. L selects the targeting laser, R uses the pack and Ctrl-R drops it. G throws a grenade, B uses a mine if issued, Ctrl-F throws the flag, Q uses a repair kit and Ctrl-K starts a death with the original respawn delay. Use Tab to change camera, Return to pick a favourite and F2 for scores.

## Scope

This is a local two-human test mode. Both processes load their own resources and execute the same mission. One keyboard controls one window at a time. The listener accepts one connection on IPv4 loopback. There is no authentication or encryption. Keep it on a trusted local machine. It does not connect to TribesNext or host Internet matches.

Each process sends a single quantized base move, a favourite selection and a bounded list of control events per step. The private framing includes a pre-step comparison of the players' positions and health. A mismatch stops play. Received coordinates never replace simulated positions. Both sides wait for the same pair of inputs before advancing. There is no prediction, lag compensation, resynchronization or reconnect. The 32 ms step is experimental. See [movement evidence](move-evidence.md) for what is known about the original.

The desktop reuses the existing player HUD, chase camera and scene renderer. Flying shots, impacts, thrown grenades, animated opponents and carried flags share the existing display limits. Both players can drop packs and collect shared gear. Fixed defenses can target either opposing player. Audio, team messages, vehicles and full equipment and defense parity remain incomplete. For one player with the established offline controls use `target/release/tribes ctf dangerouscrossing --solo --team 2`.
