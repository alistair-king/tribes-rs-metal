# In-game HUD comparison

> **Out of date.** This describes the first engine, which was removed on 25 December 2026. The commands in it no longer exist. It is kept as a record.

Use the local installer for PlayGui, GUI profiles, scripts, texture and font data. Keep captures and extracted files outside Git. The installer verifies definitions and resources. It does not establish the final appearance of native controls at runtime.

| Area | Connected | Still to compare or implement |
| --- | --- | --- |
| Status | hudClusterBack, hudCompassBack, compass, sensorHudBack, sensorHud, damageHud, energyHud and HeatHud | Rotated line endpoints and clipping, pulse curves, damage colours, sensor state transitions and mounted views |
| Objectives | HudScoreProfile window, scripted Hunters and CTF counters, local team row ordering and clock, CTF and Hunters scores and Hunters results | Compare clock over the compass on resize, finish DebriefGui and objective markers |
| Aim | retCenterHud, weapon bitmap, scripted ring visibility, ammo text and deployment marker | Compare autoResize, opacity, text alignment and the third-person projection at multiple scales |
| Equipment | Inventory, weapon and backpack panels | Active, depleted, cloaked and unavailable states. Compare placement and clipping |
| Messages | ChatDlg background, scripted resizing, paging and client history, Hunters, standalone and paired CTF MessageHud input and history, DebriefGui chat entry and scrolling, profile colours, alerts, death announcements and scripted HUD mode during the orbit | Saved preferences, markup beyond numbered colour codes, respawn display, input and menu visibility |

## Acceptance checks

1. Compare original and native frames at 640 × 480 and a common widescreen resolution. Record game version, HUD preferences, viewport pixels and logical display scale. Match player pose, equipment, FOV, game type and timer.
2. Check opaque edges and text against a consistent background. Compare offsets from the anchored edges separately from differences inside a control. Record differences before adjusting any layout.
3. Capture timed sequences for damage, healing, jets, cooling, sensor ping, jamming, weapon selection, death and respawn. Check which controls disappear during menus, zoom, third person and score display.
4. Repeat with CTF flags at home, taken and dropped, then Hunters with carried flags, a Nexus return and hoard countdown. Verify icons, names, scores and audio against the same events.

The installer test `cargo test -- --ignored playgui_cluster` covers geometry, bitmap composition and state changes. A matched original runtime comparison is still outstanding.

The installer test `playgui_aim` checks the supplied reticle images, frame and ammo bounds. The edited-script fixture toggles the ring through the client callbacks. The clock shares the cluster’s right and top anchors. Its rectangle overlaps the compass by design in the supplied PlayGui. The desktop uses logical points for these GUI coordinates. Compare placement at multiple scales against matched original frames.


## HudCompass

The stock control at 0x5028b0 uses the horizontal view direction and rotates a set of counted paths about (40.5, 38.5). It draws adjacent pairs with the configured RGB colour and full alpha. The local installer reader identifies the stock executable stream by size, signature and class marker, retaining only the 320-byte drawing table at VA 0x77bea0 in memory. The table has nine paths, including the crossbar on E and four diagonal ticks, for 26 line segments. PlayGui supplies the control bounds and colour.

The local installer test checks the dial dimensions, segment count and selected stroke endpoints at north and east. The diagnostic output at north shows the strokes over the original bitmap. The software rasterizer includes both endpoints. Compare line coverage against a matched original frame at intermediate yaw and verify clock overlap.

## Clock and pack feedback

The supplied HudClock overrides the bitmap draw slot (+0x7c in the 0x779e78 vtable). The routine at 0x4fe8a0–0x4febbc draws centred text without drawing the inherited hud_mistimer bitmap. The 65 by 23 control sits 16 pixels from the right edge and 38 from the top. Use the clock profile, opacity and subRegion, with two pixels subtracted from the font height for centring. The countdown uses truncated minutes and seconds, then seconds and hundredths in the last minute. At expiry it reads 00:00. The timed CTF test checks that the area around the digits stays transparent.

On macOS the short NSBitmapImageRep drawInRect call erased the lower sensor arc even with the transparent clock image. Use explicit source-over compositing. For a visual regression check, render the cluster and then the clock in an AppKit bitmap context at 1× and 2×. Compare against the cluster alone. Both arcs and the side ticks must survive. A software-only composite missed this defect.

PlayGui anchors backpackFrame at the lower right. The original clientCmdsetShieldIconOn, clientCmdsetSenJamIconOn and clientCmdsetCloakIconOn callbacks select the armed bitmap on backpackIcon. Their Off counterparts restore the idle artwork. Jamming also changes the sensor colour inside the compass. The Hunters pack_activation_hud test toggles all three through player input and checks the artwork, dial and menu visibility.

## Sensor warning

GameConnection::sensorPing and GameConnection::sensorJammed now run the supplied SensorHud::update when their inputs change. The control selects the warning colour and explicitly hides the green background during an alert. Previously the pulse faded back to green while the player was still detected. Exercise ping, jam, both, clearing jam and clearing ping. An in-memory edit of the callback changes both visibility and tint in the installer test. The stock HudPulsingBitmap draw at 0x503011–0x50305e uses elapsed time modulo pulseRate, divides by the integer half-period, folds around 1 and multiplies opacity. The local renderer follows this triangular pulse using simulation milliseconds. Verify the clock source and phase against an original client capture. The bar controls use a separate draw routine.

