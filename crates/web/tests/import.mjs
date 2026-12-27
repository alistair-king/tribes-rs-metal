// Unpack the installer in Firefox, start again without a server for the files,
// and play. Every unpacked file has to be the same as on this computer.
//   node crates/web/tests/import.mjs INSTALLER GAMEDATA
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { filesIn, HAND, start, told } from "./browser.mjs";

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
  const [part] = said.splice(5, 1);
  assert.ok(part > 0.99 && part <= 1, `${part}`);
  assert.deepEqual(said, [
    "The game isn't here yet.",
    "Unpacking…",
    "That didn't work: invalid installer size",
    "Unpacking…",
    "The game is unpacked and ready.",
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
  for (const graphics of HAND ? [] : ["no WebGPU", "no card"]) {
    browser = await start({ profile, graphics });
    const { said, licence } = JSON.parse(await browser.ask({ job: "refusal" }));
    browser.stop();
    assert.ok(said.includes("WebGPU is missing or switched off"), said);
    // The player accepts the licence once, and the browser remembers it.
    assert.ok(graphics === "no WebGPU" ? licence > 1000 : licence === 0, `${licence}`);
    console.log(`${graphics}: ${said}`);
  }
  browser = await start({ profile });

  const times = JSON.parse(await browser.ask({ job: "sight", from: "store", mission: "Katabatic", sizes: "1920x1200 1920x1200", frames: 600 }));
  console.log(`looking from the storage: loading ${Math.round(times.loaded)} ms, ${times.megabytes} MB, ${told(times)}`);

  // Play twice. The second time, what the first one kept has to be there.
  for (const again of [false, true]) {
    const played = JSON.parse(await browser.ask({ job: "play" }));
    console.log(`played: ${JSON.stringify(played)}`);
    assert.equal(played.setting, again ? "kept" : "");
    assert.equal(played.invited, false);
    assert.ok(played.title > 50, "the page has the title from the game");
    assert.ok(played.walked > 3 && played.stood < 1 && played.turned > 0.1 && played.flew > 2);
    assert.ok(played.clips > 0 && played.loudest > 0.001 && played.audio === "running");
    assert.ok(played.menu && played.freed);
  }
  const after = JSON.parse(await browser.ask({ job: "list" })).files;
  const written = Object.keys(after).filter((path) => path.startsWith("user/"));
  const names = written.map((path) => path.toLowerCase());
  assert.equal(new Set(names).size, names.length, "one file for each name");
  console.log(`kept: ${written.join(", ")}`);
  if (HAND) console.log(`removed again: ${await browser.ask({ job: "clean" })}`);
  browser.stop();
} finally {
  rmSync(profile, { recursive: true, force: true });
}
