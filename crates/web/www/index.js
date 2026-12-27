// The page that takes the installer. The work is done in worker.js.
const [state, choose, progress, note, forget] = ["state", "choose", "progress", "note", "forget"].map((id) =>
  document.getElementById(id),
);
const input = choose.querySelector("input");
const worker = new Worker("worker.js", { type: "module" });

function show(text, ...parts) {
  state.textContent = text;
  for (const part of [choose, progress, note, forget]) part.hidden = !parts.includes(part);
}
worker.onerror = (event) => show(`This browser can't run the game: ${event.message ?? "no module workers"}`);
worker.onmessage = ({ data }) => {
  if (data.part !== undefined) progress.value = data.part;
  else if (data.error) show(data.error, choose, note);
  else if (data.ready) show("The game is unpacked and ready. It can't be played in a browser yet.", forget);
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
forget.onclick = () => worker.postMessage({ forget: true });
for (const name of ["dragenter", "dragover", "dragleave", "drop"]) {
  document.addEventListener(name, (event) => {
    event.preventDefault();
    choose.classList.toggle("over", name === "dragenter" || name === "dragover");
    if (name === "drop" && !choose.hidden) take(event.dataTransfer.files[0]);
  });
}
