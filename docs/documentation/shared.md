# The modules below

## `collision.rs`

`V` is a vector. `World` holds triangles in a grid of cells 8 m wide. The terrain comes first and repeats in all directions. Every other triangle belongs to an object.

| Method | Does |
|---|---|
| `with_terrain(origin, spacing, heights, holes, mask, pad)` | A world with terrain. `pad` is the size of the largest body that will move in it |
| `insert_object(id, mask, triangles)`, `remove_object(id)` | Add or take away an object |
| `cast_types(origin, delta, mask, exempt)` | The first hit of a ray: point, normal and object, or `None` in place of the object for terrain |
| `sweep`, `sweep_block` | The first face that a moving box meets. The second takes a turned box |
| `touches`, `touches_block` | Whether a box overlaps any face |
| `contacts(hull, pose, ...)` | Where a `Hull` touches faces, for vehicles (`collision/hull.rs`) |
| `resolve(feet, velocity)` | Pushes a player out of faces. Returns the slope underfoot |
| `touched(feet, margin)` | Objects next to a player |

`mask` holds the bits of `$TypeMasks`. A player is three spheres here, not a box, as the original has it. That is part of the movement feel we tuned.

## `movement.rs`

A player on foot. `Body::accelerate(armour, gravity, medium, push, recharge, energy)` changes speed and energy, and `Body::travel(armour, world, contact)` moves. Both cover one step of 8 ms, so the engine calls them four times per tick. `Armour` holds the script's values. `Medium` describes the liquid around the player.

`tests/traces/` has recordings of the first engine of this project. The movement must match them to within 1 cm.

## `interior.rs`, `terrain.rs`, `spawns.rs`

- `solid(bytes)` returns a building's triangles and bounds for collision, `looks(bytes)` its vertices, pieces and lightmaps for drawing. Both read the most detailed level only.
- `Materials::parse(bytes)` reads which pictures cover a terrain and how strongly. `empty_squares(runs)` lists the holes.
- `Nodes::read(bytes)` reads places to spawn from a `.spn` file.

## `model.rs`

`Model::read(bytes)` loads a `.dts` shape, and `add_sequences(bytes, alias)` adds a `.dsq` file. `pose(running)` takes sequences with their positions from 0 to 1 and returns where each node is, what is visible and which picture shows. `find_node` and `find_sequence` look up names. `hull` and `collision` give triangles. Skins that bend are not supported, and stock players don't need them.

## `nav.rs`

`Graph::read(bytes, spacing, terrain)` loads ways for bots from a `.nav` file. `path` and `distance` search it, and `Gates` closes doors for the other team.

## `matrix.rs`

`Transform` is a position with a rotation. `parse` and `print` read and write them as scripts do: `x y z`, an axis and an angle, which turns clockwise.

## `audio.rs`

`playable(bytes)` turns the compressed WAV files of the game into plain ones and passes others through.

## `network.rs`

The format in which the original sends moves, acknowledges them and corrects the player. Nothing in the game uses it yet. It is kept, with its tests, for multiplayer. The evidence is in [move-evidence.md](../move-evidence.md).
