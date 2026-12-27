# Tribes development progress

## Current state

Tribes 2 runs from its original scripts. `tribes` opens the original menu, where a player can set up a warrior and host any stock mission in any mode. All seven phases of [the plan](plans/completed/2026-12-24-script-engine.md) are done, and the first engine is gone. The [README](README.md) says how to play, and the [modding guide](docs/modding.md) how to change the game.

## Next

1. Play it. Nobody has yet judged the sound balance, the look of the effects or how vehicles feel by hand.
2. Recordings, then multiplayer: [the plan](plans/pending/2026-12-25-recordings-and-multiplayer.md) is under way. Recordings play to their end (phases 1 to 5), and F3 makes new ones (phase 6), but no person has watched one yet. Several copies play together on one Mac (phase 7), also with delay and loss, and the menus find games in the local network (phase 8). Two people on two Macs still have to try that. Joining original servers is the long-term goal: [the research](docs/internet-servers.md) is done, [its plan](plans/pending/2026-12-26-internet-servers.md) is under way. Server and client scripts already talk only through `connection.rs`, and the format of moves is in `network.rs`.
3. Try more community mods, and write the calls they miss.

## Known gaps

**Engine calls**

- `crates/engine/src/sim/gaps.tsv` lists the functions that do nothing yet or only a part, and `tribes server` prints them.
- `launchDedicatedServer` starts the server only once the game quits, as the stock menu does right after. The original starts it at once, next to the game.
- `installThreat`, `setPersistent`, `setPowerAudioProfiles`, `scopeWhenSensorVisible`, `setPath`, `stripMLControlChars`, `setObjectActiveImage`, `setEnumContent` and `SimObject.save` and `dump` do nothing yet.
- `setInvincibleMode` and `setMomentumVector` are accepted but have no effect.
- What `setSeq` counts is unknown.

**Pictures**

- The rings of the sun in the lens need pictures that the game's own files do not have (`special/LensFlare/flare01` to `03`), so the maps of the game show none. The size of the rings on our screens is an assumption. The glare around the sun itself is missing.
- Buildings do not reflect anything, though scripts describe it (`environment:`). Some of the game's skies name a picture for reflections that is not there, and then nothing shines.
- How light from shots fades with distance is a guess. Up to 16 of them show at once.
- Jammers look like nothing. Marks over beacons leave out the speed of the player, and aim only with grenades and straight shots.

**Interface**

- Text copied in the game does not reach the Mac's clipboard, and the Mac's own pointer replaces the drawn one.
- The mail and forum screens belong to online services that no longer exist. Their frames cannot be moved.
- With `-mission` on the command line the player has no name. From the menu it is fine.

**Rules that are our reading or a guess**

- Speed of a slow fall, the diagonal of terrain squares, zones as boxes, and the hull of scaled vehicles.
- Packets that come after a later one are skipped. We believe the original does the same.
- Bots as pilots are untested.
- Engines of empty vehicles can be heard.

**Gone with the first engine**

- The local match in two windows, and jumping to another time in a recording. Commit `0542038` still has both.

**Multiplayer**

- Only between programs on one Mac. The server browser finds nothing.
- Warnings about locks and homing missiles, and changed skins of the body aren't sent.
- While a mission loads, the server sends up to 8 packets per tick, more than the player asked for.

**Recordings**

- Voices from a microphone are silent. One of our 19 recordings has some.
- Without the mission's terrain file there is no ground.
- Whether the original program plays the recordings we make is untested.
- A recording is only written when it ends, so a crash loses it.

## Earlier notes, about the first engine

ForceFieldBare visuals are now shared by live play, map viewing and playback. The GSI scan found 142 fields in 24 missions. Minotaur uses two permanent orange fields. Verified generator outage and restoration on Desiccator. Next compare scrolling with original footage and address physical zones and trigger events separately.

Loose repair packs now render during playback. Verified ground packs and throws in Beggars Run. Pickup timing uses contact, occlusion and the throw timeout until the complete Item deletion stream is available. Next verify pickup timing against removals and investigate the existing Beggars Run invalid repair object warning.

Recording playback now identifies repair tools separately from weapons. Verified first-person repairs on Beggars Run and remote beams on Surreal. Replay uses the live repair image scripts for equipment health changes. Missing damage events can leave a tool aimed at apparently intact equipment. Next compare recorded damage and repair projectile updates with the reconstructed grid state.

Replay team marker follow-up supersedes the previous marker audit. Infer the shared packet ghost index width, parse optional movement headers and bind ghost indices to roster targets. Surreal nearby camera-facing living track coverage recovered from about 20% to 94%. Next verify remaining rare changes against complete scope removal and team transfer messages.

