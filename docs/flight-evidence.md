# Flying vehicle evidence

These static observations use the same supplied PE32 image, hash and section mapping as [the seeker notes](seeker-evidence.md). Addresses are preferred-image virtual addresses. No runtime comparison, network timing or server prediction behaviour is implied.

## Controls and energy

Vehicle fields registered near 0x609900 include jetForce at 0x3a8, jetEnergyDrain at 0x3ac and minJetEnergy at 0x3b0. The move path at 0x60b2f6 checks the jet button. When the latch at 0x980 is clear it compares energy against minJetEnergy, accepting equality. An already active latch branches via 0x60b600 straight back to the drain. Subtraction below zero clears the latch and clamps energy to zero. Release clears the latch. The offline integrator scales the debit to the existing 8 ms step using the project's 32 ms energy interval. Original tick phase and recharge ordering need a runtime trace.

For the full-power path at 0x61039b, a positive forward input selects mode 0, negative selects 1 and zero selects 2. The three branches at 0x610951 apply forward, reverse or vertical jet force respectively. The vertical branch multiplies by vertThrustMultiple. The speed gate applies to forward boost and the longitudinal maneuvering input. Lateral input and reverse boost are separate. Reduced-power operation is unverified.

## Linear forces

FlyingVehicleData registers maneuveringForce through vertThrustMultiple around 0x60f85c–0x60fa2c. The force path uses velocity length, minDrag, and a low-speed multiplier of one minus speed divided by maxAutoSpeed. The linear stabilization at 0x6106d1 projects velocity onto the forward and lateral axes. Surface damping at 0x610853 and 0x6108eb uses speed and projected velocity. The gravity constant at 0x7a1a20 agrees with the supplied default gravity. Opposing lift follows local up.

The probe at 0x610d10 casts down from the vehicle transform by hoverHeight plus 10 m, with a separate createHoverHeight branch. A miss uses the full segment. The result is the distance above hover height divided by 10. At 0x61079c a positive result reduces lift in proportion to weight using the double 0.1 at 0x7a6048, and a negative result adds jet force scaled by the deficit. The preview uses normal hover height for a mission-placed vehicle.

The current solver activates on first movement to preserve the authored spawn. It stores displacement relative to spawn to reduce precision loss. It samples the centre and eight bounding-box corners for static contact and removes normal velocity. Full convex contact, impact callbacks, passenger inertia, water forces and motion of other vehicle classes need further work.

## Steering observations for follow-up

The stock field name registered at offset 0x38c is spelled maxSteerinAngle. The supplied Shrike script spells it maxSteeringAngle. The flying constructor at 0x60f434 sets the field to single-precision pi. Check for alternate assignment before assuming the script spelling takes effect. The base move path around 0x60b238 accumulates and clamps two inputs. Below maxAutoSpeed the flying move at 0x6102b8 multiplies both by autoInputDamping. At 0x610acf the ratios to the steering limit are multiplied by their absolute magnitudes before steeringForce and steeringRollForce are applied. The angular drag, inertia and roll recovery still need comparison with actual motion.

## Steering and sound implementation

The preview uses the registered spelling and the constructor default when absent. The vehicle data reads observed at 0x60911b and 0x60959c are associated with serialization. No second field registration was found. A test adds maxSteerinAngle to the supplied script in memory and verifies the bound value changes.

Torque scales by inverse mass at 0x610cc9. The body setup at 0x60a3b3 calls 0x5c5d10, which starts with an identity inertia matrix. The current integrator uses local angular velocity with that approximation. Roll feedback uses vertical tilt and lateral slip as observed at 0x610bb6 and 0x610be9. Angular update order, the mouse input scale, the damping interval and rotation-only contacts remain provisional. The preview consumes accumulated relative input once at the next simulation step.

Client initialization at 0x6100e4 starts engineSound. At 0x611241 the client reads jetSound and starts or stops its source based on the jet latch. The preview uses the supplied profiles with the existing spatial attenuation and the banked cockpit right axis. Overlapping vehicles share the loudest source per loop.

## Impact dispatch

The block at 0x60c386 subtracts current velocity from the saved vector and measures its length. The client branch at 0x60c4c3 tries hardImpactSpeed and then softImpactSpeed, accepting equality. It uses the corresponding profile from offsets 0x330 or 0x32c. The server branch around 0x60c546 compares strictly against minImpactSpeed before invoking the impact callback. The current preview sends each resolved static contact to the script, whose own comparison gates damage. It uses the velocity lost at the surface as the impact vector. Tangential slip and angular momentum still need richer contact resolution.

In scripts/vehicles/vehicle.cs, VehicleData::onImpact uses %data for damage but reads an unset %vDataBlock in the sound section. An unset field read returns empty in this preview. A request to play an empty profile produces no voice. The separately observed client path supplies crash audio.
