import init from "./tribes_web.js";
import { forgetGame, importGame, isComplete } from "./store.js";

const started = init();
// One request after the other.
let last = started;
const next = (work) => {
  last = last.then(work).catch((e) => postMessage({ error: `That didn't work: ${e.message ?? e}` }));
};
const tell = async () => postMessage({ ready: await isComplete() });

next(tell);
onmessage = ({ data }) =>
  next(async () => {
    if (data.installer) await importGame(data.installer, (part) => postMessage({ part }));
    if (data.forget) await forgetGame();
    await tell();
  });