Surreal replay no longer assigns one roster ID to multiple simultaneous live tracks in the local audit. Short and all-zero prefixes had allowed stale friendly markers on unrelated players. More actors now lack a marker after uncertain gaps. Next decode complete per-packet ghost indices, extended player headers and scope removals.

Replay now shows dropped CTF flags in flight and at rest until pickup or return. Beggars Run Metal frames verified the handoff. Six matching maps supplied initial positions in 225 of 234 nonempty drop windows. Next investigate short delta-only drops and late joins.

Replay mounts CTF flags on the animated carriers, restores team cloth colours and uses recorded jet input for armour poses and nozzle exhaust. Verified on Surreal and Beggars Run, including seeking. Carrier tracking still depends on the initial roster and inferred ghost identities. Next decode dropped flag world positions, late-join state and coasting animations.

CTF replay now plays drop and return sounds, including simultaneous flag events. The eight recordings yielded 342 drops and 223 returns. Next use the decoded events to show flag status in the objective HUD and check initial state for late joins.

CTF playback now plays team-specific flag pickup and capture sounds from recorded messages. Eight local recordings yielded 392 pickups and 50 captures. All capture ticks matched score changes. The Beggars Run viewer verified four playback cues, repeated frames and rewinds.

CTF playback now shows team totals in the original lower-left objective HUD. The eight local recordings supplied absolute scores. Rewind and debrief checks passed. The initial values default to zero until messages arrive and the flag status is blank. Next decode starting scores for late joins and server-specific team labels. TWL-Damnation and TWL-Drifts still lack matching installed terrain.

The viewer now renders the controlled player's green mortar trail and uses the Landspike and Spider Clamp projectile definitions shared with live play. Fixed inventory stations, pulse sensors and turrets show progressive DTS damage and wrecks. Replay uses the initial friendly sensor group when unambiguous. Beggars Run shows green smoke at 60.8 seconds and a fixed sentry wreck at tick 18708. Next investigate authoritative fixture damage and repair updates from other players, plus fixed turret activation during replay.

Landspike and Spider Clamp packs now work in human CTF through the stock inventory, placement and firing scripts. Replay displays deployed turrets and reconstructs 4,633 matching shots across seven recordings. Next decode explicit ghost removals and barrel updates between shots, then check moving-target impacts. Fixed mission turrets retain their existing behaviour.

Replay now carries the controlled player's last confirmed armour into the matching body when the death camera takes over. Verified heavy armour across the 25 Beggars Run transitions with known class, including a close camera and delayed death update. Unknown class, initial scope and full ghost lifetimes remain open.

Replay weapon images now use the observed datablock order independently of packet framing. Beggars Run recovered 107 local mortar selections and 153 reconstructed mortar shots. The other six recordings retained their mortar selection counts. Combined slot-zero and pack updates now decode for local and remote players. Deduplication respects camera resets and control changes, and remote gear inheritance checks location and target identity. All seven recordings retain their mortar selection counts. Next resolve unknown pack images such as 747 and track complete ghost lifetimes from the recording.

Replay bodies now survive one-bit identity hint shifts and resume after longer gaps when settled. Two initial disabled Player layouts enter in the final death pose. Metal playback verified Riverdance ticks 5636 and 8421–8630 including rewind. Next resolve remaining initial variants and track ghost creation, updates and removal using packet-specific index widths. Hints and animation labels remain approximate.

Replay map selection now uses the recorded TerrainBlock and installed mission terrainFile declarations. Explicit map overrides still take priority. Filename matching covers recordings without a recognised terrain record and helps distinguish missions sharing terrain. Verified all seven local examples, including renamed inputs. Six scenes loaded. TWL-Drifts.ter needs a matching installed mission and terrain.

H places a scripted beacon or switches the one under the reticle. F9 toggles beacon markers, Shift-H toggles hitboxes. Hunters needs a station visit first. Both recording layouts now show BeaconObject transforms and friendly HUD markers. Next investigate delta-only type changes and deletion with a known placement sequence. Current playback can retain a destroyed beacon. Verify the inferred mode bits and HUD spacing against original footage.

Live and replay team arrows now follow the animated head at close range, with the tip gap capped at half the scaled marker height. Controlled Metal comparisons preserved long-range markers for all three armours. Check steep overhead views and low poses when comparing to original footage.

Recordings now show the viewed player's weapon reticle from the installed weapon callbacks and PlayGui artwork. Confirmed zoom, weapon swaps, observer transitions, fixed station service and rewind across all three files. Ammo text remains blank until recorded inventory amounts can be decoded reliably.

