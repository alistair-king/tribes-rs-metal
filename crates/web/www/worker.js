// The engine. It can only be asked one thing after the other.
import init, { accept_licence, licence, Player, welcome } from "./tribes_web.js";
import { forgetGame, importGame, isComplete, keep, mount } from "./store.js";

// Milliseconds between looks for files that the game wrote.
const KEEP = 2000;

let last = init();
const next = (work, tell = "error") => {
  last = last.then(work).catch((e) => postMessage({ [tell]: `That didn't work: ${e.message ?? e}` }));
};
const tell = async () => {
  const ready = await isComplete();
  postMessage({ ready, dress: ready && (await dress().catch((e) => console.warn(`The page stays plain: ${e.message ?? e}`))) });
};
// Pictures for the page from the player's own copy.
async function dress() {
  await mount();
  const seen = welcome("TRIBES 2");
  const file = (pixels, width) => {
    const picture = new ImageData(new Uint8ClampedArray(pixels), width);
    const canvas = new OffscreenCanvas(picture.width, picture.height);
    canvas.getContext("2d").putImageData(picture, 0, 0);
    return canvas.convertToBlob();
  };
  const background = await file(seen.background, seen.background_width);
  return { background, title: await file(seen.title, seen.title_width) };
}

// Tells once a second how it goes.
class Speed {
  since = performance.now();
  gaps = [];
  busy = 0;
  add(gap, busy) {
    this.gaps.push(gap);
    this.busy += busy;
    const now = performance.now();
    if (now - this.since < 1000) return;
    const count = this.gaps.length;
    const rate = Math.round((count * 1000) / (now - this.since));
    const longest = Math.round(Math.max(...this.gaps));
    const speed = `${size.join("×")}: ${rate} pictures a second, longest wait ${longest} ms, worker ${(this.busy / count).toFixed(1)} ms`;
    postMessage({ speed });
    [this.since, this.gaps, this.busy] = [now, [], 0];
  }
}

// Pixels of the canvas.
let size = [0, 0];
// What the player did since the last picture: methods of `Player`.
let events = [];
let player;

function hear() {
  const clips = [];
  for (let clip; (clip = player.new_clip()); clip.free()) clips.push({ id: clip.id, wav: clip.wav });
  const voices = player.voices();
  const sound = { voices, echo: player.echo(), music: player.music(), track: player.track(), clips };
  postMessage({ sound }, [voices.buffer, sound.track.buffer, ...clips.map((clip) => clip.wav.buffer)]);
}
async function play(canvas, options) {
  await mount();
  player = await Player.open(canvas, options);
  events = [];
  const speed = new Speed();
  let captures = false;
  let shown = false;
  let before = performance.now();
  let kept = before;
  const draw = async (now) => {
    try {
      if (player.is_lost()) await player.restore();
      const start = performance.now();
      for (const [method, ...given] of events.splice(0)) player[method](...given);
      if (size[0] && size[1]) {
        const passed = Math.max(now - before, 0);
        player.frame(passed / 1000, ...size);
        before = now;
        hear();
        speed.add(passed, performance.now() - start);
        if (!shown) postMessage({ playing: (shown = true) });
      }
      if (player.captures() !== captures) postMessage({ capture: (captures = player.captures()) });
      if (player.quits()) {
        next(async () => {
          await keep();
          postMessage({ ended: true });
        }, "stopped");
        return;
      }
      if (now - kept > KEEP) {
        kept = now;
        next(keep, "unkept");
      }
      requestAnimationFrame(draw);
    } catch (e) {
      postMessage({ stopped: `The game has stopped: ${e.message ?? e}` });
    }
  };
  requestAnimationFrame(draw);
}
async function store({ installer, forget }) {
  if (installer) await importGame(installer, (part) => postMessage({ part }));
  if (forget) await forgetGame();
  await tell();
}

next(tell);
onmessage = ({ data }) => {
  if (data.event) events.push(data.event);
  else if (data.size) size = data.size;
  else if (data.ask) postMessage({ answer: player.ask(data.ask) });
  else if (data.check)
    next(async () => {
      await mount();
      const text = licence();
      postMessage({ licence: text ? new TextDecoder("windows-1252").decode(text) : "" });
    }, "stopped");
  else if (data.play)
    next(async () => {
      if (data.accepted) {
        accept_licence();
        await keep();
      }
      await play(data.play, data.options);
    }, "stopped");
  else next(() => store(data));
};
