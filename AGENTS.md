# Tribes

## Project brief

Build a native macOS implementation of Tribes 2 in Rust using the original game files supplied by Alistair. Target Apple Silicon, including the M1 MacBook Pro. Aim for the original gameplay, movement, visuals and audio. Windows and Linux builds are out of scope.

Keep interoperability with existing TribesNext servers as a high priority. Alistair is flexible about compatibility, so offline development can proceed independently. Keep simulation, input and networking separate. Record evidence for tick timing, numeric precision and prediction before committing to a simulation model. Server compatibility remains unverified.

## Working directory and inputs

The main worktree is ~/Development/tribes/main. Run Git and Cargo from your worktree root. The shared installers stay in ~/Development/tribes/original. Each sibling worktree can use an ignored local symlink created with `ln -s ../original original`.

- original/tribes2gsi.exe is the base game installer.
- original/TribesNext_rc2a.exe is the separate multiplayer patch. Its contents have not been analysed.

Keep the originals unchanged. Read resources locally and keep installers, extracted assets and generated caches out of version control. Add ignore rules before staging changes. Do not assume the freeware release grants redistribution rights.

## Verified findings from 17 December 2026

A read-only Python probe unpacked the base installer in memory without running it. No extracted data or application code was saved in the project. The temporary probe may still exist at /tmp/tribes_inventory.py. The following details are sufficient to reproduce its main checks.

- This Wise installer contains a sequence of raw DEFLATE streams beginning at byte offset 15017. For this build, read to each stream's end, account for unused input, then verify the following little-endian CRC32. Some streams have one zero padding byte before the checksum. Try the unpadded checksum first. Stop on mismatch.
- The scan consumed 215 streams through byte 564721416, the end of the file. Stream 1 (zero-based) contains install paths including VL2 filenames. Identify archive payloads by ZIP headers and validate their central directories and entry checksums.
- All 19 ZIP archives passed integrity checks, with 10,257 entries including directories. Counts across archives include 290 .cs scripts, 84 .mis missions, 86 .ter terrain files, 325 .dif interiors, 244 .dts models and 428 .dsq animation sequences. These counts precede any resource overrides.
- scripts/player.cs contains readable TorqueScript. Determine which behaviours are scripted and which are native before implementing them.
- missions/Raindance_nef.mis references Raindance_nef.ter with squareSize 8. The archive entry terrains/Raindance_nef.ter is 460303 bytes. missions/Titan.mis references Titan.ter with squareSize 8. terrains/Titan.ter is 460482 bytes. Terrain encoding and world coordinates still need verification.

## First milestone

Launch a native Mac window, load Raindance from the local game data and fly over its terrain with mouse and keyboard. Use Titan as a second test case to expose map-specific assumptions.

1. Check rustc, cargo and Xcode. Xcode was present on the first inspection. Rust and Cargo were absent from PATH.
2. Start with a Rust read-only archive inventory command. Verify the counts above against the supplied installer. Bound decompression and validate paths before writing extracted files. Test truncation, checksum errors and padding with synthetic fixtures.
3. Implement mission dependency lookup and terrain decoding. Document observed field offsets, height scale, axis orientation and unresolved assumptions. Test both maps.
4. Render a terrain mesh with Metal and a free camera. Check scale and orientation against mission landmarks. Add materials, textures, interiors and level of detail incrementally.

## Architecture and later work

Prefer Metal for rendering. AppKit, objc2-metal, glam and Core Audio are candidate choices. Keep resource parsing and simulation testable without a window or GPU. Choose dependencies as needed.

After the viewer, prioritise measurable skiing, collision, momentum, jetpack and energy behaviour. Compare repeatable movement traces against the original where reference data is available. Then add weapons, vehicles, equipment, bases, game modes, HUD, audio and bots. Investigate multiplayer constraints early and test interoperability separately. Independent hosting is optional.