Portable station visits in recordings now run the installed trigger and service scripts for the recorder and other tracked players. The original Activate1 animation and FieldActivate sound use a seekable timeline. Check Riverdance around 1:35–1:37. Visits are inferred from armour overlap. Next decode authoritative station ownership, damage, thread starts and deletions to distinguish refusals from visits.

Recorded deployment rejections now run through the script message callbacks. Newly observed portable stations play the spatial deploy clip. Check Riverdance at 1:23.97 for interference from another station and 1:32.29 for success. Next distinguish actual serverPlay3D events from late station arrivals and decode string updates spanning packets.

Recording playback now supports F for the same 60 FPS and uncapped modes as live play, including while paused. Verified both directions on Surreal.

Replay now links initial player targets to short movement updates and draws deployed inventory stations. Check Surreal around 0:17 for enemy arrows and 8:07.68 for a portable station. All three local recordings show both marker colours in Metal. Unknown affiliations remain unmarked. Next decode reliable ghost deletion, changes to target slots and station service events. The station timeline handles observed replacements and backwards seeks, but a destroyed station may linger.

The top-left ChatHud now receives local V captions and historical voice, team and global messages. Page Up/Down scroll and Shift+P cycles the original sizes in playback. Verified 272 Riverdance, 959 Katabatic and 383 Surreal lines. Red arrows use 1.8× and green 1.4× the previous dimensions. Follow up on dynamic string handles and missing target identities.

Team arrows now use the installed navHud triangle and DefaultGame sensor colours. Live play uses the existing team mask. Replay uses initial snapshot target slots and the nine-bit target on supported player updates. Unknown tracks stay unmarked. Next decode target changes and persistent ghost identities across gaps, then compare sensor visibility with the stock client.

Recording playback now schedules historical CannedChatMessage events on the local move timeline and uses the original voice banks and pitches. Confirmed 166 Riverdance, 557 Katabatic and 150 Surreal calls. Quick checks are Riverdance at 0:09, Surreal at 0:13 and Katabatic at 0:33. Script callbacks handle message audio and a later call from the same sender interrupts the earlier clip. The V menu remains independent. Next decode the complete event stream, including dynamic string table updates, reliable ordering and spatial animation calls.

V opens the scripted voice menu during live play and .rec playback, including while paused. All 22 pages and 148 command entries resolve against the installer. VGS plays Shazbot, VGCG plays Good game and VVY plays Yes. Local playback uses Male1. Sending team/global radio to peers remains outstanding. No remote delivery, AI orders or animation callbacks in this pass.

Recording playback and inspect-rec now recover complete blocks from prematurely ended DEFLATE streams in memory. Both packet flag variants work. Original Riverdance opened directly with 1845.632 seconds recovered and matched the separately repaired copy frame for frame. Existing Katabatic and Surreal recordings remain intact. Recovery cannot restore missing bytes. Continue with authoritative ghost updates for player and equipment state.

Replay plays scripted weapon activation clips and reconstructs fixed equipment damage from the camera player's shots. Katabatic has a mortar switch near 1:12 and station wrecks near 1:19 and 1:22. Metal and audio probes verified both demos, including restoring the pads and their hum on rewind. The installer test covers generator damage across a life change. Next decode authoritative equipment damage, repairs and remote shot trajectories from ghost updates. Keep reconstructed state as a fallback.

Replay audio now includes distance-filtered remote fire independent of the visible actor list, mission emitters, interior ambience, generator hum, breath, ski and jet loops and local and nearby footfalls. Both demos passed Metal playback, pause, resume and seek checks. Listen for Katabatic's generator at the opening and the outdoor loop at 0:13. Surreal has no generator placements. The longer weapon falloff is an estimate for replays. Next verify actual remote fire events and fixture state changes against the ghost stream.

Replay smoothing committed in f90a94d. Both demos now show multiple armour classes and backpack models, play directional weapon and projectile audio and animate fixed inventory stations along the recorded camera player's path. Original station callbacks run offline. The current decoder still misses updates and uses an eight-bit ghost hint for matching. Next decode variable-width ghost creation, changes and removal from a proper packet cursor. Check identity through crossings, death and station visits. Surreal has 134 estimated deaths.

Verified v4 protocol 48 Katabatic and protocol 51 Surreal playback. The older file includes a 32-bit timestamp on every block. Use the snapshot cursor to align the recorded moves to server corrections. Dotted names and space-separated match titles now resolve installed maps automatically. The Katabatic demo has a mortar shot near 1:17. Untested protocols still get an explicit error.

