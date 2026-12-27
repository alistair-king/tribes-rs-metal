# The modules below

## `collision.rs`

`V` is a vector. `World` holds triangles in a grid of cells 8 m wide. The terrain comes first and repeats in all directions. `slants(x, y)` says along which diagonal a square is cut. Every other triangle belongs to an object.

| Method | Does |
|---|---|
| `with_terrain(...)` | A world with terrain |
| `insert_object(id, mask, triangles)`, `remove_object(id)` | Add or take away an object |
| `cast_types(origin, delta, mask, exempt)` | The first hit of a ray: point, normal and object, or `None` in place of the object for terrain |
| `sweep`, `sweep_block` | The first face that a moving box meets. The second takes a turned box |
| `touches`, `touches_block` | Whether a box overlaps any face |
| `contacts(hull, pose, ...)` | Where a `Hull` touches faces, for vehicles (`collision/hull.rs`) |
| `faces(low, high)` | Faces near a box, with their normals |
| `insert_parts(id, parts)` | Gives an object convex parts. Players collide with these, and everything else with its faces |
| `walls(low, high, way)` | What players move against: `faces`, with the parts of objects that have any. With a way, only faces that can matter for that movement |

`mask` holds the bits of `$TypeMasks`.

### `collision/prism.rs`

What an upright box meets on its way, by the rules of the original's `ExtrudedPolyList`. `Prism::new(low, high, way, velocity)` stretches the sides of the box along its way. `hits(faces)` returns when it first touches one, how high the obstacle is there, and the normals and owners of the faces it touches at that moment. A face can have any number of corners and counts as a whole.

## `movement.rs`

A player on foot or by jet. `Body::tick(armour, push, around, obstacles, energy)` is one tick of the original: look for ground, change speed and energy, move. It follows `updateMove`, `updatePos`, `step` and `findContact` of the original program in order and with its numbers. `Armour` holds the script's values, `Push` what the player wants, `Around` gravity, zones and liquids, and `Obstacles` the world, other players and their boxes. `Met` lists what was touched and how hard.

Real recordings check it. They say where the original server had the player, and our own ticks from the same keys must usually end at exactly that place. [network.md](network.md#tests) shows how to run that test.

## `interior.rs`, `terrain.rs`, `spawns.rs`

- `solid(bytes)` returns a building's triangles, convex parts and bounds for collision, `looks(bytes)` its vertices, pieces and lightmaps for drawing. Both read the most detailed level only. `interior/solids.rs` reads the parts, which follow the lightmaps in the file.
- `Materials::parse(bytes)` reads which pictures cover a terrain and how strongly. `empty_squares(runs)` lists the holes.
- `Nodes::read(bytes)` reads places to spawn from a `.spn` file.

## `model.rs`

`Model::read(bytes)` loads a `.dts` shape, and `add_sequences(bytes, alias)` adds a `.dsq` file. `pose(running)` takes sequences with their positions from 0 to 1 and returns where each node is, what is visible and which picture shows. `find_node` and `find_sequence` look up names. `hull` and `collision` give triangles. Skins that bend are not supported, and stock players don't need them.

## `nav.rs`

`Graph::read(bytes, spacing, terrain)` loads ways for bots from a `.nav` file. `route` and `distance` search it, `straighten` turns a route into a path, `places` offers points all over a cell, and `Gates` closes doors for the other team.

## `matrix.rs`

`Transform` is a position with a rotation. `parse` and `print` read and write them as scripts do: `x y z`, an axis and an angle, which turns clockwise.

## `audio.rs`

`playable(bytes)` turns the compressed WAV files of the game into plain ones and passes others through.