## Bars and warning colours

The installed executable at 0x500f22–0x501057 scales the subRegion width, truncates to whole pixels and handles a one-pixel fill as two pixels. The local renderer clips to the control. Damage and energy use a 93-pixel span. Heat uses 100 in a 93-pixel control.

The damage colour selection at 0x501580–0x501670 uses 0.6 and 0.25 (0x77b328 and 0x77b330). Remaining health at or above 60% keeps the GUI colour. Below that the tint becomes amber, then red at 25% or less. The low-health warning at 0x501941 pulses. Energy at 0x5011f0 does not enable the pulse. Heat at 0x501b70–0x501b86 tests strictly above heatWarning. The warning draw at 0x500fde–0x501054 negates the truncated product in a byte. At opacity 0.8 the 500 ms pulse gives alpha 0 at the start and 52 at the halfway point. Check phase and compositing on the original client.

## Messages and practice hints

Standalone CTF uses the installed global and team bindings and submission scripts. The installer test sends both messages from team two, checks the editor and drains the local player's notice. The paired test separately checks recipients. ChatDlg and DebriefGui share numbered profile colour changes within lines. Tests check UTF-8 offsets and wrapping boundaries, then compare prefix pixels and alpha coverage for a two-colour message.

Direct Hunters and CTF suppress the development status strip and custom cloak and respawn hints. F still enables the benchmark counter. The free preview retains its practice hints. Check visibility during death orbit, score display, camera control and menu transitions against matched original footage. There is no matched Windows capture in this worktree.

## Bottom-left score window

PlayGui places objectiveHud at (8,437) on a 640 × 480 canvas with extent 245 × 37. That leaves six pixels below the control. Its HudScoreProfile supplies gui/hud_new_scorewindow and borderColor (30,59,56). The green frameColor and grey fillColor apply to the fallback. The installed bitmap takes precedence.

The stock executable at 0x50ace0–0x50ad59 loads the profile bitmap and requests one column of three rectangles. The rectangle reader at 0x4b8340–0x4b8568 uses a marker and removes a one-pixel gutter on each side. The supplied 10 × 120 PNG has transparent magenta rows at 0, 40 and 80. Its three source rectangles start at (1,2), (1,42) and (1,82), each 8 × 37. The local decoder assumes this regular spacing. The draw at 0x50add0–0x50ae94 preserves the end caps and stretches only the middle. The centre strip has uniform rows.

The draw through 0x50b17e uses two passes. The first offsets each line by one pixel and rounds the RGB channels scaled by 0.75, preserving alpha. The second uses the profile border colour. The horizontal line starts at half height rounded down plus one. The control insets bound the lines. Hunters requests columns 96 and 132 with no horizontal line. Its unused right section is part of the full PlayGui extent. CTF requests 75, 100 and 133 and enables the horizontal line.

The paired views share score and flag messages. At layout creation each side runs MsgCheckTeamLines with its own team through checkTeamLines and swapTeamLines. Child position writes and setProfile calls control which team appears first. The native overlay now also respects the objectiveHud visibility set by clientCmdTogglePlayHuds.

The objective_skin installer test checks the alpha, end caps, line colours, intersections and team-dependent label positions and profiles. The Hunters round test toggles the menu. Reviewed release panel renders from Dust to Dust and both sides of Dangerous Crossing. Compare the final composited colour, one-pixel line endpoints and text baselines to matched original frames at standard and widescreen sizes.

## Inventory selection

Open InventoryScreen with keypad Enter or Return. Click a favourite, use the list under the ten tabs to switch pages, then use the equipment menus. Up and Down also move between favourites or through an open list. The wheel navigates an open list. Escape closes the list first. Click the name to edit it and use SAVE or Return in the name field to persist the favourite. DONE, Return outside the editor and Escape outside a popup queue the current selection for a station and remember it across offline launches. SAVE also updates the named favourite. The last order is separate so switching away and back retrieves the saved preset. Restoring the queue leaves the spawn kit alone. Selecting another tab reloads that favourite. The temporary practice and motion orders and repair override are outside the original selector.

The client reads gui/huddlgs.gui and gui/guiprofiles.cs with the original shell atlases and fonts. The interpreter executes InventoryScreen::loadHud, setupHud, addLine, onTabSelect, onDone, onWake and onSleep. The popup, list and save callbacks use the inventory and HUD scripts. The native host delivers validated SetLineHud data to the original row creation and hudSetValue callbacks. The station consumes the validated client order, including changes that keep the same favourite number. The client stores the exported favourite fields as data in ~/Library/Application Support/Tribes/favourites.tsv. This is separate from the original ClientPrefs.cs.

The paired CTF test protocol transmits only a stock index. Those clients use the same screen with read-only equipment and no SAVE control. They ignore local overrides so both peers agree. The menu exposes the choices returned by the server script. Support in combat for individual items still depends on their existing native bindings.

Compare title treatment, frame edges, active tab art, type baselines and popup scrolling against matched Windows captures. The text field currently supports appending and deleting ASCII characters. Check pointer recapture in a focused game after DONE, death and debrief.
