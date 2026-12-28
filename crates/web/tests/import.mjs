// Unpack the installer in Firefox, start again without a server for the files,
// and play. Every unpacked file has to be the same as on this computer.
//   node crates/web/tests/import.mjs INSTALLER GAMEDATA [RECORDING]
// The recording has to be one whose map comes with the game.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { filesIn, HAND, start, told } from "./browser.mjs";

const [installer, game, recording] = process.argv.slice(2);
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

  // Play three times. What was changed before has to be there again, whether
  // the page was closed or the game was left.
  for (const [before, setting, leave] of [["", "one", "quit"], ["one", "two", "close"], ["two", "three", "quit"]]) {
    const played = JSON.parse(await browser.ask({ job: "play", leave, setting }));
    console.log(`played: ${JSON.stringify(played)}`);
    assert.equal(played.setting, before);
    assert.equal(played.invited, false);
    assert.ok(played.title > 50, "the page has the title from the game");
    // Some start in front of a wall.
    assert.ok(played.walked > 1 && played.stood < 0.01 && played.turned > 0.1 && played.flew > 2);
    assert.ok(played.clips > 0 && played.loudest > 0.001 && played.audio === "running");
    assert.ok(played.menu && played.freed && played.once && played.back);
    assert.ok(played.filled && played.remembered === (before !== ""));
  }
  browser.stop();

  // What a player brings: a mod as a ZIP file and as a folder, maps, a recording.
  const own = join(profile, "bring");
  mkdirSync(join(own, "missions"), { recursive: true });
  writeFileSync(join(own, "fast.cs"), "$Fast = 7;");
  writeFileSync(join(own, "missions/One.mis"), "");
  execFileSync("zip", ["-qr", join(own, "newmode.zip"), "newmode"], { cwd: "tests/mods" });
  execFileSync("zip", ["-qr", "Pack.vl2", "missions"], { cwd: own });
  const bring = Object.fromEntries(["fast.cs", "newmode.zip", "Pack.vl2"].map((name) => [name, join(own, name)]));
  if (recording) bring["one.rec"] = recording;
  browser = await start({ profile, bring });
  const shelf = JSON.parse(await browser.ask(recording ? { job: "shelf", recording } : { job: "shelf" }));
  console.log(`the player's own files: ${JSON.stringify(shelf)}`);
  assert.equal(
    shelf.added,
    "Added the mod newmode. Added the map pack Pack. " +
      "That didn't work: notes.txt: there is no recording, map pack, mod or settings in it",
  );
  assert.equal(shelf.folder, "Added the mod Fast.");
  assert.deepEqual(shelf.rows.map((row) => row.split(/[\d,]/)[0]), ["Pack", "Fast", "newmode"]);
  assert.deepEqual(shelf.mods, ["", "Classic", "Fast", "newmode"]);
  assert.equal(shelf.paths, "Fast;base 7");
  assert.equal(shelf.chosen, "Fast");
  if (recording) {
    assert.ok(shelf.recording && shelf.again && shelf.watched);
    assert.deepEqual(shelf.names, ["one", "one (2)"]);
  }
  assert.equal(shelf.settings, "Added the settings.");
  assert.ok(shelf.same);
  assert.deepEqual(shelf.left, ["", "Classic"]);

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