Run cargo fmt --check, cargo test and cargo clippy --all-targets when the workspace exists. Keep tests that require local game data separate from portable synthetic tests. Report what was actually run, what remains unverified and the next useful milestone. Update this handoff as findings change.

## Development handoff — 17 December 2026

The release binary builds offline with Rust 1.100.1 and Xcode 27.1 on Apple Silicon. Homebrew rustup proxies are available via `export PATH="/opt/homebrew/opt/rustup/bin:$PATH"`. In this sandbox use `export CARGO_HOME="$PWD/target/cargo-home"`. Cargo.lock generated. Crates.io DNS was unavailable, so src/archive.rs handles ZIP32 stored/deflated entries and native/inflate.c wraps macOS zlib. No external crates are needed.

- `cargo run --release -- inventory` reads the base installer into memory, checks Wise streams and ZIP entries, and retains mission, terrain, DIF and selected PNG data in memory only. Each launch rescans the installer. The reader targets this build and rejects duplicate mission or terrain paths until override semantics are established.
- `cargo run --release -- view raindance` or `cargo run --release -- view titan` starts the AppKit/Metal viewer. Drag to look, WASD to fly, Q/E down/up, Shift for speed, L to toggle landmark labels, B to toggle buildings, R to reset, Escape to close. The camera is independent of gameplay. Rust supplies the data to an Objective-C MTKView via build.rs. Shaders compile at runtime.
- Passed cargo fmt --check, cargo clippy --all-targets -- -D warnings, cargo test (5 synthetic tests), cargo test --test local -- --ignored (1 installer test covering both maps), and cargo build --release. Rust inventory matched all recorded counts. Both release viewer commands decoded the map then returned code 1 from show_terrain because MTLCreateSystemDefaultDevice returned nil in the sandbox. Alistair reported that the viewer appeared and seemed to work on his Mac after receiving the Raindance launch command. This confirms a desktop launch. The specific map, individual controls and visual accuracy were not independently verified.
- A separate read-only Python scan verified the inventory above again, including ZIP checksums. No duplicate case-folded mission or terrain names found. Both test maps occur in stream 51. Original files remain untouched.

### Terrain observations

Both TerrainBlocks specify origin (-1024, -1024, 0), spacing 8, identity scale and zero rotation. Byte 0 is 3. Bytes [1, 131073) hold 256 by 256 little-endian unsigned 16-bit samples. Use position + (8 * column, 8 * row, sample / 32), Z up. The next 65536 bytes are skipped. At 196609 there are eight single-byte-length-prefixed material names, four nonempty. Four 65536-byte weight planes start at 196683 for Raindance and 196692 for Titan. The weights sum to 252–255 per sample. The viewer uses original PNG textures, ignores trailing terrain data, wraps the final edges and uses one fixed triangle diagonal. Verify edge behaviour, holes and triangulation before collision work.

For mission objects with position first in their block, compare object Z with the nearest grid sample, wrapping indices modulo 256. Median absolute differences were 1.96 for Raindance and 1.78 for Titan. The best of seven other axis swaps/reflections gave 12.09 and 30.46 respectively. Dividing heights by 16 gave 81.09 and 103.03, by 64 gave 40.76 and 54.45. Object origins can sit above or below ground. This supports the transform but does not establish exact surface interpolation or physical units.

### Textured viewer — 17 December 2026

The earlier desktop launch report was for the flat-colour build. The current release resolves four textures/terrain/<material>.png layers in terrain order and textures/details/LushDet2.png from the mission. Identical duplicates (including GMD.GrassMixed) are accepted, conflicting resources fail. ImageIO decodes 256×256 RGBA tiles without a GPU. Metal samples a mipmapped sRGB array using normalized terrain weights. The eight-cell base repeat, one-cell detail repeat, orientation, lighting and detail contrast are estimates.

