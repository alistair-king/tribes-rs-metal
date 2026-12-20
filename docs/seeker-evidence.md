# Shoulder missile guidance evidence

## Source and limits

The supplied base installer's CRC-verified Wise stream 205 contains a 4,354,048-byte PE32 x86 image. REA identified SHA-256 `7ad1d40a6aa74a25d089af6bd6f34fcc20a172fd5932ded82c69fca673e7f8f9`. The deep analysis provider was unavailable. The addresses below are static virtual addresses from local LLVM objdump output and PE section mapping at the preferred image base. No game code ran. Neither an original gameplay trace nor a server capture has been obtained. All original bytes and disassembly stay out of Git.

## Flare selection

- At 0x637180–0x6371a8 the registered flareDistance and flareAngle fields are at offsets 0x160 and 0x164. At 0x637aaa–0x637ae8 the angle is multiplied by pi and 1/180 and its cosine stored at offset 0x1a0.
- The routine at 0x638eb0 returns early for no target and fixed position modes. In the object path, a missing current pointer can be restored from a second pointer at offset 0x378. At 0x638fe0 the flare scan requires those pointers to match. The loop uses the set registered as FlareSet at 0x439827–0x439832. The flag check is consistent with an authoritative simulation path.
- At 0x639079 a nonzero field at offset 0x280 disqualifies a candidate. The routine measures distance from the projectile to the object's box centre, skips distances greater than the configured limit or current best and requires the normalised dot product to exceed the cosine. Equal distances allow a later candidate to replace the first. The loop at 0x639051–0x6391dd has no intervening world ray query. This does not imply that a missile can pass through cover.
- A change of target decrements the previous object's field and increments the new one at 0x63921c–0x639268. This supports interpreting the field as an incoming missile count. The offline implementation checks current guidance slots. At 0x6393ab–0x63940e the explosion path searches FlareSet for the current target and calls the apparent object deletion routine at 0x439de0.
- Offline assumptions include slot order as set order, the flare point as box centre, and the existing casing delay and heat checks. A released flare slot cannot retain an old missile's lock. Launcher sight tests and projectile collision remain separate.

## Repeatable offline trace

Run `cargo test -q -- guidance_trace edited_stock_scripts --ignored --nocapture`. The controlled trial starts three powered missiles tracking a hot target, one fixed position and one unguided launch at (0,0,1) with velocity (0,60,0). A wall at Y=10 breaks launcher lock. Flares are at (0,60,1) and (8,25,1). Each row is one 8 ms guidance update, without integrating position.

| Trial | First object missile | Second | Third | Position | Unguided |
| --- | --- | --- | --- | --- | --- |
| Stock 30 degrees | Flare 1 | Flare 0 | Object 0 | (0,70,1) | None |
| Script edited to 5 degrees in memory | Flare 0 | Object 0 | Object 0 | (0,70,1) | None |

The first stock missile's velocity becomes approximately (0.9461,61.5927,0). When flare 1 expires its missile returns to object 0. A replacement flare outside the cone does not inherit the lock. The separate stock_missile_lock_wet_fire_and_guidance test runs actual firing and flare scripts through impact and checks the independent deletion timer of an unclaimed flare.

## Terrain and missile timing

- Registration at 0x637120–0x637178 associates offsets 0x150 through 0x15c with terrainAvoidanceSpeed, terrainScanAhead, terrainHeightFail and terrainAvoidanceRadius. Validation around 0x6375da–0x63772a limits the rate to 0–2000 and the scan to 0–200. Offline loading rejects invalid settings instead of clamping them.
- The normal and avoidance angular limits around 0x637a18 and 0x637a60 use a single precision 0.032 second factor at 0x7adf30, with double precision pi and 1/180 for the conversion. Position updates around 0x63a382 reference the same factor. This supports a 32 ms missile step in the original. It does not establish packet cadence, player prediction or network precision. Offline guidance retains 8 ms steps and scales the angular limits accordingly.
- At 0x639cf4–0x639e75 a disabled scan skips avoidance. Within the radius a clear approach suppresses avoidance. The object query includes the target type and checks for a terrain hit. Offline rays use terrain alone and the current target point, so object bounds may change the result at close range.
- At 0x639e75–0x639fcf the first terrain ray extends along the steered direction by the scan distance with the clearance subtracted from Z. A second ray tests directly below when the first misses. The correction toward world up is bounded separately around 0x639fd5–0x63a227.

The guidance trace above also integrates a level launch at 60 m/s from (0,0,4) toward (0,220,4) over flat terrain. The supplied 180 degree/s, 25 m scan, 12 m clearance and 100 m radius produced a 17.259 m peak and a return to fuse range at Z=4.262 m. Editing only the scan among those fields to zero kept altitude at 4 m. Portable tests separate the diagonal and vertical probes, interior floors, clear approaches and obstructed approaches. These are offline results.

## Unoccupied vehicle locks

The stock command registration at 0x5f2ff0–0x5f2ffa identifies the setHeat binding at 0x5f1e50. It compares against 0 and 1 at 0x5f1e6d and 0x5f1e81 and calls virtual slot 0xe8 at 0x5f1ed9. The supplied vehicle.cs uses 0 for water entry and 1 for exit. Offline dry spawning currently assumes full heat. The original constructor, exact contact test, and the relationship of the next virtual slot to in-flight steering still need verification.

Run `cargo test -q alcatraz -- --ignored`. At the initial viewpoint (349,-640,280) the dry mobile base is visible about 74 m away. Its rotated DTS bounds receive a vehicle contact. A player-only query misses it. The stock launcher locks, fires and guides a missile toward the mobile base. Raising river height in memory above its centre executes the water callback and drops the lock. Restoring the surface at Z=257.516 allows reacquisition. The Havoc's bounding box bottom is near Z=257.069, so this approximation cools it on the first step. Neither placement was moved.
