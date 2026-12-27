// The game's and the player's files in the private storage of the browser. Only
// a worker can use this, because it reads and writes at once.
import { add_file, changes, clear_files, Import, Parcel } from "./tribes_web.js";

// Says that the game is complete. It is written last and deleted first.
const MARK = "complete";

// A file or a part of one, wherever it is.
class Blobs {
  static reader = new FileReaderSync();
  constructor(blob) {
    this.blob = blob;
  }
  read(bytes, offset) {
    const part = this.blob.slice(offset, offset + bytes.length);
    bytes.set(new Uint8Array(Blobs.reader.readAsArrayBuffer(part)));
    return part.size;
  }
}

const root = () => navigator.storage.getDirectory();

async function open(parts) {
  let folder = await root();
  for (const part of parts) folder = await folder.getDirectoryHandle(part, { create: true });
  return folder;
}
async function place(path) {
  const parts = path.split("/");
  const name = parts.pop();
  return { folder: await open(parts), name };
}
async function remove(path) {
  const { folder, name } = await place(path);
  await folder.removeEntry(name, { recursive: true }).catch((e) => {
    if (e.name !== "NotFoundError") throw e;
  });
}
// `fill` gets an object with `write` for the file.
async function save(path, fill) {
  const { folder, name } = await place(path);
  const file = await folder.getFileHandle(name, { create: true });
  const access = await file.createSyncAccessHandle();
  let at = 0;
  try {
    access.truncate(0);
    fill({
      // Each piece comes after the one before.
      write(bytes) {
        const full = () => new Error("The storage of the browser is full.");
        try {
          if (access.write(bytes, { at }) !== bytes.length) throw full();
        } catch (e) {
          throw e.name === "QuotaExceededError" ? full() : e;
        }
        at += bytes.length;
      },
    });
    access.flush();
  } finally {
    access.close();
  }
}
export async function* walk(path) {
  for await (const [name, entry] of await open(path.split("/"))) {
    if (entry.kind === "directory") yield* walk(`${path}/${name}`);
    else yield { path: `${path}/${name}`, file: await entry.getFile() };
  }
}

export async function isComplete() {
  return (await root()).getFileHandle(MARK).then(
    () => true,
    () => false,
  );
}
// Unpack the installer. `tell` hears how much is done, from 0 to 1.
export async function importGame(installer, tell) {
  await forgetGame();
  const unpack = new Import(new Blobs(installer), installer.size);
  try {
    for (let names; (names = unpack.step()); ) {
      for (const name of names) await save(`game/${name}`, (file) => unpack.write(file));
      tell(unpack.part());
    }
  } catch (e) {
    await forgetGame();
    throw e;
  } finally {
    unpack.free();
  }
  await save(MARK, () => {});
}
export async function forgetGame() {
  await remove(MARK);
  await remove("game");
}

// Take what the player brought: `files` with their paths in the folder or file
// `name`. The result is what became of it.
export async function add({ name, files }, tell) {
  const parcel = new Parcel(name);
  try {
    for (const { path, file } of files) parcel.add(path, new Blobs(file), file.size);
    const there = [];
    for await (const { path } of walk("user")) there.push(path);
    const summary = parcel.sort(there);
    for (const folder of parcel.mods()) await removeMod(folder, "prefs");
    const places = parcel.places();
    for (const [i, place] of places.entries()) {
      try {
        if (place) await save(place, (file) => parcel.write(i, file));
      } catch (e) {
        await remove(place);
        throw e;
      }
      tell((i + 1) / places.length);
    }
    return summary;
  } finally {
    parcel.free();
  }
}
// Recordings of a mod are the player's.
async function removeMod(folder, ...kept) {
  const names = [];
  const inside = await open(folder.split("/"));
  for await (const name of inside.keys()) names.push(name);
  const stays = ["recordings", ...kept];
  const gone = names.filter((name) => !stays.includes(name.toLowerCase()));
  for (const name of gone) await inside.removeEntry(name, { recursive: true });
  if (gone.length === names.length) await remove(folder);
}
// One thing from the list, by its path.
export async function removeThing(path) {
  if (/\.(rec|vl2)$/i.test(path)) await remove(path);
  else await removeMod(path);
}
export async function fileAt(path) {
  const { folder, name } = await place(path);
  return (await folder.getFileHandle(name)).getFile();
}
// How much the player has here besides the game.
export async function playerSize() {
  let size = 0;
  for await (const { file } of walk("user")) size += file.size;
  return size;
}
export const forgetPlayer = () => remove("user");

// Give the engine all files. It reads them when it needs them.
export async function mount() {
  clear_files();
  for (const folder of ["game", "user"]) {
    for await (const { path, file } of walk(folder)) add_file(path, new Blobs(file), file.size, file.lastModified);
  }
}
// Keep what the game wrote. A setting written here doesn't disturb a file that
// the engine still has open, because it has its own copy by then.
export async function keep(changed = changes()) {
  for (const { path, data } of changed) {
    if (data) await save(path, (file) => file.write(data));
    else await remove(path);
  }
}
