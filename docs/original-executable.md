# What the original executable tells us

The installer contains `Tribes2.exe` unencrypted. We read it to find out how the engine behaves where scripts cannot show it. Nothing from it is copied into the program: the tables below hold names, numbers and argument counts.

| File | Contents | How it was read |
|---|---|---|
| `src/engine/calls.tsv` | 1,268 functions and methods with argument counts | Each is registered by a call that pushes its name, usage text and counts |
| `src/engine/sim/classes.tsv` | 287 classes, their parents, type masks and 1,428 fields with defaults | See below |
| `src/engine/sim/globals.tsv` | 204 variables the engine sets before any script runs | Variable registrations, with the value stored in the program |

**Classes.** Each class has a small object that links it to its parent and registers its fields by name, type, offset and array size. To get defaults, we ran each class's constructor in a CPU emulator ([Unicorn](https://www.unicorn-engine.org/) 2.1.4) with memory allocation and Windows calls replaced by stand-ins. The program's own conversion code then printed each field. Twelve interface classes stopped partway, so a few of their defaults may be wrong. None of them are game objects.

**Conversions.** The same method converted test values such as `"300 -1 0 0"` as a colour. The results are the expected values in `src/engine/sim/tests.rs`.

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
| Image datablock | The state's script, `onMount(obj, slot, state)`, `onUnmount(obj, slot, state)` | Weapon images |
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
