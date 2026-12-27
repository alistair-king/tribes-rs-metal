import init, { add_file, Match } from "./tribes_web.js";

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

onmessage = async (event) => {
  try {
    const options = new URLSearchParams(event.data);
    const wasm = await init();
    const files = await (await fetch("/files")).json();
    for (const { path, size, changed } of files) {
      add_file(path, new Remote(`/game/${encodeURIComponent(path)}`), size, changed);
    }
    const start = performance.now();
    const match = new Match(options.get("mission"), options.get("bots"));
    const loaded = performance.now();
    const lines = [];
    for (let line; (line = match.step()) !== undefined; ) lines.push(line);
    const [load, play] = [loaded - start, performance.now() - loaded].map(Math.round);
    const size = Math.round(wasm.memory.buffer.byteLength / 1e6);
    postMessage([`${load} ${play} ${size}`, ...lines].join("\n"));
  } catch (e) {
    postMessage(`error ${e} ${e.stack}`);
  }
};
