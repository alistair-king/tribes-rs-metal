// What the browser keeps of the player's files when its storage is full or the
// page closes in the middle. This needs no game.
//   node crates/web/tests/storage.mjs
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { HAND, start } from "./browser.mjs";

const profile = mkdtempSync(join(tmpdir(), "tribes-storage-"));
try {
  const browser = await start({ profile });
  const seen = JSON.parse(await browser.ask({ job: "storage" }));
  const prefs = "user/base/prefs/clientPrefs.cs";
  const full = "The storage of the browser is full.";
  const base = { [prefs]: "old", "user/base/MyMaps.vl2": "maps" };
  assert.deepEqual(seen.first, base);
  assert.deepEqual(seen.full, [[full, "old"], [full, "old"]]);
  assert.equal(seen.again, "close", "the last settings are kept once there is room");
  assert.deepEqual(seen.stuck, ["no room", true, false, false]);
  assert.ok(seen.base.every((said) => said.endsWith("is not a mod.")), `${seen.base}`);

  const own = { ...base, [prefs]: "close", "user/Fast/prefs/own.cs": "mine", "user/Fast/recordings/a.rec": "tape" };
  const before = { ...own, "user/Fast/scripts/a.cs": "a1", "user/Fast/scripts/b.cs": "b1" };
  const after = { ...own, "user/Fast/scripts/a.cs": "a2", "user/Fast/scripts/c.cs": "c2" };
  assert.deepEqual(seen.mod, before);
  assert.deepEqual(seen.half.map(([, files]) => files), [before, before]);
  assert.ok(seen.half.every(([said]) => said === full), JSON.stringify(seen.half));
  assert.deepEqual(seen.list, [["", before], ["", before]]);
  assert.notEqual(seen.stopped, "");
  assert.deepEqual(seen.finished, after);
  assert.ok(!seen.left.includes("new"), `${seen.left}`);
  console.log("a full storage and a closed page lose none of the player's files");
  if (HAND) console.log(`removed again: ${await browser.ask({ job: "clean" })}`);
  browser.stop();
} finally {
  rmSync(profile, { recursive: true, force: true });
}
