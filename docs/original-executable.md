# What the original executable tells us

The installer contains `Tribes2.exe` unencrypted. We read it to find out how the engine behaves where scripts cannot show it. Nothing from it is copied into the program: the tables below hold names, numbers and argument counts.

| File | Contents | How it was read |
|---|---|---|
| `crates/engine/src/calls.tsv` | 1,268 functions and methods with argument counts | Each is registered by a call that pushes its name, usage text and counts |
| `crates/engine/src/sim/classes.tsv` | 287 classes, their parents, type masks and 1,428 fields with defaults | See below |
| `crates/engine/src/sim/globals.tsv` | 204 variables the engine sets before any script runs | Variable registrations, with the value stored in the program |

**Classes.** Each class has a small object that links it to its parent and registers its fields by name, type, offset and array size. To get defaults, we ran each class's constructor in a CPU emulator ([Unicorn](https://www.unicorn-engine.org/) 2.1.4) with memory allocation and Windows calls replaced by stand-ins. The program's own conversion code then printed each field. Twelve interface classes stopped partway, so a few of their defaults may be wrong. None of them are game objects. A constructor can also copy values that the program only sets when it starts, which gives zeros here. We know of one such class, `AudioEmitter`, and corrected its fields from the start-up code at `0x67fbf8`. All 152 emitters in our recordings agree with it: a server leaves out what is as usual.

**Conversions.** The same method converted test values such as `"300 -1 0 0"` as a colour. The results are the expected values in `crates/engine/src/sim/tests.rs`.

Names registered in an unusual way could be missing from these tables. The extraction scripts were one-off tools and are not in the repository.

## When the engine calls scripts

These are the callbacks the server needs. The first column is the object whose method is called. Arguments leave out that object. The interface has about 80 more, which phase 6 will need.

| Object | Callback | When |
|---|---|---|
| Datablock | `onNewDataBlock(obj)` | A game object is added or changes datablock |
| Datablock | `onAdd(obj)`, `onRemove(obj)` | Only for `Player`, `Item`, `StaticShape` and its subclasses, vehicles and `ForceFieldBare` |
| Datablock | `onDamage(obj)`, `onEnabled(obj, last)` | Damage level or state changes. We did not trace the callbacks for other states |
| Datablock | `onCollision(obj, other)`, `onImpact(obj, other, vector, speed)` | Contact |
| Datablock | `onTrigger(obj, number, pressed)`, `onEndSequence(obj, slot)`, `onForceUncloak(obj, reason)` | Input, animation and cloaking |
| Datablock | `onEnterLiquid(obj, coverage, type)`, `onLeaveLiquid(obj, type)` | Players, items and vehicles |
| Player datablock | `onEnterMissionArea(obj)`, `doDismount(obj)`, `animationDone(obj)` | We did not trace the matching leave callback |
| Item datablock | `onStickyCollision(obj)` | A sticky item lands |
| Image datablock | The state's script, `onMount` and `onUnmount`, each with `(obj, slot)` | Weapon images |
| Projectile datablock | `onCollision(shot, target, modifier, position, normal)`, `onExplode(shot, position, modifier)` | |
| ELF projectile datablock | `zapTarget(shot, target, source)`, `unzapTarget(...)` | |
| Target's datablock | `damageObject(target, source, position, amount, type)` | Vehicle collisions |
| Trigger datablock | `onEnterTrigger(trigger, obj)`, `onLeaveTrigger(trigger, obj)`, `onTickTrigger(trigger)` | |
| Turret datablock | `selectTarget(turret)`, `replaceCallback(turret, barrel)` | |
| Connection | `onConnectRequest`, `onDrop(reason)`, `dataBlocksDone(sequence)`, `initialControlSet`, `sensorPing(on)`, `sensorJammed(on)` | |
| Connection | `onTargetLocked`, `onTrackingTarget`, `onLockWarning`, `onHomeWarning`, each with `true` or `false` | Missile locks |
| AI connection | `onAIConnect(...)`, `onAIDrop()` | |
| AI task | `weight(client)`, `monitor(client)`, `assume(client)`, `retire(client)` | |
| Function | `AIProcessEngagement`, `AIChooseEngageWeapon`, `AIChooseObjectWeapon`, `AIProcessVehicle`, `AIPilotVehicle`, `onExit` | |

Arguments were read from the values passed at each call, so check their meaning against the stock script before relying on it. A callback that no script defines is skipped without a warning.

## Rules behind shapes, searches and spawning

These come from reading the code of each function. The tests in `crates/engine/src/sim/tests/play.rs` and `crates/engine/src/vm/tests.rs` hold the ones that can be checked with numbers.

**Tick.** The game runs in ticks of 32 ms. For each enabled shape a tick adds `rechargeRate` to its energy and limits the result to `maxEnergy`. It then subtracts the repair rate from the damage, and up to the datablock's `repairRate` from what a repair kit still has to give. Jets take their drain afterwards, so a jetting player loses the difference. The first tick at full energy loses the whole drain. The red and white flashes fade by 0.007 a tick.

**Damage.** `applyDamage` ignores amounts of 0 or less. A changed level calls `onDamage`. Only players change state by themselves: at `maxDamage` they become `Disabled`. For everything else the scripts call `setDamageState`. Going from `Enabled` straight to `Destroyed` passes through `Disabled`, so both callbacks run. Leaving `Enabled` clears the energy and any repair in progress.

**Searches.** `InitContainerRadiusSearch` looks in a cube, not a sphere, and returns the nearest box centres first. `containerSearchCurrRadDamageDist` is the distance to the centre less the shortest side of the box, and never below 0.

**Spawning.** `randNode` picks a random node from the nearest indoor or outdoor zone. It ignores the radius it is given. `randNodeLoc` drops the node onto whatever is within 20 m below it and raises it by 0.2 m, more on a slope. `whereToLook` tries 64 directions and takes the one that is open for up to 60 m ahead and closed on both sides.

**Matrices.** `MatrixCreate` takes degrees, unlike every other function, and keeps the axis as written. A positive angle turns clockwise. `MatrixCreateFromEuler` turns about Y, then X, then Z, the other way round.

**Moves.** Each press and each release adds 1 to `$mvTriggerCount`, so an odd count means held. A count that moved from one even number to another counts as a press. Directions are rounded to sixteenths and turns to 1/65536 of a circle.

**Leaving the loading screen.** `initialControlSet` runs when the client receives something to control and had nothing before. That needs `activateGhosting`. The scripts look every 500 ms whether to show the loading screen, so a load that finishes sooner would leave it on top of the game. Our `lightScene` therefore takes one second.

**Contact.** When two objects touch, both datablocks get `onCollision`. The same pair is reported again after 250 ms at the earliest, so `setCollisionTimeout` is only for thrown items, which ignore the thrower for 15 ticks. Items and corpses count as touched when their boxes overlap the player's box. An impact faster than `minImpactSpeed`, measured straight into the surface, calls `onImpact` with the change in velocity.

**Triggers.** A player who reaches into the block gets `onEnterTrigger` at once. After that an occupied trigger looks only now and then: it reports who left, then calls `onTickTrigger`. It waits until the time since the last look is more than `tickPeriodMS`, so 100 ms means every fifth tick.

