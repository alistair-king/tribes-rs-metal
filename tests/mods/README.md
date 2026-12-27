# Test mods

These small mods define what "fully scriptable" means. We wrote them, and they contain no original game files. Each folder is laid out like a real Tribes 2 mod folder.

`crates/engine/src/sim/tests.rs` and `crates/engine/src/sim/tests/mods.rs` play each of them. To try one yourself, copy it to `user/NAME` and start `target/release/tribes -mission Katabatic CTF -mod NAME`. The [modding guide](../../docs/modding.md) explains how they work.

| Mod | Proves |
|---|---|
| `tweak` | Datablock and function overrides, last one wins |
| `timer` | Package with `Parent::`, custom fields, any `schedule` |
| `railgun` | New weapon, item, projectile and effects |
| `shotgun` | Several projectiles per shot |
| `newmode` | A game mode from one `*Game.cs` file |
| `packed` | The railgun loaded from a `.vl2` built by the test |
| `vehicle` | New vehicle and explosion |
| `hud` | `autoexec` script with a new HUD control |

Run the tests with `cargo test --release mods -- --ignored`.
