# In-game HUD comparison

Use the local installer for PlayGui, GUI profiles, scripts, texture and font data. Keep captures and extracted files outside Git. The installer verifies definitions and resources. It does not establish the final appearance of native controls at runtime.

| Area | Connected | Still to compare or implement |
| --- | --- | --- |
| Status | hudClusterBack, hudCompassBack, compass, sensorHudBack, sensorHud, damageHud, energyHud and HeatHud | Compass bearing markers, glyph spacing, pulse curves, damage colours, sensor state transitions and mounted views |
| Objectives | Scripted Hunters and CTF counters and clock, CTF scores and Hunters results | Clock position on resize, live Hunters scores and the rest of DebriefGui, objective markers |
| Aim | Weapon reticle images and deployment marker | reticleHud, reticleFrameHud and ammoHud layout, scaling and colours. Remove extra centre dot and temporary ammo card when covered |
| Equipment | Inventory, weapon and backpack panels | Active, depleted, cloaked and unavailable states. Compare placement and clipping |
| Messages | Match events, alerts and death instructions | Original chat, notices, respawn display, input and menu visibility. Check for debug overlays |

## Acceptance checks

1. Compare original and native frames at 640 × 480 and a common widescreen resolution. Record game version, HUD preferences, viewport pixels and logical display scale. Match player pose, equipment, FOV, game type and timer.
2. Check opaque edges and text against a consistent background. Compare offsets from the anchored edges separately from differences inside a control. Record differences before adjusting any layout.
3. Capture timed sequences for damage, healing, jets, cooling, sensor ping, jamming, weapon selection, death and respawn. Check which controls disappear during menus, zoom, third person and score display.
4. Repeat with CTF flags at home, taken and dropped, then Hunters with carried flags, a Nexus return and hoard countdown. Verify icons, names, scores and audio against the same events.

The installer test `cargo test -- --ignored playgui_cluster` covers geometry, bitmap composition and state changes. A matched original runtime comparison is still outstanding.
