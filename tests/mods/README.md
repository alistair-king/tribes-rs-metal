# Test mods

These small mods define what "fully scriptable" means for the engine rework. We wrote them, and they contain no original game files. Each folder is laid out like a real Tribes 2 mod folder.

None of them work yet. `src/baseline/mods.rs` records the exact reason each one fails today. When a phase of the plan makes a mod work, its expected result changes from a failure to a pass.

| Mod | Proves | Passes in phase |
|---|---|---|
| `tweak` | Datablock and function overrides, last one wins | 3 |
| `timer` | Package with `Parent::`, custom fields, any `schedule` | 3 |
| `railgun` | New weapon, item, projectile and effects | 4 |
| `shotgun` | Several projectiles per shot | 4 |
| `newmode` | A game mode from one `*Game.cs` file | 4 |
| `packed` | The railgun loaded from a `.vl2` built by the test | 4 |
| `vehicle` | New vehicle and explosion | 5 |
| `hud` | `autoexec` script with a new HUD control | 6 |

Run them with `cargo test --release baseline::mods -- --ignored --nocapture`.
