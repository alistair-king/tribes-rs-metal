// Time the same game in Firefox, and on this Mac with Metal and with wgpu.
//   node crates/web/tests/speed.mjs INSTALLER GAMEDATA SIZE PICTURES RECORDING
//   node crates/web/tests/speed.mjs INSTALLER GAMEDATA SIZE PICTURES MISSION BOTS
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { start } from "./browser.mjs";

// At 60 pictures a second, one that takes longer than this comes late.
const LATE = 1000 / 60;
// Everything loads for the first ones.
const FIRST = 60;

const [installer, game, size, pictures, ...what] = process.argv.slice(2);
const own = mkdtempSync(join(tmpdir(), "tribes-speed-"));

function tell(name, times, columns) {
  console.log(`${name}: first picture ${Math.round(times[0][0] + times[0][1])} ms`);
  const row = (name, values) => {
    const sorted = values.toSorted((a, b) => a - b);
    const at = (part) => sorted[Math.floor((sorted.length - 1) * part)].toFixed(1).padStart(6);
    console.log(`  ${name.padEnd(14)} half ${at(0.5)}  95% ${at(0.95)}  99% ${at(0.99)}  longest ${at(1)}`);
  };
  const later = times.slice(FIRST);
  columns.forEach((column, i) => row(column, later.map((time) => time[i])));
  const work = later.map(([game, hand]) => game + hand);
  row("processor", work);
  const late = work.map((time, i) => [time, i + FIRST]).filter(([time]) => time > LATE);
  const worst = late.toSorted(([a], [b]) => b - a).slice(0, 8);
  console.log(`  ${late.length} of ${work.length} beyond ${LATE.toFixed(1)} ms: ${worst.map(([time, i]) => `${Math.round(time)} at ${(i / 120).toFixed(1)} s`).join(", ")}`);
}

const recording = what.length === 1 ? what[0] : undefined;
const browser = await start({ profile: own, installer, recording });
try {
  const [mission, bots] = what;
  const asks = recording ? { recording: statSync(recording).size } : { mission, bots };
  const answer = JSON.parse(await browser.ask({ job: "speed", size, pictures, ...asks }));
  tell(`Browser, ${answer.megabytes} MB`, answer.times, ["game", "hand over", "between"]);
  for (const renderer of ["metal", "wgpu"]) {
    const args = [renderer, size, pictures, game, join(own, `user-${renderer}`), ...what];
    const here = spawnSync("target/release/examples/speed", args, { encoding: "utf8", maxBuffer: 1 << 28 });
    assert.equal(here.status, 0, here.stderr);
    const times = here.stdout.trim().split("\n").map((line) => line.split(" ").map(Number));
    tell(renderer, times, ["game", "hand over", "graphics chip"]);
  }
} finally {
  browser.stop();
  rmSync(own, { recursive: true, force: true });
}
