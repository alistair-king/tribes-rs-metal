# Tribes development progress

## Current checkpoint

Vehicle liquid callbacks verified after c4449d6. The latest build passed 177 portable and 91 installer tests, strict Clippy, native syntax, formatting and release compilation. The active branch has a user edit to AGENTS.md. Preserve it separately from implementation commits.

## Work queue

- Completed — multiple flares, cover, position locks and flare expiry. See docs/seeker-evidence.md for static observations and offline traces. Original runtime comparison remains open.
- Completed — terrain probes, final approach and missile timing evidence in docs/seeker-evidence.md.
- Completed — unset local reads, vehicle heat and liquid callbacks for unoccupied vehicles.
- Next — mission vehicle loading and live targeting. Training 3 has a ScoutFlyer, Training 1 has a MobileBaseVehicle and Alcatraz has two vehicles.
- TorqueScript — audit native gameplay decisions, missing callbacks, package activation, scheduling and inventory. Next weapon work includes concussion pickups and separate TR2 variants.
- Interface — expand the original GUI loader beyond the selected PlayGui elements. Replace temporary menus and controls with supplied GUI definitions, scripts and assets. Verify layout, input, audio and presentation on Apple Silicon.
- World and gameplay — track movement and collision evidence, missing maps and effects, vehicles, mounted weapons, turrets, game modes, team systems and bots. Preserve tested movement and firing feel.
- Networking — establish original timing, precision and prediction evidence before selecting a network model. Keep the simulation independent. Verify TribesNext compatibility separately.
- Verification — run formatting, strict Clippy, portable and separate installer tests, native checks and release builds. Track original-engine and desktop uncertainties in docs/development-log.md. Commit and push each verified breakpoint.

## Resume

Read AGENTS.md, this file, the end of docs/development-log.md and docs/weapon-roadmap.md. Check git status before editing. Original installers, assets and caches stay local.