**Items.** A tick moves an item by 1/32 of a second, although the tick itself is 32 ms. On a hit, the speed into the surface is reversed and multiplied by `elasticity`, and `friction` times that speed is taken off the slide. An item handles three hits in a tick and then stops. It comes to rest below 0.15 m/s on something fixed, and checks every 64 ticks whether that is still there.

**Images.** Every tick takes 1/32 of a second from an image's timer, although the tick is 32 ms. An image leaves its state for the first condition that applies, in the order loaded, ammo, target, wet, trigger and timeout. With `stateWaitForTimeout` it stays until the timer runs out. A trigger counts at once, a change of ammunition in the next tick. An image with `usesEnergy` has ammunition while the energy is above `minEnergy`. A new image waits as long as the current state forbids the change, but `unmountImage` always works. `mountImage` always returns false. What a player carries adds its `mass` to the player's.

**Aim.** `getMuzzleVector` for a player in first person points from the muzzle to whatever is in the middle of the view, up to 500 m away. Anything nearer than 6 m counts as 6 m away. A muzzle that sticks through a wall fires from the wall.

**Sequences.** A shape plays up to four sequences that scripts choose. `playThread` returns false for a slot above 3 or an unknown name, and changes nothing if that sequence already runs. Without a name it continues a paused one. `onEndSequence` comes one tick after the end is reached, and again after `setThreadDir` turns a finished sequence round. Sequences also advance by 1/32 of a second in a tick.

**Bodies.** The engine picks `root`, `run`, `back`, `side`, `fall`, `jet`, `jump` and `land` by itself. It keeps a choice for four ticks and takes the direction in which the player moves fastest. After 30 ticks without ground a player counts as flying. `setActionThread` plays any other sequence of the shape's `TSShapeConstructor` to its end, and then the datablock gets `animationDone`. It refuses `root`.

**Mounts.** `mountObject` takes nodes 0 to 31, first unmounts whatever is already mounted elsewhere, and calls `onMount` on the rider's datablock. The newest rider is number 0. `unmountObject` returns true whenever the object exists, even if it sat somewhere else.

**Projectiles.** A projectile moves for the first time in the tick it is fired, and passes through its source for six ticks. Straight shots plan their whole path when fired, first against fixed things and then against water, and look for moving things each tick. A shot stays in the world for up to 13 ticks after its end. The speed taken over from the shooter is rounded to whole metres a second, and directions to the precision they have on the network. Grenades start 0.15 m behind the muzzle and bounce until `armingDelayMS` is over. A bounce first takes `grenadeFriction` off the slide and then multiplies the speed by `grenadeElasticity`. Grenades never call `onCollision`.

**Gravity.** Shots, debris and particles fall with 0.4905 of the gravity that `setGravity` or a `GravityEvent` sets (`0x633f02`, `0x6860d2`, `0x62592a`). At the usual -20 that is 9.81. In our recordings, the servers with -26.9 let grenades fall at 13.195 for each `gravityMod`, which is the same share.

**Bolts and bombs.** An energy projectile falls like a grenade but bounces without losing speed. It goes off when it touches anything that can be damaged, or anything at all after `armingDelayMS`, and it can hit whoever fired it. `onExplode` comes before `onCollision`. After five bounces in one tick it disappears. A bomb goes off at the first touch.

**Beams.** A sniper shot looks once along `maxRifleRange` and calls `onCollision` if it hits something that can be damaged. It never calls `onExplode`. A targeting laser looks again every tick. Repair beams and shock lances are only pictures, and the scripts do the work. An ELF beam takes what is straight ahead, or else something within `beamHitWidth` degrees, and calls `zapTarget` and `unzapTarget` when that changes.

**Missiles.** A missile starts at `muzzleVelocity`. After `flechetteDelayMs` it gains `acceleration` until it reaches `maxVelocity`. It turns by at most `turningSpeed` degrees a second. If it is still within 10 m of a target that is already behind it, it goes off. While it follows its first target it looks for a flare that no other missile follows, within `flareDistance` and `flareAngle`. A hit before the engine starts is a dud. Missiles call `onExplode` but never `onCollision`. The limit for cold targets compares degrees with radians, so only a heat close to 0 makes a difference.

**Locking on.** This needs an image with `isSeeker` in slot 0. Players, vehicles, turrets and sensors count if they are hostile, warm enough, between `minTargetingDistance` and the missile's range, within half of `maxSeekAngle`, and in sight. A lock takes `seekTime` times 2 less the target's heat. An "enemy" beacon of the own team gives a place to lock on to after nine ticks. Jetting players warm up by `heatIncreasePerSec` and cool down by `heatDecayPerSec`.

**Friends.** A team starts out friendly and visible only to itself. A target copies the masks of its team when it is made or changes teams, and when the masks of the team change. `isTargetFriendly` only looks at the copy, so scripts can change one target alone.

**Force fields.** A field starts open. `close` and `open` take `fadeMS`, and it only stops anything once it is fully closed. It then stops every shot. Players pass if the datablock allows it for their team (`teamPermiable`) or for the others (`otherPermiable`). `isInForceField` ignores closed fields. A field is drawn as one sheet through its middle.

**Buildings.** A player collides with the convex solids in the `.dif` file and not with the faces that are drawn (`0x523b30`, `0x51f580`). Each solid has up to eight groups of planes, faces and points. For a movement, a plane counts if it is turned against it, and the solid gives the faces of all groups with such a plane. A plane exactly along the movement doesn't count (`0x41d030`). `0x4200d0` then cuts each whole face to the way of the box. It marks a new corner as outside of the first later plane only, even if that plane cuts nothing. Vehicles have a second list of solids, which we don't read.

**Physical zones.** Entering an active zone multiplies the velocity by `velocityMod` once, after the movement of that tick. The code at `0x5d8200` finds zones with a second extruded polygon list, which only reports surfaces that the player's box moves against, so being inside changes nothing. `gravityMod` and `appliedForce` count for as long as the box reaches into the zone.

**Sensors.** Each target gets a new look about once a second. A sensor works while its shape is `Enabled`. It checks `detectRadius`, `detectMinVelocity`, the field of view and, with `detectsUsingLOS`, whether a shape, a building or the ground is in the way. A sensor that detects active jamming sees everything. Otherwise a jammer of the target's own team hides it, unless a sensor of the first kind looks. Cloaked and passively jammed targets need `detectsCloaked` and `detectsPassiveJammed`. An enemy jammer calls `onForceUncloak` with "jammed", and `canCloak` then returns "jammed". It hides the target too, unless it has `jamsOnlyGroup`, which even cancels the own team's jammer if that came earlier in the list. The always and never masks of the target have the last word.

**Turrets.** A turret is off, rising, ready, sinking or swapping barrels. It rises for `activationMS`, and the barrel only counts as loaded from then on. Without a target it waits `deactivateDelayMS`, turns back to the front, unloads the barrel and folds up. Angles are kept in degrees: a turn around `primaryAxis` and a tilt away from it between `thetaMin` and `thetaMax`, which rests at `thetaNull` or 90. `degPerSecTheta` and `degPerSecPhi` limit both. The `turn`, `elevate` and `activate` sequences show them.

