// Play the same match on this computer and in Firefox, and compare every tick.
//   node crates/web/tests/probe.mjs GAMEDATA [MISSION] [BOTS]
import { spawn, spawnSync } from "node:child_process";
import { createReadStream, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";

const FIREFOX = process.env.FIREFOX ?? "/Applications/Firefox.app/Contents/MacOS/firefox";
const PATIENCE = 60_000;
// Metres, metres a second and so on. The browser's sine and other functions
// differ from the Mac's in the last digit. Bots answer each other, so with them
// this grows, and the test only tells how fast.
const ALLOWED = 0.001;
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };

const [game, mission = "Katabatic", bots = "0"] = process.argv.slice(2);
const own = mkdtempSync(join(tmpdir(), "tribes-probe-"));
const files = readdirSync(game, { recursive: true }).flatMap((path) => {
  const { size, mtimeMs } = statSync(join(game, path));
  return statSync(join(game, path)).isFile() ? [{ path, size, changed: Math.floor(mtimeMs) }] : [];
});
const known = new Set(files.map((file) => file.path));

const result = Promise.withResolvers();
let asked = 0;
const server = createServer((request, response) => {
  asked++;
  const path = decodeURIComponent(new URL(request.url, "http://localhost").pathname);
  if (request.method === "POST" && path === "/result") {
    let text = "";
    request.setEncoding("utf8").on("data", (part) => (text += part));
    request.on("end", () => (response.end(), result.resolve(text)));
  } else if (path === "/files") {
    response.end(JSON.stringify(files));
  } else if (path.startsWith("/game/") && known.has(path.slice(6))) {
    const [, start, end] = request.headers.range.match(/(\d+)-(\d+)/).map(Number);
    response.writeHead(206, { "Content-Length": end - start + 1 });
    createReadStream(join(game, path.slice(6)), { start, end }).pipe(response);
  } else {
    try {
      const body = readFileSync(join("target/web", normalize(path)));
      response.writeHead(200, { "Content-Type": TYPES[extname(path)] ?? "text/plain" }).end(body);
    } catch {
      response.writeHead(404).end();
    }
  }
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));

const page = `http://127.0.0.1:${server.address().port}/probe.html?mission=${mission}&bots=${bots}`;
const browser = spawn(FIREFOX, ["--headless", "--no-remote", "--profile", own, page], { stdio: ["ignore", "ignore", "pipe"] });
let said = "";
browser.stderr.on("data", (text) => (said += text));
const late = setTimeout(() => result.resolve(`error the browser gave no answer after asking for ${asked}: ${said}`), PATIENCE);
const there = await result.promise;
clearTimeout(late);
browser.kill();
await new Promise((gone) => (browser.exitCode === null ? browser.once("exit", gone) : gone()));
server.close();
server.closeAllConnections();

const here = spawnSync("target/release/examples/probe", [game, join(own, "user"), mission, bots], { encoding: "utf8", maxBuffer: 1 << 28 });
rmSync(own, { recursive: true, force: true });
if (there.startsWith("error")) throw new Error(there);
if (here.status !== 0) throw new Error(here.stderr);
const [a, b] = [here.stdout.trimEnd(), there].map((text) => text.split("\n"));
if (process.env.KEEP) [a, b].forEach((lines, i) => writeFileSync(join(process.env.KEEP, `probe${i}.txt`), lines.join("\n")));
console.log(`here:    loading and ticks in ms: ${a[0]}`);
console.log(`browser: loading and ticks in ms, memory in MB: ${b[0]}`);
const numbers = (line) => line.split(/[ |]/).map(Number);
let [most, first] = [0, -1];
for (let i = 1; i < Math.max(a.length, b.length); i++) {
  const [mine, other] = [a[i] ?? "", b[i] ?? ""].map(numbers);
  const off = mine.length === other.length ? Math.max(...mine.map((n, k) => Math.abs(n - other[k]))) : Infinity;
  if (off > 0 && first < 0) first = i;
  most = Math.max(most, off);
  if (!(off <= ALLOWED)) {
    console.log(`different at tick ${i - 1}:\n  ${a[i]}\n  ${b[i]}`);
    process.exitCode = bots === "0" ? 1 : 0;
    break;
  }
}
console.log(first < 0 ? `all ${a.length - 1} ticks are the same` : `the first difference is at tick ${first - 1}, the largest so far is ${most}`);
