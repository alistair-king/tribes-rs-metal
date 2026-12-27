import init, { Look } from "./tribes_web.js";
import { forgetGame, importGame, isComplete, mount } from "./store.js";

const started = init();
// One request after the other.
let last = started;
const next = (work) => {
  last = last.then(work).catch((e) => postMessage({ error: `That didn't work: ${e.message ?? e}` }));
};
const tell = async () => postMessage({ ready: await isComplete() });

// Pixels of the canvas.
let size = [0, 0];
async function look(canvas, mission) {
  await mount();
  const view = await Look.open(canvas, mission);
  let before = performance.now();
  let told = false;
  const draw = async (now) => {
    try {
      if (view.is_lost()) await view.restore();
      if (size[0] && size[1]) {
        view.draw(...size, Math.max(now - before, 0) / 1000);
        if (!told) postMessage({ looking: true });
        told = true;
      }
      before = now;
      requestAnimationFrame(draw);
    } catch (e) {
      failed(e);
    }
  };
  requestAnimationFrame(draw);
}
const failed = (e) => postMessage({ lookError: `That didn't work: ${e.message ?? e}` });

next(tell);
onmessage = ({ data }) => {
  if (data.size) size = data.size;
  else if (data.look) next(() => look(data.look, data.mission).catch(failed));
  else next(() => store(data));
};
async function store(data) {
  if (data.installer) await importGame(data.installer, (part) => postMessage({ part }));
  if (data.forget) await forgetGame();
  await tell();
}