Every `thinkTimeMS` a turret checks its target and calls `selectTarget` if it has no valid one. A valid target is not cloaked, seen by the turret's team, hostile, within `attackRadius` of the muzzle, and not behind ground, buildings or vehicles. Seekers also need `minSeekHeat`. The turret then aims ahead of the target with the speed and range of its projectile. It pulls the trigger once it is within `yawVariance` and `pitchVariance` and the projectile can get there. With a skill below 1 it aims beside the target by up to 0.4% of the distance, plus up to 2% for no skill at all. Someone who steers a turret turns it by 40 degrees for each radian. Barrels with `useCapacitor` need the turret's capacitor to hold `minEnergy`. `initialBarrel` always names the barrel in slot 0.

**Deploying.** `checkDeployPos` needs 80% of the object's box to be free of buildings and static shapes. `checkDeployPurchase` looks for ground at eight points on a circle, 0.2 m up and down, and allows 0.13 m of slope for each metre. Without a mask only buildings count. `getDeployTransform` and `setDeployRotation` make the surface's normal point up.

**Vehicles.** A vehicle moves in steps of 1/32 s and turns equally well around every axis, whatever its shape: forces and torques are only divided by its mass. It collides with the mesh of its first collision detail (`Collision-1`), not with its box. It bounces with `bodyRestitution` and `bodyFriction`. Losing more than `minImpactSpeed` calls `onImpact`. Whatever it hits gets `damageObject` with the speed above `collDamageThresholdVel` times `collDamageMultiplier`. Players in the way get 1.1 times its velocity and slide along the ground. A vehicle that touches something is destroyed once its up direction points below -0.25, or after it leaned over more than `stuckTimerAngle` for `stuckTimerTicks`.

- *Flying.* Below `hoverHeight` the ground pushes up with `jetForce` for each 10 m missing. `createHoverHeight` takes its place while the scripts have `useCreateHeight` on. Below `maxAutoSpeed` it levels itself and slows down. `horizontalSurfaceForce` and `verticalSurfaceForce` turn the flight towards the nose. Above the mission's `flightCeiling` the thrust fades.
- *Hovering.* Two legs, in front and at the back, grow from `stabLenMin` to `stabLenMax` with speed. The brake at rest overshoots, so a parked one trembles by about 1 cm.
- *On wheels.* The nodes `ground0` to `ground7` are the wheels, and the sequences `spring0` and so on say how far they move. A wheel steers if it has a `turn` sequence. `tireFriction` has no effect. More than half under water it is destroyed.

**Boxes.** `getWorldBox` of a trigger or a zone is the box around its `polyhedron`.

**Riding.** A mounted player has the velocity of the vehicle and passes the pilot's or gunner's input on to the object from `setControlObject`. Holding jump calls `doDismount` in every tick. Free look turns only the head. With `inheritEnergyFromMount`, a turret reads, uses and sets the energy of its vehicle. `isVehicleTeleportEnabled` starts out true, which puts buyers into their vehicle after a few seconds.

**Navigation files.** A `.nav` file belongs to a mission and is named by `GraphFile` of its `NavGraph` object. Numbers are little-endian. Version 8 holds, in this order:

| Part | Content |
|---|---|
| Header | Version, three zeros, area as four integers |
| Links | 60 bytes each: a room at byte 8 and one at 20, the ends of the door between them at 24 and 36 |
| Rooms | 20 bytes each. The last 12 are the middle of the floor |
| Volumes and planes | Planes of each room, with normals that point out of it. The ceiling is one too |
| Grid | Origin and size of the terrain grid, then one byte of attributes and one byte of open neighbours for each point |
| Regions | Squares of terrain with a side of 2 to the power of their level |
| Bridges | Two indices, a height to clear in eighths of a metre, and flags. Regions come first in the numbering, then rooms |

The first end of a bridge is never the lower one. Flag 1 means jets, 4 corrects a link that exists already and 8 closes the way up. The rest are tables of what can be seen from where, which we do not read. 21 stock missions and the five training missions have such a file.

**Bots.** Tasks weigh themselves about once a second, and the heaviest one runs. Its script gives orders: a place to go to, a step such as `stepEngage`, and a target. The engine carries them out. Looking around, a bot checks one other player at a time, up to 300 m away and roughly in front of it. A shot goes through six stages: choose a weapon, wait for range, wait until it is loaded, find a point, aim, fire. How long each takes and how far it misses depends on the skill. A bot that has not moved for two seconds tries to get loose. It walks slowly near corners and jets when it has more energy than the way ahead needs.

A bot asks its weapon whether it is ready, which means that pulling the trigger leads to a state with `stateFire`. `stateIgnoreLoadedForReady` marks states that count as loaded for this, as in the repair gun. `getAIRepairPoint` returns the node `AIRepairNode` of a shape, or `0 0 0`.

**No `return`.** A function without `return`, or with an empty one, gives back whatever text the interpreter computed last. The end of a function at `0x42f629` simply hands over its text buffer. Numbers do not touch the buffer, comparing texts empties it, and a method call on a missing object leaves it alone. `BountyGame::pickTeamSpawn` forgets its `return` and only works because of this.

**Finding objects.** Any text that starts with a digit is an ID, whatever follows. Scripts use the result of `containerRayCast` as an object this way.

**Explosions.** `calcExplosionCoverage` gives 1 if the centre of the target's box can be seen from the point or from 1 m above it, and otherwise 0.

## Interface

**Pictures with marks.** Frames, buttons and bars are cut out of one picture along lines in a marker colour. A nine-part frame keeps its corners and stretches the rest.

**Sizes.** A control that changes its place or size tells all its children, even if its size stays the same. Children with `center` therefore move to the middle whenever their parent is placed. `PickTeamDlg` relies on this. A text control with `autoSizeWidth` fits its text on every `setText`, on screen or not.

**Pointer.** From the top dialog down, the first control without `bypassHideCursor` decides: `hideCursor` hides the pointer and lets the mouse turn the player (`0x4b00f0`).

**Text with tags.** `<rmargin:n>` sets the place of the right margin, not its width, and the `%` forms count parts of the control. A change of margin or alignment does not start a new line. It only settles what was written before it.

**Menus.** `setSelected` changes the text but does not call `onSelect`. `getSelected` gives 0 without a choice (`0x4c9560`). `setValue` is the same function as `setText`.

**Names.** `strToPlayerName` drops leading blanks, control characters and ``, . ' ` %``, keeps one of several blanks and stops after 16 letters (`0x5bada0`).

**Windows.** `ShellWindowCtrl` closes when the press and the release are both on the close button, 4 pixels inside its picture (`0x4f7270`, `0x4f75f0`). The rest of the title moves the window. The picture in the lower right corner and the last 4 pixels of the right and lower edges resize it (`0x4f7490`). It stays within what holds it and above `minExtent`.

**Marks in the view.** Their opacity falls with distance, `1 - distance / markerScaleDistance`, but not below `minMarkerScale`.

