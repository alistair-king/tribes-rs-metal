# Weapon implementation queue

> **Out of date.** This describes the first engine, which was removed on 25 December 2026. The commands in it no longer exist. It is kept as a record.

The base game's `scripts/inventoryHud.cs` lists ten standard weapons in `$InvWeapon[0..9]`. The offline viewer supports the chaingun, spinfusor, grenade launcher, fusion mortar, plasma rifle, blaster, laser rifle, ELF projector, shocklance and missile launcher. All ten have an offline first pass. The targeting laser is a separate utility.

## Next milestone

Concussion drops now run weapon throw and pickup callbacks. Weapons outside the random selection list use the scripted game-mode gate. Mobile station service now works after both scripted deployment sequences. Deployment and activation sounds are connected. The body, turret and station animate in player mode. Destruction callbacks now apply area damage and schedule removal. The explosion clip, smoke and spatial audio are connected. Alcatraz now exercises mission vehicle acquisition and water cooling. The [flare and terrain comparison](seeker-evidence.md) records the current offline traces and static observations. Compare with original gameplay traces when available.

## Desktop review

Run `./target/release/tribes view alcatraz`. The starting camera faces the mobile base. Check the sloping bridges, water and wind. Enter player mode, select the missile launcher with K and aim at the dry mobile base from clear ground. Check both tones and the missile impact. Vehicles are stationary. Damage and loss of lock work in simulation. The shield flash and wreck model remain pending.

Run `./target/release/tribes view raindance --lava` to test liquid damage. Place the player on the bank with P, enter the river briefly and jet clear. Check that damage stops, then try a longer dip. Only the liquid type changes in memory. The river retains its usual appearance and movement settings.

From the bank in the lava preview, throw a standard grenade with G, a mine with B or a loose pack with Ctrl-R into the river. Check that the item disappears without exploding, deploying or returning to inventory. Repeat on normal Raindance to check the fuse, mine and pickup behaviour in water.

Queue INFILTRATOR with Return and resupply at a base inventory station. Walk off the pad and press 5 to throw the satchel. Move more than 20 m away. Check the unarmed icon, antenna, light and activation sound. An early press should do nothing. Once the icon changes at about 5.2 seconds, press 5 again. Listen for the cue and check that the blast follows about 0.8 seconds later. Try both camera views with Tab.

On Archipelago, throw a charge into shallow water, wait for the armed icon and detonate from beyond 20 m. Listen for the underwater blast.

Throw another satchel on level ground and shoot it with the chaingun from beyond 10 m. Eight direct hits should destroy it even before it arms. Check for the destruction message, the cleared pack icon and a smaller damage radius despite the same visual effect.

Queue SCOUT SNIPER with Return and resupply at a base inventory station. Walk off the pad, aim at open ground, tap B and move clear. Check the inventory, deployment sound, unfolding legs and red light. Wait about five seconds and walk back within a couple of metres. Try a second mine near the first while staying clear. The new mine should explode harmlessly if it is too close. B still toggles buildings in free flight. Try an armed mine from a safe distance with the chaingun. Three direct hits should detonate it. To test a chain, put mines about 6.2 m apart and put two hits into each before firing the third at one end. A fresh neighbour can survive the edge of the blast.

Queue ASSAULT DEPLOYER with Return and resupply at a base station. Step off the pad and tap G towards a nearby wall. Check the attachment sound and the feet unfolding. Try a slope and a ceiling. The deployed camera should face away from its mounting surface. Press C to view the newest camera, move the mouse to look around and press C to cycle between cameras. With a single camera C toggles the view. Escape returns to the player. Check the original aim, reticle, Tab view and ammo on return. Shoot a deployed camera or detonate a disc nearby. Check the explosion and sound, then confirm C skips the destroyed camera. To test automatic release, throw a timed grenade near a camera and take control before it goes off. Use R from player view to clear deployments.

Queue SCOUT ASSASSIN with Return and resupply at a base station. After leaving the pad, tap G on open ground and watch the landing point for two seconds. A close flash can turn the entire screen white. Compare turning away before detonation, stepping behind a wall and successive throws. Check the spatial explosion sound and fade in both camera views.

Queue ASSAULT DEFENSE with Return and resupply at a base station. Walk clear of the pad, aim down and tap G. After two seconds check for a ring, sparks and knockback without blast damage. A close burst can dislodge the shield pack and a weapon. Check the HUD and try picking the pack back up. Throw another near a practice target with J enabled. A disarmed target should be empty-handed and stop shooting.

In Practice tap G, then try holding G for a quarter second before releasing. Compare the range while stationary and moving. Aim at a nearby wall to check the bounce. The 1.5 second fuse starts on release and the script rejects throws less than 0.8 seconds apart. Check the count, throw and explosion sounds, underwater bubbles and blast impulse. G still switches fog in free flight.

Queue SCOUT SNIPER or TAILGUNNER with Return and resupply at a base inventory station. Step off the pad, aim slightly up and release G. Check the flare trail, throw sound and inventory count. Compare a tap with a long hold. The flare projectile takes its speed from its datablock. Empty inventory and station use should prevent throws.