Use `target/release/tribes play FILE [MAP]` or `target/release/tribes inspect-rec FILE`. Space pauses, arrows seek five seconds, N advances to the next reconstructed shot, R restarts and Esc exits. The supplied Surreal demo yields six local weapon types, 414 local mount changes and 134 tracked remote death actions. Verified the sniper at 0:28, Shocklance at 0:44 and a death near 0:48 in Metal. Remote weapon models follow recognised image updates and disappear during non-looping death animations. The decoder handles common packet layouts only. Next recover the snapshot image table and class identities, model-specific action indices, pack and ammo state, and confirmed projectile events. See docs/development-log.md for assumptions.

Profiled four-bot Hunters and reduced redundant collision checks. See docs/development-log.md for release measurements. If hitches remain, capture live AppKit frame times around close combat and separate simulation, audio and Metal costs.

Stackable crates now use the original DTS collision geometry in the shared simulation. Checked side contact, landing and static ray hits in Agents of Fortune. Other decorative TSStatic props remain outside this change.

Static foliage now uses the DTS material flags for cutouts. Verified the orange xorg5 tree from Agents of Fortune and Talus with a side-by-side Metal render. See docs/development-log.md for the mixed-material and generator checks.

The inventory shell now preserves the original bitmap colours and draws separate title caps, field layers and active tab joins. All twelve first-person models sit further back. The attached Juggernaut Deployer screenshot exposed a stepped panel edge. Fixed and checked with the weapon list open and closed. Compare weapon framing against matched footage when available. See docs/development-log.md for the measured change.

Return or keypad Enter opens the original InventoryScreen layout. The installer scripts construct the controls, validate dropdown edits, save names and orders, and drive station purchases. Done queues the edit and remembers the last order for the next offline launch. SAVE updates the named preset. The restored order is ready at the next station before opening the menu. Local saves live under ~/Library/Application Support/Tribes/favourites.tsv. Paired CTF supports stock tab selection only. See docs/hud-parity.md for input and remaining comparisons.

Hunters dropped flags now show their scripted target skins. The installer test hunters_flag_skins covers values 1, 2, 4 and 8 and changes the script in memory to verify the binding. The mounted model retains the base cloth. Compare in-world lighting with an original client when available.

The top-right clock now draws only digits over the sensor with explicit AppKit source-over blending. Both sensor arcs survived 1× and 2× checks. Hunters pack input tests verify shield, jammer and cloak icon changes plus the jammer’s compass feedback. Next compare the pulse and clock against matched original frames. Other work stays paused.

Hunters follow-up fix — station loadout changes now reach the numbered weapon and wheel callbacks. The installer regression `hunters_station_weapon_keys` exercises a heavy favourite followed by a light one. Relaunch the game to use the rebuilt binary.

The previous HUD pass restored the bottom-left score window from HudScoreProfile, enabled the original CTF team ordering callbacks and restored scripted menu visibility. The release build runs with `target/release/tribes hunters dusttodust --bots 4`. Check docs/hud-parity.md for the stock control evidence and remaining comparisons. Exact appearance is unverified without matched original-client frames.

The human CTF local prototype covers the core play loop. Run `cargo run --release -- ctf dangerouscrossing --solo --team 2` for bot-free offline play. Use either side. Omitting --solo retains the existing 2v2 practice mode. [Paired desktop CTF](docs/local-ctf.md) runs two bot-free clients on loopback using --host-local PORT and --join-local PORT. Bot navigation is paused in a separate local stash after b773822. Preserve the user edit in AGENTS.md.

Base client movement evidence and a headless move codec are in docs/move-evidence.md and src/network.rs. Original controls feed test connections. No verified TribesNext session yet. Direct CTF now runs playerSpawned and inventory scripts for the local kit. Direct CTF uses 1–6 for carried slots, the wheel to cycle, L for designation and R for the pack. Headless HumanMatch exercises two independent movement streams in one CTF mission with no AI. Client move fields and processed-input acknowledgements pass in-memory and localhost UDP checks. Both human streams now support scripted spawn equipment, weapon selection, shared combat, death scoring and independent respawns. Original flag and stand markers are projected in the player HUD. Station deployment, access, sensor ownership and favourites now use the selected team. Two players can throw and return flags and kill a carrier in the shared simulation. The first server feedback groups and original damage flash are covered. The original incoming missile warning callbacks and tones are connected. The station favourite initializes via setUpFavPrefs and loadFavorite. Both visitors now share the station grid with separate orders. Both views now sample human animation and flag mounts. Server tracking, locks, control headers and visibility are decoded through FOV for uncorrected updates. Corrections stop at the class payload. Both players now damage a common set of stations, sensors, turret bases and generators. Both players execute timed grenade and mine controls with independent trigger state. Direct CTF uses Q for repair kits and Ctrl-K for a scripted death with the stock respawn delay. Two desktop windows now exchange moves and check health and positions on loopback. Both windows now accept pack and designator controls, share gear pickups and take fixed turret hits. One window has input focus at a time. Simultaneous remote play, full vehicle support and audio parity remain outstanding. Verify TribesNext separately. Original visual parity remains unverified.