Players who are corpses or cloaked get no marks (`0x5042c2`, `0x5042d7`). The other marks need a sensor that sees the target and a free line from the eye, no longer than the visible distance (`0x503f00`). For a player the line ends at the eye, for anything else at the middle of its box. A mark with `hudRenderAlways`, or bit 256 of the render mask, needs neither and brings the other marks of its target along.

**Zoom.** `setFov` accepts 1 to 179 degrees and only sets the goal. The view gets there at 90 degrees per `setZoomSpeed` milliseconds, 0 to 2000, where 0 means at once (`0x5bb0a0`). `$cameraFov` holds the angle of the moment.

**Command map.** The camera looks straight down with an angle of 90 degrees. It never goes below the highest point of the mission. Closer views narrow the angle instead. Numbers below 512 stand for targets and those from 512 for tasks and waypoints of the player.

**Key settings.** `ActionMap::save` writes `// Tribes 2 Input Map File`, then `clearMap` and one line for each binding. The stock options screen looks for that first line.

## Effects

**Camera shake.** Along each axis the camera moves by `camShakeAmp * sin(2π * camShakeFreq * (start + t))`. The start is 0 for x and random for y and z. The view also turns by 10 degrees per unit of that movement. The strength fades with `1 / (1 + camShakeFalloff * t / duration)²` (`0x69a760`, `0x69a8d0`). Explosions scale it by `1 / (1 + 10 * distance / camShakeRadius)²` within that radius (`0x62073e`). A hard landing scales `groundImpactShakeAmp` by `(speed - groundImpactMinSpeed) / minImpactSpeed` (`0x5d85e2`).

**Lightning.** A strike picks a random point in the storm's box. Among the objects within `strikeRadius` that nothing covers, the highest one may draw the bolt, with a chance of `chanceToHitTarget` (`0x628590`).

## How a server of the first Tribes works

Read from the program, and used in `first/`:

