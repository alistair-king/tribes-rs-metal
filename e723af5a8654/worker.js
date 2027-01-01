// The engine. It can only be asked one thing after the other.
import init, { accept_licence, changes, hud_sizes, licence, Player, settings, things, welcome } from "./tribes_web.js";
import { add, fileAt, forgetGame, forgetPlayer, importGame, isComplete, keep, mount, playerSize, removeThing } from "./store.js";

// The page gives this worker the name of its game.
const isFirst = self.name === "first";
let last = init().then(() => isFirst && postMessage({ huds: hud_sizes() }));
const next = (work, tell = "error") => {
  last = last.then(work).catch((e) => postMessage({ [tell]: `That didn't work: ${e.message ?? e}` }));
};
const tell = async () => {
  // There may be more room than before.
  await keep([]).catch((e) => console.warn(`Settings: ${e.message ?? e}`));
  const ready = await isComplete();
  if (!ready) return postMessage({ ready, dress: null, left: await playerSize() });
  await mount();
  const list = things().map((thing) => {
    const { sort, name, path, size, about, works, own } = thing;
    thing.free();
    return { sort, name, path, size, about, works, own };
  });
  postMessage({ things: list, ready, dress: await dress().catch((e) => console.warn(`The page stays plain: ${e.message ?? e}`)) });
};
// Pictures for the page from the player's own copy.
async function dress() {
  const seen = welcome("TRIBES 2");
  const file = (pixels, width) => {
    const picture = new ImageData(new Uint8ClampedArray(pixels), width);
    const canvas = new OffscreenCanvas(picture.width, picture.height);
    canvas.getContext("2d").putImageData(picture, 0, 0);
    return canvas.convertToBlob();
  };
  const background = await file(seen.background, seen.background_width);
  return { background, title: seen.title_width && (await file(seen.title, seen.title_width)) };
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
    const speed = `${size.join("×")}: ${rate} frames per second, longest wait ${longest} ms, worker ${(this.busy / count).toFixed(1)} ms`;
    postMessage({ speed });
    [this.since, this.gaps, this.busy] = [now, [], 0];
  }
}

// Put away what the game wrote, if it did.
function keepNew(again = false) {
  const changed = changes();
  if (changed.length || again) next(() => keep(changed), "unkept");
}

// Pixels of the canvas.
let size = [0, 0];
// What the player did since the last picture: methods of `Player`.
let events = [];
let player;
// Nothing else can be asked of the player until a lost graphics card is back.
let restored = Promise.resolve();

function hear() {
  const clips = [];
  for (let clip; (clip = player.new_clip()); clip.free()) clips.push({ id: clip.id, wav: clip.wav });
  const voices = player.voices();
  const sound = { voices, echo: player.echo(), music: player.music(), track: player.track(), clips };
  postMessage({ sound }, [voices.buffer, sound.track.buffer, ...clips.map((clip) => clip.wav.buffer)]);
}
async function play(canvas, options, recording, hud) {
  await mount();
  player = await Player.open(canvas, options, recording);
  events = isFirst ? [["hud", hud]] : [];
  const speed = new Speed();
  let captures = false;
  let shown = false;
  let before = performance.now();
  const draw = async (now) => {
    try {
      if (player.is_lost()) await (restored = player.restore());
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
        player.close();
        player = undefined;
        next(async () => {
          await keep();
          postMessage({ ended: true });
        }, "stopped");
        return;
      }
      keepNew();
      requestAnimationFrame(draw);
    } catch (e) {
      postMessage({ stopped: `The game has stopped: ${e.message ?? e}` });
    }
  };
  requestAnimationFrame(draw);
}
async function store({ installer, forget, forgetAll }) {
  if (installer) await importGame(installer, (part) => postMessage({ part }));
  if (forget) await forgetGame();
  if (forgetAll) await forgetPlayer();
  await tell();
}
// The player's own files. Whatever goes wrong with one, the game is still there.
async function change({ parcels = [], remove, take, settings: wanted }) {
  const [done, failed] = [[], []];
  const attempt = async (work) => {
    try {
      done.push(await work());
    } catch (e) {
      failed.push(`That didn't work: ${e.message ?? e}`);
    }
  };
  for (const parcel of parcels) await attempt(() => add(parcel, (part) => postMessage({ part })));
  if (remove) await attempt(() => removeThing(remove));
  if (parcels.length || remove) await tell();
  if (take) await attempt(async () => postMessage({ file: { name: take.split("/").pop(), blob: await fileAt(take) } }));
  if (wanted) await attempt(() => postMessage({ file: { name: isFirst ? "tribes-settings.zip" : "tribes2-settings.zip", blob: new Blob([settings()]) } }));
  const good = done.filter(Boolean);
  // More names than that nobody reads.
  const news = good.length > 3 ? [`Added ${good.length} files or folders.`] : good;
  postMessage({ news: [...news, ...failed].join(" ") });
}

next(tell);
onmessage = ({ data }) => {
  if (data.event) events.push(data.event);
  else if (data.size) size = data.size;
  else if (data.save)
    restored.then(() => {
      player?.save();
      keepNew(true);
    });
  else if (data.ask) restored.then(() => postMessage({ answer: player.ask(data.ask) }));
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
      await play(data.play, data.options, data.recording, data.hud);
    }, "stopped");
  else if (data.parcels || data.remove || data.take || data.settings) next(() => change(data));
  else next(() => store(data));
};
