// Look at missions with WebGPU in Firefox and with Metal, and compare.
//   node crates/web/tests/sight.mjs GAMEDATA [MISSION...]
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { HAND, start, told } from "./browser.mjs";

// Of 255. The same as for the renderers on a Mac.
const ALLOWED = 3;
// Where two small things meet, rounding decides which one a pixel shows. That
// may happen to so many of all colours. Safari rounds positions differently, so
// there it happens along many edges.
const RARE = HAND ? 5e-4 : 1e-5;
// The second is as large as on a screen with twice the pixels. Before the last
// one the graphics card forgets everything.
const SIZES = ["960x600", "1920x1200", "960x600"];
const PICTURES = "target/pictures-web";

const [game, ...given] = process.argv.slice(2);
const missions = given.length ? given : ["Katabatic", "Archipelago", "DustToDust"];
const own = mkdtempSync(join(tmpdir(), "tribes-sight-"));
mkdirSync(PICTURES, { recursive: true });

function save(name, size, pixels) {
  const rgb = Buffer.alloc((pixels.length / 4) * 3);
  for (let i = 0; i < pixels.length / 4; i++) pixels.copy(rgb, i * 3, i * 4, i * 4 + 3);
  writeFileSync(join(PICTURES, `${name}.ppm`), Buffer.concat([Buffer.from(`P6 ${size.replace("x", " ")} 255\n`), rgb]));
}

const browser = await start({ profile: own, game });
try {
  for (const mission of missions) {
    const answer = JSON.parse(await browser.ask({ job: "sight", mission, sizes: SIZES.join(" "), frames: 240 }));
    const out = join(own, mission);
    const args = [game, join(own, `user-${mission}`), mission, out, ...SIZES];
    const here = spawnSync("target/release/examples/sight", args, { encoding: "utf8" });
    assert.equal(here.status, 0, here.stderr);
    for (const [i, size] of SIZES.entries()) {
      const [metal, web] = [readFileSync(`${out}${i}`), Buffer.from(answer.pictures[i], "base64")];
      save(`${mission}-${i}-metal`, size, metal);
      save(`${mission}-${i}-web`, size, web);
      assert.equal(web.length, metal.length);
      let [worst, sum, over] = [0, 0, 0];
      for (let k = 0; k < web.length; k++) {
        const off = Math.abs(web[k] - metal[k]);
        worst = Math.max(worst, off);
        sum += off;
        if (off > ALLOWED) over++;
      }
      console.log(`${mission} ${size}: worst ${worst}, mean ${(sum / web.length).toFixed(3)}, ${over} of ${web.length} beyond ${ALLOWED}`);
      if (over > web.length * RARE) process.exitCode = 1;
    }
    console.log(`  loading ${Math.round(answer.loaded)} ms, ${answer.megabytes} MB, ${told(answer)}`);
  }
} finally {
  browser.stop();
  rmSync(own, { recursive: true, force: true });
}
