// The page: it takes the installer, then shows the game, which runs in worker.js.
import { Input } from "./input.js";
import { Sound } from "./sound.js";

const part = (id) => document.getElementById(id);
const PARTS = ["choose", "progress", "wait", "note", "licence", "accept", "play", "forget"];
const input = part("choose").querySelector("input");
const worker = new Worker(new URL("worker.js", import.meta.url), { type: "module" });
// index.html?options=-mission Katabatic CTF -bot 4
const asked = new URLSearchParams(location.search);
const options = asked.get("options")?.split(" ") ?? [];

// A large screen with twice the pixels has too many to draw 120 times a second.
// The browser stretches the picture. The address index.html?full draws them all.
const MOST_PIXELS = asked.has("full") ? Infinity : 3072 * 1800;

let keys;
let sound;
// For tests, and whoever likes to look.
window.game = { worker, sound: () => sound };

function show(text, ...ids) {
  part("state").textContent = text;
  for (const id of PARTS) part(id).hidden = !ids.includes(id);
}
const answers = {
  part: (done) => (part("progress").value = done),
  error: (text) => show(text, "choose", "note"),
  ready: (ready) =>
    ready ? show("The game is unpacked and ready.", "play", "forget") : show("The game isn't here yet.", "choose", "note"),
  dress(pictures) {
    const { background, title } = pictures || {};
    // The game stretches it in the same way.
    document.body.style.background = background ? `url(${URL.createObjectURL(background)}) 0 0 / 100% 100% fixed` : "";
    if (title) part("title").src = URL.createObjectURL(title);
    part("title").hidden = !title;
    part("plain").hidden = Boolean(title);
  },
  licence(text) {
    if (!text) return start(false);
    part("licence").textContent = text;
    show("Do you accept the licence of the game?", "licence", "accept");
  },
  playing() {
    show("");
    document.querySelector("canvas").className = "ready";
  },
  sound: (heard) => sound.play(heard),
  capture: (wanted) => keys.capture(wanted),
  speed(text) {
    part("speed").hidden = !asked.has("speed");
    part("speed").textContent = text;
  },
  unkept: (text) => console.warn(`Settings: ${text}`),
  stopped(text) {
    document.querySelector("canvas")?.remove();
    sound?.pause(true);
    keys?.capture(false);
    if (keys) keys.leaves = true;
    show(`${text} Load this page again to start over.`);
  },
  ended() {
    keys.leaves = true;
    location.reload();
  },
};
worker.onerror = (event) => show(`This browser can't run the game: ${event.message ?? "no module workers"}`);
worker.onmessage = ({ data }) => {
  for (const [what, value] of Object.entries(data)) answers[what]?.(value);
};

function take(file) {
  if (!file) return;
  // The browser may still delete the files if this is refused.
  navigator.storage.persist?.();
  part("progress").value = 0;
  show("Unpacking…", "progress");
  worker.postMessage({ installer: file });
}
input.onchange = () => take(input.files[0]);
part("forget").onclick = () => worker.postMessage({ forget: true });
for (const name of ["dragenter", "dragover", "dragleave", "drop"]) {
  document.addEventListener(name, (event) => {
    event.preventDefault();
    part("choose").classList.toggle("over", name === "dragenter" || name === "dragover");
    if (name === "drop" && !part("choose").hidden) take(event.dataTransfer.files[0]);
  });
}

const tell = (...event) => worker.postMessage({ event });
part("play").onclick = () => {
  sound = new Sound(() => tell("music_ended"));
  show("Loading…", "wait");
  worker.postMessage({ check: true });
};
part("accept").onclick = () => {
  show("Loading…", "wait");
  start(true);
};
// The canvas fills the page.
function start(accepted) {
  const canvas = document.createElement("canvas");
  part("invitation").before(canvas);
  const pixels = canvas.transferControlToOffscreen();
  worker.postMessage({ play: pixels, options, accepted }, [pixels]);
  new ResizeObserver(([entry]) => {
    const exact = entry.devicePixelContentBoxSize?.[0];
    const { width, height } = entry.contentRect;
    const size = exact ? [exact.inlineSize, exact.blockSize] : [width, height].map((n) => Math.round(n * devicePixelRatio));
    const scale = Math.min(1, Math.sqrt(MOST_PIXELS / (size[0] * size[1] || 1)));
    worker.postMessage({ size: size.map((n) => Math.round(n * scale)) });
  }).observe(canvas);
  keys = new Input(canvas, tell, (shown) => (part("invitation").hidden = !shown));
  document.addEventListener("visibilitychange", () => {
    sound.pause(document.hidden);
    if (document.hidden) tell("release");
  });
}