Press L to toggle labels projected at InteriorInstance origins, visible through terrain. Both missions have seven selected landmarks. Raindance has two bases, four towers and one bridge. Titan has two bases, four towers and one tunnel. Coordinates are rounded for display. Check the Raindance base at (-239.928, 215.045, 83.6287) and Titan base at (-343.002, 212.534, 109.269).

Formatting, strict Clippy, five synthetic tests, local integration test and release build passed. The integration test checks layer order, weight totals, nonuniform decoded pixels, landmark counts and one base coordinate per map. Both release launches reached Metal device creation after decoding. The sandbox still has no device, so runtime shader compilation, texture scale/orientation and labels need a desktop check. Simulation timing and server compatibility remain unverified.

### First building pass — 17 December 2026

The release loads all 15 distinct DIF models referenced by the two maps. Press B to compare structures with the terrain and L for labels. The free camera can fly through walls. No collision, baked lightmaps, animated materials, portal culling or lower-detail meshes yet.

- src/interior.rs reads DIF version 44 with no preview, first detail, interior version 0. Counted tables begin at byte 66. The 38-byte surfaces reference strips of 32-bit point indices, oriented planes, material slots and two local-space texture projection planes. Meshes use approximate directional lighting. Scale before clockwise Z rotation and translation. Only the observed vertical rotations and identity are supported. Titan's +90 degree wall at (-335.505,164.485,114.6) reaches X -311.505 as expected from adjoining sections.
- Interior images are resampled to 256-square RGBA layers. First archive match wins for DIF and lava/lush texture paths. Conflicting DS_NEFBLUE1, DS_NEFBLUE2 and DS_NEFWALL1 copies need override verification. Terrain and mission resources retain strict conflict checks.
- Mission emptySquares values are interpreted as a low 16-bit row-major start and high 16-bit run length. This cuts 58 cells on Raindance and 23 on Titan. Verify visually alongside model placement.
- Eight synthetic tests, one local integration test, cargo fmt --check, strict Clippy and release build passed. Both release commands decoded the data before the sandbox returned no Metal device. Raindance has 16 instances, 6976 triangles and 29 material layers. Titan has 33 instances, 16374 triangles and 60 layers.
- Alistair confirmed that building placement and textures look correct on desktop, with vehicle pads outstanding. Inspect vehicle pad resources separately. Tunnel openings and collision still need verification.
- The top-left FPS label measures Metal drawable presentation timestamps over half-second intervals. It is independent of landmark visibility and camera timing.
- F toggles temporary uncapped benchmarking. Each launch starts at 60 FPS. In benchmark mode the viewer pauses MetalKit scheduling, disables display sync and drives draws manually. The overlay reports completed frames per second and average GPU command buffer duration over half-second samples. Normal mode still measures presentation timestamps. The release built and all nine tests passed. Live benchmark behaviour needs desktop verification.

### Vehicle pads and foliage — 17 December 2026

Alistair measured 190–200 FPS uncapped with GPU time near 2 ms for the whole map and 1.4 ms close up before this change. Retest with V (vegetation), B (structures including pads), L (labels) and F (benchmark). The earlier seven labels on Raindance now have two vehicle pad labels alongside them.

- scripts/station.cs maps StationVehiclePad to vehicle_pad.dts and StationVehicle to vehicle_pad_station.dts. Raindance has two pads, each with a separate stationPos and stationRot. Titan has no such mission entries. TSStatic supplies 138 vegetation instances on Raindance and 108 on Titan.
- src/shape.rs reads the observed DTS 19/22 rigid models. It uses the default node hierarchy, initial object visibility, first detail and static animation frames. Sorted vegetation uses one cluster path and alpha testing. The viewer does not implement station interactions, animation, decals, proper translucency, collision or dynamic LOD. Inventory now retains DTS and skins PNGs. The texture decoder accepts dimensions up to 1024 and resamples to 256.
- cargo fmt --check, strict Clippy, native syntax check, ten synthetic tests, local integration test and release build passed. Release launches decoded 45,490 non-terrain triangles on Raindance and 44,180 on Titan before the sandbox returned no Metal device. Verify foliage cutouts, pad placement and station appearance on desktop. Next inspect mission sky, fog and water dependencies.

