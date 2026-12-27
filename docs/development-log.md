# Tribes development log

Entries are chronological. Earlier plans, setup notes and results reflect the project at the time. Start at the end for the latest handoff. See [AGENTS.md](../AGENTS.md) for current instructions.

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

### TorqueScript feasibility — 17 December 2026

Alistair prefers a native Rust interpreter. Investigate script-driven configuration before adding targets. No gameplay values or runtime dependencies changed. This worktree's ignored original symlink points to ../../tribes_old/original because ../original was absent.

- Run `cargo run --release --example scripts` for the survey or append `-- --details` for the index. Inventory::visit_scripts uses the existing archive checks. src/script.rs scans all 290 base .cs files, indexes 1,494 datablocks across 49 classes (63 inherited) and evaluates constant arithmetic using f64. It keeps symbolic indexes as text, follows parent links and rejects ambiguous lookups. Six names repeat. Of 15,883 direct field keys, 200 values remain expressions. Bare symbols are recorded without binding. This is a declaration evaluator. It skips function execution and cannot establish runtime overrides or numeric semantics.
- The token survey found 3,789 distinct function names, 18 package names, 1,377 global names, and 230 exec sites in 37 files, including 10 dynamic sites. Of 2,293 call names, 811 have no script function with the same final name. These are candidates for native bindings. Static name matching cannot resolve dispatch. In source order server.cs references damageTypes.cs before player.cs and weapons.cs. Actual execution depends on control flow.
- [KorkScript](https://github.com/jamesu/korkscript/tree/911ee135333aa94e47c16154c011718336afbca1) built on arm64, including its optional static library. With a separate checkout at that revision, run `cmake -S "$K" -B "$K/build" -DCMAKE_BUILD_TYPE=Release -DKS_BUILD_MODE=static`, `cmake --build "$K/build" --target csprintast -j4`, then `cargo run --release --example kork -- "$K/build/csprintast"`. The comparison runs one process per file, checks stdout as well as exit status, and exits nonzero on diagnostics or mismatches. Only use a trusted local tool. It receives original source via a seekable temporary file unlinked before writing.
- Stock csprintast accepted 257 files. In the temporary checkout /tmp/tribes-kork-eval only, simpleParser.h accepted a colon and parent identifier after the datablock closing parenthesis (20 files), and simpleLexer.h used stoul then an int cast for hex literals (11 stoi aborts). That reached 288. Restricting the digit-after-sigil error to dollar signs allowed ChatGui.cs modulo without spaces. All 289 accepted files matched Rust's per-file datablock counts, covering all 1,494 declarations. server.cs line 1910 has a negation and assignment with unclear precedence. Verify original semantics before changing it. Neither implementation executed the game scripts. Counts do not validate expression values or runtime behaviour.
- Formatting, strict Clippy, 34 synthetic tests, both ignored local tests and release build passed. Next resolve script globals, load order and typed armour/weapon settings in Rust. Compare against existing traces before replacing constants. Keep KorkScript as an optional cross-check. No Metal or multiplayer testing in this pass.

### Script-driven offline settings — 17 December 2026

The viewer now uses Inventory::load_game. During the existing installer scan it collects seven scripts. src/script/load.rs evaluates scalar global assignments, constant arithmetic, numeric field indexes and datablocks. It follows selected literal exec calls from CreateServer in server.cs to damageTypes.cs, player.cs and weapons.cs, then the chaingun, disc and grenade launcher scripts in source order. The separate survey example still indexes all files independently. No package activation, dynamic exec, arbitrary functions, conditional evaluation or mod overrides. Required settings fail on missing, ambiguous or invalid values.

- src/settings.rs builds typed settings once, follows image ammo and projectile references and looks up state timeouts by state name. Movement, combat, resets and HUD fractions use these settings. The previous tuning survives as a test-only fixture. The base server script sets $DefaultGravity to -20. Its original native integration is unverified. The 8 ms step, 32 ms energy interval, takeoff steering, collision response, weapon logic, grenade safety timeout and blast falloff remain prototype choices.
- In-memory edits to light armour capacity, disc ammo, fire timeout and projectile velocity changed the simulation and survived reset. A zero mass was rejected. The original settings matched the test fixture. A one-off before/after trace comparison matched eye position, velocity, energy and health on all 360 frames per map at 60 FPS. This establishes parity with our previous prototype only.
- Passed cargo fmt --check, strict Clippy, cargo test (36 portable tests), cargo test -- --ignored --test-threads=1 (four installer tests including the settings fixture), release build and survey. Live HUD rendering and networking unverified. Next investigate executing a weapon callback and resolving its native calls before replacing the provisional firing logic.

### First interpreted firing callback — 17 December 2026

The ordered loader now includes scripts/projectiles.cs (eight files total). All three Fire states resolve stateScript through the image name, className and native datablock class to ShapeBaseImageData::onFire. src/script/function.rs parses this bounded subset into a statement tree at load. src/fire.rs interprets it on each shot. The separate TR2 package stays inactive.

- The offline path provides one uncloaked on-foot player, slot zero, no client, eye as muzzle, no prior projectile deletion and ammo-fed weapons. It supports locals, field paths, conditionals, early returns, numeric expressions, string concatenation, selected calls, projectile creation, MissionCleanup registration and inventory deduction. Unsupported active native calls fail. Commit the shot and ammo together only after successful return. Rust still controls trigger, state timing, projectile physics and damage. General object dispatch, scheduling, energy weapons, cloaking and vehicles are outstanding.
- The chaingun now uses the script's three random Euler angles in place of the earlier cone. The deterministic generator and X/Y/Z rotation convention are provisional. Validate against original fire traces. Disc and grenade directions were unchanged in callback tests.
- Passed cargo fmt --check, strict Clippy, 40 portable tests, five local installer tests and release build. In-memory changes to the real callback deducted two rounds per shot, including after reset. Tests covered repeated fire for each actual callback, early returns, unsupported calls and a full shot pool. No desktop or server check. Next trace the image state transitions and replace the native weapon-specific sequencing with a shared state machine.

### Script-driven weapon states — 17 December 2026

src/image_state.rs resolves each of the three image tables to indexed states at startup. The shared runner follows ammo, loaded, trigger and timeout transitions, stateFire, stateScript, stateSpinThread, stateWaitForTimeout and stateAllowImageChange. The fire slot selects the interpreted callback. Missing targets, unsupported transitions and instantaneous cycles fail loading. Current support assumes one timed firing state, up to 32 slots, no inherited image tables and Ready, Reload and DryFire naming for initial placement and feedback. Sound clips and model animations remain native.

- Spawn starts with the disc ready. Switching starts at slot zero. While changes are locked the most recent selection queues and releases the old trigger. Selecting the equipped weapon cancels the queue. Disc and grenade firing and reload now delay a switch. Held empty fire repeats at the scripted dry-fire interval. Chaingun spinup is interruptible, normal spindown lasts 1 s and empty spindown lasts 0.5 s.
- Provisional defaults for omitted wait and allow-change flags are true. Ammo conditions precede loaded, trigger and timeout. Stocked weapons count as loaded. An 8 ms step carries leftover time across states up to firing, with at most one shot per step. Verify transition priorities, release timing and switching against original gameplay.
- Passed cargo fmt --check, strict Clippy, 42 portable tests, six installer tests and release build. Actual tables tested queued switching with live shots, spin interruption, repeated trigger during spindown and empty handling. Synthetic edits changed the trigger destination and firing delay. Desktop feel, sounds and networking unverified. Next use this foundation for offline targets and script-driven damage handling.

### Offline armour targets — 17 December 2026

Alistair confirmed weapon switching and responsiveness. Keep that sequencing. In player mode aim at open ground within 180 m and press T for light (cyan), Y for medium (amber) or U for heavy (red). Up to 12 stationary practice boxes show health and flash on hits. The bottom label reports the last target hit and remaining count. X clears the range. R and respawn restore targets along with the player. Re-entering player mode starts a new range.

- src/targets.rs uses the armour boundingBox, maxDamage and inherited damageScale indexed by projectile damage type. Light, medium and heavy health are 0.66, 1.1 and 1.32. Chaingun direct damage 0.0825 uses a provisional collision modifier of one. Disc and grenade blasts evaluate the %amount expression from RadiusExplosion in scripts/projectiles.cs. Rust approximates distance using the closest box point and coverage with one ray to the center. Full player damage callbacks, shields, movement, pushback, player-to-target collision and character models remain outstanding. Existing player self-damage and disc jumping are unchanged.
- Swept projectile tests cover priority against terrain and walls, underwater segments, grenade bounce before arming and blast occlusion. The 46 portable tests and seven installer tests passed, including two disc hits, destruction, reset and clear on both maps. Formatting, strict Clippy, native syntax and release build passed. A standalone windowless Metal probe compiled the shader library and practice pipeline on the M1 Pro outside the sandbox. Live visuals and controls still need a desktop check. Next investigate animated armour models and dedicated hit volumes.

### Animated armour targets — 17 December 2026

T, Y and U now place the original light, medium and heavy male armour with looping standing animation. They face the placement eye and retain the same stationary hitboxes, damage logic and controls. H switches between models and solid practice boxes for hitbox comparison. Health markers retain the cyan, amber and red class colours. No mounted weapon, locomotion, hit reactions, death animation or AI yet.

- The ordered loader now reads the three male TSShapeConstructor scripts from player.cs. Resolve shapeFile to baseShape, then find the sequence labelled root. DTS 23 first detail has rigid node-local parts, 32/32/36 bones and 1616/1637/1591 triangles. src/shape/armour.rs maps DSQ 22 node names to the contiguous DTS name list starting with Bip01 Pelvis. Rotation and translation channels are node-major, identified by separate 32-bit masks. The three clips contain 13/20/13 frames over about 1.367 s each. Current decoder accepts this Root layout only. Metal interpolates composed bone rotations and translations between frames. Exact interpolation and loop timing remain provisional.
- The supplied 256-square base skin PNGs need straight RGB, including at zero alpha. Native ImageIO provider bytes preserve those colours. The usual premultiplied path produced almost black models. The auxiliary channel's intended use remains unverified.
- Passed formatting, strict Clippy, native syntax checks, 47 portable tests, eight installer tests and release build. Tests cover DSQ truncation, bone composition, animated poses and bounds. A temporary offscreen Metal probe on the M1 Pro rendered the three models with the actual mesh, poses and skins. The corrected still was inspected. Live motion and alignment on terrain need a desktop check. Next inspect Mount0 weapon attachment and movement sequences before moving target work.

### Moving practice targets and weapon mounts — 18 December 2026

In player mode use T/Y/U on open ground for light/medium/heavy. M cycles Still (default), Walk and Run for the whole range. H switches to hitboxes. R returns targets to their placement points, restores health and keeps the mode. X clears the range.

- The script constructor label run resolves to Forward. No separate walk label was found. Both moving modes use the same DSQ 22 loop. Light, medium and heavy have 11/13/13 frames and ground translations of about 4.020/4.028/3.518 per cycle. Drive phase with horizontal distance and a stable offset per placement. Footfall triggers aren't played yet.
- Transform each weapon mesh by its inverse Mountpoint and bind it to Mount0 on the animated skeleton. The practice assignments are light with disc, medium with chaingun and heavy with grenade launcher. Weapons are visual only.
- Practice speeds of 2.5 and 7 units/s, lanes extending 8 units either side of placement and 0.3 s pauses are offline choices. Targets move across the placement sightline, checking support and forward clearance each simulation step. Shots test the current box. No target avoidance, interpolation between movement modes or return fire.
- Offscreen Metal on the M1 Pro rendered all three equipped idle and running poses. Formatting, strict Clippy, native syntax, 49 portable tests, eight local installer tests including movement on Raindance and Titan, and release build passed. Check stride, turning and terrain contact live next. Then investigate scripted firing callbacks for returning fire.

Alistair confirmed live target movement looks good. Preserve the current movement settings. For optional return fire, reuse the existing image graphs and ShapeBaseImageData::onFire bindings. Combat::spawn currently updates player ammo, seed, previous shot and lighting. Separate that state per shooter before sharing the projectile pool. Shots need an owner so they can leave the firing target and hit the player. Keep stationary and moving practice available without incoming fire.

### Optional return fire — 18 December 2026

In player mode J toggles return fire independently of M. The range starts safe. J off removes incoming projectiles immediately and pauses target weapon state. It leaves player shots alone. X clears the range. R resets and refills both sides, preserving the mode. Automatic respawn disables return fire to allow repositioning.

- Each placed target has a stable index until clear. Its image cursor, armour-specific max[ammo], seed and previous projectile are independent. Targets and player use the same interpreted onFire and image graphs. The pool reserves the last free slot for the player. Incoming shots skip the owner and sweep the light armour player box. Explosions can still hurt the shooter. Incoming blast damage uses the same RadiusExplosion amount expression and coverage checks as target damage. Player self-damage and disc jumping are unchanged.
- Rust supplies the practice behaviour. Aim at the current player center within 180 units with clear sight. Grenades use a low arc and can bounce before arming. No prediction or AI navigation. Approximate launch origin above the box center. Stationary shooters turn toward the player. Moving targets keep their forward animation and can shoot sideways. Individual firing sounds use separate audio players, distance attenuation and the nearest report per weapon per frame.
- Passed 54 portable and nine installer tests, formatting, strict Clippy, native syntax and release build. Simulated return fire on Raindance and Titan. All three original weapon callbacks damaged the player in a controlled range. Tests also cover thin walls, disabled and dead shooters, moving velocity inheritance, independent ammo, cancelling shots and respawn.
- Desktop review pending. Try J with one light or medium at 20–30 m, then heavy at about 60 m. Check J off mid-flight, M while armed, audio balance and HUD width. Next investigate upper-body aim and muzzle transforms while running. No multiplayer testing.

### Armed movement and muzzle alignment — 18 December 2026

Alistair confirmed the preceding return-fire build looked good. Keep J and M independent, preserve player handling and leave return fire off by default.

- The three TSShapeConstructor scripts map look to Lookde. DSQ 22 flags 40 and the neutral sixth of 11 keys support treating these tracks as additive over the first Root pose. Select pitch by measured Mount0 elevation. The spine subtree follows the aimed pose, translated with the moving pelvis. The legs use the dominant local velocity axis to choose forward, back or side, reversing the negative-X side cycle for rightward motion. The medium side clip internally says Back, but its script label and ground travel both identify it as side.
- Simulation::set_target_armour installs CPU tracks from the equipped models. The viewer does this before placement. Each visible armed shooter passes one sampled pose to Metal. Rust transforms Muzzlepoint through the inverse weapon Mountpoint and animated Mount0, refines aim twice, and supplies the resulting tip to onFire. Check both the path to the muzzle and the target line to prevent shots through cover. Simulations without those tracks retain the simple launch origin.
- Passed cargo fmt --check, native syntax with warnings as errors, strict Clippy, 54 portable tests, ten local tests, release build and git diff --check. Both maps registered incoming damage. A moving shot test checks the published pose against launch position for all three weapons and a narrow obstruction beside the chest ray. Offscreen M1 Pro Metal renders of moving Raindance poses were inspected from two angles.
- Live timing remains unverified. Review J plus M for stride cadence, especially heavy armour, turns and changes of direction. Clip transitions currently switch immediately. Next consider smoothing those transitions and adding muzzle flashes tied to the sampled weapon tips. No multiplayer changes.

### Independent torso yaw — 18 December 2026

Alistair spotted a whole-model snap on the medium target. The preceding implementation applied horizontal aim to the complete model and sampled only pitch from Lookde. It now rotates the spine descendants and mounted weapon about the moving pelvis. Feet favour the lane, using the back clip on reversals. A provisional 70 degree twist limit allows hip follow-through. The hip and aim limits are 220 and 320 degrees/s, with a 0.20 s blend. These are practice tuning choices. Only the second muzzle pass commits the turn. Withhold fire until aligned and ease out of aim on loss of sight or J off.

Passed 55 portable and ten installer tests, formatting, strict Clippy, native syntax, release build and diff checks. Tests cover angle wrapping, lane reversal, unchanged lower-body transforms for a 70 degree twist, moving shots and loss of sight. Fixed-angle offscreen Metal previews of the medium target showed the turn over 0.4 s. The measured hip turn was about 25 degrees in this Raindance example. Live cadence and direction changes remain unverified.

Alistair reported that the revised torso turn looks better on desktop. Keep the current turn limits and blend as the baseline.

### Target muzzle flashes — 18 December 2026

- J return fire now emits a depth-tested additive flash only after a successful scripted shot. The flash follows the animated Muzzlepoint while fading. J off, X and reset clear it. It has separate storage from the projectile and explosion slots. Existing torso tuning, weapon timing and first-person effects are unchanged.
- ChaingunImage.stateSequenceRandomFlash[4] is true. The image graph reads the flag at the resolved Fire slot. Vary rotation with the returned seed without advancing projectile spread. Weapon texture layer 39 is the supplied chg_fmzl front flash. The disc uses disc_muzzle. The grenade uses a warm-tinted approximation. Flash sizes and 60 ms chaingun / 100 ms other fades are provisional. No dynamic illumination.
- 56 portable and ten installer tests passed along with formatting, strict Clippy, native syntax, release build and git diff --check. Tests cover flash start, expiry, cancellation and attachment while moving. Checked front and side offscreen Metal renders on M1 Pro. Live visibility and cadence at practice distances remain unverified. Next investigate the original weapon Fire and Reload sequences, including chaingun spin and flash visibility tracks.

Alistair confirmed the flashes generally looked good, then recalled that the grenade launcher was dark and hard to see. Preserve the disc and chaingun flashes.

### Grenade launcher flash correction — 18 December 2026

The warm grenade muzzle sprite was an approximation. GrenadeLauncherImage has no flash or light setting in its Fire state. The launcher DTS has one skin, a Muzzlepoint and an 11-frame Fire sequence with a translation mask for DumFire. BasicGrenade references grey smoke. Shared onFire sets lightStart, so these observations alone cannot establish all native lighting behaviour.

Weapon::muzzle_flash now suppresses the added sprite for player and target grenade launchers. Projectile and explosion visuals are unchanged. Passed 57 portable tests, ten local tests, formatting, strict Clippy, native syntax and release build. No live comparison with the original. Next check grenade_projectile.dts and the smoke emitter against the current bright projectile sprite.

### Grenade projectile and smoke — 18 December 2026

- BasicGrenade.projectileShapeName selects grenade_projectile.dts. This is DTS 18 with a different layout from the weapon models. src/shape/grenade.rs handles the observed first detail only. The 82 points and 117 indices across 21 strips produce 64 nondegenerate triangles. The 32-square skin shows a dark casing and orange band. Metal interpolates the 21 spin keys over about 0.7 s. Orientation and spin phase remain approximate. Live grenades no longer use the enlarged additive sprite. Explosion effects and launcher flash behaviour are unchanged.
- The script supplies baseEmitter, particle, particleTest texture, period, speed, angle, spin, gravity coefficient, inheritance, lifetime and colour and size curves. src/trail.rs uses independent cosmetic randomness and a 2048-puff cap. Assume emitterDelay -1 means no additional delay. Emit along dry flight segments and fade near the camera. Native timing, opacity, depth ordering and direction distribution are provisional. No underwater bubble trail.
- Passed formatting, strict Clippy, native syntax, 59 portable and 12 local tests, release build and git diff --check. Tests cover malformed geometry, script selection, emission, cleanup, unchanged flight and impact with smoke on and off. Inspected close, side and approximate player views using offscreen Metal on the M1 Pro. No live original comparison. Check smoke density and readability while moving before tuning. Next investigate launcher Fire and Reload node animation.

### Grenade launcher Fire and Reload — 18 December 2026

- src/shape/launcher.rs reads the two embedded DTS 23 sequences for weapon_grenade_launcher.dts. Fire has 11 DumFire translations over about 0.333 s. Reload has 13 frames over 0.400 s with rotations on DumReload and Gn_loader65, loader translation and object 9 frame indices 1–13. The loader mesh has 122 vertices per frame, including a separate rest frame. Metal applies the vertex and normal changes before the joint transforms in model or hand space. Muzzlepoint stays on Start.
- The image graph reads stateSequence and maps each non-looping clip across its scripted state duration (0.4 and 0.5 s). This timing is provisional. Keep the current firing cadence, recoil and equip behaviour. The launcher no longer uses the generic downward reload movement. Both first-person and heavy target weapons animate. Empty target weapon graphs can complete their final cycle.
- Passed formatting, strict Clippy, native syntax, 60 portable and 14 installer tests, release build and diff check. Offscreen Metal renders on M1 Pro sampled rest, firing and reload for both views. Check live motion, especially the end of reload and transitions to queued weapons. Next investigate the chaingun Spin and Fire_Vis tracks while preserving the approved muzzle flash appearance.

### Heavy mortar in the offline range — 18 December 2026

- Alistair approved the grenade launcher animation. In player mode press 4 for the mortar. The range borrows HeavyMaleHumanArmor's 10 rounds while retaining the current light player movement, health and other weapons. Heavy practice targets still use their grenade launchers. R restores ammo.
- The ordered loader follows weapons.cs into mortar.cs. MortarImage::onFire lives in projectiles.cs. src/fire.rs recognizes the exact forwarding wrapper calling Parent::onFire with unchanged arguments followed by AIGrenadeThrown on the result. The parent script creates the projectile and consumes ammo. No AI listener runs offline. Activation takes 0.5 s, Fire 0.8 s and Reload 2 s. MortarShot supplies speed 63.7, inheritance 0.5, elasticity 0.15, friction 0.4, arming delay 2 s, radius 20, damage 1, kick 2500 and underwater sound depth 10. Target damage scales are 1.3, 1 and 0.7.
- The 508-triangle weapon has one DTS 23 Recoil clip with 34 frames, 306 rotation keys and 340 translations. Model-space joint changes follow the scripted Fire phase. The authored clip lasts about 1.133 s. Playback rate, whole-weapon motion and reload dip are estimates. The legacy DTS 18 projectile combines WOBBLE and SPIN. Its own smoke emitter uses bigSmoke. The supplied reticle is ret_mortor.png. Seven sounds include a distance-attenuated loop for the nearest round. Impacts use 28 mort000 frames on a billboard.
- Retain provisional ballistic gravity and the 10 s out-of-map timeout. Drag, dynamic light, bubbles, shockwave, sub-explosions and camera shake remain outstanding. Check the arc and blast against reference footage before refining those effects. Offscreen Metal on M1 Pro sampled rest, recoil and reload, plus the shell, smoke and impact. Live controls and audio still need desktop review. Multiplayer remains unverified.
- Passed cargo fmt --check, strict Clippy, native syntax, 62 portable tests, 15 local installer tests, release build and git diff --check.
- Pulled the first-person mortar 0.10 units toward the camera after desktop feedback. Offscreen Metal checked rest, recoil and reload. Pending live review.
- Moved the mortar another 0.35 units toward the camera on request. The first-person depth offset is now -0.17. The muzzle remains visible in offscreen rest, recoil and reload samples.
- Alistair approved the revised mortar framing. The mortar blast now lasts 0.90 s instead of sharing the 0.56 s disc timing. Settings reads the 28-frame DTS 22 clip duration and the middle sub-explosion's scripted playSpeed for the single billboard. Impact effects carry their duration to Metal. This still omits the staggered extra layers. Offscreen renders at 0.27, 0.58 and 0.72 s showed the green blast expanding and fading. A simulation regression checks expiry and a single impact event. Live timing needs review.

### Mortar terrain shockwave — 18 December 2026

- Alistair approved the longer green blast. Keep its 0.90 s timing and the current weapon framing. MortarExplosion references MortarShockwave. Its separate 500 ms green ring uses 32 segments and 6 rows, velocity 15, acceleration 20, width 6 and height 1. Settings reads the motion, geometry, texture paths and colour curve from the supplied script. Metal samples shockwave4 and gradient and follows the terrain triangle split. No change to damage or knockback.
- The wave profile, additive blending and 0.1-unit ground proximity check are approximations. The shader skips terrain holes and submerged impact centres. Offscreen Metal samples showed the ring on level and sloping ground and no ring five units above ground. Check the combined blast and wave live, especially near water and buildings. Next inspect the scripted lingering smoke and crescent particles.
- Passed formatting, strict Clippy, native syntax, 62 portable tests, 15 local installer tests, release build and diff check.

### Mortar impact smoke and crescents — 18 December 2026

- MortarExplosion emitter slots 0 and 1 reference MortarExplosionSmokeEmitter and MortarCrescentEmitter. The supplied scripts specify grey smoke and green oriented streaks. No solid debris was added. The smoke's second textureName assignment resolves to special/Smoke/bigSmoke. The crescent uses special/crescent3. Both textures come from the local installer.
- src/trail.rs schedules bounded particle bursts on impact with separate cosmetic random streams. The smoke emits 50 puffs over 500 ms with four colour and size keys. Eight additive crescents emit over 200 ms and live for 600 ms each. Particles expire independently of impact slots. Deep underwater impacts skip both emitters. Existing blast timing, shockwave and damage are unchanged.
- Impact-normal emission, drag integration (including treating the supplied dragCoeffiecient spelling as drag), gravity scaling and camera-plane orientation remain approximations. Offscreen Metal used a simulated Raindance impact sampled at 288, 560 and 1040 ms with a flat preview surface. At 1040 ms only drifting smoke remained. Review contrast and coverage live, especially near walls. Next inspect underwater bubble and spark emitters.
- Passed formatting, strict Clippy, native syntax, 63 portable tests, 16 local installer tests, release build and diff check.

### Submerged mortar impacts — 18 December 2026

- The maximum sampled Raindance river depth is about 0.83, below MortarShot.depthTolerance of 10. Titan has no water block. Optional ./target/release/tribes view raindance --deep-water raises the river surface 16 units in memory for practice only. From the default starting location press P then 4, keep the starting heading, aim up about 45 degrees and fire. Look back down at the river. The normal launch is unchanged.
- The deep-water flag now travels with each impact. UnderwaterMortarExplosion uses disc_explosion.dts (legacy version 18, 28 frames, about 0.90 s at base speed). Its middle sub-explosion gives 1.20 s at playSpeed 0.75. The blue terrain wave runs 0.90 s. The script gives the spark emitter 100 ms and omits the bubble emitter duration. Provisionally bound bubble emission to the wave lifetime. Particle centres are culled at the surface and outside the water block. The wet effects render before water blending. Damage and knockback are unchanged.
- Passed formatting, strict Clippy, native syntax, 64 portable and 16 installer tests, release build and diff check. The same simulated 45-degree launch triggered different effects on the original and raised river. Offscreen Metal previewed a submerged impact with blue sparks, wave and rising bubbles. Live water compositing and audio still need desktop verification. Next investigate projectile entry splashes and submerged flight trails.

### Archipelago — 18 December 2026

- Run ./target/release/tribes view archipelago and press P then 4. Fire once without moving or changing aim. The chosen dry overlook at (0, -288, 250) gives a submerged impact about 44 units below the surface after roughly three seconds. No --deep-water override needed.
- The supplied version 2 terrain uses the same height, material and weight layout as the supported version 3 maps. Loaded 71 terrain holes, 25 interiors, 46 static shapes and 10 landmarks. For missing station transforms, follow station.cs and interpret pad slot 0 as the vehicle_pad.dts Mount0 node. The composed positions still need visual comparison with the original.
- OceanWater covers 2048 by 2048 at Z 160.2 with opacity 0.4. Archipelago omits textureSize, so BlueWater defaults to a 32-unit repeat based on Raindance, Lakefront and Starfallen. Use the mission's second fog volume colour and 50-unit distance for approximate exponential attenuation of submerged scenery. Rebind the sky texture before drawing water after practice armour. No swimming physics added.
- Passed 64 portable and 17 installer tests, formatting, strict Clippy, native syntax, release build and diff check. Offscreen Metal verified the overview and submerged mortar blast from the starting pose. Live play remains unverified. Next investigate projectile entry splashes and submerged flight trails.

### Dangerous Crossing — 18 December 2026

- Run ./target/release/tribes view dangerouscrossing. The viewer also accepts "Dangerous Crossing" and dangerouscrossing_nef. The chosen southeast overlook faces along the bridge. Press P and hold W to reach the central ridge. Free-camera R restores the map heading and position.
- DangerousCrossing_nef.mis uses version 3 terrain, nef_5.dml, fog 220–420 and no water. Loaded 18 interiors and 178 static shapes. Two six-piece spans cross the valleys on either side of the ridge. L labels both flag bunkers and all four bridge ends. The original mission is CTF. Flags, turrets and match logic remain outside this offline map pass.
- Passed 64 portable and 18 installer tests including a 14-second simulated run over the southeast span, formatting, strict Clippy, native syntax, release build and diff check. Offscreen Metal verified the overlook and first-person view. The sandbox lacks a Metal device for the interactive window. Next check the northwest span and both base approaches in live play.

### Mortar water entry and submerged flight — 18 December 2026

- On Archipelago press P then 4 and fire from the default pose. The green trail reaches the surface about 85 units ahead. Watch for a small splash, then a bubble trail leading to the submerged explosion. The smoke partly obscures the splash viewed along the trajectory.
- Resolve MortarShot.splash and bubbleEmitter through the Rust script definitions. Split trail emission at the swept water crossing before any solid hit. Downward entry emits four 10-segment rings and 25 droplets. The submerged trail uses the 9 ms emitter with rising bubbles clipped at the surface. Draw the submerged mortar and bubbles before the water pass, then spray and rings. No changes to trajectory or damage.
- The expanding spray geometry, angle convention and particle drag are approximations. Offscreen Metal checked entry from the starting pose and close up from the side. Live timing and matching the original renderer remain unverified. Passed formatting, strict Clippy, native syntax, 65 portable and 18 installer tests, release build and diff check. The Archipelago test verifies crossing position, particle counts and expiry. Next compare the other projectiles' script references before extending the effects to them.

### Water entry for all four weapons — 18 December 2026

- In Archipelago press P. Aim about 11 degrees down for a skipping disc, or more than 15 degrees down for a surface explosion. Try holding the chaingun on the water and firing the grenade launcher from the default pitch.
- Each projectile resolves its own splash through the Rust script loader. Added scripts/weapons/blaster.cs to the selected exec list because GrenadeSplash references BlasterSplashEmitter. A downward disc contact emits one ring (ejectionFreq 0.0001 interpreted as Hz with an immediate first ring), 100 droplets and 50 mist particles. The chaingun has four rings per entry and no bubble emitter. Grenades use five rings and smaller bubbles every 5 ms. Treat BasicGrenade.bubbleEmitTime as one second from each entry. Mist uses alpha blending to avoid white clipping. These interpretations need comparison with the original.
- Existing ballistics, skips and damage are unchanged. Underwater projectiles and non-mortar impacts now render before water blending. The dedicated underwater grenade explosion is still outstanding. Next inspect UnderwaterGrenadeExplosion and compare it with the mortar effects.
- Passed formatting, strict Clippy, native syntax, 65 portable and 19 installer tests, release build and diff check. Tests cover simultaneous weapon entries, exact tick boundaries, solid cover, bubble cutoff and cleanup. Offscreen Metal checked the three new splashes from the side. Interactive play remains unverified.

### Submerged grenade launcher impacts — 19 December 2026

- Launch ./target/release/tribes view archipelago, press P then 3 and fire from the default pose. The submerged blast appears about three seconds later below the crosshair. Dry grenade hits, damage, knockback, projectile motion and the existing underwater sound event are unchanged.
- Resolve BasicGrenade.underwaterExplosion and all four emitter links in script order. UnderwaterGrenadeExplosion has no explosion shape. Replace the orange billboard underwater with dust, smoke, oriented sparks and bubbles, clipping particle centres to the water volume. The last smoke texture assignment resolves to special/Smoke/smoke_001. Bubble emission ends provisionally with the longest sibling emitter at 250 ms. The blast uses the impact normal and approximate additive blending. No camera shake added.
- The Metal preview caught a fragment buffer collision. Keep camera data at slot 1 and the grenade texture layer at slot 2. Verified offscreen at 224, 496 and 920 ms including the above-water view. Passed 65 portable and 20 installer tests, formatting, strict Clippy, native syntax, release build and diff check. Tests cover dry, shallow and deep impacts, particle counts, clipping and expiry. Live play and audio remain unverified. Next investigate the corresponding land grenade emitters and debris.

### Land grenade explosion and debris — 19 December 2026

- On Raindance press P then 3 and fire once at the starting pitch. BasicGrenade.explosion resolves to GrenadeExplosion with three emitters and no explosion shape. Land impacts now use ground dust, darkening grey smoke, oriented bigspark particles and eight debris smoke trails. The old orange billboard is gone. Existing damage, sound, shell trajectory and underwater effects are unchanged.
- GrenadeDebris supplies a 0.30 ± 0.02 second lifetime, speed 26 ± 7, angles 10–50 degrees, one bounce, elasticity 0.4 and friction 0.2. It links GDebrisSmokeEmitter and supplies no visible shape or secondary explosion. Treat numBounces as one rebound before termination on the next contact. Use the contact normal and offline gravity. The 32 active debris paths share a bounded cosmetic particle pool, independent of gameplay. Collision uses swept world triangles. Exact original bounce semantics and appearance are unverified.
- Passed formatting, strict Clippy, native syntax, 66 portable tests, 20 installer tests, release build and diff check. Tested rebound against two surfaces, expiry, dry emitter counts and separation from submerged bursts. Offscreen Metal checked Raindance at 120, 336 and 784 ms and rechecked Archipelago underwater. Live play remains unverified. Next compare the script-defined chaingun impact effect with the current tracer hit sprite.

### Chaingun impact smoke, sparks and bullet marks — 19 December 2026

- On Dangerous Crossing press P then 2 and fire at nearby terrain or the bridge deck. ChaingunBullet.explosion resolves to ChaingunImpactSmoke and ChaingunSparkEmitter. The bullet hit sprite is retired and impacts no longer consume the eight blast slots. Existing shot spread, damage, sound and water entry remain unchanged.
- The six decalData references use special/bullethole1 through 6. ChaingunDecal2–6 inherit sizeX and sizeY of 0.05 from ChaingunDecal1. Approximate these as full dimensions. Place randomly rotated quads along the surface normal on fixed geometry only. They may extend over sharp edges. No lifetime was found in the scripts. Keep up to 128 per medium for 15 seconds with a two-second fade at the end. Cosmetic random state is independent of bullet spread.
- Passed 67 portable and 21 installer tests, formatting, strict Clippy, native syntax, release build and diff check. Tests cover mark bounds and expiry, inherited textures and dimensions, dry and submerged hits and target damage without static marks. Offscreen Metal checked grass and the Dangerous Crossing bridge deck, including a close-up after smoke cleared. Live scaling and original timing remain unverified. Next investigate ChaingunBullet tracer textures, colour expression and end-on cross settings.

### Script-driven chaingun tracers — 19 December 2026

- On Archipelago press P then 2 and fire about 18 degrees down toward the ocean. The interpreter now joins constant numbers and strings with @ after arithmetic. This resolves ChaingunBullet.tracerColor to (211/255, 215/255, 120/255, 0.75). The supplied tracer00 and tracercross images render in a separate Metal pass using the script's dimensions and additive blend selection.
- Grow each segment from its launch point, retaining up to 15 units of actual travel through speed changes. Stop at the swept impact and fade over a provisional 32 ms to show hits within one tick. Split submerged and dry fragments at the water plane. Treat tracerMinPixels as a minimum projected width and crossViewAng as an absolute cosine for both incoming and outgoing shots. These interpretations and live brightness need comparison with the original.
- Passed formatting, strict Clippy, native syntax, 69 portable and 21 installer tests, release build and diff check. Offscreen Metal checked outgoing, side and approaching views and a tracer spanning the Archipelago surface. No changes to firing cadence, damage or spread. Next trace the chaingun image's firing emitter and compare it with the current muzzle effect.

### Chaingun ejected casings — 19 December 2026

- ChaingunFireEmitter has a definition but no activating reference in the supplied scripts. Preserve the existing flash. The Fire slot enables stateEjectShell and ChaingunImage.casing references ShellDebris. Read its DTS 19 model weapon_chaingun_ammocasing.dts (16 triangles and one skin), ejection vector, offset, variance, velocity, spin and contact settings from the local data. Each successful player or practice chaingun shot ejects one cosmetic casing with a separate random stream.
- Run ./target/release/tribes view dangerouscrossing, press P then 2 and fire a burst on the bridge. Look down to the right. Casings spin, bounce and settle on the third contact, fading over the last quarter of the scripted three-second lifetime. The camera-relative exit transform, variance in degrees, inherited movement, centre sweeps, contact alignment and fade interval remain estimates. No player collisions or water drag.
- Offscreen Metal checked ejection, tumbling and settled casings on the bridge. Passed 69 portable and 22 installer tests, formatting, strict Clippy, native syntax, release build and diff check. Tests cover player and moving target launches, spin-up, empty fire, expiry and unchanged projectile paths and ammo. Live timing remains unverified. Next inspect the chaingun DTS Spin and Fire_Vis tracks for native animation playback.

### Chaingun barrel animation — 19 December 2026

- The local weapon_chaingun.dts Spin sequence has 120 frames over four seconds. Apply the DumSpin parent and Chg_boxBottom60 child keys to the cylinder and barrel parts in model and grip space. Each image cursor integrates its scripted spin speed independently. The previous fixed shader speed and pivot are gone. Assume looping playback at authored speed when fully spun up.
- Fire rotates DumMuzzleflashRotate and Fire_Vis controls four flash objects with visibility 0, 1, 1, 0 over 0.1 s. Keep the existing billboard flash and its timing. These separate tracks are not played.
- Passed 70 portable and 22 installer tests, formatting, strict Clippy, native syntax, release build and diff check. Checked first-person spin-up and firing in three offscreen Metal frames on Dangerous Crossing. Medium target poses were tested numerically. Live motion and original playback rate remain unverified. Next inspect the spinfusor's disc motion and reload tracks against its shader approximations.

### Spinfusor playback and opaque weapon skins — 19 December 2026

- weapon_disc.dts has four discSpin rotation keys over 0.266668 s and seven Reload keys over 0.200001 s. Neither moves the disc vertically. Sample the ready loop by time in the scripted image state and scale Reload to the script's 0.5 s timeout. The default Disc object is hidden. Its discSpin, Activation and Reload visibility keys are all on. Assume the script's Activated means Activation. Keep the disc hidden during Fire and when empty. First-person and practice weapons use model and grip transforms respectively. Existing camera, recoil and whole-weapon dip remain approximate.
- Read textures/skins/dcase00.ifl for six housing light frames held for 21,1,1,1,1,1 ticks. Use a shared 30 Hz simulation clock provisionally. Native playback rates, phase continuity and the activation alias need comparison with original gameplay.
- The four opaque 256-square weapon skins lose painted colour when alpha is premultiplied. Use the same straight RGBA path as armour. This restores the blue disc and the painted metal details. Removed the compensating mortar brightness multiplier. Sprites still use premultiplied decoding. Checked all four weapons in offscreen Metal on Dangerous Crossing and isolated the disc in a temporary overhead preview at ready, after firing and mid-reload. Normal first-person framing hides much of the disc. Target poses tested numerically. Next inspect DiscLoopSound and scripted state audio transitions.
- Passed 71 portable and 22 installer tests, formatting, strict Clippy, native syntax, release build and diff check.

### Scripted weapon audio — 19 December 2026

- The Rust loader follows CreateServer's exec of scripts/serverAudio.cs. Resolve each supported weapon image's stateSound through the referenced profile and description for WAV path, volume and isLooping. Inventory retains local audio/fx/weapons WAVs in memory. The current player image state selects the local voice. Independent impact, movement and mortar projectile sounds still have fixed bindings.
- DiscImage.Ready loops spinfusor_idle.wav and Activate uses blaster_activate.wav. Chaingun Fire loops across successive rounds. Grenade launcher Activate and Reload both use generic_switch.wav. Practice targets keep separate single-shot reports and provisional distance gain. Local gain multipliers remain estimates (0.24 for idle, 0.55 for other weapon sounds). Spatial mixing, audio effects and exact audible balance remain unverified.
- Passed 72 portable and 23 installer tests, formatting, strict Clippy, native syntax, release build and diff check. Tests include a modified DiscImage ready sound in memory, sparse state slots, silence on death, switching and firing. A muted offscreen AVAudioPlayer probe checked continuous playback, silence and resumption, firing, reloading, switching, and chaingun spin-down. To listen use P, fire a disc, hold fire with 2, release and switch back with 1. Next inspect the projectile and impact audio profiles and their distance settings.

### Projectile audio and distance — 19 December 2026

- Resolve the four projectile sound references and seven explosion soundProfile references via their AudioProfile and AudioDescription blocks. All flight loops use 5–20 units. Chaingun hits use 5–30, disc and grenade impacts 20–150, mortar blasts 50–250. Remote firing sounds use their own profiles. Gain is full through minDistance and silent at maxDistance. Linear interpolation, mix levels and one voice per clip using the loudest simultaneous source are provisional. No stereo positioning or occlusion yet.
- Flight follows active rounds independently of the equipped weapon. Impacts accumulate across simulation ticks until the next display update. A muted offscreen AVAudioPlayer check on Dangerous Crossing verified all eleven clips start, flight stops when inaudible, impact tails continue and a launched disc goes out of earshot. Raindance and Titan integration tests heard the approaching disc in simulation. The launch gain was 0.42 at 19.99 units and zero at 128.43 units respectively.
- Passed 73 portable and 23 installer tests, formatting, strict Clippy, native syntax, release build and diff check. An in-memory change to ProjectileLooping3d verified the volume and distance response. The live mix and original game's native rolloff remain unverified. Next add directional stereo to remote fire, flybys and impacts.

### Directional stereo — 19 December 2026

- Alistair confirmed the distance fade. Preserve the gain curve. PlayerView uses right = (cos yaw, -sin yaw, 0). Rust projects the source direction onto that axis, softening pan within one unit. The nearest projectile per weapon drives flight. The loudest audible hit or remote report per clip sets the one-shot position. Retain that world position while the tail plays so turning or moving changes pan without restarting it. Local image sounds stay centred.
- Passed 74 portable and 23 installer tests, formatting, strict Clippy, native syntax, release build and diff check. A muted AVAudioPlayer check verified pan on all four flight loops, seven impacts and three target reports. On Dangerous Crossing, turning 90 degrees left and right during a disc flight gave pan +1 and -1 at unchanged gain 0.949. Live stereo balance, exact original pan law and occlusion remain unverified. Next inspect scripted surface-specific footstep and landing sounds.
- Commit a864611 captured a shadowed projectile slot during development. Commit 5534f80 fixed the shadowed slot and was verified on origin/main. Alistair confirmed directional sound works.

### Footsteps, landing and water sounds — 19 December 2026

- src/settings/ground.rs follows LightMaleHumanArmor sound references in player.cs and reads literal addMaterialMapping sound IDs from the six supplied property maps using the Rust lexer. Soft, hard, metal and snow have separate landing and left/right foot clips. All four ski profiles point to ski_soft.wav. Keep the existing jet and ski playback, walking cadence and movement physics.
- Contact resolution records the surface that supplied the support normal. Estimate terrain by dominant layer at the triangle centroid, with soft as fallback. Unmapped structural surfaces default to metal. Retain the original offline landing threshold above 5. Use shallow steps through the supplied footstepSplashHeight of 0.35, wading to eye depth, and submerged steps beyond that. Use vertical speed at the feet for water crossings, with scripted entry thresholds 4, 10 and 20 and exit threshold 5. These depth and velocity interpretations are provisional. Underwater movement physics and bubbles are separate work.
- Run ./target/release/tribes view dangerouscrossing then P and W. The 14-second simulated bridge run changed from soft to metal and back to soft. A controlled shallow-water jump gave one exit and one easy entry with no dry landing. Muted AVAudioPlayer playback on the Mac verified all 14 step, four landing and four water crossing clips. Live balance and exact surface mapping remain unverified. Next inspect player splash emitters and how the existing water entry visuals can follow the player's movement.
- Passed 77 portable tests and 24 local installer tests, formatting, strict Clippy, native syntax, release build and diff check.

### Player water effects — 19 December 2026

- Follow LightMaleHumanArmor.splash and splashEmitter[0..2] through the Rust TorqueScript data. A downward entry emits PlayerSplash spray, mist and five expanding 15-segment rings. Moving at the surface emits droplets and foam. Below eye depth emit bubbles from mid-body. Reuse the existing weapon particle textures and keep separate simulation state. Movement physics and audio are unchanged.
- Provisional interpretations include splashVelocity 4 as total speed, splashAngle 67 measured from straight down, splashVelEpsilon 0.6 as the wake cutoff and splashFreqMod 300 as milliseconds of emission per unit travelled, capped at normal emitter speed. Fade player particles closer to the eye and soften mist at the waterline.
- Run ./target/release/tribes view archipelago then P and W at the starting heading. The simulation crossed the surface after about 2.75 seconds. A windowless Metal preview showed the splash and underwater trail looking back, with a clear forward view underwater. Live timing and original-game parity remain unverified. Next investigate scripted swimming and submerged jet settings while preserving dry movement.
- Passed 78 portable and 24 installer tests including shallow movement, idle expiry, Archipelago entry, bubble clipping and reset. Formatting, strict Clippy, Objective-C syntax, release build and diff check passed.

### Underwater movement — 19 December 2026

- LightMaleHumanArmor supplies underwater forward/back/side speeds 11/10/10, jet force divided by mass 39.315, vertical factor 1.5 and drain 0.6 per provisional 32 ms. The scripts name underwater footsteps and provide no separate swimming control. Keep bottom walking, sinking and jet ascent. Both jet sound fields use ArmorJetSound.
- Use the spare Environment.tile ZW lanes for mission density and viscosity. All 56 WaterBlocks scanned have both fields. Archipelago uses 1 and 5, Raindance 1 and 15. Provisional offline dynamics blend speeds and jet settings from feet to eye depth. Reduce gravity by immersed fraction times liquid/armour density ratio. Apply exponential damping from immersion, viscosity and armour drag before traction. Apply underwaterVertJetFactor to vertical thrust. Preserve dry physics. Original engine integration and live feel remain unverified.
- On Archipelago press P, hold W for four seconds, then release W and jet straight up. The release simulation entered at 2.75 seconds and cleared the surface at 5.02 seconds with 40.5 energy. Next follow waterBreathSound and check underwater audio transitions.
- Passed 81 portable and 24 installer tests, including altered script drain, Archipelago ascent, underwater traction, viscosity and energy transitions. Formatting, strict Clippy, native syntax, release build and diff check passed.

### Underwater breathing — 19 December 2026

- LightMaleHumanArmor.waterBreathSound resolves to WaterBreathMaleSound, fx/armor/breath_uw.wav and ClosestLooping3d (looping, volume 1). Use the simulated eye location for the local listener and preserve loop phase during brief crossings. The offline 120 ms fade and 0.24 local mix multiplier are estimates. Death and reset clear the gain. Wet and dry jets share ArmorJetSound and stay continuous. Alistair likes the shallow disc skip and underwater movement. Preserve both.
- A muted AVAudioPlayer preview on Archipelago recorded a single start at tick 355 and stop at tick 630 while moving forward for four seconds and then jetting. Separate checks covered simultaneous jet playback, death, silence and the shifted projectile and weapon sound slots. Passed 82 portable and 24 installer tests, formatting, strict Clippy, Objective-C syntax, release build and diff check. Live mix remains unverified. Next investigate WaterBlock.audioEnvironment and the Underwater room effect in scripts/serveraudio.cs.

### Mission underwater audio — 19 December 2026

- Three of 56 supplied WaterBlocks specify audioEnvironment = Underwater (Archipelago, Alcatraz and Damnation). Of the enabled maps only Archipelago requests it. Read AudioEnvironment useRoom, room and effectVolume from serveraudio.cs via the Rust interpreter and match the mission reference. Leave Raindance and untagged maps on AVAudioPlayer. Breathing remains independent of the room level.
- native/room.h uses a shared stereo AVAudioEngine mixer for tagged water maps. Approximate EAX UNDERWATER with a high shelf at 1 kHz and short room reverb after panning. At the scripted level of 0.6 this gives -18 dB shelf gain and 18% wet reverb. Blend with head immersion over 120 ms. Filter tuning and live game balance need a listening check. No change to disc skips, physics or map selection.
- Passed 82 portable and 24 installer tests, formatting, strict Clippy, native syntax, release build and diff check. Run the compile command in tests/room.m then /tmp/roomcheck outside the sandbox for offline stereo measurements. 200 Hz amplitudes 0.22–0.24, 5 kHz 0.021–0.027 underwater and 0.241 dry, with pan preserved and dry recovery. Muted desktop probes passed Archipelago entry/jet exit and Dangerous Crossing direct playback. Next investigate mission interior audioEnvironment references and listener containment before applying room effects indoors.

### Captured mouse firing — 19 December 2026

- Alistair reported weapons appearing to stop firing. Direct mouse handlers still produced shots. AppKit relative capture previously left the hidden pointer wherever it had been, potentially outside the window. Center the pointer during capture, restore it when returning to flight in the focused window, and route left and right button events directly to Landscape while playing with key focus and capture. No changes to weapon scripts or timings.
- A muted, hidden AppKit harness with simulated key focus and capture sent mouse down/up through GameWindow on Archipelago, Dangerous Crossing, Raindance and Titan. A short tap and three held bursts consumed 1 disc, 4 bullets, 2 grenades and 1 mortar on each map, with fire events, effects and active sound voices. Physical pointer capture and the exact cause of the report remain unverified. Retest after launching with the pointer outside the window and after changing focus. Passed 82 portable tests, 24 installer tests, formatting, strict Clippy, native syntax, release build and diff check.

### Indoor acoustics — 19 December 2026

- Alistair reported firing working after restart. Keep existing input behaviour. Archipelago assigns BigRoom to two bbase7 instances and SmallRoom to two bbunk2 and four btowr8 instances. No indoor audioEnvironment assignments found on the other enabled maps, including Titan's tunnel. Read STONEROOM and AUDITORIUM with effectVolume 0.4 from scripts/serveraudio.cs. RoomMixer approximates these EAX presets with medium chamber and medium hall reverb. Listener immersion takes precedence.
- First-detail DIF six-byte BSP records hold plane, front and back u16 indices. High plane bit flips sides. Terminal 0x8000 is outside, positive zones below the zone count are inside. Exclude solid leaves and 0x8fff. Transformed planes are relative to instance origins. These interpretations are based on local probes of the three models. On Archipelago a test from (-66.588,630.79,210.432) walking north leaves the bunker after about one second and backing up returns inside.
- Passed 83 portable and 24 installer tests, strict Clippy, formatting, Objective-C syntax, release build and diff check. Checked indoor floors and exterior roofs on all eight instances. tests/room.m measured different reverb tails and retained stereo and underwater checks. Muted AppKit probe fired discs inside both room types and all four weapons outdoors. Live reverb balance and EAX fidelity remain unverified. Next investigate the mission AudioProfile Universal_Base_2 ambient sound and how it follows occupied zones.

### Interior ambience — 19 December 2026

- Load scripts/environmentals.cs through CreateServer. Resolve each InteriorInstance AudioProfile separately from audioEnvironment. All eight Archipelago rooms use Universal_Base_2, referencing fx/environment/base_2.wav and AudioLooping2D (volume 1, looping, non-directional). The other three enabled missions have no interior profiles. Only base_* environmental WAVs are retained, and only referenced clips are prepared for playback. One centered voice per unique map clip, with a provisional 0.24 mix multiplier and 300 ms fade at full volume. Share the room BSP listener test. Exiting fully stops the loop. Returning during a partial fade preserves phase.
- Passed 83 portable and 24 installer tests, formatting, strict Clippy, native syntax, release build and diff check. A muted Archipelago probe kept a single playback through the 3.2-second clip boundary, a shallow doorway crossing (gain 0.707 then 1), turning and firing. A longer excursion faded to silence and restarted on re-entry. Also checked reset and all four weapons. Live sound balance needs a listening check. Next inspect mission outdoor ambient sound emitters and their profile references.

### Outdoor mission emitters — 19 December 2026

- src/environment/emitter.rs loads the direct omnidirectional AudioEmitter fields (useProfileDescription 0) from all four missions. Each gets a separate player with position, volume, minimum/maximum distance and its own clock. Raindance has four continuous frog loops. Titan has five bird loops and three base machinery loops. Dangerous Crossing and Archipelago each have nine frog and eight bird emitters with 5–70 second gaps. Use P for player audio.
- Provisional choices include inverse distance scaled to silence at the maximum, staggered deterministic first starts, random gaps in milliseconds after the PCM clip finishes, a 0.24 mixer gain and fading outsideAmbient emitters over 300 ms when submerged or inside an audio-tagged structure. No general occlusion or free-camera audio. The dry/underwater weapon logic and input remain unchanged.
- Passed formatting, strict Clippy, native syntax, 85 portable and 24 installer tests, release build and diff check. Muted Mac probes exercised all four maps with simulated time, checked stereo reversal after turning, silence and firing all weapons. Live mix and timing fidelity remain unverified. Next trace Raindance's Precipitation(Rain) settings and related sounds and textures.

### Raindance weather — 19 December 2026

- Load scripts/weather.cs via CreateServer. Only Raindance requests precipitation among the four playable missions. Follow Rain.materialList through raindrops.dml to the four-by-four raindrop sheet and soundProfile through Universal_Rain_Light_1 to rain_light_1.wav. A script edit in memory changed drop width in the renderer inputs.
- Render 2,000 instanced streaks in two world-aligned volumes around the camera using the supplied size, velocity range, wind and radius. Speed conversion, wrapping and distribution are provisional. A one-unit height grid rasterized from DIF and pad triangles stops rain under roofs. Depth and water tests mask hidden drops. Narrow edges may leak. Player audio checks overhead collision surfaces and submersion and fades over 300 ms. No ground splashes or rain reflections.
- Passed formatting, strict Clippy, native syntax, 87 portable and 24 installer tests, release build and diff check. Windowless Metal previews showed individual outdoor drops and a dry covered space near (-256,226,83). Muted Raindance probe verified the loop past its 2.29-second duration, silence under cover, resumption outdoors and all four weapons firing. Live density, mix and GPU cost remain unverified. Next check for authored rain impact ripples and surface splash assets.

### Rain impacts — 19 December 2026

- No dedicated rain collision profile or ripple asset found in the supplied weather definitions. Reuse the Raindance drop trajectory and reconstruct recent hits in Metal with one wind correction. Terrain follows the rendering diagonal and holes. Prioritize the highest of terrain, structure grid and river. Keep the original falling distribution and audio. Short 0.18 s sprays and 0.72 s expanding rings are visual estimates. The roof grid and wind correction can miss narrow edges. No gameplay or projectile changes.
- Windowless Metal previews showed individual rings near (-88,-152,51.8) looking down over the river and tiny sprays near (-155,-380,82). tests/rain.m checks eight synthetic surface samples on Metal, including roof over water, terrain slopes, a hole and the river boundary. Passed that probe, 87 portable tests, 24 installer tests, strict Clippy, formatting, native syntax, release build and diff check. Live contrast, motion and frame cost need a desktop check. Next inspect the mission lighting and baked DIF lightmap references for base interiors.

### Baked building lighting — 19 December 2026

- Press I to switch between baked lighting (default) and the previous directional shading. DIF 44 first detail contains normal and alarm index arrays after the surfaces, null surfaces and embedded PNGs with a trailing flag each. Surface bytes 18–19 encode the axis pair in the high three bits (XY, XZ, YX, YZ, ZX, ZY) and two six-bit inverse power-of-two scales. Add float offsets at 20 and 24 to scaled model-local coordinates. All 26 models on the four maps fit the rectangles at bytes 34–37 with half-texel margins.
- Share normal lightmaps across instances. Raindance, Titan, Archipelago and Dangerous Crossing use 16, 14, 18 and 8 padded layers respectively. Sample at original resolution without mipmaps. Interpret RGB as linear light, adding it to outdoor lighting where byte 13 has bit 0x10 set and replacing directional shading elsewhere. This blend and brightness are estimates. Alarm and animated lighting remain inactive.
- Passed formatting, strict Clippy, native syntax, 89 portable tests, 24 installer tests, release build and diff check. Paired windowless Metal previews verified floor illumination in Raindance at (-245,265,61.63) facing south, exterior lighting near (-240,167,97) facing north and Titan tunnel lamps at (-16.81,207.28,15.04) facing east. Live brightness and frame cost need a desktop check. Next investigate DIF alarm maps and their activation from base power scripts.

### Base power and alarm lightmaps — 19 December 2026

- Press O to cut or restore the nearest generator group in flight or player mode. Keep baked lighting enabled with I. This is a visual preview. Power persists across camera resets. No generator damage, repair, audio or equipment state changes yet.
- The ordered loader includes scripts/power.cs. src/interior/power.rs specializes the parsed InteriorInstance::powerCheck conditional and setAlarmMode call into a bit table for counts 0–8. The supplied script enables alarms at zero. Rust resolves the exported SimGroup hierarchy, inherited GeneratorLarge sources and permanent providesPower groups. Only generator-fed instances participate. The preview toggles all sibling generators together, including the pairs on Archipelago. Dangerous Crossing uses permanent power.
- DIF alarm index 255 means no alternate. Pack one-based normal and alternate layers and the generator mask into the three bytes of the signed layer magnitude. Raindance, Titan, Archipelago and Dangerous Crossing now load 22, 18, 26 and 8 layers. Windowless Metal comparisons showed red emergency lighting inside Raindance and Archipelago, verified restoration of generator bits and produced identical frames inside Titan's neutral tunnel across an outage.
- Passed formatting, strict Clippy, native syntax, 91 portable and 24 installer tests, release build and diff check. Live keyboard and frame cost remain unverified. Next inspect generator models and the original damage and repair callbacks to drive individual outages.

### Damageable offline generators — 19 December 2026

- The viewer loads scripts/staticShape.cs and resolves GeneratorLarge's shapeFile, shield, inherited weapon scales and disable threshold. The supplied model adds 184 first-detail triangles per generator for rendering, player collision and projectile contact. Sustained chaingun fire works on Raindance, Titan and Archipelago. Explosives use the existing interpreted radius expression, distance to the model bounds and a centre visibility ray allowing the generator's own triangles.
- Rust implements the shield and disable branches for offline practice. Energy starts at 50, costs 30 per scaled point and recharges 0.05 per assumed 32 ms. Disable at 0.85 hull damage. Treat all generators as hostile. The HUD briefly shows shield and remaining integrity to shutdown. Disabled units dim and retain collision. Damage survives death and camera changes. R in player mode restores all generators. The separate O outage preview still overrides physical supply. No destruction at 1.50, secondary explosion, repair, team rules, generator animation or audio yet.
- Passed formatting, strict Clippy, native syntax, 93 portable tests, 25 installer tests, release build and diff check. Windowless Metal and simulated chaingun fire showed emergency lighting after one shutdown on Raindance and only after both on Archipelago. For the latter stand at (-141.479,656.59,220.14) and (-193.171,656.696,220.14) looking north. Live HUD, recharge timing and original hit volume remain unverified. Next inspect generator sequences, destroyed-state geometry and repair behaviour.

### Generator destruction — 19 December 2026

- Continued hits after the 0.85 shutdown now reach GeneratorLarge.destroyedLevel (1.50). The original DTS 22 Visibility sequence's second key selects a 224-triangle wreck in place of the 184-triangle intact assembly. Both rendering and collision switch. R in player mode restores generators. The independent O preview still affects power only. Archipelago placement is unchanged. The four supplied origins sit 0.02–0.03 above the lower floor, 4.5 below the next floor level.
- Rust applies the destruction transition once. ShapeExplosion references disc_explosion.dts and ShapeExplosionSound. Use the existing disc billboard timing and bias its depth to the visible casing. Sound and the secondary blast originate at the intact bounds centre. Read radius 10, damage 0.5 and impulse 1500 from the datablock. Apply the interpreted radius formula and Explosion armour scale to the player and practice targets, ignoring only the exploding generator for visibility. Player impulse is approximate. No debris, generator chain reactions, powered animation, damage decals or repair yet.
- Passed formatting, strict Clippy, native syntax, 95 portable tests, 25 installer tests, release build and diff check. Windowless Metal showed the wreck on Archipelago and the flash under alarm lighting on Raindance. Sustained chaingun fire produced one blast and audio trigger per generator. Live mix and timing remain unverified. Next investigate repair pack operation. Server loads pack.cs then packs/repairpack.cs with DefaultRepairBeam.beamRange 10 and RepairGunImage.repairFactorObject 0.004. Native repair interval and reactivation timing need verification.

### Repair pack — 19 December 2026

- Offline player mode assumes a carried repair pack. Press 5 to equip its gun, hold fire within 10 m of a damaged generator, release to stop and use 1–4 to return to weapons. Aim away from objects to repair your armour. Practice targets block the beam and cannot be repaired. R still resets everything in player mode. O remains an independent outage override.
- The ordered loader follows server.cs through pack.cs to packs/repairpack.cs. Read the model, sounds, beam settings, energy cutoff, state timing, drains and repair factors from the supplied datablocks. Rust handles a subset of the callbacks, checking the eye ray every simulation step. The 0.004 object and 0.002 player factors use the provisional 32 ms interval. Interpret drain as energy per second alongside ordinary recharge. A wreck regains the intact mesh below destroyedLevel and supplies power below disabledLevel. Shields then recharge normally. Exact timing, energy cost and original targeting remain unverified.
- First-person rendering uses the supplied DTS Activate and Spin sequences, the original repair icon and chaingun reticle per hud.cs, redbump2 and redflare beam textures and both pack sounds. View placement and beam movement are estimates. Passed formatting, strict Clippy, native syntax, 97 portable tests, 25 installer tests, release build and diff check. Paired windowless Metal views verified the active beam, rotating panels and restored lighting on Raindance. The Archipelago test repairs one of two wrecks and checks individual power recovery. A muted desktop probe verified activation, loop start and stop and all four weapons firing afterwards. Live mix and handling need review. Next investigate generator Power animation and hum, tying them to shutdown and repair.

### Powered generators — 19 December 2026

- GeneratorLarge now plays the supplied cyclic DTS 22 Power track. Its 59 keys span 1.96667 seconds. src/shape/power.rs reads the two sliding panel joints and eleven object visibility channels. Metal interpolates bind-relative joint changes in mission axes. A separate additive pass lights the core, two conduits and eight indicators. The moving panels keep rest-pose collision. Wreck collision remains independent.
- In player mode each intact powered generator has a separate looping GeneratorHumSound voice. The script's CloseLooping3d specifies full volume to 10 m and cutoff at 50 m. Use linear falloff, stereo pan from the intact bounds centre and an estimated mix level. Physical shutdown and the O outage preview stop the animation, lamps and sound. Restoring one generator resumes that unit independently.
- Passed formatting, strict Clippy, native syntax, 98 portable tests, 25 installer tests, release build and diff check. Windowless Metal previews showed changing lights and power loss near (-137,660.8,220.14) looking west on Archipelago and verified the no-generator path on Dangerous Crossing. A muted Raindance desktop probe confirmed the loop stopped during outage and destruction, stayed off during initial repair and restarted at reactivation. Live brightness, volume, panel motion and GPU cost need desktop review. Next inspect the supplied generator Damage sequence and decal geometry for progressive damage and repair feedback.

- Removed the legacy 0.25 lighting multiplier on disabled generator casings. Windowless Raindance Metal previews reproduced the drop on the first repair tick and confirmed consistent casing lighting after the fix, including during active repair and reactivation. Power still controls lamps, motion and hum. The same checks and all 123 tests passed. Live desktop review remains open.

### Progressive generator damage — 19 December 2026

- src/shape/damage.rs reads the supplied GeneratorLarge DTS 22 Damage and Visibility masks, decal states and first-detail projected triangle strips. Of 76 decal records, 38 belong to the 11-frame Damage track and 38 to the wreck. Eleven supplied textures cover bullet holes and station damage. Marks use their receiving part's animation key and a separate depth-biased, premultiplied Metal pass. They add no collision geometry.
- Each generator selects the nearest frame from hull damage divided by the scripted destruction threshold. This mapping is provisional. Shield hits and the manual power preview leave marks unchanged. Repairs remove marks in reverse order. The original model determines placement independently of shot location.
- Passed formatting, strict Clippy, native syntax, 99 portable tests, 25 installer tests, release build and diff check. Archipelago checks all four generators' decal attachment and animation keys. Windowless Raindance Metal previews showed the wreck, consistent lighting on the first repair tick, fewer marks during repair and a clean casing at full health. Live motion, distant decal flicker and original frame thresholds remain unverified. Next investigate scripted generator damage smoke and sparks.

### Generator debris — 19 December 2026

- Found no continuous smoke or spark emitter on GeneratorLarge or ShapeExplosion in the supplied scripts. Retained chaingun impact particles. GeneratorLarge references debris_generic.dts and StaticShapeDebris. Each destruction launches the 13 rigid parts, independently textured and rotated. The skin decoder preserves auxiliary alpha when resizing the different source dimensions.
- src/debris.rs uses scripted speed 9 ± 4.5, spin 60–600 degrees/s, elasticity 0.2, friction 0.5, 10 contacts then static, 17 s lifetime. Launch directions, spin loss using baseRadius 0.4 and projected support against nearby surfaces are estimates. The pieces ignore their own generator, have no gameplay effects, survive player respawn and clear on generator reset. Only one burst per generator is retained.
- Formatting, strict Clippy, native syntax, 100 portable tests, 25 installer tests, release build and diff check passed. Archipelago confirmed separate bursts for two generators. Windowless Raindance Metal previews verified textured fragments at the blast and on the floor, 13 at 16.5 s and zero at 17.5 s. Live motion and original physics parity remain unverified. Next investigate powered inventory station dependencies and mission placement.

### Player mouse capture — 19 December 2026

- On entry and focus regain, native/view.m ignores queued motion predating capture and the first nonzero delta after successfully centring the pointer. This can drop one real sample on systems without a warp delta. Mouse movement and both drag paths share the guard. Free flight drag and sensitivity are unchanged.
- A temporary hidden Raindance AppKit harness simulated key focus, cursor operations and mouse events. A first delta of (240, -540) previously changed pitch from -0.12 to 1.54. Entry, refocus and re-entry now preserved aim through stale, zero and large initial events. The next (4, -3) changed yaw and pitch by 0.020 and 0.015. Physical mouse behaviour remains unverified. Formatting, native syntax, strict Clippy, 100 portable and 25 installer tests, release build and diff check passed. Inventory stations remain pending.

### Walk-on inventory stations — 19 December 2026

- Alistair confirmed the mouse capture fix. The pre-station changes were committed and pushed to main as 73127b5.
- Load scripts/station.cs through CreateServer. The offline service specializes the supplied trigger volume, speed check below 22, centring offset 0.8, 1600 ms movement lock, repair rate and activation sound from the callbacks. Read Activate duration from station_inv_human.dts. Walk onto a pad to refill the current four weapons once, then step off to reuse it. Repair continues while on the pad. Energy and weapon state are preserved during the lock. No team restrictions, favourite selection, cloaking, station damage, arm animation, personal FX or hum yet.
- Raindance has 4 stations, Titan 8, Archipelago 12 and Dangerous Crossing 6. Stations inherit mission generator groups. With no required sources they stay powered. Physical shutdown and the O preview affect service and the two blue indicators. The IFL timing assumes 30 fps. Trigger overlap uses player centre in XY and feet to eye vertically. The repair interval uses the provisional 32 ms clock. Rest-pose render triangles provide collision.
- Passed formatting, strict Clippy, native syntax, 101 portable tests, 26 local installer tests, release build and diff check. The local test walks to the first station on every map after spending ammo. A windowless Raindance Metal preview confirmed lighting and placement at (-234.193,260.052,70.6156). A muted AppKit probe verified loss of service, one activation sound on power recovery and completion. Live sound level and entry from other approaches need desktop review. Next investigate Activate1 panel motion and PersonalInvFX, then loadout selection.

### Inventory station activation — 19 December 2026

- Alistair confirmed walk-on service. src/shape/station.rs decodes the supplied DTS 22 Activate1 rotation and visibility tracks for the inventory variant only. Vehicle terminals share the station skin but keep their own static model. The two rotating joints drive the mounts, arms, indicators and FX anchors. The lit pad and beam use the authored geometry and visibility keys in a depth-biased additive pass. Collision remains at rest.
- Service still starts after the short Activate track. The stationReady callback schedules Activate1 and beginPersonalInvEffect 500 ms later. Sample 36 keys over 1.16667 s. PersonalInvFX supplies both node names, texture, height, radii, angular extent, subdivisions and fade timing. Reconstruct each trail from previous arm poses at render time. Brightness, vertical placement, interpolation and blending are estimates. Leaving the pad, losing power or dying cancels the effect.
- Passed formatting, strict Clippy, native syntax, 102 portable tests, 26 installer tests, release build and diff check. Walk-on checks on all four maps cover delayed activation, opposing arm rotations, lit geometry, power interruption and return to rest. Windowless Raindance Metal previews showed the sweep, first-person view and mid-cycle shutdown. Live feel and original visual parity remain unverified. Next investigate buyFavorites and loadout selection.

### Inventory favourites — 19 December 2026

- Alistair confirmed the station animation. In player mode Tab opens favourites, Up/Down browses, Return queues for the next powered station visit, and Escape or Tab cancels browsing. Step off and return if already serviced. The world keeps running. Practice starts with Scout movement and all four weapons. Keys 1–4 retain their assignments and 5 keeps the repair gun available for testing.
- src/settings/favourites.rs reads the 20 literal clientdefaults.cs favourites and inventoryhud.cs NameToInv mappings outside the server exec chain. Rust models the supported subset of buyFavorites at stationReady. Armour movement, health, damage profile and ammo limits come from the supplied datablocks. Preserve health fraction and floor scaled energy on exchange. Reset keeps active and queued selections. The panel lists missing weapons and packs. No packs, thrown grenades, mines, team restrictions, custom editor or class-specific player collision and eye height yet.
- Formatting, strict Clippy, native syntax, 102 portable tests, 27 installer tests, release build and diff check passed. Tested all favourites on Raindance, Titan, Archipelago and Dangerous Crossing. A hidden muted AppKit run checked the panel, keyboard queue and cancellation, outage and Juggernaut exchange on Raindance. Live movement feel and original behaviour parity remain unverified. Next investigate the energy pack and its scripted recharge behaviour.

### Energy Pack — 19 December 2026

- Scout Sniper, Scout Flag Chaser and Forward Assault equip the passive Energy Pack at station service. The temporary favourites panel and HUD label it. Practice remains unchanged.
- pack.cs loads energypack.cs. Rust models automatic mounting for station kits. src/settings/energy.rs evaluates the image's onMount and onUnmount callbacks once per supported favourite at load time. It handles recharge arithmetic and hasEnergyPack, checks reversal and stores the mounted rate on the kit. Switching kits replaces this rate. Base 0.256 becomes 0.406 per provisional 32 ms interval. Capacity and jet drain stay unchanged. Original native timing and live feel remain unverified. No dropped packs or backpack rendering.
- Passed formatting, strict Clippy, native syntax, 103 portable and 28 installer tests, release build and diff check. Tests covered callback edits, invalid reversal, repeated service, armour swaps, jet drain, recovery and capacity. Hidden muted Raindance AppKit run confirmed Scout Sniper preview and exchange. Next investigate the Laser Rifle's pack check and energy use.

### First-person and third-person toggle — 19 December 2026

- Alistair confirmed the Energy Pack. scripts/controldefaults.cs binds Tab to toggleFirstPerson and keypad Enter to toggleInventoryHud. In player mode Tab now toggles the current player's view. Return or keypad Enter opens the temporary favourites panel and confirms a selection. Escape cancels. P still exits to flight at the player's eye. This supersedes earlier Tab menu instructions.
- All three player.cs armour datablocks set cameraMaxDist to 3. Rust uses that limit with five collision probes and temporarily restores first person when clearance runs out. The camera uses interpolated eye position. Firing, collision, audio and movement remain player-relative. Native camera height, tilt, clearance and reticle projection are estimates. The reticle follows a straight eye ray up to 100 units, without ballistic prediction.
- The player shares the supplied armour, directional locomotion and upper-body aim clips with practice targets. Draw the equipped weapon at Mount0, with world-space muzzle flashes and repair beam. Dedicated air, skiing and jet animations, worn packs and full third-person weapon mechanisms remain outstanding. The character can obscure the aim point at steep angles.
- Passed formatting, strict Clippy, native syntax, 105 portable and 28 installer tests, release build and diff check. Tests cover custom distance, walls, ceiling, close fallback and weapon mounts on all three rigs. Muted, hidden Raindance AppKit/Metal runs verified Return, keypad Enter, Tab both ways, Scout weapon changes and Juggernaut after service. Live camera feel, moving reticle, beam alignment and original framing remain unverified. Next compare camera behaviour during skiing and jetting and inspect the supplied airborne animation sequences.

### Third-person movement animation — 19 December 2026

- The player appeared static because both thigh branches descend from Bip01 Spine. Applying the look pose there replaced the animated legs. Start the upper-body overlay at Spine1 for players and targets. Preserve authored torso motion at rest and blend toward the look pose with pitch and firing.
- Load ski, jump, standjump, jet, fall and land DSQs via each supplied constructor. Light Fall lacks a ground channel. Jet, Fall and medium Ski masks have a trailing bit without keys. Validate the named keys against actual counts. Ski loops, other new clips hold their final pose. Animation follows the fixed simulation steps even in first person. State selection, aim weights and 100 ms transitions are provisional. No movement physics or camera tuning changed.
- Passed formatting, strict Clippy, native syntax, 106 portable tests, 28 installer tests, release build and diff check. Tests cover movement state changes, all three armour rigs, clip sampling and foot travel under full aim. Muted hidden Raindance Metal previews showed alternating strides, jumps, skiing and jetting on Scout and Juggernaut. Live cadence, terrain contact and original transition timing remain unverified. Next check the jet nozzle effects and pack attachments.

### Third-person stride timing — 19 December 2026

- Scout at speed 15 advanced 3.73 forward cycles per second. Cap local run, back and side playback by each DSQ duration while scaling slower steps by distance. A provisional 100 ms animation grace period preserves running and skiing over small gaps in terrain contact. Movement physics, targets and footstep sounds are unchanged.
- Hidden Raindance Metal check showed a complete Scout cycle in 0.768 s over uneven terrain, matching the 0.767 s clip. All three rigs passed cadence tests. Formatting, strict Clippy, native syntax, 107 portable tests, 28 installer tests, release build and diff check passed. Live feel and footstep synchronisation still need comparison.

### Third-person spinfusor grip — 19 December 2026

- The player's third-person mesh uses grip coordinates but received first-person model transforms. Select the mounted weapon tracks whenever the local armour is drawn. Camera collision fallback still uses first-person tracks. Keep Disc110 centred in both spaces by deriving translation from the interpolated rotation and fixed joint pivot.
- Checked 121 samples each of discSpin and Reload for stationary pivots and equivalent vertex transforms. Hidden muted Raindance Metal checks from above and beside the player covered movement, firing, reload and switching back to first person. Formatting, strict Clippy, native syntax, 107 portable tests, 29 installer tests, release build and diff check passed. Live play and other weapon mounts remain to be reviewed.

### Inventory station footing — 19 December 2026

- StationInventory::setPlayersPosition sets the transform once at trigger Z + 0.8, then locks movement for 1600 ms. Holding that Z every tick suspended the player about 0.54 units above the Raindance pad and led to a fall on release. Centre once, resolve the pad surface under the scripted position, clear stale airborne animation and use standing idle during service. Immediate settling is an offline approximation. No dedicated player stance was found in the station callbacks.
- Hidden Raindance Metal comparison showed feet at Z 70.873 through service and release. The first station on each of four maps passed ground contact, stable eye height and no landing event checks. Formatting, strict Clippy, native syntax, 107 portable tests, 29 installer tests, release build and diff check passed. Original engine timing remains unverified. Next investigate weapon stowing on trigger entry and the half-second cloak during exchange.

### Jet exhaust and worn packs — 19 December 2026

- Third-person armour follows Jetnozzle0 on Scout and Assault, and both boot nozzles on Juggernaut. Read the particle emitter and optional JetEffectData through player.cs. Heavy has no textured jet effect. The additive Metal pass uses the supplied jetExhaust02 and particleTest textures, nozzle axes, scripted emission, colour, size and timing. The 100 ms particle trail estimates recent positions from current velocity. Brightness, rearward yOffset interpretation and blending remain provisional. Boot jets can fall below the existing camera frame.
- Resolve each favourite's item/image and pack shape from pack and deployable scripts. Attach the geometry through its Mountpoint to the armour's animated Mount1. All 20 favourites share nine pack models. Practice shows the Repair Pack while using key 5. The energy boost and existing repair tool are unchanged. Other abilities remain unimplemented and the temporary menu labels these packs visual only. Material animations currently display their first frame.
- Passed formatting, strict Clippy, native syntax, 107 portable tests, 30 installer tests, release build and diff check. Tests cover all pack ranges, material bounds, nozzle count, direction, warm-up and fade. Muted Raindance Metal previews checked pack changes, movement, thrust on all three rigs and both boot trails from a wider diagnostic view. Live feel and original visual parity remain unverified. Next investigate the Ammunition Pack's capacity and resupply callbacks.

### Third-person camera framing — 19 December 2026

- Widened third-person vertical field of view from 69° to about 81° for all armour classes and increased downward tilt from 0.18 to 0.24 radians. Kept the scripted camera distance and first-person and free-flight projection. The framing is tuned by eye.
- Raindance Metal previews showed both Juggernaut boots and exhaust at default pitch. Tight spaces and extreme angles remain unchecked. Formatting, strict Clippy, native syntax, 107 portable tests, 30 installer tests and the release build passed.

### Ammunition Pack — 19 December 2026

- The ordered loader retains numerically indexed globals. For full exchanges, validate the supported Player::maxInventory pattern and evaluate the normal-ammo loop of invAmmoPackPass against the scripted item list and pack limits. Compute each supported weapon's station supply once per favourite. Tailgunner carries 300 chaingun rounds and 27 launcher grenades. Juggernaut Offense carries 30 discs, 30 launcher grenades and 20 mortar shells.
- Passed formatting, strict Clippy, native syntax, 108 portable tests, 30 installer tests, release build and diff check. On all four maps the simulated player fired one mortar shell, walked onto the pad and refilled from 19 to 20. Synthetic checks varied the grant expression and checked absent items and capacity limits. Live HUD appearance and original engine parity remain unverified. Hand grenades, mines, loose packs and pickup callbacks remain outside this station pass. Next investigate dropping and recovering the pack with its remaining ammunition.

### Dropped ammunition packs — 19 December 2026

- Control-R throws a worn Ammunition Pack from Tailgunner or Juggernaut Offense. Walk over a loose pack with the pack slot empty on either kit to recover its contents. Station exchange restores the selected kit. Reset and respawn clear loose items. Plain R still resets.
- Read throw speed and lift from ShapeBase::throwObject, the item lifetime, fade and throw sound from item.cs, and mass, elasticity, friction and pickup radius from AmmoPack. Rust implements the velocity formula and the supported weapon branches of dropAmmoPack and onPickup. Every thrown item explicitly stores only surplus rounds. Zero represents depleted stock. The native collision timeout (estimated 0.5 s), point collision, upright orientation, dithered fade and 16-item limit are offline approximations. No loose pickups for other kits or hand grenades and mines yet.
- Passed formatting, strict Clippy, native syntax, 110 portable tests, 30 local tests, release build and diff check. The mortar went from 19 to 10 to 19 on all four maps, then refilled to 20 at a station. Synthetic checks covered empty packs, spending ammo while separated, inherited velocity, landing, fade and expiry. Muted Raindance Metal previews showed Control-R removing the worn pack and drawing it in both views. Audible playback and original timing remain unverified. Next separate the worn pack slot from station favourites for other pickups and Energy Pack removal.

### Energy Pack transfer — 19 December 2026

- Control-R throws either an Energy or Ammunition Pack. Player::pickup requires an empty slot. Pack::onInventory auto-mounts the item. The worn pack now controls the model, HUD, recharge and ammo transfer independently of the favourite. Station exchange restores the ordered kit. Base armour recharge stays untouched. Use the precomputed EnergyPackImage callback rate only while equipped. Read physics for each item and ItemPickupSound from the supplied scripts.
- Passed formatting, strict Clippy, native syntax, 111 portable tests, 30 installer tests, release build and diff check. Repeated drop and recovery on the three Energy Pack favourites changed recharge from 0.406 to 0.256 and back without affecting ammo. Synthetic tests covered blocked pickup, exchanging types and restoring the station order. Muted Raindance Metal previews showed the loose Energy Pack and remounted model. Live audio and collision timing remain unverified. Other packs still occupy their slot and cannot be thrown. Next investigate connecting the Repair Pack and repair gun to this slot while preserving Practice mode.

### Repair Pack and repair gun — 19 December 2026

- No stock favourite selects Repair Pack. Practice now starts wearing one. In the temporary Return menu, 5 swaps a favourite's pack for Repair Pack or restores the original choice. Return queues the selection. Keep the choice separate from the worn item and use base ammo when replacing Ammunition Pack. In play 5 toggles the repair gun only with the pack mounted. R remains reset despite the original useBackpack binding.
- Rust follows the on-foot RepairPackImage activate, deactivate and unmount behaviour using the existing scripted gun settings. Ctrl-R stops an active beam and removes access until pickup. The previous weapon waits for fire release. All three pack types now check an estimated 0.14-unit footprint on downward travel after a centre ray missed the platform by the Raindance station.
- Passed formatting, strict Clippy, native syntax, 112 portable tests, 31 installer tests, release build and diff check. Verified an interrupted Archipelago generator repair with fire held, pack recovery, armour changes and same-favourite pack swaps. Muted Raindance Metal previews checked the menu, drop and pickup. Original collision timing and live audio remain unverified. Next investigate Shield Pack activation, energy drain and damage absorption.

### Shield Pack — 19 December 2026

- 5 toggles the shield on seven original favourites including Scout Defense and Assault Offense. Control-R drops the pack. Pickup, station service and reset leave the shield off. Combat and movement share one player energy pool. Read ShieldPackImage transitions, activation sound, minimum 3 and drain 9 from the installer. Interpret drain as energy per second alongside normal recharge and jet drain. All three armour profiles specify 75 energy per damage point.
- The Rust callback parser supports <=, subtraction assignment and a symbolic subscript. Run ShapeBaseData::checkShields for supported player hits before armour scaling. Preserve existing self-blast and knockback tuning. The scripted Blaster bypass remains for future Blaster support. The native toggle follows the stock image states. Idle and armed icons and the sound loop use original assets. The blue edge pulse and third-person flash are provisional.
- Formatting, strict Clippy, native syntax, 113 portable tests, 33 installer tests, release build and diff check passed. Covered full and partial absorption, all seven favourites, jet depletion, pickup and disc jumping. Muted Raindance Metal previews showed both icons and an absorbed disc jump with full health and 47% energy. Audible playback, original timing and visual parity remain unverified. Next investigate Cloaking Pack activation, visibility and firing restrictions.

### Cloaking Pack — 19 December 2026

Select SCOUT ASSASSIN in the Return menu and use an inventory station. Press 5 to toggle the pack or Ctrl-R to drop it. Only light armour can pick it up. The active image uses the shared jet energy pool with a scripted minimum of 3 and drain of 12 per second before recharge.

The interpreted firing callback reveals a concealed player for 500 ms only above 20 energy. A surviving hit above 0.1 damage also reveals the player, using the condition and delay read from Armor::damageObject. Further shots or hits during that interval leave the deadline unchanged. Concealment resumes on the first eligible 8 ms step. Switching off, dropping, station entry, depletion, death and reset clear the pending return. Practice targets lose sight while concealed. Shots already in flight still collide.

The local shimmer uses the supplied cloak texture on the third-person model and first-person weapon. Its appearance is approximate. A muted Metal preview on Raindance verified concealment, firing reveal and both HUD icons. The loop decoded but was not auditioned. Formatting, strict Clippy, native syntax, 115 portable tests, 35 installer tests, release build and git diff --check passed. Next investigate the Sensor Jammer Pack, passive jamming and motion detection. Server behaviour remains unverified.

### Sensor Jammer Pack and practice sensors — 19 December 2026

Use DECOY at a station, 5 to toggle and Ctrl-R to throw. The active image drains 10.5 energy per second before recharge and requires 3 energy. The activation callback binds JammerSensorObjectActive. Its radius is 30 m despite the 20 m header comment. The passive definition is commented out. Jamming requires the same sensor group and clear line of sight from carrier to recipient. The offline range has only one friendly player, so additional recipient positions, group filtering and wall occlusion are tested synthetically. Firing leaves the jammer active and the model visible.

J still toggles return fire. Ctrl-J independently switches all practice gunners between PlayerSensor and DeployMotionSensorObj. Motion sensors detect cloaked movement at speed 2 or above within 60 m. Both modes require line of sight and lose tracking during active jamming. Omitted detection flags default to false. Speed magnitude, inclusive thresholds, existing practice aim and 180 m firing limit are offline assumptions. Real deployables, shared team tracking, native jammer visual effects and server compatibility remain outstanding.

Passed formatting, strict Clippy, native syntax, 115 portable and 37 installer tests, release build and diff check. A muted Raindance Metal preview verified DECOY, 5, Ctrl-J, firing while active and the two HUD icons. Audio decoded but was not auditioned. Next investigate placing a deployable motion sensor and using its own position for detection.

### Deployable motion sensors — 19 December 2026

None of the stock favourites carries MotionSensorDeployable. EARLY WARNING uses a pulse sensor. Added a temporary MOTION SENSOR practice kit after the 20 favourites. Order at a station and press 5 while aiming at a nearby surface. Ctrl-R throws the pack with remaining charges intact. scripts/deployables.cs provides two charges, 5 m reach, 0.5 m clearance, 360 degree slope allowance, team limit 15, sensor data, models and deployment audio. Rust approximates placement from eye aim, static collision surfaces, nearby player and object checks, and rotation to the surface normal. A 0.1 m offset keeps detection rays off the mounting face.

T/Y/U and M give moving practice targets. The HUD counts distinct moving contacts with line of sight from any deployed sensor. Ctrl-J temporarily assigns the network to the practice gunners for tests with J return fire. Without deployments Ctrl-J retains per-gunner sensing. X clears the range and sensors. Manual reset clears sensors, death respawn retains them. No sensor damage, repair, unfolding animation, real team sharing or multiplayer verification yet.

Passed formatting, strict Clippy, native syntax, 116 portable and 38 installer tests, release build and git diff --check. Tests cover partial pack throw and pickup, wall mounting, obstruction, limits and remote detection. A muted Raindance Metal preview verified first-person placement, pack removal after two deployments and one moving contact across two sensors. Audio playback and original timing remain unverified. Next investigate the EARLY WARNING pulse sensor and its distinct detection rules.

### EARLY WARNING pulse sensors — 19 December 2026

The original EARLY WARNING favourite now issues a working Pulse Sensor Pack. Press 5 to place each of two sensors within 5 m on a surface up to 40 degrees from level. Ctrl-R preserves unused charges. Pulse and motion packs resolve their own deployment limits, meshes, sounds and sensorData from scripts/deployables.cs. Each has a separate team limit of 15. Both check nearby placements across the entire network.

Pulse sensors require line of sight within 150 m, including stationary contacts. Cloaking hides a player from pulse detection. A moving cloaked player can still trigger a motion sensor. Active jamming blocks both types. Overlapping coverage counts each target once. Ctrl-J assigns the network to practice enemies. The temporary PULSE DETECTED label reflects detectionPings while the wearer is detected, independent of J return fire. Native ping timing and passive jamming remain unverified.

Passed formatting, strict Clippy, native syntax, 116 portable and 39 local installer tests, release build and diff check. Mixed-network tests covered wall rejection, overlapping contacts, cloaking, active jamming and ping behaviour. A muted Raindance Metal preview verified the original model, both placements, a stationary contact and enemy HUD warning. Deployment audio decoded but was not auditioned. Deployment animation, damage, repairs and multiplayer remain outstanding. Next investigate sensor damage, disabling and repair.

### Pulse and motion sensor animation — 19 December 2026

Both deployed DTS 22 models now play their 16-key Deploy sequence over about 0.5 seconds, then loop Ambient. The pulse dish turns over 30 keys in 3.033 seconds. The motion sensor runs 31 keys in 1.033 seconds with two light visibility channels. src/shape/sensor.rs carries the last deployment pose into unkeyed ambient joints. Metal interpolates the resulting rigid transforms before surface alignment. Each placement has an independent simulation clock that survives respawn. Pack and loose-item models remain static. Detection timing is unchanged.

StaticShape::deploy starts Deploy. StaticShapeData::onEndSequence sets self-power and onGainPowerEnabled schedules Power after 750 ms for deployAmbientThread. Playback uses that delay for the original blue_blink and blue_blink0 IFL lists. Ambient start at deployment completion and 30 Hz IFL timing are provisional. Exact native sequence scheduling and multiplayer parity remain unverified.

Passed formatting, strict Clippy, native syntax, 117 portable and 40 installer tests, release build and diff check. Muted Raindance Metal previews showed unfolding, elevation and rotation on fixed bases. Staggered deployments verified independent animation starts and changing light texture layers for both types. Next investigate sensor damage, disabling and repair.

### Sensor damage, destruction and repair — 19 December 2026

Both deployed sensor types use their DTS bounding box rotated onto the mounting surface for projectile sweeps, blast distance and repair aim. This approximates the collision detail. StaticShapeDamageProfile supplies the weapon and generator explosion multipliers. Disable at 0.4 damage and destroy at 0.6. A direct disc leaves about 4% integrity. Disabled sensors lose detection, dim and pause. Use the Repair Pack and 5 to equip the gun, then hold fire on a disabled sensor. Recovery uses the existing object repair rate. Detection returns below the disable threshold. Destroyed sensors cannot be repaired.

DeployedPulseSensor and DeployedMotionSensor destruction callbacks schedule deletion after 300 and 500 ms respectively. Destruction releases the deployment quota immediately. Ctrl-J keeps the network offline after its last sensor is lost until another deployment, X or reset. The effect uses the original deployables sound and the deb01 IFL strip from effect_plasma_explosion.dts as a billboard. The secondary orange material, debris and exact native rendering are still outstanding.

Formatting, strict Clippy, native syntax, 118 portable tests, 41 installer tests, release build and diff check passed. Muted Raindance Metal previews verified both sensor types taking two direct disc hits, disabling and disappearing. The pulse warning stopped on disable. Tests covered rotated wall hits, blast cover, deletion deadlines and repair restoring both types. Live repair visuals, audible playback and server parity remain unverified. Next investigate the deployable inventory station and reuse of the existing station service logic.

### Deployable inventory stations — 19 December 2026

Use Return to queue INVENTORY DEPLOYER, ASSAULT DEPLOYER or JUGGERNAUT DEPLOYER and collect it at a base inventory station. Ctrl-R throws the pack. Aim at open ground within five metres and press 5 to deploy. Walk up to the green light after the station opens. Step away and return for another order. X and R clear field stations. Death leaves them in place.

InventoryDeployableImage and server globals supply the placement distances, 30 degree slope cap, 20 metre separation and five-station limit for the offline team. The original deploy_inventory.dts Deploy and Activate clips determine opening and service timing. The viewer holds the open pose at rest, animates Activate1 during service and uses the green IFL and deployment and activation sounds. The trigger and 1.6 second movement lock come from the deployed callbacks. Field service shares repair logic with fixed stations and works without base power. The supported subset of buyDeployableFavorites keeps current armour, limits equipment by its datablock and honours the ban on issuing inventory packs while allowing an existing one to be retained.

Flatness, placement clearance, trigger overlap and light timing remain provisional. Service leaves facing under mouse control. No solid station hull or damage yet. Next add station collision, shielding, damage, repair and destruction. Live sound and server behaviour remain unverified.

Passed formatting, strict Clippy, native syntax, 119 portable tests, 42 local installer tests, release build and diff check. Muted Metal previews on Raindance showed unfolding, active lights and walk-up resupply in first and third person. Tests covered failed placement, spacing, base outages, reuse, repair and cross-armour orders.

### Interpreter priority — 19 December 2026

Gameplay checkpoint 05b9f9b is on origin/main. Alistair paused new gameplay features to prioritise completing the Rust TorqueScript interpreter. Use existing behaviours to exercise language support. For each migration, test that changing the original script in memory changes the outcome without recompiling the host. Keep the supplied installer unchanged.

The ordered loader retains all top-level function bodies from its 28 selected scripts. Program links a requested entry and its directly named script helpers. It skips packages and refuses ambiguous implementations. src/script/runtime.rs provides shared expression and statement execution, local call frames, object fields, scalar globals, single indices, conditionals, bounded for and while loops, break, continue, return and explicit native bindings. Limits include 8,192 execution steps per invocation, 12 call frames and 64 nested evaluations. Global writes last for the supplied execution state. The game does not yet share a single persistent script world.

- Weapon firing and shield hits use the shared interpreter at runtime. Energy mount and unmount run against a temporary player when preparing each kit. Both station types execute getSound at load and setPlayersPosition on trigger entry. Rust still detects overlap, supplies transform and velocity operations, settles the player against geometry and handles the movement release timer. Camera orientation stays with the viewer. The timer binding accepts only the supported movement release.
- The original station test rewrites the speed condition to call a new script helper and replaces the release delay with arithmetic in memory. One executable accepts speed 12 with the stock callback, rejects it with the modified one and gives speed 10 a 425 ms lock in place of 1,600 ms.
- Run `cargo run --release --example scripts` for syntax counts or append `-- --unsupported` for the first parser error per unsupported body. The survey counts declarations including inactive packages and overrides. Acceptance increased from 1,463 to 2,432 of 3,993 bodies. This measures parsing only. It does not establish execution, native coverage or parity.

Next prioritise chained calls and field access, persistent object identity and namespace dispatch including Parent::, then a simulation-time event queue for schedule and cancel. Use the existing station service callbacks and buyDeployableFavorites to drive those changes. Remaining gaps include multidimensional indices, operators and switch, string and numeric conversion semantics, dynamic exec, packages and native APIs. Current station purchases, deployment, sensing and several other rules still have Rust implementations. No new gameplay work is planned during this migration.

Passed formatting, strict Clippy, native syntax, 125 portable tests, 43 installer tests, release build, script survey and diff check. A muted Raindance Metal preview acquired the pack at a base and reached the resupplied state at a deployed station. Server behaviour and exact TorqueScript engine parity remain unverified.

### Moving gameplay and HUD decisions into TorqueScript — 19 December 2026

The shared interpreter now handles chained calls and field reads, comma-separated indices, assignments inside conditions, ternaries, numeric switch and switch$, escape sequences, tagged message arguments, named constructors, tab fields and selected vector functions. Additional callback modules come from inventory.cs, item.cs, inventoryhud.cs and hud.cs without running their startup commands. The syntax survey accepts 3,684 of 3,993 function declarations across 290 scripts. This includes inactive packages. Parsing does not imply that the required engine calls or semantics are available.

- Stock favourites run InventoryScreen::onTabSelect and loadFavorite against a temporary host without the GUI object. The local setClientFav request identifies an existing favourite. Rust still builds client indices and validates the available loadout subset. Base and field exchanges run buyFavorites and buyDeployableFavorites on a staged player. Script helpers include getDamagePercent, invAmmoPackPass, Player::maxInventory and ShapeBase::maxInventory. The original client labels and inventory ban declarations supply lookup tables. Offline assumptions include a two-team CTF context, no remote clients and no cheats. Only supported weapons and packs reach combat. Practice, the extra motion kit and repair overrides are sandbox facilities.
- Sensor charge transfer runs onInventory, onThrow and onPickup. testMaxDeployed and testSlopeTooGreat run for sensors and field stations. Sensor placement also runs ShapeBaseImageData::onDeploy, addToDeployGroup and motion sensor initial rotation. onDestroyed schedules deletion. Rust still supplies the raycasts, clearance, detection, damage, physical animation, group and team state, and the limited timer and parent bindings. Team counts reflect offline objects. AI, network messages, general Parent:: dispatch and the complete placement validation chain remain outstanding.
- Cloak and jammer activation and deactivation run through the original callbacks. The offline canCloak binding assumes a clear field. Energy drain, cloak damage reveal, timer bookkeeping, forced cleanup and detection still involve native rules. Client HUD commands select the pack bitmaps and the four weapon reticles at load. The sensor text callback controls displayed charges. Layout, menu widgets and most HUD rendering remain temporary native code.
- The installer test edited_stock_scripts_control_orders_equipment_and_hud mutates copies of the original scripts to verify selection, ammo quantity, deployable ban, sensor costs and delay, both toggles, reticles, icons and displayed count in one executable. Original files stay unchanged. Muted Raindance Metal runs verified station service, pulse placement and detection, cloaking and firing reveal, and jammer activation.

Next connect serverCmdSetClientFav and checkInventory to persistent client fields, replace the temporary menu with the original GUI controls incrementally, and extend object dispatch and scheduling to remove the remaining special cases. Continue interpreter work before adding gameplay features.

Passed cargo fmt --check, strict Clippy, native syntax, 126 portable tests, 44 local installer tests, release build, script survey and git diff --check. Audible playback, multiplayer and complete original GUI behaviour remain unverified.

### Script validation of inventory favourites — 19 December 2026

Stock selections run createInvBanCount on a fresh offline client and then serverCmdSetClientFav, checkInventory, getArmorDatablock and InventoryScreen::updateHud. The client retains the script's indices, favourites, counts and HUD choices between stock selections. Active and queued snapshots survive reset separately. The base and deployable purchase callbacks receive a private copy of the validated fields. The first usable weapon follows the validated slot order. The temporary Practice and Motion Sensor kits bypass the favourite scripts, and the repair shortcut still overrides the validated pack on the purchase copy.

The host reads literal inventory arrays and armour slot limits from the supplied data. It assumes CTF and a male human player. SetLineHud and RemoveLineHud update a list of choices including the pack overflow. The temporary menu does not render those controls yet. The interpreter accepts numeric tab fields and supports strlen and getSubStr with character offsets. Exact encoding behaviour outside the stock lists is unverified.

The edited installer test changes checkInventory in memory to drop the Chaingun from one Assault kit. It checks the empty HUD slot, ammunition, weapon availability and removal of stale rows on switching to Scout. The four-map station test exercises queued orders across resets. Next extend interpreter scheduling and cancellation for equipment and station callbacks. Keep gameplay additions paused.

Passed formatting, strict Clippy, native syntax, 127 portable tests, 44 local installer tests, release build, script survey and diff check. The muted Raindance Metal preview acquired and deployed an inventory pack and reached station service. Multiplayer and original GUI rendering remain unverified.

### Scheduled native calls and cloak damage — 19 December 2026

src/script/events.rs provides bounded, owner-local simulation queues for setMoveState, delete and setCloaked. The host stages scheduled actions until the callback succeeds. Queues advance in whole simulation milliseconds and preserve insertion order at equal deadlines. Event IDs are local to a queue, with up to 128 pending actions and integer delays from 1 to 60000 ms. This is a subset of Torque scheduling. Global schedule, arbitrary delayed script dispatch, shared world IDs and exact original tick timing remain open.

- Station entry uses the scheduled movement changes. The installer test changes the script to queue multiple releases and cancel the earliest one. Sensor destruction stages deletion per sensor and uses the actual deadline for fading. The previously validated onDestroyed delay is still the fallback for a failed sensor callback.
- The firing callback carries its reCloak handle into the pack callback. The original Cancel now removes the event. Death, resupply, station entry and dropping the pack discard pending recloak state.
- The final surviving-hit branch of Armor::damageObject now runs with the applied amount, cloak state and station occupancy. Rust still resolves damage, death and the choice of branch. Pain audio is unbound and playPain is ignored here. In-memory edits change the conditional to use multiplication and an inclusive comparison, and the delay to an expression yielding 175 ms. Tests also check the station exemption and cancellation after a shot.

Next extend object method dispatch and Parent:: handling so the damage and deployable callbacks can run more of their original call chains. Keep new gameplay features paused.

Passed cargo fmt --check, strict Clippy, native syntax, 128 portable tests, 44 installer tests, release build, script survey and git diff --check. Muted Raindance Metal previews verified cloak activation, firing reveal and deployed station service. Multiplayer and audible playback remain unverified.

### Datablock dispatch and field deployment — 19 December 2026

Program::datablock links one concrete receiver per entry point. It checks the datablock name, className, native class and, for StaticShapeData, ShapeBaseData. A method call on that receiver starts at its most specific namespace and passes the object as argument zero. Parent:: starts after the calling function's namespace and uses the explicit argument list. Direct, nested and chained calls share object fields, call depth and instruction budget. This remains a partial class hierarchy. Other receivers still use native bindings. Package overlays and arbitrary live object dispatch are outstanding.

- The mortar executes its actual wrapper, including Parent::onFire. A registered projectile survives the wrapper falling through. The AI notification has no offline listener. Sensor destruction dispatches to the supplied ShapeBaseData parent, whose stock body is empty.
- The inventory pack and both sensor images run the original onDeploy and getInitialRotation methods. The motion image overrides the base rotation. The other two use the player's yaw through rotFromTransform. The pulse mounting axis now follows the script's upright rotation on slopes. Position in the player transform remains a placeholder for this rotation-only call. Shape energy recharge is accepted but not simulated.
- InventoryDeployableImage::testInventoryTooClose uses a radius search over offline station centres, all on the same team. Rust still handles raycasts, clearance, other obstruction checks, trigger geometry and animation. Next move more placement validation and station lifecycle calls to the interpreter and extend dispatch to multiple live receivers.

Synthetic tests cover inherited calls across three namespaces, dynamic method lookup from a parent, chained receivers, missing parents and bounded recursion. In-memory installer edits change a mortar wrapper's ammo consumption, add a parent deletion event, override pulse placement and halve the station spacing radius. The supplied scripts remain untouched.

Passed formatting, strict Clippy, native syntax, 129 portable tests, 44 installer tests, release build, script survey and git diff --check. Muted Raindance Metal runs verified pulse placement, charge use and detection, plus deployed station placement and service. Slope appearance, audible playback and multiplayer remain unverified.

### Placement decisions and deployed station opening — 19 December 2026

The stock field station, motion sensor and pulse sensor now enter ShapeBaseImageData::testInvalidDeployConditions on a deployment request. The script calls searchView and the placement tests, selects the failure reason and runs attemptDeploy and Deployables::displayErrorMsg. Its successful branch calls onDeploy in the same transaction. A failed attempt commits no pack, charge or object changes. The existing temporary HUD maps script outcomes to the offline error categories. There is no continuous red/green placement preview.

Rust supplies masked raycasts, radius queries and a provisional checkDeployPos. The offline queries cover terrain and interiors, the player, deployed sensors and stations, and the existing combat sweep. They approximate shape extents and station headroom. Vehicle, turret, force field and dropped-item searches are incomplete. The native storage cap is still 32 per group. A test-only synthetic motion pack fixture runs without installer scripts.

When a placed inventory station finishes the Deploy sequence, DeployedStationInventory::onEndSequence runs through Station, StaticShapeData and ShapeBaseData. The callback sets self power and creates, registers, positions and attaches the trigger. The simulation uses the resulting oriented box. The stock transform assumes upright station placement. Opening time still comes from the model. Station activation, energy adjustment and repair remain partly native.

The interpreter now supports bitwise OR, VectorOrthoBasis, VectorScale, VectorAdd and numeric text in mFloor. Script calls accept omitted trailing parameters and excess arguments as required by the supplied methods. Native entry calls still check argument count. In-memory installer edits move a rotated station trigger using arithmetic, change spacing and exercise sensor overrides through the complete placement chain. Next migrate stationReady and the activate sequence, including purchase, repair and delayed effect requests.

Passed cargo fmt --check, strict Clippy, native syntax, 131 portable and 44 installer tests, release build, script survey and git diff --check. Syntax coverage rose to 3712 of 3993 function bodies. Muted Raindance Metal checks passed pulse deployment and detection. The previous field preview pitch of -0.65 radians was rejected as obstructed and -0.48 was out of reach. Both retained the pack. At -0.55 it deployed, opened and reached service status 4. The new radius search includes player width for stations as it does for sensors. Exact clearance parity, audio and multiplayer remain unverified.

### Inventory station service callbacks — 19 December 2026

Fixed and deployed stations now run stationTriggered, onEndSequence and stationReady with shared fields for one visit. Normal departure runs stationFinished, endRepairing and stationTriggered(false). The script requests the activation thread and sound, chooses buyFavorites or buyDeployableFavorites and sets the repair rate. Combat stages the existing purchase interpreter's receipt so subsequent statements see the new armour, damage and energy capacity. An error before completion leaves combat inventory, health and energy unchanged. The fixed station's mFloor expression replaces the former Rust adjustment on armour changes.

The station queue handles temporary concealment, the arm sweep and beginPersonalInvEffect separately. The latter constructs the personal effect both in a load-time resource probe and at the scheduled time. Station concealment affects visibility and sensor detection independently of cloak-pack state. Leaving or losing power discards outstanding station actions. Rust still handles trigger overlap, power gating, animation clocks and continuous repair integration. One offline player and a single active visit are assumed. Full stationTrigger entry/leave rules, additional teams, weapon remounting and general object-bound scheduling remain open.

The edited_station_callbacks_stage_purchases_and_schedule_independent_effects installer test changes the station energy formula, repair rate and three delays in memory. It also forces an error after a purchase request to verify rollback. Next move the remaining fixed-station trigger creation and trigger entry/leave decisions into script execution.

Passed formatting, strict Clippy, native syntax, 131 portable tests, 45 local installer tests, release build, script survey and diff check. Four muted Raindance Metal runs sampled fixed-station concealment for 31 frames at 16 ms and up to 372 effect vertices. Fixed and deployed stations both reached service status 4. Audible timing and multiplayer remain unverified.

### Scripted station triggers — 19 December 2026

StationInventory::onAdd and its parents create and attach the fixed trigger in station-local space. The loader selects GameBaseData and ShapeBaseData setup and DefaultGame::stationOnEnterTrigger without starting a server. Both station types run stationTrigger::onEnterTrigger and onLeaveTrigger with dispatch to the concrete station datablock. The callbacks check power, place the player, start and finish service, unmount the weapon and choose a weapon on exit. Firing is blocked while unmounted.

Rust detects overlap and power changes, advances animation and applies selection through the weapon state machine. The offline host assumes a single friendly team and an undamaged station. Client HUD commands and messages are ignored. Target registration and station energy recharge are placeholders. Next extend receiver dispatch to allow the game-mode callback to share the trigger's object fields and execution budget. It currently runs separately and the default permission callback simply returns true.

In-memory installer tests changed the fixed trigger width and bypassed the power condition. They verified chaingun restoration and the slot-zero fallback after removing it from the kit. The walk-on test holds fire through movement unlock. Passed formatting, strict Clippy, native syntax, 131 portable and 45 installer tests, release build, diff check and script survey (3,712 of 3,993 bodies parsed, syntax only). Rechecked station tests after extending assertions. A muted Raindance Metal run reached status 4 for both types, with 31 concealed frames at 16 ms and 372 peak effect vertices. Audible timing, visual weapon transitions and multiplayer are unverified.

### Shared named receivers and game-mode permissions — 19 December 2026

Program::bound_callback can bind named objects alongside a datablock. Method lookup uses the receiver ID and lexical Parent:: calls retain the originating namespace. The station trigger now invokes Game.stationOnEnterTrigger through the same interpreter context, with the same fields, globals, native bindings, depth and instruction budget. Removed the separate game-mode interpreter invocation. Game is bound to DefaultGame for the offline range. Its fields live for the visit. A persistent game world and mode-specific inheritance remain open.

An in-memory edit to the supplied DefaultGame permission function reads the trigger's inStation write, queries live station power, tests the player team mask, stores the visitor and changes notDeployed. Both station kinds honour the change. Synthetic tests cover same-name methods on different receivers, object aliases, lexical parents and two calls that exceed the combined budget.

Added hexadecimal literals and bitwise AND. The interpreter assumes signed 32-bit masks, with AND binding tighter than OR and equality tighter than either. The f32 value representation rejects hexadecimal literals and bitwise results it cannot represent exactly. Original engine numeric and precedence parity remain unverified.

Passed formatting, strict Clippy, native syntax, 133 portable tests, 45 installer tests, release build and diff check. The survey accepts 3,779 of 3,993 function bodies for syntax, up 67. Muted Raindance Metal verification reached status 4 for both stations with 31 concealed frames at 16 ms and 372 peak effect vertices. Multiplayer remains unverified. Next support postfix updates inside expressions, including the original inventory HUD's addQuickPackFavorite call to getField with %i++.

### Expression updates and interior alarms — 19 December 2026

The interpreter now handles ++ and -- inside expressions, right-associative assignments, compound updates and writes through indexed receivers or method results. Receivers and subscripts are evaluated once. The expression yields the updated value. Evidence includes scripts/inventoryHud.cs reading the type at %i and the following equipment at %i++, scripts/aiChat.cs starting a table at -1 and scripts/controlDefaults.cs comparing updated weapon indices with slot limits. This interpretation has not been checked against the original executable. Ambiguous negated assignments in server.cs remain unsupported.

The new local quick-pack test runs the supplied addQuickPackFavorite and checkPackValidity with the inventory screen closed. A test host captures the outgoing favourite locally. It checks the armour and weapon survive a pack change, verifies a Scout restriction and changes the restriction in memory. This does not connect a new menu or execute live network commands.

InteriorInstance::powerCheck now executes in the interpreter with setAlarmMode bound to a temporary interior. Fresh executions for zero through eight active sources populate the existing renderer lookup table. The stock callback only uses the count. Per-instance state and side effects across power changes are outside this model. A modified power.cs test calls a new helper with an incremented argument and changes the alarm mask from 1 to 3.

Next investigate GameBase::isPowered and the SimGroup power count in scripts/power.cs. Station entry currently gets a native boolean from the offline source mask. Preserve the distinction between group power and a deployed station's selfPower field.

Passed formatting, strict Clippy, native syntax, 136 portable tests, 46 installer tests, release build and diff check. The parser accepts 3,921 of 3,993 original function bodies for syntax, up 142. A muted Raindance Metal run reached status 4 on both station types with 31 concealed frames at 16 ms and 372 peak effect vertices. Alarm lighting was verified through the mode table and generator tests. Live lighting changes and multiplayer remain unverified.

### Scripted station power — 19 December 2026

Mission parsing preserves each station's ancestor path with the local generator bits and providesPower flag for each group. The power host exposes that path and its generators to SimGroup::powerInit. Instances reuse a linked method table while retaining separate field storage and receiver IDs. Generator::isPowering queries live disabled bits, including manual outages. GameBase::isPowered evaluates the count and selfPower for trigger entry. DeployedStationInventory now reaches GameBase::setSelfPowered and the static shape gainPower callback during deployment. The resulting selfPower field is carried into entry.

Fixed pads cache the last outage snapshot. A changed mask reevaluates initialization for the relevant groups. This does not yet simulate a persistent mission tree receiving SimGroup::updatePowerCount notifications. Only the groups and generators needed for a station are enumerated. Generator power notifications have no additional audiovisual effects in this host. The existing simulation owns generator playback. Permanent supply comes from mission properties. A group without any sources can now differ from permanent supply even when both have zero generator bits.

The Metal station indicators use a table of 256 outage states per fixed pad, generated with the same script evaluator at map load. Each relevant subset is evaluated once per pad. The shader indexes by station ID and the combined manual and disabled generator mask. This assumes a static mission hierarchy and the current eight-generator cap. Interior lighting retains its separate script-derived alarm table.

In-memory edits to power.cs changed generator eligibility, permanent supply, the minimum source count and deployed self-power. The installer tests check all 256 masks on 30 stations across Raindance, Titan, Archipelago and Dangerous Crossing. Passed formatting, strict Clippy, native syntax, 136 portable tests, 47 installer tests, release build, script survey (3,921 of 3,993 bodies parsed) and diff check. A muted Raindance Metal preview checked the light buffer, cycled fixed station status 4 to 1 to 4 and reached status 4 on a deployed pad. Pixel brightness, audio and multiplayer remain unverified. Next connect generator transitions to persistent SimGroup::updatePowerCount and powerCheck notifications and compare against these snapshots.

### Persistent generator and station notifications — 19 December 2026

Fixed stations now share persistent SimGroup identities with their generators. The interpreter links multiple concrete datablocks, GameBase and SimGroup methods and the SimObject fallback in one scene callback. Power initialization runs once. Changes in the combined disabled and manual outage mask run Generator::onDisabled or onEnabled, incPowerCount or decPowerCount, SimGroup::updatePowerCount and child powerCheck callbacks. Generator destruction after disablement does not subtract another source. Group counts survive player placement and respawn. Simultaneous changes run in generator index order. A failed callback rolls back the batch.

Station::onLosePowerDisabled receives the current visitor, inventory, weapon and repair state. It can end repair, uncloak the player, clear occupancy and remount a weapon. Player-mode Metal indicators use packed bits from the live setPoweredState calls. Free-camera outage preview retains the snapshot tables. The grid includes generator and station branches. Other mission objects, including interior alarm lights, still use their existing paths. Combat, sound and model playback still handle physical generator damage, energy depletion and audiovisual effects. Client key and HUD messages have no network transport.

The persistent grid test compares service power and light bits with independently initialized snapshots for every outage mask on four maps. It checks occupied shutdown, repair cancellation and chaingun restoration. An edited power.cs subtracts two sources on disable and adds one on repair to distinguish persistent updates from fresh initialization. An injected error after dispatch checks rollback. Next bring InteriorInstance::powerCheck into the same notification tree and compare live alarm changes against the existing table.

Passed formatting, strict Clippy, native syntax, 136 portable and 49 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). The Archipelago combat test checks the four affected station lights at generator disablement, partial reconstruction and repair. A muted Raindance Metal preview confirmed live light bits 15 to 0 to 15, service status 4 to 1 to 4 and deployed service status 4. Empty test worlds skip mission power initialization so standalone field stations continue working. Pixel brightness, audio timing and multiplayer remain unverified.

### Persistent interior alarms — 19 December 2026

Interior instances now retain their mission group and identity alongside generators and stations. SimObject::powerInit leaves an interior in its initial normal state. SimGroup::updatePowerCount dispatches InteriorInstance::powerCheck to each child. The setAlarmMode binding changes the interior's bit in the staged grid, with the same commit and rollback as the other power callbacks. The player renderer consumes these bits. Free-camera preview keeps the count-based lookup table. DIFs without a switched lightmap retain normal lighting. The material layer's integer part remains intact for collision and texture selection. Thirteen fractional bits store the instance index for powered surfaces, limiting this format to 8,192 interior instances.

Tests compare the live alarm bits against the preview for all 256 masks on each of four maps and during generator damage and repair on Archipelago. An in-memory callback edit gives one of 35 interiors sharing a group an independent alarm decision. A failed notification leaves alarm bits unchanged. In a muted 640 by 400 Raindance Metal capture, normal lighting returned byte-for-byte after repair of a manual outage. The red alarm frame matched the preview byte-for-byte. Overriding only the live bits while leaving the outage mask clear reproduced that red frame.

Passed formatting, strict Clippy, native syntax, 136 portable and 49 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). Networking and comparison with the original executable remain unverified. Next move generator state decisions in src/generator.rs to StaticShapeData::onDamage, preserving single-blast behaviour and the distinction between partial reconstruction and full power restoration.

### Generator damage and repair — 19 December 2026

GeneratorLarge now resolves onDamage through the datablock method chain to StaticShapeData::onDamage. Direct fire, splash and repair run the callback when hull damage changes. Shield absorption stays native. The callback sees the previous damage state and new damage level. Its state changes, level adjustments and secondary blast request commit together on success. Grid notifications continue to use the resulting disabled bits. Wreck visuals and sound follow destruction independently of the blast request.

The interpreter can defer selected global calls to a host. The generator host accepts one pending RadiusExplosion per generator at its world-box centre with the original source and explosion damage type. Combat consumes it after projectile processing. Radius, damage and impulse come from the call. The existing blast path still evaluates the script's damage expression and uses native target selection, coverage and impulse handling. Next execute the full RadiusExplosion helper with container search and coverage bindings, checking the difference between box distance and centre distance for impulse.

The Archipelago pair test exposed a lost HUD refresh on repeated hits to a wreck. Restored the refresh without repeating the blast. In-memory changes to staticShape.cs altered the equality boundary on hit and repair, suppressed the blast while retaining destruction, doubled the requested impulse and forced rollback on an unavailable method after the blast request.

Passed formatting, strict Clippy, native syntax, 136 portable and 50 installer tests, release build, diff check and the script survey (3,921 of 3,993 bodies parsed). No desktop, original executable or network comparison in this pass.

### Scripted generator blast search — 19 December 2026

Generator secondary blasts now execute RadiusExplosion from projectiles.cs in src/combat/radius.rs, including both target loops, the damage formula, the coverage check, Armor::shouldApplyImpulse and GameBaseData::shouldApplyImpulse. The interpreter supports VectorSub and dispatching selected methods to the host. The host stages damageObject and applyImpulse until RadiusExplosion returns successfully. Failure discards those effects. Generator destruction has already committed at that point.

The offline container includes the player, live practice targets and intact deployed sensors. Sensor distances use the oriented hull. The direction of player knockback uses the centre, while the script uses distance to the nearest point on the box for its magnitude. A box edge five units away in a ten-unit radius receives 50 of a 100-unit impulse. The native coverage estimate still casts one ray to the centre. Terrain and interior masks now filter it separately, with untagged structure geometry counted as interior. Only the player has dynamic impulse response. Mounted targets, vehicles, other base objects and chain reactions remain outside this search. The blast host exposes the stock unset sensor impulse field as empty.

In-memory script edits changed damage selection, impulse strength and whether a wall blocked damage. A deliberately failing callback left player health and velocity unchanged. The full offline capacity of 64 sensors, 12 practice targets and one player exceeded the standard 8,192 instruction budget. RadiusExplosion now adds a bounded 256 instructions per candidate up to 128 candidates. The crowded test verifies all 90 damage and impulse requests.

Next link ProjectileData::onExplode to the same search for weapon blasts. Add generator targets, damage types and source attribution, then compare self-damage and disc-jump traces before changing the established movement response. Weapon blasts still use the previous path and damageObject still routes to native damage handling.

Passed formatting, strict Clippy, native syntax, 137 portable and 52 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or network comparison in this pass.

### Projectile explosion callbacks — 19 December 2026

DiscProjectile, BasicGrenade and MortarShot now resolve onExplode through their datablock and native projectile class to ProjectileData::onExplode. The interpreter links RadiusExplosion as a script helper. It sees the projectile, its owner, impact position, hasDamageRadius, damage radius, indirect damage, impulse and damage type. The unused modifier argument defaults to one. The projectile search includes generators alongside sensors, practice targets and the player. A projectile whose practice shooter has died retains a separate owner ID. Chaingun direct hits still follow their existing path.

Removed the separate %amount extraction and the Rust weapon blast loops. A surface impact offsets only the coverage ray to avoid starting inside a wall. Offline self-blasts use the existing eye minus 0.8 vertical reference point for distance and direction. Incoming blasts use the player box. Damage callbacks are still staged as native effects, with the existing shield handling and unscaled self-damage. Other practice targets still have no dynamic impulse response. Next execute Armor::damageObject with client and team bindings and compare damage scaling, shields and cloak reactions. StaticShapeData::damageObject is also outstanding.

Four downward light-armour disc shots on a synthetic floor with stock settings hit on zero-based ticks 2, 3, 5 and 8 both before and after migration. The maximum velocity component difference was below 0.000002. Remaining health at angles 0, 0.5, 1 and 1.25 radians from down changed from 0.23667, 0.26451, 0.37649 and 0.55869 to 0.22747, 0.25197, 0.35051 and 0.51084 as the stock falloff now governs self-damage. These are comparisons against our earlier prototype. Tests also exercise all three blast weapons against all armour classes, an inactive radius flag, a datablock override and in-memory edits to the script's damage, impulse and source selection.

Passed formatting, strict Clippy, native syntax, 137 portable tests, 54 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or network comparison in this pass.

### Armour damage, shields and landings — 19 December 2026

The player and practice bodies now execute Armor::damageObject from the supplied player.cs. Each male armour datablock resolves the callback through its class chain. PlayerData inherits ShapeBaseData methods, so checkShields executes in the same interpreter invocation with shared fields and staged energy, flash, health and cloak events. This replaces the previous extraction of the final surviving-hit branch and separate Rust scaling. Self-blasts now receive the armour's damageScale, including medium and heavy disc resistance. Incoming shots carry their source identity, position and momentum. Armour damage is committed per victim after successful callback return.

On landing, native collision still gates minImpactSpeed and supplies the excess speed to Armor::onImpact, preserving the earlier threshold assumption. The script multiplies by speedDamageScale and calls damageObject with Ground, source zero. The previous shield binding used Impact, which damageTypes.cs identifies as object-to-object damage. Exact original velocity inputs remain unverified.

Offline bindings model unmounted actors. The victim and shooter share a client on self-hits, distinct combatants are opponents, and generator explosions have no client. Game scoring notifications, damage-location reporting, body breakup and pain voices remain stubs. Client metadata writes are local to the callback. The renderer does not consume the staged damage flash. Native death cleanup and the existing respawn timer remain. Next move StaticShapeData::damageObject into the interpreter for generators and deployed sensors, checking shield overflow, disabled objects and friendly protection.

Tests exercise six damage sources across three shielded profiles, ground impacts, edited friendly-fire checks, altered applyDamage amounts and surviving-hit cloak timing. A forced failure after shield depletion, health loss and scheduling a recloak left health, flash, energy, shield state and cloak events unchanged.

Passed formatting, strict Clippy, native syntax, 137 portable tests, 55 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). Desktop behaviour, original executable parity and networking remain unverified.

### Static equipment damage — 19 December 2026

GeneratorLarge, DeployedMotionSensor and DeployedPulseSensor now execute StaticShapeData::damageObject for bullet and blast damage. Generator shields use ShapeBaseData::checkShields, and Game resolves to DefaultGame for allowsProtectedStatics. The host supplies the damage type, hit position, attacker, team, simulation time and live object state. Damage and any resulting StaticShapeData::onDamage changes commit together. Sensor operation and repair now follow the scripted Enabled, Disabled and Destroyed states. The native bank still handles recharge, power bits and queued generator blasts. There is no static shield flash rendering. Last-attacker fields are local to the hit.

The offline range has no mission team assignment for the player. Generators are neutral, player-deployed sensors are friendly, practice shooters are opponents and generator blasts have no client. Friendly protection is tested with an assigned team. A friendly hit stopped at 0.80 before the 0.85 generator shutdown threshold. An enemy could then disable and destroy it. In-memory script edits halved hull damage after shield overflow, protected a generator before any shield expenditure and left both sensor types enabled after a hit that originally disabled them. Tests cover callback failure, sensor repair, the separate generator explosion and the Archipelago pair.

Next move repair target validation and beam start and stop decisions out of movement.rs into RepairGunImage::onValidate, onRepair, startRepairing and stopRepairing in repairPack.cs. Keep ray casting and the native repair rate integration separate from the script decisions.

Passed formatting, strict Clippy, native syntax, 137 portable tests, 56 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No desktop, original executable or multiplayer comparison in this pass.

### Repair gun script execution — 19 December 2026

RepairGunImage now executes its mount and unmount callbacks and the original stateScript entries for ActivateReady, Validate, Repair and Deactivate. The interpreter follows startRepairing and stopRepairing in repairPack.cs. The scripts select the target, check cutOffEnergy, change the repair rate and create or delete a RepairProjectile. The offline host stages fields, rate, image flags and beam identity for each step. Failed callbacks stow the tool and wait for trigger release. ContainerRayCast observes the script masks. Its result supports object method calls, firstWord and getWords. The string "0" is false in conditions, as used when an interior or terrain ray blocks a repair beam.

The host still integrates the selected rate using the provisional 32 ms energy interval and drains the image's configured energy. It uses the eye as muzzle and runs the active validation or repair callback each 8 ms step for immediate aim changes. The original Validate and Repair states each declare a 0.2 s timeout. Actual callback cadence and native beam tracking remain unverified. The current host represents a human client. AI repair, vehicles, game scoring and script-driven client messages remain outside this path. Practice armour can now receive a repair beam. Its label uses the temporary HUD.

Tests cover self-repair at the energy boundary, release, changing targets while held, an intervening wall, both sensor types, Archipelago generator recovery and pack removal. In-memory edits changed the cutoff comparison and doubled the self-repair rate. A deliberately unsupported call after starting repair left health and energy unchanged. Switching targets can remove the old beam and install the new rate in one callback while imageLoaded is briefly false. The host now applies the new rate in that step.

Next extend the image state runner to handle independent imageLoaded and ammo flags, stateTransitionOnNotLoaded, state energy drain and repeating repair callbacks. Compare the original 0.2 s states against the immediate beam loss and reacquisition tests before changing the offline timing.

Passed formatting, strict Clippy, native syntax, 137 portable tests, 57 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No desktop, original executable or multiplayer comparison in this pass.

### Repair gun image state timing — 19 December 2026

RepairGunImage now uses the shared image state runner. Its table supplies the transitions, entry scripts, timers and stateEnergyDrain. The host derives the energy availability flag from minEnergy, separate from the loaded flag written by TorqueScript. The stock ActivateReady no-ammo self-transition parks until energy recovers. Validate and Repair repeat on their 0.2 s timeouts. Energy cost is integrated over time spent in each state, including steps crossing a timeout.

The previous 8 ms validation loop is gone. The native beam still checks contact between script calls using the combined search and obstruction masks observed in the callback. A wall or missed aim immediately suspends healing and hides the beam. Returning to the same target before the next callback restores contact. Selecting a different target can take up to one script interval. Trigger release interrupts the stock repair state. Pending changes to the temporary pack toggle are separate from stateAllowImageChange handling for ordinary weapons.

Provisional offline choices include interruptible timed states for the repair image where stateWaitForTimeout is omitted, sampling energy availability once per 8 ms step and deferring further transitions after a callback clears the trigger until the next input sample. Existing projectile images retain their previous wait default. A portable test covers split-step drain and independent loaded transitions. An installer test changes the validation timeout from 200 to 40 ms and scan drain from 3 to 6 in memory. Retries move from 25 to five steps and scan cost doubles.

Next move the repair pack toggle into RepairPackImage activation and deactivation scripts, with native mount and unmount bindings. Preserve trigger suppression when changing weapons or losing the pack.

Passed formatting, strict Clippy, native syntax, 138 portable tests, 57 local installer tests, release build, diff check and script survey (3,921 of 3,993 function bodies parsed). Desktop feel, original engine timing and multiplayer remain unverified.

### Repair pack activation and weapon mounting — 19 December 2026

The repair toggle now supplies a trigger to the original RepairPackImage table. The shared runner accepts scripted images without Ready or a firing slot and follows an immediate timeout back to Idle when a duration is omitted. It checks these edges for instantaneous cycles. Ordinary projectile images still require a firing slot. The stock onActivate and onDeactivate callbacks decide whether to call mountImage or unmountImage. The offline host exposes the equipped image name from its graph and runs the gun mount or unmount callback after the pack callback succeeds. Slot and field changes are staged together.

Pack loss during repair runs RepairPackImage::onUnmount. Selecting a carried weapon, entering a station or dying also stows the gun through its unmount callback. Forced removal clears the tool even if script cleanup fails. Holding fire across an unmount requires release before the regular weapon can fire. The pack table advances on trigger changes only. Its stock states have no timed waits or drain. Pilot checks assume an on-foot player. Arm thread requests, reticle and icon commands and client messages are still stubs. Callback order relative to nested native mount calls in the original engine is unverified.

A portable test checks repeated trigger changes and rejects a zero-duration timeout cycle. The installer test removes the mount request in memory, injects a failing call after it, traces gun callbacks through script fields, removes the pack during healing and checks weapon selection with fire held through release and a new shot.

Next migrate shield pack activation and drain to ShieldPackImage. Its no-ammo transition runs a deactivation callback that clears the trigger. Account for that callback when checking instantaneous cycles and retain a bounded runtime guard.

Passed formatting, strict Clippy, native syntax, 139 portable tests, 57 installer tests, release build, diff check and script survey (3,921 of 3,993 function bodies parsed). No live desktop, original executable or multiplayer comparison.

### Scripted shield pack state and drain — 19 December 2026

The shield toggle feeds the ShieldPackImage trigger. The shared image runner now has a latched trigger mode that applies setImageTrigger writes before testing the next edge. This lets onDeactivate clear the trigger on energy loss, then follow the immediate timeout to Idle. Load-time cycle detection stops at entry scripts for latched images because those callbacks may change inputs. A 64-transition runtime guard rejects nonterminating callback paths. Shield fields, cursor, trigger and energy changes are staged until the whole step succeeds.

ShieldPackImage::onMount and onUnmount run on supply, pickup and removal as appropriate. The original stateScript callbacks write the isShielded field used by the damage path and HUD. The current state supplies stateEnergyDrain independently. Damage and drain both recheck minEnergy before the next hit. The offline host assumes energy at the minimum qualifies, charges the current step and checks again when it crosses the threshold. Messages and icon commands remain stubs. The client HUD is still temporary.

An installer test switches isShielded off inside onActivate and doubles the drain. The pack draws 4.5 energy in a quarter second without granting protection. Raising minEnergy from 3 to 12 moves the cutoff. A portable test verifies trigger release and rollback if a callback leaves a no-ammo loop running. Existing shield tests exercise jetting, disc jumping, dropping and picking up the pack, shield overflow and all three armour profiles.

Next apply latched image transitions and state drain to the cloaking and sensor jammer packs, reusing their existing interpreted callbacks and preserving delayed recloak and cancellation.

Passed formatting, strict Clippy, native syntax, 140 portable tests, 58 installer tests, release build, diff check and script survey (3,921 of 3,993 function bodies parsed). Desktop feel, original engine timing and multiplayer remain unverified.

### Cloak and sensor jammer state tables — 19 December 2026

The shared latched image runner now executes CloakingPackImage and SensorJammerPackImage state transitions and dispatches stateScript by slot. Both packs use the same energy accounting and immediate no-ammo check as the shield pack. Supply and pickup mount the image. A station entry releases its trigger. Replacement, death and throwing the pack release the trigger before unmount. The jammer has no supplied onMount. The existing preload probes still resolve icon and sensor assets.

A pending recloak does not release the trigger. State drain continues through the reveal. The host stages object fields, trigger, cursor, energy and recloak events until the transition chain succeeds. The deactivation script cancels the pending event on release or exhaustion. Edited installer scripts change the two drains to 16 and 8 and disable their visible effects. The enabled state still costs 4 and 2 energy per quarter second respectively. Other tests cover the original firing and damage reveals, depletion and removal during a pending reveal, and same-step rejection of a heavy trying to activate the cloak.

The on-foot host still returns true for canCloak. It records setPassiveJammed from the cloak mount callback. The sensor model currently only consumes active jamming and concealment. Actual jamming-field restrictions, original tick ordering and network behaviour are unverified.

Next move EnergyPackImage mount and unmount execution from loadout precomputation to live pack changes. Preserve the current protection against stacking recharge bonuses on repeated supply, pickup and respawn.

Passed formatting, strict Clippy, native syntax, 140 portable tests, 58 installer tests, release build, diff check and script survey (3,921 of 3,993 function bodies parsed). No desktop, original executable or multiplayer comparison.

### Live energy pack recharge and backpack slots — 19 December 2026

EnergyPackImage::onMount and onUnmount are linked once and executed when the offline player's pack changes. Removed the per-loadout energy_rate and the movement branch that selected it. Each player carries a live recharge rate and script fields, including hasEnergyPack. The script sees the current energy level and rate. Repeated mounts are idempotent. A failed callback discards staged changes and the simulation restores the armour's base rate. Removal checks that the original rate was restored within floating point tolerance. This assumes a single recharge modifier. The offline 32 ms integration interval is unchanged.

The ordered loader now visits scripts/item.cs from CreateServer and registers its functions once. It assigns $WeaponSlot = 0, $AuxiliarySlot = 1 and $BackpackSlot = 2. The pack image callback argument comes from the loaded backpack global, independent of the model mountPoint. Repair, shield, cloak and jammer bindings now use that same value. Item audio profiles use the ordered declarations.

The installer exchange test exercises repeated supply, armour changes, resetting the player and dropping and retrieving the pack. An additional test changes $BackpackSlot to 4 in memory, scales the bonus by current energy and saves it in a player field. Three mounts at different energy levels produce distinct bonuses. Duplicate mount requests leave the rate unchanged. Unmount sees the new energy level and removes the original bonus. A portable test rejects an unmount callback that fails to reverse the boost.

Next migrate ammunition transfer during pack throws and pickups from the native surplus calculation to the AmmoPack callbacks. Keep the existing capacity checks and tests for partially spent ammunition.

Passed formatting, strict Clippy, native syntax, 140 portable tests, 59 installer tests, release build, diff check and script survey (3,921 of 3,993 function bodies parsed). No desktop, original executable or multiplayer comparison.

### Scripted ammo pack transfers — 19 December 2026

Thrown ammo packs execute AmmoPack::onThrow, dropAmmoPack and AmmoPack::onInventory. Pickup runs the inventory and pickup callbacks. Item::schedulePop supplies the loose pack's fade and delete times. The player follows Player::maxInventory and ShapeBase inventory methods from inventory.cs. The interpreter resolves script-held ammo names as method receivers and lets native loose-item methods share staged inv[] fields with direct script access. Failed calls strand no partially updated ammo counts. A failed pickup leaves the pack in the world.

Signed ammo fields preserve the difference between -1 for exhausted types and 0 for uninitialized stock. Only disc, chaingun, grenade launcher and mortar ammunition persist. Unsupported ammo types have zero capacity. Hand grenades, repair kits, mines and client HUD callbacks remain outside this transfer path. Native code still supplies the backpack slot state, sound playback, world physics and contact timeout. Item and armour ammo notifications are stubs. The current throw path expects a fade ending at deletion.

The station favourites test checks a partially spent mortar pack on Raindance, Titan, Archipelago and Dangerous Crossing. A new installer test checks exhausted and fresh slots, capacity limits, spending ammo between drop and pickup, in-memory edits to dropAmmoPack, onPickup and ShapeBase::incInventory, and failure rollback. Portable tests use synthetic callbacks.

Next execute ShapeBase::throwObject for the on-foot throw impulse, placement and callback dispatch. Replace the inventory.cs token extraction for speed and lift while retaining collision integration in Rust.

Passed formatting, strict Clippy, native syntax, 140 portable tests, 60 installer tests, release build, diff check and script survey (3,921 of 3,993 function bodies parsed). No desktop, original executable or multiplayer comparison.

### Scripted pack throw placement and impulse — 20 December 2026

All nine carried packs now execute ShapeBase::throwObject for live on-foot throws. The shared host in src/settings/pack_transfer.rs supplies player bounds, aim, velocity and item state. The interpreter supports getBoxCenter. The script sets the transform, requests collision timeout, applies impulses and dispatches onThrow, including ammo and sensor overrides. Item::schedulePop supplies fade and deletion times. The host stages these effects and pack contents together. Removed the inventory.cs speed and lift extraction.

Rust integrates impulse using item mass and handles gravity and collision. The owner collision timeout is estimated at 0.5 seconds when requested. AIThrowObject is a stub. Rotation, corpse and flag throws remain outside this path. Timed drops still expect fading to end at deletion.

Installer tests cover all nine packs, downward aim and inherited velocity. In-memory edits changed the spawn position, used arithmetic for throw speed, added a second impulse and removed the collision timeout. Next trace Pack::onCollision and ShapeBase::pickup to move pack eligibility and transfer decisions out of the contact loop.

Passed formatting, strict Clippy, native syntax, 140 portable tests, 61 installer tests, release build, diff check and script survey (3,921 of 3,993 function bodies parsed). No desktop, original executable or multiplayer comparison.

### Scripted loose pack pickup — 20 December 2026

The contact loop now runs Pack::onCollision and ItemData::onCollision for all nine thrown packs. Player::pickup checks the mounted backpack and pilot status. ShapeBase::pickup, incInventory, maxInventory and setInventory use the current armour's datablock limits and dispatch the pack's onInventory and optional onPickup. Sensor charges and ammunition transfer within the same call. Only publish the changes after successful execution, item deletion, mounting and inventory validation. The existing native pickup sound follows the script's serverPlay3D request.

Rust still detects contact, checks visibility, approximates the owner timeout and supplies the station mount and backpack state. This path models a living offline player, no vehicles or deployed satchel, and loose items only. Client messages, backpack HUD calls and armour inventory notifications remain stubs. Static mission items and respawn are outside this path.

Installer coverage exercises all nine packs against three armour profiles with a free slot, occupied slot and mounted player, plus an in-memory change to ShapeBase::pickup that refuses a normally valid pickup. The portable cloak test switches armour profiles to exercise the synthetic capacity table.

Next trace serverCmdThrowPack, ShapeBase::throwPack, throw, throwItem and decInventory to move item creation and pack removal into the same scripted transaction as throwObject.

Passed formatting, strict Clippy, native syntax, 140 portable tests, 62 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No desktop, original executable or multiplayer comparison.

### Scripted throw command and loose item creation — 20 December 2026

The offline throw input executes serverCmdThrowPack, ShapeBase::throwPack, throw, throwItem, throwObject and decInventory. The shared inventory host binds the control object, mounted image and slot, new Item, MissionCleanup.add and unmountImage. The original callbacks now remove the pack, transfer sensor charges and ammo, and request the throw sound through the local client's play3D. The viewer no longer infers a throw from the loose item count.

Stage one item matching the worn pack. Require cleanup registration, zero remaining pack inventory and image removal before committing the item, ammo, charges, random stream or sound. The native adapter still guards health, station use and the 16-item display pool. Only loose pack items with Z-axis rotation are supported. The provisional deterministic random stream is independent of firing. Treat the constructor's angle as clockwise degrees and preserve it across the position-only setTransform. The Metal viewer rotates the mesh and normals about the existing pivot.

The installer tests run the full command for every carried pack and check an edited 90-degree rotation. Command cancellation, missing registration, zero decrement, invalid datablock and failure after removal all leave the original ammo untouched. The windowless dropVertex and armourFragment pipeline compiled on the M1 Pro. Live rotation and sound, the original executable and multiplayer remain unverified.

Next trace useBackPack and ServerCmdStartUseBackpack / ServerCmdEndUseBackpack in controldefaults.cs through the player use path and Pack::onUse. Check the actual input route before replacing the manual pack trigger toggle.

Passed formatting, strict Clippy, native syntax, 140 portable tests, 63 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed).

### Scripted backpack input — 20 December 2026

AppKit sends separate key-down and key-up events for 5. The station order menu keeps its existing shortcut. The loader selects useBackPack, ServerCmdStartUseBackpack and ServerCmdEndUseBackpack from scripts/controldefaults.cs without running the rest of the input setup. The offline commandToServer host accepts only those two backpack commands. Server execution follows Player::use, ShapeBase::use and the mounted datablock's onUse method. Object IDs now convert to decimal text for TorqueScript string comparisons.

Pack::onUse reads and changes the image trigger. Repair, shield, cloak and jammer use their existing image sessions. The station restriction comes from Player::use. Passive packs have no active image session. The offline host assumes a living on-foot player, no vehicle and no deployed satchel. Script errors discard staged trigger writes.

The start and end commands change client.deployPack. For sensors and inventory stations the simulation holds a pending trigger and sends the release aim and deploy flag to placement validation. Direct placement helpers remain available for windowless tests. There is no continuous placement feedback while holding the key yet. Next execute ShapeBaseImageData::onActivate and the scheduled testInvalidDeployConditions checks while held, including cancellation on lost focus, unmount and station entry.

Tests cover all nine packs, an empty slot, station refusal, scripted changes to trigger assignment, client command routing and release, failure after a trigger request, release aim and duplicate releases.

Passed formatting, strict Clippy, native syntax, 140 portable tests, 64 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No desktop, original executable or multiplayer comparison.

### Scheduled deployment preview — 20 December 2026

Holding 5 with a sensor or inventory station runs the mounted datablock's onActivate and testInvalidDeployConditions. The placement host now uses the loaded backpack slot and honours the trigger reset, schedule and cancel calls. The preview retains the script's deployCheckThread, deploySensor and event queue. Stock checks request 25 ms. The offline 8 ms step spends elapsed time up to each deadline and applies the remainder to the next event. Preview cannot commit a placement or spend charges. Release validates the current aim immediately, then clears the preview. This timing is an offline choice. Reset, death, entering a station, throwing the pack and loss of the held key cancel the checks. The native view clears held keys on menu entry and focus loss, which the simulation observes at its next update.

The loader runs selected literal addMessageCallback statements from scripts/client.cs through the interpreter. The registered client callbacks set visibility and colour on the deployment HUD object. Read the centred, non-pulsing HudPulsingBitmap named deploySensor from gui/playgui.gui for bitmap, extent and opacity. The AppKit overlay tints the original hud_ping image at the aim point. Support is limited to this GUI control. A windowless AppKit probe using the actual drawing code and PNG produced 936 green pixels and 4,689 transparent pixels at 75 by 75. Desktop alignment, third-person projection and live input remain unverified.

Installer checks cover a held pulse pack changing from red to green across the first deadline, the next deadline at 50 ms, no charges spent before release, cancellation and throwing a held station. In-memory edits to the interval, message registration, sender and HUD colour produced 37 ms and the edited colour. A portable test checks registration order and exclusion of unselected and nested calls.

Next carry Deployables::displayErrorMsg output through messageClient so release failures can use the supplied text and sound instead of the temporary generic deployment errors.

Passed formatting, strict Clippy, native syntax, 141 portable tests, 64 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No original executable or multiplayer comparison.

### Deployment failure messages and sounds — 20 December 2026

On release the placement host forwards the original messageClient arguments into an isolated message.cs module. Its addMessageCallback populates the script callback table. clientCmdServerMessage uses dynamic call() to run the default handler and the selected client.cs deployment handlers. Dynamic targets are restricted to linked functions and share the existing interpreter budget. The local command boundary expands positional arguments once, pads missing values and discards extras. detag receives the already expanded string. defaultMessageCallback separates the WAV request and checks its duration against the script global. addMessageHudLine writes to a one-line HUD binding. Other gameplay hosts still have their own message bindings.

The temporary AppKit label shows the supplied failure text without its leading colour code. It holds up to 255 UTF-8 bytes. Only engine unavailability has a local fallback hint. The non-spatial audio adapter uses a shared bank of local audio/fx/misc WAVs and accepts the observed PCM header layout. A missing, unsupported or overlong clip leaves the text visible. The native player copies the selected bytes during the synchronous update. A windowless AVAudioPlayer probe opened the original 0.737-second error sound and a 0.512-second alternate beep. Live display and audible playback have not been checked.

Tests cover one-shot delivery, silent preview, success and cancellation, bounded nonrecursive substitution, original error text, edited text and sound, and changes to the script's WAV duration limit. Next share this message path with ItemData::onCollision and read pickupName from the pack datablocks so pickups can display their scripted messages.

Passed formatting, strict Clippy, native syntax, 142 portable tests, 65 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No original executable or multiplayer comparison.

### Scripted loose pack notifications — 20 December 2026

All nine carried pack types use the supplied datablock pickUpName during ItemData::onCollision. The transfer host stages messageClient calls with the pickup. The common server and client message programs now accept the invoking scene's local client ID. Resolve the message before committing the item removal, ammo, charges and sound. Failed and refused pickups leave no notification. The original serverPlay3D request still provides the pickup sound separately.

The viewer drains HUD messages after simulation so ordinary movement can produce a notification without a key event. Deployment and pickup notices use the same temporary one-line label and optional message audio. A pending deployment notice takes priority, leaving a simultaneous pickup for the next frame. The complete original message HUD and history are outstanding.

Installer tests check each stock name and one message per successful collision across armour profiles. In-memory edits to both the energy pack name and item.cs wording change the rendered text. The station favourites test checks the pickup delay, the single notification and separate sound request on Raindance, Titan, Archipelago and Dangerous Crossing.

Next connect stationTrigger::onEnterTrigger denial and power messages through the same transport and check that remaining inside a trigger does not repeat a notification every simulation step.

Passed formatting, strict Clippy, native syntax, 142 portable tests, 65 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or multiplayer comparison.

### Scripted inventory station feedback — 20 December 2026

stationTrigger::onEnterTrigger sends messageClient through the shared server and client message scripts even when service never starts. The temporary HUD and message audio player receive the result once per denied contact. Leaving the trigger or changing grid power allows a fresh attempt. Silent refusals still retry as the player slows. Offline stations remain friendly and undamaged. Tests supply hostile, neutral, disabled and undeployed states to the original callbacks.

Installer tests cover denial priority, edited wording, leaving and re-entering, repeated overlap and power restoration. AVAudioPlayer opened the supplied station denial WAV (0.746 seconds, mono). The original HUD and its CloseHud behaviour remain outstanding.

Next connect repairpack.cs activation, targeting and completion messages to the same interpreter path.

Passed formatting, strict Clippy, native syntax, 142 portable tests, 66 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or multiplayer comparison.

### Scripted repair pack feedback — 20 December 2026

RepairPackImage and RepairGunImage now stage messageClient calls during image changes and timed callbacks. Successful transitions forward the arguments through the shared server and client message scripts to the temporary HUD. A failing transition discards its messages. The original errMsgSent and selfRepairing fields govern repeated feedback. The HUD keeps the most recent pending repair line and clears it on reset. Repair reticle and icon commands still await the original GUI.

Installer tests cover activation after station orders, rollback, held fire with no target, undamaged targets, self-repair, completion, practice target names, switching and lost targets. An in-memory wording edit reaches the HUD. Completion on another player is tested by restoring the practice target to full health and waiting for the next scripted repair check.

Next route shield pack activation and deactivation messages through the same client callbacks.

Passed formatting, strict Clippy, native syntax, 142 portable tests, 66 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or multiplayer comparison.

### Scripted shield, cloak and sensor jammer feedback — 20 December 2026

The three pack image hosts now stage messageClient arguments until their transitions succeed. They share the repair pack's message path and the temporary HUD's single pending pack line. The scripts decide whether a transition sends feedback. Shield deactivation sends a line on manual shutoff or depletion. The stock shield unmount callback stays silent on drop.

Installer tests cover all seven shield loadouts, silent sustained use and drop, energy depletion, cloak activation and temporary reveal, a heavy armour cloak refusal and jammer activation and depletion. An in-memory shield edit changes the HUD text even when the edited callback leaves protection off. A fault following messageClient rolls back the transition and the message.

Next investigate dispatching live pack icon commands through clientCmd callbacks. The cloak and jammer currently probe those commands when loading resources. The offline canCloak binding still assumes no hostile jamming field.

Passed formatting, strict Clippy, native syntax, 142 portable tests, 66 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or multiplayer comparison.

### Live scripted backpack icons — 20 December 2026

The interpreter runs the backpack table assignments in hud.cs and the GameConnection::setBackpackHudItem and clearBackpackIcon callbacks when the offline simulation equips or removes a pack. The client handles setBackpackHudItem and the live shield, cloak, jammer and repair icon commands. Successful image transitions publish staged commands alongside pack notifications. AppKit draws the selected preloaded bitmap in the existing temporary HUD. The full GUI hierarchy, frame and text visibility remain outstanding.

The viewer image bank now has 26 slots before audio. AppKit decoded all 13 pack bitmaps at 25 by 25. Installer tests cover all nine carried items, removal, pickup, activation, depletion and temporary reveal. An in-memory edit to hud.cs selects a shield icon when a modified cloak callback leaves the player visible.

Passed formatting, strict Clippy, native syntax, 142 portable tests, 67 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or multiplayer comparison. Next connect the repair reticle and weapon reticle changes to live client HUD commands.

### Live weapon and repair reticles — 20 December 2026

The HUD table loader now executes the weapon and inventory assignments as well as the backpack table. DefaultGame::setupClientHuds sends the weapon bitmap commands through GameConnection. clientCmdSetWeaponsHudBitmap populates the script's own slot names. The viewer receives a bitmap index or no sight through PlayerFrame. AppKit decoded the four reticle images. The C and Rust frame probes agreed on size (28,664 bytes), reticle offset (23,312) and HUD line offset (28,408).

Actual slot changes run the image datablock's mount and unmount scripts with the GameConnection methods, clientCmdSetWeaponsHudActive and clientCmdRemoveReticle. Repair pack commands run clientCmdSetRepairReticle. The repair unmount script only switches the pack icon off, so discard the temporary sight when that mount ends. This prevents it remaining on screen in a station with no replacement weapon. The temporary HUD still owns the layout. Reticle frame decoration, ammo display, arm animation and other client setup packets remain outside this script path.

Tests cover queued switching, all four weapon sights, station entry, repair toggle and stowing a repair gun on station entry. In-memory edits to hud.cs changed the disc and repair bitmaps independently. Next connect the scripted weapon HUD bitmap and ammo count commands to the temporary overlay.

Passed formatting, strict Clippy, native syntax, 143 portable tests, 67 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or multiplayer comparison.

### Live weapon icons and ammo counters — 20 December 2026

src/settings/equipment/weapons.rs extends the earlier reticle bindings. Weapon setup stores the original slot bitmaps. The active weapon command selects the icon and the mount and unmount callbacks run GameConnection::setAmmoHudCount and its client command. After shots, supply or pack transfers, changed ammunition datablocks run their onInventory scripts. They update individual HUD slots and the active ammo label. Only the active slot is drawn. Simulation ammo remains independent of the displayed text. The temporary overlay keeps its native cooldown bar and repair energy percentage.

The original weapon table references hud_mortor.png. AppKit decoded all four weapon icons at 25 by 25. The Rust and C frame probes agreed on 28,704 bytes and offsets 23,316 for the weapon icon, 23,320 for the 32-byte ammo text buffer and 28,448 for the HUD message. Tests cover script-edited icons and counts, delayed switching, empty ammo, inactive slots, dead players, station service, pack transfer and repair restoration.

Next investigate the original weapon list add, remove and clear commands during inventory changes. Full GUI rendering remains outstanding.

Passed formatting, strict Clippy, native syntax, 143 portable tests, 68 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or multiplayer comparison.

### Scripted weapon list changes — 20 December 2026

Base and field station purchases stage weapon list and ammo changes until the exchange succeeds. Weapon::onInventory, DefaultGame::weaponOnInventory and the server and client HUD commands now control ordered membership and counts for supported weapons. Practice and Motion Sensor kits seed the same callbacks from their starting ammo. The temporary overlay still draws only the active entry.

Tests cover four maps, loadout changes, field station restrictions and retaining an empty weapon. An in-memory callback edit removed the chaingun from the HUD while keeping it equipped in inventory. Weapon throwing remains unimplemented.

Passed formatting, strict Clippy, native syntax, 143 portable tests, 68 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or multiplayer comparison. Next inspect the original PlayGui weapon control and its scripted bitmap setup.

### PlayGui weapon list — 20 December 2026

The original setup commands now select the panel, highlight and infinite ammo bitmaps through the three client callbacks. The deployment marker and weapon list share a reader for direct GUI fields. AppKit draws up to four supported weapons from the ordered script list, using PlayGui's parent extent, right and bottom margins, offsets, spacing and opacity. The counter font and sizing behaviour are provisional. The temporary active weapon and cooldown display remains. Next trace scripted visibility changes and the original counter profile.

Passed formatting, strict Clippy, native syntax, 144 portable tests, 68 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). Tests include edited highlight selection and four-map station changes. AppKit decoded the 27×38 panel, 32×38 highlight and 20×16 infinity bitmap. Rust and C agreed on the 28,824-byte frame and panel, ammo text and HUD message offsets. Live rendering, infinite ammo gameplay, original executable and multiplayer comparisons remain unverified.

### HUD visibility and bitmap counters — 20 December 2026

The offline player enters Standard through ClientCmdSetHudMode and ClientCmdDisplayHuds. The temporary loadout menu invokes ClientCmdTogglePlayHuds on open and close. The weapon list, ammo display and reticle consume separate visibility writes. updateActionMaps runs against a local moveMap stack. Native input bindings remain unchanged. Other modes, votes and vehicle controls are unimplemented.

HudWeapons resolves GuiHudCounterProfile and $ShellFont from gui/guiprofiles.cs. The version 1 GFT reader supports a single grayscale PNG page, nine-byte glyph records and a trailing 256-entry little-endian character map. AppKit decoded all ten Univers 12 digits in both profile colours. Applying the opaque fill to the counter area and the highlight colour to the active count are provisional. Next connect the original inventory and backpack HUD visibility and layout callbacks.

Passed formatting, strict Clippy, native syntax, 145 portable tests, 68 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). Tested menu changes on four maps and inverted the weapon visibility command in memory. Rust and Clang agreed on the 82-byte font and 1,216-byte Buildings layout. No live desktop, original executable or multiplayer comparison.

### Inventory and backpack controls — 20 December 2026

HudInventory and the backpack frame, icon and sensor text now use PlayGui geometry and the original bitmap commands and profiles. The client pack flag survives menu toggles. Sensor counter requests run GameConnection::updateSensorPackText and clientCmdUpdatePackText. DefaultGame::equip initializes hand item slots in isolation to preserve the practice arsenal. Player::maxInventory caps the six requested practice grenades at five. HandInventory::onInventory and the client commands populate counts after committed orders and pack transfers.

The four-map heavy kit test transferred grenades (18 to 8), mines (8 to 3) and repair kits (2 to 1) through the ammo pack throw and pickup scripts. Beacons stayed at three. In-memory edits changed the inventory and sensor displays. AppKit decoded four 25×25 icons and three digit colours. C and Rust agreed on the 29,000-byte frame and 85-byte font.

Passed formatting, strict Clippy, native syntax, 145 portable tests, 68 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). Live placement, original executable and multiplayer remain unverified. Hand item use remains outside this HUD work. Next trace inventory removal and clear callbacks during death and respawn. The current display rebuilds from the committed inventory.

### Scripted death HUD and respawn delay — 20 December 2026

The local player's lethal armour hit runs DefaultGame::onClientKilled. The client executes the weapon, inventory and ammo clear commands and registered CloseHud, deployment and pack messages. The temporary inventory menu follows Canvas.popDialog. Individual inventory removal retains the other slot IDs. DefaultGame::equip runs again on spawn before offline loadout restoration.

The original clearWaitRespawn callback releases ordinary deaths after 2 seconds. Offline practice still auto-respawns and preserves the active and queued kits. The old 2.5 second delay remains for scriptless fixtures and failed death callbacks. Scoring, drops, camera orbit, AI, station teardown and observer timeout are outside this adapter. Next connect scripts/camera.cs Observer::onTrigger, which checks waitRespawn and suicideRespawnTime before Game.spawnPlayer.

Tests verified HUD clearing through the wait, menu closure and kit restoration. An in-memory change removed only mines and released the wait after 375 ms. Passed formatting, strict Clippy, native syntax, 145 portable tests, 69 installer tests, release build, diff check and script survey (3,921 of 3,993 bodies parsed). No live desktop, original executable or multiplayer comparison.

### Player-triggered respawn and weapon queue — 20 December 2026

The local death camera now executes Observer::onTrigger from scripts/camera.cs and DefaultGame::ObserverOnTrigger. After the stock two-second wait, press fire, jump or jet to respawn. A button held through the wait needs a fresh press. Input edges survive frames without a simulation tick and held respawn buttons stay suppressed until release. R still resets practice manually.

Game.spawnPlayer requests native practice placement and kit restoration. Full scripted spawn selection, other camera modes and the forced observer timeout remain open. Scriptless fixtures retain automatic respawn.

Tests cover early and held input, taps between ticks, kit restoration and suppression of unwanted shots, jumps and jets. An in-memory callback edit restricted respawn to jump and reduced the delay to 375 ms. Formatting, strict Clippy, native syntax, 145 portable tests, 69 installer tests, release build, diff check and script survey passed. The parser accepted 3,921 of 3,993 function bodies for syntax only. No live desktop, original executable or multiplayer comparison.

Next follow the [weapon implementation queue](weapon-roadmap.md). Separate weapon identity from loadout slots and exercise the change with the plasma rifle through the original inventory and firing scripts.

### Ordered weapon slots and plasma script execution — 20 December 2026

Combat now retains the supported weapons from the purchase receipt in favourite order. Station selectWeaponSlot indexes this list. Ammo remains indexed by weapon identity. The weapon catalogue determines the sizes of the ammo and callback tables and keeps HUD item and ammo object IDs separate.

The loader includes scripts/weapons/plasma.cs. The image runner resolves stateTransitionOnWet and stateTransitionOnNotWet and validates both paths for cycles. Player images sample water at the current eye position as a provisional muzzle approximation. An installer test runs PlasmaImage and the LinearFlareProjectile binding. Dry fire consumes one round. Submerged input selects PlasmaFireWetSound without invoking onFire. Redirecting just the wet transition to Fire in memory consumes one round underwater.

Passed 147 portable and 70 installer tests, formatting, strict Clippy, release build and diff check. No desktop or multiplayer check. Plasma is still test-only. Next connect projectile physics and damage, presentation and live selection per the [weapon queue](weapon-roadmap.md). The native repair tool currently uses ID 4.

### Playable plasma rifle — 20 December 2026

Key 6 selects plasma in Practice and compatible favourites. Key 5 remains the pack or repair control. Scout Assassin equips plasma first. The fifth simulation weapon uses model slot 5 after the repair tool and the renderer reserves effect ID 8 for plasma. HUD, pack transfers, damage tables and spatial audio now include the new weapon.

LinearFlareProjectileData inherits the ProjectileData callback namespace. The stock PlasmaImage table dispatches onFire on land and plays plasma_fizzle.wav underwater without ammo loss. Linear shots read explodeOnDeath, explodeOnWaterImpact and reflection angle from the supplied datablocks. Plasma stops at water and expires silently. The original radius callback runs with zero kickback. Tests cover wet suppression, water splash, inherited velocity, station favourites, cloak and armour scaling. Heavy kit restoration includes plasma.

The original rifle uses the resting DTS geometry and rigid hand mount. The bolt and explosion use the plasma and orange1 image lists on billboards. Timing, size and first-person pose are estimates. Animated weapon surfaces, full flare and explosion emitters remain open. CPU projection checked crosshair clearance at 16:10. The sandbox loaded Raindance resources but could not create a Metal device. A windowless probe compiled the shader library and practice pipeline on the M1 Pro. Live framing, effects, audio and multiplayer remain unverified.

Passed formatting, strict Clippy, native syntax, 148 portable tests, 71 installer tests, release build and diff check. Next implement shared energy weapon support with the blaster per the [weapon queue](weapon-roadmap.md).

### Blaster and shared weapon energy — 20 December 2026

Press 7 in Practice for the blaster. The HUD and inventory station track the weapon without an ammo item. The image runner accepts the immediate Reload transition and checks minEnergy for readiness. The supplied ShapeBaseImageData::onFire callback reads the player’s energy and spends fireEnergy through setEnergyLevel. The engine stages this change until a successful shot. Both values are 4 in the base scripts. The player damage callback bypasses shields for blaster hits.

The installer tests change both energy fields and the actual callback arithmetic in memory. A simulation trace starts with 8 energy, fires while jetting and ends the step with 3.8. From empty, holding fire resumes shooting after recharge. The weapon uses the supplied DTS 21 resting mesh, hand mount, HUD images, spatial audio, two bolt views and impact texture. Rust currently sweeps a straight bolt at the dry or wet velocity and stops on first contact. Bounce, drag, blur, impact timing, animated materials and pose need reference checks.

Passed formatting, strict Clippy, native syntax, 149 portable tests, 72 installer tests, release build and diff check. The windowless M1 Pro probe compiled the shader library and practice pipeline. CPU projection places the resting blaster below and right of centre at 16:10. Raindance loaded before the sandbox reported no Metal device. Live visuals, sound and multiplayer remain unverified. Next trace laser rifle pack eligibility and beam damage per the [weapon queue](weapon-roadmap.md).

### Blaster ricochets — 20 December 2026

EnergyBolt in scripts/weapons/blaster.cs supplies grenadeElasticity 0.998, grenadeFriction 0 and armingDelayMS 500. A self-kill entry in scripts/deathMessages.cs explicitly mentions blaster ricochets. The offline engine now reads bounce parameters per projectile, shares the reflection calculation with grenades and mortars and keeps energy bolts on their straight dry and underwater flight paths.

For now a bolt reflects on terrain and interior contacts before arming. Age is evaluated at the contact, including time spent crossing the water surface. A reflection restarts the visible trail and the remaining step is swept again, with a limit of eight reflections per step to bound work in tight geometry. Returning bolts can hit the shooter. Direct contacts with players, practice targets, generators and sensors stop the shot immediately. The supplied scripts establish the parameter values and self-hit possibility. The precise arming rule, surface eligibility and native drag remain provisional.

Portable tests cover the arming boundary, trail restart, self-hits, direct target hits and a water crossing in each direction during one bounce. The installer test changes elasticity, friction and arming delay in memory and checks the loaded delay and reflected velocity.

Passed 153 portable and 72 installer tests, formatting, strict Clippy, native syntax, release build and diff check. Live desktop, reference behaviour and multiplayer remain unverified. Next up is the laser rifle.

### Laser rifle — 20 December 2026

Use Return to queue SCOUT SNIPER, visit a base inventory station, then press 8. Keep the supplied Energy Pack. Practice carries the rifle but lacks the pack. The pack callback’s hasEnergyPack field gates the stock SniperRifleImage::onFire. Its image graph routes wet shots and low energy to DryFire. The callback sends sounds through ServerPlay3D, which now iterates one offline client. Successful shots store damageFactor and setEnergyPercentage on the projectile and clear the player’s energy.

Rust sweeps the eye ray immediately up to maxRifleRange. The nearest contact supplies the visible endpoint and the arguments to SniperProjectileData::onCollision. The host uses boxNormalHeadPercentage on the standing armour box for getDamageLocation. The script applies rifleHeadMultiplier and sends damage through the existing armour or static object callbacks. Half energy produces quarter damage. In-memory edits to both the firing and collision callbacks changed the resulting hit. Tests also check the station order, pack gate, minimum energy, submerged state, head and body contacts, beam fade, range and cover.

Uses the original rifle mesh, HUD images, reticle, activation, firing, dry and hit sounds, beam texture and splash. The beam origin offset, first-person pose, intensity and fading are estimates. Animated indicator lights, pulse and flare layers, the impact emitter, near-miss audio and dedicated arm pose remain open. Headshot metadata is local to the callback. The offline client has no scoring or network headshot reporting.

Passed formatting, strict Clippy, native syntax, 154 portable tests, 73 installer tests, release build and diff check. The M1 Pro probe compiled the shader library and practice pipeline. CPU projection at 16:10 cleared the crosshair. Raindance loaded up to the sandbox Metal device check. Desktop appearance, sound and multiplayer remain unverified. Next implement the ELF projector per the [weapon queue](weapon-roadmap.md).

### ELF projector — 20 December 2026

Press 9 in Practice, place a T/Y/U target within 30 m and hold fire. The temporary readout shows target energy during contact. The station favourites now include the ELF where specified. Weapon selection travels through a dedicated input field, leaving the previous action bits available for other controls.

The image runner supports an untimed firing state with energy drain and separate entry and teardown callbacks. The stock ElfGunImage::onFire invokes its parent, registers a single projectile and queries hasTarget. BasicELF dispatches zapTarget, unzapTarget and targetDestroyedCancel. The interpreter runs ELFProjectile::checkELFStatus and its scheduled repetitions. The callbacks set and restore recharge, request shield effects, switch audio and cancel the recurring event. The image’s deconstruct callback deletes the projectile. Stock drainHealth is zero. In-memory edits doubling the recharge change and halving the schedule interval produced the expected rate and 16 ms deadline.

Rust uses a straight line to the first practice armour box in range with scenery and other solid objects blocking it. The offline targets are opponents and recover using their armour recharge rates and the provisional 32 ms energy interval. Only practice armour can be drained. Return-fire targets use ammo weapons. Native target attraction, other eligible object types, shield visuals, impact sparks, beam control-point dynamics and exact positional audio are still open. The viewer uses the supplied resting mesh, beam and lightning textures, HUD images and sounds. Beam origin and motion are approximate.

Passed formatting, strict Clippy, native syntax, 155 portable tests, 74 installer tests, release build and diff check. The M1 Pro probe compiled the shader library and practice pipeline. CPU projection at 16:10 cleared the reticle. Raindance loaded before sandbox Metal device creation failed. Live desktop presentation, original engine timing and multiplayer remain unverified. Next implement the shocklance per the [weapon queue](weapon-roadmap.md).

### Shocklance — 20 December 2026

Press 0 in Practice or use SCOUT ASSASSIN. The viewer loads the supplied ShockLanceImage and BasicShocker datablocks and executes ShockLanceImage::onFire from scripts/projectiles.cs. The interpreter supports mCos in radians and getWord on ray results, preserving the object receiver at index zero. The script requests the ray, spends energy, schedules recloaking, chooses audio and applies impulse and damage. A clear miss costs zero. A wall within 14 m spends 15 and plays the miss sound. A rear hit multiplies base damage by three before armour scaling. Editing the callback multiplier to 1.5 and hitEnergy to 11 in memory changed both results through the live input path.

Rust supplies the ray and target orientation, stages effects until projectile registration and passes damage to the existing armour, generator and sensor paths. Practice target recoil uses armour mass, gravity, run force and the offline player collision solver. The eye ray, recovery motion, static model pose, lightning strip and fade are provisional. The glow PNG has a space before its extension. Vehicles, turrets and full station targeting remain open.

Passed formatting, strict Clippy, native syntax, 156 portable tests, 75 installer tests, release build and diff check. The M1 Pro probe compiled the shader library and practice pipeline. CPU projection at 16:10 cleared the reticle. Raindance loaded before sandbox Metal device creation failed. Live visuals, sound, reference timing and multiplayer remain unverified. Next tackle the targeting laser, then missile guidance per the [weapon queue](weapon-roadmap.md).

### Targeting laser — 20 December 2026

In player mode L equips the targeting laser. Hold fire to paint a point, release to stop. Free flight retains L for labels. The original inventory purchase callbacks grant the utility separately from favourite slots. Practice includes it. The supplied TargetingLaserImage advances through activation, sustained Fire and Deconstruction. The interpreter calls TargetingLaserImage::onFire, its parent and setTarget. The laser and ELF now share the binding for the scripted deconstruct callback. Changing the setTarget argument in memory changed the published team from 1 to 3.

Rust follows the eye ray out to BasicTargeter's maxRifleRange. Only a contact publishes a team and world point through Simulation::designation. A sky miss clears the beacon while leaving the beam active. Tests cover practice armour, intervening scenery, drain, release, low energy, queued switching and resupply. Player team 1, eye origin, pulse motion, flare size and HUD distance are offline assumptions. No remote designation or missile guidance yet. Use a second designator for future seeker tests because switching away removes the local beacon.

Passed formatting, strict Clippy, native syntax, 157 portable tests, 76 installer tests, release build and diff check. The M1 Pro probe compiled the shader library and practice pipeline. CPU projection at 16:10 cleared the reticle. Raindance reached sandbox Metal device creation. Live presentation, sound, original engine parity and multiplayer remain unverified. Next investigate the [missile launcher](weapon-roadmap.md).

### Missile launcher — 20 December 2026

K equips the launcher in Practice with eight rounds using the heavy allowance. N toggles simulated jet heat for all practice targets. The original armour rates govern warming and cooling. The image table uses target transitions and dispatches MissileLauncherImage::onFire or onWetFire. The interpreter executes the parent fire path, ammo deduction, MissileSet registration and object, position or unguided target selection. Changing the position argument in memory shifted the actual launch target by the specified vector.

Rust handles visibility, heat, lock timing, flight, collision and proximity checks using the image and SeekerProjectileData settings. A visible target needs 0.7 heat, a range of 40–400 m, an angle within 8 degrees and 0.5 s of continuous tracking. Guidance starts after the 550 ms casing phase. Object guidance aims at the current centre while position guidance keeps the launch point designation fixed. A second source can supply a team designation in tests. Switching away from the local laser ends its designation. No live teammate input, terrain avoidance or flare diversion yet. Flight, launcher pose and effects are provisional.

Passed formatting, strict Clippy, native syntax, 158 portable tests, 77 installer tests, release build and diff check. Tests include interrupted tracking, a moving target hit, wet launch without lock, cover and position targeting. The M1 Pro probe compiled the missile pipeline and shader library. The adjusted 16:10 CPU projection cleared the camera and reticle. Raindance loaded up to sandbox Metal device creation. Live visuals, audio, original engine parity and multiplayer remain unverified. Next investigate flare scripts and seeker diversion in the [weapon queue](weapon-roadmap.md).

### Practice flare diversion — 20 December 2026

Ctrl-N requests an upward throw from the currently locked practice target or, after loss of lock, the first target still tracked by a missile. The temporary control supplies an eye direction and a use request. Light, medium and heavy targets start with their scripted capacities of 5, 6 and 8. X clears the range, flare inventory and sparks.

The loader follows weapons.cs to flareGrenade.cs and links FlareGrenade::onUse from weapTurretCode.cs with DefaultGame::HandInvOnUse. The interpreter runs the permission check, inventory deduction, projectile creation, FlareSet and MissionCleanup registration, serverPlay3D and scheduled deletion. The original callback passes an unset %data, which this binding resolves as empty. The offline client group is empty so throw audio has no recipient. Local burn sound and player hand inventory remain open. The callback's throw bookkeeping is local to the call.

Rust integrates the projectile using its launch, inheritance, drag, gravity and bounce fields. The renderer uses the supplied FlareEmitter particle curve and flareSpark texture. Native guidance provisionally diverts powered object-seeking missiles to the closest flare visible through scenery within the missile's flareDistance and flareAngle. Position and unguided launches stay unchanged. A diverted missile follows that flare until impact or deletion, then continues straight if still airborne. The selection policy, trajectory, flare visuals and lack of reacquisition need original-game comparison.

The same moving-target trial hit without a flare and missed after diversion. Tests cover the forward cone, light inventory exhaustion, clearing, stock deletion at 6000 ms and an in-memory callback edit reducing deletion to 80 ms.

Passed formatting, strict Clippy, native syntax, 159 portable tests, 77 installer tests, release build and diff check. Desktop presentation, original engine parity and multiplayer remain unverified. Next trace player hand inventory and local flare audio.

### Missile launcher tracking and lock audio — 20 December 2026

The loader reads the named AudioLockTones, sSearchingTone and sLockedTone objects from scripts/clientAudio.cs. The offline connection runs GameConnection::onTrackingTarget and GameConnection::onTargetLocked from scripts/client.cs with true and false strings on state changes. The interpreter keeps the connection's tone handles between callbacks. The alxPlay and alxStop bindings control two independent local voices. Playback uses the supplied missile_firer_search.wav and missile_firer_lock.wav, the profile volume and looping flag, and the viewer's quiet loop gain. The voices bypass spatial attenuation and room effects.

The offline engine sends tracking only while acquiring a valid target, then stops tracking before signalling lock. No tone plays while scanning empty sky. Loss of lock, switching, station use and death clear the cue. The timing of those notifications and the mix need desktop comparison. Target-side lock and inbound warnings are separate profiles for future incoming missile support.

Passed formatting, strict Clippy, native syntax, 160 portable tests, 77 installer tests, release build and diff check. Tests covered acquisition, lock, loss of aim, weapon switching and changing the locked callback in memory to choose the search tone. A windowless GameVoice probe loaded both PCM files without playback. Live audio and server compatibility remain unverified. Next resume player hand inventory and flare audio.

### Player flare key and throw audio — 20 December 2026

G in player mode follows the supplied moveMap binding. The interpreter runs throwGrenade on both key edges. It delivers the original startThrowCount and endThrowCount commands to the server callbacks, then reports the low bit of the changed trigger counter to Armor::onTrigger. The script calls Player::use on release. ShapeBase::use searches the original grenade preference table against current hand inventory. The engine dispatches the selected flare through FlareGrenade::onUse, shares throw fields between callbacks and refreshes the inventory HUD from the resulting stock. The flare script uses the eye vector and its datablock speed regardless of hold time. SCOUT SNIPER and TAILGUNNER specify flares. Practice keeps its standard hand grenades. Other hand grenade types cannot launch yet. Free flight keeps G for fog.

Both practice targets and the player now use the local client recipient of serverPlay3D. GrenadeThrowSound resolves to throw_grenade.wav from grenade.cs. The ordered loader accepts equivalent AudioProfile declarations when only the case of a symbol differs, keeping conflicting filenames ambiguous. The grenade and launcher declare matching switch sounds. The base installer references grenade_flare_burn.wav in script but contains no corresponding audio entry. The optional loop follows the loudest flare if a matching resource exists. The shipped data plays only the throw. An in-memory test exercises loop registration with an available sound. No fallback file is substituted at runtime.

Passed formatting, strict Clippy, native syntax, 161 portable tests, 78 installer tests, release build and diff check. Tests include firing on release, station exclusion, HUD count, empty inventory, resupply and sound gain and pan. A GameVoice probe loaded the throw WAV without playback. Raindance loaded until sandbox Metal device creation. Live visuals, audio balance and multiplayer remain unverified. Next bind standard thrown items and their onThrow callbacks.

### Standard hand grenades — 20 December 2026

Practice and favourites carrying Grenade now throw with G on release. The existing trigger and inventory path dispatches HandInventory::onUse. The supplied callback checks game permission and the last throw time, spends inventory, creates GrenadeThrown, sets the transform, computes the impulse from hold duration, aim and movement, and calls onThrow. The engine applies that impulse divided by the item mass. The callback also requests the throw sound and owner collision timeout. GrenadeThrown::onThrow calls the supplied AIGrenadeThrown and schedules detonateGrenade at 1500 ms. The AI set has no offline bot consumers.

GrenadeThrown::onCollision runs on swept contacts. The native simulation provisionally uses a point, gravity, the item's friction and elasticity, a 500 ms owner exclusion and the loose pack resting threshold. The fuse continues through bounces. The original detonateGrenade callback changes damage state, calls RadiusExplosion against the same scene as weapon blasts and schedules deletion after 500 ms. Hand grenades use the grenade damage type with their own radius, damage and impulse. The hidden item stays allocated until deletion.

The viewer batches grenade.dts with the missile meshes. Orientation follows velocity. The land and submerged emitters and sub-explosion offsets come from the supplied effects. The two secondary origins are placed across the direction of travel. Bubble emission uses the longest sibling emitter duration where the script omits a lifetime. Both explosion definitions select GrenadeExplosionSound. Item spin, contact radius, underwater motion, camera shake, exact native timing, original damage parity and multiplayer remain unverified.

Passed formatting, strict Clippy, native syntax, 162 portable tests, 79 installer tests, release build and diff check. Tests cover tap and full throws, inherited motion, repeat suppression, wall bounce, damage and impulse, wet and dry particles and delayed cleanup. An in-memory fuse change to 80 ms advanced the explosion and damage to tick ten. The M1 Pro probe compiled the shared pipeline. Raindance loaded up to sandbox Metal device creation. Live rendering, audio and throw feel need desktop review. Next trace concussion grenades.

### Concussion grenades — 20 December 2026

ASSAULT DEFENSE and other concussion favourites use G and the original ConcussionGrenadeThrown::onThrow, detonateGrenade and RadiusExplosion callbacks. The base scripts set a two-second fuse and a 15 m radius. The interpreter runs Armor::applyConcussion for eligible players. It evaluates the distance roll, self versus other chances, weapon selection and retry loop. Practice uses DMGame::applyConcussion, with no flag or friendly-team handling.

The host stages the temporary image selection, runs ShapeBase::throw and publishes inventory, weapon replacement and HUD changes after success. The simulation forwards throwPack to the existing pack scripts and loose pack physics. Disarmed practice gunners lose their rendered weapon and stop firing until reset. Lost player weapons have no world pickup yet. Resupply restores them. The engine retains the last weapon if no replacement is available. The random stream, fallback throwWeapon binding, immediate mounting and native impulse are provisional.

The original spark, crescent and is2D shockwave settings feed the renderer. The flat ring uses the same two textures as the mortar. The concussion sound references the same file and spatial description as the launcher blast. The two effect profiles are distinct and their audio processing is unverified.

A portable fixture checks staged equipment selection. Installer tests cover the fuse, self impulse without damage, weapon loss and resupply, practice disarm, visible pack drop and the scripted probability. Editing only the self item chance to zero in memory leaves knockback intact and prevents both losses in the same test scenario.

Passed formatting, strict Clippy, native syntax, 163 portable tests, 81 installer tests, release build and diff check. The M1 Pro probe compiled the Metal library and shared missile pipeline. The concussion crescent uses the layer-selectable burst pipeline because the mortar fragment function always samples layer four. Raindance decoded before the sandbox reported no Metal device. Live visuals, audio, throw feel and networking remain unverified. Next run detonateFlashGrenade with eye transforms, visibility tests and whiteout bindings.

### Whiteout grenades — 20 December 2026

SCOUT ASSASSIN and the other whiteout favourites now use G with the supplied FlashGrenadeThrown::onThrow and detonateFlashGrenade callbacks. The throw host accepts the flash script's timer without requiring an AI grenade notification. The script searches for players, checks visibility and computes exposure from distance and eye direction. It accumulates previous exposure, caps it at maxWhiteout and schedules cleanup. No RadiusExplosion runs for this callback despite the damage fields on the item.

Rust supplies eye positions, directions, centre distances, world rays and per-player whiteout state. Search and ray bindings cover the offline player, practice targets and the existing collision world. There are no turret viewers. Practice gunners store exposure but do not execute the bot AI inventory loop or setBlinded. Offline team notifications remain disabled. The native fade uses the supplied $SB::WODec with the provisional 32 ms energy interval and interpolates across simulation steps. The overlay clamps opacity to one while retaining excess exposure. The supplied flash sound uses spatial playback. The viewer reuses the disc animation for the shared explosion shape.

Tests cover two-second timing, no blast damage or impulse, looking forward and away, distance falloff, cover, successive flashes, fade, cleanup and independent viewer states. Changing the supplied maxWhiteout from 1.2 to 0.75 in memory limits both the first and subsequent flashes.

Passed formatting, strict Clippy, native syntax, 164 portable tests, 82 installer tests, release build and diff check. Raindance loaded up to Metal device creation in the sandbox. Live brightness, fade timing, audio and server compatibility remain unverified. Next trace camera grenade deployment.

### Deployable camera grenades — 20 December 2026

ASSAULT DEPLOYER, JUGGERNAUT DEPLOYER and other camera orders use G. HandInventory::onUse and CameraGrenadeThrown::onThrow create the throw and schedule the first velocity check. The runtime transfers the created object's dynamic fields out of the throw host so outstanding cameras have independent counters and timers. checkCameraDeploy reschedules moving cameras, deletes stalled cameras and times out after six stock checks. The offline host supports one outstanding check or delete event per camera.

Terrain and DIF contacts feed onStickyCollision, getTerrainAngle, activateCamera and addToDeployGroup. DTS static shapes, players and deployed sensors are excluded from attachment. The script sets orientation, creates the Turret, assigns its sensor group, plays attachment audio and requests deployment and ambient playback. The single offline player and team use local IDs. Camera target IDs are local to this session. The stock team limit is 15 and the failure message goes through the existing client notice path. Reset clears deployments.

The viewer renders the original camera.dts folded in flight, with its 16-frame Deploy sequence and single Ambient pose after attachment. Collision uses the provisional item point and owner timeout. Camera damage, destruction, AI sensing, TurretDeployedCamera::onAdd, remote control and network replication remain pending. Next link the commander-map control and reset callbacks from commandermap.cs and servercommandermap.cs.

Formatting, strict Clippy, Objective-C syntax, 165 portable tests, 83 installer tests, release build and diff check passed. Reran both camera deployment fixtures and portable tests after adding sensor-group assignment. In-memory changes reduced the allowed deployments from 15 to two and the script rejected the third. Tests also covered surface masks, wall contact, floor and ceiling orientations, expired checks, cleanup and animation continuity. Raindance loaded up to sandbox Metal device creation. Desktop visuals, alignment and sound remain unverified.

### Remote camera control — 20 December 2026

In player mode C calls CommanderTree::controlObject for the newest deployed camera. C cycles through multiple cameras or releases a single camera. Escape runs processControlObjectEscape. C and the small camera label are temporary until the actual commander map is available. The original serverCmdControlObject, getControlObjectType, serverCmdResetControlObject and resetControlObject execute locally. The client response and reset scripts update the control action map, HUD mode and active weapon. TurretDeployedCamera::onAdd now mounts its scripted image. Parent initialization and recharge are minimal offline bindings.

The client/server command exchange is synchronous. The offline session assumes a started match, on-foot player, enabled cameras and no competing client. The host accepts the misspelled ControlObjectResonse rejection for an enemy camera. The original escape script references ServerResonseTimeout with a missing letter. The acknowledgement cancels the fallback within the same call. Network timeouts and server interoperability remain untested.

The camera pivot and lens offsets come from DumElevate and Eye in the deployed DTS pose. The renderer hides the selected camera, draws the player body, and uses a shorter near plane to limit clipping at the mounting surface. Horizontal interpretation of the 150-degree FOV, initial direction, world-space yaw and pitch, lens clearance and mouse response are provisional. The barrel datablock supplies angular rate limits. Player movement inputs and firing are suppressed while the player remains in the simulation. Listening stays at the body. Physical head animation, the commander map, camera damage and target removal remain pending.

Tests exercise missing, unpowered, foreign and valid cameras, switching, retained aim, script rejection after death, HUD restoration and cancellation of the escape timeout. Editing the camera FOV to 95 degrees in memory changes the view. A Raindance integration test equips ASSAULT DEPLOYER, throws a camera, waits for unfolding, takes control, pans, checks player input suppression, releases control and clears the deployment.

Passed formatting, strict Clippy, native syntax, 166 portable tests, 84 installer tests, release build and diff check. Repeated the portable suite and four targeted installer checks after the projection adjustment. The M1 Pro probe compiled the shared Metal library and missile pipeline. Raindance loaded up to sandbox Metal device creation. Live viewing angles, switching feel and surface clipping need desktop review. Next implement camera damage, destruction, release and capacity recovery.

### Deployed camera damage and cleanup — 20 December 2026

Alistair confirmed remote camera control on desktop. Camera turrets now participate in swept hits and the original RadiusExplosion search under the turret mask. The interpreter resolves TurretData through StaticShapeData and ShapeBaseData, so damageObject and onDamage use the inherited damage scales and thresholds. The hierarchy is inferred from the supplied callbacks. Collision uses the camera DTS bounds rotated to the mounting surface, an approximation throughout unfolding.

The engine dispatches TurretDeployedCamera::onDestroyed and its parent callbacks. The script decrements the team count immediately and schedules deletion after 500 ms. Destroyed cameras stop rendering and colliding while awaiting deletion. Losing the selected camera triggers the existing scripted escape and reset exchange. Other surviving cameras retain their aim when the active list compacts. Target numbers remain local to the offline list. The plasma effect uses the camera explosion sizes and sound profile. Simultaneous camera explosions share one audio channel, with the nearest taking priority. Debris is still missing.

Tests cover turret inheritance, a wall-mounted camera, mask filtering, blast cover, direct damage, capacity recovery before deletion, preserving another camera's control, and losing control to a blast. An in-memory edit makes the camera schedule deletion after 75 ms, ahead of a synthetic parent event at 123 ms.

Passed formatting, strict Clippy, native syntax, 167 portable tests, 84 installer tests, release build and diff check. Raindance decoded up to sandbox Metal device creation. Live destruction effects, audio and server compatibility remain unverified. Next trace mines, then satchel charges.

### Proximity mines — 20 December 2026

In player mode B runs placeMine through the throw commands and Armor::onTrigger slot 5. The existing inventory and HandInventory callbacks supply MineDeployed, the impulse, inventory deduction and first schedule. Free flight retains B for buildings. The practice inventory has no mines. SCOUT SNIPER has three after resupply.

The offline engine executes the supplied deployMineCheck, armDeployedMine, mineCheckVicinity, explodeMine, onDestroyed and RadiusExplosion callbacks. It binds velocity, nearby items, player and practice target bounds, the team count, spatial sound, damage state and scheduled callbacks per mine. The scripts choose the 1.5 second first check, retry, 6 m spacing, 2.2 second arm delay, 2.5 m proximity, 300 ms polling and harmless rejection. Mine damage has its own script ID and scales for armour, shields, sensors, cameras and generators. The model uses mine.dts Deploy and the red blink IFL.

The landing test throws two mines onto a triangle. The second is rejected and the first damages the returning player. Changing armTime in memory from 2200 to 5400 delays detonation. A portable search test distinguishes coincident objects, self and player bounds. The installer mesh check covers the extra animated model.

Remaining approximations include upright placement, shared item bounce and rest physics, timer rounding to simulation steps, one shared camera and mine sound channel and existing plasma and disc explosion visuals. The Activate track is skipped. AI notification is a stub. Only periodic proximity checks trigger armed mines so far. Next connect contact, weapon damage and chain reactions, then satchel charges.

Passed formatting, strict Clippy, native syntax, 168 portable and 85 installer tests, release build and diff check. Raindance decoded up to sandbox Metal device creation. Live animation, audio, placement and multiplayer remain unverified.

### Mine contact, direct damage and chain reactions — 20 December 2026

Deployed mine.dts bounds now participate in projectile sweeps, masked casts and RadiusExplosion item searches. Bounds extend approximately 0.45 m horizontally from the centre and 0.41 m above the base. The engine checks upright box overlap with the player and live practice targets each simulation step. MineDeployed::onCollision handles physical contact independently of the scheduled proximity poll. MineDeployed::damageObject checks armed state, accumulates direct and blast damage and decides when to destroy the mine. Delayed deletion and the team count still run through onDestroyed.

Hits queue on the receiving item. During hand item simulation only the current item is detached, so a grenade or another mine can find neighbouring mines. Destroyed mines leave collision and blast searches before their own radius callback, and remaining hits are discarded. The queue drains iteratively. A mine in flight has no deployed hitbox. Ground placement, box overlap, coverage rays and scheduling remain offline approximations.

Portable coverage checks the item masks and distance to the near face. Installer tests cover contact and shots before arming, immediate armed contact, proximity without contact, a wall blocking blast damage, and two simultaneous lethal shots starting a three-mine chain with one decrement per mine. Stock spacing and radius both equal 6 m. The test uses 6.2 m centre spacing and two prior chaingun hits per mine. Changing maxDamage in memory from 0.2 to 0.1 makes one prior hit sufficient.

Passed formatting, strict Clippy, native syntax, 169 portable tests, 85 installer tests, release build and diff check. Raindance loaded up to sandbox Metal device creation. Desktop feel and networking remain unverified.

Next implement satchel charges. In scripts/packs/satchelCharge.cs, SatchelCharge::onUse throws an item, stores thrownChargeId and schedules initArmSatchelCharge after armDelay. The latter starts the sound and deploy and activate threads, then schedules armSatchelCharge after another 2200 ms. That callback notifies the client HUD. detonateSatchelCharge checks armed state, destroys the item and clears the backpack icon. Keep the separate training5.cs override inactive.

### Remote satchel charges — 20 December 2026

INFILTRATOR now supplies the satchel. Press 5 to throw it and press 5 again once armed. The backpack input scripts see thrownChargeId even with the pack slot empty. SatchelCharge::onUse, inventory and throw callbacks create the item and remove the pack. The supplied schedule starts deployment at 3000 ms, arms after another 2200 ms and delays remote detonation by 800 ms. SatchelChargeThrown::onDestroyed supplies the 20 m radius, damage of 1 and impulse of 2500 to the shared RadiusExplosion path. Death and replacement pack callbacks clear the outstanding charge.

The viewer uses the supplied pack model, deploy and activate tracks, three HUD icons and positional sounds. Throw collisions, resting pose and timing on the offline 8 ms step remain provisional. The blast reuses the disc effect and omits debris and secondary bursts. Simultaneous item sounds share a report slot. Shooting the charge for a reduced blast and special liquid reactions remain outstanding.

Installer tests cover inventory, early input, timing, icon changes, antenna and light tracks, target damage, deletion, death and resupply. In-memory script edits shortened arming to 3.2 seconds and remote delay to 0.4 seconds. The shield test now accounts for lethal damage flooring health at zero and removing the shield before the next case.

Passed formatting, strict Clippy, native syntax, 170 portable tests, 86 installer tests, release build and diff check. Raindance decoded up to Metal device creation in the sandbox. Desktop playback and server compatibility remain unverified. Next test direct hits on deployed charges and the reduced blast path.

### Weapon damage to satchels — 20 December 2026

Direct fire and radius searches now include live satchels and mines as damageable items. Use a world-axis enclosure of the rotated DTS 23 bounds for the charge. This can overestimate corner hits. The bound offsets observed in the supplied DTS 22 and 23 shapes differ by four bytes. The satchel host treats the undeclared %object.blowingUp read in SatchelChargeThrown::damageObject as empty. Unbound fields elsewhere remain errors.

The script accumulates hits and checks maxDamage even before arming. On destruction it sets thwart and clears the pack HUD. The same onDestroyed callback used for remote detonation selects Explosion damage with radius 10, damage 0.3 and impulse 1000. The item leaves searches before its own blast. Outstanding arm and remote timers are discarded when destruction schedules deletion. The visible effect is unchanged.

Portable coverage checks rotated box placement. Installer tests send real chaingun projectiles and verify destruction on hit eight, or hit four after halving the script threshold in memory. The reduced blast injures the light target at 3 m and leaves the one at 12 m untouched. Two lethal blasts during a pending remote countdown deal the reduced damage once. Tests also check the owner message, cleared thrownChargeId, HUD and deletion.

Passed formatting, strict Clippy, native syntax, 171 portable tests, 86 installer tests, release build and diff check. Raindance decoded before sandbox Metal device creation failed. Desktop and server behaviour remain unverified. Next preserve mission liquid types for SatchelChargeThrown::onEnterLiquid and ItemData::onEnterLiquid.

### Satchel liquid callbacks — 20 December 2026

The viewer passes the first mission WaterBlock's liquidType and floor into simulation alongside the existing surface and extents. The liquid numbers follow the comments and cases in scripts/item.cs. The Metal environment layout is unchanged. Local mission scans found seven names including RiverWater on Raindance and OceanWater on Archipelago. No QuickSand block was found. Of the four playable maps, none exposes lava or quicksand.

Satchel entry now runs SatchelChargeThrown::onEnterLiquid with ItemData::onEnterLiquid as its parent. The stock scripts allow arming underwater, detonate immediately in the three lava types and clear the owner's thrownChargeId in quicksand without deleting the item. Control, pack pickup and the temporary detonation hint respect the remaining link. The viewer still tracks only one thrown satchel. Coverage uses vertical overlap of the rotated model's enclosing box at its horizontal centre, sampled once per offline step. Exact original edge and timing behaviour are unverified.

Portable tests cover liquid IDs, footprint, depth and partial coverage. Installer tests check Raindance and Archipelago types and exercise all eight values in synthetic volumes. In-memory edits to the parent changed river behaviour and recorded ocean coverage at entry and re-entry. An edited satchel override in ordinary lava reached the parent's deletion path instead of detonating.

Next inspect Armor::onEnterLiquid, Armor::onLeaveLiquid and liquidDamage in player.cs. Check cancellation on exit. The three grenade-specific entry functions in weapturretcode.cs appear commented out, so verify inheritance before enabling any callbacks.

Passed formatting, strict Clippy, native syntax, 173 portable tests, 86 installer tests, release build and diff check. Archipelago loaded up to Metal device creation in the sandbox. Desktop presentation and networking remain unverified.

### Player armour liquid damage — 20 December 2026

The local player now executes Armor::onEnterLiquid and Armor::onLeaveLiquid against the active armour datablock. Player::liquidDamage calls the shared armour damage path with the supplied zero source, position, amount and lava damage type. The script owns the schedule handle and calls cancel on exit. All three stock lava globals are 0.0325 per hit, beginning on entry and repeating every 50 ms. Water and quicksand cause no damage in these callbacks. A pending call observes the dead player and stops rescheduling.

The simulation tests overlap at the player's horizontal centre using armour height and the first mission liquid volume. Exit runs before timers due on the same 8 ms step. Carrying the unused milliseconds after each scheduled call avoids a drift to 56 ms. These timing and boundary choices remain offline estimates. Practice targets and vehicles have no liquid callbacks yet.

Use ./target/release/tribes view raindance --lava for an in-memory override of the river type. Appearance, movement parameters and original files are unchanged. The test places a player on the actual riverbed at (-88, -152), checks normal water, resets in lava and changes back to water. The portable timer test verifies that only explicit script cancellation stops a pending event. Installer tests cover all eight liquid types across three armour profiles, shield absorption, exit, re-entry and death. Editing the hot lava global to 0.02 and schedule interval to 75 ms in memory changes the resulting traces.

Next check inherited ItemData::onEnterLiquid for loose packs, mines and thrown grenades. Confirmed the three grenade overrides and their helper in scripts/weapturretcode.cs are commented out.

Passed formatting, strict Clippy, native syntax, 174 portable tests, 88 installer tests, release build and diff check. The Raindance lava preview decoded up to sandbox Metal device creation. Live desktop presentation, original engine timing and networking remain unverified.

### Inherited liquid callbacks for thrown items — 20 December 2026

Standard, concussion, flash and camera grenades, mines and loose packs resolve onEnterLiquid and onLeaveLiquid through their datablock namespaces. The supplied ItemData callback checks isInvincible and deletes vulnerable items in lava. The grenade-specific overrides are commented out. A thrown camera uses the item path until it becomes a turret. Flares use a separate projectile path. Satchels retain their own scripted override.

Liquid entry uses the same approximate vertical overlap as satchels with each supplied DTS bounding box. Entry and exit share the item's script fields. After motion, deletion takes precedence over a pending fuse, sticky camera attachment, mine deployment or pack pickup. Removing an item discards its timers. Plain delete does not trigger onDestroyed. The mine count changes through deployment and destruction scripts. A mine landing in lava disappears before deployment. Moving liquid boundaries over an already deployed mine are outside the static mission model.

Portable tests cover partial immersion, repeated samples, exit, liquid changes and invincibility. Installer tests exercise all five hand item types in eight liquids plus energy and ammunition pack throws and pickups. An in-memory edit to ItemData makes river water delete items. Setting isInvincible on the energy pack in memory preserves it through both river and lava contact. A simultaneous mine test deletes the first mine in lava while the second deploys on the bank inside normal mine spacing.

Next check multi-flare missile diversion, visibility loss and position locks, separating offline observations from original engine evidence.

Passed formatting, strict Clippy, native syntax, 175 portable tests, 89 installer tests, release build and diff check. The Raindance lava preview decoded up to Metal device creation. Live desktop and server behaviour remain unverified.

### Multiple flares and missile target recovery — 20 December 2026

The stock binary's flare loop and the offline traces are recorded in [seeker evidence](seeker-evidence.md). A missile now skips flares another missile is following, keeps its original object through a diversion, returns to that object when the flare expires and consumes the selected flare on explosion. Scenery still breaks launcher acquisition and blocks projectiles. The flare set scan has no extra visibility ray. A position-locked launcher no longer hides an older object-seeking shot from the practice throw command. The supplied scripts still choose the launch target and supply flare placement, lifetime, angle and distance.

The stock-angle trace diverts two missiles to distinct flares. An in-memory script edit from 30 to 5 degrees excludes the offset flare. The same trace covers loss of sight, position and unguided modes, slot reuse and target cleanup. Original runtime, multiplayer and desktop behaviour remain unverified.

Passed formatting, strict Clippy, native syntax, 175 portable and 90 installer tests, release build and diff check. Next implement terrain avoidance from the four registered fields.

### Missile terrain avoidance — 20 December 2026

Powered, guided missiles use the four supplied terrain avoidance fields. The [seeker evidence](seeker-evidence.md) records terrain masks, the original 32 ms missile timing evidence and the offline 8 ms trial with and without scanning. Portable tests cover both probes and the final approach. The object ray still approximates the target by its centre. Original runtime, desktop and networking remain unverified.

Passed formatting, strict Clippy, native syntax, 176 portable and 90 installer tests, release build and diff check. Next link the vehicle liquid callbacks for heat changes.

### Vehicle liquid callbacks and unset locals — 20 December 2026

The server loader follows the original vehicle.cs exec. The headless vehicle simulation executes VehicleData liquid entry and exit and the flying, hover and wheeled liquidDamage methods. It shares the player timer dispatch and launcher heat threshold. A script edit in memory from 0 to 0.9 changes water eligibility. Installer tests exercise the four water types, three lava types, quicksand transitions, destruction and timer cancellation. This API takes initial heat from the caller, models empty vehicles and emits damageObject requests. Live vehicle targets, damage application and passengers remain open.

The passenger loop exposed an unset %num read. Unset frame locals now evaluate to empty, including indexed locals. Removed workarounds in armour, flare, satchel and HUD tests. Unbound globals still fail, and bad field reads preserve the receiver name in the diagnostic.

Passed formatting, strict Clippy, native syntax, 177 portable and 91 installer tests, release build and diff check. Next load mission vehicles and connect them to live targeting.

### Alcatraz and mission vehicle targeting — 20 December 2026

The server exec subset now includes the six vehicle definitions and their common effects. Alcatraz uses the supplied vehicle transforms, models and rotated DTS bounding boxes for missile targeting and projectile sweeps. Vehicle and armour locks have separate identities, including the original target saved during a flare diversion. The [mission trace](seeker-evidence.md) covers acquisition, firing and loss of heat across a water transition. Dry initial heat is provisional. The vehicles are stationary, unoccupied and undamageable at this checkpoint. Training 1 and 3 have vehicle placements outside the current terrain tile and need terrain repetition.

The mission exposed tilted interior instances and a non-spatial outdoor wind emitter. DIF geometry and room planes use the same axis-angle rotation as DTS placements. IslandWater02 uses the repeat from SolsDescent where Alcatraz omits it. The viewer decoded the mission through 93,615 triangles and 107 textures before stopping at Metal device creation in the sandbox. Rendering and sound still need desktop review.

Passed formatting, strict Clippy, native syntax, 179 portable and 92 installer tests, release build and diff check. Next route damage through VehicleData and ShapeBaseData.

### Vehicle damage callbacks — 20 December 2026

The interpreter follows flying, hover and wheeled datablocks through VehicleData, ShapeBaseData and GameBaseData. The damage host forwards optional arguments, routes contacts, liquid damage and radius search results to vehicle scripts and executes onDamage after a hull change. The overrides query empty mount points before calling Parent. Vehicles entering the Destroyed state lose seeker eligibility.

On Alcatraz the stock missile impact used 200 of the mobile base's initial 600 energy with zero hull damage. An in-memory edit of energyPerDamagePoint from 125 to 50 left 520 energy after 0.8 missile damage. All six vehicle definitions reached Destroyed on lethal damage with depleted shields. The mission test also exercises lava damage. This checkpoint covers damage state only. Shield flashes, wreck appearance, respawn, moving vehicles, passengers, mounted turrets and projectile identity across separate contacts remain open.

Passed formatting, strict Clippy, native syntax, 180 portable and 92 installer tests, release build and diff check. Next execute vehicle onAdd for target registration, initial energy and recharge.

### Vehicle spawn and recharge — 20 December 2026

Alcatraz now runs the vehicle onAdd chain through GameBaseData. Target tags and sensor registration, initial energy, recharge, mountability and self power come from the scripts. The server executes serverVehicleHud.cs to define VehicleData::isMountable. The MPB mission fields mark it deployed and immobilized with mounting disabled. Its script queues one vehicle for deployment in the shared mission globals. The Havoc and MPB schedule activate and ambient respectively. The simulator records those thread names and deadlines. The mesh still uses the resting pose.

The installer check observes 1 energy restored over 32 ms, using the existing offline energy interval. Editing the setRechargeRate argument in memory doubles the resulting rate. No server timing has been verified. The next link is server.cs checkMissionStart, whose deployment schedule references a local %timeMS that the function leaves unset. Verify the resulting delay by running it. The subsequent vehicleDeploy callback creates and mounts the mobile station, turret, beacon and shield. Non-mission vehicles still need their class-specific creation bindings.

Passed formatting, strict Clippy, native syntax, 181 portable and 92 installer tests, release build and diff check.

### Mission startup and forced MPB deployment — 20 December 2026

On Alcatraz the supplied checkMissionStart callback sees one ready Practice client and requests a 20 s warmup. Its separate deployment expression has an unset local, so the MPB mounts immediately. Editing the delay expression in memory produces 120 ms. The scripted vehicleDeploy creates station, turret, beacon and force field records, selects a missile barrel and sensor, and requests threads and audio. The station and turret meshes attach at DTS Mount2 and Mount1. MatrixMulPoint uses the existing clockwise rotation basis. The terrain probes cast against the terrain mesh. The forced placement search currently approximates interiors by origin and lacks dynamic blockers. Ordinary player deployment is unverified.

The viewer loaded 94,103 triangles and 108 textures before the sandbox Metal check. Meshes are baked in resting pose at startup, so late visual changes, interaction, turret firing, shield collision, beacon signalling, sound playback and deletion still need work. Next execute MobileInvStation::createTrigger and the two onEndSequence callbacks with DTS durations, then connect service.

Passed formatting, strict Clippy, native syntax, 182 portable and 92 installer tests, release build and diff check.

### Mobile inventory service — 20 December 2026

Executed createTrigger at Mount2 and both onEndSequence callbacks. The supplied DTS sequences take 6167 ms and 1167 ms after rounding. The station checks vehicle state before entry and runs the original activation, buyFavorites, cloak and leave scripts. An Alcatraz movement test exposed lost mission vehicles on player reset. Preserving them across resets keeps the trigger and pending callbacks alive. A queued loadout now stays unchanged through 7.2 seconds and applies after deployment. Tested tilted triggers separately.

Passed formatting, strict Clippy, native syntax, 183 portable and 92 installer tests, release build and diff check. Next connect audio and mesh playback. Player collision with vehicles, desktop presentation and original runtime timing remain unverified.

### Mobile base sound — 20 December 2026

Connected playAudio on the vehicle, mounted turret and station to one-shot spatial voices. Station entry uses MobileInvStation::getSound. The script requests StationHumSound but no supplied .cs file defines it, so the request is silent. A single native voice per registered profile favours the loudest simultaneous source. Original attenuation and audible playback remain unverified.

The Alcatraz test checks simultaneous body and turret requests, the station at 6167 ms, entry, panning and draining. An in-memory AudioProfile edit changes the resolved WAV. The viewer reached the Metal device check after loading the map. Next drive mesh movement and visibility from playThread and startFade.

Passed formatting, strict Clippy, native syntax, 183 portable and 92 installer tests, release build and diff check.

### Mobile base deployment animation — 20 December 2026

Loaded Deploy from the supplied body, turret and station DTS files. The body has 80 nodes. Its 186-frame blend sequence stores local deltas. Treating these as absolute keys displaced Mount2 by almost nine metres. Composing with the resting transforms keeps Mount2 still and reproduces the tilt on Mount1. The 132-frame turret and 36-frame station use absolute keys. Scripted playThread and immediate startFade requests now control pose and visibility in player mode. The free camera shows the resting pose. Only attachments created when building the scene have render geometry. Later deployments, reverse playback, service illumination and collision geometry remain open.

Verified the Alcatraz scene through the sandbox Metal device check. The building shader and pipeline compiled on the M1 Pro using the Metal runtime. Desktop visual comparison is pending. Tests cover multiword channels, additive translation, hidden and visible poses across the body callback, station motion, service and reset. Next execute VehicleData::onDestroyed and radiusVehicleExplosion, then removal and presentation. The supplied script schedules deletion and, for certain vehicles, onAvoidCollisions separately. Verify marker-based respawn before linking it to raw mission spawns.

Passed formatting, strict Clippy, native syntax, 185 portable and 92 installer tests, release build and diff check.

### Unoccupied vehicle destruction — 20 December 2026

VehicleData::onDestroyed now executes its nested radiusVehicleExplosion in the existing blast scene. The scene stages damage before committing. MobileBaseVehicle::deleteAllMounted dispatches station and turret power loss and schedules the trigger, beacon, shield and attachments for removal. The script moves the body up 2000 units at 500 ms and deletes it at 2000 ms. The Havoc deletes at 500 ms. Render poses expose the scripted movement and deletion. Projectile sweeps and radius searches exclude deleted vehicles.

Alcatraz verified 0.5 nearby damage once, separate deadlines, detached devices, hull collision and hidden state. Editing the supplied script in memory gave 0.25 damage and a 37 ms move delay. A portable test checks that deletion cancels later movement. Native tombstones preserve indices. Full onRemove bookkeeping, passengers, station occupancy during power loss, kill attribution and respawn are still open. Blast presentation is next.

Passed formatting, strict Clippy, native syntax, 186 portable and 92 installer tests, release build and diff check.

### Vehicle blast appearance and sound — 20 December 2026

Read the vehicle's ExplosionData, disc_explosion.dts duration, playSpeed, VehicleExplosionSound and emitter[0]. Both sizes use the supplied smoke_001 texture, separate from weapon smoke. The viewer caught the texture mismatch missed by the simulation test. Both render passes now receive the appropriate particles, with independent lifetimes after vehicle deletion. The blast uses the existing disc billboard shader with approximate sizing and hull depth bias. No changes to the damage callback.

Alcatraz tests check the clip, spatial voice, 70 large smoke particles and eventual expiry. The viewer loaded the scene through the Metal device check. Desktop visual and audio comparison, debris, secondary fireballs and camera shake remain open. Next execute onRemove and release targets.

Passed formatting, strict Clippy, native syntax, 186 portable and 92 installer tests, release build and diff check.

### Mission vehicle removal and team slots — 20 December 2026

Separated mission object IDs from targeting IDs. The supplied GameBaseData::onRemove reserves the first 32 targets for teams, so the two Alcatraz vehicles now receive targets 32 and 33. The loader accepts literal identifier indices such as $VehicleMax[HAPCFlyer] while leaving dynamic subscripts to runtime evaluation. Loaded the missing parent callback. When scripted deletion comes due, VehicleData::onRemove calls vehicleListRemove and its parent releases the target. Detached child fields and thread state are cleared. This is offline mission allocation, with no server target negotiation.

A portable test covers symbolic array keys. An installer test seeds a team Havoc slot, verifies deletion, target release and a single count decrement even when simulation continues. No marker respawn was added to directly placed vehicles. Next follow the weapon roadmap through ShapeBase::throwItem and pickup callbacks. Vehicle movement, remaining effects and mounting stay open.

Passed formatting, strict Clippy, native syntax, 187 portable and 92 installer tests, release build and diff check.

### Concussion weapon drops and pickup — 20 December 2026

ShapeBase::throwItem and nested item callbacks launch weapons removed by concussion from players or practice targets. Shared loose item motion handles contact, liquid callbacks, expiry and fade. Read the older blaster shape bounds. ItemData::onCollision and the Player, ShapeBase and Weapon callbacks control acceptance, inventory order, messages and sound. The viewer uses mounted weapon mesh ranges with the loose item shader. A test edit to inventory.cs changed the observed velocity from 20 to 17. Installer regressions cover disarm, timed pickup, duplicate and capacity rejection and HUD delivery.

Passed formatting, strict Clippy, native syntax, 187 portable and 94 installer tests, release build and diff check. The drop pipeline compiled on Apple M1 Pro. Visual alignment, collision timing and the 16 weapon limit remain offline approximations. The simulation retains a last weapon until it supports unarmed players. Next run the fallback disarm path through Game.shapeThrowWeapon, then isolate TR2 packages.

### Fallback disarm permission — 20 December 2026

Linked ShapeBase::throwWeapon and DefaultGame::ShapeThrowWeapon. Explicit namespace chains let DMGame inherit DefaultGame as specified in server.cs. Inferring a parent for every Game receiver accidentally linked a death callback into isolated damage hosts and broke satchel damage. Explicit inheritance resolved that regression. A shocklance and missile loadout exercises both the allowed throw and an in-memory script veto. The normal random list still uses the independent direct throw in player.cs.

Passed formatting, strict Clippy, native syntax, 187 portable and 94 installer tests, release build and diff check. Next execute the original package selection callbacks for TR2.

### Package dispatch and Team Rabbit 2 firing — 20 December 2026

The isolated check-tr2 command loads the item modules in TR2Items.cs exec order. It runs DefaultGame::activatePackages against the supplied DefaultGame and TR2Game declarations. Linking after activation retains the displaced functions for Parent:: dispatch. A portable regression stacks two overrides of both a global and a method, removes the top, reactivates and unloads the entire stack.

The diagnostic advances each image from equip to fire and invokes the linked callbacks. The disc, grenade launcher, chaingun and mortar each used one round. Both team targeting lasers created and deleted their projectiles. A missed shocklance consumed no energy. Changing decInventory in the package to charge two rounds affects all four ammo weapons. Script deactivation restores the base callback and leaves other definitions isolated. This tests the offline no-client path. Match setup, invincibility, friendly hits, the thrown grenade and TR2 presentation remain open. Already linked programs require relinking after a package change.

Passed formatting, strict Clippy, native syntax, 188 portable and 95 installer tests, release build and diff check. Next cover terrain repetition for the training missions.

### Training maps and terrain repetition — 20 December 2026

Use `cargo run -- view training1` or `cargo run -- view training3`. Practice overlooks are near the mission drop points. Both previews retain the supplied transforms. Training 1 places the mobile base east of the original tile. Training 3 places the Shrike and two PlayerDropPoint cameras around (-4000, 2500), far outside the declared mission area. The ground repeats in collision, player placement, movement, terrain rendering, ground waves and rain sampling. Structures and vehicles remain unique. The draw window remains 256 squares across and follows the camera. Repeated holes and far views are provisional. The rain roof grid still covers only the central region.

Training terrain names carry a terrain. prefix. Support up to eight layers including Training 3's fifth IceWorld material and load ice interior textures. PhasmaDust supplies a 32-unit GreenWater repeat missing from Training 1. ScoutFlyer::onAdd now mounts the image datablocks supplied by the script. The preview loads 21 interiors on Training 1 and 54 on Training 3. These are practice maps without the training mission scripts or piloting. Next execute weapTurretCode.cs for the paired guns.

Passed formatting, strict Clippy, native syntax, 189 portable and 96 installer tests, release build and diff check. Verified terrain casts across seams, unique structures, both player starts, movement and vehicle slots. The offscreen tests/terrain.m render on M1 Pro returned red, green and blue for the first and fifth layers and a hole at a distant tile. Both viewer commands reached Metal initialization in the sandbox. Full desktop appearance remains unverified.

### Shrike trigger and image inheritance — 20 December 2026

The image state loader merges individual inherited state fields and rejects parent cycles. The Shrike now runs the supplied onMount, ScoutFlyer::onTrigger, image trigger callbacks, onFire, parent energy logic and scheduled fireNextGun. The launch host validates the source slot and vehicle reference. The two image cursors use the same vehicle energy as shield damage and recharge. A player does not yet control this trigger in the viewer.

Use `cargo run -- check-shrike` to hold fire for 1200 ms then release for 800 ms in the Training 3 simulation. Nine registered shots alternate slots 2 and 3 starting at 64 ms. The 125 ms schedule followed by spinup gives a 136 ms interval at the current offline tick. Changing the script's first slot to 3 and timeout to 200 ms reversed the order and gave a 208 ms interval. Registration is still in local space using the authored offsets. The hull Mount10, weapon Mountpoint and Muzzlepoint still need composing. No tracer trajectory or pilot input has been connected.

Passed formatting, strict Clippy, native syntax, 190 portable and 96 installer tests, release build and diff check. Next bind the authored seat and muzzle transforms.

### Shrike attachment and pilot callbacks — 20 December 2026

The Training 3 preview now draws both supplied weapon shapes. The mount transform composes the hull Mount10, image offset and inverse grip, then the model muzzle. This moves both launch points to about 2.15 m forward and 0.90 m below the local origin. The seat and camera use Mount0 and Eye from the Shrike.

check-shrike runs Armor::onCollision, findEmptySeat, the large pack check, playerMounted and Armor::onMount before applying pilot input. After firing it runs Armor::doDismount, playerDismounted and Armor::onUnmount. A separate installer test uses the training world, checks control transfer for light and medium, rejection messages for heavy and large packs, station and occupied seats, range, pose, exit impulse, restored weapon and release of the paired triggers. The remount callback changes from 4000 ms to 2050 ms in the edited scripts. The diagnostic invokes the scheduled callback directly. Live timing, input transfer, HUD and sound delivery still need connecting.

Passed formatting, strict Clippy, native syntax, 190 portable and 96 installer tests, release build and diff check. The preview reached Metal initialization with 62,467 triangles and 76 textures. Full desktop presentation remains unverified.

## Live Training 3 pilot input

The supplied seat is roughly six metres above the terrain. The live simulation test walks underneath, jets into script range, checks eye placement and vehicle energy debit with player ammunition preserved, exits and waits for the script to re-enable mounting. Contact uses approximate model bounds. The stationary cockpit hides the hull and player gun and supplies mount sounds and a temporary exit hint. Desktop presentation remains unverified. Next connect the registered shots to world tracers and damage, then investigate flight.

Formatting, strict Clippy, Objective-C syntax, 190 portable and 97 installer tests, release build and diff check passed.

## Training 3 Shrike projectiles

The pilot trigger now launches independent world shots at the two transformed muzzles. The engine sweeps the flight path excluding the source hull, adjusts speed during water crossings and dispatches direct hits through the existing damage paths. The Shrike damage type has a separate slot in the shield, player and object damage tables. The original fire and dry-fire states supply muzzle voices. The strongest nearby bolt supplies a flight loop. Direct hits play the explosion sound and emit crescent particles. The preview supports 16 additional visible tracers. Dismount leaves rounds in flight.

Installer tests cover the paired muzzles, opposite stereo pan, the projectile loop at the shot and beyond the scripted 20 m range, collision through the source hull into practice armour, shield scaling, impact feedback, expiry, texture loading and an in-memory velocity change. A portable test checks mid-step crossings in both directions. Full desktop visuals and listening remain open. Next investigate vehicle flight and inherited velocity. The impact shockwave and splash are outstanding.

Passed formatting, strict Clippy, Objective-C syntax, 191 portable and 97 installer tests, release build and diff check. Offscreen Metal compiled the shader library and passed the three terrain colour probes. Tracer pixels have not been inspected directly.

## Shrike translation and jet energy

Training 3 now accepts W/S and A/D once aboard. Jet with neutral forward input to lift, or jet with forward or reverse input to boost. The translated hull carries the camera, exit seat, weapons and collision bounds. The preview reads vehicle speed and energy. Gravity, surface drag, hover, boost and transfer to fired rounds are described in [flight evidence](flight-evidence.md). Motion starts at first directional or jet input. After exit the vehicle coasts. No steering yet.

Tests cover hover equilibrium, forward speed gating, jet threshold and latch, rotated contact with a wall, inherited vertical velocity on a water crossing, modified maneuveringForce, lift and acceleration with live shots, translated eye, energy and continued contact after reset. Formatting, strict Clippy, native syntax, 194 portable and 97 installer tests, release build and diff check passed. Desktop motion remains unverified. Next add angular control and follow the rotating seat and guns.

## Shrike steering and engine audio

Relative mouse input now controls the ship while mounted. The simulation updates angular velocity, ship pose, seat, cockpit, shot direction and the external render transform. Stereo panning follows banking for vehicle shots, engine and boost. The supplied loop profiles play independently. See docs/flight-evidence.md for the steering field spelling, engine constants and uncertainties.

Portable steering tests and live Training 3 checks cover damping, bank direction, moving camera alignment against the render transform, hiding and showing the hull, idle and boost transitions and attenuation. Full checks passed with 195 portable and 97 installer tests, strict Clippy, formatting, native syntax, release build and diff check. Desktop steering feel and listening remain unverified. Next connect VehicleData::onImpact to static contacts.

## Static vehicle impacts

A swept collision now sends the resolved velocity change to VehicleData::onImpact. That script calls damageObject, which runs its shield and damage logic before onDamage. Field reads on an unset local return empty, including indexed reads. Unbound method calls and unknown globals still fail. This permits the original unset %vDataBlock sound reference to remain unchanged. Crash audio comes from the separate client path documented in docs/flight-evidence.md.

The installer test checks no damage at 10 m/s, damage at 11 and destruction at 100. A script-only threshold edit changes the 11 m/s outcome and retains damage at 15. Two simulated contacts verify distinct soft and hard sounds with no replay. Next report the pilot to the destruction callback so the script can distinguish occupied seats during radius damage and execute forced ejection.

Passed formatting, strict Clippy, Objective-C syntax, 195 portable and 97 installer tests, release build and diff check. Desktop audio remains unverified.

## Occupied vehicle destruction

The radius search now reports the actual pilot node and mount to radiusVehicleExplosion. VehicleData::onDestroyed decides whether to skip an occupant in the radius search and issues the dismount, fling and damage calls. The simulation stages those commands during the scene search and runs the linked pilot exit callbacks, impulse and armour damage before leaving the tick. The impulse uses the local deterministic random stream. The destruction host supplies a pre-exit player centre for getTransform, used only as the impulse point. Rotational passenger response is unverified.

The live Training 3 test destroys the occupied fighter, checks the upward ejection, remount timer, cleared seat and a single 0.4 health loss. In-memory changes to the original script change vertical impulse to 225 and crash damage to 0.125. Next remove the final-weapon exception in concussion handling and check the original pickup callbacks.

Formatting, strict Clippy, Objective-C syntax, 195 portable and 98 installer tests, release build and diff check passed. Desktop ejection remains unverified.

## Concussion, empty hands and pickup

Linked named game objects and datablocks in one interpreter scene. Armor::applyConcussion can now run Player::use, ShapeBase::use, Weapon::onUse and the game permission callback before throwing. ShapeBase::decInventory and setInventory update the slot list. Weapon::onInventory calls ItemData::onInventory to unmount the image. The engine validates the resulting list before committing the loose item. There is no minimum weapon count or automatic switch to the first remaining weapon on a throw.

The model index stays valid while the image is absent. Both render paths suppress the gun and muzzle flash. Firing, lock, tone and HUD requests respect the empty slot. The live contact test recovers the disc after the timeout. An in-memory veto in DefaultGame::WeaponOnUse leaves the collected disc in inventory without equipping it. Armor::onUnmount also runs ShapeBase::selectWeaponSlot on a Shrike exit without a saved image. Tested empty, spare disc and targeting laser cases. Desktop appearance and remote control transitions remain unverified.

Formatting, strict Clippy, Objective-C syntax, 196 portable and 98 installer tests, release build and diff check passed. Next link the same slot fallback in station service and power loss.

## Station slot selection

Both station triggers and power notifications now run ShapeBase::selectWeaponSlot with current inventory fields. Removed the native slot-index fallback. The engine supplies an empty last weapon for an unarmed visitor and refreshes slots after a purchase. A test editing the supplied script in memory selects the second weapon instead of the first. Power failure on Raindance restores a spare disc but leaves empty and targeting-only inventories unarmed. The use request still crosses into the station session host.

Formatting, strict Clippy, Objective-C syntax, 197 portable and 98 installer tests, release build and diff check passed. Desktop station transitions remain unchecked. Next verify friendly shocklance hits against the original armour callbacks.

## Practice teams and base shocklance

Ctrl+T, Ctrl+Y and Ctrl+U place allied practice actors. The temporary green marker follows the compacted render index. Practice return fire skips allies. The offline armour and ELF hosts now supply the actor's team and sensor group. Source and target identity remain separate for self damage. This is a practice setting only. Missile acquisition, radius effects, scoring and network team membership remain separate work.

In projectiles.cs the base shocklance applies impulse and plays the hit sound before calling damageObject. The original armour callback rejects same-team health damage when team damage is disabled. Front and rear contacts spent 15 energy and displaced the ally in the direction of the hit. Editing the guard in memory permitted allied damage. ELF acquisition preserved friendly energy and recharge rate. TR2 has a separate early return before impulse that still needs a contact test.

The M1 Pro compiled the Metal source and passed the offscreen terrain RGB check. This does not exercise the green bar itself. Desktop visual review remains open.

Formatting, strict Clippy, Objective-C syntax, 198 portable and 98 installer tests, release build and diff check passed.

## Team Rabbit 2 weapon callbacks

The TR2 package charges hitEnergy before checking teams. An allied contact costs 15 energy but returns without a projectile, impulse, damage or sound. Changing only the team test in memory yields the same effects as hitting an opponent. The firing host now returns staged energy and recloak events even for explicit script returns. Failed callbacks discard the staging state.

The shared hand throw host drives check-tr2 with a full-strength horizontal throw and 5 m/s lateral player velocity. The supplied package, TR2Grenade and TR2GrenadeThrown consumed one grenade, played a throw sound and scheduled detonateGrenade at 2000 ms. Launch velocity was [5.71, 57.14, 11.43] m/s. Doubling the script's inheritance factor changed only the first component. Editing the item's schedule changed the fuse to 825 ms without affecting velocity. The diagnostic stops at registration and scheduling. Live match setup, collision and explosion still need coverage.

Formatting, strict Clippy, Objective-C syntax, 199 portable and 100 installer tests, check-tr2, release build and diff check passed. Next run TR2Game::playerSpawned and the role equipment callbacks.

## Team Rabbit 2 equipment

The isolated TR2 loader now compiles the role and inventory HUD assignment tables and runs TR2Game::playerSpawned, equip, restockRememberedAmmo and equipRoleWeapons. The host stages item counts, selected weapon and HUD requests. This does not yet run a live match or display the TR2 HUD. check-tr2 exercises the two teams and the goalie equipment using the original ammo fields. After one shot each, the disc has 14 of 15, grenade launcher 9 of 10, chaingun 99 of 100, mortar 98 of 99 and the hand grenade 4 of 5.

The installer test checks the team laser, remembered ammo, spawn time and role transitions. Switching a goalie holding the mortar to defense restored the disc and removed the mortar. Offense also removed the lance. Changing the goalie role table in memory changed the mortar allocation from 99 to 94. Next run updateRoles against simulated positions and TR2Physics armour.

Formatting, strict Clippy, Objective-C syntax, 200 portable and 101 installer tests, check-tr2, release build and diff check passed.

## TR2 role selection

The role host loads male and female PlayerData from TR2Physics and executes resetPlayerRoles, initRole, releaseRole, updateRoles and trySetRole. It commits the staged field and inventory changes together. The offline diagnostic places one male player at the origin of a goal-relative coordinate system to obtain the goalie weapons. The starting light suit is still a fixture. Mission goals and match scheduling are pending.

The original callback kept the role unchanged at 400 ms after a simulated contact and allowed the switch at 401 ms. The player was a goalie at 70 m, defense at 71 and 350 m, and offense at 351 m. It preserved 25 percent damage and 50 percent energy across suit changes. A full goalie slot gave defense instead. Reducing the goalie radius in the supplied script to 60 m changed the outcome at 70 m. Next bind player creation and spawn protection.

Formatting, strict Clippy, Objective-C syntax, 200 portable and 102 installer tests, release build and diff check passed.

## TR2 script-created players

Replaced the diagnostic starting armour and energy fixture with TR2Game::createPlayer. Bound player creation and ownership, mission cleanup, transforms, target assignment, sensor groups, timed protection and the two inherited team ranking callbacks. Input fixtures choose a male human client, team and optional remembered inventory. Respawning and being knocked down are independent. The armour, energy, inventory restock decision and protection interval now come from the scripts.

The createPlayer sentinel comparison required numeric comparisons to read the leading number of a transform string. The complete string remains available to setTransform. Native scalar arguments stay strict. The installer test checks both a supplied transform and the script's fallback, sensor group, team ranking and the protection boundary at 2999 and 3000 ms. Editing the supplied duration to two seconds affected both the effect request and event deadline. No network or visual protection effect has been verified. Next connect the team drop sets and actual mission markers.

Formatting, strict Clippy, Objective-C syntax, 201 portable and 103 installer tests, release build and diff check passed.

## TR2 mission drop sets

The marker host exposes mission team groups and authored Marker transforms. DefaultGame::setUpTeams creates SimSets and adds spawn markers. SimGroup::setTeam visits the exposed group subset. TR2Game::spawnPlayer runs the active-match branch and calls pickPlayerSpawn, the inherited DefaultGame implementation, pickTeamSpawn, selectSpawnMarker and teammateNear. The client receives control and the Standard HUD request. setWord now supports the script's planar distance check.

check-tr2 found eight missions by MissionTypes and verified the selected transforms against both team groups on each. Treasure Island chose another marker for a teammate 30 m overhead. A different team did not block that marker. Removing the distance test in memory restored the first choice. A knockdown used the saved death transform. These are isolated active-match checks with a deterministic seed. Prematch camera handling, complete team objects, vehicle counts, actual control of a live character and network synchronization remain pending.

Formatting, strict Clippy, Objective-C syntax, 202 portable and 104 installer tests, check-tr2, release build and diff check passed. Next expose the authored maps in the viewer.

## TR2 offline terrain previews

Use `cargo run -- view treasureisland` or solsdescent, haven, skinnydip, frozenfury, godsrift, phasmadust or crater71. MissionTypes gates the additional maps. The initial camera uses the player transform supplied through setTransform by spawnPlayer with deterministic team-one selection. The base practice simulation remains active. Loading these maps does not enable TR2 match rules.

ImageIO decodes the supplied 512-square 24-bit BMP faces. Four missions reference an absent volcanic_starrynite_v5_DN. The replacement starrynite_v5_DN comes from sky_volcanic_starrynight.dml paired with the same environment map. Fog volumes extending above the sea are no longer classified as underwater fog. Atmospheric volume rendering and secondary WaterBlocks remain outstanding, including the lava on Frozen Fury.

All eight debug viewer launches completed resource setup and reached Metal initialization. No display GPU was available in the sandbox. Installer coverage checks team markers and scene assets. Next add the TR2 StaticShape models from tr2items.cs.

Formatting, strict Clippy, native syntax, 202 portable tests, 105 installer tests, release build and diff checks passed.

## TR2 static models

Mission StaticShape objects now resolve shapeFile from the active TR2 definitions. The viewer appends these instances to the structure mesh before building simulation collision. All eight maps had two goal panels and retained the authored count of static objects. The supplied goal panel contains zero vertex normals. Rigid geometry now derives those missing normals from triangle winding while preserving existing smoothing.

This uses visible geometry for collision. Goal scoring, launcher triggers, exact translucent materials and comparison with original gameplay are pending. The next interpreter work is signed 32-bit masks for missionLoadDone and its sensor calls.

Formatting, strict Clippy, Objective-C syntax, 203 portable tests, 105 installer tests, release build and diff checks passed.

## TR2 mission initialization

Signed shifts and bitwise complement now preserve every team mask, including values that cannot round-trip through f32. Tests cover all 32 complements, the sign bit, short-circuit logic, precedence and invalid shifts. Nonrepresentable masks keep integer storage for mask operations, comparison and text conversion. They are not silently converted for floating-point arithmetic.

The preview now runs TR2Game::missionLoadDone and DefaultGame::missionLoadDone with the client joining after setup. The supplied initGameVars, resetPlayerRoles, setBonus, setUpTeams and goal and sphere searches run. The host records visibility and friendly masks, colors, gravity and pending requests. The neutral bonus broadcast reads an unset color. Power traversal, objective initialization, AI, waypoint cleanup, bonus objects, client message delivery and dispatching the requested dynamicUpdate schedule remain separate work. These checks do not yet switch the practice simulation to TR2 gravity or equipment.

check-tr2 verified each team on all eight maps, including the actual group goal coordinates and scripted goalie selection with mortar ammo. Next connect the supplied flag objective callback to the authored Item and mission cleanup.

Formatting, strict Clippy, Objective-C syntax, 203 portable tests, 105 installer tests, check-tr2, release build and diff checks passed.

## TR2 flag and scheduled match checks

TR2Game loads the physics and item modules via exec and supplies the flag datablock. MissionGroup exposes the flag to SimGroup::objectiveInit, GameBase::objectiveInit and TR2Flag::objectiveInit. The resulting home transform, marker creation and cleanup, target masks and sensor requests are checked. The viewer loads the home model as non-colliding geometry, grouped with the vegetation toggle for now. The flag is stationary. Pickup, throwing, scoring and return are pending.

The offline check follows the zero-delay dynamicUpdate request, then executes the script's recurring updates, alternating empty observer queue validation and role validation. A home flag has zero velocity. Global object method calls resolve through fields while host calls like $AIGrenadeSet.add remain supported. The first viewer smoke check exposed a regression in this distinction. After correction Treasure Island loaded 18 interiors and 34 static shapes up to Metal device creation. The clock test moves away from a goal and verifies role changes exactly at 1000 ms, then 1750 ms with a modified in-memory script. The zero-delay event is restricted to dynamic updates with a bounded dispatch loop. The simulated clock starts on the staged client's first update. Audio requests, AI, power traversal and bonus object setup still need work.

Formatting, strict Clippy, Objective-C syntax, 203 portable tests, 105 installer tests, check-tr2, release build and diff checks passed. Next connect scheduled role changes and physics to the live character.

## Live TR2 roles and armour

Selecting a TR2 map now loads its three male shape constructors through TR2Physics. The viewer uses those rigs and the live simulation advances the scheduled match callbacks against the player position and current health and energy. The role script controls armour changes and health and energy ratios. The script's gravity and movement fields apply to the player. The base practice kit, projectile rules, damage callbacks and HUD still need integration.

DTS 24 adds a ground key count and separate translation and rotation arrays and guards. The light model uses unprefixed skin names. Its root DSQ contains only empty Jetflare and Damage channels, so the renderer uses its authored bind pose for idle. The base idle has incompatible translation scale. TR2 heavy forward ground travel is 11.433 units per stride. The local test loads all three rigs and exercises placement, scheduled movement between role zones, partial health and energy, reset and two seconds of simulation. The viewer reached Metal initialization on Treasure Island. Desktop animation and camera framing remain unverified.

Formatting, strict Clippy, native syntax, 203 portable tests, 106 installer tests, release build and diff checks passed. Next use the role-specific bounds and eye position.

## Role geometry

The active role supplies its armour boundingBox. Movement uses three overlapping spheres, with radius based on the smaller horizontal extent. The terrain grid includes the largest supported role when indexing faces. A wall across a cell boundary contacts the heavy body and clears the base body. Local hit tests use the full scripted dimensions. Eye height comes from the Eye node of the resting pose, keeping the camera stable during animation. Player shots, listener, chase pose, liquid interaction and hand item queries use that height. Other modes retain the previous eye height and contact dimensions. Practice actor geometry and stock runtime comparison remain open.

Formatting, strict Clippy, native syntax, 204 portable tests, 106 installer tests, release build and diff checks passed. Next bind scripted TR2 weapon images and inventory.

## TR2 weapon slots and projectile bindings

TR2 maps bind image state graphs and firing callbacks using the same image list as check-tr2. The team targeter is selected by the issued inventory. The lance exports its handle directly as the root. The beam, lance, projectile speeds, blasts, velocity inheritance, chaingun damage and projectile callbacks come from active definitions. The grenade and grenade launcher declare switch profiles with distinct effect references. Only fields shared by all definitions can be read. The live role host synchronizes ammo and the current mount before the next update so removing the mortar runs the script's own disc selection.

The focused Treasure Island test fired the disc, chain, grenade launcher and mortar through Combat. It checked the team beam colour, mortar removal and the retained disc count. The debug viewer reached Metal setup. Team damage, projectile effects, oversized weapon presentation, inventory HUD, hand items and energy pack integration need further work.

Formatting, strict Clippy, native syntax, 204 portable tests, 106 installer tests, release build and diff checks passed. Next bind energy packs and thrown grenades.

### TR2 hand grenades and pack recharge

The initial role kit now replaces practice hand stock and mounts the TR2 energy pack. Role changes refresh the recharge rate through the image callback. The grenade key uses the inventory lookup, active hand callback and TR2 thrown item. The inherited ItemData collision script queries the contacted object and runs ShapeBase pickup on armour. The thrown datablock has no inventory capacity. The dry and submerged particle definitions share the base loader. Both audio profiles reference the same sample and description.

The Treasure Island installer test checked recharge, key press and release, five grenades down to four, player and world contact, fuse and detonation. Formatting, strict Clippy, native syntax, 204 portable and 107 installer tests, release build and diff checks passed. Desktop effects, mounted contacts and native bounce accuracy remain unverified. Next connect TR2 damage and scheduled role validation.

### TR2 damage and role validation

TR2 armour inherits damage scales through its own datablock chain. The shared profile loader now supplies those scales, practice actor dimensions, health, mass, heat and ammo. The active Armor damage package runs before its parent. Live damage sees the match clock, goal pause and invincibility. Its delayRoleChangeTime write feeds the next scheduled validation.

A Treasure Island hit just before validation delayed the goalie transition until the next check. A separate installer test changed the timestamp by seven milliseconds in memory and checked allied damage suppression, self damage, invincibility and the post-goal guard. Formatting, strict Clippy, native syntax, 204 portable and 108 installer tests, release build and diff checks passed. Offline team damage remains off. Goal scoring, kill callbacks and respawns still need live match integration. Next exercise the flag collision and possession callbacks.

### TR2 possession callbacks in the match diagnostic

The original TR2Flag collision reaches playerTouchFlag, including the package bounds check, client and game guards, mounting, home visibility, carrier targeting and goalie protection. The interpreter compares an empty string numerically as zero. Match updates dispatch all events at the same deadline. Carrier health, timed possession scoring and hot-potato callbacks run on that clock. Flag bonus evaluation, HUD delivery, smoke and damage application remain pending. The live viewer still displays a stationary flag.

Both teams picked up the flag on eight maps in check-tr2. Treasure Island verified the out-of-bounds guard, health messages at 700 ms, points at 2000 ms, a changed script award and the first damage request at 17 seconds. Next connect charge, throw, loss of possession and return.

Formatting, strict Clippy, native syntax, 205 portable tests, 109 installer tests, release build and diff checks passed.

### TR2 charged passes and flag return

Both teams on all eight maps now pass the flag in check-tr2. The server charge commands and serverCmdThrowFlag reach Game.dropFlag, ShapeBase.throwObject, TR2Flag.onThrow and playerDroppedFlag. Two unset local vectors in the supplied throw callback now convert to zero in VectorNormalize and VectorAdd. Native vector arguments remain strict. The fixture supplies player motion and ground height. Mass comes from the flag datablock.

A 600 ms throw with lateral movement checked the impulse, dismount and self-pass veto. After setting velocity to zero the test verified that the script returned the flag to its original transform at the 12-second deadline measured from the first slow check. Possession points stopped. Flag smoke and bonus history are recorded requests. Next integrate live player contact and throwing, native movement and presentation.

Formatting, strict Clippy, native syntax, 206 portable tests, 110 installer tests, release build and diff checks passed.

### Live TR2 flag

On TR2 maps, move through the home flag and hold Ctrl-F to charge a pass. Release F to throw. Simulation uses the original server commands, role clock and damage package. The flag mesh uses an extra rigid transform in the existing Metal deployment buffer. The pickup test uses the player bounding box and a swept point. World bounces share thrown item handling with scripted friction and elasticity. Native drag, rotation, liquid response, goal scoring, thrown smoke and carrying imagery still need work. No carried image is drawn yet.

The Treasure Island live test validated mesh tags, hiding on pickup, live damage after 17 seconds, forward flight and automatic return. Debug map startup reached the sandbox Metal device boundary. Desktop play remains unverified. Next connect the original client gauge scripts and charge cancellation.

Formatting, strict Clippy, native syntax, 206 portable tests, 111 installer tests, release build and diff checks passed.

### TR2 client throw control and gauge

Live Ctrl-F runs throwFlag in controlDefaults.cs. The original client grab/drop handlers set possession. The gauge script creates GuiProgressCtrl and controls visibility, value, border, updates and cancellation. The native HUD uses the center and relative sizing rules with the supplied PlayGui extent. The two user color preferences were absent in the base script survey, so the gauge uses provisional cyan and white. Rendering and placement still need desktop review.

In Treasure Island, a normal 600 ms charge reached 51 percent before sending the throw. Holding beyond 2500 ms hid the gauge and kept the flag. The separate installer test doubled the scripted increment in memory and verified the 12 ms step, cancellation and command sequence. The active key path starts only while carrying, so pre-charged one-timers remain open. Next render the mounted flag on the animated player.

Formatting, strict Clippy, native syntax, 206 portable tests, 112 installer tests, release build and diff checks passed.

### Third-person flag mount

The mounted image uses the flag mesh from the mission. The mounted pose cancels its baked home rotation and position, applies the TR2FlagImage offset and follows the corresponding player mount bone and yaw. Each rig resolves its own node index. The hidden world flag stays hidden in first person. Treasure Island checked the transformed origin on all three rigs at two pitches with a quarter turn. Lighting, scale, clipping and the handoff at release need visual comparison on desktop. Next trace the Goal, GoalPost and GoalCrossbar collisions.

Formatting, strict Clippy, native syntax, 206 portable tests, 112 installer tests, release build and diff checks passed.

### TR2 goal panel collision and scoring

The collision mesh records shape boundaries. Static mission objects match by position and shape filename and swept flag contacts use the corresponding object ID. The active flag callback handles Goal, GoalPost and GoalCrossbar. goalCollision emits a position followed by two zeroes for its new transform. The binding treats this short zero rotation as identity. The post-goal schedule runs afterGoal, afterGoal1 and resetTheField through forceTeamRespawn, forceRespawn and the package and parent Player scriptKill methods.

All 16 panels were found by short casts into actual mesh triangles. Treasure Island exercised the minimum jackpot rejection, crease veto, a seeded 55-point goal, placement 80 units above the goal and the four-second reset. This verifies scoring independently of earning the jackpot. Live bonus generation, assist history, feedback delivery and persistence through respawn remain open. Next extend constructors for indexed bonus data and execute initializeBonuses.

Formatting, strict Clippy, native syntax, 206 portable tests, 113 installer tests, release build and diff checks passed.

### Indexed ScriptObject fields and TR2 bonus registration

Constructor fields now evaluate subscripts and multi-dimensional keys before evaluating values. The TR2 loader collects bonus initializer statements from eight script modules and groups them within the existing callback token limit. The mission initialization request runs initializeBonuses with reserved named object IDs, dynamic fields and class and superclass dispatch. Bonus::addCategory wires the four flag categories to the original data tables. The resulting registry is shared across match snapshots.

A portable regression checked index expressions and evaluation order. The installer test checked category order, table references and an in-memory change to the passer speed threshold that reached the mission's Noun object. Next link these objects to the award path.

Formatting, strict Clippy, native syntax, 207 portable tests, 114 installer tests, release build and diff checks passed.

### TR2 catch scoring and category timers

The flag contact program now links the initialized bonus objects, transient BonusData instances, Player and ShapeBase. It supplies player velocity, aim and a vertical terrain sample. The supplied callbacks build category data, award the jackpot and schedule performEffects on the actual category receiver. The flag return path links the same history. Player::setInvincible writes are reflected in combat after contact and field reset.

The local catch regression measured zero points at rest, three at speed 90 and nine after changing the Tiger entry in memory. The fast catch reached Client.play2D through ServerPlay2D. The viewer still needs to consume these requests. Multi-client assists, precision of the terrain sample and persistence across lives remain unverified.

Formatting, strict Clippy, native syntax, 208 portable tests, 115 installer tests, release build and diff checks passed.

### Capture the Flag objective and capture checks

The user switched priority to Capture the Flag. TR2 bonus scoring was pushed as f15c0ba. The subsequent incomplete audio work is isolated in the local stash named `Paused TR2 bonus audio wiring after f15c0ba`. The user's AGENTS.md edit stays separate.

Run `cargo run -- check-ctf` with the local base installer. The diagnostic activates the supplied CTFGame package through DefaultGame::activatePackages. It runs CTFGame::initGameVars and Flag::objectiveInit for the two teams, with flag transforms and sibling stand membership from the mission hierarchy. It then executes Flag::onCollision, the CTF touch and capture callbacks, recalcScore and flagReset in separate scenarios for each team. Mounted and dead players were rejected. Archipelago and the two other lush maps without sibling stands keep their flags independent of stand animation. Dangerous Crossing and Katabatic ran both stand thread directions.

All ten cases scored 101. An installer regression changed the demo and retail team capture awards independently in memory. The retail result became 301. Katabatic selected Starwolf and Blood Eagle, while the lush missions selected Blood Eagle and Diamond Sword. Katabatic is a headless fixture only.

The diagnostic supplies the local client, initial score and timer state. It records schedule, messaging, AI and ranking requests without dispatching them. It does not yet run the complete mission load, render CTF objectives or dispatch live player contacts. Next connect those paths. The original playerDroppedFlag schedules flagReturnFade, which schedules flagReturn. A manual return uses vectorDist on flag positions and seven-component transforms to calculate the return award. Check that path and the touch cooldown before relying on repeat scoring.

Formatting, strict Clippy, native syntax, 208 portable tests, 116 installer tests, release build and diff checks passed.

### Live offline Capture the Flag

Titan, Raindance, Dangerous Crossing and Archipelago now load their CTF package and objective data. The local player uses the existing practice team. The flag mesh uses each script-selected skin and the same animated image mount calculation used for TR2. A home item is non-solid. Contact uses the supplied pickupRadius measured from player centre. Carried items hide in first person.

Ctrl-F dispatches serverCmdThrowFlag. ShapeBase::throwObject also handles the random direction on carrier death. The engine applies the scripted impulse and mass, terrain and structure contact, friction and elasticity. Collision timeout lasts until separation, an approximation. The event queue runs return fade and return callbacks, touch cooldown including the delayed eval, and stalemate timers. VectorDist reads positions from seven-component transforms. Messages are passed through the existing client notice and sound path. Match state survives player respawn. Offline mission cycling resets the CTF state on the current map.

The four-map simulation test checks both render poses and capture feedback. The Archipelago test additionally covers the team score, moving throws, reacquisition, cancellation, the score limit, death, timed return and manual return scoring using a simulated defending client. Dangerous Crossing reached the GPU boundary in the sandbox. The building pipeline compiled offscreen on Apple M1 Pro. Desktop appearance and audible playback remain unverified.

Still outstanding are full mission startup, opposing actors and AI, out-of-bounds and liquid handling, stand animation, fade rendering, original objective HUD and scoreboard, complete end-of-match handling and networking. The diagnostic host still stages AI and rank requests. DefaultGame::gameOver and mission selection are offline boundaries.

The two exterior stands on each of Dangerous Crossing and Archipelago now use mission transforms and the supplied ExteriorFlagStand model. The four release maps built their scene geometry. Dangerous Crossing also ran outside the sandbox without reporting startup errors until the brief test was stopped. The viewer window was unavailable to the inspection tool.

Formatting, strict Clippy, native syntax, 209 portable and 118 installer tests, release build and diff checks passed.

### CTF team spawn selection

The base installer contains version 8 .spn files paired with the mission terrain. After six header words comes a point count and packed XYZ floats, then a zone count and 29-byte records. Each record contains a leading word, sphere centre, radius, one indoor byte, node count and first node. The sphere coordinates match the mission SpawnSphere fields. Archipelago has 295 locations in 12 zones. Dangerous Crossing and Raindance have 200 each, Titan and Katabatic have 296 each.

The spawn host runs DefaultGame::setUpTeams, SimGroup::setTeam and claimSpawn over mission spawn groups. On death respawn, pickPlayerSpawn executes pickTeamSpawn, selectSpawnSphere, selectSpawnZone and selectSpawnFacing. The engine supplies original .spn locations, random draws and local actor box checks. P preserves free-camera practice placement. The original indoor whereToLook heuristic remains unknown, so indoor spawns retain the input transform. Collision rejection does not yet include vehicles, turrets or other movable items. Exact random sequence and outdoor yaw need desktop comparison.

Portable checks cover truncated files, invalid points, counts and ranges. The installer regression checks 200 selections against the original team's zones, retries with the first position occupied and exercises actual death respawns on all four live CTF maps. mAcos now accepts numeric strings from getWord.

Formatting, strict Clippy, native syntax, 210 portable tests, 119 installer tests, release build and diff checks passed.

### CTF objective HUD

ClientMissionDropReady and resetScore supply initial team messages. ObjectiveHud.cs builds the eight GuiTextCtrl objects and handles subsequent team and flag messages. The registered function parser accepts up to 8192 tokens to accommodate setupObjHud. The native view draws the resulting PlayGui objective panel with original profile colours, separators and Univers Condensed glyphs. The offline test covers carrier, field, home and score changes. Inspected the rendered bitmap for both team rows. Desktop positioning, audio, full scoreboard and the parent mission lifecycle still need verification.

Formatting, strict Clippy, Objective-C syntax, portable and separate installer tests, release build and diff checks passed.

### CTF mission area and dropped flags

The shared mission object reader supplies the MissionArea rectangle. The live player invokes enterMissionArea and leaveMissionArea on crossings. A carrier leaving immediately loses the flag. Picking it up outside schedules boundaryLoseFlag, which checks the current client state when it runs. Impulses from timed callbacks and throws use the same item mass and world box centre. PlayerDroppedFlag deliberately skips its usual fade timer outside the area in this installer.

Flag::onEnterLiquid receives coverage from the original DTS bounds and the scene liquid type. Coverage is approximate at the item centre using the existing single water volume. The Archipelago installer regression checks pickup outside, the 2999/3000 ms transition, return inside at expiry and distinct ocean and lava outcomes in a synthetic volume. No real lava map has been visually verified.

Formatting, strict Clippy, Objective-C syntax, 210 portable tests, 119 installer tests, release build and diff checks passed.

### CTF flag stand animation

ExteriorFlagStand::onAdd selects the DTS Activate sequence through playThread. Its parent callback remains deferred. OnFlagTaken and onFlagReturn reverse and resume the same thread. Existing fixture geometry stays in the collision scene and uses the rigid animation renderer for the visual pad. The DTS has 17 frames over 0.533334 seconds. Full masks include a trailing bit beyond the ninth node, accepted only when the stream has exactly one channel per node.

Live scene checks demonstrate a roughly 0.361 unit descent and exact return on Dangerous Crossing. Archipelago activates both stands but its flag groups do not link them, so pickup leaves the pads raised. Titan and Raindance have no exterior stands. Formatting, strict Clippy, Objective-C syntax, 210 portable tests, 119 installer tests, release build and diff checks passed. Desktop appearance still needs comparison.

### CTF mission load callbacks

CTFGame::missionLoadDone now runs DefaultGame::missionLoadDone. The shared host indexes mission spawn groups and invokes setUpTeams during load. Its resulting groups and fields feed pickPlayerSpawn. The objective group traversal calls GameBase::objectiveInit and Flag::objectiveInit. The callbacks also initialise sensor masks and colours, team scores and cooldowns. The live clock dispatches the two recurring checkVehicleCamping callbacks. These CTF scenes have no simulated vehicles, so their vehicle radius searches are empty. Vehicle penalties remain untested. The objective scene contains flag groups and stands only. AI, power, general position markers, pre-existing clients and unrelated waypoint objects are outside this pass.

Changing the starting score in memory to seven changed both team scores. Tests checked all 96 sensor colours, the 999/1000 ms reschedule boundary and both teams across five missions. Formatting, strict Clippy, Objective-C syntax, 210 portable tests, 119 installer tests, release build and diff checks passed.

### Katabatic and snow

Run `cargo run --release -- view katabatic`. The initial eye and yaw come from the first Observer camera. Free camera retains its existing pitch. The supplied sky_ice_blue.dml references a missing desert/skies/ice_blue_emap. The matching PNG is in ice/skies. Startup loads ten sky layers, four terrain materials, 29 interiors and 58 static shapes.

The Snow datablock selects the snowflake sheet, square sprites and no sound profile. The mission supplies 2000 flakes, radius 125 and speed range 0.25 to 1.5. Metal uses facing quads, omits rain splashes and applies the mission speeds directly for snow. Rotation and drift remain approximate. The desktop debug viewer stayed running until closed during the smoke check. The offscreen terrain pipeline passed on the Mac. Visual and audio parity remain unverified. The live scene test checks asset decoding, no rain loop, flag capture, stand movement and respawn.

Formatting, strict Clippy, Objective-C syntax, 210 portable tests, 119 installer tests, release build and diff checks passed.

### CTF match start and F2 scoreboard

DefaultGame::clientMissionDropReady now sends team information, issues control requests and marks the client ready. Client HUD assets are already initialised by the separate equipment host. The first live tick runs DefaultGame::startMatch, which clears ranks and deployable counts, starts the time check and populates the local client. Offline practice has no configured host time limit. Score arithmetic now coerces empty text to zero while retaining strict native validation.

F2 executes toggleScoreScreen, serverCmdShowHud, updateScoreHudThread and DefaultGame::updateScoreHud. The server schedules the three-second refresh. F2 or Escape runs serverCmdHideHud and cancels it. The client runs ScoreScreen::loadHud, header callbacks and ScoreScreen::addLine. Row assignment and rich text layout use a limited native adapter for the CTF messages. Original hudDlgs.gui fields, nine window textures, colours and font pages supply the panel. The outer shell title, scrolling, observer links and full cursor action map are pending.

Verified the rendered bitmap with Blood Eagle 101, Diamond Sword 0 and Local 50 after capture. Checked the zero player count, 2999/3000 ms refresh and cancellation. Keyboard presentation still needs a desktop check.

Formatting, strict Clippy, Objective-C syntax, 211 portable tests, 119 installer tests, release build and diff checks passed.

### CTF practice roster and kill scoring

Practice actors register via resetScore and populateTeamRankArray and leave via removeFromTeamRankArray. Fatal armour hits retain the damage type and source. The local death callback forwards its updateKillScores request. CTFGame::updateKillScores decides bonuses and penalties. Point-radius searches cover mission generators and visible flags. Generator bounds, vehicles, turrets, damage assists and network clients remain incomplete.

Stock awardScoreGenDefend increments the correct field but calls recalcScore with an unset %cl. Empty receiver assignments evaluate the RHS and discard writes. The counter and message still work while the displayed bonus may wait for a later score recalculation. This compatibility assumption needs original-engine confirmation.

Archipelago tests cover enemy death, defence near a flag and a generator, local carrier death, duplicate suppression, suicide, teammate penalty, rank changes and clearing the roster. Normal practice damage still obeys the existing team settings. The team kill regression invokes the score callback directly.

Formatting, strict Clippy, Objective-C syntax, 212 portable tests, 119 installer tests, release build and diff checks passed.

### Practice flag interactions

Practice clients have separate player receivers, overlap, image slots and scripted area crossings. Contact, carrier loss, thrown flag physics, clears and captures execute the same callbacks as local play. Team and team-except messages now supply local notices and flag audio. Rendering uses each actor's armour rig and current pose or the standing pose when unarmed. Each released flag now has its own pending impulse.

The live Archipelago regression checks carrier text, flag_taken.wav, mounted pose, drop on death, recovery on removing actors and script awards on both sides. Position samples at both bases with the same practice ID verify capture, independently of pathfinding. No autonomous pathfinding is implied.

Katabatic contains AIObjective blocks. The other four live maps have no inline objectives. Inspect ai.cs, aictf.cs, aiobjectivebuilder.cs and aiobjectives.cs. The builder is an editor utility. If using it for offline practice, generate only in memory and retain authored mission objectives.

Formatting, strict Clippy, Objective-C syntax, 212 portable tests, 119 installer tests, release build and diff checks passed.

### CTF team objective queues

Mission load now runs CTFGame::AIInit and the original AIInitObjectives, AIInit and mission initialisation callbacks. Katabatic supplies 52 and 54 objectives. On the four maps without inline objectives, the stock editor builder runs on flags in memory, producing six per team. The installer regression checks both team registrations and the four touch objectives and targets per queue. Sorting currently uses first-level weights. Nonflag targets, the AI scheduler and navigation remain incomplete.

Formatting, strict Clippy, native syntax, 212 portable tests, 119 installer tests, release build and diff checks passed. Next run the original touch-object weighting and selection scripts.

### CTF practice flag assignment

AIChooseObjective now runs against the four AIOTouchObject entries for each team. The supplied scripts compute equipment, affinity and priority, assign and release tasks, create escort requests and reassign displaced teammates. Script fields, group membership and IDs are released on removal. The offline selector currently polls every half second and on roster changes. This interval is provisional. Path queries use direct distance, practice inventory reports no carried equipment, and the station set is empty.

The installer test exercises two players per team across the five maps. A separate Archipelago scenario checks the carrier's capture task, scoring and renewed grab assignment. Next connect AITouchObject::assume and monitor to engine movement requests.

Formatting, strict Clippy, Objective-C syntax, 212 portable tests, 119 installer tests, release build and diff checks passed.

### CTF practice runner movement

M cycles Still, Walk, Run, CTF on a CTF map. Practice clients use the original AITouchObject::assume and monitor to request stepMove or stepIdle. The engine follows those requests at the practice run speed using existing support and body clearance checks. Idle patrol currently stops, AI chat and engagement targets are absent, and the task polling interval is provisional. The direct path stops at walls and gaps.

On Archipelago the test starts four metres from the flag and walks to pickup over simulation steps. The next goal matches the home flag. A separate contested case reaches home and waits when its own flag is away. A portable test checks wall blocking, going beyond the old lane and stopping inside the requested tolerance. No desktop keyboard test yet.

Only Katabatic among these five maps has a supplied .nav. Its v8 prefix has 2592 links, 2307 positions and 13846 bounding planes. Treating the links as bidirectional gives disjoint 127- and 139-node components near the two flags. Check these before attempting outdoor routes.

The Titan return-fire regression initially left the target running. It now checks the fourth mode before cycling back to Still. All 15 installer integrations then passed alongside 104 installer library tests, 213 portable tests, strict Clippy, formatting, native syntax, release build and diff checks.

### Katabatic interior routes

The navigation reader handles the version 8 link and position arrays and validates counts, references and float bounds. Offline routing treats interior connections as bidirectional and uses portal midpoints and nearest node attachment. AI path distance uses these routes where available and direct distance elsewhere. Runner steering caches the route and follows intermediate points while retaining the scripted final destination and tolerance.

The installer regression starts runners on opposite sides at nodes 1759 and 675, over 30 metres from their target flags. Each crosses several waypoints under live collision, takes the flag and receives a home order within 1300 simulation ticks. This covers indoor pickups only. No full crossing or desktop test is implied.

The later grid contains 188 by 176 cells, offsets 16 and 40 and a byte of adjacency per cell. The eight bits observed in order are (-1,-1), (0,-1), (-1,0), (1,-1), (-1,1), (1,0), (0,1), (1,1). All reciprocal links matched. The subsequent 2155 quadtree records cover 32758 cells, exactly excluding the 330 with no links. The 18392 six-byte records then reference indices up to 4461, consistent with 2155 outdoor and 2307 indoor nodes. Traversal annotations are unresolved.

Formatting, strict Clippy, native syntax, 214 portable tests, 120 installer tests, release build and diff checks passed.

### Terrain routes on the supplied Katabatic grid

The version 8 reader validates grid dimensions, edge bounds and reverse links. A* uses eight directions and the mission terrain spacing. Vertex heights come from the same terrain data as collision. Walk costs penalise vertices touching a triangle steeper than the current practice controller can traverse. Costs are an offline approximation. The first candidate test started on an unplaceable cliff and a subsequent route stopped immediately with unweighted adjacency. With the slope cost the runner travels from (-96, 0) to (-96, 96), detours in X and arrives within 0.3 metres under live terrain and building collision. The two indoor cases still run separately.

A synthetic six-cell grid checks a detour, blocked cells, missing reverse edges, out-of-bounds links and truncation. A blocked endpoint can still prevent a grid route. Next connect outdoor regions and indoor nodes using the additional navigation records and actual clearance checks.

Formatting, strict Clippy, native syntax, 215 portable tests, 120 installer tests, release build and diff checks passed.

### Katabatic full CTF runs

The v8 reader now validates terrain regions and follows the 5020 cross-region candidate links between outdoor and indoor nodes. The final traversal word is still opaque. Offline planning considers short, nearly level transfers and tests candidate segments in an isolated copy of the practice movement controller against the collision world. The selector estimates distance without those probes. The grid and portal paths connect both bases.

Straight walking failed at raised lips. Runners now anticipate obstacles with a lower-body ray and launch using the same supplied armour datablock as player motion. The jet burst, approach costs and search limits are offline assumptions. Thrust, jump velocity, minimum energy, drain, recharge, mass and slope checks use the script data. Jet burns raise the individual runner's seeker heat. This is separate from the manual target heat toggle. External impulses still use the existing practice motion solver. Visual jet effects on practice players and game-engine timing comparisons remain open.

The installer regression runs one light runner at a time. Starting in its own Katabatic base on each team, it reaches the enemy flag and returns for a scripted capture with 101 points. It advances the practice range and CTF runtime together at 8 ms without position changes by the test. Two outdoor approach cases check entry and pickup. The missile regression checks energy use, heating and cooling without affecting an idle bystander. This does not establish all spawn points, team tactics, other armour, online prediction or solutions for maps missing .nav.

Try P in Katabatic, then T to place an enemy light on walkable ground or Ctrl-T for a friendly. M three times selects CTF. F2 shows the score.

Formatting, strict Clippy, native syntax, 215 portable tests, 120 installer tests, release build and diff checks passed.

### CTF power startup

DefaultGame::missionLoadDone now sends ordered root clearPower and powerInit arguments to the existing station grid. Its first transaction executes both supplied functions on the shared power tree before generator deltas. This bridges two script hosts without copying the grid into the flag simulation. There is no live interleaving of power queries during the remaining load callbacks. Other modes keep their previous initialisation.

The unit test changes the inherited supply and reverses call order. The five CTF maps exercise all generator masks, pad lights and interior alarms using the real Stations constructor. A change to the supplied defaultgame.cs in memory gives the root three inherited sources. With all generators offline, all Raindance pads then remain powered. Next run team vehicle count and position marker setup and honour AISystemEnabled at match start.

Formatting, strict Clippy, native syntax, 216 portable tests, 120 installer tests, release build and diff checks passed.

### Vehicle setup and AI activation

DefaultGame::setUpTeams now calls clearVehicleCount from scripts/vehicles/vehicle.cs. The original argument is the team group object ID plus one. Preserve that script result and copy only VehicleTotalCount globals to the combat vehicle host. These do not initialise the numeric team keys used by some later callbacks. Marker traversal runs on the CTF groups and objects in the host. None of the five missions declares resetPos or respawnTime. Actual marker creation and vehicle purchases remain open. An in-memory script change proves count writes and nested traversal. DefaultGame::startMatch now enables practice task selection through AISystemEnabled.

Formatting, strict Clippy, native syntax, 216 portable tests, 120 installer tests, release build and diff checks passed.

### CTF capture celebrations

The interpreter supports multiple switch alternatives. AIflagCap and AIRespondToEvent now schedule nearby teammates' responses, using AIPlayAnimSound's sound-only path while aimAt remains unavailable. Practice voices use male1. The audio reader handles the short final IMA blocks in these clips. The Archipelago regression verifies delayed spatial playback, cancellation on removal and PCM decoding. Listening and animated gestures remain open. Proactive AI radio is temporarily disabled pending message thread delivery.

Formatting, strict Clippy, native syntax, 216 portable tests, 120 installer tests, release build and diff checks passed.

### Scripted CTF radio

Removed the temporary AI chat override. The host now installs the original canned chat definitions, interns their tags, schedules AIProcessMessageTable and forwards team messages through the server and client scripts. Offline peers use male1 and are unmuted. Clearing a roster ends the conversation before reusing IDs. Voice clips decode on demand. The Katabatic round trip checks that friendly attack text and the matching voice file arrive and enemy radio stays private. Archipelago covers mixed teams and leaving during a thread.

The first run caught a regression in ammo pack transfers. Resolve numeric text IDs from getWord only when the host recognises the ID, preserving named datablock field handling. Both targeted regressions passed. Concurrent chat handles, default key labels, gesture playback and listening on hardware remain open.

Formatting, strict Clippy, native syntax, 216 portable tests, 120 installer tests, release build and diff checks passed.

### CTF time limit and PlayGui clock

Read TimeLimit from serverdefaults.cs (30 minutes). DefaultGame::startMatch runs EndCountdown. The timer host permits the long delays and immediate warnings used by this function. notifyMatchEnd and UpdateClientTimes send the local text, audio and clock packets. The original setSystemClock drives HudClock, with its PlayGui rectangle, font profile and hud_mistimer bitmap. The display uses ceiling seconds and MM:SS pending a reference capture.

A shortened 30-second test checks bitmap changes, the 10-second WAV, five milliseconds of elapsed time after a sync and the scripted extra millisecond at expiry before same-map cycling. Formatting, strict Clippy, native syntax, 216 portable tests, 120 installer tests, release build and diff checks passed. Dangerous Crossing launched on the desktop and was stopped after startup. Clock appearance in player mode and audible warnings remain unverified.

### Flight presentation for CTF runners

Runner flight selects armour jump, jet, fall and landing sequences from movement and actual thrust. The tracking pass still controls torso twist and the muzzle. A carried flag uses the displayed pose. Player and practice models share nozzle transforms, emitter properties, particle lifetime and plume falloff. The renderer consumes compacted live actor slots and skips target effects in hitbox view. No simulation impulse or movement tuning changed.

The Katabatic two-team regression loads the real rigs, checks active plume locations, pose availability, energy draw, release and expiry while retaining the full-route capture assertions. Visual blending, landing contact under knockback and sound for remote jets remain open.

Formatting, strict Clippy, native syntax, 216 portable tests, 120 installer tests, release build and diff checks passed.

### Eleven CTF missions

Added RiverDance, Minotaur, Tombstone, DustToDust, BeggarsRun and Sanctuary. Each uses its mission camera, supplied version 8 navigation graph and authored AI objectives. The two-team diagnostic verifies 22 captures worth 101 points each. Installer tests cover the live scene, materials, sky, precipitation, generator and station state, flag animation, respawn and occupancy. Full cross-base runner traversal is still only proven on Katabatic.

BeggarsRun uses 1.2 horizontal scale for both flag stands. Transform animated deltas in local space and reject rotations that would require shear. Its FlagGrab objective requires an energy pack. The AI test now proves both refusal without one and assignment with one via inventory fields. Practice clients still need station acquisition. Sanctuary has ten separate pools and only the first is active at this checkpoint.

Formatting, strict Clippy, native syntax, 216 portable tests, 120 installer tests, release build and diff checks passed. The new maps have headless coverage. Desktop verification remains open.

### Sanctuary water volumes

The environment carries up to ten pools sharing the primary liquid type, surface texture, density and viscosity. CPU volume queries test each horizontal footprint, box coverage uses its floor and a projectile segment picks the first intersected surface. Rendering culls pools separately. Keep one half-resolution reflection at the nearest visible level and use the sky texture elsewhere. Additional liquid types and textures remain open for mixed missions. Player depth still assumes solid terrain beneath a pool. Camera behaviour and reflection transitions need visual verification.

The portable regression sweeps two different elevations in both directions. The installer test checks all ten Sanctuary surfaces, item coverage and immersion. The offscreen Metal rain test initially caught an upper-edge inclusion error. Restored half-open rain bounds and verified both edges and the secondary elevation. Terrain and rain probes passed on the Mac GPU.

Formatting, strict Clippy, native syntax, 217 portable tests, 121 installer tests, release build and diff checks passed.

### CTF practice inventory

StationInventory::AIMissionInit now fills the supplied station set. Live pads expose power and trigger centres from the same grid and trigger transforms as the player. AITouchObject runs AIBuyInventory and AIProcessBuyInventory. The equipment table comes from aiinventory.cs, including its index operations. Server fields hold quantities and the practice body applies changed armour and the Energy Pack mount callback. Fixed-pad waiting uses an approximate range step. Weapon cycling is still a purchase notification for practice clients. Their existing return fire, additional pack effects, remote inventories and station presentation need further work.

A BeggarsRun runner walks from the station room to a trigger, buys the pack, gains the scripted recharge boost once and selects the enemy flag. A local visitor causes it to wait, then return. BeggarsRun has no generators. Both a simulated loss of every pad and a real Katabatic grid outage are checked. The first integration run found a blank path argument on Raindance. Stock initFromObjective explicitly clears location for FlagGrab, so an absent destination now yields the unavailable path result. The original base_game regression passed after the fix.

A separate run from the upper BeggarsRun platform stalled above the pad. Inspection of the supplied graph shows interior pairs among links previously considered only for indoor to terrain connections. Their last word is still under investigation.

Formatting, strict Clippy, native syntax, 217 portable tests, 122 installer tests, release build and diff checks passed.

### CTF multi-level routes and equipped capture

BeggarsRun has 1,952 interior pairs among the six-byte region links. The final word remains opaque. Treat the pairs as bidirectional candidates after portal-only routing fails. Visit both centres and penalise these longer jumps relative to authored portals. Prefer nearly level exits, allow probed elevated entrances near the destination deck, and avoid costly climbs on the terrain grid. These are offline routing heuristics. Route estimates in script calls still omit the collision probe.

The old one-second jet plan fell short on the enemy approach from 85.34 to 104.68 metres. The movement planner can now budget up to two seconds with energy checks throughout. The observed successful ascent used 1.24 seconds of planned thrust. The local installer ctf_buy test now starts on the upper platform, includes the station purchase, and follows eight-millisecond steps all the way to the scripted capture and team score without moving the runner by hand.

Formatting, strict Clippy, native syntax, 217 portable tests, 122 installer tests, release build and diff checks passed. Next is rendering purchased practice packs.

### Practice pack presentation

Use the inventory purchase registry to find the bought pack. Each visible practice body now carries its own pack model index in the Metal frame, using the same vertex ranges and animated rig as the local player. Energy Pack recharge still runs through the mount script. Other pack behaviours remain separate work.

Formatting, strict Clippy, Objective-C syntax, 217 portable tests, 122 installer tests, release build and diff checks passed. BeggarsRun checks the frame before and after purchase. The Dangerous Crossing desktop smoke test reached scene startup before interruption. Visual alignment during play remains unverified. Next is ShapeBase weapon slot creation and cycling from inventory.cs.

### CTF inventory slots and script-selected guns

The AI selection programs now link ShapeBase::clearInventory, getInventory, setInventory, maxInventory, hasInventory, hasAmmo and cycleWeapon from inventory.cs. Item and image names resolve through supplied datablocks. Expressions such as a mounted image's item followed by getName now use the same receiver resolution as other method calls. This removed the native inventory clearing helper. Item notifications and use still need callback routing.

Installer checks cover two purchases, Ammo Pack lookup by object, limit clamping, skipping a dry disc, cycling back after ammunition arrives and retaining the targeting laser at the end. The actual BeggarsRun purchase selects a chaingun on a light runner. The practice renderer, launcher animation, concussion, ammunition and return fire use that selection. A separate firing test checks a fresh gun cursor and three rounds falling to two, and compares the animated muzzle to the shot origin within 0.0001 metres. Practice projectile audio and return fire remain limited to disc, chaingun and grenade launcher. No claim of full bot combat or network parity.

Formatting, strict Clippy, native syntax, 217 portable tests, 122 installer tests, release build and diff checks passed. Visual weapon and pack placement still need desktop inspection.

### CTF inventory callback dispatch

Linked ShapeBase::use, Weapon::onUse, DefaultGame::WeaponOnUse and WeaponOnInventory, the four inventory class callbacks and their shared ItemData removal handler. The host exposes weapon and backpack image slots from the script globals, ammo state and the actors' item and image datablocks. AI clients have no local HUD, so their HUD notifications are acknowledged. Individual item overrides such as dropping ammo from an Ammo Pack remain outside this class-level implementation. Objective reassignment still queues work for the restricted offline objective list when the Game object invokes AIChooseGameObjective.

The installer test changes only the weapon permission callback in a separate program. Denial leaves the chaingun attached while the unmodified callback mounts the requested disc. The test also checks clearing a mounted Ammo Pack and zeroing and restoring ammunition on the mounted disc. The BeggarsRun equipped capture still passes.

Formatting, strict Clippy, Objective-C syntax, 217 portable tests, 122 installer tests, release compilation and diff checks passed.

### Additional projectile weapons on CTF actors

Stock HeavyAmmoSet, HeavyShieldSet, HeavyEnergySet, MediumRepairSet, MediumShieldSet, LightShieldSet and LightCloakSet list Plasma first. A runner could hold the purchased gun without shooting it. The existing return fire system now drives all six ordinary projectile weapons from the selected graph and onFire callback. The blaster uses the runner's actual energy, including the jet drain and pack recharge. Mortar aim uses the ballistic solution with the supplied projectile speed and gravity. Beam tools and guided shots need independent actor state.

The local installer regression checks shot type, owner and ammunition or energy consumption, an upward mortar trajectory, fire event voice, distance gain and both stereo pan directions. Native playback and visual alignment still need observation.

Formatting, strict Clippy, Objective-C syntax, 217 portable tests, 123 installer tests, release compilation and diff checks passed.

### CTF flag defence practice

M after CTF now selects Defend flag. The queue filter exposes the mission's AIODefendLocation markers targeting flags. Their weight, assignment and release and AIDefendLocation initialisation, assumption and monitor run through the supplied scripts. Monitoring uses the same approximate 500 ms interval as runners. The host supplies flag visibility, a non-destructible damage state and last sight times from centre-to-centre collision probes for AIFindClosestEnemyToLoc. The visibility binding currently accounts for the local player's concealment. It does not simulate the full team sensor network. StepIdle holds position. Combat is still controlled by J.

BeggarsRun exposed a bad reverse route beneath a ceiling. The planner now probes high ascents on a fallback interior route and tries the outside entrances on failure. A live defender buys an Energy Pack, returns within the script's ten-metre radius of the authored guard position and enters idle patrol. Separate checks cover assignment for both teams on eleven maps, powered station decisions on the other six authored maps, and losing sight behind cover. Generator and station defence remain separate work.

The base_game integration initially expected M to wrap directly from CTF to Still. Updated it to step through Defend flag and back to Still. Formatting, strict Clippy, native syntax, 217 portable tests, 109 installer library tests, all 15 installer integration tests, release build and diff checks passed.

### Generator defence

Register the original generator names before loading objective markers. The Defend base practice queue now includes generator and flag locations on the same terms. The original weight and assignment callbacks decide between them. Link generator receivers by mission position to their existing damage-bank bits and use the same enabled, disabled and destroyed states as the power system.

The Katabatic test places two defenders near their generators, identifies the generator assigned by script and destroys it through the real damage bank. The monitor drops the destroyed assignment and both defenders still have jobs. A full repair should expose Enabled again. The next script to connect is AIChooseEngageWeapon in aiinventory.cs.

The repair check returned Enabled. Formatting, strict Clippy, native syntax, 217 portable tests, 124 installer tests, release compilation and diff checks passed.

### Engagement weapon choice

AIChooseEngageWeapon in aiinventory.cs now runs for equipped practice enemies when J is active. Supply distance, energy, damage, position and velocity, and let the supplied callback request use and setWeaponInfo. The simulated gunner writes consumed rounds back through ShapeBase::setInventory before selection. A switch refreshes its gun cursor without remounting the pack. The interpreter now accepts getWord and getWords on native vectors.

At 20 metres, the script picks a disc against a still player and a chaingun against a fast player. The installer regression fires one round, switches twice and checks the reduced count and unchanged recharge. This is still single-opponent practice. Reassessment is an approximate half-second interval, energy use assumes no jet thrust and the environment distinguishes water from dry ground. Weapon metadata is recorded but steering still follows the flag objective. Per-client beams, lock-on weapons, grenades and repair remain outstanding.

Formatting, strict Clippy, native syntax, 218 portable tests, 124 installer tests, release compilation and diff checks passed.

### CTF practice spawn inventory

Run DefaultGame::playerSpawned and equip once per living practice actor on entry to CTF and on respawn. The supplied inventory HUD table supports the callbacks. The light suit receives a blaster, 100 chaingun rounds and 15 discs after the scripted inventory cap on the requested 20. The regression spends ammo, ticks, kills, resets and re-enters CTF.

The first full installer run caught a Raindance range regression. The CTF blaster persisted in stationary practice, breaking the expected disc report. Leaving objective mode now restores the originally placed suit, clears purchases and resets the gun cursor. The local player's chosen kit is unchanged. AI HUD notifications have no display.

Formatting, strict Clippy, Objective-C syntax, 218 portable tests, 124 separate installer tests, release build and diff checks passed.

### CTF objective task weights and engagement

Link AITouchObject::weight and AIDefendLocation::weight before their monitors. Supply the mission client list, line of sight and time since last sighting, script timeout globals, client spawn times, numeric client receivers and a native engagement step. Retain task weights for later comparison with independent AI tasks. Assigned practice clients hold fire when their objective selects no target or another bot.

An Archipelago encounter exercises acquisition at 12 m, retention at 55 m and release at 85 m. The BeggarsRun guard test starts after a real inventory trip and verifies engagement, loss of sight behind cover and eventual idle patrol. The synthetic queue test now supplies sensor targets just like the live roster. Practice assumes midpoint skill, half-second sampling and an empty AI vehicle set. A guard stops to engage. Pursuit, dodging and independent task arbitration remain open.

Formatting, strict Clippy, native syntax, 218 portable tests, 124 separate installer tests, release compilation and diff checks passed.

### CTF practice combat between clients

A scripted engagement can select another client. Feed its body state, velocity and distance to AIChooseEngageWeapon and aim from the shooter's muzzle. Require a clear shot to that actor, including a collision check against the local player. Same-team shots stay disabled. Muzzle reports still use the listener's position. AI vehicles, beams and seeker locks are outside this path. Practice combat still pauses when the local player dies.

The Archipelago fixture places opposing runners 20 m apart on an isolated floor. The local player blocks fire for 180 fixed steps. With the player clear both bots deal damage while local health stays unchanged. The earlier single-gunner weapon test now explicitly selects the local client before asking which weapon to use. Its initial failure exposed that it relied on implicit local targeting.

CTFGame::onAIRespawn now registers the supplied default tasks, reuses all five handles across death and mode re-entry and frees them when the roster is removed. Registration alone does not run their monitors.

Formatting, strict Clippy, native syntax, 218 portable tests, 124 separate installer tests, release compilation and diff checks passed.

### CTF combat task selection

Read aidefaulttasks.cs from the installer. Execute AIEngageTask weight, assume, monitor and retire, plus the supplied ammunition and weapon-rating functions. Compare setWeight outputs, keeping the objective on ties. Refresh local inventory and both sides' damage and ammo before evaluating. The script chooses found-enemy priority at 60 m and return-fire priority at 12 m in the Archipelago test. With cover inserted and the player moved out of view, the actor changes to a four-metre approach to the last known position. Disabling J restores the flag route.

The native detect period currently uses the same 500 ms as the practice poll. Weight and monitor frequency hints are accepted but their original tick timing is unverified. Last-damage source tracking and full combat steering remain open.

Formatting, strict Clippy, native syntax, 218 portable tests, 124 separate installer tests, release compilation and diff checks passed.

### CTF practice post-kill behaviour

AITauntCorpseTask uses the same scheduler as AIEngageTask. The engine records victim handles and time from actual kill ownership and invalidates references on respawn and roster teardown. The supplied script controls priority, approach, nearby threat checks, taunt selection and scheduling.

A headless Archipelago test kills a practice enemy 1.8 m away. A nearby hostile client suppresses the taunt. With no threat the task emits spatial voice audio after the script's 250 ms and 750 ms delays, verified at 999 and 1000 ms, then releases the objective after its scripted window. Practice still reports aimAt as unsuccessful, so the audio path runs without a celebration animation. Desktop listening remains unverified.

Formatting, strict Clippy, native syntax, 218 portable tests, 124 separate installer tests, release compilation and diff checks passed.

### AI native timing and vector evidence

The supplied base executable registers getDetectPeriod at 0x478651 with callback 0x477a80. It reads the integer at AI client offset 0x89cc. The initialisation at 0x46c967 writes 0x1770 (6000). The setter at 0x477a50 writes the parsed integer, but no supplied script calls it. AIEngageTask compares this to elapsed simulation milliseconds. The cover regression now retains the target through 5500 ms and tests search at 6000 ms. This replaces the earlier half-second placeholder. The controller poll still runs at 500 ms. The native weight frequency setter at 0x47cee0 stores max(1, input times three), while monitor frequency at 0x47cf80 stores max(1, input). Their scheduler time base still needs verification.

VectorLen registration at 0x55190e points to 0x550bc0. The callback clears three floats and scans with the three-float format at 0x78579c. Accept scalar and short numeric inputs with missing coordinates set to zero. AIDetectMineTask passes the result of a comparison to VectorLen. The regression verifies this case and two-component text. Invalid numeric components still produce interpreter errors.

Formatting, strict Clippy, native syntax, 219 portable tests, 124 separate installer tests, release compilation and diff checks passed.

### CTF mine detection and destruction

Expose live deployed mine bounds with stable thrown-item serials in the SimSet created by ai.cs. Link AIDetectMineTask and AIChooseObjectWeapon. The task decides whether to stop, enter range and request destruction. The existing gun cursor, projectile sweep and mine callbacks handle firing and detonation. The simulation checks that the same mine is still present before aiming.

Two Archipelago cases use a real mine throw and a moving light runner. Near the flag the scripted flag priority of 5140 beats the mine priority of 4500. Farther away the mine task wins, the actor stops, spends disc ammo, clears the mine and survives. The test now follows the scripted stop during fire. Keeping a previous approach command in the fixture caused an accidental contact detonation. The original comparison inside VectorLen tests the leading coordinate and is left intact. Only local mine deployments are currently available.

Formatting, strict Clippy, native syntax, 219 portable tests, 124 separate installer tests, release compilation and diff checks passed.

### CTF loose item pickups

Populate the original AIItemSet from dropped packs and weapons. Execute AIPickupItemTask, AICouldUseItem and AICanPickupWeapon. Provide the terrain and interior visibility check and stable handles across item collection. Contact uses the shared pickup test, the existing scripted pack or weapon collision and ShapeBase inventory changes. J activates these default tasks.

The installer regression uses a medium bot approaching an energy pack, an ammo pack and a plasma gun separately. A wall gives zero priority. An unobstructed approach consumes the drop and restores the objective, including a transfer from three to eight discs. The blocked and open cases start independently because the stock weight callback returns early while an existing pickup remains useful. Corpse inventory, static health items, pickup sound presentation for bots and full AI hand-item favourites remain open.

Formatting, strict Clippy, native syntax, 219 portable tests, 124 separate installer tests, release compilation and diff checks passed.

### CTF mission turrets

Register the original Turret objects in their team groups. Load their datablocks, run inherited onAdd and SentryTurret::onAdd, and resolve each large base's initialBarrel through the mission. Compose the DTS Mount0 and inverse Mountpoint transforms. The sentry mesh incorporates the barrels and its image supplies a muzzle only. Render the first listed IFL frame for the plasma material. check-ctf now prints turret counts per team.

Independent mission counts cover 50 turrets on eleven maps. Tests compare AA, ELF, missile, plasma and sentry barrel counts, script target creation and team assignment. The live scene check exercises every mesh and texture load. This is a static pose. Turret activation, power, targeting, combat, articulated poses, animated materials, collision and desktop visual checks remain.

Formatting, strict Clippy, native syntax, 219 portable tests, 124 separate installer tests, release compilation and diff checks passed.

### CTF turret power and targeting

Track turret mission group membership alongside stations. Include turret-only branches in the shared power walk and evaluate GameBase::isPowered after each committed grid change. Load the original sensor data and attack radius. TurretData::selectTarget runs against the current local player and practice clients. Local velocity now updates on each tick, including between flag throws.

Archipelago exercises friendly filtering, acquisition, wall occlusion, full outage and restoration. A Katabatic sentry distinguishes a stationary target from a moving target. Tests isolate line of sight on an empty scene with a deliberate wall. Limitations include a provisional 128 ms polling cadence, static muzzle positions and native validity checks limited to the turret's own sensor and line of sight. Team sensor sharing, vehicle targets and barrel-specific native restrictions need further evidence.

Formatting, strict Clippy, native syntax, 219 portable tests, 124 separate installer tests, release compilation and diff checks passed.

## CTF turret deployment

Use each mounted image’s thinkTimeMS, activationMS and deactivateDelayMS. Play the supplied Activate and Deploy sequences together, parenting the barrel to Mount0. On power loss skip the idle delay. Timing between polls and the immediate power response are engine assumptions pending comparison.

Binding every rigid node independently exceeded 120 transforms. Unchanged local channels now share the parent delta. The all-map test isolates flag stand tracks so nearby moving turrets cannot count as stands. Archipelago checks intermediate extension, full extension, delayed retraction and power loss.

Formatting, strict Clippy, Objective-C syntax, 219 portable tests, 124 separate installer tests, release compilation and diff checks passed.

## CTF turret tracking

Sample the original Turn and Elevate channels over Activate and attach Deploy at the animated Mount0. Sentry has constant activation keys in both aim clips. Only the varying aim channels should override the activation pose. Its inverted root and reversed Turn keys cancel. The supplied five-key turns and three-key elevations use quarter turns. Use angular interpolation to keep the rate uniform. Simulation retains joint deltas for rendering and obtains the muzzle through the same hierarchy without a mesh or GPU.

Target the current centre from the deployed elevation pivot. Read thetaMin and thetaMax from TurretData and degPerSecTheta and degPerSecPhi from the mounted image. Tests check local-to-world travel at both stops and arbitrary angles, short-path turns through zero, speed caps, muzzle displacement and alignment across the eleven missions. Sentry uses its base Mount0 for the node-only image. The measured sentry forward vector deviates from ideal by about 0.0045 in length. Lead, active fire, damage attribution and visual desktop comparison remain open.

Formatting, strict Clippy, native syntax, 219 portable tests, 124 separate installer tests, release compilation and diff checks passed.

## CTF sentry fire

Link TurretImageData to ShapeBaseImageData in the interpreter. Visit the original sentry file with server globals so damage types resolve in gameplay and in the script override harness. SentryTurretBarrel now advances its original graph while powered targets are tracked. The native trigger requires the animated muzzle line to reach the selected target. The supplied onFire creates the projectile and spends energy. Use the same energy interval as existing equipment. The new damage slot is part of shield, armour and static damage tables. Uncontrolled turret sources use a team handle outside the practice roster to avoid awarding a kill to the player.

Use dry and wet velocities with swept collision and the original flight, shot and impact sounds. Render flarebase and flaremod with the authored size, colour and count. Sprite arrangement and spin are approximations. The live test holds an isolated target at a fixed position with synthetic motion input. A low target is detected but outside the firing arc. Raising it produces two damaging impacts, audible flight and a shot interval within one 8 ms step of the 530 ms graph cycle. Offscreen Metal terrain and rain checks passed. They compile the shared shader but do not compare sentry pixels with stock.

The original DefaultGame::onClientDamaged sets lastDamageTurret only for deployed turret types. Fixed mission sentries and large bases must not force the AI return-fire task. Remaining gaps include hit reporting to the game mode, lead, impact particles, firing for other barrel types and destructible turret bodies.

Formatting, strict Clippy, native syntax, 219 portable tests, 124 separate installer tests, release compilation and diff checks passed. The Dangerous Crossing release viewer started on the desktop without diagnostics. This was a startup check only.

## CTF turret damage reports

Keep the source turret ID with each bolt. Queue a report only when a player or peer actually loses health and deliver the damage type and source to DefaultGame::onClientDamaged with no controlling client. Link the CTF onAIDamaged override and the four AIEngageTurretTask methods. Include its weight alongside the other registered tasks.

The Katabatic test checks two real hit reports. For an AI victim the supplied callback skips fixed sentries. In a cloned fixture changing only the reported type to TurretDeployedFloorIndoor sets lastDamageTurret and the timestamp. Weight changes from the supplied return-fire value to the destruction value at five seconds. No live deployable exists yet. The monitor still needs hide-location queries, targeting and destructible turret bodies before it can run against one.

Formatting, strict Clippy, native syntax, 219 portable tests, 124 separate installer tests, release compilation and diff checks passed.

## CTF anti-aircraft turrets

Scripted image graphs can expose multiple firing states. Single-fire consumers still reject multiple firing states. Dispatch every declared firing callback at entry. Both AA states execute the inherited ShapeBaseImageData::onFire. AAActivateReady and AAReady are named by the image but lack corresponding functions in the supplied script corpus or matching strings in the original executable. Leave these optional calls empty. The loader rejects a defined but unbound method.

Use TurretData energy and recharge for both barrels. Sample local jet heat using the existing armour rates, reset on spawn and use existing heat for practice clients. The AA lock condition uses minSeekHeat, maxSeekAngle, seekRadius and seekTime with visibility. This is a provisional native interpretation. Untested cases include vehicle and flare targets. The AA tracer uses its own dimensions and shares verified texture names with the Shrike.

The portable test covers two scripted firing slots after trigger release. Archipelago holds a cold target through deployment, then raises heat through the threshold. After one second of acquisition the first shot fires. Cooling immediately still produces the second round after 350 ms within a simulation step. Both rounds hit. Terrain and rain offscreen Metal checks passed.

Formatting, strict Clippy, native syntax, 220 portable tests, 124 separate installer tests, release compilation and diff checks passed.

## CTF plasma turret projectiles

Resolve quoted and unquoted explosion and audio description references. PlasmaBarrelLarge uses its original image graph and damage type. Its projectile has no direct damage. A negative wet speed with explodeOnWaterImpact sends the bolt to the first water crossing. The existing projectile onExplode and radiusDamage path receives the installed barrel’s blast data and the actual shooter team. Collect damage reports for each affected player and peer.

An isolated Beggars Run base test checks fire and explosion sounds, player damage, impulse and source ID. An additional water fixture verifies a surface hit and compares victims at 3 and 13 m against the script’s 10 m radius. The original damage table specifies a 2x static sensor scale. Render the supplied blue flare with its 30 sprites. The size estimate uses the projectile scale because this bolt lacks the sentry size field. Impact particles and original visual comparison remain open. Offscreen Metal terrain and rain checks passed.

Formatting, strict Clippy, native syntax, 220 portable tests, 125 separate installer tests, release compilation and diff checks passed.

## CTF review and missile turrets

Run `cargo run --release -- ctf [map]` with the optional map omitted for Dangerous Crossing. The native window enters player mode with the original team spawn picker, one friendly runner and two opponents. This offline 2v2 roster is a review preset. Bot placement projects the chosen drop onto clear ground using the range placement checks. The script still controls objective selection, equipment and scoring. Preserve the combat toggle across objective respawns. The stationary range still pauses after a lethal volley. Tab changes view, F2 shows scores, Ctrl-F throws the flag, J toggles combat and M switches runners to defence.

MissileBarrelLarge executes the supplied fire callback with getControllingClient and getTargetObject. The seeker binding accepts the selected local player or practice actor. TurretMissile uses its own flight, heat, fuse, lifetime and damage data with the shared seeker, flare, casing and explosion paths. No shoulder launcher flight loop plays for the turret. The isolated Raindance test keeps a hot player inside minimum range, then moves them to 80 m and shifts them sideways after acquisition. The test requires a local lock and damage notification. Original flight and particle timing still need visual comparison.

Pause at user request for play review. After review, resume with sustained ELF turret fire and turret destruction and repair. Networking is unverified.

Formatting, strict Clippy, native syntax, 220 portable tests, 126 separate installer tests, release compilation and diff checks passed. Reran the 11-map CTF scene test with the respawn combat assertion after the full installer run started. The release process reported the Dangerous Crossing roster and stayed active. Desktop visuals await user review.

## Titan sustained ELF turrets

Resumed CTF after review. ELFBarrelLarge uses the supplied image graph, onFire and deconstruct. The turret and handheld projector share the zapTarget, scheduled checkELFStatus and unzapTarget interpreter bindings. Each mounted projectile has its own callback state, source team and schedule. Local rate deltas are applied separately from pack recharge so a pack change cannot cancel the beam. The damage type comes from ELFTurretBolt. The original static sensor scale for this type is zero.

The Titan installer test isolates one powered turret. Verify a shield flash and both loop voices, then health damage on the next scheduled 32 ms check. Disconnect power, verify silence, reacquire a peer and verify restoration of the peer's recharge rate. The display uses the existing handheld ELF tracer style. Beam motion, mixing and damage timing still need a side-by-side original-engine check. Next is mission turret hulls with damage, disruption and repair.

Passed formatting, strict Clippy, native syntax, 220 portable tests, 127 installer tests, release build and whitespace checks.

## Mission turret base damage and repair

Use original DTS bounds with the mission rotation and scale for weapon and repair rays and radius queries. Share the capacitor with the firing image. DamageObject and onDamage decide shield absorption, damage level, disabled and destroyed states, secondary radius blasts and recovery. Preserve turret damage across player respawns. Report power and enabled state separately. A disabled mount loses its target, retracts and cannot fire or recharge.

Installer checks cover direct shots, disc splash, shield depletion, destruction and two-stage repair. The Titan repair pack test uses real repair image callbacks. Titan ELF and Raindance missile tests now include mission hulls. The Titan test also covers powered but disabled target suppression and recharge after recovery. The current bounds cover the base shape only and do not block player movement. Still needed are CTF destruction scoring, original debris and visual feedback, and comparisons against original collision geometry.

Passed formatting, strict Clippy, native syntax, 220 portable tests, 129 installer tests, release compilation and diff checks.

## CTF destruction credit

Retain lastDamagedBy when the supplied damage callback assigns a client, including hits from peers with real team membership. Turret destruction now runs the datablock method and its CTF parent callback. Generators use their mission team associations, with a transition check against the existing generator bank. Forward the engine callback arguments to the active package because the CTF ShapeBaseData override takes fewer arguments. The package checks the source team, chooses the award and recalculates the score.

A Titan test uses disc splash while enabled, then a teammate's finishing shot after disablement. The original client still gets the destruction. A separate turret destroyed outright by the peer credits that peer. A generator destruction increments genDestroys exactly once over two simulation updates. Remaining work includes propagating the CTF repair package and enemy repair exclusion, dropped-client attribution and vehicle sharing.

The full installer run exposed a free-placement regression on Archipelago when both generator banks were assigned to mission teams. Restrict team assignment to CTF objectives and preserve the manual range. Archipelago passes again. The supplied static damage callback caps friendly damage below disablement, so the Titan regression checks 0.8 damage and Enabled, alongside destruction of the opposing bank.

Final rerun passed formatting, strict Clippy, native syntax, 220 portable and 130 installer tests, release compilation and diff checks.

## CTF repair credit

Use the active package's RepairGunImage callbacks in CTF. Carry the script's repairedBy, soiledByEnemyRepair, lastDamagedByTeam and disabled transitions into the mission object. Route Game.objectRepaired back to the CTF instance with DefaultGame inherited methods for team ranks. The Titan test disables a friendly turret with an enemy shot, completes a repair with repeated energy refills, and checks one turretRepairs award. It then partially repairs an opposing turret and verifies no destruction bonus when that turret is destroyed. Generator callbacks use the mission bit mapping. A dedicated generator award check and original team message delivery to remote clients remain outstanding.

Formatting, strict Clippy, native syntax, 220 portable and 130 installer tests, release build and diff checks passed.

## CTF turret wrecks and explosion presentation

Decode the two-frame Visibility tracks on both bases and the mounted barrel models. Reuse a joint from each intact assembly as a visibility flag for its rest-pose wreck. No added transforms are needed. On all 11 CTF maps the installer test exercises intact to destroyed to enabled. tests/turret.m runs the production building vertex shader with additive red and green triangles. The Mac GPU returned red, green, red, with neither overlap nor missing geometry. Offscreen terrain and rain regressions passed too.

Read TurretExplosion and ShapeExplosion. Use the existing plasma and disc billboard textures with DTS timing and the stock sound. Large turrets also use TurretShockwave width, rows, segments, velocity, acceleration, lifetime, curve, texture wrap and colors. Render the upper and lower surfaces around the source height. The four-map damage test checks the appropriate flash and wave and the spatial audio clip. Shape alignment, wave appearance, damage decals, debris and live original comparisons remain open.

Formatting, strict Clippy, native syntax, 220 portable tests and 130 separate installer tests, release build, diff checks and a Dangerous Crossing startup smoke test passed. Startup is not a pixel comparison.

## CTF turret movement collision

The large turret base has two negative-size DTS details in slots 5 and 6. Its 24 triangles form a tapered base and a raised offset hull. The sentry has 12 triangles in slot 4. Decode these through the existing rigid mesh reader, transform by mission scale, rotation and position and index once per simulation. Floor queries and player and bot resolution use the resulting triangles. Ray casts skip them to preserve the combat turret ID, hit and repair callbacks and muzzle clearance. The fixed hull persists through destruction. Original wreck and barrel collision behaviour remains unverified.

The local rotated-base test checks triangle counts, floor heights, landing, side contacts and ray exclusion. The first landing probe hit a slope as the upper hull is off-centre. Moving the test to the measured horizontal top produced an upward normal and stopped downward velocity for both models. All 11 CTF scenes loaded.

The Archipelago repair regression uses mission team ownership, generator damage and the actual repair gun against the generator geometry. Holding until the original repairpack.cs callback recognises a fully repaired target awards one genRepairs entry. Repairing subsequent chip damage leaves that count at one. Releasing immediately on the simulation tick that reaches zero damage precedes the script completion check and earned no credit, so the regression holds until the image clears the rate. No native award rule was added.

Formatting, strict Clippy, native syntax, 220 portable tests, 131 installer tests plus the separate generator regression, release build and diff checks passed.

## CTF moving-target aim

The supplied executable names Projectile::calculateAim as a virtual function. The linear turret scripts supply dryVelocity, wetVelocity and lifetimeMS. They select targets and execute fire callbacks. The exact original native aiming algorithm is unverified. For straight shots solve constant-velocity interception using the starting medium. Keep missile guidance and ELF acquisition independent. Test alignment against the moving armour in relative coordinates, then trace the world to first contact, excluding only that body. Acceleration, sudden direction changes and crossing a waterline during flight are not predicted.

Before the change the Beggars Run gun fired but missed the player crossing at 12 m/s. Both stationary and crossing runs now produce one hit report, damage, impulse and fire and impact sounds. A third run keeps the sensor target but inserts cover before the trigger check. No shot or damage occurs. Portable tests cover lifetime, equal speed, infeasible lateral speed and invalid wet speed.

Formatting, strict Clippy, native syntax, 221 portable tests, 132 installer tests, release build and diff checks passed. Repeated ctf_defend with the additional late-cover case.

## CTF fixed pulse sensor power and motion

Loaded the 24 medium and large pulse sensors in the active CTF groups across 11 missions. Keep each sensor in its source power group and out of the station light bitset. Sensor::onGainPowerEnabled assigns its sensorData to its target and calls the inherited callback. The first scene pass hid an unbound target error. The power host now handles setTargetSensorData, audio-independent ambient thread selection and pause. Deployment sampling closes the final-to-first key interval for cyclic ambient tracks. Each dish uses two transforms.

The all-map scene test checks the actual mesh transforms and counts. A first attempt to test generator loss on Archipelago found all four still moving. Its source groups have permanent feeds. Generators instead supply Titan. The test now exercises both maps, checking stopped and resumed motion on Titan and uninterrupted movement on Archipelago. The grid test assertion also checks that detection profile registration tracks the ambient thread. Visibility propagation, damage, audio, collision and live visual comparison remain open.

Formatting, strict Clippy, native syntax, 221 portable tests, 132 installer tests, release build and diff checks passed.

## Fixed pulse sensor audio

The power host handles playAudio and stopAudio per sensor slot. Resolve humSound through the original AudioProfile and AudioDescription and append independent looping voices after the mission AudioEmitters. Use the current listener for gain and pan and silence and stop inaudible loops. The all-map test checks clip path, registration, left and right pan, cutoff and the contrasting outage cases.

Formatting, strict Clippy, native syntax, 221 portable tests, 132 installer tests, release build and diff checks passed. Dangerous Crossing startup reported 53,864 triangles and 58 textures and was interrupted after the smoke test. Live listening and original comparison remain open.

## CTF fixed sensor detection and collision

The sensor models end with negative-size collision details. The medium has one and the large has three. Reuse the existing movement grid and verify support above each mission placement. Use SensorMedPulseObj and SensorLgPulseObj as registered by setTargetSensorData. In objective practice, compare each live opponent once against the local network and check the local player against opposing sensors. The existing temporary status display now includes mission contacts without requiring a deployed pack.

Tests exercise just inside and outside the 175 and 300 metre limits, power loss, wrong team, cloak, active jammer and intervening cover. A Titan CTF respawn test verifies the player warning near a real opposing sensor, then jamming and power loss. The LOS origin currently uses the transformed DTS bounds centre. This position and continuous polling have not been compared with the original engine. Peer cloak and jammer inventory and the original GUI indicator remain open.

Formatting, strict Clippy, native syntax, 221 portable tests, 132 installer tests, release build and diff checks passed.

## Fixed sensor combat

Turrets and mission sensors now use a common fixed body. Keep their original type masks for direct hits, radius damage and repair. Sensor damage and shield settings come from the supplied static shape blocks. Visibility selects each sensor wreck and the original ShapeExplosion supplies its blast presentation. The grid dispatches the StaticShapeData disable and enable callbacks alongside generator changes. Slot playback, sensor registration, energy reset and recharge follow the script calls. The power snapshot matches sensors by mission position.

The inherited ShapeBaseData destruction callback accepts fewer arguments than the turret override. The first test caught an arity failure. Use the existing TorqueScript forwarding call to match the declared arguments. Titan and Raindance now check loss and restoration of only the affected sensor, registration, sound, recharge cap and one sensorDestroys credit. The Titan repair beam test also earns one sensorRepairs entry. The four-map combat test now includes both sizes and checks shields, destruction and repair. The all-map scene switches all visible wrecks. Damage decals, debris and geometry changes to movement hulls remain open.

Formatting, strict Clippy, native syntax, 221 portable tests, 134 installer tests, release build and diff checks passed.

## CTF inventory station audio

Read StationInventory.humSound and its AudioDescription. Expose one source per active CTF inventory station in the same ordered array as the pulse sensors. Use the current grid audio slot rather than inferring playback from generator counts. The all-map check verifies pan, gain, cutoff and the individual station light bits. Archipelago has four permanent feeds in the middle of the station list. Losing all generators leaves 0x0f0 live and restoration returns 0xfff. Live listening remains open.

Formatting, strict Clippy, native syntax, 221 portable tests, 134 installer tests, release build and diff checks passed.

## CTF inventory station damage and repair

Combat rays use the station triangles so players can still walk through the opening. The station index links damage, blast queries, the script grid, repair beam and renderer. Track disabled and powered separately. Forward the stock state callbacks to release an occupant and stop hum and lights. CTF repair and destruction callbacks award credit. Wrecks use the supplied DTS visibility sequence. The collision surfaces remain those of the intact pad. Reserved a separate range of repair object IDs for mission fixtures.

The Archipelago installer test covers 12 linked stations, interruption during service, single-pad outage, beam repair, restored power effects, enemy destruction and score. Offscreen Metal drew only the requested mesh for intact, wreck and restored states for stations and turrets. Terrain and rain checks passed. Formatting, strict Clippy, native syntax, 221 portable and 135 installer tests, release build and diff checks passed. Live visual review of station destruction remains open. Next investigate authored AIORepairObject objectives and AIRepairObject execution.

## CTF bot repair objectives

The defensive practice queue includes mission AIORepairObject entries with linked generators, turrets, pulse sensors and inventory stations. Name registration now includes pulse sensors. Supply live damage fractions to the stock weighting and task scripts. Dispatch AIRepairObject assumption, monitoring and retirement. Shared repair images use each bot’s own energy, team, contact ray, rate and credit. The combat ray excludes its owner. The beam origin is an approximate eye position. Navigation and task polling remain offline approximations.

Katabatic ctf_repair_walk starts one light defender near Team2StationInventory4, disables and destroys Team2GeneratorLarge1, and isolates the authored repair entry from the defensive queue. With the complete queue this lone defender preferred flag defence. The test runs real movement and inventory purchase, checks an intervening wall stops repair, then verifies full restoration, one bot credit, no local credit and retirement. No priority values changed. Other routes, mixed squads and the visible gun and beam remain to check.

Formatting, strict Clippy, native syntax, 221 portable and 136 installer tests, release build and diff checks passed.

## CTF bot repair presentation

Track the repair point with the existing two-pass upper body pose and draw the supplied repair gun. Use the animated weapon tip and actual ray contact as endpoints. The Katabatic walk checks a live pose, beam, occlusion and removal. Offscreen Metal verified both world-space flares and the shaft using solid test layers with the production shaders. Restricted to endpoints in front of the camera. Third-person alignment during live play remains unreviewed.

Formatting, strict Clippy, native syntax, 221 portable tests, 136 installer tests, release build and diff checks passed. The Dangerous Crossing release viewer started and was interrupted after eight seconds.

## CTF repair audio

Both repair image graphs now bind the supplied stateSound profiles. Each active bot uses its own image cursors to trigger the one-shot pack activation and sustain the repair loop. Mix at the actor center using the scripted AudioDescription. Inactive, removed and dead peers silence the loop. The Katabatic test checks clip identity, single activation, panning, audible gain, cutoff, and silence after completion. Actual listening and native rolloff parity remain unverified.

Formatting, strict Clippy, native syntax, 221 portable tests, 136 installer tests, release build and diff checks passed.

## CTF base objectives on maps without authored groups

Run the supplied editor builder in memory on flags, generators, sensors, turrets and inventory stations only when neither team has authored objectives. Preserve original mission files. The resulting team queues have 30 entries each on Archipelago, 22 on Dangerous Crossing, 21 on Raindance and 25 on Titan. Every team asset has a repair entry. Attack and mortar jobs are built but their tasks remain unsupported. Builder getWorldBoxCenter uses mission origins before geometry loading. Live repair uses the loaded target points.

Generated objectives originally treated an empty issuer as matching an uncontrolled client and received the human command priority. This diverted both defenders to the same generator. All 351 AIObjective records from the seven supplied maps with authored queues use -1 for issuedByClientId. Use that as the native default before constructor overrides. Installer tests verify issuer fields, asset membership, initial flag assignments, defence and captures on all eleven maps.

Formatting, strict Clippy, native syntax, 221 portable tests, 136 installer tests, release build and diff checks passed.

## CTF match role selection

Direct CTF now offers supported flag, defence and repair objectives to AIChooseObjective. M cycles through still, walk, run, flag runs, defence, combined CTF and back to still. The roster and weights are unchanged. With two light bots per team the stock scripts chose a defender and a runner per team across all eleven maps. Beggars Run specifically requires light armour on the first team’s flag defence. Direct launch and respawn checks now allow multiple task polls.

A separate 5000-step Dangerous Crossing probe with a stationary player showed that all three bots chose inventory stations but approached exterior walls and failed to reach them. This map has no supplied navigation graph. Next test local route planning from collision geometry on maps lacking NAV files. Retain the seven supplied graphs. The temporary probe can be recreated with target/probematch.py against this checkpoint.

Formatting, strict Clippy, native syntax, 221 portable tests, 136 installer tests, release build and diff checks passed.

## Human CTF selection and solo practice

Human play takes priority over bot behaviour. Incomplete navigation work is saved separately in the local stash named “Paused CTF bot navigation after b773822 for human player priorities”. Leave that and the earlier TR2 stash alone.

`ctf [map] [--team 1|2] [--solo]` selects the local side before the scripted mission drop. Solo omits all practice actors and retains base ownership and CTF callbacks. The previous 2v2 launch remains the default. The CLI is a temporary aid. Neither option connects another person.

The selected side flows through the player, station access, designator, camera, mine, weapon and ELF script bindings. The installer test ctf_human checks both sides on Dangerous Crossing, Katabatic and Archipelago. It places the player at each flag for scripted pickup and capture, requests scoreboard pixels and checks score and team after respawn. It exercises Archipelago station triggers directly for own-side admission and opposing-side refusal. This does not verify walking a route, visual placement or remote replication. Other inventory, deployable and vehicle bindings still need a team audit.

Verification passed with cargo fmt --check, strict all-target Clippy, native/view.m syntax with warnings as errors, 222 portable tests, 137 separate local installer tests, cargo build --release and git diff --check. No desktop playthrough in this pass. Next investigate human input transport and prediction.

## Human input and movement sections

See [movement evidence](move-evidence.md) M1–M6 for the base executable, 32 ms cadence, precision, prediction limits, trigger edges, move ordering and resend window. The REA provider could identify the file but was unavailable for deep analysis. The local executable and LLVM listing supplied the static evidence. No change to local movement timing. Separate Rust move queues and receivers accept unaligned bit offsets, repeated sends, partial overlap and sequence wrap. Receivers reject out-of-range translations and oversized batches as a defensive choice.

The headless control binding executes supplied controlDefaults callbacks per player with script globals for field of view and keyboard turn speed. The installer test feeds two independent input streams through the codec, including a sub-tick fire tap, held jump and jet, camera movement, and a separate throw command. These are in-memory tests. The desktop, full packet framing, command transport, authoritative state, remote player presentation and actual TribesNext connection remain open.

Formatting, strict Clippy, native syntax, 226 portable and 138 separate installer tests, release build and diff checks passed. Next address the practice order overriding scripted equipment on a CTF life.

## Direct CTF human spawn equipment

Direct matches now execute ShapeBase::clearInventory and DefaultGame::playerSpawned for the local human through the mission VM. The supplied equip, setInventory, capacity and use callbacks decide the kit, order, ammunition and mount. The script asks for 20 discs and light armour admits 15. The resulting weapon slots, hand stock and HUD come from the completed inventory. The initial weapon is the Blaster. Practice placement retains the existing test kit. A death in direct CTF no longer rewinds other actors or clears dropped pickups. Some shared combat effects and projectiles still reset with the player.

The two-side installer regression changes to a heavy order, drops the pack and checks the drop, original light armour, restored kit, queued favourite and score through respawn. All 226 portable and 138 local tests passed separately with formatting, strict Clippy, native syntax, release build and diff checks. Next connect the original weapon selection controls. Live server and desktop checks remain open.

## Direct CTF slot selection

The original moveMap binds 1–6 to carried slots, mouse Z to cycleWeaponAxis and R to useBackpack. Direct matches follow those bindings. Ctrl-R still throws a pack. The testing menu retains 5 for editing an order and view mode retains its previous shortcuts. Precise scroll gestures accumulate to a provisional 24 points, ignoring inertial events. Physical device feel is unverified.

The client callbacks emit commands to the linked serverCmdSelectWeaponSlot and serverCmdCycleWeapon handlers. The original inventory and item methods choose the image from current slots, ammo and energy pack state. Native switch timing still applies. Both teams on three maps exercise empty and designation slots, both wheel directions, skipped empty ammo, switching to the disc launcher and firing one round. Formatting, strict Clippy, native syntax, 226 portable and 138 separate installer tests, release build and diff checks passed. Next separate real human actor inputs from practice steering.

## Headless two-human CTF objective test

HumanMatch accepts two independent quantized move streams and steps the same world collision, ground motion, jump, jet and liquid solver used by desktop play. Two teams share one mission VM, one flag state and one scoreboard. The second participant runs the supplied playerSpawned path and reports isAIControlled false. The human-only roster bypasses AI tasks. There is no socket, networked combat or second rendered client in this checkpoint.

shared_human_match sends two input sequences through move queues and receivers for 24 intervals. It checks independent displacement and jet input, swaps starting teams, places the bodies at the two stands for script contact and checks a capture for each player and scoreboard pixels. It verifies the participant name, AI query, missing AI tasks and scripted mount on Dangerous Crossing, Archipelago and Katabatic. No claim of end-to-end flag traversal. Existing local dynamics were moved to a shared body step. Aim, weapons, damage, respawn and station interactions for the second player remain separate work.

Verified formatting, strict Clippy, native syntax, 226 portable tests, 139 separate installer tests, release build and diff checks. Next handle the surrounding move fields and processed-input acknowledgements.

## Base client move fields and processed cursor

Evidence M7–M8 in docs/move-evidence.md records the client camera flag, opaque four-byte field, move list, optional field of view and server acknowledgement cursor. The queue retains unprocessed moves and accepts partial acknowledgements. A truncated suffix cannot advance the receiver. The local buffer bound and acceptance checks are defensive choices. HumanMatch now uses these sections in its two-input installer test.

The temporary local probe target/test-local-moves.rs sent 100 iterations from two clients through ephemeral UDP sockets bound exclusively to 127.0.0.1. It checked sender association, axes, trigger parity and 200 acknowledgements. The sandbox denied the socket bind and the approved standalone test then passed. Only the input sections travelled through the sockets. This did not exercise a real server or a full packet. No credentials, external host or original files were changed.

Formatting, strict Clippy, native syntax, 228 portable tests, 139 separate installer tests, release build and diff checks passed. Next connect both sides to weapon and damage callbacks in the shared simulation.

## Human CTF combat and respawns

Both headless participants use playerSpawned, independent weapon selection and the CTF scoring callbacks. Both advance before incoming hits and impulses are applied. Respawn preserves projectile flight and the other participant. Installer coverage on Dangerous Crossing, Archipelago and Katabatic checks both team assignments, captures, lethal blaster fire, early and delayed respawn inputs, survivor height continuity, score retention and independent slot changes. Firing positions are test fixtures.

Formatting, strict Clippy, native syntax, 228 portable and 139 installer tests, release build and diff checks passed. Only one desktop player is supported. Shared stations, defenses, deployables, vehicle authority, remote presentation, pitch convention and real network synchronization remain open. Next bring script-controlled base and flag markers into the human HUD.

## CTF navigation for human players

Load markers.cs and the supplied small_triangle and com_flag_grey images. The overlay uses Flag and FlagMarker HUD fields, CTF target render and visibility masks, scripted team colours and names, and the active Metal view. Tests cover both teams, stealing, capture and dropping a flag outside the mission area. An offscreen Cocoa probe using the supplied flag image measured 413 green pixels in front of the camera and zero behind. Label typography and spacing remain approximate. No offscreen arrows, player carrier markers or live desktop visual review yet.

Formatting, strict Clippy, native syntax, 228 portable and 139 installer tests, release build and diff checks passed. Next remove fixed team inputs to deployment and station scripts.

## Human CTF field equipment ownership

Favourite validation, deployment and station proximity queries now expose the player's and station's actual team to the supplied scripts. Keep the team assigned by deployables.cs on the returned shape, scope deployed counts by team, and use the saved team for sensor destruction and field station access. The edited-script installer fixture verifies Team 2 station and sensor results. The service test deploys as Team 2, verifies resupply, denies Team 1 and admits Team 2 again. The team switches are a test fixture. HumanMatch still needs shared station and sensor state.

Formatting, strict Clippy, native syntax, 228 portable and 139 installer tests, release build and diff checks passed. Next verify simultaneous steals and throws from both players.

## Human CTF carrier interactions

Both headless players can use serverCmdThrowFlag. The second player's getEyeVector uses their simulated view. The mission scripts still determine velocity, collision timeout, return timing and scoring. HumanMatch exposes per-side objective markers. In installer tests on both sides of three maps a carrier dies, the other player touches and returns the dropped flag, both players steal simultaneously and then throw in opposite directions. The test uses controlled positioning to isolate contact and motion. No second desktop connection yet.

Formatting, strict Clippy, native syntax, 228 portable and 139 installer tests, release build and diff checks passed. Next verify server player effects alongside processed input.

## Base server feedback and damage flashes

See M9–M11 in docs/move-evidence.md. Added the optional level and warning groups after the server move acknowledgement, stopping before targeting. Decoding an incomplete group leaves the send queue intact. Tests cover non-byte-aligned streams, all presence combinations, an explicit byte vector and short buffers. HumanMatch exposes per-player effects. Both victims received scripted damage feedback in the three-map installer test. The missile test covers lock, guidance and diversion. Counter semantics for mounted objects and live server interoperability remain open.

The desktop HUD displays the original red damage overlay with the native cap. Damage flash used to accumulate without being shown. Fade now uses server.cs DFDec on the same provisional time basis as whiteout. An offscreen Cocoa probe found 80,000 red pixels with half-strength damage on a 400 by 200 surface and none after clearing. Desktop appearance still needs comparison.

Formatting, strict Clippy, native syntax, 229 portable and 139 installer tests, release build and diff checks passed. Next wire warning changes to the original client audio scripts.

## CTF incoming missile warnings

The client now loads the two original incoming audio profiles alongside the launcher feedback. Run GameConnection::onLockWarning and onHomeWarning on state changes. The original executable at 5fcd96 suppresses a new lock cue while homing, keeps an existing lock cue until its counter clears, and handles homing separately. Offline inputs use current turret locks and active guidance, or the other human's seeker in HumanMatch. Tests cover the Raindance turret, overlapping handles, launcher's own audio and cleared warnings. Mounted vehicle counters and live network delivery remain unverified.

Formatting, strict Clippy, native syntax, 229 portable and 139 installer tests, release build and diff checks passed. No listening test. Next select the scripted initial favourite on CTF join.

## Direct CTF station favourite

Run setUpFavPrefs and loadFavorite using the supplied stock lists. Each human queues the resulting setClientFav selection for station service and retains it across death. The temporary direct CTF menu now excludes the two local test orders and omits the misleading practice weapon keys. Practice view still has those options. Spawn equipment continues to come from playerSpawned. The edited-script fixture changes the selected index in memory and checks the resulting queued order. No persistent Mac preferences yet.

Formatting, strict Clippy, native syntax, 229 portable and 139 installer tests, release build and diff checks passed. Next handle two simultaneous station visits.

## Shared human CTF station service

Separated per-player trigger, service, timer and remount state from mission station resources. HumanMatch runs each visit against the same pads, fixture states and grid, with a running session reserving its pad. The second human was still using practice mode, which bypassed the team check. Both now enter objective mode. Armour changes refresh the peer collision box and the next life restores the spawn tuning.

Both sides on Dangerous Crossing, Archipelago and Katabatic receive the original wrong-team denial, then visit their own stations simultaneously, receiving different light and heavy orders. Leaving one station preserves the other session. Station access uses shared fixture state, but peer weapon damage to fixtures and running the entire mission defense simulation against both actors remain open.

Formatting, strict Clippy, native syntax, 229 portable and 139 installer tests, release build and diff checks passed. Next reuse player animation for each human perspective.

## CTF human presentation

HumanMatch samples the other participant through peer_frame and emits flag_transforms. The desktop and match harness share the player animation state machine, stride, jet timing and pose blending. Both perspectives sync visible armour, weapon, muzzle, pack and orientation. Installer checks load the original rigs and verify motion, exhaust, heavy resupply and independent flag mount translation. No second desktop, remote interpolation or live renderer comparison yet. Rig installation is optional for resource-only callers.

Formatting, strict Clippy, native syntax, 229 portable and 139 installer tests, release build and diff checks passed. Next decode the base server targeting and correction header.

## Human CTF server feedback

Recovered the targeting, control reference, correction header and visibility fields from the supplied base game (move evidence M12–14). Both headless player streams now test receipt through FOV with reference positions. A partial field or unsupported correction cannot drain pending moves in the combined reader. Visibility is an XOR delta, so packet ordering and deduplication still belong to transport. No class correction payload, live server or prediction model has been verified.

Formatting, strict Clippy, native syntax, 233 portable and 139 installer tests, release build and diff checks passed. Next share damage and power across both human players.

## Shared CTF base damage

Both human weapon simulations now use the same generator bank and mission fixtures. Damage credit follows the original attacker when switching player perspective. Generator and fixture recharge run once per simulation step. Station power and disabled/destruction callbacks reach the shared CTF scripts. Autonomous turret fire remains separate. The installer test injects incoming discs just above a station on Dangerous Crossing, Katabatic and Archipelago, then a generator on Archipelago, from both visitor teams. It checks destruction, team and attacker retention and fixture callback consumption. This tests collision onward, without requiring a human to aim.

Formatting, strict Clippy, native syntax, 233 portable and 139 installer tests, release build and diff checks passed. Next connect hand triggers for both players.

## Human CTF hand inventory

The two human connections deliver client throw-count commands separately from trigger changes 4 and 5. Supplied throwGrenade, placeMine, serverCmdStartThrowCount, serverCmdEndThrowCount, Armor::onTrigger and HandInventory::onUse scripts run in the two-player test. Early throws are rejected by the stock timeout. Each later release consumes only its owner's grenade. The spawn kit has no mines. Active thrown items and deployed cameras survive CTF respawn, while whiteout and pending pack drops stay with the old life. Tests also follow a grenade through respawn, explosion and cleanup. This does not implement network event framing or a second desktop.

Formatting, strict Clippy, native syntax, 233 portable and 139 installer tests, release build and diff checks passed. Next restore Q for repair kits.

## Direct CTF repair and respawn controls

The supplied controlDefaults.cs binds Q to useRepairKit. The item.cs RepairKit::onUse callback determines the inventory decrement, repair amount and message. Stock engine 5f2d67–5f2d7f registers applyRepair, 5f1bcc calls 5ea720, which adds a positive amount to 7f8h capped at damage 7f0h. At 5e8228–5e828b the engine caps again, then subtracts up to the datablock rate from both. Offset 88h registers as repairRate at 5e4d1b–5e4d2b. Rust scales this by the provisional 32 ms energy interval. Exact substep presentation remains unverified. The installer fixture checks the issued kit, full health, empty inventory, one stock interval, total and HUD message. An in-memory edited item script changes the total from 0.2 to 0.07. The two-player test checks capping and independent inventories.

Ctrl-K runs suicide, serverCmdSuicide, Player::scriptKill and ShapeBase::damage in the local CTF match. The resulting hit enters the existing armour pipeline. The match-start guard and damage type use live globals. The script schedules ten seconds on this path, so the test checks rejection of early fire then respawns via Observer::onTrigger. Both views check attribution. Vehicle occupants are untested. Shared collision now also observes destroyed generators.

Formatting, strict Clippy, native syntax, 233 portable and 139 installer tests, release build and diff checks passed after updating the test-only repair rate baseline. Desktop key handling has not been manually exercised. Next connect two human desktop views.

## Two desktop CTF perspectives

See [local CTF](local-ctf.md) for commands and limitations. Host and join load the same mission, choose team 1 and 2 respectively and exchange a private fixed-size loopback TCP envelope. Identical move ordering drives HumanMatch on both sides. Input section encoding comes from the base game evidence. The local envelope, paired input barrier and comparison-only position and health fields are experimental. No remote coordinates are applied. The connection stops on mismatched sequence or player state. No original multiplayer framing or prediction is implied.

The desktop adapter temporarily presents the selected actor's armour, camera, inventory and animation with the shared world. Both views include the other player, active projectiles, hand items and flag mounts. The first launch check stalled when a background window never became key. Starting the paired timer independently of focus fixed it. Two release Metal processes on Dangerous Crossing both logged completed steps 1 and 100 with state comparisons enabled. The processes were then closed. A separate socket-pair test renders both player frames through 140 moves with different inputs, checks aligned positions, health, equipment and captures, then checks mismatch and disconnection. Manual play by two people, visual parity, remote audio and long sessions remain unverified.

Formatting, strict Clippy, native syntax, 235 portable and 140 installer tests, release build and diff checks passed. Next connect paired pack input and shared pickups.

### Human CTF local play checkpoint

Paired desktop inputs include R, Ctrl-R and L. Both players execute pack callbacks against shared pickups with separate tool and deployment state. The targeting laser uses the supplied controlDefaults binding. Fixed defenses can hit either human. The local envelope is now CTF3. Use the same build for both windows.

Three-map tests exercise both perspectives, including the visiting player taking a discarded repair pack and switching tools. Beggars Run covers fixed plasma fire against both player slots. Formatting, strict Clippy, native syntax, 235 portable and 140 installer tests, optimized build and diff checks passed. Both release windows reached step 100 on Dangerous Crossing with no state mismatch before test shutdown. This covers the local core loop. Human playtesting, simultaneous remote players, vehicle and audio parity and TribesNext remain open.

Next work on individual Hunters with bots per user priority. Keep CTF bot navigation paused.

### Individual Hunters headless callbacks

Run `tribes check-hunters`. The scanner retains huntersGame.cs and aiHunters.cs separately from Team Hunters. DefaultGame activates the Hunters package before Nexus initialization. The mission reader checks the exact Hunters type, filters spawn spheres, reads Nexus coordinates and uses the server time limit when the mission omits it. Both player IDs exercise HuntersGame::pickPlayerSpawn via the shared .spn reader on all twelve maps.

The test scene gives a human four flags and runs throwFlags and createDroppedFlag, then the bot collects and throws them. The human scores 10 at the Dust to Dust Nexus. The next visit at 4,999 ms leaves the score alone and 5,000 ms accepts the next return. Editing the score expression in memory changes the result to 37. The unchanged onAIRespawn registers eight tasks once. The Hunters task uses its script weights and monitor to request the opponent, dropped flags and then the Nexus. Positions, clear sight, health and straight-line distances are test inputs. No path following, task arbitration, collision timer, visual effects, live combat or score HUD is implied.

The first MatrixMulVector implementation incorrectly consumed a pilot binding's shorter transform, breaking four vehicle tests. Shared rotation now handles complete seven-component transforms and leaves the pilot and weapon representations to their native bindings.

Formatting, strict Clippy, native syntax, 236 portable tests, 141 local installer tests, release build and diff checks passed on rerun. Next connect the desktop mission and kit.

### Hunters desktop maps and player equipment

Run `target/release/tribes hunters dusttodust`. The new route skips CTF and TR2 on shared missions. Nexus item, cap and base use supplied models and transforms. Checks load sky, tiles, terrain, interiors, objective geometry and simulation on all 12 Hunters maps. Escalade uses the underwater jet loop as an ambient emitter. Decode its IMA data with the existing local decoder. Rasp, Talus and Underhill specify independent XY cloud velocities. Updated the frame layout and offscreen Metal probes accordingly. The omitted texture repeat for Gehenna lava and Myrkwood algae water temporarily uses the 32-unit repeat already used for other liquids, pending original evidence.

The initial preview recorded inventory requests verbatim. That would issue 20 discs. Hunters now runs ShapeBase::setInventory and Player::maxInventory against light armour, yielding 15 discs. Client controls are shared with CTF. Server commands select slots and cycle weapons using the original inventory methods. Checks cover slots, designator and both wheel directions on all maps. The test scene still supplies the AI positions, so desktop objective play and bot navigation are next.

Formatting, strict Clippy, native syntax, 236 portable tests, 142 installer tests, release build and diff checks passed. Rebuilt and passed the terrain, rain and turret Metal probes. The Dust to Dust release window reached Hunters startup before the final kit adjustments.

### First live Hunters opponent

One bot starts from the mission node table and receives the weapon, ammunition and pack assigned by HuntersGame::playerSpawned. Patrol and Hunters tasks run their original weight and monitor scripts using current damage, positions, line of sight and elapsed time. The higher weight controls the native movement and aim requests. Ground steering uses the supplied navigation graph when available. Programs are cached per match. The bot and human are assigned separate teams by the game scripts. The patrol script calls the same player spawn selector when its item sets are empty.

Talus has two indoor spawn spheres. The range placement camera-distance check rejected its spawn points. The new mission join path uses the supplied node and facing with local ground and head clearance checks. All twelve maps exercised both players. Over the first 1.6 seconds ten showed movement and the two stationary starts (Fracas, Myrkwood) selected the human and fired. The installer test requires movement or a weapon report on each map.

Limitations include one light opponent, only two tasks in arbitration, unpopulated AI pickup sets, provisional 500 ms polling, straight-line cost estimates for script queries and no guarantee of traversal on longer routes. Next bind deaths, drops, respawn delays and Nexus interaction.

Formatting, strict Clippy, native syntax, 236 portable and 142 installer tests, release build and diff checks passed.

### Individual Hunters death, drops and objective HUD

HuntersGame::onClientKilled and its default callbacks update scores, drop items and schedule respawn eligibility. The bot rejoins through playerSpawned and onAIRespawn. The live simulation binds item mass, radius, friction and elasticity from the four supplied datablocks. Ctrl-F uses throwFlag and serverCmdThrowFlag. Contact dispatches HuntersFlag::onCollision and Nexus::onCollision. The objective panel uses the original objectiveHud.cs controls and local score and flag messages. Shared HUD plumbing keeps team packets filtered for CTF.

The Dust to Dust installer test kills a live opponent, touches the resulting mesh, throws and recovers it, checks the bot rejoined and banks at the Nexus. The displayed score goes from zero to one to two. The script test checks the 1999/2000 ms respawn boundary, uncollected flag removal, hoarder waypoint, 30-second yard sale timeout and a 16-flag transfer after respawn. The latter exposed a missing body position after inventory reset.

The scene displays at most 32 loose flags. Contact and owner exclusion are provisional. The waypoint objects exist in simulation only. Carried visuals, per-value lighting, audio, animated fading and Nexus effects are still open. Clock and end-of-round handling are next.

Formatting, strict Clippy, Objective-C syntax, 236 portable tests, 143 separate installer tests, release build and diff checks passed. The release Dust to Dust desktop smoke reached the live preview and was stopped after 12 seconds.

### Hunters clock, mission replay and elevated Nexus

The next user priority after Hunters and its bots is original in-game HUD parity. Preserve that ordering. Use the original GUI definitions and HUD scripts, compare matched gameplay states and viewport sizes against original captures, and document any unavailable reference states. A panel that merely shows the right values does not establish visual parity.

DefaultGame::startMatch now initialises ranks, deployable counters, EndCountdown and the clock. Scheduled checkTimeLimit, notifyMatchEnd and UpdateClientTimes run at their due times even across longer simulation advances. The 30-second fixture checks HuntersGame::timeLimitReached and gameOver at 30001 ms. The desktop maps cycleMissions to a fresh round of the selected map, retaining the spawn generator. DefaultGame::gameOver housekeeping, intermission screens, rotation to other missions and countdown sound playback remain open.

Dust to Dust has a suspended Nexus. Its origin is at 167.348 m and the centre of nexus_effect.dts is 4.079 m higher. The original item is explicitly noncollideable. It now renders after collision construction. getWorldBoxCenter returns the transformed shape centre. Physical contact uses vertical overlap with the transformed bounds and horizontal pickupRadius to the player's box. The script controls eligibility and points. The regression test starts a bot at the edge of the actual platform with four loose flags nearby. It acquires them and the original task sends it to the Nexus for ten points.

Long approach still open. A separate probe started eight metres west of the Nexus on the valley floor around 105 m. A direct jump peaked around 146 m, below the platform. Terrain roughly 50 m west-northwest reaches 140 m. Investigate a staged approach using real jump, jet and energy limits. Keep CTF bot changes out of this work.

Formatting, strict Clippy, Objective-C syntax, all 236 portable and 143 installer tests, release build and diff checks passed. The two-session simulation test verifies a fresh clock and objective counters following the scripted end.

### Hunters elevated return route

AIHuntersTask chooses whether to return. The steering layer can now search for higher launch sites on the way to an elevated Nexus. It checks ballistic arcs against collision, uses the armour running speed, jump impulse, jet acceleration and drain, and waits for the required energy. Launch velocity and burn feed existing target movement and power. The approach search is bounded and local to Hunters. The motion is approximate, particularly instantaneous running speed at takeoff and collision clearance samples.

The Dust to Dust installer test also starts a fresh round with four flags on a bot equipped through the usual spawn path, on the valley floor eight metres west of the Nexus. The original task chooses a return. The bot detours more than 30 m horizontally, uses over half its energy while jetting, and earns 10 points. Testing exposed that a vertical ray under the centre misses support where the foot capsule rests on the side of a steep slope. The launch check now probes the movement collider. This tests one difficult route, not general route coverage.

Formatting, strict Clippy, Objective-C syntax, 236 portable tests, 143 installer tests, release build and diff checks passed.

### Hunters carrier visuals, feedback and human respawn

playerTouchFlag schedules sendFlagCountMessage and calls playAudio. The server message path runs the same feedback scripts used by CTF. Flag pickup audio uses the supplied AudioProfile and its close 3D description. The notification queue holds 32 notices, and pickups on a single audio channel coalesce. Tests check the pickup wave, single consumption, the flag count text and the Nexus return text and clip. The mode-specific checkTimeLimit override also sends the stock hoard status message.

Nexus::onCollision calls %game.sendFlagCountMessage despite no assignment to %game. Reproduced an unbound receiver halt on a quick return after enabling real schedule handles. A host hook permits an empty result solely for that unresolved call. It does not substitute Game. This is an assumption pending original runtime evidence. Other unbound method calls still fail by default.

The script mount and unmount calls drive two additional render slots via HuntersFlagImage and the animated player or opponent skeleton. The platform test verifies a visible flag near the bot when the script mounts it and removal at the Nexus. Ctrl-K runs through a shared controls module including serverCmdSuicide, Player::scriptKill and ShapeBase::damage. The human test checks the death drop, lockout on early fire, respawn with a disc and retention of the opponent.

Formatting, strict Clippy, native syntax, 236 portable tests, 143 installer tests, release build and diff checks passed.

### Hunters mission areas, camping and hoard mode

HuntersGame::startMatch calls the parent start and setupHoardCountdown. The game schedule now handles notifyHoardStart and notifyHoardEnd as well as the zone timers. A six-minute test enables hoarding, checks denial and a physical impulse at the start, and verifies scoring after the end. Thread requests for Nexus base and cap remain visual work.

MissionArea crossings for either actor execute enterMissionArea or leaveMissionArea. The test returns before the first three-second penalty and then stays outside long enough to lose all three flags toward the Nexus. All 12 game triggers load from their corner and edge vectors, including the two alternative edge orders. The no-camping test checks the first warning after ten seconds, the first damage five seconds later and cancellation on exit. A separate live test submits both actors to the original damage callbacks and checks both health changes.

The one-bot individual match reaches a playable checkpoint here. Stock matchmaking, multiple bots, six additional registered AI tasks, full route coverage, intermission, remaining effects and Team Hunters are outside this checkpoint. Next address the original HUD per user priority. The installer contains PlayGui but no supplied screenshots of gameplay on the reference engine.

Formatting, strict Clippy, native syntax, 236 portable tests, 143 installer tests, release build and diff checks passed.

### PlayGui on-foot status cluster

Replaced the two temporary vertical bars with the supplied status artwork, horizontal damage, energy and heat controls, compass font and sensor overlays. The cluster and clock follow script visibility. Local jet heat also advances outside CTF. Verified offscreen bitmap placement and state changes. The pulse curve and compass layout are provisional. See docs/hud-parity.md for capture checks and remaining custom overlays. No matched original frames yet.

Formatting, strict Clippy, native syntax, 236 portable tests, 144 installer tests, release build and diff checks passed. Dust to Dust started and was interrupted after startup. Resume Hunters bot task coverage with AIEngageTask.

### Hunters engagement callbacks

The single bot compares AIEngageTask, AIHuntersTask and AIPatrolTask using the weights returned by the original callbacks. Numeric client IDs from getWord resolve in both chained method calls and stepEngage. A local damaging hit reaches DefaultGame::onClientDamaged and clientDetected. The stock script records attacker and timestamp, and AIClientIsAlive checks the attacker's time since spawning. Tested return fire after a hit, close engagement and transition back to dropped flags and Nexus scoring. Multiple hits in a tick currently deliver only the last local damage type to this bot. Detection memory uses the provisional CTF value and task polling remains provisional.

Formatting, strict Clippy, native syntax, 236 portable tests, 144 installer tests, release and diff checks passed. Next check AITauntCorpseTask.

### Hunters taunt task and spatial voice

The bot remembers the location and time of its last player kill independently of respawn. AITauntCorpseTask controls the approach, selection, expiry and schedule. AIPlayAnimSound takes the voice-only path because aimAt does not have gesture support yet. AIPlay3DSound uses the same original male1 clips and AudioClosest3d mixer as CTF. Death cancels queued voice callbacks. Tests move the human elsewhere, check the bot still approaches the kill location and verify that the selected clip becomes available at 1000 ms, with panning and distance attenuation. Gesture animation, voice selection by character and visual corpses remain open.

Formatting, strict Clippy, native syntax, 236 portable tests, 144 installer tests, release and diff checks passed. Next check AIDetectMineTask.

### Hunters mine detection

The bot now evaluates AIDetectMineTask with deployed mine IDs and live velocity. The script selects the object, range and timing. CTF and Hunters share the range goal calculation. Retiring the task releases its target. A script test covers movement, selection and removal. A flat-ground encounter using the Dust to Dust mode and a deployed mine verified that the bot targeted the mine, spent ammunition, destroyed it and survived. The mine source binding assumes the one local thrower in this mode. The shared detection period has stock constructor evidence at 0x46c967, while the polling interval is still provisional.

Formatting, strict Clippy, native syntax, 236 portable tests, 144 installer tests, release and diff checks passed.

### Hunters bot weapon selection

AIChooseEngageWeapon and AIChooseObjectWeapon now execute against current inventory, player velocity, energy, damage, water and target distance. Before each poll ShapeBase::setInventory records spent rounds with the optional force argument unset. The mine encounter checks close-range chaingun selection and a switch back to the disc launcher with the remaining ammo after firing. Environment is currently water or outdoors and the use of jet state for energy availability is provisional.

Mission audit using the individual Hunters filter found 81 StationInventory objects across eleven maps and none on Dust to Dust. Its two sentries are CTF-only. All individual maps lack eligible fixed turrets, and the mode bans deployable turrets. Next prioritize stock inventory and pickup support over hypothetical turret encounters.

Formatting, strict Clippy, native syntax, 236 portable tests, 144 installer tests, release and diff checks passed.

### Hunters bot inventory and repair

AIUseInventoryTask, AIFindClosestInventory, AIBuyInventory and AIProcessBuyInventory see the shared station grid and triggers. The client uses the original equipment sets, Hunters ban table and inventory callbacks. The Escalade test covers nine pads, outage rejection, waiting for a human, purchasing, the mine ban and delayed repair via Station::onEndSequence. Tests use controlled positions. Full path and animation parity remain open. The bot currently accepts light sets and fixed stations. Remote purchases, effects and busy-pad audio need follow-up.

Exposing the backpack slot uncovered an unsupported throw in DefaultGame::onClientKilled. Both failing Hunters round tests now pass and the live round checks that an energy pack enters the loose item pool. Bot drops share throw physics but currently have no spare ammo payload. This milestone leaves the user's AGENTS.md change unstaged.

Formatting, strict Clippy, native syntax, 236 portable tests, 145 installer tests, release and diff checks passed. Next exercise AIPickupItemTask and RepairPatch::onCollision.

### Hunters repair patches and patrol nodes

The supplied RepairPatch::onCollision and Item::respawn now run for the human and bot. Patches use the mission transforms, shape, pickup radius, sound, repair amount and scheduled hide and unhide. The gradual repair uses armour repair rates. AIPickupItemTask can retain a weight when the script returns without changing it. Exposing the item set also exercised navGraph.randNode in AIPatrolTask. Patrol now queries nearby points from the mission's spawn node zones, falling back via the script if none qualify. This subset of the navigation graph and the polling cadence remain provisional.

Dust to Dust has twelve patches. A controlled test covers a full-health pass, human repair, hidden state until the scripted deadline, the bot choosing a nearby patch and bot repair. Visibility is binary, with no visual fade interpolation yet. The mission item set currently includes repair patches only. Next add repair kits and ammo through HandInventory::onCollision and Ammo::onCollision, including the original AmmoIncrement table.

Formatting, strict Clippy, native syntax, 236 portable tests, 146 installer tests, release and diff checks passed. The release Dust to Dust startup smoke reached Hunters preview with 23585 triangles and 53 textures. Closed the smoke process after startup.

### Hunters mission ammunition and hand inventory

Dust to Dust now has 36 script-backed pickups including the twelve repair patches. The mission order is preserved. Ammo::onCollision and HandInventory::onCollision call ShapeBase::incInventory and Item::respawn. AmmoIncrement comes from weapons.cs. InvGrenade and NameToInv come from inventoryHud.cs, which is now retained in the mission resources. The engine supplies live ammunition, hand inventory, worn image and armour capacity. A successful transfer updates the human HUD or the bot's active ammunition without restarting its weapon state. ItemPickupSound uses the scripted source position.

The installer fixture checks full and partly depleted discs, a kit, bot rounds, the ammo pack bonus, mines and incompatible grenade types. Collision still uses a centre distance and obstruction test and the respawn fade is binary. Static weapons and packs need the ItemData path, which calls respawn for static objects and delete for thrown ones.

Formatting, strict Clippy, native syntax, 236 portable tests, 146 installer tests, release build and diff checks passed. The release preview reached Dust to Dust with 28439 triangles and 63 textures and was closed after startup.

### Hunters static weapons and packs

The shared transfer interpreter now exposes isStatic and captures respawn requests for fixed mission equipment. Pack::onCollision and ItemData::onCollision still delete loose items and now request Item::respawn for the original fixed object. Hunters runs that request against its mission scheduler and copies the resulting equipment order and inventory back to the simulation. The player and bot expose station occupancy, and the human exposes cockpit occupancy. The supported individual missions supply repair, cloak, energy and shield packs, with no static ammo pack found.

The Dust to Dust fixture checks rejection with an occupied backpack, a full weapon set or a mounted player, followed by a successful pickup, slot selection of the plasma gun, scheduled respawn and a bot taking a repair pack. The script's eligibility checks still apply to bot weapons. No new bot weapon discard strategy was added.

Formatting, strict Clippy, native syntax, 236 portable tests, 146 installer tests, release build and diff checks passed. The release Dust to Dust preview reached 35835 triangles and 82 textures before closing.

### Hunters rankings and local debrief

The spawn host already executed HuntersGame::setUpTeams, but its numTeams value was missing from the live match. The shared result now reaches DefaultGame::populateTeamRankArray and recalcTeamRanks. A timed bot victory checks that both competitors are in the same ranking, the winner and score rows are sent before reset, and the AI tasks end. DefaultGame::gameOver, the countdown cancellations, AIMissionEnd, AIUnassignClient and HuntersGame::sendDebriefing now execute.

The client runs the message registrations and four supplied DebriefGui handlers. The result field, headline, player rows and Continue use the original GUI geometry, fonts and bitmaps. Escape or a click invokes debriefContinue and checkGotLoadInfo. The already loaded local map supplies the next round. The match holds at the debrief until Continue. An offscreen render showed player and bot scores and highlighted a misplaced button label. Applied the supplied profile's text offset. Native pointer recapture and click alignment still need hands-on confirmation.

This is the results portion of the screen. The full shell background, scrolling/chat, loading progress, disconnect control, action map lifecycle and real mission rotation remain open. The button atlas slicing and inline rich-text styling are provisional. The test drives the local transition through simulation ticks and the same Continue handler, without native UI events.

Formatting, strict Clippy, native syntax, 236 portable tests, 146 installer tests, release build and diff checks passed. The timed victory test also checks the client winner text, ordered rows and transition to LoadingGui.

### Live Hunters scoreboard

F2 runs toggleScoreScreen and the server HUD commands. HuntersGame::updateScoreHud uses the shared ranking, carried flags and the original ScoreHudMaxVisible table. Client controls and the ScoreScreen renderer are shared with CTF. The registration includes ClientGroup so the original observer loop can run. The supplied updateScoreHudThread owns the refresh and cancellation timing.

The installer fixture opens the board, gives the bot a scripted lead, checks no update before 3000 ms, verifies both rows, the six displayed flags, leader colour and changed pixels, then closes and checks cancellation. There are only two local competitors. The observer and two-column displays remain untested.

Formatting, strict Clippy, native syntax, 236 portable tests, 147 installer tests, release build and diff checks passed.

### Nexus particle emission

HuntersGame::NexusSparkEmitter now creates ParticleEmissionDummy objects and schedules deletion. Emitter choice, world position and timing come from the callback. The existing particle renderer uses the supplied NexusParticleCapEmitter and NexusParticleDeniedEmitter datablocks and particleTest texture. Simulation advances emission up to the exact timer boundary and then ages existing particles independently. Added a native compile-time check matching the batch count to the frame slots.

Coverage includes a blocked repeat within the script cooldown, replacing a previous emitter, green emission from the Nexus, red denial at the player, a 200 ms cap, a 400 ms larger cap and expiry of the remaining particles. The original engine's random distribution, blending and acceleration are visually unverified.

Inspected the installed DTS 22 shapes. All three Nexus components have a four-second Ambient rotation with 120 keys, a one-second Transition visibility track with 31 frames and a half-second Flash with 16 frames. The cap and base also animate eight power lights. The central effect has four IFL material channels. Next route the three script threads to the DTS poses, keeping render-only changes out of collision.

Formatting, strict Clippy, native syntax, 236 portable tests, 147 installer tests, release build and diff checks passed. The Dust to Dust release preview started and was closed after startup. No visual return timing comparison yet.

### Hunters Nexus animation and pickup visibility

The supplied objective initializers and playThread/setThreadDir calls now select ambient, transition and flash playback. Read the DTS 22 visibility channels and sample alongside the rigid rotation keys. Dust to Dust has two separate base and cap pairs. They share the corresponding component clocks. The stock script stores a single reference per component, so simultaneous changes on duplicated pairs are an assumption. Treat visibility below 0.001 as off because the final fade key retains about 0.00021. The central effect uses the additive lamp pass and the four installed image lists. Hold counts assume 30 Hz. Compare blending, brightness, speed and duplicate component behaviour with original captures. Base and cap lights currently modulate illumination.

An initial live-round regression showed the stationary pickups and animated Nexus consumed the rigid poses used by dropped flags. Static pickups now have their own eight-word hide mask. The installer checks include collection after a kill, all map scenes, rotation, light changes, forward and reverse transitions, flash direction and image list wrap. Hidden render geometry is appended only after collision construction. Building shaders compiled on the Apple M1 Pro.

Formatting, strict Clippy, native syntax, 236 portable tests, 148 separate installer tests, release build and diff checks passed. The release Dust to Dust session started and was closed after the startup check. No side-by-side visual comparison yet.

### Local Hunters host preferences and audio

The local launch accepts --greed and --hoard in either order with an optional map. These set host globals before HuntersGame::initGameVars. Omitted settings keep the loaded defaults. No Rust scoring threshold or countdown was added. The original AIHuntersTask::weight also reads the active game settings. The original message audio lookup now includes the powered Nexus denial and announcer game-over clips. Checked all five message audio cases through the client callbacks including successful return, Hoard start and end.

A four-minute combined fixture shows the script rejecting Hoard on a short map while Greed still rejects a return below its threshold and accepts one at the threshold. A six-minute fixture uses the host preference and actual scheduled start and end. Local options are temporary until the host GUI is connected. Remote voting and Team Hunters remain separate.

Formatting, strict Clippy, native syntax, 237 portable tests, 148 installer tests, release build and diff checks passed. The new audio assertions verify clip dispatch, not speaker output.

### PlayGui aim controls and clock anchoring

Connected retCenterHud, reticleHud, reticleFrameHud and ammoHud. The original client weapon commands already selected the bitmap and text. They now control frame visibility too. Render the centred controls using the supplied PNG sizes, GUI opacity, GuiAmmoHudProfile and installed GFT glyphs. Cache the composed pixels until the weapon, frame or text changes. Keep the third-person projection adjustment. Removed the custom lower-right ammo/energy panel, extra centre dot and forced 96-point reticle scaling.

Inspected an offscreen disc, frame and 12-round render. The installer test bounds every changed ammo pixel. The edited-script fixture verifies frame suppression and restoration through repair and weapon callbacks. ClockHUD had been measured from the bottom of the 480-high reference canvas. Its bottom sizing setting keeps the top margin fixed. Corrected the anchor and drew it after the compass per PlayGui order. Checked offsets at 640 by 480 and 1440 by 900. Native pixel scale, opacity and runtime matching remain provisional.

Formatting, strict Clippy, native syntax, 237 portable tests, 149 installer tests, release build and diff checks passed. Started the release Dust to Dust preview with both --greed and --hoard and closed it after startup. Matched runtime screenshots are outstanding.

### ChatDlg and client message history

Read gui/chatdlg.gui, including its unnamed GuiNoMouseCtrl parent. OuterChatHud, ChatScrollHud and ChatHud supply the default layout, row spacing, continuation indent and palette limit. Reuse the ShellFieldCtrl tiles and installed GuiChatHudProfile glyphs. Scale the relative parent with the window and resize the inner field by the resulting width delta. The standard control holds four rows at 640 by 480. The desktop keeps enough messages to reflow on resize. Scripted visibility hides the panel while retaining history. Multiple local CTF notices in a frame keep their separate line and colour while the existing diagnostic string and first audio clip are preserved.

Inspected an offscreen two-message render. Tests cover separate rows, colour selection through the message callback, reflow, narrow and wide canvases, long unbroken text and replacement of old rows. This is the visible tail only. The server callback still reports an empty history to script queries. Chat entry, size cycling, paging, inline markup and verification against original captures remain open. The native hint bar remains for practice controls and engine diagnostics. Paired CTF currently discards the live tick notice, which needs separate player routing.

Formatting, strict Clippy, native syntax, 238 portable tests, 150 separate installer tests, release build and diff checks passed. Next run the paired desktop smoke test after connecting the two recipients.

### Human CTF flag feedback

The paired simulation discarded the local result of the objective tick and had no visitor message path. The tick now separates local and visitor client commands and sends matching team broadcasts to the visitor. The host already converts its own team broadcasts to local client commands. Game-over and mission-end messages reach both. The supplied messageClient and ServerMessage callbacks still select the text and audio. Per-viewer queues bridge simulation and presentation and retain up to 32 ticks with feedback. The standby client on each machine can remain unpresented indefinitely. Radio remains local.

The first test picked up a pending repair-kit notice from the earlier movement scenario. Consume that earlier feedback as a real desktop would, then verify the carrier and defender through HumanMatch::present. Both sides on Dangerous Crossing, Katabatic and Archipelago now receive the appropriate take, taken, capture and loss messages with the requested WAVs available. This checks 48 per-viewer event deliveries. Two-process testing remains local and does not establish external interoperability.

Formatting, strict Clippy, native syntax, 238 portable tests, 150 installer tests, release build and diff checks passed. Two release processes on Dangerous Crossing completed the local handshake and both logged inputs at ticks 1 and 100 before the smoke harness closed the windows. It did not drive a flag event or verify speaker output.

### Hunters path distances

Hunters now uses the navigation graph for getPathDistance and steering. The existing CTF distance routine moved without changing its logic. It sums the route from the actor’s feet, with direct distance when the partial graph cannot return a route. Identical endpoints share a cached result within one decision. The cache is cleared at the next poll. The steering logic still tests clearance when selecting steps.

An installed Dust to Dust fixture verified that the stock AIPickupItemTask now picks a repair kit with a shorter walking route than a nearby patch. The same task still chooses the closer patch without the graph in the synthetic collision world. The regression also checks actual healing. A separate test uses mission item positions to exercise a detour and the cache. Spawn sphere centres were unsuitable for that test because they are region centres rather than specific navigation nodes.

The bot now evaluates the eight tasks in addTask order, including AIEngageTurretTask. The installed test checks the no-target case and changing registration in memory. Positive turret combat remains unverified. The grid shares a shortest-path search across goals until the start cell changes. Equal-cost predecessors preserve the original single-goal search order on reconstruction. All 2,401 endpoint pairs in the test grid matched.

In one headless release run over all twelve maps (500 stationary 32 ms steps per map with one bot), Dust to Dust and Escalade p99 fell from 24.26 and 22.44 ms with separate route searches to 12.63 and 10.90 ms. Before route-based selection these were 11.85 and 10.78 ms. This measures CPU simulation only. Formatting, strict Clippy, native syntax, 239 portable and 151 installer tests, release build and diff checks passed.

### Hunters AI task cadence

The live scheduler now honors setWeightFreq and setMonitorFreq. The budget, counters, tie order and callback sequence are documented in [Hunters AI evidence](hunters-ai-evidence.md). The outer 32 ms cadence is provisional. It leaves the 8 ms physics step unchanged. Headless scripted scenarios may explicitly request a decision without advancing time. Hunters and pickup initialization still precede their first weights so their target fields survive until monitor. Authentication against a live server and original game timing remain unverified.

The stationary mine fixture originally stopped the bot before its first scheduled mine scan. The encounter now begins one second into the match with the bot already approaching a deployed mine. The assertion still requires targeting, ammunition consumption and destruction. Removed mines cannot be selected from stale scheduler state. Pickup visibility tests run only when item weight is due. The focused debug run took 19.52 s after that change, down from 84.30 s when every move scanned every pickup. Two portable scheduler tests cover frequency updates, exact counter boundaries, budget sharing, refill and starvation. An installed script mutation checks the resulting callback ticks.

Formatting, strict Clippy, native syntax, 241 portable tests, 151 installer tests, release build and diff checks passed. The twelve-map release probe recorded maximum p99 of 12.67 ms on Dust to Dust. Rimehold mean rose from 0.086 to 1.036 ms with more frequent work, though p99 stayed close to 1.4 ms. Profile that separately.

### Hunters scripted mission registration

HuntersGame::AIInit calls the supplied AIInit. Its named SimSets replace four globals previously installed by Rust. SimGroup and GameBase traverse a flat MissionGroup containing supported static pickups and inventory stations. ItemData and StationInventory decide membership in script. SimSet membership operations are shared with CTF. Mines are synchronized from combat. AIMissionEnd deletes sets and their names. The native threat and force-field routing hooks are still empty.

All nine Escalade stations followed a changed registration callback in an in-memory copy of ai.cs. The test also checks independent item membership. Formatting, strict Clippy, native syntax, 241 portable tests, 152 installer tests, release build and diff checks passed. A local 3 s sample of the previous Rimehold release spent 2,424 of 2,456 samples at the Live::step line-of-sight call site. Investigate collision broad-phase work on long diagonals while preserving full cast results.

### Hunters visibility cost

Line of sight and item visibility now stop at the first obstruction. Long diagonals clip each grid row to a conservative segment interval, including unbounded edge cells for distant structures. Full closest-hit queries keep their traversal order. Synthetic comparisons cover 1,167 cases including reverse rays, zero movement, masks, border cells and repeated terrain. The desktop fixture checks an additional 24 casts between Rimehold spawns.

In the same twelve-map headless release probe, Rimehold mean dropped from 1,036 to 20 microseconds per 32 ms move. Dust to Dust p99 dropped from 12.67 to 2.74 ms and Escalade from 10.53 to 2.39 ms. The highest p99 in the new run was 4.16 ms on Talus. These are single-machine samples with stationary player input, not rendered frame times.

Formatting, strict Clippy, native syntax, 242 portable tests, 152 installer tests, release build and diff checks passed.

### Client history and Hunters results layout

The client now runs scripts/client.cs addMessageHudLine on the receiving history as staged notices are drained. This lets the stock callback manage eviction using clientdefaults.cs. The default retains 40 messages. PlayGui and the debrief use the same log and reflow it separately. Paging, target links, inline markup, input and customized chat length remain incomplete.

DebriefGui::onWake attaches the vector, scrolls to the bottom, initializes loading values and creates the action map. onSleep removes it. The adapter records bindings for the supported map, with chat input and menus still pending. DebriefResultText::onResize sizes the results viewport. A modified script moved the rows by one pixel. Long results stop at the scroll boundary. The native overlay suppresses gameplay controls while the debrief is active. The shell background, full frame, scrollbar, loading display and disconnect flow remain outstanding.

An accelerated headless Rimehold release match with stationary player input reached results after 46,875 moves (25 minutes). The rendered 640 × 480 offscreen composition showed the countdown, match end, draw and two zero scores. Replay restored the 256 × 72 chat at (8,8). This is an internal rendering check, not an original runtime comparison. A separate 60-second run over all maps found sustained stops on Agents of Fortune (52.2 s) and Fracas (42.2 s). Investigate before treating route coverage as complete.

Formatting, strict Clippy, native syntax, 242 portable tests, 153 installer tests, release build and diff checks passed, including the two-line preference override.

### Hunters station approaches

A one-minute trace showed that Agents of Fortune reached the horizontal coordinates of a station while still about 47 m below its trigger. At Fracas, the path approached a portal across a small step the walking probe could not cross. The local steering adapter now retries a stalled objective with nearby authored room centres or exterior-to-interior bridge candidates. Short detours check walking clearance and can use a jump. For a climb, a descending arrival is checked in an isolated copy of the runner physics before the bot starts a jump. The script still chooses the destination and decides when to buy. Horizontal and vertical tolerances and the 1.5 s retry interval are offline heuristics.

A first pass reached deck height and fell off. The regression now requires the script to complete a purchase during ordinary simulation from spawn on both missions. The Agents of Fortune check also requires jet use. Both passed in the installed fixture. The 1,800-step headless release probe observed worst steps of 3.47 ms on Agents of Fortune, 3.23 ms on Fracas and 4.76 ms on Talus. Patrol on Talus and departure from the raised station on Agents of Fortune still need separate checks.

Formatting, strict Clippy, native syntax, 242 portable tests, 154 installer tests, release build and diff checks passed.

### Hunters departure and patrol recovery

A bot on the Agents of Fortune deck kept approaching a wall above a terrain waypoint. Use the graph in the reverse direction to walk through the interior to a launch point and validate the descent. Track progress towards the waypoint so bouncing in place can trigger recovery. A checked hop can also clear a steep face or part of a corridor. These are offline steering heuristics. The active script task still controls the destination.

The installer regression now checks departure, ridge progress and the Talus corridor. In one-minute stationary-player probes all twelve maps ran. Talus also has a 20.9 s stationary period while AIHuntersTask has no movement destination. Repeated arc previews on one corridor step took 28 ms. Checking only the first unobstructed arc per candidate on long level links reduced the worst observed step to 7.31 ms over 1,800 moves. The same limit on climbs failed the ridge test and was removed there. Worst steps on Agents of Fortune and Fracas were 3.67 ms and 6.74 ms.

Formatting, strict Clippy, native syntax, portable and installer suites, release build and diff checks passed during development. Rechecked the three-map installer regression, portable tests, Clippy, formatting and release build after limiting the previews. Next work is debrief interaction.

### Hunters debrief scrolling

Scroll over the left history or right results pane using the wheel or trackpad. AppKit converts the pointer to the same centred 640 × 480 canvas as the Continue button and sends signed row changes separately from weapon controls. The history counts wrapped lines from the bottom. The results use the scroll rectangle from DebriefResultText::onResize and count from the top. Changes to score pixels now invalidate the AppKit view even if player state is unchanged. The wheel threshold is a local UI assumption. Scrollbar handles, chat entry, Disconnect and original desktop comparisons remain open.

The two focused installer tests passed for hit testing, clamping, scrolling back, rendering and an edited resize callback. Native syntax, formatting, strict Clippy and portable tests passed.

### Debrief loading control

Read DB_LoadingProgress and DB_LoadingProgressTxt from the GUI and draw the border, fill, label and justification from their profiles. An in-memory script variant set a different label and a half-full bar. The installer regression checks these pixels independently of the stock empty bar. The 46,875-move Rimehold release probe reached the results, rendered chat and the loading caption at 640 × 480, then replayed. The offline mission is resident, so there is no fabricated download animation. The root uses $ShellBackground and a local search of the installer script files did not establish its value. Keep the backdrop unresolved until verified.

### Hunters debrief chat

The loaded moveMap binding opens DB_ChatDlg using toggleDebriefChat. The edit field uses its atlas, font, cursor colour and maxLength. Return and Escape call the original entry methods. MessageSent runs serverCmdMessageSent, the chat broadcast and client selection scripts, and clientCmdChatMessage. Chat schedules use a separate clock queue while match simulation is frozen. The stock scripts accept four immediate lines and apply a ten-second flood penalty. The regression checks that messages resume at expiry, an empty submission sends nothing, and cancelling leaves the report open. Input is local to the offline client, with basic keyboard editing. Composition, selection, clipboard and remote delivery are open.

The initial timeout test used 320 physics steps, just 2.56 s. Using ten seconds at the 8 ms physics interval passed. The release Rimehold probe ran a complete round, sent a message, opened a new draft, rendered both to an offscreen frame, cancelled and replayed. The loading control and scroll changes also passed formatting, strict Clippy, native syntax, portable and separate installer tests and release builds.

The chat milestone passed formatting, strict Clippy, native syntax, 242 portable tests, 154 installer tests, release build and diff checks.

### Shell selection and confirmed offline disconnect

The standalone startup script was outside the VL2 archives. Inventory now recognizes its header. Load the installed client preference, execute the startup switch on $pref::Shell::lastBackground and resolve DebriefGui’s variable. The stock default selected Hammers. A fixture changed the preference and verified all six supplied images including the default arm. Preferences do not yet persist between launches. This resolves the earlier uncertainty about the source of $ShellBackground.

DebriefDisconnect and MessageBoxYesNo now run with the supplied dialog definition. The confirmation executes the commands that the script placed on the buttons. In the standalone preview there is no server connection. The cleanup and server destruction calls terminate the local session by closing its window. The original LaunchGui transition and real server cleanup are outstanding. Clicking No or pressing Escape restores the report and any draft. The offscreen result exposed transparent button margins overwriting their frame. Composite premultiplied layers and test against the adjacent frame because the atlas is translucent.

Verified formatting, strict Clippy, native syntax, 242 portable tests, 155 separate installer tests, release build and diff checks. The release Dust to Dust client started on the desktop. A full simulated Rimehold round rendered a 640 × 480 report and replayed. A separate probe opened and cancelled the confirmation. Exact pane, title, colours, audio, AppKit interaction and original runtime comparisons remain open.

### Debrief shell pane and vertical scrollbars

The base executable references the frame and field bitmap suffixes around 0x4e9316–0x4e944e. In the untitled path at 0x4e98a1–0x4e9b27 the centre excludes two end widths and the bottom edge height. The grades split the interior height or leave space for a fill. Draw the bottom grade with a vertical flip, the right end with a horizontal flip and cap the ends at their bitmap height. The installer regression checks both reflections against the decoded assets. A full headless Rimehold match rendered the selected shell background, bottom and side frame, translucent panels and disabled chat scrollbar at 640 × 480, then replayed.

NewScrollCtrlProfile supplies the vertical field, thumb and button atlases. DB_ChatScroll is always on. DB_ResultScroll activates when resized rows overflow. Arrow clicks, track paging, thumb dragging, clipping and clamping have portable and installer coverage. The 16 px bar uses the space reserved by the authored chat content. The atlas slices, mouse behaviour and scroll timing are provisional until matched against the original client.

Formatting, strict Clippy, native syntax, 243 portable tests, 155 separate installer tests, release build and diff checks passed.

### Debrief button feedback

Load sButtonDown, sButtonOver and AudioGui alongside the lock tones in the client audio survey. The primary and confirmation button profiles select the WAV and volume. Hover switches to the second atlas column with fontColorHL and leaving restores the original region. A dedicated AppKit player keeps these clips separate from chat sounds. Hover motion is coalesced per frame. The final Yes action closes the standalone window immediately, so its click may not be heard.

The full suite passed during audio integration (243 portable and 155 local tests, formatting, strict Clippy, native syntax, release build). The final highlight change also passed the focused installer test and strict Clippy. A Rimehold release simulation rendered the hovered Continue button and checked playback selection before replay. The Dust to Dust release client started successfully. No original desktop or audible comparison yet. The next UI step is to use MainChatHud callbacks. Preserve the preview P toggle and use Shift-P as the temporary chat resize key.

### Live ChatDlg controls

Run MainChatHud::onWake and the resize and paging callbacks from hud.cs, controlDefaults.cs and client.cs. The supplied tables and profile choose the height and line count. Page Up holds the visible rows as messages arrive. Page Down returns to following the log. The original marker uses the callback position and GUI bitmap. Shift-P temporarily avoids the preview P binding. Preference changes last for the session. The installer regression checks 72, 140 and 200 px heights at reference width, pixel recovery, paging under new traffic and the independent debrief view.

Formatting, strict Clippy, native syntax, 243 portable tests, 155 installer tests, release build and diff checks passed. Desktop keyboard use still needs a manual check.

### Hunters MessageHud

MessageHud now runs ToggleMessageHud, toggleState, open, eval, onEscape and close from hud.cs over the shared GUI fields. The dialog, label, fonts, cursor colour, draft length and history capacity come from huddlgs.gui and its profiles. The new trim binding strips ASCII whitespace. AppKit supplies text and declares DirectInput unavailable. U opens chat, Shift-U retains the practice target shortcut. Return sends, Escape cancels and the vertical arrows recall sent messages. The server uses the existing message delivery scripts. Advance the spam timers in both phases and advance the world clock separately only when match simulation is frozen.

Focused installer coverage includes a rebound key, blank text, Backspace, recall, cancellation, layout after resizing, and trimmed delivery after a full match and replay. The entry uses the width of the scaled ChatDlg. Cursor animation, precise font positioning, input methods, vote and voice overlay interactions, and original-client comparison remain open.

Formatting, strict Clippy, native syntax, 243 portable tests, 155 local installer tests, release build and diff checks passed.

### Paired human CTF text chat

The two-window preview executes ToggleMessageHud or TeamMessageHud based on the moveMap binding. U opens global chat, Y opens team chat. Both submissions pass through MessageHud_Edit::eval. The paired simulation runs the corresponding server command, recipient selection, muting checks, flood protection, scheduled resets and ChatMessage delivery. The two processes each simulate both clients. Team filtering controls HUD delivery only. The data crosses loopback in both cases.

The private CTF4 handshake requires both windows to use this build. The original move section and pre-tick comparison remain unchanged. The extension carries one queued message per move with a channel and up to 512 UTF-8 bytes. Reject invalid channels, encoding, padding and control characters. No change to TribesNext packets. The installer tests exercise both senders on opposing teams, global and team delivery, private flood warning and continued movement agreement.

Formatting, strict Clippy, native syntax, 243 portable tests, 155 local installer tests, release build and diff checks passed. Dangerous Crossing release windows connected and both passed tick 100. Message input was exercised by the automated frame test. No human keyboard or remote server check.

### CTF and Hunters death announcements

Execute the damage names and death message tables from damageTypes.cs and deathMessages.cs, including the multidimensional arrays indexed by damage type and random selection. Hunters now resolves the displayDeathMessages method within the original kill callback. CTF actors run the same method just before updateKillScores and route its broadcast to both local clients. The staged local combat callback still delegates the broadcast to the match to avoid duplicate messages.

The paired window test asserts identical visitor death text. The Hunters round test overrides the suicide line in memory and checks substitutions for the name and damage label. Current armours are male. Implement objects and headshot flags remain incomplete, so turret, vehicle and headshot variants need more work. Offline random draws have no original-client timing comparison.

Formatting, strict Clippy, native syntax, 243 portable tests, 155 local installer tests, release build and diff checks passed.

### Player death action threads and orbit

The supplied playDeathAnimation callback chooses the action thread using the impact quadrant, vertical zone and damage type. The body axes use the most recent combat aim and standing armour bounds. Contacts on the central axis have no quadrant. Unknown poses and source-less damage can therefore use the script fallback. Camera::setOrbitMode supplies the orbit distance. The presentation pivots at half the standing height, clips against the world and keeps the body facing fixed. The simulation and audio listener remain at the player.

TSShapeConstructor supplies 11 death labels per armour with file reuse on medium and heavy. The stock medium slump file is empty and its constructor chooses the back clip. Sample the non-looping DSQ pose and hold its last frame. Ground tracks are consumed without moving the body. The paired peer is drawn independently of the collision roster while dead, without equipment or the health marker. Scripted HUD controls stay visible in place of the preview red respawn overlay when the orbit is active. Exact pivot, hit classification, corpse physics and alignment with original client frames remain unverified.

The installer tests cover six callback choices, 33 armour mappings, orbit rotation independent of facing, animation progress and cleanup, and agreement of paired poses. The selection test also checks the later of the two player.cs assignments to TorsoBackFallForward.

Formatting, strict Clippy, native syntax, 243 portable tests, 156 local installer tests, release build and diff checks passed. No desktop motion comparison yet.

### Death voice selection

Both match modes run playDeathCry from player.cs with the original DeathCry table. The bounded getRandom form selects an inclusive integer using the existing deterministic generator. The human and AI target bindings use the same AudioClosest3d mix as taunts. The fixed preview sound is suppressed when a match owns voice playback. The Hunters adapter cancels scheduled bot speech before the death callback so the newly emitted cry survives.

Focused checks cover human and bot voice selection, delivery through a paired frame, pickup and cry ordering, and continued delayed taunting. The new calls consume script random draws. Neither an audible comparison nor original-engine random sequence matching has been done.

Formatting, strict Clippy, native syntax, 243 portable tests, 156 separate installer tests, release build and diff checks passed.

### Hunters bot action threads

Retain the lethal contact on the target and classify it in the same armour frame as player hits. The match now loads the animation globals from player.cs and executes playDeathAnimation through DefaultGame::onClientKilled. The bot action starts on the match clock and ends when the body is replaced. Hunters and paired CTF use the same presentation helper for fallen bodies. The live hit list stays empty for a dead opponent.

The focused installer round verifies a changing pose, no live hitbox, the cry, the dropped Energy Pack and collection of the dropped flag. The local pair and standalone Hunters script tests passed. Next address the fixed two-entry ClientGroup before extending opponent counts. The running match still has one bot.

Formatting, strict Clippy, native syntax, 243 portable tests, 156 local installer tests, release build and diff checks passed. Dust to Dust started successfully and the paired Dangerous Crossing release windows passed tick 100. Desktop play and audio comparison remain unverified.

## Hunters mission loading and roster

HuntersGame::missionLoadDone now runs DefaultGame::missionLoadDone, including the scripted AI and game variable setup, team rank reset, objective initialization and existing-client loop. The spawn pool executes setUpTeams on its own mission groups and supplies the resulting team count at the callback. The mission objective binding dispatches the three Nexus callbacks. FlagGroup and HuntersYardSaleSet now come from the script constructors and resolve through nameToID. Power, position marker and sensor mask/color bindings currently accept the calls without applying their effects in Hunters.

A fresh bot joins after mission loading. Registering it before loading triggered the previous-mission reassignment branch, taking the local combat team and suppressing the first kill. The live test now checks opposing teams and the resulting score. ClientGroup indexes the registered clients, rejects invalid indices and reports AI ownership per client. The Dust to Dust installer test adds a third client and checks distinct teams, ranking and the score HUD using the supplied callbacks. This exercises a script roster, with one live opponent still.

Weapon selection, flag slots and Nexus contact history are now keyed by body. The contacts loop accepts a slice of live actor bounds. The third scripted player runs playerSpawned and equip, switches weapons independently, picks up the first client's four thrown flags, mounts the flag, scores ten via Nexus::onCollision, unmounts and takes first place. The patrol script passes random fractional indices into getObject. Requiring integers broke live patrol, station routes and desktop checks. Truncate nonnegative values as before and reject negative or out-of-range indices.

Formatting, strict Clippy, native syntax, 243 portable tests, 157 installer tests, release build and diff checks passed. Release check-hunters found all twelve maps, eight tasks and ten points for four flags.

## Hunters AI task ownership

Replace the shared task name, clock and weight arrays with task objects registered by owner. Keep registration order when selecting among equal weights. The original onAIRespawn callback adds each client's tasks once. A task now writes its own weight and updates its own cadence. Per-client arbitration calls the original assume, weight, monitor and retire functions. The slicer stays shared. Each bot has its own destination, target, range request, path origin, weapon data and task selection. Health, energy, velocity and transform reads use the registered body.

The headless Dust to Dust roster test registers two full task sets. With the extra bot carrying four flags it chooses the Nexus and the first bot targets that carrier. Clearing the extra bot's tasks preserves the first eight. The live client still has one opponent. The next work is stable body slots, per-opponent visibility, combat, steering, station visits and respawn before enabling additional desktop opponents.

Formatting, strict Clippy, native syntax, 243 portable tests, 157 installer tests, release build and diff checks passed.

## Hunters peer combat and respawn slots

Indexed spawns replace a dead actor in place and preserve the other actors, their movement orders, aim targets and weapon slots. Weapon selection maps the bot's scripted enemy to the local player or a peer, and calls AIChooseEngageWeapon with the actual client and positions. The existing Combat simulation handles aiming and shots. The live death event handler resolves the killer from the projectile's owner slot. Death action, corpse, dropped pack origin, respawn inventory and task reset now follow the correct body. Fallen actors cannot score another death on the next frame.

The installer peer fire test places two bots seven metres apart on a flat collision fixture with the human away from the fight. Both choose chainguns and damage one another. One holds fire to get a predictable kill. Check script kills and deaths, death animation, dropped Energy Pack, two second wait, replacement body and both live slots. A portable range test covers independent goals and replacement in slot zero. This test exercises shared combat separately from the full desktop movement loop, which still starts one bot.

Formatting, strict Clippy, native syntax, 244 portable tests, 158 installer tests, release build and diff checks passed.

## Individual Hunters live rosters

Added --bots N, keeping the default of one and using the renderer's 12 opponent capacity. Each runner has its own steering, jet approach, station visit, vision and combat slot. Body contacts, mission items, inventory, repair, camping, score callbacks and AI sounds now handle the roster. Actor IDs stay below the corpse and AI task ranges. The same eight installed tasks run for each bot with a shared slicer. The host instruction budget scales with the bounded roster because AIFindSafeItem compares candidates against each opponent. The original fixed allowance failed on Escalade at tick 617. Rimehold exposed an audio schedule restricted to the first bot. Both failures are fixed.

The first integration run passed 244 portable and 159 local tests and started the four-bot Dust to Dust desktop preview. A four-bot Rimehold release probe reached the 25-minute debrief at tick 46874 and replayed. It exposed two issues. Local death paused peer fire. Independently, bots attempting a straight path to elevated station decks became stuck. The supplied archives contain Rimehold terrain and spawn data but no Rimehold.nav. The existing graph route is retained where supplied. Test peer fire during local death and investigate a bounded jet approach for maps without a graph.

Peer fire now continues during the local respawn wait, with the downed player excluded from projectile and sight tests. On maps without an authored navigation graph the runner follows terrain, looks for launch points near raised goals and previews powered departures using the live movement integrator. The first approach tested too many arcs around the same tower. Sorting by travel distance and trying at most twelve candidate launch points reduced the cost. These are provisional native navigation decisions. The script still chooses the destination.

The bounded four-bot Rimehold run reached tick 46874, drew the five-player debrief and returned to four opponents on Continue. The rendered result showed two kills for Bot, one each for Bot 4 and Bot 2 and zero for Player and Bot 3. This establishes the roster and replay flow only. In this run the last flag pickup was at tick 7666. A separate position trace from before the search cap showed repeated approaches to raised station decks and the terrain above the underground Nexus. Investigate the supplied entrance markers and the actual collision surfaces.

The first collision search from both Rimehold entrance markers found the Great Hall floor roughly 21 metres below the Nexus. A search that requires a walkable point at Nexus height cannot reach that floor. Test a descent to the hall followed by the existing raised-objective jet approach. Keep graph-backed missions on the original navigation data.

The combined roster and compass build passed cargo fmt --check, strict Clippy, Objective-C syntax, 245 portable tests, 159 separate installer tests, release build and Git whitespace checks.

## PlayGui compass

Read the stock HudCompass path data directly from the supplied local installer. Rotate all 26 segments using the view yaw and the original PlayGui extent and colour. The portable test rejects truncation and nonfinite coordinates. The installer test checks endpoints and a quarter turn. Inspected the north-facing diagnostic render. The combined checks above cover these changes. See docs/hud-parity.md for remaining reference-frame comparisons.

## Hunters routes and repeated failed approaches

The fallback now reads the supplied Nexus entrance markers on missions without a graph. The bounded collision search distinguishes stacked floors and descends to open ground. The jet planner previews platform and lower-deck landings with the movement integrator. The two Rimehold entrance fixtures start with carried flags and verify score changes through the original collision script.

Also track failed travel per bot on missions without a graph. The native getPathDistance can now report a temporarily unreachable goal. The original task handles the response. See docs/hunters-ai-evidence.md for the provisional thresholds. In the four-opponent Rimehold run the final kill moved from tick 5769 to tick 46373. The full match reached both yard sales, a 12-flag pickup, the results at 46874 and replay. The 22 kills accounted for all the score. An exterior approach trace showed repeated collisions at the entrance walls.

A release probe advanced 3750 moves (120 seconds) on all 12 individual maps with four opponents, opened and closed the score panel and checked that the scripted simulation and roster remained active. Rasp emitted no notices during that interval. A desktop smoke reached the Dust to Dust preview with four opponents.

Added a reverse search for exterior approaches. From the north side of the east entrance the route enters a lower corridor instead of trying to climb eight metres under the roof. A new fixture starts 44 metres outside the marker. The four-bot release run now shows Bot 4 returning three flags for six points at tick 9535 with no input from the player. Inspected the five-player results. Bot 4 won with seven points and one kill. Replay restored all four opponents. The second half still went quiet. Verify the outbound path after a return.

Longer release traces on Rasp and Escalade showed repeated movement around inventory locations. Rasp lacks a shipped navigation file. Escalade has one. The installed AIProcessBuyInventory requests the trigger centre and continues an in-progress purchase without repeating the initial distance check. AIFindClosestInventory uses the station transform. The temporary route rejection alone cannot resolve every case. Investigate actual trigger access and transitions on both maps. Keep the purchase decision in the installed script.

The exterior routing build passed formatting, strict Clippy, Objective-C syntax, 246 portable tests, 161 separate installer tests, release build and whitespace checks.

## PlayGui sensor callbacks

GameConnection::sensorPing, GameConnection::sensorJammed and SensorHud::update now run from the installed hud.cs. The warning hides the idle green backing while active. An in-memory script change confirms both visibility and tint are script-controlled. The sensor pulse now follows the original triangular bitmap phase with integer half-period. Compare the source clock and separate bar renderer against stock frames. The paired Dangerous Crossing release smoke connected both teams through input tick 100 and closed both clients. This tests local startup only.

Final sensor build passed cargo fmt --check, strict Clippy, Objective-C syntax, 247 portable tests, 161 separate installer tests, release build and diff checks.

## Hunters station routes and service

Fixed two observed reasons for stalled station visits. The native path query now accounts for blocked trigger approaches and short indoor links. Bot repair contact includes body width. Station choice, orders and purchases remain in the supplied TorqueScript. See docs/hunters-ai-evidence.md for the assumptions, map checks and the full Rimehold match. The short all-map test and separate Escalade and Rasp traces ran against the revised bot logic.

Verification for the Hunters changes passed formatting, strict Clippy, native syntax, 248 portable tests, 163 separate installer tests, the release build, check-hunters and whitespace checks. The release preview opened Dust to Dust with four opponents and was stopped after startup. This checks launching only.

## HUD and requested pause

Applied the stock status bar spans, warning thresholds, tint and pulse arithmetic documented in docs/hud-parity.md. Standalone CTF now submits both chat channels through the existing scripts. Numbered inline colour changes survive wrapping in ChatDlg and DebriefGui. Direct matches hide the preview's development labels and custom hints. The benchmark counter remains available on F.

Final checks passed cargo fmt --check, cargo clippy --all-targets -- -D warnings, Objective-C syntax, 249 portable and 163 separate installer tests, cargo build --release and git diff --check. Two local release CTF clients completed the Dangerous Crossing handshake and both reached tick 100. The four-bot Dust to Dust preview opened. Neither startup test verifies visual identity. A matched Windows reference is still needed for native control placement, timing and compositing. Bot navigation remains heuristic and the short map checks do not establish every route. Paused per user request. No TribesNext work started in this pass.

## Hunters weapon selection after resupply

Reproduced on Dust to Dust by ordering the heavy favourite through the station supply path. Five guns were carried but key 3 still selected the spawn disc and the other five keys and wheel returned no weapon. The Hunters control binding refreshed ammunition but kept the old slot list. Moved the existing CTF slot, ownership and energy pack refresh into the shared weapon controls and applied it before Hunters runs serverCmdSelectWeaponSlot or serverCmdCycleWeapon. Both modes retain their original TorqueScript decisions and mount timing.

The installer regression uses the same supply preparation and commit as a station, then changes from heavy to light. It checks all six keys against the new ordered inventory, advances the player until the second weapon is mounted and checks both wheel directions. It exercises the simulation directly without physical keyboard input.

Passed formatting, strict Clippy, native syntax, 249 portable tests, 164 separate installer tests, debug and release builds and whitespace checks. Other milestones remain paused.

## Original objective score window

Replaced the generic green frame on the lower-left Hunters and CTF counters with the profile's three-part bitmap. Implemented the original two-pass dividers and enabled scripted menu visibility. CTF now runs the original checkTeamLines and swapTeamLines for each side so the local team occupies the green top row. See docs/hud-parity.md for executable evidence and remaining comparisons.

Passed formatting, strict Clippy, native syntax, 249 portable tests, 165 separate installer tests, release build and whitespace checks. Inspected release panel pixels in Hunters and both CTF perspectives. The Dust to Dust four-bot preview opened and both local Dangerous Crossing clients connected through tick 100. Matched Windows frames are still needed to establish full visual parity. No original files, captures or extracted resources were staged.

## Compass clock and pack feedback

Removed the inherited clock bitmap and matched the stock HudClock countdown, alignment and opacity. A manual software composite initially missed the missing lower sensor arc reported on desktop. Reproduced it with NSBitmapImageRep, changed the clock to source-over and verified both arcs with the desktop draw code in offscreen 1× and 2× contexts. The Hunters pack key regression checks the original backpack artwork for shield, jammer and cloak and the additional jammer response on the dial. See docs/hud-parity.md for evidence and next comparisons.

Formatting, strict Clippy, native syntax, 250 portable tests, 166 separate local installer tests, debug and release builds and whitespace checks passed. Opened Dust to Dust Hunters with four bots. Matched Windows frames are still needed for exact pulse and placement comparisons.

## Hunters flag cloth

HuntersGame::initGameVars assigns skin targets to the flag datablocks. The original createDroppedFlag calls setTarget on the new item. The Hunters host previously returned -1 for every allocTarget and ignored setTarget. It now retains the skin names in allocation order and stores each dropped item's target. Metal selects the corresponding layer only for the cloth. The pole keeps its own material. Mounted flags and untargeted drops use the base model.

The installer’s base.hflag.png has zero alpha throughout but contains the red artwork in RGB. ImageIO returned black. A narrow reader handles the supplied unfiltered RGBA8 cloth images, retaining RGB and making the cloth opaque. The original files remain untouched. The new installer test exercises all four values via a scripted throw and substitutes a different skin in memory. An offscreen Metal check using the actual cloth vertices, decoded tiles and building shaders showed red, blue, yellow and green with the emblem intact. This check used even lighting. A matched original match view is still needed for lighting comparison.

Passed formatting, strict Clippy, native syntax, 250 portable tests, 167 separate installer tests, debug and release builds and whitespace checks. Dust to Dust opened with four bots and 119 textures.

## Original inventory selection

Replaced the temporary AppKit loadout table with a 640 by 480 shell composition from InventoryScreen, its scripts and supplied art. Added the strupr binding. The GUI interpreter host creates the two pages of tabs and editable name, links the original popup callbacks, and submits the resulting client favourite to serverCmdSetClientFav. The native window forwards inventory events separately from player input and plays the script-requested activation, hum and deactivation clips. The validated receipt selects armour even after an edit to the same slot. The saved data path, paired CTF restriction and next comparisons are in docs/hud-parity.md.

Passed cargo fmt --check, strict all-target Clippy, native syntax, 250 portable and 168 separate installer tests, debug and release builds and whitespace checks. The inventory_screen test covers all 20 selections, paging, editing, save and reload, popup cancellation, paired stock selection and sound transitions. hunters_station_weapon_keys edits the first tab through the GUI, commits a heavy purchase and verifies the Blaster in slot 1. A local AppKit probe on Dust to Dust opened the menu, clicked the eighth tab, changed slot 1 and closed with DONE. Inspected the menu and popup bitmaps. The app had no key window during automation, so focused mouse recapture remains unverified. The four-bot release preview opened. No installer files, generated previews, test harnesses or user settings staged.

## Inventory artwork and first-person framing

The Desktop screenshot could not be opened under macOS privacy controls. Reproduced defects with a local Dust to Dust AppKit probe. The supplied shell PNGs have a gAMA value of 0.22727. Drawing the shell images into their source RGB space preserves the authored colours. The inventory field now composites over its pane. The shared pane renderer uses the title atlas with mirrored ends and a separate centre above the gradient (base executable 0x4e96eb). Vertical tab frames keep the small end pieces at native size and flip the lower one (0x4f6470). The strip renderer skips marker rows and uses the solid join on the active favourite. The installer test covers colour, corners, mirrored frame edges and the active join.

Reduced pitch, moved all first-person models back and down and adjusted the plasma and missile launchers separately. In a 384 by 240 Metal viewport the twelve resting silhouettes reached 48–77 pixels above the bottom, previously 85–117. The Spinfusor went from 101 to 67, the mortar from 99 to 62 and the missile launcher from 117 to 70. A second render with recoil and motion stayed clear of centre. These are visual adjustments pending matched original footage. Flash and repair beam projection share the transform. World firing origins and third-person mounts are unchanged.

Inspected the AppKit inventory and dropdown bitmaps and verified opening, selecting favourite eight, changing slot one and queuing with DONE using isolated preferences. The probe lacked key-window focus. Check mouse recapture in a focused window and compare the rendered menu with a directly attached screenshot.

Passed formatting, strict all-target Clippy, native C and Objective-C syntax checks, 250 portable tests, 168 separate installer tests, debug and release builds and whitespace checks.

## Inventory panel edge

The attached Juggernaut Deployer screenshot showed two square projections and a staircase on the equipment panel. The earlier interpretation of the frame textures was wrong. The 254 by 9 gradient contains its own rounded corner in the first eight rows. The separate 8 by 8 image is solid. Preserve those corner rows, mirror them at the bottom and repeat the final straight row through the centre. Removed the unused solid tile from resource selection. The installer regression checks the corner and every middle row just beyond the tabs. Inspected the rendered ninth favourite with the first weapon menu open and closed. Input and script behaviour are unchanged.

Verified with 250 portable and 168 installer tests, formatting, strict Clippy, native syntax, debug and release builds and whitespace checks. The mirrored corner comparison checks RGB because the underlying pane opacity differs.

## Remember offline inventory orders

SAVE already exported the named presets, but the selected tab and current equipment were missing from the file and the simulation started with its default queue. Store the last submitted setClientFav line with its zero-based tab in a current row of favourites.tsv on SAVE and normal menu close. Forced dismissal skips the write. Older numbered rows still load. The original loadFavorite script selects the correct page and rebuilds controls, and the server scripts revalidate the order for the new team. Queue the resulting client after mode startup so the next station can issue it immediately. Named favourites change only on SAVE. Paired CTF still uses stock indices and leaves local preferences alone.

Two isolated AppKit launches on Dust to Dust with four bots verified that a change to Blaster in Juggernaut Offense survived DONE and a process restart. Slot eight was queued before clicking and the two menu PNGs were byte-identical. The installer tests cover the second page, legacy preferences, preset preservation, paired isolation and a station issuing restored heavy armour and Blaster before the menu opens. No user preferences or installer resources changed.

Passed formatting, strict all-target Clippy, native syntax, 250 portable and 168 separate installer tests, debug and release builds and whitespace checks.

## Tree transparency

The black polygons around the orange branches reproduce on xorg5.dts. Static meshes had enabled Metal cutouts only for names beginning with borg. Read the parallel DTS material flag words following the names and pass the cutout marker for ordinary translucent materials. The static path preserves the channel used for generator animation even on non-moving parts. The Archipelago generator test caught a collision between that channel and the cutout marker on damage decals during development.

Compared the old and new marker on the same xorg5 model in the Metal building pipeline. The black faces disappeared, with the trunk and leaves intact. The local comparison is in ignored target/tree-before-after.png. Also rendered the four Dust to Dust models, deciduous and burnt trees. The installer test foliage_cutouts checks the a7branch1, porg2 and leafydome alpha channels, opaque cactus and the two material types on borg17. This uses the existing alpha threshold, with no changes to gameplay or the original files. Future comparisons can check thin foliage coverage at long range.

Passed 250 portable and 169 separate installer tests, the extended foliage check, formatting, strict Clippy, native syntax, debug and release builds and whitespace checks.

## Interior crate collision

Interpreted the walk-through boxes as the stackable TSStatic models. Agents of Fortune has sixteen. The previous viewer grouped them with plants after Simulation::new. All thirteen stackable models in the local installer have a twelve-triangle collision detail. Read these with the existing fixture decoder and apply the mission scale, rotation and translation. Insert the resulting static faces after the repeating terrain and before the structures. Keep their render detail out of the simulation and group the visible boxes with buildings for the B and V switches.

The installer test checks the Agents of Fortune crate count and exercises a rotated stackable3m side, landing and static versus interior mask queries without rendering. A separate local movement probe with interiors and stations loaded held walk for 90 updates of 32 ms. Three clear same-level approaches stopped 1.610 units from the centre, including two rotated boxes. Four candidate starts had no floor and four crossings were on lower floors. One start was obstructed. No manual playthrough. Compare the smaller props on Underhill and Fracas if further clipping is reported.

Passed 250 portable and 170 separate installer tests, formatting, strict all-target Clippy, native syntax, debug and release builds and whitespace checks.

## Close combat performance pass

A release sample with four Hunters bots on Agents of Fortune showed substantial time in Triangle::nearest, World::obstructed, cast_face and resolve. These paths are shared by firing, visibility and predicted bot jumps. Each grid entry now records vertical bounds so queries can skip triangles on other floors without fetching them. This costs eight extra bytes per grid reference. Kept the original closest-hit cell order after the exhaustive comparison caught a different surface normal at a shared edge when testing row clipping. Reject plane intersections clearly beyond the triangle bounds before computing nearest points. No change to the movement timestep, bot cadence, script execution or hit tolerance. Kept an exhaustive scan for comparison in tests, including closest face identity, and added stacked floor and ceiling checks.

Measured 5,000 calls per map to Simulation::advance at 32 ms input intervals in an optimised standalone harness with a stationary player, four bots and the installed mission geometry. Recorded nearest actor distance from the player eye after each call. The sample excludes AppKit, sound playback and GPU rendering. An initial per-sphere bounding check improved average time but worsened peak time. Dropped it in favour of the grid height check.

Final consecutive before/after runs with no concurrent tests. On Agents of Fortune mean update time fell from 1.046 to 0.410 ms, p99 from 10.760 to 2.924 ms and worst from 45.137 to 14.419 ms. Dust to Dust mean fell from 1.038 to 0.471 ms, p99 from 6.417 to 3.381 ms and worst from 19.276 to 6.121 ms. Within 20 m, worst fell from 8.409 to 2.822 ms over 372 updates and from 7.029 to 3.581 ms over 1,459 respectively. All 10,000 distance samples matched to 0.1 m. The longest spikes occurred beyond 20 m. The reported desktop freeze is not proven resolved. Next profile live audio and rendering if still noticeable.

Passed formatting, strict all-target Clippy, native syntax check, 251 portable and 170 separate installer tests, debug and release builds and whitespace checks.

## 2026-12-22 — Offline recording camera playback

Run `target/release/tribes play "/path/to/demo.rec"` from the worktree root. Supply the installed map name after the path for renamed files or ambiguous matches. The first dot-separated filename component that matches an installed mission supplies the default. Space pauses or resumes, left/right seek five seconds, R restarts, Esc exits. `target/release/tribes inspect-rec FILE` reports counts and move duration without starting the renderer.

The supplied Surreal file has a length-prefixed Tribes2 Recording signature, little-endian version 4 and protocol 51, a 92,327-byte snapshot after the 30-byte header and a raw DEFLATE stream at byte 92,357. All 8,756,692 inflated bytes frame as little-endian 12-bit byte lengths with four high type bits. Found 16,204 server packets, 16,362 empty markers, 31,109 64-byte moves and 16,203 8-byte FOV blocks. Playback uses the 995.488 s move clock. The header word at byte 22 is 997958, so exact wall timing remains open.

For the observed ordinary packets the existing effects and view readers start from the move cursor at bit 35. Exclude other envelopes. The first cursor is 108862. Treating 108863 as move zero aligns player correction angles with the accumulated signed 16-bit deltas at offsets 12 and 16 in units of a turn / 65536. Both cursor values also appear consecutively in the snapshot. Relative to the end of the correction ghost ID, observed player XYZ starts at bit 70, pitch at 266 and heading at 330. Ghost zero uses XYZ at 64, pitch at 160 and heading at 192. Class selection and initial cursor inference need verification on other demos. The track retains 14,076 distinct position keys including 3,764 corrections. It interpolates short gaps, holds across long gaps and cuts on large jumps. The player eye height uses the light armour rig. The camera ghost uses its own position.

The supplied file name and terrain samples both identify Surreal. Use the mission scenery without starting a round. The base bundle lacks textures/lava/tlite1t.png so substitute its tlite6.png only when the requested lamp is missing. Inspected temporary Metal framebuffer captures at 0.37, 300 and 700 seconds, with 110°, 110° and 22° FOV. Injected key events in a local test executable confirmed pause, forward and backward seeking, restart at end and R. The recording, captures and probes remain outside Git.

Next decode the snapshot for mission and object class identities and follow the incremental ghost creation, update and removal records. This pass does not reproduce dynamic players, weapons, events, HUD or recorded audio. No network connection or playback of embedded script commands. Only this one demo has been checked against the inferred layouts.

Passed formatting, strict all-target Clippy, Objective-C syntax checks, 254 portable and 170 separate local installer tests, debug and release builds and whitespace checks.

## 2026-12-22 — Recorded players and trigger feedback

The base client reads player movement at 5db677–5db9a4. Its connection point reader at 588cf0 selects 16, 18 or 20 bits per coordinate from 79252c or uses three absolute floats. Compressed coordinates are sign followed by magnitude relative to the connection point, scaled by the 0.01 value at 79c408. Optional speed uses 13 bits and direction uses 11+10 (43c260). Two 6-bit head angles, 7-bit body heading, a Move, warp flag and 5-bit energy follow. The supplied file has repeated matching fields in the camera packets and spatially coherent world positions.

This is a partial reader. Scan after the control fields for the common movement prefix and validate centred head rotation, ordinary movement inputs and warp bit. Link each candidate to at most one nearby prior observation within eight ticks. Only matched segments render. There are 196,948 such segments in the Surreal recording. Nearest-neighbour matching can lose players, swap identities at crossings or accept spurious updates. The viewer prioritises nearby players in front of the camera within its 12-model limit. Animation uses distance travelled. Heading wraps at the short arc. Seeking uses the same precomputed intervals and trigger edges.

Byte 57 in the local 64-byte Move and trigger zero in remote Moves give fire input. There are 179 local rising edges. Reuse the existing Disc muzzle flash fade for each observed press. All actors currently use light armour and an idle Spinfusor. These pulses indicate input only. Held fire, ammunition, projectile creation, hits, effects and sound require additional server data. No AI players or local gameplay simulation drive this replay.

In the temporary Metal test viewer checked a remote player at 44.14 s, then another player and local muzzle flash at 92.78 s. Pause, seek and restart checks passed. Next identify ghost creation, update and deletion boundaries and the snapshot datablock table to recover stable identities, loadouts and projectile events.

Passed formatting, strict all-target Clippy, Objective-C syntax check, 256 portable tests, 170 separate local installer tests, debug and release builds and whitespace checks.

## 2026-12-22 — First-person replay firing

The original preview froze the weapon at idle and pulsed a muzzle sprite on each local trigger edge. Zoom hid the model and flash entirely at the first press. Retain trigger zero on every Move and precompute a separate Combat instance using the installed Spinfusor image graph, onFire binding, launcher animation, and existing projectile and collision code. This preview uses 32 ms camera samples, estimated velocity and the static map. It assumes available ammunition and a living shooter while controlling a player. Reset on observer changes or large jumps. No preview damage feeds back into the recorded camera or other players.

N starts playback just before the next reconstructed shot. Verified the key in a temporary viewer. Metal captures show a zoomed projectile at 27.93 and 28.08 s and the unzoomed flash, recoil and departing disc at 44.25 and 44.40 s. The native audio player reported voice 3 playing on the second shot. In the supplied demo, 179 trigger edges plus held input yielded 196 reconstructed launches, 42 zoomed. All 196 had a sound slot. Server event counts remain unknown. Equipment, ammo, actual projectile events, hits and remote weapon fire still need snapshot and incremental object decoding.

Added a portable interpolation test and an installer test for held fire, script-backed launch, reload, seeking, observer reset and simulation isolation.

Passed formatting, strict all-target Clippy, native syntax, 257 portable tests, 171 separate installer tests, debug and release builds and whitespace checks.

## 2026-12-22 — Recorded weapon changes and death animations

Added decoding for the common slot-zero ShapeBase image update. Base client 5ef523–5ef878 reads the slot presence, image and flags. 5ef5ba calls 436d10 for an 11-bit datablock index. The control path ends before the remote movement fields. Require a matching control ghost from a preceding correction for local changes. For other players, associate a mount with its following position and carry it forward on the matched track. Unrecognised or missing changes can leave the previous model in place. The default until a recognised mount remains a Spinfusor.

Candidate IDs in this v4/protocol 51 demo follow the supplied weapons.cs execution order. The first six weapon image declarations are spaced at offsets 16, 47, 87, 116, 159 and 177 among weapon datablocks. The corresponding IDs are 250, 281, 321, 350, 393 and 411. Later candidates include 466, 505 and 526. This is a provisional wire mapping for this content set. Check the initial snapshot before generalising to mods or other versions.

The local track shows 414 changes among Blaster, Chaingun, Spinfusor, Grenade Launcher, Sniper Rifle and Shocklance. These are equipment observations. Fire still comes from recorded held input through the installed image graph and script callbacks. Reconstruct beams and tracer segments alongside projectile effects. Assume available energy and ammo and an energy pack for the rifle callback until the actual inventory is known. Estimated shots interact with static geometry. Remote players use mounted ready poses and trigger flashes.

The damage reader at 5ef17b–5ef255 supplies damage, state and direction. The player action update at 5db367–5db489 supplies an eight-bit action and thread flags. Recognise the common full damage, disabled, disarmed and death-action layout adjacent to a matching movement update. Retain its start tick across the tracked body and use the existing non-looping death clip sampler. Missing packets alone never trigger death. Observed action IDs 15–29 overlap across character models. Select an approximate death1–death11 clip using the provisional light rig. Stable identity, other update variants and exact clip mapping remain open. Counted 135 linked sequences in this demo, which can differ from the match kill count.

Temporary Metal viewer checks on the supplied file showed a scoped rifle beam at 27.94 s, Shocklance at 44.26 s, the visible player alive at 47.71 s and in death poses at 47.91 and 48.29 s, followed by a Spinfusor at 81.39 s. Added synthetic control-ID, image, truncation and death tests plus installed rifle, lance, chaingun and rewind checks. No recording, extracted content or probes staged.

Passed formatting, strict all-target Clippy, native syntax check, 259 portable and 171 separate installer tests, debug and release builds and whitespace checks.

## 2026-12-22 — Protocol 48 Katabatic recording

Reproduced the header rejection on the supplied TWL Katabatic demo. Both examples are v4. Protocol 48 carries a little-endian u32 timestamp before each block header, including empty markers. The 98,113-byte snapshot precedes raw DEFLATE. All 6,888,555 inflated bytes parsed into 14,491 packets, 31,802 markers, 56,269 moves and 14,491 FOV blocks. Timestamps allow ties and never decrease. Move timestamps run from 29 to 1,800,605 ms in exact 32 ms steps. Keep the move clock for playback. Protocol 51 remains untimestamped.

In the Katabatic snapshot, byte 70427 plus five bits starts the sequence 12350, 12358, 12350, 1 following a 10.0f marker. In Surreal the same group at byte 80145 plus one bit reads 108862, 108863, 108862, 1. Locate the group dynamically with acknowledgement and pending-queue bounds. The first Katabatic packet acknowledges 12354. Using 12358 as move zero aligned 3,442 of 3,443 nearby correction heading differences within 0.0001 radians. First acknowledgement plus one only matched 1,380. If no validated snapshot group exists, retain the previous fallback.

Resolve map names from match-title words after checking dotted components. Use the observed protocol 48 weapon indices 465, 504 and 525 for mortar, missile launcher and Shocklance. Carry the existing script-driven mortar phases into Metal replay. Weapon IDs are provisional for these two data sets. Unrecognised protocols are rejected with the actual number. The packet and actor limitations above still apply.

Metal probes checked Katabatic at the opening, 0:44, 1:17 (mortar recoil), 15:00 and 29:55. Checked pause, both seek directions, restart and Surreal regression playback. Tests cover timestamp order, truncation, move alignment, eight possible bit phases, weapon maps and filename detection. Original recordings and probes stay outside Git.

Passed formatting, strict all-target Clippy, native syntax, 263 portable tests, 171 separate local installer tests, debug and release builds and whitespace checks.

### Remote player replay smoothing trial (uncommitted by request)

Use each track's previous displacement to score plausible matches at crossings. Smooth position and shortest-arc yaw with symmetric quadratic transitions up to two ticks (64 ms) either side of an update, limited to 35 cm displacement at the key. The correction depends only on replay time, so pausing or seeking cannot drag a player along from an earlier frame. No extrapolation past the final key. Camera and live simulation unchanged.

A local probe sampled rendered actor positions every 16 ms and measured changes between consecutive velocity vectors using nearest neighbours within 2.5 m. The 99th percentile fell from 43.66 to 21.88 m/s on Katabatic and 65.39 to 39.01 on Surreal. The 95th percentile rose from 2.25 to 3.12 on Katabatic and fell from 15.13 to 6.04 on Surreal. Rounding spreads changes across more frames. This proxy can mix nearby players. Surreal now links 197099 segments and 134 death sequences, previously 197120 and 135. Katabatic links 13798 segments. Discarded a stricter cutoff that caused more gaps. Next verify ghost identities to resolve lost or swapped tracks.

Added stop, rewind and crossing coverage. Temporary Metal probes completed playback, pause, seeking and restart on both files.

Passed formatting, strict all-target Clippy, native syntax, 265 portable and 171 local installer tests, debug and release builds and whitespace checks.

### Recorded armour, mounted equipment, stations and positional audio

The common full Player ghost has a nine-bit 0x132 prefix and an eleven-bit PlayerData index. The first image slot starts 62 bits after the prefix. Movement points follow at offsets 159 or 137 from that slot for supported layouts. The script declaration order including footprint decals matches light 187/192/196, medium 189/193/198 and heavy 191/194/200. Pack image offsets follow the supplied pack.cs order from 686 in protocol 48 and 693 in protocol 51. Supported models include ammo, cloak, energy, repair and shield. Use an exclusive weapon capacity from the armour scripts only when the class is missing. Other unknown suits default to light.

Track a short-lived equipment cache keyed by the eight bits before the ghost header. The prefix agreed across 112 of 140 nearby initial-to-movement pairs checked in Katabatic and 52 of 59 in Surreal. This is only an association hint. Full variable-width IDs and object lifetimes remain unresolved. Mismatches, unrecognised image removals and long gaps can still show stale or missing equipment. Movement audit at 16 ms intervals gave 99th percentile velocity changes of 21.88 and 38.56 m/s respectively. The renderer still limits visible actors to twelve.

Control pack changes feed the preview recharge state. Katabatic packet 168 reports control ghost 93 changing to PlayerData 200 and energy image 692. Known armour changes adjust camera height. Sample the recorded trajectory against fixed pads and run the existing station scripts on an isolated visitor and preview combat state. Save the pose, FX, activation sound and unarmed state by tick. The cache caps FX at one million vertices. Remote station sessions, deployables and actual recorded power outages are unresolved.

Metal probes showed station 7 in Katabatic at 20.58 s and station 2 in Surreal at 7.38 s. Each had 372 effect vertices and the weapon lowered. Five and six station activations respectively. Sampled heavy armour with shield at 25.23 s on Katabatic and energy at 38.06 s on Surreal. Across visible whole-tick actor samples the renderer produced 809 medium and 8040 heavy on Katabatic and 9886 medium and 30325 heavy on Surreal. Pack models appeared on 18471 and 114357 samples respectively. Checked pause, seek and restart.

Remote trigger edges play separate weapon voices with the live distance curve and stereo pan. Simultaneous reports of the same weapon share a voice. Local projectile flight and impact audio follows the reconstructed flight. Native probes confirmed playback at pans -0.718 and +0.277 on Katabatic and +0.928 and -0.472 on Surreal, plus active flight and impact voices in both. This is positional stereo. No recorded sound stream, verified remote projectiles or acoustic occlusion. All temporary probes and recordings remain outside Git.

Passed cargo fmt --check, strict all-target Clippy, Objective-C syntax checks, 268 portable tests, 171 separate local installer tests, debug and release builds and git diff --check.

### Distant shots and ambient replay sound

The previous replay mixed remote reports only from the twelve displayed actors and cut them off at the end of each AudioDescription. Both demos use 20–100 m for Disc and Mortar, 10–60 m for Rifle. The old Surreal scan counted 934 silent visible firing edges at or beyond 100 m. Keep the existing live curve. In replays use the larger of its gain and an inverse-distance tail based on the profile's minimum distance, fading the latter out from twice to four times the authored maximum. This extra range is a listening adjustment, unverified against the original mixer. Trigger edges now persist in a separate timeline regardless of visibility or a subsequent gap. Simultaneous reports of one weapon still share a voice. Remote firing is estimated from trigger input and does not capture every automatic shot.

Reuse the live presentation code for generator hum, mission emitters, room and water mixing, footsteps and movement loops. Use a short vertical contact probe and the supplied surface and depth mappings without changing the recorded path. Movement input bytes 59 and 60 correspond to jump/ski and jet triggers. Nearby actors generate footfalls on estimated stride crossings using the supplied footstep AudioDescriptions. The loudest qualifying step plays per tick. Footfall distances and contacts are approximate. Generator destruction is not decoded, and intermittent ambient clips follow elapsed playback time rather than an exact recorded schedule.

Temporary native probes verified an active Katabatic generator, room loop and local footstep at the opening. At 0:13 one outdoor source was active on Katabatic and five sources on Surreal. Pausing silenced them, resuming restored them and restarting Katabatic restored its indoor mix. Surreal has no generator placements. Checked remote steps at tick 122 on Katabatic (pan -0.732) and 81 on Surreal (+0.598). The Katabatic mortar at tick 30809 played at gain 0.059 and the Surreal disc at tick 514 at gain 0.037. These checks inspect the audio players and their gain and pan, without a subjective loudness comparison. No recordings, assets or probes are staged.

Passed cargo fmt --check, strict all-target Clippy, Objective-C syntax checks, 271 portable tests, 171 separate installer tests, debug and release builds and git diff --check.

## 2026-12-23 — Recording weapon changes and equipment damage

Read the installed weapon image's activation sound before replay moves the newly mounted image to Ready. Follow zero-time transitions for images such as the disc, which uses blaster_activate. Deduplicate the short event window by mount tick. The two supplied demos produced 48 switch events in Katabatic and 413 in Surreal. Temporary Metal probes confirmed audio players started for the mortar at 72.13 seconds in Katabatic and for the chaingun, rifle and shocklance in Surreal.

Load CTF collision and models when available and run station service, projectile impacts and power callbacks together on the recorded path. Retain damage across life changes. Share grid snapshots until the next change and select lights, wrecks, alarms, poses and muted fixtures by replay tick. Recorded mounts take precedence over station remount guesses. The static scene remains a fallback. A synthetic installer test covers generator damage, destruction, blast audio, respawn and rewind.

Katabatic tick 2477 destroys pad 16 and disables pad 17. Tick 2565 destroys pad 17. Metal completed frames with 0, 1, 2 and then 0 wrecks on rewind. At the two pads, both hums and lights turned off after the first hit and returned on rewind to tick 2475. Other emitters stayed audible. Surreal had no reconstructed station wrecks. Neither demo showed a reconstructed generator destruction. These are local estimates from camera aim, input and the installed scripts. Remote trajectories, repairs and server damage still need authoritative ghost data. No recordings, installers or test probes are included.

Passed formatting, strict all-target Clippy, Objective-C syntax checks, 271 portable tests, 172 separate installer tests, debug and release builds and git diff --check.

## 2026-12-23 — Automatic recovery of incomplete recordings

The original Riverdance v4 protocol 48 file has 6,291,456 bytes of raw DEFLATE data without a stream terminator. Its last decompressed block contains 142 bytes including the timestamp and header, with a declared 266-byte packet payload. The first two packet bits are 11 instead of 01 throughout. Both variants use the observed one-byte acknowledgement and bit 35 payload offset. Accept either value of bit 1 for these replay packets.

Only recording reads can use the bounded partial output when zlib runs out of input with space remaining. Ignore the unfinished last block and require at least one complete move, camera correction and FOV for recovery. Keep archive extraction strict. Both play and inspect-rec warn and report the usable duration without writing a file. The missing final 10.8 seconds cannot be recreated from the file. Corrupt DEFLATE blocks, oversized output, complete streams with broken framing and trailing data still fail.

Opened the original Riverdance in the release Metal viewer. A temporary comparison matched all 57,677 frames, 524 mounts, movement audio inputs and counts of remote segments and deaths with the separately recovered copy. The original yielded 57,676 moves, 26,203 packets and 9,855 corrections over 1845.632 seconds. Release inspect-rec retained the prior counts on intact Katabatic and Surreal without warnings. Synthetic tests cut the final move at every byte in both supported protocols. No recordings or probes included.

Passed 273 portable and 172 separate installer tests, cargo fmt --check, strict all-target Clippy, Clang syntax and warning checks on native/inflate.c, debug and release builds and git diff --check.

## 2026-12-23 — Local V menu in matches and recordings

The desktop voice host reads moveMap's activateChatMenuHud binding from controlDefaults.cs and runs voiceBinds.cs with startChatMenu, addChat and endChatMenu. The interpreter runs installChatItem to register tagged commands, and setChatMenu to construct the GUI text controls. The cached pages use the ChatMenuHud origin, GuiVMenuProfile window tiles, original menu and command fonts and colours. Keyboard events run issueChatCmd and serverCmdCannedChat on selection. The local host uses the supplied Male1 audio bank for radio and character calls. It leaves animation, AI orders, chat history and peer transmission for later. Opening the menu during a recording is interactive. Historical radio commands still need decoding from packets.

Verified all 22 pages and 148 command entries against the local installer. Male1 bas.clear has 33 complete IMA blocks followed by a single byte with a nibble-based fact count. Decode the complete samples in this case and continue rejecting invalid lengths. A release probe exercised VGS, VGW, VGCG, VVY, VVT, VBC and VSAF. Temporary Metal tests in DustToDust Hunters and the Surreal and Katabatic viewers verified visible menu transitions, AVAudioPlayer starts, Escape and invalid-key cancellation. The replay stayed paused at 15 seconds through Need and Repair navigation using N and R. No assets or probes are included.

Passed formatting, strict all-target Clippy, Clang Objective-C checks, 273 portable tests, 173 separate installer tests, debug and release builds and git diff --check.

## 2026-12-23 — Historical radio in .rec playback

The stock executable at file offset 0x354bdc contains 256 little-endian frequencies. The replay loader reads this static table directly from the base installer. The Huffman builder adds one per symbol and one more for ASCII alphanumerics. Equal weights keep the earlier slot. A parent replaces the lower slot and the last active entry fills the other. Confirmed the tree by decoding tag names, voice banks and full message strings with their ~w clip names across both protocols.

Protocol 48 snapshots list explicit 16-bit string handles. Protocol 51 enumerates 1024 optional slots and uses 10-bit references. Find the unaligned argument count and CannedChatMessage tag, then validate the sender field, template, name reference, payload, keys, voice and pitch. Two Katabatic names are absent from the initial table. Their sender IDs and voice tags still resolve. Run the installed clientCmdCannedChatMessage and clientCmdChatMessage callbacks with the recovered data, including alxSourcef pitch. Retain extra voice banks only for playback. Fem4 def.carrier has a three-byte incomplete IMA block after complete audio, accepted using the stock nibble count convention.

Schedule at the number of local moves preceding the packet, on 32 ms boundaries. Deliver events crossed by a continuous render step once. Pause and discontinuous seeks silence channels and do not replay skipped messages. Per-sender audio channels are separate from manual V menu playback. Verified through temporary native probes that the first voice started, pausing silenced it, rewind and normal playback started it again, and two senders were simultaneously active on each map.

- Riverdance had 166 calls, 20 pitched. Fem2 Hi at tick 294, 9.408 s, pitch 1.125. Overlap at 41683.
- Katabatic had 557 calls, 25 pitched. Derm3 Cover our flag carrier at tick 1027, 32.864 s. Target their flag and Thanks overlapped at 8108.
- Surreal had 150 calls, 46 pitched. Derm2 Yes at tick 421, 13.472 s, pitch 1.125. Overlap at 29895.

These are observed packet arrivals. Full event ordering, retransmissions, dynamic tag assignment and non-radio 3D calls remain unverified. The native mix carries up to eight radio calls per draw. The standalone inspect-rec path remains installer-independent. No probes or recorded data are included.

Passed 274 portable tests, 174 separate installer tests, formatting, strict all-target Clippy, Objective-C syntax and warning checks, debug and release builds and git diff --check.

## 2026-12-23 — Team arrows in matches and recordings

Use the first navHud marker image, playerEyeZOffset and distance scaling settings from playgui.gui. Execute the sensor colour loop from DefaultGame::missionLoadDone with the existing CTF host. Use the stock colour assignments for same and opposing groups. Metal projects a screen-sized alpha cutout at model depth. This replaces the always-on remote health bars. Skip the local body, dead bodies and unknown replay affiliations. Sensor detection, exact distance scaling and the original acquired-target health panel still need comparison.

The v4 initial target tables start at snapshot bits 578390 (Riverdance), 585736 (Katabatic) and 663028 (Surreal). Locate candidates after a cleared span and walk all slots 32 through 511 including scenery and holes. Protocol 48 uses optional 16-bit tags, protocol 51 uses inline strings with the installed codebook. For player rows the second optional word agrees with the viewer's team across the observed rosters. The common initial player header carries a nine-bit target at bit 22. Both 0x1ac0 and 0x1bc0 tails occur on these recordings. The snapshot gives initial affiliation only. Missing initial ghosts, transfers, replacements, reused slots and motion association at crossings still need a fuller event decoder.

Temporary Metal probes checked the three recordings and a live Hunters match. A controlled pair of opposing actors in front of the camera gave 2448 green and 2448 red pixels in 12 frames, with the triangles narrowing downwards. No probes, recordings or game assets are tracked.

Sampling every move tick, living replay actor observations (unknown, enemy, friendly) were Riverdance (252427, 52861, 98103), Katabatic (35330, 17356, 13202) and Surreal (193465, 82829, 86777). These include offscreen actors and measure coverage, not accuracy. Radio counts remained 166, 557 and 150. Passed 275 portable and 175 local installer tests, formatting, strict all-target Clippy, Objective-C warning and syntax checks, debug and release builds and git diff --check.

## 2026-12-23 — Recorded communications and larger IFF arrows

Reused the stock ChatDlg and ChatHud rendering, wrapping, paging, colour palette and addMessageHudLine history. Execute the opening preference branch of chatMenuHud.cs so clientCmdCannedChatMessage includes the original default key sequence. Local V commands that emit a scripted message now feed this log in matches and playback. Voice previews remain local. Purely spatial calls without text do not add a line.

Recognise seven-argument ChatMessage and eight-argument CannedChatMessage events in the same packet pass. The typed event has sender, voice tag, pitch, template, player name tag and text. Decode the stock team and global template colour bytes before passing the packet to clientCmdChatMessage. Keep recorded text as data and strip audio suffixes from typed messages. Rewind rebuilds the visible history up to the configured log limit. Repeated paused frames do not redeliver events. Dynamically reassigned tags and custom message formats remain incomplete. Unresolved names use the sender number.

Counted 166 radio calls and 272 total lines in Riverdance, 557 and 959 in Katabatic, and 150 and 383 in Surreal. Temporary Metal checks exercised all three recordings, live Hunters, local VVY, pause, rewind and resizing. Inspected the rendered chat bitmaps for names, key sequences and channel colours. Moved the FPS counter to the top centre. Applied a readability adjustment of 1.8× to red and 1.4× to green marker dimensions. In the controlled 12-frame scene red coverage rose from 2448 to 8196 pixels and green from 2448 to 4680. This only changes size. Unresolved replay targets still lack arrows.

Passed 275 portable and 175 separate local installer tests, formatting, strict Clippy, native warning and syntax checks, debug and release builds and git diff --check.

## 2026-12-23 — Replay enemy arrows and portable inventory stations

Short remote movement updates lacked the identity needed to colour many markers. Seed the tracker from validated opening Player ghosts with full float positions, including the 0x18c0 tail. Associate the six common high bits of packet identity hints with nearby, recently observed targets. Keep separate observations for each hint. Expire matches after 64 moves, clear dead contacts and refuse distant reuse. Team colours still come from the recording's target table. This is partial tracking. Crossings, late joins and target changes can leave missing or incorrect markers.

In one-second Metal samples over the first 160 seconds, Riverdance showed red pixels in 29 frames starting at 64 seconds, Katabatic in 9 starting at 31 seconds and Surreal in 97 starting at 17 seconds. The earlier Surreal run with looser matching produced more markers but could carry affiliations between unrelated actors.

The deployed inventory StaticShape and its pack image occur as consecutive datablocks, 1040/1041 for the timestamped layout and 1058/1059 for compact. Check the class, target, transform flag, upright quaternion and unit scale. Index observed placements by move and target, coalesce scope resends and retire replaced shapes. Reuse the existing station model and deployment clip. Counted 32 placements on Riverdance, 19 on Katabatic and 33 on Surreal. First observations at moves 1856, 585 and 419 respectively can be later than deployment. Direct deletion and service events remain unresolved, so stations may persist until slot reuse. Live gameplay is unchanged.

A temporary Metal probe paused Surreal and independently toggled each draw path. At 17 seconds removing enemy arrows changed 333 pixels. At 487.68 seconds hiding deployed stations changed 4,499 pixels. Restoring each layer reversed the same number of pixels. The stationary controls had zero differences. Probes and recordings remain outside Git.

Passed 277 regular tests, 175 separate local installer tests, formatting, strict Clippy, native warning and syntax checks, debug and release builds and git diff --check.

## 2026-12-23 — Replay FPS toggle

The replay key handler returned before reaching the live F binding. Route F through the existing Metal benchmark toggle after voice menu handling, ignore repeats and list it in the replay title and terminal help. A temporary native probe sent F key events during Surreal playback and while paused. Verified uncapped draws, disabled display sync, ignored key repeat, restored sync and 60 FPS, and preserved the replay clock while paused.

Passed 277 regular tests and 175 local installer tests, formatting, strict Clippy, native syntax and warning checks, debug and release builds and git diff --check.

## 2026-12-24 — Recorded portable station audio

Live play already uses the installed deployment notice and FieldDeploy paths. Replay now recognises four-argument ServerMessage commands carrying MsgDeployFailed, a colour-coded template and an audio tag. Resolve snapshot handles and the protocol 48 definitions immediately preceding the command. Retain the three validated handles for repeated attempts. The installed client message callbacks handle substitution, the HUD line, sound selection and duration limits. No path from the recording is opened directly.

Use the original InventoryDeployableImage deploySound profile for the closest audible new station, including its AudioClose3d range and volume. Trigger only across a continuous forward replay interval. Duplicated initial updates keep their original start tick. An object first entering network scope may be older than its first update. The next improvement is decoding the serverPlay3D event independently. Dynamic string definitions from earlier packets that were never validated, replacements and nonstandard message layouts remain incomplete.

Riverdance move 2624 (83.968 seconds) defines handles 938, 950 and 934 for the failure, nearby inventory interference message and misc.error.wav. Move 2884 (92.288 seconds) contains MsgTeamDeploySuccess and station target 99. A temporary native playback probe confirmed both audio players reported playing. Repeated frames and direct seeks stayed silent. Crossing the placement again after rewind fired once. The recording yielded 273 chat lines and 166 radio calls. Added installer coverage for both protocols, truncated messages and repeated attempts.

Passed 277 regular tests, 176 local installer tests, formatting, strict Clippy, native syntax and warning checks, debug and release builds and git diff --check.

## 2026-12-24 — Recorded portable station visits

Replay had always passed an empty service time to the deployed inventory model. Reconstruct visits at the move rate from the recorder's non-spectator frames and living remote movement segments, including actors outside the twelve display slots. Run the original opening trigger and service callbacks in a separate simulation. Cache accepted visit intervals and sweep start ticks. The original Activate1 keys now interpolate at render time. Play the getSound profile with its scripted 3D falloff and pan once on entry. Deployment, portable activation and fixed pad sounds remain independent. Direct seeks skip audio and restore the pose from the selected tick.

The playback contact estimate uses each armour's horizontal half-diagonal for uncertain rotation, the closest overlapping trigger and the movement tracker's gap tolerance. Single observations that never reach the service sweep are discarded. Station ownership, damage and deletion are incomplete, so reconstructed overlaps can trigger an incorrect visit or miss one. This does not apply station purchases to the recording. Live play retains its previous collision radius.

Riverdance first-person service starts at move 2976 (95.232 seconds). An independent remote contact at move 10241 (327.712 seconds) produced gain 0.67 and pan -0.15 from the recorder's position. A temporary camera near that station confirmed a 16,959-pixel change between active and idle poses at move 10260. Native probes confirmed the activation voice played. Added an installer regression covering deployment delay, scope resends, other players, spectator exclusion, short gaps, departure, re-entry and seeking.

Verified Riverdance moves 2995 and 15102 with active versus idle frame comparisons. Passed 277 regular tests, 177 local installer tests, formatting, strict Clippy, native syntax and warning checks, debug and release builds and git diff --check.

## 2026-12-24 — Replay aiming reticles

Preserve the bitmap ID and optional frame visibility selected by the original mount callbacks on each weapon timeline key. Replay uses the live centred PlayGui drawing code with empty ammunition text because the shot simulation replenishes ammo. Keep the reticle during zoom, when the first-person model is suppressed. Clear it during spectator intervals and fixed inventory station unmounts. A missing or misidentified weapon update can still leave the previous or default weapon reticle.

Extended the installed replay test for weapon changes, zoom, observers and backwards sampling. A temporary native probe sampled 105 frames each from Riverdance, Katabatic and Surreal. The overlay showed 302 reticles across nine distinct weapon bitmaps. The remaining 13 samples were ten observer frames and three unarmed station frames. Checked nonempty centre pixels for each encountered weapon and matching reticle data after seeking back. Next verify ammo counts against recorded inventory events.

Passed 277 regular tests, 177 local installer tests, formatting, strict Clippy, native syntax and warning checks, debug and release builds and git diff --check.

## 2026-12-24 — Close-range team arrow spacing

The previous projection added the target's half-height to its centre and then applied playerEyeZOffset. Replay uses eye height for both the origin and the model offset, which placed markers especially high. Retain the existing far projection and navHud size curve. Derive a helmet offset from the highest head mesh vertex in the first root pose, then sample the head joint from the same interpolated pose used for the body. When the projected gap exceeds half the current marker height, move the tip towards the helmet in screen space. This cap is a readability choice. Head tilt uses the resting helmet height. The original depth test, colour, marker sizes and team filters remain in place.

Controlled Metal comparisons used red and green actors with light, medium and heavy armour in Hunters and replay at 3, 6, 15, 50 and 200 metres. At 3 metres the visible tip gap dropped from 289–318.5 points to 15–19.5 in replay and from 55.5–61 to 15–19.5 in live play. The transparent edges contribute to the measured gap. Marker pixel counts and vertical placement were unchanged at 200 metres in both modes and at 50 metres in live play. The installer test checks the derived crown against the eye and bounding box for all three models.

The final Metal shader showed red markers in 97 of 160 one-second Surreal samples, matching the previous count. Passed 277 regular tests, 177 local installer tests, formatting, strict Clippy, native syntax and warning checks, debug and release builds and git diff --check.

## 2026-12-24 — Placeable beacons in live games and recordings

H comes from moveMap in controldefaults.cs. Shift-H keeps the local hitbox aid. The hand input executes placeBeacon, Beacon::onUse and switchBeaconType from the installed scripts. The script chooses the cast, surface orientation and offset, inventory debit, team limits and mode. The Rust host supplies eye transforms, collision queries, inventory and BeaconObject methods. Mission objects and team counts survive respawns. The two-window experiment exchanges the beacon list with base fixtures. HuntersGame::equip issues no beacons at spawn. A station purchase issues them through inventoryHud.cs. CTF has beacons on spawn.

Target beacons offer the existing missile seeker a position lock. The visibility query accepts a hit on that beacon's own hull. Weapon contact and radius damage use the static damage profile and execute DeployedBeacon::onDestroyed for the team count and delayed deletion. Reused the deployable explosion and sound. The animated 180-vertex beacon.dts uses its Ambient sequence and light_red.ifl. Loaded the PlayGui base and crosshair textures, line colours, width, label offset and rotation period, plus server.cs labels. F9 uses the two visibility transitions from toggleHudTargets. Transparent HUD bitmaps now preserve beacon artwork underneath.

Replay evidence from the three supplied recordings includes class 260, data IDs 976 (timestamped) and 991 (compact), a sensor group in the nine-bit target field, position at bit 172 relative to the class, slope quaternion and unit scale. The initial transform scan found 42 Riverdance, 31 Katabatic and 2 Surreal records. Read the viewer's friendly groups from the snapshot. Keep simultaneous beacons on the same team, and replace a prior mode at the same point on a new full update. Seeking is independent of playback history. The trailing type bits are inferred. Delta-only switches and removals still need identified ghost updates, so stale markers can remain. No time-based expiry was added. A known sequence of placement, switching and destruction would help verify that path and the original HUD layout.

Metal probes exercised H three times in solo Katabatic and F9. Captures verified green target, yellow marker, then hidden. Fixed aim and chat alpha composition after transparent reticle pixels erased the marker. Riverdance frames 23761 and 55937 showed clusters, so the reticle now selects one label. Rechecked Target Beacon 89m and Marker Beacon 57m and zero objects on rewind. In Surreal, seeking to 120 seconds, zero and back yielded two, zero and two objects. The launcher test covers shallow line of sight and excludes marker mode. The Hunters test covers an empty spawn, favourite resupply and placement on sloping terrain.

Passed 278 portable and 179 separate installer tests, formatting, strict Clippy and Objective-C syntax checks. Updated the installed mesh count test for the extra beacon mesh. The original installer and recordings stayed outside Git.

## 2026-12-24 — Resolve recorded terrain before filename hints

The v4 recordings in protocols 48 and 51 all carry an unaligned TerrainBlock in the initial snapshot. The nine-bit class 0x15b is followed by a 32-bit word, a terrain filename and a details/ texture. Playback uses the installed network codebook to decode the paired strings and checks both before accepting the filename. Search is bounded to the final 64 KiB of the snapshot. All seven examples placed the string within the final 600 bytes. The recorded name is a comparison key only. It is never opened as a filesystem path.

An explicit MAP wins. Otherwise match the recorded file against terrainFile declarations in installed .mis resources using the scene loader's field parsing. For shared terrain, prefer a matching filename hint, then a mission whose name matches the terrain stem. Ask for MAP if still ambiguous. Without a recognised record, retain filename matching. A recognised terrain missing from the installer produces an error naming the file. This supersedes the December 22 filename-only default.

A local playback audit decoded seven recordings and repeated lookup with the neutral name renamed.rec without modifying the originals. Both passes found beggarsrun, rollercoaster_nef, katabatic, riverdance, slapdash and surreal. All six installed scenes loaded. Centurion's recording requires TWL-Drifts.ter, absent from installed mission declarations. Portable tests cover all eight bit alignments, truncated data, invalid class, differing terrain and mission names, shared terrain, missing resources and filename fallback.

Passed 280 portable tests, 179 separate local installer tests, formatting, strict Clippy, Objective-C syntax checks, debug and release builds and git diff --check. Next verify custom mission variants against their own installed terrain files when available.

## 2026-12-24 — Preserve replay death poses across sparse body updates

The old parser required a centred damage direction and a single 102-bit layout. In Riverdance, Katabatic and Surreal, the same disabled damage and action tail occurred with one to three ten-bit groups, different action prefixes and an optional 64-bit field. Work backward from the action to validate the full damage, disabled state, cleared primary image and movement. The matched header supplies the identity hint. The animation label is still an approximation of the model-specific action table.

The eight-move limit was losing bodies. Riverdance tick 2590 has action 24 with hint 107, then updates at 2598, 2607, 2616, 2627, 2636 and later. A confirmed body can now interpolate between two samples up to 64 moves apart with matching ID hint and quantised yaw and the existing motion bound. Live tracks retain the eight-move limit. Mobile actors with new equipment, firing input or a new initial ghost cannot inherit the corpse pose. Distinct known targets cannot be joined on creation. A separate index finds sparse body segments without lengthening the scan of normal movement. There is no extrapolation after the last sample and missing data alone cannot trigger a death.

Linked sequences before and after using the same seven files and Recording::read. These measure decoder coverage, not verified kills.

| Recording | Before | After |
| --- | ---: | ---: |
| Riverdance recovered | 101 | 326 |
| Drifts | 148 | 368 |
| Rollercoaster | 39 | 321 |
| Slapdash | 21 | 142 |
| Katabatic | 18 | 137 |
| Beggars Run | 147 | 396 |
| Surreal | 134 | 264 |

The Riverdance Metal probe returned a 32-bone death pose with the living flag clear on eight samples from 2591 through 2660, including the gaps. Seeking back to 2591 reproduced the original pose. Added tests for layout variants, partial damage and truncation, crossing a body, slot reuse, motion bounds and seek order. Passed 283 portable tests and 179 separate installer tests, formatting, strict Clippy, Objective-C syntax, debug and release builds and git diff --check. Full network ghost identity and scope changes remain unresolved.

### 2026-12-24 — Replay bodies across scope and index changes

Riverdance's fall beginning at tick 8297 alternates between hints 55 and 111 with identical quantised facing. At 8421 the previous viewer drew a falling body plus a standing duplicate, then only the standing model at 8620. Other examples include 33/67 and 81/163. The eight-bit window is a hint from a variable-width stream. This observation does not prove a global bit offset error. Match a one-bit shift only on a known body with compatible facing, motion and no new life evidence. Settled tracks can resume within 5 cm for up to 256 moves. After 64 moves leave the gap blank and restart interpolation at the next observation. These are playback heuristics.

Two disabled initial Player layouts have class and target, full damage, cleared images, an action and movement at bit 180 or 187. Found 327 accepted updates across recovered Riverdance, Katabatic and Surreal, including repeat sightings. Render the final pose because the original time of death is unknown. The resulting linked death sequence counts are 432, 253 and 270 respectively. They include returning bodies and cannot measure kills. Other field variants and the opening snapshot still need investigation. Next decode packet-specific ghost index widths and scope removal before generalising identity across all actors.

A temporary Metal probe found one dead 36-bone model at the reported Riverdance location at ticks 8421, 8422, 8423, 8491, 8620 and 8630. A separate already-dead body had the same final pose at 5636, 5640, 5652 and after rewinding to 5636. Added portable regressions for the two disabled layouts, truncation and partial damage, the alternating fall, silence, false matches and reuse.

Passed 286 portable tests, 179 separate installer tests, formatting, strict Clippy, debug and release builds, Metal probe compilation and git diff --check.

### 2026-12-24 — Beggars Run recording weapon order

Protocol 51 covers multiple datablock orders. Beggars Run has slot-zero images 465/504/525 for mortar, missile launcher and Shocklance like Katabatic. Surreal, Drifts and Rollercoaster use 466/505/526. Select the weapon table separately from packet framing before reading the opening snapshot, local changes and remote equipment. Sample the first MiB of inflated data for unaligned mount signatures with local or remote tails. Require at least two distinct matching IDs seen twice each in only one table. Ambiguous or sparse evidence retains the previous protocol default. Pack and station IDs are independent and unchanged.

In bk.beggars.HO.ohm.vs.ba.2003.rec local mount changes rose from 229 to 393 and mortar selections from 0 to 107. A temporary headless probe sampled the installed replay weapon model at each reconstructed firing tick. It found 153 mortar, 90 disc, 24 grenade, 22 blaster and 5 chaingun shots. The first mortar selection at 42.66 s leads to mortar shots at 53.50, 59.33, 62.14, 65.09, 67.90 and 70.72 s. These are simulated shots from input and mounted weapon images, not an authoritative projectile count. Pre/post mortar selections were unchanged in Riverdance (169), Drifts (30), Rollercoaster (25), Slapdash (19), Katabatic (16) and Surreal (0).

Added coverage for mixed framing and image order, weak and conflicting evidence, malformed tails and both control and remote mounts. Future work should resolve the actual datablock list, combined equipment updates and mount continuity across resets. No recording, probe or asset staged.

Passed 287 portable tests and 179 separate installer tests, cargo fmt --check, strict Clippy, debug and release builds, release inspect-rec and git diff --check.

### 2026-12-24 — Combined replay equipment, repeated mounts and crossings

A ShapeBase 0x388 image update can contain the primary image, unchanged slot one, and a changed pack together. The 53-bit image group is followed by a 12-bit 0xc00 control tail or a 16-bit 0x1800 remote movement prefix. In the latter case the point is 71 bits from the header. Require a matching control index for local changes. Preserve the weapon even if the pack is unknown. Across the seven packet traces 25 control candidates matched, including Beggars Run tick 2368 (control 130, image 350 and pack 696). Inferred the compact/early pack base of 690 from the parallel 696/703/708 group versus 699/706/711 in the later table. Pack 747 in Rollercoaster remains unidentified.

Retain repeated mount observations until camera frames and control changes are available. Only collapse unchanged weapons within a continuous life. Hold the last observer update for the next visible frame and discard it on a new control ID. Remote equipment memory now checks motion and target compatibility. Prefer exact nearby hints and disallow links between different known targets even on short updates. This remains an approximation of object lifetime and can split uncertain tracks.

Portable cases cover combined messages, truncation, wrong control, remote header alignment, control and camera discontinuities, crossings and distant index reuse. Decoded all seven local recordings. Mortar selections remained 169/30/25/19/16/107/0 for Riverdance, Drifts, Rollercoaster, Slapdash, Katabatic, Beggars Run and Surreal. Headless playback with installed assets on Beggars Run yielded 396 local mounts, 711 linked death sequences and the same 153 mortar and 90 disc shots. Confirmed mortar ticks at 53.50, 59.33, 62.14, 65.09, 67.90 and 70.72 seconds. No whole-match visual review.

Passed 290 portable tests, 179 separate installer tests, formatting, strict Clippy, debug and release builds, release inspect-rec and git diff --check.

### 2026-12-24 — Recording player armour at death

Beggars Run tick 2226 switches control from player 19 to camera 0. The player had heavy armour from tick 988. The same packet supplies a disabled player with no class, hint 39 and a position 1.29 m below the camera. Previously the reset discarded the class and the body fell back to light. Preserve the last explicit class in this life before resetting local equipment. Only assign it once to a nearby disabled update with a matching former control prefix within nine moves. Keep the class through the body track without carrying pack or weapon into the next life.

The temporary Metal probe showed a class 2 model with a 36-bone death pose at ticks 2226, 2228, 2231 and 2240 and on rewind, plus delayed bodies at 4616 and 7600. A broader headless audit identified two extra cases. Tick 25408 starts inside the ordinary half-metre self filter, and tick 28719 hands over nine moves before the body update. Exempt only the matched local death from that distance filter. After both corrections the actor timeline showed heavy armour at all 25 of 29 observer transitions with an explicit armour class. Four transitions lacked a confirmed class. Keep investigating missing equipment packets instead of borrowing armour from a previous life. Synthetic regression covers medium and heavy, simultaneous deaths, later pack changes, delayed packets, distance, timeout and respawn.

Passed 291 portable and 179 separate installer tests, formatting, strict Clippy, debug and release builds, release inspect-rec and git diff --check.

### 2026-12-24 — Landspikes and Spider Clamps in CTF and recordings

The original inventory menu and buyFavorites now support both turret packs. In human CTF, use Assault or Juggernaut, hold R for the placement preview and release to deploy. Landspikes use terrain. Spider Clamps attach to interior floors, walls and ceilings. Hunters retains its scripted restrictions. The placement bindings expose support rays, the team roster, deployed counts and nearby objects to deployables.cs. A populated roster also needed peer play3d handling for existing sensor deployments.

Load the original outdoor and indoor deployable barrel scripts. Use the mounted barrel from onAdd, existing target visibility and image state machinery, scripted fire and damage callbacks, shields and scheduled deletion. Keep deployments shared through perspective changes and respawns. Use the supplied pack models, icons, turret shapes and sounds. Sample Mount0 on the Turn and Elevate tracks to resolve local aiming axes after Deploy for each mount orientation. Installer regressions exercise menu selection, rejected placements, spacing, cover, firing, damage and destruction.

Replay identifies initial class 352 deployments by datablock family and full transform. The observed outdoor IDs are 658, 662 and 665 across the three layouts. Indoor mounts follow at offsets 8 through 10. Match class 348 and 292 projectile launches to a compatible active base within two metres. Direction widths are 11/10 bits in protocol 48 and 15/14 in protocol 51. Release inspect-rec counted 839 rounds on Beggars Run, 1,274 on recovered Riverdance, 565 on Katabatic, 395 on Drifts, 279 on Rollercoaster, 676 on Slapdash and 605 on Surreal.

A temporary Metal probe showed the first Beggars Run turret and bolt at tick 1806 and reproduced the transition on rewind. At 5000 it showed one outdoor, four floor, four wall and one ceiling mount. The Riverdance audio probe registered 40 deployment ticks and 330 outdoor and 44 indoor firing ticks with spatial gain and pan. These probes checked render and audio data. Visual and listening review remains useful.

First scope can lag deployment. Target reuse replaces old instances, but explicit deletions and continuous aim between shots remain unresolved. Replay holds the last evidenced direction and clips shots to static geometry and water. Moving actor impacts are unverified. Next decode ghost removals and intermediate barrel updates. No new fixed turret decoder or live TribesNext validation in this change.

Passed 293 portable tests, 181 separate local installer tests, formatting, strict Clippy, debug and release builds and git diff --check.

### 2026-12-24 — Mortar smoke, fixed equipment damage and deployable turret shots

The recorded shooter already ran the mortar emitter, but the replay keys discarded its particles. Keep each emitted puff once and sample only the recent lifetime window with fractional age on seek. The normal live particle renderer consumes this batch. A replay regression checks green colour, expiry and seeking back to the same sample.

Landspikes previously used anti-aircraft tracer settings and Spider Clamps used the fixed sentry flare. Both playback and play now follow the deployable barrel projectile references. FusionBolt uses the original landSpikeBolt and landSpikeBoltCross layers, script tint, length, width and cross angle. IndoorTurretBolt uses the supplied flare colour, size, count and shared flare images. Interpret size as the Spider core diameter and fit the additive rays to angular sectors. This is a rendering estimate pending comparison to original footage.

Generalised the generator projection reader for fixed turret bases and barrels, pulse sensors and human inventory stations. Their eleven-key Damage tracks share receivers with a separate Visibility sequence. Permanent wreck marks can start on key zero. Decals follow the surface joint and use the same depth-biased pass as generator marks. The intact fixture skins need straight RGB because premultiplication made the sentry almost black. Keep the projected decals blended. Shield loss alone leaves the hull clean.

Refresh replay grid snapshots on partial hull damage as well as power and destruction changes. Refresh turret wreck visibility in the fixture callbacks even without running targeting AI. An installer regression uncovered friendly-fire protection on the wrong team. Use the initial target table's group 1 and 2 relations when they indicate exactly one friendly group, and preserve the side through respawn. Unknown side retains the simulation default. Damage is still reconstructed from the recorded shooter's simulated hits. The viewer does not yet apply every remote hit or repair, or animate continuous fixed turret tracking.

Beggars Run Metal checks used an untracked viewer with a temporary camera for close-ups. Normal playback showed the green trail at ticks 1700, 1900 and 1950, with 121 particles at 2000 on both visits. Close-ups showed the Landspike streak at 1811 and the Spider flare at 29999. The inventory station changed from intact at 2004 to broken panels and a scorched pad after the hit at 7134. The fixed sentry first showed partial damage at 2184. Correcting the viewer side allowed the scripted destruction at 18708, visible in the shortened model and projected damage. Rewinding to 1000 restored the clean model. Installer tests also check a pulse sensor, damage before destruction, shield-only hits and clearing station marks after scripted repair.

Passed 293 portable tests, 182 separate installer tests, cargo fmt --check, strict Clippy, debug and release builds, release inspect-rec and git diff --check.

### 2026-12-24 — Recorded CTF team scores

Read five-argument ServerMessage commands alongside chat and deployment events. Both MsgTeamScoreIs and MsgTeamScore contain an empty message, the team and an absolute total. The installed CTF callbacks receive recorded totals, so scoring variants do not require counting pickups or captures locally. Validate the message tag, team and short or extended nonnegative integer encoding before accepting a row. The first Riverdance and Drifts objective updates introduce the tag in the packet, with different definition prefixes and ID widths on protocols 48 and 51. Retain validated definitions. Repeated scoreboard refreshes are folded into the timeline and same-tick updates are stored as one pair. Once a team has objective updates, scoreboard refreshes no longer override that row. This preserves the final totals across the debrief's 0–0 refresh.

Use the mission's existing objective controls, team names and both team layouts. Feed MsgCTFAddTeam for the initial presentation and MsgTeamScoreIs when totals change. Draw the original lower-left panel in the replay overlay, even without chat or reticle. Until the first known total for each side, assume zero. Only show the panel when score evidence and a CTF HUD exist. The initial sensor groups determine row order, with team one first if unknown. Leave flag location empty until the recording supplies reliable possession updates.

A temporary AppKit probe on Beggars Run showed 0–0 before tick 3958, 0–1 at 3958, 1–1 at 5110 and 821–218 at 54088 in viewer order. Seeking back restored 0–1. Release checks compared initial, final and rewound panel pixels. Last decoded totals in team-number order were Slapdash 208–7, recovered Riverdance 24–110, Beggars Run 218–821, Katabatic 224–109, Rollercoaster 817–9 and Surreal 615–516. The two recordings without installed matching TWL terrain also passed panel checks with a temporary Katabatic scene, Damnation 621–419 and Drifts 516–7. No change to map resolution.

Passed 293 portable tests, 183 separate local installer tests, formatting, strict Clippy, debug and release builds and git diff --check.

## Recorded CTF flag pickup and capture sounds

Decode MsgCTFFlagTaken and MsgCTFFlagCapped in timestamped and compact recordings, including packet-local tag definitions. Validate the player and team arguments, flag team and player name or scoring team. Eight-argument variants include speed or possession time. Use the viewer's recorded message template and the supplied client callbacks to select the installed WAV. Only the four stock flag pickup and capture paths are accepted. The existing HUD audio channel plays the first message crossed per render step, so simultaneous notices can compete.

The eight local recordings yielded 219 flag_snatch, 173 flag_taken, 36 flag_capture and 14 flag_lost cues. All 50 capture ticks matched the independently decoded large team score increases. Score timelines were unchanged. A temporary AppKit probe on Beggars Run reported active AVAudioPlayer playback at ticks 3958, 5110, 9961 and 16292 with four distinct clip lengths. The repeated frame and direct seek to 3958 supplied no clip. Crossing 3958 again after rewind played the pickup once. No subjective mix review. Next decode drop and return messages to support complete flag status and those sounds.

Passed 293 portable tests, 184 separate installer tests, formatting, strict Clippy, debug and release builds and git diff --check.

## Recorded flag drops and returns

Decode MsgCTFFlagDropped and MsgCTFFlagReturned with the recorded viewer template and installed message callbacks. Validate the sound path against the event type and read optional possession time on drops. Tests cover both protocols, the boundary warning, timed and player returns, truncated messages and mismatched sounds.

Allow up to eight message clips per render step, including deployment feedback. Use the existing CTF audio players so that a drop and a subsequent pickup or return can overlap. A temporary Beggars Run viewer check started the 41,900-byte drop at tick 4629 and 76,332-byte return at 4741. Repeated frames and direct seeks did not replay them. Rewinding and crossing the drop again did. At 21544 both drop and pickup started together. No subjective volume review.

The six bits immediately before inline handles were stable across the recordings. The preceding two varied across every combination, including 0x18 through 0x1b in Riverdance and 0x1c through 0x1f in compact recordings. Matching the stable bits, handle and suffix recovered 77 additional returns. The eight recordings yielded 342 drops and 223 returns, including 23 returns in Drifts and 20 in Rollercoaster. The prior 392 pickups, 50 captures and score timelines were unchanged. Next use validated flag events for HUD state, including late joins.

The release viewer on recovered Riverdance started the newly resolved return at tick 6971 and both drop and return at 38833. Repeated frames were silent and recrossing 38833 after rewind started both again.

Passed 293 portable tests, 184 separate installer tests, formatting, strict Clippy, debug and release builds and git diff --check.

## Replay flag carriers and jet animation

The initial target table supplies player names as string handles in timestamped recordings and inline strings in compact recordings. Prefer a valid alignment with a player in the first non-reserved slot, as an earlier candidate shifted the entire Damnation roster. Resolve the full or base pickup name to a unique target. Preserve both team timelines and process drop, return and capture messages independently of render order. Use the scripted FlagImage mount and team model on the same animated bones as the visible player. While a flag is dropped or the carrier is missing, hide the home mesh. Its actual world position after a drop is still unknown.

Scoped carriers can have an extra image and skin before their movement data. Observed 38 extra bits in timestamped Slapdash and Katabatic and 33 in compact Beggars Run and Drifts. Validate the slot, skin prefix and remaining tail. Short ghost indices can alias across concurrent movement tracks. For matching target IDs, follow the nearest continuous position from home or the last observed carrier point before culling. Association remains approximate, especially after a long gap or changes to the initial roster.

Keep remote Move trigger 3 and the start of each linked burst. Sample the original armour jet clip, render the configured exhaust from the posed nozzle bones and suppress stride sounds during thrust. Death poses take precedence. Releasing thrust restores existing locomotion. The recording gives requested thrust, so actual energy cutoffs and coasting poses are still approximate.

Surreal's cotp.flag and dsword.flag team tiles both decoded to black with zero alpha. Share the Hunters cloth reader to preserve original RGB for the flag material in live and replay scenes. The resulting tiles had RGB maxima 219 and 245 with opaque alpha. A Metal viewer probe on Surreal showed the coloured flag at tick 5669. Returning to the tick rendered a byte-identical frame. Beggars Run tick 6133 showed a flag carrier 64 ms into a jet burst, with a 32-bone pose and 34 exhaust instances on the first nozzle. The probe and images are local under ignored target.

Next decode dropped flag world positions, verify possession at the start of late recordings and improve airborne poses after thrust ends.

Passed 296 portable tests, 184 installer tests, cargo fmt --check, strict Clippy, debug and release builds and git diff --check.

### Dropped flags in CTF recordings

Distinguish explicit drop messages from unidentified carriers. Match class 288 Item snapshot targets to mission flag homes, then use full recorded position and velocity updates during the corresponding drop interval. Short updates are inferred from yaw, timing and proximity. Reuse live CTF gravity, collision and script-configured bounce between the last observation and rest. Paths are prepared once and sampled by replay time, including backwards seeks.

Of 234 nonzero drop intervals on six matching maps, 225 had a full Item update. For gaps we can use the last visible carrier or retain a known position on immediate re-drops. Unknown locations remain hidden. The two unmatched terrain recordings were excluded. Next resolve delta identities and initial possession on late joins.

The temporary fixed-camera Metal probe on Beggars Run showed the thrown flag at tick 6014, the grounded flag at 6051 and the new carrier at 6121. Direct draws were used because the unattended window stalled. Formatting, Clippy with warnings denied, debug and release builds, 298 portable tests and 184 separate installer tests passed.

### Replay team markers on Surreal

The initial roster agreed with all 52 named CTF pickups in mojoman Surreal. The short identity hint used for movement was a poor cache key. A change in its low bits could leave multiple nearby contacts with the same target. Cache one contact per roster target, give the active track ownership, and reserve a predicted match for a later packet entry when it has a matching prefix and better motion. A newly scoped corpse cannot retire a living player. A zero prefix can maintain movement but cannot reacquire identity across a gap.

A temporary trace counted each extra simultaneous living segment with the same known target once per overlapping tick, before visibility filtering. This fell from 70,995 to zero. A separate check paired nearby track ends and starts within 32 ticks with the same hint, yaw within 0.35 radians and distance up to 10 metres. Suspect colour changes fell from nine to zero, with fewer identifiable pairs (3,220 to 1,463). For example the body by the stand at tick 22996 previously inherited friendly target 75 from an unrelated trajectory via a zero prefix. It now has unknown affiliation. These are consistency checks, not verification of individual kills. Six short-gap jumps over the movement limit remain, including fresh full records. Decode complete variable-width ghost indices, removals and roster changes to recover missing markers.

Release replay actor audit over all Surreal ticks reported 53,500 enemy, 51,166 friendly and 259,348 unknown actor samples across the twelve output slots before screen clipping. Formatting, strict Clippy, 299 portable tests, 184 separate installer tests and debug and release builds passed.

### Surreal replay marker regression

The previous audit excluded lost markers. The narrower set of identified pairs masked a large loss of coverage. Rechecked movement against the recorded camera direction, including unknowns. Sampled living segments at their first key within 200 m and a forward dot product above 0.72, weighted by tick duration. This approximates the view before occlusion, clipping and the twelve actor limit. Known team samples were 32,421 of 56,218 before b0bff92, 11,365 of 56,126 with b0bff92 and 49,942 of 53,313 after the correction. Track lengths and counts also change with association.

Surreal begins with six-bit ghost indices, then uses seven at tick 656 and later alternates seven and eight. Infer a shared width from the presence bit before each index, with proximity and previous width for ties. Parse additional 13, 24, 32, 45, 73 and 102 bit layouts before the movement tail. Bind the full roster target at scope entry and follow its index until death or replacement. The short hint still helps with equipment and body matching. Regression tests cover width changes, slot reuse, extended headers and repeated same-tick updates.

At ticks 2445 and 22996 the stand-side player now resolves to enemy target 69. The two identical ghost 167 updates at 29360 now preserve the dead player without pulling live target 72 onto the corpse from 23 metres away. No duplicate simultaneous known live targets in the final trace. Proximity alone still flags nine possible colour changes including different people passing near a body. At tick 3471 target 38 dies beside target 68. These checks cannot determine the killer or validate every team assignment. Complete scope removals and team transfers remain open.

A separate release check sampled the twelve output slots each tick using the same camera cone and range before drawing. Known team output increased from 14,432 of 73,308 samples to 66,048 of 70,691. The headless check has no armour animation rigs, so it includes some bodies whose death pose would hide the marker in the game. Its one immediate nearby green-to-red candidate at 9948 was dead target 68 beside moving target 73. The earlier build of this fix also ran through Riverdance and Beggars Run with both marker colours present.

Formatting, strict Clippy, debug and release builds, 302 portable tests and 184 separate installer tests passed.

### Repair guns during recording playback

Slot-zero image IDs 701 (timestamped), 705 (compact early) and 708 (compact late) recur in eight recordings. Each is two IDs after the respective repair pack. The replay Mount enum distinguishes the tool from the normal gun table, including initial equipment, weapon changes with pack changes and extended remote updates. Preserve the identified mount across tracking gaps. Do not submit the repair trigger to projectile weapons, shot flashes or distant shot reports. Keep existing in-flight effects. Restore the ordinary weapon on the next mount, including a return to the gun selected before the repair.

Use the existing tool and original pack/image callbacks in the playback preview, four 8 ms live steps per 32 ms move. The original callbacks select the rate. The replay does not credit live scores or reconstruct each repairer's energy. Recorded equipment damage is incomplete, so show beam contact from the script mask, range and reconstructed aim even when health is already full. This fallback has no effect on damage. Cache endpoints along the replay timeline and attach remote beams to the posed repair muzzle. Recorded remote head pitch increases downwards. The first-person view reuses live activation and repair loop audio.

Temporary Metal capture on Beggars Run at ticks 14320 and 23576 showed the first-person repair gun with a red beam on the station. A temporary spectator camera on Surreal at tick 7600 confirmed the remote beam meets the turret after correcting the vertical aim sign. Final instrumented replay samples for Riverdance, Beggars Run, Katabatic and Surreal respectively had 483, 743, 700 and 0 local tool ticks and 4149, 4444, 3543 and 6789 remote tool samples. Zero local firing reports or flashes and zero remote muzzle flashes while repairing. Local tool sessions can include self-repair and empty space. The Archipelago installer regression damages a generator with the disc, repairs it using the recording track, releases, returns to the disc and seeks back. Exact comparison of server damage, energy, and beam projectiles remains open.

Formatting, strict Clippy, debug and release builds, 305 portable tests and 185 separate local installer tests passed.

### Loose repair packs in recordings

The worn image and the loose Item have separate network records. The untargeted class 288 Item uses the datablock after RepairPackImage (700 on Katabatic, 704 on Beggars Run, 707 on Surreal). Read initial snapshot items, resends, rotating variants without explicit yaw, and thrown velocity including the optional collision exclusion index. Pair motion updates by yaw, proximity and time. The live throw callback supplies lifetime and fade. Use the existing item physics and liquid callbacks between samples, keep fixed pickups until contact or replacement, and feed seekable poses to Metal's existing loose pack draw list. No live inventory mutations.

Beggars Run Metal captures at ticks 23389, 14390 and 23658 show a stationary pack before pickup, a thrown pack in flight and a loose pack by the inventory station. Contact is inferred from local and remote player bounds, line of sight and collision timeout. Missing tracks or an ineligible player touching an item can shift removal timing. Next decode the complete Item deletion stream. A separate repairgunimage::onrepair invalid object warning occurs once in both the earlier repair gun probe and this Beggars Run probe.

Formatting, strict Clippy, debug and release builds, 306 portable tests and 186 separate installer tests passed. The final replay probe confirmed the pack at tick 23389 disappears at tick 23391.

### Mission force field rendering

Minotaur's two ForceFieldBare instances belong to permanently powered base groups. Their defaultAllSlowFieldBare datablock permits both teams. The onAdd polyhedron in scripts/forcefield.cs spans the local unit cube from a corner. Transform that box with the mission position, axis rotation and scale. Read indexed textures, tint, translucency, frame rate, UV mapping, scroll speed and fade time from the original datablocks. The single-player script also defines the lava field used on Scarabrae and Training5.

Execute gainPower and losePower on a visual host to determine open and closed states. The host has no simulated physical zone group. Reuse the existing mission power hierarchy and generator outage masks. Metal shades the entry surface once, and the exit surface from inside. The shader uses replay time during playback. Scroll speed is interpreted as percent of a period per second, pending original footage comparison. Trigger-driven overrides, player slowing and collision filtering are separate from this visual change.

An installer scan found 142 objects across 24 mission files. The installer regression reads all their materials and checks the Minotaur transforms. Temporary Metal captures confirmed translucent orange fields from either side of Minotaur's opening, the horizontal blue field on Katabatic and a green field on Desiccator. Holding the Desiccator camera fixed while toggling the generator outage preview showed the field disappearing and returning.

Formatting, strict Clippy, debug and release builds, 307 portable tests and 187 separate installer tests passed.

### Engine rework, phase 0

First step of [the script engine plan](../plans/completed/2026-12-24-script-engine.md), on the `engine-rework` branch.

Script errors no longer remove a game mode. CTF, Hunters and TR2 collect the first failure with `script::Faults`, finish the tick and report it once through `Combat::callback_failed`. Timers are isolated one by one, so a failing event does not drop others due at the same time. TR2 previously rolled back and replayed the same failing event. It now keeps the clock moving. The two-human match continues as well. A script that fails before it reschedules itself still loses that timer, because our interpreter aborts the callback where Torque would carry on. Phase 2 addresses that.

`$TeamDamage` now comes from `$Host::TeamDamageOn` everywhere. Stock is off, so damage is unchanged. With it off, projectiles.cs and weapTurretCode.cs also try to send a notice to a teammate hit by a concussion or flash grenade. Those calls are now accepted and dropped. Votes and tournament mode do not change the value yet.

`src/baseline` holds the reference traces, the fault tests and the test mods in `tests/mods`. Regenerate traces with `UPDATE_TRACES=1 cargo test --release baseline::traces -- --ignored`, and only when a change in behaviour is intended.

The model survey used the sequence layout in Torque3D's [tsShape.cpp](https://github.com/TorqueGameEngines/Torque3D/blob/development/Engine/source/ts/tsShape.cpp). Of 244 models, 230 load geometry. All 235 in format 19 or newer have readable sequences, 324 in total. The remaining gaps are listed in the plan.

### Engine rework, phase 1

`engine::install` unpacks the installer once into `cache/GameData-<installer size>`, about 609 MB. The second stream is the setup script. Each of its file records holds the CRC-32 of a stream just before the destination path, and all 170 GameData records match a stream. Windows programs are skipped. The folder is renamed into place only when complete. This also recovers the Classic mod, which the old loader ignores because its scripts are loose files.

`engine::vfs` indexes file names without reading archives into memory. `archive::directory` and `Entry::read` fetch single files, and share their parsing and checks with the existing `archive::visit`. Lookups ignore case, but searches return the original spelling because the server builds class names such as `CTFGame` from them. A damaged archive is reported in `problems` and skipped. Writes refuse `..`, absolute paths, drive letters and links.

The mount order follows [Torque2D's resourceManager.cc](https://github.com/GarageGames/Torque2D/blob/master/engine/source/io/resource/resourceManager.cc), which adds archives first so that local files override them. The wildcard rules follow [Torque3D's findMatch.cpp](https://github.com/TorqueGameEngines/Torque3D/blob/development/Engine/source/core/strings/findMatch.cpp). Neither is the Tribes 2 source, so archive name order remains an assumption.

The installer test compares every file the old loader keeps. Only `ds_nefblue1.png`, `ds_nefblue2.png` and `ds_nefwall1.png` differ: TR2 ships newer copies and the old loader keeps the first.

Formatting, strict Clippy and all 513 tests passed, including those that need the installer.

### Engine rework, phase 2

`engine::vm` is a complete TorqueScript interpreter. `lexer` and `parser` follow Torque2D's [CMDscan.l](https://github.com/GarageGames/Torque2D/blob/master/engine/source/console/CMDscan.l) and [CMDgram.y](https://github.com/GarageGames/Torque2D/blob/master/engine/source/console/CMDgram.y). `run` evaluates the tree with the conversions chosen by [astNodes.cc](https://github.com/GarageGames/Torque2D/blob/master/engine/source/console/astNodes.cc). One syntax error rejects a whole file, as in the original.

Points confirmed by disassembling the interpreter in the installer's Tribes 2 executable: `%g` number formatting, unsigned `%` and `>>`, 32-bit float variables, `eval` running in the caller's frame, the 16807 random generator, and the details of `getRandom`, `mMod` and `mFloatLength`. Operator precedence comes from the Torque2D grammar and was not checked in the executable. No stock script mixes `$=` and `@` in a way that would reveal a difference.

Functions are found when called. For each namespace the newest active package wins, then the normal function, then the parent namespace. Engine functions use the same table, so packages can override them and still call `Parent::`. The game's objects are behind the `Objects` trait. Its methods receive the whole machine because `onAdd` and field changes can run more script.

Unknown calls, missing objects and wrong argument counts print a warning and give an empty string. `Vm::missing` counts them for the coverage report. Two guards remain: 50 million statements per outermost call and 200 nested calls. Because an unknown call no longer aborts a callback, a script on this engine keeps its timer where the old hosts lost it.

`src/engine/calls.tsv` holds the class, name, return type and argument counts that the executable registers. It was extracted by finding the registration calls, so an entry registered in an unusual way could be absent. A test compares every built-in against it.

All `scripts/*.cs` files load in about 0.13 seconds in a release build, and a million-iteration loop with three statements takes 0.7 seconds. Formatting, strict Clippy and all 525 tests passed, including those that need the installer.

### Engine rework, phase 3

`engine::sim` stores objects, groups, names, fields and timed events, and `engine::boot` hands the command line to `console_start.cs`. The class tree, field defaults, type masks and engine variables are data files read from the original executable. [original-executable.md](original-executable.md) describes the method and the rules it confirmed.

Three rules differ from later Torque and matter to scripts. A `ScriptObject`'s own name is not a namespace. A namespace keeps its first parent. `datablock A(B) : C` copies built-in fields only when both have the same class, but always copies added fields. Also, `-1` never finds an object, which protects scripts that ignore a failed `nameToID`.

A method called as `Name.method()` receives the text `Name` as `%this`, as in the original. Built-in methods always receive the ID.

The login and master servers have closed. `WONLoginResult` always reports success, and heartbeats do nothing. Calls that only concern Windows, caches or connections also do nothing, and `platform.rs` lists them all. Every other missing call prints a warning and appears in the coverage report.

The class files are data only. Setting a field on a live object does not yet change anything in the world, and engine variables do not convert values that scripts assign to them.

Formatting, strict Clippy and all 536 tests passed, including those that need the installer. Loading all 133 mission and mode combinations twice, once with Classic, takes about five seconds in a release build.

### Engine rework, phase 4, stage 1

The original program with a window is a client and a server in one, and so is this engine now. `boot` with `-host -mission Katabatic CTF` runs both sets of scripts. `connection.rs` passes commands between them, and `targets.rs` and `canvas.rs` hold the target list and the state of the screen. Nothing is drawn.

`input` takes a device, a key and a value, finds the binding a script made, and calls its function. `next_move` turns the `$mv` variables into a move, and `tick` applies it to whatever the player controls. `shape.rs`, `player.rs` and `camera.rs` follow the rules in [original-executable.md](original-executable.md).

`space.rs` builds terrain, interiors and shape collision from the installed files when something first needs them. Moving or hiding a fixed object replaces only its own faces. Players do not collide with each other yet, and nothing reports contact to scripts.

The camera's orbit distance and wall clearance, and the way liquid slows a player, are not measured against the original.

Hosting a game needs two settings that the original asks for on screen: `$pref::AcceptedEULA` and `$pref::SkipIntro`. Tests set them in their own temporary user folder.

Formatting, strict Clippy and all 544 tests passed, including those that need the installer. Loading Katabatic with both sets of scripts takes about 0.2 seconds, and 40 seconds of play with one player about 0.17 seconds.

### Engine rework, phase 4, stage 2

`contact.rs` reports collisions, triggers, liquid and the edge of the mission to scripts. `item.rs` moves items. Both follow the rules in [original-executable.md](original-executable.md). `World::sweep` finds where a moving box first meets the geometry.

Three things are simpler than the original. Items collide as upright boxes even when they are turned. A player bumping into another is pushed out along the shortest side of the box. The pause after a hard landing (`recoverDelay`) is missing, because the movement solver does not have it.

Formatting, strict Clippy and all 551 tests passed, including those that need the installer.

### Engine rework, phase 4, stage 3

`image.rs` runs the state machine of weapons, packs and flags. `projectile.rs` moves linear, flare, tracer and grenade shots. Both follow the rules in [original-executable.md](original-executable.md). With them the core loop works through the stock scripts: fire, hurt, die, watch the body, click to respawn, and carry a flag home. `getDamageLocation` gives hits their names.

Known gaps: energy, seeker, sniper, ELF, repair, flare and bomb projectiles do nothing yet, which includes the blaster every player starts with. The arm's pose does not move the muzzle. Force fields do not stop anyone from firing inside them. An image whose states never settle stops after 64 changes with an error, where the original would crash.

Formatting, strict Clippy and all 555 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 4, stage 4

`model.rs` reads every shape format in the game, 15 to 24, and the separate sequence files. It replaces `shape/skeleton.rs`. The old reader gave more than 1,700 nodes a wrong name, so stages 1 to 3 looked for eyes and mounts at missing or wrong nodes. Views and muzzles have moved slightly as a result. All 243 shapes with content load, with 328 sequences. `xorg2.dts` is empty in the installer.

`animation.rs` plays sequences and calls `onEndSequence` and `animationDone`. The arm now moves the muzzle when a player looks up or down. `mount.rs` lets objects sit on others. Weapons notice when they are under water. The rules are in [original-executable.md](original-executable.md).

Known gaps: the `land` sequence is never chosen, because the pause after a hard landing is still missing. `playAudio` and `startFade` store what they are told, but nothing plays or shows it yet. `setInvincibleMode` and `setMomentumVector` are accepted and ignored. A falling player is recognised by a fixed speed of 10 m/s, which was not measured against the original.

Formatting, strict Clippy and all 558 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 4, stage 5

`cargo run --release -- game` opens the new engine in a window, by default as a host of Katabatic. It takes the original's options, such as `-mission DustToDust CTF -mod Classic`. The first run shows the original licence in the terminal and asks for consent, because the stock licence screen is not drawn yet. Click to spawn, and Cmd-Q quits.

`native/scene.m` only knows pictures, vertex buffers and draws. `sim/scene.rs` fills that list from the simulation: sky, clouds, terrain, buildings with their lightmaps, water, shapes with poses and skins, carried weapons and projectiles. No file or model name from the stock game appears there. `engine::play` turns real time into ticks and keys into script calls, and places are blended between ticks.

The same list can be drawn into memory without a window. Tests do that and save the results in `target/pictures`.

Not drawn yet: particles, explosions, precipitation, decals, force fields, reflections, shape shadows and team markers. There is no sound. The two bars and the dot in the middle stand in for the stock HUD until phase 6, which also means that menus open but cannot be seen.

Formatting, strict Clippy and all 561 tests passed, including those that need the installer. The window also ran for a few seconds by hand. No independent review took place, because no reviewer was available.

### Engine rework, phase 4, stage 6

The four test mods for this phase pass: a new weapon, the same weapon from a `.vl2` file, three discs from one shot, and a new game mode from a single script file. The engine needed no change for any of them.

`tests/traces.rs` compares the new engine with the old one on Dangerous Crossing.

- **Movement.** The old engine ran again with keys that change only every 32 ms, as ours do. Position and speed then match to 1 cm over ten seconds of running, jumping, jetting, strafing and skiing. The saved trace itself changes keys between our ticks. That moves one landing onto another triangle of the terrain, after which the two paths drift apart.
- **Energy.** It differs by exactly the recharge during jetting, which the original has and the old engine did not.
- **Weapons.** Pauses are up to 80 ms longer. A state lasts whole ticks of 1/32 s, so 1.75 s are 56 ticks or 1792 ms. The old engine used 8 ms steps.
- **Disc jump.** The upward speed is within 5%. The disc now starts at the muzzle, so it also pushes the player back. Damage is 0.49 instead of 0.43, because the original subtracts the shortest side of the box from the distance.
- **Capture.** Score, captures and grabs are the same.

The old engine's step also decided that terrain squares split along the same diagonal everywhere. The original alternates it, according to later Torque source. Changing that would change the tuned movement, so it stays for now.

Formatting, strict Clippy and all 569 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 5, group 1

All projectile classes now work, in `projectile.rs`, `projectile/beam.rs` and `projectile/seeker.rs`. `lock.rs` finds targets for missiles. The rules come from the original program and are in [original-executable.md](original-executable.md). Friendly targets now follow the original too: earlier, an object that changed teams could count as hostile to its new team.

`tests/weapons.rs` plays the stock blaster, sniper rifle, shock lance, missile launcher, ELF projector, targeting laser and repair pack, the energy, cloaking, shield, jammer and satchel packs, three kinds of grenade, flares and mines. Damage is compared with the values in the scripts. The sniper rifle has joined the comparison with the old engine.

Known gaps: missiles can lock on to targets that no sensor sees, and nothing jams a cloak, until sensors work in group 2. Beams, shield flashes and explosions are not drawn. `blowup` does nothing yet. No test covers beacon locks or a missile climbing over terrain.

The old hosts for these weapons remain. The plan now says that the old path goes as a whole in phase 7, and why.

Formatting, strict Clippy and all 577 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 5, group 2

Power itself is entirely in the scripts, so generators and stations needed almost no engine code. `sensor.rs` decides which team sees which target, and `field.rs` runs force fields and physical zones. The rules are in [original-executable.md](original-executable.md). Missiles from anything but a player now need a sensor that sees the target.

`tests/bases.rs` plays Katabatic: a base keeps its power with one of two generators, loses it with both, and gets it back. An inventory station takes a player in, repairs and resupplies them, and hands the weapon back. A sensor loses sight and a field opens when their power goes. Smaller tests cover teams at a field, slow zones and jamming. The saved pictures include a force field.

Known gaps: sensors use the datablock's field of view, not a player's zoom. The flag for a target that was just pinged is not kept, as nothing shows it yet. Alarm lights do not move. The original looks through a zone's whole movement volume, while we use the box around the start and end of a tick.

Formatting, strict Clippy and all 584 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 5, group 3

`turret.rs` unfolds, aims and swaps barrels. `deploy.rs` checks whether something fits. The scripts still pick the target, build the shot, count deployed items and explain why a place is no good.

`tests/turrets.rs` covers all of it on Katabatic. All five big barrels hit an enemy in the air. A turret loses its target when power, sight or hostility goes, and it folds up afterwards. A barrel pack swaps the barrel, a client steers a turret from the command map, and a player deploys sensors, a station and both kinds of turret.

The barrel pack showed a mistake in how we looked up objects: the result of a ray cast did not work as an object. The original only looks at the first digit, and now we do too.

Known gaps: sequences that belong to an image's states, such as a barrel that slides out, are not shown yet. The original has its own dice for turrets that miss, whose seed we did not look up. The `revyaxis` axis aims wrongly in the original, and we kept that.

Formatting, strict Clippy and all 591 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 5, group 4

`vehicle.rs` moves vehicles, with the forces in `vehicle/forces.rs` and `vehicle/wheels.rs`, and `collision/hull.rs` finds what their shape touches. The scripts create them, seat people, choose weapons and work out damage. The rules are in [original-executable.md](original-executable.md).

`tests/vehicles.rs` buys a Shrike and a Wildcat on Katabatic, with and without being put into them, and leaves by jumping. All six vehicles float or stand at a sensible height, drive and turn. Gunners fire every weapon of the tank and the bomber. The mobile base unfolds when its driver leaves, and folds up again. A Shrike without shields flies into a hill, a Wildcat runs someone over, and one on its back is lost. The `vehicle` test mod works. It now sets `destroyedLevel` too, because it otherwise inherits the lower one of the Shrike.

The heights and speeds in these tests are what the formulas give. There is no recording of the original to compare them with.

Three mistakes outside the vehicles came to light:

- Numbers read from text kept 64 bits. The original rounds them to 32, so `1.4` in a datablock equals a damage of 1.4. Before, a destroyed Shrike stayed whole.
- Someone faster than 25 m/s on the ground had no friction and slid on for good. The second half of a step forgot the ground found in the first. The old engine shares this code, so it changes there too.
- The energy of turrets on vehicles was always 0, so the bomber's targeting laser did not work.

Known gaps: a shape's `scale` does not change its hull. Sounds, exhaust, shield flashes and explosions are missing. Liquids slow a vehicle down, but no test covers that or the wreck of a wheeled one in water.

Formatting, strict Clippy and all 602 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 5, group 5

Computer players now run on the stock scripts. `sim/bot.rs` and the files in `sim/bot/` carry out what the scripts order: tasks, senses, steps, shooting and walking. `nav.rs` reads the original navigation files and finds paths in them. The rules are in [original-executable.md](original-executable.md).

`tests/bots.rs` plays Katabatic and Sanctuary. Bots find their way between flag and station in both directions, two of them fight until one dies, six play until a team scores, and one fetches a repair pack and repairs a generator. All stock navigation files can be read. In a longer match with eight bots, both teams grabbed, returned and captured flags. Eight bots take about 5 ms of each 32 ms tick.

As a measure for walking, bots went between the flag, stations and generators of five maps. They arrived within 80 seconds on 65 of 76 routes: 20 of 20 on Katabatic, 19 of 19 on Sanctuary, 4 of 6 on Minotaur, 9 of 12 on Beggars Run and 13 of 19 on Riverdance. Each route was walked once by a bot in light armour, and there is no figure for the original. This was measured before the last changes to the energy estimate.

Mistakes outside the bots that came to light:

- A physical zone slowed a player down in every tick inside it, so one could get stuck in a slow force field. It should happen once, on entering.
- `getWorldBox` of a trigger gave a point. Heavy bots waited at stations forever.
- Someone standing still on a slope counted as falling.

Known gaps: the walking itself is our own, only its rules of thumb come from the original. Bots do not avoid enemy turrets, because `installThreat` is missing, and `setPath` does nothing. No test covers bots that fly or drive. In Riverdance the navigation file leads up a shaft where our collision has a floor. Places for hiding are picked roughly.

Formatting, strict Clippy and all 610 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 5, group 6

All game modes now run on the stock scripts: Hunters, Team Hunters, Deathmatch, Siege, Capture and Hold, Defend and Destroy, Bounty, Rabbit and Team Rabbit 2. None needed code of its own. `tests/modes.rs` scores once in each by its own rule, for example by carrying a dead rival's flag to the Nexus, or by throwing the TR2 flag into the goal. Siege also plays its halftime and second half, up to the change of map.

Three mistakes in the engine came to light:

- Everyone in Bounty fell from the origin, because its spawn function has no `return`. The original gives back the last text in that case, and now we do too.
- The admin menu's `add` was not built, so the call reached the `add` of object sets and pulled the list of clients into the menu. Siege deletes that menu at halftime, and the clients went with it. The menu functions with such names do nothing until phase 6.
- `getTerrainHeight` was missing.

`MissionGroup.findNexus()` and `TR2Game::onAIRespawn` are called by the stock scripts but exist nowhere, not even in the original. Bots do not play TR2 there either. Task markers such as the one on a bounty target need the HUD from phase 6.

Formatting, strict Clippy and all 619 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 6, step 1

The interface now comes from the stock `.gui` files and scripts. `sim/gui.rs` and the files in `sim/gui/` hold the control tree, the canvas with its dialogs, fonts and pictures, and the controls themselves: text with tags, entry fields, menus, lists, tabs, scroll bars, chat, meters and all parts of the play HUD. The simple HUD that stood in is gone.

`tests/interface.rs` uses mouse and keyboard. A player opens the inventory screen, picks another armour from the menu, and the server hears of it. A chat message is typed, corrected and sent. The score screen lists the player. Seventeen stock screens draw without a fault. The `hud` mod adds a counter to the play HUD that follows kills.

The first version of that mod could not have worked in the original either: scripts in `autoexec` run before `PlayGui` exists. It now waits for `PlayGui::onWake`, inside a package.

What the original does was read from its executable, see [original-executable.md](original-executable.md). It was not compared with screenshots of the original game.

Known gaps: the command map, 3D views in menus, client targets and tree controls are missing. Marks for things behind the player do not show at the edge of the screen. The Mac pointer replaces the drawn one, and copied text stays inside the game. Plain scroll bars have no arrows of their own. With `-host` the player has no name, because the stock scripts pass none.

Formatting, strict Clippy and all 626 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 6, step 2

The command map works. It shows the mission from above with the icons from the scripts, sensor circles, a line around the mission area and names. A right click opens the stock menu of commands, which can also place and delete waypoints. The tree beside it lists teammates and equipment by category, with their damage as a colour. The small window shows what a camera sees. For this, one picture can now hold several 3D views (`scene/windows.rs`), which menus also use to show the warrior.

Tasks and waypoints are objects of their own (`sim/goals.rs`), with marks on the HUD. Marks behind the player now sit at the edge of the screen. Key settings can be changed, saved and loaded. `setFov` was missing, so nobody could zoom before. It now follows the zoom speed from the options.

The new tests in `tests/interface.rs` open the map with its key, place a waypoint and delete it again, attach the camera, move closer and leave. They also follow a task until it runs out, bind a key and save it, and zoom.

Known gaps:

- Beacons have no marks, and `setBeaconNames` does nothing.
- Frames in the mail and forum screens cannot be moved, and the editors' tree view is missing. The online services behind those screens are gone.
- `setSeq` counts through the sequences of the model. Which seven the original means is unknown, and the stock scripts never call it.
- The light on the warrior in menus is our choice.

Formatting, strict Clippy and all 632 tests passed, including those that need the installer. No independent review took place, because no reviewer was available.

### Engine rework, phase 7, step 1: sound

The new engine is no longer silent. `sim/sound.rs` keeps every voice that scripts or the engine start, `sound/steps.rs` adds the sounds of a body (steps, landing, skiing, jets, water), and `sound/ears.rs` works out what the local player hears. The result goes to `native/sound.m` as a plain list with each picture: which clip, how loud and from which side. The mixer there knows nothing about the game.

What is heard comes from the scripts' datablocks: weapon states, projectiles, explosions, vehicles, buildings, emitters, menu buttons and voice chat. Which ground sounds how comes from the mission's own material list. Music plays, and scripts hear when a track ends and pick the next one. The linear fade with distance is the one that was approved for the old engine.

The mixer was checked by letting it play a match with the volume at zero and counting the voices. Nobody has listened to it yet, so the balance is not confirmed. Sixteen of the 516 sound profiles name files that the game does not contain.

Choices of ours, as in the old engine: structures sound like metal, landing below 5 m/s is silent, sounds from outside fade over 0.3 s indoors, and effects for rooms are approximations of the original's presets. An empty vehicle's engine is heard.

Formatting, strict Clippy and all 637 tests passed, including those that need the installer. In the full run one of the new sound tests failed because it counted a sound of the match as its own. It passes since that was corrected. No independent review took place, because no reviewer was available.

### Engine rework, phase 7, step 2: effects and weather

Shots, explosions and weather are visible. `sim/blast.rs` notes every explosion, and the files in `scene/effects/` turn the scripts' datablocks into particles, shockwaves, splashes, debris and camera shake. `scene/shots.rs` draws tracers, bolts and beams. None of this feeds back into the match.

`sim/storm.rs` holds the weather that acts by itself. Lightning picks a place in its storm, may be drawn to the highest player or vehicle in the open, and lets the script do the damage. Burning rocks fall from the sky, and scripts can fade rain, clouds and fog. `scene/weather.rs` draws rain, snow and bolts. A drop ends at whatever is below it, so none fall indoors. Shapes with `renderWhenDestroyed = false` vanish when destroyed.

`tests/effects.rs` fires nine weapons, lets a storm fade, has lightning hurt a player and drops rocks. The pictures it saves were looked at. They were not compared with the original game. The missile launcher only showed its refusal without a lock, so the missile's trail has not been seen.

Choices of ours: bolts are visible for 0.6 s and bend at random, thunder travels at 330 m/s, and the picture of a drop depends on its number. Drops of rain leave no mark where they land, unlike in the old engine.

Not drawn: decals, shadows, reflections, light from explosions, shield flashes, lens flares, puffs under feet and the glow of stations.

Formatting, strict Clippy and all 641 tests passed, including those that need the installer. After that run one type got a name to satisfy Clippy, and only Clippy and the effect tests ran again. No independent review took place, because no reviewer was available.

### Engine rework, phase 7, step 3: one engine

The first engine is gone with its tests, shaders and commands. This step takes away about 113,000 lines and adds 1,600. `tribes` now opens the original menu. A new test clicks through it with the mouse: training screen, warrior setup, host, start. The match then runs.

What both engines shared was cut down to what is still used: `archive`, `audio`, `collision`, `interior`, `movement` (the solver, unchanged), `spawns`, `terrain` and the move format in `network`. The movement test used to run the first engine for comparison. Its result is now saved in `tests/traces/movement.txt`, written just before the removal.

The shorter building loader first lost the alternating direction of triangle strips, so walls had holes. No test noticed. A picture did, and a test now checks that all triangles of a base face the same way.

Startup messages of scripts never reached the terminal, which hid mistakes in mods. They do now. The first example in the modding guide was run as written.

Replay and the local match in two windows were dropped. [The plan](../plans/completed/2026-12-24-script-engine.md) says why.

Formatting, strict Clippy and all 161 tests passed, including those that need the installer. The lower number is because 460 tests covered only the first engine. The real program was started for a few seconds with the menu, a mission and a mod, and nothing was clicked by hand. While the display sleeps, macOS asks for no pictures, and the game stands still. No independent review took place, because no reviewer was available.

### Console key and frame rate

The console key did nothing in the window: the stock script binds `grave`, and our key table said `` ` ``. The interface tests opened the console directly and missed it. Bindings now accept both sets of names from the original's table, and `GlobalActionMap` comes before menus and text fields, so the same key closes the console again. The order follows Torque and was not confirmed in the executable.

`$fps::real` was never set. It is now a moving average, told to scripts eight times a second. A test presses the real key code and reads the rate. Formatting, Clippy and all 162 tests passed. No independent reviewer was available.

### Recordings, phases 1 to 3: every message is read

`tribes recording FILE` reads the original's recordings. All 386,204 packets of 19 files are read to their last bit, in both protocols. The layouts are one table, `src/network/wire.txt`, instead of the planned reader for each class. That was less code, and the table can later write packets too.

We also ran the readers of the original program in a CPU emulator on the same messages. They stop at the same bit as ours in 26,200 of 26,201 cases, over 86 classes. The last one failed in the emulator. [The evidence](network-evidence.md) lists what is still unconfirmed.

Two mistakes along the way are worth knowing. The length check first compared the header with itself because of a wrong column. Done properly, it showed that protocol 48 recordings can't be timed by counting moves. And for a while the command reported "0 not read" because clean-up had removed the count, so the test with real recordings now checks the end time as well.

Formatting, strict Clippy and all 171 tests passed, with recordings and installer. No independent reviewer was available.

### Movement by the original's rules

The recordings gave us something the first engine never had: the player's keys together with the places where the original server put the player. Our tuned movement was off by at least 7 cm at a typical correction, and often by far more. So we read the original's `updateMove`, `updatePos`, `step` and `findContact` in the disassembly and wrote them again in the same order. Now a typical correction is zero in more than half of the 19 recordings, and below 9 cm in all of them (first minute of each, median over the corrections). (The next step found that this count was too kind and too harsh at once, see there.) Runs and flights between corrections often match to the last bit.

Some difference must remain. The server mostly sends a correction because something happened that the player's own program couldn't know either, such as a hit or a push. So corrections can never be zero throughout, and the plan's check "matches every correction" was too strict. The largest are hundreds of metres: those are respawns.

Four other mistakes came to light on the way:

- The reader took jump and jet from the wrong bytes of each move. Recordings of free look and triggers in `3359668` are wrong for that reason.
- Triangles of buildings and shapes faced alternating ways. Spheres didn't mind, boxes fell through floors.
- Eight recordings were off by exactly 4 m. That was no mistake of ours: protocol 51 sends the point that an observer circles, protocol 48 the place of the view.
- Our bots had learned to fly with the tuned jets. Steering sideways takes up to 80% of the lift in the original, so they hung in shafts. They now climb first and steer in short pushes.

Eleven recordings came from servers with another gravity, 26.9 instead of 20. The test didn't know that at first. The recorded player's scripts store the number, and the stock scripts set it again when playback starts. See the next step.


### Recordings, phases 4 and 5: they play

`tribes play FILE` opens the stock Recordings screen, picks the file and starts it, so the original's scripts control playback. The chat, the scores and the HUD needed no code of their own: the server's commands call the same client scripts as in the original.

A test clicks through the screen and plays all 19 recordings. After every score message the HUD shows that score. We ran it once over the whole length of all 19, which took 24 minutes. Another test compares the objects with the list of messages, and it held after five minutes of each. Both normally use the beginning of each recording, and can use more: `TRIBES_WHOLE_RECORDINGS=1` and `TRIBES_RECORDING_SECONDS=300`.

Pictures from the recordings showed what the tests couldn't:

- The recorded player's weapon was missing for three separate reasons. One flag we had called "hidden" really says that a client steers the player.
- Shots appeared but never flew. A client of the original plans the path of a disc by itself, and mostly leaves hits on moving things to the server. Ours does the same now. Where both saw the same shot hit a wall, they often agree within centimetres.
- A grenade's last message holds its place and its explosion. We had the two swapped. Both have the same size, so reading every bit correctly had not shown it. The "speed" in it was always exactly 1, which gave it away: it was a direction.
- The mission area kept only the first of its four numbers, so the command map looked at one hill.
- Servers don't say that you see your own team. We had hidden most teammates.

Three of these mistakes were also in our own game: swaying upper bodies in first person, white squares for some particles, and diamonds at mission markers.

The check of the player's movement from the last step was wrong in three ways. It ignored other gravities, counted cameras that circle somebody, and compared a new player with the place of the camera before. It now counts only the player. Two recordings are left out because the terrain of their community maps isn't installed, so the player falls. In the others the typical correction over five minutes stays below 20 cm.

The test in which two bots fight began to fail. We timed 48 such duels before and after this step: medians of 50 and 45 seconds, and 5 and 4 that took more than three minutes. So the bots are no worse, and the test had relied on one lucky duel. It now runs five and wants three to end.

What a message means is harder to check than where it ends. Expect more mistakes of this kind. No person has watched a recording yet, and nothing was compared with the original program's own playback.

Formatting, strict Clippy and all 177 tests passed, with recordings and installer. No independent reviewer was available.

### Multiplayer, phase 7: a server and players in separate programs

A dedicated server and other copies of the game now play together on one Mac, over UDP and with the original's messages. The server runs the stock scripts as before. The player's program is the mirror that already showed recordings, with a socket instead of a file.

Two tests play. In one, two players and a server load Katabatic, run, take a flag, capture it, shoot, and one leaves. In the other, one player watches eight bots for a minute and moves on to the next mission. After each step the programs compare score, flags and places. For the players' own moves both sides compute exactly the same.

The writer was checked against the recordings again: every datablock of protocol 51 was turned into objects, described by our server and compared. That and the matches found mistakes that nothing else had shown:

- Finding a class by its name took most of the server's time, up to 80 ms per tick. The names are now in a table.
- Standing players could be half a metre off for a second. We only sent what had changed. The original repeats players even without a change, and the recordings confirm it.
- After the first mission a player stayed on the loading screen, since `initialControlSet` was only called once.
- A vehicle without a density in its message got 4 instead of 1. This was wrong in recordings too.
- We had called a field of vehicles `maxSteeringAngle`, like the stock scripts. The original's name is `maxSteerinAngle`, and the values in the recordings prove that it ignores the scripts' spelling.

One difference stays, because the original's messages have it: if a player doesn't know who fired a shot, it flies without the shooter's own speed on that player's screen.

The port only answers programs on the same Mac. Nobody has played it by hand yet. Delay and loss were not tested in a match.

Formatting, strict Clippy and all 174 tests passed, with recordings and installer. No independent reviewer was available.

### Multiplayer, phase 8, first part: slow networks

The match also plays with 150 ms and 5% loss in each direction. Players and pilots of all six vehicles steer at once. Their own program was at most 5 cm off for vehicles and not at all for players on foot.

- The first version of this test was too kind. The player's side never sent its delayed packets, so I had only set the server's delay, and the ping gave that away: 160 ms instead of over 300.
- Our server sent the wrong angular momentum for vehicles, and a wrong tilt and unit for turrets. Recordings and the original's code settled both. The tilt was also wrong when watching recordings.
- The original asks for fewer and smaller packets than we sent. With its default rates the corrections are as small as before.

Formatting, strict Clippy and all 176 tests passed, with recordings and installer. No independent reviewer was available.

### Multiplayer, phase 8, second part: the local network

The original menu now finds games in the local network, shows what goes on in them and joins them. A player can host from the menu and play along. Both have tests between two programs.

Then I ran the real program, which the tests don't do, and found three faults:

- `-dedicated`, as the README recommended since 0.2.5, opened a window that did nothing while nobody saw it. It now runs without one.
- A hidden window stopped the game for everyone in it. With the screen locked, a host now answers within 10 ms (median of 90 questions, slowest 31).
- `255.255.255.255` had no route on this Mac. Sending to each network's own address worked.

A script on the same Mac got answers from a running server through 127.0.0.1, through the Mac's own address and after a call to everyone in the network. No second computer was involved, so firewalls and macOS's questions about the local network are untested.

Formatting, strict Clippy and all 179 tests passed, with recordings and installer. No independent reviewer was available.

### Recordings, phase 6: making them

F3 and F4 now record, on a server elsewhere and in a game on this Mac. The second case has no packets. A recording there is told what a player elsewhere would be told, so most of the code from phase 7 does the work.

The writer was tried on the original's files first. The first pictures of all twelve recordings with protocol 51 come out bit for bit up to the list of objects, and the rest reads back the same, with places and directions at most one step of their coding apart. All blocks come out the same too, except for a few bytes that the original never sets. This also gave two fields of the first picture their right names.

Three tests then record a match and play the file in a second program, in step with what was seen: a match with bots on this Mac, one on a server with delay and loss, and one that runs into the next mission. The player's own place was never off, and scores, flags, players and chat were the same each time.

What this doesn't show: whether the original program accepts our files. We can't run it here.

One of the tests failed now and then. I first blamed late answers of the server, which was wrong: the file was complete, and playback just ended in the tick of the last comparison. The match now runs on for a moment before the player leaves.

Formatting, strict Clippy and all 185 tests passed, with recordings and installer. No independent reviewer was available.

### The missing ground

The first recording watched by hand had no ground, and the dialog for a new warrior lay over it. All tests had passed, because they draw without a window.

The window has a timer that goes on with the game while nobody sees it. Loading a mission takes longer than the 0.1 s after which the timer takes the window for hidden. Its step then got the new meshes and pictures and drew nothing, so they were lost for good. Temporary messages in the real program showed it in both of two runs: 99 meshes lost, the ground among them. The timer came with the work on local networks, so games of one's own could be hit too.

Meshes and pictures are now loaded in every step. In three runs the step without a picture still came, and no mesh was missing afterwards. No automatic test covers this, because it needs a window, and macOS didn't let us take a picture of it.

### Ground in the base, and a menu of numbers

Two more faults that only showed when someone looked:

- A server sends the squares without ground as a list, and we kept only the first entry, 1 of 17 on Katabatic. The rest of the ground stuck through the floor of the base. In games of one's own the list comes from the mission file, so nothing was wrong there. All entries now arrive in recordings of Katabatic, Desiccator and Minotaur, and pictures before and after show the difference.
- `ShellLaunchMenu` takes the number of an entry before its text, while the other menus take it after. We read both the same way, so the launch menu showed numbers.

Both have a test now. Formatting, strict Clippy and all 188 tests passed, with recordings and installer. No independent reviewer was available.

### White enemies

Messages about the colours of teams leave a colour out if it is the engine's usual one. We took that for "no colour" and drew white. Which colour is the usual one shows in the recordings: `DefaultGame` paints all other teams red, and exactly that message arrives without any colour, while green and white are written out. Our own server and recorder now leave red out as well.

Waypoints now take the player's team from the connection, as the command map does. Before, a camera had no team there. That the original does the same is our reading.

Formatting and strict Clippy passed. In the full run 187 of 189 tests passed. The other two, `pilots_steer_without_delay` and `a_match_elsewhere_is_recorded`, fail now and then, and each passed in later runs. The version before fails in the same two ways, 2 of 12 times for the first test:

- A player who joins sometimes never gets into the game within the 10 seconds that the test allows.
- The last correction of the `ScoutFlyer` is sometimes 0.126, above the limit of 0.1, and always the same number.

Neither cause is known yet. The first may be a real fault in joining. No independent reviewer was available.

### Shadows, shields and beacons

These follow what the original program does, read from its machine code. No code was taken over.

- A shadow falls along one fixed direction, not along the sun. `shadows.rs` draws the outline of a shape from there into a part of one shared picture and lays it on the faces of the ground and of buildings. The levels of detail for the slider are numbers in the original's classes, so they are constants here too.
- A shield is a ball around the shape with a drifting picture. Our server counts the hits, and a message goes out when the count changes.
- For a beacon, `beacons.rs` works out where to point the weapon in hand. It ignores the speed of the player, and knows only grenades and straight shots.
- A landing plays the sequence `land`, and then plays it backwards at a quarter of the speed.

There are pictures and tests for each, and a test over the network for shields and beacons.

### Light and moving weapons

- Explosions in the original have no light of their own, although we had listed that as missing. Light comes from shots with `hasLight`, from items and from carried images with a `lightType`. The shader adds up to 16 of them per view.
- `image/motion.rs` plays the sequences that states name, scaled to the length of the state. A flash holds its sequence at a random moment and plays the one with the same name and `_vis`. A `spin` sequence follows `stateSpinThread`.

### Marks, stations, alarms and reflections

- Decals, dust and the glow of stations follow the original program's own numbers and shapes. Sizes, times and pictures come from the datablocks.
- `setAlarmMode` is what scripts call when a base loses its power. A building file has a second lightmap for each face for this, which we used to skip. In the game's files most large bases have them and small structures don't.
- The sun's rings are in place, but the pictures they name by default are not in the game's files. The test uses `Flare00`, which is.
- Dust shows only if the foot is at most a metre above the ground, so on steep slopes there are prints without dust.

Formatting, strict Clippy and the build passed. In the full run 199 of 200 tests passed. The other one was `pilots_steer_without_delay`, which fails now and then. On its own it failed 2 of 8 times, against 2 of 12 when it was measured before these effects.

### Two faults behind tests that failed now and then

`pilots_steer_without_delay` and `a_match_elsewhere_is_recorded` failed at random. Both pointed at real faults.

- **Joining could hang.** Numbers of events repeat after 128, so no event may leave that is 128 or more after the oldest one without an answer. `Link::send` worked out that limit again for each event, and by then a lost event that had just gone into the same packet no longer counted. Its later double could join it, and the receiver kept only one of the two. With 5% loss and 150 ms each way, 10 of 213 attempts to join hung. After the fix, none of 420 did. `a_lost_event_holds_up_later_ones` fails without the fix.
- **Jets cut out for the pilot.** Jets may stay on with less energy than they need to start. Updates about a vehicle carry an older state of its jets, and the pilot's program took it over. It ignores that now. After a correction it goes back to what it had worked out for that very move, since servers don't send this. The largest correction in the test went from 0.13 m to 0.0016 m, over the 22 of 24 runs that got past joining. The other two hung as above.

`game_data` unpacks behind a lock now, because the tests of one process shared a folder for it.

### Hunters against bots

The stock bots already played Hunters on the 8 maps with a `.nav` file. The other four (Gehenna, MyrkWood, Rasp, Rimehold) have none, and the scripts allow no bots there. `-bot NUMBER` is read by `console_start.cs`, but no script uses it. A small package in `boot.rs` now sets `$Host::BotsEnabled` and `$Host::BotCount` just before the first `CreateServer`.

Some bots stood in one place for minutes. The sample was 24 matches, 3 random seeds on each of the 8 maps, with 4 bots and 5 minutes of game time each. Places were compared every 5 seconds, and only stays within 3 m for about 30 seconds or more counted. Before, that made 2220 of 28,800 seconds, and now 135. Causes:

- **Leaps through walls.** The file only says which two cells a leap joins, and we took their nearest points. On SunDried the doorway was 5 m to the side. `fit_leap` now tries places all over both cells, nearest pairs first, until the way up, over and down is free. How the original picks them is unknown.
- **Flights from the wrong floor.** A corner on a ledge above counted as reached, but no flight could begin from below. The two rules undid each other in every tick.
- **The same failed flight again.** After one that ran out of energy, the bot now rises straight up first, and the other way round.
- **Patrols without an end.** The script asks for 8 m and then waits until it is less than 10 m to walk. The bot stopped 8 m away in a straight line, which could be 11 m to walk.
- **A fight on a station.** Stations take the weapon away. A bot that stood on one stopped to shoot and never could.

`bots_keep_moving` fails without these changes. The numbers of kills (294 before, 308 after) and points vary too much between matches to say whether bots play better.

### Sliders that moved together

All sliders of the stock interface name the same variable, `value`. We wrote the place of the moved one there, and all others on screen followed. `altCommand` never ran for sliders either, so the number of bots stayed the same.

The original, read by disassembly: `0x4c0bd0` serves the mouse and `setValue`. It keeps the value within the range, writes `$value` and runs `altCommand`. Only when a slider appears does it leave `altCommand` out, and it then uses the value of its own (`0x4c08d0`). It never reads the variable. `command` runs when the mouse button goes up (`0x4c0b50`). Dragging snaps to the ticks only with shift, and only with more than two of them (`0x4c09e0`). Ours snapped always.

### A camera that lagged and jumped

Bodies are drawn between their places in the last two ticks. The camera did the same in first person only. In third person it jumped once per tick, so a runner slid back and forth in front of it by up to 42 cm. `Scene::remember` now keeps the camera's place in both views, and the rest is under 4 cm. `the_camera_keeps_up_with_a_runner` measures it.

### Leaving a game with bots

`DestroyServer` in the stock scripts drops bots until `ClientGroup` is empty. We had no `AIConnection::drop`, so that loop never ended. In the original, read by disassembly, it calls `onAIDrop`, says "AI Client %d is disconnected.", and removes the connection for the reason "Removed", which leads to `onDrop`. Ours does the same. `a_game_against_bots_ends` drops one bot and then leaves the game.

### Bodies without sequences

A `TSShapeConstructor` lists the sequences of a body, and the scripts make these only when a game starts. The menu shows a warrior before that. We kept that model, which has no sequences, for the whole game, so nobody of that shape moved a leg. Now a new constructor makes the engine read its shape again, and the renderer takes the new model but keeps the meshes. `a_body_seen_in_the_menu_still_runs` shows the warrior first. The tests before it went straight to a game and never saw this.

### A review of the whole engine

A review found eight problems, and all were real.

- *Settings.* The engine saves single-byte text, but the start read UTF-8 and took a failure for an empty file. `prefs.rs` now reads them the way the engine does. It also compares names without regard to case, because the engine saves them in lower case and the start then added a second first player.
- *Memory.* The renderer kept the terrain of every mission. `Feed` now takes numbers back and uses them again. `many_missions_need_no_more_memory` plays five missions: 337 MB of vertices before, 70 MB after. These are the sizes of our lists, not a measurement of the graphics card.
- *Lost farewells.* `Seen::settle` restores both directions. Object numbers start again with each mission, so packets sent before it are ignored. First descriptions travel as events, which can be sent again later. The wire format has no room for a mission there, so we count how many are on their way for each number, and only the last one counts.
- *Joining again.* A valid number isn't enough, since a late request from an earlier attempt has one too. The player's program must have asked again after it joined. A copy of both messages that arrives late can still do harm, but the two would have to come in order.
- *Endless calls.* A tick runs at most 10,000 scheduled calls or 50 million steps. The rest waits for the next tick, in order.
- *Time.* `Scene` has two clocks, one for the game and one for the player.
- *Compatibility.* `gaps.tsv` lists functions without effect as `stub`, `partial` or `ignored`. A test reads our own sources and fails when one isn't listed. It can't know whether a function that does something does all of it.

### A second review

- *Callbacks.* While a tick reads messages, `Sim::mirror` is empty. Scripts called from them saw no recording. Commands to the server already waited for the end of the tick, but changes to the connection and marked targets were dropped. Both have tests that ask from inside a callback.
- *Failure at the start.* A recording on a server elsewhere starts later than the script that asked for it, so that script can't notice a failure. We called `demoRecordComplete` as if all was well. Start and end now share `tell_of_failure`.
- *Terrain.* The renderer compared the file only. Collision always read the holes and the size of the squares.
- *Long frames.* The game catches up with at most a quarter of a second, but the scene's clock took the whole frame. `Play::frame` now works that out once.
- *Networks.* The tests knew loss and a fixed delay. With more kinds of trouble they led to one mistake: a sign of life has the number of the packet before it. If it overtook that packet, we threw the packet away and still confirmed it, so the sender never repeated it. `an_overtaken_packet_counts_as_lost` shows it. The match tests alone did not fail without the fix.

In the network tests, delays that vary keep the order, which makes bunches, and only some packets are overtaken. A first version gave each packet a delay of its own. A server sends several per tick while loading, so up to 75% then came too late, and loading didn't end within a minute. We believe the original also skips packets that come after a later one, but we haven't checked that in its code.

A player who is alone on a dedicated server can't leave and return at once. The stock scripts start the server over and refuse everyone meanwhile. The test therefore keeps a second player in the game.

### A third review

- *Asking about the connection.* `getAddress`, `getPing` and `getPacketLoss` had the same trouble as the recordings: inside a callback they found no mirror. `Sim::line` now holds the answers, renewed with every packet, and is the only source for them.
- *Failed attempts.* Settings that wait for the mirror stayed when an attempt to join failed, and the next connection got them. `connect` now empties the queue before it makes the new object, however the attempt before it ended.

`a_body_seen_in_the_menu_still_runs` failed once by chance. The scripts choose the place where a player appears, and some face a wall, where nobody can run. The test now always gets the same place.

### A dedicated server from the menu

The original, read by disassembly at `0x561f8e`, runs its own program again in a new console window, with ` %s-dedicated %s-mission %s %s -bot %d`. The gaps are `-nologin ` without an online login, and `-nonpure ` unless the fourth argument is true. It gives the type before the mission, though the boot script reads them the other way round. We think nobody noticed, because the scripts then fall back to the settings that the menu has just saved. Ours gives the mission first.

There are two more differences. The original doesn't pass the mod on, and ours does. Instead of a new window, the server replaces the game in its terminal, so that Ctrl+C reaches it and nothing runs unseen.

`the_menu_starts_a_dedicated_server` clicks through the menu and starts a server with the options that come out. The real program did the same in a terminal of its own: one process from the window to the server, on port 28000, until Ctrl+C.

### Servers on the Internet

[The result](internet-servers.md) has what we found. The recordings showed the most important part: four of them hold a question about the player's files, which the code at `0x6a2c30` reads with one more flag than we did. The flag was 0 and last in its packet, so our check that every packet is read to its end couldn't see it. `events_follow_a_question_about_files` puts something after it.

`a_match_survives_every_network` failed in about 1 of 12 runs, for another reason. A player's first camera circles the player until control goes over to them. If a packet from that short time arrives, the player's copy moves the camera 4 m back, where it stays. Nobody looks through it, so the test now skips cameras that nobody controls.

### Protection from servers

Games in which one side lied to the other never crashed, which looked too good. A counter showed that the lies arrived, up to 685 in a game. The real gaps came from reading the code: queues without a limit, and the original's lobby, which pastes a text from the server into the code of a button. With the guard switched off, the test's server did run its own script on the player's side.

### Where the time goes

`tests/speed.rs` runs a game with the real renderer and times its parts. With 16 bots on Katabatic the processor was late for 303 of 1,140 pictures. We had suspected the bots or the graphics chip. The samples showed something plainer: about half of the processor's time goes to the search for what a line hits, because it asks every object for its type by name, and most of those searches come from drawing. [The plan](../plans/completed/2026-12-27-performance.md) starts there.

The first fix, remembering types, halved the time of the list. After that nothing stood out any more, and names in general were the cost. The worst stops weren't in any average: a picture had to be unpacked the moment it was first needed. They only showed when we printed what each slow picture had loaded.

`the_same_seed_gives_the_same_match` prints a number for a whole match. It stayed the same through all of this, and the old code gives it too. At first it changed with every start, because the boot script takes its seed from the clock.

The shader could discard pixels, in a mode that nothing used. That alone cost a third of the graphics chip's time. Probably the chip can't skip hidden surfaces in advance if a shader might still discard them.

Recordings had few sounds, and matches of our own had all of them. We had named two links of `AudioProfile` wrongly in `wire.txt`: what we read as the environment was the description, with the volume in it. Between two of our own programs that goes unnoticed, because both make the same mistake. The class at the other end of a link gives it away, so `recorded_sounds_can_be_heard` now checks that. The same look at all links showed that explosion and debris were swapped in `ShapeBaseData`.

With their sounds back, recordings began to skip. The measurements had never included `sound.m`: starting and stopping voices took up to 31 ms on the thread that draws. It has a queue of its own now, and `speed.rs` prints its time as well. The crash with a second recording came from pieces of explosions, which asked for a datablock that had gone with the first. `one_recording_follows_another` plays all recordings in a row.


### Recordings: keep to the path

Playback drifted: the player ran against a wall that they had walked around in the game. The recording holds the player's keys, and we work out the way from them. The server only corrects what the *original* program got wrong, so nothing put our own mistakes right, and the corrections we measured hid them.

Every message without a correction does say where the player is, though: `origin`, from which nearby places are counted. After the same move it equals our own place exactly, when we do everything right. That gave us a test for every message. We compared the first two minutes of the 19 recordings, on foot. One has nobody on foot, and four lack the terrain of their mission here.

- **Terrain.** 40% of the landings on terrain were wrong, against 1% of the flights. All our squares were cut along the same diagonal. The original alternates, which an earlier entry had put off. With `(x ^ y) & 1 == 0` cut from the first corner to the opposite one, 2% are wrong. Cutting them the other way round gives 93%.
- **Keys.** Two recordings were off whenever a key changed. The number of the next move at their start left out the two and three moves that were still waiting. We count from `lastMove` now.
- **What remains.** `keep_on_path` goes back to the move in question, takes the server's place, corrects the speed by how fast the difference grew, and repeats the later moves. The mean difference at a message is below 1 cm for most recordings, and up to 12 cm on maps whose terrain is missing. Before, it was up to 4 m, and 53 m without terrain.

Not solved here: about one hit in ten on buildings still ended slightly elsewhere (see [below](#recordings-buildings)). Recording 14 comes from a server with a gravity of 26.9 and doesn't say so, which costs 3 cm at a message. Pilots of vehicles aren't kept on their path, since only their corrections are compared.

### Recordings: vehicles

Only three of the 19 recordings have the player on a vehicle: flights as the pilot of a flyer in recordings 3 and 9, and rides as a passenger in recording 7. We compared the pilot's place with `origin` during these rides, as on foot.

- **Before.** Half of the messages were more than 22 m off in recording 3 and more than 40 m in recording 9, at worst 250 m. The drift began right after each correction. The number we called `linearMomentum` and divided by the mass is the speed itself, so a flyer had 1/150 of its speed.
- **After.** 90% of about 1,570 messages agree to within a tenth of a millimetre, so the forces on flyers match the original. 17 are more than 1 cm off, at worst 0.77 m. They come in a few short groups, and the server's next correction ends them. `keep_on_path` therefore stays limited to players on foot.
- **Vehicles of others** had the same fault and didn't turn between messages. Now they go on moving and turning (`coast`). At a message, the typical error of their direction fell from 0.8–5.8 to 0.3–2.2 degrees in four recordings. Running the full forces with the pilot's keys instead was no clear gain.

Not checked: wheeled and hover vehicles with the recorded player at the wheel, since no recording has one.

### Recordings: buildings

Messages with an exact place before them tell what one bump did. We compared the first four minutes of 15 recordings. A bump counts as wrong if the player ends more than 2 mm away from the recorded place.

| Step | Bumps with buildings | Wrong |
|---|---|---|
| Before | 518 | 66 (12.7%) |
| Solids of the building files, as triangles | 530 | 62 (11.7%) |
| Whole faces, and planes that cut nothing left out | 536 | 65 (12.1%) |
| New corners marked as in the original | 588 | 39 (6.6%) |
| Groups of planes | 599 | 26 (4.3%) |

The number of bumps grows because more messages have an exact place before them.

The solids were a red herring at first. They are right, but hardly helped. The cause was a detail of how faces are cut: the original marks a new corner as outside of one plane only, and we tested it against all of them. At slanted walls this decides whether a bump comes now or a moment later. Whole faces then brought contacts with floors that the player only slides along, until we used the group bytes that we had skipped in the files.

Not solved: most of what is left are tight corners with several bounces in one tick, and steps. Five of 18 bumps on slanted sides of stations and other shapes are wrong too. Vehicles, shots and rays still use the faces that are drawn.

### Two messages in the terminal explained

- `setPowerAudioProfiles` (`0x6884f0`) stores two sounds at `0x9a7340` and `0x9a7344`. No other place in the program has these addresses, so the original never plays them. We ignore the call.
- `Unable to find object: '4966' attempting to call function 'setvalue'` comes from the original's `PlayGui.gui`, lines 44 to 49. The developers saved the numbers of their own text fields in it. A score that arrives before `MsgClientReady` goes to those numbers. Once the display is built, the scores are right, as a join of our own server showed.