- **Names.** A text that starts with a digit is a number. Other names are looked up outside of groups, and `/` or `\` goes into a group. Of several objects with one name, the newest counts. `newObject` always creates outside of groups.
- **Callbacks.** The program tries the name on the map, the data block, its `className`, the class, and last a function without a class. For items it tries the item, its `className` and `Item`.
- **Teams.** An object belongs to the nearest `TeamGroup` above it. If `MissionGroup` comes first, it has no team (−1). A new team of a client also counts for the body.
- **Power.** A generator supplies its group and all groups below. `onPower` only runs while an object is enabled, and `setActive` only then has an effect.
- **Damage.** An object is disabled and then destroyed at the parts of `maxDamage` that `damageLevel` names, one half and three quarters if it is missing.
- **Clients.** They have numbers from 2049 on, bots too. The newest is the first in `Client::getFirst`. That list, `getNumClients` and `getClientByIndex` leave bots out (0x40b7a5). Joining runs `Server::onClientConnect`, then the player's program calls `remoteDataFinished` and, once it has all objects, `remoteCGADone`.
- **Items.** A player has eight places where something can be mounted. An item without `imageType` can't be. Whoever has none left loses it from there as well. `useItem` and `dropItem` only run the script if there is one.
- **Later calls.** `schedule` can name an object, and the call is dropped when that object is gone.

## Things in the world of the first Tribes

Read from the program, and used in `first/space.rs`, `first/base.rs` and `first/ray.rs`:

- **Touching.** `onCollision` runs for both sides, at most once a second for each pair. Items ignore a dead player.
- **Damage from landing.** Only the speed into the surface above `minDamageSpeed` counts, times `damageScale`. The kind of damage is 0.
- **Loose items.** Mass and friction are 1 and elasticity is 0.2 if the data block doesn't say more. At a surface an item loses its speed into it and gets back the part that elasticity names. Friction takes at most that speed times `friction` from the rest. An item rests once it touches something and no part of its speed is above twice what gravity adds in a tick. Items of a map that turn never fall.
- **Throwing.** An item starts in the middle of the player's box, with the player's speed plus force divided by mass. For one second the thrower can't pick it up.
- **Repairs.** Ordered ones take away `repairRate` a second, which is 0.1 if the data block doesn't say more. Automatic ones take away 0.008 times their rate in each tick. `maxDamage` is 1 if it is missing.
- **Animations.** A shape has three places for them. `playSequence` with a name starts it from the beginning, unless the same one is running. Without a name the old one goes on. `onEndSequence` runs for those that don't repeat.
- **Areas.** `onEnter` runs at once, `onContact` again after each `rate` seconds, and `onLeave` a quarter of a second after the last touch.
- **Explosions.** The distance goes from the middle of the box, less its longest side, and is at least one metre. Damage and push shrink evenly to nothing at the radius. They also count only as far as the object can be seen from there. Only the ground, buildings, shapes and other players hide a player (mask 0x800086 in 0x4114b8), but anything hides other objects (0x44df84). For those it is all or nothing. A player has four points for it, each worth a quarter: at a quarter and three quarters of the height, and left and right at five eighths.
- **Lines of sight.** `GameBase::getLOSInfo` starts in the middle of the box, for players at the eyes, and leaves the result in `$los::position`, `$los::normal` and `$los::object`.

Not compared with the original: how far a loose item moves before it looks for a surface again, and what it does at shapes. Players don't block each other yet.

**Buildings without light of their own** (`0x47e6fc`, name in `0x47e53c` and `0x47e594`). Missions name buildings with a number, as in `base2.0.dis`. That file has the light of this mission. If it is missing, the program takes the number away and loads `base2.dis`. 16 missions of the patch to 1.11 need that, because their files for the light are empty.

**Ground** can have blocks of 64, 128 or 256 squares along each side. There are always three copies in each direction. The positions of the ground in the missions fit that: they are one and a half blocks to the south west.

## How the first Tribes calculates and compares

Read from the program's compiler, and used in `vm/run.rs`:

- **Kinds.** `+ - * /` and a minus sign work with decimals. `% & | ^ << >>`, comparisons, `&& || ! ~` give whole numbers. Everything else, variables too, is text.
- **Comparing.** Two numbers of one kind compare as they are, and a number and a text as decimals. Two texts compare as numbers if both only hold digits, signs, points and `e`. If one is `True` or `False`, their truth counts. Otherwise the texts themselves compare, in any case.
- **Truth.** A text `True` counts as 1 wherever a number is needed. `true` without quotes is an ordinary word.

## Lifts and doors of the first Tribes

Read from the program, and used in `first/moving.rs`. Values in *italics* are fields of the data block.

- A `Moveable` takes the first `SimPath` in its group, and then calls `onNewPath`. It goes from point to point in a straight line at *speed*, and turns evenly at the same time. Without a distance a part takes one second.
- At each point it calls `onWaypoint`, at the ends also `onLast` or `onFirst`. It stops at the point that `moveToWaypoint` named, or at the end, unless the script has turned it round.
- It only moves while it is active and enabled.
- With *displace*, it takes along what stands on it and pushes away what is in the way. Only the ground and buildings hold that back. Whoever still doesn't fit is given to `onBlocker`. Without *displace*, it waits. *blockForward* and *blockBackward* say in which direction it can be stopped at all. All three are on if the data block doesn't name them.

## Sensors and turrets of the first Tribes

Read from the program (0x438d90 to 0x439dbf and 0x4525b6 to 0x456cb0), and used in `first/sensors.rs` and `first/turrets.rs`.

**Who is seen.** In each tick the program looks at one thing, and at one player out of sixteen, but at least one. Their own team always sees them. Another team does if one of its active sensors notices them, or one of its players.

- A sensor notices what is within *range* of it. With *dopplerVelocity*, only what moves at least that fast. With *castLOS*, only what nothing hides. Turrets are sensors too.
- Jammers (*supression*) and the packs of players hide what is close to them, whatever the team. Sensors with *supressable* don't notice it then. Jammers never notice anything themselves.
- A player notices what is within 45 degrees of the middle, larger than 0.0287 of the picture, and not hidden. Within one metre nothing else counts.

**Whom a turret chooses.** First the player that `Turret::setTarget` named, and then the nearest one of another team who is alive, seen by its team, within *gunRange* (or *range*), within the angles that its barrel can reach, and not hidden. The script `verifyTarget` can refuse. Passengers count as their vehicle. Without *projectileType* it has no target.

**How it shoots.** It opens when a target is there, and folds up three seconds after the last one was near. It turns by *speed* radians a second and aims at where the target will be when the shot arrives. Once it points there, it fires every *reloadDelay* seconds, if it has *minGunEnergy*. A shot takes up to *maxGunEnergy*. How far the barrel goes up and down comes from the animation `elevate` of its shape. A turret with *isSustained* fires for *firingTimeMS* and uses *energyRate* a second.

**Guided missiles** turn towards where the target will be. How tightly they can turn lies between *nonSeekingTurningRadius* and *seekingTurningRadius*. The script `SeekingMissile::updateTargetPercentage` says how much of it, every 150 ms. A target that is behind the missile is lost for good. They explode within *proximityDist*, on contact, or when their time is over.

## Vehicles of the first Tribes

Read from the program (0x42e308 to 0x430534 and 0x445074 to 0x446600), and used in `first/vehicles.rs`.

- **Speed.** Forward leads to *maxSpeed*, backward to *minSpeed*, and neither to 0. Each tick changes the speed by *accel*. Slowing down takes half of that in each tick, and one and a half without a pilot or when flying backward.
- **Up and down.** The jet adds 1.25 metres per second in each tick, up to *maxVertical*, and *lift* is what it loses in each. At speed some of the way up or down is lost too. The ceiling is the highest place of the ground, less half of the lowest, plus *maxAlt*.
- **Turning.** The mouse leans a vehicle to the side, and it turns by a fifteenth of that in each tick. The faster it flies, the less the mouse does, down to a third. Beyond *maxPitch* and *maxBank* half of the rest goes back in each tick. It really turns by at most 0.0125 radians in a tick.
- **Landing.** Without speed it stays two metres above the ground, or above what is less than five metres below.
- **Running into things.** Others get *ramDamage* times the part of *maxSpeed*, but nothing below a quarter of it, and the vehicle half of that. At the ground or a building it slides along if the angle is flat, and otherwise stops. Above a third of its highest speed that costs up to *groundDamageScale* of what it can take, by speed and angle.
- **Seats** are nodes of the shape: `dummy exit`, `dummy pilot…` and `dummy passenger1` and so on. Whoever sits in one goes along, and passengers can look around. Jumping calls `jump` for the pilot and `passengerJump` for the others.
- **Firing.** Its muzzles take turns, each shot *reloadDelay* seconds after the last.

Not compared with the original by running it: everything in the last three sections. Three things are our own choice. A vehicle is as wide as its box but doesn't turn that box. It doesn't bob on the ground. And it is deleted when it is destroyed; we didn't find the place where the program removes it.

## Bots of the first Tribes

Read from the program (0x43a884 to 0x440a69), and used in `first/bots.rs`. Not compared with the original by running it.

- **Names** may contain `*` and `?`, and upper and lower case are the same (0x58986c). `guard1` is also `Guard1`.
- **Orders** have a number, and the bot follows them in that order. `pathType` is 0 for around, 1 for once and 2 for there and back. A place is reached within 1.2 metres across the ground.
- **Enemies.** With `AI::setAutomaticTargets` every client of another team is one, whatever the sensors see. Every five ticks a bot looks at the next one within `spotDist`, or within 50 to 150 metres by its `iq`. It fights the nearest one it sees.
- **Aim.** It aims ahead of its target, but beside it, in a circle. How often and how far it misses depends on `iq` and distance. Within 1.7 metres it doesn't miss.
- **Firing.** The button is down for the first `triggerWindup` ticks, and then for `triggerPct` of the time.
- **Walking.** With `attackMode` 1 it goes on along its way while it fights, and with 0 it goes to its target and stays 17 metres away.

Two things are our own choice: orders without a number get the next hundred, and a thrown shot at a target laser takes the higher of the two ways.

## Weapons of the first Tribes

Read from the program, and used in `first/weapons.rs` and `first/shots.rs`. Values in *italics* come from the data blocks in `item.cs` and `baseProjData.cs`.

**States.** Each of a player's eight slots has a state: Activate, Fire, NoAmmo, Idle, Ready, Reload, SpinUp or SpinDown. It moves on every tick, and at once when the trigger changes.

- After mounting, *activateTime* passes. Then a single shot weapon is Ready, one that spins is Idle, and the disc launcher reloads.
- Fire lasts *fireTime* and Reload *reloadTime*. The disc launcher then spins up. A spinning weapon keeps firing until the trigger or the ammunition ends, and then spins down. If it is triggered before it stands still, spinning up takes only the missing part of the time.
- A sustained weapon fires as long as it is triggered, but at least *fireTime*.
- Without *ammoType* a weapon needs more energy than *minEnergy*. A shot takes up to *maxEnergy*, and a sustained weapon that much a second.
- Another weapon has to wait while this one fires or reloads.
- If a data block doesn't say more, *activateTime* is 0.5, *fireTime* 0.2, *reloadTime* 1, *spinUpTime* and *spinDownTime* 2, *minEnergy* 2 and *maxEnergy* 10.

**Aim.** A shot starts at the node `dummyalways muzzle` of the weapon, which sits at a node of the player's shape. With *accuFire* it goes to what the eyes see within 1200 metres, unless that is nearer than the root of two metres. Otherwise it goes where the weapon points.

**Speed.** A shot has *muzzleVelocity* plus the shooter's speed times *inheritedVelocityScale*. *aimDeflection* turns it by a random angle around each axis. Whoever fired it can't be hit, except with *collideWithOwner* after *ownerGraceMS*.

**What flies.**

- **Bullets** fly straight. With *damageClass* 0 they damage only what they hit, with 1 everything within *explosionRadius*. After *totalTime* they are gone.
- **Rockets and discs** move in steps of 33 ms, but each step counts as a thirtieth of a second. They get faster by *acceleration* / *mass* until they reach *terminalVelocity*.
- **Grenades and mortars** use the same steps. They start with the root of 20 · *maxLevelFlightDist*, whatever the gravity of the mission is. They bounce, and *elasticity* says how much speed stays. After *liveTime* the next touch sets them off, and *totalTime* does so in any case.

**What is there at once.**

- The **laser** reaches as far as one can see, but at most 4000 metres. Its damage is the energy used times *damageConversion*, and once more times the part of *maxEnergy* that was there.
- The **ELF gun** looks for a target every tenth of a second: first straight ahead over *boltLength*, then within *coneAngle* to each side. Of several it takes the one furthest to the side. It calls `Lightning::damageTarget` in each tick.
- The **repair gun** also looks every tenth of a second, from the eyes. It calls `onAcquire`, `checkDone` and `onRelease` of its data block, and the scripts do the rest.

**Mines and hand grenades** are objects that scripts throw. They explode when their damage reaches the level for destroyed (0x458838). They notice players within *triggerRadius* of their middle (0x44f3b7).

Not compared with the original by running it: all of the above comes from reading. Which test the program uses between that ball and a player is our reading of its setup, not of the test itself. The steps between two bounces of a grenade are limited to ten in ours.

## The screens of the first Tribes

This too is about `Tribes.exe` of 1998.

- **Numbers.** The `*.strings.cs` files give names to numbers, and often a file. Fonts are 15xxxx, pictures 16xxxx, lists of pictures 17xxxx and palettes 18xxxx. Pages are 100001 to 109999, dialogs 110000 to 119999 and script lines 120000 to 129999.
- **What a click does** (0x53a260). First the control's own command runs, then `Name::onAction`, and then its number is sent. The canvas (0x5356f4) opens the page or dialog, or runs the line, that belongs to it. 110001 and 110002 close a dialog.
- **Opening a page** (0x5357d0). The page gets the name of its file with `Gui`. The old one gets `onClose`, the new one `onOpen`. For some pages the program has a helper of its own, for example for new players (0x4dbdc8) and for hosting (0x4da420).
- **Buttons** (0x49f21c, 0x49f2ac). Their pictures are `NAME_DF`, `ON`, `NA`, `BD` and `BO`: normal, chosen or under the mouse, not usable, behind a dialog, and chosen behind a dialog.
- **Marks in texts** (0x54c2bc). `<f1>` chooses a font, `<jc>` centres, `<s3>` sets the space between lines in halves of a line, `<l5>` and `<r5>` move the margins, `<v…>` stands for the value of a variable, and `<b4,0:file.bmp>` is a picture with text beside it.
- **Fonts** (`.pft`). The size that is written for the picture with the letters is 32 bytes too small. The sizes of the parts inside are right.

- **Pages of a match** (0x4dc2d8). The server sets a mode for each player. 1 is `loadPlayGui()`, 2 `command.gui`, 3 and 5 `CmdObjectives.gui`, 4 `CmdInventory.gui`. In the lobby the program only remembers the mode.
- **Escape** (0x4dca00) calls `EnterLobbyMode()`, and `Client::exitLobbyMode` goes back to the page of the mode.
- **Joining.** For each part of the data blocks the program calls `dataGotBlock(name, part)`, and then `dataFinished()` (0x4031ac). `onConnection` gets `Accepted`, `Rejected`, `Dropped` or `TimedOut`.
- **Texts in one line** hold the width of what was written in them when the file was saved. So a longer text has to widen them, or it is cut off.

We read this in the program and didn't run it. How the open list of a combo box and the cursor in a text field look is partly our choice.

## The display in a match of the first Tribes

- **Pictures** carry the number of a palette. 0 means the main palette of the mission, and in such pictures colour 0 is a hole. From 512 × 384 on, the program takes the large pictures.
- **Bars.** The bar of health is 85 pixels long. It is green from 57, yellow from 28 and red below. Its icon blinks every 512 ms when it is low.
- **Zoom** (0x406c74). The view is 90 degrees wide, or 45, 22.5, 11.25 or 5.625, and changes within 0.2 seconds. The mouse gets slower with it.
- **Chat** (0x4a5dcc, 0x4a3710). A key changes its size between 3, 5 and 20 lines. The program keeps 256 lines.
- **Menus of keys** (0x401f34 to 0x402438) come from `newObject(…, ChatMenu, …)` and `addCMCommand` of the scripts. A letter in the text chooses the line.

## The pages in a match of the first Tribes

Used in `first/screen/shop.rs`, `first/screen/map.rs`, `first/screen/commander.rs` and `first/command.rs`.

**The metal around the pages** consists of 15 pictures in `CmdViewCtrl.PBA` (number 170012).

**The panel beside the map** (0x4a102c) is one solid shape with five corners, 9 pixels cut off, in colour 0xf7 of the main palette with a line in 0xf8. It draws no background of its own class.

**Lists of items** show every item type with `showInventory`, in groups by `heading`. The first letter of a heading only gives the order. The value of a list is the number of the item type, or -1.

**The turning shape** turns by 0.1 radians every 33 ms. The mouse turns it by 0.01 radians for each pixel, and the right button moves it closer or away.

**The map.**

- Places are sent as 10 bits for each direction. Targets have numbers: 0 to 127 are players, and 128 to 255 other things.
- It zooms by 2, up to four times, around the mouse, and glides there in 250 ms. The right button moves it.
- A click selects what is within 3 pixels. A target of an order may be 4 pixels away.

**Orders.** The commander, the server and the players themselves can always give one. Others are refused if the receiver has a commander or an order of their own.

**The compass** shows the way to the order as a triangle in colour 0xfc, and the distance in whole metres.

**Who is seen** (0x439b4c). Of the fixed things, the program looks at one in each tick. Their own team always sees them, others by sensors or by the eyes of players.

**Assumed, not read:** at which damage the icons change, and the angle from which the turning shape is seen.

## How players of the first Tribes look

- **Which animation** (0x41067c, every 65 ms). The list *animData* of the armor has 51 lines, and the program uses fixed numbers in it: 0 stands, 1 to 4 run, 8 to 13 crouch, 14 falls, 19 jets, 22 to 24 sit, 25 to 37 die. In this order: what a script asked for with `Player::setAnimation`, until it ends; sitting; the jet; falling at 10 metres a second or more; and otherwise the one whose feet go where the player goes, if that is faster than 0.35 metres a second.
- **How fast** (0x41085c). The first node of a shape is its box, and in an animation it moves as far as the feet walk. The speed of the player over that is the speed of the animation, between 0.66 and 1.5. A change takes 0.12 seconds.
- **Looking up and down** is an animation of its own, `looks`, at 0.5 − angle × 0.651. The list says for each animation whether it counts: for the player inside, for the same player from outside, and for others.
- **The back stays upright** (0x40fce9 to 0x40fd43, 0x5bca14). While `looks` counts, the node `lowerback` ignores how the hips are turned and takes a fixed turn of 90 degrees instead. For the player inside it also stays in the middle of the body. That is why the view doesn't sway while you run.
- **Hands** (0x419ba4). What sits at the first two places points exactly where the player looks. The arm only gives the position.
- **Weapons** (0x41a944). `activation`, `fire`, `reload`, `noammo` and `ready` start with their state. `spin` turns while the weapon fires and gets faster and slower with SpinUp and SpinDown. `ambient` always runs.

## Shots and explosions of the first Tribes

- **Bullets** (0x45cf8c, 0x45d6b0). *tracerPercentage* of them only show a line: a triangle, a pixel wide at the front, *tracerLength* metres long.
- **Discs** pull a band behind them (`trailadd2.bmp`), *trailLength* metres long and *trailWidth* wide. Rockets leave a cloud of smoke every *smokeDist* metres, grenades one every *projSpecialTime* seconds.
- **The laser** (0x463b58) shows for *beamTime* seconds, 8 centimetres wide. It shows one column of its picture after the other.
- **The ELF gun and the repair gun** (0x46abd4, 0x46b214) draw *numSegments* bolts. The middle of a bolt moves to the side by up to its length times *displaceBias*, then the middles of both halves, *segmentDivisions* times. After *updateTime* milliseconds it gets a new form.
- **Explosions** (0x46dd74, 0x46e24c, 0x46e5a4) run the first animation of their shape once, in *timeScale* times its length. They face the camera with *faceCamera* and get a random turn with *randomSpin*. *radFactors* and *colors* change their light at *timeZero* and *timeOne*. *shiftPosition* moves them towards the camera, so that a wall doesn't hide them.

Not drawn yet: flying debris, shadows, marks of bullets on walls, and the shield around a player that is hit.

## Sound of the first Tribes

- **How loud.** Everything counts in steps of 100 decibels: 0 is full, 1 is silent. A sound starts at *baseVolume* − log2(setting) · 0.069, where the setting is `$pref::sfx3DVolume` for sounds with a place and `$pref::sfx2DVolume` for others, and at least 0.01. From *minDistance* to *maxDistance* it falls evenly in decibels, and beyond that it is silent. The side that is turned away gets up to 20 decibels less.
- **Voices** use the data block `Profile3dVoice`. Each client says one line at a time. `~w` at the end of a message names a sound that has no place.
- **Landing.** The list of animations has a sound for it, but the program never chooses that animation by itself. So there is none.

The music came from the CD and isn't in the installer.

## Settings of the first Tribes

- **Start values** are in the program (0x424380 and 0x51f9a0), not in a script. `onExit` in `GUI.CS` writes all `pref::` variables to `config\ClientPrefs.cs`, without the `$` in the pattern.
- **A button for a key** (`FearGui::CFGButton`, message 140410) looks for the binding with its *command*, or with its action and value, and for the release if it has one.
- **After a click** it waits. Escape cancels, and the key of the console is ignored. Shift, Control and Alt only count by themselves when they go up again. If another button of the page has the key, that one loses it, and a text says so.
- **Files.** Opening the page saves the keys as `temp\tempCFG.cs`, and closing it as `config\config.cs`. CANCEL (140427) runs the first one again, DEFAULTS (140426) runs `sae.cs`.
- `Client::getMouseXAxisFlip` answers True if the binding has *no* `Flip`.

## The camera of the first Tribes

Who doesn't play steers an `ObserverCamera` (its step is at 0x435124).

- **Flying** (`Observer::setFlyMode`): 10 metres a second along the way it looks, 30 with the jet. It can look up and down by 80 degrees. The scripts say whether it can move and whether it can turn. A camera that can't turn can't move either.
- **Circling** (`Observer::setOrbitObject`): around the middle of the object's box, at the distance that the script gives. Forwards and backwards change the distance, between the two limits of the script.
- A distance of 0 looks through the eyes of the object, and less than 0 from that far behind it.

Eyes and hands of a player are nodes such as `dummy eye36`. Each level of detail has its own, with its size as the number, and all are in the same place.

If ground or a building is behind the object, the camera comes closer, so that 2.5 centimetres are left to the wall (0x4493d8). The view from behind a player works the same way.

## Recordings of the first Tribes

- The program starts from the state in the last message and repeats all moves that the server didn't know yet, as Tribes 2 does.
- A message about another player is taken one tick further with their last move (`$net::predictForwardTime` would add more, 0x6a7050), and they glide to that place in 64 ms (`$net::interpolateTime`, 0x6a7054; both used in `0x414077`). Until they are there, they don't go on by themselves (`0x414c2d`). **We differ here:** ours always go on, and only the difference fades, in 256 ms. That is smoother, and nobody aims in a recording. Our program doesn't read the two settings.
- Each packet says which page is open and whether the list of scores lies over it (`0x406000`, `0x4dc22c`).
- The bits for whom the own team sees come as changes: a set bit turns the old one around.
- A sound with a place comes as a direction and a part of its greatest distance, seen from the listener.
- At the end the program calls `onPlaybackFinished`. The scripts then open the page with the recordings, or play another one.

[network-evidence.md](network-evidence.md#recordings-of-the-first-tribes) describes the files and how well the result fits.

## The network of the first Tribes

Read from the program: sending `0x58bbf4`, receiving `0x58bec0`, confirmations `0x58bb10`, silence `0x58c6a4`. Bits count from the lowest one of each byte.

- **Head of a packet:** a bit that is 1 within a connection, one bit of the connection's key, 9 bits with the number of the packet, 5 bits with the last of the other side's reports that arrived, then ranges of packets that arrived (3 bits for the length, 5 for the start), three zero bits, and 5 bits for the kind. It ends on a whole byte.
- **Kinds:** 0 data, 2 leave, 3 ask, 4 welcome, 5 refuse, 7 "are you there?", 16 only confirms. 8 is added to what is sent again. Kinds 2 to 5 have the whole key (32 bits) after the head. 2 and 5 also have a reason as text.
- **Numbers:** a packet has to be at most 30 after the last one. Those in between count as lost. A side that has 30 packets on their way waits.
- **Finding servers** needs no connection. These packets start with `0x10`, the kind, `0xff`, a byte, the number of the question in 16 bits, and two more bytes. Kind 3 asks who is there. Kind 4 answers: the byte is `0xf0`, the last two are `0x20` and the number of players, then come the version of the messages and 30 bytes with the name. Kind 7 asks for more, and 8 answers with bits as in a connection: version, `Tribes`, `1.0`, name, players (8 bits), most players (8), mission, dedicated (8), password (8), `$CPU::estimatedSpeed` (32), `$modList`, `$Game::MissionType`, `$Server::Info`, both headings of the scores, and their lines as long as they fit into `0x5d4` bytes. A line starts with two letters: `01` heading of the teams, `00` team, `11` heading of the players, `10` player. The program asks up to three times, for 1.5 seconds (kind 3) or 2 seconds (kind 7) each.
- **Lists of masters** (`0x54f4e2`, `0x54dd6c`): the program sends kind 3 to a master, and `0xff` as the third byte asks for the first packet. The answer has kind 6, and the third and fourth byte are the number of this packet and how many there are. After the head, the first packet has the name of the master and a message, each after its length in a byte. Then come the number of servers (16 bits, high byte first) and the servers: the length 6, four bytes of the address, and the port (low byte first). A packet that is missing is asked for with its number as the third byte. If a master is silent, the next one gets its turn.
- **Silence:** after 3 seconds it asks, then after 3 seconds more each time. After 15 questions, 48 seconds, the other side is gone.
- **Version 1.11.** The ZIP file has version 1.8, and the official patch to 1.11. We compared the order and sizes of the fields that both programs read and write in messages, not every line of code. Two things differ. (Addresses in this point are those of 1.11.)
  - When it joins (`0x42abb8`), a player sends `1.11`. Version 1.8 replaces what follows the point by `0`. The server (`0x42aeac`) refuses anything below 11 there.
  - In data blocks, the names `shapeFile` (`ShapeBaseData`), `bulletShapeName` (`ProjectileData`) and `shapeName` (`ExplosionData`) can have a mark in front (written in `0x44a0e8`, read in `0x44a17c`): the byte `0xff` for `validateShape`, or `0xfe` with `validateMaterials`, too. Then a checksum of 32 bits follows the name.
  - The checksum (`0x44a078`) is a CRC-32 that starts with `0xffffffff` and isn't inverted at the end. It goes over the file of the shape and, with `validateMaterials`, over each texture in the order of the list of materials. Files that are missing are left out. The player's program compares it with its own files and gives up if it differs. The server never hears the player's checksum.
- **Versions 1.30 and 1.40.** We don't have these programs. What we know comes from `ModernTribes.exe` (15 September 2026, SHA-256 `746e9b5d…1e14288`), a program that players rebuilt from the source and that joins servers of all versions. We read its code and didn't run it. Addresses in this point are those of this program.
  - It knows one form of the messages for everything before 1.40, and our table of the fields matches it, apart from the marks and checksums of 1.11, which we didn't find in it. So 1.30 only means another number in the letter.
  - A player says `1.40` in the letter. A server that knows the new messages sets the highest bit of its own number in the welcome, and adds two bytes with the version of the messages, 1 and 1 (`0x634bc0`). Without that bit, everything stays as before.
  - In `DataBlockEvent`, the count and the number of a block then have 32 bits instead of 8, and `0xffffffff` stands for none (`0x60ed50`). References from one block to another keep their 8 bits.
  - The player's part to the server then starts with one more bit (`0x6fc470`): the camera is 4 metres behind the player.
  - The program also has a form of its own, 1.50. A player has to ask for it with more data in the letter. We don't.
- **Joining** (`0x42a9b4`, checked in `0x42ab84`): the version of the messages (1, in 16 bits), then texts: `Tribes`, `1.0`, the password, and `PCFG::Name`, `Gender`, `Voice` and `SkinBase`. Of the version `1.0` only the part before the point counts. The server refuses with one of "Wrong packet version.", "Wrong game type.", "Wrong game version.", "Wrong password." and "Server is full.", in this order. Its welcome has the number of the client and its own.
- **Names** have up to 16 letters. `\`, `"`, `~` and everything outside of ASCII become `*`. If someone has the name, it gets `.1` and so on.
- **Inside of a packet** (`0x550348`, `0x5506d0`): the sender's pause and size, if they changed, and those that it wants from the other side. Then events, the player's part, and the objects, each only if there is any. `$pref::PacketRate` is between 1 and 30 (10), `$pref::PacketSize` between 100 and 450 bytes (200).
- **The player's part to the server** (`0x405cb0`, `0x405e70`): how wide the player sees, the number of the first move, and up to 30 moves that the server hasn't confirmed. Each move only says what differs from the one before.
- **What a server says first**, as the recordings show it: teams, players, calls of script functions, all data blocks by their kind, names on the map, and scores. Then the objects that everyone always knows (volumes, palettes, ground, sky, sun, buildings, area of the mission), each with its number on the server, and a bit that says when they are complete. The player's program answers with the script call `CGADone`. Only then come the others.
- **Shots have no message of their own for the explosion.** Their last message says where and when they ended. The same holds for stations and mines: they explode when a message says that they don't work any more.
- **Orders** have 1 as long as nobody accepted them, and 2 after that. An order to oneself starts with 2.
- **The server** skips moves that it has, does one for each 32 ms, and tells how many it did.