### Environment pass — 17 December 2026

Alistair confirmed the preceding desktop build's trees and vehicle pads looked correct, with little frame-rate change from vegetation. The new build starts near the Raindance river or Titan west base. G toggles mission fog and extended overview visibility. R resets to the new starting position.

- src/environment.rs resolves the mission Sky and Sun blocks, optional WaterBlock and DML layer order. Raindance uses sky_lush_blue.dml with three moving layers and fog from 200 to 450. Titan uses nef_BlueClear.dml with one cloud layer and base fog from 350 to 450. Its optional high settings (450 to 575) are unused. Sky textures decode at 512 square. Both missions disable the bottom sky face. The viewer uses mission direction and ambient/sun colours on terrain and on normals passed from DIF/DTS geometry.
- Raindance's river spans (-312,-200) to (8,-104) at Z 49.2351 (position plus depth). Its BlueWater texture, opacity 0.6, tile size and environment intensity come from the mission. The viewer adds scrolling texture detail and a half-resolution mirrored scene when the water rectangle intersects the view. Titan has no water block. Fog falloff, cloud projection/speed conversion, lighting, ripples and reflection blending are approximations. No underwater effects, rain, lens flares or dynamic shadows.
- Native syntax check, cargo fmt --check, strict Clippy, 12 synthetic tests, one installer integration test and release build passed. Both launch paths decoded all scene resources before reaching the missing sandbox Metal device. The standalone Metal compiler is absent. Next check shader compilation on desktop, sky seams, fog, reflection alignment and frame time, then start collision and movement work with script evidence.

### Offline light-armour movement prototype — 17 December 2026

Alistair confirmed the prior skybox and river reflections on desktop. His water-visible measurement was reported as 2.5 per frame, likely GPU milliseconds, units unconfirmed.

P places a player on the nearest surface below the free camera and switches to relative mouse look. P again releases the cursor and resumes flight at eye position. WASD moves, Space jumps on press and skis while held, Shift or right mouse button jets, R returns to the last placement. The bottom HUD reports horizontal speed in assumed metres per second, energy and movement state. Focus loss releases the mouse. B hides structures visually only. Leaving the map or falling below -100 resets the player.

- scripts/player.cs LightMaleHumanArmor supplies mass 90, runForce/mass 55.2, speeds 15/13/13, jumpForce/mass 8.3, jetForce/mass 26.21, max horizontal jet fraction 0.8, energy 60, minimum 1, drain 0.8 and recharge 0.256. scripts/spdialog.cs confirms holding jump for skiing. scripts/TR2Physics.cs contains mode-specific overrides excluded here.
- scripts/vehicles/vehicle_havoc.cs relates 32 stuckTimerTicks to about one second. This does not establish player timing. No confirmed native gravity, integration order, precision, prediction or server packet model. src/movement.rs uses provisional f32 dynamics, f64 display accumulator, 8 ms fixed steps and interpolated eye position. Gravity 20, energy interval 32 ms, thrust steering, resistance and traction need comparison with original traces. These choices are offline only.
- src/collision.rs indexes terrain, DIF and pad triangles in 8-unit cells, using three overlapping spheres for a 1.2 x 1.2 x 2.3 body and travel increments up to 0.2. No dedicated collision hulls, vegetation contacts, stair stepping, impact damage or water physics. Inputs live in native/view.m and the synchronous FFI adapter in src/main.rs.
- Passed cargo fmt --check, strict Clippy, native syntax, 20 synthetic tests and the local integration test. Identical scripted 60/200 FPS traces on flat ground. Six-second runs from both initial views placed and landed on terrain. Release built and both commands reached the unavailable sandbox Metal device. Next test live mouse capture and movement feel, then compare repeatable traces with original gameplay and refine slope transitions and interior contacts.