## Current mode

- Hunters runs missionLoadDone and uses a registered ClientGroup. Use `cargo run --release -- hunters dusttodust --bots 4` for four opponents. Default one, supported request range 1–12. Independent tasks, steering, aim, weapon scripts, kills, physical drops, flag scoring and respawn slots are wired. Tests exercise simultaneous runners on Dust to Dust, Escalade and Rimehold. Rimehold now uses its mission entrance markers for the underground Nexus. A 25-minute four-bot match produced an autonomous three-flag return, a seven-point winner and successful replay. Check outbound navigation and stalled station approaches, including Rasp and Escalade.

The requested stopping point is after Hunters and the in-game HUD. Keep CTF bot navigation and networking paused. The four-bot release check ran on all 12 individual maps. Rasp and Escalade now account for covered inventory approaches and runner width on repair pads. See docs/hunters-ai-evidence.md for the Rimehold returns, results and replay. Bot routing remains approximate.

- Run `cargo run --release -- check-hunters` for the isolated script and mission checks. All twelve individual maps start with their Nexus, spawn spheres, node tables, script-selected equipment and teams. Run `cargo run --release -- hunters dusttodust` for the valley return or `cargo run --release -- hunters escalade` for stations.
- Each opposing bot uses all eight script-registered tasks (including turret evaluation, with no eligible fixed target verified) for Hunters objectives, patrol, engagement, taunts, mine detection, inventory and mission item pickup. Scripts choose weapons, record attacks and control the delayed taunt. Tests cover flag collection, a platform return and a jet-assisted valley return. Fixed stations expose their live power and trigger geometry. A bot can select equipment, wait for a player and repair. Its death releases the pack through the shared throw code.
- Kills, respawns, physical drops, Ctrl-F, Nexus scoring, yard sales, hoard, area boundaries, no-camping, countdown, game-over, same-map replay, pickup sounds, flag mounts and objective counters are connected.
- Kits, repair patches, ammunition, mines and grenades use scripted pickup and respawn. Static weapons and packs now use the shared transfer scripts. End-of-match ranks and the results pane run through the original callbacks. Click Continue or press Escape to replay the local map. F2 opens the live scripted scoreboard. Nexus return and denial particles follow the original emitter callbacks. Nexus geometry, lights and image lists now follow the script threads and asset keys. Add `--greed`, `--hoard` or both to the Hunters command to enable the installed mode rules. Short matches may disable Hoard through initGameVars. AIEngageTurretTask has no eligible fixed turret in the individual maps. Additional opponents, routes, full debrief screen, effects and Team Hunters remain open. See the development log for assumptions and verification.
- The PlayGui status cluster with the original rotating compass paths, scripted sensor visibility and tint, centred aim controls and top-right clock are connected. ChatDlg shows the recent client messages with profile colours and wrapping. Paired CTF routes pickup and capture text and sounds to each recipient. Hunters getPathDistance uses the same graph as movement with a direct-distance fallback. Hunters now schedules weight and monitor callbacks separately. See docs/hunters-ai-evidence.md for the provisional outer tick. AIInit now creates mission sets and AIMissionInit registers supported items and stations. Visibility now uses bounded grid traversal. DebriefGui now uses its wake, sleep and resize callbacks plus shared client history. Recovery now reaches scripted inventory purchases on Agents of Fortune and Fracas. Tested the raised deck exit and ridge on Agents of Fortune and the lower corridor on Talus. Check longer routes with active players. Debrief chat and results scroll independently under the pointer. DebriefGui::onWake now supplies the loading text and value to the original progress control. U opens the original debrief chat entry. Return sends locally and Escape cancels. Disconnect uses the supplied confirmation dialog and closes the local window on Yes. The loose startup script selects the background using the installed client default. The untitled pane and both vertical scrollbars are connected, including arrow, track and drag input. Debrief and confirmation button hover highlights and sounds are connected. Shift-P cycles the scripted chat heights while P retains the preview toggle. Page Up and Page Down browse the live log. In Hunters use U to chat, Return to send, Escape to cancel and the arrow keys for message history. Standalone and paired CTF support U for global and Y for team chat. DefaultGame::displayDeathMessages now feeds both modes. The player now uses playDeathAnimation and setOrbitMode while dead. Paired CTF renders the opposing body during the respawn wait. The match now executes playDeathCry for nearby voices. The Hunters bot now plays its death action during respawn without a live hitbox. Verify original frames. See docs/hud-parity.md for remaining comparisons. Use supplied GUI definitions, callbacks, profiles, fonts, bitmaps and sounds. Compare matched resolution and game states against original captures before claiming visual parity.

