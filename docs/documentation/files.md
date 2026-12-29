# Files

## `install.rs`

`game_data(installer, cache) -> io::Result<PathBuf>` unpacks the installer once into `cache/GameData-SIZE` and returns that folder. If the folder exists, it is returned at once. It appears under its final name only when complete, so an interrupted start does no harm.

The installer is a row of compressed streams. The second one is the setup script. `file_names` finds each file's checksum and destination in it, and leaves out records that only change a file. `Unpacker` goes through the streams and matches them by checksum. It is an iterator over the files, reads 1 MB at a time and has one file in memory. Windows programs are skipped. Missing files are an error. `Unpacker::open_patch` does the same with the patch of the first Tribes, which has the same format.

## `disk.rs`

Everything the game reads or writes goes through these functions: `read`, `save`, `append_private`, `remove`, `rename`, `make_folder`, `list`, `changed`, `exists`, `is_folder`, `is_link`, and `File` for parts of large files. There are two versions with the same rules, and `disk/tests.rs` runs the same test on both.

- `disk/native.rs` uses real files. `save` replaces a file at once, so a failure leaves the old one.
- `disk/memory.rs` is for browsers, which can't open files at once. The page calls `add` with a `Source` for each file before the game starts. Nothing is read until the game needs it. `changes` tells the page what the game wrote, so that it can be kept. `clear` forgets everything before the page adds it anew.

Only writing the unpacked game in `install.rs` and the packet log still use `std::fs`. A browser needs neither.

## `archive.rs`

Reads compressed streams and ZIP archives, with `flate2`.

| Function | Does |
|---|---|
| `checksum(bytes)` | CRC-32 |
| `inflate(input, limit)` | Unpacks one stream. Returns the bytes and how much of `input` it took |
| `directory(file)` | Lists an archive on disk as `Entry` values, reading only its directory |
| `Entry::read(file, limit)` | Unpacks one file and checks its size and checksum |
| `store(files)` | Builds an archive without compression |
| `is_safe(path)` | False for absolute paths, `..` and drive letters |

Sizes are limited everywhere (32 MB per file in the game, 512 MB in a mod that a page unpacks), since a mod's archive can come from anywhere.

## `vfs.rs`

`Vfs` shows scripts one tree of files made of layers. From lowest to highest: `base`, then the mods in reverse order of the mod path. Within one mod the installed files come before those in `user/`, and archives before loose files.

| Method | Does |
|---|---|
| `open(game, user)` | Starts with `base` only |
| `set_mods("a;b")` | Changes the mods, the most important one first. An unknown name is an error and changes nothing |
| `refresh()` | Looks at the folders again |
| `read(path)`, `is_file(path)` | Upper and lower case make no difference |
| `read_root(name)` | Reads a file beside `base`, such as `console_start.cs` |
| `find_first(pattern)`, `find_next()`, `count(pattern)` | Searches with `*` and `?`. Names keep their spelling, because scripts make class names from them |
| `write(path, bytes)`, `remove(path)`, `is_writable(path)` | Only inside `user/`, in the folder of the first mod |

`items` maps each lower-case path to its winning source, either a loose file or an entry in an archive. Archives that can't be read are listed in `problems` and skipped.

**Used by** the VM (`exec`, file objects) and everything that loads a model, picture or sound, through `Vm::files`.