For flare diversion, fire at a locked target on open ground about 80 m away. Immediately press Ctrl-N to have the target throw a flare upwards. Watch for a white spark trail and the missile turning away. Repeat without Ctrl-N using a fresh target and wait for previous flares to expire. X clears the range and active flares. This shortcut is a Practice aid.

In Practice press K for the missile launcher. Place a target on clear ground 60–100 m away with T, Y or U. Check that a cold target blocks firing. Press N to simulate jet heat on all practice targets. Keep the reticle on the body for about three seconds until LOCKED appears. Listen for the short tracking loop as the target becomes eligible, then the steady lock loop. Look away or change weapons to check that both stop. Reacquire, fire, then try M for a moving target. Check the casing, smoke, flight sound and impact in both views. Submerge the player and try firing without a lock.

Press L in player mode, then hold fire. Sweep across a target and nearby cover. Check the green pulse, contact flare, distance display, looping sound and Tab view. Aim into open sky to clear the designation, then release or change weapons. In free flight L toggles labels.

In Practice press 0 for the shocklance. Place a stationary target with T, Y or U within 14 m. Compare a frontal hit with a shot from behind a fresh target. Use Ctrl+T, Ctrl+Y or Ctrl+U for a teammate with a green health bar. Base script hits still cost energy and apply knockback to teammates with friendly damage off. Check the hit sound, knockback and lightning in both views. Fire into open air and at a nearby wall to compare energy use. SCOUT ASSASSIN also carries the lance.

In Practice press 9 for the ELF projector. Place a target with T, Y or U within 30 m, then hold fire and watch the target energy percentage. Aim away and back to check recharge. Verify that both sounds and the beam stop on release and switching. SCOUT FLAG CHASER and FORWARD ASSAULT include the ELF and an Energy Pack.

Use Return to select SCOUT SNIPER and resupply at a base inventory station. Press 8 for the laser rifle. Practice has no Energy Pack and should dry-fire. Check head and torso damage with a light target, then try a shot after jetting. Verify the red beam, reticle, audio, water crossing and Tab view.

In Practice press 7 for the blaster. Fire at a nearby wall at an angle to see the reflected bolt. A head-on shot can come back and damage you. Compare close ricochets and distant impacts with the original game to check the provisional 500 ms window. Hold fire while jetting, then release the jets and watch for firing to resume as energy recovers. Check the bolt from the side and head-on, the impact, sound and weapon framing in both views.

In Practice press 6 for the plasma rifle. Key 5 still operates the pack or repair gun. Try the Scout Assassin favourite at a station. Check first-person framing, Tab view, impact visibility, sound direction and the underwater fizzle. The plasma rifle currently uses its resting pose and camera-facing effect textures. Animated material tracks, flare rendering and exact timing remain open.

## Implementation checks

For each item, load the original datablocks and execute the selected TorqueScript callbacks. Extend the interpreter for missing language features and expose engine operations through reusable Rust bindings. Keep projectile simulation, rendering and audio in the engine. Document provisional native behaviour when no reference trace is available.

Require a portable regression test and a separate installer test that changes a script in memory and demonstrates a change in behaviour. Check first- and third-person presentation, sound, switching and HUD feedback on desktop. Record automated and desktop results separately in the [development log](development-log.md).

## Follow-up coverage

Concussion now runs Player::use, inventory decrement and image removal. Pickup runs the game permission callback before mounting. Check loose weapon presentation and empty hands in both camera modes on desktop. Run `cargo run -- check-tr2` for isolated Team Rabbit 2 activation, firing and laser release. The diagnostic checks both teams on all eight installer missions, then uses TR2 spawn and role equipment quantities for ammo weapons. It positions one simulated client at the goal to obtain the goalie loadout through updateRoles. It runs the TR2 hand throw with full strength and lateral motion. TR2 lance tests cover the teammate early return. Match setup and team damage rules need further work. The Shrike in Training 3 mounts its images through ScoutFlyer::onAdd. Use `cargo run -- check-shrike` to exercise its onTrigger and paired onFire callbacks in weapTurretCode.cs. The check also seats and dismounts a pilot. Both gun shapes use Mount10 and their own Mountpoint and Muzzlepoint. Jet up to the cockpit to board. Use mouse steering, W/S and A/D, jet with neutral forward input to lift, hold fire for the paired triggers and use Space to exit. Destroying an occupied ship triggers scripted ejection. Both guns launch ScoutChaingunBullet tracers with the supplied damage type, sound profiles and impact particles. Moving shots inherit the vehicle velocity. Steering rotates the muzzles with the hull. The impact shockwave and water entry splash remain pending.

TR2 practice maps now run scheduled roles and bind the issued weapons to the live player. The team laser, lance and four projectile weapons share the diagnostic image bindings. The grenade key now selects the issued TR2 hand grenade, with live detonation and liquid effects. The issued energy pack mounts through its recharge callbacks. TR2 damage now runs the active armour package and feeds its last hit time to role validation. Offline team damage defaults to off. Scorekeeping and kill callbacks still need match integration.