## Capture the Flag

- StaticShapeData and Sensor callbacks register detection profiles and start or pause the stock ambient clips. Titan stops and resumes on generator outages. Archipelago stays powered. Sensor targeting and visibility propagation remain open.

- Beggars Run plasma fire now hits stationary and crossing players in the installer test. Cover appearing after target selection prevents fire. Native lead uses constant velocity and speed in the starting medium. Comparison with the original remains open.

- CTF movement uses the negative-size DTS details of both stationary turret bases. Weapon sweeps retain combat object identity. Animated barrel and changing wreck collision remain open.

- Turret bases and barrels use DTS Visibility tracks. Large turret destruction adds a plasma burst and a shockwave at the impact height. Sentries use the disc burst. Both play ShapeExplosionSound.

- The CTF repair image package records enemy repairs. A completed friendly turret repair reaches objectRepaired, the original team checks and score refresh.

- CTF package callbacks award turret and generator destruction credit. A disabled turret keeps the previous attacker when the supplied damage callback leaves lastDamagedBy unchanged.

- Fixed turret bases use oriented DTS bounds, shared shield and firing energy, scripted damage, radius explosions and repair. Separate barrel bounds are outstanding.

- Titan ELF turret callbacks drive recharge changes and scheduled health damage for the local player and bots. Power loss releases the beam and both sound loops.

- Direct practice launch picks team drops, starts mixed objectives, and keeps combat enabled through CTF respawns. The roster size and light practice actors are review defaults.
- MissileBarrelLarge uses scripted target selection and projectile configuration. Raindance coverage checks short-range exclusion and a guided hit on the local player.

- PlasmaBarrelLarge fires on Beggars Run. The bolt explodes at water contact and dispatches onExplode for damage, cover checks and impulse.

- The stock turret retaliation task now participates in weight evaluation. Only deployed turrets set its damage fields. Actual deployable placement, cover movement and return fire remain open.

- AA barrels shoot paired tracers after heat acquisition. Shot two follows the original graph even after a target cools.

- SentryTurretBarrel dispatches ShapeBaseImageData::onFire. Its bolts use the supplied damage type, armour and shield rules, flare assets and spatial sounds.

- Live and headless CTF share animated Mount0 and Muzzlepoint transforms. The all-map test checks travel limits, rate limits and world aim for all 50 turrets.

- Turrets animate their original Activate and Deploy clips. The mounted barrel supplies polling, extension and idle times.

- TurretData::selectTarget now receives line-of-sight and sensor results. GameBase::isPowered reads the turret’s actual mission group.

- The CTF scene now loads 50 turrets across 11 missions. The installer checks original team membership and barrel layouts.

- AIPickupItemTask evaluates dropped packs and weapons. Shared contact tests and the existing script-based transfers award items to practice actors.

- AIDetectMineTask uses the original AI mine set. A moving runner can stop, face a deployed mine and fire a disc chosen by AIChooseObjectWeapon.

- The original taunt task can interrupt an objective after a kill. A nearby enemy suppresses it. The existing scheduled voice path plays the selected clip.

- J enables fire between opposing objective actors as well as against the player. The CTF respawn script registers five default AI tasks and retains them for each client.

- AITouchObject and AIDefendLocation run their supplied weight and monitor callbacks, with line of sight, recent sightings, cloaking and engagement target state. The J toggle enables firing. With J enabled AIEngageTask can take priority, investigate the last sighting and release the client to the objective.

- Entering objective practice equips runners and guards through DefaultGame::playerSpawned and equip. Death and reset reissue the kit. Returning to stationary practice restores the range armour and weapon.

