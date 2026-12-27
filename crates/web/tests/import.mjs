// Unpack the installer in Firefox, start again without a server for the files,
// and play. Every unpacked file has to be the same as on this computer.
//   node crates/web/tests/import.mjs INSTALLER GAMEDATA
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { filesIn, start, told } from "./browser.mjs";

const [installer, game] = process.argv.slice(2);
const profile = mkdtempSync(join(tmpdir(), "tribes-import-"));
try {
  let browser = await start({ profile, installer });
  const broken = JSON.parse(await browser.ask({ job: "broken" }));
  assert.deepEqual(broken.left, []);
  assert.equal(broken.complete, false);
  console.log(`half an installer: ${broken.refusal}`);
  const said = JSON.parse(await browser.ask({ job: "page" }));
  // The installer ends with files that nobody needs.
  const [part, seen] = said.splice(5, 2);
  assert.ok(part > 0.99 && part <= 1, `${part}`);
  assert.deepEqual(seen.size, seen.wanted, JSON.stringify(seen));
  assert.ok(seen.colours > 1000, JSON.stringify(seen));
  console.log(`the page shows a mission: ${JSON.stringify(seen)}`);
  assert.deepEqual(said, [
    "The game isn't here yet.",
    "Unpacking…",
    "That didn't work: invalid installer size",
    "Unpacking…",
    "The game is unpacked and ready. It can't be played in a browser yet.",
    "The game isn't here yet.",
  ]);
  console.log("the page takes an installer, refuses others and removes the game");
  console.log(`import: ${await browser.ask({ job: "import" })}`);
  browser.stop();

  // From now on there is only the storage of the browser.
  browser = await start({ profile });
  const { files, complete } = JSON.parse(await browser.ask({ job: "list" }));
  assert.equal(complete, true);
  const sums = filesIn(game).map(({ path }) => {
    const sum = createHash("sha256").update(readFileSync(join(game, path)));
    return [`game/${path}`, sum.digest("hex")];
  });
  assert.deepEqual(files, Object.fromEntries(sums));
  console.log(`${sums.length} files are the same after a new start`);

  browser.stop();
  // The page has to say why it can't show anything.
  for (const graphics of ["no WebGPU", "no card"]) {
    browser = await start({ profile, graphics });
    const said = await browser.ask({ job: "refusal" });
    browser.stop();
    assert.ok(said.includes("WebGPU is missing or switched off"), said);
    console.log(`${graphics}: ${said}`);
  }
  browser = await start({ profile });

  const times = JSON.parse(await browser.ask({ job: "sight", from: "store", mission: "Katabatic", sizes: "1920x1200 1920x1200", frames: 600 }));
  console.log(`looking from the storage: loading ${Math.round(times.loaded)} ms, ${times.megabytes} MB, ${told(times)}`);

  const match = () => browser.ask({ job: "match", from: "store", mission: "Katabatic", bots: "0" });
  const [first, ...ticks] = (await match()).split("\n");
  assert.equal(ticks.length, 1200);
  console.log(`match: loading, ticks, memory in MB, opening files: ${first}`);
  const after = JSON.parse(await browser.ask({ job: "list" })).files;
  const written = Object.keys(after).filter((path) => path.startsWith("user/"));
  const names = written.map((path) => path.toLowerCase());
  assert.ok(names.includes("user/base/prefs/clientprefs.cs"), written.join());
  assert.equal(new Set(names).size, names.length, "one file for each name");
  console.log(`kept: ${written.join(", ")}`);
  browser.stop();
} finally {
  rmSync(profile, { recursive: true, force: true });
}
