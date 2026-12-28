import init, { add_file, Look, Match, Timed } from "./tribes_web.js";
import { importGame, isComplete, keep, mount, walk } from "./store.js";

// Reads a part of a file from the server and waits for it. Only a test may.
class Remote {
  constructor(path) {
    this.path = path;
  }
  read(bytes, offset) {
    if (!bytes.length) return 0;
    const request = new XMLHttpRequest();
    request.open("GET", this.path, false);
    request.responseType = "arraybuffer";
    request.setRequestHeader("Range", `bytes=${offset}-${offset + bytes.length - 1}`);
    request.send();
    if (request.status !== 206) throw new Error(`${this.path}: ${request.status}`);
    const part = new Uint8Array(request.response);
    bytes.set(part);
    return part.length;
  }
}
async function mountRemote() {
  const files = await (await fetch("/files")).json();
  for (const { path, size, changed } of files) {
    add_file(`game/${path}`, new Remote(`/game/${encodeURIComponent(path)}`), size, changed);
  }
}
const megabytes = (wasm) => Math.round(wasm.memory.buffer.byteLength / 1e6);

const jobs = {
  // Play with files from the server, or with those in the browser.
  async match(wasm, options) {
    const mounting = performance.now();
    await (options.get("from") === "store" ? mount() : mountRemote());
    const start = performance.now();
    const match = new Match(options.get("mission"), options.get("bots"));
    const loaded = performance.now();
    const lines = [];
    for (let line; (line = match.step()) !== undefined; ) lines.push(line);
    const times = [loaded - start, performance.now() - loaded, megabytes(wasm), start - mounting];
    if (options.get("from") === "store") await keep();
    return [times.map(Math.round).join(" "), ...lines].join("\n");
  },
  // Pictures of a mission from a fixed place. In between the graphics card
  // forgets everything.
  async sight(wasm, options) {
    await (options.get("from") === "store" ? mount() : mountRemote());
    const canvas = new OffscreenCanvas(1, 1);
    const start = performance.now();
    const look = await Look.open(canvas, options.get("mission"));
    const loaded = performance.now() - start;
    const sizes = options.get("sizes").split(" ").map((size) => size.split("x").map(Number));
    const pictures = [];
    for (const [i, [width, height]] of sizes.entries()) {
      if (i === sizes.length - 1) {
        look.lose();
        for (let tries = 0; !look.is_lost(); tries++) {
          if (tries > 100) throw new Error("the browser never told about the loss");
          await new Promise((later) => setTimeout(later, 20));
        }
        await look.restore();
      }
      look.draw(width, height, i ? 0 : 1);
      const flat = new OffscreenCanvas(width, height).getContext("2d");
      flat.drawImage(canvas, 0, 0);
      pictures.push(new Uint8Array(flat.getImageData(0, 0, width, height).data.buffer).toBase64());
    }
    // How long the worker is busy with a picture, and how long the browser
    // takes from one to the next.
    const [busy, between] = [[], []];
    let queue;
    const submit = GPUQueue.prototype.submit;
    GPUQueue.prototype.submit = function (...all) {
      queue = this;
      return submit.apply(this, all);
    };
    look.draw(...sizes[0], 1 / 60);
    await queue.onSubmittedWorkDone();
    // Firefox looks only ten times a second whether the card is done, so this
    // needs many pictures.
    const many = 200;
    const begun = performance.now();
    for (let i = 0; i < many; i++) look.draw(...sizes[0], 1 / 60);
    const filled = (performance.now() - begun) / many;
    await queue.onSubmittedWorkDone();
    const card = (performance.now() - begun) / many;
    let before = await new Promise(requestAnimationFrame);
    for (let i = 0; i < Number(options.get("frames")); i++) {
      const start = performance.now();
      look.draw(...sizes[0], 1 / 60);
      busy.push(performance.now() - start);
      const now = await new Promise(requestAnimationFrame);
      between.push(now - before);
      before = now;
    }
    return JSON.stringify({ pictures, loaded, busy, between, filled, card, megabytes: megabytes(wasm) });
  },
  // How long each picture takes, and how long the browser takes from one to the
  // next. Every picture has the same share of the game's time, late or not.
  async speed(wasm, options) {
    await importGame(await (await fetch("/installer")).blob(), () => {});
    await mount();
    const size = options.get("recording");
    if (size) add_file("one.rec", new Remote("/recording"), Number(size), 0);
    const what = size ? ["one.rec"] : [options.get("mission"), options.get("bots")];
    const [width, height] = options.get("size").split("x").map(Number);
    const timed = await Timed.open(new OffscreenCanvas(1, 1), what);
    const times = [];
    let before = await new Promise(requestAnimationFrame);
    for (let i = 0; i < Number(options.get("pictures")); i++) {
      const [game, hand] = timed.draw(width, height);
      const now = await new Promise(requestAnimationFrame);
      times.push([game, hand, now - before]);
      before = now;
    }
    return JSON.stringify({ times, megabytes: megabytes(wasm) });
  },
  async import(wasm) {
    const installer = await (await fetch("/installer")).blob();
    const start = performance.now();
    let steps = 0;
    await importGame(installer, () => steps++);
    return JSON.stringify({ milliseconds: performance.now() - start, megabytes: megabytes(wasm), steps });
  },
  async broken() {
    const installer = (await (await fetch("/installer")).blob()).slice(0, 5e7);
    const refusal = await importGame(installer, () => {}).then(() => "none", (e) => e.message);
    const left = [];
    for await (const { path } of walk("game")) left.push(path);
    return JSON.stringify({ refusal, left, complete: await isComplete() });
  },
  // Leave nothing behind in the browser of a person.
  async clean() {
    const root = await navigator.storage.getDirectory();
    const names = [];
    for await (const name of root.keys()) names.push(name);
    for (const name of names) await root.removeEntry(name, { recursive: true });
    return JSON.stringify(names);
  },
  async list() {
    const files = {};
    for (const folder of ["game", "user"]) {
      for await (const { path, file } of walk(folder)) {
        const sum = new Uint8Array(await crypto.subtle.digest("SHA-256", await file.arrayBuffer()));
        files[path] = sum.toHex?.() ?? [...sum].map((n) => n.toString(16).padStart(2, "0")).join("");
      }
    }
    return JSON.stringify({ files, complete: await isComplete() });
  },
};

onmessage = async (event) => {
  try {
    const options = new URLSearchParams(event.data);
    const wasm = await init();
    postMessage(await jobs[options.get("job")](wasm, options));
  } catch (e) {
    postMessage(`error ${e} ${e.stack}`);
  }
};