### First-person spinfusor sandbox — 17 December 2026

Alistair confirmed the earlier movement prototype's gravity, skiing and jetpack feel. Preserve those values. In player mode (P), left mouse fires, held fire repeats, R resets and refills ammo. Close explosions damage and launch the player. Death restores the player at the last placement after 2.5 seconds. No enemies, pickups or destructible structures yet.

- src/combat.rs runs inside the existing 8 ms simulation. scripts/weapons/disc.cs supplies speed 90 dry / 50 wet, half velocity inheritance, lifetime 5 s, 15-degree water skip, radius 7.5, damage 0.50, kickback 1750 and 1.25 s fire plus 0.5 s reload. Light armour has 15 rounds and 0.66 health. Swept segment impacts include terrain, structures, pads and the river. Eye origin, damage falloff, knockback, impact damage, water interactions and respawn delay are provisional.
- weapon_disc.dts is version 23 with 590 decoded first-detail triangles. The viewer uses the original model, six dcase frames, reticle, HUD graphics, muzzle texture and 28 disc explosion frames. Layout, weapon placement, recoil, spin and reload are approximations. Projectile and explosion rendering uses textured billboards. Native sequence playback and exact original HUD layout remain outstanding.
- native/player.h uses AVAudioPlayer for 11 local clips. Jet and death WAVs required in-memory IMA ADPCM decoding in src/audio.rs. AVAudioPlayer opened the resulting PCM and all other clips in an isolated probe. No spatial audio or material-specific footstep switching yet.
- Passed 26 synthetic tests, one installer integration test covering both maps, formatting, strict Clippy, native syntax and release build. Both launches stopped at the unavailable Metal device. Next verify live shaders, HUD, weapon alignment and audio on desktop, then compare original weapon animation timing and blast traces.

- Alistair confirmed disc jumping feels close and sounds are good. The stock obscured the right side of the first-person spinfusor. A CPU projection of the supplied mesh confirmed both housings and rails are visible at rest, full recoil and reload with the revised pose. The flash shares the model projection using the muzzle node position. Formatting, strict Clippy, 26 synthetic tests, local installer test and release build passed. Next check the revised pose and flash in live Metal on the desktop.

### Three offline weapons — 17 December 2026

Alistair preferred the updated spinfusor framing. Keep that pose and the current movement values. Run ./target/release/tribes view raindance, press P, and use 1 for spinfusor, 2 for chaingun and 3 for grenade launcher. Hold left mouse to fire. R refills all three. Selection takes 0.5 seconds. Switching preserves ammo, ongoing cooldowns and shots in flight.

- Base scripts/weapons/chaingun.cs and grenadeLauncher.cs plus scripts/player.cs supply light ammo 100 and 10. Chaingun uses 0.5 s spin-up, 0.15 s fire interval, 1 s spin-down, 425/100 dry/wet speeds, full velocity inheritance and 0.008 spread. Grenades use speed 47, half inheritance, elasticity 0.35, friction 0.2, arming after 1 s, 0.4 s fire plus 0.5 s reload, damage 0.40, radius 15 and kickback 1500. Provisional gravity 20, 10 s out-of-map timeout, spread distribution, water speed transitions and blast response. No targets for bullet damage yet.
- src/shape.rs packs three supplied first-detail weapon meshes (590, 352, 527 triangles). The viewer uses 10 HUD images and 23 audio clips. Barrel motion, recoil, muzzle positions, tracers and grenade sprites are approximate. New effects use instanced quads. Combat and input remain offline.
- Passed cargo fmt --check, cargo test (30 synthetic), cargo test --test local -- --ignored (both maps), cargo clippy --all-targets -- -D warnings and cargo build --release. Both release launches reached Metal device creation. Sandbox has no GPU and standalone Metal compiler component is missing. No multiplayer verification.

Alistair confirmed the chaingun and grenade launcher on desktop. Next add damageable offline targets for projectile and blast tests.
