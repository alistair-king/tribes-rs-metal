// The page that takes the installer. The work is done in worker.js.
const [state, choose, progress, note, look, forget] = ["state", "choose", "progress", "note", "look", "forget"].map((id) =>
  document.getElementById(id),
);
const speed = document.getElementById("speed");
const input = choose.querySelector("input");
const worker = new Worker("worker.js", { type: "module" });

function show(text, ...parts) {
  state.textContent = text;
  for (const part of [choose, progress, note, look, forget]) part.hidden = !parts.includes(part);
}
worker.onerror = (event) => show(`This browser can't run the game: ${event.message ?? "no module workers"}`);
worker.onmessage = ({ data }) => {
  if (data.speed) {
    speed.hidden = false;
    speed.textContent = data.speed;
  } else if (data.part !== undefined) progress.value = data.part;
  else if (data.looking) {
    show("");
    document.querySelector("canvas").className = "ready";
  }
  else if (data.lookError) {
    speed.hidden = true;
    document.querySelector("canvas")?.remove();
    show(data.lookError, look, forget);
  } else if (data.error) show(data.error, choose, note);
  else if (data.ready) show("The game is unpacked and ready. It can't be played in a browser yet.", look, forget);
  else show("The game isn't here yet.", choose, note);
};
function take(file) {
  if (!file) return;
  // The browser may still delete the files if this is refused.
  navigator.storage.persist?.();
  progress.value = 0;
  show("Unpacking…", progress);
  worker.postMessage({ installer: file });
}
input.onchange = () => take(input.files[0]);
// A large screen with twice the pixels has too many to draw 120 times a second.
// The browser stretches the picture. The address index.html?full draws them all.
const MOST_PIXELS = new URLSearchParams(location.search).has("full") ? Infinity : 2560 * 1600;

// The canvas fills the page.
look.onclick = () => {
  const canvas = document.createElement("canvas");
  document.body.append(canvas);
  show("Loading…");
  const pixels = canvas.transferControlToOffscreen();
  worker.postMessage({ look: pixels, mission: "Katabatic" }, [pixels]);
  new ResizeObserver(([entry]) => {
    const exact = entry.devicePixelContentBoxSize?.[0];
    const { width, height } = entry.contentRect;
    const size = exact ? [exact.inlineSize, exact.blockSize] : [width, height].map((n) => Math.round(n * devicePixelRatio));
    const scale = Math.min(1, Math.sqrt(MOST_PIXELS / (size[0] * size[1] || 1)));
    worker.postMessage({ size: size.map((n) => Math.round(n * scale)) });
  }).observe(canvas);
};
forget.onclick = () => worker.postMessage({ forget: true });
for (const name of ["dragenter", "dragover", "dragleave", "drop"]) {
  document.addEventListener(name, (event) => {
    event.preventDefault();
    choose.classList.toggle("over", name === "dragenter" || name === "dragover");
    if (name === "drop" && !choose.hidden) take(event.dataTransfer.files[0]);
  });
}
