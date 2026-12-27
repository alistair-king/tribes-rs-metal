# Move the engine into a crate of its own

27 December 2026

The engine runs the original scripts and knows the rules, the network and the files. None of that needs a Mac, but it lives in one crate with the window, Metal and the sound. This plan draws a line between them that the compiler checks. It changes nothing in the game.

## Crates

| Crate | Holds | Needs |
|---|---|---|
| `tribes-frame` | Pictures, sounds and key events, only as data | nothing |
| `tribes-engine` | Scripts, game, network and files | `tribes-frame` |
| `tribes-mac` | Metal, sound, the window and calls to the system | `tribes-frame` |
| `tribes` | The program that connects them | all three |

The tests of the engine draw real pictures, so they need `tribes-mac`. If that needed the engine in turn, Cargo would build the engine twice, with types that don't match. `tribes-frame` avoids it.

## Steps

- [x] 1. Replace calls to the system with Rust where that is possible: compression, pictures, SHA-1, RC4, random numbers. *Check:* the same results as macOS for all pictures, archives and logins.
- [x] 2. A `Platform` trait for the rest, still in one crate. *Check:* no call to macOS outside the files for the Mac.
- [x] 3. Split into the four crates. *Check:* all tests pass, the pictures of the tests are identical, and frames take no longer.
- [x] 4. Compile the engine for Linux. *Check:* `cargo check` passes without code for the Mac.

## Decisions

- RC4 is written here, because it takes few lines. Everything else in step 1 comes from libraries that many projects use.
- Compared with macOS on 27 December 2026: all 2,295 light maps and 17 BMP files are the same, and 2,729 of 2,737 PNG files. The other eight are grey, and macOS made them lighter. The 82 JPEG files differ by 0.6 of 255 on average.

- Tests stay inside the engine crate. `cfg!(test)` keeps them from reaching TribesNext and other computers, and that only works there.
- Windows is left out. Reading archives uses a Unix function.
- Linux only has to compile. A version for it would need its own window, graphics and sound.

## Results

- All 271 tests pass, and the 126 pictures that they draw are identical.
- Frames take as long as before. The old and the new program ran three times in turn: a step among buildings took 2.02, 2.14 and 2.03 ms before, and 2.02, 1.96 and 2.01 ms after. Optimizing across crates (`lto = "thin"`) gave no gain, so it stays off.
- `cargo check -p tribes-engine --target x86_64-unknown-linux-gnu` passes. Nobody has run the engine on Linux.

Completed on 27 December 2026.
