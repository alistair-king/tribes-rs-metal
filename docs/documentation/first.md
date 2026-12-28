# The first Tribes

Starsiege: Tribes (1998) has the same kinds of files as Tribes 2, in older forms, and its rules are scripts too. So far the engine can read its files and scripts and show its missions. It isn't a game yet. The [plan](../../plans/pending/2026-12-28-first-tribes.md) lists the steps and what we found out on the way.

`tribes first MISSION` goes through these parts:

```text
unpack ──> vfs ──> vm (older language) ──> world ──> scene ──> draw
           volume                          objects   ground, palette, materials,
                                                     model/first, interior/first
```

## From files to objects

- **`first/unpack.rs`**: `game_data(zip, cache)` takes the folder with the game out of the ZIP file, once, and returns where it is. `is_game(folder)` tells whether a folder holds the first game.
- **`first/volume.rs`**: `directory(file)` lists what a `.vol` or `.ted` file holds. `Vfs::mount_volume(name)` adds a volume to the game's files, as the scripts of the game do.
- **`vm`**: `Vm::language` is `First` if `Vfs::is_first()` says so. The parser then takes blocks such as `instant Turret "x" { … };`, and `exec("Item")` means `Item.cs`.
- **`first/world.rs`**: `World` holds the objects of a mission as a class and a table of texts. `load(game, user, mission)` runs the scripts with data blocks and then the mission, and mounts the volumes that the mission names. `missions(game, user)` lists all missions.

## What is seen

- **`first/palette.rs`**: `Palettes::read` reads a `.ppl` file, `picture(bytes, palettes)` turns a picture with one byte for each pixel into colours, and `Kind` says how it is blended. `Palettes::haze` is what things far away turn into.
- **`first/materials.rs`**: `read` reads a list of pictures or plain colours (`.dml`). The ground, the sky, shapes and buildings all use it.
- **`first/ground.rs`**: `read(list, block)` gives heights, one `Square` for each 8 metres and the light at each corner. `Square::uv` turns and flips the picture. `lzh.rs` unpacks the data.
- **`model/first.rs`**: reads shapes (`.dts`, versions 5 to 8) into the `Model` that Tribes 2 uses. `Model::read` chooses the reader by the first four bytes. Each level of detail becomes a part of its own. Sequences are not read yet.
- **`interior/first.rs`**: `index` reads which files belong to a building (`.dis`). `looks` puts form (`.dig`), light (`.dil`) and materials together to triangles and sheets of light. A mission can replace the light of single surfaces.
- **`first/scene.rs`**: `Scene::load` turns the objects of a mission into buffers and pictures. `Scene::draw(eye, size)` lists what a camera sees: the ring of the sky, nine copies of the ground, buildings and shapes, and last whatever is see-through, from far to near.
- **`first/viewer.rs`**: `Viewer` is the free camera. It implements `Game`, as `Play` does for Tribes 2. `warnings` lists what a mission needs and doesn't get.

`sight.rs` (which part of the world a camera sees) and `Mesh::triangles` serve both games.

## Tests

`first/tests.rs` needs the ZIP file. It reads every file of each kind, loads all missions, compares the light of the ground with the sun, checks that stations stand on floors, and saves pictures as `target/pictures/first-*.ppm`.

```sh
cargo test -p tribes-engine --lib -- --include-ignored first::
```
