// The game's and the player's files in the private storage of the browser. Only
// a worker can use this, because it reads and writes at once.
import { add_file, changes, clear_files, Import, Parcel } from "./tribes_web.js";

// Tribes 2 was here first, so its files are at the top. This worker has the name
// of its game.
const HOME = self.name === "first" ? ["first"] : [];
// Says that the game is complete. It is written last and deleted first.
const MARK = "complete";
// What the player brought waits here until all of it has arrived. `ready` then
// lists what is left to do, so that a new start can finish it.
const NEW = "new";
const READY = `${NEW}/ready`;

// What the game wrote and the storage didn't take yet: data by path, or
// `undefined` for a file that has to go.
const unkept = new Map();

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

async function root() {
  let folder = await navigator.storage.getDirectory();
  for (const part of HOME) folder = await folder.getDirectoryHandle(part, { create: true });
  return folder;
}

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
  // Nothing brings it back later. If this failed, it is still to be done.
  for (const own of unkept.keys()) if (own === path || own.startsWith(`${path}/`)) unkept.delete(own);
}
const full = () => new Error("The storage of the browser is full.");
const clearer = (e) => (e.name === "QuotaExceededError" ? full() : e);
// Replace a file at once or not at all: the browser only puts the new one in its
// place when it is closed.
async function replace(path, data) {
  const { folder, name } = await place(path);
  const file = await folder.getFileHandle(name, { create: true });
  let stream;
  try {
    stream = await file.createWritable();
    await stream.write(data);
    await stream.close();
  } catch (e) {
    await stream?.abort().catch(() => {});
    // A new file is there from the start, but empty.
    if (!(await file.getFile()).size) await folder.removeEntry(name).catch(() => {});
    throw clearer(e);
  }
}
// Write a large file piece by piece, which leaves a part of it if that fails.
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
        try {
          if (access.write(bytes, { at }) !== bytes.length) throw full();
        } catch (e) {
          throw clearer(e);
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
  // What is no game at all doesn't replace one that is there.
  const unpack = new Import(new Blobs(installer), installer.size, self.name === "first");
  try {
    await forgetGame();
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
  await replace(MARK, "");
}
export async function forgetGame() {
  await remove(MARK);
  await remove("game");
}

// Take what the player brought: `files` with their paths in the folder or file
// `name`. The result is what became of it.
export async function add({ name, files }, tell) {
  await settle();
  const parcel = new Parcel(name);
  try {
    for (const { path, file } of files) parcel.add(path, new Blobs(file), file.size);
    const there = [];
    for await (const { path } of walk("user")) there.push(path);
    const summary = parcel.sort(there);
    const places = parcel.places();
    const old = parcel.mods().flatMap((folder) => {
      mustBeMod(folder);
      const kept = ["recordings", "prefs"].map((name) => `${folder}/${name}/`.toLowerCase());
      const own = there.filter((path) => path.startsWith(`${folder}/`));
      return own.filter((path) => !kept.some((start) => path.toLowerCase().startsWith(start)));
    });
    const gone = old.filter((path) => !places.includes(path));
    try {
      for (const [i, place] of places.entries()) {
        if (place) await save(`${NEW}/${i}`, (file) => parcel.write(i, file));
        tell((i + 1) / places.length);
      }
      await replace(READY, JSON.stringify({ gone, places }));
    } catch (e) {
      await remove(NEW);
      throw e;
    }
    await settle();
    return summary;
  } finally {
    parcel.free();
  }
}
// Put what has arrived in its place, also if that was interrupted before. What
// hasn't arrived completely goes.
async function settle() {
  const folder = await open([NEW]);
  const find = (name) =>
    folder.getFileHandle(name).catch((e) => {
      if (e.name !== "NotFoundError") throw e;
    });
  const ready = await find("ready");
  const list = ready && whole(await (await ready.getFile()).text());
  if (list) {
    const { gone, places } = list;
    for (const path of gone) await remove(path);
    for (const [i, path] of places.entries()) {
      const file = path && (await find(`${i}`));
      if (!file) continue;
      // Browsers don't agree on moving onto a file that exists.
      await remove(path);
      const to = await place(path);
      await file.move(to.folder, to.name);
    }
  }
  await remove(NEW);
}
// The list, or nothing if the page closed while it was written. Then the files
// of the player are still as they were.
function whole(text) {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}
// `base` has the player's maps, and other folders aren't mods at all.
function mustBeMod(folder) {
  if (!/^user\/[^/]+$/.test(folder) || /^user\/base$/i.test(folder)) throw new Error(`${folder} is not a mod.`);
}
// Recordings of a mod are the player's.
async function removeMod(folder) {
  mustBeMod(folder);
  const names = [];
  const inside = await open(folder.split("/"));
  for await (const name of inside.keys()) names.push(name);
  const gone = names.filter((name) => name.toLowerCase() !== "recordings");
  for (const name of gone) await remove(`${folder}/${name}`);
  if (gone.length === names.length) await remove(folder);
}
// A map of the first game has several files.
async function removeMap(path) {
  const stem = (path) => path.replace(/\.[^./]*$/, "").toLowerCase();
  const files = [];
  for await (const file of walk(path.slice(0, path.lastIndexOf("/")))) files.push(file.path);
  for (const file of files) if (stem(file) === stem(path)) await remove(file);
}
// One thing from the list, by its path.
export async function removeThing(path) {
  if (/\.mis$/i.test(path)) await removeMap(path);
  else if (/\.(rec|vl2)$/i.test(path) || /^user\/config\/[^/]+$/.test(path)) await remove(path);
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
  await settle();
  clear_files();
  for (const folder of ["game", "user"]) {
    for await (const { path, file } of walk(folder)) {
      if (!unkept.has(path)) add_file(path, new Blobs(file), file.size, file.lastModified);
    }
  }
  for (const [path, data] of unkept) {
    if (data) add_file(path, new Blobs(new Blob([data])), data.length, Date.now());
  }
}
// Keep what the game wrote, and what couldn't be kept before. A setting written
// here doesn't disturb a file that the engine still has open, because it has its
// own copy by then.
export async function keep(changed = changes()) {
  for (const { path, data } of changed) unkept.set(path, data);
  const failed = [];
  for (const [path, data] of [...unkept]) {
    try {
      if (data) await replace(path, data);
      else await remove(path);
      unkept.delete(path);
    } catch (e) {
      failed.push(e);
    }
  }
  if (failed.length) throw failed[0];
}