- Run `cargo run -- check-ctf` to exercise the original CTF flag objective, collision, team skin, pickup, capture, score and reset callbacks for both teams. The offline check covers Archipelago, Dangerous Crossing, Raindance, Titan, Katabatic, RiverDance, Minotaur, Tombstone, DustToDust, BeggarsRun and Sanctuary.
- Live — `cargo run --release -- view dangerouscrossing` or use katabatic, archipelago, titan, raindance, riverdance, minotaur, tombstone, dusttodust, beggarsrun or sanctuary. Press P to place the player. Touch the enemy flag and bring it to your home flag. Tab shows the carried flag. Ctrl-F throws it. Captures, death drops, returns, cooldowns and score-limit resets use the CTF scripts. Offline practice repeats the current map.
- Completed — CTF team spawn selection uses the original mission spheres and terrain .spn records on death. P still places the player manually. Indoor facing and vehicle occupancy are approximate.
- Completed — the CTF objective HUD displays live team scores and flag status from original client callbacks, PlayGui controls and font assets.
- Completed — mission exits, re-entry, delayed out-of-bounds losses and flag liquid entry execute the supplied callbacks.
- Completed — exterior stands play the original activation sequence under script control.
- Completed — CTFGame and DefaultGame missionLoadDone initialise teams, sensors, scores, spawn sets, flags and recurring camping checks in the offline objective scene.
- Completed — Katabatic uses its observer position and yaw, original terrain, ice sky and Snow precipitation.
- Completed — F2 opens the live CTF scoreboard. Escape or F2 closes it. Team and local personal scores refresh via the server HUD schedule.
- Completed — practice clients join team ranks and CTF kill scoring uses scripted defence, suicide and carrier checks.
- Completed — friendly and enemy practice actors interact with flags, including mounted flag poses, alerts, scoring, returns and death drops.
- Completed — scripted AI objective queues use authored Katabatic objectives and in-memory flag objectives from the supplied builder on the other four maps.
- Completed — AIChooseObjective handles runner assignment, equipment checks, priority and task replacement.
- Completed — M now includes CTF motion after Run on CTF maps. Scripted movement aims directly at the flag or waits when instructed.
- Completed — Katabatic runners use the supplied interior navigation graph and take both flags in separate collision tests.
- Completed — outdoor A* uses the Katabatic grid and terrain slope, verified on a 96-metre detour.
- Completed — both teams run from home through the enemy base and back for 101 points in separate Katabatic light-armour tests. Scripts choose objectives. Collision and jet probes guide offline movement.
- Completed — mission startup sends ordered power calls and inherited supply to the shared grid.
- Completed — vehicle total resets, marker traversal and AI activation execute at startup.
- Completed — AI flag capture events, spatial voice playback and scripted team radio. Desktop listening remains open.
- Completed — scripted match time limits, countdown messages and the original PlayGui clock control.
- Completed — CTF runner jumps, jet poses, falls, landings and animated nozzle exhaust.
- Completed — six more CTF missions with authored navigation graphs.
- Completed — Sanctuary’s ten water volumes, including terrain and rain GPU checks.
- Completed — scripted AI purchases at fixed inventory stations, with equipment fields, armour and Energy Pack recharge.
- Completed — a BeggarsRun light runner descends from the home flag deck, buys its Energy Pack and returns the enemy flag for 101 points in a single simulation. Other approaches and weight classes still need coverage.
- Completed — practice packs, scripted inventory clearing, item limits, weapon slots and ammunition checks. The light BeggarsRun runner equips a chaingun from the actual purchase. Practice return fire also supports purchased plasma, mortar and blaster projectiles.
- Completed — ShapeBase use, game weapon permission, weapon, ammo, hand item and pack inventory callbacks now run for CTF practice clients. Pack visibility and recharge consume the mounted item.
- Completed — M cycles through Still, Walk, Run, CTF and Defend base. Both teams get flag defence tasks from their own queues. BeggarsRun has a tested inventory trip and return to guard duty. Authored generator guard objectives participate alongside flags on Katabatic, RiverDance and Tombstone. J still controls practice fire.
- Completed — AIChooseEngageWeapon selects return-fire weapons for equipped opponents. Ammo is synchronised before reselection.
- TR2 is paused by request. Unfinished bonus audio wiring is preserved in the local Git stash named `Paused TR2 bonus audio wiring after f15c0ba`. Do not apply automatically over CTF changes.

## Work queue

