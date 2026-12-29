// What the page says about each game. Their names are also those of the workers.
export const GAMES = {
  second: {
    title: "Tribes 2",
    drop: ["Drop ", "tribes2gsi.exe", " here, or choose it."],
    need: "You need the original installer.",
    room: "610 MB",
    link: { to: "https://www.tribesnext.com/", name: "TribesNext", rest: " is the community project that keeps the original game playable online." },
    bring: "Drop recordings (.rec), map packs (.vl2), mods (a folder or a .zip) or your saved settings here, or choose them.",
    folder: "Add a mod folder",
  },
  first: {
    title: "Starsiege: Tribes",
    drop: ["Drop a ", ".zip", " of the game here, or choose it."],
    need: "You need your own copy of the game from 1998, as a ZIP file with its folder in it, such as tribes_fullgame.zip.",
    room: "170 MB",
    bring: "Drop recordings (.rec), scripts (.cs, a folder or a .zip), maps (a .zip) or your saved settings here, or choose them.",
    folder: "Add a script folder",
  },
};
// The game that a file belongs to.
export const gameOf = (file) => (/\.zip$/i.test(file.name) ? "first" : "second");
