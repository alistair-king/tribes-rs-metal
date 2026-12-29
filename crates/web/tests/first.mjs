// The same as import.mjs for the first game: unpack it in Firefox, start again
// without a server for the files, and play.
//   node crates/web/tests/first.mjs ZIP FOLDER
// FOLDER is what a Mac unpacked from the same ZIP file.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { filesIn, start } from "./browser.mjs";

const [installer, game] = process.argv.slice(2);
const profile = mkdtempSync(join(tmpdir(), "tribes-web-first-"));
const missing = "The game isn't here yet.";
try {
  let browser = await start({ profile, installer });
  const ask = async (step, more = {}) => JSON.parse(await browser.ask({ job: "first", step, ...more }));
  const { said, dressed } = await ask("bring");
  assert.match(said[2], /^That didn't work: /);
  said.splice(2, 1);
  // The patch comes last and tells nothing in between.
  const [part] = said.splice(3, 1);
  assert.ok(part > 0.9 && part <= 1, part);
  assert.deepEqual(said, [
    "Tribes 2",
    "Starsiege: Tribes",
    "The game is unpacked and ready.",
    "Tribes 2",
    "Starsiege: Tribes",
    "true",
    "false",
  ]);
  assert.ok(dressed, "the page has a picture from the game");
  console.log("the page takes the game, refuses others and turns from one to the other");
  browser.stop();

  browser = await start({ profile });
  const { files, complete } = JSON.parse(await browser.ask({ job: "list", game: "first" }));
  assert.equal(complete, true);
  // Names in the patch are spelled in other ways, and a Mac keeps the first one.
  const lower = (all) => Object.fromEntries(Object.entries(all).map(([path, sum]) => [path.toLowerCase(), sum]));
  const sums = filesIn(game).map(({ path }) => {
    const sum = createHash("sha256").update(readFileSync(join(game, path)));
    return [`game/${path}`, sum.digest("hex")];
  });
  assert.equal(Object.keys(files).length, sums.length, "no file is there twice");
  assert.deepEqual(lower(files), lower(Object.fromEntries(sums)));
  console.log(`${sums.length} files are the same after a new start`);
  const other = JSON.parse(await browser.ask({ job: "list" }));
  assert.deepEqual(other, { files: {}, complete: false }, `${missing} The other game has a place of its own`);

  for (const [before, setting, leave] of [["", "one", "quit"], ["one", "two", "close"], ["two", "three", "quit"]]) {
    const played = await ask("play", { setting, leave });
    console.log(`played: ${JSON.stringify(played)}`);
    assert.equal(played.setting, before);
    assert.deepEqual(played.hud, [5, before ? "2" : "0"]);
    assert.equal(played.hudPref, "1024x768");
    if (!before) assert.equal(played.name, "Tester");
    assert.ok(played.walked > 1 && played.turned > 0.1 && played.flew > 2);
    assert.ok(played.clips > 0 && played.loudest > 0.001);
    assert.ok(played.lobby && played.freed && !played.asksForLicence);
    if (leave === "quit") assert.equal(played.title, "Starsiege: Tribes");
  }
  browser.stop();

  const own = join(profile, "bring");
  mkdirSync(own);
  // A map of the game under another name.
  for (const end of ["mis", "dsc", "ted"]) copyFileSync(join(game, `base/missions/Raindance.${end}`), join(own, `TestHill.${end}`));
  execFileSync("zip", ["-q", "map.zip", "TestHill.mis", "TestHill.dsc", "TestHill.ted"], { cwd: own });
  const recording = readdirSync(join(game, "Recordings")).find((name) => name.endsWith(".rec"));
  const bring = { "one.rec": join(game, "Recordings", recording), "map.zip": join(own, "map.zip") };
  browser = await start({ profile, bring });
  const shelf = await ask("shelf");
  console.log(`the player's own files: ${JSON.stringify(shelf)}`);
  assert.equal(shelf.scripts, "Added the script Ski. Added the script autoexec.cs.");
  assert.equal(shelf.recording, "Added the recording one.");
  assert.match(shelf.refused, /two\.rec: not a recording of the first Tribes.*notes\.txt: there is no/);
  assert.equal(shelf.maps, "Added the map TestHill.");
  assert.deepEqual(shelf.names, ["one", "TestHill", "Ski", "autoexec.cs"]);
  assert.ok(shelf.skis);
  assert.match(shelf.map, /TestHill\.dsc$/i);
  assert.match(shelf.watched, /^TrueTrue$/i);
  assert.equal(shelf.file, "tribes-settings.zip");
  assert.equal(shelf.settings, "Added 2 scripts, the settings.");
  assert.ok(shelf.same && shelf.kept);
  browser.stop();
} finally {
  rmSync(profile, { recursive: true, force: true });
}
