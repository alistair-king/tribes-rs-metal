# Settings, recordings, maps and mods in the browser

Date: 2026-12-28. Status: done on 28 December 2026. Belongs to the [browser port](../pending/2026-12-27-web-port.md).

## Purpose

On a Mac, a player puts recordings, maps and mods into `user/`. In a browser that folder is in a storage that nobody can open, so the start page has to do it. Settings should survive when the page closes, and be easy to take along.

## Steps

| Step | Done when |
|---|---|
| 1. Settings: save each file at once, save all settings when the page hides or closes, take them out as a file and bring them back | A setting that no script has saved is there after the page was left. The file brings settings into an empty browser |
| 2. Recordings and maps: drop them on the page or choose them. A list with sizes, **Watch**, **Save** and **Remove** | A recording plays from the list. One without its map says which map it needs |
| 3. Mods: drop a folder or a `.zip`, and choose the mod next to **Play** | A test mod runs. The choice is there on the next visit |

Each step ends with all checks, a commit and a push.

## Decisions

- Everything stays in the browser's private storage, with the same folders as on a Mac.
- The scripts write all settings only when the game quits. When the page hides or closes, it runs the same `export` that they use, except while a recording plays.
- Settings leave as a `.zip` of the `prefs` folders, which also fits into `user/` on a Mac.
- The page sorts what it gets by its contents: `.rec` files are recordings. A `.vl2` alone, at the top of a `.zip` or in a folder `base` is a map pack. A folder with `scripts`, `missions` and the like, or with archives, is a mod with the name of that folder.
- A new recording never replaces one with the same name, because recordings made here exist nowhere else. Map packs and mods do replace, but a mod keeps its settings and recordings.
- Sorting is in Rust (`crates/web/src/parcel.rs` and `shelf.rs`), where tests run without a browser.
- The original calls the script function `onExit` when it ends, and the scripts save there. Ours didn't, on a Mac either, so that was added.

## Results

- `import.mjs` does all of this on the real page in Firefox. In Chrome 159, a real folder was dropped, and closing the tab kept a setting if the answer came after 100 ms or more.
- Reading the start of 22 recordings (126 MB) takes 0.16 seconds on the Mac.
- The steps share one way in, so they were committed together.
- Not checked: Safari, and Zen by hand.
