// What the page says about each game. Their names are also those of the workers.
export const GAMES = {
  second: {
    title: "Tribes 2",
    get: { to: "https://depot.tribes2.net/legacy/tribes2gsi.exe", name: "Download tribes2gsi.exe", about: "The original installer, 565 MB, from depot.tribes2.net" },
    drop: ["Then drop ", "tribes2gsi.exe", " here, or choose it."],
    need: "The page never runs the installer.",
    room: "610 MB",
    link: { to: "https://www.tribesnext.com/", name: "TribesNext", rest: " is the community project that keeps the original game playable online." },
    bring: "Drop recordings (.rec), map packs (.vl2), mods (a folder or a .zip) or your saved settings here, or choose them.",
    folder: "Add a mod folder",
  },
  first: {
    title: "Starsiege: Tribes",
    // Links to the file itself stop working after a while.
    get: {
      to: "https://www.gamepressure.com/download/starsiege-tribes-game/zd145c",
      name: "Get tribes_fullgame.zip",
      about: "The full game, 118 MB. This opens its page at Gamepressure, where you download it",
    },
    drop: ["Then drop ", "tribes_fullgame.zip", " here, or choose it."],
    need: "Another ZIP file with the folder of the game in it may work, too.",
    room: "170 MB",
    bring: "Drop recordings (.rec), scripts (.cs, a folder or a .zip), maps (a .zip) or your saved settings here, or choose them.",
    folder: "Add a script folder",
  },
};
// The game that a file belongs to.
export const gameOf = (file) => (/\.zip$/i.test(file.name) ? "first" : "second");
