// The game's and the player's files in the private storage of the browser. Only
// a worker can use this, because it reads and writes at once.
import { add_file, changes, Import } from "./tribes_web.js";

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
  try {
    access.truncate(0);
    fill({
      write(bytes) {
        if (access.write(bytes, { at: 0 }) !== bytes.length) throw new Error("The storage of the browser is full.");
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

// Give the engine all files. It reads them when it needs them.
export async function mount() {
  for (const folder of ["game", "user"]) {
    for await (const { path, file } of walk(folder)) add_file(path, new Blobs(file), file.size, file.lastModified);
  }
}
// Keep what the game wrote. A setting written here doesn't disturb a file that
// the engine still has open, because it has its own copy by then.
export async function keep() {
  for (const { path, data } of changes()) {
    if (data) await save(path, (file) => file.write(data));
    else await remove(path);
  }
}