## How players of the first Tribes move

This part is about `Tribes.exe` of the first game (1998), not about Tribes 2. Addresses are those of the program in `tribes_fullgame.zip`. Values in *italics* come from the data block in `ArmorData.cs`. Gravity is `contGravity` of the mission.

One tick (0x415284) takes 0.032 seconds:

1. **Wish.** The keys give a speed to the side and ahead, limited to the larger of *maxSideSpeed* and *maxForwardSpeed* (or *maxBackwardSpeed*). Crouching halves it.
2. **Jump**, within 8 ticks of touching a surface that rises less steeply than *jumpSurfaceMinDot*. The speed up grows by *jumpImpulse* / *mass* times how level the surface is. Players who want to go away from a slope also get speed in that direction.
3. **Jet.** It starts with at least 5 energy, goes on above *minJetEnergy*, and costs *jetEnergyDrain* a tick. Without a direction, or within 8 ticks of a jump or a surface to jump from, all of *jetForce* pushes up. Otherwise a part pushes in the direction: 1 − speed that way / *maxJetForwardVelocity*, at most *maxJetSideForceFactor*. The rest pushes up.
4. **Ground.** With contact in the last tick, the speed is pulled towards the wish by at most *groundForce* / *mass* · min(grip · *groundTraction*, 1) in a second.
5. **Way.** It ends at the place plus the average of old and new speed. The player goes there in steps of 0.3 metres and looks at what it touches after each one (0x51b758). After a hit the steps are 0.075 metres, and after three hits the player stays and loses all speed.

