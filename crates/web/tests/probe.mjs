// Play the same match on this computer and in Firefox, and compare every tick.
//   node crates/web/tests/probe.mjs GAMEDATA [MISSION] [BOTS]
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { start } from "./browser.mjs";

// Metres, metres a second and so on. The browser's sine and other functions
// differ from the Mac's in the last digit. Bots answer each other, so with them
// this grows, and the test only tells how fast.
const ALLOWED = 0.001;
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };

const [game, mission = "Katabatic", bots = "0"] = process.argv.slice(2);
const own = mkdtempSync(join(tmpdir(), "tribes-probe-"));
const browser = await start({ profile: own, game });
const there = await browser.ask({ job: "match", mission, bots }).finally(() => browser.stop());

const here = spawnSync("target/release/examples/probe", [game, join(own, "user"), mission, bots], { encoding: "utf8", maxBuffer: 1 << 28 });
rmSync(own, { recursive: true, force: true });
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