- Completed — multiple flares, cover, position locks and flare expiry. See docs/seeker-evidence.md for static observations and offline traces. Original runtime comparison remains open.
- Completed — terrain probes, final approach and missile timing evidence in docs/seeker-evidence.md.
- Completed — unset local reads, vehicle heat and liquid callbacks for unoccupied vehicles.
- Completed — Alcatraz, rotated interiors and stationary mission vehicle locks.
- Completed — scripted vehicle damage, shields and destruction state.
- Completed — onAdd, target registration, mounting flags and recharge for Alcatraz.
- Completed — scripted mission start and forced MPB deployment with mounted station and turret.
- Completed — mobile station trigger, sequence callbacks and service across player resets.
- Completed — spatial deployment and activation audio for the mobile base.
- Completed — mobile base deployment poses and scripted visibility.
- Completed — unoccupied vehicle destruction callbacks, area damage, power loss and scheduled removal.
- Completed — vehicle blast clip, smoke and spatial sound.
- Completed — scripted removal, team slot release and target cleanup.
- Completed — concussion weapon drops, loose model rendering, collision callbacks and scripted pickup.
- Completed — fallback throws call Game.shapeThrowWeapon through the mode superclass.
- Completed — script-selected TR2 packages and headless firing checks for seven weapon images.
- Completed — Training 1 and 3 previews, terrain repetition, ice assets, extra terrain layers and Shrike image mounts.
- Completed — inherited image tables and scripted paired gun trace for the Shrike.
- Completed — Shrike seat, eye, mounted gun and muzzle transforms. Headless vehicle entry and dismount callbacks.
- Completed — live boarding, pilot camera, trigger input, dismount and scripted remount delay.
- Completed — paired world tracers, armour and shield damage, directional firing and projectile audio, crescent impact particles.
- Completed — Shrike thrust, lift, damping, boost, energy, hull translation, static contact probes and inherited shot velocity. See docs/flight-evidence.md.
- Completed — mouse steering, roll, cockpit and external rotation, engine and jet loops.
- Completed — VehicleData::onImpact, nested damage and spatial crash sounds.
- Completed — occupied vehicle radius exclusion, scripted forced dismount, ejection impulse and crash damage.
- Completed — scripted weapon removal, empty hands, loose weapon pickup, auto-equip and Shrike exit fallback.
- Completed — scripted station slot selection on exit and power loss.
- Completed — practice team assignment, base shocklance friendly hit and ELF recharge tests.
- Completed — TR2 ally and enemy lance contacts, early return energy, hand throw and fuse scheduling in isolation.
- Completed — TR2Game::playerSpawned, equip, role item changes and remembered ammo.
- Completed — automatic single-client TR2 role selection, zone boundaries, team capacity and armour changes.
- Completed — TR2Game::createPlayer, single-player ranking, spawn state, sensor group, timed protection and numeric transform comparisons.
- Completed — original TR2 marker selection, team setup, control and knockdown spawns across eight missions.
- Completed — TR2 offline terrain previews with script-selected team-one camera transforms.
- Completed — TR2 goals, poles, billboards and launchers resolved from mission datablocks.
- Completed — precise signed masks, both missionLoadDone callbacks and role checks at all 16 goals.
- Completed — TR2 flag objective initialization, non-colliding home flag and script-scheduled role updates in check-tr2.
- Completed — live scheduled TR2 role changes with authored armour models, gravity, movement, health and jet energy.
- Completed — TR2 bounding boxes, movement contacts and rig eye height.
- Completed — live TR2 weapon inventory, state graphs, onFire and projectile values, role removal and team laser.
- Completed — TR2 hand inventory, recharge callbacks, live throws, collision and detonation.
- Completed — TR2 armour profiles and damage package, recent hit delay and match clock.
- Completed — diagnostic flag collision, possession, carrier health, timed scoring and hot-potato requests.
- Completed — charged passes, possession timer cancellation, automatic flag fade and return in the diagnostic.
- Completed — live TR2 pickup, hot-potato damage, Ctrl-F pass, world flight, return and mesh translation.
- Completed — original TR2 flag gauge creation, timing, message handlers and client throw commands.
- Completed — mounted TR2 flag on the animated third-person skeleton.
- Completed — mission mesh contacts, TR2 goal validation, scoring and reset callbacks. Scoring tests seed the jackpot.
- Completed — indexed ScriptObject constructor fields, bonus table execution and scripted category registration.
- Completed — script-driven catch bonuses, jackpot changes, history reset binding and timed client sound requests.
- Deferred — present TR2 bonus audio and preserve scores across respawn. Mixed liquid types and distinct textures in one mission remain open.
- TorqueScript — audit native gameplay decisions, missing callbacks, package activation, scheduling and inventory. Open weapon work includes TR2 match integration, team damage and role transitions.
- Interface — expand the original GUI loader beyond the selected PlayGui elements. Replace temporary menus and controls with supplied GUI definitions, scripts and assets. Verify layout, input, audio and presentation on Apple Silicon.
- World and gameplay — track movement and collision evidence, missing maps and effects, vehicles, mounted weapons, turrets, game modes, team systems and bots. Preserve tested movement and firing feel.
- Networking — establish original timing, precision and prediction evidence before selecting a network model. Keep the simulation independent. Verify TribesNext compatibility separately.
- Verification — run formatting, strict Clippy, portable and separate installer tests, native checks and release builds. Track original-engine and desktop uncertainties in docs/development-log.md. Commit and push each verified breakpoint.

## Resume

Read AGENTS.md, this file, the end of docs/development-log.md and docs/weapon-roadmap.md. Check git status before editing. Original installers, assets and caches stay local.