Each touched surface (0x416d5c) takes away the speed into it, plus 0.0001. How level it is adds to the grip, which otherwise falls to 60% in each tick. That is why you ski: while you jump, there is hardly any contact and so hardly any pull. More than *minDamageSpeed* into a surface costs (speed − *minDamageSpeed*) · *damageScale*.

A step (0x416974) needs a steep and a level surface at once. The player is put on top if that is at most 0.6 of half of its height, and there is room.

What a player touches depends on the kind of thing:

- **Ground** (0x56d954): only the triangle below the middle of the player, as a ball with half of the height as radius.
- **Buildings** (0x557f68): a box that never turns with the player, cut by the tree of the building.
- **Shapes** (0x5ab674): the same ball against all triangles of the detail named `collision`, or of the first one. They can't be part of a step.

Two things are easy to miss. The program picks buildings and shapes near the end of the way only. And turning a number into a whole one (0x487bcc) leaves the processor cutting digits off instead of rounding, for the rest of the game. Without that, players drift apart by a millimetre within a second.

**How this was checked.** We ran the original code for the tick in an emulator, with its own code for the ground and buildings, on 228 random walks of 110 ticks on average. We replaced sound, animation and memory, and wrote the choice of what is near ourselves. In 222 of these walks we compared every tick, and 217 of them stay within a millimetre and a millimetre per second. The other five end between a millimetre and four centimetres apart. We think that a difference in the last digit decides there whether a surface is touched, but didn't follow each one. The ball agrees in all 300 cases. We didn't run the program's choice of the detail and the nodes of a shape. A player can't jump during the landing animation either, but only a script could start that one.
